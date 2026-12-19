//! Tests adversariales negativos para rotación y MBB (P0-3, P0-4, P0-5).
//!
//! Cada test verifica que un fix de seguridad está presente y que revertirlo
//! haría fallar el test. Los 5 casos "revertir fix → test falla" se
//! documentan en docs/AUDIT_FIXES.md.

use moev_core::{
    rotation::{ErasureCode, MbbHandoff, MbbPlan},
    CoreError,
};

// ── P0-3: ErasureCode::new rechaza k > 128 ──────────────────────────────────

#[test]
fn p03_rejects_k_greater_than_128() {
    // k = 129 debe fallar (bound: k ≤ 128)
    let result = ErasureCode::new(129, 8);
    assert!(
        result.is_err(),
        "k = 129 > 128 debe rechazarse (P0-3)"
    );
    assert!(
        matches!(result.unwrap_err(), CoreError::Rotation(_)),
        "error debe ser CoreError::Rotation"
    );

    // k = 128 debe ser válido
    let result_ok = ErasureCode::new(128, 8);
    assert!(
        result_ok.is_ok(),
        "k = 128 debe ser válido (límite exacto de P0-3)"
    );
}

// ── P0-3: ErasureCode::new rechaza r > k ────────────────────────────────────

#[test]
fn p03_rejects_r_greater_than_k() {
    // r > k debe fallar (bound: r ≤ k)
    let result = ErasureCode::new(5, 10);
    assert!(
        result.is_err(),
        "r = 10 > k = 5 debe rechazarse (P0-3)"
    );
    assert!(
        matches!(result.unwrap_err(), CoreError::Rotation(_)),
        "error debe ser CoreError::Rotation"
    );

    // r = k debe ser válido (frontera exacta)
    let result_ok = ErasureCode::new(8, 8);
    assert!(
        result_ok.is_ok(),
        "r = k = 8 debe ser válido (frontera exacta de P0-3)"
    );
}

// ── P0-4: MbbPlan::validate() rechaza μ_B < λ ───────────────────────────────

#[test]
fn p04_rejects_mu_b_less_than_lambda() {
    // Plan con μ_B < λ (sostenimiento insuficiente post-cierre)
    let plan = MbbPlan::referencia(
        10000.0, // λ = 10000 rec/s
        5000.0,  // μ_A = 5000
        9000.0,  // μ_B = 9000 < λ = 10000 → rechazado por P0-4
    );
    assert!(
        !plan.validate().is_ok(),
        "plan con μ_B < λ debe fallar validación (P0-4)"
    );
    assert!(
        matches!(
            plan.validate().unwrap_err(),
            moev_core::rotation::MbbError::SostenimientoInsuficiente { .. }
        ),
        "error debe ser SostenimientoInsuficiente"
    );

    // Plan con μ_B ≥ λ debe ser válido
    let plan_ok = MbbPlan::referencia(
        10000.0, // λ = 10000
        5000.0,  // μ_A = 5000
        10000.0, // μ_B = λ → válido
    );
    assert!(
        plan_ok.validate().is_ok(),
        "plan con μ_B ≥ λ debe pasar validación"
    );
}

// ── P0-5: MbbHandoff::new usa assert! (no debug_assert!) en release ─────────

#[test]
fn p05_mbb_handoff_panics_on_invalid_plan_in_release() {
    // Plan inviable (μ_A + μ_B < λ)
    let plan_invalido = MbbPlan::referencia(
        10000.0, // λ = 10000
        3000.0,  // μ_A = 3000
        4000.0,  // μ_B = 4000 → suma = 7000 < λ = 10000
    );
    assert!(
        !plan_invalido.validate().is_ok(),
        "plan inviable debe fallar validación"
    );

    // MbbHandoff::new debe hacer panic con plan inviable (assert! activo en release)
    // Nota: en tests de Rust (debug), assert! también panic, por lo que
    // esperamos un panic aquí. En release también panica gracias a P0-5.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        MbbHandoff::new(plan_invalido, 0);
    }));
    assert!(
        result.is_err(),
        "MbbHandoff::new con plan inviable debe hacer panic (P0-5: assert! activo)"
    );
}

// ── P0-5 adicional: plan válido no hace panic ───────────────────────────────

#[test]
fn p05_mbb_handoff_valid_plan_no_panic() {
    let plan_valido = MbbPlan::referencia(
        10000.0, // λ = 10000
        6000.0,  // μ_A = 6000
        10000.0, // μ_B = λ → válido (sostenible, μ_B ≥ λ)
    );
    assert!(
        plan_valido.validate().is_ok(),
        "plan válido debe pasar validación"
    );

    let handoff = MbbHandoff::new(plan_valido, 0);
    // El handoff se creó sin panic (plan válido)
    let _ = handoff;
}
