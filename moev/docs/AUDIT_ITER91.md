# AUDIT_ITER91 — MUT-E6: quórum de slash (≥2 auditores registrados)

- **Base:** `main` tras merge de PR #72 (`docs/audit-iter90-plan`).
- **Mutación:** `MUT-E6`, hallazgo #2 de `AUDIT_ITER90.md`.
- **ADR:** `ADR-036-quorum-slash.md`.

## 1. Cambio

- `AuditReplayGuard.fraud_verdict_auditors`: mapa `challenge_id →
  HashSet<auditor_node_id>` con los auditores registrados que emitieron
  `FraudAttributed`; se hidrata desde `AUDV1` en `from_quota`.
- `post_audit_verdict`: registra al auditor y calcula el quórum
  (`SLASH_QUORUM = 2`); el bloque de slash solo corre si el conjunto alcanza
  2 auditores distintos.
- `recover_pending_collateral_slashes`: agrupa `AUDV1` `FraudAttributed`
  por `challenge_id` y solo slashea los que tienen ≥2 auditores distintos.

## 2. Simulación (`scripts/sim_iter91_quorum_slash.py`, `SIM_ITER91_PASS`)

- Coste de ataque (asignación aleatoria, fracción corrupta `p`):
  `p^1` vs `p^2`. A `p=0.05`: 0.05 → 0.0025 (20x); `p=0.10`: 10x;
  `p=0.20`: 5x; `p=0.30`: 3.3x.
- Detección de fraude real (5 auditores): 0.9995 con 90 % honestos,
  0.913 con 60 % honestos.
- Coste durable: 0 `COLS1` con un auditor; 1 `COLS1` con dos; sigue 1 con
  tres (idempotente); duplicados del mismo auditor no alcanzan quórum.
- Recovery: solo se slashea el challenge con ≥2 auditores distintos.

## 3. Tests

- `iter86_colateral_ganancias_slash_bounty_replay_y_poisoning`: primer
  `FraudAttributed` (auditor 2) no slashea; el segundo (auditor 3) dispara
  el slash (bounty al auditor 3); el re-post tras reinicio lo hace el auditor
  registrado 4 → `collateral_already_slashed=true`, sin doble `COLS1`.
- `iter88_recovery_audv1_sin_cols1_al_reiniciar`: el challenge 7 necesita dos
  auditores registrados (2 y 4) para recuperarse; el challenge 8 (auditor no
  registrado 3) sigue sin tocarse; recovery idempotente.
- `cargo test -p moev-gateway`: 81 + 31 tests ok; clippy `-D warnings` ok;
  `cargo fmt --check` ok.

## 4. Límites declarados

- `SLASH_QUORUM` fijo en código (2), sin configuración en runtime.
- `SessionLog` CRC-32 no tamper-proof, delator autodeclarado, sin endpoint
  de retiro, dual-write `AUDV1`→`COLS1` (outbox pendiente), `MUT-E7/E8/E9`,
  `MUT-L4/V1/B-4` siguen pendientes.
