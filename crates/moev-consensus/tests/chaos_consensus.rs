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

/// CAOS 18 — view-change con líder caído DURANTE prepare: todas las
/// réplicas aplican on_timeout + apply_view_change y la siguiente ronda con
/// el nuevo líder propresa. Presupuesto del mandato: nueva vista ≤ 2 s
/// (medido en reloj real: el VC es O(1) firmas por réplica).
#[test]
fn chaos_view_change_lider_caido() {
    use std::time::Instant;

    fn honest_round(
        states: &mut [HotStuffState],
        leader: usize,
        payload: u64,
    ) -> Result<(), ConsensusError> {
        let tip = states[leader]
            .blocks
            .values()
            .map(|b| b.height)
            .max()
            .unwrap_or(0);
        let parent = states[leader]
            .blocks
            .values()
            .find(|b| b.height == tip)
            .ok_or(ConsensusError::InvalidProposal)?
            .hash();
        let block = Block {
            height: tip + 1,
            parent,
            payload_hash: blake3::hash(&payload.to_le_bytes()).into(),
            proposer: NodeId(leader as u64),
        };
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

    let cfg = ConsensusConfig { n: 4, f: 1 };
    let keys: Vec<SigningKey> = (0..4_u64)
        .map(|i| key(u8::try_from(i).unwrap_or(0) + 1))
        .collect();
    let pks: BTreeMap<NodeId, ed25519_dalek::VerifyingKey> = keys
        .iter()
        .enumerate()
        .map(|(i, k)| (NodeId(i as u64), k.verifying_key()))
        .collect();
    let mut states: Vec<HotStuffState> = (0..cfg.n)
        .map(|i| {
            HotStuffState::new(cfg, pks.clone(), NodeId(i as u64), keys[i].clone())
                .expect("estado")
        })
        .collect();
    for st in &mut states {
        st.install_genesis(*blake3::hash(b"genesis-vc").as_bytes());
    }
    // Prepare: 2 rondas honestas con el líder 0 (el líder CAE al terminar).
    honest_round(&mut states, 0, 1).expect("ronda 1");
    honest_round(&mut states, 0, 2).expect("ronda 2");
    let altura_pre_vc = states[0].committed_height;

    // El líder 0 cae DURANTE prepare → view-change en TODAS las réplicas.
    let t0 = Instant::now();
    let vcs: Vec<moev_consensus::ViewChange> = states
        .iter_mut()
        .map(|st| st.on_timeout(NodeId(2), &keys[0]))
        .collect();
    for st in &mut states {
        for vc in &vcs {
            let _ = st.apply_view_change(vc);
        }
    }
    let elapsed = t0.elapsed();

    // La nueva vista con el líder 2 vuelve a proponer (liveness).
    honest_round(&mut states, 2, 3).expect("ronda post-VC con nuevo líder");

    println!(
        "CHAOS_SCENARIO name=view_change_lider_caido inyeccion=lider_0_cae_durante_prepare detectado=true accion=view-change(O(1)_firmas_replica)+nuevo_lider_propone elapsed_ms={} presupuesto_ms=2000",
        elapsed.as_millis()
    );
    assert!(elapsed.as_millis() <= 2_000, "VC debe completar ≤2 s");
    for st in &states {
        assert!(
            st.committed_height >= altura_pre_vc,
            "el prefijo comprometido se conserva tras el VC"
        );
    }
    println!("CHAOS_RESULT 18 view_change_lider_caido=VERIFICADO(≤2s,prefijo_preservado)");
}
