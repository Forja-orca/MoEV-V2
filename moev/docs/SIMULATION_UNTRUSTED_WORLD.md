# Simulación determinista del mundo no confiable — MoEV (`iter-63`–`iter-81`)

Resultados exactos y reproducibles generados por
[`scripts/simulate_untrusted_world.py`](../scripts/simulate_untrusted_world.py)
(ejecutado con `python scripts/simulate_untrusted_world.py` y `python -O`,
semilla determinista fija, `SIMULATE_UNTRUSTED_WORLD_PASS`).

> **Regla epistémica:** estas cifras son modelos matemáticos/adversariales y
> simulaciones deterministas con parámetros declarados en el script; **no**
> sustituyen mediciones multi-host WAN en hardware físico. En la §8 se usa
> `BLAKE2b-256` de la stdlib de Python como proxy estructural del árbol RFC 6962
> (`0x00`/`0x01`), que en Rust emplea `BLAKE3`.

## 1. Decodificación especulativa exacta (Leviathan) + compresión `DISCO`

- Parámetros: `k = 4`, `α = 0,7`.
- Valor exacto geométrico: `b_exact = 2,7731` frente a la aproximación ingenua
  `b_naive = 3,8000` (**37,0 % de sobreestimación**).
- Latencia por token en `MoE-20B` (`K = 10` etapas):
  - `RTT = 10 ms`: `27,7 ms/tok` (naive) vs `37,9 ms/tok` (exact)
  - `RTT = 20 ms`: `51,3 ms/tok` (naive) vs `70,4 ms/tok` (exact)
  - `RTT = 50 ms`: `122,4 ms/tok` (naive) vs `167,7 ms/tok` (exact)
  - `RTT = 100 ms`: `240,8 ms/tok` (naive) vs `330,0 ms/tok` (exact)
  - `RTT = 150 ms`: `359,2 ms/tok` (naive) vs `492,3 ms/tok` (exact)
- Ancho de banda de logits `DISCO` (`V = 151.936`, `k = 4`): `1.215.488 B`
  (logits completos) frente a `32 B` (índice + escalar) — **reducción `37.984×`**.

## 2. `TOPLOC` + `VeriLLM`: detección de fraude y ganancia esperada

| Etapas fraudulentas | `p_detect` | `EV_attacker` (`mCU`) |
| ---: | ---: | ---: |
| 1 | 2,0 % | −188,0 |
| 10 | 18,3 % | −1.709,3 |
| 50 | 63,6 % | −5.758,3 |
| 200 | 98,2 % | −7.424,1 |

- Huella `TOPLOC`: `258 B` vs `262.144 B` de activaciones crudas
  (**reducción `1.016×`**).
- Ratio de carga de pesos `VeriLLM` (`512` tokens): `0,20 %` (prefill por lote
  vs decode).

## 3. Economía altruista sin GPU, redondeo `µCU` y resistencia Sybil

- Micro-worker (`500` tareas × `0,4 mCU`): suelo entero heredado **`0 mCU`** vs
  acumulador `SubMcuAccumulator` (`µCU`) **`200 mCU`**.
- Fondo altruista (`2 %` del bruto en una red de `1.000` nodos): `288,0 CU/h` →
  **`120` peticiones/usuario/h** para `200` usuarios sin GPU (`AltruisticQuotaPolicy`).
- Ataque Sybil (`100` identidades, `pow_bits = 16`): `6.553.600` hashes PoW,
  recompensa no verificada `0,0`, fianza expuesta `100.000 mCU`.

## 4. Planificación `Halda`/ECT, `MBB` estocástico y conectividad NAT P2P

- `assign_het` (`80 TF + 3 × 0,8 TF`, `20 × 1 TF`): makespan ingenuo `1,250 s`
  vs ECT **`0,250 s` (`5,0×` más rápido)**.
- Probabilidad estocástica de desbordamiento `MBB` (`buffer > 15`, `λ = 100,0`,
  `W = 2,0 s`): **`96,6 %`** con `μ = λ` vs **`4,0 %`** con `μ = 121,2`.
- Conectividad NAT P2P (`2.000` pares domésticos): **`71,7 %`** QUIC directo,
  **`28,3 %`** fallback por relay, **`100,0 %`** conectados.

## 5. Traza adversarial `HotStuff-2` (`n = 4, f = 1, v = 0 → v = 1`)

- Commit bifurcado posible bajo `TwoChain` sin `local_voted_height`:
  - `pre_fix = True` (**P0 confirmado**)
  - `post_fix = False` (**bloqueado** en `iter-63`, `PR #29`, test de regresión
    `no_doble_propuesta_conflictiva_entre_vistas_sin_qc`).

## 6. `TOPLOC` polinómico `TPLC1` sobre $\mathbb{F}_{2^{31}-1}$, frontera de exponente y dedup (`iter-68`)

- Primo de Mersenne $p = 2^{31} - 1 = 2.147.483.647$, dimensión `Qwen2.5`
  `dim = 151.936` (`k = 4`): `horner_exact = True`, `off_peak_diff = True`,
  tamaño codificado `TPLC1` exacto **`59 B`** (`5 + 4 + 2 + 4×4 + 32`).
- Distancia cuantizada lineal `(exp << 8) | mant_hi`:
  `|1.999 − 2.001| = 1` paso (`<= 8` aceptado en frontera), frente a
  `|1.0 − 4.0| = 512` pasos (`> 8` rechazado; cierra el antiguo cortocircuito
  `exp_delta > 0`).
- Ataque por índices duplicados `[3, 3, 3, 3]`: `unique_overlap = 250‰`
  (`< 750‰`, rechazado).

## 7. `HotStuff-2`: salto prematuro de vista vs quórum `2f+1` y guardia de líder (`iter-67`)

- `n = 4, f = 1`, `200` épocas con 1 nodo bizantino emitiendo timeouts y
  propuestas suplantadas:
  - Pre-fix (`on_timeout()` avanza vista sin quórum y sin guardia de líder):
    `view_splits = 200`, `spoof_leader_accepted = 200`.
  - Post-fix (`sign_new_view()` espera quórum `2f+1` y `on_proposal_from_leader`
    exige `leader(view)`): `view_splits = 0`, `spoof_leader_accepted = 0`.

## 8. Persistencia `CTSH1` y marca alta externa `.hwm` anti-rollback (`R-28`, `iter-66`)

- Proxy estructural RFC 6962 (`BLAKE2b-256` en Python; `BLAKE3` en Rust) con
  `HWM = (64, 6889649cb9d6…)`:
  - Truncamiento/rollback a `32` hojas: `truncate_32 = False` (rechazado).
  - Equivocación/fork en tamaño `64`: `fork_64 = False` (rechazado).
  - Reinicio y extensión legítima a `80` hojas preservando el prefijo `0..64`:
    `grow_80_consistent = True` (aceptado).

## 9. `TOPLOC`: ataques de truncación y *stuffing* (`PR-M`, `iter-70`)

- Truncación (`1/16` picos coincidentes frente a polinomio `TPLC1` de `k = 16`):
  `pre_fix_accept = True` (bypass), `post_fix_accept = False` (rechazado).
- *Stuffing* (`256/16` entradas en `verify_toploc`):
  `pre_fix_accept = True` (bypass), `post_fix_accept = False` (rechazado).

## 10. Liveness de `view-change` en `moev daemon` bajo `f = 1` (`PR-N`, `iter-71`)

- Comité `n = 4, f = 1, quórum = 3`, líder caído (`3` nodos vivos):
  - Pre-fix (sin `apply_view_change(&vc)` local): `pre_fix_seen = 2`
    (`advance = False`, interbloqueo).
  - Post-fix (auto-aplicación local): `post_fix_seen = 3` (`advance = True`).

## 11. `drand quicknet`: presupuesto `.moevlog` y pre-filtro `SHA-256` (`PR-O`, `iter-72`)

- Registros `DRND1` (`93 B`): sondeo ingenuo `3 s` = **`28.800`/día (`2.615,6 KiB/d`)**
  frente a época `60 s` = **`1.440`/día (`130,8 KiB/d`, reducción `20×`)**.
- Rechazo de `1.000` beacons falsificados (estimación relativa `1,5 ms` pairing
  BLS12-381 vs `0,001 ms` `SHA-256`): `pairing_first = 1.501,0 ms` vs
  `sha256_first = 1,0 ms` (**`1.501×` menos CPU**).

## 12. `CTLF1` *persist-before-commit* (`ENOSPC`) y cota SSE (`PR-O`, `iter-72`)

- Continuidad de índices `CTLF1` tras fallo `ENOSPC` simulado:
  - Pre-fix (avance en memoria previo a disco): `pre_fix = False` (log bloqueado
    al reiniciar por discontinuidad de índice).
  - Post-fix (persistir antes de confirmar en memoria): `post_fix = True`.
- Frames `data:` vacíos en SSE (`cap = 64`):
  - Pre-fix (reinicio prematuro de contador): `pre_fix_stopped = False`.
  - Post-fix: `post_fix_stopped = True` en `64`.

## 13. Contribución voluntaria honesta: ocioso por defecto + opt-in (`ADR-026`, `iter-74`)

Modelo declarado en el script: `1.000` dispositivos, `10 h` de uso activo y
`14 h` ociosas al día, `1.000` tokens verificados/h de referencia por
dispositivo (no es una medición). Sustituye a la «Regla del 1 %» (`iter-33`,
`DEPRECATED`).

- Sin consentimiento: `0 tok/d` y `CU = 0`.
- `IdleOnly` (default al consentir): **`14.000.000 tok/d`** (`14,0 h/d`) — el
  uso activo no se toca.
- Opt-in por porcentaje de uso activo: `0 % → 14,0 h/d`, `5 % → 14,5 h/d`,
  `25 % → 16,5 h/d`, `100 % → 24,0 h/d` (monótono; sin tope impuesto).
- Regla fija antigua del `1 %` de 24 h: `240.000 tok/d` (retirada).
- Crédito lineal sobre lo donado: `241.920.000 mCU/d` (`IdleOnly`) y
  `414.720.000 mCU/d` (`opt-in 100 %`); revocar no hace *clawback* del CU ya
  devengado.
- Física: piso de Landauer a 300 K = `2,871×10⁻²¹ J/op`; CMOS real a `1 pJ/op`
  está **`3,5×10⁸×`** por encima del piso — el margen no justifica un tope
  porcentual.

## 14. Roles duales: pago de auditoría con tope en el fondo (`ADR-027`, `iter-76`)

Modelo declarado en el script (no es una medición): `1.000` receipts de
`1.000 mCU` cada uno → bruto `1.000.000 mCU`. `distribuir_cluster_cu` retiene
`τ_total = 5 %`: `τ_audit = 3 %` (`30.000 mCU`) + `τ_espejo = 2 %`
(`20.000 mCU`), pool neto `950.000 mCU`. La recompensa de auditoría sale
**solo** del fondo de auditoría retenido, nunca de emisión nueva.

- Base (`p0 = 20‰`, 2 auditores, `AUDIT_REWARD_MILLE = 100`): auditado
  `20.000 mCU` → `2.000 mCU` por auditor (`4.000 mCU` total, `13,3 %` del
  fondo). Ratio inferencia/auditores: **`237,5×`**.
- Crisis (`p = 500‰`, máximo de `S-15`): auditado `500.000 mCU`; el deseo
  (`2 × 50.000 = 100.000 mCU`) supera el fondo → **tope duro** `True`, pago
  total `30.000 mCU` (`15.000` por auditor).
- Conservación exacta: `net_pool + fee_audit + fee_mirror = gross` y
  `pago ≤ fee_audit`.
- Verificación de receipt ≈ `150 µs` CPU (hash + firma Ed25519 + Merkle, sin
  FLOPs de modelo); el pago es lineal sobre la muestra auditada.

## 15. Liquidación del fondo de auditoría: doble entrada, tope y sin deuda (`iter-77`)

Modelo declarado (no es una medición), mismos números que el test Rust
`liquidacion_auditoria_doble_entrada_tope_sin_deuda_y_replay_aupa1`. Clúster
bruto `800.000 mCU`: `fee` `5 %` = `40.000` (auditoría `3 %` = `24.000`,
espejo `2 %` = `16.000`), neto `760.000 mCU`.

- **AUDC1 base** (`cu_auditado = 40.000 mCU`, 2 auditores): `4.000 mCU` por
  auditor (`8.000` total, sin tope); fondo disponible `16.000`, pagado `8.000`.
- **Crisis** (`cu_auditado = 500.000 mCU`): deseo `100.000` > fondo `16.000`
  → **tope duro** `True`, pagado `16.000` (`8.000` por auditor), fondo `0`.
- **Fondo vacío** (`cu_auditado = 100.000 mCU`): pagado `0`, `capped = True`,
  saldo negativo `0`: el exceso **no es deuda exigible ni garantía**.
- **Doble entrada**: `retenido (24.000) = disponible (0) + pagado (24.000)` y
  `pagado = Σ saldos` (`2: 12.000`, `3: 12.000`, `5: 0`, `6: 0`);
  `bruto (800.000) = neto (760.000) + espejo (16.000) + auditoría (24.000)`.
- El registro `AUPA1` (`kind = 9`) permite reconstruir el libro desde el
  ledger (`CLCR1` + `AUPA1`) con los mismos saldos.

## 16. Recovery `AUDC1`→`AUPA1` y prefill multi-llamada (`iter-78`)

Modelo declarado (no es una medición), mismos números que el test Rust
`iter78_recovery_audc1_sin_aupa1_al_reiniciar_y_on_read` y el dominio 16 de
`scripts/simulate_untrusted_world.py` (16 dominios).

- **Crash entre appends**: clúster bruto `800.000 mCU` (`fee` `40.000`,
  auditoría `24.000`, espejo `16.000`, neto `760.000`); `AUDC1` con
  `cu_auditado = 40.000 mCU` persistido sin `AUPA1`. Al arrancar, el recovery
  crea exactamente 1 `AUPA1`: `4.000 mCU` por auditor (`8.000` total, sin
  tope), fondo `16.000`, pagado `8.000`. Un segundo arranque no crea nada
  (`0` recuperados).
- **On-read**: un `AUDC1` sin receipt retenido paga `0` sin deuda; cuando el
  receipt llega al ledger persistido, `GET /v1/audit/certificate/{hash}`
  liquida una sola vez (`8.000 mCU`), fondo `8.000`, pagado `16.000`,
  `retenido = disponible + pagado` y `pagado = Σ saldos`.
- **Prefill multi-llamada (`gpt-oss-20b`, `1 TFLOP/s`)**:
  - `H2`: `131072 / (131072 + 500) = 99,62 %`.
  - `5 × 131.072`: `4.718,6 TFLOP` lineales = `4.718,6 s` (`78,64 min`);
    con atención causal (`2·L·d·T²`, `71,6 %`) = `16.593,3 s` (`4,61 h`);
    atención completa (`4·L·d·T²`, `83,4 %`) = `28.468,0 s` (`7,91 h`).
  - `H4` (`5 × 4.000`): `144,00 s` lineales, `155,06 s` causales.
  - `H5/H7` (`5 × 2.000` = `72 s`; `4.000` en 1 llamada = `28,8 s` a
    `1 TFLOP/s`, `4,8 s` a `6 TFLOP/s`).
  - `H6` KV `Q4`: `12.288 B/token` → `131.072` tokens = `1.611 GB`
    (`1,50 GiB`).
- **Riesgo de quórum del pool (5 verificadores)**: con fracción maliciosa
  `f = 0,2`, `P(quórum malo)` es `26,3 %` en `2-de-5` y `5,8 %` en `3-de-5`;
  con `f = 0,3`, `47,2 %` vs `16,3 %`. Refuerza recomendar `3-de-5` en
  producción (el default `2` del gateway se conserva por compatibilidad).

## 17. Certificado de correctness `AUCC1`/`AUPC1` y muestreo `MCP` (`iter-79`)

Modelo declarado (no es una medición), mismos números que los tests Rust
`iter79_correctness_e2e_3_de_5_certifica_paga_y_negativos` y
`iter79_recovery_aucc1_sin_aupc1_al_reiniciar` y el dominio 17 de
`scripts/simulate_untrusted_world.py` (17 dominios).

- **Pago correctness y coexistencia**: fondo `24.000 mCU` (bruto `800.000`,
  fee `5 %`, auditoría `3 %`); `cu = 40.000 mCU`; 3 chunks, `calls = 2`
  (muestra 2), umbral `3` de 5 con mayoría estricta (`3×2 > 5`). 2 veredictos
  `Valid` → sin certificado; 3.º `Valid` → `AUCC1` + `AUPC1` `3 × 4.000 =
  12.000 mCU` (`4.000` por verificador); un `AUDC1` de integridad sobre el
  mismo receipt cobra aparte `2 × 4.000 = 8.000 mCU`; fondo restante `4.000`;
  `retenido (24.000) = disponible (4.000) + integridad (8.000) + correctness
  (12.000)` y `pagado correctness = Σ saldos correctness`.
- **Tope duro sin deuda**: deseo `4 × 50.000 = 200.000 mCU` sobre fondo
  `4.000` → pago `4.000`, `capped = True`, `deuda = 0`.
- **Detección por muestreo determinista de chunks** (hipergeométrica sin
  reemplazo, `n = 33` chunks; el rico no elige la muestra):
  - 1 chunk malo: `calls = 1/5/10/33` → `3,0 % / 15,2 % / 30,3 % / 100,0 %`
    (exacto `c/33`).
  - 5 chunks malos: `calls = 1/5/10/33` → `15,2 % / 58,6 % / 85,8 % /
    100,0 %`. El muestreo parcial **no** garantiza detección.
- **Soak 24 h**: `scripts/soak_24h.sh` escribe checkpoint JSONL, log y
  manifest (`full_24h` solo si exit 0 y `elapsed ≥ 86.400 s`); en esta
  iteración solo se verifican `bash -n`, el rechazo sin API key (exit 2) y el
  manifest de un smoke con error (exit 1, `full_24h = false`).

## 18. `MUT-L2`: bloque especulativo adaptativo (`iter-81`)

- Parámetros: `k = 4`, `1000` tokens, `alpha` Bernoulli constante en
  `{0,3, 0,5, 0,7, 0,9}`, semillas canónicas `0x81A000 + i`, PRNG
  `splitmix64`, EMA de `alpha` con decaimiento `985` per-mille y truncado
  entero; estimador razón de medias `E[aceptados]/(E[aceptados]+E[rechazo])`.
- `E[b]` exacto (Leviathan): `1,425 / 1,938 / 2,773 / 4,095`; lineal
  `1+k·alpha`: `2,2 / 3,0 / 3,8 / 4,6`.
- Medido (1000 tokens, 1 semilla canónica por `alpha`):
  - `alpha = 0,3`: 718 rondas, `alpha_ema = 0,289`, `b_med = 1,39`,
    `b_levi = 1,40` (0,7 % PASS), `b_lin = 2,16` (54,7 % FAIL).
  - `alpha = 0,5`: 526 rondas, `alpha_ema = 0,481`, `b_med = 1,91`,
    `b_levi = 1,88` (1,5 % PASS), `b_lin = 2,92` (53,4 % FAIL).
  - `alpha = 0,7`: 378 rondas, `alpha_ema = 0,690`, `b_med = 2,65`,
    `b_levi = 2,72` (2,7 % PASS), `b_lin = 3,76` (41,9 % FAIL).
  - `alpha = 0,9`: 242 rondas, `alpha_ema = 0,906`, `b_med = 4,14`,
    `b_levi = 4,14` (0,2 % PASS), `b_lin = 4,62` (11,7 % FAIL).
- Robustez (32 semillas por `alpha`, error de `b_levi(alpha_ema)` frente a
  `E[b](alpha_true)`): media `3,6 / 3,9 / 5,1 / 2,3 %`; 122/128 casos
  ≤ 10 % (6 casos de `alpha` 0,3–0,7 llegan a 11,2–13,5 % por ruido de
  muestra finita).
- Veredicto: la fórmula lineal de la semilla **FALLA** (> 10 % en los 4
  `alpha`); Leviathan exacto **PASA** (≤ 10 %). El modelo se revisa; no se
  maquilla. El detalle reproducible está en `evidence/iter81-b-adaptive.log`.

## 19. Perfil Qwen4 calibrado y límites físicos (`iter-83`, `MUT-L3`)

Script dedicado `scripts/sim_iter83_cost_profile.py` (sin dependencias, determinista,
seguro con `-O`; salida normal y `-O`: `SIM_ITER83_COST_PASS`):

- Aritmética entera idéntica a `estimate_cost`: 24 GiB `2 944 ms` vs `2 943,68` medidos
  (0,0108 %); 12 GiB `28 644 ms` vs `28 643,39` (0,0021 %); `iter81_node` sobre Qwen4
  daría 1 394 / 9 602 ms (×2,11 / ×2,98) y Plan A/Plan B siguen 23 591 / 1 252 ms.
- Cobertura esperada de expertos únicos `E[D(B)] = E·(1-(1-k/E)^B)` para E=256, k=8:
  8,0 / 57,4 / 163,3 / 251,6 / 256,0 a B = 1 / 8 / 32 / 128 / 512; a B=2081 se tocan
  los 256. El tráfico ingenuo (`tokens·k/E`) = 387 184 001 024 B = **65,03×** los
  5 953 814 528 B de una pasada. Con ubatch 512 (5 pasadas) serían 29,77 GB →
  1,039 GB/s efectivos: el cuello real no es DRAM, es CPU+RAM agrupados.
- Cota CPU de 17/41 capas: 14,089 TFLOP × 41,46 % / 28,643 s = **203,9 GFLOP/s**
  efectivos (192,1 GFLOP/s si se pondera por bytes enrutados 39,05 %).
- PLE SSD: 2081 tokens × 16 filas × 136 B = 4,53 MB lógicos (0,208 % de la tabla de
  21,76 GB); pesimista de filas únicas 1 158,7 ms con readahead (34,8 µs, 39,4 % del
  TTFT) o 4 328,5 ms sin readahead (130 µs, 147 %): término no modelado y material.
- Sensibilidad ±1 % de las tasas: GPU ±30 ms, RAM ±286 ms; VRAM total 24 GiB
  19 047 MiB predichos; 12 GiB 13 625 MiB (`fits=false`, conservador).
- Evidencia: `evidence/iter83-sim-cost.log`; límites en `AUDIT_ITER83.md §7` y `ADR-029`
  addendum `iter-83`.

## 20. Bonsai en CPU y convergencia de lock (`iter-84`, `MUT-C2`)

Script `scripts/sim_iter84_bonsai_lock.py` (determinista, sin dependencias,
seguro con `-O`; salida normal y `-O`: `SIM_ITER84_PASS`):

- Memoria de Bonsai Q2_0 (2,38 GiB de pesos + KV 128 KiB/token + 1 GiB de
  workspace): cota 3,63 / 3,88 / 4,38 / 7,38 GiB para `-c` 2048 / 4096 / 8192 /
  32768; WS medido 2 680 / 3 048 / 2 897 MiB con 2 / 4 / 8 hilos. El modelo
  de 4 GB solo cabe con contexto corto y sin contar el SO: 6–8 GB es lo
  recomendable.
- Disco: dos copias del modelo = 5,113 GB > umbral viejo de 4 GB; hardlink +
  umbral 8 GB lo cubre.
- Banda efectiva de decode (bytes del modelo por token): 4,95 / 8,74 / 12,86 GB/s
  con 2 / 4 / 8 hilos; prefill: 40,3 / 79,8 / 146,6 GFLOP/s (12 tok) y
  165,0 GFLOP/s (209 tok, 8 hilos). El prefill escala casi lineal con hilos y
  es el cuello para prompts largos.
- Lock HotStuff-2: 56/56 casos de QCs conflictivos a igual altura con vista
  mayor convergen al padre de la rama nueva (modelo viejo 0/56); 35/35 casos de
  vista menor/igual dejan el lock intacto; con quórum 3/4, 2 honestos
  bloqueados + 1 libre + 1 bizantino pasan de 2 votos (halt) a 4 (progreso)
  tras el QC de vista mayor; invariante de 10 000 QCs: el lock es siempre el
  de máximo rango `(altura, vista)`.
- Evidencia: `evidence/iter84-sim-bonsai-lock.log`; límites en
  `AUDIT_ITER84.md §7` y `ADR-031`.

## 21. OIM, bounty al delator y muestreo estratificado (`iter-85`, `MUT-E1`)

Script `scripts/sim_iter85_oim_collateral.py` (determinista, sin dependencias,
seguro con `-O`; salida normal y `-O`: `SIM_ITER85_PASS`):

- **Carga OIM y participación:** `W=1 d` → 2,2222 auditorías/trabajador/día;
  `W=7 d` → 0,3175/día. `p_min` a `λ=200/2.000/20.000`: 11,11/1,11/0,111‰
  (`W=1 d`) y 1,587/0,159/0,0159‰ (`W=7 d`). `f=0,05 %` factible
  (`0,00056 ≤ 0,01`), `f=1 %` no; banda a `E=1.000 CU`: `[0,00111, 0,020]`
  (factor 18×).
- **Arranque en frío (`B=112 mCU`, primera tarea auditada):** suma exacta
  11,63/16,75/21,87 (`W=1 d`) y 15,95/21,08/26,26 (`W=7 d`) para
  `λ=200/2.000/20.000`, frente a la aproximación del paper
  12,22/17,34/22,46 y 16,55/21,66/26,78; fianza mínima 0,1111·r.
- **Deterrencia:** margen peor −0,80 mCU/trabajo (≤ 0); exceso esperado 1 d
  −198.910 mCU (`λ=200`) y −1.999.796 mCU (`λ=2.000`); a 30 días −5,97 M y
  −59,99 M mCU. Monte Carlo determinista normal y `-O` (10 corridas, ataque
  constante): medio −5,87 M y −53,53 M mCU, 672 y 692 capturas (varianza alta:
  la garantía es la cota esperada, no una corrida).
- **Colateral:** 3 lotes (7.000 mCU) con ventana 24 h; vence el de `ts=100`:
  `pending=2.000`, `withdrawable=3.000`; slash 50 %=1.000 → auditor 200,
  delator 200, quema 1.600; `accrued = pending + withdrawable + bounties +
  burned` exacto.
- **Estratificación:** cartera 95 % input / 5 % generación; presupuesto
  2/10/20/50 → `[1,1]`/`[9,1]`/`[19,1]`/`[49,1]` (el pool único daría
  generación ≈0/0/1/2); riesgo 10× con presupuesto 50 → `[45,5]`.
- **Resolución:** a `λ=20.000/d`, `W=7 d` la tasa OIM es 15,9 ppm; el
  per-mille la redondeaba a 1‰ (63× de sobre-auditoría) → `should_audit_ppm`.
- Evidencia: `evidence/iter85-sim-oim.log`; límites en `AUDIT_ITER85.md §7` y
  `ADR-032`.

## 22. Colateral `COLS1`, binding de auditor y congelación por desafío (`iter-86`, `MUT-E2`)

Script `scripts/sim_iter86_collateral_wiring.py` (modelo entero en mCU,
determinista, sin dependencias, seguro con `-O`; salida normal y `-O`:
`SIM_ITER86_PASS`):

- **Acumulación y maduración:** nodo 7 con 3 lotes (`1.200+2.300+1.500 =
  5.000 mCU`); lote maduro del nodo 12 (`4.000 mCU`) pasa a retirable;
  conservación exacta tras acumular y liberar.
- **Slash y reparto:** slash 100 % de 5.000 → auditor 500 + delator 500 +
  quema 4.000; sin delator real 500/0/4.500; polvo `1 mCU → 0/0/1`; no toca
  retirables ajenos; `accrued = pending + withdrawable + bounties + burned`.
- **Replay idempotente:** un `COLS1` aplicado; segundo registro con el mismo
  `challenge_id` ignorado; estado reiniciado idéntico; registro alterado
  rechazado.
- **Matriz de autenticación:** poison (clave rogue↔auditor 3) rechazado antes
  de dedup y auditor 3 real aceptado; auditor 99 no registrado rechazado;
  `FraudAttributed` sin desafío rechazado; `Valid` sin slash; `FraudAttributed`
  registrado con desafío slashea.
- **Carrera de retirada y Ethereum:** recibo `t=0`, desafío `23,90 h`,
  retirada `24,05 h`, veredicto `24,20 h`. Sin congelación, retira 5.000 y el
  slash no encuentra pendiente (`null`, impune); con congelación, la retirada
  sigue bloqueada hasta `47,90 h` y el veredicto slashea 5.000. Ventana base
  24 h; retirada Ethereum `256 epochs = 98.304 s = 27,31 h` (EIP-2982); peor
  caso con desafío abierto 48 h (coste 0 para el honesto sin disputa).
- **PRF ppm bajo Miri:** 10.000 hashes BLAKE3 (esperado 5.000, P(banda ±15 %)
  ≈ 1) → 200 hashes (esperado 100, P(banda)=0,9661 bajo azar; PRF determinista
  en el test de Rust); reducción de trabajo **50×**.
- Evidencia: `evidence/iter86-sim-collateral.log`; límites en
  `docs/AUDIT_ITER86.md §7` y `ADR-033`.

## 23. Desafíos persistidos `AUCH1`, frescura TTL y borde estricto (`iter-87`, `MUT-E3`)

Script `scripts/sim_iter87_challenge_persistence.py` (modelo entero,
determinista, sin dependencias, seguro con `-O`; salida normal y `-O`:
`SIM_ITER87_PASS`; `evidence/iter87-sim-challenge.log`, 19 líneas LF, 0 CR,
1 897 B):

- **Codec firmado:** `AUCH1` de 205 B (5 magia + 32 challenge + 32 receipt +
  5×8 campos + 32 pubkey + 64 firma) hace roundtrip; se rechazan magia,
  longitud, `challenge_id` no canónico, firma, pubkey, auto-desafío y desafío
  fuera de ventana.
- **Reinicio:** 1 `AUCH1` persistido → 1 hidratado; duplicado 400 sin segundo
  append; freeze del nodo 7 intacto; veredicto `FraudAttributed` directo con
  el desafío hidratado → 200; nodo 13 con lote maduro libera 2 500 mCU.
- **Desafío viejo:** a 86 401 s, la lógica antigua aceptaba veredicto (200) y
  congelaba; la nueva rechaza (400, `freeze=False`); el reinicio hidrata 0 y
  descarta 1.
- **Borde exacto:** en `t_receipt + 24 h`, `can_challenge=True`; el modelo
  antiguo libera 6 000 mCU en igualdad, el nuevo libera 0; desafío y veredicto
  se aceptan en el borde; +1 s sigue congelado por desafío fresco; al expirar
  el TTL del desafío se liberan 6 000 mCU y se conserva el total.
- **Rejilla de reinicios:** hidrata 1 a +0, +3 600, +43 200 y +86 400 s;
  hidrata 0 y descarta 1 a +86 401 y +172 800 s; 4/6 (66 %) frente a 0/6 sin
  persistencia (la rejilla incluye offsets > TTL).
- **Carrera de borde:** 1 slot vulnerable por ventana de 86 401 s con la regla
  antigua (`p ≈ 1,157×10⁻⁵`), 0 con la estricta.
- **Durabilidad y Ethereum:** 1 append + `sync_all` por desafío aceptado
  (referencia externa 16 ms mediana por sync total en arXiv:2608.17176, no
  medida aquí); ventana MoEV 24 h < retirada EIP-2982 27,31 h; freeze por
  desafío abierto puede llegar a 48 h.
- **Límite:** `AUDV1`→`COLS1` sigue siendo dual-write; arXiv:2608.00501 prueba
  que la recuperación solo-origen no puede cerrarlo sin evidencia del sink.
- Evidencia: `evidence/iter87-sim-challenge.log`; límites en
  `docs/AUDIT_ITER87.md §7` y `ADR-034`.

## 24. Recovery `AUDV1`→`COLS1` al arrancar (`iter-88`, `MUT-E4`)

Script `scripts/sim_iter88_recovery_slash.py` (modelo entero mCU,
determinista, sin dependencias, seguro con `-O`; salida normal y `-O`:
`SIM_ITER88_PASS`; `evidence/iter88-sim-recovery.log`, 11 líneas LF, 0 CR,
809 B):

- **Recovery:** 1 `COLS1` (500 auditor + 500 delator + 4 000 quema) desde
  `AUDV1` `FraudAttributed` sin `COLS1`; se ignoran auditor no registrado,
  firma inválida y `Valid`; conservación exacta.
- **Idempotencia:** segundo arranque con `COLS1` presente → 0 nuevos,
  pendiente 0.
- **Sin recovery:** pendiente 5 000 mCU impune; pérdida esperada
  `5000·p_crash` por crash.
- **Sin `AUCH1`:** 500/0/4 500 (no inventa delator).
- **Ventanas:** pre-`AUDV1` recovery=0; entre `AUDV1` y `COLS1` recovery=1;
  post-`COLS1` recovery=0.
- **Coste:** 20 000 decodes lineales (10 000 `AUDV1` + 10 000 `AUCH1`), 0 I/O
  extra si no hay huecos; un append por hueco.
- **Límite:** re-cotización al reinicio; un outbox con importe fijado sería
  el siguiente paso; `SessionLog` CRC-32 no es tamper-proof.
- Evidencia: `evidence/iter88-sim-recovery.log`; límites en
  `docs/AUDIT_ITER88.md §7` y `ADR-035`.
