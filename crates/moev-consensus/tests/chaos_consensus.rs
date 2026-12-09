// D-19 (iter-10): `clippy::pedantic`/`nursery` con allow JUSTIFICADO en el
// código de tests: los tests priorizan legibilidad, trazas `--nocapture` y
// aserciones explícitas sobre estilo estricto; el código de biblioteca SÍ
// pasa clippy limpio sin allows.
#![allow(clippy::pedantic, clippy::nursery, clippy::too_many_arguments)] // fixtures tipo snap() reflejan los 10 campos de MetricSnapshot
//! B5 caos — líder bizantino en consenso (iter-10): el líder propone dos
//! bloques CONTRADICTORIOS en la misma altura. `on_proposal` rechaza el
//! segundo (`BadHeight`: la altura ya no es tip+1) y un bloque que no extiende
//! la cadena del high-QC también se rechaza (`InvalidProposal`). La expulsión
//! formal del líder queda como roadmap (D-21) — la DETECCIÓN es lo que este
//! escenario verifica.
//!
//! Ejecutar: cargo test -p moev-consensus --test chaos_consensus -- --nocapture

use ed25519_dalek::SigningKey;
use moev_consensus::{Block, ConsensusConfig, ConsensusError, HotStuffState, NodeId, HASH_LEN};
use std::collections::BTreeMap;

fn key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

fn comite() -> BTreeMap<NodeId, ed25519_dalek::VerifyingKey> {
    (0..4_u64)
        .map(|i| {
            let k = key(u8::try_from(i).unwrap_or(0) + 1);
            (NodeId(i), k.verifying_key())
        })
        .collect()
}

fn bloque(height: u64, parent: [u8; HASH_LEN], payload_tag: &[u8]) -> Block {
    Block {
        height,
        parent,
        payload_hash: *blake3::hash(payload_tag).as_bytes(),
        proposer: NodeId(0), // líder bizantino
    }
}

#[test]
fn chaos_lider_bizantino() {
    let mut st = HotStuffState::new(
        ConsensusConfig { n: 4, f: 1 },
        comite(),
        NodeId(1),
        key(2),
    )
    .expect("estado");
    let genesis = st.install_genesis(*blake3::hash(b"genesis").as_bytes());

    // Ronda 1: el líder propone el bloque A (altura 1) y el nodo vota.
    let a = bloque(1, genesis, b"payload-A");
    let v = st.on_proposal(&a).expect("propuesta A válida");
    println!("CHAOS_BASELINE propuesta_A=VOTADA altura=1");
    let _ = v;

    // Inyección: el MISMO líder propone el bloque B contradictorio en la
    // MISMA altura 1.
    let b = bloque(1, genesis, b"payload-B-distinto");
    let r_b = st.on_proposal(&b);
    let d1 = matches!(r_b, Err(ConsensusError::BadHeight));
    println!(
        "CHAOS_SCENARIO name=byzantine_leader inyeccion=dos_propuestas_altura_1 detectado={} accion=voto_rechazado(BadHeight) nota=expulsion_formal_del_lider=roadmap(D-21)",
        if d1 { "true" } else { "false" }
    );
    assert!(d1, "la segunda propuesta en la misma altura debe rechazarse");

    // Inyección 2: bloque a altura 2 cuyo padre NO es el bloque certificado.
    let falso = bloque(2, *blake3::hash(b"bloque-inexistente").as_bytes(), b"payload-X");
    let r2 = st.on_proposal(&falso);
    let d2 = matches!(r2, Err(ConsensusError::InvalidProposal));
    println!(
        "CHAOS_SCENARIO name=byzantine_fork inyeccion=bloque_huerfano_altura_2 detectado={} accion=voto_rechazado(InvalidProposal)",
        if d2 { "true" } else { "false" }
    );
    assert!(d2, "un bloque huérfano debe rechazarse");
    println!("CHAOS_RESULT consensus byzantine_leader=DETECTADO byzantine_fork=DETECTADO");
}
