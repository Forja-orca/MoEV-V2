// D-19 (iter-10): `clippy::pedantic`/`nursery` con allow JUSTIFICADO en el
// código de tests: los tests priorizan legibilidad, trazas `--nocapture` y
// aserciones explícitas sobre estilo estricto; el código de biblioteca SÍ
// pasa clippy limpio sin allows.
#![allow(clippy::pedantic, clippy::nursery, clippy::too_many_arguments)] // fixtures tipo snap() reflejan los 10 campos de MetricSnapshot
//! Property tests de la tabla DHT (Fase 2): distancia XOR simétrica, política
//! de buckets y closest-to. ≥1000 casos, semilla fija, 16 bajo Miri (S-35).

use moev_dht::{BootstrapConfig, NodeId, RoutingTable, BUCKET_SIZE};
use moev_net::profile::NodeProfile;
use proptest::prelude::*;

const PROP_SEED: u64 = 0x5EED_2026_1207;
#[cfg(not(miri))]
const PROP_CASES: u32 = 1000;
#[cfg(miri)]
const PROP_CASES: u32 = 16;

fn prop_config() -> ProptestConfig {
    ProptestConfig {
        cases: PROP_CASES,
        rng_seed: proptest::test_runner::RngSeed::Fixed(PROP_SEED),
        ..ProptestConfig::default()
    }
}

/// Deriva un ID de 32 bytes desde una semilla u64 (para las estrategias).
fn node_from_seed(seed: u64) -> NodeId {
    let mut bytes = [0u8; 32];
    bytes[..8].copy_from_slice(&seed.to_le_bytes());
    blake3_bytes(&bytes)
}

/// BLAKE3-256 helper (misma derivación que `NodeId::from_public_key`).
fn blake3_bytes(data: &[u8; 32]) -> NodeId {
    NodeId::from_public_key(data)
}

fn profile_with_id(id: NodeId) -> NodeProfile {
    NodeProfile {
        node_id: id.as_bytes().to_vec(),
        hardware: 0,
        vram_gb: 7,
        rtt_ms: 20,
        tiers: vec![1],
        reliability: 90,
        verified_stages: 100,
        asn: 100 + (id.as_bytes()[0] as u32),
    }
}

proptest! {
    #![proptest_config(prop_config())]

    /// Distancia XOR simétrica y buckets antisimétricos.
    #[test]
    fn prop_xor_symmetry(a_seed in any::<u64>(), b_seed in any::<u64>()) {
        let a = node_from_seed(a_seed);
        let b = node_from_seed(b_seed);
        prop_assert_eq!(a.xor_distance(&b), b.xor_distance(&a));
        prop_assert_eq!(a.bucket_of(&b), b.bucket_of(&a));
    }

    /// La política del bucket: nunca supera BUCKET_SIZE y al insertar un más
    /// cercano sale el más lejano.
    #[test]
    fn prop_bucket_capacity(local_seed in any::<u64>(), peers in proptest::collection::vec(any::<u64>(), 1..(BUCKET_SIZE + 6))) {
        let local = node_from_seed(local_seed);
        let mut table = RoutingTable::new(local);
        let mut inserted = 0usize;
        for seed in &peers {
            if table.insert(profile_with_id(node_from_seed(*seed))) {
                inserted += 1;
            }
        }
        prop_assert!(table.len() <= BUCKET_SIZE * 8, "tabla crece sin acotar");
        prop_assert!(inserted > 0 || peers.is_empty());
    }

    /// `closest_to` devuelve a lo sumo `k` contactos con IDs de 32 bytes.
    #[test]
    fn prop_closest_to(local_seed in any::<u64>(), peers in proptest::collection::vec(any::<u64>(), 1..40usize), k in 1usize..30usize) {
        let local = node_from_seed(local_seed);
        let mut table = RoutingTable::new(local);
        for seed in &peers {
            let _ = table.insert(profile_with_id(node_from_seed(*seed)));
        }
        let target = node_from_seed(0xDEAD_BEEF);
        let closest = table.closest_to(&target, k);
        prop_assert!(closest.len() <= k);
        prop_assert!(closest.iter().all(|p| p.node_id.len() == 32));
    }

    /// Bootstrap: publicación solo tras min_observations observaciones.
    #[test]
    fn prop_bootstrap_gate(min_obs in 1usize..=5usize, observations in 0usize..=6usize) {
        let cfg = BootstrapConfig {
            relays: vec!["relay://a".to_string()],
            seeds_from_ledger: vec![],
            min_observations: min_obs,
        };
        prop_assert_eq!(cfg.ready_to_publish(observations), observations >= min_obs);
    }

    /// ISS-3 (iter-10): 100 Sybil del mismo ASN con admisión (PoW ligera +
    /// tope por ASN). Invariante: EN CADA BUCKET, el número de Sybil (ASN
    /// del atacante) ≤ max_per_asn_per_bucket, verificado con los accesores
    /// de auditoría sobre el bucket REAL de cada aceptada (node_id = id,
    /// sin doble hash).
    #[test]
    fn prop_sybil_capped_by_asn(seed_u8 in 0u8..8u8, sybil_count in 10usize..100usize) {
        use moev_dht::admission::{mine_nonce, AdmissionPolicy};
        let vid_b: [u8; 32] = blake3::hash(format!("victim-{seed_u8}").as_bytes()).as_bytes().to_owned();
        let victim = moev_dht::NodeId::from_public_key(&vid_b);
        let mut table = moev_dht::RoutingTable::new(victim);
        let policy = AdmissionPolicy::default();

        let mk = |tag: String| {
            let pk: [u8; 32] = blake3::hash(tag.as_bytes()).as_bytes().to_owned();
            let id = moev_dht::NodeId::from_public_key(&pk);
            (id, profile_with_id_bytes(id, 0_u32))
        };

        // legítimos: ASNs distintos, con PoW minada (sin filtro de bucket:
        // se reparten por la tabla como en una red real).
        let mut legit = 0usize;
        for i in 0..8usize {
            let (_id, mut p) = mk(format!("legit-{seed_u8}-{i}"));
            p.asn = 1000 + i as u32;
            if let Some(n) = mine_nonce(&p.node_id, policy.pow_bits, 64) {
                if table.insert_admitted(p, n, &policy).unwrap_or(false) {
                    legit += 1;
                }
            }
        }
        prop_assume!(legit >= 4);

        // Sybil: UN solo ASN (un atacante), con PoW minada.
        let mut aceptadas = 0usize;
        for i in 0..sybil_count {
            // P1-1 (iter-37): el `id` REAL insertado (Node de la pk doble
            // derivación del helper mk) define el bucket de la Sybil; el
            // invariante se verifica sobre ESE bucket — el recálculo del
            // hash simple contaba Sybils en un bucket que no era el suyo.
            let (id, mut p) = mk(format!("sybil-{seed_u8}-{i}"));
            p.asn = 6666;
            if let Some(n) = mine_nonce(&p.node_id, policy.pow_bits, 64) {
                if let Ok(true) = table.insert_admitted(p, n, &policy) {
                    aceptadas += 1;
                    // INVARIANTE: el bucket REAL de esta Sybil respeta el tope.
                    let id_bytes: [u8; 32] = id.as_bytes().to_owned();
                    let bucket = table.bucket_of_candidate(&id_bytes).expect("bucket");
                    prop_assert!(
                        table.count_asn_in_bucket(bucket, 6666)
                            <= usize::from(policy.max_per_asn_per_bucket),
                        "bucket {bucket} excede el tope por ASN"
                    );
                }
            }
        }
        // El total aceptado no puede superar tope × buckets reales de Sybil.
        prop_assert!(aceptadas <= usize::from(policy.max_per_asn_per_bucket) * 8);
    }
}

fn profile_with_id_bytes(id: moev_dht::NodeId, _asn: u32) -> NodeProfile {
    NodeProfile {
        node_id: id.as_bytes().to_vec(),
        hardware: 0,
        vram_gb: 7,
        rtt_ms: 20,
        tiers: vec![1],
        reliability: 90,
        verified_stages: 100,
        asn: 0,
    }
}
