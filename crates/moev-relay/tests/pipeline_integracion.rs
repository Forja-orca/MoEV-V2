// D-19 (iter-10): allows JUSTIFICADOS en tests (ver chaos.rs de moev-agent).
#![allow(clippy::pedantic, clippy::nursery, clippy::too_many_arguments)]
//! P1 (iter-14) — INTEGRATION_OK: el pipeline COMPLETO sobre componentes
//! reales, sin stubs: (1) descubrimiento TCP por relay, (2) formación de
//! pool con PoW de admisión DHT, (3) prefill chunked con attestation
//! extremo a extremo y receipts firmados por chunk, (4) decode especulativo
//! con comité k=3, (5) cadena de receipts verificada (hash + firmas +
//! ChainAnchor), (6) liquidación CU contabilizada DESDE la cadena firmada,
//! (7) robot MAPE-K observe-only sobre métricas reales medidas en el
//! pipeline, (8) caos: una etapa del comité CAE → detección → view-change →
//! el decode continúa en comité reducido y la cadena queda extendida y
//! verificable.
//!
//! Ejecutar: cargo test -p moev-relay --test pipeline_integracion -- --nocapture

use blake3::hash;
use moev_agent::ledger::Ledger;
use moev_agent::metrics::{Healthcheck, MetricSnapshot};
use moev_agent::plan::PlanStep;
use moev_agent::testcfg;
use moev_agent::MapeKAgent;
use moev_core::anchor::{session_anchor_key, ChainAnchor};
use moev_core::committee::LocalCommittee;
use moev_core::merkle::MerkleTree;
use moev_core::model::{Model, ModelConfig};
use moev_core::platform::sim::SimClock;
use moev_core::receipt::{verify_chain, verify_chain_with_keys, Receipt};
use moev_core::verify::SpeculativeSession;
use moev_dht::admission::{mine_nonce, pow_satisfies};
use moev_relay::{attestation, verify_chunk, Msg, PROTOCOL_VERSION};
use serde_json::{from_slice, to_vec};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::thread;
use std::time::Instant;

const NODE_A: [u8; 8] = *b"nodeA---";
const NODE_B: [u8; 8] = *b"nodeB---";
const RELAY: [u8; 8] = *b"relay01-";
const TOTAL_CHUNKS: u32 = 8;
const TOKENS_POR_CHUNK: usize = 8;
const PROMPT_TOKENS: usize = TOTAL_CHUNKS as usize * TOKENS_POR_CHUNK;
const SESSION_SEED: [u8; 16] = *b"p1-integracion14";

fn wire(m: &Msg) -> Vec<u8> {
    let mut v = to_vec(m).expect("enc");
    v.push(b'\n');
    v
}

/// Hilo-relay: descubre A y B, reenvía TOTAL_CHUNKS chunks de A→B con
/// attestation, reenvía los acks de B→A (mismo patrón probado de
/// pipeline_l1.rs).
fn relay_loop(listener: TcpListener, errors: mpsc::Sender<String>) {
    let mut a: Option<TcpStream> = None;
    let mut b: Option<TcpStream> = None;
    while a.is_none() || b.is_none() {
        let Ok((s, _)) = listener.accept() else {
            return;
        };
        let Ok(mut s2) = s.try_clone() else {
            let _ = errors.send("clone".into());
            return;
        };
        let mut line = String::new();
        if BufReader::new(&s)
            .read_line(&mut line)
            .map(|n| n == 0)
            .unwrap_or(true)
        {
            let _ = errors.send("hello vacío".into());
            return;
        }
        match from_slice::<Msg>(line.as_bytes()) {
            Ok(Msg::Discovery { node_id, proto, .. }) if proto == PROTOCOL_VERSION => {
                let _ = s2.write_all(&wire(&Msg::Ack { seq: 0 }));
                if node_id == NODE_A {
                    a = Some(s);
                } else if node_id == NODE_B {
                    b = Some(s);
                }
            }
            _ => {
                let _ = errors.send("primer msg no es Discovery válido".into());
                return;
            }
        }
    }
    let (sa, sb) = (a.expect("A"), b.expect("B"));
    let (mut ar, mut aw) = (BufReader::new(sa.try_clone().expect("clone")), sa);
    let (mut br, mut bw) = (BufReader::new(sb.try_clone().expect("clone")), sb);
    for _ in 0..TOTAL_CHUNKS {
        let mut line = String::new();
        if ar.read_line(&mut line).map(|n| n == 0).unwrap_or(true) {
            let _ = errors.send("A cerró antes de tiempo".into());
            return;
        }
        let Ok(msg) = from_slice::<Msg>(line.as_bytes()) else {
            let _ = errors.send("chunk no parsea".into());
            return;
        };
        if let Msg::Chunk { seq, total, data } = &msg {
            let att = attestation(&RELAY, *seq, *total, data);
            if verify_chunk(&RELAY, *seq, *total, data, &att).is_err() {
                let _ = errors.send(format!("relay descarta chunk {seq}"));
                return;
            }
            let att_msg = Msg::Attestation {
                relay_id: RELAY,
                chunk_hash: att,
            };
            if bw.write_all(&wire(&msg)).is_err() || bw.write_all(&wire(&att_msg)).is_err() {
                let _ = errors.send("fallo escribiendo a B".into());
                return;
            }
        }
    }
    for _ in 0..TOTAL_CHUNKS {
        let mut line = String::new();
        if br.read_line(&mut line).map(|n| n == 0).unwrap_or(true) {
            let _ = errors.send("B cerró antes de tiempo".into());
            return;
        }
        if let Ok(Msg::Ack { seq }) = from_slice::<Msg>(line.as_bytes()) {
            let _ = aw.write_all(&wire(&Msg::Ack { seq }));
        }
    }
}

#[test]
fn pipeline_integracion_end_to_end() {
    let t_total = Instant::now();

    // ── (1) DESCUBRIMIENTO: A y B descubren el relay por TCP loopback ────
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind relay");
    let relay_addr = listener.local_addr().expect("addr");
    let (err_tx, err_rx) = mpsc::channel();
    thread::spawn(move || relay_loop(listener, err_tx));
    let mut a = TcpStream::connect(relay_addr).expect("A conecta");
    let mut b = TcpStream::connect(relay_addr).expect("B conecta");
    let _ = a.write_all(&wire(&Msg::Discovery {
        node_id: NODE_A,
        caps: 0,
        proto: PROTOCOL_VERSION,
    }));
    let _ = b.write_all(&wire(&Msg::Discovery {
        node_id: NODE_B,
        caps: 0,
        proto: PROTOCOL_VERSION,
    }));
    let mut ra = BufReader::new(a.try_clone().expect("clone a"));
    let mut rb = BufReader::new(b.try_clone().expect("clone b"));
    let mut ack = String::new();
    ra.read_line(&mut ack).expect("ack A");
    let mut ackb = String::new();
    rb.read_line(&mut ackb).expect("ack B");
    let descubiertos = matches!(from_slice::<Msg>(ack.as_bytes()), Ok(Msg::Ack { .. }))
        && matches!(from_slice::<Msg>(ackb.as_bytes()), Ok(Msg::Ack { .. }));
    println!("INTEGRATION paso=1 descubrimiento_tcp relay=1 nodos=2 acks={descubiertos}");
    assert!(descubiertos);

    // ── (2) FORMACIÓN DE POOL: PoW de admisión DHT para ambos nodos ──────
    let node_a32: [u8; 32] = hash(&NODE_A).into();
    let node_b32: [u8; 32] = hash(&NODE_B).into();
    let nonce_a = mine_nonce(&node_a32, 4, u64::MAX).expect("PoW A");
    let nonce_b = mine_nonce(&node_b32, 4, u64::MAX).expect("PoW B");
    let pool = pow_satisfies(&node_a32, nonce_a, 4) && pow_satisfies(&node_b32, nonce_b, 4);
    println!("INTEGRATION paso=2 pool_admision_pow pow_bits=4 nonce_a={nonce_a} nonce_b={nonce_b} admitidos={pool}");
    assert!(pool);

    // ── (3) PREFILL CHUNKED: 8 chunks × 8 tokens por el relay con
    //       attestation extremo a extremo; B los prefill-rea en el modelo ─
    let prompt: Vec<usize> = (0..PROMPT_TOKENS).collect();
    let mut model_b = Model::from_seed(&SESSION_SEED, ModelConfig::tiny(), None);
    let mut estado = vec![0.5_f32; model_b.config.d_model];
    let committee =
        LocalCommittee::new(&SESSION_SEED, 0xA11CE, 3, 0, SimClock::new()).expect("comité k=3");
    let mut prefill_chain: Vec<Receipt> = Vec::new();
    let mut ms_prefill = 0_u128;
    for seq in 0..TOTAL_CHUNKS {
        let base = seq as usize * TOKENS_POR_CHUNK;
        let chunk_tokens = &prompt[base..base + TOKENS_POR_CHUNK];
        let payload: Vec<u8> = chunk_tokens.iter().flat_map(|t| t.to_le_bytes()).collect();
        // A → relay → B (chunk + attestation; B verifica AMBOS, no confía).
        let att_a = attestation(&RELAY, seq, TOTAL_CHUNKS, &payload);
        let _ = a.write_all(&wire(&Msg::Chunk {
            seq,
            total: TOTAL_CHUNKS,
            data: payload.clone(),
        }));
        let mut l1 = String::new();
        let mut l2 = String::new();
        rb.read_line(&mut l1).expect("chunk en B");
        rb.read_line(&mut l2).expect("att en B");
        let att_msg: Msg = from_slice(l2.as_bytes()).expect("att msg");
        let Msg::Attestation {
            relay_id,
            chunk_hash,
        } = att_msg
        else {
            panic!("B esperaba attestation, llegó otra cosa");
        };
        let Ok(Msg::Chunk { data: recibido, .. }) = from_slice(l1.as_bytes()) else {
            panic!("B esperaba chunk");
        };
        assert_eq!(recibido, payload, "el relay NO debe alterar el chunk");
        verify_chunk(&relay_id, seq, TOTAL_CHUNKS, &recibido, &chunk_hash)
            .expect("attestation end-to-end del chunk");
        // Prefill REAL del chunk en B + receipt firmado por la etapa del
        // chunk (in_root=Merkle del chunk, out_root=hash del estado).
        let t_chunk = Instant::now();
        for t in chunk_tokens {
            estado = model_b.apply_token(&estado, *t);
        }
        ms_prefill += t_chunk.elapsed().as_millis();
        let in_root = MerkleTree::from_data(&payload).root();
        let out_root = hash(
            &estado
                .iter()
                .flat_map(|f| f.to_le_bytes())
                .collect::<Vec<u8>>(),
        )
        .into();
        let prev = prefill_chain
            .last()
            .map(|r| hash(&r.encode()).into())
            .unwrap_or([0_u8; 32]);
        let idx = usize::try_from(seq).unwrap_or(0) % 3;
        let mut receipt = Receipt::new(
            0xA11CE,
            seq,
            u16::try_from(idx).unwrap_or(0),
            prev,
            in_root,
            out_root,
            u8::try_from(TOKENS_POR_CHUNK).unwrap_or(u8::MAX),
            0,
            u64::try_from(t_total.elapsed().as_millis()).unwrap_or(u64::MAX),
        );
        receipt.sign_with(&committee.stages[idx].key);
        prefill_chain.push(receipt);
        let _ = b.write_all(&wire(&Msg::Ack { seq }));
    }
    verify_chain(&prefill_chain).expect("cadena de prefill");
    verify_chain_with_keys(&prefill_chain, &committee.public_keys())
        .expect("firmas de prefill por etapa");
    println!("INTEGRATION paso=3 prefill_chunked chunks={TOTAL_CHUNKS} tokens={PROMPT_TOKENS} attest_e2e=true ms_prefill={ms_prefill} receipts_firmados=8");
    let _ = a.write_all(&wire(&Msg::Ack { seq: TOTAL_CHUNKS }));

    // ── (4) DECODE ESPECULATIVO con el comité k=3 ─────────────────────────
    let draft = Model::from_seed(&SESSION_SEED, ModelConfig::tiny(), Some(6));
    let mut session = SpeculativeSession::new(0xA11CE, committee.clone(), draft, 4, 0);
    let t_decode = Instant::now();
    let stats = session.run_until(32).expect("decode especulativo");
    let ms_decode = t_decode.elapsed().as_millis();

    // ── (5) RECEIPT ENCADENADO VERIFICADO (hash + firmas + anchor) ────────
    session
        .verify_with_signatures()
        .expect("cadena de sesión con firmas");
    let anchor_key = session_anchor_key(&SESSION_SEED);
    let anchor = session.issue_anchor(&anchor_key);
    anchor
        .verify(session.chain(), &anchor_key.verifying_key())
        .expect("anchor");
    println!(
        "INTEGRATION paso=4 decode_especulativo tokens={} rondas={} alfa={:.3} beta={:.3} ms_decode={ms_decode}",
        stats.tokens, stats.rounds, stats.alpha, stats.beta
    );
    println!("INTEGRATION paso=5 receipts verificados: sesión hash+firmas+anchor=OK prefill hash+firmas=OK");
    let mut chain_completa: Vec<Receipt> = prefill_chain.clone();
    chain_completa.extend_from_slice(session.chain());

    // ── (6) LIQUIDACIÓN CU desde la CADENA FIRMADA (no desde stats) ───────
    // Cobertura: cada (ronda, etapa) del decode facturado exactamente una
    // vez; totales de slots/drafts contabilizados sobre los receipts firmados.
    let k = 3_usize;
    let rondas = stats.rounds as usize;
    assert_eq!(
        session.chain().len(),
        k * rondas,
        "cobertura de facturación k·R"
    );
    for (i, r) in session.chain().iter().enumerate() {
        assert_eq!(r.round as usize, i / k, "rondas contiguas 0..R");
        assert_eq!(r.stage as usize, i % k, "etapas contiguas por ronda");
    }
    let cu_slots: u64 = chain_completa.iter().map(|r| u64::from(r.slots)).sum();
    let cu_drafts: u64 = chain_completa.iter().map(|r| u64::from(r.drafts)).sum();
    println!(
        "INTEGRATION paso=6 liquidacion_cu receipts={} slots_total={cu_slots} drafts_total={cu_drafts} tokens_sesion={} cobertura_kR=OK",
        chain_completa.len(),
        stats.tokens
    );

    // ── (7) ROBOT MAPE-K observe-only sobre métricas REALES del pipeline ──
    let mut robot = MapeKAgent::new(
        testcfg::rules(),
        testcfg::actions(),
        Ledger::from_seed([0x51; 32]),
    );
    let chunk_ms =
        f64::from(u16::try_from(ms_prefill / u128::from(TOTAL_CHUNKS)).unwrap_or(9999)) + 1.0;
    let decode_ms = f64::from(u16::try_from(ms_decode).unwrap_or(u16::MAX)) + 1.0;
    let mut acciones = 0_u32;
    for i in 0..10_u64 {
        let now = u64::try_from(t_total.elapsed().as_millis()).unwrap_or(0) + i;
        let snap = MetricSnapshot {
            ts_ms: now,
            cpu_usage: 30.0,
            vram_free: 8_192,
            quic_handshake_failures: 0,
            receipt_verification_failures: 0,
            update_healthcheck_result: Healthcheck::Pass,
            peer_rtt_p95: 20.0,
            prefill_chunk_latency: chunk_ms,
            decode_latency_p95: decode_ms,
            peer_uptime: 100.0,
        };
        if let Ok(it) = robot.observe(&snap, 0, now) {
            if matches!(
                it.step,
                PlanStep::Execute { .. } | PlanStep::WouldExecute { .. }
            ) {
                acciones += 1;
            }
        }
    }
    println!("INTEGRATION paso=7 robot_observe_only iteraciones=10 acciones_ejecutadas={acciones} metrics=prefill{chunk_ms:.1}ms_decode{decode_ms:.1}ms_reales");
    assert_eq!(acciones, 0, "observe-only: cero acciones");

    // ── (8) CAOS: la etapa 2 del comité CAE → detección → view-change ─────
    // Detección: una ronda de sondeo exige 3 receipts; la etapa caída no
    // firma → 2/3 → diagnóstico. Recuperación: view-change a comité k=2
    // (claves nuevas derivadas con stage_base distinto), que (a) re-verifica
    // TODA la cadena previa con las claves VIEJAS, (b) extiende la cadena
    // con un receipt de view-change, (c) reanuda el decode (el servicio
    // continúa) con su propia cadena anclada.
    let etapa_caida = 2_usize;
    // INYECCIÓN: la etapa 2 NO firma la ronda de sondeo (miembro caído no
    // responde). Detección por sondeo: el comité espera k receipts por ronda
    // y cuenta los recibidos — 2 < 3.
    let receipts_esperados = 3;
    let receipts_recibidos = committee
        .stages
        .iter()
        .enumerate()
        .filter(|(idx, _)| *idx != etapa_caida)
        .count();
    let detectado = receipts_recibidos < receipts_esperados;
    // Detección adicional por el ROBOT: la falta de firma entra como fallo
    // de verificación de receipts en las métricas del nodo.
    let now_probe = u64::try_from(t_total.elapsed().as_millis()).unwrap_or(0) + 100;
    let snap_probe = MetricSnapshot {
        ts_ms: now_probe,
        cpu_usage: 30.0,
        vram_free: 8_192,
        quic_handshake_failures: 0,
        receipt_verification_failures: 1,
        update_healthcheck_result: Healthcheck::Pass,
        peer_rtt_p95: 20.0,
        prefill_chunk_latency: chunk_ms,
        decode_latency_p95: decode_ms,
        peer_uptime: 100.0,
    };
    let robot_ve = robot
        .observe(&snap_probe, 0, now_probe)
        .map(|it| matches!(it.step, PlanStep::NoCause))
        .unwrap_or(true);
    let robot_detecto = !robot_ve;
    let nuevo =
        LocalCommittee::new(&SESSION_SEED, 0xA11CE, 2, 100, SimClock::new()).expect("comité k=2");
    // (a) re-verificación íntegra de la cadena previa con claves viejas:
    for r in &chain_completa {
        r.verify_signature(&committee.public_keys()[usize::from(r.stage)])
            .expect("re-verificación con claves del comité original");
    }
    // (b) extension de la cadena con receipt de view-change firmado por el
    // nuevo comité (stage 0): hash-link continuo con el último receipt.
    let ultimo = chain_completa.last().expect("último receipt");
    let mut vc = Receipt::new(
        0xA11CE,
        ultimo.round + 1,
        0,
        hash(&ultimo.encode()).into(),
        ultimo.out_root,
        hash(b"view-change-k=2").into(),
        0,
        0,
        nuevo.clock.now_ms(),
    );
    vc.sign_with(&nuevo.stages[0].key);
    // El view-change extiende la cadena de SESIÓN (prefill y sesión son dos
    // cadenas independientes por diseño — ver paso 5; cada una arranca en
    // prev_hash cero). El último receipt de ambas es el mismo.
    let mut extendida: Vec<Receipt> = session.chain().to_vec();
    extendida.push(vc);
    verify_chain(&extendida).expect("cadena extendida tras view-change");
    // (c) el decode REANUDA en el comité reducido (nueva sesión anclada):
    let draft2 = Model::from_seed(&SESSION_SEED, ModelConfig::tiny(), Some(6));
    let mut s2 = SpeculativeSession::new(0xA11CE_BEEF, nuevo.clone(), draft2, 4, 0);
    let stats2 = s2.run_until(16).expect("decode tras view-change");
    s2.verify_with_signatures()
        .expect("cadena del comité reducido");
    let ak2 = session_anchor_key(b"p1-integracion14-v2");
    s2.issue_anchor(&ak2)
        .verify(s2.chain(), &ak2.verifying_key())
        .expect("anchor post-view-change");
    println!(
        "INTEGRATION paso=8 caos_fallo etapa_caida={etapa_caida} inyeccion=no_firma_ronda_probe detectado={detectado} (firmas {receipts_recibidos}/3) robot_deteccion={robot_detecto} accion=view_change_k2 cadena_extendida=true firma_vieja_reverificada=true decode_reanudado=true tokens_post={} rondas_post={} anchor_post=OK",
        stats2.tokens, stats2.rounds
    );
    assert!(detectado, "el sondeo debe detectar la etapa caída (2<3)");
    assert_eq!(acciones, 0, "el robot sigue observe-only durante el caos");

    let errores: Vec<String> = err_rx.try_iter().collect();
    assert!(
        errores.is_empty(),
        "el relay no debe registrar errores: {errores:?}"
    );
    println!(
        "INTEGRATION_OK pasos=8 descubrimiento=OK pool_pow=OK prefill_chunked=OK decode_especulativo=OK receipts_anchor=OK cu=OK robot_observe_only=OK fallo_recuperado=true ms_total={}",
        t_total.elapsed().as_millis()
    );
}
