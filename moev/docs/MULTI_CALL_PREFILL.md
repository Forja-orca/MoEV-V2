# MULTI_CALL_PREFILL.md — Revisión matemática de la beta de prefill multi-llamada (`H2..H7`)

Esta nota corrige explícitamente los errores de unidad (`s` vs `ms`) y omisión del término cuadrático de atención detectados mediante verificación Python determinista (`scripts/calc_onpath.py`).

## 1. Error de escala 1.000× corregido (`TFLOP / (TFLOP/s) = segundos`, NO `ms`)

Para `gpt-oss-20b` (`P_active = 3.6B`, `L = 24`, `d = 2880`, `n_kv_heads = 8`, `head_dim = 64`):

| Caso | FLOPs lineales (`2 · P_active · T`) | Tasa asumida | Valor erróneo previo | **Valor correcto** |
| --- | --- | --- | --- | --- |
| `5 × 131.072` tokens | **4.7186 PFLOP** | `1 TFLOP/s` | 3.93 PFLOP / 65.5 min (usó 3.0B) | **4.718,6 s = 78,64 min** |
| `H4` (`5 × 4.000`) | 144.00 TFLOP | `1 TFLOP/s` | 144 ms | **144,00 s** |
| `H5` (`10.000`) | 72.00 TFLOP | `1 TFLOP/s` | 72 ms | **72,00 s** |
| `H5`/`H7` (`4.000`) | 28.80 TFLOP | `1 TFLOP/s` | 28.8 ms | **28,80 s** |
| `H5`/`H7` (`4.000`) | 28.80 TFLOP | `6 TFLOP/s` (GPU) | — | **4,80 s** |
| `§5.4` `Qwen2.5-0.5B` `30k` | 30.00 TFLOP | `500 GFLOP/s` | 45 ms | **60,00 s** |
| `§5.4` `Qwen2.5-0.5B` `100k` | 100.00 TFLOP | `500 GFLOP/s` | 150 ms | **200,00 s** |

## 2. Término cuadrático de atención (`NO` despreciable a 128k)

`FLOPs_attn_full = 4 · L · d · T²` (en causal ≈ la mitad, `2 · L · d · T²`):

| `T` | FFN/lineal (`2·P·T`) | Atención completa (`4·L·d·T²`) | % atención completa | Atención causal (`2·L·d·T²`) | % causal |
| --- | --- | --- | --- | --- | --- |
| 4.096 | 0.0295 PFLOP | 0.0046 PFLOP | 13,6 % | 0.0023 PFLOP | 7,3 % |
| 32.768 | 0.2359 PFLOP | 0.2969 PFLOP | **55,7 %** | 0.1484 PFLOP | 38,6 % |
| 131.072 | 0.9437 PFLOP | 4.7499 PFLOP | **83,4 %** | 2.3749 PFLOP | **71,6 %** |

A `131k` tokens la atención domina incluso frente al FFN: prefill es aún más pesado respecto a decode de lo estimado con `2·P·T`.

## 3. Verificaciones exactas

- **`H2`:** `131072 / (131072 + 500) = 0.996200` (**99,62 %**, no `99,68 %`).
- **`H6` KV cache `Q4` (`0.5 B/valor`):** `2 · 24 · 8 · 64 · 0.5 = 12.288 B/tok` → `131.072` tokens = **`1.611 GB` (`1.50 GiB`)** (exacto).

## 4. Estado epistémico

Las hipótesis `H1..H7` de prefill multi-llamada quedan documentadas como **modelo analítico corregido pendiente de benchmark real multi-host** (el único dato empírico real disponible hoy en `moev-prefill` es el ejecutor Ring-Attention TCP loopback en `f32`/`Int8` sobre tensores sintéticos).
