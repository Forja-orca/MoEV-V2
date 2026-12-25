# Auditoría `iter-93` — Reconciliación `MUT-E8` + `Q4` + Threat Model + Retiros `COLW1` (`MUT-E9`)

- **Fecha:** 2026-12-25.
- **Base:** `main` en `52c57e2` (`PR #74` + `PR #75`, `iter-92`).
- **PRs atómicos:**
  - **PR-A (`MUT-E8` + cierre `Q4` + Threat Model, `ADR-039`):** PR [#76](https://github.com/Forja-orca/MoEV-V2/pull/76), squash `6b71e5f`, CI `51719751151` **6/6 `success`**.
  - **PR-B (`MUT-E9`, `COLW1`):** `SessionLog kind = 17` (`165 B`, Ed25519 `MOEV-COLW-V1`), `POST /v1/earnings/withdraw` persist-before-commit y conservación extendida (`ADR-040`).

## Resultados por hipótesis

| Hipótesis | Predicción | Medición | Veredicto |
| --- | --- | --- | --- |
| PR-A `MUT-E8` (reconciliación `AUDV1`→`COLS1`) | `0` slashes perdidos, `0` dobles slashes y `0` liberaciones maduras mientras haya pendientes | `scenarios=100 lost=0 doubles=0 leaked_release=0` en `sim_iter93_outbox_recovery.py`; E2E `test_mut_e8_enospc_entre_audv1_y_cols1_reconcilia_on_read_sin_doble_slash` (`ENOSPC` inyectado) PASS | **PASS** |
| PR-A `Q4` (anti front-running `DELA1`) | `0 / 100` delatores ajenos al `challenger_node_id` del `AUCH1` cobran el `10 %` | `front_runs_paid=0` en `sim_iter93_outbox_recovery.py`; E2E `test_dela_v1_front_running_rechazado` PASS | **PASS** |
| PR-B `MUT-E9` (`COLW1` + `POST /v1/earnings/withdraw`) | `0 / 100` retiros indebidos (anónimo, firma inválida, congelado, no maduro, sobregiro, replay) se pagan; conservación exacta del libro | `attacks=100 bad_paid=0 withdrawn=52000 burned=48000 conserves=True` en `sim_iter93_withdrawals.py`; 5 E2E `test_colw1_*` + unit test `colw1_roundtrip_retiro_conservacion_y_replay` PASS | **PASS** |

## Evidencia

- PR-A (`MUT-E8` + `Q4`): `evidence/iter93-mut-e8.log` — SHA-256 `05a1cbbe90732e9676c818fccb1fdeae6063405ee2e8f687296f261f9278f188` (CI `51719751151` 6/6: Miri 13m18s, gates 9m13s, aarch64 QEMU 10m27s, Windows MSVC 5m46s, consensus 1m27s, cargo-audit 16s).
- PR-B (`MUT-E9`, `COLW1`): `evidence/iter93-mut-e9.log` — SHA-256 `81d084a67432f9071811aa37b92c7ba3830f7a77af8bd5374d413871842182ef` (`fmt=0`, `clippy` pedantic/nursery `0`, `no-default-features` OK, `moev-core` `colw1` release 1/1, `gateway_tests` `ci-debug` 96/96, `test_colw1` release 5/5, todas las simulaciones `PASS`).

## Estado de `Qwen4-35B-A3B` PLE

Sin cambios en `D:\Models\ISTA-DASLab\Qwen4-35B-A3B-GSQ-RCO-GGUF`:
siguen presentes solo `Qwen4-35B-A3B-GSQ-RCO-IQ3_XXS-00001-of-00002.gguf` (14,47 GB)
y `mmproj-Qwen4-35B-A3B-BF16.gguf` (0,84 GB). La **parte 2/2 (tabla PLE)** no
está descargada todavía. No se modificó `D:\Models`.

## Límites honestos que permanecen abiertos

- `SLASH_QUORUM = 2` sigue fijo en código (no escalable aún a `3-de-5` en runtime).
- Los registros de claves (`audit_auditor_pubkeys`, `audit_delator_pubkeys`, `cluster_worker_pubkeys`) siguen siendo estáticos en configuración.
- El gateway es un TCB single-signer; `.sl.hwm` comparte directorio con `.moevlog` por defecto y no hay ancla externa ni multi-sig (documentado en `ADR-039`).
- `COLW1` registra y conserva el retiro en el ledger local del gateway; no ejecuta liquidación on-chain ni bancaria externa.
- Siguen pendientes fuera de `iter-93`: `MUT-L4` (overlap / PLE SSD Qwen4), `V1`, `B-4` (portátil 4–6 GB + FFI Linux `BONSAI_FFI_STANDARD_PASS`) y soak 24 h WAN.
