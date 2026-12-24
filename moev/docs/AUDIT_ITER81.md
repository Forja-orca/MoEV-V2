# AUDIT_ITER81.md — `MUT-L2` (b adaptativo con alpha EMA) y medición real de `PLAN1` con llama-server CUDA

- **Base:** `main` en `a381de6` (PR #53, `iter-80`: `PLAN1` + `moev placement` + lector GGUF;
  CI `51494109498` falló por `clippy::use_self` en `moev-core::placement`, corregido en
  `a00c06a`; CI `51496477775` **6/6 `success`**).
- **Entrada:** semilla `iter-81` (recomendación 81-B): MUT-L2 (b adaptativo por simulación)
  + medición real de placement en hardware; respuesta a la pregunta de hardware: esta
  máquina tiene 2× RTX 3060 12 GiB, 224 GiB RAM y —por primera vez— un `llama-server`
  con CUDA funcional (backend LM Studio 2.89.0 + DLLs vendor), así que la medición real
  se hizo.
- **Resultado:** PR funcional `iter-81` con `moev-prefill::adaptive`, dos scripts
  reproducibles, evidencia con hashes, dominio 18 de simulación y esta auditoría.

## 1. Relectura fresca (errores y huecos)

| # | Hallazgo | Archivo / referencia | Severidad |
| --- | --- | --- | --- |
| 1 | `b` era constante (`alpha = 700` fijo, `S-6`) en `planner.rs`; no había tracker de `alpha` online | `crates/moev-core/src/planner.rs` | P1 (MUT-L2) |
| 2 | `planner.rs` ya advertía que `1 + k·alpha` sobreestima `b` (~37 %) frente a Leviathan exacto, pero la semilla MUT-L2 proponía justamente la fórmula lineal como verdad | `planner.rs:66-83`, `MATH_ONPATH.md` | P1 de modelo |
| 3 | El binario `llama-server` pinado `7de1119` es **CPU-only** (`--list-devices` → none); el backend CUDA de LM Studio 2.89.0 fallaba `exit=127` por DLLs; con `vendor/win-llama-cuda13-vendor-v1` en `PATH` arranca y ve las 2 RTX 3060 | entorno local | P1 para medir |
| 4 | `PLAN1` solo modela bytes de VRAM (densas + KV + reserva + expertos) y `ram_planned` = pesos en RAM; no modela buffers de cómputo, memoria CUDA del host ni el baseline de escritorio de la GPU | `crates/moev-prefill/src/placement.rs` | P1 |
| 5 | `moev placement` no ejecuta el servidor (`--execute` no existe): el plan es compromiso de colocación, no ejecución | `crates/moev-node/src/placement_cli.rs` | P2 (declarado) |
| 6 | `Qwen4-35B-A3B` sigue con solo la parte 1/2 (911/912 tensores): `MissingPleTable`; PLE-en-SSD no medible | `evidence/iter80-placement-real.log` | P1 bloqueado |
| 7 | El cociente por ronda `a/(a+1)` como muestra de `alpha` está sesgado a la baja (ver §2) | diseño MUT-L2 | P1 de estimador |
| 8 | El redondeo `+500` en la EMA tiene punto fijo (`rej_ema = 33` → `alpha` se estanca en 0,992 con `4/4` aceptados) | diseño MUT-L2 | P2 |

## 2. Investigación y decisiones de modelo

- **Bloque especulativo exacto** (Leviathan, Kalman, Matias, *Fast Inference from
  Transformers via Speculative Decoding*, ICML 2023): con `k` borradores y aceptación
  independiente `alpha`, `E[b] = sum_{j=0..k} alpha^j = (1 - alpha^{k+1})/(1 - alpha)`.
  Para `k = 4`: `alpha = 0,3/0,5/0,7/0,9` → `E[b] = 1,425/1,938/2,773/4,095`.
  La aproximación `1 + k·alpha` da `2,2/3,0/3,8/4,6`: es cota superior, no la media.
- **Estimador de `alpha`**: en una ronda se aceptan `a` consecutivos y se emiten `a+1`
  tokens. `a/(a+1)` por ronda no tiene esperanza `alpha` (p. ej. `alpha=0,5,k=4` →
  `0,318`). La razón de medias `E[a] / (E[a] + P(rechazo))` sí es `alpha`, porque
  `E[a] = alpha(1-alpha^k)/(1-alpha)` y `P(rechazo) = 1-alpha^k`. Se implementan dos
  EMAs (`acc_ema_mille`, `rej_ema_mille`) y su cociente.
- **EMA**: `decay = 985` per-mille (`beta = 0,015`, ventana efectiva ~67 rondas; dentro del
  rango 32–64 del diseño). Truncado entero (sin `+500`) para que converja a 0/1000.
- **Uso en el scheduler**: `AdaptiveBScheduler::b_eff_mille()` = Leviathan con `alpha_ema`;
  `token_latency_tenths_ms` y `k_max_latency` se derivan de ese `b_eff`. La fórmula lineal
  queda solo como comparación (`b_linear_mille`), no se usa para admitir ni planificar.
- **Runtime real**: `llama-server` 2.89.0 (LM Studio, commit `b4db4eb`, CUDA 13 vendor)
  soporta `-ncmoe`, `--moe-cache-mib`, `--moe-cache-cpu-share`, `-fa`, `-fit`,
  `--load-mode`, `-ot`, `--lazy-mode`; `--ple` también existe en `--help`.

## 3. `MUT-L2` — simulación y veredicto

Constantes: `k = 4`, 1000 tokens por caso, semillas canónicas `0x81A000 + i` para
`alpha = 0,3/0,5/0,7/0,9`, PRNG `splitmix64`, `alpha` Bernoulli constante inyectado.

| `alpha` | rondas | tokens | `alpha_ema` | `b` medido | `b` Leviathan | error Leviathan | `b` lineal | error lineal |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 0,3 | 718 | 1000 | 0,289 | 1,39 | 1,40 | 0,7 % PASS | 2,16 | 54,7 % FAIL |
| 0,5 | 526 | 1002 | 0,481 | 1,91 | 1,88 | 1,5 % PASS | 2,92 | 53,4 % FAIL |
| 0,7 | 378 | 1001 | 0,690 | 2,65 | 2,72 | 2,7 % PASS | 3,76 | 41,9 % FAIL |
| 0,9 | 242 | 1001 | 0,906 | 4,14 | 4,14 | 0,2 % PASS | 4,62 | 11,7 % FAIL |

**Veredicto:** la predicción literal de la semilla (`b = 1 + k·alpha_ema`) **FALLA** en
los 4 valores (11,7–54,7 % > 10 %). La predicción con Leviathan exacto **PASA** en los 4
(0,2–2,7 %). Robustez con 32 semillas por `alpha` frente a `E[b](alpha_true)`: media
3,6/3,9/5,1/2,3 %, 122/128 casos ≤ 10 %; 6 casos (alpha 0,3–0,7) llegan a 11,2–13,5 %
por ruido de muestra finita (≈378–718 rondas en 1000 tokens). El modelo se revisa
(Leviathan) y se reporta el fallo de la fórmula lineal; no se maquilla.

`AdaptiveBScheduler` por defecto (`alpha = 0,7`): `b_eff = 2773` (no 3800), latencia
Tabla 12 MoE-20B `K=10, RTT=20 ms` = **70,4 ms** (vs 51,3 ms con b lineal), `K_max`
de latencia derivado del mismo `b_eff`.

## 4. Medición real de `PLAN1` (Qwen3-30B-A3B Q4_K_M, 2× RTX 3060 12 GiB)

Servidor real lanzado por el operador con **los argumentos exactos que emitió
`moev placement`** (más `--host 127.0.0.1 --port 18099`), `-fa on`, `--fit off`,
`--load-mode mmap`, `-c 8192`. Log completo: `evidence/iter81-placement-real.log`.

| Magnitud | Plan A (1 GPU, 12 GiB) | Medido A | Plan B (2 GPUs, 24 GiB) | Medido B |
| --- | --- | --- | --- | --- |
| `n_cpu_moe` / `moe_cache_mib` | 20 / 128 | — | 0 / 0 | — |
| `vram_planned_mib` | 12225 | delta proceso 10267 (−16,0 %) | 19072 | delta proceso 18880 (−1,0 %) |
| VRAM total `nvidia-smi` | 12225 | 11621 (−4,9 %) PASS | 19072 | 20209 (+6,0 %) FAIL estricto |
| `ram_planned_mib` | 7385 | privada 12790 (+73,2 %) FAIL | 410 | privada 19901 (FAIL) |
| TTFT 2081 tok (ms) | 5086 (`T_ref` S-3) | 23590,9 (4,64×) FAIL | 5086 | 1252,3 (0,246×) PASS |
| decode (tok/s) | — | 5,04–5,09 | — | 62,35–64,33 |
| carga (s) | — | 50,66 | — | 22,32 |

Cálculos: FLOPs de prefill = `2 × 3,3e9 × 2081 = 13,73 TFLOP`; `T_ref = 13,73 / 2,7 =
5,086 s` (S-3: GPU 2700 GFLOPS); criterio P1 `medido ≤ 2×T_ref = 10,17 s`. Prefill
efectivo: A = 0,58 TFLOP/s; B = 10,97 TFLOP/s (86 % del pico FP16 de 2× RTX 3060 ≈
12,74 TFLOP/s).

**Hallazgos de la medición:**
1. **VRAM:** el plan acierta por bytes. El delta atribuible al proceso (total menos
   baseline de escritorio, 1,3 GiB) queda por debajo de `vram_planned_mib` en A y B
   (−16 %, −1 %). El total bruto de `nvidia-smi` en B supera el plan +5 % porque el
   baseline de otros procesos no está en el plan.
2. **Rendimiento:** el plan no predice tok/s. Con `-ncmoe 20` (20 de 48 capas con
   expertos en CPU) el prefill cae 18,8× y el decode 12,6× frente a las dos GPUs.
   En esta máquina, 12 GiB de VRAM es un modo degradado (5 tok/s), no el punto de
   operación; 24 GiB (2× RTX 3060) sí ejecuta el modelo completo en VRAM a 62–64 tok/s.
3. **RAM:** `ram_planned_mib` subestima la memoria del host: 12,5–19,4 GiB privados
   medidos frente a 7,4 GiB / 410 MiB planificados. Faltan buffers de cómputo, memoria
   fijada de CUDA y WorkingSet del `mmap` (17–18 GiB). Un presupuesto real necesita
   margen del host (p. ej. +8 GiB o medir `PrivateMemorySize64`).
4. **TTFT:** el criterio P1 se cumple solo cuando todo cabe en VRAM (B: PASS, 10,97
   TFLOP/s efectivos); con offload de expertos a CPU (A) falla por 2,3× sobre la cota
   de 2× (`T_ref`). El prefill con expertos en CPU queda limitado por CPU/RAM, no por GPU.
5. **Qwen4-35B-A3B** no se midió: falta la parte 2/2 (`MissingPleTable`) y la tesis
   PLE-en-SSD sigue sin verificación en hardware.
6. Límites: el binario CUDA es el backend LM Studio 2.89.0 (no el pin `7de1119`, que
   es CPU-only); la medición es de un proceso `llama-server` lanzado a mano, no del
   gateway de MoEV; una sola ejecución por configuración; sin repetición estadística.

## 5. Verificación local

- `evidence/iter81-b-adaptive.log` (`c6fa6ed1…27e7`, 4 239 B, 0 CR): script Python +
  4 tests Rust + dominio 18.
- `evidence/iter81-placement-real.log` (`2569ecbe…9f1`, 7 061 B, 0 CR): planes A/B,
  servidor real, tiempos, memoria y veredictos.
- `evidence/iter81-gates.log` (`f98f3c32…652a`, 368 B, 0 CR): `FMT_EXIT=0`,
  `CLIPPY_EXIT=0` (core+prefill+node, pedantic+nursery), `TESTS_PREFILL_DEBUG_EXIT=0`
  y `TESTS_PREFILL_RELEASE_EXIT=0` (24 passed / 0 failed cada uno), `PYCOMPILE_EXIT=0`,
  `SIM_B_ADAPTIVE_EXIT=0`, `SIM_EXIT=0` (18 dominios), `SIM_O_EXIT=0`.
- CI de GitHub del PR [#54](https://github.com/Forja-orca/MoEV-V2/pull/54): run `51499898330` **6/6 `success`** (gates 11m4s, Miri 16m47s, aarch64 QEMU 6m41s, Windows MSVC 5m53s, consensus 1m12s, cargo-audit 17s); merge squash `6841ff9` (`iter-81-mut-l2-placement`).

## 6. Límites declarados y siguiente

- `MUT-L2` es simulación de la mecánica del scheduler con `alpha` Bernoulli constante;
  no mide `alpha` real de un modelo borrador ni el coste del draft. No está cableado al
  gateway (solo API de librería en `moev-prefill::adaptive`).
- `moev placement` sigue sin `--execute`: el operador lanza `llama-server` con los
  argumentos del plan; el plan no es recibo de ejecución ni promesa de tok/s.
- El modelo de coste del plan no incluye CPU (expertos offloaded), buffers de host ni
  baseline de GPU: mejoras candidatas para `iter-82` (coste de CPU + reserva de RAM).
- Qwen4-35B (PLE/SSD), WAN >2, multi-host especulativo con modelo real y TEE real
  siguen pendientes.
