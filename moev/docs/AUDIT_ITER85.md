# AUDIT_ITER85.md — colateral de ganancias (OIM), bounty al delator y muestreo estratificado

- **Base:** `main` en `e06b77b` (docs de `iter-84`, PR #61; PR #60 `cd55667`,
  CI `51537813572` 6/6).
- **Entrada:** instrucción del operador de seguir el workflow punto a punto:
  relectura fresca, investigación primaria, plan de mutaciones, simulaciones
  físicas/matemáticas, revisión total, batería de tests, optimización y entrega
  lista para producción y para un mundo no confiable donde personas sin
  recursos puedan aportar y recibir inteligencia útil a diario.
- **Resultado:** `MUT-E1` implementado en motor y parcialmente cableado al
  gateway: regla OIM de ganancias como colateral (`OimAuditParams`),
  `BountyPolicy` con delator, `EarningsCollateralLedger`, muestreo
  estratificado coste/riesgo y riesgo por valor en el gateway; simulación
  `sim_iter85_oim_collateral.py`; documentación y límites honestos.

## 1. Relectura fresca (errores y posibles mejoras)

| # | Hallazgo | Archivo / referencia | Severidad | Estado en `iter-85` |
| --- | --- | --- | --- | --- |
| 1 | El gateway muestreaba siempre con `RiskFactors::default()`, ignorando el modelo `S-15` y el valor del recibo | `crates/moev-gateway/src/routes.rs` (`receipt_audit_decision`) | P1 economía | **Corregido parcialmente**: `risk_factors_for_value(cu_used_milli)`; 40 CU → 20‰, 900 CU → 29‰. El resto de factores exige estado persistido por trabajador y se declara límite |
| 2 | `EscrowLedger::apply_verdict` repartía 20 % auditor / 0 % delator / 80 % quema; sin incentivo para que un testigo reporte fraude | `crates/moev-core/src/audit.rs` | P1 incentivos | **Corregido**: `BountyPolicy::{LEGACY, WHISTLEBLOWER}` (10/10/80) y `apply_verdict_with_bounty`; `apply_verdict` conserva `LEGACY` |
| 3 | Un trabajador sin capital no podía participar: la fianza `S-18` (50 CU) excluye a quien empieza en 0 CU | `crates/moev-core/src/audit.rs`, `credit.rs` | P1 inclusión | **Implementado**: `EarningsCollateralLedger` con retención de 24 h y slash; pendiente de cablear al flujo de pagos del gateway |
| 4 | No existía la regla OIM de probabilidad de auditoría por colateral, arranque en frío ni carga de régimen | `crates/moev-core/src/audit.rs` | P1 auditoría | **Implementado**: `OimAuditParams` (`probability_ppm`/`_mille`, `cold_start_*`, `required_bond_milli`, `deters`, `steady_audits_per_day_milli`, `feasible`) |
| 5 | El PRF per-mille no resuelve tasas OIM bajas: a `λ=20.000/d`, `W=7 d` la tasa es 15,9 ppm y el per-mille la redondea a 1‰ (20 auditorías/día, 63× sobre-auditoría) | hallazgo de la simulación | P1 optimización | **Corregido**: `probability_ppm`, `cold_start_probability_ppm`, `SamplingPolicy::should_audit_ppm` (sorteo `1e-6`); per-mille se conserva |
| 6 | El muestreo en un solo pool diluye a 0 el estrato de generación (~5 % del coste) con presupuestos pequeños | `crates/moev-core/src/audit.rs` | P2 coste/calidad | **Corregido**: `allocate_stratified_samples` con mínimo 1 por estrato no vacío y resto proporcional a coste·riesgo |
| 7 | `GET /v1/audit/status` no publicaba parámetros OIM, bounty ni estratificación | `crates/moev-gateway/src/routes.rs` | P2 operador | **Corregido**: campos nuevos insertados vía `body.as_object_mut()` (el macro `json!` excede el límite de recursión) |
| 8 | Faltaban tests de riesgo por valor, bounty, colateral, estratificación y PRF ppm | tests | P2 verificación | **Añadidos**: `oim_colateral_bounty_y_muestreo_estratificado`, `earnings_collateral_lotes_ventana_slash_y_conservacion`, `receipt_audit_decision_pondera_valor_por_cu` |
| 9 | `MUT-L4`: el modelo de coste Qwen4 no separa CPU/RAM ni modela PLE SSD y caché fría | `docs/AUDIT_ITER83.md`, `S-87` | P1 modelo | **Sin cambio**; documentado |
| 10 | `MUT-V1`: tolerancia entre hardware no modelada | `docs/AUDIT_ITER83.md` | P1 verificación | **Sin cambio**; documentado |
| 11 | B-4 parcial: Bonsai medido en host de 224 GiB, falta portátil 4–6 GB y gate FFI | `docs/AUDIT_ITER84.md` | P1 hardware | **Sin cambio**; documentado |
| 12 | Bloqueos externos: TEE real, soak 24 h WAN, auditoría externa, HSM físico, multi-máquina real y P2P cifrado | `docs/RESEARCH_SYNTHESIS.md §5` | bloqueo externo | **Sin cambio**; honestidad mantenida |

## 2. Investigación en profundidad (papers, literatura y comunidad)

### 2.1 OIM: ganancias como colateral (arXiv:2611.01865 §5)

- Paper: OIM, *earnings as collateral* (<https://arxiv.org/html/2611.01865>),
  §5, Proposiciones 1–2 y Corolarios 1–2. Condición de no rentabilidad:
  `p·d·(B + E) ≥ γ·r`; con probabilidad mínima
  `p = ceil(κ·γ·r / (d·(B + E)))`. En arranque en frío, el colateral crece con
  cada trabajo (`E_j = j·r`), la primera tarea se audita siempre y
  `p_j = min{1, κγ/(d(j + B/r))}`; la fianza mínima para la primera tarea es
  `B ≥ max(0, γ/d − 1)·r` (112 mCU para `r = 1 CU`, `γ = 1`, `d = 0,9`).
- Carga en régimen (Corolario 1): `p·λ = κγ/(d·W_days)` auditorías por
  trabajador y día. Con `W = 24 h` son 2,2222/día; con `W = 7 días` (ejemplo
  del paper), 0,3175/día. El coste de auditoría no crece con `λ` si `p` se
  ajusta a la ventana, sino que se amortiza en la ventana.
- Participación (Proposición 2): existe tasa factible si `f/d ≤ ε/γ`; con
  `f = 0,05 %` (falsos positivos), `ε = 1 %`, `γ = 1`, `d = 0,9` hay banda
  `p ∈ [0,00111, 0,020]` (18×) a `E = 1.000 CU`; con `f = 1 %` no hay banda
  (`0,0111 > 0,01`). Moraleja: un juez con >1 % de falsos positivos rompe la
  participación de trabajadores pobres.
- Arranque en frío (Corolario 2): suma exacta de `p_j` con `B = 112 mCU`
  (1 CU por trabajo, primera tarea auditada) frente a la aproximación
  `(κγ/d)(1 + ln(dλW/(κγ)))`:

| W | λ (trabajos/día) | Suma exacta `Σ p_j` | Aprox. paper |
| --- | --- | --- | --- |
| 1 d | 200 | 11,63 | 12,22 |
| 1 d | 2.000 | 16,75 | 17,34 |
| 1 d | 20.000 | 21,87 | 22,46 |
| 7 d | 200 | 15,95 | 16,55 |
| 7 d | 2.000 | 21,08 | 21,66 |
| 7 d | 20.000 | 26,26 | 26,78 |

- Decisión MoEV: `W = 24 h` (`T_FRAUDE_SECS`, `S-18`) para alinear con la
  ventana de fraude vigente; el paper usa 7 días en su ejemplo. La simulación
  compara ambos y muestra que 7 días reduce la carga 7× a costa de retener
  colateral 7× más tiempo (inmoviliza ingresos del trabajador pobre).

### 2.2 FlashProve-Next y muestreo coste/riesgo (arXiv:2611.33741)

- FlashProve-Next (<https://arxiv.org/html/2611.33741v1>) mide que la
  generación es ~5 % del coste de verificación de una prueba; un muestreo
  plano por número de receipts diluye los estratos pequeños y caros. Su
  estratificación cost-weighted asigna presupuesto proporcional a
  `count · cost · risk`; MoEV añade un **mínimo de 1 muestra por estrato no
  vacío** si el presupuesto alcanza, para que generación nunca quede en 0 con
  presupuestos pequeños (la cola cara se cubre primero).
- Seal-Then-Sample (arXiv:2609.27367) confirma la necesidad de comprometer el
  trabajo antes de revelar la muestra (aleatoriedad post-commit) para evitar
  que el rico seleccione qué enseña. MoEV ya usa beacon post-ronda + PRF
  `BLAKE3` (`S-15`); `should_audit_ppm` extiende la resolución a 1 ppm.

### 2.3 Whistleblower, falsos reportes y límites de incentivos

- Proof of Diligence (AFT 2024) propone un esquema de recompensa al delator
  financiado con el slash; Polkadot/Web3 Foundation usan ~10 % del slashed para
  reporters. MoEV adopta `WHISTLEBLOWER = 10 % auditor / 10 % delator / 80 %
  quema` (el 20 % histórico de auditor se reparte, el 80 % se sigue quemando).
- «Whistleblower rewards, false reports, and corporate fraud» (EJLE 2021)
  muestra que una recompensa sin coste para el denunciante atrae reportes
  falsos. Por eso MoEV no paga por acusar: el bounty sale solo de un slash
  efectivo (`FraudAttributed`), exige auditor registrado y disjunción
  acusado/auditor/delator; quien acusa en falso no cobra y arriesga su fianza.
- «(Im)possibility of Incentive Design for Challenge-based Blockchain
  Protocols» (WTSC26) formaliza que ningún esquema de solo recompensa
  incentiva honestidad si el coste de atacar es menor que el de ser honesto:
  la condición OIM (`p·d·(B+E) ≥ γ·r`) y la participación (`f/d ≤ ε/γ`) son
  las dos caras necesarias; el colateral de ganancias es la pieza que faltaba
  para quien no tiene capital inicial.

## 3. Plan de mutaciones

| ID | Cambio | Archivos | Verificación |
| --- | --- | --- | --- |
| `MUT-E1a` | Regla OIM y resolución ppm | `crates/moev-core/src/audit.rs` (`OimAuditParams`, `should_audit_ppm`, `risk_factors_for_value`) | test `oim_colateral_bounty_y_muestreo_estratificado` (OIM, ppm, arranque, fianza, riesgo) |
| `MUT-E1b` | Bounty al delator y slash con política | `crates/moev-core/src/audit.rs` (`BountyPolicy`, `apply_verdict_with_bounty`) | test de conservación 10/10/80 y validación de disjunción |
| `MUT-E1c` | Colateral de ganancias | `crates/moev-core/src/credit.rs` (`EarningsCollateralLedger`, `EarningLot`, `CollateralSlash`) | test `earnings_collateral_lotes_ventana_slash_y_conservacion` |
| `MUT-E1d` | Muestreo estratificado | `crates/moev-core/src/audit.rs` (`AuditStratum`, `allocate_stratified_samples`) | test de suma, mínimo por estrato, riesgo 10× |
| `MUT-E1e` | Riesgo por valor y estado OIM en gateway | `crates/moev-gateway/src/routes.rs` | test `receipt_audit_decision_pondera_valor_por_cu`; `GET /v1/audit/status` |
| `MUT-D85` | Simulación, evidencia y documentación | `scripts/sim_iter85_oim_collateral.py`, `evidence/iter85-*.log`, docs | normal y `-O` → `SIM_ITER85_PASS`; gates locales |

## 4. Simulación matemática y física

`scripts/sim_iter85_oim_collateral.py` (determinista, sin dependencias, seguro
con `-O`; salida normal y `-O`: `SIM_ITER85_PASS`;
`evidence/iter85-sim-oim.log`, 34 líneas LF, 0 CR, 2 236 B, sha256
`ad4f0fce1776851b416908cc75627aed321a16aef6136451abe13491c849a113`):

- **Carga y participación:** `W = 1 d` → 2,2222 auditorías/trabajador/día;
  `W = 7 d` → 0,3175/día. `p_min` a `λ = 200 / 2.000 / 20.000`:
  11,11 / 1,11 / 0,111‰ (`W = 1 d`) y 1,587 / 0,159 / 0,0159‰ (`W = 7 d`).
  `f = 0,05 %` factible (`0,00056 ≤ 0,01`), `f = 1 %` no factible; banda a
  `E = 1.000 CU`: factor 18×.
- **Arranque en frío:** tabla de §2.1; fianza mínima 0,1111·r = 112 mCU para
  `r = 1 CU`; la primera tarea con `B = 0` no deterra (`0,9·r < r`) y con
  `B = 112 mCU` sí (`1,0008·r ≥ r`).
- **Deterrencia (Prop. 1):** margen peor por trabajo −0,80 mCU (≤ 0);
  exceso esperado por ventana de 1 día −198.910 mCU (`λ=200`) y −1.999.796 mCU
  (`λ=2.000`); a 30 días −5,97 M y −59,99 M mCU. Monte Carlo determinista de
  30 días (10 corridas, ataque constante): medio −5,87 M y −53,53 M mCU;
  672 y 692 capturas. La varianza es alta porque el ataque rara vez es cazado;
  la garantía es la cota esperada, no una corrida individual.
- **Libro de colateral:** 3 lotes (1.000+2.000+4.000 mCU); tras vencer solo
  el de `ts=100`: `accrued=7.000`, `pending=2.000`, `withdrawable=3.000`,
  slash del 50 % = 1.000 → `bounties=400` (200 auditor + 200 delator),
  `burned=1.600`; cuadre exacto.
- **Estratificación:** cartera 95 % input / 5 % generación; presupuesto 2 →
  `[1,1]` (pool único daría generación ≈0), 10 → `[9,1]`, 20 → `[19,1]`,
  50 → `[49,1]`; riesgo 10× con presupuesto 50 → `[45,5]`; suma exacta y
  topes respetados.
- **Límite de resolución:** con `λ = 20.000/d`, `W = 7 d`, la tasa OIM es
  15,9 ppm; en per-mille se redondeaba a 1‰ (20 auditorías/día vs 0,317/día,
  63×). Por eso el motor expone ppm y el PRF `should_audit_ppm`.

## 5. Implementación

- `crates/moev-core/src/audit.rs`:
  - Constantes `OIM_GAIN_MILLE`, `OIM_DETECTION_MILLE`, `OIM_SAFETY_MILLE`,
    `OIM_WINDOW_SECS`, `HIGH_VALUE_FULL_CU_MILLI`.
  - `BountyPolicy::{LEGACY, WHISTLEBLOWER}`, `conserves`.
  - `OimAuditParams` con `probability_ppm`, `probability_mille`,
    `cold_start_probability_ppm`, `cold_start_probability_mille`,
    `required_bond_milli`, `deters`, `steady_audits_per_day_milli`,
    `feasible`; `AuditError::BadBountyPolicy`.
  - `SamplingPolicy::should_audit_ppm` (PRF `BLAKE3`, sorteo `% 1_000_000`).
  - `AuditStratum`, `allocate_stratified_samples`.
  - `risk_factors_for_value(cu_used_milli)`.
  - `EscrowLedger::apply_verdict_with_bounty`; `SlashOutcome::Slashed` añade
    `whistleblower_reward_milli`.
- `crates/moev-core/src/credit.rs`: `EarningLot`, `CollateralSlash`,
  `EarningsCollateralLedger` (`accrue`, `pending_milli`,
  `withdrawable_milli`, `bounty_milli`, `release_matured`, `slash_fraud`,
  totales, `conserves`).
- `crates/moev-gateway/src/routes.rs`: `receipt_audit_decision` usa
  `risk_factors_for_value`; `GET /v1/audit/status` publica política OIM,
  bounty y estratificación (inserción vía `as_object_mut`).
- Tests nuevos: `oim_colateral_bounty_y_muestreo_estratificado` (core),
  `earnings_collateral_lotes_ventana_slash_y_conservacion` (core),
  `receipt_audit_decision_pondera_valor_por_cu` (gateway).

## 6. Verificación local y CI

Evidencia local `evidence/iter85-gates.log` (10 líneas, 1 201 B, 0 CR, sha256
`4112d474cb970819f2e8d90eb29a9a9db6daf2178098f5b428666df875680afa`):

- `cargo +1.100.1 fmt --check` → `FMT=0`.
- `cargo +1.100.1 clippy --locked -p moev-core -p moev-gateway --all-targets
  -- -D warnings -W clippy::pedantic -W clippy::nursery` → `CLIPPY=0` (corrigió
  3 docs comments largos, 1 redundant clone, 3 `const fn` y 2
  `too_many_lines`).
- `cargo +1.100.1 test --locked -p moev-core --release` → `CORE_TEST=0`,
  **145 passed, 0 failed** (lib 102 + 43 en 11 suites de integración y
  doctests).
- `cargo +1.100.1 test --locked -p moev-gateway --release` → `GW_TEST=0`,
  **108 passed, 0 failed** (lib 29 + `gateway_tests` 79).
- `python -m py_compile scripts/sim_iter85_oim_collateral.py` → 0; simulación
  normal y `-O` → `SIM_ITER85_PASS`; `cargo +1.100.1 build --locked --release
  --workspace` → `BUILD=0` (2m 01s).
- CI del PR funcional #62: run `51547988046` sobre `22e7ed4`, **6/6
  `success`** (Miri 15m12s, gates 12m2s, aarch64 QEMU 8m27s, Windows MSVC
  4m33s, consensus 1m17s, cargo-audit 16s); merge squash `10a4b4a`.

## 7. Límites declarados y siguiente

- **Cableado parcial:** el riesgo por valor muestrea de verdad en el gateway y
  `GET /v1/audit/status` expone la política, pero `EarningsCollateralLedger`
  y `BountyPolicy` aún no se persisten ni liquidan en el flujo
  `/v1/audit/verdict`/pagos del gateway (no hay endpoint de depósitos/fianzas
  ni `SessionLog` nuevo para lotes de colateral). Las primitivas están en el
  motor con tests y simulación; cablearlas exige formato persistente y
  recovery, trabajo de la siguiente iteración.
- **Modelo OIM:** asume juez racional con `d = 0,9`; no modela colusión de
  auditores, fallos del juez ni acusaciones falsas coordinadas. La simulación
  es determinista y no sustituye una red multi-máquina real.
- **Ventana:** el gateway no configura `W`; el motor usa 24 h (`S-18`) y la
  simulación compara con 7 días. La fianza mínima de primera tarea se modela
  en `OimAuditParams`, no se exige aún en el alta de trabajadores.
- **Siguientes:** cablear colateral/bounty al gateway y a `SessionLog`;
  `MUT-L4` (PLE SSD/caché fría y calibración Qwen4); `MUT-V1` (tolerancia
  hardware); B-4 (portátil 4–6 GB + FFI `BONSAI_FFI_STANDARD_PASS`); bloqueos
  externos TEE real, soak 24 h WAN, auditoría externa, HSM físico,
  multi-máquina real y P2P cifrado.
