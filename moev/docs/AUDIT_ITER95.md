# Auditoría `iter-95` — Cierre `Q6` (`C1–C3`), Release multi-plataforma, `QUICKSTART.md` y Revisión interna

- **Fecha:** 2026-12-25.
- **Base:** `main` en `43722fc` (tras `PR #78` + `PR #79`, `iter-94`).
- **Rama:** `feat/iter95-beta-readiness-q6-release-onboarding`.
- **Decisión de alcance:** `self_certifying_node_ids` diferido explícitamente a `iter-96+`.

## Resultados por hipótesis

| Bloque | Predicción / criterio | Medición objetiva | Veredicto |
| --- | --- | --- | --- |
| `Q6-C1/C2/C3` | `from_quota` re-aplica todo `COLS1`; test de `COLS1` persistido sin `apply` en memoria hidrata exacto sin doble slash; `Result` de `apply_recorded_slash` documentado | `routes.rs:490-523` escanea `collateral_replay_records()` completo; `test_q6_c2_cols1_persistido_sin_apply_en_memoria_hidrata_al_reiniciar` PASS (`ci-debug` y `release`); `credit.rs:1632-1677` documentado en `SECURITY_REVIEW_ITER95.md` | **PASS** |
| Release multi-plataforma | `.github/workflows/release.yml` añade `windows-x86_64` y `linux-aarch64` musl con 100 % de actions SHA-pinned y sintaxis YAML válida | Validación YAML/pins en `evidence/iter95-beta-readiness.log` | **PASS** |
| Onboarding (`QUICKSTART.md`) | Guía de 5 pasos en raíz (roles `auditor` / `hybrid`, verificación `SHA256SUMS` + Sigstore, `MOEVLOG2`, `COLW1`, soak 24 h) enlazada desde `README.md` | `QUICKSTART.md` creado; `README.md`, `moev/README.md` y `moev/README.es.md` en `iter--95` | **PASS** |
| Harness soak 24 h | `scripts/soak_cluster.py` compila y responde `--help`; `scripts/soak_24h.sh` presente | `py_compile` + `--help` exit 0 en `evidence/iter95-beta-readiness.log` (ejecución real de 24 h pendiente de host dedicado) | **PASS** |
| Revisión interna de seguridad | Documento pre-beta con cierre `Q1–Q6`/`C1–C3`, threat model TCB y bloqueos honestos | `docs/SECURITY_REVIEW_ITER95.md` | **PASS** |

## Estado de `Qwen4-35B-A3B` PLE

Verificado en `D:\Models\ISTA-DASLab\Qwen4-35B-A3B-GSQ-RCO-GGUF`:
solo están presentes `Qwen4-35B-A3B-GSQ-RCO-IQ3_XXS-00001-of-00002.gguf`
(15.537.914.144 B ≈ 14,47 GiB) y `mmproj-Qwen4-35B-A3B-BF16.gguf`
(902.822.048 B ≈ 0,84 GiB). La **parte 2/2 (tabla PLE)** sigue sin
descargarse. No se modificó `D:\Models`.

## Límites honestos abiertos antes de producción general

- Sin auditoría externa independiente de terceros (la de `iter-95` es revisión interna).
- Sin ejecución real de 24 h WAN (`soak_24h.sh` supera el límite de 6 h de GitHub Actions).
- `release.yml` multi-plataforma se valida sintácticamente en PR; su ejecución completa ocurre en `workflow_dispatch` o al cortar un tag `v*`.
- `Qwen4-35B-A3B` parte 2/2 (PLE) no descargada.
- `self_certifying_node_ids` (`iter-96+`), TEE real, HSM físico y liquidación externa (`COLW1` es ledger local).
