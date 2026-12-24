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

## 5. Implementación `iter-78` (`moev-prefill::multicall`, beta `MCP`)

Se implementó el **núcleo de verificación** de correctness por re-ejecución de
prefill multi-llamada, sin fingir un benchmark con pesos reales:

- `ChunkClaim`: ventana `(index, start, len)` + huella `TOPLOC` del chunk
  (`extract_toploc`, `k = 16` por defecto) y bytes canónicos con dominio
  `MOEV-MCP-1`.
- `TraceCommitment`: raíz Merkle RFC 6962 sobre los hashes de hoja de todos
  los chunks del transcript `prompt || output`; valida índices consecutivos,
  offsets acumulados y `len <= chunk_tokens`.
- `select_chunks(root, receipt_hash, calls, n_chunks)`: selección
determinista y sin reemplazo (BLAKE3 con dominio `MOEV-MCP-SELECT-1`), común
  al rico y al pool.
- `open_chunks`: aperturas con ruta de auditoría RFC 6962 verificadas con
  `InclusionProof::verify_leaf_hash`.
- `verify_claim_activations`: re-ejecuta la huella `TOPLOC` del verificador y
  la compara con tolerancia (`TopLocTolerance`), no exige bits iguales.
- `tally_pool`: votos de los 5 verificadores; mayoría estricta (default
  `3-de-5`, `threshold * 2 > verifiers`), `Accepted` / `Mismatch` /
  `Inconclusive`.
- `PrefillCostModel`: `2·P_active·T` lineal **más** atención causal
  `2·L·d·T²` o completa `4·L·d·T²`. Números corregidos a `1 TFLOP/s`:
  `5 × 131.072` lineales `4.718,6 TFLOP` (`78,64 min`); causales `16.593 s`
  (`4,61 h`, `71,6 %` atención); completas `28.468 s` (`7,91 h`, `83,4 %`).
  `H4` (`5 × 4.000`): `144,00 s` lineales, `155,06 s` causales. `H6` KV
  `Q4`: `12.288 B/token` → `1,611 GB` (`1,50 GiB`) a 131k.
- **Prueba real**: `run_tcp_ring_prefill` con 5 nodos sobre tensores
  sintéticos (`f32`/`Int8`); la re-ejecución honesta pasa `TOPLOC` y un bloque
  KV alterado (`K = 0`, `V = 40`) se detecta. Coste del pool: `gpt-oss-20b`
  MXFP4 ≈ `12,1 GB` → ≈ `2,42 GB/nodo` en 5 nodos (más shard de KV `Q4`).

**Alcance honesto de la beta:** no está cableada aún a receipts ni a `AUDC1`
  del gateway; no hay benchmark con pesos reales/GPU; `TOPLOC` no detecta
  decoding especulativo barato (`arXiv:2501.16007` §6); si `≥ threshold`
  verificadores coluden, el pool no lo ve; el re-ejecución de 128k sigue
  siendo horas de cómputo. TEE real es la otra vía (roadmap `iter-79+`).

Referencias de la iteración: `TopLoc` (arXiv:2501.16007), `VeriLLM`
(arXiv:2509.24257), `Verde` (arXiv:2502.19405), `DiFR` (arXiv:2511.20621),
`Seal, Then Sample` (arXiv:2609.27367), `FlashProve-Next`
(arXiv:2611.33741), `zkLLM` (arXiv:2404.16109). Nota: «multi-call prefill»
no es un término acuñado en la literatura indexada; el diseño `MCP` combina
commit-before-challenge y verificación por re-ejecución de prefill con
huellas tolerantes.

## 6. Cableado al gateway (`iter-79`: `AUCT1`/`AUCV1`/`AUCC1`/`AUPC1`)

La beta deja de ser solo librería: `moev-gateway` depende de `moev-prefill`
y expone el ciclo completo.

- **`AUCT1` (`kind = 12`)**: el rico envía `POST
  /v1/audit/correctness/commit` con `receipt_hash_hex`, `model_id`,
  `chunk_tokens`, `calls`, `top_k` y `claims[]` (cada uno con `index`,
  `start`, `len`, `dim`, `entries[]` `TOPLOC` y `digest_hex`). El gateway
  valida receipt/modelo/ventana, geometría (`start = i·chunk_tokens`,
  no-finales llenos, último `1..=chunk_tokens`), `TOPLOC` autoconsistente,
  recalcula `TraceCommitment::from_claims` y `trace_id`, y persiste el
  registro binario estricto (límites `1024` chunks, `2 MiB` de blob,
  `10.000` trazas). `POST` repetido es idempotente por `trace_id`.
- **Muestra**: `GET /v1/audit/correctness/sample/{trace_id}` y `GET
  /v1/audit/correctness/work` sirven `calls` índices deterministas
  (`select_chunks`) con `ChunkOpening` (claim + `audit_path` RFC 6962) en
  JSON; la muestra **no** la elige el rico.
- **`AUCV1` (`kind = 11`)**: `POST /v1/audit/correctness/verdict` acepta
  veredictos `Valid`/`Mismatch` firmados por claves registradas en
  `audit_auditor_pubkeys`, con `overlap_mille`, `chunks_checked ==
  sample_size`, ventana de fraude y dedup `(trace_id, auditor_node_id)`;
  `Valid` exige `overlap_mille ≥ 750` (`TopLocTolerance`).
- **`AUCC1` (`kind = 10`) + `AUPC1` (`kind = 13`)**: al llegar al umbral
  (default `3`, mayoría estricta `threshold × 2 > claves`) el gateway agrega
  el certificado, lo persiste y paga `10 %` del CU auditado por verificador
  desde el mismo fondo del `3 %` con tope duro y dedup propio. `GET
  /v1/audit/correctness/certificate/{trace_id}` devuelve `AUCC1` con `ETag` y
  caché inmutable.
- **Detección por muestreo** (hipergeométrica sin reemplazo, `n = 33`): con
  1 chunk malo, `calls = 1/5/10` detecta `3,0 % / 15,2 % / 30,3 %` (exacto
  `c/33`); con 5 malos, `15,2 % / 58,6 % / 85,8 %` (`calls = 33` → `100 %`).
  El muestreo reduce coste, no garantiza detección.
- **Límite vigente**: el E2E usa activaciones sintéticas; sigue sin medirse
  re-ejecución con pesos reales/GPU ni detectarse colusión `≥ threshold`.

Referencias añadidas en `iter-79`: `TensorCommitments` (arXiv:2602.12630),
`Canonifier` (arXiv:2612.08359), `Towards Verifiable AI` (arXiv:2603.19025),
`The Honest Quorum Problem` (arXiv:2607.16109), `TEE.Fail` (IEEE 2026),
`DDRop` (ACM CCS 2026), `AFTUNE` (USENIX Security 2026), «Attested Code,
Unattested Behavior» (COLM 2026), RFC 9334 (RATS).
