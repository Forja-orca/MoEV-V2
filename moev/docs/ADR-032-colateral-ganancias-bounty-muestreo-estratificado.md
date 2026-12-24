# ADR-032 — Colateral de ganancias (OIM), bounty al delator y muestreo estratificado (`MUT-E1`)

- **Estado:** aceptado (`iter-85`, 2026-12-24).
- **Alcance:** `crates/moev-core/src/audit.rs` (`BountyPolicy`, `OimAuditParams`,
  `AuditStratum`, `risk_factors_for_value`, `allocate_stratified_samples`,
  `SamplingPolicy::should_audit_ppm`, `EscrowLedger::apply_verdict_with_bounty`),
  `crates/moev-core/src/credit.rs` (`EarningsCollateralLedger`),
  `crates/moev-gateway/src/routes.rs` (`receipt_audit_decision`,
  `GET /v1/audit/status`).
- **Referencias:** OIM, *earnings as collateral* (arXiv:2611.01865 §5,
  <https://arxiv.org/html/2611.01865>); FlashProve-Next (arXiv:2611.33741,
  <https://arxiv.org/html/2611.33741v1>); Seal-Then-Sample (arXiv:2609.27367);
  Proof of Diligence (AFT 2024); «Whistleblower rewards, false reports, and
  corporate fraud» (EJLE 2021); «(Im)possibility of Incentive Design for
  Challenge-based Blockchain Protocols» (WTSC26).
- **Relación:** extiende [`ADR-027`](ADR-027-dual-role-auditor-certificate-pay.md)
  (roles duales, `AUDC1`/`AUPA1`, fondo de auditoría del 3 %).

## Contexto

La relectura de `iter-85` encontró cuatro huecos en la economía de auditoría:

1. El gateway muestreaba siempre con `RiskFactors::default()`, ignorando el
   valor del recibo (`S-15`).
2. Un trabajador sin capital no podía ser auditado con garantía: la fianza
   mínima `S-18` (50 CU) excluye a quien empieza con 0 CU, y no había colateral
   derivado de sus propias ganancias pendientes.
3. El reparto de un slash (`EscrowLedger::apply_verdict`) era 20 % auditor /
   0 % delator / 80 % quema: no incentivaba a un testigo a reportar fraude.
4. El muestreo era un único pool ponderado; un estrato pequeño pero caro
   (generación, ~5 % del coste en FlashProve-Next) podía quedar en 0 muestras
   con presupuestos pequeños.

## Decisión

### 1. OIM: ganancias como colateral (`OimAuditParams`)

- Parámetros enteros por defecto: `γ = 1.000` (ganancia conservadora = pago),
  `d = 900` (90 % de detección), `κ = 2.000` (seguridad 2×) y
  `W = 24 h` (`T_FRAUDE_SECS`); la simulación compara con `W = 7 días`.
- Probabilidad mínima que hace no rentable el fraude:
  `p · d · (B + E) ≥ γ · r` ⇒ `p = ceil(κ·γ·r / (d·(B + E)))`, con `B` fianza
  y `E` ganancias pendientes. Se expone en ppm (`probability_ppm`, resolución
  `1e-6`, necesaria en alto caudal) y en per-mille (`probability_mille`,
  derivada de ppm y saturada a 1.000).
- Arranque en frío (Corolario 2): en el `j`-ésimo trabajo (1-based) el pago
  actual ya está en la ventana, `E_j = j·r`, la primera tarea se audita
  siempre y `p_j = min{1, κγ/(d(j + B/r))}` (`cold_start_probability_ppm` /
  `_mille`). Fianza mínima para la primera tarea:
  `B ≥ max(0, γ/d − 1)·r` (`required_bond_milli`; 112 mCU para `r = 1 CU`).
- Carga en régimen (Corolario 1): `κγ·86.400 / (d·W)` mili-auditorías por
  trabajador y día (`steady_audits_per_day_milli`; 2,2222/día con `W = 24 h`,
  0,3175/día con `W = 7 días`).
- Participación (Proposición 2): existe tasa factible si `f/d ≤ ε/γ`
  (`feasible`); con `f = 0,05 %`, `ε = 1 %`, `γ = 1`, `d = 0,9` hay banda
  `p ∈ [0,00111, 0,020]` (factor 18×) a `E = 1.000 CU`; con `f = 1 %` no hay.
- `SamplingPolicy::should_audit_ppm` usa el PRF `BLAKE3` con sorteo uniforme
  `0..1.000.000`; `should_audit` (per-mille) se conserva intacto.

### 2. Bounty al delator (`BountyPolicy`)

- `LEGACY`: 200‰ auditor / 0‰ delator / 800‰ quema (comportamiento histórico).
- `WHISTLEBLOWER`: 100‰ auditor / 100‰ delator / 800‰ quema. Conserva el
  total; el polvo de redondeo va a quema. No se crea fondo nuevo ni se emite CU.
- `EscrowLedger::apply_verdict_with_bounty` valida que las fracciones suman
  1.000 (`BadBountyPolicy`), exige auditor registrado y disjunción del delator
  respecto a acusado y auditor (`NotDisjoint`), y paga el bounty solo si el
  veredicto es `FraudAttributed`. `apply_verdict` delega con `LEGACY`.
- `SlashOutcome::Slashed` añade `whistleblower_reward_milli`.

### 3. Colateral de ganancias (`EarningsCollateralLedger`)

- Cada pago se acredita como lote pendiente (`accrue(node, amount, ts)`) y
  queda embargable durante `T_FRAUDE_SECS`; al vencer la ventana,
  `release_matured` lo mueve a `withdrawable`.
- `slash_fraud` toma `fraction_mille` de lo pendiente (lotes más antiguos
  primero), exige auditor y delator disjuntos del acusado, reparte con
  `BountyPolicy` y devuelve `CollateralSlash`.
- Invariante de conservación: `accrued = pending + withdrawable + bounties +
  burned` (`conserves`). Sin capital previo, el trabajador empieza a construir
  colateral con su propio trabajo.

### 4. Muestreo estratificado y riesgo por valor

- `allocate_stratified_samples(budget, strata)`: mínimo 1 muestra por estrato
  no vacío si el presupuesto alcanza; el resto se reparte de forma
  proporcional a `count · cost_milli · max(risk_mille, 1)` con resto mayor y
  desempate determinista (peso y orden). Respeta el tope `count` de cada
  estrato y la suma exacta del presupuesto cuando hay unidades suficientes.
- `risk_factors_for_value(cu_used_milli)`: `high_value_mille =
  min(1.000, cu_used_milli / 1.000)` (`HIGH_VALUE_FULL_CU_MILLI = 1.000 CU`).
  El gateway aplica este riesgo en `receipt_audit_decision`; 40 CU dan
  `p = 20‰` y 900 CU dan `p = 29‰`. El resto de factores `S-15` (nodo nuevo,
  reputación, anomalía, crisis) requieren estado persistido por trabajador y
  no se inventan.
- `GET /v1/audit/status` publica `risk_model`,
  `high_value_full_cu_milli`, `oim_gain_mille`, `oim_detection_mille`,
  `oim_safety_mille`, `oim_window_secs`,
  `oim_steady_audits_per_day_milli`, `oim_first_job_always_audited`,
  `bounty_auditor_mille`, `bounty_whistleblower_mille`,
  `bounty_burned_mille` y `stratified_sampling`.

## Consecuencias

- Un trabajador sin recursos puede participar sin fianza inicial: su primer
  pago queda en la ventana de 24 h y sirve de colateral; la fianza mínima
  para la primera tarea es 11,1 % del pago, no 50 CU.
- El delator cobra 10 % del slash sin fondo adicional; quien acusa en falso
  no cobra y puede perder su propia fianza (el veredicto exige fraude
  atribuido y firma registrada).
- La resolución ppm evita sobre-auditar en alto caudal: con `λ = 20.000/d`,
  `W = 7 d`, la tasa OIM es 15,9 ppm (0,3175 auditorías/día); el per-mille
  antiguo la habría redondeado a 1‰ (20 auditorías/día, 63×).
- La estratificación garantiza al menos una muestra de generación con
  presupuestos pequeños y concentra el resto en estratos caros/riesgosos.

## Límites

- `EarningsCollateralLedger` y `should_audit_ppm` son primitivas de motor
  probadas con tests y simulación; el gateway todavía **no** persiste lotes de
  colateral ni liquida bounties en `/v1/audit/verdict`. El único cableado real
  es el riesgo por valor en el muestreo y la exposición de política en
  `GET /v1/audit/status`.
- El modelo OIM asume un juez racional con detección `d = 0,9`; no modela
  colusión de auditores, jueces que fallan, ni acusaciones falsas coordinadas.
  La simulación es determinista y no sustituye una red multi-máquina real.
- La ventana de ventaja del trabajador se fija a 24 h (`S-18`); el paper usa
  ejemplos de 7 días. La comparación 24 h vs 7 días está en la simulación, no
  en un parámetro de configuración del gateway.
- `MUT-L4` (PLE SSD/Qwen4), `MUT-V1` (tolerancia hardware), B-4 (portátil
  4–6 GB + FFI) y los bloqueos externos siguen pendientes.

## Addendum `iter-86` — cableado del colateral y bounties (`MUT-E2`)

`iter-86` cierra el límite de persistencia/liquidación de este ADR con el
nuevo [ADR-033](ADR-033-colateral-persistente-cols1-verdict-binding.md):

- `COLS1` (`KIND_COLLATERAL_SLASH = 14`, 112 B fijos) persiste cada slash con
  `challenge_id`, acusado, auditor, delator opcional, fracción, importe,
  reparto y política; `decode_strict` valida cuadre exacto y la conservación
  incluye el polvo de redondeo a quema.
- El gateway acumula participantes desde `CLCR1` (`POST /v1/cluster/receipt`) y
  reconstruye el libro al arrancar recorriendo `kind = 3` y `kind = 14` en
  orden de append (`collateral_replay_records`).
- `POST /v1/audit/verdict` exige binding `auditor_node_id ↔ pubkey` registrada
  antes del dedup, desafío conocido y acusado coherente para
  `FraudAttributed`; con claves configuradas un auditor registrado dispara un
  único slash del 100 % por desafío (10 % auditor / 10 % delator / 80 % quema;
  sin delator real 10/0/90). En modo abierto sin claves no se slashea.
- `GET /v1/earnings/collateral/{node_id}` expone pendiente, retirable,
  bounties y totales, y congela la liberación mientras hay un desafío abierto;
  `CHALLENGE_TTL_SECS` pasa a 24 h para cubrir la ventana de veredicto.
- `GET /v1/audit/status` y la respuesta de `/v1/audit/verdict` publican los
  campos de colateral; el test ppm reduce a 200 muestras bajo `cfg!(miri)`.
- Límites siguen: desafíos en memoria, confianza del auditor registrado sin
  quórum de slash, delator autodeclarado, crash `AUDV1`→`COLS1` y ausencia de
  endpoint de retiro; ver `ADR-033` y `docs/AUDIT_ITER86.md §7`.
