//! Ancla de integridad de la cadena de receipts (ISS-1, iter-10).
//!
//! Problema (evidence/pentest-caos.log, iter-9): `verify_chain` valida
//! estructura y enlaces prev_hash, pero TRUNCAR LA COLA deja una cadena
//! internamente consistente que pasa la verificación. Mitigación (variante
//! "alternativa" del mandato): el emisor de la sesión firma un compromiso
//! `ChainAnchor` con el NÚMERO ESPERADO de receipts y el ROOT FINAL de la
//! cadena; el verificador rechaza toda cadena cuya longitud o root no
//! coincida con el ancla firmada. El atacante sin la clave de sesión no
//! puede regenerar el ancla (firma Ed25519).
//!
//! El root es `h_0 = [0;32]`; `h_i = blake3(h_{i-1} || encode(r_i))` — cubre
//! la cadena completa, no solo el último eslabón.

use crate::error::CoreError;
use crate::receipt::{Receipt, verify_chain};
use blake3::Hasher;
use ed25519_dalek::{Signature, SigningKey, Signer, Verifier, VerifyingKey};

/// Dominio de derivación de la clave de sesión y del bytes-a-firmar.
pub const ANCHOR_DOMAIN: &[u8] = b"moev-chain-anchor-v1";

/// Ancla firmada de la cadena de una sesión. El pipeline la emite al cerrar
/// la sesión y la almacena junto a la cadena (p. ej. en el ledger del nodo);
/// toda lectura posterior verifica contra ella.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainAnchor {
    /// Identificador de la sesión anclada.
    pub session_id: u128,
    /// Número de receipts que DEBE tener la cadena (por construcción: k
    /// etapas × rondas). Menos receipts = truncado → rechazo.
    pub expected_receipts: u32,
    /// Root final comprometido: blake3 encadenado sobre toda la cadena.
    pub final_root: [u8; 32],
    /// Clave pública de sesión del emisor (debe coincidir con la vk dada).
    pub issued_by: [u8; 32],
    /// Firma Ed25519 de la clave de sesión sobre los campos anteriores.
    pub sig: [u8; 64],
}

/// Error del verificador de anclas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnchorError {
    /// La clave pública no coincide con `issued_by`.
    IssuerMismatch,
    /// La firma del ancla no verifica (ancla forjada o mutada).
    BadSignature,
    /// La cadena tiene menos receipts de los comprometidos (truncado).
    LengthMismatch {
        /// Receipts comprometidos en el ancla.
        expected: u32,
        /// Receipts realmente presentes.
        found: u32,
    },
    /// El root recalculado no coincide con el compromiso.
    RootMismatch,
    /// La estructura/enlaces de la cadena fallan (`verify_chain`).
    Structure(CoreError),
}

impl core::fmt::Display for AnchorError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::IssuerMismatch => write!(f, "emisor del ancla no coincide con la clave"),
            Self::BadSignature => write!(f, "firma del ancla inválida"),
            Self::LengthMismatch { expected, found } => {
                write!(f, "cadena truncada: {found} de {expected} receipts")
            }
            Self::RootMismatch => write!(f, "root de la cadena no coincide con el ancla"),
            Self::Structure(e) => write!(f, "estructura de cadena inválida: {e}"),
        }
    }
}

impl std::error::Error for AnchorError {}

/// Clave de sesión para anclar cadenas: derivada del seed con dominio
/// dedicado (mismo estilo que las claves de etapa). Solo el emisor legítimo
/// la posee; el verificador usa SOLO la pública (`issued_by`).
#[must_use]
pub fn session_anchor_key(seed: &[u8]) -> SigningKey {
    let mut input = Vec::with_capacity(ANCHOR_DOMAIN.len() + seed.len());
    input.extend_from_slice(ANCHOR_DOMAIN);
    input.extend_from_slice(seed);
    SigningKey::from_bytes(&blake3::hash(&input).into())
}

/// Root de una cadena: `h_0 = [0;32]`; `h_i = blake3(h_{i-1} || encode(r_i))`.
#[must_use]
pub fn chain_root(chain: &[Receipt]) -> [u8; 32] {
    let mut h = [0_u8; 32];
    for r in chain {
        let mut hasher = Hasher::new();
        hasher.update(&h);
        hasher.update(&r.encode());
        h = *hasher.finalize().as_bytes();
    }
    h
}

impl ChainAnchor {
    /// Bytes firmados: dominio || `session_id` (LE16) || `expected` (LE4) ||
    /// `final_root` || `issued_by`.
    #[must_use]
    pub fn to_be_signed(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(ANCHOR_DOMAIN.len() + 16 + 4 + 64);
        v.extend_from_slice(ANCHOR_DOMAIN);
        v.extend_from_slice(&self.session_id.to_le_bytes());
        v.extend_from_slice(&self.expected_receipts.to_le_bytes());
        v.extend_from_slice(&self.final_root);
        v.extend_from_slice(&self.issued_by);
        v
    }

    /// Emite el ancla de la cadena actual, firmada con la clave de sesión
    /// (`ChainAnchor::issue`).
    #[must_use]
    pub fn issue(session_id: u128, chain: &[Receipt], key: &SigningKey) -> Self {
        let expected_receipts =
            u32::try_from(chain.len()).unwrap_or(u32::MAX);
        let anchor = Self {
            session_id,
            expected_receipts,
            final_root: chain_root(chain),
            issued_by: key.verifying_key().to_bytes(),
            sig: [0_u8; 64],
        };
        let mut a = anchor;
        a.sig = key.sign(&a.to_be_signed()).to_bytes();
        a
    }

    /// Verifica una cadena contra el ancla y la clave pública del emisor:
    /// (1) emisor correcto, (2) firma válida, (3) estructura/enlaces ok
    /// (`verify_chain`), (4) longitud comprometida, (5) root comprometido.
    ///
    /// # Errors
    /// [`AnchorError`] con la razón exacta del rechazo (verificador
    /// `verify_chain_anchored` del mandato ISS-1).
    pub fn verify(&self, chain: &[Receipt], vk: &VerifyingKey) -> Result<(), AnchorError> {
        if self.issued_by != vk.to_bytes() {
            return Err(AnchorError::IssuerMismatch);
        }
        let sig = Signature::from_bytes(&self.sig);
        vk.verify(&self.to_be_signed(), &sig)
            .map_err(|_| AnchorError::BadSignature)?;
        verify_chain(chain).map_err(AnchorError::Structure)?;
        let found = u32::try_from(chain.len()).unwrap_or(u32::MAX);
        if found != self.expected_receipts {
            return Err(AnchorError::LengthMismatch {
                expected: self.expected_receipts,
                found,
            });
        }
        if chain_root(chain) != self.final_root {
            return Err(AnchorError::RootMismatch);
        }
        Ok(())
    }
}
