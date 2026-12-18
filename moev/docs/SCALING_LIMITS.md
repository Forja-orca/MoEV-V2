# SCALING_LIMITS.md — límites de escala de MoEV con números reproducibles (iter-24 T4)

Pregunta que responde este documento: «¿qué pasa en 100 → 1.000 → 10.000
nodos?». Respuesta con fórmulas y puntos de ruptura, generada POR SCRIPT
(`scripts/scaling_model.py` — regla: los números de escala se generan
reproducible, no a mano). La decisión que estos números motivan está en
ADR-017/ADR-018: **v1 hasta 1.000 (un cluster), v1.5 hasta 10.000 como
federación de clusters v1 por handoff (docs/HANDOFF_CONTRACT.md), v2 más
allá**. La v1.5 "clásica" (sharding + HotStuff jerárquico) queda descartada
(ADR-018) y aquí están los números que la descartan.

**Honestidad**: esto es un MODELO (fórmulas + parámetros declarados), no un
benchmark a escala real. Nada aquí afirma "escala": los umbrales de
benchmark a N real son el bloqueo externo B-7 (2–3 clusters) y B-8
(10.000+). Cada afirmación lleva su fórmula en el script; los parámetros
están al principio del script con su fuente.

## 1. Tabla generada por scripts/scaling_model.py (salida exacta)

```text
=== MODELO DE ESCALA MoEV — N ∈ {100, 1000, 10000} (iter-24 T4) ===
Parámetros: k=20 · RTT intra 50 ms / inter 150 ms · entrada DHT 64 B ·
  receipts 10/s/nodo × 256 B · CU 100 tx/día/nodo ·
  release 2.5 GB/nodo en 24 h · NAT 60% ·
  PoW nodo 2^4 · PoW cluster 2^16 · referencia alta 2^20 ·
  clusters v1.5 de 1000 · handoff 7 msgs ≈ 10 KB ·
  NOTA: modelo con fórmulas, NO benchmark a escala real (B-7/B-8).

────────────────────────────────────────────────────────────────
N = 100 nodos
────────────────────────────────────────────────────────────────
[DHT] buckets=7 (log2(N) techo) · entradas/nodo=140 (k·log2N) · mantenimiento=1792 B/s/nodo · convergencia≈2.8 s (log2(N)·4 rondas·RTT+1,5 s)
      bootstrap central: satura por storm de reconexión (10% en 10 min) a N≈198.000 → el límite OPERATIVO primero es SPOF/geo, no CPU: a 10.000 → bootstrap regional (disponibilidad), no saturación.
[HotStuff] comité por cluster 3f+1..3f+3 con f∈(1, 2) → 4–7 réplicas · latencia de vista≈150 ms (3×RTT + verificación serializada)
      PLANO a N validadores (v1.5 clásica): ruptura por latencia a N≈13.333 (líder verifica 3N parciales a 100 µs, 2 núcleos) — límite OPTIMISTA del modelo; la literatura práctica (HotStuff 2019, Tendermint/Cosmos ~150-175 validadores) rompe ANTES → 10.000 exige federación, no consenso plano (ADR-018).
[Ledger] receipts/día=86.400.000 · 22.1 GB/día · 8.1 TB/año · por nodo REPLICADO (v1): 8.073 GB/año · retención 30 días: 664 GB/nodo
      rupturas: sharding NO con la regla >1 TB/día — la retención limitada hace el papel (30 días: 664 GB/nodo) · pruning SÍ (>100 GB/año/nodo replicado)
[CU] cuentas=100 · tx/día=10.000
      Sybil 1% con PoW 2^4: 1 identidades = 0.0 s CPU (0.00 €) — TRIVIAL: PoW es límite de tasa, no garantía; defensa real = PoW + cap por ASN + reputación.
      con PoW 2^20: 0.2 s CPU por el MISMO 1% (tasa de minteo 4.8 ident/s/núcleo) — encarece el minteo masivo; clusters Sybil aparte: PoW 2^16 por cluster en el directorio.
[Modelo] release total=250 GB (24 h) → 23 Mbps sostenidos → CDN: NO (origen único)
[P2P] todos-con-todos: 99 conex/nodo (4.950 totales) vs pool: 20 conex/nodo · relays NAT≈1 (60% NAT, 1 por 100) · keepalive agregado=0.1 Mbps
[FEDERADA v1.5] clusters=1 → v1 PURA (una isla ≤1.000): el handoff no opera intra-rango; se activa al superar 1.000 nodos (ADR-017/018)
      política: desviar SOLO con carga local >80% y coste handoff < coste local (HANDOFF_CONTRACT §11)

────────────────────────────────────────────────────────────────
N = 1000 nodos
────────────────────────────────────────────────────────────────
[DHT] buckets=10 (log2(N) techo) · entradas/nodo=200 (k·log2N) · mantenimiento=2560 B/s/nodo · convergencia≈3.5 s (log2(N)·4 rondas·RTT+1,5 s)
      bootstrap central: satura por storm de reconexión (10% en 10 min) a N≈198.000 → el límite OPERATIVO primero es SPOF/geo, no CPU: a 10.000 → bootstrap regional (disponibilidad), no saturación.
[HotStuff] comité por cluster 3f+1..3f+3 con f∈(2, 4) → 7–13 réplicas · latencia de vista≈151 ms (3×RTT + verificación serializada)
      PLANO a N validadores (v1.5 clásica): ruptura por latencia a N≈13.333 (líder verifica 3N parciales a 100 µs, 2 núcleos) — límite OPTIMISTA del modelo; la literatura práctica (HotStuff 2019, Tendermint/Cosmos ~150-175 validadores) rompe ANTES → 10.000 exige federación, no consenso plano (ADR-018).
[Ledger] receipts/día=864.000.000 · 221.2 GB/día · 80.7 TB/año · por nodo REPLICADO (v1): 80.732 GB/año · retención 30 días: 6.636 GB/nodo
      rupturas: sharding NO con la regla >1 TB/día — la retención limitada hace el papel (30 días: 6.636 GB/nodo) · pruning SÍ (>100 GB/año/nodo replicado)
[CU] cuentas=1000 · tx/día=100.000
      Sybil 1% con PoW 2^4: 10 identidades = 0.0 s CPU (0.00 €) — TRIVIAL: PoW es límite de tasa, no garantía; defensa real = PoW + cap por ASN + reputación.
      con PoW 2^20: 2.1 s CPU por el MISMO 1% (tasa de minteo 4.8 ident/s/núcleo) — encarece el minteo masivo; clusters Sybil aparte: PoW 2^16 por cluster en el directorio.
[Modelo] release total=2500 GB (24 h) → 231 Mbps sostenidos → CDN: OBLIGATORIO + delta updates
[P2P] todos-con-todos: 999 conex/nodo (499.500 totales) vs pool: 20 conex/nodo · relays NAT≈6 (60% NAT, 1 por 100) · keepalive agregado=1.0 Mbps
[FEDERADA v1.5] clusters=1 → v1 PURA (una isla ≤1.000): el handoff no opera intra-rango; se activa al superar 1.000 nodos (ADR-017/018)
      política: desviar SOLO con carga local >80% y coste handoff < coste local (HANDOFF_CONTRACT §11)

────────────────────────────────────────────────────────────────
N = 10000 nodos
────────────────────────────────────────────────────────────────
[DHT] buckets=14 (log2(N) techo) · entradas/nodo=280 (k·log2N) · mantenimiento=3584 B/s/nodo · convergencia≈4.2 s (log2(N)·4 rondas·RTT+1,5 s)
      bootstrap central: satura por storm de reconexión (10% en 10 min) a N≈198.000 → el límite OPERATIVO primero es SPOF/geo, no CPU: a 10.000 → bootstrap regional (disponibilidad), no saturación.
[HotStuff] comité por cluster 3f+1..3f+3 con f∈(4, 6) → 13–21 réplicas · latencia de vista≈151 ms (3×RTT + verificación serializada)
      PLANO a N validadores (v1.5 clásica): ruptura por latencia a N≈13.333 (líder verifica 3N parciales a 100 µs, 2 núcleos) — límite OPTIMISTA del modelo; la literatura práctica (HotStuff 2019, Tendermint/Cosmos ~150-175 validadores) rompe ANTES → 10.000 exige federación, no consenso plano (ADR-018).
[Ledger] receipts/día=8.640.000.000 · 2211.8 GB/día · 807.3 TB/año · por nodo REPLICADO (v1): 807.322 GB/año · retención 30 días: 66.355 GB/nodo
      rupturas: sharding SÍ (>1 TB/día) · pruning SÍ (>100 GB/año/nodo replicado)
[CU] cuentas=10000 · tx/día=1.000.000
      Sybil 1% con PoW 2^4: 100 identidades = 0.0 s CPU (0.00 €) — TRIVIAL: PoW es límite de tasa, no garantía; defensa real = PoW + cap por ASN + reputación.
      con PoW 2^20: 21.0 s CPU por el MISMO 1% (tasa de minteo 4.8 ident/s/núcleo) — encarece el minteo masivo; clusters Sybil aparte: PoW 2^16 por cluster en el directorio.
[Modelo] release total=25000 GB (24 h) → 2315 Mbps sostenidos → CDN: OBLIGATORIO + delta updates
[P2P] todos-con-todos: 9999 conex/nodo (49.995.000 totales) vs pool: 20 conex/nodo · relays NAT≈60 (60% NAT, 1 por 100) · keepalive agregado=10.2 Mbps
[FEDERADA v1.5] clusters=10 × 1000 (ADR-018) · handoff/sesión: 7 msgs ≈ 10 KB, overhead≈533 ms (3,5×RTT inter + wire)
      sesiones/día=1.000.000 · desviadas (1%, política >80% carga)=10000 · anchors ≈250 KB/día/cluster en el ledger de A
      política: desviar SOLO con carga local >80% y coste handoff < coste local (HANDOFF_CONTRACT §11)

=== PUNTOS DE RUPTURA (del modelo, con fórmula) ===
R1 consenso plano: latencia de vista >2 s a N≈13.333 (3·N·100 µs/2 núcleos); NIC del líder (1 Gbps, 1 vista/s) a N≈3.472.222. Literatura práctica rompe antes (~150-200 réplicas) → federación obligada a 10.000 (ADR-018).
R2 bootstrap central: storm del 10% en 10 min satura (33 handshakes/s) a N≈198.000; ANTES de eso manda el SPOF → bootstrap regional por disponibilidad (contrato §15).
R3 ledger: sharding por la regla >1 TB/día entra a N≈4.521 nodos de red ÚNICA (10×256×86400 = 0.221 GB/día/nodo) — por eso v1 se cierra a 1.000 y v1.5 FEDERA en clusters de 1000 (cada cluster queda a 221 GB/día, sin sharding); el ledger global de v2 sí lo necesita. Pruning SIEMPRE: el ledger replicado pone el total de red en cada nodo (81 GB/año por nodo ya a N=100) → retención limitada en v1, cabe por la regla >100 GB/año/nodo.
R4 CDN regional: 200 Mbps sostenidos en un origen a N≈864 (con ventana de 24 h y release de 2.5 GB) → a 1.000 ya es borderline (231 Mbps), a 10.000 obligatorio (2315 Mbps) + delta updates.
R5 handoff: NO se desvía si overhead (525 ms + 10 KB) ≥ coste local, o si carga local ≤80% (default, HANDOFF_CONTRACT §11; configurable por operador).

FUENTES/CONVENCIÓN: Kademlia (Maymounkov-Mazières 2002, k-buckets);
HotStuff (Yin et al., CCS 2019: O(N) con agregación BLS, 3 fases);
Tendermint/Cosmos Hub: ~150-175 validadores activos (parámetro de
gobernanza, ha crecido) — referencia práctica de comité plano;
receipt 256 B = presupuesto conservador del prompt (el receipt v1
real son 193 B, receipt.rs); 2,5 GB/nodo/release = presupuesto del
prompt iter-24 (pin tiny real 9ee36184…: GGUF Q2_K + runtime).
```

## 2. Análisis por escala

### A 100 nodos — estado actual (v1, un cluster; producto verificado en iter-19..23)

- **DHT**: 7 buckets (techo de log2(100)); 140 entradas/nodo; convergencia
  del modelo ≈2,8 s (cota por fórmula, dentro del umbral <5 s del análisis).
  Mantenimiento ≈1,8 KB/s/nodo — ruido.
- **HotStuff**: comité 4–7 réplicas (f=1..2). Latencia de vista del modelo
  ≈150 ms con RTT intra de 50 ms (3 fases × RTT + verificación serializada);
  con RTT de datacenter (~30 ms) queda <100 ms. El comité NO crece con N:
  crece el nivel de tolerancia f elegido por el operador.
- **Ledger**: 86,4M receipts/día × 256 B = 22,1 GB/día = **8,07 TB/año
  REPLICADOS en cada nodo** (el ledger v1 es replicado: por eso "8 TB/año"
  es la carga POR NODO, no distribuida). Pruning necesario SIEMPRE (regla
  >100 GB/año/nodo: se cruza desde el primer día). Retención completa de
  30 días = 664 GB/nodo → solo los nodos de almacenamiento la llevan; los
  nodos 2–4 GB de ADR-016 retienen cabeceras + muestreo de verificación.
- **CU**: 100 cuentas; Sybil 1% = **1 identidad** con PoW 2⁴ = 16 hashes =
  trivial. Aceptable a esta escala porque el daño de 1 atacante está
  acotado por el comité (f=1..2) y el cap por ASN; no porque el PoW sea
  fuerte (no lo es: PoW es límite de tasa).
- **Modelo**: 250 GB por release → 23 Mbps sostenidos en 24 h → **viable
  sin CDN** desde un origen.
- **P2P**: todos-con-todos = 4.950 conexiones totales (99/nodo): viable a
  esta escala pero no óptimo; el pool de 20 conexiones/nodo ya es la
  configuración por defecto.
- **Federada**: 1 cluster → v1 pura; el handoff no opera intra-rango.

### A 1.000 nodos — techo de v1 (un cluster; aquí v1 cierra)

- **DHT**: 10 buckets; 200 entradas/nodo; convergencia ≈3,5 s (<10 s).
- **HotStuff**: comité 7–13 réplicas (f=2..4); latencia ≈151 ms — "empieza
  a ser caro" es la EXPANSIÓN del comité y la variedad de perfiles, no la
  latencia: el comité sigue siendo pequeño; lo que crece es el coste de
  coordinar réplicas heterogéneas voluntarias.
- **Ledger**: 864M receipts/día = **221 GB/día = 80,7 TB/año replicados**.
  La regla >1 TB/día pone el sharding de red única a N≈4.521 — a 1.000
  todavía no aplica, pero la retención de 30 días = 6,6 TB/nodo obliga a
  política de retención corta o nodos dedicados. **Consecuencia honesta**:
  v1 cierra aquí; NO se implementa sharding interno (ADR-018 lo descarta) —
  se federa.
- **CU**: 1.000 cuentas; Sybil 1% = 10 identidades con PoW 2⁴ = trivial →
  **2⁴ es insuficiente a esta escala**: el comité (f=2..4) y los caps por
  ASN son la defensa real; el PoW de admisión debería subir o combinarse
  con reputación (docs/HANDOFF_SECURITY.md §ataque-5).
- **Modelo**: 2,5 TB por release → 231 Mbps sostenidos → **CDN regional
  necesario** (el umbral del modelo es 200 Mbps: a 1.000 ya se cruza).
- **P2P**: pool-based (20 conexiones/nodo) viable; all-to-all (499.500
  conexiones) NO.
- **Federada**: 1 cluster de 1.000 → sigue siendo v1 pura. El handoff se
  activa al pasar de 1.000 (aparece la segunda isla).

### A 10.000 nodos — v1.5 federada (10 clusters × 1.000; diseño documentado, no implementado: B-7)

- **DHT**: 14 buckets por cluster; convergencia ≈4,2 s intra-cluster
  (<30 s). El descubrimiento INTER-cluster no es DHT: es el directorio del
  contrato (§15, CLUSTER_REGISTER/CAPACITY_PUBLISH) con bootstrap regional
  por DISPONIBILIDAD (un bootstrap central es SPOF antes de saturarse:
  storm del 10% lo satura a N≈198.000 — el límite operativo primero es el
  punto único, no la CPU).
- **HotStuff**: por cluster 13–21 réplicas (f=4..6) — cada cluster sigue en
  el rango verificado. El consenso PLANO a 10.000 validadores (lo que pedía
  la v1.5 clásica) NO: ruptura del modelo por latencia a N≈13.333 (líder
  verifica 3N parciales BLS a 100 µs con 2 núcleos) — cota OPTIMISTA que
  ignora cambios de vista y gossip; la literatura práctica (HotStuff CCS
  2019; Tendermint/Cosmos ~150-175 validadores activos por parámetro de
  gobernanza) rompe antes, ~150-200 réplicas. **La jerarquía (comités
  locales + consejo) se descarta** (ADR-018) y se sustituye por federación:
  el número que escala es N_clusters.
- **Ledger**: red completa 8.64B receipts/día = **2,21 TB/día = 807 TB/año
  — eso es el ledger GLOBAL que nadie almacena en v1.5**: cada cluster
  guarda SU ledger de 221 GB/día (sin sharding interno); entre clusters
  solo cruzan anchors (256 B). El sharding jerárquico obligatorio del que
  hablaba la v1.5 clásica es exactamente el ledger global de v2 (fuera de
  scope).
- **CU**: 10.000 cuentas; Sybil 1% = 100 identidades: con PoW 2⁴ trivial
  (0,02 s CPU) → **insuficiente**; con 2²⁰ el minteo es 4,8 identidades/s/
  núcleo (21 s CPU por el 1%) — sigue siendo rate-limit, no garantía. La
  defensa a esta escala es LÍNEA DOBLE: admisión de nodo por cluster (v1) +
  **admisión de cluster en el directorio con PoW 2¹⁶ y lease** (contrato
  §15) + cap por ASN. Un atacante necesita clusters, no solo nodos.
- **Modelo**: 25 TB por release → 2.315 Mbps → **CDN regional obligatorio +
  delta updates** (un origen no puede servir 25 TB).
- **P2P**: intra-cluster pool 20/nodo; inter-cluster solo gateway↔gateway
  (10 clusters → ~45 conexiones externas en vez de 49.995.000 de
  all-to-all). Relays NAT ≈60 (60% NAT asumo). Super-peers + gossip
  intra-cluster, viable con relays.
- **Handoff (el coste nuevo)**: 7 mensajes ≈10 KB por sesión desviada,
  overhead ≈533 ms (3,5 × RTT inter 150 ms + wire). Con la política default
  (desviar SOLO con carga local >80% y coste handoff < coste local) el 1%
  de 1M sesiones/día se desvía → 10.000 desvíos/día → **~250 KB/día de
  anchors por cluster** en los ledgers de A — el precio de la federación
  es trivial frente a los 80 TB/año que NO se replican cross-cluster.
  Punto de ruptura del desvío: si el overhead del handoff ≥ coste de
  ejecutar local, NO se desvía (política configurable, §11 del contrato).

## 3. Puntos de ruptura (R1–R5, fórmulas en el script)

| # | Límite | Punto de ruptura (modelo) | Consecuencia |
|---|---|---|---|
| R1 | consenso plano | latencia >2 s a N≈13.333 (optimista); literatura ~150-200 | 10.000 exige federación, no HotStuff plano (ADR-018) |
| R2 | bootstrap central | storm 10%/10 min lo satura a N≈198.000; ANTES es SPOF | bootstrap regional por disponibilidad (contrato §15) |
| R3 | ledger de red única | sharding >1 TB/día a N≈4.521 | v1 cierra a 1.000; v1.5 federa; ledger global = v2 |
| R4 | distribución del modelo | CDN >200 Mbps sostenidos a N≈864 | a 1.000 regional; a 10.000 obligatorio + delta |
| R5 | desvío (handoff) | NO desviar si overhead (533 ms + 10 KB) ≥ coste local o carga ≤80% | política configurable por operador (§11) |

## 4. Referencias

- ADR-017 (rangos v1/v1.5/v2) y ADR-018 (v1.5 federada): DECISIONES.md.
- El desvío: **docs/HANDOFF_CONTRACT.md** (secuencia §3, anchor §13,
  directorio §15, política §11).
- Seguridad por escala (Sybil/eclipse/colusión/DDoS del handoff): **docs/SCALING_SECURITY.md** (iter-27 T1 — números del modelo + reglas normativas + qué NO está resuelto):
  docs/HANDOFF_SECURITY.md.
- Lo no verificable en sandbox: BLOQUEOS_EXTERNOS.md B-7 (2–3 clusters
  reales) y B-8 (10.000+ / CU global).
- Log de generación: evidence/T4-scaling-model.log (salida íntegra del
  script).
