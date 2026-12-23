//! Niveles de privacidad y modelo de amenaza honesto (`ADR-025`).
//!
//! Cierra `Hueco 3` de Spec v1.0 (`SUPUESTOS.md S-9, S-10, S-26, S-33`).
//!
//! Advertencias científicas obligatorias:
//! - `arXiv:2507.16372` (*Depth Gives a False Sense of Privacy*): ni las capas
//!   profundas ni separar embeddings protegen contra inversión de prompts.
//! - `arXiv:2606.16461` (*Privacy from Symmetry / ConjFormer*): la rotación
//!   ortogonal secreta exige `scalar RMSNorm`, conjugación de pesos y
//!   fine-tuning; **NO** aplica a GGUFs estándar sin modificar.
//! - El cifrado de transporte (`AES-GCM`/`ChaCha20`/TLS 1.3) solo protege
//!   **en tránsito**, nunca frente al propio nodo ejecutor.
//! - **Tier A** exige quote TEE real (SEV-SNP / TDX / SGX / NVIDIA CC); sin
//!   verificador hardware real, este módulo es **fail-closed** (nunca simula
//!   atestación TEE).

#![forbid(unsafe_code)]

use blake3::Hasher;
use std::fmt;

/// Periodo máximo de rotación de `session_id` en Tier B (`S-26`): 50 rondas.
pub const TIER_B_ROTATION_ROUNDS: u32 = 50;

/// Recargo de precio Tier A (`ADR-023` / `S-10`): `×1.20`..`×1.25` (200‰ base).
pub const TIER_A_PRICE_SURCHARGE_MILLE: u32 = 250;

/// Aviso epistémico literal que el gateway devuelve para sesiones Tier B.
pub const TIER_B_HONEST_DISCLOSURE: &str = "Tier B protects transport and rotates session_id every 50 rounds (S-26), NOT plaintext privacy against the executing node (see arXiv:2507.16372, arXiv:2606.16461, ADR-025).";

/// Aviso epistémico literal para Tier C.
pub const TIER_C_HONEST_DISCLOSURE: &str = "Tier C provides standard transport encryption only; executing nodes can observe prompts and activations.";

/// Nivel de privacidad declarado por sesión (`ADR-025`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PrivacyTier {
    /// Aislamiento hardware TEE real (fail-closed sin quote verificada).
    TierA,
    /// Cifrado en tránsito + particionado + rotación de `session_id` cada 50 rondas (`S-26`).
    #[default]
    TierB,
    /// Sin garantías frente al ejecutor (solo transporte estándar).
    TierC,
}

impl PrivacyTier {
    /// Identificador textual para cabeceras HTTP (`X-Privacy-Tier`) y `/health`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TierA => "tier-a",
            Self::TierB => "tier-b",
            Self::TierC => "tier-c",
        }
    }

    /// Parsea `tier-a`, `tier-b` o `tier-c`.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "tier-a" | "a" => Some(Self::TierA),
            "tier-b" | "b" => Some(Self::TierB),
            "tier-c" | "c" => Some(Self::TierC),
            _ => None,
        }
    }

    /// Declaración honesta de límites según literatura verificada.
    #[must_use]
    pub const fn honest_disclosure(self) -> &'static str {
        match self {
            Self::TierA => "Tier A requires real TEE hardware attestation (SEV-SNP/TDX/NVIDIA CC); fail-closed without verified quote.",
            Self::TierB => TIER_B_HONEST_DISCLOSURE,
            Self::TierC => TIER_C_HONEST_DISCLOSURE,
        }
    }
}

/// Errores de admisión por privacidad (fail-closed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrivacyError {
    /// Se solicitó Tier A sin plataforma/quote TEE real (nunca se simula).
    TeeUnavailable(&'static str),
    /// Cabecera `X-Privacy-Tier` inválida.
    InvalidTier,
}

impl fmt::Display for PrivacyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TeeUnavailable(why) => write!(f, "Tier A no disponible (fail-closed): {why}"),
            Self::InvalidTier => {
                write!(f, "X-Privacy-Tier inválido (valores: tier-a|tier-b|tier-c)")
            }
        }
    }
}

impl std::error::Error for PrivacyError {}

/// Verifica admisión para un tier concreto (`TierA` es fail-closed sin TEE real).
///
/// # Errors
/// [`PrivacyError::TeeUnavailable`] si `tier == PrivacyTier::TierA` y no hay
/// quote TEE verificada por hardware real (`tee_attested == false`).
pub const fn admit_session_tier(tier: PrivacyTier, tee_attested: bool) -> Result<(), PrivacyError> {
    match tier {
        PrivacyTier::TierA if !tee_attested => Err(PrivacyError::TeeUnavailable(
            "sin quote TEE real verificada (SEV-SNP/TDX/SGX/NVIDIA CC); no se simula atestación",
        )),
        _ => Ok(()),
    }
}

/// Estado de rotación longitudinal de `session_id` para Tier B (`S-26`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TierBSessionRotator {
    master_secret: [u8; 32],
    epoch: u64,
    rounds_in_epoch: u32,
    rotation_rounds: u32,
}

impl Drop for TierBSessionRotator {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.master_secret);
    }
}

impl TierBSessionRotator {
    /// Crea un rotador determinista con periodo `TIER_B_ROTATION_ROUNDS` (50).
    #[must_use]
    pub const fn new(master_secret: [u8; 32]) -> Self {
        Self {
            master_secret,
            epoch: 0,
            rounds_in_epoch: 0,
            rotation_rounds: TIER_B_ROTATION_ROUNDS,
        }
    }

    /// `session_id` actual derivado con `BLAKE3` (`HKDF`-style con dominio).
    #[must_use]
    pub fn current_session_id(&self) -> u128 {
        let mut h = Hasher::new();
        h.update(b"MOEV-TIERB-SID-1");
        h.update(&self.master_secret);
        h.update(&self.epoch.to_le_bytes());
        let d = h.finalize();
        let bytes = d.as_bytes();
        let mut arr = [0_u8; 16];
        arr.copy_from_slice(&bytes[..16]);
        u128::from_le_bytes(arr)
    }

    /// Época actual de rotación.
    #[must_use]
    pub const fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Avanza una ronda y rota automáticamente cada `50` rondas (`S-26`).
    /// Devuelve `true` si esta ronda rotó la identidad de sesión.
    pub const fn advance_round(&mut self) -> bool {
        self.rounds_in_epoch = self.rounds_in_epoch.saturating_add(1);
        if self.rounds_in_epoch >= self.rotation_rounds {
            self.rounds_in_epoch = 0;
            self.epoch = self.epoch.saturating_add(1);
            true
        } else {
            false
        }
    }
}

/// Redacta texto sensible antes de imprimir logs o trazas (nunca emite prompts).
/// Usa un hash con clave si se aporta `ephemeral_key` para resistir ataques de
/// diccionario sobre prompts cortos (`iter-63`).
#[must_use]
pub fn redact_prompt_for_log_keyed(prompt: &str, ephemeral_key: &[u8; 32]) -> String {
    let hash = blake3::keyed_hash(ephemeral_key, prompt.as_bytes());
    let hex = hash.to_hex();
    format!("<redacted len={} blake3k={}>", prompt.len(), &hex[..16])
}

/// Redacta texto sensible sin clave externa (compatibilidad de logs efímeros).
#[must_use]
pub fn redact_prompt_for_log(prompt: &str) -> String {
    let hash = blake3::hash(prompt.as_bytes());
    let hex = hash.to_hex();
    format!("<redacted len={} blake3={}>", prompt.len(), &hex[..16])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tier_a_es_fail_closed_sin_tee_real() {
        assert!(admit_session_tier(PrivacyTier::TierA, false).is_err());
        assert!(admit_session_tier(PrivacyTier::TierA, true).is_ok());
        assert!(admit_session_tier(PrivacyTier::TierB, false).is_ok());
        assert!(admit_session_tier(PrivacyTier::TierC, false).is_ok());
    }

    #[test]
    fn tier_b_rota_cada_50_rondas_y_no_filtra_prompt() {
        let mut rot = TierBSessionRotator::new([0x5A; 32]);
        let sid0 = rot.current_session_id();
        for _ in 0..49 {
            assert!(!rot.advance_round());
            assert_eq!(rot.current_session_id(), sid0);
        }
        assert!(rot.advance_round());
        assert_eq!(rot.epoch(), 1);
        assert_ne!(rot.current_session_id(), sid0);

        let redacted = redact_prompt_for_log("secreto del usuario 12345");
        assert!(!redacted.contains("secreto"));
        assert!(redacted.starts_with("<redacted len="));
        assert!(PrivacyTier::TierB
            .honest_disclosure()
            .contains("2507.16372"));
        assert!(PrivacyTier::TierB
            .honest_disclosure()
            .contains("2606.16461"));
    }
}
