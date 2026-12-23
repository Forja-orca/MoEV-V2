// Tests iter-49: poda de estado comprometido (GC) y validación de líder en
// view-change. La señal de checkpoint se cubre en properties.rs.
#![forbid(unsafe_code)]
#![allow(clippy::pedantic, clippy::nursery)]

use ed25519_dalek::SigningKey;
use moev_consensus::{Block, ConsensusConfig, ConsensusError, HotStuffState, NodeId, Vote};
use std::collections::BTreeMap;

fn committee(
    n: usize,
) -> (
    Vec<SigningKey>,
    BTreeMap<NodeId, ed25519_dalek::VerifyingKey>,
) {
    let keys: Vec<SigningKey> = (0..n)
        .map(|i| SigningKey::from_bytes(&[u8::try_from(i + 1).expect("n<=255"); 32]))
        .collect();
    let pks = keys
        .iter()
        .enumerate()
        .map(|(i, k)| (NodeId(i as u64), k.verifying_key()))
        .collect();
    (keys, pks)
}

#[test]
fn prune_committed_conserva_ancla_y_descarta_historial() {
    let cfg = ConsensusConfig { n: 4, f: 1 };
    let (keys, pks) = committee(4);
    let mut st = HotStuffState::new(cfg, pks, NodeId(0), keys[0].clone()).expect("config");
    let mut parent = st.install_genesis([1u8; 32]);
    let mut hashes = vec![parent];
    for h in 1_u64..=5 {
        let b = Block {
            height: h,
            parent,
            payload_hash: [u8::try_from(h).expect("h<=255"); 32],
            proposer: NodeId(0),
        };
        let hb = b.hash();
        st.on_proposal(&b).expect("propuesta encadenada");
        for (i, key) in keys.iter().enumerate() {
            let v = Vote::sign(&hb, h, NodeId(i as u64), key);
            st.on_vote(&v).expect("voto");
        }
        parent = hb;
        hashes.push(hb);
    }
    // TwoChain (HotStuff-2, ADR-021, default desde iter-53): QC(B4)+QC(B5) comprometen B3.
    assert_eq!(st.committed_height, 3);
    // keep_depth = 1 → ancla en altura 2.
    let removed = st.prune_committed(1);
    assert_eq!(removed, 2, "génesis y B1 podados");
    assert!(!st.blocks.contains_key(&hashes[0]));
    assert!(!st.blocks.contains_key(&hashes[1]));
    assert!(st.blocks.contains_key(&hashes[2]));
    assert!(st.blocks.contains_key(&hashes[5]));
    assert_eq!(st.committed.keys().copied().collect::<Vec<_>>(), vec![2, 3]);
    // QCs de bloques podados también desaparecen; los vivos se conservan.
    assert!(!st.qcs.contains_key(&hashes[0]));
    assert!(!st.qcs.contains_key(&hashes[1]));
    assert!(st.qcs.contains_key(&hashes[5]));
    // Ancla inexistente (profundidad mayor que lo comprometido): no poda nada.
    assert_eq!(st.prune_committed(10), 0);
}

#[test]
fn view_change_rechaza_lider_foraneo() {
    let cfg = ConsensusConfig { n: 4, f: 1 };
    let (keys, pks) = committee(4);
    let mut st = HotStuffState::new(cfg, pks, NodeId(0), keys[0].clone()).expect("config");
    st.install_genesis([2u8; 32]);
    // Líder 99 no pertenece al comité: se rechaza aunque la firma sea válida.
    // (voter = réplica local 0 → firma con keys[0], la del comité para NodeId(0)).
    let vc_malo = st.sign_new_view(1, NodeId(99), &keys[0]);
    assert!(matches!(
        st.apply_view_change(&vc_malo),
        Err(ConsensusError::UnknownLeader)
    ));
    assert_eq!(st.view, 0, "la vista no avanza con un view-change inválido");
    // Un solo ViewChange legítimo NO debe avanzar la vista (ADR-022: exige 2f+1).
    let vc_one = st.sign_new_view(1, NodeId(1), &keys[0]);
    st.apply_view_change(&vc_one).expect("buffer válido");
    assert_eq!(st.view, 0, "1/4 no alcanza quórum 2f+1 = 3");
    let vc_two = st.sign_new_view(1, NodeId(1), &keys[1]);
    // Firmar como votante 1 y 2 desde sus estados.
    let mut vc2 = vc_two;
    vc2.voter = NodeId(1);
    vc2.sig = ed25519_dalek::Signer::sign(
        &keys[1],
        &moev_consensus::view_bytes(1, NodeId(1), NodeId(1), vc2.high_qc.as_ref()),
    )
    .to_bytes();
    let mut vc3 = st.sign_new_view(1, NodeId(1), &keys[2]);
    vc3.voter = NodeId(2);
    vc3.sig = ed25519_dalek::Signer::sign(
        &keys[2],
        &moev_consensus::view_bytes(1, NodeId(1), NodeId(2), vc3.high_qc.as_ref()),
    )
    .to_bytes();
    st.apply_view_change(&vc2).expect("2/4 buffer");
    assert_eq!(st.view, 0, "2/4 aún no alcanza quórum 2f+1 = 3");
    st.apply_view_change(&vc3).expect("3/4 quórum alcanzado");
    assert_eq!(st.view, 1);
}
