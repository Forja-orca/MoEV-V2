# Auditoría de ojos nuevos — iter-51 (2026-12-22): cierre de Q2 en CI, robustez de `pentest_relay` en Windows, config estricta y endurecimientos del gateway

Partiendo de `iter-50` (`1bc1c13`), se releen los 11 crates, la CI y la evidencia, se
investigan las causas técnicas (timeouts de `ureq` 2.x, agotamiento de puertos efímeros
`TIME_WAIT` en Windows, config estricta con serde y ubicación de los workflows de GitHub
Actions) y se ejecutan las mutaciones F-51-01..F-51-06. La verificación usa tests, el
binario release aislado en loopback (`127.0.0.1:8092/8093`, sin tocar la demo viva del
operador en `8080/8087`) y la ejecución real de CI tras el push.

## 1. Mutaciones aplicadas (F-51-01..F-51-06)

| ID | Sev | Archivo | Defecto / brecha real | Base técnica / literatura | Fix aplicado | Verificación |
| --- | --- | --- | --- | --- | --- | --- |
| F-51-01 | P1 (hueco Q2) | `.github/workflows/ci-raiz.yml` (raíz), `moev/.github/workflows/ci.yml` (aviso) | El job `linux-aarch64` con QEMU (canonicidad Q5 `Q5_RECEIPT_FINAL` x86_64 == aarch64) vivía solo en `moev/.github/workflows/ci.yml:47-84`. GitHub solo lee `.github/workflows/` de la RAÍZ del repo, así que la canonicidad cross-arch no se verificaba en CI. | GitHub Docs, *Workflow syntax for GitHub Actions*: «You must store workflow files in the `.github/workflows` directory of your repository» (docs.github.com/actions/reference/workflows-and-actions/workflow-syntax); *Triggering a workflow*: GitHub busca en `.github/workflows` de la raíz. | Job `linux-aarch64` copiado a `ci-raiz.yml` (`working-directory: moev`, toolchain 1.100.1, target `aarch64-unknown-linux-musl` estático con `rust-lld`): selftest de `moev` bajo `qemu-aarch64-static`, build nativo y aarch64 del ejemplo `receipt_canonical`, comparación de `Q5_RECEIPT_FINAL` y artefactos. Aviso en `moev/.github/workflows/ci.yml` de que no corre desde la raíz. `workflow_dispatch` añadido a `ci-raiz.yml`. | `YAML_OK jobs=['consensus-ci-debug','gates','linux-aarch64']`; ejecución real en CI tras el push (ver §4 y `evidence/iter51-ci-aarch64-run.log`). |
| F-51-02 | P1 (test) | `crates/moev-relay/src/lib.rs`, `crates/moev-relay/tests/pentest_relay.rs` | `pentest_relay_resource_exhaustion` abría 10 000 conexiones loopback con el cliente cerrando primero: cada corrida dejaba ~10 000 puertos efímeros del cliente en `TIME_WAIT` (rango Windows 49152–65535 = 16 384 puertos; `TIME_WAIT` 120–240 s). Al encadenar `ci-debug` + `release`, `connect()` empezaba a fallar, el bucle lo ignoraba (`if connect.is_ok()`) y `accept_with_limit` quedaba bloqueado esperando exactamente 10 000 accepts. | Microsoft Learn, *Detecting ephemeral port exhaustion* y *TCP/IP port exhaustion troubleshooting* (16 384 puertos, `TIME_WAIT` 120–240 s); ServerFramework, *TIME_WAIT and its design implications* (cierre con RST vía `SO_LINGER 0`; no disponible estable en std: `tcp_linger` #88494). | Nuevo `accept_with_limit_idle` (accept no bloqueante + `idle_timeout`; nunca bloquea para siempre) con tests unitarios; en `pentest_relay` el cliente espera el FIN del servidor (cierre PASIVO → el cliente no entra en `TIME_WAIT`), reintenta con deadline de 60 s y exige `abiertas=10 000`, `aceptadas=64`, `rechazadas=9 936`. `accept_with_limit` bloqueante se conserva y se prueba con 5 conexiones. | `evidence/iter51-pentest-relay-timewait.log`: 4 corridas seguidas (`ci-debug`×2 + `release`×2), en las 4 `6 passed; 0 failed` y `conectadas=10000 fallos=0 aceptadas=64 rechazadas=9936`. El `TIME_WAIT` del host subió de ~9 000 a ~40 000 sockets (lado servidor, puerto del listener) sin impedir las conexiones del cliente. |
| F-51-03 | P2 | `crates/moev-gateway/src/config.rs` | `ConfigFile` y `QuotaSection` sin `#[serde(deny_unknown_fields)]`: las claves desconocidas se ignoraban en silencio. Caso REAL: la config del smoke de iter-50 tenía `quota_mode`, `quota_log_path` y `quota_initial_milli` planos (no existen: la cuota vive en `[quota]`) y el gateway arrancó con el ledger por defecto; un typo `moed = "volatile"` también se ignoraba. | serde.rs, *Container attributes*: `deny_unknown_fields` «Always error during deserialization when encountering unknown fields»; práctica fail-fast en configuración escrita por humanos. | `#[serde(deny_unknown_fields)]` en `ConfigFile` y `QuotaSection`; doc de `load_from_str`; tests `config_rechaza_claves_desconocidas_flat_y_en_quota` y `configs_de_referencia_cargan_con_esquema_estricto` (las 5 `config/gateway.*.toml`). | Tests + prueba real con binario release (`evidence/iter51-gateway-hardening-real.log`): `bad_flat_exit=1` (`unknown field quota_initial_milli`), `bad_quota_typo_exit=1` (`unknown field moed`). |
| F-51-04 | P2 | `crates/moev-gateway/src/backend.rs` | iter-50 quitó `.timeout(...)` de `complete()` y de `stream()`, pero la doc decía «global en `complete()`» y `complete()` tenía un comentario «Streaming SSE». En `ureq` 2.x `timeout_read` es un timeout por lectura de socket (`SO_RCVTIMEO`, se reinicia en cada lectura) y `.timeout()` es el único límite global del pedido. | `ureq` 2.12.1 `agent.rs`: «Timeout for the individual reads of the socket» frente a «Timeout for the overall request… takes precedence over `.timeout_read()`». | Restaurado `.timeout(Duration::from_secs(self.timeout_secs))` en `complete()` (no-stream = timeout global); `stream()` sigue sin timeout global y usa el `timeout_read` del agente (idle por chunk); comentarios corregidos. | Test de backend con mock HTTP (`chat_backend_envia_stop_seed_y_usa_tokens_evaluated`) y smoke SSE real de iter-51. |
| F-51-05 | P3 | `crates/moev-gateway/src/routes.rs` | `validar_peticion` aceptaba `max_tokens: 0` (hold 0 y `n_predict: 0` al backend; OpenAI exige ≥1); `/message` no limitaba `prompt` a 1 MiB ni rechazaba `max_tokens = 0`; el fallo al persistir el receipt no-stream se descartaba sin aviso (en stream sí avisaba). | OWASP LLM06 (límites de entrada) y contrato de facturación de iter-49. | `max_tokens = 0` → 400 `invalid_request` en chat y `/message`; `prompt` de `/message` > 1 MiB → 400; aviso por stderr si falla `record_receipt_json` en no-stream; tests en `validacion_rechaza_parametros_fuera_de_contrato` y `message_rechaza_prompt_gigante_y_max_tokens_cero`. | Tests + prueba real release: `chat_max_tokens_0_status=400`, `message_max_tokens_0_status=400`, `message_prompt_over_1mib_status=400`; una petición válida con el backend caído llega al backend y devuelve 502 `backend_error`. |
| F-51-06 | P3 | `crates/moev-gateway/src/receipts.rs`, `scripts/smoke-olmoe-gateway.sh` | La doc decía «hoja por chunk/token» y «firmados por token»: en realidad hay una hoja Merkle por CHUNK emitido (cada delta SSE; una sola hoja con el texto completo en no-stream). El smoke no registraba en el log el receipt SSE final (tokens y mCU). | Honestidad documental (F-15 de iter-49). | Doc del módulo y de `merkle_root_for_tokens` precisas (`token_count` = tokens facturados reales o estimados); el smoke imprime `sse_receipt_id`, `sse_receipt_token_count`, `sse_receipt_cu_used_milli` y `sse_receipt_pubkey_hex`. | `evidence/iter51-olmoe-gateway-real.log`: `sse_receipt_token_count: 32`, `sse_receipt_cu_used_milli: 12`, coherente con `llama-server task 37 eval time … 32 tokens`. |

## 2. Correcciones sobre afirmaciones de iter-50

- **`complete()` y timeout global**: iter-50 afirmó que `complete()` conservaba el timeout
  global, pero el diff de `backend.rs` mostraba que `.timeout(...)` se había quitado también
  de `complete()`. Restaurado en F-51-04.
- **Config del smoke de iter-50**: usaba claves planas `quota_mode` / `quota_log_path` /
  `quota_initial_milli` que se ignoraron en silencio (arrancó con `moev-session.moevlog` en
  el cwd y cuota por defecto). No invalida su medición de facturación SSE (el ledger por
  defecto registró el consumo y los receipts), pero sí era un fallo de configuración
  silencioso. F-51-03 lo convierte en error de arranque. La config de iter-51 usa `[quota]`
  y `volatile_keys = true` para no tocar el keychain del operador.
- **`pentest_relay` «no bloquea»**: en iter-50 se anotó como flakiness sin arreglar; en
  iter-51 se corrige la causa raíz y se prueba con 4 corridas seguidas (ci-debug + release).

## 3. Verificación local (host Windows MSVC, `D:/cargo-target/moev-iter48`)

- `evidence/iter51-workspace-gates.log` (`61 164 B`, LF, 0 CR, 0 fugas, sha256
  `bdb217b8394d9b8f48dacbe6f43c0e28210016afd0451b6743075efe3e3e529e`):
  `FMT_CHECK_EXIT=0`, `CLIPPY_EXIT=0` (`--workspace --all-targets`, pedantic + nursery),
  `TEST_CIDEBUG_EXIT=0` (**69 suites, 300 passed, 0 failed, 2 ignored**; +5 tests frente a
  iter-50), `TEST_RELEASE_CORE_EXIT=0` (**45 suites, 242 passed, 0 failed**; +4 suites y
  +13 tests: incluye ya `pentest_relay` y los pipelines de relay en release),
  `PHYSICS_EXIT=0` (`VERIFY_PHYSICS_PASS`), `RPC_SIM_EXIT=0` (`RPC_NET_SIM_ASSERT_PASS`),
  `PINS_EXIT=0` (`PINS_OK=9/9`).
- `evidence/iter51-pentest-relay-timewait.log` (`8 774 B`, LF, 0 CR, sha256
  `38e552d0adb0caf30631a01f68bac48ef74449091289eb04680504e046b516c5`): 4 corridas seguidas
  (ci-debug ×2, release ×2), todas `6 passed; 0 failed` y
  `conectadas=10000 fallos=0 aceptadas=64 rechazadas=9936`.
- `evidence/iter51-olmoe-gateway-real.log` (`13 129 B`, LF, 0 CR, 0 fugas, sha256
  `8d30b2e6b26f251b356a6cd54609416eb9eeb0cfba3bfae3cfc4b2f6e00adf6d`, pin
  `pins/ITER51_OLMOE_GATEWAY_PROOF.sha256`): OLMoE-1B-7B Instruct Q4_K_M (solo lectura,
  `8c310f14…`) + `llama-server 7de1119fa` + `moev-gateway` release iter-51 en 8092/8093:
  HTTP 200/401/200/200/200, `version: iter-51-hardened-verified`, `SMOKE_OLMOE_GATEWAY_OK`,
  `sse_receipt_token_count: 32`, `sse_receipt_cu_used_milli: 12`, `ledger_bytes=1718`,
  `key_leak_check_sk_moev_occurrences=0`.
- `evidence/iter51-gateway-hardening-real.log` (`2 243 B`, LF, 0 CR, sha256
  `b9f9870c1f3217f1849d0bdf871118d6c0c6d0727576e9d5ee9ddb540428eead`): config plana →
  exit 1, typo en `[quota]` → exit 1, `max_tokens=0` → 400 en chat y `/message`, prompt
  > 1 MiB → 400, petición válida con backend caído → 502, `GATEWAY_HARDENING_REAL_OK`.
- Binario release usado en ambos logs: `moev-gateway.exe` sha256
  `ec520a1c62a90cf8f00492f7fe4bcc45d53d61b3aeaa97f1b1c2ab2d11685667`.

## 4. Corrida CI real (hueco Q2 cerrado)

- **Run `51129064331`** (workflow `ci-raiz`, push de
  `c05d9efa482e0cfdb5e01f5cc4ab23bf6126125b` a `main`,
  <https://github.com/Forja-orca/MoEV-V2/actions/runs/51129064331>):
  `status=completed`, `conclusion=success` (2026-12-22T17:55:12Z → 18:05:16Z).
  - `moev-consensus en perfil ci-debug`: **success** (11 suites, 28 passed, 0 failed).
  - `gates`: **success** (114 suites, **542 passed, 0 failed**, 2 ignored;
    `VERIFY_PHYSICS_PASS`, `RPC_NET_SIM_ASSERT_PASS`; **9/9 pins** OK en ese commit). Los
    totales coinciden con la suma local: ci-debug (69 suites / 300 passed) + release core
    (45 suites / 242 passed) = 114 suites / 542 passed.
  - `linux-aarch64` (job nuevo, 2m03s): **success** —
    `SELFTEST OK | k=4 rondas=10 tokens=40 α=1.000 b=4.00 receipts=40 recomputo=10 storage=ok ffi=ok root=eb66a86cc9321ed3`
    y `Q5_RECEIPT_FINAL=e0c7131d6594363fff5f3010fe07007a74a336a71ed9df914bed1973feeb0c86`
    **idéntico** en `x86_64` y en `aarch64` bajo `qemu-aarch64-static`
    (`Q5_RECEIPT_FINAL_MATCH=1`).
- Evidencia capturada con `gh run view` y `gh api .../actions/jobs/<id>/logs`:
  `evidence/iter51-ci-aarch64-run.log` (`2 620 B`, LF, 0 CR, 0 fugas, sha256
  `ad66d8812243e38bb3d808715f84bbc4668f4d73d38eb6391c26ae1ca955f1cf`, pin
  `pins/ITER51_CI_AARCH64_PROOF.sha256`); `ci-raiz.yml` verifica ya **10/10 pins**.

## 5. Límites honestos y backlog

- Sin prueba física en 2+ máquinas distintas LAN/WAN (solo loopback TCP).
- Sin soak continuo 24 h de reloj de pared (último real: 60,51 s en iter-47).
- Sin quotes hardware reales TPM2/SEV/TDX ni enlace C++ de `prima.cpp`.
- `qwen3-235b-a22b` y `Qwen4-35B-A3B` no descargados ni medidos.
- `windows-msvc`, `windows-gnu`, `android-*`, `miri`, `fuzz` y `rss-gate` siguen solo en
  `moev/.github/workflows/ci.yml` (no corren automáticamente); el CI activo es Linux x86_64
  + Linux aarch64 (QEMU).
- El job `linux-aarch64` se validó por YAML y, en el push, por ejecución real en el runner
  de GitHub; no se ejecutó localmente en este host Windows (sin qemu/Linux).
- Backlog sin cambios: voto por vista con QC/lock, tokenizador real, transparency log
  RFC 6962, `insert_lru` cableado a `insert_attested`/promoción desde `replacements`,
  rechazo de JSON malformado con formato OpenAI, multi-máquina, soak 24 h.
- **Q6** (repo canónico `MoEV-V2` privado vs `MoEV` público): pendiente de decisión
  explícita del operador.
