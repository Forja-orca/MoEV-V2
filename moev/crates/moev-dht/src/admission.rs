//! Admisión de nodos en la DHT (ISS-3, iter-10).
//!
//! Problema (evidence/pentest-caos.log, iter-9): la tabla aceptaba 58
//! identidades gratuitas del mismo atacante y los 5 más cercanos al objetivo
//! acabaron siendo Sybil (eclipse). Mitigación en dos capas:
//!
//! 1. **`PoW` ligera**: cada identidad debe demostrar `blake3(node_id || nonce)`
//!    con ≥ `pow_bits` ceros a la izquierda (coste esperado `2^pow_bits`
//!    hashes por identidad — calibrable `2⁰..2⁴`). No elimina Sybil: eleva el
//!    coste linealmente por identidad.
//! 2. **Diversidad por ASN**: tope de `max_per_asn_per_bucket` nodos del
//!    mismo ASN en cada bucket, y selección de los k-más-cercanos con
//!    diversidad (no todos del mismo ASN). Un atacante en un solo host/ASN
//!    no puede ocupar la vecindad de un objetivo.

use blake3::Hasher;

/// Política de admisión (calibración por nodo).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdmissionPolicy {
    /// Ceros a la izquierda exigidos a `blake3(node_id || nonce)`. 0 = sin
    /// `PoW`; rango recomendado `2⁰..2⁴` según el mandato.
    pub pow_bits: u8,
    /// Máximo de nodos del MISMO ASN admitidos en un bucket.
    pub max_per_asn_per_bucket: u8,
}

impl Default for AdmissionPolicy {
    fn default() -> Self {
        Self {
            pow_bits: 2,
            max_per_asn_per_bucket: 2,
        }
    }
}

impl AdmissionPolicy {
    /// Política endurecida recomendada para redes no confiables y `moev daemon`
    /// (`PR-J`, `iter-67`): `pow_bits = 12` (4.096 hashes esperados por identidad)
    /// y máximo 2 nodos del mismo ASN por bucket.
    #[must_use]
    pub const fn production() -> Self {
        Self {
            pow_bits: 12,
            max_per_asn_per_bucket: 2,
        }
    }
}

/// Razones de rechazo de admisión.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdmissionError {
    /// La `PoW` (prueba de trabajo) no alcanza la dificultad exigida.
    NoPow,
    /// El ASN del candidato ya alcanzó el tope en el bucket objetivo.
    AsnCapExceeded {
        /// ASN rechazado.
        asn: u32,
        /// Tope configurado.
        cap: u8,
    },
    /// CAOS iter-11 (escenario 13): el MISMO `node_id` re-anuncia un ASN
    /// distinto al ya visto — spoofing de ASN del propio nodo.
    AsnMismatch {
        /// ASN ya conocido para ese `node_id`.
        seen: u32,
        /// ASN del nuevo anuncio.
        claimed: u32,
    },
}

impl core::fmt::Display for AdmissionError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NoPow => write!(f, "PoW insuficiente para la admisión"),
            Self::AsnCapExceeded { asn, cap } => {
                write!(f, "ASN {asn} ya alcanzó el tope de {cap} en el bucket")
            }
            Self::AsnMismatch { seen, claimed } => {
                write!(
                    f,
                    "spoofing de ASN: node_id ya visto con {seen}, reclama {claimed}"
                )
            }
        }
    }
}

impl std::error::Error for AdmissionError {}

/// Bits cero a la izquierda de un digest.
#[must_use]
pub fn leading_zero_bits(digest: &[u8; 32]) -> u32 {
    let mut bits = 0_u32;
    for &b in digest {
        if b == 0 {
            bits += 8;
        } else {
            bits += b.leading_zeros();
            break;
        }
    }
    bits
}

/// ¿La `PoW` (`node_id`, `nonce`) alcanza `pow_bits` ceros?
#[must_use]
pub fn pow_satisfies(node_id: &[u8], nonce: u64, pow_bits: u8) -> bool {
    let mut h = Hasher::new();
    h.update(node_id);
    h.update(&nonce.to_le_bytes());
    leading_zero_bits(h.finalize().as_bytes()) >= u32::from(pow_bits)
}

/// Busca un nonce válido (coste esperado `2^pow_bits` hashes). `None` si se
/// agotan los intentos (dificultad inalcanzable dentro del presupuesto).
#[must_use]
pub fn mine_nonce(node_id: &[u8], pow_bits: u8, max_tries: u64) -> Option<u64> {
    (0..max_tries).find(|&n| pow_satisfies(node_id, n, pow_bits))
}
