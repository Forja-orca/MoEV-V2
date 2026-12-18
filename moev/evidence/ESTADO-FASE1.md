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

## 5. Plan de desbloqueo (T4/T5, iter-4) — cinco columnas obligatorias

**Alternativas de CI probadas por el agente con su ERROR EXACTO**
(`evidence/push-remotos-errores.txt`, 2026-12-08T17:08Z):

1. `git push https://codeberg.org/moev-agent/moev.git` → `remote: Not found.`
   + `fatal: repository ... not found` (repo inexistente; sin cuenta no se
   puede crear).
2. `git push https://gitlab.com/moev-agent/moev.git` → `fatal: unable to
   access ...: The requested URL returned error: 403`.
3. `git push https://github.com/moev-agent/moev.git` → `fatal: could not
   read Username for 'https://github.com': No such device or address`
   (sin terminal/credenciales en el sandbox).
4. `act`/`podman`/`nerdctl`/`docker`/`cross`/`cargo-xwin`: NO ENCONTRADOS en
   el sandbox (`which`, verbatim en el mismo log) — CI local imposible.

**Responsables:** las tareas ejecutables por el agente llevan como
responsable **Agente ZCode (GLM en sandbox)** — NO el usuario. El usuario
(@operador) solo conserva lo que exige una CUENTA: crear el repo y subir el
bundle. `git bundle` ya preparado por el agente en el siguiente commit.

| Bloqueo | Responsable nombrado | Comando exacto | Fecha de ejecución | Criterio de pase verificable |
|---|---|---|---|---|
| Verificación post-rebuild x86 (T1) | Agente ZCode | `bash scripts/wait-and-run.sh` (orquestador `scripts/iteracion.sh`) | 2026-12-08 esta iteración | `evidence/iteracion.log` con `test result: ok` y `SELFTEST OK` |
| Miri alcance declarado (T2) | Agente ZCode | etapa `[T2]` del orquestador → `bash scripts/miri-scoped.sh` | 2026-12-08 esta iteración | log con `=== MIRI SCOPE COMPLETE ===` y exits 0 por crate |
| QEMU arm64+armv7 (T3) | Agente ZCode | etapas `[T3-*]` del orquestador (`python3 scripts/get_qemu_static.py both` incl.) | 2026-12-08 esta iteración | dos logs con `SELFTEST OK` y α/b impresos |
| Fuzzing 10⁶×3 (T4) | Agente ZCode | etapas `[T4-*]` del orquestador | 2026-12-08 esta iteración | tres `exit 0` y 0 crashes de librería en `iteracion.log` |
| Repo público + CI (T1 Camino A) | @operador (única tarea que exige CUENTA) | `cd download/moev && gh repo create moev --public --source . --push` (o subir `download/moev.bundle` con `git clone moev.bundle moev && git remote add origin <URL> && git push -u origin main`) | 2026-12-12 antes de las 18:00 UTC | URL del run en `evidence/logs/` con jobs `linux-x86_64`, `linux-aarch64`, `miri`, `fuzz` VERDES |
| Windows MSVC + MinGW + Android arm64/armv7 | Agente ZCode (preparación: workflow YA escrito y validado) → @operador (disparo: exige cuenta) | `gh run watch` por job (el operador); el agente valida los artifacts contra los criterios | 2026-12-12 antes de las 18:00 UTC | 4 artifacts (`windows-msvc-logs`, `windows-gnu-logs`, `android-*-logs`) con `SELFTEST OK` |
| BLS en silicio ARM | Agente ZCode + @operador (runner) | `cargo run --release --target aarch64-unknown-linux-musl -p bls-bench` | 2026-12-19 | `evidence/bls-arm-real.txt` con tabla ms/agregado |

Mientras los 4 artifacts de Windows/Android no estén verdes, **Fase 1 sigue
BLOQUEADA (gestionada)** y **Fase 2 CONGELADA**.

## 5-bis. Incidentes de esta iteración (transparencia)

- El reciclaje del sandbox volvió a borrar ficheros YA dentro de la sesión:
  `Cargo.toml` raíz (restaurado desde contexto, re-commiteado) y
  `crates/moev-net/src/quic_config.rs` (reconstruido fiel al scaffold
  congelado; F2 NO avanzó, solo se restauró lo perdido). R-18 se eleva:
  el push del repo deja de ser deseable y pasa a ser el ÚNICO mitigador
  real de la clase de riesgo.

## 6. Riesgos y supuestos actualizados

- **R-17 (nuevo): bloqueo de CI externa** — el agente no puede crear el repo
  (sin credenciales). Mitigación: Camino B ejecutado esta iteración (workflow
  de 8 jobs escrito y validado YAML; comando exacto, fecha y criterio en §5).
  El riesgo residual queda en manos de @operador-de-sesión.
- **S-36 (nuevo): property tests fuera de Miri** por coste del intérprete con
  Ed25519; sustitución documentada en §2.
- S-35 (reducción bajo Miri), S-34 (escala fija), R-16 (harness) sin cambios.

## 6-bis. Iter-5 (2026-12-08): capa de operador + calidad real

- **Bug REAL encontrado por la verificación (R-16):** el harness de
  `prop_adversarial_regressions` troceaba datos a 64 B mientras
  LEAF_SIZE=4096 → árboles de 1 hoja, aserciones imposibles
  (`BadStage(1,1)` y None ausente con n=1). El "hang" de 1 h14m del binario
  de propiedades era proptest encogiendo el caso roto en release. FIX del
  harness (LEAF_SIZE chunks, n≥3 para promoción) + la propiedad pasa en
  dev (2,38 s). El CÓDIGO de merkle.rs era correcto (auditoría re-validada).
- **Clippy pedantic+nursery: 0 errores** tras 24+ fixes con justificación
  R-16 en código (determinismo S-34 justifica sin-mul_add y float_cmp
  exacto en tests de cota).
- **T5 alternativa nueva verificada:** qemu-user-static extraído desde el
  pool de Debian tras el 401 anónimo de Docker Hub (error exacto capturado).
- **Capa de operador (mandato RF1–RF7):** 4 docs normativos + instalador
  POSIX verificado en sandbox + daemon A/B + simulación de rollback con
  selftest REAL (versión rota rechazada, current nunca conmutado, 0 s de
  interrupción). `evidence/rollback-simulacion.log`,
  `evidence/operador-instalacion.log`.
- **CI:** 11 jobs (YAML validado) incluyendo operator-install, linux-armv7
  y android-cross.
- La Fase 1 sigue gestionada-bloqueada hasta que T1–T4 estén verdes COMPLETOS
  en release (cadena corriendo en iter-5) y T5 tenga alternativa viable
  (Camino A: repo público — sigue pendiente del operador).
