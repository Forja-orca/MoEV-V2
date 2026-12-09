// D-19 (iter-10): `clippy::pedantic`/`nursery` con allow JUSTIFICADO en el
// código de tests (ver crates/*/tests/chaos.rs).
#![allow(clippy::pedantic, clippy::nursery)]
//! T6-A4 (iter-14) — robot observe-only **1 hora de RELOJ REAL** (no
//! simulado): 720 iteraciones del bucle MAPE-K con sueño real de 5 s entre
//! iteraciones y timestamps del reloj de pared (`SystemTime`), sobre el
//! motor real. Complementa el test simulado de fault_sim.rs (mismo criterio
//! de falso positivo: snapshot sano que produce `WouldExecute|Execute`).
//!
//! EJECUTAR EXPLÍCITAMENTE (tarda ≥ 1 h):
//!   cargo test --release -p moev-agent --test real_clock -- --ignored --nocapture
//!   | tee evidence/robot-observe-1h-real.log

use moev_agent::ledger::Ledger;
use moev_agent::metrics::{Healthcheck, MetricSnapshot};
use moev_agent::plan::PlanStep;
use moev_agent::testcfg;
use moev_agent::MapeKAgent;
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn snap(ts_ms: u64) -> MetricSnapshot {
    MetricSnapshot {
        ts_ms,
        cpu_usage: 30.0,
        vram_free: 8_192,
        quic_handshake_failures: 0,
        receipt_verification_failures: 0,
        update_healthcheck_result: Healthcheck::Pass,
        peer_rtt_p95: 20.0,
        prefill_chunk_latency: 120.0,
        decode_latency_p95: 90.0,
        peer_uptime: 72.0,
    }
}

fn unix_ms() -> u64 {
    u64::try_from(SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0))
        .unwrap_or(0)
}

#[test]
#[ignore = "1 h de reloj real; lanzar explícitamente con --ignored"]
fn t6_real_1h_reloj_real() {
    let inicio = unix_ms();
    let t0 = Instant::now();
    let mut a = MapeKAgent::new(testcfg::rules(), testcfg::actions(), Ledger::from_seed([0x42; 32]));
    let (mut eventos, mut ejecutadas, mut would_execute) = (0_u32, 0_u32, 0_u32);

    for i in 0..720_u32 {
        let now_ms = unix_ms();
        // Snapshot fresco: ts == now (skew 0); clock skew detector en 5 s.
        match a.observe(&snap(now_ms), 0, now_ms) {
            Ok(it) => {
                eventos += 1;
                if matches!(it.step, PlanStep::WouldExecute { .. } | PlanStep::Execute { .. }) {
                    would_execute += 1; // FP: snapshot sano que dispara reparación
                }
                if matches!(it.step, PlanStep::Execute { .. }) {
                    ejecutadas += 1;
                }
            }
            Err(_) => would_execute += 1, // rechazo del monitor sobre snapshot sano
        }
        if i % 72 == 0 {
            println!(
                "T6_REAL progreso iter={i}/720 elapsed_s={} eventos={eventos} acciones={ejecutadas} fp={would_execute}",
                t0.elapsed().as_secs()
            );
        }
        sleep(Duration::from_secs(5));
    }

    let elapsed = t0.elapsed().as_secs();
    let fin = unix_ms();
    let horas_utc = |ms: u64| -> String {
        // ISO UTC legible en el log: seg→"YYYY-MM-DDTHH:MM:SSZ" (civil desde epoch).
        let (d, rem) = (ms / 86_400_000, ms % 86_400_000);
        let (y, mo, da) = civil(d / 1_000);
        format!("{y:04}-{mo:02}-{da:02}T{:02}:{:02}:{:02}Z", rem / 3_600_000, rem % 3_600_000 / 60_000, rem % 60_000 / 1_000)
    };
    println!(
        "T6_REAL_1H acciones_ejecutadas={ejecutadas} falsos_positivos_que_disparan_reparacion={would_execute} eventos_procesados={eventos} elapsed_s={elapsed} inicio_utc={} fin_utc={} ritmo=5s/iter_real stage=1(observe-only) motor=real",
        horas_utc(inicio),
        horas_utc(fin)
    );
    assert_eq!(eventos, 720, "720 iteraciones del bucle real");
    assert_eq!(ejecutadas, 0, "observe-only: cero acciones ejecutadas");
    assert_eq!(would_execute, 0, "cero falsos positivos");
    assert!(elapsed >= 3_600, "≥ 1 h de reloj real: {elapsed} s");
}

/// Fecha civil desde días epoch (algoritmo Howard Hinnant, dominio público).
fn civil(z: u64) -> (u64, u64, u64) {
    let z = z + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}
