# ADR-040 — Retiro firmado de colateral y bounties (`MUT-E9`, `COLW1`)

- **Estado:** Aceptado (`iter-93`, 2026-12-25).
- **Base:** `main` tras merge de `PR-A` (`MUT-E8` + cierre `Q4`, `ADR-039`).
- **Relacionados:** `ADR-032` (`EarningsCollateralLedger`), `ADR-033` (`COLS1`),
  `ADR-037` (`DELA1`), `ADR-038` (`MOEVLOG2`), `ADR-039` (`MUT-E8`).

## Contexto

Los trabajadores y auditores acumulaban ganancias maduras (`withdrawable`) y
recompensas (`bounty_milli`), pero no existía un endpoint persistido ni firmado
para retirarlas conservando el invariante del libro tras reinicios.

## Decisión

1. **Registro canónico `COLW1` (`CollateralWithdrawalRecord`, `SessionLog kind = 17`):**
   - `165 B` exactos: `COLW1` (5) + `withdrawal_id` (32) + `node_id` (8) +
     `earnings_milli` (8) + `bounty_milli` (8) + `ts_secs` (8) +
     `node_pubkey` (32) + `sig` (64).
   - Firma Ed25519 estricta bajo el dominio `MOEV-COLW-V1` (`108 B`).
2. **Conservación extendida en `EarningsCollateralLedger`:**
   - Añade `withdrawn` por nodo y `withdrawn_total_milli`.
   - Invariante: `accrued = pending + withdrawable + bounties + withdrawn + burned`.
   - `apply_recorded_withdrawal` madura primero los lotes vencidos a
     `rec.ts_secs` antes de descontar, garantizando replay determinista.
3. **Endpoint `POST /v1/earnings/withdraw` (persist-before-commit):**
   - Exige clave registrada en `audit_auditor_pubkeys`, `audit_delator_pubkeys`
     o `cluster_worker_pubkeys` (nunca anónimo) y firma Ed25519 estricta.
   - Reconcilia antes los slashes pendientes (`MUT-E8`); si queda alguno sin
     persistir, rechaza fail-closed (`500`).
   - Bajo `collateral_write_lock`: rechaza `withdrawal_id` duplicado, bloquea
     retiro de `earnings_milli > 0` si hay desafío abierto
     (`release_frozen_by_challenge`), y comprueba saldo sobre un clon (sin mutar
     memoria antes de escribir `COLW1` en `MOEVLOG2` + `.sl.hwm`).
   - `GET /v1/earnings/collateral/{node_id}` y `GET /v1/audit/status` exponen
     `withdrawn_milli`, `withdrawn_total_milli`, `collateral_withdrawals_persisted`
     y `collateral_withdrawal_kind = 17`.

## Consecuencias

- `0 / 100` intentos de retiro indebido (anónimo, firma inválida, congelado,
  no maduro, sobregiro, doble retiro) tienen éxito.
- Los retiros legítimos de ganancias maduras y bounties sobreviven reinicios
  con `MOEVLOG2` y conservan el `100 %` del libro.
- Límite honesto: el gateway sigue registrando el retiro en su ledger local
  (no ejecuta liquidación on-chain / bancaria externa).

## Archivos

- `crates/moev-core/src/storage.rs`: `KIND_COLLATERAL_WITHDRAWAL = 17`.
- `crates/moev-core/src/credit.rs`: `CollateralWithdrawalRecord` (`COLW1`),
  `quote_withdrawal`, `apply_recorded_withdrawal`, `withdrawn*`, conservación
  extendida y unit test `colw1_roundtrip_retiro_conservacion_y_replay`.
- `crates/moev-gateway/src/bridge.rs`: `record/records/count` de `COLW1` y
  replay cronológico en `collateral_replay_records`.
- `crates/moev-gateway/src/routes.rs`: `POST /v1/earnings/withdraw`,
  `registered_withdrawal_vk`, dedup `collateral_withdrawals` y telemetría en
  `/v1/earnings/collateral/{node_id}` y `/v1/audit/status`.
- `crates/moev-gateway/tests/gateway_tests.rs`: 5 tests E2E `test_colw1_*`.
- `scripts/sim_iter93_withdrawals.py`: simulación (`SIM_ITER93_MUTE9_PASS`).
