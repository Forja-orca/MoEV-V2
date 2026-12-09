//! T8 (iter-12): attestación de ASN — el nodo firma {asn, ip, timestamp,
//! node_id} con su clave Ed25519; el peer verifica la firma, la frescura y
//! la coherencia del ASN contra una fuente externa INYECTABLE (reverse DNS
//! `asn.cymru.com`, whois.cymru.com:43 o HTTPS ipinfo.io — el sandbox solo
//! alcanza la vía HTTPS, ver evidence/attestation-iter12.log).
//!
//! Incoherencia entre el ASN declarado y el ASN de la fuente externa para
//! el MISMO node_id → [`AttestationError::AsnSpoof`]; la coherencia alimenta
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
    /// El node_id de la attestación no coincide con la clave verificadora.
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
}

impl core::fmt::Display for AttestationError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::BadSignature => write!(f, "firma de attestación inválida"),
            Self::Stale { age_ms } => write!(f, "attestación obsoleta: {age_ms} ms > {ATTESTATION_FRESH_MS}"),
            Self::NodeIdMismatch => write!(f, "node_id de la attestación no coincide con la clave"),
            Self::AsnSpoof { claimed, actual } => {
                write!(f, "spoofing de ASN: firmado {claimed}, fuente externa dice {actual}")
            }
            Self::LookupFailed => write!(f, "fuente externa sin ASN para esa IP"),
        }
    }
}

impl std::error::Error for AttestationError {}

/// Attestación de ASN: `{asn, ip, ts, node_id}` firmado por la clave del nodo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AsnAttestation {
    /// ASN auto-declarado (wire tag 8 de NodeProfile).
    pub asn: u32,
    /// IP de origen del anuncio (IPv4).
    pub ip: [u8; 4],
    /// Marca temporal de emisión (ms desde época).
    pub ts_ms: u64,
    /// node_id del firmante (blake3 de la clave pública).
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

    /// Verifica firma + frescura + node_id + coherencia del ASN contra la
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
}
