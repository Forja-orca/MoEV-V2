# SCALING_SECURITY.md — seguridad POR ESCALA (iter-27 T1)

Estado de cada afirmación: **MODELO** = cálculo de `scripts/scaling_model.py`
(fórmulas, no benchmark a escala real) · **DECLARADO** = regla de diseño
(normativa, exige verificación con hardware) · **MEDIDO** = verificado.
La escala es N ∈ {100, 1.000, 10.000} nodos (el rango operativo de v1.5).
Complementa a `SCALING_LIMITS.md` (límites de RECURSOS) y
`HANDOFF_SECURITY.md` (ataques al DESVÍO): este documento cubre lo que
cambia con la ESCALA.

> **Nota (`iter-74`):** «Sybil 1 %» en este documento es una *fracción de
> atacantes* del modelo de seguridad (1 % de N nodos), **no** la «Regla del
> 1 %» de contribución voluntaria retirada en
> [`ADR-026`](ADR-026-voluntary-contribution-honest.md). Las cifras de Sybil,
> eclipse y colusión no cambian.

## 1. Sybil por escala

El coste de identidades es un LÍMITE DE TASA, no una garantía (los números
son del modelo, tasas de minteo: 4,8 identidades/s/núcleo):

| Escala | Sybil 1% = atacantes | PoW nodo 2⁴ (v1.5) | PoW 2²⁰ (referencia) |
|---|---|---|---|
| N=100 | 1 identidad | 16 hashes — **trivial** (0,0 s CPU) | 0,2 s CPU |
| N=1.000 | 10 identidades | trivial | 2,1 s CPU |
| N=10.000 | 100 identidades | trivial | 21,0 s CPU |

Lectura honesta: con el PoW por defecto (2⁴) el 1% Sybil es GRATIS en
cualquier escala. Con 2²⁰ el coste total de un 1% a 10.000 nodos es
~35 s de CPU repartidos — barato para un atacante motivado. La defensa
REAL (DECLARADO, vigente desde el modelo iter-24) es la combinación:
PoW de cluster 2¹⁶ en `CLUSTER_REGISTER` (crear 10 clusters falsos =
10 × 2¹⁶ por registro — HANDOFF_SECURITY.md Ataque 5) + **cap del 20% por
ASN** (§15 del contrato, añadido en iter-27) + reputación con
`CLUSTER_DEAD`. La identidad fuerte (B-2) sigue bloqueada por el operador.

## 2. Eclipse por escala

El eclipse de RED no se defiende con nodos, se defiende con DIVERSIDAD de
ASN (DECLARADO; el cap del 20% por ASN vive en HANDOFF_CONTRACT.md §15
desde iter-27 — antes no estaba documentado en §15):

| Escala | Réplicas de bootstrap | ASN mínimos | Cap por ASN |
|---|---|---|---|
| N=100 | 1 | 2 | 20% |
| N=1.000 | 3-5 (directorio replicado 2/3, §15) | 5 | 20% |
| N=10.000 | 10-20 (bootstrap regional, `SCALING_LIMITS.md` §DHT) | 10 | 20% |

El modelo muestra que el bootstrap central satura por storm de reconexión
solo a N≈198.000: el límite operativo primero es SPOF/geo, no CPU — por
eso la réplica de bootstrap es una decisión de DISPONIBILIDAD, no de
throughput. Un atacante con una sola ASN grande puede eclipsar la
fracción de nodos cuyo pool le caiga (60% NAT → relays, `SCALING_LIMITS.md`
§P2P): el cap del 20% acota ese daño a 1/5 de la red POR ASN.

## 3. Colusión por escala

El suelo es BFT: con 3f+1, la seguridad exige **≥66% honesto** a CUALQUIER
escala (el consenso se rompe con ≥1/3 bizantino — no hay defensa
criptográfica por encima de eso). Por encima del suelo, el umbral
PRÁCTICO sube con la escala por daño AGREGADO (DECLARADO):

| Escala | Atacantes (1% Sybil) | Suelo BFT | Umbral práctico | Motivo del umbral |
|---|---|---|---|---|
| N=100 | 1 | 66% | **66%** (suelo) | 1 atacante: contenido por reputación |
| N=1.000 | 10 | 66% | ~75% | 10 atacantes × 100 tx/día = 1.000 tx basura/día |
| N=10.000 | 100 | 66% | **~90%** | 100 atacantes × 100 tx/día = 10.000 tx/día (10% del ledger) |

A 10.000 nodos, 100 coludidos no rompen el consenso (1% << 33%) pero
pueden contaminar receipts/ledger y el handoff (Ataques 1/3/5 de
`HANDOFF_SECURITY.md`): el umbral del 90% es POLÍTICA de admisión
(reputación + cap ASN + PoW de cluster), no criptografía. La contención
está en los 6 ataques del desvío; la admisión es de escala.

## 4. DDoS por escala

| Escala | Réplicas de bootstrap | Directorio | Nota |
|---|---|---|---|
| N=100 | 1 | 1 instancia | el SPOF aceptado (v1.5 una isla) |
| N=1.000 | 3-5 | 3 instancias, quórum 2/3 (§15, iter-27) | latencia de bajas 2/3 |
| N=10.000 | 10-20 regionales | réplicas por región | §15: un directorio caído DEGRADA, no ROMPE |

La regla de §15 (añadida iter-27): el consenso y el trabajo NUNCA
dependen del directorio — su caída impide NUEVOS registros y consultas de
capacidad, no el trabajo en curso. Un DDoS al directorio limita el
ONBOARDING y el HANDOFF NUEVO, no la operación.

## 5. Handoff: los 6 ataques ya contenidos

Los ataques CONCRETOS del desvío están analizados y contenidos en
`HANDOFF_SECURITY.md` (no se duplican aquí; resumen):

| # | Ataque | Contención |
|---|---|---|
| 1 | Colusión A+B (trabajo fantasma) | request_digest ata el tramo; sin trabajo real no hay receipts de B verificables |
| 2 | A bizantino que no paga | Settle es la única compensación; sin Settle A pierde reputación, B no pierde nada |
| 3 | B acepta y desaparece | coste para B (reserva); A aborta y `CLUSTER_DEAD` por reputación |
| 4 | Directorio bizantino | sirve datos FIRMADOS por los clusters; A verifica firmas, no confía |
| 5 | Sybil de clusters | PoW 2¹⁶ por `CLUSTER_REGISTER` + cap ASN (§15) |
| 6 | Model pin spoofing | el pin va firmado en request/anchor; verificador offline compara pin |

A ESTAS ESCALAS: el ataque 5 escala con la red (cap + PoW lo contienen),
el ataque 4 escala con el directorio (réplicas 2/3 lo contienen) y los
ataques 1/2/3/6 NO dependen de la escala (contención criptográfica).

## 6. Declaración honesta: qué NO está resuelto

- **Sybil a escala es límite de tasa, no garantía**: con PoW 2⁴ el minteo
  masivo es gratis; con 2²⁰ sigue siendo barato (~35 s CPU por 1% a
  10.000). La contención real es cap por ASN + PoW de cluster + reputación
  — DEFENSAS DE POLÍTICA, verificables pero revocables.
- **Colusión con el comité comprometido es indistinguible de la honestidad**:
  BFT asume <1/3 bizantino; una mayoría coludida rompe todo y NINGÚN
  documento criptográfico lo arregla. La mitigación es identidad fuerte
  (B-2, bloqueada por el operador) y diversidad operativa.
- **Eclipse a nivel de ISP**: un adversario que controla la ruta de un
  nodo puede aislarlo a cualquier escala (defensa: diversidad de ASN,
  que es política).
- **Los números de este documento son de un MODELO con fórmulas**
  (`scaling_model.py`), no de un benchmark a 10.000 nodos — B-7/B-8
  siguen siendo los desbloqueos reales; ninguna fila de las tablas de
  arriba es una MEDICIÓN a escala salvo que se diga.
- **El cap por ASN y la replicación del directorio** se añadieron al §15
  del contrato en iter-27: el prototipo TCP del directorio
  (`moev-handoff directory`) AÚN NO aplica el cap ni la replicación —
  quedan como reglas normativas pendientes de implementación (B-9).

## 7. Referencias

- `scripts/scaling_model.py` — TODOS los números de Sybil (tasas de minteo,
  costes PoW) salen de aquí; recalcular con `python3 scripts/scaling_model.py`.
- `SCALING_LIMITS.md` — límites de recursos por escala (DHT, HotStuff,
  Ledger, P2P) y la ruptura del consenso plano a ~13.333 validadores
  (optimista; la literatura práctica rompe antes: ~150-175).
- `HANDOFF_CONTRACT.md` §15 — directorio (protocolo, cap ASN, réplicas).
- `HANDOFF_SECURITY.md` — los 6 ataques del desvío con contención y economía.
