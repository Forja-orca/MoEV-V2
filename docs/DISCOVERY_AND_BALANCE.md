# DISCOVERY_AND_BALANCE.md — descubrimiento y autobalanceo (iter-5, 2026-12-08)

**Estado de implementación:** el descubrimiento y el autobalanceo requieren
el plano P2P de Fase 2 (moev-dht, moev-net, moev-consensus — CONGELADOS por
el mandato de gobierno hasta T1–T4 verdes). Este documento es **normativo
de diseño**: fija los algoritmos, los criterios de aceptación (RF4/RF5) y
los puntos exactos donde los crates F2 existentes se conectan. Nada aquí
declara implementado lo que no lo está: los criterios se marcarán verdes
con logs cuando F2 se descongele.

## 1. Descubrimiento automático (RF4)

El operador no introduce IPs, puertos ni semillas: el motor descubre la
red solo. Al arrancar, el nodo contacta una lista de **bootstrap nodes**
incluida en el binario (no confiable, solo pista inicial) y, a partir de
ahí, usa **Kademlia DHT** — la misma familia de algoritmos que libp2p
(https://libp2p.io, docs de discovery-routing) — para encontrar pares por
distancia XOR: cada nodo se publica bajo claves que mezclan su identidad
Ed25519 con lo que OFRECE, y busca por proximidad XOR a esa clave. El
descubrimiento es **content-addressed**: un nodo busca "nodos que sirvan el
modelo X con el perfil Y", no "nodos cualesquiera" — esto evita que un
nodo lento entre en un pool de decode de baja latencia y que el pool se
degrade silenciosamente al crecer.

Además de DHT, el estado cambia (entradas, salidas, cambios de perfil) se
propaga por **gossip** con convergencia logarítmica O(log N): un nodo
nuevo tiene una vista razonable de la red en menos de 30 s (criterio RF4).
El crate `moev-dht` ya define el esqueleto de tabla de pares y el crate
`moev-net` el transporte (protobuf de control + QUIC con las constantes de
`quic_config.rs`); el trabajo F2 real es el requisito P2: endpoint que
transporta un mensaje de control entre dos procesos con test de
integración verde.

### Formación del pool mínimo

El motor no espera al operador: cuando encuentra al menos **K_min nodos
compatibles** (K_min se deriva de la ley de memoria del modelo y del RTT
medio — con el fixture TinyMoE del repo, K_min=4), forma un **pool mínimo**
y pasa a "listo para inferencia" en menos de 60 s desde el arranque
(criterio RF4). Sigue descubriendo hasta el **pool máximo**, el que
maximiza throughput sin degradar la latencia del comité de decode. La
selección es **por calidad de enlace** (mínimo RTT, máxima disponibilidad,
diversidad de proveedor y geografía para evitar correlación de fallos),
no por orden de llegada — patrón validado por Parallax (selección de
cadenas de pipeline por petición sobre una DHT de latencias en vivo) y por
mesh-llm (hash-based selection entre hosts del mismo modelo).

## 2. Autobalanceo (RF5)

### Balanceo interno (dentro del pool)

Cada nodo reporta al guardián **carga** (CPU/GPU ocupada, cola de tareas,
latencia media) y **capacidad** (perfil declarado + hardware medido). El
guardián asigna trabajo con **water-filling ponderado por latencia y
capacidad** (fase 2 de Parallax como referencia): subir de nivel el
trabajo hasta que el nodo con peor relación capacidad/carga se sature, y
no más allá. Si un nodo se satura, el guardián desvía trabajo a otro del
mismo perfil; si uno queda ocioso, recibe más. El resultado es throughput
agregado máximo sin cuellos de botella, con el criterio RF5: el throughput
no cae más del 10 % cuando un nodo del comité falla.

### Balanceo de entrada/salida (aportar vs. consumir)

El saldo de CU por nodo se ajusta en cada ronda con el mecanismo de
crédito del spec (§11): la medición la hace **quien asigna el trabajo**
(el guardián), no el nodo (auto-reporte no es medición — anti-fraude), y
el fraude se castiga con slashing. Si el nodo aporta más de lo que
consume, acumula CU (inferencia prioritaria o transferencia); si consume
más, entra en déficit y el guardián baja su prioridad de cola hasta
equilibrarse o hasta que el operador suba de perfil. El operador no ve
fórmulas: ve un **medidor de saldo** (`moev status`) y una recomendación.

### Entrada, salida y cuarentena de nodos

Si un nodo se cae, el guardián **reasigna su tramo** a otro compatible en
menos de 2 s (mismo criterio de view-change del diseño BFT §9). Un nodo
nuevo entra en **cuarentena de prefill** (off-path) durante sus primeros
minutos: ejecuta solo tramos de prefill, donde su latencia no afecta al
comité de decode, mientras se verifica su comportamiento — un nodo
bizantino o inestable jamás degrada sesiones activas. Solo tras la
cuarentena entra al comité de decode.

## 3. Puntos de conexión con los crates F2 (sin avanzar F2)

| Función de este diseño | Crate y punto de conexión |
|---|---|
| Transporte de mensajes de control | `moev-net` protobuf + `quic_config` (constantes ALPN/keep-alive) |
| Tabla Kademlia y publicación por contenido | `moev-dht` (esqueleto de tabla de pares) |
| View-change del comité / reasignación < 2 s | `moev-consensus` (BFT §9) |
| Medición de CU por el guardián | `moev-core::verify` receipts (evidencia auditable) |

## 4. Criterios de aceptación RF4/RF5 (estado honesto)

| Criterio | Estado |
|---|---|
| Pool mínimo < 60 s sin intervención | ⏳ [F2] — diseño fijado, sin medición |
| Selección por calidad de enlace | ⏳ [F2] |
| Water-filling ponderado | ⏳ [F2] |
| Reasignación de tramo < 2 s | ⏳ [F2] |
| Throughput −10 % máximo ante fallo | ⏳ [F2] — será medido en bench |
| Cuarentena de prefill | ⏳ [F2] |

## 5. Fuentes

- libp2p / Kademlia DHT: https://libp2p.io y https://docs.libp2p.io
  (conceptos de discovery y routing)
- Parallax (pipeline paralelo, selección por latencia en DHT):
  paper "Parallax: A Pipeline Approach..." (referencia de diseño del spec)
- mesh-llm (hash-based selection entre hosts del mismo modelo):
  repositorio público de referencia del spec
- Water-filling: técnica clásica de asignación de potencia/tasa (Cover &
  Thomas, *Elements of Information Theory*, cap. 6)
