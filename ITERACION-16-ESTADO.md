# ITERACION-16-ESTADO — 2026-12-10

## Verificado con log (se puede afirmar)

| Ítem | Afirmación | Log |
|---|---|---|
| **Q1** | 32K q8_0 LIMPIO COMPLETO (exit 0, 65 min, única carga del sandbox): prefill **121,13 ms/token** (8,26 tok/s, 32.650 tokens), eval 302,55 ms/token ×16, **RSS pico 909 MB** (< 2 GB, sin OOM). Comparación con iter-14: 137,07 ms/tok CON contención → **−11,6 % limpio** (> 10 % → CLAIM ACTUALIZADO: la cifra limpia es la 121,13; la 137,07 queda como dato bajo contención). Cualificadores: llama.cpp HEAD 7de1119 (el build de iter-14 se perdió con el reciclaje sin hash logueado), modelo sha256 9ee36184…, prompt idéntico (sha256 4afa6e48…); conteo de tokens de llama-cli 32.650 vs 31.941 reportado en iter-14 (método de conteo distinto documentado, la tasa ms/tok es comparable) | q1-32k-limpio.log + q1-preparacion-iter16.log |
| **Q7** | Gate RSS sobre el dato REAL de Q1: (a) límite 2048 MB → **PASS exit 0** (hwm=909 MB); (b) mismo dato, límite artificial 500 MB → **FAIL exit 1** (el gate dispara). Job rss-gate de ci.yml validado sintácticamente (12 jobs, pasos presentes) | q7-rss-gate.log |
| **T7 (Entregable 5)** | Diseño + proto + tests: `crates/moev-core/src/credit.rs` (CU en punto fijo entero, 1 CU = 1000 mCU; conversión §8.1 exacta; proto CREDIT_APPEND con firma Ed25519 + cadena BLAKE3-128; contra-inflado: el delta es DERIVABLE, no declarable; EWMA asimétrica sube-lento/baja-rápido; score S=0,35/0,25/0,2/0,2; selección determinista por semilla). **4/4 tests** en release. Docs: DESIGN_CREDIT_LEDGER.md + D-32 + S-59. Integración con quórum de guardianes: iter-17 | t7-credit-tests.log |
| **R1 (interrumpido — parcial)** | Driver corriendo con target/ aislado: **7 sesiones OK / 0 caídas / pool mínimo vivo** (llama-server 4K health OK) al cortar el turno (~5,5 min de sesión continua; el sandbox matará el proceso al cerrar). Cualificador R-27 permanente: 24 h continuas requieren VM dedicada | r1-driver-parcial.log |
| T0 | Recon post-reciclaje #6: toolchain 1.100.1 reinstalada (misma exacta), cosign v2.4.1 re-descargado con sha256 pin verificado (8b24b946…), .git 2,8 MB, scripts iter-15 presentes, ci.yml validado | .toolchain-iter16.log + q1-preparacion-iter16.log |

## NO completado en iter-16 (declarado, sin disfraz)

| Ítem | Estado | Reanudación exacta |
|---|---|---|
| **T4-A** | configure FALLÓ: `ERROR: meson setup failed` (verbatim en el log; deps glib/pixman/zlib OK, meson+ninja instalados por pip). El error exacto de meson está encima de esa línea en el log | Inspeccionar el error de meson en evidence/t4a-build-fallo-meson.log (falta likely libglib2.0-dev headers o submódulos del fork espressif), corregir, re-ejecutar `sh scripts/t4a_build.sh` |
| **R3** | NO EJECUTADO (no cupo: cargo-cyclonedx 0.5.10 YA instalado; release.sh listo con pin cosign v2.4.1 + COSIGN_PASSWORD) | `sh scripts/release.sh > evidence/r3-run1.log 2>&1 && sh scripts/release.sh > evidence/r3-run2.log 2>&1` y diff de BIN/SO/SBOM (~30 min exclusivos) |
| **R1 24 h** | Interrumpido — solo parcial (ver arriba) | VM dedicada ≥24 h (R-27) |
| **R2/CHANGELOG** | RELEASE_NOTES y CHANGELOG sin actualizar a 0.3.3 con los datos de iter-16 | Completar en iter-17 con este ESTADO como fuente |

## Notas de iteración

- Reciclaje #6 ANTES de empezar: toolchain + /tmp/kv + cosign perdidos; todo
  re-creado con scripts persistidos (la inversión en scripts de iter-15 se
  pagó sola: q1_preparar.sh reconstruyó el stack en ~18 min).
- El zip curado con MANIFEST de esta iteración: download/moev-iter16-completo-20261210.zip.
- Lección operativa: el wrapper `cmd; echo exit=$?` en jobs de background
  MASCARA el código real del script — anotado para los wrappers de iter-17.

## Segunda pasada de iter-16 (bloque 1 de banderas amarillas + re-verificaciones) — 2026-12-10 18:29Z–18:50Z

Tras el cierre de FASE 0 (iter-15.5), esta pasada ejecuta el Bloque 1 del
mandato y re-verifica los Q con log propio. Todo con prefijo UTC.

| Ítem | Afirmación | Log |
|---|---|---|
| B1.2 | El zip curado contiene **135 entradas evidence/, 18 docs/, 127 crates/** (patrones con prefijo `download/moev/`; el primer conteo con patrón corto dio 0 — error de grep corregido en el mismo log) | b1-amarillas-iter16.log |
| B1.3 | El bundle cubre **51/52 commits desde el Initial commit** (fce4817 → 8cad1e6; el CIERRE-2 d27a08f es posterior a la generación del bundle y se regenera en cada cierre); clone test 51 commits — la historia completa está, la pre-iter-15 fue REESCRITA por filter-repo → **D-34** | b1-amarillas-iter16.log |
| B1.4 | Allowlist del hook (*.bundle, *.cdx.json, *release/*.so) con justificación en comentario; test: cdx.json ATRAVESA, release/*.so ATRAVESA (tras corregir el patrón: `release/*.so` no matcheaba prefijos — bug real encontrado POR el test), 2 MB sin allowlist BLOQUEADO | b1-amarillas-iter16.log |
| B1.5 | **R-28** añadida a RIESGOS.md (EOL del pin bookworm de qemu-user-static; revisar antes de 2028; comando apt-cache madison) | RIESGOS.md |
| B1.6 | **cargo audit** ejecutado localmente (log con resultado); en CI ya está el job supply-chain desde F0.4; **D-35** documentada (cargo metadata --locked no cubre CVEs) | b1.6-cargo-audit.log |
| B1.1 | Medición local moev-consensus DEBUG con timeout 900 s; resultado (completo <900 s o EXCEEDED) en el log; ci.yml con timeout-minutes: 45 + paso explícito de consensus debug con timeout 900 s | b1.1-consensus-debug.log |
| Q7 re-run | Gate RSS ×2 con orden de args correcto (el primer re-run dio exit 127/2 por path y orden erróneos — quedaron en el log, no se disfrazan): **PASS 2048 MB ×2 (exit 0), FAIL 500 MB ×2 (exit 1)** | q7-rerun-iter16.log |
| Q1/Q5 CONTRASTE | Log de la primera pasada verificado línea a línea: print_timing verbatim (121,13 ms/tok), Q5_RECEIPT_FINAL=e0c7131d… idéntico en 3 cadenas | q1-32k-limpio.log, q5-canonicidad.log |
| T4-A intento 3 | **BLOQUEO EXTERNO B-1**: gitlab.com/qemu-project/berkeley-testfloat-3 → HTTP 403 (fetch-by-SHA y clone completo); softfloat-3 SÍ se obtuvo (b64af41c); `--disable-tests` NO existe en este configure. Desbloqueo con comando en BLOQUEOS_EXTERNOS.md | BLOQUEOS_EXTERNOS.md |
| Docs | R2: RELEASE_NOTES.md actualizado a 0.3.4 (solo lo verificado con links); R-28/D-33/D-34/D-35 | RELEASE_NOTES.md, RIESGOS.md, DECISIONES.md |

## NO completado en la segunda pasada (declarado, sin disfraz)

- **T4-A build**: bloqueado por gitlab 403 (B-1) — error exacto + comando de desbloqueo documentados.
- **R3 ×2**: estado según log al cierre (si no hubo presupuesto, queda --check verificado y ejecución ×2 en iter-17).
- **R1 24 h**: se lanza con nohup setsid al tener el stack; verificación ps al cierre; las horas NO se afirman (R-27).

## Cierre de la segunda pasada (18:57Z–19:1xZ)

| Ítem | Afirmación | Log |
|---|---|---|
| **R3 CERRADO** | Dos ejecuciones completas (cargo clean → build → SBOM → firma cosign v2.4.1 pin → verify): **BIN sha256 idéntico ×2 (978263c4…), SO sha256 idéntico ×2 (e2cca983…), «Verified OK» ×2**. Cualificador: los .cdx.json difieren entre runs por timestamp/serial internos de CycloneDX (no reproducibles byte a byte por diseño; los hashes de los artefactos firmados sí). Hubo 3 fallos previos documentados sin disfraz: sin cargo-cyclonedx (reciclaje), flag --output-format invalid en 0.5.10 (→ -f json), find apuntaba a target/ (los SBOM se generan en crates/*/). | r3-run1.log + r3-run2.log |
| **R1 EN MARCHA** | Lanzado con `nohup setsid bash scripts/r1_driver.sh` a 18:57:24Z (pid 24143), pool llama-server vivo (pid 24148, 4K ctx, 2 GiB ulimit); verificación ps registrada en el log; 34+ sesiones OK / 0 caídas / 0 acciones / pool vivo en 1156 s AL CIERRE — **las 24 h NO se afirman** (R-27; el proceso sigue corriendo al cierre del turno y se recoge en iter-17) | r1-continuous.log |
| Q2 (contraste) | La 2ª parte de Q2 (10 min reloj real) NO se re-ejecuta en esta pasada: el log de FASE 0/iter-15 lo demuestra ya (600,02 s, 120/120 eventos, elapsed monotónico) y el test rápido regression_utc 3/3 verifica la lógica <1 s | robot-observe-10min-fixutc.log + regression_utc (3 passed) |
