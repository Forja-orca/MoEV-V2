# ROTACIÓN FRACTAL — el bucle E→B→A→D→C (iter-29, actualizado iter-42)

**Estado**: modelo matemático ejecutable + decisión de diseño (ADR-019) +
implementación EN EL MOTOR (iter-30: `fair.rs`, `two_choices.rs`, `epoch_seq.rs`,
`erasure.rs`; iter-32: `mbb.rs`; iter-33/35: `T_VERIF_REF_S = 0.01`, `μ_B ≥ λ`;
iter-42: `y = r + j` en `erasure.rs` habilita `RS(30,10)` con `r > k`).
Suite `moev-core`: **82/82+ verde** (`scripts/verify_physics.py`).
**Referencia ejecutable**: `scripts/rotation_model.py` (semilla 2718, log en
`evidence/T1-rotacion-model.log`). Todos los números de entrada son MEDIDOS
o declarados y están citados; los de salida se recalculan al ejecutar.

## §0. Qué responde este documento

"¿Cómo rota la carga entre clusters de forma continua, justa y sin límites?"
La respuesta es un **bucle cerrado con cinco piezas**, cada una con un
teorema detrás, y la misma regla repetida a cada nivel de la jerarquía
(nodo → cluster → región) — de ahí lo *fractal*:

```
λ_local > λ_admit [E admisión]  →  el exceso se DESVÍA, nunca se encola hasta romper
  →  2-elecciones elige a quién [B asignación]   carga máx ∝ ln ln n (no ∝ n)
  →  DRR ponderado por aporte decide el turno [A justicia]  cota 2q independiente de N
  →  make-before-break mueve el trabajo [D continuidad]   0 receipts perdidas (demostrable)
  →  erasure RS(n,k) lo hace durable [C durabilidad]      sobrevive 8 caídas con 1,67×
```

## §1. [E] Admisión local — Pollaczek–Khinchine + Little (con tiempos MEDIDOS)

Servicio medido en `docs/PREFILL_BENCHMARKS.md`: prefill de 32K = 11,6 s,
128K = 45,4 s (cómputo en pared, anillo KV). KV q8 = 15,15 KB/token
(`PREFILL_LIMITS`: 30,3 KB/tok FP16, q8 = FP16/2).

Para un worker de prefill como cola M/G/1 (llegadas Poisson, c_a²=1):

- **Cota M/M/1 (conservadora usada en `rotation_model.py`)**:
  `E[espera] = ρ/(1−ρ) · E[S]`. Para **M/G/1** (Pollaczek–Khinchine) con
  `CV² = 0,75` medido, el factor de Kingman es `(1 + 0,75)/2 = 0,875`, lo que
  elevaría ligeramente la admisión (`ρ = 0,747 / 232/h` en 32K y `ρ = 0,430 /
  34/h` en 128K). El código mantiene la fórmula M/M/1 por ser más conservadora.
- Despejando `ρ` (M/M/1) para respetar el criterio de 30 s ya fijado en docs:
  `ρ_max = W/(W+E[S])`.
- **Little**: `L = λ(W+E[S])` — prefills concurrentes en el sistema.

| caso | E[S] (medido) | ρ_max | λ_admit | L concurrentes | KV q8 |
|---|---|---|---|---|---|
| 32K | 11,6 s | 0,721 | 224/h | 2,59 | 0,50 GB |
| 128K | 45,4 s | 0,398 | 32/h | 0,66 | 1,99 GB |

**Resultado operativo**: el criterio de 30 s **liga antes que la RAM** (una
caja de 16 GB admite 3,3 prefills 128K por memoria; la espera de 30 s solo
permite 0,66). Añadir RAM no baja la espera: hace falta **más workers**, y
eso en MoEV significa **más clusters** — el exceso λ se desvía por el bucle
[B]→[A]→[D] en vez de encolar hasta romper. La frontera dura que queda es la
de Shannon del enlace (128K a 100 Mbps = minutos), ya declarada en
`PREFILL_LIMITS.md`: irreducible, se rutea alrededor, no se combate.

## §2. [B] Asignación — power-of-two-choices (Mitzenmacher–Vöcking)

Asignar cada batch de receipts al MEJOR de **d clusters elegidos al azar**
en vez de a uno al azar cambia la carga máxima de n batches en n unidades:

- 1 elección: `E[máx] ≈ ln n / ln ln n` — **crece** con el sistema.
- d ≥ 2: `E[máx] ≈ ln ln n / ln d + O(1)` — **doble-logarítmico**: plano.

Simulación (semilla 2718, empate → índice menor, Vöcking):

| n | d=1 sim/fórm | d=2 sim/fórm | d=3 sim/fórm |
|---|---|---|---|
| 10⁴ | 6 / 4,1 | 3 / 3,2 | 3 / 2,0 |
| 10⁶ | 9 / 5,3 | 4 / 3,8 | 3 / 2,4 |

**Propiedad fractal**: aplicando la MISMA regla en cada nivel (federación
elige región, región elige cluster, cluster elige nodo), los desequilibrios
se **suman por nivel** (`ln ln 1000/ln 2 ≈ 2,79 + O(1) cada uno`), no se
multiplican por el tamaño: un sistema 1000× más grande no está 1000× más
desbalanceado. Coste: una proba extra por batch — O(1) de ancho de banda.

## §3. [A] Justicia del desvío — DRR ponderado por aporte (Shreedhar–Varghese)

El derecho a absorber desvíos sigue el aporte real calibrado por
*resource-hour* (`RH`) según [`ADR-023-fair-cluster-economics.md`](ADR-023-fair-cluster-economics.md)
(`iter-56`, sustituyendo la ponderación heredada de `DESIGN_CREDIT_LEDGER.md`
§4/§7 que daba `133,95×` Prefill/Decode): paridad `Prefill = 1,0`, `Decode = 1,0`,
`Coordinator = 1,0` (con bonus escalado `isqrt` de Opción A hasta `25 %` cuando
`N ≥ 2` workers), `Frio = 0,6`, `Auditoria = 1,2`, `BASE_MCU_PER_RH = 14.400 mCU/RH`
y `τ_total = 5 %`. Quantum `Q_i = q·w_i` con déficit que acarrea (DRR, O(1) por
decisión):

- **Teorema (Shreedhar–Varghese 1995)**: `|S_i/w_i − S_j/w_j| ≤ 2q` — la
  desviación entre dos clusters es **independiente de N y de w**: un cluster
  pequeño en una federación de 10.000 tiene EXACTAMENTE la misma garantía
  de justicia que en una de 10. Esa es la justicia fractal.
- Simulación de saturación (1,5× de sobrecarga, K=300 rondas): desviación
  observada **0,0000** — caso de igualdad del teorema: en régimen cada
  cluster recibe su cuota exacta.
- **Rotación de turnos de attestation**: ciclo plano con N=1000 clusters y
  slice τ=2 ms (20 parciales BLS × 100 µs × 2 núcleos) = **2,00 s → ROMPE**
  (borde del límite `HS_LAT_LIMIT_S`). Jerárquico 2 niveles
  (10 regiones + 100 clusters): (10+100)·τ = **220 ms → ok**. Ganancia 9,1×
  hoy, ∝log_d(N) vs ∝N cuando N crece.

## §4. [D] Continuidad — make-before-break (IMPLEMENTADO, ISS-8b cerrado iter-32)

`HANDOFF_CONTRACT.md` §3 define el handoff de 7 mensajes ≈ 10 KB; §8.1 (añadida
en iter-32) codifica el solape OBLIGATORIO con dedup idempotente:

- `H = 7·RTT_inter + T_VERIF_REF_S = 7·0,15 + 0,01 = 1,06 s` (iter-33:
  `T_VERIF_REF_S = 0,01 s`, cota superior medida sobre BLAKE3 + Ed25519; nunca 0);
  la ventana mínima es `W_min = H + 3·RTT_inter` (las 3 fases HotStuff del
  takeover) = **1,51 s**; se fija `W = 2,00 s` (margen 0,49 s).
- **Condición de cero pérdidas (iter-35, vinculante)**: durante el solape sirven
  A y B a la vez (`μ_A + μ_B ≥ λ`), y tras el cierre de A debe sostener B solo
  (**`μ_B ≥ λ`**, ley D1b). Si cualquiera falla, `MbbPlan::validate()` RECHAZA
  y el handoff se APLAZA (`MbbHandoff::new` hace `assert!` también en release
  desde P0-5/iter-37). A y B deduplican por `(epoch, seq)`.
- Monte-Carlo (200 handoffs, λ=10.000 rec/s): **BBM pierde `λ·H = 10.600`
  receipts de media** (con buffer C, ley exacta `(λH − C)⁺`);
  **MBB pierde 0 en 200/200**.
- Coste: 20.000 rec-slots de doble servicio por handoff — pago único por
  handoff, no recurrente.
- EN EL MOTOR: `crates/moev-core/src/rotation/mbb.rs` (`MbbPlan`, `MbbHandoff`,
  xorshift64\* sin dependencias) + `crates/moev-core/tests/rotation_iss8b_mbb.rs`
  (criterios a-d). Criterios ISS-8 previos: `tests/rotation_cierre_iss8.rs`.

## §5. [C] Durabilidad sin límites — erasure coding (binomial exacta)

Loss de RS(n,k) con fallo independiente p por epoch (1 h):
`Σ_{j=n−k+1..n} C(n,j) p^j (1−p)^{n−j}` — exacta, sin aproximaciones:

| config | overhead | sobrevive | p=0,01 | p=0,05 | p=0,10 |
|---|---|---|---|---|---|
| rep 3 | 3,00× | 2 | 1,0e-06 (8,8e-03/año) | 1,25e-04 (1,1/año) | 1,0e-03 (8,8/año) |
| RS(9,6) | 1,50× | 3 | 1,21e-06 | 6,43e-04 (5,6/año) | 8,33e-03 |
| RS(14,10) | 1,40× | 4 | 1,86e-07 | 4,27e-04 (3,7/año) | 9,23e-03 |
| RS(20,12) | 1,67× | 8 | 1,52e-13 (1,3e-09/año) | 1,98e-07 (1,7e-03/año) | 5,99e-05 |
| RS(30,10) | 3,00× | 20 | 1,31e-35 | 4,39e-21 | 5,80e-15 |

**Recomendación ADR-019**: RS(20,12) como objetivo (1,67× de coste frente
al 3,0× de replicación, sobrevive 8 caídas y la pérdida esperada cae de
1,1/año a 1,7e-03/año). Con el MISMO presupuesto que rep 3, RS(30,10)
sobrevive 20 caídas simultáneas. Los shards se colocan con [B] y el repair
se reparte con [A]. Correlación de fallos (misma sala/ASN) → cap por ASN
ya en el contrato §15; p es supuesto, no medido (B-9).

## §6. Qué NO está hecho (honestidad)

1. **[E] admisión en Rust**: queda en el oráculo Python; portarla exige
   medir prefill con la FFI de llama.cpp (pendiente de toolchain completo).
2. **p de fallo por epoch**: supuesto (0,01/0,05/0,10), no medido.
3. **τ=2 ms de slice de attestation**: estimación de coste de verificación
   (20 parciales × 100 µs en 2 núcleos), no medido en placa.
4. Nada de esto altera v12: es trabajo nuevo encima, con su propio sha.

## §7. Fuentes

- Mitzenmacher, "The Power of Two Choices in Randomized Load Balancing" (2001);
  Vöcking, "How Asymmetry Helps Load Balancing" (FOCS 2007).
- Shreedhar & Varghese, "Efficient Fair Queuing using Deficit Round Robin"
  (SIGCOMM 1995) — cotas DRR.
- Little (1961); Pollaczek–Khinchine (M/G/1); Kingman (1961) — colas.
- Rhea et al. / Kademlia (Maymounkov–Mazières 2002) — DHT k-buckets, ya en
  `scaling_model.py`.
- Números propios: `docs/PREFILL_BENCHMARKS.md`, `docs/PREFILL_LIMITS.md`,
  `docs/DESIGN_CREDIT_LEDGER.md` §4/§7, `docs/HANDOFF_CONTRACT.md` §3/§8/§8.1,
  `scripts/scaling_model.py`, `DECISIONES.md` ADR-017/018/019.
