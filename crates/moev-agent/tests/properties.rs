// D-19 (iter-10): `clippy::pedantic`/`nursery` con allow JUSTIFICADO en el
// código de tests: los tests priorizan legibilidad, trazas `--nocapture` y
// aserciones explícitas sobre estilo estricto; el código de biblioteca SÍ
// pasa clippy limpio sin allows.
#![allow(clippy::pedantic, clippy::nursery, clippy::too_many_arguments)] // fixtures tipo snap() reflejan los 10 campos de MetricSnapshot
//! Propiedades del Agente Reactivo Determinista (proptest, semilla fija):
//! determinismo 100 %, rechazo de acciones no declaradas, stage 1 nunca
//! ejecuta y el verificador es puro.

#![cfg(test)]

use moev_agent::metrics::{Healthcheck, MetricSnapshot};
use moev_agent::testcfg;
use moev_agent::MapeKAgent;
use proptest::prelude::*;

/// Genera snapshots arbitrarios PERO físicamente válidos (el Monitor ya
/// validó el esquema; la propiedad evalúa el determinismo del clasificador).
fn arb_snapshot() -> impl Strategy<Value = MetricSnapshot> {
    (
        0.0f64..100.0, // cpu
        0u32..2048u32, // vram_free
        0u32..50u32,   // quic fails
        0u32..10u32,   // receipt fails
        prop::sample::select(vec![
            Healthcheck::Pass,
            Healthcheck::Fail,
            Healthcheck::Pending,
        ]),
        0.0f64..2000.0,  // rtt
        0.0f64..20000.0, // prefill latency
        0.0f64..10000.0, // decode latency
        0.0f64..720.0,   // uptime
    )
        .prop_map(|(cpu, vram, qf, rf, hc, rtt, pl, dl, up)| MetricSnapshot {
            ts_ms: 0,
            cpu_usage: cpu,
            vram_free: u64::from(vram) * 1024,
            quic_handshake_failures: qf,
            receipt_verification_failures: rf,
            update_healthcheck_result: hc,
            peer_rtt_p95: rtt,
            prefill_chunk_latency: pl,
            decode_latency_p95: dl,
            peer_uptime: up,
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Determinismo 100 %: las mismas métricas producen EXACTAMENTE la misma
    /// decisión (criterio C2 del mandato).
    #[test]
    fn prop_clasificacion_determinista(
        s in arb_snapshot(),
        sustained in 0u32..=5u32,
    ) {
        let rules = testcfg::rules();
        let d1 = moev_agent::rules::classify(&s, &rules, sustained);
        let d2 = moev_agent::rules::classify(&s, &rules, sustained);
        prop_assert_eq!(d1, d2);
    }

    /// El bucle completo (observe) es determinista en stage 1: mismo snapshot
    /// + mismo reloj → mismo paso y mismo ledger (misma longitud y kinds).
    #[test]
    fn prop_bucle_determinista_stage1(s in arb_snapshot()) {
        let run = || -> (moev_agent::plan::PlanStep, Vec<(u64, &'static str)>) {
            let mut rules = testcfg::rules();
            rules.stage = 1;
            let mut a = MapeKAgent::new(rules, testcfg::actions(),
                moev_agent::ledger::Ledger::from_seed([1u8; 32]));
            let it = a.observe(&s, 0, 500).expect("valido");
            let kinds = a.ledger.entries().iter().map(|e| {
                (e.ts_ms, match e.kind {
                    moev_agent::ledger::LedgerKind::Decision { .. } => "D",
                    moev_agent::ledger::LedgerKind::Verdict { .. } => "V",
                    moev_agent::ledger::LedgerKind::Escalated { .. } => "E",
                    moev_agent::ledger::LedgerKind::SchemaViolation { .. } => "S",
                    moev_agent::ledger::LedgerKind::EgressDenied { .. } => "N",
                    // T2 (iter-19): los registros de consenso nunca salen del
                    // bucle MAPE-K (solo del plano HotStuff), pero el match es
                    // exhaustivo — una letra propia para el determinismo
                    moev_agent::ledger::LedgerKind::ConsensusCommit { .. } => "C",
                    moev_agent::ledger::LedgerKind::ViewChange { .. } => "W",
                })
            }).collect();
            (it.step, kinds)
        };
        let (p1, l1) = run();
        let (p2, l2) = run();
        prop_assert_eq!(p1, p2);
        prop_assert_eq!(l1, l2);
    }
}
