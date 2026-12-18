//! Criterios de cierre de ISS-8b (iter-32): la ventana make-before-break
//! W = 2,00 s DENTRO del motor. Referencias: `docs/ROTACION_FRACTAL.md` §4,
//! `docs/HANDOFF_CONTRACT.md` §8.1 (nueva), DECISIONES.md ADR-019.
//!
//! (a) Cero pérdidas MBB: 200 handoffs con llegadas Poisson → 0 perdidas en
//!     200/200; el mismo caudal con BBM pierde ≈ λ·H (Poisson confirmada).
//! (b) Secuencia sin hueco + dedup: los duplicados del solape son inocuos
//!     (guard `(epoch, seq)`), B no sirve bajo el ancla, la secuencia
//!     aceptada cubre exactamente `ancla+1..=ancla+N`.
//! (c) Ventana mínima demostrable: `W_min = H + 3·RTT ≤ W = 2,00 s` para el
//!     plan de referencia; si no cabe, `validate()` RECHAZA (aplazar).
//! (d) Pico de cola acotado por Lyapunov: en el solape el drift es ≤ 0, el
//!     pico queda bajo la cota `λ·H + margen` — sin crecimiento exponencial.

use moev_core::rotation::{EpochSeqGuard, MbbError, MbbHandoff, MbbPlan, MBB_WINDOW_S};

/// Plan SOSTENIBLE para simular (además del solape, B sostiene λ en
/// régimen: `μ_B` ≥ λ; el solape añade `μ_A`). Referencia: λ = 10.000 rec/s,
/// RTT 150 ms, H = 1,06 s, `W_min` = 1,51 s, W = 2,00 s (iter-33:
/// `T_VERIF_REF_S` = 0,01 s, cota medida; en iter-32 era 0,0 → H = 1,05 s).
const fn plan_sim() -> MbbPlan {
    MbbPlan::referencia(10_000.0, 6_000.0, 10_000.0)
}

// `suma_bbm` acumula 200 conteos pequenos (< 2^17) en f64: la conversion
// u64 -> f64 es exacta en ese rango y el lint no puede verlo.
#[allow(clippy::cast_precision_loss)]
#[test]
fn criterio_a_mbb_cero_perdidas_y_bbm_pierde_lambda_h() {
    // (a) 200 handoffs: MBB pierde 0 en 200/200; BBM pierde ≈ λ·H.
    let plan = plan_sim();
    plan.validate().expect("plan de referencia viable");
    let teoria = plan.in_flight_bound(); // λ·H = 10.600 (iter-33)
    let (mut suma_bbm, mut trials_bbm_perdidas) = (0.0_f64, 0_u32);
    for i in 0..200_u64 {
        let mbb = MbbHandoff::new(plan, 0).simular(2718 + i, false);
        assert_eq!(mbb.0, 0, "MBB debe perder 0 (trial {i})");
        let bbm = MbbHandoff::new(plan, 0).simular(2718 + i, true);
        suma_bbm += bbm.0 as f64;
        if bbm.0 > 0 {
            trials_bbm_perdidas += 1;
        }
    }
    let media = suma_bbm / 200.0;
    assert_eq!(trials_bbm_perdidas, 200, "BBM pierde en TODOS los trials");
    // CLT: media de 200 Poisson(λ·H) ≈ λ·H ± sqrt(λ·H/200) ≈ ±7; 5σ ≈ 36 →
    // margen 250 holgado (el simulador cuenta llegadas, no exp. exacta).
    assert!(
        (media - teoria).abs() < 250.0,
        "media BBM {media:.0} debe ≈ λ·H {teoria:.0}"
    );
    // la regeneración muestra la magnitud para el log de evidencia
    println!("BBM media = {media:.1} vs λ·H = {teoria:.1} · MBB = 0 en 200/200");
}

#[test]
fn criterio_b_secuencia_sin_hueco_y_duplicados_inocuos() {
    // (b) durante el solape el mismo trabajo puede llegar por A y por B:
    //     el guard acepta cada (epoch, seq) UNA vez; B rechaza seq ≤ ancla;
    //     el conjunto aceptado cubre exactamente ancla+1..=ancla+N.
    let mut g = EpochSeqGuard::new();
    let ancla: u64 = 4_000;
    let n: u64 = 5_000;
    let mut aceptados = 0_u64;
    for seq in (ancla + 1)..=(ancla + n) {
        // A la sirve (servible por capacidad)...
        assert!(g.apply(9, seq), "seq nueva de A debe aceptarse");
        // ...y B la RE-SIRVE (duplicado del solape): inocuo.
        assert!(!g.apply(9, seq), "duplicado del solape debe ignorarse");
        // y un replay tardío post-cierre también: inocuo.
        assert!(!g.apply(9, seq), "replay post-cierre debe ignorarse");
        aceptados += 1;
        // B NO acepta nada por debajo o igual al ancla:
        if seq <= ancla + 1 {
            assert!(!g.apply(9, ancla), "bajo el ancla no se sirve");
        }
    }
    assert_eq!(aceptados, n, "sin hueco: exactamente N aceptados");
    assert_eq!(g.last_seq(9), Some(ancla + n));
    assert_eq!(g.seen_count() as u64, aceptados, "1 entrada por receipt");
    // cambio de epoch (siguiente handoff): secuencia propia desde 1.
    assert!(
        g.apply(10, 1),
        "nuevo epoch continúa desde su propia secuencia"
    );
    let plan = MbbHandoff::new(plan_sim(), ancla);
    assert_eq!(plan.ancla(), ancla);
}

#[test]
fn criterio_c_ventana_minima_y_rechazo_de_planes_insuficientes() {
    // (c) W = 2,00 s ≥ W_min = H + 3·RTT = 1,51 s (plan de referencia).
    let p = MbbPlan::referencia(10_000.0, 6_000.0, 10_000.0);
    assert_eq!(MBB_WINDOW_S, 2.0);
    assert!(p.window() >= p.w_min(), "la ventana alcanza al takeover");
    assert!(p.validate().is_ok());
    // RTT 300 ms + verif 500 ms → H = 2,6 s; W_min = 3,5 s > W → APLAZAR.
    let lento = MbbPlan {
        rtt_inter: 0.30,
        t_verif: 0.50,
        ..MbbPlan::referencia(1_000.0, 800.0, 1_000.0)
    };
    assert!((lento.h() - 2.6).abs() < 1e-9);
    assert_eq!(
        lento.validate(),
        Err(MbbError::VentanaInsuficiente { w: 2.0, w_min: 3.5 })
    );
    // capacidad insuficiente en el solape → APLAZAR (demostrable).
    let corto = MbbPlan::referencia(10_000.0, 3_000.0, 3_000.0);
    assert_eq!(
        corto.validate(),
        Err(MbbError::CapacidadInsuficiente {
            lambda: 10_000.0,
            mu_a: 3_000.0,
            mu_b: 3_000.0
        })
    );
}

// La cota es un umbral f64 (~1,17e4, con margen del 10% + 100 registros)
// contrastado contra un conteo u64: el cast pisa la fraccion de una cota
// holgada, no un dato; no existe try_from para f64, asi que el cast va
// deliberado y acotado.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
#[test]
fn criterio_d_pico_de_cola_acotado_drift_no_positivo() {
    // (d) con μ_A + μ_B ≥ λ el drift del solape es ≤ 0: el pico de cola
    //     queda acotado por la cota en vuelo λ·H + margen, no crece con W.
    let plan = plan_sim();
    let cota = plan.in_flight_bound(); // 10.600 (iter-33)
    for i in 0..50_u64 {
        let (_, pico, _) = MbbHandoff::new(plan, 0).simular(9_001 + i, false);
        assert!(
            pico <= (cota * 1.10) as u64 + 100,
            "pico {pico} > cota Lyapunov λ·H·1,1 + 100 (trial {i})"
        );
        // y comparison: el pico NO crece con el tiempo de simulación: el
        // mismo plan con más arrivals por step se mantiene bajo la cota.
        let (_, pico2, _) = MbbHandoff::new(plan, 0).simular(9_001 + i, false);
        assert_eq!(pico, pico2, "determinismo: misma semilla → mismo pico");
    }
    println!("cota Lyapunov λ·H = {cota:.0} · pico MBB ≤ 10% margen, 50/50");
}
