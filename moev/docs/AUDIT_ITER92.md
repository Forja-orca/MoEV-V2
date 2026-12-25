# Auditoría `iter-92` — `MUT-E7` (`DELA1`) + `SessionLog` tamper-proof (`MOEVLOG2`)

- **Fecha:** 2026-12-25.
- **Base:** `main` en `64991b0` (`PR #73`, `MUT-E6`, `SLASH_QUORUM = 2`).
- **PRs atómicos:**
  - **PR-A (`MUT-E7`):** `DELA1` / `DelaV1` (`SessionLog kind = 16`, `ADR-037`).
  - **PR-B (`SessionLog` tamper-proof):** `MOEVLOG2` + Merkle incremental
    RFC 6962-BLAKE3 + `.sl.hwm` (`ADR-038`).

## Resultados por hipótesis

| Hipótesis | Predicción | Medición | Veredicto |
| --- | --- | --- | --- |
| PR-A `MUT-E7` (`DELA1`) | `P(delator falso cobra 10 %) < 1 %` en 100 ataques | `0 / 100` (`0.00 %`) en gateway y en `sim_iter92_delator.py`; sin `DELA1` paga `0` al delator y quema `90 %` | **PASS** |
| PR-B `MOEVLOG2` + `.sl.hwm` | `100 %` de modificaciones y rollbacks rechazados | `100 / 100` en `test_sessionlog_modificar_registro_falla` y `sim_iter92_tamper_proof.py`; rollback/fork/downgrade rechazados en E2E | **PASS** |

## Pregunta abierta: `Qwen4-35B-A3B` PLE

Verificado en `D:\Models\ISTA-DASLab\Qwen4-35B-A3B-GSQ-RCO-GGUF`:
solo están `Qwen4-35B-A3B-GSQ-RCO-IQ3_XXS-00001-of-00002.gguf` (14,47 GB) y
`mmproj-Qwen4-35B-A3B-BF16.gguf` (0,84 GB). La **parte 2/2 (tabla PLE)** NO
está descargada todavía; queda para `iter-93`. No se modificó `D:\Models`.

## Límites honestos que permanecen abiertos

- `SLASH_QUORUM = 2` sigue fijo en código (configurable a 3-de-5 pendiente).
- Dual-write `AUDV1`→`COLS1` sin outbox transaccional (`MUT-E8`).
- Sin endpoint de retiro de colateral (`MUT-E9`).
- Un atacante con acceso local capaz de robar la clave persistente y borrar
  simultáneamente `.moevlog` + `.sl.hwm` requiere testigo/ancla externa.
- El registro de delatores (`audit_delator_pubkeys`) es estático en config.
