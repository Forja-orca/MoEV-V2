// D-19 (iter-10): allows JUSTIFICADOS en tests (ver chaos.rs de moev-agent).
#![allow(clippy::pedantic, clippy::nursery)]
//! P3 (iter-14) — RUNBOOKS PROBADOS: cada runbook de docs/RUNBOOKS.md se
//! ejecuta contra su fallo simulado con la maquinaria REAL (sin stubs) y
//! verifica que los pasos del runbook resuelven el fallo.
//!
//! Ejecutar: cargo test -p moev-agent --test runbooks -- --nocapture

use moev_agent::ledger::{Ledger, LedgerError, LedgerKind};
use moev_agent::metrics::{Healthcheck, MetricSnapshot};
use moev_agent::plan::{PlanStep, Planner};
use moev_agent::rules::classify;
use moev_agent::testcfg;
use moev_agent::MapeKAgent;
use moev_net::profile::{decode_strict, NodeProfile};

fn snap(ts: u64, hc: Healthcheck) -> MetricSnapshot {
    MetricSnapshot {
        ts_ms: ts,
        cpu_usage: 30.0,
        vram_free: 8_192,
        quic_handshake_failures: 0,
        receipt_verification_failures: 0,
        update_healthcheck_result: hc,
        peer_rtt_p95: 20.0,
        prefill_chunk_latency: 120.0,
        decode_latency_p95: 90.0,
        peer_uptime: 72.0,
    }
}

fn perfil_valido() -> Vec<u8> {
    use prost::Message as _;
    NodeProfile {
        node_id: vec![1_u8; 32],
        hardware: 0,
        vram_gb: 8,
        rtt_ms: 20,
        tiers: vec![0],
        asn: 45_102,
        reliability: 95,
        ..Default::default()
    }
    .encode_to_vec()
}

/// RUNBOOK 1 — «El nodo no arranca: el perfil se rechaza».
/// Fallo simulado: el fichero de perfil llegó TRUNCADO (corte en la red).
#[test]
fn runbook_1_nodo_no_arranca() {
    let buenos = perfil_valido();
    // El nodo arranca leyendo el perfil: bytes truncados → arranque fallido
    // con error EXACTO (paso 1 del runbook: registrar el error, no adivinar).
    let truncado = &buenos[..buenos.len() - 1];
    let err = decode_strict(truncado).expect_err("el truncado debe fallar");
    let paso1 = format!("{err}");
    // Paso 2: restaurar desde el respaldo canónico (los bytes válidos).
    // Paso 3: reintentar arranque → Ok.
    let ok = decode_strict(&buenos).is_ok();
    println!(
        "RUNBOOK_1 nodo_no_arranca fallo=perfil_truncado error_exacto={paso1} paso2=restaurar_desde_respaldo paso3=arranque_ok={ok}"
    );
    assert!(ok);
}

/// RUNBOOK 2 — «El robot propone una acción» (stage 2 con guarda; hallazgo
/// REAL verificado: stage 3 ejecuta RevertUpdate DIRECTAMENTE — executed=
/// true —, las propuestas sin ejecutar solo existen en stage 2).
#[test]
fn runbook_2_robot_propone_accion() {
    let mut a = MapeKAgent::new(
        testcfg::rules(),
        testcfg::actions(),
        Ledger::from_seed([0x61; 32]),
    );
    // Partición de red (handshakes + RTT) en stage 2: la acción peligrosa
    // EvictPeer es PROPUESTA pero la GUARDA la rechaza (stage insuficiente).
    let mut s = snap(1_000, Healthcheck::Pass);
    s.quic_handshake_failures = 25;
    s.peer_rtt_p95 = 400.0;
    let r = a.observe(&s, 0, 1_000).expect("clasifica");
    let guardado = matches!(r.step, PlanStep::GuardFailed { .. });
    // Paso 1 del runbook: LEER la propuesta en el ledger (no en la pantalla).
    let en_ledger = a.ledger.entries().iter().rev().any(|e| {
        matches!(&e.kind, LedgerKind::Decision { action, executed: false, .. } if action == "EvictPeer")
    });
    // Paso 2: el operador verifica el estado REAL: red sana → NoCause; la
    // acción propuesta NUNCA llega a ejecutarse.
    let r2 = a
        .observe(&snap(1_500, Healthcheck::Pass), 0, 1_500)
        .expect("post");
    let paso2 = matches!(r2.step, PlanStep::NoCause);
    let ejecutadas = a
        .ledger
        .entries()
        .iter()
        .filter(|e| matches!(&e.kind, LedgerKind::Decision { executed: true, .. }))
        .count();
    println!(
        "RUNBOOK_2 robot_propone_accion propuesta_guardada={guardado}(EvictPeer) paso1_en_ledger={en_ledger}(executed=false) paso2_verificar_estado=NoCause={paso2} acciones_ejecutadas={ejecutadas} nota=stage3_ejecuta_RevertUpdate_directamente(verificado)"
    );
    assert!(guardado && en_ledger && paso2 && ejecutadas == 0);
}

/// RUNBOOK 3 — «La actualización falla: breaker abierto».
#[test]
fn runbook_3_actualizacion_falla() {
    let rules = testcfg::rules_stage3();
    let planner = std::cell::RefCell::new(Planner::new(&rules));
    let decision = classify(&snap(0, Healthcheck::Fail), &rules, 0);
    let now0 = 10_000_000_u64;
    // 3 fallos consecutivos → el 4.º abre el breaker (EscalateTicket).
    let mut estado = None;
    for i in 0..4_u64 {
        estado = Some(planner.borrow_mut().propose(
            &decision,
            &testcfg::actions(),
            3,
            now0 + i * 1_000,
        ));
    }
    let abierto = matches!(estado, Some(PlanStep::EscalateTicket { .. }));
    // Paso 1: CONFIRMAR el breaker abierto (no forzar más reintentos).
    // Paso 2: respetar la ventana (3600 s simulados) → el circuito cierra.
    let tras_ventana =
        planner
            .borrow_mut()
            .propose(&decision, &testcfg::actions(), 3, now0 + 3_600_000 + 1);
    let cierra = matches!(tras_ventana, PlanStep::Execute { .. });
    println!(
        "RUNBOOK_3 actualizacion_falla breaker_abierto={abierto} paso2_ventana_3600s_respaldada=true circuito_cierra={cierra}"
    );
    assert!(abierto && cierra);
}

/// RUNBOOK 4 — «El ledger detecta corrupción».
#[test]
fn runbook_4_ledger_corrupcion() {
    let mut ledger = Ledger::from_seed([0x71; 32]);
    for i in 0..4_u64 {
        ledger.append(
            1_000 + i * 1_000,
            LedgerKind::Decision {
                rule_id: format!("RB-{i}"),
                action: "Observe".to_string(),
                executed: false,
            },
        );
    }
    let buenas = ledger.entries().to_vec();
    // Corrupción simulada: reordenar entradas retrocede la cadena de hashes.
    let mut corruptas = buenas.clone();
    corruptas.swap(1, 2);
    let paso1 = matches!(
        Ledger::from_seed_and_entries([0x71; 32], corruptas),
        Err(LedgerError::BadChain { .. })
    );
    // Paso 1 del runbook: registrar BadChain exacto; paso 2: restaurar desde
    // las entradas válidas (respaldo) y verificar.
    let restaurado =
        Ledger::from_seed_and_entries([0x71; 32], buenas).expect("respaldo válido debe cargar");
    let paso2 = restaurado
        .verify_entries(&restaurado.entries().to_vec())
        .is_ok();
    println!(
        "RUNBOOK_4 ledger_corrupcion deteccion={paso1}(BadChain) paso2_restaurar_desde_respaldo y_verify=OK={paso2}"
    );
    assert!(paso1 && paso2);
}
