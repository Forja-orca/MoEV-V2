//! C5 Verificador Determinista — golden state, veredicto y rollback ≤30 s.
//!
//! Proceso conceptualmente externo al Actor: solo comparaciones exactas de
//! campos tipados. Cero heurísticas, cero LLM.

use ed25519_dalek::Signer;

/// Estado dorado: lo que debe cumplir una reparación exitosa.
/// (a) `health_check` PASS, (b) selftest OK, (c) handshake ≥3 pares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GoldenState {
    pub health_check_pass: bool,
    pub selftest_ok: bool,
    pub handshaked_peers: u32,
}

impl GoldenState {
    #[must_use]
    pub const fn golden() -> Self {
        Self {
            health_check_pass: true,
            selftest_ok: true,
            handshaked_peers: 3,
        }
    }

    #[must_use]
    pub const fn broken() -> Self {
        Self {
            health_check_pass: false,
            selftest_ok: false,
            handshaked_peers: 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Accept,
    Rollback { reason: VerdictReason },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerdictReason {
    HealthCheckFailed,
    SelftestFailed,
    InsufficientPeers,
    TimeoutExceeded,
}

impl Verdict {
    #[must_use]
    pub const fn is_rollback(&self) -> bool {
        matches!(self, Self::Rollback { .. })
    }
}

/// Verificador: timeout configurable (budget del agente: 30 s por defecto).
#[derive(Debug, Clone, Copy)]
pub struct DeterministicVerifier {
    pub timeout_ms: u64,
}

impl DeterministicVerifier {
    #[must_use]
    pub const fn new(timeout_ms: u64) -> Self {
        Self { timeout_ms }
    }

    /// Compara el estado POST con el golden y el reloj monotónico.
    /// `started_ms` es el instante de fin de la acción; si
    /// `now_ms - started_ms > timeout_ms` → rollback por timeout.
    #[must_use]
    pub const fn verify(&self, post: &GoldenState, started_ms: u64, now_ms: u64) -> Verdict {
        if now_ms.saturating_sub(started_ms) > self.timeout_ms {
            return Verdict::Rollback {
                reason: VerdictReason::TimeoutExceeded,
            };
        }
        if !post.health_check_pass {
            return Verdict::Rollback {
                reason: VerdictReason::HealthCheckFailed,
            };
        }
        if !post.selftest_ok {
            return Verdict::Rollback {
                reason: VerdictReason::SelftestFailed,
            };
        }
        if post.handshaked_peers < 3 {
            return Verdict::Rollback {
                reason: VerdictReason::InsufficientPeers,
            };
        }
        Verdict::Accept
    }
}

/// Tipos para el ledger de veredictos (firmados en `ledger.rs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerdictRecord {
    pub action: crate::actions::AgentAction,
    pub verdict: Verdict,
    pub started_ms: u64,
    pub decided_ms: u64,
}

impl VerdictRecord {
    /// Serialización canónica del veredicto para firma externa (JSON estable).
    ///
    /// # Panics
    /// No paniquea: serializa solo `&str`, `String` y `u64`.
    #[must_use]
    pub fn canonical(&self) -> Vec<u8> {
        serde_json::to_vec(&(
            self.action.name(),
            format!("{self:?}"),
            self.started_ms,
            self.decided_ms,
        ))
        .expect("serialización de veredicto no puede fallar")
    }

    #[must_use]
    pub fn sign(&self, key: &ed25519_dalek::SigningKey) -> [u8; 64] {
        key.sign(&self.canonical()).to_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn golden_accepta_reparacion_buena() {
        let v = DeterministicVerifier::new(30_000);
        assert_eq!(
            v.verify(&GoldenState::golden(), 1_000, 1_500),
            Verdict::Accept
        );
    }

    #[test]
    fn revierte_en_menos_de_30s_por_campo_roto() {
        let v = DeterministicVerifier::new(30_000);
        let post = GoldenState {
            health_check_pass: true,
            selftest_ok: true,
            handshaked_peers: 2,
        };
        assert_eq!(
            v.verify(&post, 1_000, 1_400),
            Verdict::Rollback {
                reason: VerdictReason::InsufficientPeers
            }
        );
    }

    #[test]
    fn revierte_por_timeout_a_los_30s() {
        let v = DeterministicVerifier::new(30_000);
        assert_eq!(
            v.verify(&GoldenState::golden(), 1_000, 31_001),
            Verdict::Rollback {
                reason: VerdictReason::TimeoutExceeded
            }
        );
        // dentro del timeout: acepta
        assert_eq!(
            v.verify(&GoldenState::golden(), 1_000, 31_000),
            Verdict::Accept
        );
    }
}
