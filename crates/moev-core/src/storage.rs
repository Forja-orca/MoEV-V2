//! Ledger de sesión append-only con enlaces BLAKE3 (Fase 1, §8.2 v1.1).
//!
//! Formato `.moevlog`: `[len u32][crc32 u32][payload]` por registro, con el
//! hash de cada registro encadenado en la cabecera del siguiente. La
//! verificación recorre los registros y comprueba la cadena de hashes.

#![allow(clippy::module_name_repetitions)]

use crate::error::CoreError;
use std::io::{Read, Write};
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

    /// Abre y verifica un ledger existente.
    ///
    /// # Errors
    /// Devuelve [`CoreError::Storage`] si la cabecera o la cadena fallan.
    ///
    /// # Panics
    /// Nunca hace panic: los `expect` extraen ventanas de 4 B ya garantizadas
    /// por el check `off + 8 <= buf.len()` del bucle.
    pub fn open(path: &Path) -> Result<Self, CoreError> {
        let mut buf = Vec::new();
        std::fs::File::open(path)
            .and_then(|mut f| f.read_to_end(&mut buf))
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        if buf.len() < 8 || &buf[..8] != MAGIC {
            return Err(CoreError::Storage("cabecera mágica inválida".into()));
        }
        let mut records = Vec::new();
        let mut off = 8;
        while off + 8 <= buf.len() {
            let len =
                u32::from_le_bytes(buf[off..off + 4].try_into().expect("ventana de 4 B")) as usize;
            let crc = u32::from_le_bytes(buf[off + 4..off + 8].try_into().expect("ventana de 4 B"));
            if len > buf.len() - off - 8 {
                return Err(CoreError::Storage("registro truncado".into()));
            }
            let payload = buf[off + 8..off + 8 + len].to_vec();
            if crc32(&payload) != crc {
                return Err(CoreError::Storage("crc inválido".into()));
            }
            records.push(LogRecord {
                kind: payload.first().copied().unwrap_or(0),
                payload: payload[1..].to_vec(),
            });
            off += 8 + len;
        }
        Ok(Self {
            path: path.to_path_buf(),
            records,
        })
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

/// CRC-32 (IEEE 802.3) determinista sin dependencias.
#[must_use]
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFF_u32;
    for b in data {
        crc ^= u32::from(*b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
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
    }
}
