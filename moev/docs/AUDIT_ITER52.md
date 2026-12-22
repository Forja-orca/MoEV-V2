# Auditoría y cierre RC — iter-52 (2026-12-22): respuestas P1–P4, cierre de F-51-07 y nueva portada científica

Partiendo de `iter-51` (`d786ee2`, CI `51129064331` y `51132037440` en verde), se cierran las 4 aclaraciones de la revisión (**P1–P4**), se implementa completo el backlog **`F-51-07`** en código de producción y se sustituye `moev/docs/moev-hero.png` por una portada fotográfica/científica de nivel editorial (sin texto ni estilo dibujo).

## 1. Respuestas exactas a P1–P4

- **P1 (workflow duplicado `moev/.github/workflows/ci.yml`)**: archivado íntegramente como referencia histórica en [`docs/historial/ci-legacy-moev-subdir.yml.txt`](historial/ci-legacy-moev-subdir.yml.txt) (`14.093 B`, LF, 0 CR) y **eliminado** de `moev/.github/workflows/ci.yml` (y retirado el directorio `moev/.github/` vacío). El único workflow ejecutable es `.github/workflows/ci-raiz.yml` en la raíz del repo (`consensus-ci-debug`, `gates`, `linux-aarch64`).
- **P2 (alcance exacto de `linux-aarch64`)**: el job `linux-aarch64` en `.github/workflows/ci-raiz.yml` ejecuta **selftest estático musl de `moev-node` bajo `qemu-aarch64-static`** y la **comparación de canonicidad de receipts `Q5_RECEIPT_FINAL` (`ADR-014`) entre x86_64 y aarch64**. **NO** ejecuta la suite completa de tests de Rust (`consensus`, `agent`, `gateway`, etc.) en aarch64. Ya declarado explícitamente en `ci-raiz.yml`, `README.md`, `moev/README.md` y `moev/README.es.md`.
- **P3 (discrepancia `iter-50` vs `iter-51` sobre `insert_lru` y caché de reemplazo)**: verificación directa en `crates/moev-dht/src/lib.rs`: `last_seen`, `touch`, `insert_lru`, `replacements` y `replacement_len` **sí se implementaron en `iter-50` (`1bc1c13`) y nunca se revirtieron**. Lo que seguía pendiente en `F-51-07` era que: (1) `insert_lru` no tenía ruta de admisión con `PoW`/ASN, y (2) `evict` no promovía candidatos desde `replacements` al caer un nodo. **Ambos huecos quedan cerrados ahora en `iter-52`** (`insert_admitted_lru` y `evict_and_promote`).
- **P4 (calendario de `F-51-07`)**: **implementado ya en `iter-52`** (sin aplazar):
  1. `OpenAiJson<T>` (`FromRequest` en `moev-gateway/src/routes.rs`) convierte cualquier `JsonRejection` de Axum en JSON OpenAI `{"error": {"message", "type", "code"}}` (`400`/`413`/`415`/`422`, truncado a 256 chars, nunca filtra cabeceras/claves).
  2. Tope global explícito `DefaultBodyLimit::max(MAX_HTTP_BODY_BYTES)` (`2 MiB`, RFC 9110 §15.5.14 `413 Content Too Large` / OWASP API4:2023) en `build_router`, cubriendo `/v1/chat/completions` y `/message`.
  3. `RoutingTable::evict_and_promote` (promueve el más reciente de la caché de reemplazo al evictar un peer muerto) y `RoutingTable::insert_admitted_lru` (`PoW` + coherencia/tope ASN + `PING` antes de evicción + caché de reemplazo).

## 2. Mutaciones aplicadas en `iter-52`

| ID | Archivo | Cambio | Base técnica | Verificación |
| --- | --- | --- | --- | --- |
| I52-1 | `crates/moev-gateway/src/routes.rs` | `MAX_HTTP_BODY_BYTES = 2 MiB`, `DefaultBodyLimit::max(...)` y extractor `OpenAiJson<T>` en `/v1/chat/completions` y `/message`. | Axum 0.8 `FromRequest` / `JsonRejection`, RFC 9110 §15.5.14 (`413 Content Too Large`), OWASP API4:2023 | `json_malformado_devuelve_sobre_openai`, `content_type_ausente_devuelve_415_openai`, `cuerpo_mayor_a_2mib_devuelve_413_openai`, smoke real `evidence/iter52-gateway-hardening-real.log` (`SHA-256 788e4a70…29a`). |
| I52-2 | `crates/moev-gateway/src/error.rs`, `lib.rs` | Texto obsoleto `"streaming no soportado todavía (fase F3)"` → `"streaming no soportado por el backend"`; `GATEWAY_VERSION = "iter-52-rc-hardened"`. | Higiene de contrato público | `health_sin_auth_200` + smoke real `8093`. |
| I52-3 | `crates/moev-dht/src/lib.rs` | `evict_and_promote(&NodeId)` + `insert_admitted_lru(...)` + comentario `bucket 248` corregido. | Kademlia §2.2 (Maymounkov & Mazières 2002) & S/Kademlia (Baumgart & Mies 2007) | `evict_and_promote_reemplaza_desde_cache_y_insert_admitted_lru_exige_pow`. |
| I52-4 | `.github/workflows/ci-raiz.yml`, `moev/docs/historial/ci-legacy-moev-subdir.yml.txt` | Eliminado `moev/.github/workflows/ci.yml` duplicado (archivado en `docs/historial/`); aclarado alcance de `linux-aarch64` y añadidos **11/11 pins** (`ITER52_GATEWAY_HARDENING_PROOF.sha256`). | GitHub Actions root workflow hygiene | `CI_RAIZ_YAML_OK jobs=['consensus-ci-debug','gates','linux-aarch64']`. |
| I52-5 | `moev/docs/moev-hero.png` | Nueva portada científica/técnica (`1344×756` PNG, `1.282.362 B`): render óptico realista sobre mesa óptica anodizada con placas de cuarzo borosilicato (activación dispersa MoE ámbar/cian) enlazadas por fibra óptica a módulos hardware reales modestos (cero texto, cero estilo dibujo). | Dirección visual editorial científica | Inspección visual directa antes de commit. |

## 3. Verificación real ejecutada (aislada de la demo viva `8080/8087`)

- `evidence/iter52-workspace-gates.log` (`59.894 B`, LF, 0 CR, 0 `sk-moev-`):
  - `FMT_EXIT=0`, `FMT_CHECK_EXIT=0`, `CLIPPY_EXIT=0` (`--workspace --all-targets -- -D warnings -W clippy::pedantic -W clippy::nursery`).
  - `TEST_CIDEBUG_EXIT=0`: **69 suites, 304 passed, 0 failed, 2 ignored** (+4 tests nuevos respecto a `iter-51`).
  - `TEST_RELEASE_CORE_EXIT=0`: **45 suites, 246 passed, 0 failed, 0 ignored** (incluye `pentest_relay` encadenado tras `ci-debug` sin hang).
  - `BUILD_GW_RELEASE_EXIT=0` (`D:/cargo-target/moev-iter48/release/moev-gateway.exe`).
  - `PHYSICS_EXIT=0` (`VERIFY_PHYSICS_PASS`), `RPC_SIM_EXIT=0` (`RPC_NET_SIM_ASSERT_PASS`), `PINS_EXIT=0` (`PINS_OK=10/10`, y `11/11` tras añadir `ITER52_GATEWAY_HARDENING_PROOF.sha256`).
- `evidence/iter52-gateway-hardening-real.log` (SHA-256 `788e4a70cc6c166e15a9a95ba806b18a1bb46d9b4c5a8eba533bd7120dd2629a`, pin `pins/ITER52_GATEWAY_HARDENING_PROOF.sha256`): binario real `iter-52-rc-hardened` en `127.0.0.1:8093`, `401`, `400` OpenAI JSON en `/v1/chat/completions` y `/message`, `415` OpenAI JSON sin `Content-Type`, `413` OpenAI JSON en cuerpos de `2 MiB + 64 B`, `0` fugas, `SMOKE_ITER52_GATEWAY_HARDENING_OK`.

## 4. Límites honestos (abierto fuera de este host)

- `linux-aarch64` en CI verifica selftest estático musl + `Q5_RECEIPT_FINAL` (`ADR-014`), **no** la suite completa de tests en aarch64.
- `windows-msvc`, `android`, `miri` y `fuzz` **no** corren en `ci-raiz.yml` (verificación Windows MSVC es local del operador).
- Siguen sin probar físicamente: 2+ máquinas físicas separadas en LAN/WAN, soak continuo 24 h de reloj de pared (último real: 60,51 s), quotes hardware reales TPM2/SEV/TDX, enlace C++ de `prima.cpp`, tokenizador real, transparency log RFC 6962, voto por vista con QC/lock (`ADR-022`), y descarga/medición de `qwen3-235b-a22b` / `Qwen/Qwen4-35B-A3B`.
- **Q6** (`Forja-orca/MoEV-V2` privado vs `Forja-orca/MoEV` público — recomendación del revisor: **A**) queda pendiente de decisión explícita del operador; no se ha modificado `Forja-orca/MoEV`.
