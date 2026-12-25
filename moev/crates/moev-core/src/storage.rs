//! Ledger de sesión append-only con checksum CRC-32 por registro (Fase 1, §8.2 v1.1).
//!
//! Formato `MOEVLOG1`: `[len u32][crc32 u32][kind u8][payload]` por registro.
//! Distinción epistémica (cf. RFC 6962 / Trillian vs CRC-32): el CRC-32
//! detecta corrupción accidental (disco, corte, bit-flip), NO manipulación
//! adversaria; la resistencia a manipulación criptográfica vive en las firmas
//! Ed25519 + raíces Merkle BLAKE3 de los receipts (`receipt.rs` y
//! `moev-gateway::receipts`) y en el ledger firmado de `moev-agent::ledger`.

#![allow(clippy::module_name_repetitions)]

use crate::error::CoreError;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Cabecera mágica del formato.
const MAGIC: &[u8; 8] = b"MOEVLOG1";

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

/// Registro del ledger de sesión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogRecord {
    /// Tipo de registro (`0` = receipt, `1` = aporte/tokens, `2` = consumo/stats, `3` = `cluster_credit`, `4` = `audit_event`).
    pub kind: u8,
    /// Payload del registro.
    pub payload: Vec<u8>,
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
        })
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
    TruncatedTail,
}

struct ParseFailure {
    kind: ParseFailKind,
    err: CoreError,
    valid_end: usize,
    records: Vec<LogRecord>,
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
            });
        }
        if len > buf.len() - off - 8 {
            return Err(ParseFailure {
                kind: ParseFailKind::TruncatedTail,
                err: CoreError::Storage("registro truncado".into()),
                valid_end: off,
                records,
            });
        }
        let payload = &buf[off + 8..off + 8 + len];
        if crc32(payload) != crc {
            return Err(ParseFailure {
                kind: ParseFailKind::BadCrc,
                err: CoreError::Storage("crc inválido".into()),
                valid_end: off,
                records,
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
}
