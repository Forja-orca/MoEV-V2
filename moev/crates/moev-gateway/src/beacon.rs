//! Integración de beacon público `drand quicknet` (`PR-K`, `iter-68`).
//!
//! Expone el verificador BLS12-381 G1/G2 RFC 9380 y `SHA-256(sig) == randomness`
//! (`fetch_verified_quicknet` + `moev_core::drand::verify_quicknet_beacon`) y la
//! caché hidratable desde `SessionLog kind = 7` (`DRND1`). El *polling* en vivo
//! a relays desde `moev-gateway` aún no está cableado: mientras no haya un
//! `DRND1` previo hidratado, `/health` informa honestamente
//! `"single-gateway-blake3-fallback"`.

use moev_core::drand::{DrandBeaconRecord, QUICKNET_CHAIN_HASH};
use std::sync::Mutex;
use std::time::Duration;

/// Relays públicos por defecto de `drand quicknet`.
pub const DEFAULT_DRAND_RELAYS: [&str; 3] = [
    "https://api.drand.sh",
    "https://api2.drand.sh",
    "https://drand.cloudflare.com",
];

/// Caché en memoria del último beacon `quicknet` verificado criptográficamente.
#[derive(Debug, Default)]
pub struct BeaconState {
    latest: Mutex<Option<DrandBeaconRecord>>,
}

impl BeaconState {
    /// Crea una caché vacía o hidratada desde el último registro `DRND1` válido.
    #[must_use]
    pub const fn new(initial: Option<DrandBeaconRecord>) -> Self {
        Self {
            latest: Mutex::new(initial),
        }
    }

    /// Inserta un beacon solo tras verificar firma BLS12-381 + `SHA-256(sig)` y
    /// avance monotónico de ronda.
    pub fn record_verified(&self, rec: DrandBeaconRecord) -> bool {
        if rec.verify_quicknet().is_err() {
            return false;
        }
        let mut guard = self
            .latest
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(prev) = guard.as_ref() {
            if rec.round <= prev.round {
                return false;
            }
        }
        *guard = Some(rec);
        true
    }

    /// Instantánea honesta de fuente, ronda y aleatoriedad hex.
    #[must_use]
    pub fn snapshot(&self) -> (&'static str, Option<u64>, Option<String>) {
        let guard = self
            .latest
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard
            .as_ref()
            .map_or(("single-gateway-blake3-fallback", None, None), |r| {
                (
                    "drand-verified",
                    Some(r.round),
                    Some(crate::receipts::encode_hex(&r.randomness)),
                )
            })
    }
}

/// Consulta los relays configurados y devuelve el primer beacon `quicknet`
/// que verifique localmente BLS12-381 RFC 9380 + `SHA-256(sig) == randomness`.
#[must_use]
pub fn fetch_verified_quicknet(relays: &[String], timeout_secs: u64) -> Option<DrandBeaconRecord> {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(timeout_secs.clamp(1, 15)))
        .build();
    for relay in relays {
        let base = relay.trim_end_matches('/');
        if !base.starts_with("https://") {
            continue;
        }
        let url = format!("{base}/{QUICKNET_CHAIN_HASH}/public/latest");
        let Ok(resp) = agent.get(&url).call() else {
            continue;
        };
        let Ok(val) = resp.into_json::<serde_json::Value>() else {
            continue;
        };
        let (Some(round), Some(sig_hex), Some(rand_hex)) = (
            val.get("round").and_then(serde_json::Value::as_u64),
            val.get("signature").and_then(serde_json::Value::as_str),
            val.get("randomness").and_then(serde_json::Value::as_str),
        ) else {
            continue;
        };
        let (Some(signature), Some(randomness)) = (
            crate::receipts::decode_hex::<48>(sig_hex),
            crate::receipts::decode_hex::<32>(rand_hex),
        ) else {
            continue;
        };
        let rec = DrandBeaconRecord {
            round,
            signature,
            randomness,
        };
        if rec.verify_quicknet().is_ok() {
            return Some(rec);
        }
    }
    None
}
