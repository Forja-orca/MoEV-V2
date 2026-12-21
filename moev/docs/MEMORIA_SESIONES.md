# MEMORIA_SESIONES.md — mapa íntegro del proyecto MoEV

Actualizado: **2026-12-20 (v6 — iter-41: el FEATURE iter-39 perdido se REGENERA desde la spec del prompt ITER-37 conservada en upload/: B8 SessionLogQuota + B13 SSE + crate moev-desktop F2; gateway 25 tests, desktop 8; sellos y cifras del workspace completo en LEDGER-iter41-entrada-20261220.md y evidence/iter41-*)**.
Propósito: que cualquier sesión (humana o agente) arranque con la foto
completa del proyecto en 2 minutos, a prueba de reciclajes de sandbox.

## 1. Las dos líneas temporales

**Línea V1 — Motor de inferencia distribuida (Rust, iter-0…iter-35).**
Workspace de 9 crates (`moev-core`, `moev-net`, `moev-consensus`, `moev-agent`,
`moev-node`, `moev-prefill`, `moev-relay`, `moev-dht`, `moev-ffi`). La premisa
original — ejecutar modelos en hardware barato ("chatarra"), divididos en
partes, con verificación criptográfica — **se ejecutó de verdad y está
evidenciada**:

- Qwen2.5-0.5B-Instruct Q2_K real (395,8 MiB, sha256 `9ee36184…`) sobre
  llama.cpp en sandbox CPU-only de 2 núcleos: prefill de 8K tokens chunked en
  4 partes con reutilización de KV cache, 10,16 ms/token, run bajo ulimit
  2 GB → `moev/evidence/nivel3-qwen05b.log` (iter-12).
- Comité con pesos reales: receipts del master y del nodo **bit a bit
  idénticos** (determinismo con modelo real) → `moev/evidence/B1-modelo-real-comite.log`.
- KV extendido 8/16/32K (`evidence/kv-ext-runs/`), kernels int8
  deterministas, firmware relay ESP32 que compila y bootea en QEMU
  (`t2-pipeline-qemu.log`), routing MoE (`mock_qwen4_routing.rs`),
  integración FFI llama.cpp (`crates/moev-ffi/src/llama.rs`, pines en
  `moev/pins/`).
- Cierre científico iter-33 (5 dolores + Regla del 1%, paquete sellado),
  ventana MBB make-before-break W=2 s (iter-32), gate μ_B≥λ (iter-35:
  core 82/82, workspace release 188 tests).

**Línea V2 — Gateway + app de escritorio (iter-36+).**
`crates/moev-gateway` (axum, `127.0.0.1:8787`, API OpenAI-compatible): auth
Bearer `sk-moev-…` con almacén de solo-digestos y comparación en tiempo
constante, cuota mCU con la MISMA aritmética de `moev_core::credit`, rate
limit 429+Retry-After, audit JSON por petición, fail-closed en toda la
configuración. F0+F1 **cerrados tras revisión del operador** (P1-P8 +
hardening, 21 tests, regresión release del workspace 209 passed). Luz verde
a F2 (app de escritorio egui + gateway embebido). El gateway es agnóstico
del motor: cualquier backend compatible OpenAI sirve. La red multi-nodo
real es la issue B-9.

**Relación entre líneas**: V2 es la cara local de V1; el gateway orquesta y
factura, el motor distribuye y verifica. Ambas comparten `moev_core`.

## 2. Dónde vive cada cosa

| Ubicación | Qué hay |
|---|---|
| **GitHub `Forja-orca/MoEV` (main, HEAD `3e4f6ce1`)** | Línea de entrega (LICENSE, README, RELEASE_NOTES, `review/v12`, `evidence/`, `iter35/`, `iter33-entrega/`) + **árbol completo del motor bajo `moev/`** (589 ficheros, sync del operador `eb11ba57` con gates verdes) + **crate `moev-gateway` completo** (iter-37, 11/11 blobs verificados) + **LEDGER fusionado** (iter-32→38 + apéndice del operador byte-intacto) + **par Cargo canónico** (Cargo.toml 1.322 B `5aec1ad4…`, Cargo.lock 62.924 B `313f8ca1…` — gateway activo, 231 paquetes) + **MEMORIA v4** en raíz y `moev/docs/` (esta ficha; v3 = `b1094bda…`) + **`review/iter36-moev-gateway-f0f1.diff.gz.b64` en 2 partes** (reconstrucción `b965e900…` verificada) + **`review/iter39-safety-fixes.diff.gz.b64`** (9 ficheros de seguridad del prompt ITER-37) + **`moev/docs/historial/`** (cola canónica del LEDGER + entrada iter-39) + evidencia iter-36. |
| Sandbox `download/moev/` | Árbol restaurado por reciclaje al estado iter-38-prep; en la sesión 2 se restauraron además: `LEDGER.md` = sello fusionado `fab51809…` (copia de `iter38-stage/`), `docs/historial/LEDGER-iter39-entrada-20261219.md` = `9cadff33…` (desde remoto) y esta MEMORIA v4. El RESTO del trabajo iter-39 (fixes de los 9 ficheros, crate desktop, gateway feature) NO está en disco — vive en el remoto (espejo gz.b64) y en la especificación. |
| `download/iter38-stage/` | Staging sellado de la fusión (MANIFEST v2 `SELLO_OK`): LEDGER_final 121.137 B `fab51809…`, par Cargo, MEMORIA v3, PUSH_PLAN, diffs. |
| `/tmp/my-project` (espejo PolarFS) | Copia del árbol + oráculo `MOEV_v12_completo`. |
| `/home/sync/upload/` | Tarballs canónicos iter-18/21/25/26, zip mdzip, `MOEV_v12_completo.zip`, especificación docx/pdf, prompt ITER-37 (txt). |
| Máquina del operador | Repo git canónico con las dos historias (55+ commits); fuente de verdad final. |

## 3. Sellos y verificación

- **Sello canónico del árbol**: `SUBIDA-2026-12-17.sha256` (533 entradas,
  sha256 plano por fichero). Copias: raíz del repo y `scripts/` en sandbox.
- **El repo GitHub usa formato de objetos git SHA-256**: los IDs de blob que
  devuelve la API son de 64 hex = `sha256("blob <n>\0" + contenido)`.
  Verificación round-trip byte-exacto = comparar ese ID con el calculado
  localmente (curl de raw.githubusercontent + gitblob local).
- **ARTEFACTO DE CANAL (crítico para futuras sesiones)**: el pipeline de
  entrada/salida del entorno SUPRIME la secuencia corchete-m en las
  transcripciones de lectura Y en los parámetros de contenido (`#[must_use]`
  se ve `#ust_use]`; `branches: [main]` se ve `branches: ain]` — documentado
  en iter-31 del LEDGER y en la entrada iter-39). Consecuencias: (1) NO
  transcribir contenido con esa secuencia desde lecturas — usar espejos
  base64 (el alfabeto b64 no puede contenerla) o composición fresca
  verificada; (2) los commit messages SÍ la preservan (redacción fresca);
  (3) verificar SIEMPRE el round-trip tras cada push.
- Reglas del proyecto: **"sin log no se afirma"**; **A9** (a la ruta
  canónica solo contenido con sello; lo divergente se archiva con origen
  documentado); barrer el sello SIEMPRE antes de firmar una iteración
  (lección del incidente FUSE 2026-12-17: 93 ficheros degradados y
  restaurados desde el espejo PolarFS).

## 4. Estado de la fusión (2026-12-19) — COMPLETADA Y SUBIDA

- **Línea V1 salvada**: el sync del operador (`eb11ba57`, 2026-12-18)
  publicó el árbol de trabajo COMPLETO de `moev/` (589 ficheros, 7,89 MB)
  con conciliación verificada antes de subir (46 CRLF→LF con contenido
  idéntico, 4 diferencias reales resueltas a favor del árbol local, 2
  ficheros solo-públicos conservados byte-exactos) y gates ejecutados en su
  máquina (clippy estricto EXIT 0, fmt EXIT 0, moev-core 82/82, workspace
  EXIT 0). Esto SUPERSEDA el plan de grind v5 (466 ficheros por
  transcripción — archivado en `scripts/v5/` del sandbox, ya innecesario).
- **Línea V2 salvada (iter-37, commits `622480c0`, `9e3fe3c1`, `5720187`,
  `5226ed65`, `fad1b5c4`, `e28240fa`)**: crate `moev-gateway` completo
  (Cargo.toml + 8 módulos + tests/gateway_tests.rs — 21 tests F0+F1,
  verificados 11/11 blob-sha256 por round-trip curl), evidencia iter-36 ×2,
  `docs/DESKTOP_APP.md` (contrato F2), MEMORIA v2, cola canónica del LEDGER
  en `moev/docs/historial/LEDGER-continuacion-sandbox-20261219.md`
  (22.004 B, sha256 `81759032…`).
- **Push de la fusión iter-38 — COMPLETADO (sesión 2, 2026-12-19)**. Commits
  en orden: `108ae7f2` (Cargo.toml + MEMORIA ×2), `91b578f9` (Cargo.lock),
  `49544a8d` (LEDGER fusionado), `25d568ea` (iter-39: safety diff +
  continuación LEDGER), `8afc2b6e` (corrección VACÍA — reproducía la
  transcripción corrupta; el mensaje sí preservó la secuencia), `b6c8604c`
  (LEDGER con la línea corchete-main corregida; 121.136 B), `0f0af790`
  (diff iter-36 TRUNCADO a 15.5 KB — el parámetro de contenido se cortó),
  `ce7bca85` (retirada del truncado), `3e4f6ce1` (diff iter-36 como 2
  partes — reconstrucción byte-exacto).
- **Round-trip final 6/6 del PUSH_PLAN (2026-12-19, sesión 2)**:
  1. `moev/LEDGER.md` = 121.136 B `247e0973…` — contenido **byte-perfecto**
     vs sello `fab51809…` (0 divergencias en 121.136 B; `branches: [main]`
     presente ×1); SOLO falta el newline final. **Fix de 1 comando**:
     `printf '\n' >> moev/LEDGER.md` → `fab51809…` exacto.
  2. `moev/Cargo.toml` = `5aec1ad4…` ✓ · 3. `moev/Cargo.lock` = `313f8ca1…` ✓
  4. `MEMORIA_SESIONES.md` raíz = `b1094bda…` ✓ · 5. `moev/docs/` copia ✓
  6. `review/iter36-…diff.gz.b64` part1of2+part2of2 → reconstrucción
     `b965e900…` **BYTE_EXACTA** vs sello ✓.
- **Delta de Cargo — HECHO**: sustitución íntegra por el par canónico del
  sandbox (el lock del operador no era el baseline del diff iter-36).
- **Iter-39 — integración del prompt ITER-37 (sesión 2)**: los 9 ficheros de
  SEGURIDAD (consenso P0-1 forks rechazados, ADR-020 one-chain, P0-3 bounds
  erasure, P0-5 assert en MbbHandoff, P1-1 Sybil DHT, P1-3 voted map + 7
  tests adversariales + AUDIT_FIXES.md) están en
  `review/iter39-safety-fixes.diff.gz.b64` (reconstrucción `d14ed555…`) y
  documentados en `moev/docs/historial/LEDGER-iter39-entrada-20261219.md`
  (`9cadff33…`). B14 receipts: pospuesto con nota explícita (exige runtime
  del comité con modelo).
- **Árbol local RESTAURADO por reciclaje (2 veces en la sesión 2)**: el
  disco `download/moev/` quedó en estado iter-38-prep (v3 de esta MEMORIA,
  LEDGER 106.052 B). El trabajo iter-39 de INTEGRACIÓN no está en disco:
  los fixes de SEGURIDAD viven en el espejo gz.b64 del remoto; los ficheros
  de FEATURE (gateway B8 cuota persistente sobre SessionLog + B13 SSE,
  crate desktop F2 con 6 tests de ViewModel) quedan por REGENERAR desde la
  especificación (prompt ITER-37 en `upload/` del sandbox + entrada iter-39
  del LEDGER continuado, que describe la implementación completa).

## 5. Protocolo anti-reciclaje para cualquier sesión futura

1. Al arrancar: leer este fichero + el final de `moev/LEDGER.md` remoto (+
   `moev/docs/historial/LEDGER-continuacion-sandbox-20261219.md`,
   `LEDGER-iter39-entrada-20261219.md`,
   `LEDGER-iter40-entrada-20261220.md` y
   `LEDGER-iter41-entrada-20261220.md`) o la lista de commits de GitHub.
2. Antes de afirmar nada del árbol: barrer el sello (`sha256sum -c`); FUSE
   puede servir caché obsoleta — contrastar `Read` contra `cat`+sha si hay
   duda. El pipeline de E/S además suprime la secuencia corchete-m (ver §3).
3. Todo push: verificación round-trip por blob-ID (objeto sha256) contra el
   sello; corrección inmediata si difiere. Nunca se da por bueno un push
   sin verificación. Contenidos > ~15 KB: partir en partes partNofM.
4. Nada se inventa (A9): contenido divergente se archiva con procedencia
   documentada, nunca a la ruta canónica a ciegas.
5. Los tarballs canónicos viven en `/home/sync/upload/` — ahí están los
   bytes de respaldo si el árbol se degrada otra vez.

## 6. Pendientes vivos

1. **LEDGER remoto, newline final**: `printf '\n' >> moev/LEDGER.md` →
   `fab51809…` exacto (1 comando; contenido ya byte-perfecto).
2. ~~iter-39 FEATURE por regenerar~~ **HECHO en iter-41**: B8
   `SessionLogQuota` (saldo persistente sobre el SessionLog real, CRC32,
   corrupto-se-rechaza fail-closed), B13 streaming SSE OpenAI
   (`chat.completion.chunk` … `data: [DONE]`, 503 sin backend), crate
   `crates/moev-desktop` F2 (eframe/egui 0.29, 4 pantallas ViewModel,
   modal key una-sola-vez con rotación al 3er cierre sin guardar, banner
   cuota volátil solo en modo volatile, 8 tests sin display). Regenerado
   desde la spec ORIGINAL conservada en el prompt ITER-37 (`upload/`
   del sandbox, bloques B8-B12 y B13) — no desde memoria. El render con
   display sigue pendiente (X11/Wayland en runtime).
3. ~~Aplicar los fixes de seguridad del espejo a la máquina del operador~~
   **HECHO en iter-40**: el diff sellado está APLICADO al árbol público
   (rama `iter40-aplicacion-diff`), 9/9 ficheros byte-exactos contra el
   remoto, MANIFEST 13/13 MATCH y primera corrida completa del workspace
   216 PASSED / 0 FAILED (evidencia `moev/evidence/iter40-*`).
4. iter-37 legacy absorbido por iter-39: lints de `rotation/` ya corregidos
   en el espejo; `LedgerQuotaReader` y banners en el FEATURE pendiente.
5. F2 testing con display (la lógica ViewModel es testeable sin display; el
   render exige X11/Wayland en runtime).
6. B-2 (CI raíz ya añadida por el sync del operador), B-9 (red multi-nodo
   real), B-14 (receipts reales en /message — exige comité con modelo).

## 7. Pines clave y anclas de la fusión

- llama.cpp `7de1119` (run limpio Q1 iter-16) y `efa8709` (nivel 3 iter-12).
- Modelo `qwen2.5-0.5b-instruct-q2_k.gguf` sha256 `9ee36184…` (415.182.688 B).
- Toolchain Rust `1.100.1` (`rust-toolchain.toml`).
- 81 tests core (iter-34) → 82 (iter-35) → 188 workspace release → 209 con
  gateway (iter-36) → 225 con fixes+desktop (iter-39, sesión 2) →
  216 en el árbol iter-40 con fixes aplicados (63 suites ci-debug,
  2 ignored; el 225 incluía el FEATURE B8/B13/desktop perdido — FASE 0
  del LEDGER iter-40) → **228 con el FEATURE REGENERADO en iter-41**
  (64 suites ci-debug, 2 ignored; +2 B8 +3 B13 +8 desktop −1 contrato
  viejo; evidencia `evidence/iter41-workspace-completo.log`).
- iter-41 (FEATURE regenerado): crate `moev-desktop` (eframe/egui 0.29,
  4 pantallas ViewModel, modal B11, banner B12) · gateway B8
  `SessionLogQuota` + B13 SSE · `GATEWAY_VERSION` =
  `iter-41-f0f1-b8b13` · gates: fmt EXIT 0, clippy -D warnings EXIT 0,
  gateway 25/25 y desktop 8/8 `--locked` (×3 en desarrollo).
- iter-40 (diff aplicado): commits `1a3116a7` `bf00e870` `b2f43e22`
  `0a2cfbe0` (9 ficheros de fixes + adversariales + ADR-020 +
  AUDIT_FIXES) · `fee2aac` (comunidad en raíz, bytes canónicos) ·
  `07a133d` + `d21575f` (fmt gateway) · MANIFEST 13/13
  (`review/iter40-aplicacion-diff-MANIFEST.sha256`).
- Commits fusión iter-37: `a630bb83` (MEMORIA v1) · `622480c0` +
  `9e3fe3c1` (crate gateway, 11/11 blobs OK) · `5720187` (evidencia +
  contrato F2) · `5226ed65` (cola LEDGER + MEMORIA v2) · `fad1b5c4`
  (copia docs/) · `e28240fa` (fix integridad log).
- Sync del operador: `eb11ba57` (árbol 589 ficheros + CI de raíz).
- Commits push fusión iter-38 (sesión 2): `108ae7f2` (Cargo.toml + MEMORIA
  ×2) · `91b578f9` (Cargo.lock) · `49544a8d` (LEDGER fusionado) ·
  `25d568ea` (iter-39 safety diff + continuación) · `8afc2b6e` (corrección
  vacía) · `b6c8604c` (LEDGER línea corchete-main corregida) · `0f0af790`
  (diff iter-36 truncado) · `ce7bca85` (retirada) · `3e4f6ce1` (diff
  iter-36 en 2 partes — PUSH_PLAN 6/6 COMPLETO).
- Sellos de la sesión 2: LEDGER fusionado `fab51809…` (staging) /
  `247e0973…` (remoto, sin newline final) · par Cargo `5aec1ad4…` +
  `313f8ca1…` · MEMORIA `b1094bda…` · safety diff `d2de996b…`
  (reconstruye `d14ed555…`) · continuación iter-39 `9cadff33…` · diff
  iter-36 espejo `2a04e4a9…` (reconstruye `b965e900…`).
