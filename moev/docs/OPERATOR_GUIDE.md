# OPERATOR_GUIDE.md — guía de operador de MoEV (reescrita en iter-20 T7)

Guía para montar y verificar un nodo MoEV en hardware real. Todo comando de

**Gate de producto**: ACCEPTANCE_TINY_PASS (bash tests/acceptance/real-hardware.sh --model
tiny) — 6 pasos, 0 fallos (iter-23 T4, evidence/T4-acceptance-tiny.log). El modo coordinador
(--role coordinator) permite nodos 2-4 GB sin modelo; la inferencia real exige ≥6 GB (B-4).

Ámbito de producto: ver DECISIONES.md ADR-016 — el gate de producto es ACCEPTANCE_TINY_PASS;
el modo coordinador (--role coordinator, iter-23 T3) permite nodos 2-4 GB sin modelo participar
en DHT/HotStuff/KV/verificación de receipts.

## Roles (iter-25 T2 — los 4 modos de operar un nodo)

| Rol | Comando | Qué es | Qué ejecuta |
|---|---|---|---|
| **node (default)** | `bash bootstrap.sh --model tiny` (rol `donor`) | nodo donante de un cluster v1, el modo por defecto de iter-14..23 | modelo (forward prefill/decode) + receipts firmados + DHT + HotStuff + KV |
| **coordinator** | `bash bootstrap.sh --role coordinator` | nodo 2-4 GB SIN modelo (ADR-016) | DHT + HotStuff + KV + verificación criptográfica de receipts; sin forward |
| **federated** | `bash bootstrap.sh --role federated --peers <fichero>` | un CLUSTER v1 completo como gateway de la v1.5 federada (ADR-018): coordinator + gateway de handoff + directorio estático EN MARCHA (iter-26 T4: daemon con pidfile) | lo mismo que coordinator + directorio daemon + ciclo de vida `scripts/moev moev-directory start\|stop\|status` y `moev-cluster start\|stop\|status` (iter-27 T2). Fichero de peers (UNA línea por cluster): `cluster_id\|endpoint\|pin_hex\|pubkey_hex` — la pubkey va en el fichero desde el prototipo TCP (iter-26 T3) |
| **standard (con modelo)** | `bash bootstrap.sh --model standard` | nodo donante con el modelo de producción (Ternary-Bonsai-2-9B Q2_0, ≥6 GB RAM, B-4) | como node, con perfil standard |

Reglas de compatibilidad (HANDOFF_CONTRACT.md §12): un nodo `node`/`standard`
se une a un cluster `federated` SIN cambiar código (el gateway habla el
protocolo de handoff por él); `scripts/moev status` muestra el rol activo y
sus capacidades. El estado real de la federación: protocolo verificado IN-PROCESS (iter-25
T1) Y sobre TCP entre 3 PROCESOS reales en localhost (iter-26 T3,
HANDOFF_2CLUSTERS_PASS_TINY, con el verificador offline de T2 iter-26);
entre MÁQUINAS físicas distintas = B-7/B-9 (hardware). El cap por ASN y
las réplicas 2/3 del directorio son normativos desde iter-27 (§15 del
contrato) y AÚN no están implementados en el prototipo TCP.

esta guía existe en el paquete canónico y ha sido ejecutado al menos una vez
con log en `evidence/`, salvo lo marcado como *referencia externa* (perfil
`high`, aún sin ejecución real — regla 10 del prompt iter-20). La guía de la
iter-14 (era release-candidate) se conserva, comprimida y etiquetada, en la
sección 8.

## 0 · Requisitos previos (todos los perfiles)

- Linux x86_64 (ARM64 válido para `tiny`), bash, curl, git, python3/pip3.
- **rustup** (https://rustup.rs) instalado a mano: `bootstrap.sh` exige el
  binario `rustup` y sobre él instala la toolchain **pineada** 1.100.1
  (FATAL medido si falta: "rustup no presente", paso P1).
- cmake/ninja/meson los instala el propio bootstrap vía pip si faltan (P0).

## 1 · Elegir perfil

| Si tu máquina tiene… | Perfil | Modelo que descarga |
|---|---|---|
| 2-4 GB RAM | `tiny` | Qwen2.5-0.5B Q2_K (~300 MB) — tests/CI |
| 6-8 GB RAM (4 GB justo, no probado) | `standard` | Ternary-Bonsai-2-9B Q2_0 (2,56 GB; medido CPU `iter-84`: 1,9–5,6 tok/s decode, prefill lento) |
| 24 GiB VRAM, o 12 GiB VRAM + 16+ GB RAM | `high` | Qwen4-35B-A3B medido: Q3_K_XL (18,77 GB) + ngram-Q8_0 (21,76 GB) vía `--ple`; IQ2_S sigue PIN_PENDING (B-6) |

```bash
bash bootstrap.sh --model standard --dry-run   # ver el plan SIN descargar nada
bash bootstrap.sh --model tiny --dry-run
bash bootstrap.sh --model high --dry-run       # mostrará pin PENDIENTE_VERIFICAR
```

Sin `--model`, el default es `tiny`. Antes de descargar, bootstrap comprueba
RAM y disco libre **en la caché y en el repo** contra el umbral del perfil
(`tiny` ≥6 GB, `standard` ≥8 GB, `high` ≥32 GB) y aborta con el dato medido
si no llega. El modelo se enlaza por hardlink desde la caché a `models/` para
no duplicar los 2,56 GB cuando caché y repo comparten filesystem (con
dos copias harían falta 5,11 GB solo de modelo). Ver
`docs/HARDWARE_REQUIREMENTS.md` y `BLOQUEOS_EXTERNOS.md`.

## 2 · Instalar (reconstrucción determinista)

```bash
bash bootstrap.sh --model standard    # ~10 min en 2 vCPU para tiny + descarga del modelo
```

- Cada paso imprime `PASS/SKIP/FAIL` con el sha256 verificado; `exit != 0`
  aborta con el error exacto. Idempotente: re-ejecutar salta lo que ya cumple
  (artefactos content-addressed en `$MOEV_CACHE`, default `/tmp/kv/moev-cache`).
- Instala: toolchain pineada 1.100.1 (+nightly/miri), cosign 2.4.1, llama.cpp
  7de1119 (build compartido + estático para la FFI), el modelo del perfil,
  qemu-xtensa + libslirp (solo para firmware), cargo-fuzz/audit/cyclonedx.
- La tabla final `bootstrap-artifacts-*.txt` es el registro de hashes: dos
  ejecuciones limpias producen los mismos hashes.

### Perfil `standard` en CPU (medido `iter-84`, B-4 parcial)

Arranque mínimo recomendado en un equipo sin GPU (deja `-c` explícito para no
reservar el contexto de 262K del modelo):

```bash
llama-server -m models/Ternary-Bonsai-2-9B-Q2_0.gguf -c 4096 -t 8 -tb 8 -ngl 0 \
  --no-webui --host 127.0.0.1 --port 8080
```

- Medido en 2× Xeon E5-2680 v4 con llama.cpp avx2 2.89.0
  (`evidence/iter84-bonsai-standard.log`): 8 hilos → 5,0–5,6 tok/s decode y
  8,2–9,2 tok/s prefill; 4 hilos → ~3,4 tok/s; 2 hilos → ~1,9 tok/s. Working
  set 2,68–3,05 GiB; carga 4,6–4,7 s. La referencia ~6 tok/s solo se roza con
  8 hilos.
- Para respuestas directas en CPU modesta, pide `chat_template_kwargs`
  `{"enable_thinking": false}`: por defecto el modelo piensa y un
  `max_tokens` corto puede devolver `content` vacío (`finish_reason=length`).
  Con thinking desactivado, un chat corto de 31 tokens respondió en ~5,4 s a
  5,5 tok/s (TTFT 2,8 s).
- Prompts largos son caros en CPU (~9 tok/s de prefill a 8 hilos: 1 000 tokens
  ≈ 2 min). Para documentos largos usar un perfil con GPU (`high`) o un nodo
  remoto; no prometer chat de contexto largo en un portátil sin GPU.
- B-4 sigue **parcial**: falta validar en un portátil real de 4-6 GB RAM y
  correr `bash tests/acceptance/real-hardware.sh --model standard` (gate FFI
  `BONSAI_FFI_STANDARD_PASS`).

## 3 · Verificar integridad (si vienes del paquete del portal)

```bash
sha256sum -c moev-iterNN-canonico-YYYYMMDD.tar.gz.sha256    # OK esperado
tar -tzf moev-iterNN-canonico-YYYYMMDD.tar.gz | grep -F '*'  # sin salida = sin asteriscos
tar -tzf moev-iterNN-canonico-YYYYMMDD.tar.gz | grep bundle   # el bundle git va DENTRO
```

## 4 · Verificar el nodo — `scripts/moev status`

```bash
./scripts/moev status
```

Informa, sin necesidad de compilar: modelo(s) presente(s) con sha256 corto y
tamaño, binarios llama.cpp del pin (commit), toolchain cargo, RAM/disco libres
y el último registro de gates en `evidence/`. Complementos:

```bash
cargo run -p moev-node -- selftest           # selftest offline del núcleo (sin red)
cargo run -p moev-node -- bench --rounds 3   # aportación medible, genera moevlog firmado
cargo test -p moev-ffi --test qwen_en_comite --release   # comité con modelo REAL (tiny):
                                             # espera INTEGRATION_OK + BIT_A_BIT_PASS
bash gates.sh                                # los 10 gates; verde = GATES_PASS=N/M, FAILED=0
```

## 5 · Arrancar en red (multi-proceso, iter-19 T3)

El binario `moev-proc` levanta el pipeline por roles sobre TCP real (mismo
host o LAN; `--bind`/`--relay` con IP:puerto):

```bash
moev-proc relay     --bind 127.0.0.1:7331 &
moev-proc committee --relay 127.0.0.1:7331 &
moev-proc prefill   --relay 127.0.0.1:7331 --model tiny &
moev-proc client    --relay 127.0.0.1:7331 --prompt "test"
```

El relay emite attestation e2e; los receipts firmados en un proceso se
verifican en otro (verificado: `PIPELINE_OK` 8/8 runs —
evidence/T3-red-multiproceso.log). El comité exige `threads=1`, decode greedy
y semilla fija para que la verificación sea bit a bit (ADR-013).

## 6 · Unirse a la red y aportar cómputo

- Un nodo aporta sesiones `bench` (prefill/decode del modelo de su perfil)
  registradas en un `moevlog` firmado; el comité verifica los receipts y el
  saldo CU acredita la aportación:

```bash
cargo run -p moev-node -- saldo --data-dir ./datos-nodo
```

- Honestidad del nodo: misma herramienta pineada, misma semilla, `threads=1`
  en verificación. El nodo NO necesita confiar en quien pide el cómputo: la
  verificación es por receipts, no por identidad.

## 7 · Perfil `high` en hardware real (16+ GB — referencia externa)

1. `bash bootstrap.sh --model high --dry-run` y revisar el plan: el pin IQ2_S
   figura como `PENDIENTE_VERIFICAR` hasta que exista fuente GGUF con sha256
   verificable (los repos `-GGUF` consultados devuelven 401 anónimamente).
2. El runtime del perfil es el fork `llama.cpp (qwen4exp)` con `--n-cpu-moe`
   (offload de expertos MoE a CPU) según el spec del proyecto; el upstream
   b11556+ no carga `qwen4_moe` todavía (referencia externa).
3. Nadie ha ejecutado aún este perfil; si lo haces, documenta el resultado en
   `evidence/` siguiendo la regla del proyecto: sin log no se afirma.

## 7bis · Placement real con `moev placement` + `llama-server` CUDA (`iter-81`)

1. Plan: `moev placement --model RUTA.gguf --id MODELO --vram-gib 24 --ram-gib 32
   --reserve-mib 1024 --ctx 8192` (repite `--model` si hay shards; suma la VRAM de
   todas las GPUs en `--vram-gib`). Copia la línea `llama-server ...` que imprime y
   añade `--host 127.0.0.1 --port PUERTO_LIBRE`.
2. Arranca un `llama-server` con CUDA (comprueba `--list-devices` → CUDA0/CUDA1). En
   esta máquina funciona el backend LM Studio 2.89.0
   `llama.cpp-win-x86_64-nvidia-cuda13-avx2-2.89.0` con
   `vendor/win-llama-cuda13-vendor-v1` en `PATH`; el pin `7de1119` es CPU-only.
   Para una sola GPU usa `CUDA_VISIBLE_DEVICES=0` (presupuesto 12 GiB).
3. Mide: `python scripts/measure_placement_llamaserver.py --url http://127.0.0.1:18099`
   y compara `nvidia-smi --query-gpu=index,memory.used --format=csv` y
   `Get-Process llama-server | Select WorkingSet64,PrivateMemorySize64` con
   `vram_planned_mib`/`ram_planned_mib`.
4. Límites: el plan es cota de bytes (no modela CPU, RAM de host ni baseline de GPU);
   con expertos en CPU (`-ncmoe`) espera menos tok/s (medido: 5,05 vs 63,2 tok/s);
   añade margen de RAM al presupuesto. Qwen4-35B requiere la tabla 2/2 (`--ple`; ver §7ter).

## 7ter · Modelo de coste del planner (G1–G5) y Qwen4 con `--ple` (`iter-82`/`iter-83`)

1. `moev placement` acepta `--prompt-tokens N` (default 512) y añade al informe:
   `ttft_ms`, `bottleneck` (`gpu_compute` o `ram_bandwidth`), `gpu_compute_ms`,
   `ram_experts_ms`, `vram_with_baseline_mib`, `ram_with_overhead_mib`, `kv_total_mib`,
   `fits_vram_with_baseline`, `fits_ram_with_overhead` y `cost_profile`. El perfil se
   elige por arquitectura: `qwen4*` → `qwen4_iter82` (GPU 4,786 TFLOP/s, RAM efectiva
   13 517 MB/s); el resto → `iter81` (10,110 TFLOP/s, 40 323 MB/s). En otro hardware las
   tasas cambian; un perfil con campos no exactos se informa como `custom`.
2. `--prompt-tokens` debe ser el tamaño real del prefill: con 2081 tokens, Qwen3-30B-A3B
   en 12 GiB (20/48 capas en CPU) predice `ttft_ms=23591` y en 24 GiB `1252`.
3. Para Qwen4-35B-A3B, pasa la tabla n-gram como segundo shard:
   `moev placement --model Q4-...-00001-of-00002.gguf --ple Q4-...-ngram-Q8_0.gguf --id qwen4-35b-a3b
   --vram-gib 24 --ram-gib 128 --reserve-mib 1024 --ctx 8192 --prompt-tokens 2081`.
   La CLI lee la cabecera de `--ple`; sin ella el split 2/2 falla cerrado con
   `IncompleteSplit` (antes daba `MissingPleTable` por un fallo de lectura de `i32`).
   Lanza el servidor con la línea `llama-server ...` impresa (incluye `--ple`,
   `--lazy-mode on`, `-ot per_layer_token_embd=CPU`).
4. Medido en real con Qwen4-35B-A3B Q3_K_XL + ngram-Q8_0 (`evidence/iter82-qwen4-real.log`):
   24 GiB (2 GPU) → TTFT 2 943,7 ms (perfil `iter81`: 1 394 ms, ×2,11), VRAM total 19 060 vs
   19 047 MiB, RAM privada 19 565 vs 20 811 MiB; 12 GiB (`n_cpu_moe=17`) → TTFT 28 643,4 ms
   (perfil `iter81`: 9 602 ms, ×2,98), VRAM 12 310 vs 13 625 MiB (el plan marcó `fits=false` y
   aun así cupo). Con el perfil calibrado `qwen4_iter82` (`iter-83`) la predicción es
   2 944 ms a 24 GiB (+0,011 %) y 28 644 ms a 12 GiB (+0,002 %); ver
   `evidence/iter83-qwen4-calibration.log`. `cost_profile=qwen4_iter82` aparece en la CLI.
5. Límites: el perfil de RAM es una tasa efectiva; en Qwen4 12 GiB (13 517 MB/s) agrupa
   CPU+RAM: el tráfico ingenuo 387 GB sobrecuenta 65× los 5,95 GB de una pasada física y la
   cota CPU de 17/41 capas es ~204 GFLOP/s efectivos. El benchmark sintético da
   22,6–27,5 GB/s; G3 (mmap) es cota conservadora en planes con expertos en CPU; `PLAN1` no
   modela la SSD de la tabla PLE (pesimista 1,16–4,33 s con caché fría a 2081 tokens),
   capas híbridas, fallback CPU de conv, splits multi-GPU ni decode. Mantén la tabla PLE en
   RAM si cabe (`--lazy-mode off`) o mide caché caliente antes de prometer TTFT.

## 8 · Guía histórica iter-14 (release candidate) — sigue vigente donde aplica

- Build de release reproducible: dos builds con el mismo toolchain/Cargo.lock
  producen el mismo hash (evidence/rc-iter14.log); el binario firmado y su
  SBOM viven junto al hash.
- Stages de autonomía del robot MAPE-K del spec §8: stage 1 observe-only,
  stage 2 guarded (acciones peligrosas guardadas hasta revisión, RB-2),
  stage 3 autónomo (reparaciones rutinarias); subir de stage solo tras ≥1 h
  observe-only sin falsos positivos (evidence/robot-observe-1h-real.log).
- Actualización/rollback: `update_healthcheck_result` con breaker (3 fallos
  → `EscalateTicket`, ventana 3600 s, RB-3); `RevertUpdate` en stage 3;
  ledger con hash-chain (corrupción → RB-4).
- Diagnóstico: egreso kernel+relay de UNA sola fuente (D-28), token Ed25519
  por conexión al relay, attestación ASN dual-source con consenso (D-27,
  discrepancia → `AsnUncertain`), receipts verificables con
  `verify_with_signatures` + `anchor.verify` (truncado → rechazo, ISS-1).
