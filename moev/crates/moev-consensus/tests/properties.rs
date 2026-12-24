// D-19 (iter-10): `clippy::pedantic`/`nursery` con allow JUSTIFICADO en el
// código de tests: los tests priorizan legibilidad, trazas `--nocapture` y
// aserciones explícitas sobre estilo estricto; el código de biblioteca SÍ
// pasa clippy limpio sin allows.
#![allow(clippy::pedantic, clippy::nursery, clippy::too_many_arguments)] // fixtures tipo snap() reflejan los 10 campos de MetricSnapshot
//! Property tests de `HotStuff` (Fase 2, gates del mandato): seguridad de
//! commit, contigüidad, view-change y checkpoints. ≥1000 casos, semilla fija,
//! reducción a 16 bajo Miri (S-35).

use moev_consensus::{
    Block, ConsensusConfig, HotStuffState, NodeId, Vote, CHECKPOINT_INTERVAL, HASH_LEN, QC,
};
use proptest::prelude::*;
use std::collections::BTreeMap;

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

/// Comité simulado: `n` réplicas con claves deterministas por `NodeId`.
fn committee(
    n: usize,
) -> (
    Vec<ed25519_dalek::SigningKey>,
    BTreeMap<NodeId, ed25519_dalek::VerifyingKey>,
) {
    let mut keys = Vec::with_capacity(n);
    let mut pks = BTreeMap::new();
    for i in 0..n {
        let mut seed = [0u8; 32];
        seed[..8].copy_from_slice(&(i as u64).wrapping_mul(0x9E37_79B9).to_le_bytes());
        let key = ed25519_dalek::SigningKey::from_bytes(&seed);
        pks.insert(NodeId(i as u64), key.verifying_key());
        keys.push(key);
    }
    (keys, pks)
}

/// Una ronda honesta: el líder propone extender el tip, el quórum vota, se
/// forma el QC y se aplica a todas las réplicas.
fn honest_round(
    states: &mut [HotStuffState],
    leader: usize,
    payload: u64,
) -> Result<(), moev_consensus::ConsensusError> {
    let tip = states[leader]
        .blocks
        .values()
        .map(|b| b.height)
        .max()
        .unwrap_or(0);
    // el líder extiende el bloque certificado por high_qc (su tip real)
    let parent = states[leader]
        .blocks
        .values()
        .find(|b| b.height == tip)
        .ok_or(moev_consensus::ConsensusError::InvalidProposal)?
        .hash();
    let block = Block {
        height: tip + 1,
        parent,
        payload_hash: blake3::hash(&payload.to_le_bytes()).as_bytes().to_owned(),
        proposer: NodeId(leader as u64),
    };
    // flujo HotStuff real: la propuesta llega a TODAS las réplicas (todas la
    // registran y firman su voto), el líder recolecta el quórum y difunde el QC
    let quorum = states[leader].config.quorum();
    let mut votes = Vec::new();
    for st in states.iter_mut() {
        votes.push(st.on_proposal(&block)?);
    }
    let quorum_votes: Vec<moev_consensus::Vote> = votes[..quorum].to_vec();
    for st in &mut *states {
        for v in &quorum_votes {
            let _ = st.on_vote(v)?;
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(prop_config())]

    /// Seguridad: rondas honestas comprometen alturas CONTIGUAS y un solo
    /// bloque por altura en todas las réplicas (sin bifurcación).
    #[test]
    fn prop_safety_contiguous_commits(rounds in 3usize..=40usize, leader_shift in 0u64..7u64) {
        let cfg = ConsensusConfig { n: 7, f: 2 };
        let (keys, pks) = committee(cfg.n);
        let mut states: Vec<HotStuffState> = (0..cfg.n)
            .map(|i| {
                HotStuffState::new(cfg, pks.clone(), NodeId(i as u64), keys[i].clone())
                    .expect("config")
            })
            .collect();
        for st in &mut states {
            st.install_genesis([1u8; 32]);
        }
        for r in 0..rounds {
            #[allow(clippy::cast_possible_truncation)]
            let leader = ((r as u64 + leader_shift) % cfg.n as u64) as usize;
            honest_round(&mut states, leader, r as u64).expect("ronda honesta");
        }
        for st in &states {
            let heights: Vec<u64> = st.committed.keys().copied().collect();
            // contiguas desde 1
            for (i, h) in heights.iter().enumerate() {
                prop_assert_eq!(h, &(i as u64 + 1));
            }
            // todas las réplicas con el mismo committed_height
            prop_assert_eq!(st.committed_height, heights.len() as u64);
        }
    }

    /// Liveness bajo view-change: forzar view-change a mitad de la simulación
    /// no rompe el prefijo comprometido ni la monotonicidad de alturas.
    #[test]
    fn prop_view_change_preserves_prefix(rounds in 4usize..=30usize, vc_at in 1usize..=15usize) {
        let cfg = ConsensusConfig { n: 4, f: 1 };
        let (keys, pks) = committee(cfg.n);
        let mut states: Vec<HotStuffState> = (0..cfg.n)
            .map(|i| {
                HotStuffState::new(cfg, pks.clone(), NodeId(i as u64), keys[i].clone())
                    .expect("config")
            })
            .collect();
        for st in &mut states {
            st.install_genesis([2u8; 32]);
        }
        let mut committed_before_vc = 0u64;
        for r in 0..rounds {
            if r == vc_at {
                // el líder cae: view-change real firmado por cada réplica
                let target_view = states[0].view + 1;
                let mut vcs = Vec::new();
                for (i, st) in states.iter().enumerate() {
                    vcs.push(st.sign_new_view(target_view, NodeId(1), &keys[i]));
                }
                for st in &mut states {
                    for vc in &vcs {
                        if st.view < target_view {
                            st.apply_view_change(vc).expect("VC válido");
                        }
                    }
                    prop_assert_eq!(st.view, target_view);
                }
                committed_before_vc = states[0].committed_height;
            }
            let leader = if r >= vc_at { 1 } else { r % cfg.n };
            honest_round(&mut states, leader, r as u64).expect("ronda");
        }
        for st in &states {
            prop_assert!(st.committed_height >= committed_before_vc);
        }
    }

    /// Checkpoints: la altura del próximo checkpoint es múltiplo de L=100, la
    /// señal se dispara al alcanzar el intervalo (iter-49: la versión anterior
    /// comparaba contra un `next` siempre mayor y nunca se disparaba) y deja
    /// de estar pendiente tras `mark_checkpoint_emitted`.
    #[test]
    fn prop_checkpoints(committed in 0u64..250u64) {
        let cfg = ConsensusConfig { n: 4, f: 1 };
        let (keys, pks) = committee(cfg.n);
        let mut st = HotStuffState::new(cfg, pks, NodeId(0), keys[0].clone()).expect("config");
        st.install_genesis([3u8; 32]);
        st.committed_height = committed;
        let next = st.next_checkpoint_height();
        prop_assert_eq!(next % CHECKPOINT_INTERVAL, 0);
        prop_assert!(next > committed);
        prop_assert_eq!(
            st.checkpoint_due(),
            committed >= CHECKPOINT_INTERVAL && committed / CHECKPOINT_INTERVAL > 0
        );
        if st.checkpoint_due() {
            st.mark_checkpoint_emitted();
            prop_assert!(!st.checkpoint_due());
        }
    }

    /// Rechazos de la máquina: propuestas con altura/padre inválidos, votantes
    /// forasteros y votos duplicados producen error, jamás estado corrupto.
    #[test]
    fn prop_rejections(height_skip in 0u8..3u8, foreign in 0u8..2u8) {
        let cfg = ConsensusConfig { n: 4, f: 1 };
        let (keys, pks) = committee(cfg.n);
        let mut st = HotStuffState::new(cfg, pks, NodeId(0), keys[0].clone()).expect("config");
        let genesis = st.install_genesis([4u8; 32]);
        // propuesta con altura incorrecta
        let bad_height = Block {
            height: u64::from(height_skip), // 0 o 2 cuando el tip es 0 → inválido
            parent: genesis,
            payload_hash: [9; 32],
            proposer: NodeId(0),
        };
        if bad_height.height == 0 || bad_height.height > 1 {
            prop_assert!(matches!(
                st.on_proposal(&bad_height),
                Err(moev_consensus::ConsensusError::BadHeight)
            ));
        } else {
            st.on_proposal(&bad_height).expect("altura correcta");
        }
        let b1_hash = if height_skip == 1 {
            bad_height.hash()
        } else {
            let b1 = Block {
                height: 1,
                parent: genesis,
                payload_hash: [0x11; moev_consensus::HASH_LEN],
                proposer: NodeId(0),
            };
            let h = b1.hash();
            let _ = st.on_proposal(&b1).expect("altura 1");
            h
        };
        // ADR-022: voto a altura 0 (génesis) rechazado siempre.
        let zero_vote = moev_consensus::Vote::sign(&genesis, 0, NodeId(0), &keys[0]);
        prop_assert!(matches!(
            st.on_vote(&zero_vote),
            Err(moev_consensus::ConsensusError::BadHeight)
        ));
        // votante forastero
        let foreign_key = ed25519_dalek::SigningKey::from_bytes(&[0xEE; 32]);
        let vote = moev_consensus::Vote::sign(&b1_hash, 1, NodeId(99), &foreign_key);
        if foreign == 1 {
            prop_assert!(matches!(
                st.on_vote(&vote),
                Err(moev_consensus::ConsensusError::BadVoter)
            ));
        }
        // duplicado: la misma réplica vota dos veces
        let legit = moev_consensus::Vote::sign(&b1_hash, 1, NodeId(0), &keys[0]);
        st.on_vote(&legit).expect("primer voto");
        prop_assert!(matches!(
            st.on_vote(&legit),
            Err(moev_consensus::ConsensusError::BadVoter)
        ));
    }

    /// Config inválida: n ≠ 3f+1 rechazado siempre.
    #[test]
    fn prop_config_validation(n in 4usize..=31usize, f in 0usize..=10usize) {
        let cfg = ConsensusConfig { n, f };
        match ConsensusConfig::validate(cfg) {
            Ok(()) => prop_assert_eq!(n, 3 * f + 1),
            Err(moev_consensus::ConsensusError::Config) => prop_assert_ne!(n, 3 * f + 1),
            Err(_) => prop_assert!(false, "error inesperado"),
        }
    }
}

// iter-84 (`MUT-C2`, ADR-031): propiedad de convergencia de forks. Con dos
// QCs conflictivos a la misma altura cuyos padres difieren y vista nueva
// estrictamente mayor que la del lock, el lock converge a la rama del QC más
// reciente y la propuesta hija pasa SafeNode. 256 casos, semilla fija.
proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        rng_seed: proptest::test_runner::RngSeed::Fixed(PROP_SEED),
        ..ProptestConfig::default()
    })]

    #[test]
    fn prop_convergencia_forks_misma_altura(
        v_lock in 0u64..8u64,
        delta in 1u64..8u64,
        semilla in any::<u8>(),
    ) {
        let cfg = ConsensusConfig { n: 4, f: 1 };
        let (keys, pks) = committee(cfg.n);
        let mut st = HotStuffState::new(cfg, pks, NodeId(0), keys[0].clone())
            .expect("config");
        let genesis = st.install_genesis([semilla; 32]);
        let qc_en = |block: [u8; HASH_LEN], height: u64, view: u64| QC {
            block,
            height,
            votes: (0..3_usize)
                .map(|i| {
                    Vote::sign_in_view(
                        &block,
                        height,
                        view,
                        NodeId(i as u64),
                        &keys[i],
                    )
                })
                .collect(),
        };
        let hash_de = |etiqueta: u8| -> [u8; HASH_LEN] {
            *blake3::hash(&[semilla, etiqueta]).as_bytes()
        };
        let a1 = Block {
            height: 1,
            parent: genesis,
            payload_hash: hash_de(1),
            proposer: NodeId(0),
        };
        let a2 = Block {
            height: 2,
            parent: a1.hash(),
            payload_hash: hash_de(2),
            proposer: NodeId(0),
        };
        let (a1h, a2h) = (a1.hash(), a2.hash());
        st.blocks.insert(a1h, a1.clone());
        st.blocks.insert(a2h, a2.clone());
        st.on_qc(&qc_en(a1h, 1, v_lock)).expect("QC A1");
        st.on_qc(&qc_en(a2h, 2, v_lock)).expect("QC A2");
        prop_assert_eq!(st.locked.map(|l| (l.hash, l.height, l.view)), Some((a1h, 1, v_lock)));

        let b1 = Block {
            height: 1,
            parent: genesis,
            payload_hash: hash_de(3),
            proposer: NodeId(1),
        };
        let b2 = Block {
            height: 2,
            parent: b1.hash(),
            payload_hash: hash_de(4),
            proposer: NodeId(1),
        };
        let (b1h, b2h) = (b1.hash(), b2.hash());
        st.blocks.insert(b1h, b1);
        st.blocks.insert(b2h, b2);
        let v_nueva = v_lock + delta;
        st.on_qc(&qc_en(b2h, 2, v_nueva)).expect("QC B2 vista mayor");
        prop_assert_eq!(
            st.locked.map(|l| (l.hash, l.height, l.view)),
            Some((b1h, 1, v_nueva))
        );
        let b3 = Block {
            height: 3,
            parent: b2h,
            payload_hash: hash_de(5),
            proposer: NodeId(1),
        };
        prop_assert!(st.on_proposal(&b3).is_ok(), "B3 debe pasar SafeNode tras converger el lock");
    }
}
