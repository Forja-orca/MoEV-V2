# LEDGER — iter-45 (2026-12-22): los 3 modelos MoE principales servidos de verdad

## Qué se cerró

Los dos modelos MoE principales que faltaban (`gpt-oss-20b`, `qwen3-30b-a3b`)
quedan servidos por `llama-server` (llama.cpp pin `7de1119fa`) detrás de
`moev-gateway` en loopback, con `chat_template = "llama-server"` (ruta genérica
`/apply-template` con la plantilla incrustada en cada GGUF: dos plantillas
distintas, Harmony de gpt-oss y ChatML de Qwen3). Junto con `olmoe-7b` Instruct
(iter-44), los 3 modelos MoE Apache-2.0 del catálogo tienen GGUF real, hash
cotejado con el LFS oid del repo HF y servicio medido.

## Cambios de código (`moev-gateway`, F3b)

- `src/harmony.rs` (nuevo): `ChatOutput::{Raw, Harmony}`, `HarmonyStream`
  (filtro incremental por canales) y `extract_final`.
- `src/backend.rs`: `LlamaServerBackend` con `with_output`,
  `with_reasoning_effort` y `with_enable_thinking`. Los kwargs de plantilla se
  envían a `/apply-template` dentro de `chat_template_kwargs`. En
  `chat_output = "harmony"`, `complete()` aplica `extract_final` y el stream
  pasa por `HarmonyStream` (con `flush()` al recibir `stop`/`[DONE]`/EOF).
  Los tokens contabilizados son los REALES de llama-server (`tokens_predicted`),
  incluido el razonamiento oculto.
- `src/config.rs`, `src/routes.rs`, `src/main.rs`, `src/lib.rs`: campos
  `chat_output` (default `raw`), `reasoning_effort` (≤32 caracteres, no vacío),
  `enable_thinking`; expuestos en `/health`; `GATEWAY_VERSION =
  "iter-45-multi-moe-chat-output"`.
- Tests: 11 unitarios + 33 de integración OK
  (`evidence/iter45-gateway-tests.log`), fmt 0, clippy pedantic+nursery 0
  (`evidence/iter45-gateway-clippy.log`), build release OK
  (`evidence/iter45-gateway-build.log`). Binario probado:
  `/d/cargo-target/moev-iter45/release/moev-gateway.exe`, SHA-256
  `80b211b29766aaa1e98a5c2a38d8a03d384360fac4f257b8f356a0e8b8bf7c11`.

## Hallazgo real durante la prueba de Qwen3

El primer smoke de Qwen3 devolvió `content = " thinking\nOkay, the user is
asking…"` agotando `max_tokens` (64): `enable_thinking = false` enviado en
top-level a `/apply-template` era ignorado por llama-server. Comprobado contra
el servidor real:

- top-level `enable_thinking:false` → `<|im_start|>assistant\n` (sin bloque de
  think, el modelo razona).
- `chat_template_kwargs: {"enable_thinking": false}` → `<|im_start|>assistant\n
   thinking\n\n</think>\n\n` (responde directo).

Corrección: todos los kwargs de plantilla (`reasoning_effort`,
`enable_thinking`) van en `chat_template_kwargs`. El smoke se repitió con el
binario final y ambos modelos.

## gpt-oss-20b (evidencia real)

- GGUF: `D:/Models/lmstudio-community/gpt-oss-20b-GGUF/gpt-oss-20b-MXFP4.gguf`,
  12.109.565.632 B, SHA-256
  `65d06d31a3977d553cb3af137b5c26b5f1e9297a6aaa29ae7caa98788cde53ab` = LFS oid
  (`lmstudio-community/gpt-oss-20b-GGUF` rev
  `21f8a86825e36be34d24601e6d5ab45e2d366f4b`, base `openai/gpt-oss-20b`).
- Archivo original usado en SOLO LECTURA; tamaño y mtime (`1756766331`) iguales
  antes y después (`gguf_original_unchanged=1`). Pin:
  `pins/GPTOSS_MODEL_HASH.txt`.
- `config/gateway.gptoss.toml`: `chat_template="llama-server"`,
  `chat_output="harmony"`, `reasoning_effort="low"`.
- Resultados: `/apply-template` plantilla 15.812 caracteres; no-stream «Four»
  (16 tokens de completion, 6,48 s, 16 mCU, saldo 999999984, eval 4,77–6,01
  tok/s CPU); SSE `Red, blue, and yellow.` (1.578 B, `[DONE]`, sin fugas de
  `<|channel|>`); multi-turno «Four.» (19 tokens, 6,55 s).
- Log: `evidence/iter45-gptoss-20b-real.log` (10.134 B, 0 CR, SHA-256
  `bc85996c4d1e5afd958be711af27924f1f1f153545750cd33209684c6a55aa21`), hash en
  `pins/GPTOSS_GATEWAY_PROOF.sha256`.

## qwen3-30b-a3b (evidencia real)

- `D:/Models` no tenía un GGUF completo de Qwen3-30B-A3B (solo
  `Qwen3-Coder-30B-A3B-Instruct-GGUF` vacío y una parte 1 de 2 incompleta de
  Qwen4-35B). Se descargó el oficial `Qwen/Qwen3-30B-A3B-GGUF` rev
  `e4d4bafdfb96a411a163846265362aceb0b9c63a`: `Qwen3-30B-A3B-Q4_K_M.gguf`,
  18.556.685.824 B, a `/d/moev-prueba-20261213/models/` (sin tocar originales).
  SHA-256 local `0d003f6662faee786ed5da3e31b29c978de5ae5d275c8794c606a7f3c01aa8f5`
  = LFS oid. Pin: `pins/QWEN3_30B_A3B_MODEL_HASH.txt`; descarga en
  `evidence/iter45-qwen3-30b-a3b-download.log`.
- `config/gateway.qwen3.toml`: `chat_template="llama-server"`,
  `chat_output="raw"`, `enable_thinking=false`.
- Resultados: `/apply-template` plantilla 4.100 caracteres; no-stream «Four»
  (2 tokens, 2,46 s, 2 mCU, saldo 999999998, eval 6,62 tok/s CPU); SSE
  `Red, Blue, Yellow.` (1.394 B, `[DONE]`, sin fugas de `` ni etiquetas);
  multi-turno «4» (2 tokens, 2,01 s); ledger de sesión 296 B.
- Log: `evidence/iter45-qwen3-30b-a3b-real.log` (9.608 B, 0 CR, SHA-256
  `4a2667adb88a743a33579921a2e465328b4848f8fa256e2b4722e3408b562da4`), hash en
  `pins/QWEN3_GATEWAY_PROOF.sha256`.
- Nota: el probe `/apply-template` del script no pasa kwargs; la prueba de que
  `enable_thinking=false` actúa en la petición real es la respuesta directa sin
  bloque de razonamiento (2 tokens, `instruct_check_no_think_leak=1`).

## Scripts, configs y pins

- `scripts/smoke-moe-gateway.sh` (perfiles `gptoss|qwen3`): hashes, `/props`,
  `/apply-template`, auth 401/200, chat no-stream, SSE, multi-turno, ledger,
  tiempos de llama-server, integridad del GGUF, log en LF y chequeo de fuga de
  key (`sk_moev_occurrences=0`).
- `config/gateway.gptoss.toml`, `config/gateway.qwen3.toml` (nuevos);
  `config/models.toml` actualizado (gpt-oss-20b y qwen3-30b-a3b con
  `sha256_pinned`, `gguf_file`, `verified_on_local_disk = true`).
- `pins/GPTOSS_MODEL_HASH.txt`, `pins/GPTOSS_GATEWAY_PROOF.sha256`,
  `pins/QWEN3_30B_A3B_MODEL_HASH.txt`, `pins/QWEN3_GATEWAY_PROOF.sha256`
  verificados con `sha256sum -c` desde `v2-stage/moev/` (OK).

## Límites honestos

- Todo se probó en UNA máquina por loopback (no multi-máquina LAN/WAN).
- CPU sin GPU (`-ngl 0`, `-t 16 -tb 16`): las cifras tok/s son de esta estación.
- Cuota en streaming sigue estimada (~4 B/token por chunk); los receipts
  firmados por token son trabajo posterior.
- `chat_output="harmony"` es fail-closed: si el modelo no emite el canal
  `final` (p. ej. `max_tokens` agotado en `analysis`), la respuesta es vacía; en
  streaming sin ningún `<|channel|>` no se emite texto (documentado en
  `harmony.rs`).
- `qwen3-235b-a22b` (tier federado) sigue sin descargar ni medir.
