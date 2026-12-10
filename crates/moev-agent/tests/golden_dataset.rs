// D-19 (iter-10): `clippy::pedantic`/`nursery` con allow JUSTIFICADO en el
// código de tests: los tests priorizan legibilidad, trazas `--nocapture` y
// aserciones explícitas sobre estilo estricto; el código de biblioteca SÍ
// pasa clippy limpio sin allows.
#![allow(clippy::pedantic, clippy::nursery, clippy::too_many_arguments)] // fixtures tipo snap() reflejan los 10 campos de MetricSnapshot
//! C1 — Golden dataset de fallos etiquetados (≥50) y precisión del árbol de
//! fallos. Las ETIQUETAS se redactan desde la especificación del mandato
//! (tabla de reglas), NO desde la implementación: el test mide la alineación
//! implementación↔especificación. Criterio: precisión ≥ 95 % con matriz de
//! confusión adjunta en el log (--nocapture).

use moev_agent::metrics::{Healthcheck, MetricSnapshot};
use moev_agent::rules::{classify, RootCause};
use moev_agent::testcfg;
use std::collections::BTreeMap;

/// Etiqueta del dataset: la causa según la ESPECIFICACIÓN, o None (sano).
type Label = Option<RootCause>;

fn snap(
    cpu: f64,
    vram: u64,
    quic: u32,
    receipts: u32,
    hc: Healthcheck,
    rtt: f64,
    prefill: f64,
    decode: f64,
    uptime: f64,
) -> MetricSnapshot {
    MetricSnapshot {
        ts_ms: 0,
        cpu_usage: cpu,
        vram_free: vram,
        quic_handshake_failures: quic,
        receipt_verification_failures: receipts,
        update_healthcheck_result: hc,
        peer_rtt_p95: rtt,
        prefill_chunk_latency: prefill,
        decode_latency_p95: decode,
        peer_uptime: uptime,
    }
}

/// Construye el dataset etiquetado: 70 escenarios (56 fallos + 14 negativos).
/// Cada entrada: (snapshot, sustained, etiqueta_de_especificación).
fn dataset() -> Vec<(MetricSnapshot, u32, Label)> {
    let mut d = Vec::new();
    // ── UPDATE_BROKEN (10): healthcheck FAIL; el resto varía (ruido real) ─
    for (i, (cpu, rtt)) in [
        (30.0, 20.0),
        (55.0, 40.0),
        (80.0, 60.0),
        (12.0, 5.0),
        (90.0, 100.0),
        (45.0, 300.0),
        (99.0, 15.0),
        (25.0, 250.0),
        (70.0, 180.0),
        (33.0, 33.0),
    ]
    .into_iter()
    .enumerate()
    {
        d.push((
            snap(cpu, 8_192, 0, 0, Healthcheck::Fail, rtt, 120.0, 90.0, 72.0),
            1,
            Some(RootCause::UpdateBroken),
        ));
        let _ = i;
    }
    // ── BYZANTINE_NEW_PEER (10): receipts >0 ∧ uptime <1 h ──────────────
    for (receipts, uptime) in [
        (1, 0.1),
        (2, 0.2),
        (3, 0.3),
        (5, 0.4),
        (1, 0.5),
        (2, 0.6),
        (4, 0.7),
        (3, 0.9),
        (1, 0.25),
        (2, 0.15),
    ] {
        d.push((
            snap(
                30.0,
                8_192,
                0,
                receipts,
                Healthcheck::Pass,
                20.0,
                120.0,
                90.0,
                uptime,
            ),
            1,
            Some(RootCause::ByzantineNewPeer),
        ));
    }
    // ── NETWORK_DEGRADED (10): handshake >10 ∧ rtt >200 ─────────────────
    for (quic, rtt) in [
        (11, 201.0),
        (15, 250.0),
        (20, 300.0),
        (30, 400.0),
        (50, 900.0),
        (12, 210.0),
        (25, 500.0),
        (18, 220.0),
        (40, 700.0),
        (13, 205.0),
    ] {
        d.push((
            snap(
                30.0,
                8_192,
                quic,
                0,
                Healthcheck::Pass,
                rtt,
                120.0,
                90.0,
                72.0,
            ),
            1,
            Some(RootCause::NetworkDegraded),
        ));
    }
    // ── PREFILL_OVERLOAD (10): prefill >5000 ∧ cpu >90 ──────────────────
    for (prefill, cpu) in [
        (5100.0, 90.5),
        (6000.0, 92.0),
        (8000.0, 94.0),
        (10_000.0, 95.0),
        (20_000.0, 99.0),
        (5500.0, 91.0),
        (7000.0, 93.0),
        (9000.0, 96.0),
        (15_000.0, 97.0),
        (5200.0, 90.1),
    ] {
        d.push((
            snap(
                cpu,
                4_096,
                0,
                0,
                Healthcheck::Pass,
                20.0,
                prefill,
                90.0,
                72.0,
            ),
            1,
            Some(RootCause::PrefillOverload),
        ));
    }
    // ── DECODE_DEGRADED (8): decode >2000 ∧ cpu ≤90 ─────────────────────
    for (decode, cpu) in [
        (2100.0, 10.0),
        (3000.0, 30.0),
        (5000.0, 50.0),
        (10_000.0, 89.0),
        (2500.0, 20.0),
        (4000.0, 40.0),
        (6000.0, 60.0),
        (2200.0, 15.0),
    ] {
        d.push((
            snap(
                cpu,
                8_192,
                0,
                0,
                Healthcheck::Pass,
                20.0,
                120.0,
                decode,
                72.0,
            ),
            1,
            Some(RootCause::DecodeDegraded),
        ));
    }
    // ── RESOURCE_EXHAUSTION (8): cpu >95 ∧ vram <512 ∧ sustained=3, sin
    //    prefill >5000 (evita solaparse con PREFILL por diseño de la spec) ─
    for (cpu, vram) in [
        (95.5, 500),
        (96.0, 400),
        (97.0, 300),
        (98.0, 256),
        (99.0, 128),
        (100.0, 64),
        (96.5, 450),
        (97.5, 200),
    ] {
        d.push((
            snap(cpu, vram, 0, 0, Healthcheck::Pass, 20.0, 120.0, 90.0, 72.0),
            3,
            Some(RootCause::ResourceExhaustion),
        ));
    }
    // ── NEGATIVOS (14): ruido SIN causa según la spec (fronteras) ────────
    // handshake=10 (no >10), receipts con uptime=1h (no <1h), cpu=95 con
    // sustained=3 (no >95), prefill=5000 (no >5000), decode=2000 (no >2000),
    // cpu alta sostenida con vram sana, rtt alto solo, etc.
    for (cpu, vram, quic, rec, hc, rtt, prefill, decode, uptime, sust) in [
        (
            95.0,
            100,
            10,
            0,
            Healthcheck::Pass,
            20.0,
            120.0,
            90.0,
            72.0,
            3,
        ), // cpu en frontera
        (
            96.0,
            600,
            0,
            0,
            Healthcheck::Pass,
            20.0,
            120.0,
            90.0,
            72.0,
            3,
        ), // vram sana
        (
            99.0,
            100,
            0,
            0,
            Healthcheck::Pass,
            20.0,
            120.0,
            90.0,
            72.0,
            2,
        ), // sustained insuf.
        (
            30.0,
            8_192,
            10,
            0,
            Healthcheck::Pass,
            200.0,
            120.0,
            90.0,
            72.0,
            1,
        ), // ambos en frontera
        (
            30.0,
            8_192,
            5,
            0,
            Healthcheck::Pass,
            500.0,
            120.0,
            90.0,
            72.0,
            1,
        ), // rtt solo
        (
            30.0,
            8_192,
            25,
            0,
            Healthcheck::Pass,
            150.0,
            120.0,
            90.0,
            72.0,
            1,
        ), // handshake solo
        (
            30.0,
            8_192,
            0,
            3,
            Healthcheck::Pass,
            20.0,
            120.0,
            90.0,
            1.5,
            1,
        ), // receipts con peer viejo
        (
            30.0,
            8_192,
            0,
            1,
            Healthcheck::Pass,
            20.0,
            120.0,
            90.0,
            1.0,
            1,
        ), // uptime en frontera
        (
            30.0,
            8_192,
            0,
            0,
            Healthcheck::Pass,
            20.0,
            5000.0,
            90.0,
            72.0,
            1,
        ), // prefill en frontera
        (
            30.0,
            8_192,
            0,
            0,
            Healthcheck::Pass,
            20.0,
            120.0,
            2000.0,
            72.0,
            1,
        ), // decode en frontera
        (
            30.0,
            8_192,
            0,
            0,
            Healthcheck::Pass,
            20.0,
            120.0,
            90.0,
            72.0,
            1,
        ), // sano
        (
            10.0,
            16_384,
            0,
            0,
            Healthcheck::Pass,
            5.0,
            50.0,
            30.0,
            720.0,
            1,
        ), // sano holgado
        (
            30.0,
            8_192,
            0,
            0,
            Healthcheck::Pending,
            20.0,
            120.0,
            90.0,
            72.0,
            1,
        ), // PENDING no es FAIL
        (
            88.0,
            8_192,
            0,
            0,
            Healthcheck::Pass,
            20.0,
            4800.0,
            1800.0,
            72.0,
            1,
        ), // cargas sub-umbral
    ] {
        d.push((
            snap(cpu, vram, quic, rec, hc, rtt, prefill, decode, uptime),
            sust,
            None,
        ));
    }
    // ── EXTENSIÓN iter-10 (objetivo 100): fallos con ruido multi-métrica
    // (la prioridad de la spec decide la etiqueta) ─────────────────────────
    d.push((
        snap(
            99.0,
            100,
            30,
            0,
            Healthcheck::Fail,
            900.0,
            120.0,
            90.0,
            72.0,
        ),
        1,
        Some(RootCause::UpdateBroken),
    ));
    d.push((
        snap(5.0, 16_384, 0, 0, Healthcheck::Fail, 1.0, 1.0, 1.0, 720.0),
        1,
        Some(RootCause::UpdateBroken),
    ));
    d.push((
        snap(
            50.0,
            4_096,
            12,
            0,
            Healthcheck::Fail,
            210.0,
            5_100.0,
            90.0,
            0.5,
        ),
        1,
        Some(RootCause::UpdateBroken),
    ));
    d.push((
        snap(97.0, 100, 0, 4, Healthcheck::Pass, 20.0, 120.0, 90.0, 0.05),
        3,
        Some(RootCause::ByzantineNewPeer),
    ));
    // (hc=Fail → la SPEC da prioridad a UPDATE sobre BYZANTINE: etiqueta
    // corregida en iter-10; el fallo 99/100 era un error de etiqueta, no de
    // regla.)
    d.push((
        snap(
            30.0,
            8_192,
            45,
            3,
            Healthcheck::Fail,
            850.0,
            120.0,
            90.0,
            0.5,
        ),
        1,
        Some(RootCause::UpdateBroken),
    ));
    d.push((
        snap(
            10.0,
            8_192,
            0,
            1,
            Healthcheck::Pass,
            20.0,
            120.0,
            2_500.0,
            0.1,
        ),
        1,
        Some(RootCause::ByzantineNewPeer),
    ));
    d.push((
        snap(
            30.0,
            8_192,
            45,
            1,
            Healthcheck::Pass,
            850.0,
            120.0,
            90.0,
            2.0,
        ),
        1,
        Some(RootCause::NetworkDegraded),
    ));
    d.push((
        snap(
            99.0,
            100,
            12,
            0,
            Healthcheck::Pass,
            201.0,
            120.0,
            90.0,
            72.0,
        ),
        3,
        Some(RootCause::NetworkDegraded),
    ));
    d.push((
        snap(
            30.0,
            8_192,
            11,
            0,
            Healthcheck::Pending,
            205.0,
            120.0,
            90.0,
            72.0,
        ),
        1,
        Some(RootCause::NetworkDegraded),
    ));
    d.push((
        snap(
            95.5,
            8_192,
            0,
            0,
            Healthcheck::Pass,
            20.0,
            6_000.0,
            90.0,
            72.0,
        ),
        1,
        Some(RootCause::PrefillOverload),
    ));
    d.push((
        snap(
            99.9,
            8_192,
            0,
            0,
            Healthcheck::Pass,
            20.0,
            5_001.0,
            90.0,
            72.0,
        ),
        1,
        Some(RootCause::PrefillOverload),
    ));
    d.push((
        snap(
            91.0,
            100,
            0,
            0,
            Healthcheck::Pass,
            20.0,
            20_000.0,
            90.0,
            72.0,
        ),
        1,
        Some(RootCause::PrefillOverload),
    ));
    d.push((
        snap(
            88.0,
            8_192,
            0,
            0,
            Healthcheck::Pass,
            20.0,
            4_800.0,
            9_500.0,
            72.0,
        ),
        1,
        Some(RootCause::DecodeDegraded),
    ));
    d.push((
        snap(
            0.0,
            8_192,
            0,
            0,
            Healthcheck::Pass,
            20.0,
            120.0,
            2_001.0,
            72.0,
        ),
        1,
        Some(RootCause::DecodeDegraded),
    ));
    d.push((
        snap(
            90.0,
            8_192,
            0,
            0,
            Healthcheck::Pass,
            20.0,
            120.0,
            3_000.0,
            72.0,
        ),
        1,
        Some(RootCause::DecodeDegraded),
    ));
    d.push((
        snap(99.9, 1, 0, 0, Healthcheck::Pass, 20.0, 100.0, 10.0, 72.0),
        5,
        Some(RootCause::ResourceExhaustion),
    ));
    d.push((
        snap(96.0, 511, 0, 0, Healthcheck::Pass, 20.0, 120.0, 90.0, 72.0),
        3,
        Some(RootCause::ResourceExhaustion),
    ));
    d.push((
        snap(100.0, 0, 0, 0, Healthcheck::Pass, 20.0, 120.0, 90.0, 72.0),
        3,
        Some(RootCause::ResourceExhaustion),
    ));
    // ── NEGATIVOS de frontera iter-10 (12): ruido extremo SIN causa ───────
    d.push((
        snap(99.0, 600, 0, 0, Healthcheck::Pass, 20.0, 120.0, 90.0, 72.0),
        3,
        None,
    ));
    d.push((
        snap(96.0, 513, 0, 0, Healthcheck::Pass, 20.0, 120.0, 90.0, 72.0),
        3,
        None,
    ));
    d.push((
        snap(
            90.0,
            8_192,
            0,
            0,
            Healthcheck::Pass,
            20.0,
            5_100.0,
            90.0,
            1.0,
        ),
        1,
        None,
    ));
    d.push((
        snap(
            30.0,
            8_192,
            0,
            5,
            Healthcheck::Pass,
            20.0,
            120.0,
            90.0,
            1.01,
        ),
        1,
        None,
    ));
    d.push((
        snap(
            30.0,
            8_192,
            11,
            0,
            Healthcheck::Pass,
            199.0,
            120.0,
            90.0,
            72.0,
        ),
        1,
        None,
    ));
    d.push((
        snap(
            30.0,
            8_192,
            10,
            0,
            Healthcheck::Pass,
            201.0,
            120.0,
            90.0,
            72.0,
        ),
        1,
        None,
    ));
    d.push((
        snap(
            90.0,
            8_192,
            0,
            0,
            Healthcheck::Pass,
            20.0,
            120.0,
            2_000.0,
            1.0,
        ),
        1,
        None,
    ));
    d.push((
        snap(
            90.5,
            8_192,
            0,
            0,
            Healthcheck::Pass,
            20.0,
            120.0,
            2_001.0,
            1.0,
        ),
        1,
        None,
    ));
    d.push((
        snap(
            90.0,
            8_192,
            0,
            0,
            Healthcheck::Pass,
            20.0,
            5_001.0,
            90.0,
            1.0,
        ),
        1,
        None,
    ));
    d.push((
        snap(
            88.0,
            8_192,
            8,
            0,
            Healthcheck::Pending,
            180.0,
            4_500.0,
            1_800.0,
            72.0,
        ),
        2,
        None,
    ));
    d.push((
        snap(30.0, 8_192, 0, 2, Healthcheck::Pass, 20.0, 120.0, 90.0, 1.0),
        1,
        None,
    ));
    d.push((
        snap(
            94.9,
            8_192,
            0,
            0,
            Healthcheck::Pass,
            20.0,
            120.0,
            90.0,
            72.0,
        ),
        3,
        None,
    ));
    d
}

#[test]
fn golden_dataset_precision_mayor_igual_95() {
    let rules = testcfg::rules();
    let data = dataset();
    let total = data.len();
    assert!(
        total >= 50,
        "el dataset debe tener ≥50 escenarios: tiene {total}"
    );

    // Matriz de confusión: filas=etiqueta (o "NINGUNA"), cols=predicho.
    let _classes = [
        Some(RootCause::UpdateBroken),
        Some(RootCause::ByzantineNewPeer),
        Some(RootCause::NetworkDegraded),
        Some(RootCause::PrefillOverload),
        Some(RootCause::DecodeDegraded),
        Some(RootCause::ResourceExhaustion),
        None,
    ];
    let name = |c: &Label| c.map_or_else(|| "NINGUNA".to_string(), |r| format!("{r:?}"));
    let mut matrix: BTreeMap<(String, String), u32> = BTreeMap::new();
    let mut correct = 0_u32;
    for (s, sustained, label) in &data {
        let pred = classify(s, &rules, *sustained)
            .primary
            .as_ref()
            .map(|o| o.root_cause);
        *matrix.entry((name(label), name(&pred))).or_insert(0) += 1;
        if pred == *label {
            correct += 1;
        }
    }
    let precision = f64::from(correct) / f64::from(u32::try_from(total).unwrap_or(1)) * 100.0;
    println!("=== GOLDEN DATASET ===");
    println!("escenarios_etiquetados={total}");
    println!("=== MATRIZ DE CONFUSION (etiqueta -> predicho) ===");
    for ((l, p), n) in &matrix {
        println!("CONF {l} -> {p}: {n}");
    }
    println!("=== PRECISION ===");
    println!("aciertos={correct}/{total} precision={precision:.1}% criterio>=95%");
    assert!(
        precision >= 95.0,
        "precisión {precision:.1}% por debajo del criterio ≥95%"
    );
    println!("GOLDEN_DATASET_PRECISION_OK");
}

#[test]
fn dataset_tiene_los_seis_tipos_de_fallo() {
    let d = dataset();
    for rc in [
        RootCause::UpdateBroken,
        RootCause::ByzantineNewPeer,
        RootCause::NetworkDegraded,
        RootCause::PrefillOverload,
        RootCause::DecodeDegraded,
        RootCause::ResourceExhaustion,
    ] {
        let n = d.iter().filter(|(_, _, l)| *l == Some(rc)).count();
        assert!(n >= 8, "clase {rc:?} con {n} escenarios (<8)");
    }
}
