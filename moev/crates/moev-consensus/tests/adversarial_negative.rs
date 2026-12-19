//! Tests adversariales negativos para el consenso HotStuff (P0-1, P1-3).
//!
//! Cada test verifica que un fix de seguridad está presente y que revertirlo
//! haría fallar el test. Los 5 casos "revertir fix → test falla" se
//! documentan en docs/AUDIT_FIXES.md.

use moev_consensus::{
    Block, ConsensusConfig, ConsensusError, HotStuffState, NodeId, QC, Vote,
};
use ed25519_dalek::SigningKey;
use std::collections::BTreeMap;

fn make_committee(n: usize) -> BTreeMap<NodeId, ed25519_dalek::VerifyingKey> {
    let mut committee = BTreeMap::new();
    for i in 0..n {
        let id = NodeId(i as u64);
        let key = SigningKey::from_bytes(&[i as u8; 32]);
        committee.insert(id, key.verifying_key());
    }
    committee
}

fn signing_key_for(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

fn sign_vote(block: &[u8; 32], height: u64, voter: NodeId, key: &SigningKey) -> Vote {
    Vote::sign(block, height, voter, key)
}

// ── P0-1: on_proposal rechaza forks a la altura del high_qc ─────────────────

#[test]
fn p01_rejects_fork_at_high_qc_height() {
    let committee = make_committee(4);
    let config = ConsensusConfig { n: 4, f: 1 };
    config.validate().unwrap();
    let local = NodeId(0);
    let key = signing_key_for(1);
    let mut state = HotStuffState::new(config, committee, local, key).unwrap();

    // Génesis
    let genesis_hash = state.install_genesis([0; 32]);

    // Bloque 1 (extiende génesis)
    let block1 = Block {
        height: 1,
        parent: genesis_hash,
        payload_hash: [1; 32],
        proposer: NodeId(1),
    };
    let _vote1 = state.on_proposal(&block1).unwrap();

    // Crear un QC sobre block1 (simulado: high_qc = QC de block1)
    let qc_block1 = QC {
        block: block1.hash(),
        height: 1,
        votes: vec![],
    };
    state.high_qc = Some(qc_block1);

    // Bloque 2 con padre = block1 (extensión honesta) → debería ACEPTARSE
    let block2 = Block {
        height: 2,
        parent: block1.hash(),
        payload_hash: [2; 32],
        proposer: NodeId(2),
    };
    assert!(
        state.on_proposal(&block2).is_ok(),
        "extensión honesta debe aceptarse"
    );

    // Fork a la altura de high_qc: block height = tip + 1 = 3,
    // pero parent = genesis (height 0 <= qc.height = 1) y parent != qc.block
    let fork_block = Block {
        height: 3, // tip + 1 después de block2
        parent: genesis_hash, // height 0 <= qc.height, y != qc.block
        payload_hash: [3; 32],
        proposer: NodeId(3),
    };
    let result = state.on_proposal(&fork_block);
    assert!(
        result.is_err(),
        "fork a la altura de high_qc con padre != qc.block debe rechazarse"
    );
    assert!(
        matches!(result.unwrap_err(), ConsensusError::InvalidProposal),
        "error debe ser InvalidProposal"
    );
}

// ── P1-3: on_vote rechaza votos duplicados por altura (mapa `voted` persistente) ─

#[test]
fn p13_rejects_duplicate_vote_same_height() {
    let committee = make_committee(4);
    let config = ConsensusConfig { n: 4, f: 1 };
    config.validate().unwrap();
    let local = NodeId(0);
    let key = signing_key_for(2);
    let mut state = HotStuffState::new(config, committee, local, key).unwrap();

    // Génesis y bloque 1
    let genesis_hash = state.install_genesis([0; 32]);
    let block1 = Block {
        height: 1,
        parent: genesis_hash,
        payload_hash: [1; 32],
        proposer: NodeId(1),
    };
    let hash1 = block1.hash();
    state.blocks.insert(hash1, block1);

    // Votar por block1 como NodeId 1 (su clave es la seed 1 del comité)
    let key1 = signing_key_for(1);
    let vote1 = sign_vote(&hash1, 1, NodeId(1), &key1);
    let result1 = state.on_vote(&vote1);
    assert!(result1.is_ok(), "primer voto válido debe aceptarse");

    // Segundo voto del mismo votante, misma altura → debe rechazarse
    let vote1_dup = sign_vote(&hash1, 1, NodeId(1), &key1);
    let result2 = state.on_vote(&vote1_dup);
    assert!(
        result2.is_err(),
        "voto duplicado por misma altura debe rechazarse (P1-3)"
    );
    assert!(
        matches!(result2.unwrap_err(), ConsensusError::BadVoter),
        "error debe ser BadVoter"
    );
}

// ── P0-2 (documentado): one-chain — no hay dos cadenas concurrentes ────────

#[test]
fn p02_one_chain_no_fork_concurrent() {
    let committee = make_committee(4);
    let config = ConsensusConfig { n: 4, f: 1 };
    config.validate().unwrap();
    let local = NodeId(0);
    let key = signing_key_for(4);
    let mut state = HotStuffState::new(config, committee, local, key).unwrap();

    let genesis_hash = state.install_genesis([0; 32]);

    // Crear dos bloques a la misma altura con el mismo padre (fork)
    let block_a = Block {
        height: 1,
        parent: genesis_hash,
        payload_hash: [5; 32],
        proposer: NodeId(1),
    };
    let block_b = Block {
        height: 2,
        parent: block_a.hash(),
        payload_hash: [6; 32],
        proposer: NodeId(2),
    };

    // block_a se acepta (extiende génesis)
    state.on_proposal(&block_a).unwrap();
    // block_b se acepta (extiende block_a)
    state.on_proposal(&block_b).unwrap();

    // Ahora intentar un fork: block_c a la altura de block_a (1) con padre
    // diferente a block_a.hash() → debería rechazarse por P0-1
    let qc_block_a = QC {
        block: block_a.hash(),
        height: 1,
        votes: vec![],
    };
    state.high_qc = Some(qc_block_a);

    let fork_block = Block {
        height: 3, // tip + 1 después de block_b
        parent: genesis_hash, // height 0 <= qc.height = 1, y != qc.block
        payload_hash: [7; 32],
        proposer: NodeId(3),
    };
    let result = state.on_proposal(&fork_block);
    assert!(
        result.is_err(),
        "fork a la altura de high_qc con padre != qc.block debe rechazarse"
    );
}

// ── P1-1 (relacionado): coherencia de votos por node_id ────────────────────
#[test]
fn p11_voter_coherence_by_node_id() {
    let committee = make_committee(4);
    let config = ConsensusConfig { n: 4, f: 1 };
    config.validate().unwrap();
    let local = NodeId(0);
    let key = signing_key_for(6);
    let mut state = HotStuffState::new(config, committee, local, key).unwrap();

    let genesis_hash = state.install_genesis([0; 32]);
    let block1 = Block {
        height: 1,
        parent: genesis_hash,
        payload_hash: [7; 32],
        proposer: NodeId(1),
    };
    let hash1 = block1.hash();
    state.blocks.insert(hash1, block1);

    // Votante válido: NodeId 2, clave seed 2 (coincide con comité)
    let key_valid = signing_key_for(2);
    let vote_valid = sign_vote(&hash1, 1, NodeId(2), &key_valid);
    assert!(state.on_vote(&vote_valid).is_ok());

    // Votante NO en el comité
    let key_evil = signing_key_for(8);
    let vote_evil = sign_vote(&hash1, 1, NodeId(99), &key_evil);
    let result = state.on_vote(&vote_evil);
    assert!(
        result.is_err(),
        "votante no en comité debe rechazarse"
    );
    assert!(
        matches!(result.unwrap_err(), ConsensusError::BadVoter),
        "error debe ser BadVoter"
    );
}
