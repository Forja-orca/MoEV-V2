## Iteración 44 — 2026-12-22 (F3: chat template en moev-gateway + OLMoE Instruct real)

### 1. Objetivo
Implementar el chat template en `moev-gateway` (F3) para que OLMoE responda
como chat instruct, repetir la prueba real con `llama-server` y actualizar el
log y los pines con hashes nuevos. Nada se afirma sin verlo correr.

### 2. Hallazgo honesto que corrige iter-43
El GGUF descargado en iter-43 (`allenai/OLMoE-1B-7B-0924-GGUF`,
`olmoe-1b-7b-0924-q4_k_m.gguf`) es el modelo **BASE**
(`base_model: allenai/OLMoE-1B-7B-0924`), no el Instruct, y su metadato
`tokenizer.chat_template` es ChatML (``) con tokens que no existen
en su vocabulario. Por eso la salida de iter-43 era continuación cruda, no
instruct. Se conserva `pins/OLMOE_MODEL_HASH.txt` como histórico.

### 3. Artefactos creados / modificados
- `crates/moev-gateway/src/chat_template.rs` (nuevo): `ChatTemplate`
  (`olmo` | `llama-server` | `flatten`) y `render_olmo`, implementación nativa
  de la plantilla oficial OLMo Instruct (`allenai/OLMoE-1B-7B-0924-Instruct`,
  `tokenizer_config.json` → `chat_template`):
  `<|endoftext|>` + por mensaje `<|system|>\n{content}\n` |
  `<|user|>\n{content}\n` | `<|assistant|>\n{content}<|endoftext|>\n` y
  `<|assistant|>\n` final si el último rol no es `assistant`.
- `crates/moev-gateway/src/backend.rs`: `LlamaServerBackend::new(url, plantilla)`;
  `render_prompt` por modo; modo `llama-server` llama a `/apply-template`
  (fail-closed si falla o no trae `prompt`); `flatten` queda solo diagnóstico.
- `crates/moev-gateway/src/config.rs`: campo `chat_template` (default
  `llama-server`). `error.rs`: variante `InvalidRequest` → 400. `routes.rs`:
  pasa la plantilla al backend y la publica en `/health`. `lib.rs`:
  `GATEWAY_VERSION = "iter-44-f3-chat-template"`. `main.rs`: log de arranque
  muestra `chat_template=…`.
- `config/gateway.olmoe.toml`: `chat_template = "olmo"`.
- Tests: 5 unitarios en `chat_template.rs` (render exacto 1 turno / multi-turno
  con sistema / último assistant / vacío y rol inválido / parseo) y 4 nuevos en
  `tests/gateway_tests.rs` (config, prompt OLMo enviado al backend con mock
  HTTP, modo `llama-server` con `/apply-template` + `/completion` mockeados,
  rol inválido 400). Total gateway: 30 tests de integración + 5 unitarios.
- `scripts/smoke-olmoe-gateway.sh` actualizado a Instruct + plantilla OLMo +
  comprobaciones instruct; log LF estricto (0 CR).
- `pins/OLMOE_INSTRUCT_MODEL_HASH.txt`, `pins/OLMOE_INSTRUCT_GATEWAY_PROOF.sha256`.
- `config/models.toml`: `olmoe-7b` → repo/gguf repo Instruct, SHA-256 y fichero
  Instruct. `docs/OPEN_MOE_MODELS.md`, `README.md`, `README.es.md` actualizados.

### 4. Qué se ejecutó de verdad en esta estación (Windows MSVC, Xeon, sin GPU)
- Descarga del GGUF Instruct oficial `allenai/OLMoE-1B-7B-0924-Instruct-GGUF`
  (revisión `02ab6ea6894a8418eb14f6d8ee1bfb08bd298080`):
  `olmoe-1b-7b-0924-instruct-q4_k_m.gguf`, 4.213.512.672 B, SHA-256 local
  `8c310f1435a1222338fd2d3d974975be9cd908180b644bab0c2a94da1ac32f3f` = LFS oid
  (`evidence/iter44-olmoe-instruct-download.log`).
- `cargo +1.100.1 fmt --all -- --check` → 0;
  `cargo +1.100.1 clippy -p moev-gateway --all-targets --locked -- -D warnings
  -W clippy::pedantic -W clippy::nursery` → 0;
  `cargo +1.100.1 test -p moev-gateway --locked` → 5 + 30 tests OK;
  `cargo +1.100.1 build --release -p moev-gateway --locked` → 0
  (`evidence/iter44-gateway-f3-build.log`); binario SHA-256
  `78b83eeff1721e9f82c7724158e70eba72f7d82f5f4d70f3c4fb9848ec10e6ef`.
- `scripts/smoke-olmoe-gateway.sh` real (`SMOKE_EXIT=0`, `SMOKE_OLMOE_GATEWAY_OK`):
  - GGUF real servido por `llama-server` (pin `7de1119fa`); `/props`
    muestra la plantilla OLMo oficial; `/apply-template` renderiza
    `<|endoftext|><|user|>\nWhat is a Mixture-of-Experts model? Answer in one
    short sentence.\n<|assistant|>\n`, SHA-256
    `871de5a0b54e891bb6586b1893ffe3260aae7e4a57ed9ddb0a700ffe55e8e98c`;
    el render nativo del gateway (`render_olmo`) da el mismo SHA-256:
    `olmo_render_equals_apply_template=1`.
  - `GET /health` sin auth → 200 (`version: iter-44-f3-chat-template`,
    `chat_template: "olmo"`); `/v1/models` sin auth → 401; con Bearer → 200.
  - `POST /v1/chat/completions` no-stream instruct (1 turno, `max_tokens=80`) →
    **200** en 2,17 s; `completion_tokens=34`, `prompt_tokens=17`,
    `cu_used_milli=13`, saldo 1.000.000.000 → 999.999.987; respuesta real:
    «A Mixture-of-Experts model is a probabilistic model that uses multiple
    expert networks to make predictions, where each expert specializes in a
    specific task or domain.» (`instruct_check_all=1`: no vacía, sin fugas de
    plantilla ni eco del prompt, `finish_reason=stop`).
  - Streaming SSE → 6.481 B, termina en `data: [DONE]`, texto real «The three
    primary colors are red, blue, and yellow…».
  - Multi-turno (system + user + assistant + user) → 200 en 0,55 s, respuesta
    «4» (2 tokens, 0 mCU, saldo 999.999.984).
  - Ledger persistente `moev-session-olmoe.moevlog` (1.104 B).
  - Tiempos reales llama-server: eval 34 tokens en 1.503,13 ms (21,95 tok/s).
  - `key_leak_check_sk_moev_occurrences=0`; puertos 8080/8087 libres al cerrar.
- Evidencia: `evidence/iter44-olmoe-instruct-chat-template-real.log` (LF, 0 CR,
  SHA-256 `c71a41d16d733c4b7d385e635c79697db687a448d9ab1f532690a12c5145e063`),
  fijada en `pins/OLMOE_INSTRUCT_GATEWAY_PROOF.sha256` (`sha256sum -c` OK).

### 5. Límites honestos (no afirmado)
- Prueba en **una sola máquina** por loopback; no es multi-máquina LAN/WAN.
- El streaming sigue cargando cuota con estimación ~4 B/token por chunk (los
  receipts firmados por token son posteriores a F3).
- `gpt-oss-20b` y `qwen3-30b-a3b` siguen sin descargar ni medir; `moev-prefill`
  sigue siendo simulador; consenso one-chain (ADR-020) sin cambios.
