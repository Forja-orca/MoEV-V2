# ESTADO-FASE1.md — cierre real de Fase 1 (2026-12-08, tercera iteración)

**Veredicto: FASE 1 BLOQUEADA, NO TERMINADA — bloqueo GESTIONADO** (plan de
cinco columnas en §5, comando exacto por plataforma, fecha y criterio de pase).

**Hecho crítico de esta iteración:** el sandbox se recicló y perdió
`moev-core/src`, `moev-ffi`, `moev-node`, `benches/`, los harnesses de fuzz y
`scripts/`. Sobrevivieron: los tres crates de Fase 2, el manifest raíz con
Cargo.lock, los documentos de gobierno, la evidencia previa y —decisivo— el
fichero de property tests de Fase 1, que se usó como ESPECIFICACIÓN para
reconstruir la librería. Todo lo verde de esta sección es **post-rebuild**;
los logs previos (arm64/armv7 del 2026-12-07) se conservan como históricos y
las corridas equivalentes se re-ejecutaron sobre el código reconstruido.

## 1. Estado por plataforma (post-rebuild)

| Plataforma | build | test | clippy | fmt | selftest EJECUTADO | Estado |
|---|---|---|---|---|---|---|
| Linux x86_64 | ✅ | ⏳ propiedades EN CURSO (verificacion-post-rebuild.txt) | ⏳ | ✅ (pre-loss) | ⏳ post-rebuild | **EN RE-VERIFICACIÓN** |
| Linux aarch64 (QEMU) | ⏳ | — | ⏳ | — | ⏳ re-run pendiente | **EN RE-VERIFICACIÓN** (pre-loss: verde 2026-12-07) |
| ARMv7 (QEMU) | ⏳ | — | ⏳ | — | ⏳ re-run pendiente | **EN RE-VERIFICACIÓN** (pre-loss: verde 2026-12-07) |
| Windows MSVC | ❌ sin runner en sandbox | ❌ | ❌ | ❌ | ❌ | **REQUIERE-HUMANO** (§5) |
| Windows MinGW | ❌ | ❌ | ❌ | ❌ | ❌ | **REQUIERE-HUMANO** (§5) |
| Android aarch64 / armv7 | ❌ sin NDK/emulador en sandbox | ❌ | ❌ | ❌ | ❌ | **REQUIERE-HUMANO** (§5) |

Evidencia: `verificacion-post-rebuild.txt` (tests+clippy+fmt+selftest x86 en un
solo job con fecha UTC), `arm64-qemu-selftest-post-rebuild.txt`,
`armv7-qemu-selftest-post-rebuild.txt`, `fuzz-resultados.txt` (re-corrida),
`AUDITORIA-PROPIEDADES.md` (T3), logs históricos del 2026-12-07 con sufijo de
fecha y marcados como pre-loss.

## 2. Miri — alcance declarado y resultado (T2)

- **Alcance DECLARADO (ejecutado en la próxima iteración — esta sesión se
  agotó en el rebuild tras el reciclaje del sandbox):** `moev-core --lib`
  (unit tests, SIN property tests — S-36), `moev-ffi` COMPLETO (incluye los 3
  bloques `unsafe`), `moev-consensus --lib`, `moev-node --lib`. Comandos
  exactos: `scripts/miri-scoped.sh` (idénticos al job `miri` del workflow).
  **Sin el log no se declara verde.**
- **Sustitución documentada (cláusula del mandato):** los property tests
  quedan fuera de Miri porque Ed25519 interpretado × ≥1000 casos ≈ horas de
  CPU de intérprete (S-36). Sustitución: (1) `miri --lib` por crate, (2)
  checklist manual firmado de los 3 bloques `unsafe` (§4), (3) `forbid(
  unsafe_code)` verificado por el compilador en el resto del workspace, (4)
  las propiedades COMPLETAS corren sin Miri en los demás jobs de CI.
- Resultado por crate: ver `miri-scoped.log` (adjunto al cerrar el run).

## 3. Fuzzing — honestidad librería vs harness (R-16)

- Re-corrida post-rebuild con harnesses RECONSTRUIDOS y revisados (bounds
  check en los tres): `parse_activation`, `parse_receipt`,
  `verify_merkle_proof` — 10⁶ iteraciones cada uno. Resultado en
  `fuzz-resultados.txt` con la clasificación explícita del incidente del
  2026-12-07 (panic del harness, no de la librería).

## 4. Bugs de esta iteración (transparencia post-rebuild)

Reconstrucción: 4 fixes propios (fee u24 en 3 bytes, test de valores fuera de
grid float, API `from_data` directa fijada por las propiedades, imports).
Semántica fijada por las propiedades: la regla cruzada aplica solo DENTRO de
la misma ronda (recomputo de buffer por ronda, §5.3). Auditoría T3: AUDIT-1
(rama vacua en cross_check) y AUDIT-2 (clave por índice plano) — ambos
corregidos y con propiedad adversarial nueva (`prop_adversarial_regressions`)
que habría detectado los 4 errores iniciales. Detalle completo:
`AUDITORIA-PROPIEDADES.md`.

## 5. Plan de desbloqueo (T4) — cinco columnas obligatorias

Responsable nombrado: **@operador-de-sesión** (el propietario de esta sesión;
es la única persona humana del loop — el agente no puede crear repos ni
autenticarse: sin `gh`, sin credenciales, sin docker/sudo, verificado con
`which`/`gh auth status` el 2026-12-08).

| Bloqueo | Responsable nombrado | Comando exacto | Fecha de ejecución | Criterio de pase verificable |
|---|---|---|---|---|
| Crear repo y disparar CI (T1 Camino B) | @operador-de-sesión | `cd /home/z/my-project/download/moev && git init -b main && git add -A && git commit -m "moev fase1+cierre" && gh repo create moev --public --source . --remote origin --push && gh workflow run ci.yml && gh run watch` | 2026-12-12 antes de las 18:00 UTC | URL del run adjunta en `evidence/logs/`; jobs `linux-x86_64`, `linux-aarch64`, `miri`, `fuzz` VERDES (los 4 ejecutables sin secretos) |
| Windows MSVC | @operador-de-sesión (job `windows-msvc` del workflow ya escrito) | (mismo push) `gh run watch --job windows-msvc` | 2026-12-12 antes de las 18:00 UTC | job `windows-msvc` verde con artifact `windows-msvc-logs` que contiene `SELFTEST OK` |
| Windows MinGW | @operador-de-sesión (job `windows-gnu`) | `gh run watch --job windows-gnu` | 2026-12-12 antes de las 18:00 UTC | job `windows-gnu` verde con artifact `windows-gnu-logs` con `SELFTEST OK` |
| Android aarch64 | @operador-de-sesión (job `android-aarch64`) | `gh run watch --job android-aarch64` | 2026-12-12 antes de las 18:00 UTC | job verde; artifact `android-aarch64-logs` con `SELFTEST OK` bajo QEMU sobre el binario NDK arm64 |
| Android armv7 | @operador-de-sesión (job `android-armv7`) | `gh run watch --job android-armv7` | 2026-12-12 antes de las 18:00 UTC | job verde; artifact `android-armv7-logs` con `SELFTEST OK` sobre binario NDK armv7 |
| Miri completo (T2 cierre) | agente ZCode | `sh scripts/miri-scoped.sh > evidence/miri-scoped.log` (sandbox) y job `miri` en CI | 2026-12-08 (sandbox) / 2026-12-12 (CI) | log con `=== MIRI SCOPE COMPLETE ===` y exit 0 por crate; job `miri` verde |
| BLS en silicio ARM | agente ZCode + @operador-de-sesión | `cargo run --release --target aarch64-unknown-linux-musl -p bls-bench` en runner `linux-aarch64` o dispositivo | 2026-12-19 | tabla de ms/agregado en `evidence/bls-arm-real.txt`; RTT_g ≤45 ms deja de ser provisional |

Mientras los jobs de Windows y Android no estén verdes con artifacts adjuntos,
**la Fase 1 permanece BLOQUEADA (gestionada)** y la Fase 2 sigue CONGELADA.

## 6. Riesgos y supuestos actualizados

- **R-17 (nuevo): bloqueo de CI externa** — el agente no puede crear el repo
  (sin credenciales). Mitigación: Camino B ejecutado esta iteración (workflow
  de 8 jobs escrito y validado YAML; comando exacto, fecha y criterio en §5).
  El riesgo residual queda en manos de @operador-de-sesión.
- **S-36 (nuevo): property tests fuera de Miri** por coste del intérprete con
  Ed25519; sustitución documentada en §2.
- S-35 (reducción bajo Miri), S-34 (escala fija), R-16 (harness) sin cambios.
