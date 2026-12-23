//! `bench-prefill` — matriz de benchmarks reproducible del `PPD` (mandato:
//! seeds fijas y scripts).
//!
//! Ejecuta [`moev_prefill::sim::simulate`] sobre la matriz declarada:
//! longitudes {8K, 32K, 128K, 1M} × nodos {10, 50, 100} × anchos de banda
//! {100 Mbps, 1 Gbps, 10 Gbps}, con `CC` = 8192 y `RTT` = 50 ms por
//! defecto. Emite JSON (una línea por punto) por `stdout` y, con `--out`,
//! lo persiste para `evidence/`. Misma semilla → mismos bits.
//!
//! Uso: `bench-prefill --out evidence/prefill-bench.json [--seed N]
//! [--rtt-ms 50] [--chunk 8192] [--kv splitzip4|int8]`

use moev_prefill::kv::KvEncoding;
use moev_prefill::sim::{simulate, ClassMix, ModelConfig, NetConfig, PoolSpec, DEFAULT_SEED};
use std::io::Write as _;

// matriz de 36 puntos + parsing CLI: una función por claridad (R-16)
#[allow(clippy::too_many_lines)]
fn main() {
    let mut seed = DEFAULT_SEED;
    let mut rtt_ms = 50.0_f64;
    let mut chunk = 8192_u64;
    let mut kv = KvEncoding::SplitZip4;
    let mut out_path: Option<String> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--seed" => {
                seed = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(DEFAULT_SEED);
            }
            "--rtt-ms" => {
                rtt_ms = args.next().and_then(|v| v.parse().ok()).unwrap_or(50.0);
            }
            "--chunk" => {
                chunk = args.next().and_then(|v| v.parse().ok()).unwrap_or(8192);
            }
            "--kv" => {
                kv = args
                    .next()
                    .and_then(|v| match v.as_str() {
                        "int8" => Some(KvEncoding::Int8),
                        "splitzip4" | "4bit" => Some(KvEncoding::SplitZip4),
                        _ => None,
                    })
                    .unwrap_or(KvEncoding::SplitZip4);
            }
            "--out" => {
                out_path = args.next();
            }
            other => {
                eprintln!("arg desconocido: {other} (uso: --seed --rtt-ms --chunk --kv --out)");
            }
        }
    }

    let model = ModelConfig::default();
    let lengths = [8192_u64, 32_768, 131_072, 1_000_000];
    let node_counts = [10_u64, 50, 100];
    // criterio del mandato: 100 Mbps (12,5 MB/s); columnas extra 1/10 Gbps (iter-63).
    let bandwidths = [(12.5e6, "100Mbps"), (125.0e6, "1Gbps"), (1.25e9, "10Gbps")];

    let stdout = std::io::stdout();
    let mut w = stdout.lock();
    let mut file = out_path.as_ref().map(|p| {
        std::fs::File::create(p).unwrap_or_else(|e| {
            eprintln!("ERROR creando {p}: {e}");
            std::process::exit(1);
        })
    });
    let _ = writeln!(
        w,
        "# bench-prefill v1.2 seed={seed} rtt={rtt_ms}ms chunk={chunk} kv={kv}"
    );
    for &len in &lengths {
        for &n in &node_counts {
            for &(bw, bw_name) in &bandwidths {
                let net = NetConfig {
                    rtt_s: rtt_ms / 1000.0,
                    kv_encoding: kv,
                    uniform_bw: Some(bw),
                };
                let pool = PoolSpec {
                    n_nodes: n,
                    seed,
                    mix: ClassMix::default(),
                };
                match simulate(&model, &net, &pool, len, chunk) {
                    Ok(r) => {
                        // JSON en una línea (parseable por el generador de docs)
                        let line = format!(
                            "{{\"prompt_len\":{},\"nodes\":{},\"bw\":\"{}\",\"chunk\":{},\"kv\":\"{}\",\"seed\":{},\"n_chunks\":{},\"n_part\":{},\"prefill_wall_s\":{:.3},\"ring_s\":{:.3},\"ring_lower_s\":{:.3},\"kv_transfer_s\":{:.3},\"ttft_s\":{:.3},\"ttft_lower_s\":{:.3},\"agg_tok_s\":{:.0},\"kv_bytes\":{}}}",
                            r.prompt_len,
                            r.n_nodes,
                            bw_name,
                            r.chunk_size,
                            kv,
                            seed,
                            r.n_chunks,
                            r.n_participating,
                            r.prefill_wall_s,
                            r.ring_comm_s,
                            r.ring_comm_lower_s,
                            r.kv_transfer_s,
                            r.ttft_s,
                            r.ttft_lower_s,
                            r.aggregate_tok_s,
                            r.kv_bytes_total,
                        );
                        let _ = writeln!(w, "{line}");
                        if let Some(f) = file.as_mut() {
                            let _ = writeln!(f, "{line}");
                        }
                    }
                    Err(e) => {
                        eprintln!("ERROR sim len={len} n={n} bw={bw_name}: {e}");
                        std::process::exit(1);
                    }
                }
            }
        }
    }
    if let Some(p) = out_path {
        eprintln!("JSON escrito en {p}");
    }
}
