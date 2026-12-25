//! Ledger de sesión append-only (`MOEVLOG1` legado y `MOEVLOG2` tamper-proof).
//!
//! `MOEVLOG2` protege cada registro con raíz Merkle incremental RFC 6962-BLAKE3
//! + firma Ed25519 por registro + `.sl.hwm` anti-rollback (`iter-92`, `ADR-038`).
//!
//! - `MOEVLOG1`: `[len u32][crc32 u32][kind u8][payload]` — solo detecta
//!   corrupción accidental (disco, corte, bit-flip), NO manipulación adversaria.
//! - `MOEVLOG2`: cabecera `[MOEVLOG2][pubkey 32]`; cada registro
//!   `[len u32][kind u8][payload][merkle_root 32][sig 64]` (sin CRC-32),
//!   acompañado de `<log>.sl.hwm` (`SLHWM1`). Un atacante sin la clave privada
//!   del gateway no puede modificar, reordenar, borrar ni hacer rollback de
//!   ningún registro sin ser detectado al abrir o verificar.

#![allow(clippy::module_name_repetitions)]

use crate::error::CoreError;
use crate::transparency::{empty_root, leaf_hash, merkle_tree_hash, node_hash};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Cabecera mágica del formato legado CRC-32 (`MOEVLOG1`).
const MAGIC: &[u8; 8] = b"MOEVLOG1";
/// Cabecera mágica del formato tamper-proof firmado + Merkle (`MOEVLOG2`).
const MAGIC_V2: &[u8; 8] = b"MOEVLOG2";
/// Tamaño de la cabecera `MOEVLOG2`: magia (8) + pubkey Ed25519 (32).
const HEADER_V2_LEN: usize = 40;
/// Dominio para hojas Merkle RFC 6962 del `SessionLog`.
const SL_LEAF_DOMAIN: &[u8] = b"MOEV-SL-LEAF-1";
/// Dominio para firma Ed25519 de cada registro del `SessionLog`.
const SL_REC_DOMAIN: &[u8] = b"MOEV-SL-REC-1";
/// Magia del fichero externo anti-rollback `<log>.sl.hwm`.
const SL_HWM_MAGIC: &[u8; 6] = b"SLHWM1";
/// Dominio de firma del fichero externo anti-rollback `<log>.sl.hwm`.
const SL_HWM_DOMAIN: &[u8] = b"MOEV-SL-HWM-1";
/// Tamaño exacto de `SessionLogHwm`: magia 6 + count 8 + root 32 + pubkey 32 + sig 64.
pub const SL_HWM_BYTES: usize = 6 + 8 + 32 + 32 + 64;
/// Contador monótono para temporales únicos de `.sl.hwm`.
static SL_HWM_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Tipo de registro: receipt (`0`).
pub const KIND_RECEIPT: u8 = 0;
/// Tipo de registro: aporte/cuota (`1`).
pub const KIND_QUOTA_APORTE: u8 = 1;
/// Tipo de registro: consumo/stats/raíz (`2`).
pub const KIND_QUOTA_CONSUMO: u8 = 2;
/// Tipo de registro: liquidación de crédito de clúster (`ADR-023`, `iter-56c`).
pub const KIND_CLUSTER_CREDIT: u8 = 3;
/// Tipo de registro: evento/veredicto de auditoría (`AUDV1`, `iter-60`, `S-18`/`S-31`).
pub const KIND_AUDIT_EVENT: u8 = 4;
/// Tipo de registro: hoja del log de transparencia (`CTLF1`, `RFC-6962-BLAKE3`, `R-28`).
pub const KIND_TRANSPARENCY_LEAF: u8 = 5;
/// Tipo de registro: checkpoint firmado `SignedTreeHead` (`CTSH1`, `R-28`).
pub const KIND_TRANSPARENCY_STH: u8 = 6;
/// Tipo de registro: ronda verificada de beacon `drand` (`DRND1`, Paso 3).
pub const KIND_DRAND_BEACON: u8 = 7;
/// Tipo de registro: certificado agregado de verificación (`AUDC1`, `ADR-027`, `iter-76`).
pub const KIND_AUDIT_CERTIFICATE: u8 = 8;
/// Tipo de registro: liquidación de recompensa de auditoría (`AUPA1`, `ADR-027`, `iter-77`).
pub const KIND_AUDIT_PAYOUT: u8 = 9;
/// Tipo de registro: certificado agregado de correctness (`AUCC1`, `iter-79`).
pub const KIND_AUDIT_CORRECTNESS_CERTIFICATE: u8 = 10;
/// Tipo de registro: veredicto de correctness (`AUCV1`, `iter-79`).
pub const KIND_AUDIT_CORRECTNESS_VERDICT: u8 = 11;
/// Tipo de registro: compromiso de traza `MCP` (`AUCT1`, `iter-79`).
pub const KIND_AUDIT_TRACE: u8 = 12;
/// Tipo de registro: liquidación de recompensa de correctness (`AUPC1`, `iter-79`).
pub const KIND_AUDIT_CORRECTNESS_PAYOUT: u8 = 13;
/// Tipo de registro: slash de colateral de ganancias y bounties (`COLS1`, `iter-86`).
pub const KIND_COLLATERAL_SLASH: u8 = 14;
/// Tipo de registro: desafío de auditoría persistido (`AUCH1`, `iter-87`).
pub const KIND_AUDIT_CHALLENGE: u8 = 15;
/// Tipo de registro: reclamo firmado de delator (`DELA1`, `iter-92`, `MUT-E7`).
pub const KIND_DELATOR_CLAIM: u8 = 16;
/// Tipo de registro: retiro firmado de colateral/bounties (`COLW1`, `iter-93`, `MUT-E9`).
pub const KIND_COLLATERAL_WITHDRAWAL: u8 = 17;

/// Registro del ledger de sesión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogRecord {
    /// Tipo de registro (`0` = receipt, `1` = aporte/tokens, `2` = consumo/stats, `3` = `cluster_credit`, `4` = `audit_event`).
    pub kind: u8,
    /// Payload del registro.
    pub payload: Vec<u8>,
}

/// Estado criptográfico interno de un `SessionLog` en modo `MOEVLOG2`.
#[derive(Debug)]
struct SignedLogState {
    signing_key: SigningKey,
    /// Pila compacta RFC 6962 de subárboles de potencia de 2 (`(height, hash)`).
    peaks: Vec<(u32, [u8; 32])>,
    merkle_root: [u8; 32],
}

impl SignedLogState {
    fn new(signing_key: SigningKey) -> Self {
        Self {
            signing_key,
            peaks: Vec::new(),
            merkle_root: empty_root(),
        }
    }

    /// Añade un hash de hoja RFC 6962 en `O(log n)` amortizado y actualiza la raíz.
    fn push_leaf(&mut self, leaf: [u8; 32]) -> [u8; 32] {
        let mut cur = leaf;
        let mut h = 0_u32;
        while let Some(&(top_h, top_hash)) = self.peaks.last() {
            if top_h == h {
                self.peaks.pop();
                cur = node_hash(&top_hash, &cur);
                h += 1;
            } else {
                break;
            }
        }
        self.peaks.push((h, cur));
        // Plegar picos de derecha a izquierda produce exactamente `MTH(D[0:n])`
        // de RFC 6962 §2.1 (los picos corresponden a los bits `1` de `n`).
        let mut iter = self.peaks.iter().rev();
        let root = if let Some(&(_, last)) = iter.next() {
            iter.fold(last, |right, &(_, left)| node_hash(&left, &right))
        } else {
            empty_root()
        };
        self.merkle_root = root;
        root
    }
}

/// Marca alta externa anti-rollback para `SessionLog` `MOEVLOG2` (`<log>.sl.hwm`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionLogHwm {
    /// Número total de registros confirmados en disco.
    pub record_count: u64,
    /// Raíz Merkle RFC 6962-BLAKE3 de los `record_count` registros.
    pub merkle_root: [u8; 32],
    /// Clave pública Ed25519 del firmante del log.
    pub pubkey: [u8; 32],
    /// Firma Ed25519 estricta sobre `SL_HWM_DOMAIN || record_count || merkle_root || pubkey`.
    pub sig: [u8; 64],
}

impl SessionLogHwm {
    fn signing_bytes(record_count: u64, merkle_root: &[u8; 32], pubkey: &[u8; 32]) -> [u8; 85] {
        let mut msg = [0_u8; 13 + 8 + 32 + 32];
        msg[..13].copy_from_slice(SL_HWM_DOMAIN);
        msg[13..21].copy_from_slice(&record_count.to_le_bytes());
        msg[21..53].copy_from_slice(merkle_root);
        msg[53..85].copy_from_slice(pubkey);
        msg
    }

    /// Firma una marca alta `(record_count, merkle_root)`.
    #[must_use]
    pub fn sign(signing_key: &SigningKey, record_count: u64, merkle_root: [u8; 32]) -> Self {
        let pubkey = signing_key.verifying_key().to_bytes();
        let msg = Self::signing_bytes(record_count, &merkle_root, &pubkey);
        let sig = signing_key.sign(&msg).to_bytes();
        Self {
            record_count,
            merkle_root,
            pubkey,
            sig,
        }
    }

    /// Verifica la firma Ed25519 estricta y coincidencia de clave pública.
    ///
    /// # Errors
    /// Devuelve [`CoreError::Storage`] si la clave o firma no coinciden.
    pub fn verify(&self, expected_vk: &VerifyingKey) -> Result<(), CoreError> {
        if self.pubkey != expected_vk.to_bytes() {
            return Err(CoreError::Storage(
                "clave pública de .sl.hwm no coincide (tamper/clave distinta)".into(),
            ));
        }
        let msg = Self::signing_bytes(self.record_count, &self.merkle_root, &self.pubkey);
        let sig = Signature::from_bytes(&self.sig);
        expected_vk
            .verify_strict(&msg, &sig)
            .map_err(|_| CoreError::Storage("firma inválida en .sl.hwm (anti-rollback)".into()))
    }

    /// Codifica en exactamente [`SL_HWM_BYTES`] bytes (`142 B`).
    #[must_use]
    pub fn encode(&self) -> [u8; SL_HWM_BYTES] {
        let mut out = [0_u8; SL_HWM_BYTES];
        out[..6].copy_from_slice(SL_HWM_MAGIC);
        out[6..14].copy_from_slice(&self.record_count.to_le_bytes());
        out[14..46].copy_from_slice(&self.merkle_root);
        out[46..78].copy_from_slice(&self.pubkey);
        out[78..142].copy_from_slice(&self.sig);
        out
    }

    /// Decodifica estrictamente [`SL_HWM_BYTES`] bytes.
    ///
    /// # Errors
    /// Devuelve [`CoreError::Storage`] si la magia o longitud fallan.
    pub fn decode_strict(buf: &[u8]) -> Result<Self, CoreError> {
        if buf.len() != SL_HWM_BYTES || &buf[..6] != SL_HWM_MAGIC {
            return Err(CoreError::Storage("fichero .sl.hwm inválido".into()));
        }
        let record_count = u64::from_le_bytes(
            buf[6..14]
                .try_into()
                .map_err(|_| CoreError::Storage(".sl.hwm truncado".into()))?,
        );
        let mut merkle_root = [0_u8; 32];
        merkle_root.copy_from_slice(&buf[14..46]);
        let mut pubkey = [0_u8; 32];
        pubkey.copy_from_slice(&buf[46..78]);
        let mut sig = [0_u8; 64];
        sig.copy_from_slice(&buf[78..142]);
        Ok(Self {
            record_count,
            merkle_root,
            pubkey,
            sig,
        })
    }
}

/// Ruta del fichero externo anti-rollback para `SessionLog` (`<log>.sl.hwm`).
/// No colisiona con `<log>.hwm` de `TransparencyLog`.
#[must_use]
pub fn session_log_hwm_path(log_path: &Path) -> PathBuf {
    let mut os = log_path.as_os_str().to_os_string();
    os.push(".sl.hwm");
    PathBuf::from(os)
}

/// Escribe `<log>.sl.hwm` de forma atómica (`tmp` único + `sync_all` + `rename`).
///
/// # Errors
/// Devuelve [`CoreError::Storage`] en fallo de I/O.
pub fn write_session_hwm_atomic(path: &Path, hwm: &SessionLogHwm) -> Result<(), CoreError> {
    let seq = SL_HWM_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut tmp_os = path.as_os_str().to_os_string();
    tmp_os.push(format!(".tmp.{}.{seq}", std::process::id()));
    let tmp = PathBuf::from(tmp_os);
    let mut f = std::fs::File::create(&tmp).map_err(|e| CoreError::Storage(e.to_string()))?;
    if let Err(e) = f.write_all(&hwm.encode()).and_then(|()| f.sync_all()) {
        let _ = std::fs::remove_file(&tmp);
        return Err(CoreError::Storage(e.to_string()));
    }
    drop(f);
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        CoreError::Storage(format!("renombrar .sl.hwm: {e}"))
    })?;
    sync_parent_dir(path);
    Ok(())
}

/// Lee y verifica estrictamente `<log>.sl.hwm` contra `expected_vk`.
///
/// # Errors
/// Devuelve [`CoreError::Storage`] si falta, está corrupto o la firma falla.
pub fn read_session_hwm_strict(
    path: &Path,
    expected_vk: &VerifyingKey,
) -> Result<SessionLogHwm, CoreError> {
    let bytes = std::fs::read(path)
        .map_err(|e| CoreError::Storage(format!("leer .sl.hwm {}: {e}", path.display())))?;
    let hwm = SessionLogHwm::decode_strict(&bytes)?;
    hwm.verify(expected_vk)?;
    Ok(hwm)
}

/// Hash de hoja RFC 6962 para un registro de `SessionLog` `MOEVLOG2`.
fn session_record_leaf_hash(index: u64, kind: u8, payload: &[u8]) -> [u8; 32] {
    let len = u32::try_from(payload.len()).unwrap_or(u32::MAX);
    let mut buf = Vec::with_capacity(SL_LEAF_DOMAIN.len() + 8 + 1 + 4 + payload.len());
    buf.extend_from_slice(SL_LEAF_DOMAIN);
    buf.extend_from_slice(&index.to_le_bytes());
    buf.push(kind);
    buf.extend_from_slice(&len.to_le_bytes());
    buf.extend_from_slice(payload);
    leaf_hash(&buf)
}

/// Bytes firmados por el gateway para cada registro de `SessionLog` `MOEVLOG2`.
fn session_record_signing_bytes(
    index: u64,
    kind: u8,
    payload: &[u8],
    merkle_root: &[u8; 32],
) -> [u8; 86] {
    let payload_hash = blake3::hash(payload);
    let mut msg = [0_u8; 13 + 8 + 1 + 32 + 32];
    msg[..13].copy_from_slice(SL_REC_DOMAIN);
    msg[13..21].copy_from_slice(&index.to_le_bytes());
    msg[21] = kind;
    msg[22..54].copy_from_slice(payload_hash.as_bytes());
    msg[54..86].copy_from_slice(merkle_root);
    msg
}

/// Ledger de sesión.
#[derive(Debug)]
pub struct SessionLog {
    /// Ruta del fichero.
    path: PathBuf,
    /// Registros en memoria (índice de verificación).
    records: Vec<LogRecord>,
    /// Lock asesor exclusivo opcional (`<path>.lock`, `open_recover_exclusive`).
    lock_file: Option<std::fs::File>,
    /// Estado tamper-proof cuando el log usa `MOEVLOG2`.
    signed: Option<SignedLogState>,
}

#[cfg(all(unix, not(miri)))]
fn sync_parent_dir(path: &Path) {
    if let Some(parent) = path.parent() {
        let dir = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
        if let Ok(d) = std::fs::File::open(dir) {
            let _ = d.sync_all();
        }
    }
}

#[cfg(any(not(unix), miri))]
const fn sync_parent_dir(_path: &Path) {}

fn acquire_exclusive_lock(path: &Path) -> Result<std::fs::File, CoreError> {
    let mut lock_os = path.as_os_str().to_os_string();
    lock_os.push(".lock");
    let lock_path = PathBuf::from(lock_os);
    let f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(|e| CoreError::Storage(format!("lock ledger {}: {e}", lock_path.display())))?;
    f.try_lock().map_err(|e| {
        CoreError::Storage(format!(
            "ledger {} bloqueado por otro proceso: {e}",
            path.display()
        ))
    })?;
    Ok(f)
}

impl SessionLog {
    /// Crea (o trunca) un ledger con la cabecera mágica.
    ///
    /// # Errors
    /// Devuelve [`CoreError::Storage`] en fallo de I/O.
    pub fn create(path: &Path) -> Result<Self, CoreError> {
        let mut f = std::fs::File::create(path).map_err(|e| CoreError::Storage(e.to_string()))?;
        f.write_all(MAGIC)
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        f.sync_all()
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        sync_parent_dir(path);
        Ok(Self {
            path: path.to_path_buf(),
            records: Vec::new(),
            lock_file: None,
            signed: None,
        })
    }

    /// Crea un ledger `MOEVLOG2` tamper-proof con firma Ed25519 + Merkle
    /// incremental RFC 6962 + `.sl.hwm` inicial (`iter-92`, `ADR-038`).
    ///
    /// # Errors
    /// Devuelve [`CoreError::Storage`] en fallo de I/O.
    pub fn create_signed(path: &Path, signing_key: SigningKey) -> Result<Self, CoreError> {
        let mut f = std::fs::File::create(path).map_err(|e| CoreError::Storage(e.to_string()))?;
        let mut header = [0_u8; HEADER_V2_LEN];
        header[..8].copy_from_slice(MAGIC_V2);
        header[8..HEADER_V2_LEN].copy_from_slice(signing_key.verifying_key().as_bytes());
        f.write_all(&header)
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        f.sync_all()
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        sync_parent_dir(path);
        let hwm = SessionLogHwm::sign(&signing_key, 0, empty_root());
        write_session_hwm_atomic(&session_log_hwm_path(path), &hwm)?;
        Ok(Self {
            path: path.to_path_buf(),
            records: Vec::new(),
            lock_file: None,
            signed: Some(SignedLogState::new(signing_key)),
        })
    }

    /// Crea un ledger `MOEVLOG2` adquiriendo antes `<path>.lock` exclusivo.
    ///
    /// # Errors
    /// Devuelve [`CoreError::Storage`] si otro proceso retiene el lock o en fallo de I/O.
    pub fn create_signed_exclusive(
        path: &Path,
        signing_key: SigningKey,
    ) -> Result<Self, CoreError> {
        let lock = acquire_exclusive_lock(path)?;
        let mut log = match Self::create_signed(path, signing_key) {
            Ok(l) => l,
            Err(e) => {
                drop(lock);
                let mut lock_os = path.as_os_str().to_os_string();
                lock_os.push(".lock");
                let _ = std::fs::remove_file(PathBuf::from(lock_os));
                return Err(e);
            }
        };
        log.lock_file = Some(lock);
        Ok(log)
    }

    /// Verifica en modo solo lectura un ledger `MOEVLOG2` y su `.sl.hwm`
    /// usando solo la clave pública.
    ///
    /// # Errors
    /// Devuelve [`CoreError::Storage`] ante cualquier manipulación, clave
    /// incorrecta, fork o rollback.
    pub fn verify_signed(
        path: &Path,
        expected_vk: &VerifyingKey,
    ) -> Result<(Vec<LogRecord>, [u8; 32]), CoreError> {
        let buf = std::fs::read(path).map_err(|e| CoreError::Storage(e.to_string()))?;
        let (records, leaves, root) = parse_all_signed(&buf, expected_vk).map_err(|f| f.err)?;
        check_signed_hwm(path, expected_vk, &leaves, root)?;
        Ok((records, root))
    }

    /// Abre y verifica estrictamente un ledger `MOEVLOG2` junto con `.sl.hwm`.
    ///
    /// # Errors
    /// Devuelve [`CoreError::Storage`] ante manipulación, rollback o clave distinta.
    pub fn open_signed(path: &Path, signing_key: SigningKey) -> Result<Self, CoreError> {
        let vk = signing_key.verifying_key();
        let buf = std::fs::read(path).map_err(|e| CoreError::Storage(e.to_string()))?;
        let (records, leaves, root) = parse_all_signed(&buf, &vk).map_err(|f| f.err)?;
        check_signed_hwm(path, &vk, &leaves, root)?;
        let mut state = SignedLogState::new(signing_key);
        for lh in leaves {
            state.push_leaf(lh);
        }
        Ok(Self {
            path: path.to_path_buf(),
            records,
            lock_file: None,
            signed: Some(state),
        })
    }

    /// Abre un ledger `MOEVLOG2` tolerando SOLO una cola parcial al final si
    /// los registros íntegros ya cubren `.sl.hwm` y su raíz Merkle coincide.
    /// Cualquier mutación, firma inválida, mismatch de Merkle o rollback falla cerrado.
    ///
    /// # Errors
    /// Devuelve [`CoreError::Storage`] en manipulación, rollback o fallo de I/O.
    pub fn open_signed_recover(
        path: &Path,
        signing_key: SigningKey,
    ) -> Result<(Self, usize), CoreError> {
        let vk = signing_key.verifying_key();
        let buf = std::fs::read(path).map_err(|e| CoreError::Storage(e.to_string()))?;
        match parse_all_signed(&buf, &vk) {
            Ok((records, leaves, root)) => {
                check_signed_hwm(path, &vk, &leaves, root)?;
                let mut state = SignedLogState::new(signing_key);
                for lh in leaves {
                    state.push_leaf(lh);
                }
                Ok((
                    Self {
                        path: path.to_path_buf(),
                        records,
                        lock_file: None,
                        signed: Some(state),
                    },
                    0,
                ))
            }
            Err(fail) => {
                if fail.kind != ParseFailKind::TruncatedTail || fail.valid_end < HEADER_V2_LEN {
                    return Err(fail.err);
                }
                let root = merkle_tree_hash(&fail.leaves);
                check_signed_hwm(path, &vk, &fail.leaves, root)?;
                let f = std::fs::OpenOptions::new()
                    .write(true)
                    .open(path)
                    .map_err(|err| CoreError::Storage(err.to_string()))?;
                f.set_len(fail.valid_end as u64)
                    .map_err(|err| CoreError::Storage(err.to_string()))?;
                f.sync_all()
                    .map_err(|err| CoreError::Storage(err.to_string()))?;
                sync_parent_dir(path);
                let mut state = SignedLogState::new(signing_key);
                for lh in fail.leaves {
                    state.push_leaf(lh);
                }
                Ok((
                    Self {
                        path: path.to_path_buf(),
                        records: fail.records,
                        lock_file: None,
                        signed: Some(state),
                    },
                    buf.len() - fail.valid_end,
                ))
            }
        }
    }

    /// Como [`Self::open_signed_recover`], reteniendo `<path>.lock` exclusivo.
    ///
    /// # Errors
    /// Igual que [`Self::open_signed_recover`] o si otro proceso retiene el lock.
    pub fn open_signed_recover_exclusive(
        path: &Path,
        signing_key: SigningKey,
    ) -> Result<(Self, usize), CoreError> {
        let lock = acquire_exclusive_lock(path)?;
        let (mut log, removed) = Self::open_signed_recover(path, signing_key)?;
        log.lock_file = Some(lock);
        Ok((log, removed))
    }

    /// Devuelve `true` si el log está en modo `MOEVLOG2` tamper-proof.
    #[must_use]
    pub const fn is_tamper_proof(&self) -> bool {
        self.signed.is_some()
    }

    /// Raíz Merkle RFC 6962-BLAKE3 actual del log (`empty_root()` si es vacío o legado).
    #[must_use]
    pub fn merkle_root(&self) -> [u8; 32] {
        self.signed
            .as_ref()
            .map_or_else(empty_root, |s| s.merkle_root)
    }

    /// Crea un ledger adquiriendo antes `<path>.lock` exclusivo (para daemons y gateway).
    ///
    /// # Errors
    /// Devuelve [`CoreError::Storage`] si otro proceso ya retiene el lock o en fallo de I/O.
    pub fn create_exclusive(path: &Path) -> Result<Self, CoreError> {
        let lock = acquire_exclusive_lock(path)?;
        let mut log = match Self::create(path) {
            Ok(l) => l,
            Err(e) => {
                drop(lock);
                let mut lock_os = path.as_os_str().to_os_string();
                lock_os.push(".lock");
                let _ = std::fs::remove_file(PathBuf::from(lock_os));
                return Err(e);
            }
        };
        log.lock_file = Some(lock);
        Ok(log)
    }

    /// Abre y verifica un ledger existente (fail-closed estricto).
    ///
    /// # Errors
    /// Devuelve [`CoreError::Storage`] si la cabecera o la cadena fallan.
    pub fn open(path: &Path) -> Result<Self, CoreError> {
        let buf = std::fs::read(path).map_err(|e| CoreError::Storage(e.to_string()))?;
        let records = parse_all(&buf).map_err(|f| f.err)?;
        Ok(Self {
            path: path.to_path_buf(),
            records,
            lock_file: None,
            signed: None,
        })
    }

    /// Abre un ledger tolerando SOLO una cola de escritura parcial (torn
    /// write por corte de energía): si los últimos bytes son una cabecera
    /// incompleta o un registro cuyo payload no llegó a EOF, trunca el
    /// fichero al último registro completo y devuelve `(log, bytes_eliminados)`.
    /// Un CRC inválido o una cabecera mágica mala NO se recuperan (fail-closed):
    /// eso es corrupción, no una escritura a medias.
    ///
    /// # Errors
    /// Devuelve [`CoreError::Storage`] si la corrupción no es una cola parcial
    /// recuperable o si falla el truncado.
    pub fn open_recover(path: &Path) -> Result<(Self, usize), CoreError> {
        let buf = std::fs::read(path).map_err(|e| CoreError::Storage(e.to_string()))?;
        match parse_all(&buf) {
            Ok(records) => Ok((
                Self {
                    path: path.to_path_buf(),
                    records,
                    lock_file: None,
                    signed: None,
                },
                0,
            )),
            Err(fail) => {
                if fail.kind != ParseFailKind::TruncatedTail || fail.valid_end < MAGIC.len() {
                    return Err(fail.err);
                }
                let f = std::fs::OpenOptions::new()
                    .write(true)
                    .open(path)
                    .map_err(|err| CoreError::Storage(err.to_string()))?;
                f.set_len(fail.valid_end as u64)
                    .map_err(|err| CoreError::Storage(err.to_string()))?;
                f.sync_all()
                    .map_err(|err| CoreError::Storage(err.to_string()))?;
                sync_parent_dir(path);
                Ok((
                    Self {
                        path: path.to_path_buf(),
                        records: fail.records,
                        lock_file: None,
                        signed: None,
                    },
                    buf.len() - fail.valid_end,
                ))
            }
        }
    }

    /// Como [`Self::open_recover`], pero retiene `<path>.lock` exclusivo
    /// durante toda la vida del `SessionLog` (impide escritores concurrentes).
    ///
    /// # Errors
    /// Igual que [`Self::open_recover`] o si otro proceso retiene el lock.
    pub fn open_recover_exclusive(path: &Path) -> Result<(Self, usize), CoreError> {
        let lock = acquire_exclusive_lock(path)?;
        let (mut log, removed) = Self::open_recover(path)?;
        log.lock_file = Some(lock);
        Ok((log, removed))
    }

    /// Añade un registro y lo persiste de forma atómica (`iter-54a`): arma el
    /// frame `[len u32][crc32 u32][kind u8][payload]` en un único buffer, hace
    /// un solo `write_all` + `sync_all`, y revierte el tamaño con `set_len` si
    /// la escritura o el sync fallan (evita registros partidos a mitad de
    /// archivo en cortes de disco lleno).
    ///
    /// # Errors
    /// Devuelve [`CoreError::Storage`] en fallo de I/O.
    pub fn append(&mut self, kind: u8, payload: &[u8]) -> Result<(), CoreError> {
        let full_len = payload
            .len()
            .checked_add(1)
            .ok_or_else(|| CoreError::Storage("registro demasiado grande".into()))?;
        let len = u32::try_from(full_len)
            .map_err(|_| CoreError::Storage("registro demasiado grande".into()))?;
        let (frame, next_state) = if let Some(ref s) = self.signed {
            let frame_cap = full_len
                .checked_add(4 + 32 + 64)
                .ok_or_else(|| CoreError::Storage("registro demasiado grande".into()))?;
            let index = self.records.len() as u64;
            let leaf = session_record_leaf_hash(index, kind, payload);
            let mut next = SignedLogState {
                signing_key: s.signing_key.clone(),
                peaks: s.peaks.clone(),
                merkle_root: s.merkle_root,
            };
            let new_root = next.push_leaf(leaf);
            let msg = session_record_signing_bytes(index, kind, payload, &new_root);
            let sig = next.signing_key.sign(&msg).to_bytes();
            let mut frame = Vec::with_capacity(frame_cap);
            frame.extend_from_slice(&len.to_le_bytes());
            frame.push(kind);
            frame.extend_from_slice(payload);
            frame.extend_from_slice(&new_root);
            frame.extend_from_slice(&sig);
            (frame, Some(next))
        } else {
            let frame_cap = full_len
                .checked_add(8)
                .ok_or_else(|| CoreError::Storage("registro demasiado grande".into()))?;
            let mut frame = Vec::with_capacity(frame_cap);
            frame.extend_from_slice(&len.to_le_bytes());
            frame.extend_from_slice(&[0_u8; 4]);
            frame.push(kind);
            frame.extend_from_slice(payload);
            let crc = crc32(&frame[8..]);
            frame[4..8].copy_from_slice(&crc.to_le_bytes());
            (frame, None)
        };

        let mut f = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&self.path)
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let old_len = f
            .metadata()
            .map_err(|e| CoreError::Storage(e.to_string()))?
            .len();
        f.seek(SeekFrom::End(0))
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        if let Err(e) = f.write_all(&frame).and_then(|()| f.sync_all()) {
            let _ = f.set_len(old_len);
            let _ = f.sync_all();
            return Err(CoreError::Storage(e.to_string()));
        }
        if let Some(next) = next_state {
            let new_count = (self.records.len() + 1) as u64;
            let hwm = SessionLogHwm::sign(&next.signing_key, new_count, next.merkle_root);
            if let Err(e) = write_session_hwm_atomic(&session_log_hwm_path(&self.path), &hwm) {
                let _ = f.set_len(old_len);
                let _ = f.sync_all();
                return Err(e);
            }
            self.signed = Some(next);
        }
        self.records.push(LogRecord {
            kind,
            payload: payload.to_vec(),
        });
        Ok(())
    }

    /// Registros leídos.
    #[must_use]
    pub fn records(&self) -> &[LogRecord] {
        &self.records
    }

    /// Ruta del fichero.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParseFailKind {
    InvalidMagic,
    EmptyRecord,
    BadCrc,
    BadSignature,
    BadMerkle,
    TruncatedTail,
}

struct ParseFailure {
    kind: ParseFailKind,
    err: CoreError,
    valid_end: usize,
    records: Vec<LogRecord>,
    leaves: Vec<[u8; 32]>,
}

fn check_signed_hwm(
    log_path: &Path,
    expected_vk: &VerifyingKey,
    leaves: &[[u8; 32]],
    root: [u8; 32],
) -> Result<(), CoreError> {
    let hwm_path = session_log_hwm_path(log_path);
    if !hwm_path.exists() {
        return Err(CoreError::Storage(
            "rollback detectado: falta fichero externo .sl.hwm".into(),
        ));
    }
    let hwm = read_session_hwm_strict(&hwm_path, expected_vk)?;
    let count = leaves.len() as u64;
    if count < hwm.record_count {
        return Err(CoreError::Storage(format!(
            "rollback detectado: records={count} < .sl.hwm.record_count={}",
            hwm.record_count
        )));
    }
    let hwm_count_usize = usize::try_from(hwm.record_count)
        .map_err(|_| CoreError::Storage("rollback detectado: record_count inválido".into()))?;
    let prefix_root = merkle_tree_hash(&leaves[..hwm_count_usize]);
    if prefix_root != hwm.merkle_root {
        return Err(CoreError::Storage(
            "fork o manipulación detectada: raíz Merkle difiere de .sl.hwm".into(),
        ));
    }
    if count == hwm.record_count && root != hwm.merkle_root {
        return Err(CoreError::Storage(
            "fork o manipulación detectada: raíz final difiere de .sl.hwm".into(),
        ));
    }
    Ok(())
}

type ParsedSignedLog = (Vec<LogRecord>, Vec<[u8; 32]>, [u8; 32]);

/// Parsea y verifica criptográficamente todos los registros de un `MOEVLOG2`.
#[allow(clippy::too_many_lines)]
fn parse_all_signed(
    buf: &[u8],
    expected_vk: &VerifyingKey,
) -> Result<ParsedSignedLog, ParseFailure> {
    if buf.len() >= MAGIC.len() && &buf[..MAGIC.len()] == MAGIC {
        return Err(ParseFailure {
            kind: ParseFailKind::InvalidMagic,
            err: CoreError::Storage(
                "rollback o downgrade detectado: esperaba MOEVLOG2, encontró MOEVLOG1".into(),
            ),
            valid_end: 0,
            records: Vec::new(),
            leaves: Vec::new(),
        });
    }
    if buf.len() < HEADER_V2_LEN || &buf[..8] != MAGIC_V2 {
        return Err(ParseFailure {
            kind: ParseFailKind::InvalidMagic,
            err: CoreError::Storage("cabecera mágica MOEVLOG2 inválida".into()),
            valid_end: 0,
            records: Vec::new(),
            leaves: Vec::new(),
        });
    }
    if &buf[8..HEADER_V2_LEN] != expected_vk.as_bytes() {
        return Err(ParseFailure {
            kind: ParseFailKind::BadSignature,
            err: CoreError::Storage(
                "clave pública de cabecera MOEVLOG2 no coincide (tamper/clave distinta)".into(),
            ),
            valid_end: 0,
            records: Vec::new(),
            leaves: Vec::new(),
        });
    }
    let mut records = Vec::new();
    let mut leaves = Vec::new();
    let mut peaks: Vec<(u32, [u8; 32])> = Vec::new();
    let mut current_root = empty_root();
    let mut off = HEADER_V2_LEN;
    while off < buf.len() {
        if off + 4 > buf.len() {
            return Err(ParseFailure {
                kind: ParseFailKind::TruncatedTail,
                err: CoreError::Storage("cabecera truncada al final de MOEVLOG2".into()),
                valid_end: off,
                records,
                leaves,
            });
        }
        let len =
            u32::from_le_bytes(buf[off..off + 4].try_into().expect("ventana de 4 B")) as usize;
        if len == 0 {
            return Err(ParseFailure {
                kind: ParseFailKind::EmptyRecord,
                err: CoreError::Storage("registro vacío inválido en MOEVLOG2".into()),
                valid_end: off,
                records,
                leaves,
            });
        }
        let rest_needed = len.saturating_add(32 + 64);
        if rest_needed > buf.len() - off - 4 {
            return Err(ParseFailure {
                kind: ParseFailKind::TruncatedTail,
                err: CoreError::Storage("registro truncado en MOEVLOG2".into()),
                valid_end: off,
                records,
                leaves,
            });
        }
        let kind = buf[off + 4];
        let payload_end = off + 4 + len;
        let payload = &buf[off + 5..payload_end];
        let mut stored_root = [0_u8; 32];
        stored_root.copy_from_slice(&buf[payload_end..payload_end + 32]);
        let mut sig_bytes = [0_u8; 64];
        sig_bytes.copy_from_slice(&buf[payload_end + 32..payload_end + 96]);

        let index = records.len() as u64;
        let leaf = session_record_leaf_hash(index, kind, payload);
        let mut cur = leaf;
        let mut h = 0_u32;
        while let Some(&(top_h, top_hash)) = peaks.last() {
            if top_h == h {
                peaks.pop();
                cur = node_hash(&top_hash, &cur);
                h += 1;
            } else {
                break;
            }
        }
        peaks.push((h, cur));
        let mut it = peaks.iter().rev();
        let expected_root = if let Some(&(_, last)) = it.next() {
            it.fold(last, |right, &(_, left)| node_hash(&left, &right))
        } else {
            empty_root()
        };
        if stored_root != expected_root {
            return Err(ParseFailure {
                kind: ParseFailKind::BadMerkle,
                err: CoreError::Storage(
                    "raíz Merkle inválida en registro MOEVLOG2 (manipulación detectada)".into(),
                ),
                valid_end: off,
                records,
                leaves,
            });
        }
        let msg = session_record_signing_bytes(index, kind, payload, &expected_root);
        let sig = Signature::from_bytes(&sig_bytes);
        if expected_vk.verify_strict(&msg, &sig).is_err() {
            return Err(ParseFailure {
                kind: ParseFailKind::BadSignature,
                err: CoreError::Storage(
                    "firma Ed25519 inválida en registro MOEVLOG2 (manipulación detectada)".into(),
                ),
                valid_end: off,
                records,
                leaves,
            });
        }
        current_root = expected_root;
        leaves.push(leaf);
        records.push(LogRecord {
            kind,
            payload: payload.to_vec(),
        });
        off = payload_end + 96;
    }
    Ok((records, leaves, current_root))
}

/// Parsea todos los registros del buffer en una sola pasada. En error devuelve
/// el tipo estructurado (`ParseFailKind`), el offset del último registro
/// íntegro y los registros válidos ya leídos para que
/// [`SessionLog::open_recover`] trunque una cola parcial sin re-leer el fichero.
fn parse_all(buf: &[u8]) -> Result<Vec<LogRecord>, ParseFailure> {
    if buf.len() < MAGIC.len() || &buf[..MAGIC.len()] != MAGIC {
        return Err(ParseFailure {
            kind: ParseFailKind::InvalidMagic,
            err: CoreError::Storage("cabecera mágica inválida".into()),
            valid_end: 0,
            records: Vec::new(),
            leaves: Vec::new(),
        });
    }
    let mut records = Vec::new();
    let mut off = MAGIC.len();
    while off < buf.len() {
        if off + 8 > buf.len() {
            return Err(ParseFailure {
                kind: ParseFailKind::TruncatedTail,
                err: CoreError::Storage("cabecera truncada al final del log".into()),
                valid_end: off,
                records,
                leaves: Vec::new(),
            });
        }
        let len =
            u32::from_le_bytes(buf[off..off + 4].try_into().expect("ventana de 4 B")) as usize;
        let crc = u32::from_le_bytes(buf[off + 4..off + 8].try_into().expect("ventana de 4 B"));
        if len == 0 {
            return Err(ParseFailure {
                kind: ParseFailKind::EmptyRecord,
                err: CoreError::Storage("registro vacío inválido".into()),
                valid_end: off,
                records,
                leaves: Vec::new(),
            });
        }
        if len > buf.len() - off - 8 {
            return Err(ParseFailure {
                kind: ParseFailKind::TruncatedTail,
                err: CoreError::Storage("registro truncado".into()),
                valid_end: off,
                records,
                leaves: Vec::new(),
            });
        }
        let payload = &buf[off + 8..off + 8 + len];
        if crc32(payload) != crc {
            return Err(ParseFailure {
                kind: ParseFailKind::BadCrc,
                err: CoreError::Storage("crc inválido".into()),
                valid_end: off,
                records,
                leaves: Vec::new(),
            });
        }
        records.push(LogRecord {
            kind: payload.first().copied().unwrap_or(0),
            payload: payload[1..].to_vec(),
        });
        off += 8 + len;
    }
    Ok(records)
}

/// CRC-32 (IEEE 802.3) determinista acelerado con tabla de Sarwate (1988)
/// de 256 entradas (~8× más rápido que el bucle bit a bit, sin dependencias).
#[must_use]
pub fn crc32(data: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut t = [0_u32; 256];
        let mut i: usize = 0;
        let mut i_u32: u32 = 0;
        while i < 256 {
            let mut c = i_u32;
            let mut k = 0;
            while k < 8 {
                c = if c & 1 != 0 {
                    (c >> 1) ^ 0xEDB8_8320
                } else {
                    c >> 1
                };
                k += 1;
            }
            t[i] = c;
            i += 1;
            i_u32 += 1;
        }
        t
    };
    let mut crc = 0xFFFF_FFFF_u32;
    for &b in data {
        let idx = ((crc ^ u32::from(b)) & 0xFF) as usize;
        crc = (crc >> 8) ^ TABLE[idx];
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::{crc32, SessionLog};

    #[test]
    fn create_append_open_roundtrip() {
        let dir = std::env::temp_dir().join("moev-test-log");
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let path = dir.join("s.moevlog");
        let mut log = SessionLog::create(&path).expect("create");
        log.append(0, &[1, 2, 3]).expect("append");
        log.append(1, &[9; 40]).expect("append");
        let reopened = SessionLog::open(&path).expect("open");
        assert_eq!(reopened.records().len(), 2);
        assert_eq!(reopened.records()[0].payload, vec![1, 2, 3]);
        assert_eq!(reopened.records()[1].payload, vec![9; 40]);
    }

    #[test]
    fn crc_y_truncado() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        let dir = std::env::temp_dir().join("moev-test-log");
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let path = dir.join("t.moevlog");
        std::fs::write(&path, b"MOEVLOG1").expect("write");
        assert!(SessionLog::open(&path).is_ok());
        std::fs::write(&path, b"NOPE").expect("write");
        assert!(SessionLog::open(&path).is_err());
        // Cabecera parcial de 3 bytes tras MAGIC debe rechazarse (iter-48).
        std::fs::write(&path, b"MOEVLOG1\x01\x02\x03").expect("write");
        assert!(SessionLog::open(&path).is_err());
    }

    #[test]
    fn open_recover_trunca_solo_cola_parcial() {
        let dir = std::env::temp_dir().join(format!("moev-test-rec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let path = dir.join("r.moevlog");
        let mut log = SessionLog::create(&path).expect("create");
        log.append(1, b"uno").expect("append");
        log.append(2, b"dos").expect("append");
        let full = std::fs::read(&path).expect("read");
        // Simula corte de energía a mitad del último registro (quita 2 B).
        std::fs::write(&path, &full[..full.len() - 2]).expect("torn write");
        assert!(
            SessionLog::open(&path).is_err(),
            "estricto rechaza cola rota"
        );
        let (rec, removed) = SessionLog::open_recover(&path).expect("recupera cola parcial");
        assert_eq!(rec.records().len(), 1);
        assert_eq!(removed, 8 + 1 + 3 - 2);
        assert!(
            SessionLog::open(&path).is_ok(),
            "tras truncar vuelve a abrir"
        );
        // CRC inválido en un registro completo NO se recupera.
        let mut bytes = full;
        bytes[12] ^= 0xFF;
        std::fs::write(&path, &bytes).expect("write");
        assert!(SessionLog::open_recover(&path).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn append_frame_unico_layout_y_reapertura() {
        let dir = std::env::temp_dir().join(format!("moev-test-frame-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let path = dir.join("f.moevlog");
        let mut log = SessionLog::create(&path).expect("create");
        log.append(2, b"payload-atomico").expect("append");
        let bytes = std::fs::read(&path).expect("read");
        // MAGIC (8) + len (4) + crc (4) + kind (1) + payload (15) = 32 B.
        assert_eq!(bytes.len(), 8 + 4 + 4 + 1 + 15);
        assert_eq!(&bytes[..8], b"MOEVLOG1");
        assert_eq!(
            u32::from_le_bytes(bytes[8..12].try_into().expect("len")),
            16
        );
        assert_eq!(bytes[16], 2);
        assert_eq!(&bytes[17..], b"payload-atomico");
        assert_eq!(
            u32::from_le_bytes(bytes[12..16].try_into().expect("crc")),
            crc32(&bytes[16..])
        );
        assert_eq!(SessionLog::open(&path).expect("reopen").records().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_sessionlog_firma_valida_ok() {
        use ed25519_dalek::SigningKey;
        let dir = std::env::temp_dir().join(format!("moev-sl-ok-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let path = dir.join("signed.moevlog");
        let key = SigningKey::from_bytes(&[0x42_u8; 32]);
        let mut log = SessionLog::create_signed(&path, key.clone()).expect("create_signed");
        assert!(log.is_tamper_proof());
        log.append(1, b"aporte-100").expect("append 1");
        log.append(14, b"COLS1-payload").expect("append 2");
        let reopened = SessionLog::open_signed(&path, key.clone()).expect("open_signed");
        assert_eq!(reopened.records().len(), 2);
        assert_eq!(reopened.merkle_root(), log.merkle_root());
        let (recs, root) =
            SessionLog::verify_signed(&path, &key.verifying_key()).expect("verify_signed");
        assert_eq!(recs.len(), 2);
        assert_eq!(root, log.merkle_root());
        let wrong_key = SigningKey::from_bytes(&[0x99_u8; 32]);
        assert!(SessionLog::verify_signed(&path, &wrong_key.verifying_key()).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_sessionlog_modificar_registro_falla() {
        use ed25519_dalek::SigningKey;
        let dir = std::env::temp_dir().join(format!("moev-sl-tamper-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let path = dir.join("signed.moevlog");
        let key = SigningKey::from_bytes(&[0x51_u8; 32]);
        let mut log = SessionLog::create_signed(&path, key.clone()).expect("create_signed");
        log.append(1, b"aporte-inicial-de-prueba")
            .expect("append 1");
        log.append(14, b"COLS1-colateral-critico")
            .expect("append 2");
        let orig = std::fs::read(&path).expect("read");
        let n = if cfg!(miri) { 5_usize } else { 100_usize };
        let mut rejected = 0_usize;
        for i in 0..n {
            let mut mutated = orig.clone();
            let pos = i % mutated.len();
            mutated[pos] ^= 1_u8.wrapping_add(u8::try_from(i % 251).unwrap_or(1));
            std::fs::write(&path, &mutated).expect("write mutated");
            if SessionLog::open_signed(&path, key.clone()).is_err() {
                rejected += 1;
            }
        }
        assert_eq!(rejected, n, "100% de mutaciones deben rechazarse");
        std::fs::write(&path, &orig).expect("restore");
        assert!(SessionLog::open_signed(&path, key).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_sessionlog_rollback_falla() {
        use ed25519_dalek::SigningKey;
        let dir = std::env::temp_dir().join(format!("moev-sl-rb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let path = dir.join("signed.moevlog");
        let key = SigningKey::from_bytes(&[0x61_u8; 32]);
        let mut log = SessionLog::create_signed(&path, key.clone()).expect("create_signed");
        log.append(1, b"rec-0").expect("append 0");
        let snap_1 = std::fs::read(&path).expect("snap 1");
        log.append(14, b"rec-1-cols").expect("append 1");
        let full_2 = std::fs::read(&path).expect("full 2");
        let hwm_path = super::session_log_hwm_path(&path);
        let hwm_2 = std::fs::read(&hwm_path).expect("hwm 2");

        // 1) Restaurar snapshot previo manteniendo .sl.hwm → rollback rechazado.
        std::fs::write(&path, &snap_1).expect("write snap 1");
        assert!(SessionLog::open_signed(&path, key.clone()).is_err());
        assert!(SessionLog::open_signed_recover(&path, key.clone()).is_err());

        // 2) Truncar cola parcial sobre .sl.hwm → rechazado.
        std::fs::write(&path, &full_2[..full_2.len() - 5]).expect("write trunc");
        assert!(SessionLog::open_signed(&path, key.clone()).is_err());
        assert!(SessionLog::open_signed_recover(&path, key.clone()).is_err());

        // 3) Borrar .sl.hwm → rechazado.
        std::fs::write(&path, &full_2).expect("restore full");
        std::fs::remove_file(&hwm_path).expect("rm hwm");
        assert!(SessionLog::open_signed(&path, key.clone()).is_err());

        // 4) Mutar .sl.hwm → rechazado.
        let mut bad_hwm = hwm_2.clone();
        bad_hwm[hwm_2.len() - 1] ^= 0xFF;
        std::fs::write(&hwm_path, &bad_hwm).expect("bad hwm");
        assert!(SessionLog::open_signed(&path, key.clone()).is_err());

        // 5) Restaurar ambos y abrir con clave distinta → rechazado.
        std::fs::write(&hwm_path, &hwm_2).expect("restore hwm");
        let other = SigningKey::from_bytes(&[0x62_u8; 32]);
        assert!(SessionLog::open_signed(&path, other).is_err());
        assert!(SessionLog::open_signed(&path, key).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_sessionlog_merkle_chain_ok() {
        use ed25519_dalek::SigningKey;
        let dir = std::env::temp_dir().join(format!("moev-sl-mk-ok-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let path = dir.join("signed.moevlog");
        let key = SigningKey::from_bytes(&[0x71_u8; 32]);
        let mut log = SessionLog::create_signed(&path, key.clone()).expect("create_signed");
        let mut expected_leaves = Vec::new();
        let steps = if cfg!(miri) { 6_u64 } else { 20_u64 };
        for i in 0..steps {
            let payload = format!("registro-{i}");
            log.append(1, payload.as_bytes()).expect("append");
            expected_leaves.push(super::session_record_leaf_hash(i, 1, payload.as_bytes()));
            let ref_root = crate::transparency::merkle_tree_hash(&expected_leaves);
            assert_eq!(log.merkle_root(), ref_root, "mismatch en i={i}");
        }
        let reopened = SessionLog::open_signed(&path, key).expect("reopen");
        assert_eq!(
            reopened.merkle_root(),
            crate::transparency::merkle_tree_hash(&expected_leaves)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_sessionlog_merkle_chain_falla() {
        use ed25519_dalek::SigningKey;
        let dir = std::env::temp_dir().join(format!("moev-sl-mk-fail-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let path = dir.join("signed.moevlog");
        let key = SigningKey::from_bytes(&[0x81_u8; 32]);
        let mut log = SessionLog::create_signed(&path, key.clone()).expect("create_signed");
        log.append(1, b"primero").expect("r0");
        log.append(2, b"segundo").expect("r1");
        log.append(3, b"tercero").expect("r2");
        let raw = std::fs::read(&path).expect("read");
        // Calcular rangos exactos de los 3 frames en MOEVLOG2.
        let mut spans = Vec::new();
        let mut off = super::HEADER_V2_LEN;
        while off < raw.len() {
            let len = u32::from_le_bytes(raw[off..off + 4].try_into().expect("len")) as usize;
            let end = off + 4 + len + 96;
            spans.push(off..end);
            off = end;
        }
        assert_eq!(spans.len(), 3);

        // 1) Reordenar r0 y r1.
        let mut swapped = raw[..super::HEADER_V2_LEN].to_vec();
        swapped.extend_from_slice(&raw[spans[1].clone()]);
        swapped.extend_from_slice(&raw[spans[0].clone()]);
        swapped.extend_from_slice(&raw[spans[2].clone()]);
        std::fs::write(&path, &swapped).expect("write swapped");
        assert!(SessionLog::open_signed(&path, key.clone()).is_err());

        // 2) Borrar registro intermedio r1.
        let mut dropped = raw[..super::HEADER_V2_LEN].to_vec();
        dropped.extend_from_slice(&raw[spans[0].clone()]);
        dropped.extend_from_slice(&raw[spans[2].clone()]);
        std::fs::write(&path, &dropped).expect("write dropped");
        assert!(SessionLog::open_signed(&path, key.clone()).is_err());

        // 3) Mutar merkle_root almacenado en r1.
        let mut bad_root = raw.clone();
        let root_off = spans[1].end - 96;
        bad_root[root_off] ^= 0x01;
        std::fs::write(&path, &bad_root).expect("write bad_root");
        assert!(SessionLog::open_signed(&path, key.clone()).is_err());

        // 4) Downgrade a MOEVLOG1 rechazado con mensaje de rollback.
        std::fs::write(&path, b"MOEVLOG1").expect("write v1");
        let err = SessionLog::open_signed(&path, key).unwrap_err();
        assert!(err.to_string().contains("rollback"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
