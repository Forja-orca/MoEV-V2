//! Descubrimiento de `MoEV` (Fase 2, arranque).
//!
//! Tabla de enrutamiento Kademlia-lite sobre IDs de 256 bits, registros de
//! perfiles y bootstrap sin autoridad central (§6.2 de la v1.1; S-17).
//!
//! Primer corte: lógica pura de la tabla (distancia XOR, buckets, selección de
//! los `k` más cercanos) y política de publicación de perfiles. El transporte
//! UDP/QUIC de las consultas llega con `moev-net::quic` en el siguiente corte.

#![forbid(unsafe_code)]

use moev_net::profile::NodeProfile;
use std::collections::BTreeMap;

pub mod admission;
pub mod attestation;

/// ID de nodo de 256 bits (BLAKE3-256 de la clave pública del nodo).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct NodeId([u8; 32]);

impl NodeId {
    /// Deriva el ID de la clave pública (no configurable: identidad = clave).
    #[must_use]
    pub fn from_public_key(pk_bytes: &[u8; 32]) -> Self {
        Self(blake3::hash(pk_bytes).as_bytes().to_owned())
    }

    /// ID cero (para el bootstrap sintético).
    #[must_use]
    pub const fn zero() -> Self {
        Self([0; 32])
    }

    /// Bytes del ID.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Distancia XOR a otro ID (métrica Kademlia).
    #[must_use]
    pub fn xor_distance(&self, other: &Self) -> [u8; 32] {
        let mut out = [0u8; 32];
        for ((x, y), r) in self.0.iter().zip(other.0.iter()).zip(out.iter_mut()) {
            *r = x ^ y;
        }
        out
    }

    /// Nivel de bucket: posición del bit más significativo de la distancia
    /// (0..=255; 256 = distancia cero, el propio nodo).
    #[must_use]
    pub fn bucket_of(&self, other: &Self) -> Option<usize> {
        let d = self.xor_distance(other);
        if d.iter().all(|b| *b == 0) {
            return None;
        }
        for (byte_i, b) in d.iter().enumerate() {
            if *b != 0 {
                // FC-16: MSB del byte → 255 - (byte_i * 8 + leading_zeros).
                return Some(255 - (byte_i * 8 + b.leading_zeros() as usize));
            }
        }
        None
    }
}

/// Capacidad de cada bucket (k de Kademlia).
pub const BUCKET_SIZE: usize = 20;

/// Capacidad máxima de la caché de reemplazo por bucket (Kademlia §2.2).
pub const REPLACEMENT_CACHE_SIZE: usize = 20;

/// Tabla de enrutamiento Kademlia con marcas `last_seen_ms`.
///
/// Por bucket mantiene los contactos ordenados por distancia al nodo local y
/// una caché de reemplazo para evicción LRS con `PING` (Kademlia §2.2 /
/// S/Kademlia, iter-50).
#[derive(Debug, Clone)]
pub struct RoutingTable {
    /// ID local (el dueño de la tabla).
    pub local: NodeId,
    /// Contactos por bucket: distancia XOR → perfil.
    buckets: BTreeMap<usize, BTreeMap<[u8; 32], NodeProfile>>,
    /// Última vez visto por `(bucket, dist)` en ms (para evicción LRS).
    last_seen: BTreeMap<(usize, [u8; 32]), u64>,
    /// Caché de reemplazo por bucket (ordenada por inserción, más reciente al final).
    replacements: BTreeMap<usize, Vec<(u64, NodeProfile)>>,
}

impl RoutingTable {
    /// Tabla vacía del nodo local.
    #[must_use]
    pub const fn new(local: NodeId) -> Self {
        Self {
            local,
            buckets: BTreeMap::new(),
            last_seen: BTreeMap::new(),
            replacements: BTreeMap::new(),
        }
    }

    /// Inserta o actualiza un contacto en el bucket correspondiente; si el
    /// bucket está lleno, se descarta el MÁS LEJANO del local (Kademlia:
    /// los conocidos de tiempo corto se van primero).
    pub fn insert(&mut self, profile: NodeProfile) -> bool {
        let Some(id_bytes) = profile.node_id.as_slice().try_into().ok() else {
            return false;
        };
        let id = NodeId(id_bytes);
        let Some(bucket) = self.local.bucket_of(&id) else {
            return false; // el propio nodo no entra en su tabla
        };
        let dist = self.local.xor_distance(&id);
        let bucket_map = self.buckets.entry(bucket).or_default();
        if let std::collections::btree_map::Entry::Occupied(mut e) = bucket_map.entry(dist) {
            e.insert(profile);
            return true;
        }
        if bucket_map.len() < BUCKET_SIZE {
            bucket_map.insert(dist, profile);
            return true;
        }
        // bucket lleno: descartar el más lejano si el nuevo es más cercano;
        // keys() no está vacío (se acaba de gestionar el caso de nuevo contacto)
        let max_key = bucket_map.keys().next_back().copied().unwrap_or_default();
        if dist < max_key {
            bucket_map.remove(&max_key);
            bucket_map.insert(dist, profile);
            true
        } else {
            false
        }
    }

    /// ISS-3 (iter-10): admisión CON control — `PoW` ligera por identidad +
    /// tope de nodos del mismo ASN en el bucket objetivo. Devuelve Err con
    /// la razón exacta del rechazo (`NoPow` / `AsnCapExceeded`).
    ///
    /// # Errors
    /// [`admission::AdmissionError`] si la `PoW` no alcanza o el ASN excede el
    /// tope del bucket.
    pub fn insert_admitted(
        &mut self,
        profile: NodeProfile,
        nonce: u64,
        policy: &admission::AdmissionPolicy,
    ) -> Result<bool, admission::AdmissionError> {
        let Some(id_bytes) = profile.node_id.as_slice().try_into().ok() else {
            return Ok(false);
        };
        let id = NodeId(id_bytes);
        if !admission::pow_satisfies(&profile.node_id, nonce, policy.pow_bits) {
            return Err(admission::AdmissionError::NoPow);
        }
        let Some(bucket) = self.local.bucket_of(&id) else {
            return Ok(false); // el propio nodo no entra en su tabla
        };
        // CAOS iter-11 (13): coherencia ASN por node_id — el mismo id que
        // re-anuncia otro ASN es spoofing del propio nodo.
        if let Some((_, prev)) = self
            .buckets
            .values()
            .flatten()
            .find(|(_, p)| p.node_id == profile.node_id)
        {
            if prev.asn != profile.asn {
                return Err(admission::AdmissionError::AsnMismatch {
                    seen: prev.asn,
                    claimed: profile.asn,
                });
            }
        }
        let asn_count = self.buckets.get(&bucket).map_or(0, |m| {
            m.values()
                .filter(|p| p.asn == profile.asn && p.node_id != profile.node_id)
                .count()
        });
        if asn_count >= usize::from(policy.max_per_asn_per_bucket) {
            return Err(admission::AdmissionError::AsnCapExceeded {
                asn: profile.asn,
                cap: policy.max_per_asn_per_bucket,
            });
        }
        Ok(self.insert(profile))
    }

    /// Bytes canónicos firmables de un registro de par (`MOEV-PEER-REC-1`).
    #[must_use]
    pub fn peer_record_bytes(profile: &NodeProfile) -> Vec<u8> {
        let mut out = Vec::with_capacity(16 + profile.node_id.len() + 32);
        out.extend_from_slice(b"MOEV-PEER-REC-1");
        out.extend_from_slice(
            &(u64::try_from(profile.node_id.len()).unwrap_or(u64::MAX)).to_le_bytes(),
        );
        out.extend_from_slice(&profile.node_id);
        out.extend_from_slice(&profile.hardware.to_le_bytes());
        out.extend_from_slice(&profile.vram_gb.to_le_bytes());
        out.extend_from_slice(&profile.rtt_ms.to_le_bytes());
        out.extend_from_slice(
            &(u64::try_from(profile.tiers.len()).unwrap_or(u64::MAX)).to_le_bytes(),
        );
        for &t in &profile.tiers {
            out.extend_from_slice(&t.to_le_bytes());
        }
        out.extend_from_slice(&profile.reliability.to_le_bytes());
        out.extend_from_slice(&profile.verified_stages.to_le_bytes());
        out.extend_from_slice(&profile.asn.to_le_bytes());
        out
    }

    /// Admisión con identidad criptográfica obligatoria (`PR-J`, `iter-67`):
    /// exige `profile.node_id == blake3(vk)`, firma Ed25519 estricta sobre
    /// [`Self::peer_record_bytes`], `PoW` y diversidad/coherencia ASN.
    ///
    /// # Errors
    /// Devuelve un error textual si falla identidad, firma, `PoW` o ASN.
    pub fn insert_admitted_signed(
        &mut self,
        profile: NodeProfile,
        vk: &ed25519_dalek::VerifyingKey,
        sig: &[u8; 64],
        nonce: u64,
        policy: &admission::AdmissionPolicy,
    ) -> Result<bool, String> {
        let expected_id = NodeId::from_public_key(vk.as_bytes());
        if profile.node_id.as_slice() != expected_id.as_bytes().as_slice() {
            return Err("node_id no coincide con blake3(vk)".to_string());
        }
        let msg = Self::peer_record_bytes(&profile);
        let signature = ed25519_dalek::Signature::from_bytes(sig);
        vk.verify_strict(&msg, &signature)
            .map_err(|_| "firma Ed25519 del perfil inválida".to_string())?;
        self.insert_admitted(profile, nonce, policy)
            .map_err(|e| e.to_string())
    }

    /// Variante de [`Self::insert_attested`] que enlaza además la IP remota
    /// observada en el transporte (`asn_att.ip == remote_ip`, `PR-J` / `iter-67`).
    ///
    /// # Errors
    /// Igual que [`Self::insert_attested`], o si `asn_att.ip != remote_ip`.
    #[allow(clippy::too_many_arguments)]
    pub fn insert_attested_from_ip(
        &mut self,
        profile: NodeProfile,
        nonce: u64,
        policy: &admission::AdmissionPolicy,
        vk: &ed25519_dalek::VerifyingKey,
        asn_att: &attestation::AsnAttestation,
        remote_ip: [u8; 4],
        hw_att: &attestation::HardwareAttestation,
        hw_verifier: &impl attestation::HardwareQuoteVerifier,
        expected_nonce: [u8; 16],
        now_ms: u64,
        lookup_a: impl Fn([u8; 4]) -> Option<u32>,
        lookup_b: Option<&dyn Fn([u8; 4]) -> Option<u32>>,
    ) -> Result<attestation::AttestationTier, String> {
        if asn_att.ip != remote_ip {
            return Err("IP de la attestación ASN no coincide con la IP remota observada".into());
        }
        self.insert_attested(
            profile,
            nonce,
            policy,
            vk,
            asn_att,
            hw_att,
            hw_verifier,
            expected_nonce,
            now_ms,
            lookup_a,
            lookup_b,
        )
    }

    /// Admisión endurecida (iter-47): exige `PoW` + attestación firmada de ASN
    /// (verificada contra fuente externa única o consenso dual S-57) +
    /// attestación de hardware + tope anti-Sybil por ASN.
    ///
    /// # Errors
    /// Devuelve [`admission::AdmissionError`] si falla la `PoW` o el tope/coherencia
    /// de ASN, o un mensaje de attestación si falla ASN/hardware.
    #[allow(clippy::too_many_arguments)]
    pub fn insert_attested(
        &mut self,
        profile: NodeProfile,
        nonce: u64,
        policy: &admission::AdmissionPolicy,
        vk: &ed25519_dalek::VerifyingKey,
        asn_att: &attestation::AsnAttestation,
        hw_att: &attestation::HardwareAttestation,
        hw_verifier: &impl attestation::HardwareQuoteVerifier,
        expected_nonce: [u8; 16],
        now_ms: u64,
        lookup_a: impl Fn([u8; 4]) -> Option<u32>,
        lookup_b: Option<&dyn Fn([u8; 4]) -> Option<u32>>,
    ) -> Result<attestation::AttestationTier, String> {
        // Identidad = clave: las attestaciones fijan `node_id = blake3(vk)`. Sin
        // esta atadura una sola clave atestada podría anunciar perfiles con
        // `node_id` arbitrarios (multiplicidad Sybil).
        let expected_id: [u8; 32] = blake3::hash(vk.as_bytes()).into();
        if profile.node_id.as_slice() != expected_id.as_slice() {
            return Err(
                "node_id del perfil no coincide con la clave atestada (identidad = clave)".into(),
            );
        }
        if asn_att.asn != profile.asn {
            return Err("ASN del perfil no coincide con el ASN firmado".into());
        }
        // FC-07: verificar PoW, coherencia y tope ASN locales ANTES de llamar a
        // fuentes externas (WHOIS/HTTPS) para bloquear amplificación DoS.
        if !admission::pow_satisfies(&profile.node_id, nonce, policy.pow_bits) {
            return Err(admission::AdmissionError::NoPow.to_string());
        }
        let id_bytes: [u8; 32] = profile
            .node_id
            .as_slice()
            .try_into()
            .map_err(|_| "node_id longitud inválida".to_string())?;
        let Some(bucket) = self.local.bucket_of(&NodeId(id_bytes)) else {
            return Err("el propio nodo no puede admitirse en su tabla".into());
        };
        if let Some((_, prev)) = self
            .buckets
            .values()
            .flatten()
            .find(|(_, p)| p.node_id == profile.node_id)
        {
            if prev.asn != profile.asn {
                return Err(admission::AdmissionError::AsnMismatch {
                    seen: prev.asn,
                    claimed: profile.asn,
                }
                .to_string());
            }
        }
        let asn_count = self.buckets.get(&bucket).map_or(0, |m| {
            m.values()
                .filter(|p| p.asn == profile.asn && p.node_id != profile.node_id)
                .count()
        });
        if asn_count >= usize::from(policy.max_per_asn_per_bucket) {
            return Err(admission::AdmissionError::AsnCapExceeded {
                asn: profile.asn,
                cap: policy.max_per_asn_per_bucket,
            }
            .to_string());
        }
        let tier = if let Some(lb) = lookup_b {
            asn_att
                .verify_dual(vk, now_ms, lookup_a, lb)
                .map_err(|e| e.to_string())?;
            attestation::AttestationTier::DualConsensusAsn
        } else {
            asn_att
                .verify(vk, now_ms, lookup_a)
                .map_err(|e| e.to_string())?;
            attestation::AttestationTier::SingleSourceAsn
        };
        hw_verifier
            .verify_hw(hw_att, vk, expected_nonce, now_ms)
            .map_err(|e| e.to_string())?;
        let inserted = self
            .insert_admitted(profile, nonce, policy)
            .map_err(|e| e.to_string())?;
        if !inserted {
            return Err("bucket lleno: nodo no admitido en la tabla de enrutamiento".into());
        }
        Ok(tier)
    }

    /// ISS-3 (iter-10): los `k` más cercanos al objetivo CON diversidad de
    /// ASN (no más de `max_per_asn_per_bucket` del mismo ASN en la selección;
    /// si no se llenan `k` con diversidad, se relaja el tope en una segunda
    /// pasada). Mitiga el eclipse: la vecindad no puede ser de un solo
    /// atacante/ASN.
    #[must_use]
    pub fn closest_diverse(
        &self,
        target: &NodeId,
        k: usize,
        policy: &admission::AdmissionPolicy,
    ) -> Vec<NodeProfile> {
        // distancia XOR real al TARGET (no al nodo local).
        let mut all: Vec<([u8; 32], NodeProfile)> = Vec::new();
        for bucket in self.buckets.values() {
            for profile in bucket.values() {
                if let Ok(id) = profile.node_id.as_slice().try_into() {
                    let d = target.xor_distance(&NodeId(id));
                    all.push((d, profile.clone()));
                }
            }
        }
        all.sort_by_key(|(d, _)| *d);
        let cap = usize::from(policy.max_per_asn_per_bucket).max(1);
        let mut per_asn: std::collections::BTreeMap<u32, usize> = std::collections::BTreeMap::new();
        let mut picked: Vec<NodeProfile> = Vec::new();
        for (_, p) in &all {
            if picked.len() >= k {
                break;
            }
            let c = per_asn.entry(p.asn).or_insert(0);
            if *c < cap {
                *c += 1;
                picked.push(p.clone());
            }
        }
        // segunda pasada relajada si faltan contactos (red pequeña).
        if picked.len() < k {
            let elegidos: std::collections::HashSet<Vec<u8>> =
                picked.iter().map(|p| p.node_id.clone()).collect();
            for (_, p) in &all {
                if picked.len() >= k {
                    break;
                }
                if !elegidos.contains(&p.node_id) {
                    picked.push(p.clone());
                }
            }
        }
        picked
    }

    /// Los `k` contactos más cercanos al objetivo (distancia XOR real al
    /// `target`, Kademlia §2.2; no la distancia al nodo local).
    #[must_use]
    pub fn closest_to(&self, target: &NodeId, k: usize) -> Vec<NodeProfile> {
        let mut all: Vec<([u8; 32], NodeProfile)> = Vec::new();
        for bucket in self.buckets.values() {
            for profile in bucket.values() {
                if let Ok(id) = profile.node_id.as_slice().try_into() {
                    let d = target.xor_distance(&NodeId(id));
                    all.push((d, profile.clone()));
                }
            }
        }
        // Orden lexicográfico de 32 B big-endian = orden entero de XOR.
        all.sort_by_key(|(d, _)| *d);
        all.into_iter().take(k).map(|(_, p)| p).collect()
    }

    /// ISS-3 (iter-10, auditoría): bucket LOCAL de un id candidato (la
    /// misma función que usan `insert`/`insert_admitted` — sin doble hash).
    #[must_use]
    pub fn bucket_of_candidate(&self, id_bytes: &[u8; 32]) -> Option<usize> {
        self.local.bucket_of(&NodeId(*id_bytes))
    }

    /// ISS-3 (iter-10, auditoría): cuántos perfiles de un ASN hay en un
    /// bucket. Permite verificar el tope de diversidad desde fuera.
    #[must_use]
    pub fn count_asn_in_bucket(&self, bucket: usize, asn: u32) -> usize {
        self.buckets
            .get(&bucket)
            .map_or(0, |m| m.values().filter(|p| p.asn == asn).count())
    }

    /// Contactos totales en la tabla.
    #[must_use]
    pub fn len(&self) -> usize {
        self.buckets.values().map(BTreeMap::len).sum()
    }

    /// Actualiza la marca `last_seen_ms` de un peer presente en la tabla.
    pub fn touch(&mut self, id: &NodeId, now_ms: u64) -> bool {
        let Some(bucket) = self.local.bucket_of(id) else {
            return false;
        };
        let dist = self.local.xor_distance(id);
        let exists = self
            .buckets
            .get(&bucket)
            .is_some_and(|m| m.contains_key(&dist));
        if exists {
            self.last_seen.insert((bucket, dist), now_ms);
        }
        exists
    }

    /// Inserción Kademlia LRS/LRU con `PING` antes de evicción y caché de
    /// reemplazo (Maymounkov & Mazières 2002 §2.2; Baumgart & Mies 2007):
    /// - Si ya existe o hay hueco, inserta/actualiza con `now_ms`.
    /// - Si el bucket está lleno, localiza el contacto menos recientemente
    ///   visto y llama a `ping(&lrs)`: si responde vivo, se refresca su marca
    ///   y el candidato pasa a la caché de reemplazo (devuelve `false`); si no
    ///   responde, se evicta y entra el nuevo (devuelve `true`).
    pub fn insert_lru(
        &mut self,
        profile: NodeProfile,
        now_ms: u64,
        ping: impl FnOnce(&NodeProfile) -> bool,
    ) -> bool {
        let Some(id_bytes) = profile.node_id.as_slice().try_into().ok() else {
            return false;
        };
        let id = NodeId(id_bytes);
        let Some(bucket) = self.local.bucket_of(&id) else {
            return false;
        };
        let dist = self.local.xor_distance(&id);
        let bucket_map = self.buckets.entry(bucket).or_default();
        if let std::collections::btree_map::Entry::Occupied(mut e) = bucket_map.entry(dist) {
            e.insert(profile);
            self.last_seen.insert((bucket, dist), now_ms);
            return true;
        }
        if bucket_map.len() < BUCKET_SIZE {
            bucket_map.insert(dist, profile);
            self.last_seen.insert((bucket, dist), now_ms);
            return true;
        }
        let lrs_dist = bucket_map
            .keys()
            .min_by_key(|k| self.last_seen.get(&(bucket, **k)).copied().unwrap_or(0))
            .copied();
        let Some(lrs_dist) = lrs_dist else {
            return false;
        };
        let alive = bucket_map.get(&lrs_dist).is_some_and(ping);
        if alive {
            self.last_seen.insert((bucket, lrs_dist), now_ms);
            let cache = self.replacements.entry(bucket).or_default();
            cache.retain(|(_, p)| p.node_id != profile.node_id);
            if cache.len() >= REPLACEMENT_CACHE_SIZE {
                cache.remove(0);
            }
            cache.push((now_ms, profile));
            false
        } else {
            bucket_map.remove(&lrs_dist);
            self.last_seen.remove(&(bucket, lrs_dist));
            bucket_map.insert(dist, profile);
            self.last_seen.insert((bucket, dist), now_ms);
            true
        }
    }

    /// Admisión endurecida CON política Kademlia LRS/LRU (`PoW` + coherencia
    /// y tope ASN + `PING` antes de evicción + caché de reemplazo, iter-52 /
    /// F-51-07).
    ///
    /// # Errors
    /// [`admission::AdmissionError`] si la `PoW` no alcanza, el `node_id`
    /// cambia de ASN o el bucket excede el tope por ASN.
    pub fn insert_admitted_lru(
        &mut self,
        profile: NodeProfile,
        nonce: u64,
        policy: &admission::AdmissionPolicy,
        now_ms: u64,
        ping: impl FnOnce(&NodeProfile) -> bool,
    ) -> Result<bool, admission::AdmissionError> {
        let Some(id_bytes) = profile.node_id.as_slice().try_into().ok() else {
            return Ok(false);
        };
        let id = NodeId(id_bytes);
        if !admission::pow_satisfies(&profile.node_id, nonce, policy.pow_bits) {
            return Err(admission::AdmissionError::NoPow);
        }
        let Some(bucket) = self.local.bucket_of(&id) else {
            return Ok(false);
        };
        if let Some((_, prev)) = self
            .buckets
            .values()
            .flatten()
            .find(|(_, p)| p.node_id == profile.node_id)
        {
            if prev.asn != profile.asn {
                return Err(admission::AdmissionError::AsnMismatch {
                    seen: prev.asn,
                    claimed: profile.asn,
                });
            }
        }
        let asn_count = self.buckets.get(&bucket).map_or(0, |m| {
            m.values()
                .filter(|p| p.asn == profile.asn && p.node_id != profile.node_id)
                .count()
        });
        if asn_count >= usize::from(policy.max_per_asn_per_bucket) {
            return Err(admission::AdmissionError::AsnCapExceeded {
                asn: profile.asn,
                cap: policy.max_per_asn_per_bucket,
            });
        }
        // FC-08: coherencia ASN también en caché de reemplazo (evita eclipse/spoofing).
        if let Some((_, prev)) = self
            .replacements
            .values()
            .flatten()
            .find(|(_, p)| p.node_id == profile.node_id)
        {
            if prev.asn != profile.asn {
                return Err(admission::AdmissionError::AsnMismatch {
                    seen: prev.asn,
                    claimed: profile.asn,
                });
            }
        }
        let repl_asn_count = self.replacements.get(&bucket).map_or(0, |r| {
            r.iter()
                .filter(|(_, p)| p.asn == profile.asn && p.node_id != profile.node_id)
                .count()
        });
        if repl_asn_count >= usize::from(policy.max_per_asn_per_bucket) {
            return Err(admission::AdmissionError::AsnCapExceeded {
                asn: profile.asn,
                cap: policy.max_per_asn_per_bucket,
            });
        }
        Ok(self.insert_lru(profile, now_ms, ping))
    }

    /// Evicta un contacto muerto y promueve el candidato más reciente de la
    /// caché de reemplazo de su bucket respetando coherencia y diversidad ASN
    /// (Kademlia §2.2, `FC-08`).
    pub fn evict_and_promote(&mut self, id: &NodeId) -> Option<NodeProfile> {
        self.evict_and_promote_with_cap(id, usize::MAX)
    }

    /// Variante de [`Self::evict_and_promote`] con tope explícito por ASN.
    pub fn evict_and_promote_with_cap(
        &mut self,
        id: &NodeId,
        max_per_asn: usize,
    ) -> Option<NodeProfile> {
        let bucket = self.local.bucket_of(id)?;
        let dist = self.local.xor_distance(id);
        let bucket_map = self.buckets.get_mut(&bucket)?;
        bucket_map.remove(&dist)?;
        self.last_seen.remove(&(bucket, dist));
        let cache = self.replacements.get_mut(&bucket)?;
        while let Some((ts_ms, candidate)) = cache.pop() {
            let asn_count = bucket_map
                .values()
                .filter(|p| p.asn == candidate.asn)
                .count();
            if asn_count >= max_per_asn {
                continue;
            }
            let cand_bytes: [u8; 32] = candidate.node_id.as_slice().try_into().ok()?;
            let cand_dist = self.local.xor_distance(&NodeId(cand_bytes));
            bucket_map.insert(cand_dist, candidate.clone());
            self.last_seen.insert((bucket, cand_dist), ts_ms);
            return Some(candidate);
        }
        None
    }

    /// Contactos en la caché de reemplazo de un bucket.
    #[must_use]
    pub fn replacement_len(&self, bucket: usize) -> usize {
        self.replacements.get(&bucket).map_or(0, Vec::len)
    }

    /// Tabla vacía.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod lru_tests {
    use super::*;

    fn peer(seed: u8) -> (NodeId, NodeProfile) {
        let mut id = [0_u8; 32];
        id[0] = 0x80; // todos en bucket 255 respecto a local = zero (FC-16)
        id[31] = seed;
        let p = NodeProfile {
            node_id: id.to_vec(),
            asn: u32::from(seed),
            ..NodeProfile::default()
        };
        (NodeId(id), p)
    }

    #[test]
    fn insert_lru_ping_vivo_va_a_replacement_y_muerto_evicta_lrs() {
        let mut rt = RoutingTable::new(NodeId::zero());
        for i in 1..=20_u8 {
            let (_, p) = peer(i);
            assert!(rt.insert_lru(p, u64::from(i) * 10, |_| true));
        }
        assert_eq!(rt.len(), BUCKET_SIZE);
        // Refrescar el peer 1 para que el LRS pase a ser el peer 2.
        let (id1, _) = peer(1);
        assert!(rt.touch(&id1, 500));

        let (_, newcomer_a) = peer(30);
        let mut pinged = Vec::new();
        assert!(
            !rt.insert_lru(newcomer_a, 600, |p| {
                pinged.push(p.node_id[31]);
                true
            }),
            "LRS vivo no se evicta"
        );
        assert_eq!(pinged, vec![2]);
        let bucket = rt.bucket_of_candidate(&id1.0).expect("bucket");
        assert_eq!(rt.replacement_len(bucket), 1);

        // Ahora el LRS es peer 3 (peer 2 fue refrescado en t=600).
        let (_, newcomer_b) = peer(31);
        let mut pinged_b = Vec::new();
        assert!(rt.insert_lru(newcomer_b, 700, |p| {
            pinged_b.push(p.node_id[31]);
            false
        }));
        assert_eq!(pinged_b, vec![3]);
        assert_eq!(rt.len(), BUCKET_SIZE);
    }

    #[test]
    fn evict_and_promote_reemplaza_desde_cache_y_insert_admitted_lru_exige_pow() {
        let mut rt = RoutingTable::new(NodeId::zero());
        for i in 1..=20_u8 {
            let (_, p) = peer(i);
            assert!(rt.insert_lru(p, u64::from(i) * 10, |_| true));
        }
        let (_, rep1) = peer(40);
        let (_, rep2) = peer(41);
        assert!(!rt.insert_lru(rep1, 300, |_| true));
        assert!(!rt.insert_lru(rep2, 310, |_| true));
        let (dead_id, _) = peer(5);
        let bucket = rt.bucket_of_candidate(&dead_id.0).expect("bucket");
        assert_eq!(rt.replacement_len(bucket), 2);
        // Promueve el más reciente de la caché de reemplazo (peer 41).
        let promoted = rt.evict_and_promote(&dead_id).expect("promovido");
        assert_eq!(promoted.node_id[31], 41);
        assert_eq!(rt.replacement_len(bucket), 1);
        assert_eq!(rt.len(), BUCKET_SIZE);

        // insert_admitted_lru rechaza nonce sin PoW y acepta con PoW válida.
        let mut rt2 = RoutingTable::new(NodeId::zero());
        let policy = admission::AdmissionPolicy {
            pow_bits: 4,
            max_per_asn_per_bucket: 2,
        };
        let (_, cand) = peer(77);
        let bad_nonce = (0_u64..1000)
            .find(|&n| !admission::pow_satisfies(&cand.node_id, n, policy.pow_bits))
            .expect("bad nonce");
        assert!(matches!(
            rt2.insert_admitted_lru(cand.clone(), bad_nonce, &policy, 100, |_| true),
            Err(admission::AdmissionError::NoPow)
        ));
        let good_nonce = (0_u64..10_000)
            .find(|&n| admission::pow_satisfies(&cand.node_id, n, policy.pow_bits))
            .expect("good nonce");
        assert_eq!(
            rt2.insert_admitted_lru(cand, good_nonce, &policy, 100, |_| true),
            Ok(true)
        );
    }
}

/// Fuentes de bootstrap sin autoridad (S-17).
///
/// Lista estática de relays + peers conocidos del último ledger; el nodo
/// valida respuestas contra el perfil firmado y descarta las que no responden
/// con perfiles consistentes.
#[derive(Debug, Clone)]
pub struct BootstrapConfig {
    /// Relays de origen (§7.5; ocultan la topología cliente-etapa).
    pub relays: Vec<String>,
    /// Nodos semilla de la época anterior (del snapshot certificado del ledger).
    pub seeds_from_ledger: Vec<NodeId>,
    /// Número mínimo de respuestas antes de publicar el propio perfil.
    pub min_observations: usize,
}

impl BootstrapConfig {
    /// El bootstrap es seguro para publicar tras observar suficientes peers.
    #[must_use]
    pub const fn ready_to_publish(&self, observations: usize) -> bool {
        observations >= self.min_observations
    }
}
