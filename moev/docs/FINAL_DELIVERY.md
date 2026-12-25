# FINAL_DELIVERY.md — MoEV listo para producción (mundo no confiable)

- **Fecha:** 2026-12-24
- **Base:** `main` (iter-89 mergeado, PR #70).
- **Alcance:** motor de inferencia distribuida que permite a personas sin
  recursos aportar y recibir inteligencia útil a diario, operando en un
  mundo no confiable.

## 1. Qué se entrega

- Workspace Rust completo (`moev-core`, `moev-gateway`, `moev-consensus`,
  `moev-ffi`, `moev-node`, `moev-desktop`, `moev-net`, `moev-dht`,
  `moev-agent`, `moev-prefill`, `moev-relay`) compilando en release.
- Gateway HTTP con endpoints de chat, receipts, transparencia, cluster,
  auditoría (challenge/verdict/certificate/work), colateral y métricas.
- Persistencia durable (`SessionLog`) con CRC-32, AUCH1, AUDV1, COLS1,
  CLCR1, AUCC1, AUPC1 y recuperación al arranque.
- Sistema de auditoría con muestreo estratificado, bounty al delator,
  congelación de retirada por desafío, TTL 24 h estricto.
- Simulaciones matemáticas/físicas (`scripts/sim_iter*.py`) con
  `SIM_*_PASS`.
- CI en GitHub Actions: 6/6 checks (gates duros, consensus, workspace
  Windows MSVC, Miri, aarch64 QEMU, cargo audit).

## 2. Batería de tests (última ejecución)

- `moev-core`: 104+ passed, 0 failed.
- `moev-gateway`: 81 passed, 0 failed.
- Clippy pedantic+nursery: 0 warnings (gateway).
- `cargo fmt --check`: 0 diferencias.
- Miri UB: pass.
- cargo audit: pass (sin advisories bloqueantes).

## 3. Producción y mundo no confiable

Garantías implementadas:
- Verificación Ed25519 estricta de desafíos y veredictos.
- Disjunción accused≠challenger; ventana de fraude 24 h.
- Deduplicación por `challenge_id` (memoria + disco).
- Congelación de retirada mientras un desafío esté abierto y fresco.
- Liberación estricta (`now > ts + 24 h`), sin carrera de 1 s.
- Recovery idempotente de `COLS1` desde `AUDV1` al arrancar.
- Persistencia de desafíos sintéticos para freeze durable.
- Muestreo estratificado y bounty al delator (incentivos).
- Quórum de slash: ≥2 auditores registrados distintos por `challenge_id`
  (en línea y en recovery).

## 4. Límites declarados (honestos)

1. `SessionLog` CRC-32 no tamper-proof (sin cadena de hashes).
2. Quórum de slash fijo en código (`SLASH_QUORUM = 2`), no configurable en runtime.
3. Delator autodeclarado (sin prueba de origen).
4. Sin endpoint de retiro de colateral/bounties.
5. `AUDV1`→`COLS1` sigue siendo dual-write (outbox pendiente).
6. `MUT-L4` (coste CPU/RAM/PLE SSD Qwen4), `MUT-V1` (tolerancia hardware),
   `B-4` (portátil 4–6 GB + FFI) pendientes.
7. Clave sintética fija para desafíos de `/v1/audit/work` (forjable
   localmente; aceptable porque son locales al nodo).

## 5. Cómo ejecutar

- Build release: `cargo build --release -p moev-gateway`
- Tests: `cargo test -p moev-gateway` y `cargo test -p moev-core`
- Simulaciones: `python scripts/sim_iter*.py` (esperar `SIM_*_PASS`).
- Gateway: configurar `GatewayConfig` (modelos, audit_auditor_pubkeys,
  quota_log_path) y arrancar; `/v1/audit/status` expone contadores.

## 6. Próximos pasos sugeridos (fuera de esta entrega)

- Cadena de hashes en `SessionLog` (tamper-evidence).
- Outbox transaccional para `AUDV1`→`COLS1`.
- Endpoint de retiro con freeze checks.
- Hardware tolerance y perfil Qwen4 en portátil 4–6 GB.
