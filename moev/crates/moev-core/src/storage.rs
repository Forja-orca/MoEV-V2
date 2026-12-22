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
use std::io::Write;
use std::path::{Path, PathBuf};

/// Cabecera mágica del formato.
const MAGIC: &[u8; 8] = b"MOEVLOG1";

/// Registro del ledger de sesión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogRecord {
    /// Tipo de registro (0 = receipt, 1 = tokens, 2 = stats).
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
        Ok(Self {
            path: path.to_path_buf(),
            records: Vec::new(),
        })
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
                Ok((
                    Self {
                        path: path.to_path_buf(),
                        records: fail.records,
                    },
                    buf.len() - fail.valid_end,
                ))
            }
        }
    }

    /// Añade un registro y lo persiste (append + crc).
    ///
    /// # Errors
    /// Devuelve [`CoreError::Storage`] en fallo de I/O.
    pub fn append(&mut self, kind: u8, payload: &[u8]) -> Result<(), CoreError> {
        let mut full = Vec::with_capacity(payload.len() + 1);
        full.push(kind);
        full.extend_from_slice(payload);
        let len = u32::try_from(full.len())
            .map_err(|_| CoreError::Storage("registro demasiado grande".into()))?;
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&self.path)
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        f.write_all(&len.to_le_bytes())
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        f.write_all(&crc32(&full).to_le_bytes())
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        f.write_all(&full)
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        f.sync_all()
            .map_err(|e| CoreError::Storage(e.to_string()))?;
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
}
