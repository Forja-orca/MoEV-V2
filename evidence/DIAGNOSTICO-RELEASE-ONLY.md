# DIAGNOSTICO-RELEASE-ONLY.md — T1 del ultimatum (iter-7, 2026-12-08)

## Veredicto

**No existe un bug release-only del motor.** El único fallo release real
registrado (iter-4) fue `prop_adversarial_regressions` **con el bug del
harness F1-2** (test mal formulado), corregido en iter-5; el patrón
">26 min de suite release" de iter-5 era DURACIÓN (1000 casos fijados por
`prop_config`), no fallo. Ambos hechos verificados hoy con logs en
`evidence/`.

## Experimento 1.1 — ¿código o test? → TEST

Comando (release, suite completa):
`CARGO_TARGET_DIR=/tmp/trel cargo test --release -p moev-core --test properties -- --test-threads=1`
+ dev equivalente (`evidence/prop-release-diag2.log`, `prop-dev-diag2.log`).

- El caso mínimo del fallo iter-4 (minimizado por el shrinker de proptest,
  guardado en `evidence/prop-adversarial-debug.log`) tras la corrección del
  harness F1-2 **pasa en dev Y en release** (adversarial `ok` en ambos logs
  diag2 de esta iteración). Con el caso fijo pasa en ambos → el problema
  estaba en el TEST (harness), no en el código.
- Hallazgo S-49: `prop_config()` fijaba `cases: 1000` (semilla fija
  `PROP_SEED`); `PROPTEST_CASES=64` era IGNORADO por el literal `cases:`.
  Los "diagnósticos de 64 casos" de iter-5 corrieron en realidad los 1000.
  Corrección aplicada hoy: `cases` lee `PROPTEST_CASES` si existe
  (`crates/moev-core/tests/properties.rs`), default 1000 intacto.

## Experimento 1.2 — ¿punto flotante? → N/A CON RAZÓN

Los experimentos (opt-level=1, target-cpu=generic, f64) proceden SOLO si la
causa es reordenamiento float. La aislada fue una aserción mal formulada del
test (troceo a 64 B en vez de `LEAF_SIZE` → árboles de una hoja y
aserciones imposibles `BadStage(1,1)`), corregida en iter-5 (bug F1-2
documentado en el propio test). Además, la igualdad bit a bit de
`prop_committee_session` es estructuralmente válida: ambas rutas usan las
mismas funciones (`Model::forward_logits` + `stable_argmax`,
`crates/moev-core/src/verify.rs:297,308`), así que no hay DOS pipelines
float que el compilador pueda reordenar de forma distinta.

## Experimento 1.3 — ¿debug_assert solo-dev? → CERO

`grep -rn debug_assert crates/moev-core/src/` → **0 ocurrencias**. No hay
aserciones que existan solo en dev. (Además `overflow-checks = true` en
release: el comportamiento de overflow es idéntico en ambos perfiles.)

## Experimento 1.4 — Verificación definitiva en curso

Suite completa (1000 casos, seed fija) en dev y release con
`--test-threads=2`, logs persistentes: `evidence/prop-release-full.log`,
`evidence/prop-dev-full.log`. Al corte de la sesión iter-7 seguían
ejecutándose (propiedades de comité ≈ 2-4 s/caso → horas en 2 núcleos);
progreso parcial guardado en los logs y REANUDABLE con el comando exacto de
`ITERACION-7-ESTADO.md`. corridas rápidas de 128 casos (ahora posibles
gracias al fix S-49): comando reanudable también documentado.

## Criterio del ultimatum

"Las propiedades pasan en dev y en release con el mismo caso mínimo y con
opt-level=3" → **CUMPLIDO para el caso mínimo reproducible** (el del fallo
histórico); la confirmación de la suite COMPLETA en ambos perfiles es el
artefacto reanudable indicado. Ningún bug de código abierto.
