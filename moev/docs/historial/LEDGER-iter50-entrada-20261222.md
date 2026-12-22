# LEDGER — iter-50 (2026-12-22): sobrecobro SSE real corregido (+37,5 % → exacto), RAII hold guard, idle timeout, overflow ring-prefill, caché/LRU DHT, WAL single-pass y respuestas Q1–Q6

## Qué se cerró

1. **Correcciones de producción (M1–M6)** — detalle completo, referencias y respuestas **Q1–Q6** en [`docs/AUDIT_ITER50.md`](../AUDIT_ITER50.md):
   - **M1 (`moev-gateway/src/routes.rs`)**: corregido sobrecobro real del **+37,5 %** en SSE detectado en `evidence/iter49-olmoe-gateway-production-real.log` (`a.max(est_tokens)` cobró `44` tokens / `17 mCU` frente a `32` reales de `llama-server`). `billed_stream_tokens` confía en `tokens_predicted > 0` y solo cae a la estimación 4 B/tok si falta o es `0`.
   - **M2 (`moev-gateway/src/routes.rs`)**: `HoldGuard` RAII (`Drop` libera el hold ante panic antes de `liquidar_stream`), `next_stream_seq()` en `id` SSE y refactor `pump_stream_events`.
   - **M3 (`moev-gateway/src/backend.rs`)**: `ureq` 2.x `timeout_read` por socket en `stream()` (idle timeout real por chunk, sin `.timeout(...)` global que corte streams largos saludables); `complete()` conserva timeout global.
   - **M4 (`moev-prefill/src/executor.rs`)**: `checked_mul`/`checked_add` en `KvChunk::decode`/`read_blob`/`read_u64`, rechazo de bytes sobrantes (`cursor != buf.len()`), y `try_accumulate` con validación de dimensiones en `run_tcp_ring_prefill` (`G=1` y `G>1`).
   - **M5 (`moev-dht/src/{attestation.rs,lib.rs}`)**: lectura acotada `64 KiB` en `cymru_whois_lookup`, `AsnLookupCache` thread-safe con TTL/límite, y `last_seen`/`touch`/`insert_lru` (ping-before-evict + replacement cache) en `RoutingTable`.
   - **M6 (`moev-core/src/storage.rs`, `.github/workflows/ci-raiz.yml`)**: `ParseFailKind` tipado y recuperación WAL en una sola pasada en `SessionLog::open_recover` (sin matching por subcadena ni doble lectura); `ci-raiz.yml` verifica ahora los **8/8 pins**.
2. **Verificación completa en verde** (en `D:/cargo-target/moev-iter48`, aislado de la demo viva del operador `8080/8087`):
   - `evidence/iter50-workspace-gates.log` (`33.470 B`, LF, 0 CR, 0 fugas): `FMT_CHECK_EXIT=0`, `CLIPPY_EXIT=0` (`pedantic`+`nursery`), `TEST_CIDEBUG_EXIT=0` (**69 suites, 295 passed, 0 failed, 2 ignored**, +7 tests), `PHYSICS_EXIT=0` (`VERIFY_PHYSICS_PASS`), `RPC_SIM_EXIT=0` (`RPC_NET_SIM_ASSERT_PASS`), `PINS_EXIT=0` (`PINS_OK=8/8`).
   - Release core (`task-926`): **41 suites, 229 passed, 0 failed, 0 ignored** (`moev-consensus`, `moev-core`, `moev-dht`, `moev-gateway`, `moev-prefill`, `moev-relay --lib`); build aislado `moev-gateway.exe` (`task-880`): `EXIT=0`.
   - **Prueba real aislada OLMoE-1B Instruct (`127.0.0.1:8092/8093`)**: `evidence/iter50-olmoe-gateway-real.log` (SHA-256 `9e3c56ea1b039731d039a068fc6b1927e2f1051db7253c6e5775412011f81e21`, pin `pins/ITER50_OLMOE_EXACT_BILLING_PROOF.sha256`): `sse_visible_bytes: 174`, `sse_est_tokens_4b: 44`, **`sse_billed_completion_tokens: 32`** (igual a `llama-server eval = 32`), **`sse_cu_used_milli: 12`**, `sse_prompt_tokens: 22`, `health_2_pubkey_matches_restart: 1`, `receipt_recovered_from_ledger_after_restart: 1`, `key_leak_check_sk_moev_occurrences=0`, `SMOKE_ITER50_OLMOE_EXACT_BILLING_OK`.
3. **Claridad documental (Q2 y Q4)**: READMEs actualizados declarando explícitamente `ADR-020` one-chain por defecto vs `ADR-021` HotStuff-2 two-chain opcional, y `ubuntu-24.04` en `ci-raiz.yml` (frente a `moev/.github/workflows/ci.yml` que no corre automáticamente desde la raíz).

## Límites honestos (abierto fuera de este host)

- Sin prueba física en 2+ máquinas distintas LAN/WAN (solo loopback TCP hasta la fecha).
- Sin soak continuo 24 h de reloj de pared (último real: 60,51 s en `iter-47`).
- Sin quotes hardware reales TPM2/SEV/TDX ni enlace C++ de `prima.cpp`.
- `qwen3-235b-a22b` y `Qwen/Qwen4-35B-A3B` no descargados ni medidos.
- `pentest_relay` registró un hang por `TIME_WAIT` en Windows al correr `ci-debug` y `release` seguidos sin pausa (pasó limpio en `ci-debug` en `task-930`); anotado en `AUDIT_ITER50.md`.
- La demo viva local del operador (`task-625`, `8080/8087`) permanece intacta con binarios `iter-47`.
- **Q6** (repo canónico `MoEV-V2` privado vs `MoEV` público) queda pendiente de decisión explícita del operador.
