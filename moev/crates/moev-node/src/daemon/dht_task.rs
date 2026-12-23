//! Capa DHT del demonio: admisión firmada con `PoW` y lookups ASN no bloqueantes.

use super::identity::SignedPeerRecord;
use ed25519_dalek::VerifyingKey;
use moev_dht::admission::AdmissionPolicy;
use moev_dht::attestation::{cymru_whois_lookup, AsnLookupCache};
use moev_dht::{NodeId as DhtNodeId, RoutingTable};
use std::net::Ipv4Addr;
use std::sync::Arc;

/// Estado DHT gestionado por el demonio.
pub struct DaemonDht {
    pub table: RoutingTable,
    pub policy: AdmissionPolicy,
    pub asn_cache: Arc<AsnLookupCache>,
    pub enable_public_asn_lookup: bool,
}

impl DaemonDht {
    #[must_use]
    pub fn new(
        local_pk: &[u8; 32],
        policy: AdmissionPolicy,
        enable_public_asn_lookup: bool,
    ) -> Self {
        Self {
            table: RoutingTable::new(DhtNodeId::from_public_key(local_pk)),
            policy,
            asn_cache: Arc::new(AsnLookupCache::default()),
            enable_public_asn_lookup,
        }
    }

    /// Verifica e inserta un registro de par firmado (`node_id == blake3(vk)` +
    /// firma Ed25519 + `PoW` + diversidad ASN).
    ///
    /// # Errors
    /// Error si falla la decodificación, la firma, la `PoW` o el tope ASN.
    pub fn admit_signed(&mut self, rec: &SignedPeerRecord) -> Result<bool, String> {
        let (profile, pk, sig) = rec.to_parts()?;
        let vk = VerifyingKey::from_bytes(&pk).map_err(|_| "clave pública Ed25519 inválida")?;
        self.table
            .insert_admitted_signed(profile, &vk, &sig, rec.nonce, &self.policy)
    }

    /// Consulta el ASN público de una IPv4 en un hilo bloqueante (`spawn_blocking`)
    /// para no bloquear el runtime Tokio (evita el bloqueo ~9 s de `whois.cymru.com`).
    pub async fn lookup_asn_nonblocking(&self, ip: Ipv4Addr, now_ms: u64) -> Option<u32> {
        if !self.enable_public_asn_lookup {
            return None;
        }
        let cache = Arc::clone(&self.asn_cache);
        let octets = ip.octets();
        tokio::task::spawn_blocking(move || cache.lookup(octets, now_ms, cymru_whois_lookup))
            .await
            .ok()
            .flatten()
    }
}
