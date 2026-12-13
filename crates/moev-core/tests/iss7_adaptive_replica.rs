//! T1 iter-22 — ISS-7 en el MOTOR: throughput ANTES/DESPUÉS de la réplica
//! adaptiva de expertos calientes.
//!
//! Diferencia con iter-21 T2: la política de réplica ya NO es test-local ni
//! estática — es `moev_core::replica::AdaptiveReplicaRouter` (código del
//! motor: ventana deslizante `N=512`, umbral 20%, cola menor + rotación).
//! Metodología idéntica a iter-21 para que el baseline sea comparable:
//! Zipf(1.15) sobre 256 expertos, 4096 tokens, RTT 100 ms, servicio
//! secuencial (1 llamada experta por nodo y ventana), lote cerrado FIFO.
//! Todo determinista (`SplitMix64` semilla fija).
//!
//! R-16 (justificación de los allow de cast de este fichero): es código de
//! MEDICIÓN de telemetría (percentiles, shares, makespan); los casts
//! usize/u64↔f64/u32 no entran en receipts ni en caminos bit a bit.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use moev_core::mock_qwen4::{SplitMix64, ZipfExperts, NUM_EXPERTS, TOP_K};
use moev_core::replica::{AdaptiveReplicaRouter, ReplicaPolicy};
use std::collections::VecDeque;

const TOKENS: usize = 4096;
const RTT_MS: f64 = 100.0;
/// Semilla idéntica a iter-21 T2 (comparabilidad del baseline) — su
/// agrupación de dígitos no es la pedántica de clippy a posta.
#[allow(clippy::unusual_byte_groupings)]
const SEMILLA: u64 = 0xA11CE_C0DE;

struct SimResult {
    p50_ms: f64,
    p99_ms: f64,
    throughput_tps: f64,
    nodo_caliente_share: f64,
    llamadas_hot_token: f64,
}

/// Asignación de nodo para cada llamada de un token, modo BASELINE:
/// pinning estático `e % nodos` (el enrutamiento que colapsó en iter-21).
fn llamadas_baseline(zipf: &ZipfExperts, rng: &mut SplitMix64, nodes: usize) -> Vec<usize> {
    zipf.sample_top_k(rng, TOP_K)
        .iter()
        .map(|e| e % nodes)
        .collect()
}

/// Asignación con el ROUTER DEL MOTOR: registra el token en la ventana
/// (rebalance en el borde) y enruta cada llamada por cola menor.
fn llamadas_adaptivas(
    zipf: &ZipfExperts,
    rng: &mut SplitMix64,
    router: &mut AdaptiveReplicaRouter,
) -> Vec<usize> {
    let expertos = zipf.sample_top_k(rng, TOP_K);
    router.record_and_route(&expertos)
}

/// Fase A (latencia intrínseca) + Fase B (lote cerrado FIFO, 1 llamada/nodo/
/// ventana) — idéntica a iter-21 T2 para comparabilidad del baseline.
fn simular(
    nodes: usize,
    zipf: &ZipfExperts,
    seed: u64,
    adaptivo: bool,
    umbral: f64,
) -> (SimResult, Vec<Vec<usize>>) {
    let mut rng = SplitMix64::new(seed);
    let policy = ReplicaPolicy {
        share_threshold: umbral,
        ..ReplicaPolicy::default()
    };
    let mut router = AdaptiveReplicaRouter::new(nodes, NUM_EXPERTS, policy);

    let mut token_llamadas: Vec<Vec<usize>> = Vec::with_capacity(TOKENS);
    let mut llamadas_por_nodo = vec![0_u64; nodes];
    for _ in 0..TOKENS {
        let llamadas = if adaptivo {
            llamadas_adaptivas(zipf, &mut rng, &mut router)
        } else {
            llamadas_baseline(zipf, &mut rng, nodes)
        };
        for n in &llamadas {
            llamadas_por_nodo[*n] += 1;
        }
        token_llamadas.push(llamadas);
    }

    // Fase A: latencia por token = llamadas concurrentes a su nodo peor.
    let mut latencias: Vec<f64> = Vec::with_capacity(TOKENS);
    for llamadas in &token_llamadas {
        let mut por_nodo = vec![0_usize; nodes];
        for n in llamadas {
            por_nodo[*n] += 1;
        }
        latencias.push((*por_nodo.iter().max().expect("no vacío") as f64) * RTT_MS);
    }
    latencias.sort_by(|a, b| a.partial_cmp(b).expect("finitos"));
    let pct = |p: f64| -> f64 {
        let idx = ((p * (TOKENS as f64 - 1.0)).round()) as usize;
        latencias[idx.min(TOKENS - 1)]
    };

    let total_llamadas: u64 = llamadas_por_nodo.iter().sum();
    let hot_share =
        *llamadas_por_nodo.iter().max().expect("no vacío") as f64 / total_llamadas as f64;
    let hot_token = *llamadas_por_nodo.iter().max().expect("no vacío") as f64 / TOKENS as f64;

    // Fase B: colas FIFO, 1 llamada por nodo y ventana → makespan.
    let mut colas: Vec<VecDeque<usize>> = (0..nodes).map(|_| VecDeque::new()).collect();
    let mut pendientes = vec![TOP_K as u32; TOKENS];
    let mut enviados = vec![false; TOKENS];
    let mut completados = 0_usize;
    let mut ventana = 0_usize;
    while completados < TOKENS {
        for (i, q) in colas.iter_mut().enumerate() {
            if let Some(t) = q.pop_front() {
                pendientes[t] -= 1;
                if adaptivo {
                    router.release(i); // el motor observa la cola real
                }
                if pendientes[t] == 0 {
                    completados += 1;
                }
            }
        }
        for (t, llamadas) in token_llamadas.iter().enumerate() {
            if !enviados[t] {
                enviados[t] = true;
                for n in llamadas {
                    colas[*n].push_back(t);
                }
            }
        }
        ventana += 1;
    }
    let makespan_ms = ventana as f64 * RTT_MS;
    let tput = TOKENS as f64 / makespan_ms * 1000.0;

    (
        SimResult {
            p50_ms: pct(0.50),
            p99_ms: pct(0.99),
            throughput_tps: tput,
            nodo_caliente_share: hot_share,
            llamadas_hot_token: hot_token,
        },
        token_llamadas,
    )
}

fn reporta(etiqueta: &str, r: &SimResult) {
    println!(
        "ISS7 {etiqueta}: p50={:.0} ms p99={:.0} ms | throughput={:.1} tok/s | nodo_caliente={:.1}% llamadas ({:.2}/token)",
        r.p50_ms, r.p99_ms, r.throughput_tps, r.nodo_caliente_share * 100.0, r.llamadas_hot_token
    );
}

#[test]
fn throughput_baseline_vs_replica_adaptiva() {
    let zipf = ZipfExperts::new(1.15, NUM_EXPERTS);

    // Determinismo: misma semilla → mismos números (requisito del proyecto).
    let (a, _) = simular(8, &zipf, SEMILLA, true, 0.20);
    let (b, _) = simular(8, &zipf, SEMILLA, true, 0.20);
    assert!(
        (a.throughput_tps - b.throughput_tps).abs() < 1e-9,
        "el banco con el router del motor no es determinista"
    );

    println!("ISS7 === Zipf(1.15) · {NUM_EXPERTS} expertos · top_k={TOP_K} · {TOKENS} tokens · RTT {RTT_MS:.0} ms ===");

    let (base8, _) = simular(8, &zipf, SEMILLA, false, 0.20);
    reporta("8 nodos  BASELINE  (e%nodos)   ", &base8);
    let (adp8, _) = simular(8, &zipf, SEMILLA, true, 0.20);
    reporta("8 nodos  ADAPTIVO  (motor)    ", &adp8);
    let (base16, _) = simular(16, &zipf, SEMILLA, false, 0.20);
    reporta("16 nodos BASELINE  (e%nodos)   ", &base16);
    let (adp16, _) = simular(16, &zipf, SEMILLA, true, 0.20);
    reporta("16 nodos ADAPTIVO  (motor)    ", &adp16);

    // Sensibilidad (NO es el veredicto): umbral 10% replica también a e2.
    let (adp8_s10, _) = simular(8, &zipf, SEMILLA, true, 0.10);
    println!(
        "ISS7 SENSIBILIDAD 8 nodos umbral=10%: throughput={:.1} tok/s (diagnóstico; la política por defecto es 20%)",
        adp8_s10.throughput_tps
    );

    println!(
        "ISS7 referencia iter-21: baseline 6,5 tok/s (8 nodos) · 8,7 tok/s (16 nodos) · réplica ESTÁTICA top-16: 6,8 tok/s"
    );

    // Techo de capacidad (causa esperada del resultado en 8 nodos):
    println!(
        "ISS7 TECHO: 8 nodos × 1 llamada/ventana = 8 llamadas/ventana; demanda top_k={TOP_K} llamadas/token → 10,0 tok/s máximo teórico (ρ=1,0); cualquier desbalance residual baja de ahí"
    );

    let mejora_8 = adp8.throughput_tps - base8.throughput_tps;
    let mejora_16 = adp16.throughput_tps - base16.throughput_tps;
    println!(
        "ISS7 DELTA: 8 nodos {mejora_8:+.1} tok/s ({:+.0}%) · 16 nodos {mejora_16:+.1} tok/s ({:+.0}%)",
        mejora_8 / base8.throughput_tps * 100.0,
        mejora_16 / base16.throughput_tps * 100.0,
    );

    // El motor no debe EMPEORAR nunca: throughput y p99.
    assert!(
        adp8.throughput_tps >= base8.throughput_tps,
        "réplica adaptiva empeoró throughput en 8 nodos"
    );
    assert!(
        adp16.throughput_tps >= base16.throughput_tps,
        "réplica adaptiva empeoró throughput en 16 nodos"
    );
    assert!(
        adp8.p99_ms <= base8.p99_ms * 1.01,
        "réplica adaptiva empeoró p99 en 8 nodos: {} > {}",
        adp8.p99_ms,
        base8.p99_ms
    );

    // Veredicto con la política por defecto del motor (umbral 20%):
    let mejora_material = mejora_8 > 0.10 || mejora_16 > 0.10;
    if mejora_material {
        println!(
            "ISS7 VEREDICTO: THROUGHPUT_IMPROVED — motor con réplica adaptiva (ventana 512, umbral 20%): {:.1} → {:.1} tok/s (8 nodos), {:.1} → {:.1} tok/s (16 nodos); objetivo ≥10 tok/s {}",
            base8.throughput_tps, adp8.throughput_tps,
            base16.throughput_tps, adp16.throughput_tps,
            if adp16.throughput_tps >= 10.0 || adp8.throughput_tps >= 10.0 {
                "ALCANZADO"
            } else {
                "NO ALCANZADO con este modo de servicio (ver techo ρ=1,0 en 8 nodos; causa documentada en DECISIONES.md)"
            }
        );
    } else {
        println!(
            "ISS7 VEREDICTO: THROUGHPUT_NO_CHANGE — causa: la participación del hotspot bajo el umbral del 20% en la ventana"
        );
    }
}
