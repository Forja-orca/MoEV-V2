//! Certificado de correctness (`AUCC1`, `kind = 10`) y veredicto de
//! correctness (`AUCV1`, `kind = 11`) — cableado `MCP` → gateway (`iter-79`).
//!
//! Un verificador del pool re-ejecuta el prefill de los chunks muestreados de
//! una traza `MCP` comprometida por el rico y firma un veredicto
//! [`CorrectnessVerdict`] (`Valid` o `Mismatch`). Al alcanzar el umbral de
//! verificadores distintos registrados, el gateway agrega un
//! [`CorrectnessCertificate`] autocontenido: ata `receipt_hash`, raíz Merkle
//! de chunks, geometría, modelo, acusado y firmas Ed25519.
//!
//! **Alcance honesto:** `AUCC1` prueba que `≥ umbral` verificadores
//! registrados re-ejecutaron la muestra determinista y sus huellas `TOPLOC`
//! coincidieron dentro de tolerancia. No prueba el decode/sampling, ni los
//! chunks no muestreados, ni la identidad del modelo sin confiar en el
//! receipt/weights, ni substituye al Art. 14; con `≥ umbral` verificadores
//! coludidos el pool no lo detecta.

#![forbid(unsafe_code)]

use crate::audit::AuditError;
use blake3::Hasher;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use std::collections::{BTreeMap, BTreeSet};

/// Dominio de firma de un veredicto de correctness (`AUCV1`).
const CORRECTNESS_VERDICT_DOMAIN: &[u8] = b"MOEV-CORR-VERD-1";
/// Dominio de hash del identificador de traza `MCP`.
const CORRECTNESS_TRACE_DOMAIN: &[u8] = b"MOEV-CORR-TRACE-1";
/// Magia del registro binario `AUCV1` (`SessionLog kind = 11`).
pub const CORRECTNESS_VERDICT_MAGIC: &[u8; 5] = b"AUCV1";
/// Magia del certificado binario `AUCC1` (`SessionLog kind = 10`).
pub const CORRECTNESS_CERT_MAGIC: &[u8; 5] = b"AUCC1";
/// Longitud máxima del identificador de modelo en una traza/certificado.
pub const MAX_CORRECTNESS_MODEL_LEN: usize = 64;
/// Llamadas (chunks muestreados) máximas admitidas por traza.
pub const MAX_CORRECTNESS_CALLS: u16 = 64;
/// `top-k` máximo admitido (coherente con `MAX_TOPLOC_K`).
pub const MAX_CORRECTNESS_TOP_K: u16 = 256;
/// Tokens máximos por chunk (coherente con `MAX_CHUNK_TOKENS` de prefill).
pub const MAX_CORRECTNESS_CHUNK_TOKENS: u64 = 32_768;
/// Tamaño fijo de un veredicto `AUCV1` serializado.
const VERDICT_BYTES: usize = 5 + 32 + 32 + 8 + 8 + 1 + 2 + 2 + 8 + 64;
/// Cabecera fija de `AUCC1` antes del modelo.
const CERT_HEADER_BYTES: usize = 5 + 32 + 32 + 8 + 8 + 4 + 2 + 2 + 2;
/// Cola fija de `AUCC1` tras el modelo (acusado 8 + ts 8 + count 2).
const CERT_TAIL_BYTES: usize = 8 + 8 + 2;
/// Tope de un `AUCC1` canónico (`95 + 64 + 18 + 64×162 = 10.545 B`).
pub const CORRECTNESS_CERT_MAX_BYTES: usize =
    CERT_HEADER_BYTES + MAX_CORRECTNESS_MODEL_LEN + CERT_TAIL_BYTES + 64 * VERDICT_BYTES;

/// Veredicto de un verificador de correctness (`AUCV1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CorrectnessVerdictKind {
    /// La muestra re-ejecutada coincidió dentro de tolerancia `TOPLOC`.
    Valid = 0,
    /// La muestra no coincidió (modelo/pesos/activaciones distintas o fraude).
    Mismatch = 1,
}

impl CorrectnessVerdictKind {
    /// Decodifica el `kind` de un veredicto (`0 = Valid`, `1 = Mismatch`).
    #[must_use]
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Valid),
            1 => Some(Self::Mismatch),
            _ => None,
        }
    }
}

/// Veredicto firmado por un verificador del pool sobre una traza `MCP`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorrectnessVerdict {
    /// Identificador determinista de la traza comprometida.
    pub trace_id: [u8; 32],
    /// Hash de hoja RFC 6962 del receipt auditado.
    pub receipt_hash: [u8; 32],
    /// Nodo acusado (dueño del receipt).
    pub accused_node_id: u64,
    /// Verificador que firma (distinto del acusado).
    pub auditor_node_id: u64,
    /// Resultado (`Valid` o `Mismatch`).
    pub kind: CorrectnessVerdictKind,
    /// Solapamiento mínimo observado en la muestra (per-mille, `0..=1_000`).
    pub overlap_mille: u16,
    /// Chunks efectivamente comparados (`calls.min(chunk_count)`).
    pub chunks_checked: u16,
    /// Marca temporal del veredicto (segundos UNIX).
    pub ts_secs: u64,
    /// Firma Ed25519 estricta sobre [`Self::sign_bytes`].
    pub sig: [u8; 64],
}

impl CorrectnessVerdict {
    fn sign_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(CORRECTNESS_VERDICT_DOMAIN.len() + 96);
        out.extend_from_slice(CORRECTNESS_VERDICT_DOMAIN);
        out.extend_from_slice(&self.trace_id);
        out.extend_from_slice(&self.receipt_hash);
        out.extend_from_slice(&self.accused_node_id.to_le_bytes());
        out.extend_from_slice(&self.auditor_node_id.to_le_bytes());
        out.push(self.kind as u8);
        out.extend_from_slice(&self.overlap_mille.to_le_bytes());
        out.extend_from_slice(&self.chunks_checked.to_le_bytes());
        out.extend_from_slice(&self.ts_secs.to_le_bytes());
        out
    }

    /// Emite y firma un veredicto rechazando auto-auditoría y rangos inválidos.
    ///
    /// # Errors
    /// [`AuditError::NotDisjoint`], [`AuditError::BadRecord`].
    #[allow(clippy::too_many_arguments)]
    pub fn sign(
        trace_id: [u8; 32],
        receipt_hash: [u8; 32],
        accused_node_id: u64,
        auditor_node_id: u64,
        kind: CorrectnessVerdictKind,
        overlap_mille: u16,
        chunks_checked: u16,
        ts_secs: u64,
        key: &SigningKey,
    ) -> Result<Self, AuditError> {
        if accused_node_id == auditor_node_id {
            return Err(AuditError::NotDisjoint(auditor_node_id));
        }
        if overlap_mille > 1_000 || chunks_checked == 0 || chunks_checked > MAX_CORRECTNESS_CALLS {
            return Err(AuditError::BadRecord(
                "veredicto de correctness fuera de rango",
            ));
        }
        let mut v = Self {
            trace_id,
            receipt_hash,
            accused_node_id,
            auditor_node_id,
            kind,
            overlap_mille,
            chunks_checked,
            ts_secs,
            sig: [0_u8; 64],
        };
        v.sig = key.sign(&v.sign_bytes()).to_bytes();
        Ok(v)
    }

    /// Verifica firma Ed25519 estricta, disjunción y rangos del veredicto.
    ///
    /// # Errors
    /// [`AuditError::NotDisjoint`], [`AuditError::BadRecord`],
    /// [`AuditError::BadSignature`].
    pub fn verify(&self, vk: &VerifyingKey) -> Result<(), AuditError> {
        if self.accused_node_id == self.auditor_node_id {
            return Err(AuditError::NotDisjoint(self.auditor_node_id));
        }
        if self.overlap_mille > 1_000
            || self.chunks_checked == 0
            || self.chunks_checked > MAX_CORRECTNESS_CALLS
        {
            return Err(AuditError::BadRecord(
                "veredicto de correctness fuera de rango",
            ));
        }
        let sig = Signature::from_bytes(&self.sig);
        vk.verify_strict(&self.sign_bytes(), &sig)
            .map_err(|_| AuditError::BadSignature)
    }

    /// Serializa el registro canónico `AUCV1` (`kind = 11`, 162 B).
    #[must_use]
    pub fn encode_record(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(VERDICT_BYTES);
        append_verdict(&mut out, self);
        out
    }

    /// Decodifica estrictamente un `AUCV1` (longitud exacta y rangos).
    ///
    /// # Errors
    /// [`AuditError::BadRecord`] si el formato o los rangos no son válidos.
    pub fn decode_record_strict(buf: &[u8]) -> Result<Self, AuditError> {
        if buf.len() != VERDICT_BYTES {
            return Err(AuditError::BadRecord("AUCV1 longitud != 162 B"));
        }
        if &buf[..5] != CORRECTNESS_VERDICT_MAGIC {
            return Err(AuditError::BadRecord("magia != AUCV1"));
        }
        decode_verdict_fields(buf)
    }
}

fn append_verdict(out: &mut Vec<u8>, v: &CorrectnessVerdict) {
    out.extend_from_slice(CORRECTNESS_VERDICT_MAGIC);
    out.extend_from_slice(&v.trace_id);
    out.extend_from_slice(&v.receipt_hash);
    out.extend_from_slice(&v.accused_node_id.to_le_bytes());
    out.extend_from_slice(&v.auditor_node_id.to_le_bytes());
    out.push(v.kind as u8);
    out.extend_from_slice(&v.overlap_mille.to_le_bytes());
    out.extend_from_slice(&v.chunks_checked.to_le_bytes());
    out.extend_from_slice(&v.ts_secs.to_le_bytes());
    out.extend_from_slice(&v.sig);
}

fn le_u64(bytes: &[u8]) -> Result<u64, AuditError> {
    let arr: [u8; 8] = bytes
        .try_into()
        .map_err(|_| AuditError::BadRecord("AUCC1/AUCV1 truncado"))?;
    Ok(u64::from_le_bytes(arr))
}

fn decode_verdict_fields(off: &[u8]) -> Result<CorrectnessVerdict, AuditError> {
    if off.len() != VERDICT_BYTES || &off[..5] != CORRECTNESS_VERDICT_MAGIC {
        return Err(AuditError::BadRecord("veredicto AUCV1 inválido"));
    }
    let mut trace_id = [0_u8; 32];
    trace_id.copy_from_slice(&off[5..37]);
    let mut receipt_hash = [0_u8; 32];
    receipt_hash.copy_from_slice(&off[37..69]);
    let accused_node_id = le_u64(&off[69..77])?;
    let auditor_node_id = le_u64(&off[77..85])?;
    let kind = CorrectnessVerdictKind::from_u8(off[85])
        .ok_or(AuditError::BadRecord("kind de correctness inválido"))?;
    let overlap_mille = u16::from_le_bytes(
        off[86..88]
            .try_into()
            .map_err(|_| AuditError::BadRecord("overlap AUCV1"))?,
    );
    let chunks_checked = u16::from_le_bytes(
        off[88..90]
            .try_into()
            .map_err(|_| AuditError::BadRecord("chunks AUCV1"))?,
    );
    let ts_secs = le_u64(&off[90..98])?;
    if overlap_mille > 1_000 || chunks_checked == 0 || chunks_checked > MAX_CORRECTNESS_CALLS {
        return Err(AuditError::BadRecord(
            "veredicto de correctness fuera de rango",
        ));
    }
    let mut sig = [0_u8; 64];
    sig.copy_from_slice(&off[98..162]);
    Ok(CorrectnessVerdict {
        trace_id,
        receipt_hash,
        accused_node_id,
        auditor_node_id,
        kind,
        overlap_mille,
        chunks_checked,
        ts_secs,
        sig,
    })
}

/// Identificador determinista de una traza `MCP` (`iter-79`).
///
/// Ata el `receipt_hash`, la raíz Merkle de chunks, la geometría, la política
/// de muestreo y el modelo. Rico, gateway y verificadores calculan el mismo id.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn correctness_trace_id(
    receipt_hash: &[u8; 32],
    trace_root: &[u8; 32],
    transcript_tokens: u64,
    chunk_tokens: u64,
    chunk_count: u32,
    calls: u16,
    top_k: u16,
    model_id: &str,
) -> [u8; 32] {
    let mut h = Hasher::new();
    h.update(CORRECTNESS_TRACE_DOMAIN);
    h.update(receipt_hash);
    h.update(trace_root);
    h.update(&transcript_tokens.to_le_bytes());
    h.update(&chunk_tokens.to_le_bytes());
    h.update(&chunk_count.to_le_bytes());
    h.update(&calls.to_le_bytes());
    h.update(&top_k.to_le_bytes());
    let model = model_id.as_bytes();
    let len = u16::try_from(model.len()).unwrap_or(u16::MAX);
    h.update(&len.to_le_bytes());
    h.update(model);
    *h.finalize().as_bytes()
}

/// Certificado agregado de correctness (`AUCC1`, `kind = 10`, `iter-79`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorrectnessCertificate {
    /// Hash de hoja RFC 6962 del receipt auditado.
    pub receipt_hash: [u8; 32],
    /// Raíz Merkle RFC 6962 de los chunks del transcript `prompt || output`.
    pub trace_root: [u8; 32],
    /// Tokens totales del transcript comprometido.
    pub transcript_tokens: u64,
    /// Tokens por chunk comprometido.
    pub chunk_tokens: u64,
    /// Número de chunks comprometidos.
    pub chunk_count: u32,
    /// Chunks muestreados por reto (`calls`).
    pub calls: u16,
    /// Entradas `TOPLOC` por chunk (`top_k`).
    pub top_k: u16,
    /// Identificador del modelo (mismo que el receipt).
    pub model_id: String,
    /// Nodo acusado (dueño del receipt).
    pub accused_node_id: u64,
    /// Marca temporal de creación del certificado (segundos UNIX).
    pub created_ts_secs: u64,
    /// Veredictos `Valid` de verificadores distintos.
    pub verdicts: Vec<CorrectnessVerdict>,
}

impl CorrectnessCertificate {
    /// `trace_id` canónico derivado de los campos del certificado.
    #[must_use]
    pub fn trace_id(&self) -> [u8; 32] {
        correctness_trace_id(
            &self.receipt_hash,
            &self.trace_root,
            self.transcript_tokens,
            self.chunk_tokens,
            self.chunk_count,
            self.calls,
            self.top_k,
            &self.model_id,
        )
    }

    /// Identificador estable del certificado: `BLAKE3(encode())` (anti-replay).
    #[must_use]
    pub fn certificate_id(&self) -> [u8; 32] {
        *blake3::hash(&self.encode()).as_bytes()
    }

    /// Número de chunks efectivamente muestreados (`calls.min(chunk_count)`).
    #[must_use]
    pub fn sample_size(&self) -> u16 {
        let n = u16::try_from(self.chunk_count).unwrap_or(u16::MAX);
        self.calls.min(n)
    }

    fn validate_geometry(&self) -> Result<(), AuditError> {
        let model = self.model_id.as_bytes();
        if model.is_empty()
            || model.len() > MAX_CORRECTNESS_MODEL_LEN
            || !model.iter().all(u8::is_ascii_graphic)
        {
            return Err(AuditError::BadRecord("AUCC1 model_id inválido"));
        }
        if self.chunk_tokens == 0 || self.chunk_tokens > MAX_CORRECTNESS_CHUNK_TOKENS {
            return Err(AuditError::BadRecord("AUCC1 chunk_tokens fuera de rango"));
        }
        if self.chunk_count == 0 {
            return Err(AuditError::BadRecord("AUCC1 sin chunks"));
        }
        if self.calls == 0 || self.calls > MAX_CORRECTNESS_CALLS {
            return Err(AuditError::BadRecord("AUCC1 calls fuera de rango"));
        }
        if self.top_k == 0 || self.top_k > MAX_CORRECTNESS_TOP_K {
            return Err(AuditError::BadRecord("AUCC1 top_k fuera de rango"));
        }
        if self.transcript_tokens == 0
            || u64::from(self.chunk_count) != self.transcript_tokens.div_ceil(self.chunk_tokens)
        {
            return Err(AuditError::BadRecord(
                "AUCC1 chunk_count no coincide con transcript_tokens",
            ));
        }
        Ok(())
    }

    /// Verifica el certificado contra claves de verificador registradas:
    /// `threshold.max(2)` verificadores distintos, todos `Valid`, misma traza,
    /// receipt, acusado y tamaño de muestra; firmas Ed25519 estrictas.
    ///
    /// # Errors
    /// [`AuditError::BadRecord`], [`AuditError::CertificateNotClean`],
    /// [`AuditError::DuplicateAuditor`], [`AuditError::UnknownAuditor`],
    /// [`AuditError::NotDisjoint`], [`AuditError::BadSignature`],
    /// [`AuditError::CertificateThreshold`].
    pub fn verify(
        &self,
        verifier_keys: &BTreeMap<u64, VerifyingKey>,
        threshold: usize,
    ) -> Result<usize, AuditError> {
        if self.verdicts.len() > 64 {
            return Err(AuditError::BadRecord("demasiados veredictos en AUCC1"));
        }
        self.validate_geometry()?;
        let needed = threshold.max(crate::audit::AUDIT_CERT_MIN_AUDITORS);
        let expected_trace = self.trace_id();
        let expected_chunks = self.sample_size();
        let mut seen = BTreeSet::new();
        for verdict in &self.verdicts {
            if verdict.kind != CorrectnessVerdictKind::Valid {
                return Err(AuditError::CertificateNotClean);
            }
            if verdict.trace_id != expected_trace
                || verdict.receipt_hash != self.receipt_hash
                || verdict.accused_node_id != self.accused_node_id
                || verdict.chunks_checked != expected_chunks
            {
                return Err(AuditError::BadRecord(
                    "veredicto de correctness no coincide con el certificado",
                ));
            }
            if !seen.insert(verdict.auditor_node_id) {
                return Err(AuditError::DuplicateAuditor(verdict.auditor_node_id));
            }
            let Some(vk) = verifier_keys.get(&verdict.auditor_node_id) else {
                return Err(AuditError::UnknownAuditor(verdict.auditor_node_id));
            };
            verdict.verify(vk)?;
        }
        if seen.len() < needed {
            return Err(AuditError::CertificateThreshold {
                needed,
                valid: seen.len(),
            });
        }
        Ok(seen.len())
    }

    /// Codifica `AUCC1` canónico:
    /// `[AUCC1][receipt 32][root 32][transcript 8][chunk_tokens 8][chunk_count 4]
    /// [calls 2][top_k 2][model_len 2][model][accused 8][ts 8][count 2][AUCV1 × n]`.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let n = self.verdicts.len().min(64);
        let count = u16::try_from(n).unwrap_or(u16::MAX);
        let model = self.model_id.as_bytes();
        let model = &model[..model.len().min(MAX_CORRECTNESS_MODEL_LEN)];
        let model_len = u16::try_from(model.len()).unwrap_or(0);
        let mut out = Vec::with_capacity(
            CERT_HEADER_BYTES + model.len() + CERT_TAIL_BYTES + n * VERDICT_BYTES,
        );
        out.extend_from_slice(CORRECTNESS_CERT_MAGIC);
        out.extend_from_slice(&self.receipt_hash);
        out.extend_from_slice(&self.trace_root);
        out.extend_from_slice(&self.transcript_tokens.to_le_bytes());
        out.extend_from_slice(&self.chunk_tokens.to_le_bytes());
        out.extend_from_slice(&self.chunk_count.to_le_bytes());
        out.extend_from_slice(&self.calls.to_le_bytes());
        out.extend_from_slice(&self.top_k.to_le_bytes());
        out.extend_from_slice(&model_len.to_le_bytes());
        out.extend_from_slice(model);
        out.extend_from_slice(&self.accused_node_id.to_le_bytes());
        out.extend_from_slice(&self.created_ts_secs.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        for verdict in self.verdicts.iter().take(n) {
            append_verdict(&mut out, verdict);
        }
        out
    }

    /// Decodifica estrictamente un `AUCC1` (sin bytes sobrantes).
    ///
    /// # Errors
    /// [`AuditError::BadRecord`] si magia, longitud, modelo, cuenta o
    /// geometría son inválidos.
    pub fn decode_strict(buf: &[u8]) -> Result<Self, AuditError> {
        if buf.len() > CORRECTNESS_CERT_MAX_BYTES {
            return Err(AuditError::BadRecord("AUCC1 excede el tamaño máximo"));
        }
        if buf.len() < CERT_HEADER_BYTES + CERT_TAIL_BYTES {
            return Err(AuditError::BadRecord("AUCC1 truncado"));
        }
        if &buf[..5] != CORRECTNESS_CERT_MAGIC {
            return Err(AuditError::BadRecord("magia != AUCC1"));
        }
        let mut receipt_hash = [0_u8; 32];
        receipt_hash.copy_from_slice(&buf[5..37]);
        let mut trace_root = [0_u8; 32];
        trace_root.copy_from_slice(&buf[37..69]);
        let transcript_tokens = le_u64(&buf[69..77])?;
        let chunk_tokens = le_u64(&buf[77..85])?;
        let chunk_count = u32::from_le_bytes(
            buf[85..89]
                .try_into()
                .map_err(|_| AuditError::BadRecord("AUCC1 chunk_count"))?,
        );
        let calls = u16::from_le_bytes(
            buf[89..91]
                .try_into()
                .map_err(|_| AuditError::BadRecord("AUCC1 calls"))?,
        );
        let top_k = u16::from_le_bytes(
            buf[91..93]
                .try_into()
                .map_err(|_| AuditError::BadRecord("AUCC1 top_k"))?,
        );
        let model_len = usize::from(u16::from_le_bytes(
            buf[93..95]
                .try_into()
                .map_err(|_| AuditError::BadRecord("AUCC1 model_len"))?,
        ));
        if model_len == 0 || model_len > MAX_CORRECTNESS_MODEL_LEN {
            return Err(AuditError::BadRecord("AUCC1 model_len fuera de rango"));
        }
        let tail_start = CERT_HEADER_BYTES + model_len;
        if buf.len() < tail_start + CERT_TAIL_BYTES {
            return Err(AuditError::BadRecord("AUCC1 truncado"));
        }
        let model_id = std::str::from_utf8(&buf[CERT_HEADER_BYTES..tail_start])
            .map_err(|_| AuditError::BadRecord("AUCC1 model_id no UTF-8"))?
            .to_owned();
        let accused_node_id = le_u64(&buf[tail_start..tail_start + 8])?;
        let created_ts_secs = le_u64(&buf[tail_start + 8..tail_start + 16])?;
        let count = usize::from(u16::from_le_bytes(
            buf[tail_start + 16..tail_start + 18]
                .try_into()
                .map_err(|_| AuditError::BadRecord("AUCC1 count"))?,
        ));
        if count == 0 || count > 64 {
            return Err(AuditError::BadRecord("AUCC1 count fuera de rango"));
        }
        let vstart = tail_start + CERT_TAIL_BYTES;
        let expected_len = vstart + count * VERDICT_BYTES;
        if buf.len() != expected_len {
            return Err(AuditError::BadRecord(
                "longitud AUCC1 no coincide con count",
            ));
        }
        let mut verdicts = Vec::with_capacity(count);
        for i in 0..count {
            let base = vstart + i * VERDICT_BYTES;
            verdicts.push(decode_verdict_fields(&buf[base..base + VERDICT_BYTES])?);
        }
        let cert = Self {
            receipt_hash,
            trace_root,
            transcript_tokens,
            chunk_tokens,
            chunk_count,
            calls,
            top_k,
            model_id,
            accused_node_id,
            created_ts_secs,
            verdicts,
        };
        cert.validate_geometry()?;
        Ok(cert)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Keys = (
        SigningKey,
        SigningKey,
        SigningKey,
        BTreeMap<u64, VerifyingKey>,
    );

    fn keys() -> Keys {
        let k2 = SigningKey::from_bytes(&[0xB2; 32]);
        let k3 = SigningKey::from_bytes(&[0xB3; 32]);
        let k4 = SigningKey::from_bytes(&[0xB4; 32]);
        let mut map = BTreeMap::new();
        map.insert(2_u64, k2.verifying_key());
        map.insert(3_u64, k3.verifying_key());
        map.insert(4_u64, k4.verifying_key());
        (k2, k3, k4, map)
    }

    fn signed_cert(ks: &Keys, n_verdicts: usize) -> (CorrectnessCertificate, [u8; 32], [u8; 32]) {
        let (k2, k3, k4, _) = ks;
        let receipt_hash = [0x11_u8; 32];
        let trace_root = [0x22_u8; 32];
        let model = "gpt-oss-20b";
        let tid = correctness_trace_id(&receipt_hash, &trace_root, 24, 8, 3, 2, 8, model);
        let signers = [(k2, 2_u64), (k3, 3_u64), (k4, 4_u64)];
        let mut verdicts = Vec::new();
        for (key, id) in signers.iter().take(n_verdicts) {
            verdicts.push(
                CorrectnessVerdict::sign(
                    tid,
                    receipt_hash,
                    1,
                    *id,
                    CorrectnessVerdictKind::Valid,
                    1_000,
                    2,
                    1_700_000_000,
                    key,
                )
                .expect("firma"),
            );
        }
        let cert = CorrectnessCertificate {
            receipt_hash,
            trace_root,
            transcript_tokens: 24,
            chunk_tokens: 8,
            chunk_count: 3,
            calls: 2,
            top_k: 8,
            model_id: model.into(),
            accused_node_id: 1,
            created_ts_secs: 1_700_000_000,
            verdicts,
        };
        (cert, tid, receipt_hash)
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn correctness_aucc1_umbral_firmas_y_codec_estricto() {
        let ks = keys();
        let (k2, k3, k4, map) = &ks;
        let (mut cert, tid, receipt_hash) = signed_cert(&ks, 3);
        assert_eq!(cert.trace_id(), tid);
        assert_eq!(cert.sample_size(), 2);
        assert_ne!(
            tid,
            correctness_trace_id(&receipt_hash, &cert.trace_root, 24, 8, 3, 2, 8, "otro")
        );
        assert_eq!(cert.verify(map, 2).expect("2-de-3"), 3);
        assert_eq!(cert.verify(map, 3).expect("3-de-3"), 3);
        cert.verdicts.pop();
        assert!(matches!(
            cert.verify(map, 3),
            Err(AuditError::CertificateThreshold {
                needed: 3,
                valid: 2
            })
        ));
        cert.verdicts.push(
            CorrectnessVerdict::sign(
                tid,
                receipt_hash,
                1,
                4,
                CorrectnessVerdictKind::Valid,
                1_000,
                2,
                1_700_000_000,
                k4,
            )
            .expect("v4"),
        );
        let bytes = cert.encode();
        let decoded = CorrectnessCertificate::decode_strict(&bytes).expect("decode AUCC1");
        assert_eq!(decoded, cert);
        assert_eq!(decoded.certificate_id(), cert.certificate_id());

        // Rechazos de verificación.
        let mut dup = cert.clone();
        dup.verdicts[2] = dup.verdicts[1].clone();
        assert!(matches!(
            dup.verify(map, 3),
            Err(AuditError::DuplicateAuditor(3))
        ));
        let mut unknown = cert.clone();
        unknown.verdicts[2] = CorrectnessVerdict::sign(
            tid,
            receipt_hash,
            1,
            9,
            CorrectnessVerdictKind::Valid,
            1_000,
            2,
            1_700_000_000,
            k4,
        )
        .expect("v9");
        assert!(matches!(
            unknown.verify(map, 3),
            Err(AuditError::UnknownAuditor(9))
        ));
        let mut dirty = cert.clone();
        dirty.verdicts[2] = CorrectnessVerdict::sign(
            tid,
            receipt_hash,
            1,
            4,
            CorrectnessVerdictKind::Mismatch,
            0,
            2,
            1_700_000_000,
            k4,
        )
        .expect("mismatch");
        assert!(matches!(
            dirty.verify(map, 3),
            Err(AuditError::CertificateNotClean)
        ));
        let mut bad_sig = cert.clone();
        bad_sig.verdicts[2].sig[0] ^= 1;
        assert!(matches!(
            bad_sig.verify(map, 3),
            Err(AuditError::BadSignature)
        ));
        let mut wrong_chunks = cert.clone();
        wrong_chunks.verdicts[2] = CorrectnessVerdict::sign(
            tid,
            receipt_hash,
            1,
            4,
            CorrectnessVerdictKind::Valid,
            1_000,
            1,
            1_700_000_000,
            k4,
        )
        .expect("chunks");
        assert!(matches!(
            wrong_chunks.verify(map, 3),
            Err(AuditError::BadRecord(_))
        ));
        let mut other_root = cert.clone();
        other_root.trace_root[0] ^= 1;
        assert!(matches!(
            other_root.verify(map, 3),
            Err(AuditError::BadRecord(_))
        ));
        let auto = CorrectnessVerdict::sign(
            tid,
            receipt_hash,
            4,
            4,
            CorrectnessVerdictKind::Valid,
            1_000,
            2,
            1_700_000_000,
            k4,
        );
        assert!(matches!(auto, Err(AuditError::NotDisjoint(4))));
        assert!(CorrectnessVerdict::sign(
            tid,
            receipt_hash,
            1,
            2,
            CorrectnessVerdictKind::Valid,
            1_001,
            2,
            1_700_000_000,
            k2
        )
        .is_err());

        // Codec estricto: magia, truncado, sobrantes, count, model_len, kind.
        let mut bad = bytes.clone();
        bad[0] = b'X';
        assert!(CorrectnessCertificate::decode_strict(&bad).is_err());
        assert!(CorrectnessCertificate::decode_strict(&bytes[..bytes.len() - 1]).is_err());
        let mut extra = bytes.clone();
        extra.push(0);
        assert!(CorrectnessCertificate::decode_strict(&extra).is_err());
        let tail = CERT_HEADER_BYTES + cert.model_id.len();
        let mut zero_count = bytes.clone();
        zero_count[tail + 16..tail + 18].copy_from_slice(&0_u16.to_le_bytes());
        assert!(CorrectnessCertificate::decode_strict(&zero_count).is_err());
        let mut bad_model_len = bytes.clone();
        bad_model_len[93..95].copy_from_slice(&0_u16.to_le_bytes());
        assert!(CorrectnessCertificate::decode_strict(&bad_model_len).is_err());
        let mut bad_kind = bytes;
        bad_kind[tail + CERT_TAIL_BYTES + 85] = 9;
        assert!(CorrectnessCertificate::decode_strict(&bad_kind).is_err());

        // Veredicto AUCV1: roundtrip, truncado y firma.
        let v = cert.verdicts[0].clone();
        let vbytes = v.encode_record();
        assert_eq!(
            CorrectnessVerdict::decode_record_strict(&vbytes).expect("AUCV1"),
            v
        );
        assert!(CorrectnessVerdict::decode_record_strict(&vbytes[..vbytes.len() - 1]).is_err());
        let mut bad_v = vbytes;
        bad_v[100] ^= 1;
        let decoded_bad = CorrectnessVerdict::decode_record_strict(&bad_v).expect("estructura");
        assert!(matches!(
            decoded_bad.verify(&k2.verifying_key()),
            Err(AuditError::BadSignature)
        ));
        let _ = k3;
    }
}
