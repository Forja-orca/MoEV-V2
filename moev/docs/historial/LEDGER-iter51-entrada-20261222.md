# LEDGER — iter-51 (2026-12-22): Q2 cerrado en CI (linux-aarch64/Q5), `pentest_relay` sin `TIME_WAIT`, config estricta y endurecimientos del gateway

## Qué se cerró

1. **Mutaciones F-51-01..F-51-06** — detalle completo, referencias y verificación en
   [`docs/AUDIT_ITER51.md`](../AUDIT_ITER51.md):
   - **F-51-01 (hueco Q2)**: el job `linux-aarch64` (selftest de `moev` musl estático bajo
     `qemu-aarch64-static` + comparación de canonicidad `Q5_RECEIPT_FINAL` x86_64 vs
     aarch64) se copia a `.github/workflows/ci-raiz.yml` de la raíz (`working-directory:
     moev`, toolchain 1.100.1), donde GitHub sí lo ejecuta. Aviso en
     `moev/.github/workflows/ci.yml` (no corre desde la raíz). `workflow_dispatch` añadido.
   - **F-51-02 (`pentest_relay` en Windows)**: nuevo `accept_with_limit_idle` (accept no
     bloqueante + `idle_timeout`) con tests; el test de 10 000 conexiones usa cierre PASIVO
     del cliente (espera FIN del servidor → sin `TIME_WAIT` en puertos efímeros del cliente),
     reintento acotado y aserciones exactas (`abiertas=10 000`, `aceptadas=64`,
     `rechazadas=9 936`). `accept_with_limit` bloqueante se conserva y se prueba aparte.
   - **F-51-03 (`config.rs` estricto)**: `#[serde(deny_unknown_fields)]` en `ConfigFile` y
     `QuotaSection`. Las claves planas `quota_mode` / `quota_log_path` /
     `quota_initial_milli` (usadas por la config del smoke de iter-50 y antes ignoradas en
     silencio) y un typo como `moed` ahora hacen fallar el arranque. Tests: rechazo de clave
     plana y de typo en `[quota]`, y carga de las 5 `config/gateway.*.toml`.
   - **F-51-04 (timeout)**: restaurado el `.timeout(timeout_secs)` GLOBAL en `complete()`
     (iter-50 lo había quitado también ahí aunque su doc decía «global en complete()`»);
     `stream()` mantiene `timeout_read` por lectura (idle por chunk). Comentarios corregidos.
   - **F-51-05 (entrada)**: `max_tokens = 0` → 400 `invalid_request` en chat y `/message`;
     `prompt` de `/message` > 1 MiB → 400; aviso por stderr si falla persistir un receipt
     no-stream.
   - **F-51-06 (docs/smoke)**: doc de `receipts.rs` precisa: una hoja Merkle por chunk
     emitido (delta SSE; texto completo en no-stream) y `token_count` = tokens facturados.
     `scripts/smoke-olmoe-gateway.sh` registra ahora `sse_receipt_id`,
     `sse_receipt_token_count`, `sse_receipt_cu_used_milli` y `sse_receipt_pubkey_hex`.
2. **Verificación local en verde** (`D:/cargo-target/moev-iter48`, aislado de la demo viva
   `8080/8087`):
   - `evidence/iter51-workspace-gates.log` (`61 164 B`, LF, 0 CR, 0 fugas, sha256
     `bdb217b8…e3e529e`): `FMT_CHECK_EXIT=0`, `CLIPPY_EXIT=0` (`--workspace --all-targets`,
     pedantic + nursery), `TEST_CIDEBUG_EXIT=0` (**69 suites, 300 passed, 0 failed,
     2 ignored**), `TEST_RELEASE_CORE_EXIT=0` (**45 suites, 242 passed, 0 failed**; incluye
     ya `pentest_relay` y pipelines de relay), `PHYSICS_EXIT=0`, `RPC_SIM_EXIT=0`,
     `PINS_EXIT=0` (`PINS_OK=9/9`).
   - `evidence/iter51-pentest-relay-timewait.log` (`8 774 B`, LF, 0 CR): 4 corridas seguidas
     (ci-debug ×2, release ×2): en las 4 `6 passed; 0 failed` y
     `conectadas=10000 fallos=0 aceptadas=64 rechazadas=9936`.
   - **Prueba real OLMoE-1B Instruct + gateway iter-51** (`127.0.0.1:8092/8093`):
     `evidence/iter51-olmoe-gateway-real.log` (`13 129 B`, LF, 0 CR, 0 fugas, sha256
     `8d30b2e6…f6e00adf6d`, pin `pins/ITER51_OLMOE_GATEWAY_PROOF.sha256`): HTTP
     200/401/200/200/200, `version: iter-51-hardened-verified`,
     `sse_receipt_token_count: 32`, `sse_receipt_cu_used_milli: 12`, `ledger_bytes=1718`,
     `SMOKE_OLMOE_GATEWAY_OK`, `key_leak_check_sk_moev_occurrences=0`. Config con
     `volatile_keys = true` y `[quota]` (no toca el keychain del operador).
   - **Prueba real de endurecimiento** (`evidence/iter51-gateway-hardening-real.log`,
     `2 243 B`, LF, 0 CR): config plana → exit 1; typo en `[quota]` → exit 1;
     `max_tokens=0` → 400 en chat y `/message`; prompt > 1 MiB → 400; petición válida con
     backend caído → 502; `GATEWAY_HARDENING_REAL_OK`.
3. **CI real (Q2)**: primera corrida del workflow `ci-raiz` con el job `linux-aarch64`
   añadido en este commit; el resultado se registra en el commit de evidencia siguiente
   (`evidence/iter51-ci-aarch64-run.log`).

## Límites honestos (abierto fuera de este host)

- Sin prueba física en 2+ máquinas distintas LAN/WAN (solo loopback TCP hasta la fecha).
- Sin soak continuo 24 h de reloj de pared (último real: 60,51 s en `iter-47`).
- Sin quotes hardware reales TPM2/SEV/TDX ni enlace C++ de `prima.cpp`.
- `qwen3-235b-a22b` y `Qwen/Qwen4-35B-A3B` no descargados ni medidos.
- El job `linux-aarch64` no se ejecutó localmente en este host Windows (sin qemu/Linux);
  se valida en el runner de GitHub tras el push.
- Los jobs de plataforma (`windows-msvc`, `windows-gnu`, `android-*`, `miri`, `fuzz`) siguen
  solo en `moev/.github/workflows/ci.yml`, que no corre automáticamente desde la raíz.
- La demo viva local del operador (`8080/8087`, binarios iter-47) permanece intacta.
- **Q6** (repo canónico `MoEV-V2` privado vs `MoEV` público): pendiente de decisión
  explícita del operador.
