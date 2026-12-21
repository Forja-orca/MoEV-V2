// iter-37 FASE 2 (B7): tests adversariales de rotación (core) — puerta
// permanente de CI. Cubren P0-3 (bounds MDS del código de borrado), la
// frontera μ_B ≥ λ de P0-4/P0-5 y el pánico fail-closed de `MbbHandoff::new`.
//
// D-19 (iter-10): `clippy::pedantic`/`nursery` con allow JUSTIFICADO en el
// código de tests (legibilidad sobre estilo estricto).
#![forbid(unsafe_code)]
#![allow(clippy::pedantic, clippy::nursery)]

use moev_core::rotation::erasure::ErasureCode;
use moev_core::rotation::mbb::{MbbError, MbbHandoff, MbbPlan};

/// P0-3 (iter-37 B3) + iter-42 fix raíz: `ErasureCode::new` acepta cualquier
/// `(k, r)` con `k ≥ 1`, `r ≥ 1`, `k + r ≤ 255` ahora que `generator_row` usa
/// `y_j = r + j` (disjunto de `x_i ∈ {0..r-1}` sin wrap en `u8`). Esto
/// desbloquea `RS(30,10)` (citado en `ROTACION_FRACTAL.md` §5, donde `r > k`).
#[test]
fn erasure_code_bounds() {
    assert!(ErasureCode::new(0, 1).is_err(), "k=0 debe rechazarse");
    assert!(ErasureCode::new(1, 0).is_err(), "r=0 debe rechazarse");
    assert!(
        ErasureCode::new(128, 128).is_err(),
        "k+r=256 > 255 debe rechazarse"
    );
    assert!(
        ErasureCode::new(128, 127).is_ok(),
        "k=128 r=127 es el máximo MDS con k+r=255"
    );
    assert!(
        ErasureCode::new(50, 150).is_ok(),
        "k=50 r=150 (k+r=200 ≤ 255) es MDS válido con y=r+j"
    );
    assert!(
        ErasureCode::new(10, 20).is_ok(),
        "RS(30,10) citado en ROTACION_FRACTAL.md debe ser válido"
    );
    // El uso real del motor: RS(20,12).
    assert!(
        ErasureCode::new(12, 8).is_ok(),
        "RS(20,12) del motor sigue válido"
    );
    // Verificación MDS real con r > k: RS(30,10) reconstruye desde 10 paridades.
    let rs30 = ErasureCode::new(10, 20).expect("RS(30,10)");
    let data: Vec<Vec<u8>> = (0..10u8).map(|i| vec![i; 16]).collect();
    let parity = rs30.encode(&data).expect("encode");
    let only_parity: Vec<(usize, Vec<u8>)> = (0..10).map(|i| (10 + i, parity[i].clone())).collect();
    assert_eq!(rs30.reconstruct(&only_parity).expect("reconstruct"), data);
}

/// P0-4/P0-5 (frontera iter-35 + iter-37): un plan con solape viable pero
/// `μ_B < λ` se RECHAZA por sostenimiento post-cierre (ley D1b); el plan de
/// referencia `μ_B = λ` se ACEPTA en la frontera inclusiva.
#[test]
fn plan_referencia_rechaza_mu_b_insuficiente_post_ventana() {
    // Solape viable (μ_A+μ_B ≥ λ) pero B no sostiene tras el cierre de A.
    let deficitario = MbbPlan::referencia(10_000.0, 10_000.0, 8_800.0);
    assert!(
        deficitario.viable(),
        "el solape SÍ es viable (primera frontera pasa)"
    );
    match deficitario.validate() {
        Err(MbbError::SostenimientoInsuficiente { lambda, mu_b }) => {
            assert_eq!(lambda, 10_000.0);
            assert_eq!(mu_b, 8_800.0);
        }
        otro => panic!("se esperaba SostenimientoInsuficiente, se obtuvo: {otro:?}"),
    }

    // Frontera inclusiva: μ_B = λ es exactamente sostenible.
    let frontera = MbbPlan::referencia(10_000.0, 6_000.0, 10_000.0);
    assert!(
        frontera.validate().is_ok(),
        "μ_B = λ en la frontera se acepta"
    );

    // El plan del contrato (referencia iter-35) sigue validando.
    let contrato = MbbPlan::referencia(10_000.0, 10_000.0, 10_000.0);
    assert!(
        contrato.validate().is_ok(),
        "plan de referencia del contrato"
    );
}

/// P0-5 (iter-37 B4): `MbbHandoff::new` hace PANIC con un plan inválido en
/// CUALQUIER perfil (`assert!`, no `debug_assert!` — el bypass de release
/// quedaba sin la barrera). SIN el fix este test FALLA en release (no hay
/// panic con `debug_assert!` compilado fuera).
#[test]
fn mbb_handoff_new_panics_con_plan_invalido() {
    let invalido = MbbPlan::referencia(10_000.0, 10_000.0, 8_800.0);
    let valido = MbbPlan::referencia(10_000.0, 10_000.0, 10_000.0);

    // Plan inviable → panic (fail-closed), también en release.
    let pánico = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _h = MbbHandoff::new(invalido, 0);
    }));
    assert!(
        pánico.is_err(),
        "MbbHandoff::new debe hacer panic con plan inválido"
    );

    // Plan válido → no panic (el flujo honesto no se ve afectado).
    let limpio = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _h = MbbHandoff::new(valido, 42);
    }));
    assert!(
        limpio.is_ok(),
        "MbbHandoff::new acepta el plan válido sin panic"
    );
}
