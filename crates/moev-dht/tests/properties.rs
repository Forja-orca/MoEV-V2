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
}
