//! T2 iter-21 — mock REALISTA del enrutamiento `MoE` de `Qwen4-35B-A3B`:
//! distribución Zipf sobre los `256` expertos (hotspots) en lugar de uniforme,
//! colas por nodo (servicio secuencial: 1 llamada experta por ventana de
//! RTT), latencia p50/p99 por token, throughput con 8 vs 16 nodos y el
//! experimento de RÉPLICA de expertos calientes (top-R replicados en todos
//! los nodos y repartidos round-robin).
//!
//! El mock uniforme de iter-20 (`ROUTING_VIABLE`: 208,7 ms @ RTT 100 ms)
//! asumía carga balanceada; con hotspots el nodo que aloja a los expertos
//! calientes concentra llamadas y su cola manda. Todo determinista
//! (`SplitMix64` semilla fija): misma secuencia en toda ISA/runner.

// R-16 (justificación de los allow de cast de este fichero): código de
// MEDICIÓN (percentiles, shares, makespan); los casts no entran en
// receipts ni en caminos bit a bit. La semilla 0xA11CE_C0DE se agrupa a
// posta (constante del proyecto).
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::unusual_byte_groupings
)]

use moev_core::mock_qwen4::{SplitMix64, ZipfExperts, NUM_EXPERTS, TOP_K};
use std::collections::VecDeque;
const TOKENS: usize = 4096;
const RTT_MS: f64 = 100.0;
const UMBRAL_P99_MS: f64 = 500.0;
const SEMILLA: u64 = 0xA11CE_C0DE;

struct SimResult {
    p50_ms: f64,
    p99_ms: f64,
    max_ms: f64,
    throughput_tps: f64,
    hot_node_share: f64,
    llamadas_hot_por_token: f64,
}

/// Enrutamiento de un token: los expertos se reparten en nodos
/// (`e % nodes`); los expertos REPLICADOS (< `replica_top`) se atienden
/// repartidos round-robin entre TODOS los nodos (spread del hotspot).
fn llamadas_por_token(
    zipf: &ZipfExperts,
    rng: &mut SplitMix64,
    nodes: usize,
    replica_top: usize,
    freq: &mut [u64],
) -> Vec<usize> {
    let expertos = zipf.sample_top_k(rng, TOP_K);
    let mut rr = 0_usize;
    let mut llamadas = Vec::with_capacity(TOP_K);
    for e in expertos {
        freq[e] += 1;
        let nodo = if e < replica_top {
            let n = rr % nodes;
            rr += 1;
            n
        } else {
            e % nodes
        };
        llamadas.push(nodo);
    }
    llamadas
}

/// Fase A: latencia INTRÍNSECA por token (sin contención): el token espera a
/// su nodo más cargado, que atiende sus llamadas en serie (1 llamada/RTT).
/// Fase B: lote cerrado — todos los tokens encolan, cada nodo procesa 1
/// llamada por ventana FIFO → makespan → throughput.
fn simular(nodes: usize, zipf: &ZipfExperts, seed: u64, replica_top: usize) -> SimResult {
    let mut rng = SplitMix64::new(seed);
    let mut freq = vec![0_u64; NUM_EXPERTS];

    // Fase A: distribución de latencia por token
    let mut latencias: Vec<f64> = Vec::with_capacity(TOKENS);
    let mut llamadas_por_nodo = vec![0_u64; nodes];
    let mut token_llamadas: Vec<Vec<usize>> = Vec::with_capacity(TOKENS);
    for _ in 0..TOKENS {
        let llamadas = llamadas_por_token(zipf, &mut rng, nodes, replica_top, &mut freq);
        let mut por_nodo = vec![0_usize; nodes];
        for n in &llamadas {
            por_nodo[*n] += 1;
        }
        for (i, c) in por_nodo.iter().enumerate() {
            llamadas_por_nodo[i] += *c as u64;
        }
        let max_concurrente = *por_nodo.iter().max().unwrap();
        latencias.push(max_concurrente as f64 * RTT_MS);
        token_llamadas.push(llamadas);
    }
    latencias.sort_by(|a, b| a.partial_cmp(b).expect("finitos"));
    let pct = |p: f64| -> f64 {
        let idx = ((p * (TOKENS as f64 - 1.0)).round()) as usize;
        latencias[idx.min(TOKENS - 1)]
    };
    let p50 = pct(0.50);
    let p99 = pct(0.99);
    let max = *latencias.last().expect("no vacío");

    let total_llamadas: u64 = llamadas_por_nodo.iter().sum();
    let hot_share = *llamadas_por_nodo.iter().max().unwrap() as f64 / total_llamadas as f64;
    let llamadas_hot_token = *llamadas_por_nodo.iter().max().unwrap() as f64 / TOKENS as f64;

    // Fase B: lote cerrado con colas FIFO (1 llamada/nodo/ventana)
    let mut colas: Vec<VecDeque<usize>> = (0..nodes).map(|_| VecDeque::new()).collect();
    let mut pendientes = vec![TOP_K as u32; TOKENS];
    let mut enviados = vec![false; TOKENS];
    let mut done = vec![usize::MAX; TOKENS];
    let mut completados = 0_usize;
    let mut ventana = 0_usize;
    while completados < TOKENS {
        for q in &mut colas {
            if let Some(t) = q.pop_front() {
                pendientes[t] -= 1;
                if pendientes[t] == 0 {
                    done[t] = ventana;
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

    SimResult {
        p50_ms: p50,
        p99_ms: p99,
        max_ms: max,
        throughput_tps: tput,
        hot_node_share: hot_share,
        llamadas_hot_por_token: llamadas_hot_token,
    }
}

fn reporta(etiqueta: &str, r: &SimResult) {
    println!(
        "HOTSPOT {etiqueta}: p50={:.0} ms p99={:.0} ms max={:.0} ms | throughput={:.1} tok/s | nodo_caliente={:.1}% de llamadas ({:.2} llamadas/token)",
        r.p50_ms, r.p99_ms, r.max_ms, r.throughput_tps, r.hot_node_share * 100.0, r.llamadas_hot_por_token
    );
}

#[test]
fn distribucion_zipf_sana() {
    let zipf = ZipfExperts::new(1.15, NUM_EXPERTS);
    // suma de probabilidades = 1
    let total: f64 = (0..NUM_EXPERTS).map(|i| zipf.p(i)).sum();
    assert!((total - 1.0).abs() < 1e-9);
    // p(i) estrictamente decreciente
    assert!(zipf.p(0) > zipf.p(1));
    assert!(zipf.p(1) > zipf.p(2));
    // hotspot: el top-8 de expertos concentra MUCHO más que uniforme (8/256=3.1%)
    let top8: f64 = (0..8).map(|i| zipf.p(i)).sum();
    println!(
        "HOTSPOT p(e1)={:.3}  top-8 expertos={:.1}% de activaciones (uniforme: 3.1%)",
        zipf.p(0),
        top8 * 100.0
    );
    assert!(top8 > 0.30, "Zipf(1.15) debe concentrar >30% en el top-8");
}

#[test]
fn enrutamiento_realista_y_replica() {
    let zipf = ZipfExperts::new(1.15, NUM_EXPERTS);

    // determinismo del simulador: misma semilla → mismos números
    let a = simular(8, &zipf, SEMILLA, 0);
    let b = simular(8, &zipf, SEMILLA, 0);
    assert!(
        (a.p99_ms - b.p99_ms).abs() < 1e-9,
        "simulador no determinista"
    );

    println!("HOTSPOT === RTT {RTT_MS:.0} ms · {TOKENS} tokens · Zipf(1.15) sobre {NUM_EXPERTS} expertos ===");
    let n8 = simular(8, &zipf, SEMILLA, 0);
    reporta("8 nodos, sin réplica     ", &n8);
    let n16 = simular(16, &zipf, SEMILLA, 0);
    reporta("16 nodos, sin réplica    ", &n16);
    let n8r = simular(8, &zipf, SEMILLA, 16);
    reporta("8 nodos, top-16 replicado", &n8r);
    let n16r = simular(16, &zipf, SEMILLA, 16);
    reporta("16 nodos, top-16 replicado", &n16r);

    println!("HOTSPOT referencia uniforme (iter-20 T3): p99≈209 ms, 74,6 tok/s (8 nodos)");
    println!(
        "HOTSPOT veredicto (8 nodos, sin réplica): p99={:.0} ms vs umbral {:.0} ms → {}",
        n8.p99_ms,
        UMBRAL_P99_MS,
        if n8.p99_ms < UMBRAL_P99_MS {
            "ROUTING_VIABLE_REALISTA"
        } else {
            "NO_VIABLE_REALISTA (requiere réplica de expertos calientes)"
        }
    );

    // la réplica no debe EMPEORAR la latencia p99
    assert!(
        n8r.p99_ms <= n8.p99_ms * 1.01,
        "réplica top-16 empeoró p99: {} > {}",
        n8r.p99_ms,
        n8.p99_ms
    );
}
