//! Q8 (iter-15) — benchmark de `PoW` de admisión (ISS-3) en condiciones
//! objetivo: 2 núcleos / 2 GB (el mandato exige medir en hardware
//! objetivo, no en el host sin límites; aquí se lanza bajo
//! `taskset -c 0,1` + `ulimit -v 2097152` desde `scripts/q8_pow_bench.sh`).
//!
//! Mide `mine_nonce` con `pow_bits = 4` (2⁴, el valor de iter-11) sobre un
//! `node_id` fijo: tiempo por identidad y throughput de hashes/s.
//! Criterio del mandato: si la `PoW` media > 5 s, ajustar bits con datos.

use moev_dht::admission::{leading_zero_bits, mine_nonce, pow_satisfies};
use std::time::Instant;

const NODE_ID: &[u8] = b"moev-nodo-voluntario-bench-q8-iter15";
const POW_BITS: u8 = 4;
const TRIALS: u32 = 20;

fn main() {
    println!(
        "Q8_POW node_id_len={} pow_bits={POW_BITS} (2^{POW_BITS} hashes esperados por identidad) trials={TRIALS}",
        NODE_ID.len()
    );
    // Sanity: la PoW hallada realmente satisface los bits exigidos.
    let nonce = mine_nonce(NODE_ID, POW_BITS, u64::MAX).expect("nonce para 2^4");
    let mut h = blake3::Hasher::new();
    h.update(NODE_ID);
    h.update(&nonce.to_le_bytes());
    println!(
        "Q8_POW sanity nonce={nonce} leading_zero_bits={} exige={POW_BITS} cumple={}",
        leading_zero_bits(h.finalize().as_bytes()),
        pow_satisfies(NODE_ID, nonce, POW_BITS)
    );

    let mut total_us = 0_u128;
    for t in 1..=TRIALS {
        let t0 = Instant::now();
        let n = mine_nonce(NODE_ID, POW_BITS, u64::MAX).expect("nonce");
        let us = t0.elapsed().as_micros();
        total_us += us;
        println!(
            "Q8_POW trial={t}/{TRIALS} nonce={n} tiempo_us={us} tiempo_ms={}",
            us / 1_000
        );
    }
    let avg_us = total_us / u128::from(TRIALS);

    // Throughput bruto: 200_000 hashes lineales (sin búsqueda de nonce).
    let t0 = Instant::now();
    let mut sink = 0_u32;
    for i in 0..200_000_u64 {
        let mut h = blake3::Hasher::new();
        h.update(NODE_ID);
        h.update(&i.to_le_bytes());
        sink = sink.wrapping_add(leading_zero_bits(h.finalize().as_bytes()));
    }
    let hash_s = 200_000_u128 * 1_000_000 / t0.elapsed().as_micros().max(1);
    println!("Q8_POW throughput_hashes_por_segundo={hash_s} sink={sink}");

    let promedio_seg = avg_us / 1_000_000;
    println!(
        "Q8_POW_RESUMEN tiempo_medio_por_identidad_us={avg_us} tiempo_medio_ms={} tiempo_medio_s={promedio_seg} umbral_mandato_s=5 decision={}",
        avg_us / 1_000,
        if promedio_seg > 5 { "AJUSTAR_BITS(>5s)" } else { "MANTENER_2^4(<=5s)" }
    );
}
