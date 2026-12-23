# HANDOFF_SECURITY.md — seguridad del handoff inter-cluster (iter-24 T5)

Analiza los ataques CONCRETOS del desvío definido en docs/HANDOFF_CONTRACT.md
(HANDOFF_CONTRACT_v1). Para cada uno: escenario, detección, mitigación y el
riesgo residual que queda declarado (sin adornos: lo que NO está resuelto se
dice). El principio del contrato manda: nadie es confiado por honestidad,
todo actor es confiado por verificación; la deuda solo existe con bundle
verificado + Accept firmado (§4/§8 del contrato).

---

## Ataque 1 — Colusión A+B (trabajo fantasma)

**Escenario**: A finge haber desviado una sesión y B finge haberla ejecutado
(ambos cobran o justifican CU sin trabajo real).

**Detección**: las piezas del handoff son independientes y cruzadas:
- el HandoffRequest firmado por A queda en el ledger de A;
- el HandoffReceiptBundle firmado por B (receipts del comité de B en cadena
  con prev_hash/in_root, códec 193 B de ADR-014) queda en B y puede
  publicarse al directorio;
- el HandoffAnchor ata ambos: `handoff_request_digest` dentro del anchor
  (offset 40..72) y `receipts_chain_digest` (offset 136..168) recalculable
  del bundle.
Si no coinciden (receipts que no derivan de la sesión pedida, request sin
bundle, bundle sin request), el verificador AC detecta el fraude offline
(sin acceso a A ni a B). Fabricar receipts "ejecutados" exige firmar con
las claves del COMITÉ de B: la colusión tiene que comprometer el comité,
no solo a los operadores de A y B.

**Mitigación**: verificación cruzada como en §9 del contrato + muestreo:
el AC (o cualquier nodo) puede pedir el bundle de cualquier anchor
anclado y re-verificar. Un anchor sin bundle verificable NO acredita
trabajo.

**Residual**: si A y B coluden CON su comité completo comprometido, el
fraude es indistinguible de trabajo real para un tercero — es el mismo
límite de v1 (un comité malicioso de ≥⅓+1 firma basura y el consenso lo
propaga). La contención es reputación del DIRECTORIO (los clusters coludidos
quedan marcados por auditoría externa) y, en v2, la CU global. Declarado,
no resuelto.

## Ataque 2 — A bizantino que no paga (recepción sin Settle)

**Escenario**: A recibe un bundle válido, lo usa, y no firma HandoffSettle.

**Detección/protocolo**: la **prueba de deuda** del contrato (§8): B
publica al directorio el tuple {HandoffOffer, HandoffAccept, bundle,
anchor}; cualquier AC verifica las firmas cruzadas y el contenido offline.
Si verifica, la deuda está PROBADA sin acceso a A.

**Mitigación**: reputación de A en el directorio cae (los clusters dejan de
ofertarle: la política §11.5 de B rechaza pares con deuda abierta); el
escalado contractual es v2 (CU global liquidando contra anchors). El pago
real en v1.5 es reputacional + el derecho de B a negar servicio.

**Residual**: sin CU global no hay embargo de fondos — un A sin reputación
que rebote de identidad pierde su historial pero puede seguir operando con
nuevas claves SI pasa la admisión de nuevo (PoW de cluster 2¹⁶ + lease en
cada registro, no una vez). El coste de repetir el fraude no es cero
(PoW por registro renovado), pero tampoco prohibitivo para un actor
dedicado: declarado, mitigación real en v2.

## Ataque 3 — B bizantino que no entrega (aceptar y desaparecer)

**Escenario**: B acepta (HandoffAccept), consume la reserva y no entrega
bundle a t_execute.

**Detección**: timeout del contrato (§4): sin bundle a t_execute → estado
Aborted.

**Mitigación**: **A no paga — abortado sin deuda** (la deuda SOLO existe
con bundle verificado + Accept; sin bundle no hay deuda ni obligation de
pago). A registra el fallo en reputación y puede emitir CLUSTER_DEAD con
testigos si B desapareció (§15). La sesión de A cae a ejecución local
(local-first: el desvío es una optimización, no una dependencia).

**Residual**: A pierde el tiempo hasta t_execute. Mitigación operativa:
t_execute se negocia en Accept con margen ×1,5 sobre la duración local
estimada y A ejecuta local EN PARALELO si la sesión es crítica (política
del operador; el motor v1 ya ejecuta local por defecto). Coste doble solo
en el caso de desconfianza explícita.

## Ataque 4 — Directorio bizantino (anuncia clusters falsos)

**Escenario**: el directorio (o su operador) inyecta clusters falsos,
esconde clusters reales o publica capacidad inexistente para sesgar el
desvío.

**Detección**: el directorio NO firma trabajo: sirve registros firmados POR
LOS PROPIOS clusters (CLUSTER_REGISTER/CAPACITY_PUBLISH con firma de
cluster). Un cluster "falso" carece de receipts reales: la primera sesión
que se le desvíe aborta (ataque 3) y lo saca por reputación + CLUSTER_DEAD
de testigos. Esconder clusters reales es detectable: los clusters
consultan el directorio de otros espejos y comparan.

**Mitigación**: **directorio replicado** (≥3 espejos independientes,
consulta por mayoría), **auditoría pública** (todo registro es verificable
offline: firma + PoW + lease) y **PoW de cluster 2¹⁶** por registro
RENOVADO (el lease obliga a renovar; el Sybil de directorio paga por
identidad y por tiempo, no una vez). El CapacityQuery de A puede
direccionarse a clusters conocidos DIRECTAMENTE (fuera del directorio) —
el directorio optimiza, no gobierna.

**Residual**: un directorio mayoritario colluso puede negar servicio
(liveness) durante el tiempo que controle la mayoría de espejos — disponibilidad,
no integridad: no puede FABRICAR trabajo ni deuda (todo lo firmado lo firman
las claves de cluster/comité). Declarado.

## Ataque 5 — Sybil de clusters (10 clusters falsos de 1.000 nodos)

**Escenario**: crear N_clusters falsos para capturar desvíos, sesgar
reputación o aparentar capacidad de red.

**Coste vs nodo Sybil** (números de scripts/scaling_model.py): un NODO
Sybil con PoW 2⁴ cuesta 16 hashes (trivial: 0,0000032 s a 5M h/s); un
CLUSTER Sybil cuesta PoW 2¹⁶ = 65.536 hashes POR REGISTRO y su lease
obliga a renovar (asunción de lease 24 h → 65.536 hashes/día/cluster,
0,013 s/día) MÁS la prueba social del voucher o el PoW de arranque MÁS la
generación de actividad verosímil (sin receipts reales, sus "ejecuciones"
abortan: ataques 1/3). Crear 10 clusters falsos = 10 × 2¹⁶ por registro
renovado + operar 10 endpoints + sostener heartbeats CAPACITY_PUBLISH ×10
— el coste NO está en el hash sino en la CONTINUIDAD (lease, heartbeat,
reputación que solo el trabajo real genera).

**Mitigación**: PoW de cluster 2¹⁶ o voucher (contrato §15) + reputación
alimentada SOLO por resultados de verificación (no por autodenuncia) +
cap por ASN en el registro (10 clusters desde el mismo ASN/UID se ven).
**Residual**: Sybil de clusters es económicamente mediocre pero no
imposible para un actor paciente; el daño está acotado porque el desvío
es decisión de A (política §11) y la captura requiere que A ELIJA los
clusters falsos — con directorio replicado y reputación de trabajo real,
la elección sesgada es detectable. Declarado.

## Ataque 6 — Model pin spoofing (B miente el modelo)

**Escenario**: B declara ejecutar el pin `9ee36184…` (Qwen2.5-0.5B Q2_K)
pero ejecuta otro modelo (mejor/peor) para ganar o ahorrar CU.

**Detección**: el `model_pin` está DENTRO del anchor (offset 72..104) y en
CADA mensaje firmado (invariante 4 de §3 del contrato). A verifica el eco
del pin contra el pin de SU sesión antes de Accept; el AC verifica el pin
del anchor contra el de los mensajes. Pin distinto → rechazo inmediato.
Si B ejecuta OTRO modelo con el mismo pin declarado, los receipts que
produzca son verificables por re-ejecución del pin REAL (muestreo entre
nodos del mismo perfil — ADR-015): un comité honesto que re-ejecuta
descubre la divergencia (los out_root no cuadran con la ejecución local
del mismo pin).

**Mitigación**: eco de pin firmado en los 7 mensajes + pin en el anchor +
muestreo de re-verificación por perfil de hardware (**misma clase de
hardware/backend**: la garantía de `ADR-014`/`ADR-015` y `iter-57e` solo
produce igualdad bit a bit intra-clase, `CPU↔CPU` o `GPU_T4↔GPU_T4`; ver
enmienda en `DECISIONES.md` y `ADR-024 §5`).

**Residual**: la re-verificación es por MUESTREO, no exhaustiva (coste de
ejecutar todo dos veces), y **no aplica bit a bit entre clusters heterogéneos
`CPU↔GPU`** (`iter-57e`: `5/8` tokens iguales, `EXACT_RECEIPT=false` entre
CPU y `CUDA sm_75` sobre `OLMoE-1B Q4_K_M`). Un handoff `CPU↔GPU` requiere un
comité verificador de la misma clase de hardware que el ejecutor (o una futura
ADR de verificación con tolerancia sobre logits en `iter-58+`). La política
sube el muestreo para pares nuevos o de reputación baja. Declarado.

---

## Resumen de contención (qué cambia respecto a v1)

| Propiedad | v1 (un cluster) | v1.5 (federación) |
|---|---|---|
| Falsificación de trabajo | comité ≥⅓+1 malicioso | idéntico POR CLUSTER (el trabajo desviado es trabajo v1) |
| Retención de fondos | n/a (CU local) | sin embargo no hay fondos retenidos: deuda por reputación/prueba pública; CU real en v2 |
| Sybil | PoW 2⁴ por nodo (débil, declarado) | + PoW 2¹⁶ por cluster con lease + cap ASN |
| Confianza en terceros | ninguna | directorio replicado que no firma trabajo (solo sirve registros firmados) |
| Verificación | intra-máquina / misma clase (`ADR-015`, `ADR-024 §5`: no bit a bit `CPU↔GPU`) | idéntica por cluster homogéneo + verificación offline AC de anchors/bundles |

El principio no cambia con la escala: **sin verificación real no se paga,
no se acredita y no se escala**. Los límites declarados aquí (colusión con
comité comprometido, rebote de identidad sin CU global, muestreo no
exhaustivo) son deuda conocida con su dueño: v2 (B-8).
