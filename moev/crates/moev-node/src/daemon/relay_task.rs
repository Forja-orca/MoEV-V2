//! Capa Relay del demonio: verificación Ed25519 E2E y ventana anti-replay `u64`.

use super::config::{decode_hex_32, encode_hex};
use ed25519_dalek::{SigningKey, VerifyingKey};
use moev_relay::{sign_chunk_e2e, verify_and_admit_e2e, SlidingReplayWindowU64};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Chunk E2E firmado transportado sobre `KIND_RELAY_CHUNK`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignedRelayChunk {
    pub session_id: u128,
    pub sender_id: [u8; 8],
    pub sender_pubkey_hex: String,
    pub seq: u64,
    pub total: u64,
    pub data: Vec<u8>,
    pub sig_hex: String,
}

impl SignedRelayChunk {
    /// Construye y firma un chunk E2E para el demonio.
    #[must_use]
    pub fn sign(
        key: &SigningKey,
        session_id: u128,
        sender_id: [u8; 8],
        seq: u64,
        total: u64,
        data: Vec<u8>,
    ) -> Self {
        let sig = sign_chunk_e2e(key, session_id, &sender_id, seq, total, &data);
        Self {
            session_id,
            sender_id,
            sender_pubkey_hex: encode_hex(key.verifying_key().as_bytes()),
            seq,
            total,
            data,
            sig_hex: encode_hex(&sig),
        }
    }
}

/// Estado del validador relay del demonio.
#[derive(Debug, Default)]
pub struct DaemonRelay {
    windows: BTreeMap<[u8; 32], SlidingReplayWindowU64>,
    pub accepted: u64,
    pub rejected: u64,
}

impl DaemonRelay {
    /// Valida tamaño, índice, firma Ed25519 E2E y ventana anti-replay `u64`.
    ///
    /// # Errors
    /// Error textual si el chunk no supera las verificaciones.
    pub fn verify_and_admit(&mut self, chunk: &SignedRelayChunk) -> Result<(), String> {
        let pk = decode_hex_32(&chunk.sender_pubkey_hex)?;
        let vk = VerifyingKey::from_bytes(&pk).map_err(|_| "clave pública relay inválida")?;
        if chunk.sig_hex.len() != 128 {
            self.rejected = self.rejected.saturating_add(1);
            return Err("firma relay ≠ 128 hex".into());
        }
        let mut sig = [0_u8; 64];
        for (i, slot) in sig.iter_mut().enumerate() {
            let Ok(b) = u8::from_str_radix(&chunk.sig_hex[i * 2..i * 2 + 2], 16) else {
                self.rejected = self.rejected.saturating_add(1);
                return Err(format!("byte hex inválido en sig[{i}]"));
            };
            *slot = b;
        }
        let win = self.windows.entry(pk).or_default();
        match verify_and_admit_e2e(
            win,
            &vk,
            chunk.session_id,
            &chunk.sender_id,
            chunk.seq,
            chunk.total,
            &chunk.data,
            &sig,
        ) {
            Ok(()) => {
                self.accepted = self.accepted.saturating_add(1);
                Ok(())
            }
            Err(e) => {
                self.rejected = self.rejected.saturating_add(1);
                Err(e.to_string())
            }
        }
    }
}
