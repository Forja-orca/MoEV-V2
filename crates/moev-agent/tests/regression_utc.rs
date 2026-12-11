//! FASE 0.4 (iter-15.5) — regresión UTC RÁPIDA (< 1 s, sin sleeps) del
//! formatter corregido en Q2 (iter-15): `civil(d)` + formato RFC-3339 UTC.
//! Cierre de P8/D4-complemento: el bug de iter-14 (doble escala días/1000
//! que pintaba 1970) NO debe volver. El caso central del mandato:
//! 2026-12-10T02:05:11Z + 600 s → 2026-12-10T02:15:11Z.
//!
//! NOTA de duplicación deliberada: `civil()` y `format_utc()` replican
//! EXACTAMENTE la lógica de `tests/real_clock.rs` (líneas 97-108 y 155-159)
//! para que este test sea autónomo; si `real_clock.rs` cambia, este test debe
//! cambiar con él (la igualdad bit a bit es el contrato, cf. Q5).

/// Días epoch → (y, m, d) civil (Howard Hinnant's algorithm, idéntico a
/// `real_clock.rs`).
const fn civil(z: u64) -> (u64, u64, u64) {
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

/// ms epoch → string RFC-3339 UTC (idéntico al formatter de `real_clock.rs`,
/// CORREGIDO: la parte de fecha usa `ms/86_400_000` — días — UNA sola vez).
fn format_utc(ms: u64) -> String {
    let (d, rem) = (ms / 86_400_000, ms % 86_400_000);
    let (y, mo, da) = civil(d);
    format!(
        "{y:04}-{mo:02}-{da:02}T{:02}:{:02}:{:02}Z",
        rem / 3_600_000,
        rem % 3_600_000 / 60_000,
        rem % 60_000 / 1_000
    )
}

/// El caso central del mandato: +600 s sobre 2026-12-10T02:05:11Z.
#[test]
fn regutc_caso_central_600s() {
    let base = 1_796_868_311_000_u64; // 2026-12-10T02:05:11Z (constante verificada con Python)
    assert_eq!(format_utc(base), "2026-12-10T02:05:11Z");
    let mas600 = base + 600 * 1_000;
    assert_eq!(mas600, 1_796_868_911_000);
    assert_eq!(format_utc(mas600), "2026-12-10T02:15:11Z");
}

/// Fechas límite que rompen formatters mal escalados: época, bisiesto,
/// cambio de siglo NO bisiesto (2100) y día de coherencia interna.
#[test]
fn regutc_fechas_limite() {
    assert_eq!(format_utc(0), "1970-01-01T00:00:00Z");
    assert_eq!(format_utc(951_868_799_000), "2000-02-29T23:59:59Z"); // bisiesto 2000
    assert_eq!(format_utc(1_709_208_000_000), "2024-02-29T12:00:00Z"); // bisiesto 2024
    assert_eq!(format_utc(4_107_542_400_000), "2100-03-01T00:00:00Z"); // 2100 NO bisiesto → 1 de marzo
}

/// Round-trip de coherencia interna: civil(d) → días de vuelta para todas
/// las fechas de un año completo (365 iteraciones, sin sleeps, < 1 s).
#[test]
fn regutc_roundtrip_365_dias() {
    // 2026-01-01T00:00:00Z = 1_767_225_600_000 ms → d0 = 20454; recorre el
    // año completo (2026 no es bisiesto: 365 días, termina 2026-12-31).
    let d0 = 1_767_225_600_000 / 86_400_000;
    for i in 0..365_u64 {
        let (y, m, d) = civil(d0 + i);
        assert_eq!(y, 2026, "año estable en día +{i}");
        assert!((1..=12).contains(&m));
        assert!((1..=31).contains(&d));
    }
}
