# Auditoría `iter-96a` — `Q6-C3` fail-closed, ejecución real de `release.yml` y hallazgo `Qwen4` `ngram/`

- **Fecha:** 2026-12-25.
- **Base:** `main` en `a9f6bca` (`PR #80`, `iter-95`).
- **Rama:** `feat/iter96-c3-fail-closed-and-release-verify`.

## Resultados por bloque

| Bloque | Predicción / criterio | Medición objetiva | Veredicto |
| --- | --- | --- | --- |
| `Q6-C3` fail-closed al arrancar | Un `COLS1` firmado en `MOEVLOG2` pero lógicamente inválido (`slashed_milli > pending_milli`) debe abortar `AppState::from_config`, nunca ignorarse | `validate_collateral_replay_strict` en `AppState::from_config`; E2E `test_q6_c3_cols1_corrupto_en_log_rechaza_arranque_fail_closed` PASS (`ci-debug` 101/101, lib 33/33, `release` 1/1) | **PASS** |
| `release.yml` live (`dry_run=true`) | Confirmar si `workflow_dispatch` funciona sin tag y detectar fallos reales de empaquetado/firma | Run `51814156875` sobre `a9f6bca` (sin tag, `dry_run=true`): `windows-x86_64` **SUCCESS**, `linux-aarch64` musl **SUCCESS**, `linux-x86_64` compiló limpio en `3m10s` y falló en flag obsoleto `--output-prefix` de `cargo-cyclonedx` (corregido a `--override-filename sbom` en este PR) | **FIX EN PR** (re-ejecutar tras merge) |
| `Qwen4-35B-A3B` parte 2/2 (PLE/n-gram) | Verificar disponibilidad exacta en Hugging Face sin tocar `D:\Models` | `ISTA-DASLab/Qwen4-35B-A3B-GSQ-RCO-GGUF` **sí publica** la tabla compartida en `ngram/Qwen4-35B-A3B-ngram-Q8_0.gguf` (`21,76 GB`) y `ngram/Qwen4-35B-A3B-ngram-BF16.gguf` (`40,96 GB`); el README oficial indica colocarla junto a `*-00001-of-00002.gguf` renombrada a `Qwen4-35B-A3B-GSQ-RCO-IQ3_XXS-00002-of-00002.gguf` | **ENCONTRADA** (pendiente descarga autorizada) |

## Evidencia

- Local `Q6-C3`: `evidence/iter96-c3-fail-closed.log` — SHA-256 `34f43aba945c8b63bde6e10979a48b628140b0c39b066283a410b3c9151c94bc` (`fmt=0`, `clippy` pedantic/nursery `0`, `no-default-features` OK, `moev-gateway` lib `33/33`, integración `101/101`, `test_q6_c3` release `1/1`).
- Run `release.yml` inicial (`dry_run=true`): `51814156875` (`windows-x86_64` OK, `linux-aarch64` OK, `linux-x86_64` fallo en `--output-prefix` de `cargo-cyclonedx`).

## Bloqueos que siguen abiertos tras `iter-96a`

- **Descarga de `Qwen4-35B-A3B` n-gram/PLE (`21,76 GB` `Q8_0` o `40,96 GB` `BF16`):** no se modificó `D:\Models`; pendiente de autorización/descarga del operador.
- **Soak 24 h WAN:** requiere host dedicado (`scripts/soak_24h.sh` listo; GitHub Actions limita cada job a 6 h).
- **Auditoría externa independiente, HSM físico, TEE real y `self_certifying_node_ids` (`iter-96+`/`98+`).**
