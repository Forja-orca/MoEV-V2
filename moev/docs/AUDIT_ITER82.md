# AUDIT_ITER82.md — modelo de coste del planner (G1–G5), GGUF con signo y Qwen4 PLE

- **Base:** `main` en `3651de9` (PR #55, docs de `iter-81`; PR #54 `6841ff9`, CI `51499898330`
  6/6; PR #53 `a381de6`, CI `51496477775` 6/6).
- **Entrada:** instrucción del operador: (1) lanzar la descarga de
  `Qwen4-35B-A3B-GSQ-RCO-Q3_K_XL-00001-of-00002.gguf` y de la tabla PLE que falta;
  (2) mientras descarga, implementar en `moev-core::placement` el modelo de coste del planner
  con los gaps G1–G5 de `iter-81` (contexto CUDA, baseline GPU, `mmap`, ancho de banda de
  RAM, KV variable) y tests que reproduzcan el Plan A (23,59 s) y el Plan B (1,25 s);
  (3) con el PLE descargado, medir Qwen4-35B-A3B completo y comparar predicción vs realidad.
- **Resultado:** `PLAN1` sin cambios de formato; `estimate_cost` + CLI `--prompt-tokens`;
  corrección de metadatos GGUF con signo y shard PLE secundario; cuatro evidencias nuevas;
  descarga de Qwen4 completada y medición real 24 GiB / 12 GiB contra la predicción (§5).

## 1. Relectura fresca (errores y premisas corregidas)

| # | Hallazgo | Archivo / fuente | Severidad |
| --- | --- | --- | --- |
| 1 | `hf download hf://REPO/ARCHIVO` **falla** en huggingface_hub 1.24: `repo_id must be namespace/repo_name`; la sintaxis correcta es `hf download REPO ARCHIVO --local-dir DIR` | CLI `hf` 1.24.0 | P1 operativo |
| 2 | `read_gguf_header` saltaba los metadatos enteros con signo (tipos 1, 3, 5, 6). `split.tensors.count` de ISTA Qwen4 es `i32` (tipo 5): el split se perdía y Qwen4 parte 1/2 devolvía `MissingPleTable` tras pasar el chequeo de split | `moev-prefill/src/gguf.rs` | P1 fail-closed |
| 3 | La CLI no leía la cabecera de `--ple` al resumir el modelo (solo la pasaba a `llama-server`): con la tabla como segundo shard el plan seguía fallando por split incompleto | `moev-node/src/placement_cli.rs` | P1 para Qwen4 |
| 4 | G5: `PLAN1` **ya** modela la KV linealmente (`kv_bytes_per_token × ctx_tokens`). Para Qwen3-30B-A3B f16 (98 304 B/token) son 768 MiB a 8192 y 12 288 MiB a 131 072; las cifras de la semilla (0,56 GiB a 8k, 1,1 GiB a 131k) no corresponden al modelo | `moev-prefill/src/placement.rs`, `evidence/iter82-cost-model.log` | premisa rechazada |
| 5 | G3: el `mmap` observado en `iter-81` es el WorkingSet de **todo** el GGUF (17,26–17,93 GiB; fichero 18,5 GB), no 6–8 GiB; la RAM privada fue 12,49 GiB (A) y 19,43 GiB (B) | `evidence/iter81-placement-real.log` | premisa corregida |
| 6 | G4: la fórmula literal `expert_bytes / RAM_bandwidth` no reproduce 23,59 s (7,31 GB / 25 GB/s = 0,29 s). Falta multiplicar por tokens y fracción de expertos activos: `tráfico = tokens × expertos_activos × bytes_offloaded / expert_count` = 951,25 GB en el Plan A | cálculo `iter-82` | P1 de modelo |
| 7 | G1 y G2 no estaban en el plan: baseline GPU medido 1 354 MiB (GPU0 antes del Plan A); contexto CUDA de host = 1,5 GiB (supuesto) | `evidence/iter81-placement-real.log` | P1 de modelo |
| 8 | La semilla decía que la tabla PLE es «idéntica IQ4_NL en todos los quants» y citaba `benthecarman/...`: la API de HF no tiene ese repo (404); ISTA publica la tabla como BF16 (40,96 GB) o Q8_0 (21,76 GB) y sirve para todos sus builds; IQ4_NL (11,52 GB) es la de Unsloth UD y PTQ1_0 (4,48 GB) la de paulccg Engram | API HF de los 4 repos (consultada 2026-12-24) | corrección de fuentes |
| 9 | La cabecera de `ngram/...-ngram-Q8_0.gguf` no trae `general.architecture` ni `block_count`: solo `split.no=1`, `split.count=2`, `split.tensors.count=912` y el tensor `per_layer_token_embd.weight` `[128, 160003584]` Q8_0 (21 760 487 424 B). `read_gguf_header` fallaba con `MissingMeta("general.architecture")` al leer `--ple` | cabecera del `.incomplete` de n-gram; `moev-prefill/src/gguf.rs` | P1 para Qwen4 |

## 2. Investigación y decisiones

- **Fuentes HF (API `?blobs=true`):**
  - `ISTA-DASLab/Qwen4-35B-A3B-GSQ-RCO-GGUF`: 8 builds `-00001-of-00002.gguf`
    (Q3_K_XL = 18 772 705 568 B) + `ngram/Qwen4-35B-A3B-ngram-Q8_0.gguf`
    (21 760 487 616 B) y `-ngram-BF16.gguf` (40 960 917 696 B). El README dice que cada
    build es un fichero 1/2 y que el segundo fichero es la tabla n-gram, la misma para
    todos, almacenada como fichero 2/2; `--ple RUTA` la carga directamente.
  - `unsloth/Qwen4-35B-A3B-GGUF`: parte 2 de los UD = 11 520 258 240 B (tabla IQ4_NL,
    10,73 GiB); Q8_0 parte 2 = 21 760 487 616 B; BF16 parte 3 = 40 960 917 696 B.
  - `paulccg/Qwen4-35B-A3B-Engram-GGUF`: tabla PTQ1_0 = 4 480 100 544 B (4,17 GiB).
  - `benthecarman/Qwen4-35B-A3B-uncensored-GGUF`: no existe en la API (error).
- **Descarga:** `hf download` de la parte 1 Q3_K_XL (18,77 GB) y de `ngram/...-ngram-Q8_0.gguf`
  (21,76 GB) en paralelo, `--local-dir D:/moev-prueba-20261213/models/qwen4-q3kxl` (D: tiene
  528 GB libres; no se toca `D:\Models`). Tras el fallo de `hf://`, se relanzó con la
  sintaxis `REPO ARCHIVO`. La red dio ~6–10 MB/s; `xet` no mejoró el caudal. Descarga
  completada con tamaños exactos: Q3_K_XL 18 772 705 568 B y ngram-Q8_0 21 760 487 616 B.
- **Modelo de coste (`ADR-029`, `S-78..S-81`):** funciones puras en `moev-core::placement`;
  `CostProfile::iter81_node()` = GPU 10 110 mili-TFLOP/s (12,66 TFLOP / 1,2523 s con
  3 041 865 728 params activos estimados por dimensiones), RAM 40 323 MB/s efectivos
  (951,25 GB / 23,5909 s), contexto CUDA 1,5 GiB, baseline GPU 1 354 MiB. `G5` se expone
  como `kv_total_bytes`; el plan ya la incluía.
- **Metadatos con signo (`S-82`):** `read_gguf_header` convierte i8/i16/i32/i64 ≥ 0 a
  `MetaValue::U64`; test sintético con `split.no/count/tensors.count` como `i32`.
- **Shard PLE secundario:** si `split.no > 0`, `read_gguf_header` admite ausencia de
  `general.architecture` (cadena vacía) y `block_count` (0); `summarize_model` salta esos
  shards en la comprobación de coherencia y elige como primario el shard con arquitectura.
  Tests `gguf_lee_shard_ple_secundario_sin_arquitectura` y caso PLE en
  `summarize_clasifica_tensores_y_detecta_split`. Con la cabecera real de la tabla en
  descarga, la CLI ya emite plan Qwen4: `blocks=41 moe_layers=41 n_cpu_moe=0`,
  `vram_planned_mib=14608 ram_planned_mib=1382 ttft_ms=1394 kv_total_mib=160` (Qwen4
  híbrido: 20 480 B de KV por token; 24 GiB y 2081 tokens).

## 3. Implementación

- `crates/moev-core/src/placement.rs`: `CostProfile`, `CostInputs`, `CostBottleneck`,
  `CostEstimate`, `estimate_cost` (división redondeada, saturación, validación de perfil y
  expertos), 2 tests nuevos.
- `crates/moev-prefill/src/placement.rs`: `ModelSummary.active_params`,
  `mmap_weights_bytes()`, `cost_inputs(plan, summary, prompt_tokens)`; `active_params` se
  estima en `summarize_model` con las dimensiones de los tensores (dense + routed ×
  used/count + `output.weight`; sin `token_embd` ni tabla PLE); test
  `cost_inputs_y_estimacion_12gb_vs_24gb` y assert en el test de resumen.
- `crates/moev-prefill/src/gguf.rs`: lectura de tipos 1, 3, 5, 6; shard secundario sin
  arquitectura/`block_count`; tests con claves `split.*` i32 y shard PLE mínimo.
- `crates/moev-node/src/placement_cli.rs`: `--prompt-tokens` (default 512), lectura de la
  cabecera `--ple`, líneas de coste en la salida; tests de parseo.
- `scripts/bench_ram_bw.py`: benchmark sintético de lectura (`sum` paralelo, `dot`, `copy`).

## 4. Resultados contra la medición real de `iter-81`

`evidence/iter82-cost-model.log` (release, Qwen3-30B-A3B Q4_K_M, `-c 8192`, 2081 tokens):

| Magnitud | Predicho | Medido `iter-81` | Desvío | Lectura |
| --- | --- | --- | --- | --- |
| A: TTFT 2081 tok (ms) | 23 591 | 23 590,9 | +0,00 % | cuello RAM (`ram_experts_ms=23591`) |
| B: TTFT 2081 tok (ms) | 1 252 | 1 252,3 | −0,02 % | cuello GPU (`gpu_compute_ms=1252`) |
| A: VRAM total con baseline (MiB) | 13 579 | 11 621 | +16,8 % | conservador (el plan ya sobreestima el delta) |
| B: VRAM total con baseline (MiB) | 20 426 | 20 209 | +1,1 % | PASS (sin G2 daba +6,0 %) |
| A: RAM con sobrecoste (MiB) | 26 612 | 12 790 | +108 % | cota conservadora (mmap completo) |
| B: RAM con sobrecoste (MiB) | 19 637 | 19 901 | −1,3 % | PASS |
| KV a 8192 / 131 072 (MiB) | 768 / 12 288 | ya en el plan | — | G5 ya modelada |

Benchmark de RAM (`evidence/iter82-ram-bw.log`, `scripts/bench_ram_bw.py`): 3,28 GB/s
(1 hilo, `sum`), 17,11 GB/s (28 hilos, `sum`), 22,62–27,45 GB/s (`dot` de dos arrays),
9,11 GB/s (`copy` lectura+escritura). La tasa efectiva de 40,323 GB/s es 1,5–1,8× la lectura
sintética; el tráfico de peor caso no modela la reutilización de pesos dentro de un lote
(`S-79`). G5 queda verificada y la premisa de la semilla se rechaza.

## 5. Qwen4-35B-A3B: descarga y medición

**Descarga completada (2026-12-24):** `Qwen4-35B-A3B-GSQ-RCO-Q3_K_XL-00001-of-00002.gguf`
(18 772 705 568 B) y `ngram/Qwen4-35B-A3B-ngram-Q8_0.gguf` (21 760 487 616 B) en
`D:/moev-prueba-20261213/models/qwen4-q3kxl`. **Medición real:** `evidence/iter82-qwen4-real.log`
(`50d4e0b5…41e9`, 15 211 B, 0 CR), `llama-server` LM Studio 2.89.0 (CUDA 13, commit
`b4db4eb`) en `127.0.0.1:18099` con los args del plan; ambos servidores parados
(`PORT_CLOSED`, GPU a baseline).

| Corrida | Predicho | Medido | Desvío |
| --- | --- | --- | --- |
| 24 GiB (2 GPU, `n_cpu_moe=0`, PLE vía `--ple`/`--lazy-mode`) TTFT 2081 tok (ms) | 1 394 (GPU) | 2 943,7 (706,94 tok/s) | +111,2 % (×2,11) |
| 24 GiB VRAM total / delta (MiB) | 19 047 / 17 693 | 19 060 / 17 384 tras carga | +0,1 % / −1,7 % |
| 24 GiB RAM WS / privada tras medir (MiB) | 20 811 | 17 766,7 / 19 565,0 | −14,6 % / −6,0 % |
| 24 GiB carga / decode short-long (tok/s) | — | 46 s; 6,35 / 36,97 | no modelado |
| 12 GiB (1 GPU, `n_cpu_moe=17`, `moe-cache-mib=256`) TTFT 2081 tok (ms) | 9 602 (RAM) | 28 643,4 (72,65 tok/s) | +198,3 % (×2,98) |
| 12 GiB VRAM total / delta (MiB) | 13 625 (`fits=false`) / 12 271 | 12 310 / 10 652 tras carga | −9,7 % / −13,2 % |
| 12 GiB RAM WS / privada tras medir (MiB) | 26 489 | 16 413,4 / 13 923,4 | −38,0 % / −47,4 % |
| 12 GiB carga / decode short-long (tok/s) | — | 25 s; 8,49 / 8,74 | no modelado |

- El servidor aceptó `--ple` (= `--shard`), `--load-mode mmap`, `--lazy-mode on` y
  `-ot per_layer_token_embd=CPU`; cargó 40 capas del transformer. `llama-server` ignora el
  bloque MTP `blk.40` (31 avisos `unused tensor blk.40.* -- ignoring`) y manda la conv
  depthwise de la capa 1 a CPU (`not supported, set to disabled`).
- 12 GiB: tráfico implícito del modelo = 9,602 s × 40,323 GB/s = 387,2 GB; con 28,643 s
  la tasa efectiva implícita es **13,52 GB/s** (33,5 % del perfil).
- Lectura: el cuello se clasifica bien (`gpu_compute` a 24 GiB; `ram_bandwidth` a 12 GiB) y
  los presupuestos de VRAM/RAM son conservadores o exactos (24 GiB total +0,1 %). El TTFT
  se subestima ×2,11 / ×2,98: el perfil está calibrado con Qwen3-30B-A3B y no se transfiere
  a Qwen4 (capas híbridas, fallback CPU de conv, reparto multi-GPU, PLE perezosa y decode
  no modelados). **G4 confirmado cualitativamente; magnitud no validada para Qwen4.**

## 6. Verificación local

- `evidence/iter82-cost-model.log` (`21c47f30…258c`, 5 856 B, 0 CR): planes A/B/KV de
  Qwen3-30B-A3B con el binario release, salida de error de Qwen4 parte 1/2 y tabla
  comparativa contra `iter-81`.
- `evidence/iter82-ram-bw.log` (`f47f1ebf…1dd54`, 1 210 B, 0 CR): salida de
  `scripts/bench_ram_bw.py` (3,28 / 17,11 GB/s `sum`, 22,62–27,45 GB/s `dot`, 9,11 GB/s
  `copy`).
- `evidence/iter82-qwen4-real.log` (`50d4e0b5…41e9`, 15 211 B, 0 CR): planes 24/12 GiB,
  ejecución real de `llama-server` con Qwen4-35B-A3B (parte 1 Q3_K_XL + ngram-Q8_0 como
  `--ple`), memoria, `/completion` y comparación predicho/medido.
- `evidence/iter82-gates.log` (`7375a91b…1fc9`, 1 114 B, 0 CR): `FMT_EXIT=0`, `CLIPPY_EXIT=0`
  (core+prefill+node, pedantic+nursery), `CORE_EXIT=0` (4 passed), `PREFILL_DEBUG_EXIT=0`
  y `PREFILL_RELEASE_EXIT=0` (26 passed cada uno), `NODE_EXIT=0` (3 passed, 1 filtered),
  `PYCOMPILE_EXIT=0`.
- CI de GitHub del PR #56: run `51512716092` sobre `6e11502`, **6/6** (gates 8m54s, Miri 9m32s,
  Windows MSVC 6m0s, aarch64 QEMU 8m26s, consensus 1m34s, cargo-audit 20s); merge squash
  `808d171` en `main`.

## 7. Límites declarados y siguiente

- El perfil de coste está calibrado con `iter-81` en esta máquina; no es universal. La tasa
  de RAM es efectiva, no una medida física aislada; el benchmark sintético es de lectura
  secuencial, no del acceso aleatorio a expertos.
- G3 (`mmap` de todos los pesos) y G2 en el Plan A son cotas conservadoras; el modelo no
  modela la cola de decode, el ancho de banda del SSD para la tabla PLE ni la contención
  de otros procesos.
- `PLAN1` no cambia de formato ni de decisión; `estimate_cost` es una predicción con
  perfil, no un recibo de ejecución.
- `scripts/measure_placement_llamaserver.py` no arranca el servidor: la ejecución de
  `llama-server` y la toma de memoria siguen siendo manuales.
- El perfil `iter81_node` no es transferible a Qwen4: subestima el TTFT ×2,11 (24 GiB) y
  ×2,98 (12 GiB) y sobreestima RAM (conservador). Recalibrar GPU/RAM por arquitectura o
  modelar reutilización de expertos, capas híbridas, fallback CPU y PLE perezosa antes de
  usar el TTFT de Qwen4 como predicción cuantitativa.
