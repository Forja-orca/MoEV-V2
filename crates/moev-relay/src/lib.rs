//! moev-relay — Nivel 1 de la red micro de validación: protocolo de
//! descubrimiento, relay y attestation.
//!
//! REGLA DEL NIVEL 1: el relay NO ejecuta inferencia — solo reenvía chunks
//! íntegros y adjunta la attestation del tramo (hash blake3 del payload).
//! El firmware ESP32 (firmware/esp32-relay) implementa ESTE MISMO protocolo
//! sobre ESP-NOW; la lógica es compartida por diseño (no_std-compatible:
//! sin std, sin allocations globales, serde con heapless es tarea del
//! firmware — aquí la referencia con serde define el formato canónico).

use blake3::Hasher;
use serde::{Deserialize, Serialize};

/// Versión del protocolo de relay (cambio incompatible = bump).
pub const PROTOCOL_VERSION: u16 = 1;

/// Tamaño máximo de chunk reenviable (el relay descarta más grandes).
pub const MAX_CHUNK: usize = 1024;

/// Mensajes del protocolo Nivel 1 (formato canónico compartido con el
/// firmware ESP32).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Msg {
    /// Descubrimiento: nodo anuncia id y capacidad (relay: solo reenvío).
    Discovery { node_id: [u8; 8], caps: u16, proto: u16 },
    /// Chunk de pipeline (prefill/KV): índice, total y bytes.
    Chunk { seq: u32, total: u32, data: Vec<u8> },
    /// Attestation del tramo: hash de lo reenviado + id del relay.
    Attestation { relay_id: [u8; 8], chunk_hash: [u8; 32] },
    /// Ack de entrega del nodo destino.
    Ack { seq: u32 },
}

/// Attestation del tramo: hash blake3 de (seq || total || data || relay_id).
/// El nodo destino la recalcula y compara — si no coincide, el tramo se
/// descarta (integridad end-to-end sin confiar en el relay).
#[must_use]
pub fn attestation(relay_id: &[u8; 8], seq: u32, total: u32, data: &[u8]) -> [u8; 32] {
    let mut h = Hasher::new();
    h.update(&seq.to_le_bytes());
    h.update(&total.to_le_bytes());
    h.update(data);
    h.update(relay_id);
    *h.finalize().as_bytes()
}

/// Error del relay (enum cerrado).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayError {
    /// El chunk excede MAX_CHUNK.
    ChunkTooLarge,
    /// La attestation no coincide con el payload reenviado.
    AttestationMismatch,
    /// Versión de protocolo no soportada.
    BadVersion,
}

impl core::fmt::Display for RelayError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            RelayError::ChunkTooLarge => write!(f, "chunk excede MAX_CHUNK"),
            RelayError::AttestationMismatch => write!(f, "attestation no coincide"),
            RelayError::BadVersion => write!(f, "versión de protocolo no soportada"),
        }
    }
}

/// Valida un chunk contra la attestation declarada (lógica compartida
/// Linux/ESP32). El relay la aplica ANTES de reenviar; el destino la
/// reaplica al recibir.
pub fn verify_chunk(
    relay_id: &[u8; 8],
    seq: u32,
    total: u32,
    data: &[u8],
    claimed: &[u8; 32],
) -> Result<(), RelayError> {
    if data.len() > MAX_CHUNK {
        return Err(RelayError::ChunkTooLarge);
    }
    let expect = attestation(relay_id, seq, total, data);
    if expect != *claimed {
        return Err(RelayError::AttestationMismatch);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attestation_detecta_mutacion() {
        let rid = [1u8; 8];
        let a = attestation(&rid, 0, 1, b"hola");
        assert!(verify_chunk(&rid, 0, 1, b"hola", &a).is_ok());
        assert_eq!(
            verify_chunk(&rid, 0, 1, b"holb", &a),
            Err(RelayError::AttestationMismatch)
        );
        assert_eq!(
            verify_chunk(&rid, 1, 1, b"hola", &a),
            Err(RelayError::AttestationMismatch)
        );
    }

    #[test]
    fn chunk_grande_rechazado() {
        let rid = [2u8; 8];
        let big = vec![0u8; MAX_CHUNK + 1];
        let a = attestation(&rid, 0, 1, &big);
        assert_eq!(verify_chunk(&rid, 0, 1, &big, &a), Err(RelayError::ChunkTooLarge));
    }
}
