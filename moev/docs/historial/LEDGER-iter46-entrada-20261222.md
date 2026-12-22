# LEDGER — iter-46 (2026-12-22): RPC distribuido real (2 workers), `verify_qc` en consenso y conciliación de cuota streaming

## Qué se cerró

1. **Prueba real de inferencia MoE distribuida por capas (`llama.cpp` `GGML_RPC=ON`)**:
   2 procesos `ggml-rpc-server` independientes en loopback TCP + `llama-server --rpc 127.0.0.1:50052,127.0.0.1:50053 --split-mode layer -ngl 99 -lv 4` + `moev-gateway` (`iter-46-rpc-stream-usage`) sirviendo `olmoe-1b-7b-0924-instruct-q4_k_m.gguf` (Apache-2.0).
2. **Corrección de seguridad en `moev-consensus`**:
   `apply_view_change` adoptaba `vc.high_qc` sin verificar su quórum ni firmas (un único `ViewChange` firmado con `high_qc` fabricado a altura `999_999` bloqueaba la liveness del comité), y `on_qc` no comprobaba `v.height == qc.height`.
3. **Endurecimiento de `moev-gateway` (streaming `Usage` y `harmony.rs`)**:
   facturación acumulada por bytes visibles en streaming + conciliación exacta contra `tokens_predicted` real de `llama-server` al cierre del stream (cierra la infra-facturación de razonamiento oculto en Harmony y el sobrecobro 4× en chunks de 1 byte), además de límites acotados para `<|channel|>` sin `<|message|>` y `<|` literal en `final`.
4. **Correcciones de scripts y documentación**:
   `cluster_llama_rpc.py` (`rpc-server` → `ggml-rpc-server`), `smoke-moe-gateway.sh` (probe `/apply-template` con `chat_template_kwargs`), `docs/OPEN_MOE_MODELS.md` (nota `moev-ffi` y `iter-46`), `README.md`, `README.es.md` y `README.md` de raíz.

## 1. Prueba real `GGML_RPC=ON` (2 workers + `llama-server` + `moev-gateway`)

- Compilación separada `D:/moev-prueba-20261213/win/llama.cpp/build-rpc` (commit `7de1119facdc7d8184594929e9182774beaf16c4`, `-DGGML_RPC=ON`, Release MSVC):
  - `ggml-rpc-server.exe`: 1.684.480 B, SHA-256 `2aca711c97a3d8f969c7aa56706601c83f40547071630d2bd9610a98ba170691`
  - `llama-server.exe`: 15.124.480 B, SHA-256 `6c972668e48decdc2372a2b65bdec649910aa4e40f36ac1683564688e93d59d2`
  - `moev-gateway.exe`: SHA-256 `91d71db9ad73712b6140f8893a32ab5e598cfeb7292e3f461e70e4084ea912cb`
- Modelo: `olmoe-1b-7b-0924-instruct-q4_k_m.gguf`, SHA-256 `8c310f1435a1222338fd2d3d974975be9cd908180b644bab0c2a94da1ac32f3f`.
- Evidencia de reparto real (`-lv 4`, `scripts/smoke-rpc-cluster.sh`, `config/gateway.olmoe-rpc.toml`):
  - `offloaded 17/17 layers to GPU` (15 capas repetidas + capa de salida)
  - `RPC0[127.0.0.1:50052]`: modelo 2.165,91 MiB, KV 72,00 MiB, compute 116,12 MiB; proceso OS PM **2.382,5 MB**, CPU **20,06 s**
  - `RPC0[127.0.0.1:50053]`: modelo 1.795,45 MiB, KV 56,00 MiB, compute 80,10 MiB; proceso OS PM **1.958,7 MB**, CPU **17,16 s**
  - Coordinador `llama-server`: `CPU_Mapped` 55,27 MiB, `CPU compute` 44,13 MiB; proceso OS PM **134,9 MB**, CPU **7,62 s**
  - `graph: nodes = 937, splits = 3, input objects = 4, input tensors = 9`
- Tráfico extremo a extremo tras `moev-gateway`:
  - `GET/POST` sin Bearer → **401**
  - Chat no-stream instruct → **200** (48 tokens, 19 mCU, saldo `999999981`, eval 16,71 tok/s, 3.848 ms)
  - Chat multi-turno → **200** (`'4'`, 2 tokens, 0 mCU por suelo entero de tarifa `tiny`)
  - Streaming SSE → `2.538` B, `sse_has_done: 1`, `'Red, blue, and yellow are the three primary colors.'`
  - Ledger `session-log`: 391 B; `sk_moev_occurrences=0`; `SMOKE_RPC_OK`
- Log: `evidence/iter46-olmoe-rpc-distributed-real.log` (6.928 B, 0 CR, SHA-256 `b2de41ea54c8cfafb1d89379051921b9d1a41098522ef921b744f27ed7596319`).
- Pin: `pins/OLMOE_RPC_PROOF.sha256` (verificado con `sha256sum -c`).
- Nota de verificación durante la sesión: la primera corrida (`verbosity = 3`) no imprimía la asignación de buffers y OLMoE devolvió `'2'` a `"What is 2+2? Reply with just the number."` (prompt de un turno). Se añadió `-lv 4`, aserciones fail-closed de buffers de ambos workers, multi-turno y captura de memoria/CPU de procesos para la corrida final.

## 2. Seguridad en consenso (`moev-consensus`)

- `crates/moev-consensus/src/lib.rs`:
  - Nuevo helper `verify_qc(&self, qc: &QC)`: exige pertenencia al comité, ausencia de votantes duplicados, `v.block == qc.block && v.height == qc.height`, firma Ed25519 válida y `seen.len() >= quorum`.
  - Llamado desde `on_qc`, `insert_block_from_peer` y `apply_view_change` (antes de mutar `self.view` o `self.high_qc`).
- `crates/moev-consensus/tests/adversarial_negative.rs`:
  - `apply_view_change_rechaza_high_qc_fabricado` (QC vacío a altura `999_999` → `NoQuorum`, y QC con quórum nominal y 1 firma corrupta → `BadSignature`, sin mutar `view` ni `high_qc`).
  - `on_qc_rechaza_voto_de_otra_altura` (votos válidos para altura 1 dentro de `QC` con altura 2 → `NoQuorum`).
- **Hallazgo P2 documentado (sin cambiar contrato existente)**: `checkpoint_due()` en `moev-consensus/src/lib.rs:606` devuelve siempre `false` porque `next_checkpoint_height()` calcula `(committed_height / 100 + 1) * 100 > committed_height`. No se modifica porque `crates/moev-consensus/tests/properties.rs` fija explícitamente la invariante `prop_assert_eq!(st.checkpoint_due(), committed >= next)`.

## 3. Endurecimiento de `moev-gateway` (`iter-46-rpc-stream-usage`)

- `src/harmony.rs`:
  - `MAX_CHANNEL_NAME_LEN = 128` (acota buffer ante `<|channel|>` malformado sin `<|message|>`).
  - `MAX_MARKER_LEN = 32` (libera `<|` literal en texto `final` sin truncar).
  - Tests unitarios: `harmony_header_sin_message_acotado`, `harmony_literal_lt_pipe_no_trunca`.
- `src/backend.rs` / `src/lib.rs`:
  - `StreamChunk::{Delta(String), Usage { tokens_generated: u64 }}`.
  - `extract_tokens_predicted` lee `tokens_predicted` o `timings.predicted_n`; `finish_stream` emite `Usage` tras vaciar el filtro Harmony y maneja `content` + `stop: true` en la misma línea.
  - `GATEWAY_VERSION = "iter-46-rpc-stream-usage"`.
- `src/routes.rs`:
  - Cobro eager por bytes visibles acumulados (`visible_bytes.div_ceil(4) - charged_tokens`) y ajuste exacto `tokens_generated.saturating_sub(charged_tokens)` al recibir `StreamChunk::Usage`.
- `tests/gateway_tests.rs`:
  - `chat_stream_harmony_reconcilia_tokens_ocultos` (54 mCU por 4 B visibles + 50 ocultos), `chat_stream_raw_un_byte_no_sobrecobra` (4×1 B → 1 mCU), `chat_backend_harmony_stream_filtra_analysis` actualizado (`Some(54)`), `health_sin_auth_200` actualizado a `iter-46-rpc-stream-usage`.

## 4. Límites honestos (abierto hacia producción)

- La prueba `GGML_RPC=ON` es multi-proceso en **loopback TCP** dentro de una sola estación física (NO 2+ máquinas físicas distintas en LAN/WAN).
- `smoke-moe-gateway.sh` se corrigió para enviar `chat_template_kwargs` en el probe `/apply-template`, pero solo se verificó sintácticamente (`bash -n`); no se re-ejecutó sobre los GGUF de 12 y 18 GB en esta iteración.
- `qwen3-235b-a22b` sigue sin descargar ni medir.
- Los receipts firmados por token aún no se vinculan a `/v1/chat/completions` (`receipt_id` sigue sin emitir).
- `moev-prefill` sigue siendo simulador de coste, no kernel Ring-Attention / `prima.cpp` real.
- HotStuff-2 (two-chain), atestación hardware/ASN, soak 24 h multi-nodo y revisión visual de `moev-desktop` siguen abiertos.
