//! Tests focalizados de endurecimiento `PR-J` (`iter-67`) en `moev-consensus`.

use ed25519_dalek::SigningKey;
use moev_consensus::{
    Block, Checkpoint, ConsensusConfig, ConsensusError, HotStuffState, NodeId, SignedCheckpoint,
    Vote, HASH_LEN, QC,
};
use std::collections::BTreeMap;

fn cluster_4() -> (Vec<SigningKey>, Vec<HotStuffState>, [u8; HASH_LEN]) {
    let cfg = ConsensusConfig { n: 4, f: 1 };
    let keys: Vec<SigningKey> = (0..4_u64)
        .map(|i| SigningKey::from_bytes(&[u8::try_from(i + 1).expect("u8"); 32]))
        .collect();
    let committee: BTreeMap<NodeId, _> = keys
        .iter()
        .enumerate()
        .map(|(i, k)| (NodeId(u64::try_from(i).expect("u64")), k.verifying_key()))
        .collect();
    let mut states = Vec::new();
    let mut gen = [0_u8; HASH_LEN];
    for (i, k) in keys.iter().enumerate() {
        let mut st = HotStuffState::new(
            cfg,
            committee.clone(),
            NodeId(u64::try_from(i).expect("u64")),
            k.clone(),
        )
        .expect("state");
        gen = st.install_genesis([0xAA; HASH_LEN]);
        states.push(st);
    }
    (keys, states, gen)
}

#[test]
fn on_timeout_no_adelanta_vista_antes_de_quorum_y_vc_no_muta_high_qc() {
    let (keys, mut states, gen) = cluster_4();
    let b1 = Block {
        height: 1,
        parent: gen,
        payload_hash: [1; HASH_LEN],
        proposer: NodeId(0),
    };
    let h1 = b1.hash();
    let mut votes = Vec::new();
    for (i, st) in states.iter_mut().enumerate() {
        if i < 3 {
            votes.push(st.on_proposal(&b1).expect("prop"));
        }
    }
    let qc1 = QC {
        block: h1,
        height: 1,
        votes,
    };
    states[0].high_qc = Some(qc1);

    let vc0 = states[0].on_timeout(NodeId(1), &keys[0]);
    let vc1 = states[1].on_timeout(NodeId(1), &keys[1]);
    let vc2 = states[2].on_timeout(NodeId(1), &keys[2]);
    assert_eq!(states[0].view, 0, "on_timeout no debe adelantar view");
    assert_eq!(states[1].view, 0);
    assert_eq!(vc0.new_view, 1);
    assert_eq!(vc1.new_view, 1);

    // En la réplica 3, aplicar 1 y 2 VCs (< quorum=3) no avanza view ni high_qc.
    states[3].apply_view_change(&vc0).expect("vc0");
    assert_eq!(states[3].view, 0);
    assert!(states[3].high_qc.is_none(), "high_qc no muta antes de 2f+1");
    states[3].apply_view_change(&vc1).expect("vc1");
    assert_eq!(states[3].view, 0);
    assert!(states[3].high_qc.is_none());
    states[3].apply_view_change(&vc2).expect("vc2");
    assert_eq!(states[3].view, 1);
    assert_eq!(states[3].current_leader, Some(NodeId(1)));
    assert_eq!(states[3].high_qc.as_ref().map(|q| q.height), Some(1));
}

#[test]
fn on_proposal_from_leader_y_quorum_vc_tolera_bizantino_y_qc_unico() {
    let (keys, mut states, gen) = cluster_4();
    let bad_leader = Block {
        height: 1,
        parent: gen,
        payload_hash: [2; HASH_LEN],
        proposer: NodeId(3),
    };
    assert_eq!(
        states[0].on_proposal_from_leader(&bad_leader, NodeId(0)),
        Err(ConsensusError::BadVoter)
    );

    // 3 honest VCs + 1 bad-signature VC: el quórum honesto progresa.
    let vc0 = states[0].sign_new_view(1, NodeId(1), &keys[0]);
    let vc1 = states[1].sign_new_view(1, NodeId(1), &keys[1]);
    let vc2 = states[2].sign_new_view(1, NodeId(1), &keys[2]);
    let mut bad = states[3].sign_new_view(1, NodeId(1), &keys[3]);
    bad.sig[0] ^= 0xff;
    states[0]
        .apply_view_change_quorum(&[bad, vc0, vc1, vc2])
        .expect("quórum honesto tolera 1 bizantino");
    assert_eq!(states[0].view, 1);

    // No se emite un segundo QC a la misma altura tras alcanzar quórum.
    let b1 = Block {
        height: 1,
        parent: gen,
        payload_hash: [3; HASH_LEN],
        proposer: NodeId(1),
    };
    let h1 = b1.hash();
    states[0]
        .on_proposal_from_leader(&b1, NodeId(1))
        .expect("p1");
    let v0 = Vote::sign(&h1, 1, NodeId(0), &keys[0]);
    let v1 = Vote::sign(&h1, 1, NodeId(1), &keys[1]);
    let v2 = Vote::sign(&h1, 1, NodeId(2), &keys[2]);
    let v3 = Vote::sign(&h1, 1, NodeId(3), &keys[3]);
    assert!(states[0].on_vote(&v0).expect("v0").is_none());
    assert!(states[0].on_vote(&v1).expect("v1").is_none());
    assert!(states[0].on_vote(&v2).expect("v2").is_some());
    assert!(states[0].on_vote(&v3).expect("v3").is_none());

    // SignedCheckpoint roundtrip y verificación estricta.
    let ckpt = SignedCheckpoint::sign(
        Checkpoint {
            height: 100,
            state_root: [0x55; HASH_LEN],
        },
        NodeId(0),
        &keys[0],
    );
    ckpt.verify(&keys[0].verifying_key()).expect("ckpt ok");
    assert_eq!(
        ckpt.verify(&keys[1].verifying_key()),
        Err(ConsensusError::BadSignature)
    );
}
