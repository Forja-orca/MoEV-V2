# Auditoría `iter-94` — Hardening `COLW1` + `MUT-E10` + `MUT-L4` Overlap + `DOC-94`

- **Fecha:** 2026-12-25.
- **Base:** `main` en `65ccb3b` (`PR #76` + `PR #77`, `iter-93`).
- **PRs atómicos:**
  - **PR-A (`E-94a`, `E-94b`, `MUT-E10`, `ADR-041`):** PR [#78](https://github.com/Forja-orca/MoEV-V2/pull/78), squash `a569194`, CI `51725068114` **6/6 `success`**.
  - **PR-B (`MUT-L4`, `DOC-94`, `ADR-042`):** pipeline de prefill chunkizado con solapamiento en `moev-prefill::overlap` y sincronización de portadas (`README.md`, `moev/README.md`, `moev/README.es.md`).

## Resultados por hipótesis

| Hipótesis | Predicción | Medición | Veredicto |
| --- | --- | --- | --- |
| PR-A `E-94a` (`COLW1` sin clock skew futuro) | `0 / 100` intentos `+1..+300 s` adelantan maduración de 24 h | `skew_attempts=100 early_accepted=0` en `sim_iter94_quorum_hardening.py`; E2E `test_colw1_ts_futuro_no_adelanta_maduracion` PASS | **PASS** |
| PR-A `E-94b` (lock TOCTOU + conflicto entre registros) | Conflictos de `pubkey` rechazados en `validate()` y `POST /v1/earnings/withdraw`; `pending_slash_challenges` re-verificado bajo `collateral_write_lock` | `registry_conflicts_detected=1` en simulación; `cross_registry_pubkey_conflict_rejected` + `test_colw1_conflicto_pubkey_entre_registros_rechazado` PASS | **PASS** |
| PR-A `MUT-E10` (`audit_slash_quorum` configurable) | Quórum `3-de-5` no slashea con 2 veredictos (ni tras reinicio), sí con el 3.º; `p=0,30`: pool 5 `47,18 % → 16,31 %` | `test_mut_e10_slash_quorum_configurable_3_de_5` + `audit_slash_quorum_validation_and_toml` + `sim_iter94_quorum_hardening.py` PASS | **PASS** |
| PR-B `MUT-L4` (`moev-prefill::overlap`) | `W=1`: `1.264 → 954 ms` (`−24,5 %`); `W=4`: `316 → 246 ms` (`−22,1 %`); misma raíz Merkle RFC 6962; reducción real `>= 18 %` | `sim_iter94_overlap_prefill.py` exacto vs eventos discretos (`SIM_ITER94_PR_B_PASS`); 3 unit tests `overlap_*` PASS en `ci-debug` y `release` | **PASS** |
| PR-B `DOC-94` (sincronización de portadas) | Portada raíz y `moev/README*.md` reflejan `iter-94`, `moev-banner-latency.jpg`, amortización `786 TFLOP`, `MOEVLOG2`, `DELA1`, `COLW1`, `MUT-E10` y `overlap` | Actualizados `README.md`, `moev/README.md`, `moev/README.es.md` (UTF-8 sin BOM, LF) | **PASS** |

## Evidencia

- PR-A (`E-94a`, `E-94b`, `MUT-E10`): `evidence/iter94-hardening-quorum.log` — SHA-256 `a0f83ebce0f4f6bb8beec27f32d7b362fb427d69cf007c1368924f5ccf83a897` (CI `51725068114` 6/6: Miri 17m14s, gates 9m33s tras rerun de flake de 15 s en `daemon_quic_loopback`, aarch64 QEMU 8m32s, Windows MSVC 5m13s, consensus 1m27s, cargo-audit 18s).
- PR-B (`MUT-L4`, `DOC-94`): `evidence/iter94-overlap-readme.log` — SHA-256 `325ef031889ae8e33c23700227929b0ec1d625e5bc02a593aa9f7fc9bafdc0d0` (`fmt=0`, `clippy` pedantic/nursery `0`, `no-default-features` OK, workspace `ci-debug` 11/11 crates OK, `release` `moev-core`/`moev-prefill`/`moev-gateway` OK, todas las simulaciones Python `PASS`).

## Estado de `Qwen4-35B-A3B` PLE

Sin cambios en `D:\Models\ISTA-DASLab\Qwen4-35B-A3B-GSQ-RCO-GGUF`: solo están presentes la parte 1/2 (`00001-of-00002.gguf`, 14,47 GB) y `mmproj-Qwen4-35B-A3B-BF16.gguf` (0,84 GB). La **parte 2/2 (tabla PLE)** sigue sin descargarse.

## Límites honestos que permanecen abiertos

- Los registros de claves (`audit_auditor_pubkeys`, `audit_delator_pubkeys`, `cluster_worker_pubkeys`) siguen siendo estáticos en configuración.
- El gateway sigue siendo un TCB single-signer con `.sl.hwm` en el mismo directorio que `.moevlog` (`ADR-039`).
- `COLW1` liquida y conserva el retiro en el ledger local; no ejecuta liquidación on-chain ni bancaria externa.
- `moev-prefill::overlap` está probado con modelo analítico, simulación de eventos discretos y ejecución concurrente en CPU; faltan mediciones de solapamiento sobre GPU/QUIC multi-host.
- Siguen pendientes: `Qwen4-35B-A3B` parte 2/2 (PLE), multi-host WAN (>2 nodos), soak 24 h WAN, TEE real, auditoría externa y `B-4` (`BONSAI_FFI_STANDARD_PASS`).
