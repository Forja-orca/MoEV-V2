# PREFILL_BENCHMARKS.md — mediciones del `PPD` (v1.2, 2026-12-08)

**Configuración:** seed=20261208 · rtt=50 ms · chunk=8192 · kv=splitzip4 · modelo MoEV-Ref-M2 (S-46). Todo número de este documento sale del JSON de evidencia `evidence/prefill-bench.json` generado por `target/release/bench-prefill` (36 puntos). Reproducir con:

```bash
cargo build --release -p moev-prefill --bin bench-prefill
target/release/bench-prefill --out evidence/prefill-bench.json --seed 20261208 --rtt-ms 50 --chunk 8192 --kv splitzip4
```

Los `TTFT` son la **cota superior** (anillo SIN solapado — S-47); `TTFT↓` es la cota inferior (solapamiento perfecto). El `TTFT` real de un backend con kernels solapados cae entre ambas.

## TTFT de contexto (cota superior) por longitud, nodos y ancho de banda

| Prompt | Nodos | 100 Mbps | 1 Gbps | 10 Gbps |
|---|---|---|---|---|
| 8K | 10 | 3.2 s (↓3.2 s) | 0.8 s (↓0.8 s) | 0.6 s (↓0.6 s) |
| 8K | 50 | 3.2 s (↓3.2 s) | 0.8 s (↓0.8 s) | 0.6 s (↓0.6 s) |
| 8K | 100 | 3.2 s (↓3.2 s) | 0.8 s (↓0.8 s) | 0.6 s (↓0.6 s) |
| 32K | 10 | 12.1 s (↓11.0 s) | 2.2 s (↓1.3 s) | 1.3 s (↓1.0 s) |
| 32K | 50 | 11.6 s (↓11.0 s) | 1.8 s (↓1.2 s) | 0.8 s (↓0.6 s) |
| 32K | 100 | 11.6 s (↓11.0 s) | 1.8 s (↓1.2 s) | 0.8 s (↓0.6 s) |
| 128K | 10 | 2.2 min (↓1.4 min) | 1.0 min (↓52.9 s) | 53.3 s (↓52.1 s) |
| 128K | 50 | 45.6 s (↓43.7 s) | 6.3 s (↓4.5 s) | 2.4 s (↓1.2 s) |
| 128K | 100 | 45.4 s (↓43.7 s) | 6.2 s (↓4.5 s) | 2.2 s (↓1.1 s) |
| 1M | 10 | 15.6 min (↓12.3 min) | 4.5 min (↓3.4 min) | 3.4 min (↓3.3 min) |
| 1M | 50 | 14.0 min (↓11.4 min) | 3.7 min (↓2.6 min) | 2.7 min (↓2.6 min) |
| 1M | 100 | 11.4 min (↓9.4 min) | 3.0 min (↓2.0 min) | 2.1 min (↓1.9 min) |

## Desglose del TTFT (cota superior) para los criterios del mandato

| Punto | Cómputo (pared) | Anillo `KV` | Transferencia `KV` | TTFT | Throughput cómputo (`L/wall`) | Throughput efectivo (`L/TTFT`, iter-42) |
|---|---|---|---|---|---|---|
| 128K @50 nodos @100Mbps | 1.1 s | 41.6 s | 2.8 s | **45.6 s** | 119.2k tok/s | **2.87k tok/s** |
| 128K @50 nodos @1Gbps | 1.1 s | 4.8 s | 0.3 s | **6.3 s** | 119.2k tok/s | **20.81k tok/s** |
| 128K @50 nodos @10Gbps | 1.1 s | 1.2 s | 0.1 s | **2.4 s** | 119.2k tok/s | **54.61k tok/s** |
| 1M @50 nodos @100Mbps | 2.6 min | 11.2 min | 13.7 s | **14.0 min** | 6.7k tok/s | **1.25k tok/s** |
| 1M @50 nodos @1Gbps | 2.6 min | 1.2 min | 1.4 s | **3.7 min** | 6.7k tok/s | **4.72k tok/s** |
| 1M @50 nodos @10Gbps | 2.6 min | 9.1 s | 0.2 s | **2.7 min** | 6.7k tok/s | — |
| 1M @100 nodos @100Mbps | 1.9 min | 9.4 min | 5.7 s | **11.4 min** | 9.2k tok/s | — |
| 1M @100 nodos @1Gbps | 1.9 min | 1.0 min | 0.6 s | **3.0 min** | 9.2k tok/s | — |
| 1M @100 nodos @10Gbps | 1.9 min | 10.5 s | 0.1 s | **2.1 min** | 9.2k tok/s | **8.32k tok/s** |

## Transferencia de `KV` comprimida (una sola vez, en paralelo)

- Bytes exactos de `KV` para 1M tokens con `splitzip4`: **33,280,000,010 B** (33.28 GB) — probado bit a bit por `kv_tamanos_exactos_y_monotonos`.
- 1M tokens @100 nodos: transferencia paralela = **5.7 s** (100 Mbps), es decir el `max(bytes/bw)` sobre los productores + RTT — NO la suma en serie.

## Verificación de reproducibilidad (REGLA CERO)

| Comprobación | Evidencia |
|---|---|
| Misma semilla → resultado bit a bit | `sim_determinista_con_semilla_fija` (test) |
| Suma de chunks = `LL` (256 casos proptest) | `prop_chunks_suman_y_acotan` |
| Transferencia paralela ≤ serie (128 casos) | `prop_transfer_paralela_menor_o_igual_que_serie` |
| Más ancho de banda → `TTFT` no crece; anillo baja ≥10× | `sim_mas_ancho_de_banda_ttft_no_crece` |
| Componentes ordenados (`TTFT` ≥ cada parte; cota inf ≤ sup, 24 casos) | `prop_sim_ttft_componentes_ordenados` |
| Suite completa del crate | 15/15 `test result: ok` (`evidence/prefill-dev-test.log`) |

