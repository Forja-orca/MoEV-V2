# ENTRADA PREPARADA PARA LEDGER.md (repo canónico `moev/`)
# Añadir tal cual a LEDGER.md en la integración de iter-35.
# (Este fichero es la entrada, no el LEDGER completo.)

## iter-35 (2026-12-16) — validate() MBB exige μ_B ≥ λ: la frontera post-cierre de D1b pasa a ser vinculante

- **Cambio de contrato (fail-closed)**: `MbbPlan::validate()`
  (`crates/moev-core/src/rotation/mbb.rs`) añade la frontera
  `μ_B ≥ λ` con la variante nueva
  `MbbError::SostenimientoInsuficiente { lambda, mu_b }` y el predicado
  `MbbPlan::sostenible()`. Orden de gates: solape (`μ_A+μ_B ≥ λ`) →
  sostenimiento (`μ_B ≥ λ`, inclusive) → ventana (`W ≥ W_min`).
  Fail-closed ante NaN (comparación falsa → error, nunca ventana).
- **Motivo (ley medida, no supuesta)**: la condición de cero pérdidas era
  demostrable para el SOLAPE pero declarativa para el TRAMO POST-CIERRE.
  D1b (iter-33) midió la pendiente: pico de cola ≈ `ε·λ·(W−H)` con
  `ε = 1 − μ_B/λ`; con ε = 0,12 (μ_B = 8.800 < λ = 10.000) el buffer de
  1.000 slots desborda → pérdidas reales tras el cierre con el solape
  "viable". El plan de referencia iter-32 (μ_B = 6.000) padecía exactamente
  ese hueco: validaba y perdía. iter-35 cierra el hueco en el gate.
- **Ficheros** (3, sellado iter-33 sustituido por iter-35):
  `crates/moev-core/src/rotation/mbb.rs`
  (c5356683… → `9d2e1fd1df1bae5071ef57e0d8b85bba5cce2e7d108ec6858320a2436ee52f67`),
  `crates/moev-core/src/rotation/mod.rs`
  (f8414da1… → `de43d624aa1955dc5f1e5982cfa1db1440397c5d140b8e5f3aea02bbaaf2bca1`;
  añade re-export `T_VERIF_REF_S`, pendiente cosmetic NEXT_STEPS §3),
  `crates/moev-core/tests/iter33_dolores_cierre.rs`
  (c2fc9ee4… → `35fda4814fc5c5e8fbf34e20a870a280da4681af6c60c8a28f7a61589e7bfbc3`;
  D1b ahora verifica el RECHAZO de los 3 planes deficitarios y la frontera
  inclusive μ_B = λ; la medición de la ley queda intacta).
- **Tests mbb.rs**: referencia sostenible `referencia(10⁴, 6·10³, 10⁴)`
  (H/W_min/λ·H/λ·W intactos); test NUEVO
  `plan_rechaza_b_no_sostenible_frontera_iter35` (frontera + inclusive +
  NaN fail-closed).
- **Verificación sandbox**: harness sin dependencias (mbb.rs bit-idéntico,
  stub de EpochSeqGuard) → 4/4 debug, 4/4 release, clippy --all-targets
  limpio. Evidencia: `evidence/iter35-harness-cargo-test.log`.
- **Pendiente de verificación en máquina del operador / CI**: suite
  completa del workspace (base 157); `tests/rotation_iss8b_mbb.rs` y
  `tests/rotation_cierre_iss8.rs` (no revisables desde el sandbox): si
  construyen planes con μ_B < λ esperando Ok, subir mu_b a λ o esperar
  `SostenimientoInsuficiente` — es EL PUNTO de iter-35, no una regresión.
- **Entrega pública**: paquete aditivo `iter35/` en Forja-orca/MoEV
  (engine + test + informe + evidencia + MANIFEST); `review/v12` sellado
  intacto.
