# Auditoría y diseño — iter-55b (2026-12-22): `H-04` log de transparencia RFC 6962 completo

Rama `iter-55b` (PR contra `main`, **no mergear sin CI 5/5 + revisión**). Implementa el log de transparencia append-only verificable conforme a **RFC 6962 §2.1** (con `BLAKE3` y firmas `Ed25519` estrictas) y sus 3 endpoints HTTP en `moev-gateway` (`GATEWAY_VERSION = "iter-55b-transparency"`), incorporando además los hallazgos P1/P2 del subagente `Core Protocol Auditor` (`3896b9b0-195c-4ce9-bbe4-e0592019158a`) antes de abrir el PR.

## 1. Arquitectura y cambios

| Componente | Archivo(s) | Qué añade |
| --- | --- | --- |
| Núcleo RFC 6962 | `crates/moev-core/src/transparency.rs`, `lib.rs` | `#![forbid(unsafe_code)]`, sin nuevas dependencias. `leaf_hash = BLAKE3(0x00 \|\| data)`, `node_hash = BLAKE3(0x01 \|\| L \|\| R)`, `empty_root = BLAKE3("")`, partición `k = mayor potencia de 2 < n` (`while k < n - k`, sin overflow). `TransparencyLog` con frontera binaria `peaks` (`append` amortizado `O(1)`, `root()` en `O(log n)`). `InclusionProof` (§2.1.1 / RFC 9162 §2.1.3.2), `ConsistencyProof` (§2.1.2 / RFC 9162 §2.1.4.2) y `SignedTreeHead` (§3.5, dominio `MOEV-CT-STH-1`, `verify_strict`). |
| Integración gateway | `crates/moev-gateway/src/receipts.rs`, `lib.rs` | `TRANSPARENCY_SPEC = "RFC-6962-BLAKE3"`, `MAX_TRANSPARENCY_LEAVES = 65_536` (tope 2 MiB de hashes), `SignedCheckpoint` (expone `log_persisted: false` y `log_capped` no firmados), `ReceiptInclusionBundle` y `ConsistencyProofBundle` (con `checkpoint` atómico). Loop anti-colisión de `receipt_id` sin desincronizar `by_id` vs `transparency` (`clone_from`). Preimagen explícita: `BLAKE3(0x00 \|\| receipt.canonical_bytes())` (no incluye `pubkey_hex` ni `sig_hex`). |
| Endpoints HTTP | `crates/moev-gateway/src/routes.rs` | Dentro de `protected` (protegidos por `auth_mw` + rate limit) y ejecutados en `spawn_blocking`: `GET /v1/receipts/{id}/proof` (`?tree_size=N`), `GET /v1/transparency/checkpoint` y `GET /v1/transparency/consistency?first=M&second=N`. Extractor `OpenAiQuery<T>` para devolver sobre JSON OpenAI `400 invalid_request` en query malformada. `/health` publica `transparency_spec`, `transparency_log_persisted: false` y `transparency_tree_size`. |
| Tests | `transparency.rs`, `gateway_tests.rs` | Exhaustivo `1..=32` (inclusión y consistencia; `1..=12` bajo `cfg(miri)`), negativos de fork/truncado/extra/cero/invertido/self-signed STH, y 2 tests HTTP E2E (`transparency_rfc6962_checkpoint_e_inclusion` y `transparency_rfc6962_consistencia_y_negativos_http`: `401`, log vacío, `first == second`, `tree_size=0`, query `first=abc` → JSON `400`, `404`). |

## 2. Re-auditoría `Core Protocol Auditor` (`3896b9b0-195c-4ce9-bbe4-e0592019158a`)

- **P0**: ninguno en matemática RFC 6962 / RFC 9162 §2.1, separación de dominio, `auth_mw` ni maleabilidad hex.
- **P1/P2 resueltos en este PR**: tope `MAX_TRANSPARENCY_LEAVES = 65_536` (antes ilimitado), frontera binaria `O(log n)` + `spawn_blocking` (antes `O(N)` bajo `Mutex` en Tokio), `OpenAiQuery<T>` (antes texto plano en query inválida), `checkpoint` atómico en `/consistency`, loop anti-colisión en `issue()`, `largest_pow2_lt` sin overflow, aviso self-signed STH y tests negativos faltantes.
- **Límites honestos declarados**:
  1. El log es **volátil en memoria** (`log_persisted: false`): un reinicio con `receipt_key_path` persistente devuelve `tree_size = 0` (la persistencia/replay desde `.moevlog` + marca alta monotónica de STH quedan como mejora posterior).
  2. `SignedCheckpoint::verify()` comprueba la firma contra `pubkey_hex` embebida; los clientes deben fijar `pubkey_hex` desde `/health` o configuración confiable.
  3. El append ocurre en `ReceiptSigner::issue()` antes de `record_receipt_json()` en disco.
  4. `CoreError::BadStage` se reutiliza para rangos de log fuera de límite (sin romper el enum público).
  5. `moev-core::merkle` mantiene la promoción impar heredada para `completion_merkle_root_hex` de receipts existentes.

## 3. Verificación real

- **Gates locales** ([`evidence/iter55b-workspace-gates.log`](../evidence/iter55b-workspace-gates.log), `67303 B`, `CR=0`, `LEAKS=0`):
  - `FMT_EXIT=0 FMT_CHK_EXIT=0`, `CLIPPY_RERUN_EXIT=0` (`pedantic`+`nursery` `-D warnings`).
  - `CI_DEBUG_EXIT=0`: **69 suites, 323 passed, 0 failed, 2 ignored** (`317 + 4 transparency + 2 gateway_tests` con split; `gateway_tests` rerun **58/58**).
  - `RELEASE_EXIT=0`: **45 suites, 265 passed, 0 failed, 0 ignored** (`gateway_tests` rerun **58/58**).
  - `BUILD_GW_EXIT=0`, `PHYSICS_EXIT=0` (`VERIFY_PHYSICS_PASS`), `RPC_SIM_EXIT=0` (`RPC_NET_SIM_ASSERT_PASS`).
- **Smoke real `OLMoE-1B-7B-0924-Instruct`** (`127.0.0.1:8090/8091`, [`evidence/iter55b-olmoe-transparency-real.log`](../evidence/iter55b-olmoe-transparency-real.log), `3441 B`, `CR=0`, `LEAKS=0`, `SHA-256 b4ec1fc597f06c035accad1715c4a6306e1634f0726014d98f3311ef10e6b8f2`, **pin #15** `pins/ITER55B_OLMOE_TRANSPARENCY_PROOF.sha256` cableado en `ci-raiz.yml`):
  - `version = "iter-55b-transparency"`, `transparency_spec = "RFC-6962-BLAKE3"`, `transparency_log_persisted = false`, `401` sin auth en los 3 endpoints.
  - `empty_checkpoint`: `tree_size = 0`, `root_hash_hex = af1349b9…f3262` (`BLAKE3("")`).
  - 3 completions reales (`'Four.'`, `'Red.'`, `'Earth.'` → `1 mCU` cada una, saldo exacto `999999997`), `checkpoint_3` (`tree_size = 3`, `1fb0f26e…064`), `proof[0..2]` (`path_len = 2, 2, 1`), `consistency_1_3` enlazando `d4d1602c…ce5` → `1fb0f26e…064` con `[leaf1, leaf2]`.
  - Query inválida `?first=abc` → HTTP `400`, `error.code = "invalid_request"`.
  - `SMOKE_ITER55B_OLMOE_TRANSPARENCY_OK`.

## 4. Siguientes bloques (`iter-55`)

- **`55a`**: `ratelimit.rs` `Retry-After` analítico, `join-rpc-worker.sh` autodetect `python3`/`python`, guard propio en `spawn_blocking(settle)`, `moev-node` `saldo` fail-closed, `moev-agent` P2 (backoff exponencial, FSM por acción, `try_append`, `verify_repair`), `soak_cluster.py`, `bridge.rs`, `config.rs`, `auth.rs` hex corrupto fail-closed.
- **`55c`**: `H-05` spot-check verifier con beacon + test adversarial de mismatch.
- **`55d`**: `ADR-022` (voto por vista con QC/lock + `high_qc` ligado a `view_bytes` + `verify_strict` + `FUTURE_HEIGHT_WINDOW`) y Dependabot `actions/checkout` + `upload-artifact` 4→7 con revisión de changelog.
