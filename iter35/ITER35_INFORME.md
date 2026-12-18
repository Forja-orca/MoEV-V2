# ITER-35 — INFORME: `MbbPlan::validate()` exige `μ_B ≥ λ` (frontera post-cierre de D1b)

Fecha UTC: 2026-12-16. Alcance: `crates/moev-core/src/rotation/mbb.rs`,
`crates/moev-core/src/rotation/mod.rs`,
`crates/moev-core/tests/iter33_dolores_cierre.rs`.

## 1. Qué cambia

`MbbPlan::validate()` (mbb.rs) validaba el plan de handoff make-before-break
con DOS condiciones: viabilidad del solape (`μ_A + μ_B ≥ λ`) y ventana
suficiente (`W ≥ W_min = H + 3·RTT`). iter-35 añade la TERCERA, que antes era
sólo una propiedad declarada y no un gate:

- **`μ_B ≥ λ` (sostenimiento post-cierre)** — B en solitario debe igualar o
  superar la llegada, porque tras el cierre de A no queda nadie más
  sirviendo. Nueva variante de error `MbbError::SostenimientoInsuficiente
  { lambda, mu_b }`; nuevo predicado público `MbbPlan::sostenible()`.

La condición de cero pérdidas pasa de una frontera a DOS, y ambas quedan
vinculantes en `validate()` (fail-closed: si cualquiera falla, el handoff se
APLAZA — nunca se abre una ventana que puede perder trabajo).

## 2. Por qué (la ley que lo exige ya estaba medida)

La matemática de mbb.rs tenía dos tramos con drift distinto:

- **Tramo solape `[0, H)`**: sirven A y B a la vez; la cola no crece si
  `μ_A + μ_B ≥ λ` (drift de Lyapunov ≤ 0). Esta frontera sí estaba
  validada desde iter-32.
- **Tramo post-cierre `[H, W)` y estado estacionario después**: sirve B
  SOLO. Si `μ_B < λ`, la cola crece a ritmo `ε·λ` con `ε = 1 − μ_B/λ`.

El test D1b de iter-33 (`dolor1b_mbb_pico_cola_lineal_en_deficit`) midió esa
frontera con pendiente: **pico de cola ≈ `ε·λ·(W−H)`** — lineal en ε, y con
ε = 0,12 el pico ≈ 1.140 slots **desborda el buffer de 1.000** (pérdidas
reales, no hipotéticas). Es decir: el plan de referencia de iter-32/33 con
`μ_B = 6.000 < λ = 10.000` validaba, abría ventana y PERDÍA trabajo tras el
cierre — exactamente la clase de afirmación declarativa (no falsable) que la
revisión externa marcó como dolor. iter-35 la convierte en gate.

## 3. La corrección, con precisión

- Orden de evaluación en `validate()`: (1) `viable()` — conserva la
  semántica del error `CapacidadInsuficiente` para planes con solape
  deficitario; (2) `sostenible()` — NUEVO; (3) `window_sufficient()`.
- **NaN sigue fallando cerrado**: toda comparación con NaN es falsa, así que
  un plan con `λ`/`μ` NaN cae en la primera frontera (error, no ventana).
- La frontera es **inclusive**: `μ_B = λ` exacto (drift post-cierre = 0)
  pasa — lo verifican el test unitario nuevo y D1b.
- `MbbHandoff::new` ya panicaba en debug con planes inviables vía
  `debug_assert!(plan.validate().is_ok())`; con el cambio, también aborta
  planes sin sostenimiento (documentado en su doc-comment).
- Doc-comments actualizados en la cabecera de mbb.rs (dos fronteras con la
  ley D1b citada), en `viable()` (ahora "EN EL SOLAPE") y en
  `MbbPlan::referencia` (la referencia sostenible es `μ_B = λ`).

## 4. Cambios en tests (semántica endurecida, ley intacta)

| Fichero | Test | Antes | Después |
|---|---|---|---|
| mbb.rs | `plan_referencia_matematica` | `referencia(10⁴, 6·10³, 6·10³)` validaba | `referencia(10⁴, 6·10³, 10⁴)` — referencia sostenible; H/W_min/λ·H/λ·W intactos (no dependen de μ_B) |
| mbb.rs | `plan_rechaza_capacidad_y_ventana_insuficientes` | p2 (`rtt 0,30`, `t_verif 0,50`) caía en Ventana con `μ_B < λ` | p2 con `μ_B = λ` para que el rechazo caiga donde toca (VENTANA, no capacidad) |
| mbb.rs | `plan_rechaza_b_no_sostenible_frontera_iter35` | no existía | NUEVO: μ_B = 8.800 rechazado (frontera), μ_B = 10⁴ aceptado (inclusive), λ NaN rechazado (fail-closed) |
| iter33_dolores_cierre.rs | `dolor1b_…` | `assert!(plan.validate().is_ok())` para planes deficitarios | `assert_eq!(plan.validate(), Err(SostenimientoInsuficiente{…}))` para los 3 ε; la MEDICIÓN de la ley (simulador local, pendiente en ε, desborde con ε=0,12) queda intacta; frontera inclusive μ_B = λ verificada al final |
| iter33_dolores_cierre.rs | `dolor1_…` / `dolor2_…` | intactos | intactos (sus planes ya eran sostenibles: μ_B = λ) |
| rotation/mod.rs | re-exports | `T_VERIF_REF_S` sin re-exportar (pendiente cosmetic de NEXT_STEPS §3) | re-exportado; doc del bullet mbb actualizado (dos fronteras) |

## 5. Verificación y obligaciones pendientes

**Hecho en sandbox (evidence/iter35-harness-cargo-test.log, sello UTC en
línea 1)**: harness sin dependencias externas que compila el `mbb.rs`
entregable BIT-IDÉNTICO (sha256 `9d2e1fd1…`) contra un stub de
`EpochSeqGuard` (semántica de dedup `(epoch, seq)`):

- `cargo test --offline` (debug): **4/4 ok** — incluido el test nuevo de
  frontera.
- `cargo clippy --all-targets --offline`: **0 warnings**.
- `cargo test --release --offline`: **4/4 ok**.

**Obligaciones de verificación en la máquina del operador / CI** (el sandbox
no tiene el workspace canónico):

1. Re-ejecutar la suite completa (`cargo test --locked -p moev-core` +
   release; base 157 tests del workspace).
2. **Compatibilidad iter-32**: `tests/rotation_iss8b_mbb.rs` y
   `tests/rotation_cierre_iss8.rs` no son revisables desde el sandbox (no
   viajan en el paquete público v12; el árbol canónico vive en las máquinas
   del operador). Si alguno construye planes con `μ_B < λ` esperando
   `validate().is_ok()`, la corrección es mecánica y es EL PUNTO de
   iter-35: subir `mu_b` a `λ` (plan sostenible) o esperar el nuevo error
   `SostenimientoInsuficiente`. El plan de referencia del contrato pasa a
   ser `MbbPlan::referencia(10_000.0, 6_000.0, 10_000.0)`.
3. Sellado: los tres ficheros NO conservan el sello iter-33 (está
   intencionadamente roto por la corrección); registrar la sustitución en el
   MANIFEST como iter-35 (el paquete iter-33 queda como historia).

## 6. Sello de integridad

| Pieza | sha256 (pre-fix, iter-33) | sha256 (post-fix, iter-35) |
|---|---|---|
| `rotation/mbb.rs` | `c535668378124ee1268e40468d88dad582a95482fd1905458a8b25e27e732906` | `9d2e1fd1df1bae5071ef57e0d8b85bba5cce2e7d108ec6858320a2436ee52f67` |
| `rotation/mod.rs` | `f8414da1ac180e18ab0d86cb2f627f837befa89fe09a8f8bf9a685d78fa0c2f7` | `de43d624aa1955dc5f1e5982cfa1db1440397c5d140b8e5f3aea02bbaaf2bca1` |
| `tests/iter33_dolores_cierre.rs` | `c2fc9ee4b4544a5421ea2e868a977065d40b17efcf36bd65347b146da5a4c08a` | `35fda4814fc5c5e8fbf34e20a870a280da4681af6c60c8a28f7a61589e7bfbc3` |

## 7. Entrega

Paquete ADITIVO en este repo (no toca `review/v12` sellado ni el MANIFEST de
553 ficheros): `iter35/` con engine + test + informe + evidencia + MANIFEST
propio + entrada LEDGER preparada. Integración en el repo canónico (`moev/`):
copiar los 3 ficheros a sus rutas canónicas y añadir la entrada LEDGER —
orden de copiado y hashes en `iter35/iter35-paquete-MANIFEST.sha256`.
