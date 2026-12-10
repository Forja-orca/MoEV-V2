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
