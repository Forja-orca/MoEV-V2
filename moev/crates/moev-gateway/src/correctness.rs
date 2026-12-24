//! Cableado `MCP` → gateway (`iter-79`): traza comprometida `AUCT1`
//! (`SessionLog kind = 12`) y aperturas de la muestra determinista.
//!
//! El rico envía `POST /v1/audit/correctness/commit` con el `receipt_hash` de
//! un receipt propio, el modelo y la lista completa de `ChunkClaim` (`TOPLOC`
//! y ventana). El gateway **recalcula** la raíz Merkle RFC 6962 con
//! `TraceCommitment::from_claims` (no confía en una raíz opaca), valida la
//! geometría de chunks y deriva `trace_id` con
//! [`moev_core::correctness::correctness_trace_id`].
//!
//! Un verificador pide la muestra con `GET /v1/audit/correctness/sample/{id}`
//! (o `GET /v1/audit/correctness/work`): `calls` índices deterministas
//! (`select_chunks(root, receipt_hash, calls, chunk_count)`) con su apertura
//! RFC 6962 verificable. La muestra no la elige el rico.
//!
//! Límites: la lista de claims se acota a [`MAX_TRACE_CHUNKS`] y
//! [`MAX_TRACE_BLOB_BYTES`]; el registro persistido se revalida al cargar
//! (raíz, geometría, `trace_id`, digest `TOPLOC`).

use crate::receipts::{decode_hex, encode_hex};
use moev_core::audit::FraudWindow;
use moev_core::correctness::{
    correctness_trace_id, MAX_CORRECTNESS_CALLS, MAX_CORRECTNESS_CHUNK_TOKENS,
    MAX_CORRECTNESS_MODEL_LEN, MAX_CORRECTNESS_TOP_K,
};
use moev_core::toploc::{verify_toploc, TopLocEntry, TopLocProof, TopLocTolerance};
use moev_prefill::multicall::{
    open_chunks, select_chunks, ChunkClaim, ChunkOpening, TraceCommitment,
};
use serde::Deserialize;
use std::fmt;

/// Magia del registro de traza (`SessionLog kind = 12`).
pub const TRACE_MAGIC: &[u8; 5] = b"AUCT1";
/// Tope de chunks comprometidos por traza (`1024 × 4.000 = 4,1M tokens`).
pub const MAX_TRACE_CHUNKS: usize = 1024;
/// Tope de bytes del blob de claims (`2 MiB`).
pub const MAX_TRACE_BLOB_BYTES: usize = 2 * 1024 * 1024;
/// Tope de trazas retenidas por instancia (`DoS` de memoria/label).
pub const MAX_CORRECTNESS_TRACES: usize = 10_000;
/// Cabecera fija `AUCT1` antes del modelo.
const TRACE_HEADER_BYTES: usize = 5 + 32 + 32 + 8 + 8 + 8 + 8 + 4 + 2 + 2 + 2;
/// Cola fija `AUCT1` tras el modelo (created_ts 8 + blob_len 4).
const TRACE_TAIL_BYTES: usize = 8 + 4;
/// Tope de un registro `AUCT1` completo.
pub const MAX_TRACE_RECORD_BYTES: usize =
    TRACE_HEADER_BYTES + MAX_CORRECTNESS_MODEL_LEN + TRACE_TAIL_BYTES + MAX_TRACE_BLOB_BYTES;

/// Error de validación/codec de trazas `AUCT1`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceError(pub String);

impl fmt::Display for TraceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for TraceError {}

fn err(msg: impl Into<String>) -> TraceError {
    TraceError(msg.into())
}

/// Traza `MCP` comprometida y validada por el gateway.
#[derive(Debug, Clone)]
pub struct CorrectnessTrace {
    /// Identificador determinista (`correctness_trace_id`).
    pub trace_id: [u8; 32],
    /// Hash de hoja RFC 6962 del receipt auditado.
    pub receipt_hash: [u8; 32],
    /// `ts_secs` del receipt (ventana de fraude).
    pub receipt_ts_secs: u64,
    /// Nodo acusado (dueño del receipt).
    pub accused_node_id: u64,
    /// Tokens por chunk comprometido.
    pub chunk_tokens: u64,
    /// Chunks muestreados por reto (`calls`).
    pub calls: u16,
    /// Entradas `TOPLOC` por chunk (`top_k`).
    pub top_k: u16,
    /// Modelo del receipt.
    pub model_id: String,
    /// Marca de creación de la traza (segundos UNIX).
    pub created_ts_secs: u64,
    /// Compromiso Merkle recalculado por el gateway.
    pub commitment: TraceCommitment,
    /// Claims completos (necesarios para abrir la muestra).
    pub claims: Vec<ChunkClaim>,
}

impl CorrectnessTrace {
    /// Número de chunks efectivamente muestreados (`calls.min(chunk_count)`).
    #[must_use]
    pub fn sample_size(&self) -> u16 {
        let n = u16::try_from(self.commitment.chunk_count).unwrap_or(u16::MAX);
        self.calls.min(n)
    }

    /// Índices deterministas de la muestra (`select_chunks`).
    ///
    /// # Errors
    /// [`TraceError`] si el compromiso o la política no son válidos.
    pub fn sample_indices(&self) -> Result<Vec<u32>, TraceError> {
        select_chunks(
            &self.commitment.root,
            &self.receipt_hash,
            usize::from(self.calls),
            self.claims.len(),
        )
        .map_err(|e| err(format!("selección de muestra: {e}")))
    }

    /// Aperturas RFC 6962 verificables de la muestra determinista.
    ///
    /// # Errors
    /// [`TraceError`] si los claims no reconstruyen el compromiso.
    pub fn sample_openings(&self) -> Result<Vec<ChunkOpening>, TraceError> {
        let indices = self.sample_indices()?;
        open_chunks(&self.claims, &self.commitment, &indices)
            .map_err(|e| err(format!("apertura de muestra: {e}")))
    }

    /// Serializa `AUCT1` para el ledger (`SessionLog kind = 12`).
    #[must_use]
    pub fn to_record(&self) -> Vec<u8> {
        let model = self.model_id.as_bytes();
        let model = &model[..model.len().min(MAX_CORRECTNESS_MODEL_LEN)];
        let mut blob = Vec::new();
        for claim in &self.claims {
            append_claim(&mut blob, claim);
        }
        let mut out =
            Vec::with_capacity(TRACE_HEADER_BYTES + model.len() + TRACE_TAIL_BYTES + blob.len());
        out.extend_from_slice(TRACE_MAGIC);
        out.extend_from_slice(&self.trace_id);
        out.extend_from_slice(&self.receipt_hash);
        out.extend_from_slice(&self.receipt_ts_secs.to_le_bytes());
        out.extend_from_slice(&self.accused_node_id.to_le_bytes());
        out.extend_from_slice(&self.chunk_tokens.to_le_bytes());
        out.extend_from_slice(&self.commitment.transcript_tokens.to_le_bytes());
        out.extend_from_slice(&self.commitment.chunk_count.to_le_bytes());
        out.extend_from_slice(&self.calls.to_le_bytes());
        out.extend_from_slice(&self.top_k.to_le_bytes());
        out.extend_from_slice(&u16::try_from(model.len()).unwrap_or(0).to_le_bytes());
        out.extend_from_slice(model);
        out.extend_from_slice(&self.created_ts_secs.to_le_bytes());
        out.extend_from_slice(&u32::try_from(blob.len()).unwrap_or(u32::MAX).to_le_bytes());
        out.extend_from_slice(&blob);
        out
    }

    /// Decodifica y revalida estrictamente un `AUCT1`.
    ///
    /// # Errors
    /// [`TraceError`] si el formato, la geometría, el `trace_id` o la raíz no
    /// cuadran.
    pub fn from_record_strict(buf: &[u8]) -> Result<Self, TraceError> {
        if buf.len() > MAX_TRACE_RECORD_BYTES {
            return Err(err("AUCT1 excede el tamaño máximo"));
        }
        if buf.len() < TRACE_HEADER_BYTES + TRACE_TAIL_BYTES {
            return Err(err("AUCT1 truncado"));
        }
        if &buf[..5] != TRACE_MAGIC {
            return Err(err("magia != AUCT1"));
        }
        let mut trace_id = [0_u8; 32];
        trace_id.copy_from_slice(&buf[5..37]);
        let mut receipt_hash = [0_u8; 32];
        receipt_hash.copy_from_slice(&buf[37..69]);
        let receipt_ts_secs = le_u64(&buf[69..77])?;
        let accused_node_id = le_u64(&buf[77..85])?;
        let chunk_tokens = le_u64(&buf[85..93])?;
        let transcript_tokens = le_u64(&buf[93..101])?;
        let chunk_count = u32::from_le_bytes(
            buf[101..105]
                .try_into()
                .map_err(|_| err("AUCT1 chunk_count"))?,
        );
        let calls = u16::from_le_bytes(buf[105..107].try_into().map_err(|_| err("AUCT1 calls"))?);
        let top_k = u16::from_le_bytes(buf[107..109].try_into().map_err(|_| err("AUCT1 top_k"))?);
        let model_len = usize::from(u16::from_le_bytes(
            buf[109..111]
                .try_into()
                .map_err(|_| err("AUCT1 model_len"))?,
        ));
        if model_len == 0 || model_len > MAX_CORRECTNESS_MODEL_LEN {
            return Err(err("AUCT1 model_len fuera de rango"));
        }
        let tail_start = TRACE_HEADER_BYTES + model_len;
        if buf.len() < tail_start + TRACE_TAIL_BYTES {
            return Err(err("AUCT1 truncado"));
        }
        let model_id = std::str::from_utf8(&buf[TRACE_HEADER_BYTES..tail_start])
            .map_err(|_| err("AUCT1 model_id no UTF-8"))?
            .to_owned();
        let created_ts_secs = le_u64(&buf[tail_start..tail_start + 8])?;
        let blob_len = usize::try_from(u32::from_le_bytes(
            buf[tail_start + 8..tail_start + 12]
                .try_into()
                .map_err(|_| err("AUCT1 blob_len"))?,
        ))
        .map_err(|_| err("AUCT1 blob_len"))?;
        let blob_start = tail_start + TRACE_TAIL_BYTES;
        if blob_len > MAX_TRACE_BLOB_BYTES || buf.len() != blob_start + blob_len {
            return Err(err("AUCT1 longitud de blob inválida"));
        }
        let claims = parse_claims_blob(&buf[blob_start..], chunk_tokens, top_k)?;
        if claims.len() > MAX_TRACE_CHUNKS || u32::try_from(claims.len()).ok() != Some(chunk_count)
        {
            return Err(err("AUCT1 chunk_count no coincide con claims"));
        }
        validate_claim_layout(&claims, chunk_tokens, top_k)?;
        let commitment = TraceCommitment::from_claims(&claims, chunk_tokens)
            .map_err(|e| err(format!("AUCT1 compromiso inválido: {e}")))?;
        if commitment.transcript_tokens != transcript_tokens
            || commitment.chunk_count != chunk_count
        {
            return Err(err("AUCT1 geometría no coincide con la raíz"));
        }
        let expected_id = correctness_trace_id(
            &receipt_hash,
            &commitment.root,
            transcript_tokens,
            chunk_tokens,
            chunk_count,
            calls,
            top_k,
            &model_id,
        );
        if expected_id != trace_id {
            return Err(err("AUCT1 trace_id no coincide con el contenido"));
        }
        Ok(Self {
            trace_id,
            receipt_hash,
            receipt_ts_secs,
            accused_node_id,
            chunk_tokens,
            calls,
            top_k,
            model_id,
            created_ts_secs,
            commitment,
            claims,
        })
    }
}

fn le_u64(bytes: &[u8]) -> Result<u64, TraceError> {
    let arr: [u8; 8] = bytes.try_into().map_err(|_| err("AUCT1 truncado"))?;
    Ok(u64::from_le_bytes(arr))
}

fn append_claim(out: &mut Vec<u8>, claim: &ChunkClaim) {
    out.extend_from_slice(&claim.index.to_le_bytes());
    out.extend_from_slice(&claim.start.to_le_bytes());
    out.extend_from_slice(&claim.len.to_le_bytes());
    out.extend_from_slice(&claim.proof.dim.to_le_bytes());
    let n = u16::try_from(claim.proof.entries.len()).unwrap_or(u16::MAX);
    out.extend_from_slice(&n.to_le_bytes());
    for e in &claim.proof.entries {
        out.extend_from_slice(&e.index.to_le_bytes());
        out.push(e.sign);
        out.push(e.exp);
        out.push(e.mantissa_hi);
    }
    out.extend_from_slice(&claim.proof.digest);
}

fn parse_claims_blob(
    blob: &[u8],
    chunk_tokens: u64,
    top_k: u16,
) -> Result<Vec<ChunkClaim>, TraceError> {
    let mut claims = Vec::new();
    let mut off = 0_usize;
    while off < blob.len() {
        if claims.len() >= MAX_TRACE_CHUNKS {
            return Err(err("AUCT1 demasiados claims"));
        }
        if blob.len() - off < 4 + 8 + 8 + 4 + 2 + 32 {
            return Err(err("AUCT1 claim truncado"));
        }
        let index = u32::from_le_bytes(
            blob[off..off + 4]
                .try_into()
                .map_err(|_| err("AUCT1 claim index"))?,
        );
        off += 4;
        let start = le_u64(&blob[off..off + 8])?;
        off += 8;
        let len = le_u64(&blob[off..off + 8])?;
        off += 8;
        let dim = u32::from_le_bytes(
            blob[off..off + 4]
                .try_into()
                .map_err(|_| err("AUCT1 claim dim"))?,
        );
        off += 4;
        let n_entries = usize::from(u16::from_le_bytes(
            blob[off..off + 2]
                .try_into()
                .map_err(|_| err("AUCT1 claim entries"))?,
        ));
        off += 2;
        if n_entries == 0 || n_entries > usize::from(top_k) || n_entries > 256 {
            return Err(err("AUCT1 entries fuera de rango"));
        }
        let need = n_entries
            .checked_mul(7)
            .and_then(|v| v.checked_add(32))
            .ok_or_else(|| err("AUCT1 entries overflow"))?;
        if blob.len() - off < need {
            return Err(err("AUCT1 claim truncado"));
        }
        let mut entries = Vec::with_capacity(n_entries);
        for _ in 0..n_entries {
            let e_index = u32::from_le_bytes(
                blob[off..off + 4]
                    .try_into()
                    .map_err(|_| err("AUCT1 entry index"))?,
            );
            let sign = blob[off + 4];
            let exp = blob[off + 5];
            let mantissa_hi = blob[off + 6];
            off += 7;
            entries.push(TopLocEntry {
                index: e_index,
                sign,
                exp,
                mantissa_hi,
            });
        }
        let mut digest = [0_u8; 32];
        digest.copy_from_slice(&blob[off..off + 32]);
        off += 32;
        let proof = TopLocProof {
            dim,
            entries,
            digest,
        };
        if !verify_toploc(&proof, &proof, TopLocTolerance::default()).accepted {
            return Err(err("AUCT1 huella TOPLOC inválida"));
        }
        claims.push(ChunkClaim {
            index,
            start,
            len,
            proof,
        });
    }
    if claims.is_empty() {
        return Err(err("AUCT1 sin claims"));
    }
    if chunk_tokens == 0 || chunk_tokens > MAX_CORRECTNESS_CHUNK_TOKENS {
        return Err(err("AUCT1 chunk_tokens fuera de rango"));
    }
    Ok(claims)
}

fn validate_claim_layout(
    claims: &[ChunkClaim],
    chunk_tokens: u64,
    top_k: u16,
) -> Result<(), TraceError> {
    if claims.is_empty() || claims.len() > MAX_TRACE_CHUNKS {
        return Err(err("número de claims fuera de rango"));
    }
    if chunk_tokens == 0 || chunk_tokens > MAX_CORRECTNESS_CHUNK_TOKENS {
        return Err(err("chunk_tokens fuera de rango"));
    }
    if top_k == 0 || top_k > MAX_CORRECTNESS_TOP_K {
        return Err(err("top_k fuera de rango"));
    }
    let last = claims.len() - 1;
    for (pos, claim) in claims.iter().enumerate() {
        if usize::try_from(claim.index).ok() != Some(pos) {
            return Err(err("índices de chunk no consecutivos"));
        }
        let expected_start = u64::try_from(pos)
            .map_err(|_| err("índice de chunk"))?
            .checked_mul(chunk_tokens)
            .ok_or_else(|| err("start de chunk desbordado"))?;
        if claim.start != expected_start {
            return Err(err("start de chunk no coincide con la geometría"));
        }
        if pos < last {
            if claim.len != chunk_tokens {
                return Err(err("chunk no final con len != chunk_tokens"));
            }
        } else if claim.len == 0 || claim.len > chunk_tokens {
            return Err(err("len del último chunk fuera de 1..=chunk_tokens"));
        }
        if claim.proof.entries.is_empty() || claim.proof.entries.len() > usize::from(top_k) {
            return Err(err("entradas TOPLOC fuera de 1..=top_k"));
        }
        if !verify_toploc(&claim.proof, &claim.proof, TopLocTolerance::default()).accepted {
            return Err(err("huella TOPLOC inválida"));
        }
    }
    Ok(())
}

/// Petición de `POST /v1/audit/correctness/commit`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TraceCommitReq {
    /// Hash de hoja RFC 6962 del receipt auditado.
    pub receipt_hash_hex: String,
    /// Modelo del receipt (debe coincidir).
    pub model_id: String,
    /// Tokens por chunk comprometido.
    pub chunk_tokens: u64,
    /// Chunks muestreados por reto (`1..=64`).
    pub calls: u16,
    /// Entradas `TOPLOC` por chunk (`1..=256`).
    pub top_k: u16,
    /// Claims completos en orden (`index = 0..chunk_count`).
    pub claims: Vec<TraceClaimJson>,
}

/// Claim `TOPLOC` en JSON.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TraceClaimJson {
    /// Índice consecutivo del chunk.
    pub index: u32,
    /// Offset global del primer token.
    pub start: u64,
    /// Tokens del chunk.
    pub len: u64,
    /// Dimensión de las activaciones.
    pub dim: u32,
    /// Entradas top-k (`1..=top_k`).
    pub entries: Vec<TraceEntryJson>,
    /// Digest `TOPLOC` (64 hex minúsculas).
    pub digest_hex: String,
}

/// Entrada top-k en JSON.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TraceEntryJson {
    /// Índice original de la activación.
    pub index: u32,
    /// Signo (`0`/`1`).
    pub sign: u8,
    /// Exponente IEEE-754 sesgado.
    pub exp: u8,
    /// 8 bits altos de mantisa.
    pub mantissa_hi: u8,
}

/// Valida la petición de commit contra el receipt y construye la traza.
///
/// # Errors
/// [`TraceError`] si el modelo no coincide, el receipt está fuera de la
/// ventana de 24 h, la geometría/`TOPLOC` son inválidos o el blob excede
/// [`MAX_TRACE_BLOB_BYTES`].
pub fn trace_from_commit(
    req: &TraceCommitReq,
    receipt_hash: [u8; 32],
    receipt_model: &str,
    receipt_ts_secs: u64,
    accused_node_id: u64,
    now_ts_secs: u64,
) -> Result<CorrectnessTrace, TraceError> {
    if req.model_id.is_empty()
        || req.model_id.len() > MAX_CORRECTNESS_MODEL_LEN
        || !req.model_id.bytes().all(|b| b.is_ascii_graphic())
    {
        return Err(err("model_id inválido (1..=64 ASCII imprimible)"));
    }
    if req.model_id != receipt_model {
        return Err(err("model_id no coincide con el receipt"));
    }
    if !FraudWindow::can_challenge(receipt_ts_secs, now_ts_secs) {
        return Err(err("receipt fuera de la ventana de fraude de 24 h"));
    }
    if req.calls == 0 || req.calls > MAX_CORRECTNESS_CALLS {
        return Err(err("calls debe estar en 1..=64"));
    }
    if req.top_k == 0 || req.top_k > MAX_CORRECTNESS_TOP_K {
        return Err(err("top_k debe estar en 1..=256"));
    }
    if req.chunk_tokens == 0 || req.chunk_tokens > MAX_CORRECTNESS_CHUNK_TOKENS {
        return Err(err("chunk_tokens debe estar en 1..=32768"));
    }
    if req.claims.is_empty() || req.claims.len() > MAX_TRACE_CHUNKS {
        return Err(err("claims debe tener 1..=1024 chunks"));
    }
    let mut claims = Vec::with_capacity(req.claims.len());
    for claim in &req.claims {
        let digest = decode_hex::<32>(&claim.digest_hex)
            .ok_or_else(|| err("digest_hex inválido (64 hex minúsculas)"))?;
        let entries: Vec<TopLocEntry> = claim
            .entries
            .iter()
            .map(|e| TopLocEntry {
                index: e.index,
                sign: e.sign,
                exp: e.exp,
                mantissa_hi: e.mantissa_hi,
            })
            .collect();
        let proof = TopLocProof {
            dim: claim.dim,
            entries,
            digest,
        };
        claims.push(ChunkClaim {
            index: claim.index,
            start: claim.start,
            len: claim.len,
            proof,
        });
    }
    validate_claim_layout(&claims, req.chunk_tokens, req.top_k)?;
    let blob_size: usize = claims
        .iter()
        .map(|c| 4 + 8 + 8 + 4 + 2 + c.proof.entries.len() * 7 + 32)
        .sum();
    if blob_size > MAX_TRACE_BLOB_BYTES {
        return Err(err("blob de claims excede 2 MiB"));
    }
    let commitment = TraceCommitment::from_claims(&claims, req.chunk_tokens)
        .map_err(|e| err(format!("compromiso inválido: {e}")))?;
    let chunk_count = u32::try_from(claims.len()).map_err(|_| err("demasiados chunks"))?;
    if u64::from(chunk_count) != commitment.transcript_tokens.div_ceil(req.chunk_tokens) {
        return Err(err("geometría de transcript incoherente"));
    }
    let trace_id = correctness_trace_id(
        &receipt_hash,
        &commitment.root,
        commitment.transcript_tokens,
        req.chunk_tokens,
        chunk_count,
        req.calls,
        req.top_k,
        &req.model_id,
    );
    Ok(CorrectnessTrace {
        trace_id,
        receipt_hash,
        receipt_ts_secs,
        accused_node_id,
        chunk_tokens: req.chunk_tokens,
        calls: req.calls,
        top_k: req.top_k,
        model_id: req.model_id.clone(),
        created_ts_secs: now_ts_secs,
        commitment,
        claims,
    })
}

/// JSON de una apertura de chunk (claim + ruta RFC 6962).
#[must_use]
pub fn opening_to_json(opening: &ChunkOpening) -> serde_json::Value {
    let entries: Vec<serde_json::Value> = opening
        .claim
        .proof
        .entries
        .iter()
        .map(|e| {
            serde_json::json!({
                "index": e.index,
                "sign": e.sign,
                "exp": e.exp,
                "mantissa_hi": e.mantissa_hi,
            })
        })
        .collect();
    let audit_path: Vec<String> = opening.audit_path.iter().map(|h| encode_hex(h)).collect();
    serde_json::json!({
        "index": opening.claim.index,
        "start": opening.claim.start,
        "len": opening.claim.len,
        "dim": opening.claim.proof.dim,
        "entries": entries,
        "digest_hex": encode_hex(&opening.claim.proof.digest),
        "leaf_hash_hex": encode_hex(&opening.claim.leaf_hash()),
        "audit_path": audit_path,
    })
}
