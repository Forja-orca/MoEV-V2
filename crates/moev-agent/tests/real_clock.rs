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
    u64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0),
    )
    .unwrap_or(0)
}

#[test]
#[ignore = "long: MOEV_LONG_TESTS=1 — 1 h de reloj real; lanzar explícitamente con --ignored"]
fn t6_real_1h_reloj_real() {
    let inicio = unix_ms();
    let t0 = Instant::now();
    let mut a = MapeKAgent::new(
        testcfg::rules(),
        testcfg::actions(),
        Ledger::from_seed([0x42; 32]),
    );
    let (mut eventos, mut ejecutadas, mut would_execute) = (0_u32, 0_u32, 0_u32);

    for i in 0..720_u32 {
        let now_ms = unix_ms();
        // Snapshot fresco: ts == now (skew 0); clock skew detector en 5 s.
        match a.observe(&snap(now_ms), 0, now_ms) {
            Ok(it) => {
                eventos += 1;
                if matches!(
                    it.step,
                    PlanStep::WouldExecute { .. } | PlanStep::Execute { .. }
                ) {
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
        // FIX Q2 (iter-15): `d` ya está en DÍAS desde epoch; el bug de iter-14
        // re-escalaba `d / 1_000` (doble escala días/1000) y pintaba fechas de
        // 1970 en la línea final del log de T6.
        let (y, mo, da) = civil(d);
        format!(
            "{y:04}-{mo:02}-{da:02}T{:02}:{:02}:{:02}Z",
            rem / 3_600_000,
            rem % 3_600_000 / 60_000,
            rem % 60_000 / 1_000
        )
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

/// Q2 (iter-15) — re-calificación de T6 con el formatter UTC CORREGIDO: 10
/// minutos de reloj real (120 iteraciones × 5 s) observe-only. Verifica:
/// (a) fechas UTC válidas en la línea final (el bug de iter-14 pintaba 1970
/// por la doble escala días/1000); (b) `elapsed_s` monotónico en el bucle
/// real; (c) 0 acciones y 0 falsos positivos sobre snapshot sano.
///
/// EJECUTAR EXPLÍCITAMENTE (tarda ~10 min):
///   cargo test --release -p moev-agent --test real_clock t6b -- --ignored --nocapture
///   | tee evidence/robot-observe-10min-fixutc.log
#[test]
#[ignore = "long: MOEV_LONG_TESTS=1 — 10 min de reloj real; lanzar explícitamente con --ignored"]
fn t6b_real_10min_utc_fix() {
    let inicio = unix_ms();
    let t0 = Instant::now();
    let mut a = MapeKAgent::new(
        testcfg::rules(),
        testcfg::actions(),
        Ledger::from_seed([0x43; 32]),
    );
    let (mut eventos, mut ejecutadas, mut would_execute) = (0_u32, 0_u32, 0_u32);
    let mut elapsed_prev = 0_u64;

    for i in 0..120_u32 {
        let now_ms = unix_ms();
        match a.observe(&snap(now_ms), 0, now_ms) {
            Ok(it) => {
                eventos += 1;
                if matches!(
                    it.step,
                    PlanStep::WouldExecute { .. } | PlanStep::Execute { .. }
                ) {
                    would_execute += 1;
                }
                if matches!(it.step, PlanStep::Execute { .. }) {
                    ejecutadas += 1;
                }
            }
            Err(_) => would_execute += 1,
        }
        let elapsed_now = t0.elapsed().as_secs();
        assert!(
            elapsed_now >= elapsed_prev,
            "elapsed_s no monotónico: {elapsed_prev} -> {elapsed_now} en iter {i}"
        );
        elapsed_prev = elapsed_now;
        if i % 24 == 0 {
            println!(
                "T6B_10MIN progreso iter={i}/120 elapsed_s={elapsed_now} eventos={eventos} acciones={ejecutadas} fp={would_execute}"
            );
        }
        sleep(Duration::from_secs(5));
    }

    let elapsed = t0.elapsed().as_secs();
    let fin = unix_ms();
    let horas_utc = |ms: u64| -> String {
        let (d, rem) = (ms / 86_400_000, ms % 86_400_000);
        let (y, mo, da) = civil(d);
        format!(
            "{y:04}-{mo:02}-{da:02}T{:02}:{:02}:{:02}Z",
            rem / 3_600_000,
            rem % 3_600_000 / 60_000,
            rem % 60_000 / 1_000
        )
    };
    let inicio_str = horas_utc(inicio);
    let fin_str = horas_utc(fin);
    // (a) fechas UTC válidas: año razonable y componentes en rango. El bug de
    // iter-14 (`civil(d / 1_000)`) habría pintado 1970-01-2x para hoy.
    let (y0, mo0, da0) = civil(inicio / 86_400_000);
    assert!(y0 >= 2025, "año UTC inválido tras el fix: {y0}");
    assert!(
        (1..=12).contains(&mo0) && (1..=31).contains(&da0),
        "fecha civil inválida: {y0}-{mo0}-{da0}"
    );
    let (yf, _, _) = civil(fin / 86_400_000);
    assert!(yf >= 2025, "año UTC inválido en fin: {yf}");
    println!(
        "T6B_10MIN_OK acciones_ejecutadas={ejecutadas} falsos_positivos={would_execute} eventos_procesados={eventos} elapsed_s={elapsed} inicio_utc={inicio_str} fin_utc={fin_str} ritmo=5s/iter_real stage=1(observe-only) motor=real fix=Q2_civil_d_sin_reescala"
    );
    assert_eq!(eventos, 120, "120 iteraciones del bucle real");
    assert_eq!(ejecutadas, 0, "observe-only: cero acciones ejecutadas");
    assert_eq!(would_execute, 0, "cero falsos positivos");
    assert!(elapsed >= 600, "≥ 10 min de reloj real: {elapsed} s");
    assert_eq!(
        &inicio_str[..10],
        &fin_str[..10],
        "inicio y fin en el mismo día UTC (10 min): {inicio_str} vs {fin_str}"
    );
}
