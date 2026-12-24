# HARDWARE_REQUIREMENTS.md — requisitos por perfil de modelo (iter-20 T7)

MoEV usa tres perfiles de modelo para cubrir desde un portátil viejo hasta una

Ámbito de producto: ver DECISIONES.md ADR-016 — MoEV Tiny Verified es el producto principal;
nodos 2-4 GB ejecutan coordinador+verificador (sin forward); inferencia real solo en ≥6 GB (B-4).
El gate de producto es ACCEPTANCE_TINY_PASS (perfil tiny).
estación con GPU. Cada dato indica su ORIGEN: **medido** (ejecutado en el
proyecto con log en `evidence/`), **HF-verificado** (metadatos reales de
HuggingFace consultados por API el 2026-12-12) o **referencia externa** (cifra
objetivo del prompt del proyecto, sin medición propia todavía).

## Tabla principal

| Perfil | Modelo | RAM | Disco | Velocidad CPU | Runtime |
|---|---|---|---|---|---|
| `tiny` | Qwen2.5-0.5B Q2_K | 2 GB | ~300 MB | 20-40 tok/s | llama.cpp upstream |
| `standard` | Ternary-Bonsai-2-9B Q2_0 | 6-8 GB recomendado (4 GB justo, no probado en 4 GB) | 2,56 GB (bootstrap exige ≥8 GB libres para build + margen) | 1,9–5,6 tok/s decode y 2,3–9,2 tok/s prefill con 2–8 hilos (medido CPU, `iter-84`) | llama.cpp upstream (b11556+) |
| `high` | Qwen4-35B-A3B (medido: Q3_K_XL + ngram-Q8_0) | 24 GiB VRAM, o 12 GiB VRAM + 16+ GiB RAM (17 capas CPU); IQ2_S sigue PIN_PENDING (B-6) | 40,53 GB (18,77 + 21,76) | 6,35–36,97 tok/s decode; TTFT 2,94 s (24 GiB) / 28,64 s (12 GiB) | llama.cpp LM Studio 2.89.0 CUDA 13, `-ngl`/`-ncmoe`, `--ple` |

La velocidad de `tiny` es la **referencia externa** del prompt iter-20 (hay medidas
propias abajo con `threads=1`). La fila `standard` ya usa la **medición real CPU
de `iter-84`** (`evidence/iter84-bonsai-standard.log`): la referencia externa
~6 tok/s solo se aproxima con 8 hilos (5,0–5,6); con 4 hilos rinde ~3,4 y con
2 hilos ~1,9. El prefill CPU es el cuello (`iter-84`) y el working set observado
es 2,68–3,05 GiB a `-c 2048/4096`, no una promesa de 4 GB de RAM total.
La fila `high` ya usa la medición real de `iter-82`/`iter-83` (`Q3_K_XL` + tabla n-gram
`Q8_0`), no la referencia externa de 24–28 tok/s; el perfil `IQ2_S` de `bootstrap.sh --model high`
sigue bloqueado por B-6 y no se descarga sin sha256 completo.

## Perfil `tiny` — Qwen2.5-0.5B Q2_K (medido en este proyecto)

Es el modelo de tests/CI y el default de `bootstrap.sh`. Mediciones reales:

- Carga ×2 instancias independientes vía FFI del llama.cpp pineado 7de1119 y
  receipts BIT A BIT idénticos (24/24, 4.632 bytes): `INTEGRATION_OK` +
  `BIT_A_BIT_PASS` — evidence/T1-qwen-en-comite.log (iter-19).
- Decode greedy `threads=1`: 32 tokens en 4,16 s ≈ **7,7 tok/s** (ADR-013 en
  DECISIONES.md, evidence/B1-modelo-real-comite.log). Con varios hilos en un
  nodo real se alcanza el rango 20-40 tok/s de la tabla (referencia externa).
- Prefill real: 221/174/103 tok/s a 512/2K/8K, RSS ~780 MB
  (evidence/T4-128k-medicion.log).
- Fichero: `qwen2.5-0.5b-instruct-q2_k.gguf`, sha256 pineado `9ee36184…`
  (bootstrap.sh P5 lo verifica en cada ejecución).

## Perfil `standard` — Ternary-Bonsai-2-9B Q2_0 (medido en CPU, `iter-84`; B-4 parcial)

El perfil que hace MoEV accesible a portátiles de 6-8 GB RAM (4 GB justo, no
probado en un equipo de 4 GB real).

- Repo: `prism-ml/Ternary-Bonsai-2-9B-gguf` — API HF HTTP 200 el 2026-12-12
  (tags: gguf, ternary, 2-bit, llama-cpp; base `Qwen/Qwen3.5-9B`; Apache-2.0;
  modelo oficial: ~8,95B parámetros de lenguaje, 32 bloques, atención híbrida
  3:1, contexto máximo 262.144 tok). Ficha: <https://docs.prismml.com/models/bonsai-2-9b>.
- Fichero: `Ternary-Bonsai-2-9B-Q2_0.gguf`, **2.556.640.128 bytes = 2,56 GB**.
- sha256 verificado en la descarga real `iter-84` (coincide con `SHA256SUMS` y
  con `bootstrap.sh --model standard`):
  `1f884aa56aacd2bbbb2e4b7abaead2b1102b74a9c75a23fc33dab916813a384d`.
- Runtime: llama.cpp **upstream** b11556+ (Q2_0 upstream; la fusión de soporte
  Bonsai 2 es ggml-org/llama.cpp#29600, 2026-10-11; el pin 7de1119 de bootstrap
  es del 2026-12-10, posterior). NO usar PTQ1_0 en el perfil upstream: requiere
  binarios PrismML.
- **Medición real `iter-84`** (host 2× Xeon E5-2680 v4, 28 núcleos/56 hilos,
  223,9 GiB RAM; llama.cpp avx2 2.89.0 de LM Studio, `-ngl 0`; fichero con
  sha256 verificado; `evidence/iter84-bonsai-standard.log`):

| Hilos | Contexto | Carga | Prefill | Decode | Working set |
|---|---|---|---|---|---|
| 2 | `-c 2048` | — | 2,25 tok/s | 1,94 tok/s | 2 680 MiB |
| 4 | `-c 4096` | 4,7 s | 4,2–4,6 tok/s | 3,38–3,46 tok/s | 3 048 MiB |
| 8 | `-c 4096` | 4,6 s | 8,2–9,2 tok/s | 5,03–5,55 tok/s | 2 897 MiB |

  Chat corto real con 8 hilos (`enable_thinking=false`): TTFT 2,82 s para 25
  tokens, 31 tokens en 5,42 s y respuesta correcta en español. Determinismo de
  texto 2/2 con `temperature=0`, `seed=42` en `/completion`.
- **Thinking por defecto:** sin `chat_template_kwargs:{enable_thinking:false}`
  el modelo gasta el presupuesto en `reasoning_content`; con `max_tokens=64`
  devolvió `finish_reason=length` y `content` vacío. Para uso diario en CPU
  modesta, desactivar thinking o dar un `max_tokens` amplio.
- **Límite de prefill:** ~9 tok/s a 8 hilos implica ~2 min para 1 000 tokens de
  prompt; no es apto para contexto largo en CPU modesta. Usar `-c 4096` (no
  `-c 0`, que reserva el contexto de 262K y agota memoria).
- **Estado B-4 (`iter-84`): parcial.** Se descargó y verificó el GGUF, se cargó
  y se midió en CPU real; **falta** probarlo en un equipo de 4-6 GB RAM real y
  ejecutar el gate FFI `BONSAI_FFI_STANDARD_PASS` (requiere el build-static del
  pin Linux; no se ejecutó en este host Windows). No se afirma que 4 GB basten.
- Nota del repo: publica además `DFlash2-Q8_0` (draft especulativo) y
  `mmproj-*` (visión); integraciones futuras, fuera del perfil standard.

## Perfil `high` — Qwen4-35B-A3B IQ2_S (pin PARCIAL; regla 10: nunca en sandbox)

> **Estado `iter-83`:** este perfil `IQ2_S` (parte 1 pineada, parte 2 ausente)
> **no** es el que se midió. La medición real usa `Q3_K_XL` (18 772 705 568 B)
> + la tabla n-gram `Q8_0` (21 760 487 616 B) como `--ple`; ver §«Perfil `high`
> — Qwen4-35B-A3B medido con tabla PLE en SSD» y `evidence/iter83-qwen4-calibration.log`.
> `bootstrap.sh --model high` conserva el guard `PENDIENTE_VERIFICAR`.

- Repo base: `Qwen/Qwen4-35B-A3B` — API HF HTTP 200 el 2026-12-12, arch
  `qwen4_moe` (transformers/safetensors).
- Repo GGUF del prompt: `ISTA-DASLab/Qwen4-35B-A3B-GSQ-RCO-GGUF` — API HF HTTP
  200 el 2026-12-12 (PÚBLICO; también IQ3_S/IQ3_XXS/Q2_K_XL + mmproj BF16).
- **Hallazgo T3 (B-6)**: el IQ2_S está PARTICIONADO en 2 partes y SOLO la
  primera está publicada — la `-00002-of-00002` devuelve **404** (verificado
  2026-12-12); el repo no trae SHA256SUMS. Parte 1 pineada por metadatos LFS
  de la API (autoritativos):
  `d7d93422aa6c6dc9b98aec2e641f4d623c01345e51a7252056694c794e09af11`
  (13.386.391.840 B ≈ 13,4 GB; total esperado ≈15 GB, dentro del rango de la
  tabla).
- El pin del perfil queda **PENDIENTE_VERIFICAR** (regla 4: sin checksum
  público COMPLETO no hay "pin") y `bootstrap.sh --model high` NO descarga
  nada sin sha256 completo. Desbloqueos (B-6): el autor sube la parte 2; o
  token para los mirrors gated (bartowski/mradermacher → 401 anónimo); o
  conversión propia desde los safetensors oficiales en hardware real.
- Requiere el fork `llama.cpp (qwen4exp)` y `--n-cpu-moe` (referencia externa
  del prompt iter-20). Nadie ha ejecutado este perfil todavía; se documenta
  para el primer operador con 16+ GB.
- Enrutamiento con hotspots (T2 iter-21 + T1 iter-22): dimensionar la red con
  6,5-8,7 tok/s de enrutamiento con Zipf(1.15) (mock uniforme: 74,6 tok/s — NO
  usar ese número para el perfil high). Con la réplica ADAPTIVA de expertos
  ya implementada EN EL MOTOR (ISS-7 cerrada, ventana 512 tokens, umbral 20%,
  cola menor): 8,8 tok/s con 8 nodos y 12,3 tok/s con 16 nodos — verificado en
  evidence/T1-iss7-replica.log. Punto de operación recomendado: 16 nodos +
  réplica adaptiva.

## Perfil `high` — medido en 2× RTX 3060 12 GiB con Qwen3-30B-A3B Q4_K_M (`iter-81`)

Medición real de `PLAN1` con `llama-server` LM Studio 2.89.0 (CUDA 13, commit
`b4db4eb`; el pin `7de1119` es CPU-only), `-c 8192`, `-fa on`, `--fit off`,
`--load-mode mmap`, Windows, 224 GiB RAM. Log: `evidence/iter81-placement-real.log`.

| Configuración | Plan (`PLAN1`) | Medido |
| --- | --- | --- |
| 1 GPU 12 GiB, `-ncmoe 20`, `--moe-cache-mib 128` | VRAM 12 225 MiB; RAM 7 385 MiB | delta VRAM proceso 10 267 MiB (−16 %); privada 12 790 MiB (+73 %); decode 5,04–5,09 tok/s; prefill 88,2 tok/s; TTFT 2081 tok 23,59 s |
| 2 GPUs 24 GiB, `n_cpu_moe = 0` | VRAM 19 072 MiB; RAM 410 MiB | delta VRAM proceso 18 880 MiB (−1 %); total bruto 20 209 MiB (incluye 1,3 GiB de escritorio); privada 19 901 MiB; decode 62,35–64,33 tok/s; prefill 1661,7 tok/s; TTFT 2081 tok 1,25 s (10,97 TFLOP/s efectivos, 86 % del pico FP16) |

Lectura: `PLAN1` acierta la VRAM por bytes; para RAM añade margen al host
(el plan no incluye buffers de cómputo/CUDA ni `mmap`). Con expertos en CPU
(`-ncmoe`), el plan no predice tok/s: 12 GiB es modo degradado en esta máquina.
Qwen4-35B-A3B (PLE en SSD) quedó sin parte 2/2 en `iter-81`; se midió en `iter-82` (abajo).

### Modelo de coste G1–G5 sobre esta medición (`iter-82`)

`moev placement --prompt-tokens 2081` añade TTFT, cuello de botella y presupuestos con
sobrecoste (`evidence/iter82-cost-model.log`). Perfil `CostProfile::iter81_node()`:
GPU efectiva 10,11 TFLOP/s; expertos en RAM 40,323 GB/s efectivos; contexto CUDA 1,5 GiB;
baseline GPU 1 354 MiB (`S-78..S-81`).

| Magnitud | Predicho | Medido | Desvío |
| --- | --- | --- | --- |
| A: TTFT 2081 tok (ms) | 23 591 | 23 590,9 | +0,00 % |
| B: TTFT 2081 tok (ms) | 1 252 | 1 252,3 | −0,02 % |
| A: VRAM total con baseline (MiB) | 13 579 | 11 621 | +16,8 % (conservador) |
| B: VRAM total con baseline (MiB) | 20 426 | 20 209 | +1,1 % PASS |
| A: RAM con sobrecoste (MiB) | 26 612 | 12 790 | +108 % (cota conservadora) |
| B: RAM con sobrecoste (MiB) | 19 637 | 19 901 | −1,3 % PASS |

El benchmark sintético de lectura de RAM (`scripts/bench_ram_bw.py`, Xeon E5-2680 v4) dio
3,28 GB/s con 1 hilo, 17,11 GB/s con 28 hilos (`sum`) y 22,62–27,45 GB/s con `dot` de dos
arrays; la tasa efectiva de 40,3 GB/s es 1,5–1,8× la lectura sintética porque el tráfico de
peor caso no modela la reutilización de expertos dentro de un lote (`S-79`).

### Perfil `high` — Qwen4-35B-A3B medido con tabla PLE en SSD (`iter-82`)

`Qwen4-35B-A3B-GSQ-RCO-Q3_K_XL-00001-of-00002.gguf` (18 772 705 568 B) +
`ngram/Qwen4-35B-A3B-ngram-Q8_0.gguf` (21 760 487 616 B) como `--ple` (`= --shard`),
`--load-mode mmap --lazy-mode on -ot per_layer_token_embd=CPU`, `llama-server` LM Studio
2.89.0 CUDA 13, 2× RTX 3060 12 GiB, `-c 8192`, 2081 tokens. Log:
`evidence/iter82-qwen4-real.log`.

| Configuración | Predicho (`moev placement`) | Medido |
| --- | --- | --- |
| 2 GPUs 24 GiB, `n_cpu_moe=0` | TTFT 1 394 ms; VRAM total 19 047 MiB; RAM 20 811 MiB | TTFT 2 943,7 ms (×2,11); VRAM total 19 060 MiB (+0,1 %); RAM WS 17 766,7 / privada 19 565,0 MiB; decode 6,35–36,97 tok/s; carga 46 s |
| 1 GPU 12 GiB, `n_cpu_moe=17`, `moe-cache-mib=256` | TTFT 9 602 ms; VRAM total 13 625 MiB (`fits=false`); RAM 26 489 MiB | TTFT 28 643,4 ms (×2,98); VRAM 12 310 MiB (cupo igual); RAM WS 16 413,4 / privada 13 923,4 MiB; decode 8,49–8,74 tok/s; carga 25 s |

Lectura: cuello bien clasificado (`gpu_compute` a 24 GiB, `ram_bandwidth` a 12 GiB) y
presupuestos de memoria conservadores o exactos; el TTFT del perfil (calibrado con
Qwen3-30B-A3B) no se transfiere a Qwen4; el modelo no predice decode ni SSD/PLE.
`llama-server` ignora el bloque MTP `blk.40` y manda la conv depthwise de capa 1 a CPU.
La tabla PLE queda soportada por la CLI y el backend; el rendimiento de SSD no se aisló.

### Perfil Qwen4 calibrado (`iter-83`, `MUT-L3`)

`moev placement` selecciona el perfil `qwen4_iter82` (`cost_profile=qwen4_iter82`)
cuando la arquitectura empieza por `qwen4`; `CostProfile::iter81_node()` queda intacto
para Qwen3 y para Plan A/Plan B. Perfil Qwen4: GPU `4 786` mili-TFLOP/s, RAM efectiva
`13 517` MB/s, contexto CUDA 1,5 GiB y baseline GPU 1 354 MiB.

| Medición real Qwen4 (2081 tok) | Predicho `iter-83` | Medido `iter-82` | Desvío |
| --- | --- | --- | --- |
| 24 GiB, `n_cpu_moe=0` | 2 944 ms (`gpu_compute`) | 2 943,68 ms | +0,011 % |
| 12 GiB, `n_cpu_moe=17`, caché 256 MiB | 28 644 ms (`ram_bandwidth`) | 28 643,39 ms | +0,002 % |

Límites: el perfil es de dos puntos y una máquina; `ram_bandwidth` es una tasa efectiva
combinada CPU+RAM (el tráfico ingenuo 387,18 GB sobrecuenta 65,03× los 5,95 GB de una
pasada física; la cota CPU de 17/41 capas es ~204 GFLOP/s efectivos). La PLE SSD no
entra en el TTFT: en el peor caso de filas únicas y caché fría suma 1,16–4,33 s. No se
modelan capas híbridas, decode, splits multi-GPU ni fallback de conv; ver `ADR-029`
addendum `iter-83` y `AUDIT_ITER83.md`.

## Verificación de requisitos antes de descargar (bootstrap.sh)

- `bash bootstrap.sh --model <perfil> --dry-run` muestra el plan completo
  (RAM exigida, disco exigido, URL y sha256 del modelo) SIN descargar nada.
- Antes de cada descarga real, bootstrap verifica: disco libre ≥ tamaño +
  margen, y RAM total del equipo contra el umbral del perfil (tiny ≥ 2 GB,
  standard ≥ 6 GB, high ≥ 16 GB). Si no cumple: FAIL con el dato medido, sin
  descargar (misma regla que produjo B-4 en el sandbox).
- Sandbox actual (referencia): 2 vCPU, 3,9 Gi RAM, ~8 GB disco → solo `tiny`
  es verificable aquí; `standard`/`high` quedan listos para hardware real.
