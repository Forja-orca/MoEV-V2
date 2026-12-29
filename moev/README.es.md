> **Proyecto sin mantenimiento (29-12-2026), en fase alfa.** Lo que de verdad funciona y lo medido está en el [README principal](../README.md); lo de abajo es historial.

[English](README.md) · **Español**

# MoEV — motor de inferencia MoE distribuida con verificación criptográfica

![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg) ![Rust](https://img.shields.io/badge/rust-1.100.1-orange.svg) ![Tests](https://img.shields.io/badge/tests-workspace%20green-brightgreen.svg) ![Status](https://img.shields.io/badge/status-iter--95-brightgreen.svg)

![MoEV — motor de inferencia MoE distribuida con verificación criptográfica](docs/moev-banner-latency.jpg)

MoEV es un motor de inferencia distribuida para modelos Mixture-of-Experts
(MoE) con verificación criptográfica del trabajo: cada etapa de inferencia
produce receipts firmados con Ed25519 y enlaces Merkle/BLAKE3 que un comité
local verifica antes de liquidar crédito (CU, unidades enteras). El núcleo
es Rust portable con determinismo bit a bit dentro de la misma clase de
hardware/backend (`CPU↔CPU` o `GPU↔GPU`; `x86_64` vs `aarch64` verificado
para el núcleo entero/Int8; `CPU↔CUDA sm_75` diverge según `iter-57e` /
`ADR-024 §5`): `#![forbid(unsafe_code)]` en moev-core, todo `unsafe` confinado
a moev-ffi y cuantización Int8 de escala declarada.

## La latencia de red no es un muro: se amortiza

Distribuir un modelo entre máquinas no implica pagar el RTT de red en cada
token. MoEV combina tres mecanismos, formalizados en
[docs/MATH_ONPATH.md](docs/MATH_ONPATH.md):

```text
T_token = ((K − 1)·RTT + T_comp + T_proto) / b
```

1. **El prefill amortiza el RTT.** Para un prompt de 131k tokens más 500 de
   decode en un MoE de ~3B activos, el prefill son ≈ 2·3·10⁹·131.072 ≈
   **786 TFLOP** frente a ≈ **3 TFLOP** del decode: ~262× más cómputo
   (99,6 % frente a 0,4 %). Está limitado por cómputo (≈ 196 s a 4 TFLOP/s
   agregados) y se divide en chunks sin estado (32 × 4.096), de modo que el
   RTT se paga por chunk: 32 × 10 ms ≈ 0,32 s, ~0,16 % de ese TTFT.
   `moev-prefill::multicall` está cableado al gateway desde iter-79.
2. **El decode especulativo divide el RTT entre `b`.** Con `b = 1 + k·α`
   (k = 4, α = 0,7 → b = 3,8) el comité verifica varios tokens por ronda.
3. **`K` se deriva, no es arbitrario.** Lo acota por abajo la memoria
   (`K ≥ ⌈W / (0,7·V_u)⌉`) y por arriba el presupuesto de latencia; el comité
   se mantiene corto.

| Escenario (cota de diseño) | Latencia por token |
| --- | --- |
| MoE-20B, K = 10, RTT = 20 ms, b = 3,8 | 51,3 ms |
| MoE-20B, K = 10, RTT = 100 ms, b = 3,8 | 240,8 ms |
| MoE-8B, K = 4, RTT = 100 ms (degradado) | 81,0 ms GPU / 455,9 ms CPU 1 hilo |
| Pipeline denso, 64 etapas, RTT = 20 ms, b = 1 | 1.260 ms |

Los límites físicos siguen ahí: RTT > 0, `K ≥ 1` por memoria y
`b ≤ 1 + k·α`. Un pipeline denso de cientos de etapas sigue siendo inviable;
MoEV lo evita por diseño.

> **Cotas de diseño, no mediciones.** La tabla usa α = 0,7 (S-6). Lo medido
> hoy es `INFORME-B9` con `b = 1`: 8,65–10,63 tok/s, K = 2, 100BASE-TX. El
> decode especulativo multi-host (`b = 3,8`) y el prefill por chunks sobre
> QUIC TLS 1.3 tienen librería y diseño, pero aún les falta medición real.
> El TTFT de prefill en contextos largos es de minutos, no de milisegundos:
> la ganancia es que la red no se suma, no que sea interactivo.

## ¿Qué es y qué NO es?

**Es**: un motor de inferencia MoE donde el trabajo de cada nodo se verifica
con receipts firmados (Ed25519 + Merkle/BLAKE3), un comité local los valida
antes de liquidar crédito entero (CU), la coordinación entre nodos usa
consenso HotStuff BFT (**HotStuff-2 two-chain por defecto desde `iter-53` según
`ADR-021`**; **one-chain según `ADR-020`** solo como opt-in explícito vía
`HotStuffState::new_one_chain` — **no es BFT completo bajo partición**) con checkpoints y view-change, la carga se reparte con
rotación fractal (ADR-019) y el descubrimiento de nodos usa una DHT con
admisión.

**NO es**: un orquestador de GPU tipo DeepSpeed o vLLM. MoEV opera en la
capa de confianza, verificación e incentivos; el cómputo real dentro de cada
nodo puede ser llama.cpp, vLLM, DeepSpeed o cualquier otro motor. MoEV
verifica qué trabajo se hizo y quién lo hizo, no cómo se implementa
internamente.

## Arquitectura: 11 crates

| Crate | Papel |
| --- | --- |
| `moev-core` | Núcleo portable: Merkle, receipts Int8, comité, crédito (CU), ledger `.moevlog`, rotación de carga make-before-break |
| `moev-prefill` | Motor y modelos de prefill: `chunk`, `adaptive` (`MUT-L2`), `placement` (`PLAN1`), `multicall` (`MCP`), `overlap` (`MUT-L4`), ejecutor TCP Ring-Attention |
| `moev-ffi` | Enlace a llama.cpp PINADO (feature `llama`; sin ella compila y degrada con honestidad) |
| `moev-node` | Nodo ejecutor (binario `moev` con `selftest`) |
| `moev-net` | Transporte y handoff entre clusters (`moev-handoff`) |
| `moev-consensus` | Consenso HotStuff con checkpoints y view-change |
| `moev-dht` | DHT de descubrimiento con admisión |
| `moev-agent` | Acciones del agente y canonicidad de receipts |
| `moev-relay` | Relay de sesión |
| `moev-gateway` | Gateway compatible con OpenAI: auth Bearer, `MOEVLOG2` Ed25519+Merkle+`.sl.hwm`, `DELA1`/`COLW1`, quórum de slash configurable (`MUT-E10`), streaming SSE, proxy a llama-server |
| `moev-desktop` | App de escritorio egui: dashboard, view-models de cuota/seguridad/conexiones, modal de clave de un solo uso |

La rotación fractal de carga (ADR-019) vive en `crates/moev-core/src/rotation/`:
justicia DRR por aporte (cota `|S_i/w_i − S_j/w_j| ≤ 2q`, independiente de
N), asignación power-of-two-choices (carga máx ∝ ln ln n / ln d + O(1)),
dedup `(epoch, seq)` idempotente del handoff make-before-break y erasure
coding Reed–Solomon Cauchy sobre GF(2⁸) (RS(20,12) sobrevive 8 pérdidas;
RS(30,10) sobrevive 20 pérdidas desde iter-42).
Desde iter-35 rige la barrera D1b: `MbbPlan::validate()` exige además
sostenimiento post-cierre μ_B ≥ λ, con error dedicado
`MbbError::SostenimientoInsuficiente`.

## Inicio rápido

```bash
# plan completo sin descargar nada (verifica RAM/disco del perfil)
bash bootstrap.sh --dry-run

# toolchain + modelo pineados (perfil tiny)
bash bootstrap.sh --model tiny

# selftest del nodo
cargo run --release --locked --bin moev -- selftest --data-dir /tmp/moev --k 4

# tests del núcleo
cargo test --locked -p moev-core
```

`bootstrap.sh` es idempotente y determinista: verifica cada artefacto por
sha256/commit contra `pins/` (Rust 1.100.1, cosign 2.4.1, llama.cpp,
qemu-xtensa, modelo GGUF) y falla sin descargar nada si un pin no cuadra.

## Estado de verificación honesto

Este proyecto declara explícitamente qué está verificado y qué no.

**Verificado (iter-42)**:

- Suite completa de los 11 crates en verde en perfil `ci-debug` sobre
  Windows MSVC con Rust 1.100.1 (`evidence/iter42-fmt-clippy-cidebug.log`),
  incluidos los nuevos tests de liveness/ancestros de consenso y RS(30,10).
- `cargo fmt --check` limpio; `cargo clippy --workspace --all-targets` limpio
  con `-D warnings -W clippy::pedantic -W clippy::nursery`
  (`evidence/iter42-clippy-rerun.log`).
- Test FFI real contra llama.cpp (commit pineado `7de1119fa`,
  Qwen2.5-0.5B-Instruct Q2_K, Windows MSVC, threads=1): dos cargas
  independientes reproducen receipts y decode greedy bit a bit
  (`evidence/iter42-real-llama-win.log`).
- Canonicidad de receipts entre x86_64 y aarch64 (Q5, bajo qemu en CI).
- CI (`.github/workflows/ci-raiz.yml`): formato, clippy, tests del workspace
  y cadena de suministro (`cargo audit`).
- **iter-43**: `olmoe-7b` Q4_K_M fijado por SHA-256 (`pins/OLMOE_MODEL_HASH.txt`)
  y servido de verdad por `llama-server` (pin `7de1119fa`) detrás del binario
  standalone `moev-gateway` en loopback: 401 sin key / 200 con key, descuento
  real de cuota `session-log` (19 mCU), SSE que cierra con `[DONE]`, 24,63
  tok/s de eval en CPU (`evidence/iter43-olmoe-gateway-real.log`, hash en
  `pins/OLMOE_GATEWAY_PROOF.sha256`; script `scripts/smoke-olmoe-gateway.sh`).
  Solo una máquina; el backend F1 aplana los prompts (aún sin chat template).
- **iter-44**: chat template (F3) implementado en `moev-gateway`
  (`chat_template = "olmo"`: plantilla OLMo Instruct nativa del gateway, idéntica
  byte a byte a `/apply-template` de llama-server; además modos `llama-server` y
  `flatten` de diagnóstico). El GGUF usado en iter-43 resultó ser el modelo BASE;
  ahora se fija el GGUF Instruct oficial `olmoe-1b-7b-0924-instruct-q4_k_m.gguf`
  (`pins/OLMOE_INSTRUCT_MODEL_HASH.txt`, SHA-256 `8c310f14…c32f3f`) y se sirve de
  verdad tras el gateway en loopback: respuestas instruct (34 tokens, 2,17 s,
  13 mCU descontados), SSE que cierra con `[DONE]`, multi-turno «4»
  (`evidence/iter44-olmoe-instruct-chat-template-real.log`, hash en
  `pins/OLMOE_INSTRUCT_GATEWAY_PROOF.sha256`). Solo una máquina.
- **iter-45**: los otros dos modelos MoE principales ya se sirven de verdad tras
  `moev-gateway` con `chat_template = "llama-server"` (dos plantillas GGUF
  distintas, `/apply-template`):
  - `gpt-oss-20b` MXFP4 (12.109.565.632 B, SHA-256 `65d06d31…cde53ab`, fijado en
    `pins/GPTOSS_MODEL_HASH.txt`; original en `D:/Models` en solo lectura,
    `gguf_original_unchanged=1`). Plantilla Harmony más `chat_output = "harmony"`
    (F3b): el gateway oculta el canal `analysis` y entrega solo `final`;
    `reasoning_effort = "low"` va en `chat_template_kwargs`. Respuesta no-stream
    «Four» (16 tokens de completion reales, con razonamiento, 6,48 s, 16 mCU
    descontados, eval 4,77–6,01 tok/s CPU), SSE `Red, blue, and yellow.` que
    cierra con `[DONE]`, multi-turno «Four.» (`evidence/iter45-gptoss-20b-real.log`,
    hash en `pins/GPTOSS_GATEWAY_PROOF.sha256`).
  - `qwen3-30b-a3b` Q4_K_M (18.556.685.824 B, SHA-256 `0d003f66…1aa8f5` = LFS oid
    de HF, fijado en `pins/QWEN3_30B_A3B_MODEL_HASH.txt`; descargado a
    `D:/moev-prueba-20261213/models/` porque `D:/Models` no tenía un GGUF
    completo de Qwen3-30B-A3B). Plantilla ChatML más
    `chat_template_kwargs.enable_thinking = false`. Respuesta no-stream «Four»
    (2 tokens, 2,46 s, 2 mCU descontados), SSE `Red, Blue, Yellow.` que cierra
    con `[DONE]`, multi-turno «4» (`evidence/iter45-qwen3-30b-a3b-real.log`, hash
    en `pins/QWEN3_GATEWAY_PROOF.sha256`).
  Ambos con 401 sin key / 200 con key, ledger `session-log` persistente y
  `key_leak_check=0`. Solo una máquina (loopback); en iter-45 la cuota en
  streaming se estimaba (~4 B/token por chunk) y en iter-46 se concilia con el
  `tokens_predicted` real.
- **iter-46**:
  - **Prueba real de reparto por capas con 2 workers `llama.cpp` `GGML_RPC=ON`**
    (`olmoe-7b` Instruct Q4_K_M, `scripts/smoke-rpc-cluster.sh`,
    `config/gateway.olmoe-rpc.toml`): 2 procesos `ggml-rpc-server` en loopback
    TCP + `llama-server --rpc --split-mode layer -ngl 99 -lv 4` + `moev-gateway`
    (`iter-46-rpc-stream-usage`). **17/17 capas** descargadas a RPC
    (`RPC0[127.0.0.1:50052]`: 2.165,91 MiB modelo / 72 MiB KV / 116,12 MiB
    compute, PM 2.382,5 MB, CPU 20,06 s; `RPC0[127.0.0.1:50053]`: 1.795,45 MiB
    modelo / 56 MiB KV / 80,10 MiB compute, PM 1.958,7 MB, CPU 17,16 s;
    coordinador PM 134,9 MB, CPU 7,62 s; `graph: nodes = 937, splits = 3`).
    Auth 401/200, no-stream instruct (48 tokens, 19 mCU, eval 16,71 tok/s),
    multi-turno «4», SSE con `[DONE]` (2.538 B), ledger 391 B,
    `sk_moev_occurrences=0` (`evidence/iter46-olmoe-rpc-distributed-real.log`,
    `pins/OLMOE_RPC_PROOF.sha256`).
  - **Endurecimiento de cuota streaming y Harmony** (`moev-gateway`): cobro
    acumulado por bytes visibles (evita sobrecobro 4× en chunks de 1 byte) +
    conciliación exacta con `StreamChunk::Usage` (`tokens_predicted` real de
    llama-server, cierra infra-facturación de razonamiento oculto en Harmony);
    límites `MAX_CHANNEL_NAME_LEN = 128` y `<|` literal (`MAX_MARKER_LEN = 32`)
    en `harmony.rs`.
  - **Corrección de seguridad en consenso** (`moev-consensus`): extracción de
    `verify_qc` y aplicación obligatoria en `on_qc`, `insert_block_from_peer` y
    `apply_view_change` (rechaza `ViewChange.high_qc` fabricado antes de mutar
    `self.view`; exige `v.height == qc.height` en `on_qc`). 2 tests adversariales
    nuevos (`apply_view_change_rechaza_high_qc_fabricado`,
    `on_qc_rechaza_voto_de_otra_altura`).
  - **Scripts y docs**: `smoke-moe-gateway.sh` envía `chat_template_kwargs` en
    el probe `/apply-template` (solo verificado con `bash -n`);
    `cluster_llama_rpc.py` actualizado `rpc-server` → `ggml-rpc-server`;
    `docs/OPEN_MOE_MODELS.md` reconciliado.
- **iter-47**:
  - **Prueba real de 12,11 GB `gpt-oss-20b` en 2 workers `GGML_RPC=ON`**
    (original en solo lectura, `gguf_original_unchanged=1`): **25/25 capas**
    descargadas (`5.613,03 MiB` + `5.336,32 MiB`), `reasoning_effort=low`
    verificado en `/apply-template`, Harmony sin fugas de `<|channel|>`,
    eval `5,83–6,62 tok/s`, SSE `[DONE]`
    (`evidence/iter47-gptoss-20b-rpc-distributed-real.log`,
    `pins/GPTOSS_RPC_PROOF.sha256`).
  - **Kit LAN/WAN RPC y simulador**: `scripts/cluster_llama_rpc.py` mejorado,
    `scripts/join-rpc-worker.{sh,ps1}` *fail-closed*,
    `scripts/simulate_rpc_network.py` (`RPC_NET_SIM_ASSERT_PASS`) y
    `docs/LAN_WAN_RPC_GUIDE.md`.
  - **Receipts firmados Merkle por token** (`moev-gateway`): Ed25519 sobre raíz
    Merkle BLAKE3 (`moev_core::merkle::root_from_leaf_hashes`) en
    `/v1/chat/completions`, chunk final SSE y `/message`, consulta en
    `GET /v1/receipts/{id}` y persistencia en `.moevlog` (`kind = 0`).
  - **Ejecutor real Ring-Attention TCP** (`moev-prefill::executor`): softmax en
    línea exacto sobre anillos TCP loopback + compresión `Int8` + planificador
    PRP `PrimaSchedulePlan`.
  - **HotStuff-2 two-chain** (`moev-consensus`): `CommitRule::TwoChain` /
    `HotStuffState::new_hotstuff2` (`docs/ADR-021-hotstuff2-two-chain.md`).
  - **Attestación hardware y BGP/ASN** (`moev-dht`): `HardwareFingerprint`,
    `HardwareAttestation`, `HardwareQuoteVerifier`, parser/lookup
    `whois.cymru.com:43` y `RoutingTable::insert_attested`.
  - **Harness soak y soak real corto**: `scripts/soak_cluster.py` (60 s RPC +
    receipts: `15/15` OK, `15/15` receipts verificados, `moev-gateway` `4,2 MB`
    PM, `full_24h_completed: false` en
    `evidence/iter47-soak-short-real.jsonl`).
  - **Revisión visual y mejoras de `moev-desktop`**: captura real analizada;
    modal centrado con fondo atenuado, tarjeta para la API key, barra lateral
    más ancha y mejor espaciado en `Grid`.
  - **Investigación HF**: licencias y arquitecturas verificadas para
    `Qwen/Qwen4-35B-A3B` (`apache-2.0`), `Qwen/Qwen3.8-Flash-Next` y
    `mistralai/NemoChonk-{Nano,Flash}` en `docs/OPEN_MOE_MODELS.md`.
- **iter-48** ([`docs/AUDIT_ITER48.md`](docs/AUDIT_ITER48.md), `evidence/iter48-workspace-gates.log`):
  - **Endurecimiento de producción (M1–M10)**: drenado de cola Harmony en
    `is_stop` y reinicio FSM; rotación atómica upsert-antes-de-revocar en
    `AuthService::rotate()`; guarda `hl == 0` en `Ewma::decaer`; rechazo de
    cabeceras truncadas + tabla CRC-32 de Sarwate (1988) y doc alineada con
    Ed25519/BLAKE3; `ureq::Agent` keep-alive, `cache_prompt`, `stop`/`seed`,
    `tokens_evaluated` exacto, `stream_options.include_usage` (`StreamFooter`),
    secuencia monotónica `next_seq` en `ReceiptSigner` y alias
    `OLMoE-1B-7B-0924-Instruct`; Sliding Window Counter de Cloudflare
    (`Instant`); `SlidingReplayWindow` RFC 6479 en `moev-relay`; arreglo 1000×
    de RTT en `moev bench` (`p50=50,64 ms` con `rtt=50 ms`); keychain aislado en
    `moev-desktop`; `ci-raiz.yml` con `rust-cache@v2`, `ci-debug`, física,
    simulador RPC y verificación de 6 pins (`67` suites, `278` passed, `0`
    failed, `2` ignored; release core `43` suites, `220` passed, `0` failed;
    `PINS_OK=6/6`).
- **iter-49** (`6293c40`, `docs/historial/LEDGER-iter49-entrada-20261222.md`):
  binding `node_id == blake3(vk)` en DHT, `closest_to` por XOR al target,
  frescura bilateral de attestaciones, `checkpoint_due` real +
  `prune_committed`, rechazo de líder foráneo, holds atómicos
  `reserve`/`settle`/`release`, `receipt_key_path` persistente + recuperación
  del ledger, `KeyId` de 64 bits, `SessionLog::open_recover` y prueba aislada
  OLMoE-1B (`pins/ITER49_OLMOE_GATEWAY_PROOF.sha256`).
- **iter-50** ([`docs/AUDIT_ITER50.md`](docs/AUDIT_ITER50.md), `evidence/iter50-workspace-gates.log`):
  corregido sobrecobro real **+37,5 % en SSE** (`44` est vs `32` tokens reales
  en OLMoE-1B → `12 mCU`, `evidence/iter50-olmoe-gateway-real.log`,
  `pins/ITER50_OLMOE_EXACT_BILLING_PROOF.sha256`), `HoldGuard` RAII + IDs SSE
  únicos, `timeout_read` idle timeout en `stream()`, aritmética checked y
  `try_accumulate` en `moev-prefill::executor`, tope `64 KiB` WHOIS +
  `AsnLookupCache` + `insert_lru` Kademlia LRS en `moev-dht`, `ParseFailKind`
  single-pass en `moev-core::storage`, **8/8 pins** en `ci-raiz.yml`
  (`ubuntu-24.04`) y respuestas exactas **Q1–Q6** (`69` suites, `295` passed,
  `0` failed, `2` ignored; release core `41` suites, `229` passed, `0` failed).
- **iter-51** ([`docs/AUDIT_ITER51.md`](docs/AUDIT_ITER51.md), `evidence/iter51-workspace-gates.log`):
  cerrado el **hueco Q2 de CI** — el job `linux-aarch64` (selftest de `moev` musl
  estático bajo `qemu-aarch64-static` + comparación de canonicidad `Q5_RECEIPT_FINAL`
  x86_64 vs aarch64; **NO ejecuta la suite completa de tests en aarch64**) vive ya
  en `.github/workflows/ci-raiz.yml` de la raíz; corregida
  la fragilidad de `pentest_relay` en Windows (`accept_with_limit_idle` + cierre
  pasivo del cliente; 4 corridas seguidas ci-debug/release con `conectadas=10000
  fallos=0 aceptadas=64 rechazadas=9936`); config estricta
  (`#[serde(deny_unknown_fields)]`: `quota_initial_milli` plano o un typo en `[quota]`
  ya no arrancan); restaurado el timeout global en `complete()` (`stream()` mantiene
  `timeout_read` por lectura); rechazo de `max_tokens = 0` y de `prompt` > 1 MiB en
  `/message`; el smoke registra el receipt SSE. Evidencia:
  `evidence/iter51-olmoe-gateway-real.log` (`pins/ITER51_OLMOE_GATEWAY_PROOF.sha256`,
  `sse_receipt_token_count: 32`, `sse_receipt_cu_used_milli: 12`),
  `evidence/iter51-gateway-hardening-real.log`,
  `evidence/iter51-pentest-relay-timewait.log`; **69 suites, 300 passed, 0 failed,
  2 ignored** ci-debug y **45 suites, 242 passed, 0 failed** release core, **10/10 pins**;
  run CI real [`51129064331`](https://github.com/Forja-orca/MoEV-V2/actions/runs/51129064331)
  en verde (`linux-aarch64` Q5 `e0c7131d…0c86` idéntico en x86_64 y aarch64, `SELFTEST OK`).
- **iter-52** ([`docs/AUDIT_ITER52.md`](docs/AUDIT_ITER52.md), `evidence/iter52-workspace-gates.log`):
  cerrados **P1–P4 y `F-51-07`** — archivado y eliminado el workflow duplicado
  `moev/.github/workflows/ci.yml` (`docs/historial/ci-legacy-moev-subdir.yml.txt`);
  aclarado el alcance de `linux-aarch64` (solo selftest + Q5); implementados
  `OpenAiJson<T>` (errores JSON OpenAI en `400`/`413`/`415`/`422`) +
  `DefaultBodyLimit::max(2 MiB)` (RFC 9110 `413` / OWASP API4:2023); añadidos
  `RoutingTable::evict_and_promote` e `insert_admitted_lru` en `moev-dht`;
  sustituida `docs/moev-banner-latency.jpg` por portada fotográfica científica de banco
  óptico (`1344×756`, sin texto). **69 suites, 304 passed, 0 failed, 2 ignored**
  ci-debug; **45 suites, 246 passed, 0 failed** release core; **11/11 pins** en
  `ci-raiz.yml`; smoke HTTP real `evidence/iter52-gateway-hardening-real.log`
  (`pins/ITER52_GATEWAY_HARDENING_PROOF.sha256`).
- **iter-53** ([`docs/AUDIT_ITER53.md`](docs/AUDIT_ITER53.md), `evidence/iter53-workspace-gates.log`):
  **H-01** (`CommitRule::TwoChain`, HotStuff-2 `ADR-021`, promovido a valor por
  defecto en `CommitRule::default()` y `HotStuffState::new`; `OneChain` `ADR-020`
  queda como opt-in explícito `new_one_chain`, advertido como no-BFT-completo
  bajo partición), **H-02** (tests release de `moev-core` y `moev-consensus`
  bajo `qemu-aarch64-static` añadidos a `linux-aarch64`), **H-06** (jobs
  `windows-msvc` y `miri` añadidos a `.github/workflows/ci-raiz.yml`),
  `enforce_admins: true`, `moev/SECURITY.md` convertido en stub hacia
  `../SECURITY.md` y duplicados `moev/{CONTRIBUTING,CODE_OF_CONDUCT}.md`
  eliminados. Run CI
  [`51158844841`](https://github.com/Forja-orca/MoEV-V2/actions/runs/51158844841)
  **5/5 `success`**; gates locales: **69 suites, 305 passed, 0 failed, 2
  ignored** ci-debug; **45 suites, 247 passed, 0 failed** release core; **11/11
  pins**.
- **iter-54a** ([`docs/AUDIT_ITER54A.md`](docs/AUDIT_ITER54A.md), PR [#8](https://github.com/Forja-orca/MoEV-V2/pull/8) `830ec6c`):
  5 fixes P1 críticos (`receipts.rs` `getrandom` fail-closed, `canonical_bytes`
  con prefijos de longitud, `verify_strict`, `rcpt-<hex>`; `merkle.rs` RFC 6962
  §2.1 `0x00`/`0x01` + `n_leaves`; `moev-consensus` `FUTURE_VIEW_WINDOW = 50` +
  cota en `on_vote`; `routes.rs` mínimo `1 mCU` en `billable_milli` + `429`;
  `storage.rs` frame único atómico + rollback). Run CI
  [`51166302276`](https://github.com/Forja-orca/MoEV-V2/actions/runs/51166302276)
  **5/5 `success`**; **12/12 pins** (`pins/ITER54A_OLMOE_GATEWAY_PROOF.sha256`).
- **iter-54b** ([`docs/AUDIT_ITER54B.md`](docs/AUDIT_ITER54B.md), PR [#9](https://github.com/Forja-orca/MoEV-V2/pull/9) `e8fb836`):
  `GATEWAY_VERSION = "iter-54b-hardened"`, `auth_mw` antes de `OpenAiJson`,
  semáforo de *stream* antes de `reserve()` (cierra fuga de *hold* en `503`),
  `HoldGuard` inmediato, `spawn_blocking`, Harmony `at_boundary` + `rfind("<|")`,
  errores JSON HTTP `200` + `data:` sin espacio + fallback `H-03` sobre bytes
  crudos, `AuthService::mutate_lock`, `moev-desktop` keygen único + limpieza de
  heap + backdrop bloqueante, y allowlist explícita de IPs privadas /
  `shlex.quote` / reescritura `--ssh-tunnel` en scripts RPC. Run CI
  [`51173631495`](https://github.com/Forja-orca/MoEV-V2/actions/runs/51173631495)
  **5/5 `success`**, **14/14 pins**.
- **iter-55b (`H-04`)** ([`docs/AUDIT_ITER55B.md`](docs/AUDIT_ITER55B.md), [`docs/TRANSPARENCY.md`](docs/TRANSPARENCY.md), PR [#10](https://github.com/Forja-orca/MoEV-V2/pull/10) `7cfe2f2`):
  log de transparencia append-only RFC 6962 §2.1 (`moev-core::transparency`) +
  endpoints `GET /v1/receipts/{id}/proof` (acepta `?tree_size=N` histórico),
  `GET /v1/transparency/checkpoint` y `GET /v1/transparency/consistency`
  (`auth_mw`, `spawn_blocking`, `OpenAiQuery<T>`). **Volátil en memoria**
  (`log_persisted = false`; persistencia en `iter-56`); los clientes deben fijar
  `pubkey_hex` fuera del JSON y verificar firma, inclusión y STH por separado.
  Run CI [`51180862836`](https://github.com/Forja-orca/MoEV-V2/actions/runs/51180862836)
  **5/5 `success`**, **15/15 pins**.
- **iter-55a** ([`docs/AUDIT_ITER55A.md`](docs/AUDIT_ITER55A.md), PR [#11](https://github.com/Forja-orca/MoEV-V2/pull/11) `295182b`):
  `Retry-After` racional exacto `u128`, `log_capped` **fail-closed (`503`)**,
  `hold_guard` dentro de `spawn_blocking(settle)`, digesto de keychain y URL/modelos
  fail-closed, `moev saldo` fail-closed (`RC=1` ante `.moevlog` corrupto), FSM
  por acción + backoff exponencial + `try_append` + `is_finite()` en
  `moev-agent`, autodetect `python3`/`python` en `join-rpc-worker.sh`, y filtro
  PS por env var + verificación real Ed25519 en `soak_cluster.py`. Run CI
  [`51190085816`](https://github.com/Forja-orca/MoEV-V2/actions/runs/51190085816)
  **5/5 `success`**, **16/16 pins**.
- **iter-56 (`ADR-023`, `iter-56e`, `iter-56d`)** ([`docs/AUDIT_ITER56.md`](docs/AUDIT_ITER56.md), [`docs/ITER56_CLUSTER_EVIDENCE.md`](docs/ITER56_CLUSTER_EVIDENCE.md)):
  `iter-56a` (PR [#12](https://github.com/Forja-orca/MoEV-V2/pull/12) `8a0bb95`),
  `iter-56b` (PR [#13](https://github.com/Forja-orca/MoEV-V2/pull/13) `0ac7454`),
  `iter-56c` (PR [#14](https://github.com/Forja-orca/MoEV-V2/pull/14) `100397f`, CI `51209155472` **5/5 `success`**),
  `iter-56e` (`GATEWAY_VERSION = "iter-56e-hardened"`, PR [#15](https://github.com/Forja-orca/MoEV-V2/pull/15) `6487036`, CI `51212643046` **5/5 `success`**, `FC-06..21` y `FE-03..27`),
  y prueba real *single-node* vs **2 workers RPC loopback** `iter-56d`
  (`evidence/iter56d-rpc-cluster-real.log`, **17/17 pins**,
  `pins/ITER56_CLUSTER_PROOF.sha256`): `gpt-oss-20b` `PM_MB` coord
  `10.120,7→318,1 MB` (`−96,9 %`, `eval 3,71 tok/s`), `qwen3-30b-a3b`
  `13.969,0→271,4 MB` (`−98,1 %`, `eval 5,12 tok/s`, fix Windows MSVC
  `1→16 MiB` `/STACK:16777216`), `6/6` `CLCR1` (`kind=3`) verificados.
- **iter-57 (`ADR-024`, `GpuT4` y `moev-ffi -ngl`)** ([`docs/ADR-024-gpu-hardware-classes.md`](docs/ADR-024-gpu-hardware-classes.md), PR [#19](https://github.com/Forja-orca/MoEV-V2/pull/19) `53daa67`, PR [#20](https://github.com/Forja-orca/MoEV-V2/pull/20) `575435a`, **19/19 pins**):
  calibración real en Colab Pro `NVIDIA Tesla T4` (`OLMoE-1B Q4_K_M`,
  `7de1119fa`): `pp512 = 4.089,81 tok/s`, `tg128 = 196,87 tok/s`,
  `VRAM = 4.421 MiB`; añadida `HardwareClass::GpuT4` (`8,0 RH/h`, `115,20 CU/h`
  brutos / `109,44` netos, paridad `1:1`; `gpu-l4`/`gpu-a100` reservadas sin
  medir). `moev-ffi -ngl 99` descargó `17/17` capas (`3.961,35 MiB`), revelando
  **`EXACT_TOKENS=false` / `EXACT_RECEIPT=false` entre `CPU` y `CUDA sm_75`**
  (`5/8` tokens iguales) — la verificación bit a bit de modelo exige **comités
  homogéneos por clase de hardware/backend** (`ADR-014` enmendada).

- **iter-58–65** (`PR #22–#31`): comités homogéneos por hardware (`LocalCommittee::for_class`), cadena de 8 receipts GPU (`gpu_en_comite.rs`), `ADR-022` HotStuff-2 `SafeNode`+TC, bloqueo IMDS y `/metrics` OpenMetrics, auditoría adaptativa (`SessionLog kind = 4`, `AUDV1`), niveles honestos de privacidad (`ADR-025`, `TierA` fail-closed), prueba física LAN en 2 equipos `B-9` (`docs/INFORME-B9.md`, `94,23/94,51 Mbps`, `moev-handoff` `86,61 ms`), `TOPLOC` + `µCU` + cuota altruista, `#![forbid(unsafe_code)]` en `moev-relay`/`moev-agent`, smoke `iter-65-hardened` (`pin #21`) y `scripts/simulate_untrusted_world.py`.
- **iter-66–69 (`PR-I..PR-L`, actual)**:
  - **`PR-I` (`#32`, `280351f`)**: `R-28` persistencia del log RFC 6962-BLAKE3 (`CTLF1` `kind=5`, `CTSH1` `kind=6`, `<log>.lock`, marca alta externa monotónica `<log>.hwm`), fixes P0 en `moev-core` y workflow keyless Sigstore OIDC + procedencia SLSA (`../.github/workflows/release.yml`).
  - **`PR-J` (`#33`, `cf0cd1e`, CI `51370971437` 6/6)**: `moev daemon` unificado sobre **QUIC TLS 1.3 mTLS** (`quinn 0.11` + `rustls 0.23`, Ed25519 X.509 v3 / PKCS#8 en Rust puro, `PeerTrust::Allowlist`), `HotStuff-2` `sign_new_view()` (`2f+1` antes de avanzar `view`) + `on_proposal_from_leader`, admisión DHT firmada, relay E2E con ventana anti-replay y test E2E de 4 nodos QUIC en loopback.
  - **`PR-K` (`#35`, `6229f92`, CI `51377457160` 6/6, Miri 0 UB)**: `TopLocPolyProof` (`TPLC1`) sobre primo de Mersenne $p = 2^{31}-1$ (`dim = 151.936`), verificador BLS12-381 `drand quicknet` (`drand-verify 0.6`, hidratación `DRND1` `kind=7`; *polling* en vivo a relays aún no cableado en `moev-gateway`), `ShardReceiptV2` (`SHRD2`, `AttestationMode` explícito) en `moev-core` + `moev-rpc-shim`, y `POST /v1/cluster/receipt` (`ShardReceipt` v1).
  - **`PR-L` (`#36`, `897fc1b`, CI `51387072216` 6/6, pin #22)**: migración de `moev-desktop` a **`eframe`/`egui 0.38.1`** (backend OpenGL `glow`, elimina `quick-xml 0.30.0` → **`R-30` cerrado**), `moev-gateway --init`, nueva portada luminosa, READMEs actualizados y smoke `iter-69-final`.
  - **`PR-M..PR-O` (`iter-70`–`iter-72`, pin #23)**: cerrados bypasses P0 de `TOPLOC`, `audit.rs` fail-closed P0, dedup QC / tolerancia `apply_view_change_quorum`, `NaN`/overflow en `moev-prefill`, deadlock de `view-change` en `moev daemon` bajo `f=1`, panic DoS UTF-8 en hex decoders, vínculo `peer_id` mTLS en `DaemonRelay`, X.509 v3 DER y límites QUIC estrictos, SSRF en `drand_relays` + **polling en vivo `drand quicknet`** (ronda mainnet **`35081333`**, hidratación offline `DRND1`), cota de frames vacíos SSE, rutas relativas `data_dir` en escritorio, `soak_cluster.py --resume`, CI SHA-pineada (11/11 crates en release + `moev-core --no-default-features`), sims de 12 dominios y **pin #23** (`evidence/iter72-olmoe-drand-final-smoke-real.log`, `pins/ITER72_OLMOE_DRAND_FINAL_SMOKE_PROOF.sha256`).
  - **`iter-73` / `PR-P`** (PR [#40](https://github.com/Forja-orca/MoEV-V2/pull/40)): **view binding** en `moev-consensus` — `view: u64` en `Vote`, `WireVote`, `vote_bytes` (`MOEV-VOTE-2`) y `qc_digest` (`MOEV-QC-2`); `on_vote` separa buckets por `(height, view, block)` con mapa persistente `voted: height → voter → (last_view, block)` que rechaza doble voto, regresión de vista y equivocación, y permite re-votar el mismo bloque en una vista mayor tras view-change (sin deadlock de liveness); `verify_qc` exige vista homogénea; `ATK5` (`consensus_replayed_view`, `BadSignature` exacto) más `vote_view_binding_impide_replay_y_mezcla_en_qc` y `repropuesta_mismo_bloque_tras_view_change_alcanza_quorum_sin_deadlock`.
  - **`iter-74` / `ADR-026`**: retirada de la «Regla del 1%» (número arbitrario + teatro de Landauer) como concepto operativo; se conservan consentimiento, crédito y salida en **ocioso por defecto + opt-in 0..=100 % + CU sobre lo donado + salida instantánea** (`moev_core::credit::ContributionPolicy`), aviso `DEPRECATED` en `docs/ITER33_INFORME.md` (histórico intacto), nota en `SCALING_SECURITY.md`, `SUPUESTOS.md` `S-44`, poda TTL de `seen_challenges` (`3_600 s`) y simulación de 13 dominios.
  - **`iter-75`**: los cuatro smokes de gateway usan por corrida una config efectiva `$WORK_DIR/gateway-effective.toml` con `volatile_keys = true`, de modo que los smokes nunca escriben en el keychain del operador; verificado con el smoke real OLMoE en loopback `8092/8093` desde una config de entrada sin `volatile_keys` (`SMOKE_OLMOE_GATEWAY_OK`, `sse_receipt_token_count: 32`, `key_leak_check_sk_moev_occurrences=0`, `evidence/iter75-smoke-keychain-isolation.log`).
  - **`iter-76` / `ADR-027`**: roles duales explícitos: `NodeRole` (`inference | auditor | hybrid`) en `moev-gateway` (`role` en TOML + `--role`; un nodo auditor no admite `backend_url`, responde `403 inference_disabled_for_role`, no lista modelos y corre en CPU sin `moev-ffi`); certificado agregado `AuditCertificate` `AUDC1` (`kind = 8`, ≥ 2 auditores distintos `Valid`, `challenge_id` recalculado, Ed25519 estricto) persistido por `POST /v1/audit/certificate`; pago de auditoría `AUDIT_REWARD_MILLE = 100` (10 % del CU auditado por auditor) con tope duro en el fondo de auditoría retenido del 3 % (`recompensa_auditoria_milli`); simulación de 14 dominios (dominio 14) y `docs/ROLES_DUAL.md`. Límites: falta el loop cliente desatendido del auditor y el pago no se liquida automáticamente al cerrar sesión.
  - **`iter-77` / dualidad operativa**: loop desatendido del auditor `moev auditor start --rich-url URL --node-id N` (feature `auditor` de `moev-node`; API key solo por `MOEV_AUDITOR_API_KEY`; `http://` solo loopback) consulta `GET /v1/audit/work` (receipts muestreados `p0 = 20‰` sin `AUDC1`, desafío determinista `challenger_node_id = SAMPLING_CHALLENGER_ID = u64::MAX`, prueba de inclusión RFC 6962), verifica `challenge_id`, firma Ed25519, hash de hoja e inclusión contra el checkpoint firmado, firma `AUDV1` y lo envía; el gateway rico agrega y persiste `AUDC1` al alcanzar `audit_certificate_threshold` con `audit_auditor_pubkeys`. El pago de cada `AUDC1` se liquida una vez por certificado y por receipt con doble entrada `AuditFundLedger` (`bruto = neto + espejo + auditoría`; `retenido = disponible + pagado`; `pagado = Σ saldos`), registro `AUPA1` (`kind = 9`), tope duro en el fondo de auditoría retenido del 3 % con truncamiento y **sin deuda exigible ni garantía**; `/v1/audit/status` publica fondo, pagado y saldos por auditor. `GET /v1/audit/certificate/{receipt_hash}` (auth Bearer) devuelve el `AUDC1` con `ETag` y `Cache-Control: public, max-age=31536000, immutable`. Simulación de 15 dominios (dominio 15). `moev daemon` no tiene `--role` (plano de control del comité); el auditor puro vive en `moev-gateway --role auditor` + `moev auditor start`. Límites: descubrimiento por polling HTTP al gateway rico (sin DHT/push); loop 24 h en máquinas reales y WAN >2 máquinas sin verificar; `AUDC1` y `AUPA1` son dos appends (no una transacción).
  - **`iter-78` / recovery, alcance y beta `MCP`**: recovery idempotente `AUDC1`→`AUPA1` (crash entre los dos appends) al arrancar (`build_router`), en `GET /v1/audit/certificate/{hash}` y en `POST /v1/audit/certificate` duplicado; `cu_used_milli` sale de receipts en memoria o persistidos verificados (`kind = 0`, Ed25519 + `leaf_hash`); libro estricto fail-closed; `/v1/audit/status` añade `audit_payouts_recovered`; sin receipt → pago 0 sin deuda. **Alcance del certificado explícito** (`docs/ROLES_DUAL.md`, addendum `iter-78` de `ADR-027`, `docs/RECEIPTS_VS_LITERATURE.md §6`): `AUDC1` certifica integridad/no repudio del receipt (evidencia técnica para EU AI Act Art. 12), **no** correctness de tokens, `cu_used_milli` (declarado por el rico) ni Art. 14/seguro; umbral default 2 (`2..=64`), recomendado **3-de-5** en producción (riesgo de quórum malo `f=0,2`: 26,3 % vs 5,8 %). **Beta de prefill multi-llamada** `moev-prefill::multicall`: `ChunkClaim` `TOPLOC`, `TraceCommitment` Merkle RFC 6962, selección determinista de chunks, aperturas de inclusión, comparación tolerante, recuento del pool con mayoría estricta y modelo de coste con atención causal/completa (`5×131.072` a 1 TFLOP/s: 78,64 min lineal, 4,61 h causal, 7,91 h completa); probado con Ring-Attention TCP real sobre tensores sintéticos; sin cablear aún a `AUDC1` ni benchmark con pesos reales. Simulación de 16 dominios (dominio 16).
  - **`iter-79` / certificado de correctness cableado (`AUCT1`/`AUCV1`/`AUCC1`/`AUPC1`)**: la beta `MCP` pasa a ser servicio del gateway. `moev-core::correctness` añade veredictos `AUCV1` (`kind = 11`, 162 B) y certificados `AUCC1` (`kind = 10`, ≤ 10.545 B); `moev-gateway` depende de `moev-prefill` y añade trazas `AUCT1` (`kind = 12`, codec estricto, validación de geometría/`TOPLOC`, raíz recalculada por el gateway) y pagos `AUPC1` (`kind = 13`). Endpoints: `POST /v1/audit/correctness/commit` (idempotente por `trace_id`, valida receipt/modelo/ventana 24 h), `GET /v1/audit/correctness/sample/{trace_id}` y `/work` (muestra determinista `select_chunks` servida por el gateway con aperturas RFC 6962; no la elige el rico), `POST /v1/audit/correctness/verdict` (clave registrada, Ed25519 estricta, `overlap_mille ≥ 750` para `Valid`, `chunks_checked == sample_size`, dedup, `Mismatch` no suma) y `GET /v1/audit/correctness/certificate/{trace_id}` (`ETag`, caché inmutable). El umbral default pasa a **3** (`AUDIT_CERT_DEFAULT_THRESHOLD`, configurable 2..=64); correctness exige **mayoría estricta** (`threshold × 2 > claves autorizadas`, con 5 claves `3-de-5`, no `5-de-5`). Pago de correctness: 10 % del CU auditado por verificador `Valid` (`CORRECTNESS_REWARD_MILLE = 100`), mismo fondo del 3 % con tope duro y sin deuda, dedup propio por certificado y receipt, doble entrada extendida, recovery idempotente al arrancar/on-read/replay y nuevos contadores/saldos en `/v1/audit/status`. Tests: `iter79_correctness_e2e_3_de_5_certifica_paga_y_negativos`, `iter79_recovery_aucc1_sin_aupc1_al_reiniciar`, `iter79_correctness_exige_mayoria_estricta` y unit tests de core; simulación de 17 dominios (dominio 17). `scripts/soak_24h.sh` envuelve `soak_cluster.py` con checkpoint, log y manifest (`full_24h`, `checkpoint_sha256`; API key solo por entorno). TEE real diferido a `iter-80` (sin hardware TEE en CI; `ADR-025` prohíbe simular atestación). Límites: `AUCC1` es evidencia **muestral** (no decode/sampling, no chunks no muestreados, no Art. 14/15), el E2E usa activaciones sintéticas (sin benchmark con pesos reales/GPU), colusión `≥ threshold` no detectable y soak de 24 h no ejecutado aquí.
  - **`iter-80` / colocación intra-nodo (`PLAN1`)**: `moev-core::placement` (plan binario estricto, `plan_hash` BLAKE3, firma Ed25519 opcional), `moev-prefill::gguf` (lector de cabecera GGUF sin cargar pesos) y `moev-prefill::placement` (`plan_intranode`, `llama_server_args`); CLI `moev placement`. Falla cerrado ante split incompleto, `Qwen4` sin tabla PLE, modelo denso o KV desconocida. Sección de latencia del README corregida a **786 TFLOP** para prefill de 131k (no GFLOP; ~262× el decode).
  - **`iter-81` / `MUT-L2` b adaptativo + medición real de placement**: `moev-prefill::adaptive` estima online la aceptación `alpha` del borrador (EMA, razón de medias insesgada) y el scheduler usa el bloque exacto de Leviathan `E[b] = Σ α^j`. Veredicto: la fórmula lineal `1+k·α` de la semilla **falla** el criterio del 10 % (error 11,7–54,7 %); Leviathan **pasa** (0,2–2,7 %; 122/128 casos ≤ 10 % en 32 semillas). Ejecución real con `llama-server` CUDA 2.89.0 y Qwen3-30B-A3B Q4_K_M en 2× RTX 3060 12 GiB: plan de 12 GiB (`-ncmoe 20`) → 5,05 tok/s decode, 88 tok/s prefill (TTFT 23,6 s, FAIL frente a 2× la cota de diseño) con VRAM del proceso dentro del plan (−16 %); plan de 24 GiB (`n_cpu_moe=0`) → 63,2 tok/s decode, 1662 tok/s prefill (TTFT 1,25 s, PASS) con delta VRAM 18 880 ≤ 19 072 MiB. La RAM del host (12,8–19,9 GiB privada) queda subestimada por el plan (7,4 GiB / 410 MiB): FAIL. Qwen4-35B (PLE en SSD) seguía sin la parte 2/2 en esa iteración (medido en iter-82).
  - **`iter-82` / modelo de coste del planner (G1–G5) y descarga Qwen4 PLE**: `moev-core::placement::estimate_cost` usa el perfil `iter81_node` (GPU 10,11 TFLOP/s, expertos en RAM 40,323 GB/s efectivos, contexto CUDA 1,5 GiB, baseline GPU 1 354 MiB) y `moev-prefill::cost_inputs`: `TTFT = max(2·params_activos·tokens/GPU, tokens·expertos_activos·bytes_offloaded/expert_count/BW)`; VRAM+baseline (G2), RAM+contexto CUDA+mmap (G1+G3) y KV lineal (G5, ya en `PLAN1`). La CLI `moev placement --prompt-tokens N` lee la cabecera de `--ple` e imprime TTFT, cuello y presupuestos. Reproduce `iter-81`: Plan A 23 591 ms (medido 23 590,9), Plan B 1 252 ms (medido 1 252,3); B VRAM+baseline 20 426 vs 20 209 MiB (+1,1 % PASS), B RAM 19 637 vs 19 901 MiB (−1,3 % PASS); A es conservador (+16,8 % VRAM, +108 % RAM). Qwen4-35B-A3B se midió real con la tabla PLE n-gram (`--ple`, `--lazy-mode on`, 2× RTX 3060, 2081 tokens): 24 GiB dio TTFT 2 943,7 ms vs 1 394 predicho (×2,11), VRAM total 19 060 vs 19 047 MiB (+0,1 %), RAM privada 19 565 vs 20 811 MiB (−6,0 %), decode 6,35–36,97 tok/s; 12 GiB (`n_cpu_moe=17`) dio TTFT 28 643,4 ms vs 9 602 (×2,98), VRAM 12 310 vs 13 625 MiB, RAM WS 16 413 vs 26 489 MiB. Cuello y presupuestos de memoria se sostienen; el TTFT no se transfiere desde Qwen3 (capas híbridas, fallback CPU de conv, splits, PLE perezosa y decode no modelados). Lectura sintética de RAM: 17,11 GB/s (`sum`, 28 hilos), 22,62–27,45 GB/s (`dot`): la tasa efectiva de 40,323 GB/s supone sin reutilización por lote (`S-79`). Corregidos los metadatos GGUF con signo (`split.tensors.count` i32): Qwen4 parte 1/2 falla con `IncompleteSplit` (911/912), no con `MissingPleTable`. Límites: perfil calibrado en esta máquina; sin modelo de ancho de banda de SSD/PLE; la decisión de `PLAN1` no cambia.

  - **`iter-83` / perfil Qwen4 calibrado + voto por vista en consenso**: `CostProfile::qwen4_iter82_node()` (GPU 4 786 mili-TFLOP/s, RAM efectiva 13 517 MB/s) seleccionado por `for_architecture("qwen4*")`; la CLI imprime `cost_profile=...`; `as_str()` devuelve `custom` si no coincide todo el perfil. Reproduce el prompt Qwen4 medido: 24 GiB 2 944 ms vs 2 943,68 (+0,011 %); 12 GiB `n_cpu_moe=17` 28 644 ms vs 28 643,39 (+0,002 %); `iter81_node` queda intacto (Plan A 23 591 ms / Plan B 1 252 ms). `moev-consensus` `MUT-C1`: un voto por vista y `high_qc` ordenado por `(altura, vista)`, de modo que una ronda fallida puede certificar un bloque nuevo en vista superior (HotStuff-2/DiemBFT/Aptos; ADR-030), corrigiendo un halt de liveness por altura. Límites: calibración local de dos puntos, CPU+RAM agrupadas en la tasa efectiva (el tráfico ingenuo sobrecuenta 65× los bytes físicos; cota CPU ~204 GFLOP/s), término PLE SSD 1,16–4,33 s en frío no modelado; `MUT-C2` lock por vista planeado. Simulación `scripts/sim_iter83_cost_profile.py`; docs `AUDIT_ITER83.md`, addendum `ADR-029`, `ADR-030`, S-85..S-87.
  - **`iter-84` / lock por vista (`MUT-C2`), Bonsai medido en CPU y bootstrap frugal**: `moev-consensus` usa `LockedQC { hash, height, view }` en lugar del lock `(hash, altura)`; a igual altura, un QC de vista estrictamente mayor lo reemplaza, de modo que un fork conflictivo converge tras el view-change (HotStuff-2 ePrint 2023/397; ADR-031). Tests `qc_conflictivo_misma_altura_de_vista_mayor_reemplaza_lock_y_converge`, `..._de_vista_menor_no_reemplaza_lock` y propiedad de 256 casos `prop_convergencia_forks_misma_altura`. Ternary-Bonsai-2-9B Q2_0 (sha256 `1f884aa5…` verificado) se cargó en CPU (llama.cpp avx2 2.89.0, `-ngl 0`): decode 1,94 / ~3,4 / 5,0–5,55 tok/s y prefill 2,25 / 4,2–4,6 / 8,2–9,2 tok/s con 2 / 4 / 8 hilos; working set 2 680–3 048 MiB; chat corto con TTFT 2,82 s y 31 tokens en 5,42 s con `enable_thinking=false`. Límites: host de 224 GiB, falta probar en un portátil real de 4–6 GB y el gate FFI `BONSAI_FFI_STANDARD_PASS` (B-4 parcial); el thinking por defecto deja `content` vacío con `max_tokens` corto; prefill CPU lento. `bootstrap.sh` exige 6/8/32 GB libres para tiny/standard/high en caché y repo y enlaza el modelo por hardlink en vez de copiarlo; `real-hardware.sh` selecciona el GGUF exacto del perfil y usa `-c 2048`. Simulación `scripts/sim_iter84_bonsai_lock.py` (`SIM_ITER84_PASS`); docs `AUDIT_ITER84.md`, `ADR-031`, S-88..S-90.
  - **`iter-85` / colateral de ganancias OIM, bounty al delator y muestreo estratificado (`MUT-E1`)**: `moev-core::audit` añade `OimAuditParams` (`p = ceil(κγr/(d(B+E)))`, arranque `p_j` con primera tarea auditada, fianza mínima 112 mCU para 1 CU, 2,2222 auditorías/trabajador/día con W=24 h, factibilidad `f/d ≤ ε/γ`, PRF ppm `should_audit_ppm`), `BountyPolicy` (10/10/80 con delator vs legado 20/0/80) vía `apply_verdict_with_bounty`, `allocate_stratified_samples` (≥1 muestra por estrato no vacío coste/riesgo) y `risk_factors_for_value`; `moev-core::credit` añade `EarningsCollateralLedger` (ventana pendiente 24 h, slash, conservación exacta `accrued = pending + withdrawable + bounties + burned`). El gateway muestrea con riesgo por valor (`40 CU → 20‰`, `900 CU → 29‰`) y publica política OIM/bounty/estratificación en `GET /v1/audit/status`. Simulación `scripts/sim_iter85_oim_collateral.py` (`SIM_ITER85_PASS`): arranque 11,63–26,26 repeticiones, margen de deterrencia ≤0, reparto de colateral 200+200+1600, estratos `[1,1]`/`[9,1]`/`[19,1]`/`[49,1]`. Límites: colateral/bounty son primitivas de motor aún no persistidas ni liquidadas en `/v1/audit/verdict`; el resto de factores S-15 exige estado por trabajador; docs `AUDIT_ITER85.md`, `ADR-032`, S-91..S-93.
  - **`iter-86` / colateral de ganancias persistente (`COLS1`), binding de auditor y congelación por desafío (`MUT-E2`)**: `moev-core::storage` añade `KIND_COLLATERAL_SLASH = 14`; `moev-core::credit` añade `COLS1` (registro binario estricto de 112 B con magia, desafío, acusado, auditor, delator opcional, fracción, reparto exacto y política; polvo a quema, conservación 100 %) y `quote_slash`/`apply_recorded_slash` (el replay aplica el importe grabado; `slash_fraud` reutiliza ambos). El gateway acumula participantes desde `CLCR1` en `POST /v1/cluster/receipt`, hidrata el libro al arrancar en orden de append del `SessionLog` (`collateral_replay_records`, de modo que un `CLCR1` tardío antiguo no se slashea en replay) y expone `GET /v1/earnings/collateral/{node_id}` (pendiente, retirable, liberado, bounties, totales, conservación; auth Bearer), además de totales/política en `GET /v1/audit/status` y campos de colateral en `POST /v1/audit/verdict`. `POST /v1/audit/verdict` comprueba el binding `auditor_node_id ↔ pubkey` registrada antes de deduplicar (bloquea envenenamiento de `seen_verdicts`), exige desafío conocido y coherente para `FraudAttributed`, slashea una vez por `challenge_id` (100 %, `BountyPolicy::WHISTLEBLOWER` 10/10/80; 10/0/90 sin delator real) con write lock y persistencia `spawn_blocking`, y mantiene el modo abierto sin claves como aceptar-sin-slash. `GET /v1/earnings/collateral` congela la liberación mientras hay desafío abierto (`release_frozen_by_challenge`); `CHALLENGE_TTL_SECS` pasa a 24 h (`T_FRAUDE_SECS`). El test ppm usa 200 muestras bajo `cfg!(miri)` en vez de 10.000 (50× menos llamadas PRF BLAKE3, banda ±15 %). Tests: core 146 pasados, gateway 109 pasados (`collateral_slash_record_roundtrip_replay_y_estricto`, E2E `iter86_colateral_ganancias_slash_bounty_replay_y_poisoning`); simulación `scripts/sim_iter86_collateral_wiring.py` (`SIM_ITER86_PASS`, normal y `-O`). Límites: desafíos en memoria (reinicio pierde la congelación), un auditor registrado puede slashear sin quórum, el id de delator es autodeclarado (sybil contable), `AUDV1`→`COLS1` son dos appends y no hay endpoint de retiro de bounties; docs `AUDIT_ITER86.md`, `ADR-033`, S-94..S-96.
  - **`iter-87` / desafíos de auditoría persistidos (`AUCH1`), frescura TTL y borde estricto de liberación (`MUT-E3`)**: `moev-core::storage` añade `KIND_AUDIT_CHALLENGE = 15`; `moev-core::audit` añade `AUCH1` firmado (205 B: magia, challenge_id, receipt_hash, cinco campos u64, pubkey del retador y firma Ed25519) con `encode`/`decode_strict`/`validate` estrictos (`challenge_id` canónico, disjunción, ventana de fraude y verificación estricta de firma); `FraudWindow::can_release_bond` pasa a estricto (`>`) y `EarningsCollateralLedger::release_matured` libera solo con `now > ts + 24 h`, cerrando la carrera de 1 s en la igualdad con la ventana de desafío inclusiva. El gateway añade `record_audit_challenge`/`audit_challenge_records`/`audit_challenge_count` (`kind = 15`), hidrata al arrancar solo desafíos frescos (`now - seen_at <= 24 h`), serializa check→append durable (`spawn_blocking`, `sync_all`)→visibilidad con `challenge_write_lock` antes de reconocer el desafío y aplica `challenge_entry_fresh`/`lookup_fresh_challenge` a `FraudAttributed`, congelación de retirada y auto-certificado; un desafío viejo se rechaza (400) y ya no congela ni certifica. El reinicio conserva deduplicación (POST duplicado → 400), congelación y resolución directa `FraudAttributed`. `/v1/audit/status` publica contadores de desafíos persistidos/frescos, kind, TTL y reglas; `POST /v1/audit/challenge` devuelve `challenge_persisted`, `persisted_kind` y `challenge_seen_at_secs`. Tests: core 147 pasados, gateway 111 pasados (nuevos tests de codec/borde `AUCH1`, frescura unitaria y E2E ampliado de reinicio); simulación `scripts/sim_iter87_challenge_persistence.py` (`SIM_ITER87_PASS`, normal y `-O`). Límites: los desafíos sintéticos de `/v1/audit/work` no se persisten, `SessionLog` CRC-32 no es tamper-proof, un auditor registrado sigue pudiendo slashear sin quórum, el delator es autodeclarado, `AUDV1`→`COLS1` sigue siendo dual-write y no hay endpoint de retiro; docs `AUDIT_ITER87.md`, `ADR-034`, S-97..S-101.
  - **`iter-88` / recovery al arrancar de `AUDV1`→`COLS1` (`MUT-E4`)**: `recover_pending_collateral_slashes` en `build_router` escanea veredictos `AUDV1` `FraudAttributed` sin `COLS1`, exige `auditor_node_id` registrado y firma Ed25519 válida, resuelve el delator desde `AUCH1` persistido (aunque ya no esté fresco; `None` para desafíos sintéticos no persistidos), re-cotiza el slash del 100 % contra el colateral hidratado con `BountyPolicy::WHISTLEBLOWER`, persiste `COLS1` una vez (`ts_secs` del veredicto) y lo aplica; idempotente por `challenge_id`, no-op sin claves registradas. `/v1/audit/status` expone `collateral_slashes_recovered`. El E2E `iter88_recovery_audv1_sin_cols1_al_reiniciar` cubre 1 `COLS1` recuperado (500/500/4.000), ignora un veredicto de auditor no registrado, deja al acusado slasheado y a otro nodo intacto, y el segundo reinicio es idempotente; simulación `scripts/sim_iter88_recovery_slash.py` (`SIM_ITER88_PASS`, normal y `-O`). Tests: core 147 pasados, gateway 112 pasados. Límites: el recovery re-cotiza el pendiente actual (sin outbox con importe fijado), desafío sintético recupera 10/0/90, `SessionLog` CRC-32 no es tamper-proof, recovery síncrono O(`AUDV1`+`AUCH1`) al arrancar y límites previos (sin quórum de slash, delator autodeclarado, sin retiro); docs `AUDIT_ITER88.md`, `ADR-035`, S-102..S-104.

La suite completa del workspace y sus detalles están documentados en
[LEDGER.md](LEDGER.md) y [evidence/](evidence/): cada afirmación rastrea a
un log con su contexto real (modelo, hardware, mock/real).

**NO verificado (dicho explícitamente)**:

- Red WAN multi-máquina (>2 equipos físicos; LAN directa `100BASE-TX` en 2 equipos verificada en `docs/INFORME-B9.md`).
- Prueba en vivo de comité homogéneo `GPU_T4↔GPU_T4` (`iter-58c`, harness listo), calibración `GpuL4`/`GpuA100` y modelos base sin medir (`qwen3-235b-a22b`, safetensors `Qwen/Qwen4-35B-A3B`; el GGUF `Q3_K_XL` + `ngram-Q8_0` se midió en `iter-82`/`iter-83`).
- Operación continua 24 h (`R-27`; solo se ejecutó un soak loopback real de 60 s en `iter-47`).
- Atestación TEE hardware real (`TierA` falla cerrado sin ella), auditoría externa independiente y firma con HSM físico (Sigstore OIDC keyless configurado).

El proyecto es honesto sobre lo que no está medido; no se afirma ningún
número que no rastree a un log en `evidence/`.

**Sin modelo real**: moev-ffi compila sin enlazar llama.cpp y los tests de
modelo real se saltan con mensaje claro. Sin modelo NO se afirma nada.

## Economía de clúster (`ADR-023`, `iter-56`)

MoEV unifica la capa económica (`crates/moev-core/src/credit.rs`) con el motor
distribuido (`ggml-rpc-server --split-mode layer`) bajo el principio *"nadie
carga el modelo solo"*:

- **Unidad**: `CU` (`1 CU = 1.000 mCU`), calibrada por **`resource-hour` (`RH`)**
  derivada de tokens verificados ÷ rendimiento de referencia
  `ρ_ref(modelo, rol, hardware_class)` (nunca por reloj de pared
  auto-reportado). Aritmética 100 % entera (`u128`, truncamiento hacia abajo).
- **Tarifa y tasas**: `BASE_MCU_PER_RH = 14.400 mCU/RH` (`14,4 CU/RH`, calibrado
  a `iter-27 T6`); tasas de seguridad `τ_total = 5 %` (`3 %` `τ_audit` + `2 %`
  `τ_arranque` → `95 %` neto).
- **Clases de hardware (base CPU)**: `coordinator` (`1,0 RH/h`), `worker-8gb`
  (`1,5`), `worker-8gb-vram4` (`2,0`), `worker-16gb-vram8` (`3,0`),
  `tee_tier_a` (`× 1,2`). Las clases GPU calibradas en hardware real (`GpuT4 = 8,0 RH/h`) se documentan en **`ADR-024` (`iter-57`)**; `gpu-l4` y `gpu-a100` siguen reservadas sin medir.
- **Paridad de roles**: `Prefill = 1,0`, `Decode = 1,0` (**`1:1` bruto /
  `0,95 h/h` neto**, corrigiendo el sesgo `133,95×` de `iter-27 T6`),
  `Coordinator = 1,0` (`+15 %` solo con `N ≥ 2` workers, doble techo duro del
  `25 %`), `Frio = 0,6`, `Auditoria = 1,2`.
- **Cero inflación**: `Σ shares + dust + fee == gross` (`dust ≤ N mCU` hacia
  `τ_arranque`). Un clúster `8×8 GB + Coord` (`13,0 RH`) sirve `M20B`
  (`177,84 CU/h` netos); `16×8 GB + Coord` (`25,0 RH`) sirve `M230B`
  (`342,00 CU/h` netos).
- **`/health` y liquidación (`iter-56c`/`56d`)**: `/health` expone
  `economics_spec`, `resource_unit`, `base_mcu_per_rh`, `fee_total_mille`,
  `hardware_class`, `tee_tier_a`, `cluster_id`, `active_nodes` y
  `cluster_rh_per_hour_mille`. La cabecera opcional `X-Cluster-Id` registra
  `SessionLog kind = 3` (`CLCR1`) con bonus entero Opción A
  `scaled_coord_bonus_mille(N)` (`N=2→75‰`, `N=8→150‰`, `N=16→212‰`, tope
  `250‰`). Desde `iter-68` (`PR-K`), `POST /v1/cluster/receipt` exige
  `shards_merkle_root != [0; 32]`, claves pineadas de coordinador/workers y
  anti-replay `(cluster_id, session_id)` (el sidecar loopback `moev-rpc-shim`
  declara `AttestationMode::RpcSidecar`). Verificado con 2 workers RPC loopback
  reales (`gpt-oss-20b` y `qwen3-30b-a3b`,
  [`docs/ITER56_CLUSTER_EVIDENCE.md`](docs/ITER56_CLUSTER_EVIDENCE.md)).

## Estructura del repo

```text
crates/              los 11 crates (ver tabla de arriba)
pins/                artefactos pineados: Rust 1.100.1, cosign 2.4.1,
                     commit de llama.cpp, qemu-xtensa, modelo GGUF
bootstrap.sh         reconstrucción determinista con verificación de pins
gates.sh             gates del sandbox: build, test, clippy, fmt, miri, fuzz
LEDGER.md            bitácora por iteración con evidencia en evidence/
evidence/            logs que respaldan cada afirmación (con contexto)
docs/                contratos y diseño: HANDOFF_CONTRACT,
                     HANDOFF_SECURITY, ROTACION_FRACTAL, ITER33_INFORME, API
.github/workflows/   CI (ci-raiz.yml)
```

## Documentación

- [LEDGER.md](LEDGER.md) — bitácora por iteración; cada afirmación con log
  y contexto real en `evidence/`.
- [DECISIONES.md](DECISIONES.md) — ADRs (019: rotación fractal;
  016/017/018: roles, handoff, federación).
- [docs/ROTACION_FRACTAL.md](docs/ROTACION_FRACTAL.md) — derivaciones
  matemáticas del bucle de rotación, con oráculo ejecutable
  (`scripts/rotation_model.py`).
- [docs/HANDOFF_CONTRACT.md](docs/HANDOFF_CONTRACT.md) y
  [docs/HANDOFF_SECURITY.md](docs/HANDOFF_SECURITY.md) — contrato de handoff
  y su análisis de seguridad.
- [docs/ITER33_INFORME.md](docs/ITER33_INFORME.md) — informe de iter-33.
- [docs/INFORME-B9.md](docs/INFORME-B9.md) — prueba física LAN en 2 equipos (`192.168.1.128` ↔ `192.168.1.50`).
- [docs/ADR-022-hotstuff-safenode-tc.md](docs/ADR-022-hotstuff-safenode-tc.md),
  [docs/ADR-023-fair-cluster-economics.md](docs/ADR-023-fair-cluster-economics.md),
  [docs/ADR-024-gpu-hardware-classes.md](docs/ADR-024-gpu-hardware-classes.md),
  [docs/ADR-025-privacy-tiers-honest-threat-model.md](docs/ADR-025-privacy-tiers-honest-threat-model.md),
  [docs/ADR-026-voluntary-contribution-honest.md](docs/ADR-026-voluntary-contribution-honest.md) — ADRs recientes.
- [docs/MATH_ONPATH.md](docs/MATH_ONPATH.md),
  [docs/ONPATH_VS_OFFPATH.md](docs/ONPATH_VS_OFFPATH.md),
  [docs/MULTI_CALL_PREFILL.md](docs/MULTI_CALL_PREFILL.md) — leyes on-path, `RD4` y beta corregida de prefill multi-llamada.
- [RIESGOS.md](RIESGOS.md), [SUPUESTOS.md](SUPUESTOS.md),
  [ISSUES.md](ISSUES.md),
  [BLOQUEOS_EXTERNOS.md](BLOQUEOS_EXTERNOS.md) — estado honesto de riesgos,
  supuestos y bloqueos externos.
- [RECOVERY.md](RECOVERY.md) — recuperación desde paquete canónico.
  [PARALELISMO.md](PARALELISMO.md) — modelo de paralelismo.

## Contribuir y seguridad

- [CONTRIBUTING.md](../CONTRIBUTING.md) — workflow, reglas del proyecto (sin
  `unsafe` fuera de moev-ffi, determinismo bit a bit, ledger honesto) y cómo
  enviar un PR.
- [SECURITY.md](../SECURITY.md) — reporte privado de vulnerabilidades vía
  GitHub Security Advisories.
- [CODE_OF_CONDUCT.md](../CODE_OF_CONDUCT.md) — Contributor Covenant 2.1.

## Licencia

Apache License 2.0 — ver [LICENSE](LICENSE).