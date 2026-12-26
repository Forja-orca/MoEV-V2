# Auditoría `iter-97a`/`97b` — RAM privada `mmap`, catálogo `qwen4-35b-a3b`, prerelease y campaña corta `Tesla T4` (`BLOQUE 2` + `BLOQUE 3`)

- **Fecha:** 2026-12-26.
- **Base:** `main` en `3e5cc4d` (`PR #82`, `iter-96b`) → `349c8b5` (`PR #83`, `iter-97a`).

## 1. `iter-97a` (mergeada en `349c8b5`)

| Bloque | Cambio | Evidencia / CI | Veredicto |
| --- | --- | --- | --- |
| `moev placement` (RAM privada vs `mmap`) | Añadidos `ram_private_bytes` / `fits_ram_private` en `moev-core::placement` (`ram_planned_bytes + cuda_context_ram_bytes`) sin alterar `ram_with_overhead_bytes` / `fits_ram_with_overhead` (`ADR-029`). Expuestos en `moev placement` (`ram_private_mib`, `fits_ram_private`). | Test `coste_qwen4_t4_12gb_ram_cabe_en_ram_privada_con_mmap_ple` PASS (`112/112` `moev-core`) | **PASS** |
| `moev-gateway` (`qwen4-35b-a3b` + fail-closed) | Añadidos `"qwen4-35b-a3b"` y `"Qwen/Qwen4-35B-A3B"` a `ModelClass::from_name`, validación fail-closed del catálogo en `GatewayConfig::validate()`, entrada en `config/models.toml` (`verified_on_local_disk = false`) y `GATEWAY_VERSION = "iter-97"`. | `model_class_resuelve_qwen4_35b_a3b`, `config_rechaza_modelo_desconocido_en_models`, `test_iter97_qwen4_35b_a3b_sirve_chat_completions_con_recibo` PASS (`35/35` lib, `102/102` integración) | **PASS** |
| Higiene pre-release (sin cortar tag) | Añadido `prerelease: ${{ contains(github.ref_name, '-') }}` en `.github/workflows/release.yml` y portada `README.md` sincronizada a `iter-97`. | `evidence/iter97a-placement-gateway-fix.log`; CI `51873807432` **6/6** sin flakes (Miri 15m26s, gates 12m5s, aarch64 QEMU 10m54s, Windows MSVC 4m27s, consensus 1m21s, cargo-audit 20s) | **PASS** |

## 2. `iter-97b` — Sesión corta Google Colab Pro (`Tesla T4`, `592 s` / `9m 52s`, runtime desconectado y eliminado)

- **Evidencia bruta:** `evidence/iter97b-colab-t4-b2-b3.log` (`14.270 B`, SHA-256 `652b3cf6b27ac010346865df9963ef19322d2fa9ec65bbec6b30b0164ce94295`, pin `pins/ITER97B_COLAB_T4_B2_B3_PROOF.sha256`).
- **Entorno:** `Tesla T4` (`15360 MiB`, driver `580.82.07`, CUDA `13.0`), `2 vCPU Xeon @ 2.00GHz`, `12 GiB` RAM, `rustc 1.100.1`, `llama-b13712` (`0376b39f9`), repo `349c8b539d3e5bbaa53021ee9affb7b3b4ca1aa9`.
- **Cierre de runtime:** verificado visualmente en `final_step_135.png` (`Volver a conectar  T4`, sin barras de RAM/Disco activas).

| Bloque | Resultado medido | Veredicto |
| --- | --- | --- |
| **BLOQUE 0** (entorno + `llama-b13712` + Rust `1.100.1`) | Completado en `37 s`. | **PASS** |
| **BLOQUE 2** (`t4-pair` `iter-58c` + `B-4` `bonsai_en_comite`) | Los 3 GGUF descargaron con SHA-256 exactos (`olmoe` `8c310f14...`, `qwen2.5` `9ee36184...`, `Ternary-Bonsai-2-9B-Q2_0` `1f884aa5...`). **CMake falló con `RC=2`** (`Could not find RDMACM_LIB using the following names: rdmacm` en `ggml/src/ggml-rpc/CMakeLists.txt:48`). Tests `t4-pair` y `B-4` **saltados** por el script (`[B2 TESTS SKIPPED] CMAKE_RC=2 elapsed=164s`). | **NO CERRADO (causa raíz identificada)** |
| **BLOQUE 3** (`OLMoE` CUDA + `moev-gateway` `iter-97` + `soak_cluster.py` `120 s`) | `moev-gateway` compilado en `3m 17s` (`RC=0`). `GET /health` → HTTP `200` (`version: "iter-97"`, `session_log_tamper_proof: true`, `hardware_class: "gpu-t4"`). El smoke explícito `/v1/chat/completions` e `iters 1..30` devolvieron HTTP `502` por `llama-server /apply-template: status code 503` (servidor aún cargando `OLMoE`). **`iter 31` (`elapsed_s=133.29`) devolvió HTTP `200`, `latency_ms=73109.07`, `receipt_id="rcpt-e4851be6cb94f1e7"`, `receipt_sig_verified=true` (`ed25519`), `saldo_milli=9999996` (`saldo_monotonic_non_increasing: true`), RSS `moev-gateway` `6.6 MB`.** | **PARCIAL (`1/31` OK tras warmup)** |

### Causas raíz descubiertas y fixes exactos para el siguiente run corto
1. **`BLOQUE 2` (`cmake` `RC=2`):** `moev-ffi` no requiere `GGML_RPC=ON` para `gpu_en_comite` ni `bonsai_en_comite`; pasar **`-DGGML_RPC=OFF`** elimina la dependencia `librdmacm-dev` en Colab.
2. **`BLOQUE 3` (`HTTP 502` / `503` en warmup):** el bucle de espera de `llama-server` solo comprobó hasta 90 s sin exigir HTTP `200` antes de lanzar `moev-gateway` y `soak_cluster.py` (lo que también explica el smoke vacío silenciado por `|| true` en `iter-96b`). Exigir `/health` HTTP `200` antes de iniciar el soak garantiza medir el estado en régimen estacionario.

## 3. Veredicto honesto sobre `v0.1.0-alpha`
**NO-GO todavía para cortar el tag `v0.1.0-alpha`** (no se ha cortado ningún tag):
- Siguen **abiertos** `t4-pair` (`iter-58c`) y `B-4` (`BONSAI_FFI_STANDARD_PASS`).
- El smoke CUDA de `soak_cluster.py` solo completó `1/31` peticiones OK por el `503` de carga inicial (hay que repetir tras esperar `/health` `200`).
- Siguen pendientes fuera de Colab: `soak_24h.sh` entre las ≥2 máquinas físicas del operador, descarga local de `Qwen4-35B-A3B` parte 2/2 (PLE) en `D:\Models`, auditoría externa independiente, `self_certifying_node_ids`, HSM y TEE real.
