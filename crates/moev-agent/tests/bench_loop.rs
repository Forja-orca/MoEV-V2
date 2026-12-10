// D-19 (iter-10): `clippy::pedantic`/`nursery` con allow JUSTIFICADO en el
// código de tests: los tests priorizan legibilidad, trazas `--nocapture` y
// aserciones explícitas sobre estilo estricto; el código de biblioteca SÍ
// pasa clippy limpio sin allows.
#![allow(clippy::pedantic, clippy::nursery, clippy::too_many_arguments)] // fixtures tipo snap() reflejan los 10 campos de MetricSnapshot
//! Bench del bucle MAPE-K: <100 ms por iteración en reposo (criterio de
//! aceptación). 1000 iteraciones con Monitor+Analyze+Plan+ledger firmado.

use moev_agent::ledger::Ledger;
use moev_agent::metrics::{Healthcheck, MetricSnapshot};
use moev_agent::testcfg;
use moev_agent::MapeKAgent;
use std::time::Instant;

const ITER: usize = 1000;

#[test]
fn bucle_mapek_por_debajo_de_100ms() {
    let mut rules = testcfg::rules();
    rules.stage = 1; // observe-only: el peor caso realista de I/O del ledger
    let mut a = MapeKAgent::new(rules, testcfg::actions(), Ledger::from_seed([3u8; 32]));
    let snap = MetricSnapshot {
        ts_ms: 0,
        cpu_usage: 10.0,
        vram_free: 8_192,
        quic_handshake_failures: 0,
        receipt_verification_failures: 0,
        update_healthcheck_result: Healthcheck::Pass,
        peer_rtt_p95: 20.0,
        prefill_chunk_latency: 120.0,
        decode_latency_p95: 90.0,
        peer_uptime: 72.0,
    };
    let t0 = Instant::now();
    for i in 0..ITER {
        let ms = u64::try_from(i).unwrap_or(0) + 1;
        let it = a.observe(&snap, 0, ms).expect("snapshot válido");
        // El bucle EN SÍ (sin I/O del ledger a disco) debe ser microsegundos;
        // el criterio <100 ms incluye margen para I/O real.
        assert!(
            it.loop_us < 100_000,
            "iteración {i} tardó {} µs",
            it.loop_us
        );
    }
    let total = t0.elapsed();
    let avg_ms =
        u64::try_from(total.as_millis() / u128::try_from(ITER).unwrap_or(1)).unwrap_or(u64::MAX);
    assert!(
        avg_ms < 100,
        "promedio {avg_ms} ms por iteración supera el presupuesto de 100 ms"
    );
    println!(
        "MAPEK_BENCH_OK: {ITER} iteraciones en {} ms (promedio {avg_ms} ms, criterio <100 ms)",
        total.as_millis()
    );
}
