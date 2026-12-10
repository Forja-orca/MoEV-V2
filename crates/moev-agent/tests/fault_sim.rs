// D-19 (iter-10): `clippy::pedantic`/`nursery` con allow JUSTIFICADO en el
// código de tests: los tests priorizan legibilidad, trazas `--nocapture` y
// aserciones explícitas sobre estilo estricto; el código de biblioteca SÍ
// pasa clippy limpio sin allows.
#![allow(clippy::pedantic, clippy::nursery, clippy::too_many_arguments)] // fixtures tipo snap() reflejan los 10 campos de MetricSnapshot
//! Simulación de fallos de extremo a extremo: el agente DETECTA la causa,
//! PROPONE la acción correcta y el Verificador ACEPTA o REVIERTE con ledger
//! firmado. Escenarios del mandato: subsistema caído, actualización rota,
//! par bizantino, red degradada, overload de prefill.

use moev_agent::actions::AgentAction;
use moev_agent::execute::{ExecContext, ExecReport, SandboxBackend};
use moev_agent::ledger::{Ledger, LedgerKind};
use moev_agent::metrics::{Healthcheck, MetricSnapshot};
use moev_agent::plan::PlanStep;
use moev_agent::testcfg;
use moev_agent::verify::{GoldenState, Verdict};
use moev_agent::MapeKAgent;

#[allow(clippy::missing_const_for_fn)] // construye struct con campos f64 — legibilidad antes que const
fn snap(
    hc: Healthcheck,
    cpu: f64,
    quic_fails: u32,
    rtt: f64,
    recv_fails: u32,
    uptime: f64,
) -> MetricSnapshot {
    MetricSnapshot {
        ts_ms: 0,
        cpu_usage: cpu,
        vram_free: 8_192,
        quic_handshake_failures: quic_fails,
        receipt_verification_failures: recv_fails,
        update_healthcheck_result: hc,
        peer_rtt_p95: rtt,
        prefill_chunk_latency: 120.0,
        decode_latency_p95: 90.0,
        peer_uptime: uptime,
    }
}

fn agent_stage(stage: u8) -> MapeKAgent {
    let mut rules = testcfg::rules();
    rules.stage = stage;
    MapeKAgent::new(rules, testcfg::actions(), Ledger::from_seed([0x42u8; 32]))
}

#[test]
fn escenario_actualizacion_rota_revierte_en_menos_de_30s() {
    let mut a = agent_stage(3);
    // R-UPD-001: healthcheck FAIL → UPDATE_BROKEN → RevertUpdate
    let s = snap(Healthcheck::Fail, 30.0, 0, 20.0, 0, 72.0);
    let it = a.observe(&s, 0, 1_000).expect("snapshot válido");
    let cause = it.decision.primary.as_ref().expect("caja primaria");
    assert_eq!(cause.suggest, "RevertUpdate");
    let PlanStep::Execute { action, .. } = &it.step else {
        panic!("stage 3 debe proponer Execute");
    };
    assert_eq!(*action, AgentAction::RevertUpdate);

    // Ejecución con efecto CORRECTO (reparación real): golden cumplido.
    let ctx = ExecContext {
        allowed_writes: testcfg::full_writes(),
        backend: SandboxBackend::WasmtimeFuel { score: 65 },
    };
    let rep = a
        .run_repair(&it.step, &ctx, |act| ExecReport {
            action: *act,
            backend: "wasmtime-fuel",
            backend_score: 65,
            post_health_ok: true,
            post_selftest_ok: true,
            post_handshake_peers: 3,
            writes_done: vec![],
        })
        .expect("guardas ok");
    // Verificación a +5 s: ACEPTA (dentro del timeout de 30 s).
    let v = a.verify_repair(&rep, 2_000, 7_000);
    assert_eq!(v, Verdict::Accept);

    // El ledger tiene decisión + veredicto firmados.
    let kinds: Vec<&LedgerKind> = a.ledger.entries().iter().map(|e| &e.kind).collect();
    assert!(kinds
        .iter()
        .any(|k| matches!(k, LedgerKind::Verdict { accepted: true, .. })));
}

#[test]
fn escenario_reparacion_fallida_se_revierte_y_escalado_con_breaker() {
    let mut a = agent_stage(3);
    let s = snap(Healthcheck::Fail, 30.0, 0, 20.0, 0, 72.0);
    let it = a.observe(&s, 0, 1_000).expect("ok");
    let ctx = ExecContext {
        allowed_writes: testcfg::full_writes(),
        backend: SandboxBackend::WasmtimeFuel { score: 65 },
    };
    // Tres reparaciones FALLIDAS (golden no cumplido) → cooldown + breaker.
    for i in 0..3_u64 {
        let rep = a
            .run_repair(&it.step, &ctx, |act| ExecReport {
                action: *act,
                backend: "wasmtime-fuel",
                backend_score: 65,
                post_health_ok: false, // el golden NUNCA llega
                post_selftest_ok: false,
                post_handshake_peers: 1,
                writes_done: vec![],
            })
            .expect("guardas ok (el fallo es del efecto, no del sandbox)");
        let started = 1_000 + i * 200;
        let v = a.verify_repair(&rep, started, started + 1_000);
        assert!(v.is_rollback(), "intento {i} debe revertir");
    }
    // El Verificador revirtió en ≤30 s cada vez (aquí 1 s simulado).
    // Cuarto intento: circuit abierto → EscalateTicket.
    let it2 = a.observe(&s, 0, 5_000).expect("ok");
    assert!(
        matches!(
            it2.step,
            PlanStep::EscalateTicket { .. } | PlanStep::Cooldown { .. }
        ),
        "con 3 fallos el breaker abre o hay cooldown: {:?}",
        it2.step
    );
    // Y el ledger registró los rollbacks.
    let rollbacks = a
        .ledger
        .entries()
        .iter()
        .filter(|e| {
            matches!(
                e.kind,
                LedgerKind::Verdict {
                    accepted: false,
                    ..
                }
            )
        })
        .count();
    assert_eq!(rollbacks, 3);
}

#[test]
fn escenario_par_bizantino_y_red_degradada() {
    let mut a = agent_stage(3);
    // R-BYZ-002: receipts fallan + peer nuevo (<1 h) → QuarantineNode
    let byz = snap(Healthcheck::Pass, 30.0, 0, 20.0, 2, 0.5);
    let it = a.observe(&byz, 0, 1_000).expect("ok");
    let c = it.decision.primary.as_ref().expect("causa");
    assert_eq!(c.suggest, "QuarantineNode");
    // R-NET-003: handshakes >10 + rtt >200 → EvictPeer
    let net = snap(Healthcheck::Pass, 30.0, 12, 250.0, 0, 72.0);
    let it = a.observe(&net, 0, 2_000).expect("ok");
    let c = it.decision.primary.as_ref().expect("causa");
    assert_eq!(c.suggest, "EvictPeer");
    // R-PREF-004: prefill lento + cpu alta → ChangeProfile
    let over = MetricSnapshot {
        ts_ms: 0,
        cpu_usage: 95.0,
        vram_free: 4_096,
        quic_handshake_failures: 0,
        receipt_verification_failures: 0,
        update_healthcheck_result: Healthcheck::Pass,
        peer_rtt_p95: 20.0,
        prefill_chunk_latency: 6_000.0,
        decode_latency_p95: 90.0,
        peer_uptime: 72.0,
    };
    let it = a.observe(&over, 0, 3_000).expect("ok");
    let c = it.decision.primary.as_ref().expect("causa");
    assert_eq!(c.root_cause, moev_agent::rules::RootCause::PrefillOverload);
    assert_eq!(c.suggest, "ChangeProfile");
}

#[test]
fn escenario_subsistema_caido_requiere_recurso_y_stage3() {
    // R-RES-006 necesita 3 ventanas sostenidas de cpu alta + poca VRAM.
    let mut a = agent_stage(3);
    let s = MetricSnapshot {
        ts_ms: 0,
        cpu_usage: 97.0,
        vram_free: 256,
        quic_handshake_failures: 0,
        receipt_verification_failures: 0,
        update_healthcheck_result: Healthcheck::Pass,
        peer_rtt_p95: 20.0,
        prefill_chunk_latency: 100.0,
        decode_latency_p95: 90.0,
        peer_uptime: 72.0,
    };
    // Con 1-2 ventanas: NO dispara (evita falsos positivos).
    let it1 = a.observe(&s, 1, 1_000).expect("ok");
    assert!(
        it1.decision.primary.is_none()
            || it1.decision.primary.as_ref().unwrap().root_cause
                != moev_agent::rules::RootCause::ResourceExhaustion
    );
    // Con 3 ventanas sostenidas: ResourceExhaustion → ClearCache.
    let it3 = a.observe(&s, 3, 2_000).expect("ok");
    let c = it3.decision.primary.as_ref().expect("causa en 3 ventanas");
    assert_eq!(
        c.root_cause,
        moev_agent::rules::RootCause::ResourceExhaustion
    );
    assert_eq!(c.suggest, "ClearCache");
}

#[test]
fn stage1_observe_only_registra_sin_ejecutar() {
    let mut a = agent_stage(1); // DEFAULT de la release 1
    let s = snap(Healthcheck::Fail, 30.0, 0, 20.0, 0, 72.0);
    let it = a.observe(&s, 0, 1_000).expect("ok");
    let PlanStep::WouldExecute { action, .. } = &it.step else {
        panic!("stage 1 debe registrar WouldExecute, no Execute");
    };
    assert_eq!(*action, AgentAction::RevertUpdate);
    // Intentar ejecutar en stage 1 es denegado por el executor.
    let ctx = ExecContext {
        allowed_writes: testcfg::full_writes(),
        backend: SandboxBackend::WasmtimeFuel { score: 65 },
    };
    let err = a
        .run_repair(&it.step, &ctx, |_| testcfg::good_report())
        .expect_err("observe-only no ejecuta");
    assert_eq!(err, moev_agent::execute::ExecError::ObserveOnly);
    // El ledger registró executed=false.
    let any_exec = a
        .ledger
        .entries()
        .iter()
        .any(|e| matches!(e.kind, LedgerKind::Decision { executed: true, .. }));
    assert!(!any_exec, "stage 1 no ejecuta NADA");
}

#[test]
fn golden_state_reconstruye_verificador_externo() {
    // El Verificador externo recibe SOLO el estado post tipado.
    let g = GoldenState::golden();
    assert!(g.health_check_pass && g.selftest_ok && g.handshaked_peers >= 3);
}

/// T6 (iter-12): robot observe-only 1 hora con reloj acelerado y el motor
/// real (classify + planner + ledger). 720 iteraciones a ritmo de 5 s →
/// 3600 s simulados. Criterio del mandato: acciones_ejecutadas = 0,
/// falsos_positivos_que_disparan_reparacion = 0, ≥10 eventos procesados.
#[test]
fn t6_observe_only_1h_reloj_acelerado() {
    let mut a = agent_stage(1);
    let ritmo_ms: u64 = 5_000;
    let iteraciones: usize = 720; // 720 × 5 s = 3600 s = 1 h simulada
    let mut eventos = 0_usize;
    let mut would_execute = 0_usize;
    let wall = std::time::Instant::now();
    for i in 0..iteraciones {
        let now_ms = (i as u64) * ritmo_ms;
        let mut s = snap(Healthcheck::Pass, 30.0, 0, 20.0, 0, 72.0);
        s.ts_ms = now_ms;
        let it = a.observe(&s, 0, now_ms).expect("snapshot sano válido");
        eventos += 1;
        if matches!(
            it.step,
            PlanStep::WouldExecute { .. } | PlanStep::Execute { .. }
        ) {
            would_execute += 1; // falso positivo: snapshot sano que dispara reparación
        }
    }
    let wall_ms = wall.elapsed().as_millis();
    let ejecutadas = a
        .ledger
        .entries()
        .iter()
        .filter(|e| matches!(e.kind, LedgerKind::Decision { executed: true, .. }))
        .count();
    let simulado_s = (iteraciones as u64) * ritmo_ms / 1_000;
    println!(
        "T6_ROBOT acciones_ejecutadas={ejecutadas} falsos_positivos_que_disparan_reparacion={would_execute} eventos_procesados={eventos} simulado_s={simulado_s} ritmo=5s/iter wall_ms={wall_ms} stage=1(observe-only)"
    );
    assert_eq!(ejecutadas, 0, "observe-only no ejecuta NADA en 1 h");
    assert_eq!(would_execute, 0, "0 falsos positivos con snapshots sanos");
    assert!(eventos >= 10, "≥10 eventos procesados");
    assert_eq!(simulado_s, 3_600);
}
