## Iteración 43 — 2026-12-21/22 (OLMoE-7B Q4_K_M real: descarga, pin SHA-256 y servicio por llama-server tras moev-gateway)

### 1. Objetivo
Descargar y fijar por SHA-256 el modelo `olmoe-7b` (Q4_K_M) del catálogo,
servirlo con `llama-server` detrás de `moev-gateway` y dejar evidencia real
con su hash en `pins/`. Nada se afirma sin verlo correr en esta máquina.

### 2. Artefactos creados / modificados
- `pins/OLMOE_MODEL_HASH.txt`: modelo `olmoe-1b-7b-0924-q4_k_m.gguf`,
  4.213.511.776 B, SHA-256 `f3ae25f6c7e83efb0e3632ef068b321f4d4a644bcfb6c0e01dd8c00e94e53f14`
  (coincide con el LFS oid del repo HF `allenai/OLMoE-1B-7B-0924-GGUF`).
- `pins/OLMOE_GATEWAY_PROOF.sha256`: SHA-256 del log de evidencia real
  (`evidence/iter43-olmoe-gateway-real.log` →
  `df3201ffc0795abd85ae59500e5d4e3c0490f650902d2de2e94086eeac01886b`).
- `evidence/iter43-olmoe-download.log` y `evidence/iter43-olmoe-gateway-real.log`.
- `crates/moev-gateway/src/main.rs` (binario standalone, no existía: el crate
  era solo librería) + `run_with_state` en `lib.rs`.
- `config/gateway.olmoe.toml` (bind loopback 8087, `models = ["olmoe-7b","tiny"]`,
  `backend_url = "http://127.0.0.1:8080"`, cuota `session-log`).
- `scripts/smoke-olmoe-gateway.sh`: prueba real reproducible que no escribe la
  API key en el log (captura en memoria; check de fugas = 0).
- `config/models.toml`: `olmoe-7b` `sha256_pinned`, `gguf_file`,
  `verified_on_local_disk = true`, tamaño real 4,2 GB.

### 3. Qué se ejecutó de verdad en esta estación (Windows MSVC, Xeon, sin GPU)
- `llama.cpp` en `D:/moev-prueba-20261213/win/llama.cpp` está en el commit
  pineado `7de1119facdc7d8184594929e9182774beaf16c4`; se compiló
  `llama-server.exe` (Release, MSVC 19.44, `LLAMA_BUILD_SERVER=ON`,
  `BUILD_SHARED_LIBS=OFF`, `GGML_OPENMP=OFF`) →
  `version: 1.1.1-dev (build 1, commit 7de1119fa)`.
- Descarga oficial HF (`curl -L`, 4,21 GB, ~7,6 MB/s, `CURL_EXIT=0`) y
  `sha256sum` independiente = `f3ae25f6…53f14` (igual al oid LFS y al tamaño
  publicado 4.213.511.776 B).
- `cargo +1.100.1 clippy -p moev-gateway --all-targets -- -D warnings -W
  clippy::pedantic -W clippy::nursery` → `CLIPPY_EXIT=0`;
  `cargo build --release -p moev-gateway --locked` → binario
  `moev-gateway.exe` (`evidence/iter43-gateway-bin-build.log`).
- `llama-server -m olmoe-1b-7b-0924-q4_k_m.gguf --host 127.0.0.1 --port 8080
  -c 2048 -t 16 -tb 16 -ngl 0 --no-warmup --no-webui` → `/health` 200,
  `model loaded` (modelo 4,2 GB en RAM/CPU).
- `moev-gateway --config config/gateway.olmoe.toml --new-key` →
  `escuchando en 127.0.0.1:8087`, `quota_mode=session-log`,
  `volatile_keys=false` (digest en keychain del SO; key cruda mostrada una vez,
  no persistida ni en el log).
- Resultados HTTP reales observados (`evidence/iter43-olmoe-gateway-real.log`):
  - `GET /health` sin auth → 200 (`status: ok`, `models: ["olmoe-7b","tiny"]`).
  - `GET /v1/models` sin auth → **401** `invalid_api_key`.
  - `GET /v1/models` con Bearer → **200** con `olmoe-7b`.
  - `POST /v1/chat/completions` no-stream (`model=olmoe-7b`, `max_tokens=48`) →
    **200** en 2,58 s; `usage: completion_tokens=48, prompt_tokens=17,
    cu_used_milli=19, saldo_milli=999999981` (descontó 19 mCU reales).
    Tiempos de llama-server: prompt eval 549,82 ms / 28 tok (50,93 tok/s),
    eval 1908,20 ms / 48 tok (**24,63 tok/s** en CPU, OLMoE 1B activos).
  - `POST /v1/chat/completions` `stream:true` → SSE de 4.893 B, termina con
    `data: [DONE]`; deltas reales del modelo (prompt eval 152,36 ms / 12 tok,
    eval 902,51 ms / 24 tok = 25,48 tok/s).
  - Ledger de sesión persistente creado (`moev-session-olmoe.moevlog`, 825 B).
- `key_leak_check_sk_moev_occurrences=0` en el log de evidencia.

### 4. Límites honestos (no afirmado)
- Prueba en **una sola máquina** por loopback: no es la prueba multi-máquina
  en LAN/WAN (sigue abierta).
- `moev-gateway` F1 (`backend.rs::flatten_messages`) aplana los mensajes a un
  prompt con `### role:` sin chat template: la salida observada es continuación
  de texto crudo (el modelo repite/continúa el prompt), NO una respuesta
  instruct afinada. El chat template completo es F3 y no se ha implementado.
- `moev-prefill` sigue siendo simulador; consenso one-chain (ADR-020) sin
  cambios; `gpt-oss-20b` y `qwen3-30b-a3b` siguen sin descargar/medir.
