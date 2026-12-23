//! Capa Relay del demonio: verificación Ed25519 E2E y ventana anti-replay `u64`.

use super::config::{decode_hex_32, decode_hex_64, encode_hex};
use ed25519_dalek::{SigningKey, VerifyingKey};
use moev_net::quic_config::peer_id_from_pk;
use moev_relay::{sign_chunk_e2e, verify_and_admit_e2e, SlidingReplayWindowU64};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};

/// Tope de ventanas `(peer_id, session_id)` retenidas en memoria (anti-OOM).
const MAX_RELAY_WINDOWS: usize = 1_024;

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
    windows: BTreeMap<([u8; 32], u128), SlidingReplayWindowU64>,
    order: VecDeque<([u8; 32], u128)>,
    pub accepted: u64,
    pub rejected: u64,
}

impl DaemonRelay {
    /// Valida tamaño, índice, vínculo opcional al `peer_id` mTLS autenticado,
    /// firma Ed25519 E2E y ventana anti-replay `(peer_id, session_id)` acotada.
    ///
    /// # Errors
    /// Error textual si el chunk no supera las verificaciones.
    pub fn verify_and_admit_from_peer(
        &mut self,
        authenticated_peer_id: Option<[u8; 32]>,
        chunk: &SignedRelayChunk,
    ) -> Result<(), String> {
        let pk = match decode_hex_32(&chunk.sender_pubkey_hex) {
            Ok(p) => p,
            Err(e) => {
                self.rejected = self.rejected.saturating_add(1);
                return Err(e);
            }
        };
        let derived_peer_id = peer_id_from_pk(&pk);
        if let Some(expected) = authenticated_peer_id {
            if derived_peer_id != expected {
                self.rejected = self.rejected.saturating_add(1);
                return Err("sender_pubkey no coincide con peer_id QUIC mTLS".into());
            }
        }
        let Ok(vk) = VerifyingKey::from_bytes(&pk) else {
            self.rejected = self.rejected.saturating_add(1);
            return Err("clave pública relay inválida".into());
        };
        let sig = match decode_hex_64(&chunk.sig_hex) {
            Ok(s) => s,
            Err(e) => {
                self.rejected = self.rejected.saturating_add(1);
                return Err(e);
            }
        };
        let key = (derived_peer_id, chunk.session_id);
        let res = if let Some(win) = self.windows.get_mut(&key) {
            verify_and_admit_e2e(
                win,
                &vk,
                chunk.session_id,
                &chunk.sender_id,
                chunk.seq,
                chunk.total,
                &chunk.data,
                &sig,
            )
        } else {
            // iter-71 (P1): verificar firma/límites en una ventana temporal antes
            // de insertar o expulsar ventanas FIFO legítimas de `self.windows`.
            let mut probe = SlidingReplayWindowU64::default();
            let check = verify_and_admit_e2e(
                &mut probe,
                &vk,
                chunk.session_id,
                &chunk.sender_id,
                chunk.seq,
                chunk.total,
                &chunk.data,
                &sig,
            );
            if check.is_ok() {
                if self.windows.len() >= MAX_RELAY_WINDOWS {
                    if let Some(oldest) = self.order.pop_front() {
                        self.windows.remove(&oldest);
                    }
                }
                self.order.push_back(key);
                self.windows.insert(key, probe);
            }
            check
        };
        match res {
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

    /// Compatibilidad para pruebas unitarias locales sin socket QUIC.
    ///
    /// # Errors
    /// Igual que [`Self::verify_and_admit_from_peer`].
    pub fn verify_and_admit(&mut self, chunk: &SignedRelayChunk) -> Result<(), String> {
        self.verify_and_admit_from_peer(None, chunk)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_invalidos_no_expulsan_ventanas_legitimas() {
        let sk_good = SigningKey::from_bytes(&[7_u8; 32]);
        let sk_bad = SigningKey::from_bytes(&[9_u8; 32]);
        let peer_good = peer_id_from_pk(sk_good.verifying_key().as_bytes());
        let peer_bad = peer_id_from_pk(sk_bad.verifying_key().as_bytes());
        let mut relay = DaemonRelay::default();

        let legit = SignedRelayChunk::sign(&sk_good, 42, [1_u8; 8], 0, 1, b"ok".to_vec());
        assert!(relay
            .verify_and_admit_from_peer(Some(peer_good), &legit)
            .is_ok());

        for i in 0..u128::try_from(MAX_RELAY_WINDOWS + 10).unwrap_or(1_034) {
            let mut bogus =
                SignedRelayChunk::sign(&sk_bad, 10_000 + i, [2_u8; 8], 0, 1, b"x".to_vec());
            bogus.sig_hex = encode_hex(&[0_u8; 64]);
            assert!(relay
                .verify_and_admit_from_peer(Some(peer_bad), &bogus)
                .is_err());
        }

        // La ventana legítima sigue activa y rechaza el replay.
        assert_eq!(relay.windows.len(), 1);
        assert!(relay
            .verify_and_admit_from_peer(Some(peer_good), &legit)
            .is_err());
    }
}
