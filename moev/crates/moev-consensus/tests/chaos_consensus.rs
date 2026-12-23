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
    let mut st = HotStuffState::new(ConsensusConfig { n: 4, f: 1 }, comite(), NodeId(1), key(2))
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
    assert!(
        d1,
        "la segunda propuesta en la misma altura debe rechazarse"
    );

    // Inyección 2: bloque a altura 2 cuyo padre NO es el bloque certificado.
    let falso = bloque(
        2,
        *blake3::hash(b"bloque-inexistente").as_bytes(),
        b"payload-X",
    );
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
            HotStuffState::new(cfg, pks.clone(), NodeId(i as u64), keys[i].clone()).expect("estado")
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
    let target_view = states[0].view + 1;
    let vcs: Vec<moev_consensus::ViewChange> = states
        .iter()
        .enumerate()
        .map(|(i, st)| st.sign_new_view(target_view, NodeId(2), &keys[i]))
        .collect();
    for st in &mut states {
        for vc in &vcs {
            if st.view < target_view {
                st.apply_view_change(vc).expect("VC válido");
            } else {
                assert_eq!(
                    st.apply_view_change(vc),
                    Err(moev_consensus::ConsensusError::StaleView)
                );
            }
        }
        assert_eq!(st.view, target_view);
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

// ===================== Q6 (iter-15) — caos view-change extendido =====================
// Cuatro escenarios nuevos (mandato iter-15): caída durante prepare, caída
// durante commit, caída en cascada del líder y partición durante view-change.
// Formato exigido por el mandato: fallo inyectado → detectado → acción →
// cadena extendida o no rota (prefijo comprometido preservado).

/// Ronda honesta completa con `leader` proponiendo `payload` (helper Q6,
/// equivalente al helper local del test 18 pero compartido por los 4 escenarios).
fn ronda_honesta(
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

/// Todos los estados emiten VC hacia `next` y los aplican (detección por
/// timeout → acción view-change; los VC redundantes dan StaleView y se
/// ignoran: el primero en llegar fija la vista).
fn vc_todos(states: &mut [HotStuffState], next: usize, keys: &[SigningKey]) -> u64 {
    let vcs: Vec<moev_consensus::ViewChange> = states
        .iter_mut()
        .enumerate()
        .map(|(i, st)| st.on_timeout(NodeId(next as u64), &keys[i]))
        .collect();
    for st in &mut *states {
        for vc in &vcs {
            let _ = st.apply_view_change(vc);
        }
    }
    vcs[0].new_view
}

fn comite_4() -> (Vec<SigningKey>, Vec<HotStuffState>) {
    let cfg = ConsensusConfig { n: 4, f: 1 };
    let keys: Vec<SigningKey> = (0..4_u64)
        .map(|i| key(u8::try_from(i).unwrap_or(0) + 1))
        .collect();
    let pks: BTreeMap<NodeId, ed25519_dalek::VerifyingKey> = keys
        .iter()
        .enumerate()
        .map(|(i, k)| (NodeId(i as u64), k.verifying_key()))
        .collect();
    let states: Vec<HotStuffState> = (0..cfg.n)
        .map(|i| {
            HotStuffState::new(cfg, pks.clone(), NodeId(i as u64), keys[i].clone()).expect("estado")
        })
        .collect();
    (keys, states)
}

/// Q6.1 — caída DURANTE prepare: el líder muere antes de difundir la
/// propuesta de la ronda 3. Todas las réplicas detectan por timeout, aplican
/// view-change y el nuevo líder (2) propresa h3: la cadena se EXTIENDE y el
/// prefijo comprometido se conserva.
#[test]
fn q6_vc_caida_durante_prepare() {
    let (keys, mut states) = comite_4();
    for st in &mut states {
        st.install_genesis(*blake3::hash(b"genesis-q6").as_bytes());
    }
    ronda_honesta(&mut states, 0, 1).expect("ronda 1");
    ronda_honesta(&mut states, 0, 2).expect("ronda 2");
    let pre = states[0].committed_height;
    println!("Q6_1 fallo_inyectado=lider_0_muere_antes_de_difundir_h3 altura_pre={pre}");

    // (la propuesta h3 del líder muerto NUNCA sale: no se entrega a nadie)
    let vista = vc_todos(&mut states, 2, &keys);
    println!("Q6_1 detectado=timeout_todas action=view_change vista={vista} nuevo_lider=2");

    ronda_honesta(&mut states, 2, 3).expect("ronda post-VC");
    let post = states
        .iter()
        .map(|st| st.committed_height)
        .min()
        .unwrap_or(0);
    println!(
        "Q6_1 RESULTADO cadena=EXTENDIDA committed_pre={pre} committed_post={post} prefijo_preservado={} replicas_alineadas={}",
        post >= pre,
        states.iter().all(|st| st.committed_height == post)
    );
    assert!(post >= pre, "prefijo comprometido se conserva tras VC");
    assert!(
        post > pre,
        "la cadena se EXTIENDE tras el VC (nuevo líder propresa)"
    );
    println!("CHAOS_RESULT Q6_1 caida_durante_prepare=VERIFICADO");
}

/// Q6.2 — caída DURANTE commit: la ronda 4 completa (QC(h4) formado, h3 ya
/// comprometido) y el líder muere ANTES de arrancar la ronda 5. El VC arrastra
/// el high_qc QC(h4) y el nuevo líder extiende con h5.
#[test]
fn q6_vc_caida_durante_commit() {
    let (keys, mut states) = comite_4();
    for st in &mut states {
        st.install_genesis(*blake3::hash(b"genesis-q6").as_bytes());
    }
    ronda_honesta(&mut states, 0, 1).expect("r1");
    ronda_honesta(&mut states, 0, 2).expect("r2");
    ronda_honesta(&mut states, 0, 3).expect("r3"); // QC(h3) → commit h2
    let pre = states[0].committed_height;
    // Ronda 4 COMPLETA: QC(h4) existe en todas (el líder muere justo después,
    // antes de proponer h5) — el "durante commit" del mandato.
    ronda_honesta(&mut states, 0, 4).expect("r4");
    let con_qc4 = states
        .iter()
        .filter(|st| st.high_qc.as_ref().is_some_and(|q| q.height == 4))
        .count();
    println!("Q6_2 fallo_inyectado=lider_muere_tras_QC(h4)_antes_de_h5 altura_pre={pre} replicas_con_QC_h4={con_qc4}/4");

    let vista = vc_todos(&mut states, 2, &keys);
    println!("Q6_2 detectado=timeout action=view_change(vista={vista}) high_qc_arrastrado=h4");

    ronda_honesta(&mut states, 2, 5).expect("ronda post-VC con h5");
    let post = states
        .iter()
        .map(|st| st.committed_height)
        .min()
        .unwrap_or(0);
    println!(
        "Q6_2 RESULTADO cadena=EXTENDIDA committed_pre={pre} committed_post={post} prefijo_preservado={}",
        post >= pre
    );
    assert!(
        post >= pre && post > pre,
        "committed {pre} → {post}: preservado y extendido"
    );
    println!("CHAOS_RESULT Q6_2 caida_durante_commit=VERIFICADO");
}

/// Q6.3 — caída del líder EN CASCADA: líder 0 muere (VC a 1), líder 1 muere
/// sin proponer (VC a 2), líder 2 completa. Dos view-changes consecutivos;
/// vistas monotónicas y la cadena se extiende igualmente.
#[test]
fn q6_vc_lider_cascada() {
    let (keys, mut states) = comite_4();
    for st in &mut states {
        st.install_genesis(*blake3::hash(b"genesis-q6").as_bytes());
    }
    ronda_honesta(&mut states, 0, 1).expect("r1");
    ronda_honesta(&mut states, 0, 2).expect("r2");
    let pre = states[0].committed_height;

    let v1 = vc_todos(&mut states, 1, &keys);
    println!("Q6_3 fallo_1=lider_0_muere detectado=timeout action=VC(vista={v1} lider=1)");
    // líder 1 muere ANTES de proponer → segundo VC
    let v2 = vc_todos(&mut states, 2, &keys);
    println!(
        "Q6_3 fallo_2=lider_1_muere_sin_proponer detectado=timeout action=VC(vista={v2} lider=2)"
    );
    assert!(v2 > v1, "vistas monotónicas: {v1} → {v2}");
    assert!(
        states.iter().all(|st| st.view == v2),
        "todas las réplicas en la vista {v2}"
    );

    ronda_honesta(&mut states, 2, 3).expect("ronda post-cascada");
    let post = states
        .iter()
        .map(|st| st.committed_height)
        .min()
        .unwrap_or(0);
    println!("Q6_3 RESULTADO cadena=EXTENDIDA committed_pre={pre} committed_post={post} vistas={v1}→{v2}");
    assert!(
        post >= pre && post > pre,
        "cascada de líderes no rompe ni detiene la cadena"
    );
    println!("CHAOS_RESULT Q6_3 lider_cascada=VERIFICADO");
}

/// Q6.4 — PARTICIÓN durante view-change: la minoría (réplica 3) no recibe
/// los VC ni la propuesta h3; la mayoría {0,1,2} (quórum 2f+1=3) avanza y
/// compromete h2. Al sanear: replay de propuesta + VC + votos → la minoría
/// alcanza el mismo committed y la ronda siguiente extiende con TODAS.
#[test]
fn q6_vc_particion_durante_view_change() {
    let (keys, mut states) = comite_4();
    for st in &mut states {
        st.install_genesis(*blake3::hash(b"genesis-q6").as_bytes());
    }
    ronda_honesta(&mut states, 0, 1).expect("r1");
    ronda_honesta(&mut states, 0, 2).expect("r2");
    let pre = states[3].committed_height;

    // PARTICIÓN: la mayoría {0,1,2} hace VC + h3; la réplica 3 queda aislada.
    // T2 (iter-19): apply_view_change VERIFICA la firma del firmante
    // declarado — cada réplica firma SU view-change con SU clave (antes el
    // test explotaba el hueco: todos firmados con la clave del líder).
    let vcs_mayoria: Vec<moev_consensus::ViewChange> = states[..3]
        .iter_mut()
        .enumerate()
        .map(|(i, st)| st.on_timeout(NodeId(2), &keys[i]))
        .collect();
    for st in &mut states[..3] {
        for vc in &vcs_mayoria {
            let _ = st.apply_view_change(vc);
        }
    }
    println!(
        "Q6_4 particion=mayoria(0,1,2)_vs_minoria(3) action_mayoria=VC(vista={})",
        vcs_mayoria[0].new_view
    );
    ronda_honesta(&mut states[..3], 2, 3).expect("h3 por mayoría");
    let post_mayoria = states[0].committed_height;
    println!(
        "Q6_4 mayoria committed={post_mayoria} | minoria committed={} view={} (aislada)",
        states[3].committed_height, states[3].view
    );
    assert_eq!(post_mayoria, pre + 1, "la mayoría avanza con quórum 2f+1");
    assert_eq!(
        states[3].committed_height, pre,
        "la minoría sigue en el prefijo (no se bifurca)"
    );

    // SANEO: replay propuesta h3 → VC (arrastra QC(h3)) → votos h3 de la
    // mayoría regenerados determinísticamente (rebroadcast de votos).
    let tip3 = states[3]
        .blocks
        .values()
        .map(|b| b.height)
        .max()
        .unwrap_or(0);
    let parent3 = states[3]
        .blocks
        .values()
        .find(|b| b.height == tip3)
        .expect("tip de la minoría")
        .hash();
    let block3 = Block {
        height: tip3 + 1,
        parent: parent3,
        payload_hash: blake3::hash(&3_u64.to_le_bytes()).into(),
        proposer: NodeId(2),
    };
    let _voto3 = states[3]
        .on_proposal(&block3)
        .expect("minoría acepta h3 tras saneo");
    let target_view = states[3].view + 1;
    let vcs_heal: Vec<moev_consensus::ViewChange> = (0..3_usize)
        .map(|i| states[i].sign_new_view(target_view, NodeId(2), &keys[i]))
        .collect();
    states[3]
        .apply_view_change_quorum(&vcs_heal)
        .expect("quórum 2f+1 de VC de saneamiento aplicado");
    let h3 = block3.hash();
    let votos_mayoria: Vec<moev_consensus::Vote> = (0..3_u64)
        .map(|i| {
            moev_consensus::Vote::sign(&h3, 3, NodeId(i), &keys[usize::try_from(i).unwrap_or(0)])
        })
        .collect();
    for v in &votos_mayoria {
        states[3].on_vote(v).expect("voto rebroadcast válido");
    }
    println!(
        "Q6_4 saneo=replay(propuesta+VC+votos) minoria committed={} view={} | mayoría committed={} view={}",
        states[3].committed_height, states[3].view, states[0].committed_height, states[0].view
    );
    assert_eq!(
        states[3].committed_height, states[0].committed_height,
        "la minoría alcanza el committed de la mayoría"
    );
    assert_eq!(
        states[3].view, states[0].view,
        "vistas alineadas tras el saneo"
    );

    // Ronda final con TODAS las réplicas: la cadena se extiende sin bifurcación.
    ronda_honesta(&mut states, 2, 4).expect("ronda final con las 4 réplicas");
    let post = states
        .iter()
        .map(|st| st.committed_height)
        .min()
        .unwrap_or(0);
    let sin_bifurcacion = states.iter().all(|st| st.committed == states[0].committed);
    println!(
        "Q6_4 RESULTADO cadena=EXTENDIDA committed_pre={pre} committed_post={post} sin_bifurcacion={sin_bifurcacion} prefijo_preservado={}",
        post >= pre
    );
    assert!(
        post >= pre && post > pre,
        "tras la partición la cadena se extiende: {pre} → {post}"
    );
    assert!(
        sin_bifurcacion,
        "las 4 réplicas tienen el mismo mapa committed"
    );
    println!("CHAOS_RESULT Q6_4 particion_durante_view_change=VERIFICADO");
}
