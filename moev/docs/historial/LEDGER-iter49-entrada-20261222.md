# LEDGER — iter-49 (2026-12-22): seguridad DHT/consenso, facturación atómica y producción local verificada

Workflow seguido: relectura con ojos nuevos → investigación (papers/RFC/comunidad) → plan de
mutaciones → implementación → batería completa → prueba real → entrega. Hallazgos y fuentes en
`findings.md` (raíz del workspace, fuera del repo).

## Mutaciones aplicadas (código)

1. **DHT (`crates/moev-dht`)**:
   - `insert_attested` exige `profile.node_id == blake3(vk)` (identidad = clave; antes una clave
     atestada podía anunciar perfiles con `node_id` arbitrario).
   - `closest_to(target, k)` ordena por distancia XOR real al `target` (antes usaba la distancia
     al nodo local; bug Kademlia clásico).
   - Frescura de dos lados en `AsnAttestation::verify/verify_dual` y `verify_hw`:
     `FutureDated` si `ts_ms > now + 5 min` (RFC 4120) además del límite de 1 h ya existente.
2. **Consenso (`crates/moev-consensus`)**:
   - `checkpoint_due()` real (antes tautología imposible `committed >= (committed/100+1)*100`);
     `mark_checkpoint_emitted()`; prop-test actualizado a la propiedad real.
   - `prune_committed(keep_depth)` (GC de bloques/QCs/votos/`committed` bajo el ancla).
   - `apply_view_change` rechaza líderes fuera del comité (`ConsensusError::UnknownLeader`).
3. **Gateway (`crates/moev-gateway`)**:
   - **Cuota atómica**: `QuotaReader::{reserve, settle, release}` (holds en memoria + settle único
     con append al ledger). Elimina la carrera que permitía saldo negativo concurrente.
   - **Streaming SSE**: sin `fsync` por chunk; estimación en memoria y liquidación única al final
     con tokens reales (`Usage`) o `max(est, uso real)`; si el cliente desconecta o el backend
     falla se liquida lo estimado emitido (settle-once) y se libera el hold.
   - **Concurrencia**: semáforo de 64 streams SSE concurrentes (503 `server_overloaded`).
   - **Receipts**: clave Ed25519 persistente opcional (`receipt_key_path`, 0600 en Unix);
     pubkey incluida en el hash del `receipt_id`; receipts persistidos (`kind=0`) se buscan en
     el ledger si no están en memoria (`GET /v1/receipts/{id}` tras reinicio).
   - **KeyId** de 64 bits (8 bytes hex; ids antiguos siguen válidos); `id` no-stream único
     (`chatcmpl-<receipt_id>`); `backend_timeout_secs` configurable (default 300 s);
     validación de `messages`/`temperature`/`stop`/caps; versión `iter-49-production`.
4. **Core (`crates/moev-core`)**: `SessionLog::open_recover` tolera SOLO cola parcial de
   escritura (corte de energía), truncando al último registro válido; CRC inválido/cabecera mala
   siguen fail-closed. `SessionLogQuota::open` lo usa y avisa por stderr.
5. **Scripts**: `smoke-moe-gateway.sh` y `smoke-olmoe-gateway.sh` permiten
   `LLAMA_PORT`/`GW_PORT` por entorno (no pisan la demo viva 8080/8087); nota honesta de
   facturación/receipts actualizada.

## Verificación real (esta máquina, Windows MSVC + Git Bash, Xeon E5-2680 v4, sin GPU)

- `cargo +1.100.1 fmt --all -- --check` → `FMT_EXIT=0`.
- `cargo +1.100.1 clippy --workspace --all-targets -- -D warnings -W clippy::pedantic
  -W clippy::nursery` → `CLIPPY_ERRORS=0`.
- `cargo +1.100.1 test --profile ci-debug --workspace --no-fail-fast` →
  **69 suites, 288 passed, 0 failed** (`TEST_EXIT=0`); incluye tests nuevos
  `iter49_security.rs` (DHT), `iter49_gc.rs` (consenso), casos de cuota atómica, validación,
  receipts en ledger y `open_recover` (core y gateway).
- `cargo +1.100.1 build --release -p moev-gateway -p moev-node` → `BUILD_EXIT=0`.
- `moev.exe bench` (release): `k=4 rtt=50ms rondas=2 tokens=8 α=1.000 b=4.00 | ms/token p50=50.05
  p95=50.05 | wall=0.4 ms | receipts=8`.
- `verify_physics.py` → `VERIFY_PHYSICS_PASS`; `simulate_rpc_network.py --assert-physics` →
  `RPC_NET_SIM_ASSERT_PASS`.
- **Smoke real de producción local** (`evidence/iter49-olmoe-gateway-production-real.log`):
  `llama-server` (pin `7de1119fa`, `-ngl 0`, 8090) + `moev-gateway` iter-49 release (8091) +
  OLMoE-1B-7B-0924-Instruct Q4_K_M (solo lectura, 4.213.512.672 B):
  - `GET /health` 200, `/v1/models` sin auth 401, con auth 200.
  - no-stream 200 (1,74 s, 36 tokens, receipt `rcpt-…` verificado, saldo 999.999.986);
  - streaming SSE 200 (`[DONE]`, contenido real de 3 colores, 44 tokens de backend);
  - multi-turno 200 (0,44 s, 3 tokens, saldo 999.999.968, receipt verificado);
  - ledger `moev-session-olmoe.moevlog` 1718 B; `key_leak_check_sk_moev_occurrences=0`;
  - **clave de receipts persistente**: `receipts-i49.key` se conservó entre los dos smokes y la
    `pubkey_hex` (`590b26da…2fc1`) fue idéntica en ambos arranques.
  - `SMOKE_OLMOE_GATEWAY_OK`, CR=0, sin API key completa en la evidencia.
- Pins: `sha256sum -c pins/*.sha256` → **7/7 OK** (nuevo
  `pins/ITER49_OLMOE_GATEWAY_PROOF.sha256`, sha256 `47c28be0…5fb67`).
- Log consolidado: `evidence/iter49-workspace-gates.log` (LF, 0 CR, 11.943 B).

## Límites honestos (abierto)

- "Producción" aquí = servicio local verificado en loopback (el arnés de smoke detiene sus
  procesos al terminar); la demo viva del operador (puertos 8080/8087, binarios iter-47) no se
  tocó. Sigue sin probarse en 2+ máquinas físicas LAN/WAN.
- Soak de 24 h no re-ejecutado (último: 60,51 s en iter-47); `scripts/soak_cluster.py` sigue
  disponible.
- TPM2/SEV/TDX reales no verificados (`Ed25519SoftwareQuoteVerifier` honesto).
- Backlog de diseño documentado en `findings.md` §F: evicción LRU con ping en k-buckets, voto
  por vista con QC/lock (liveness HotStuff-2), idle/read timeout por chunk, tokenizer real,
  transparency log RFC 6962 con checkpoints firmados.
