//! T8 (iter-12): attestación de ASN — el nodo firma {asn, ip, timestamp,
//! `node_id`} con su clave `Ed25519`.
//!
//! El peer verifica la firma, la frescura y la coherencia del ASN contra
//! una fuente externa inyectable.
//!
//! Fuentes externas inyectables: reverse DNS `asn.cymru.com`,
//! whois.cymru.com:43 o HTTPS ipinfo.io — el sandbox solo alcanza la vía
//! HTTPS, ver evidence/attestation-iter12.log.
//!
//! Incoherencia entre el ASN declarado y el ASN de la fuente externa para
//! el MISMO `node_id` → [`AttestationError::AsnSpoof`]; la coherencia alimenta
//! la reputación (S-54).

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};

/// Frescura máxima de una attestación (1 hora; el operador puede emitir
/// attestaciones periódicas).
pub const ATTESTATION_FRESH_MS: u64 = 3_600_000;

/// Error de una attestación de ASN.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttestationError {
    /// Firma Ed25519 inválida.
    BadSignature,
    /// Más vieja que [`ATTESTATION_FRESH_MS`].
    Stale {
        /// Edad medida en ms.
        age_ms: u64,
    },
    /// El `node_id` de la attestación no coincide con la clave verificadora.
    NodeIdMismatch,
    /// El ASN declarado no coincide con la fuente externa para esa IP.
    AsnSpoof {
        /// ASN firmado por el nodo.
        claimed: u32,
        /// ASN de la fuente externa.
        actual: u32,
    },
    /// La fuente externa no devolvió ASN para esa IP.
    LookupFailed,
    /// Las DOS fuentes independientes discrepan (S-57, iter-14): no hay
    /// confianza para afirmar coherencia ni spoofing — incertidumbre honesta
    /// que NO alimenta la reputación en ningún sentido.
    AsnUncertain {
        /// ASN de la fuente A.
        a: u32,
        /// ASN de la fuente B.
        b: u32,
    },
}

impl core::fmt::Display for AttestationError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::BadSignature => write!(f, "firma de attestación inválida"),
            Self::Stale { age_ms } => write!(
                f,
                "attestación obsoleta: {age_ms} ms > {ATTESTATION_FRESH_MS}"
            ),
            Self::NodeIdMismatch => write!(f, "node_id de la attestación no coincide con la clave"),
            Self::AsnSpoof { claimed, actual } => {
                write!(
                    f,
                    "spoofing de ASN: firmado {claimed}, fuente externa dice {actual}"
                )
            }
            Self::LookupFailed => write!(f, "fuente externa sin ASN para esa IP"),
            Self::AsnUncertain { a, b } => {
                write!(f, "ASN incierto: las dos fuentes discrepan ({a} vs {b})")
            }
        }
    }
}

impl std::error::Error for AttestationError {}

/// Attestación de ASN: `{asn, ip, ts, node_id}` firmado por la clave del nodo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AsnAttestation {
    /// ASN auto-declarado (wire tag 8 de `NodeProfile`).
    pub asn: u32,
    /// IP de origen del anuncio (IPv4).
    pub ip: [u8; 4],
    /// Marca temporal de emisión (ms desde época).
    pub ts_ms: u64,
    /// `node_id` del firmante (blake3 de la clave pública).
    pub node_id: [u8; 32],
    /// Firma Ed25519 sobre `to_be_signed()`.
    pub sig: [u8; 64],
}

impl AsnAttestation {
    /// Bytes firmados: dominio + campos en orden fijo.
    #[must_use]
    pub fn to_be_signed(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(64);
        b.extend_from_slice(b"MOEV-ASN-ATTEST-1");
        b.extend_from_slice(&self.asn.to_le_bytes());
        b.extend_from_slice(&self.ip);
        b.extend_from_slice(&self.ts_ms.to_le_bytes());
        b.extend_from_slice(&self.node_id);
        b
    }

    /// Emite una attestación firmada con la clave del nodo.
    #[must_use]
    pub fn issue(asn: u32, ip: [u8; 4], ts_ms: u64, key: &SigningKey) -> Self {
        let vk = key.verifying_key();
        let id: [u8; 32] = blake3::hash(vk.as_bytes()).into();
        let mut a = Self {
            asn,
            ip,
            ts_ms,
            node_id: id,
            sig: [0_u8; 64],
        };
        a.sig = key.sign(&a.to_be_signed()).to_bytes();
        a
    }

    /// Verifica firma + frescura + `node_id` + coherencia del ASN contra la
    /// fuente externa (inyectable: DNS/whois en producción, fake en tests).
    ///
    /// # Errors
    /// [`AttestationError`] con la razón exacta.
    pub fn verify(
        &self,
        vk: &VerifyingKey,
        now_ms: u64,
        lookup: impl Fn([u8; 4]) -> Option<u32>,
    ) -> Result<(), AttestationError> {
        vk.verify(&self.to_be_signed(), &Signature::from_bytes(&self.sig))
            .map_err(|_| AttestationError::BadSignature)?;
        let id: [u8; 32] = blake3::hash(vk.as_bytes()).into();
        if self.node_id != id {
            return Err(AttestationError::NodeIdMismatch);
        }
        let age = now_ms.saturating_sub(self.ts_ms);
        if age > ATTESTATION_FRESH_MS {
            return Err(AttestationError::Stale { age_ms: age });
        }
        let actual = lookup(self.ip).ok_or(AttestationError::LookupFailed)?;
        if actual != self.asn {
            return Err(AttestationError::AsnSpoof {
                claimed: self.asn,
                actual,
            });
        }
        Ok(())
    }

    /// Verifica firma + frescura + `node_id` (igual que [`Self::verify`]) pero
    /// exige CONSENSO entre DOS fuentes independientes de ASN (S-57,
    /// iter-14): ambas coinciden con el firmado → Ok; discrepan entre sí →
    /// [`AttestationError::AsnUncertain`]; una sola responde → `LookupFailed`;
    /// coinciden entre sí pero difieren del firmado → `AsnSpoof`.
    ///
    /// # Errors
    /// [`AttestationError`] con la razón exacta.
    pub fn verify_dual(
        &self,
        vk: &VerifyingKey,
        now_ms: u64,
        lookup_a: impl Fn([u8; 4]) -> Option<u32>,
        lookup_b: impl Fn([u8; 4]) -> Option<u32>,
    ) -> Result<(), AttestationError> {
        vk.verify(&self.to_be_signed(), &Signature::from_bytes(&self.sig))
            .map_err(|_| AttestationError::BadSignature)?;
        let id: [u8; 32] = blake3::hash(vk.as_bytes()).into();
        if self.node_id != id {
            return Err(AttestationError::NodeIdMismatch);
        }
        let age = now_ms.saturating_sub(self.ts_ms);
        if age > ATTESTATION_FRESH_MS {
            return Err(AttestationError::Stale { age_ms: age });
        }
        match asn_consensus(&lookup_a, &lookup_b, self.ip) {
            AsnConsensus::Confirmed(actual) => {
                if actual == self.asn {
                    Ok(())
                } else {
                    Err(AttestationError::AsnSpoof {
                        claimed: self.asn,
                        actual,
                    })
                }
            }
            AsnConsensus::Uncertain { a, b } => Err(AttestationError::AsnUncertain { a, b }),
            AsnConsensus::NoData => Err(AttestationError::LookupFailed),
        }
    }
}

/// Resultado del consenso entre DOS fuentes independientes de ASN (S-57).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AsnConsensus {
    /// Ambas fuentes respondieron y devolvieron el MISMO ASN.
    Confirmed(u32),
    /// Ambas respondieron pero discrepan: incertidumbre honesta.
    Uncertain {
        /// ASN de la fuente A.
        a: u32,
        /// ASN de la fuente B.
        b: u32,
    },
    /// Alguna de las dos no respondió (no hay consenso con una sola fuente).
    NoData,
}

/// Aplica el consenso S-57 sobre dos lookups inyectables independientes.
#[must_use]
pub fn asn_consensus(
    lookup_a: &impl Fn([u8; 4]) -> Option<u32>,
    lookup_b: &impl Fn([u8; 4]) -> Option<u32>,
    ip: [u8; 4],
) -> AsnConsensus {
    match (lookup_a(ip), lookup_b(ip)) {
        (Some(a), Some(b)) if a == b => AsnConsensus::Confirmed(a),
        (Some(a), Some(b)) => AsnConsensus::Uncertain { a, b },
        _ => AsnConsensus::NoData,
    }
}

#[cfg(test)]
mod s57_tests {
    use super::{asn_consensus, AsnAttestation, AsnConsensus, AttestationError};
    use ed25519_dalek::SigningKey;

    const IP: [u8; 4] = [10, 0, 0, 2];
    const ASN: u32 = 45_102;
    const NOW: u64 = 1_000_000;

    fn att(key: &SigningKey, asn: u32) -> AsnAttestation {
        AsnAttestation::issue(asn, IP, NOW, key)
    }

    fn src(asn: u32) -> impl Fn([u8; 4]) -> Option<u32> {
        move |_| Some(asn)
    }

    fn vacia() -> impl Fn([u8; 4]) -> Option<u32> {
        |_| None
    }

    #[test]
    fn consenso_coincidente_confirma() {
        let key = SigningKey::from_bytes(&[7_u8; 32]);
        let a = att(&key, ASN);
        assert_eq!(
            asn_consensus(&src(ASN), &src(ASN), IP),
            AsnConsensus::Confirmed(ASN)
        );
        assert!(a
            .verify_dual(&key.verifying_key(), NOW, src(ASN), src(ASN))
            .is_ok());
    }

    #[test]
    fn discrepancia_da_incierto_no_spoof() {
        let key = SigningKey::from_bytes(&[7_u8; 32]);
        let a = att(&key, ASN);
        // Las fuentes discrepan ENTRE SÍ: el firmado es irrelevante hasta
        // resolver la incertidumbre (no se afirma coherencia ni spoofing).
        assert_eq!(
            a.verify_dual(&key.verifying_key(), NOW, src(ASN), src(64_459)),
            Err(AttestationError::AsnUncertain { a: ASN, b: 64_459 })
        );
    }

    #[test]
    fn una_sola_fuente_no_consensa() {
        let key = SigningKey::from_bytes(&[7_u8; 32]);
        let a = att(&key, ASN);
        assert_eq!(asn_consensus(&src(ASN), &vacia(), IP), AsnConsensus::NoData);
        assert!(matches!(
            a.verify_dual(&key.verifying_key(), NOW, src(ASN), vacia()),
            Err(AttestationError::LookupFailed)
        ));
    }

    #[test]
    fn consenso_contra_firmado_es_spoof() {
        let key = SigningKey::from_bytes(&[7_u8; 32]);
        // Spoofing clásico: ambas fuentes reales dicen 45102, el nodo firmó 64459.
        let a = att(&key, 64_459);
        assert!(matches!(
            a.verify_dual(&key.verifying_key(), NOW, src(ASN), src(ASN)),
            Err(AttestationError::AsnSpoof {
                claimed: 64_459,
                actual: ASN
            })
        ));
    }
}
