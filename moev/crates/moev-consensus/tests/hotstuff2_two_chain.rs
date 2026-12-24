// Tests de la regla two-chain de HotStuff-2 (Malkhi & Nayak 2023, ADR-021).
#![forbid(unsafe_code)]
#![allow(clippy::pedantic, clippy::nursery)]

use ed25519_dalek::SigningKey;
use moev_consensus::{
    Block, CommitRule, ConsensusConfig, ConsensusError, HotStuffState, LockedQC, NodeId, Vote,
    HASH_LEN, QC,
};
use std::collections::BTreeMap;

struct Comite {
    states: Vec<HotStuffState>,
    keys: Vec<SigningKey>,
}

fn comite_hs2() -> Comite {
    let keys: Vec<SigningKey> = (0..4)
        .map(|i| {
            let mut seed = [0_u8; 32];
            seed[..8].copy_from_slice(&(0xB0B_u64 + i).to_le_bytes());
            SigningKey::from_bytes(&seed)
        })
        .collect();
    let committee: BTreeMap<NodeId, ed25519_dalek::VerifyingKey> = (0..4)
        .map(|i| (NodeId(i as u64), keys[i].verifying_key()))
        .collect();
    let states = (0..4)
        .map(|i| {
            HotStuffState::new_hotstuff2(
                ConsensusConfig { n: 4, f: 1 },
                committee.clone(),
                NodeId(i as u64),
                keys[i].clone(),
            )
            .expect("comité HotStuff-2")
        })
        .collect();
    Comite { states, keys }
}

fn make_qc(keys: &[SigningKey], block: [u8; HASH_LEN], height: u64) -> QC {
    QC {
        block,
        height,
        votes: (0..3)
            .map(|i| Vote::sign(&block, height, NodeId(i as u64), &keys[i]))
            .collect(),
    }
}

#[test]
fn hotstuff2_two_chain_requiere_dos_qcs_consecutivos() {
    let mut c = comite_hs2();
    assert_eq!(c.states[0].commit_rule, CommitRule::TwoChain);
    let genesis = c.states[0].install_genesis([0; HASH_LEN]);

    let b1 = Block {
        height: 1,
        parent: genesis,
        payload_hash: [1; HASH_LEN],
        proposer: NodeId(0),
    };
    let h1 = b1.hash();
    let _ = c.states[0].on_proposal(&b1).expect("b1");
    let qc1 = make_qc(&c.keys, h1, 1);
    c.states[0].on_qc(&qc1).expect("qc1");
    assert_eq!(c.states[0].committed_height, 0, "1 QC solo bloquea génesis");

    let b2 = Block {
        height: 2,
        parent: h1,
        payload_hash: [2; HASH_LEN],
        proposer: NodeId(0),
    };
    let h2 = b2.hash();
    let _ = c.states[0].on_proposal(&b2).expect("b2");
    let qc2 = make_qc(&c.keys, h2, 2);
    c.states[0].on_qc(&qc2).expect("qc2");
    assert_eq!(
        c.states[0].committed_height, 0,
        "QC(b1)+QC(b2) comprometen abuelo (génesis, h=0), aún no b1"
    );
    assert_eq!(
        c.states[0].locked,
        Some(LockedQC {
            hash: h1,
            height: 1,
            view: 0
        })
    );

    let b3 = Block {
        height: 3,
        parent: h2,
        payload_hash: [3; HASH_LEN],
        proposer: NodeId(0),
    };
    let h3 = b3.hash();
    let _ = c.states[0].on_proposal(&b3).expect("b3");
    let qc3 = make_qc(&c.keys, h3, 3);
    c.states[0].on_qc(&qc3).expect("qc3");
    assert_eq!(
        c.states[0].committed_height, 1,
        "QC(b2)+QC(b3) comprometen b1"
    );
    assert_eq!(c.states[0].committed.get(&1), Some(&h1));
    assert_eq!(
        c.states[0].locked,
        Some(LockedQC {
            hash: h2,
            height: 2,
            view: 0
        })
    );
}

#[test]
fn hotstuff2_sin_qc_en_padre_no_commitea_abuelo() {
    let mut c = comite_hs2();
    let genesis = c.states[0].install_genesis([0; HASH_LEN]);

    let b1 = Block {
        height: 1,
        parent: genesis,
        payload_hash: [0x10; HASH_LEN],
        proposer: NodeId(0),
    };
    let b2 = Block {
        height: 2,
        parent: b1.hash(),
        payload_hash: [0x20; HASH_LEN],
        proposer: NodeId(0),
    };
    let b3 = Block {
        height: 3,
        parent: b2.hash(),
        payload_hash: [0x30; HASH_LEN],
        proposer: NodeId(0),
    };
    let _ = c.states[0].on_proposal(&b1).expect("b1");
    let _ = c.states[0].on_proposal(&b2).expect("b2");
    let _ = c.states[0].on_proposal(&b3).expect("b3");

    // Solo QC(b3): b2 NO tiene QC propio -> b1 NO se compromete en TwoChain.
    let qc3 = make_qc(&c.keys, b3.hash(), 3);
    c.states[0].on_qc(&qc3).expect("qc3");
    assert_eq!(c.states[0].committed_height, 0);
    assert!(!c.states[0].committed.contains_key(&1));
}

#[test]
fn hotstuff2_rechaza_high_qc_fabricado_en_view_change() {
    let mut c = comite_hs2();
    let _ = c.states[0].install_genesis([0; HASH_LEN]);
    let mut vc = c.states[3].sign_new_view(1, NodeId(1), &c.keys[3]);
    vc.high_qc = Some(QC {
        block: [0xAB; HASH_LEN],
        height: 55,
        votes: Vec::new(),
    });
    assert_eq!(
        c.states[0].apply_view_change(&vc),
        Err(ConsensusError::BadSignature)
    );
    let mut forged = c.states[3].clone();
    forged.high_qc = Some(QC {
        block: [0xAB; HASH_LEN],
        height: 55,
        votes: Vec::new(),
    });
    let vc_noq = forged.sign_new_view(1, NodeId(1), &c.keys[3]);
    assert_eq!(
        c.states[0].apply_view_change(&vc_noq),
        Err(ConsensusError::NoQuorum)
    );
    assert_eq!(c.states[0].view, 0);
}

#[test]
fn default_commit_rule_es_two_chain_y_one_chain_es_opt_in() {
    let keys: Vec<SigningKey> = (0..4)
        .map(|i| {
            let mut seed = [0_u8; 32];
            seed[..8].copy_from_slice(&(0xC0C_u64 + i).to_le_bytes());
            SigningKey::from_bytes(&seed)
        })
        .collect();
    let committee: BTreeMap<NodeId, ed25519_dalek::VerifyingKey> = (0..4)
        .map(|i| (NodeId(i as u64), keys[i].verifying_key()))
        .collect();
    assert_eq!(CommitRule::default(), CommitRule::TwoChain);
    let st_default = HotStuffState::new(
        ConsensusConfig { n: 4, f: 1 },
        committee.clone(),
        NodeId(0),
        keys[0].clone(),
    )
    .expect("default HotStuffState");
    assert_eq!(st_default.commit_rule, CommitRule::TwoChain);
    let st_legacy = HotStuffState::new_one_chain(
        ConsensusConfig { n: 4, f: 1 },
        committee,
        NodeId(0),
        keys[0].clone(),
    )
    .expect("opt-in legacy OneChain");
    assert_eq!(st_legacy.commit_rule, CommitRule::OneChain);
}
