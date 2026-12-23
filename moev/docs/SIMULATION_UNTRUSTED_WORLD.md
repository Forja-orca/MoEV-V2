# Simulación determinista del mundo no confiable — MoEV (`iter-63`–`iter-65`)

Resultados exactos y reproducibles generados por
[`scripts/simulate_untrusted_world.py`](../scripts/simulate_untrusted_world.py)
(ejecutado con `python scripts/simulate_untrusted_world.py` y `python -O`,
semilla determinista fija, `SIMULATE_UNTRUSTED_WORLD_PASS`).

> **Regla epistémica:** estas cifras son modelos matemáticos/adversariales y
> simulaciones deterministas con parámetros declarados en el script; **no**
> sustituyen mediciones multi-host WAN en hardware físico.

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
