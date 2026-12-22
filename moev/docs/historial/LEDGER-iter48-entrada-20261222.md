# LEDGER — iter-48 (2026-12-22): auditoría de ojos nuevos, endurecimiento de producción (M1–M10) y optimización CI

## Qué se cerró

1. **Auditoría completa de ojos nuevos e investigación de estándares** documentada en [`docs/AUDIT_ITER48.md`](../AUDIT_ITER48.md) (RFC 6479, Cloudflare Sliding Window Counter, Sarwate 1988, RFC 6962 / 9162, OpenAI streaming `stream_options.include_usage`, API `/completion` de `llama.cpp` y terminación FSM Harmony).
2. **Correcciones críticas de producción (M1–M10)**:
   - **M1 (`moev-gateway/src/{backend.rs,harmony.rs}`)**: drenado garantizado de `HarmonyStream::finish()` en `stop: true` aunque `visible` sea `Some(text)` y reinicio de `self.state = State::SeekChannel`.
   - **M2 (`moev-gateway/src/auth.rs`)**: `AuthService::rotate()` persiste el nuevo digest antes de eliminar keys previas o mutar memoria (cero lockout por fallo de almacén).
   - **M3 (`moev-core/src/credit.rs`)**: guarda `hl == 0` en `Ewma::decaer` (elimina bucle infinito de CPU).
   - **M4 (`moev-core/src/storage.rs`)**: rechazo de cabeceras truncadas finales (`off != buf.len()`), tabla `const` CRC-32 de Sarwate (1988) sin casts de truncación, y doc alineada con la distinción CRC-32 vs Ed25519/BLAKE3.
   - **M5 (`moev-gateway`)**: `ureq::Agent` keep-alive compartido, `cache_prompt: true`, reenvío de `stop` y `seed`, extracción exacta de `tokens_evaluated` (`prompt_tokens`) y `tokens_predicted`, soporte `stream_options.include_usage` (chunk final `choices: []` con `usage` extraído en `StreamFooter`), `next_seq: AtomicU64` en `ReceiptSigner` (evita colisión de `receipt_id` en el mismo segundo), alias `allenai/OLMoE-1B-7B-0924-Instruct` y versión `iter-48-hardened-production`.
   - **M6 (`moev-gateway/src/ratelimit.rs`)**: sustitución de ventana fija `SystemTime` por Sliding Window Counter (Cloudflare) con `std::time::Instant` monotónico y `check_at`.
   - **M7 (`moev-relay/src/lib.rs`)**: añadida `SlidingReplayWindow` (64 bits, inspirada en RFC 6479 / `WireGuard`) conservando `ReplayGuard` estricto.
   - **M8 (`moev-node/src/main.rs`)**: corregido error de unidades 1000× en `bench()` (`opts.rtt_ms` en ms, ya no `/ 1000.0`), `p95_idx` acotado y `profile set` leyendo `args.get(3)`.
   - **M9 (`.github/workflows/ci-raiz.yml`)**: `Swatinem/rust-cache@v2`, `--profile ci-debug --no-fail-fast`, `--release` sobre los 6 crates núcleo, `verify_physics.py`, `simulate_rpc_network.py --assert-physics` y `sha256sum -c` sobre los 6 proof pins (`YAML_OK 61`).
   - **M10 (`moev-desktop/src/main.rs`)**: namespace de keychain aislado (`key_service: "moev-desktop"`).
3. **Verificación completa en verde (`evidence/iter48-workspace-gates.log`, LF, 0 CR, 0 fugas, `54.461 B`)**:
   - `FMT_EXIT=0`, `FMT_CHECK_EXIT=0`, `CLIPPY_EXIT=0` (`--workspace --all-targets -- -D warnings -W clippy::pedantic -W clippy::nursery`).
   - `TEST_CIDEBUG_EXIT=0`: **67 suites, 278 passed, 0 failed, 2 ignored** (+10 tests nuevos respecto a `iter-47`).
   - `TEST_RELEASE_CORE_EXIT=0`: **43 suites, 220 passed, 0 failed, 0 ignored** (`moev-core`, `moev-consensus`, `moev-gateway`, `moev-prefill`, `moev-dht`, `moev-relay`).
   - `NODE_BENCH_EXIT=0`: `k=4 rtt=50ms rondas=2 tokens=8 α=1.000 b=4.00 | ms/token p50=50.64 p95=50.64 | wall=5.1 ms | receipts=8`.
   - `PHYSICS_EXIT=0` (`VERIFY_PHYSICS_PASS`), `RPC_SIM_EXIT=0` (`RPC_NET_SIM_ASSERT_PASS`), `PINS_EXIT=0` (`PINS_OK=6/6`).

## Límites honestos (abierto fuera de este host)

- Sin prueba física en 2+ máquinas distintas LAN/WAN (solo loopback TCP hasta la fecha).
- Sin soak continuo de 24 h de reloj de pared (ejecutado 60,51 s en `iter-47`).
- Sin verificación criptográfica hardware TPM2/SEV/TDX real ni enlace C++ de `prima.cpp`.
- `qwen3-235b-a22b` y `Qwen/Qwen4-35B-A3B` no descargados ni medidos.
- La demo viva local del operador (`task-625`, `olmoe-7b` + `moev-desktop`) se mantuvo activa con los binarios `iter-47` para no cortar su sesión abierta; basta reiniciarla tras recompilar `--release` para servir `iter-48-hardened-production`.
