# HANDOFF_CONTRACT.md — HANDOFF_CONTRACT_v1 (iter-24 T1)

Contrato formal del desvío verificable entre clusters — la v1.5 federada
(ADR-018). Sustituye al esqueleto de la iter-24 por la versión formal con
las secciones 0–12 más los cuatro huecos que el esqueleto reveló (§13–§16).

**Estado**: contrato NORMATIVO + ejemplo binario VERIFICADO en sandbox
(§13, ANCHOR_EXAMPLE_PASS 9/9 — `evidence/T1-handoff-contract.log`). Los
mensajes y su transporte NO están implementados: implementarlos es el
bloqueo externo B-7 (2–3 clusters reales, 2–3 iteraciones). v1.5 no existe
como código; existe como contrato ejecutable y decisiones ADR-017/ADR-018.

**Regla de la iteración**: sin verificación real no se afirma. Lo que este
documento afirma es el CONTRATO (qué se comprometen a hacer los actores) y
el EJEMPLO VERIFICABLE (§13). No afirma "escala a 10.000": eso es el modelo
de escala con fórmulas (docs/SCALING_LIMITS.md), no un benchmark.

---

## §0. Alcance y no-objetivos

**Alcance**: el desvío (handoff) de UNA sesión de inferencia del cluster A
al cluster B, con verificación criptográfica offline del trabajo de B y
anclaje del resultado en el ledger de A. La unidad de desvío es la SESIÓN
(prompt → cadena de receipts), no el token ni el lote.

**Qué resuelve**: escalar Tiny Verified sumando islas (clusters v1) sin
pedirle a HotStuff que viva a 10.000 réplicas. El número que escala es
N_clusters; cada cluster sigue siendo un despliegue v1 completo
(ADR-016: coordinador + verificador + consenso + comité).

**No-objetivos de v1.5**:
- NO hay ledger global ni CU global (eso es v2, fuera de scope).
- NO hay sharding interno de ledger ni HotStuff jerárquico dentro de un
  cluster (v1.5 "clásica", DESCARTADA — ADR-018 registra por qué).
- NO hay migración de receipts: el códec de receipts de v1 (193 B,
  ADR-014) es el MISMO en v1.5; el handoff añade un objeto nuevo (el
  HandoffAnchor, §13), no toca los existentes.
- NO exige cross-arch bit a bit entre A y B (ADR-015: el contrato de
  determinismo es intra-máquina por cluster; la política de aceptación es
  de A, §16).

**Fuente normativa**: este documento es la especificación. Los ADR
referencian aquí; la implementación futura (B-7) debe citar sección y
versión de este contrato.

---

## §1. Actores y modelo de confianza

| Actor | Qué es | Qué firma | Qué NO hace |
|---|---|---|---|
| **Cluster A** (originador) | despliegue v1 completo con una sesión que no puede (o no quiere) ejecutar local | CapacityQuery, HandoffRequest, HandoffAccept, HandoffSettle | no ejecuta el trabajo de B; no toca el ledger de B |
| **Cluster B** (ejecutor) | despliegue v1 completo que acepta trabajo ajeno | CapacityOffer, HandoffOffer, HandoffAnchor; su comité firma los receipts de trabajo (idéntico a v1) | no escribe en el ledger de A salvo por el anchor que A acepta |
| **Directorio** | actor público de coordinación (§15) | publica y replica registros; NO firma work | no Decide: no es fuente de verdad de trabajo, solo de anuncios |
| **Verificador AC** | tercero con las claves públicas de A y B | verifica offline: anchor + cadena de receipts + mensajes | no pertenece a ningún cluster; no necesita acceso a A ni a B |

**Modelo de confianza**: NINGÚN actor es confiado por honestidad; todos son
confiados por verificación. Cada afirmación de trabajo queda atada por:
(a) receipts Ed25519 del comité de B (mismo mecanismo que v1, ADR-014),
(b) HandoffAnchor firmado por la clave de cluster de B (§13),
(c) mensajes firmados de A que prueban que A pidió y aceptó el trabajo,
(d) verificación offline del AC con (a)+(b)+(c). La colusión A+B se
detecta si las piezas no cuadran (§8, docs/HANDOFF_SECURITY.md §ataque-1).

---

## §2. Identidades y claves

- **Clave de cluster** (Ed25519, mismo algoritmo que los receipts v1):
  identifica al cluster en el directorio, firma anuncios, ofertas, anchors
  y settles. Una clave por cluster; la rotación es un evento del
  directorio (§15, CLUSTER_REGISTER con nuevo id de clave).
- **Claves del comité** (Ed25519): las mismas de v1 — el comité HotStuff de
  cada cluster firma los receipts de trabajo. Un verificador v1 puede
  verificar la cadena de B sin saber nada del handoff.
- **Dominio de firma**: los cuerpos firmados son los bytes canónicos del
  objeto (layout §13 para el anchor; códec 193 B para receipts). NO se
  firma sobre texto ni sobre JSON. Los digests son BLAKE3-256.
- **Separación de dominios**: el anchor lleva magic `MHAN` + versión en el
  cuerpo; un cuerpo de receipt nunca puede confundirse con un cuerpo de
  anchor (longitudes 129/192 distintas y campos distintos en offsets fijos).
- Las claves de ejemplo de §13 son de PRUEBA (semillas fijas publicadas en
  el script); las de producción se generan por nodo y no viajan en el
  paquete canónico.

---

## §3. Secuencia del handoff (7 mensajes)

Orden exacto; cada mensaje es idempotente por `(handoff_id, tipo, seq)`;
todos llevan `contract_version` (§14) y `model_pin` (32 B) donde aplica.
El transporte (moev-net/TCP como el consenso de iter-23) no forma parte de
este contrato; los cuerpos y firmas sí.

| # | Mensaje | De → A | Contenido mínimo | Firmado por |
|---|---|---|---|---|
| 1 | `CapacityQuery` | A → directorio y/o B | query_id, model_pin, in_root de la sesión, cu_estimadas, deadline, política de A (contratos de determinismo aceptables, carga máx de B) | A (clave de cluster) |
| 2 | `CapacityOffer` | B → A | query_id, cluster_b_id, cu_disponibles, carga actual, determinism_contract_hash, model_pin confirmado, expiración | B (clave de cluster) |
| 3 | `HandoffRequest` | A → B | handoff_id, session_id, model_pin, in_root, cu_estimadas, deadline de entrega | A |
| 4 | `HandoffOffer` | B → A | handoff_id, cu_ofertadas, receipt_codec (`moev-receipt-193-v1`), contract_version, expiración, eco del `handoff_request_digest` | B |
| 5 | `HandoffAccept` | A → B | eco del `handoff_offer_digest`, deadline confirmado | A |
| 6 | `HandoffReceiptBundle` | B → A | handoff_id, cadena de receipts (códec 193 B firmados por el comité de B), HandoffAnchor firmado por B (§13) | receipts: comité de B; anchor: clave de cluster de B |
| 7 | `HandoffSettle` | A → B (+ directorio) | handoff_id, anchor_id, liquidación de CU | A |

**Invariantes de la secuencia**:
1. Sin CapacityOffer no hay HandoffRequest (A no pide a cluster sin oferta).
2. HandoffAccept es el punto sin retorno: B reserva capacidad; antes de él
   cualquiera de las partes puede retirarse sin deuda.
3. El `handoff_request_digest` (BLAKE3 del cuerpo canónico del mensaje 3)
   queda DENTRO del anchor (§13, offset 40..72): ata el anchor al compromiso
   de A; B no puede anclar trabajo que A no pidió.
4. El `model_pin` debe coincidir BIT A BIT en Query, Offer, Request, Offer
   de respuesta y anchor. Pin distinto → rechazo inmediato (§6).
5. HandoffSettle cierra el ciclo solo si el bundle verifica; un bundle
   inválido NO genera deuda ni pago (§8).

---

## §4. Máquina de estados y timeouts

Estados del handoff (en ambos clusters, espejados):

```
Idle ──CapacityQuery/Offer──▶ Negotiating ──HandoffAccept──▶ Delegated
Delegated ──HandoffReceiptBundle (verifica)──▶ Settling
Settling ──HandoffSettle──▶ Settled
cualquier estado ──timeout / rechazo──▶ Aborted
Settling (sin Settle a tiempo) ──▶ DebtClaim (solo visible en B y AC)
```

| Transición | Timeout (default) | Si expira |
|---|---|---|
| espera de CapacityOffer | t_offer = 5 s | A ejecuta local (decisión por defecto: local-first) |
| espera de HandoffOffer | t_offer2 = 10 s | B libera la reserva; abortado |
| espera de HandoffAccept | t_accept = 5 s | abortado; B libera |
| espera de HandoffReceiptBundle | t_execute = negociado en Accept (≥ duración local estimada × 1,5) | **Abortado SIN deuda**: A no paga; registra el fallo en reputación (§11) y puede notificar al directorio |
| espera de HandoffSettle | t_settle = 30 s tras bundle válido | **Prueba de deuda**: B publica (offer + accept + bundle + anchor) al directorio (§8); A pierde reputación; escalado a v2 (CU global) |

**Reglas**:
- Los timeouts son configurables por cluster; los defaults están aquí y en
  el descriptor del contrato (§16).
- Abortado ≠ deuda: la deuda SOLO existe con bundle VERIFICADO + Accept
  firmado por A. Sin Accept no hay deuda; sin bundle no hay deuda.
- Idempotencia: reenviar un mensaje con el mismo `(handoff_id, tipo, seq)`
  no duplica efecto (el receptor lleva deduplicación por sesión).
- Reloj: los deadlines usan tiempo de pared del OPERADOR (fuera de los
  cuerpos firmados); los cuerpos firmados solo llevan reloj lógico
  (ADR-014 regla 3: `ts_logical` en el anchor, ticks de SimClock).

---

## §5. Anclaje y aislamiento de ledgers

- El **HandoffAnchor** (§13) es el ÚNICO objeto que cruza la frontera de
  ledgers: A lo acepta en SU ledger como registro del desvío
  (`handoff_id`, `anchor_id`, `receipts_chain_digest`, `cu_used_total`).
- Los **receipts de trabajo permanecen en el ledger de B** (su SessionLog,
  igual que v1). El ledger de A NUNCA contiene receipts de B — contiene la
  RAÍZ de la cadena de B, firmada por B, referida a la sesión de A.
- Consecuencias:
  - El tamaño del ledger de A no crece con el trabajo de B (1 anchor de
    256 B por handoff, no N receipts).
  - La verificación cruzada intra-cadena de B (prev_hash/in_root, ADR-014)
    se hace en B y la puede rehacer AC offline con el bundle.
  - Un anchor sin bundle verifiable NO acredita trabajo (AC lo rechaza);
    un bundle sin anchor no acredita liquidación.
- El anchor NO altera el formato de ledger de v1: entra como registro
  adicional (clase `handoff_anchor`) con su hash; el paquete canónico no
  cambia (regla de migración de ADR-018).

---

## §6. model_pin y compatibilidad de sesión

- El pin del modelo es **sha256 del GGUF** y debe coincidir bit a bit entre
  la sesión de A, todas las ofertas de B y el anchor. El ejemplo §13 usa
  el pin real de producción del perfil tiny: `9ee36184e616dfc76df4f5dd
  66f908dbde6979524ae36e6cefb67f532f798cb8` (Qwen2.5-0.5B Q2_K, bootstrap.sh).
- **Cross-cluster bit a bit NO se exige en v1.5** (ADR-015): A verifica el
  trabajo de B contra el CONTRATO DE DETERMINISMO de B (§16), no contra la
  ejecución de A. Si A y B son la misma arquitectura y el mismo pin, la
  re-verificación cruzada de receipts es posible y recomendable (muestreo).
- Si B no tiene el pin de la sesión, no puede ofertar (el Offer lleva el
  pin; el eco incorrecto rompe el invariante 4 y la sesión aborta).
- Versiones de pin (`pins/`, `rebuild-pin.sh`) siguen la regla v1: sin
  sha256 completo medido NO es pin (regla 4 del proyecto) — B declara el
  sha256 EXACTO que ejecuta.

---

## §7. Receipts de trabajo del comité de B

- El trabajo desviado produce **receipts v1 idénticos en formato** (193 B,
  cuerpo 129 B + Ed25519, reglas de cadena y verificación cruzada de
  `receipt.rs`): el comité HotStuff de B los firma igual que si la sesión
  fuera local. Esto es lo que hace que "muchos Tiny Verified que se hablan"
  sea literal: el trabajo de B es un trabajo v1 verificable.
- El `receipts_chain_digest` del anchor = `blake3(concat(receipt_i))` en
  orden de cadena sobre los 193 B completos de cada receipt. AC recalcula
  este digest del bundle y lo compara con el campo del anchor (§13, ejemplo
  verificado: 2 receipts → digest `667ae7ab…ec6bb`).
- El comité de B aplica sus propias condiciones de determinismo (B2:
  threads=1, greedy, seed fija) declaradas en su contrato de determinismo
  (§16). A puede rechazar contratos que no acepta (política configurable).
- La compensación CU que A paga se declara en el anchor (`cu_used_total`,
  suma de `cu_used` de la cadena) y se liquida en §10.

---

## §8. Fallos, abortos y prueba de deuda

Tabla completa de fallos (la contrapartida del §4):

| Fallo | Estado resultante | Pago | Registro |
|---|---|---|---|
| B no responde a Query/Request | abortado | 0 | nada público |
| B oferta y A no acepta | abortado (t_accept) | 0 | nada público |
| **B acepta y no entrega** (sin bundle a t_execute) | Aborted | **0 — A no paga** | A registra fallo de reputación de B; opcionalmente `CLUSTER_DEAD` si es caída (§15) |
| B entrega bundle INVÁLIDO (firma/digest/pin no verifican) | Aborted | 0 | A conserva el bundle como evidencia de mal comportamiento |
| **A recibe bundle válido y no firma Settle** (t_settle) | DebtClaim | deuda ABIERTA | **B publica al directorio: HandoffOffer + HandoffAccept + bundle + anchor**; cualquier AC verifica offline y acredita la deuda |
| A y B coluden para fingir trabajo | — | — | si no hay receipts reales de B, la cadena no verifica — receipts inexistentes o falsos exigen la firma del comité de B, imposible sin sus claves; ver docs/HANDOFF_SECURITY.md §1 |

**Prueba de deuda (protocolo exacto)**: B publica al directorio el tuple
`{offer, accept, bundle, anchor}`. El AC verifica: (1) offer y accept
firmados por A y B con eco de digests cruzado; (2) bundle: cadenas
prev_hash/in_root y firmas de receipts del comité de B; (3) anchor: firma
de B, digests = bundle, `cu_used_total` = suma de receipts. Si todo
verifica, la deuda está probada sin acceso a A ni B. La sanción
(reputación hoy, CU en v2) la aplica el directorio por política pública.

---

## §9. Verificación offline (AC)

Criterio del esqueleto: **un verificador con las claves públicas de A y B
valida offline, sin pertenecer a ningún cluster.** Artefactos mínimos:

```
anchor (256 B) + offer + accept + bundle (receipts 193 B) + pubkeys de A y B
```

Verificaciones del AC, en orden:
1. anchor: magic, versión conocida (§14), reserved=0, firma de B sobre el
   cuerpo (§13 — verificado en sandbox: firma verifica SOLO con pubkey).
2. `model_pin` del anchor == pin de las ofertas == pin de la sesión (§6).
3. bundle: cada receipt decodifica a 193 B; primer prev_hash cero;
   `receipt[i+1].prev_hash = blake3(receipt[i])`;
   `receipt[i+1].in_root = receipt[i].out_root`; firmas del comité de B.
4. `blake3(concat(receipts)) == anchor.receipts_chain_digest`;
   `Σ cu_used == anchor.cu_used_total`;
   `receipts_count == longitud de la cadena`.
5. offer/accept: firmas cruzadas con eco de digests; `handoff_request_digest`
   del offer == digest del request firmado por A.
6. `determinism_contract_hash` del anchor ∈ política de A para esa sesión
   (§16) — decisión de A, no del AC; el AC la AUDITA, no la decide.
7. ts_logical monótono dentro de la cadena (reloj lógico ADR-014).

El ejemplo §13 implementa los pasos 1-4 y el rechazo de alteraciones
(ANCHOR_EXAMPLE_PASS 9/9); los pasos 5-7 son parte de la implementación
(B-7) y su verificación offline está especificada aquí.

---

## §10. Settle y compensación CU

- v1.5 NO tiene CU global. La compensación es LOCAL al cluster A: el
  `HandoffSettle` acredita en el CU de A la contrapartida de
  `cu_used_total` (las CU que A habría consumido ejecutando local, o el
  precio acordado en HandoffOffer — política del operador de A).
- El comprobante es el anchor en el ledger de A: auditoría posterior =
  re-verificación del bundle contra el anchor (AC puede hacerlo en
  cualquier momento).
- B contabiliza el trabajo en SU ledger (receipts) y su reputación en el
  directorio. En v2, la CU global tomará los anchors como fuente de
  liquidación cross-cluster (fuera de scope aquí, registrado en ADR-018).
- El settle es idempotente por `handoff_id`: reenvíos no duplican crédito.

---

## §11. Reputación y política de desvío

Métricas por cluster mantenidas por el directorio (§15), alimentadas por
los resultados de verificación (no por autodenuncia):
`handoffs_total`, `bundles_validos`, `bundles_invalidos`, `deuda_abierta`,
`deadlines_incumplidos`, `determinism_contract_hash` vigente.

**Política de desvío de A (defaults)** — cuándo NO desviar:
1. carga local < 80%: ejecutar local (local-first; el desvío es para
   saturación, no para latencia);
2. coste esperado del handoff (§SCALING: ~7 mensajes, ~10 KB, RTT entre
   clusters) ≥ coste estimado de ejecutar local: ejecutar local;
3. `determinism_contract_hash` de B no está en la lista aceptada por la
   política de A para esa sesión;
4. pin de B ≠ pin de la sesión;
5. reputación de B bajo umbral (p. ej. >1% de bundles inválidos o deuda
   abierta sin resolver);
6. sin oferta viva a t_offer: local.

La política es CONFIGURABLE por operador; los defaults viven en el
descriptor del contrato de determinismo/capacidad (§16) y se documentan en
docs/SCALING_LIMITS.md (columna federada).

---

## §12. Compatibilidad con v1 (regla de oro)

1. **Un nodo v1 se une a un cluster v1.5 sin cambiar su código**: el nodo
   v1 ve al cluster como lo ve hoy (DHT + HotStuff + comité locales). El
   "cluster v1.5" ES un despliegue v1 completo con roles adicionales
   (gateway de handoff) activados por CONFIGURACIÓN, no por bifurcación.
2. **El gateway (super-peer) del cluster actúa de proxy** de handoff: los
   nodos hoja no hablan el protocolo de handoff; el gateway lo habla por
   ellos y el trabajo desviado produce receipts v1 normales dentro del
   cluster ejecutor.
3. **Un cluster v1.5 acepta sesiones de otro cluster y las ejecuta como
   sesiones v1**: ninguna pieza del motor cambia para ejecutar trabajo
   desviado (misma cadena de receipts, mismo códec, mismas reglas).
4. **Regla de migración (ADR-018)**: v1.5 no puede romper receipts
   (ADR-014), los contratos de determinismo (ADR-015) ni el paquete
   canónico (D-44). La verificación intra-máquina sigue siendo la garantía
   de cada cluster.
5. Un nodo v1 NO afirma escalar nada: escala el CONJUNTO (clusters que se
   hablan), y solo hasta donde los números de docs/SCALING_LIMITS.md lo
   sostengan.

---

## §13. HUECO 1 — Layout binario del HandoffAnchor (byte a byte)

Convención: **el mismo códec de receipts de ADR-014** (`receipt.rs`) —
offsets fijos, little-endian, cuerpo sin prefijos de longitud + firma
Ed25519 (64 B) al final. NO se inventa un códec nuevo.

**Cuerpo (192 B):**

| Offset | Bytes | Campo | Tipo / regla |
|---|---|---|---|
| 0..4 | 4 | `magic` | ASCII `MHAN` (4d 48 41 4e) |
| 4..6 | 2 | `contract_version` | u16 LE; 1 = HANDOFF_CONTRACT_v1 (§14) |
| 6..8 | 2 | `flags` | u16 LE; bit 0 = inter_cluster (siempre 1 en v1.5); resto RESERVADOS = 0 |
| 8..16 | 8 | `session_id` | u64 LE — sesión de A que motiva el desvío |
| 16..24 | 8 | `handoff_id` | u64 LE — id del handoff (único por par A-B) |
| 24..32 | 8 | `cluster_a_id` | u64 LE |
| 32..40 | 8 | `cluster_b_id` | u64 LE |
| 40..72 | 32 | `handoff_request_digest` | BLAKE3-256 del cuerpo canónico del HandoffRequest firmado por A (invariante 3 de §3) |
| 72..104 | 32 | `model_pin` | sha256-256 del GGUF; bit a bit == pin de la sesión (§6) |
| 104..136 | 32 | `determinism_contract_hash` | BLAKE3-256 del descriptor canónico del contrato de determinismo de B (§16, HUECO 4) |
| 136..168 | 32 | `receipts_chain_digest` | BLAKE3-256 de `concat(receipt_i)` (193 B cada uno, orden de cadena — §7) |
| 168..176 | 8 | `receipts_count` | u64 LE — nº de receipts cubiertos |
| 176..180 | 4 | `cu_used_total` | u32 LE — Σ `cu_used` de la cadena (liquidación §10) |
| 180..184 | 4 | `reserved` | u32 LE — DEBE ser 0; ≠0 → decodificador rechaza |
| 184..192 | 8 | `ts_logical` | u64 LE — reloj LÓGICO (SimClock ticks; ADR-014 regla 3: tiempo de pared PROHIBIDO en cuerpos firmados) |

**Firma**: Ed25519 (64 B) sobre los 192 B del cuerpo, con la **clave de
cluster de B**. Total: 192 + 64 = **256 B**.
**anchor_id** = `blake3(anchor completo de 256 B)` — el identificador que
viaja en HandoffSettle y en el ledger de A.

### Ejemplo VERIFICADO (ANCHOR_EXAMPLE_PASS 9/9)

Generado y verificado por `scripts/handoff_anchor_example.py` (determinista;
claves de prueba fijas; `evidence/T1-handoff-contract.log`). Cadena de 2
receipts del comité de B (códec 193 B espejo de `receipt.rs`, reglas
prev_hash/in_root verificadas sobre los bytes); pin real de producción tiny.

```
pub(cluster B)            = d04ab232742bb4ab3a1368bd4615e4e6d0224ab71a016baf8520a332c9778737
handoff_request_digest    = 21a5aacf01a6dd00395e4e81ac44dafe358830520a72259f6488c1be42d79c5d
model_pin (tiny, real)    = 9ee36184e616dfc76df4f5dd66f908dbde6979524ae36e6cefb67f532f798cb8
determinism_contract_hash = c33f77fbea73389c93df4648e9ef118100c7bda9059863863da37302258989a8
receipts_chain_digest     = 667ae7ab55d492362234183fff50e64cb101dc709f300e55794c25fdc06ec6bb
receipts_count=2  cu_used_total=500  reserved=0  ts_logical=1250
anchor_id = blake3(anchor) = 07dfa0c035b9cd4985a063fbc3b33287dcbaf4a1e39f9e605f2c2d401fee8ed0

anchor hex (256 B):
0000  4d48414e01000100591b0000000000002a000000000000006500000000000000
0020  ca0000000000000021a5aacf01a6dd00395e4e81ac44dafe358830520a72259f
0040  6488c1be42d79c5d9ee36184e616dfc76df4f5dd66f908dbde6979524ae36e6c
0060  efb67f532f798cb8c33f77fbea73389c93df4648e9ef118100c7bda905986386
0080  3da37302258989a8667ae7ab55d492362234183fff50e64cb101dc709f300e55
00a0  794c25fdc06ec6bb0200000000000000f401000000000000e204000000000000
00c0  f41ed3d300d169784a38c641f43706f047991e83f3f520dc120ab2863793ae88
00e0  1fbe5ffa2e58ac4737d2a916f69c51aad1ee59c0999d012376902b9f33fd220e
```

**Criterio del hueco — CUMPLIDO y verificado**: el script decodifica los
256 B campo a campo, recalcula `receipts_chain_digest` del bundle y
verifica la firma de B **SOLO con la clave pública** (sin acceso a B):
4/4 checks de §9.1-4 + 3/3 rechazos (cu_used_total alterado → firma
inválida; reserved≠0 → decodificador rechaza; model_pin trocado → firma
inválida). El códec Rust normativo (`ReceiptAnchor::encode/decode` en
moev-core, misma convención de `receipt.rs`) viaja con la implementación
de B-7; este script de referencia queda en el árbol como oráculo del
layout.

---

## §14. HUECO 2 — Versionado del contrato

**HANDOFF_CONTRACT_v1** es esta versión (`contract_version = 1`).

Reglas de migración:
1. **Campo nuevo OPCIONAL con default**: sigue siendo v1. Un v1 que no lo
   entiende aplica el default y procesa el objeto. (En el anchor v1 la
   única zona de extensión son los bits altos de `flags` (los bits no
   definidos se tratan como 0 y NO invalidan el objeto); un campo nuevo
   y obligatorio exige pasar a `contract_version=2` con su propia sección
   de layout: por
   eso la zona de extensión de v1 es `flags` 6..8 — los bits no definidos
   DEBEN tratarse como 0 y NO invalidar el objeto.)
2. **Campo nuevo OBLIGATORIO** (sin el cual el objeto no se interpreta):
   es **v2** — nueva versión de contrato, nueva tabla §13, publicada como
   HANDOFF_CONTRACT_v2 con su propio ejemplo verificado.
3. **Rechazo limpio de versiones**: un cluster rechaza ofertas/anchors con
   versiones que no entiende con un mensaje de rechazo explícito y SIN
   romper la sesión: fallback a ejecución local (A) o a otro cluster
   (siguiente CapacityOffer). El rechazo no es error fatal de sesión.
4. **Coherencia con el paquete canónico**: una nueva versión de contrato
   (v2) entra al árbol como documento nuevo (`HANDOFF_CONTRACT_v2.md`) +
   nuevo ejemplo verificado + entrada en LEDGER; NUNCA sobrescribiendo
   esta v1 (historial preservado; regla de migración de ADR-018: receipts,
   determinismo y paquete intactos).
5. Los mensajes (§3) llevan `contract_version`; la pareja (A,B) negocia
   siempre AL MENOS una versión común: si no hay común, no hay handoff
   (local-first, §11).

**Criterio del hueco — CUMPLIDO**: reglas escritas y coherentes con el
paquete canónico (extensión por documentos nuevos, no mutación).

---

## §15. HUECO 3 — Directorio de clusters

El esqueleto dejó el directorio como "fuera de este contrato"; sin él el
handoff no es implementable (A no sabe a quién preguntar). Este hueco lo
incorpora como ACTOR con contrato mínimo (mensajes y reglas), sin
implementación (B-7). **Nada de DHT interna del directorio**: el directorio
es un servicio replicado simple, no una red P2P propia.

Mensajes (todos firmados con la clave de cluster; el directorio replica y
sirve, no decide):

| Mensaje | Emisor → Receptor | Contenido | Efecto |
|---|---|---|---|
| `CLUSTER_REGISTER` | cluster → directorio | cluster_id, pubkey, endpoint, model_pins disponibles, determinism_contract_hash, **PoW de cluster** (ver abajo), lease | alta del cluster; expira a lease vencido |
| `CAPACITY_PUBLISH` | cluster → directorio | cluster_id, carga actual (0-100), cu_disponibles, flags de aceptación de handoff | la capacidad agregada que A consulta con CapacityQuery |
| `CLUSTER_DEREGISTER` | cluster → directorio | cluster_id + firma | baja limpia; handoffs abiertos se abortan con §8 |
| `CLUSTER_DEAD` | witness (A u otro cluster) → directorio | cluster_id, evidencia (timeouts medidos, ≥K testigos) | marca el cluster caído; se retira de las respuestas de capacidad hasta `CLUSTER_REGISTER` fresco |

**Registro — PoW de cluster**: el registro exige una prueba de trabajo
(puzzle: `blake3(pubkey || cluster_id || nonce)` con N bits cero iniciales;
default N=16 en el descriptor §16) o un voucher de un cluster existente
(camino de arranque). El PoW limita Sybil de clusters (crear 100 clusters
falsos cuesta 100 × 2¹⁶ hashes por registro RENOVADO — el lease obliga a
renovar, no a pagar una vez). Detalle de economía: docs/HANDOFF_SECURITY.md §5.

**Capacidad agregada**: el directorio publica por cluster (no global):
carga, CU disponibles, pin, contrato de determinismo. CapacityQuery de A
recibe el conjunto; A elige (§11). El directorio NO calcula ni recomienda:
sirve datos firmados por los propios clusters.

**Detección de caído**: lease con heartbeat (CAPACITY_PUBLISH periódico,
default 30 s). Sin heartbeat ×3 → el directorio marca `stale`; K=2
`CLUSTER_DEAD` de testigos distintos → `dead` y retirada de la lista.
Un cluster `dead` que reaparece hace `CLUSTER_REGISTER` de nuevo (con PoW
fresco si su lease venció).

**Diversidad y disponibilidad del directorio (iter-27 T1, §SCALING_SECURITY)**:
- **Cap por ASN**: ninguna ASN (proveedor/autonomía de red) puede aportar
  más del **20% de las réplicas de bootstrap ni del 20% de los clusters
  registrados** a cada escala — el eclipse de red exige diversidad de
  ASN, no solo de nodos. El directorio aplica el cap en `CLUSTER_REGISTER`
  (rechazo con código `ASN_CAP`) y en la selección de réplicas de bootstrap.
- **Directorio replicado**: a N≥1.000 el directorio corre con **3
  instancias** (quórum 2/3 para lecturas y bajas); a N≥10.000, con
  réplicas por región. Un directorio caído DEGRADA (los clusters siguen
  operando con la última lista) pero no ROMPE: el consenso y el trabajo
  nunca dependen del directorio (§4: no es fuente de verdad de trabajo).

**Criterio del hueco — CUMPLIDO**: el directorio queda en el contrato como
actor con mensajes definidos (registro, capacidad, baja, caída).

---

## §16. HUECO 4 — Contrato de determinismo por cluster

ADR-014/015 definen el determinismo INTRA-máquina de v1. Falta declararlo
como propiedad PÚBLICA de cada cluster para que A pueda decidir si acepta
el trabajo de B. El mecanismo:

1. Cada cluster publica su **determinism contract** — descriptor canónico
   UTF-8 de líneas `clave=valor` ordenadas (sin espacios ni comentarios):

```
contract=determinism_contract_v1
intra_machine_bitwise=yes
cross_arch_bitwise=no
engine=llama.cpp-7de1119+qwen2.5-0.5b-q2_k
exec_conditions=threads=1;greedy;seed_fixed
receipt_codec=moev-receipt-193-v1
```

2. `determinism_contract_hash = blake3(descriptor UTF-8)` — 32 B que
   viajan en CapacityOffer, en el anchor (offset 104..136) y en el
   registro del directorio. El descriptor es AUDITORÍA pública: cualquiera
   recalcula el hash del descriptor y compara.
3. **Política de A, configurable**: A mantiene una lista (o reglas) de
   hashes aceptables por sesión/pin. Si el contrato de B no está aceptado,
   A no desvía (§11 regla 3). La política POR DEFECTO de A acepta el
   contrato intra-máquina de ADR-015 (`intra_machine_bitwise=yes`,
   `cross_arch_bitwise=no`) — que es el único VERIFICADO hoy (BIT_A_BIT_PASS
   ×2 medido en iter-22/23; el cross-arch de FFI es FAIL_STILL medido).
4. El hash NO sustituye a la verificación: el AC audita (a) que el hash del
   anchor corresponde al descriptor publicado por B y (b) que los receipts
   del bundle cumplen las condiciones declaradas (codec correcto,
   condiciones de ejecución documentadas). Lo que el contrato DECLARA y lo
   que los receipts DEMUESTRAN son cosas distintas; solo lo segundo es
   prueba.
5. Cambiar el contrato de determinismo (p. ej. nuevo pin de motor) es un
   evento público: nuevo descriptor → nuevo hash → CAPACITY_PUBLISH +
   re-verificación por muestreo de los pares.

**Criterio del hueco — CUMPLIDO**: el contrato de determinismo por cluster
está definido aquí y REFERENCIADO desde el anchor (campo
`determinism_contract_hash`, §13) y desde la política de A (§11).

---

## §17. Trazabilidad

- Escrito en iter-24 T1 (2026-12-12) como formalización del esqueleto
  aceptado; huecos 1-4 cerrados en §13-§16.
- Ejemplo binario verificado: `scripts/handoff_anchor_example.py` →
  ANCHOR_EXAMPLE_PASS 9/9 → `evidence/T1-handoff-contract.log`.
- Decisiones: ADR-017 (rangos de escala con v1.5 federada), ADR-018
  (v1.5 = federación por handoff; v1.5 clásica descartada).
- Números de escala y política de desvío: docs/SCALING_LIMITS.md.
- Seguridad del handoff (los 6 ataques y mitigaciones):
  docs/HANDOFF_SECURITY.md.
- Implementación pendiente: BLOQUEOS_EXTERNOS.md B-7 (clusters reales).
- Referenciado desde: RELEASE_NOTES.md (Rangos de escala), DECISIONES.md
  (ADR-017, ADR-018), docs/SCALING_LIMITS.md, docs/HANDOFF_SECURITY.md.

### §8.1 Continuidad del servicio: ventana make-before-break (W = 2 s)

ADR-019 (iter-32: ISS-8b cerrado). El handoff NO corta el servicio: durante
la ventana `W` los clusters A y B sirven a la vez (make-before-break).

- `H = 7·RTT_inter + t_verif` (los 7 mensajes de §3 + verificación del
  anchor); con RTT de referencia 150 ms, `H ≈ 1,05 s`.
- `W_min = H + 3·RTT_inter ≈ 1,50 s` — las 3 fases HotStuff del takeover
  caben DENTRO del solape. `W = 2,00 s` fijada (igual al criterio de
  ruptura `HS_LAT_LIMIT_S`).
- **Precondiciones de apertura (validación previa, no negociable)**:
  1. `μ_A + μ_B ≥ λ` — condición de cero pérdidas (drift ≤ 0); si no se
     cumple, el handoff SE APLAZA.
  2. `W ≥ W_min`; si el RTT real no cabe, SE APLAZA (la ventana no se
     estira).
- Dedup idempotente `(epoch, seq)` en A y B (los duplicados del solape son
  inocuos); B sólo sirve `seq > ancla` tras verificar el anchor BLAKE3; A
  sigue sirviendo hasta el cierre de la ventana — la secuencia global
  queda sin hueco.
- Coste: `λ·W` rec-slots de doble servicio, pago ÚNICO por handoff.
  BBM (estado previo) perdía `λ·H` receipts por handoff (≈ 10.500 a
  λ = 10.000 rec/s); MBB pierde 0 — verificado en el motor:
  `crates/moev-core/src/rotation/mbb.rs` +
  `crates/moev-core/tests/rotation_iss8b_mbb.rs` (criterios a-d, 200/200).

---

## §9. Verificación offline (AC)

Criterio del esqueleto: **un verificador con las claves públicas de A y B
valida offline, sin pertenecer a ningún cluster.** Artefactos mínimos:

```
anchor (256 B) + offer + accept + bundle (receipts 193 B) + pubkeys de A y B
```

Verificaciones del AC, en orden:
1. anchor: magic, versión conocida (§14), reserved=0, firma de B sobre el
   cuerpo (§13 — verificado en sandbox: firma verifica SOLO con pubkey).
2. `model_pin` del anchor == pin de las ofertas == pin de la sesión (§6).
3. bundle: cada receipt decodifica a 193 B; primer prev_hash cero;
   `receipt[i+1].prev_hash = blake3(receipt[i])`;
   `receipt[i+1].in_root = receipt[i].out_root`; firmas del comité de B.
4. `blake3(concat(receipts)) == anchor.receipts_chain_digest`;
   `Σ cu_used == anchor.cu_used_total`;
   `receipts_count == longitud de la cadena`.
5. offer/accept: firmas cruzadas con eco de digests; `handoff_request_digest`
   del offer == digest del request firmado por A.
6. `determinism_contract_hash` del anchor ∈ política de A para esa sesión
   (§16) — decisión de A, no del AC; el AC la AUDITA, no la decide.
7. ts_logical monótono dentro de la cadena (reloj lógico ADR-014).

El ejemplo §13 implementa los pasos 1-4 y el rechazo de alteraciones
(ANCHOR_EXAMPLE_PASS 9/9); los pasos 5-7 son parte de la implementación
(B-7) y su verificación offline está especificada aquí.

---

## §10. Settle y compensación CU

- v1.5 NO tiene CU global. La compensación es LOCAL al cluster A: el
  `HandoffSettle` acredita en el CU de A la contrapartida de
  `cu_used_total` (las CU que A habría consumido ejecutando local, o el
  precio acordado en HandoffOffer — política del operador de A).
- El comprobante es el anchor en el ledger de A: auditoría posterior =
  re-verificación del bundle contra el anchor (AC puede hacerlo en
  cualquier momento).
- B contabiliza el trabajo en SU ledger (receipts) y su reputación en el
  directorio. En v2, la CU global tomará los anchors como fuente de
  liquidación cross-cluster (fuera de scope aquí, registrado en ADR-018).
- El settle es idempotente por `handoff_id`: reenvíos no duplican crédito.

---

## §11. Reputación y política de desvío

Métricas por cluster mantenidas por el directorio (§15), alimentadas por
los resultados de verificación (no por autodenuncia):
`handoffs_total`, `bundles_validos`, `bundles_invalidos`, `deuda_abierta`,
`deadlines_incumplidos`, `determinism_contract_hash` vigente.

**Política de desvío de A (defaults)** — cuándo NO desviar:
1. carga local < 80%: ejecutar local (local-first; el desvío es para
   saturación, no para latencia);
2. coste esperado del handoff (§SCALING: ~7 mensajes, ~10 KB, RTT entre
   clusters) ≥ coste estimado de ejecutar local: ejecutar local;
3. `determinism_contract_hash` de B no está en la lista aceptada por la
   política de A para esa sesión;
4. pin de B ≠ pin de la sesión;
5. reputación de B bajo umbral (p. ej. >1% de bundles inválidos o deuda
   abierta sin resolver);
6. sin oferta viva a t_offer: local.

La política es CONFIGURABLE por operador; los defaults viven en el
descriptor del contrato de determinismo/capacidad (§16) y se documentan en
docs/SCALING_LIMITS.md (columna federada).

---

## §12. Compatibilidad con v1 (regla de oro)

1. **Un nodo v1 se une a un cluster v1.5 sin cambiar su código**: el nodo
   v1 ve al cluster como lo ve hoy (DHT + HotStuff + comité locales). El
   "cluster v1.5" ES un despliegue v1 completo con roles adicionales
   (gateway de handoff) activados por CONFIGURACIÓN, no por bifurcación.
2. **El gateway (super-peer) del cluster actúa de proxy** de handoff: los
   nodos hoja no hablan el protocolo de handoff; el gateway lo habla por
   ellos y el trabajo desviado produce receipts v1 normales dentro del
   cluster ejecutor.
3. **Un cluster v1.5 acepta sesiones de otro cluster y las ejecuta como
   sesiones v1**: ninguna pieza del motor cambia para ejecutar trabajo
   desviado (misma cadena de receipts, mismo códec, mismas reglas).
4. **Regla de migración (ADR-018)**: v1.5 no puede romper receipts
   (ADR-014), los contratos de determinismo (ADR-015) ni el paquete
   canónico (D-44). La verificación intra-máquina sigue siendo la garantía
   de cada cluster.
5. Un nodo v1 NO afirma escalar nada: escala el CONJUNTO (clusters que se
   hablan), y solo hasta donde los números de docs/SCALING_LIMITS.md lo
   sostengan.

---

## §13. HUECO 1 — Layout binario del HandoffAnchor (byte a byte)

Convención: **el mismo códec de receipts de ADR-014** (`receipt.rs`) —
offsets fijos, little-endian, cuerpo sin prefijos de longitud + firma
Ed25519 (64 B) al final. NO se inventa un códec nuevo.

**Cuerpo (192 B):**

| Offset | Bytes | Campo | Tipo / regla |
|---|---|---|---|
| 0..4 | 4 | `magic` | ASCII `MHAN` (4d 48 41 4e) |
| 4..6 | 2 | `contract_version` | u16 LE; 1 = HANDOFF_CONTRACT_v1 (§14) |
| 6..8 | 2 | `flags` | u16 LE; bit 0 = inter_cluster (siempre 1 en v1.5); resto RESERVADOS = 0 |
| 8..16 | 8 | `session_id` | u64 LE — sesión de A que motiva el desvío |
| 16..24 | 8 | `handoff_id` | u64 LE — id del handoff (único por par A-B) |
| 24..32 | 8 | `cluster_a_id` | u64 LE |
| 32..40 | 8 | `cluster_b_id` | u64 LE |
| 40..72 | 32 | `handoff_request_digest` | BLAKE3-256 del cuerpo canónico del HandoffRequest firmado por A (invariante 3 de §3) |
| 72..104 | 32 | `model_pin` | sha256-256 del GGUF; bit a bit == pin de la sesión (§6) |
| 104..136 | 32 | `determinism_contract_hash` | BLAKE3-256 del descriptor canónico del contrato de determinismo de B (§16, HUECO 4) |
| 136..168 | 32 | `receipts_chain_digest` | BLAKE3-256 de `concat(receipt_i)` (193 B cada uno, orden de cadena — §7) |
| 168..176 | 8 | `receipts_count` | u64 LE — nº de receipts cubiertos |
| 176..180 | 4 | `cu_used_total` | u32 LE — Σ `cu_used` de la cadena (liquidación §10) |
| 180..184 | 4 | `reserved` | u32 LE — DEBE ser 0; ≠0 → decodificador rechaza |
| 184..192 | 8 | `ts_logical` | u64 LE — reloj LÓGICO (SimClock ticks; ADR-014 regla 3: tiempo de pared PROHIBIDO en cuerpos firmados) |

**Firma**: Ed25519 (64 B) sobre los 192 B del cuerpo, con la **clave de
cluster de B**. Total: 192 + 64 = **256 B**.
**anchor_id** = `blake3(anchor completo de 256 B)` — el identificador que
viaja en HandoffSettle y en el ledger de A.

### Ejemplo VERIFICADO (ANCHOR_EXAMPLE_PASS 9/9)

Generado y verificado por `scripts/handoff_anchor_example.py` (determinista;
claves de prueba fijas; `evidence/T1-handoff-contract.log`). Cadena de 2
receipts del comité de B (códec 193 B espejo de `receipt.rs`, reglas
prev_hash/in_root verificadas sobre los bytes); pin real de producción tiny.

```
pub(cluster B)            = d04ab232742bb4ab3a1368bd4615e4e6d0224ab71a016baf8520a332c9778737
handoff_request_digest    = 21a5aacf01a6dd00395e4e81ac44dafe358830520a72259f6488c1be42d79c5d
model_pin (tiny, real)    = 9ee36184e616dfc76df4f5dd66f908dbde6979524ae36e6cefb67f532f798cb8
determinism_contract_hash = c33f77fbea73389c93df4648e9ef118100c7bda9059863863da37302258989a8
receipts_chain_digest     = 667ae7ab55d492362234183fff50e64cb101dc709f300e55794c25fdc06ec6bb
receipts_count=2  cu_used_total=500  reserved=0  ts_logical=1250
anchor_id = blake3(anchor) = 07dfa0c035b9cd4985a063fbc3b33287dcbaf4a1e39f9e605f2c2d401fee8ed0

anchor hex (256 B):
0000  4d48414e01000100591b0000000000002a000000000000006500000000000000
0020  ca0000000000000021a5aacf01a6dd00395e4e81ac44dafe358830520a72259f
0040  6488c1be42d79c5d9ee36184e616dfc76df4f5dd66f908dbde6979524ae36e6c
0060  efb67f532f798cb8c33f77fbea73389c93df4648e9ef118100c7bda905986386
0080  3da37302258989a8667ae7ab55d492362234183fff50e64cb101dc709f300e55
00a0  794c25fdc06ec6bb0200000000000000f401000000000000e204000000000000
00c0  f41ed3d300d169784a38c641f43706f047991e83f3f520dc120ab2863793ae88
00e0  1fbe5ffa2e58ac4737d2a916f69c51aad1ee59c0999d012376902b9f33fd220e
```

**Criterio del hueco — CUMPLIDO y verificado**: el script decodifica los
256 B campo a campo, recalcula `receipts_chain_digest` del bundle y
verifica la firma de B **SOLO con la clave pública** (sin acceso a B):
4/4 checks de §9.1-4 + 3/3 rechazos (cu_used_total alterado → firma
inválida; reserved≠0 → decodificador rechaza; model_pin trocado → firma
inválida). El códec Rust normativo (`ReceiptAnchor::encode/decode` en
moev-core, misma convención de `receipt.rs`) viaja con la implementación
de B-7; este script de referencia queda en el árbol como oráculo del
layout.

---

## §14. HUECO 2 — Versionado del contrato

**HANDOFF_CONTRACT_v1** es esta versión (`contract_version = 1`).

Reglas de migración:
1. **Campo nuevo OPCIONAL con default**: sigue siendo v1. Un v1 que no lo
   entiende aplica el default y procesa el objeto. (En el anchor v1 la
   única zona de extensión son los bits altos de `flags` (los bits no
   definidos se tratan como 0 y NO invalidan el objeto); un campo nuevo
   y obligatorio exige pasar a `contract_version=2` con su propia sección
   de layout: por
   eso la zona de extensión de v1 es `flags` 6..8 — los bits no definidos
   DEBEN tratarse como 0 y NO invalidar el objeto.)
2. **Campo nuevo OBLIGATORIO** (sin el cual el objeto no se interpreta):
   es **v2** — nueva versión de contrato, nueva tabla §13, publicada como
   HANDOFF_CONTRACT_v2 con su propio ejemplo verificado.
3. **Rechazo limpio de versiones**: un cluster rechaza ofertas/anchors con
   versiones que no entiende con un mensaje de rechazo explícito y SIN
   romper la sesión: fallback a ejecución local (A) o a otro cluster
   (siguiente CapacityOffer). El rechazo no es error fatal de sesión.
4. **Coherencia con el paquete canónico**: una nueva versión de contrato
   (v2) entra al árbol como documento nuevo (`HANDOFF_CONTRACT_v2.md`) +
   nuevo ejemplo verificado + entrada en LEDGER; NUNCA sobrescribiendo
   esta v1 (historial preservado; regla de migración de ADR-018: receipts,
   determinismo y paquete intactos).
5. Los mensajes (§3) llevan `contract_version`; la pareja (A,B) negocia
   siempre AL MENOS una versión común: si no hay común, no hay handoff
   (local-first, §11).

**Criterio del hueco — CUMPLIDO**: reglas escritas y coherentes con el
paquete canónico (extensión por documentos nuevos, no mutación).

---

## §15. HUECO 3 — Directorio de clusters

El esqueleto dejó el directorio como "fuera de este contrato"; sin él el
handoff no es implementable (A no sabe a quién preguntar). Este hueco lo
incorpora como ACTOR con contrato mínimo (mensajes y reglas), sin
implementación (B-7). **Nada de DHT interna del directorio**: el directorio
es un servicio replicado simple, no una red P2P propia.

Mensajes (todos firmados con la clave de cluster; el directorio replica y
sirve, no decide):

| Mensaje | Emisor → Receptor | Contenido | Efecto |
|---|---|---|---|
| `CLUSTER_REGISTER` | cluster → directorio | cluster_id, pubkey, endpoint, model_pins disponibles, determinism_contract_hash, **PoW de cluster** (ver abajo), lease | alta del cluster; expira a lease vencido |
| `CAPACITY_PUBLISH` | cluster → directorio | cluster_id, carga actual (0-100), cu_disponibles, flags de aceptación de handoff | la capacidad agregada que A consulta con CapacityQuery |
| `CLUSTER_DEREGISTER` | cluster → directorio | cluster_id + firma | baja limpia; handoffs abiertos se abortan con §8 |
| `CLUSTER_DEAD` | witness (A u otro cluster) → directorio | cluster_id, evidencia (timeouts medidos, ≥K testigos) | marca el cluster caído; se retira de las respuestas de capacidad hasta `CLUSTER_REGISTER` fresco |

**Registro — PoW de cluster**: el registro exige una prueba de trabajo
(puzzle: `blake3(pubkey || cluster_id || nonce)` con N bits cero iniciales;
default N=16 en el descriptor §16) o un voucher de un cluster existente
(camino de arranque). El PoW limita Sybil de clusters (crear 100 clusters
falsos cuesta 100 × 2¹⁶ hashes por registro RENOVADO — el lease obliga a
renovar, no a pagar una vez). Detalle de economía: docs/HANDOFF_SECURITY.md §5.

**Capacidad agregada**: el directorio publica por cluster (no global):
carga, CU disponibles, pin, contrato de determinismo. CapacityQuery de A
recibe el conjunto; A elige (§11). El directorio NO calcula ni recomienda:
sirve datos firmados por los propios clusters.

**Detección de caído**: lease con heartbeat (CAPACITY_PUBLISH periódico,
default 30 s). Sin heartbeat ×3 → el directorio marca `stale`; K=2
`CLUSTER_DEAD` de testigos distintos → `dead` y retirada de la lista.
Un cluster `dead` que reaparece hace `CLUSTER_REGISTER` de nuevo (con PoW
fresco si su lease venció).

**Diversidad y disponibilidad del directorio (iter-27 T1, §SCALING_SECURITY)**:
- **Cap por ASN**: ninguna ASN (proveedor/autonomía de red) puede aportar
  más del **20% de las réplicas de bootstrap ni del 20% de los clusters
  registrados** a cada escala — el eclipse de red exige diversidad de
  ASN, no solo de nodos. El directorio aplica el cap en `CLUSTER_REGISTER`
  (rechazo con código `ASN_CAP`) y en la selección de réplicas de bootstrap.
- **Directorio replicado**: a N≥1.000 el directorio corre con **3
  instancias** (quórum 2/3 para lecturas y bajas); a N≥10.000, con
  réplicas por región. Un directorio caído DEGRADA (los clusters siguen
  operando con la última lista) pero no ROMPE: el consenso y el trabajo
  nunca dependen del directorio (§4: no es fuente de verdad de trabajo).

**Criterio del hueco — CUMPLIDO**: el directorio queda en el contrato como
actor con mensajes definidos (registro, capacidad, baja, caída).

---

## §16. HUECO 4 — Contrato de determinismo por cluster

ADR-014/015 definen el determinismo INTRA-máquina de v1. Falta declararlo
como propiedad PÚBLICA de cada cluster para que A pueda decidir si acepta
el trabajo de B. El mecanismo:

1. Cada cluster publica su **determinism contract** — descriptor canónico
   UTF-8 de líneas `clave=valor` ordenadas (sin espacios ni comentarios):

```
contract=determinism_contract_v1
intra_machine_bitwise=yes
cross_arch_bitwise=no
engine=llama.cpp-7de1119+qwen2.5-0.5b-q2_k
exec_conditions=threads=1;greedy;seed_fixed
receipt_codec=moev-receipt-193-v1
```

2. `determinism_contract_hash = blake3(descriptor UTF-8)` — 32 B que
   viajan en CapacityOffer, en el anchor (offset 104..136) y en el
   registro del directorio. El descriptor es AUDITORÍA pública: cualquiera
   recalcula el hash del descriptor y compara.
3. **Política de A, configurable**: A mantiene una lista (o reglas) de
   hashes aceptables por sesión/pin. Si el contrato de B no está aceptado,
   A no desvía (§11 regla 3). La política POR DEFECTO de A acepta el
   contrato intra-máquina de ADR-015 (`intra_machine_bitwise=yes`,
   `cross_arch_bitwise=no`) — que es el único VERIFICADO hoy (BIT_A_BIT_PASS
   ×2 medido en iter-22/23; el cross-arch de FFI es FAIL_STILL medido).
4. El hash NO sustituye a la verificación: el AC audita (a) que el hash del
   anchor corresponde al descriptor publicado por B y (b) que los receipts
   del bundle cumplen las condiciones declaradas (codec correcto,
   condiciones de ejecución documentadas). Lo que el contrato DECLARA y lo
   que los receipts DEMUESTRAN son cosas distintas; solo lo segundo es
   prueba.
5. Cambiar el contrato de determinismo (p. ej. nuevo pin de motor) es un
   evento público: nuevo descriptor → nuevo hash → CAPACITY_PUBLISH +
   re-verificación por muestreo de los pares.

**Criterio del hueco — CUMPLIDO**: el contrato de determinismo por cluster
está definido aquí y REFERENCIADO desde el anchor (campo
`determinism_contract_hash`, §13) y desde la política de A (§11).

---

## §17. Trazabilidad

- Escrito en iter-24 T1 (2026-12-12) como formalización del esqueleto
  aceptado; huecos 1-4 cerrados en §13-§16.
- Ejemplo binario verificado: `scripts/handoff_anchor_example.py` →
  ANCHOR_EXAMPLE_PASS 9/9 → `evidence/T1-handoff-contract.log`.
- Decisiones: ADR-017 (rangos de escala con v1.5 federada), ADR-018
  (v1.5 = federación por handoff; v1.5 clásica descartada).
- Números de escala y política de desvío: docs/SCALING_LIMITS.md.
- Seguridad del handoff (los 6 ataques y mitigaciones):
  docs/HANDOFF_SECURITY.md.
- Implementación pendiente: BLOQUEOS_EXTERNOS.md B-7 (clusters reales).
- Referenciado desde: RELEASE_NOTES.md (Rangos de escala), DECISIONES.md
  (ADR-017, ADR-018), docs/SCALING_LIMITS.md, docs/HANDOFF_SECURITY.md.

> **Actualización iter-33 / iter-35 / iter-42 (reconciliación):**
> Los valores numéricos de arriba (`H ≈ 1,05 s`, `W_min ≈ 1,50 s`, `T_verif = 0`) corresponden al texto original recuperado de iter-32.
> En el motor vigente (`crates/moev-core/src/rotation/mbb.rs`):
> - `T_VERIF_REF_S = 0.01` s (cota superior medida en iter-33, no cero) → `H = 1,06 s`, `W_min = 1,51 s`, `W = 2,00 s` (margen 0,49 s).
> - Desde iter-35 (`MbbPlan::validate()`), además de `μ_A + μ_B ≥ λ` (solape), es **vinculante `μ_B ≥ λ`** (sostenimiento post-cierre, ley D1b).
> - Desde iter-37 (P0-5), `MbbHandoff::new` valida con `assert!` activo también en perfil `release`.
