# Auditoría `iter-96a`/`96b` — `Q6-C3` fail-closed, `release.yml` 4/4 y primera medición real de `Qwen4-35B-A3B` + PLE en `Tesla T4`

- **Fecha:** 2026-12-25.
- **Base:** `main` en `a9f6bca` (`PR #80`, `iter-95`) → `9686631` (`PR #81`, `iter-96a`).

## 1. `iter-96a` (mergeada en `9686631`)

| Bloque | Resultado | Veredicto |
| --- | --- | --- |
| `Q6-C3` fail-closed (`validate_collateral_replay_strict`) | E2E `test_q6_c3_cols1_corrupto_en_log_rechaza_arranque_fail_closed` PASS (`ci-debug` 101/101, lib 33/33, `release` 1/1); CI `51815062413` **6/6** sin flakes | **PASS** |
| `release.yml` live (`dry_run=true`, sin tag) | Primer run `51814156875` detectó `--output-prefix` obsoleto en `cargo-cyclonedx` (corregido en PR #81). Segundo run **`51817378228`** sobre `9686631`: **4/4 `success`** (`dist-linux-x86_64` 14,57 MB, `dist-windows-x86_64` 11,13 MB, `dist-linux-aarch64` 449 KB, firma Sigstore OIDC + SLSA) | **PASS** |

## 2. `iter-96b` — Campaña real en Google Colab Pro (`Tesla T4`, 19m 47s, runtime desconectado y eliminado)

- **Evidencia bruta:** `evidence/iter96b-colab-t4-qwen4-ple.log` (`16.327 B`, SHA-256 `9de5b99bda224ec54ce81b90e68b761880c11f50d06f296b52a1d7d5814b21a7`, pin `pins/ITER96B_COLAB_T4_QWEN4_PLE_PROOF.sha256`).
- **Entorno:** `Tesla T4` (`15.360 MiB` total / `14.912 MiB` usable, driver `580.82.07`, CUDA runtime `12.8`, `sm_75`), `2 vCPU Xeon @ 2.00GHz`, `12 GiB` RAM, `236 GiB` disco, `rustc 1.100.1`, `llama.cpp` precompilado `b13712` (`0376b39f9`), repo `9686631`.
- **Modelo:** `Qwen4-35B-A3B-GSQ-RCO-IQ2_S-00001-of-00002.gguf` (`13 GiB`) + `ngram/Qwen4-35B-A3B-ngram-Q8_0.gguf` (`21 GiB`, symlink `*-00002-of-00002.gguf`); total **`35.135.872.512 B` / `56.376.690.560` params** (`qwen4exp 35B.A3B IQ2_S - 2.5 bpw`).

| Métrica | Predicción `moev placement` (`PLAN1`) | Medición real en `Tesla T4` (`-ngl 99`) | Notas |
| --- | --- | --- | --- |
| Capas en GPU | `41 / 41` (`n_cpu_moe = 0`) | `41 / 41` (`-ngl 99`) | **OK** |
| VRAM usada | `12.541 MiB` (con baseline `13.895 MiB`) | **`11.973 MiB`** (`2.940 MiB` libres) | Predicción conservadora (`+4,7 %`) |
| RAM con overhead | `15.610 MiB` (`fits_ram_with_overhead = false`) | **Arrancó y sirvió en `12 GiB` RAM** | Falso negativo del planner (la tabla `ngram` usa `mmap` en SSD) |
| SSD `read_bytes` | PLE en SSD | **`24.492.752.896 B` (`24,49 GB`)** leídos durante carga | Confirmado `mmap` desde disco |
| `pp512` (prefill 512) | — | **`99,25 ± 4,73 tok/s`** (`5,17 s`) | Muestras: `93,97`, `100,66`, `103,11` |
| `pp2048` (prefill 2048) | — | **`127,58 ± 4,21 tok/s`** (`16,06 s`) | Muestras: `122,74`, `130,36`, `129,64` |
| `tg128` (decode 128) | — | **`36,25 ± 0,79 tok/s`** (`3,53 s`) | Muestras: `35,35`, `36,76`, `36,66` |

- **Bugs reales detectados en vivo:**
  1. `GATEWAY_VERSION` en `/health` seguía hardcodeado en `"iter-72-final"` → corregido a `"iter-96b"` en este PR (`lib.rs`, `gateway_tests.rs`).
  2. `moev placement` marcó `fits_ram_with_overhead=false` en `12 GiB` aunque el modelo completo corrió en `Tesla T4` con `12 GiB` RAM vía `mmap` (pendiente recalibrar overhead PLE en `placement.rs`).
  3. `/v1/chat/completions` devolvió vacío (silenciado por `|| true` en el script); `/health` (`session_log_tamper_proof: true`, `hardware_class: "gpu-t4"`) y `/v1/audit/status` sí respondieron JSON válido.
- **Bloques saltados por el tope de presupuesto (`elapsed = 1187s >= 1080s`):**
  - `BLOQUE 2` (`t4-pair` `iter-58c` y `B-4` `bonsai_en_comite`) y `BLOQUE 3` (smoke 120 s `OLMoE`) **NO** se ejecutaron en esta sesión para respetar el límite estricto de 30 min. El runtime de Colab quedó **desconectado y eliminado** (`final_step_170.png`).

## 3. Siguientes pasos honestos
- Ejecutar `BLOQUE 2` (`t4-pair` + `B-4`) en una segunda sesión corta de Colab (~10 min) si se desea cerrar ambos gates Linux CUDA sin recompilar Qwen4.
- Recalibrar el overhead de RAM para `ngram`/`mmap` en `moev-core::placement`.
- Correr `scripts/soak_24h.sh` entre las 2 máquinas físicas del operador (como acordado).
- Auditoría externa independiente, tag `v0.1.0-alpha`, HSM físico, TEE real y `self_certifying_node_ids` (`iter-97/98+`).
