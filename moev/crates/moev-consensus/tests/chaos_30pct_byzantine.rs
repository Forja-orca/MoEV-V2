//! Escenario Spec v1.0 (§9, RF6): `n = 13, f = 4` (`4/13 = 30.8 %` bizantinos).
//!
//! Verifica bajo `HotStuff-2` (`TwoChain`, `ADR-022`):
//! 1. 4 réplicas bizantinas (`30.8 %`) enviando `ViewChange`s no pueden avanzar
//!    la vista de los 9 honestos ni forjar un `high_qc`.
//! 2. Un bloque propuesto por un nodo foráneo o un fork que viole `SafeNode`
//!    (`locked`) es rechazado por los honestos.
//! 3. Un voto sobre un bloque desconocido o fuera de `FUTURE_HEIGHT_WINDOW` es
//!    rechazado (`on_vote` anti-OOM / anti-envenenamiento).
//! 4. Los 9 honestos (`2f+1 = 9`) sí avanzan la vista vía quórum TC, extienden
//!    la cadena y comprometen las mismas alturas bit a bit.

use ed25519_dalek::SigningKey;
use moev_consensus::{
    Block, ConsensusConfig, ConsensusError, HotStuffState, NodeId, ViewChange, Vote, HASH_LEN, QC,
};
use std::collections::BTreeMap;

const N: usize = 13;
const F: usize = 4;

fn build_13() -> (Vec<SigningKey>, Vec<HotStuffState>) {
    let cfg = ConsensusConfig { n: N, f: F };
    cfg.validate().expect("n=13, f=4 válido");
    assert_eq!(cfg.quorum(), 9);
    let keys: Vec<SigningKey> = (0..N)
        .map(|i| {
            let mut seed = [0_u8; 32];
            seed[0..8].copy_from_slice(&(0x30B0_u64 + i as u64).to_le_bytes());
            SigningKey::from_bytes(&seed)
        })
        .collect();
    let committee: BTreeMap<_, _> = keys
        .iter()
        .enumerate()
        .map(|(i, k)| (NodeId(i as u64), k.verifying_key()))
        .collect();
    let states = keys
        .iter()
        .enumerate()
        .map(|(i, k)| {
            let mut st = HotStuffState::new(cfg, committee.clone(), NodeId(i as u64), k.clone())
                .expect("st");
            st.install_genesis([0x42; HASH_LEN]);
            st
        })
        .collect();
    (keys, states)
}

#[test]
fn thirty_pct_byzantine_13_nodes_safety_and_liveness() {
    let (keys, mut states) = build_13();
    let genesis = states[0].blocks.keys().next().copied().expect("genesis");
    let honest = 0..9_usize;
    let byz = 9..13_usize; // 4/13 = 30.8% bizantinos

    // 1. 4 bizantinos NO pueden avanzar la vista ni con firmas válidas (falta 2f+1 = 9).
    let byz_vcs: Vec<ViewChange> = byz
        .clone()
        .map(|i| states[i].sign_new_view(1, NodeId(0), &keys[i]))
        .collect();
    for h in honest.clone() {
        for vc in &byz_vcs {
            states[h].apply_view_change(vc).expect("buffer válido");
        }
        assert_eq!(states[h].view, 0, "4/13 no deben avanzar la vista");
    }
    assert_eq!(
        states[0].apply_view_change_quorum(&byz_vcs),
        Err(ConsensusError::NoQuorum)
    );

    // 2. Voto sobre bloque desconocido y altura futura son rechazados.
    let ghost_vote = Vote::sign(&[0xEE; HASH_LEN], 1, NodeId(9), &keys[9]);
    assert_eq!(
        states[0].on_vote(&ghost_vote),
        Err(ConsensusError::InvalidProposal)
    );
    let far_vote = Vote::sign(&genesis, 100, NodeId(9), &keys[9]);
    assert_eq!(states[0].on_vote(&far_vote), Err(ConsensusError::BadHeight));
    let outsider = Block {
        height: 1,
        parent: genesis,
        payload_hash: [1; HASH_LEN],
        proposer: NodeId(999),
    };
    assert_eq!(
        states[0].on_proposal(&outsider),
        Err(ConsensusError::BadVoter)
    );

    // 3. Los 9 honestos avanzan vista via TC real (quórum 9/13) y construyen 4 bloques.
    let honest_vcs: Vec<ViewChange> = honest
        .clone()
        .map(|i| states[i].sign_new_view(1, NodeId(0), &keys[i]))
        .collect();
    for h in honest.clone() {
        states[h]
            .apply_view_change_quorum(&honest_vcs)
            .expect("quórum 9/13");
        assert_eq!(states[h].view, 1);
    }

    let mut parent = genesis;
    let mut b1_hash = [0_u8; HASH_LEN];
    let mut b2_hash = [0_u8; HASH_LEN];
    let mut qc1_saved: Option<QC> = None;
    for height in 1..=4_u64 {
        let block = Block {
            height,
            parent,
            payload_hash: blake3::hash(&height.to_le_bytes()).into(),
            proposer: NodeId(0),
        };
        let bhash = block.hash();
        let votes: Vec<Vote> = honest
            .clone()
            .map(|h| states[h].on_proposal(&block).expect("propuesta honesta"))
            .collect();
        let qc = QC {
            block: bhash,
            height,
            votes,
        };
        for h in honest.clone() {
            states[h].on_qc(&qc).expect("QC honesto");
        }
        if height == 1 {
            b1_hash = bhash;
            qc1_saved = Some(qc);
        } else if height == 2 {
            b2_hash = bhash;
        }
        parent = bhash;
    }

    // 4. Todos los honestos comprometen las alturas 1 y 2 de forma idéntica bajo TwoChain.
    for h in honest.clone() {
        assert_eq!(states[h].committed_height, 2);
        assert_eq!(states[h].committed.get(&1), Some(&b1_hash));
        assert_eq!(states[h].committed, states[0].committed);
    }

    // 5. SafeNode: fork en altura 3 (> committed_height 2) intentando extender b2
    // (contra locked en b3) es rechazado con InvalidProposal.
    let fork = Block {
        height: 3,
        parent: b2_hash,
        payload_hash: [0xFA; HASH_LEN],
        proposer: NodeId(9),
    };
    assert_eq!(
        states[0].on_proposal(&fork),
        Err(ConsensusError::InvalidProposal)
    );

    // 6. Alterar high_qc tras firmar un ViewChange falla por firma inválida (ADR-022).
    let mut tampered = states[9].sign_new_view(2, NodeId(1), &keys[9]);
    tampered.high_qc = qc1_saved;
    assert_eq!(
        states[0].apply_view_change(&tampered),
        Err(ConsensusError::BadSignature)
    );
}
