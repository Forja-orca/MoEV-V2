# MoEV v1.1 — Especificación del Motor MoE Distribuida


> Extraída del documento de diseño auténtico (`upload/MoEV_Especificacion_Motor_MoE_Distribuida.docx`) en la iter-18 para que las citas de `SUPUESTOS.md`, `CHANGELOG.md` y `RIESGOS.md` apunten a un fichero real dentro del repo.


| D  I  S  T  R  I  B  U  T  E  D     M  O  E     I  N  F  E  R  E  N  C  E     E  N  G  I  N  E MoEV: motor de inferencia MoE distribuida en redes voluntarias Especificación de implementación: arquitectura, protocolo, verificación, crédito y presupuesto de latencia Diseño completo: entregables 1 a 8 con criterios de aceptación Red voluntaria objetivo: 100-1000 nodos de consumo (2-8 GB de VRAM) Versión 1.0 — 7 de diciembre de 2026  MoEV · Inferencia MoE verificable sobre cómputo voluntario                                        Diciembre de 2026 |
| --- |

Índice

Nota: este índice se genera mediante códigos de campo. Para actualizar los números de página tras editar el documento, haga clic derecho sobre el índice y seleccione «Actualizar campos».

# 1. Resumen ejecutivo

Este documento define MoEV, un motor de inferencia distribuida especializado en modelos MoE (mixture-of-experts) ejecutado por una red voluntaria de 100 a 1000 nodos de consumo (1-8 hilos de CPU, 2-16 GB de RAM, 2-8 GB de VRAM, RTT residencial de 10-150 ms). El diseño parte de una restricción física innegociable verificada cuantitativamente: la decodificación autorregresiva es secuencial y cualquier topología que ponga N etapas en la ruta de cada token paga un término irreducible de (N-1) x RTT por token. Por eso MoEV no es «otro motor de pipeline de capas»: su regla estructural es que la ruta crítica de decode nunca cruza más de K saltos de red, con K derivado numéricamente del presupuesto de latencia

La arquitectura separa cuatro planos. Primero, un comité de decode corto (4-96 etapas según el RTT y la VRAM de los nodos) ejecuta la generación con decodificación especulativa: el cliente propone bloques de borradores con un modelo local y el comité los verifica en una sola ronda de red, amortizando (K-1) saltos entre ~3,8 tokens. Segundo, un pool de prefill fuera de la ruta crítica procesa los prompts en paralelo y entrega la caché KV comprimida (Int8, al estilo verificado de Petals). Tercero, pools fuera de ruta (almacén frío de expertos, réplicas de throughput, auditores asíncronos) absorben el resto de la capacidad agregada. Cuarto, una capa de coordinación sin confianza plena: guardianes replicados con quórum Raft 3f+1, DHT de descubrimiento y un modo cliente-orquestado de degradación controlada.

La verificación del trabajo es estadística y asincrónica: cada etapa firma receipts encadenados de sus salidas y un muestreo del 2-5 % de las rondas se recompute fuera de ruta por nodos ajenos a la sesión. El crédito de inferencia (CU) se emite solo sobre trabajo con receipt verificado, medido por quien asigna el trabajo y no por auto-reporte. El esquema tolera un 30 % de nodos bizantinos: la integridad del cómputo no descansa en la honestidad de la mayoría sino en auditoría por muestreo, escalada determinista y reputación con histéresis.

Los resultados cuantitativos clave (cálculo completo en el capítulo 10) son:

MoE-20B (3B activos) en comité de K=10 etapas: 51,3 ms/token con RTT 20 ms y 240,8 ms/token con RTT 100 ms, dentro del objetivo interactivo de 500 ms/token. Pipeline denso equivalente con 64 etapas: 1.260 ms/token; EP puro all-to-all con 48 capas MoE: 1.920 ms/token. La ganancia del diseño es de 26,6x a 40,5x en la ruta crítica.

Con 100 nodos, el sistema sostiene 10 sesiones interactivas simultáneas de un MoE-20B (100 con 1000 nodos) más los pools fuera de ruta; la latencia por token es la misma en ambos casos porque depende del comité, no del tamaño agregado.

Modo degradado con 5 nodos y RTT 100 ms: un MoE-8B en K=4 etapas rinde 81 ms/token con GPU, 167,7 ms/token con 8 hilos de CPU y 455,9 ms/token con un solo hilo, cumpliendo el criterio de aceptación incluso en el peor caso de hardware.

Lenguaje elegido: Rust para el núcleo del nodo y Python para el SDK de agentes. La justificación (capítulo 11) prioriza la seguridad de memoria al parsear activaciones de extraños, el FFI a llama.cpp, el binario estático multiplataforma para voluntarios y la eficiencia energética como objetivo explícito del proyecto.

# 2. Alcance, fuentes y método de verificación

## 2.1 Método de verificación

Toda afirmación factual de este diseño procede de una de tres fuentes: (i) literatura y proyectos abiertos consultados directamente durante este estudio (papers de arXiv, documentación de repositorios, publicaciones de ingeniería), (ii) cálculo reproducible en Python (scripts calculos.py y calculos_moev.py, con los resultados impresos y guardados), o (iii) supuestos de diseño declarados como tales. Las cifras de terceros que no pudieron confirmarse en una fuente primaria se marcan explícitamente como NO VERIFICADO y no se usan como base del diseño; cuando eran relevantes, se sustituyeron por equivalentes verificados o se re-derivaron físicamente.

La tabla 1 resume la auditoría de las afirmaciones recibidas durante la fase de análisis, junto con su estado y la evidencia encontrada. El criterio de «VERIFICADO» exige que la cifra o el mecanismo aparezca en la fuente citada (resumen del paper, README del repositorio o página oficial). «PARCIAL» significa que el proyecto existe pero una cifra concreta no se pudo confirmar. Esta honestidad epistémica no es accesoría: en un dominio lleno de benchmarks de laboratorio y promesas de marketing, el diseño de un sistema incentivado debe apoyarse solo en física reproducible y código verificable.

Tabla 1. Auditoría de verificación de las afirmaciones de partida

| Afirmación recibida | Estado | Evidencia encontrada |
| --- | --- | --- |
| DASD: 2,6-2,8x de aceleración y -42 % de latencia E2E en multi-GPU | VERIFICADO | IEEE (Patel et al., 2026, doc. 11459120): «reduces end-to-end latency by 42 % in multi-GPU settings»; la página del autor confirma el rango 2,6-2,8x frente a decodificación autorregresiva estándar |
| SplitZip: 1,32x en transferencia de KV BF16 y 1,23x de throughput | VERIFICADO | arXiv 2605.01708: «up to 1.32x speedup for BF16 KV cache transfer», «1.30x» en TTFT y «1.23x increase in Request Throughput»; codecs de 613,3/2.181,8 GB/s |
| Turbo: agregación in-network para atención en contextos largos, ataca el incast de decode | VERIFICADO | SIGCOMM 2026 (DOI 10.1145/3789240.3829140, Y. Wan et al.): sistema de agregación in-network que elimina la congestión incast en la fase de decodificación |
| Petals aplica cuantización para reducir el overhead de comunicación | VERIFICADO | arXiv 2209.01188v2: pesos Int8 (LLM.int8) y «dynamic blockwise quantization» de los hidden states antes de la comunicación por pipeline, que «halves the bandwidth requirements»; BLOOM-176B pasa de 44 a 22 nodos |
| Desagregación prefill-decode como arquitectura moderna | VERIFICADO | DistServe (OSDI 2024, arXiv 2401.09670, ~1.700 citas): separación de pools de prefill y decode optimizados por goodput |
| exo: tensor parallelism 1,8x con 2 dispositivos y 3,2x con 4; RDMA sobre Thunderbolt 5 | VERIFICADO | README de exo-explore/exo y FAQ de EXO Labs; en red lenta o modo pipeline, añadir máquinas añade memoria, no velocidad para un usuario |
| MeshLLM ejecuta modelos de ~500B-1T repartidos en malla | VERIFICADO | Blog de ingeniería de Block (Buzz) y GitHub Mesh-LLM/mesh-llm: etapas de capas, transporte QUIC con Iroh, coordinador central |
| Rama «b2b» de MeshLLM: TTFT 1.187->698 ms con 3 nodos y 2,4->5,9 tok/s con 4 | NO VERIFICADO | Ni el README ni el blog mencionan modo «b2b» ni esos benchmarks; el diseño real usa coordinador y relays QUIC. Las cifras no se usan en este diseño |
| Proyecto «Pooled» para agregar VRAM de dispositivos domésticos | NO VERIFICADO | No localizado en búsquedas; los equivalentes reales verificados son MeshLLM, exo, SwarmLLM y el backend RPC de llama.cpp |
| PR de llama.cpp que agrupa copias RPC (>1 ms entre tokens -> <1 ms) | NO VERIFICADO | PR concreto no localizado; se sustituye por el dato verificado de un despliegue real sobre Internet: el RPC de llama.cpp emite múltiples round-trips por token y con RTT de 30-80 ms cae a ~0,2 tok/s (r/LocalLLM) |
| SwarmLLM agrega dispositivos domésticos usando llama.cpp RPC por debajo | PARCIAL (mecanismo distinto) | SwarmLLM existe (swarmllm.ai): 27B en 4 bits entre MacBook e iPhone a ~2,5 tok/s, pero vía WebGPU/WebRTC en navegador, no llama.cpp RPC |
| Swarmbly: fragmenta el problema en micro-tareas a nodos voluntarios con modelos completos pequeños | PARCIAL | Protocolo citado en publicaciones académicas («fragments the problem, not the model»); el «impuesto de coherencia» de 13,7-24,1 % no pudo confirmarse en fuente primaria |
| Shard: MiniMax-M2.5 (229B/10B activos) en 5 RTX 5090 de 5 países, 10-13 tok/s interactivos y ley alpha^K | PARCIAL / NO VERIFICADO | MiniMax-M2.5 existe (230B; NVFP4 anunciado a ~83 tok/s en 2x RTX 6000); el experimento «Shard» en 5 países no se localizó. La ley de aceptación alpha^K se re-deriva físicamente en la sección 3.3 |
| Superfluid: flota heterogénea como un solo endpoint; 112->534 tok/s y TTFT 99->12 s al incorporar máquinas | VERIFICADO | arXiv 2611.17753 (Rathnayaka et al., 2026) y blog de Hugging Face: réplicas del mismo modelo, programación por velocidad medida, nodos que se unen y fallan bajo carga sin perder peticiones |
| Parallax: colocación de capas por réplica y selección de pipeline por petición en nodos voluntarios | VERIFICADO | arXiv 2509.26182 (Tong et al., 2025): sistema descentralizado que convierte un pool heterogéneo de GPUs en plataforma de inferencia en dos fases (colocación y selección) |
| Distributed Llama: nodo raíz que carga pesos, los reenvía y sincroniza el estado | VERIFICADO | GitHub b4rtaz/distributed-llama: «Root node... loading the model and weights and forward them to workers. Also, it synchronizes the state» |

# 3. Modelo físico y leyes de diseño

## 3.1 La ley del RTT por saltos

Durante el decode, cada token depende del anterior, y cada etapa del pipeline depende de la salida de la previa. Si la ruta crítica de decode tiene N etapas y el RTT medio entre nodos es tau, el tiempo mínimo de red por ronda es (N-1) x tau; con decodificación autorregresiva simple, esa ronda produce exactamente un token. Esta cantidad no se reduce con más ancho de banda: la evidencia de campo es tajante — un despliegue real del RPC de llama.cpp sobre Internet público con RTT de 30-80 ms cae a ~0,2 tok/s precisamente porque el backend emite múltiples round-trips por token, no uno. La figura 1 muestra el espacio de diseño: solo las combinaciones por debajo del umbral interactivo (aquí fijado en 200-500 ms/token según el caso de uso) son viables.

Figura 1. Latencia mínima de red por token según la profundidad del pipeline y el RTT; la curva discontinua muestra el efecto de la verificación especulativa (k=4, alpha=0,7).

Dos lecturas de diseño se desprenden. Primera: con RTT domésticos (20-100 ms), un pipeline de cientos de etapas está fuera del espacio viable por más de tres órdenes de magnitud; ningún motor —llama.cpp RPC, Petals, Distributed Llama o MeshLLM— cambia eso mientras mantenga la misma topología de cadena. Segunda: la especulación desplaza la curva hacia abajo en el factor de amortización (tokens emitidos por ronda), y por eso MoEV la convierte en mecanismo de primera clase y no en optimización opcional.

## 3.2 Las dos leyes del comité de decode

En MoEV la ruta crítica es un comité de K etapas — un pipeline corto y asignado por calidad de enlace. K queda acotado por dos restricciones opuestas que definen la ley de escala del sistema:

Ley de memoria (cota inferior): cada etapa debe alojar su porción de pesos más su tramo de caché KV: K >= ceil(W / (0,7 x V_u)), donde W es el tamaño del modelo cuantizado y V_u la VRAM útil por nodo (0,7 reserva 30 % para KV y buffers). Con V_u = 1,8 GB (perfil de 2 GB), un MoE-20B de 11,5 GB exige K >= 10 etapas; un modelo clase 230B (120 GB en 4 bits) exige K >= 96.

Ley de latencia (cota superior): con bloque especulativo de b tokens por ronda, el tiempo de red por token es ((K-1) x RTT) / b <= presupuesto. Con presupuesto de 500 ms, b = 3,8 (k=4 borradores, alpha = 0,7) y RTT de 20 ms, K <= 96; con RTT de 100 ms, K <= 20.

Tabla 2. Cota superior de K por RTT (presupuesto 500 ms/token, b = 3,8) y tamaño máximo de modelo en nodos de 2 GB

| RTT entre etapas | K máximo | Modelo máximo (Q4, nodos de 2 GB) | Lectura |
| --- | --- | --- | --- |
| 10 ms (regional/LAN extendida) | 191 | ~239 GB | Clase 230B viable en 2 GB por nodo |
| 20 ms (internet bueno) | 96 | ~120 GB | Clase 230B en el borde; 40B cómodo |
| 50 ms (internet medio) | 39 | ~48 GB | MoE-40B es el objetivo realista |
| 100 ms (internet doméstico global) | 20 | ~24 GB | MoE-8B a 40B interactivos; 230B solo regional o con nodos de 8 GB |

Estas dos leyes producen la conclusión estructural del diseño: el tamaño del modelo interactivo por WAN es proporcional a la VRAM del comité y al presupuesto de latencia, y la longitud del comité nunca supera la cota de latencia. Los nodos que no caben en el comité no desaprovechan su capacidad: engrosan los pools fuera de ruta (prefill, réplicas, almacenamiento frío de expertos, throughput concurrente). Un comité de 96 etapas con RTT 20 ms solo es posible si existen 96 nodos bien conectados y disponibles; el planificador debe tratar esa selección como el recurso más escaso del sistema.

## 3.3 Amortización especulativa y su techo físico

El cliente genera k borradores por ronda con un draft model local y el comité los verifica en un único forward paralelo por etapa. Si alpha es la tasa media de aceptación por posición, la ronda emite aproximadamente b = 1 + k x alpha tokens, y el coste de red por token cae en ese factor. Con k = 4 y alpha = 0,7, b = 3,8: el comité de 10 etapas con RTT 20 ms pasa de 180 ms por token a 47,4 ms de red por token (51,3 ms contando cómputo y overhead de protocolo). La evidencia verificada respalda la magnitud del efecto: DASD reporta 2,6-2,8x frente a la decodificación autorregresiva y una reducción del 42 % de latencia extremo a extremo en configuraciones multi-GPU manteniendo la calidad de salida.

Existe, sin embargo, un techo que el diseño debe respetar: la probabilidad de que un bloque de K_pos posiciones se acepte íntegramente es alpha^K_pos, y en texto novel ningún drafter publicado supera de forma sostenida alpha ~ 0,8. De ahí dos consecuencias operativas. Primera, k moderado (4-6): bloques largos solo rentan en «texto borradorable» (código repetitivo, listas, continuaciones predecibles), donde alpha se dispara. Segunda, enrutado por tipo de tramo: MoEV clasifica la sesión (texto novel frente a borradorable, medido por la propia tasa de aceptación en ventanas móviles) y ajusta k dinámicamente; en tramos de aceptación baja se acorta el bloque y en tramos de aceptación alta se alarga. Este ajuste es local al cliente, no añade rondas de red.

## 3.4 Por qué un MoE y por qué disperso

El MoE es la condición de viabilidad del hardware voluntario, no un detalle de implementación. Con 10B activos de 230B, el cómputo por token baja de ~460 GFLOP a ~20 GFLOP, y el FLOP por nodo del comité cae en el mismo factor que el ancho de los slabs de pesos: cada etapa almacena solo las capas contiguas que le tocan. Un MoE con activación muy dispersa reduce además el tránsito de activaciones necesario si se combinará con réplicas de expertos calientes (sección 6.2). La familia verifiada MiniMax-M2.5 (230B, ~10B activos, formato NVFP4) define la clase alta del sistema; los MoE pequeños (8B-20B totales, 1-3B activos) cuantizados en Q4_K_M definen la clase doméstica que cabe en comités de 4-10 nodos de 2 GB.

# 4. Entregable 1: arquitectura de alto nivel

## 4.1 Componentes y roles

La figura 2 muestra los ocho componentes del sistema y qué flujos los conectan. El principio organizador es que solo el comité de decode está en la ruta crítica; todo lo demás opera fuera de ella y falla o se reincorpora sin afectar la latencia por token de las sesiones activas. Ningún componente concentra confianza: los guardianes coordinan pero no pueden leer sesiones (el cliente posee las claves y las tablas de embedding) ni falsificar trabajo (los receipts los firma quien ejecuta y los audita un conjunto disjunto).

Figura 2. Arquitectura MoEV: la ruta crítica cruza la red solo dentro del comité (K saltos amortizados por especulación); los pools restantes están fuera de ruta.

Tabla 3. Componentes, función y presencia en la ruta crítica

| Componente | Función | Requisitos de hardware | ¿En ruta crítica? |
| --- | --- | --- | --- |
| Cliente (usuario o agente) | Tokeniza, posee embeddings y sampler, genera borradores (draft model local), verifica receipts y ejecuta auditorías al vuelo | CPU moderada + draft model (0,3-1 GB) | No (extremo de la ruta) |
| Guardianes (quórum 3f+1) | Planifican comités, asignan trabajo, emiten y liquidan crédito; Raft con rotación por arriendo | Nodo estable con uptime alto | No (plano de control) |
| DHT de descubrimiento | Publica perfiles y rutas; bootstrap solo como sugerencia, sin autoridad | Cualquier nodo | No |
| Pool de prefill | Procesa el prompt en chunks paralelos y produce la caché KV comprimida | GPU pequeña o CPU de 4-8 hilos | No (1x por sesión) |
| Comité de decode (K etapas) | Ejecuta las rondas de verificación especulativa; cada etapa aloja un slab contiguo de capas con sus expertos | GPU de 2-8 GB (o CPU de 8 hilos en modo degradado) | Sí: (K-1) saltos por ronda |
| Almacén frío de expertos | Réplicas de pesos y de expertos poco calientes; alimenta migraciones y reconstrucciones | Disco + RAM; sin GPU | No |
| Pool de throughput | Réplicas completas de modelos pequeños para sesiones no interactivas y lotes | GPU pequeña o CPU | No |
| Auditores asíncronos | Recomputan una muestra de rondas con insumos del ledger y emiten veredictos | Cualquier nodo con el slab correspondiente | No |

## 4.2 Flujo de una petición

El ciclo completo de una sesión interactiva cruza la red un número acotado de veces, y el desglose por token es el que determina la viabilidad física. La tabla 4 enumera cada paso, quién lo ejecuta y con qué frecuencia de red. Obsérvese la asimetría deliberada: el prefill cruza la red una vez por sesión (y en paralelo entre nodos del pool), mientras el decode cruza dos veces por ronda (activaciones hacia la siguiente etapa y el stream de vuelta al cliente), pero cada ronda amortiza ~3,8 tokens.

Tabla 4. Flujo de una petición y cruces de red

| Paso | Actor | Qué cruza la red | Frecuencia |
| --- | --- | --- | --- |
| 1. Petición y plan | Cliente -> Guardianes | Prompt cifrado por tramos + perfil de privacidad | 1x por sesión |
| 2. Asignación | Guardianes -> Pool + Comité | Plan de sesión (slabs, claves de ronda, semillas de auditoría) | 1x por sesión |
| 3. Prefill | Pool de prefill (paralelo) | Chunks de prompt entre nodos del pool (off-path) | 1x por sesión |
| 4. Transferencia KV | Prefill -> etapa 0 del comité | KV Int8 comprimida del contexto (SplitZip/Int8) | 1x por sesión |
| 5. Ronda especulativa | Cliente -> etapa 0 -> ... -> etapa K-1 | Activaciones Int8 entre etapas + bloque de borradores | 2x(K-1) saltos por ronda |
| 6. Stream y receipt | Etapa K-1 -> Cliente | Logits de verificación + receipt encadenado firmado | 1x por ronda |
| 7. Auditoría | Auditores (async) | Insumos del ledger: activaciones grabadas de rondas muestreadas | 2-5 % de rondas, fuera de ruta |
| 8. Liquidación | Guardianes | Entradas de crédito en el ledger replicado | 1x por ronda verificada |

El resultado contable de este flujo es el criterio de aceptación pedido: la ruta crítica de decode contiene exactamente (K-1) saltos de red por ronda, con K justificado numéricamente en el capítulo 10 a partir del RTT objetivo, el bloque especulativo b y el presupuesto de 500 ms por token. Todo lo demás —prefill, auditoría, liquidación— ocurre fuera de la ruta y su coste se paga en throughput, no en latencia.

# 5. Entregable 2: modelo de datos y protocolo de mensajes

## 5.1 Transporte y serialización

El transporte es QUIC (implementación quinn en el núcleo; enrutado alternativo tipo Iroh con traversal de NAT y relays cifrados como respaldo, el mismo enfoque verificado en MeshLLM). QUIC aporta tres propiedades que el pipeline clásico sobre TCP crudo no tiene: streams independientes por etapa (la activación de la ronda n se puede transmitir mientras la ronda n-1 fluye por otro stream), migración de conexión ante cambios de ruta, y TLS 1.3 obligatorio sin código adicional. El plano de control (planes de sesión, planes de auditoría, liquidación de crédito) viaja en protobuf por su esquema evolucionable; las activaciones viajan en un formato binario propio sin capas de serialización: cabecera de 32 bytes (session_id, round, stage, dims, escala de cuantización) seguida del tensor en Int8 con escala por bloque, comprimido opcionalmente con Zstandard.

La cuantización de activaciones no es opcional: sigue la práctica verificada de Petals, cuya cuantización dinámica por bloques de los hidden states «halves the bandwidth requirements» sin efecto perceptible en la calidad. Para un MoE-20B con dimensión oculta 5.120, la activación de una etapa pasa de 10,2 KB en BF16 a 5,1 KB en Int8; con compresión lossless adicional (el patrón de SplitZip, 1,32x verificado en KV) el volumen por salto se reduce aún más. En RTT 20 ms el tiempo de transmisión por salto es de microsegundos frente a los 20 ms de RTT, lo que confirma que el ancho de banda doméstico no es el limitante del decode — el RTT sí, y contra él solo juegan K y b.

## 5.2 Catálogo de mensajes

Tabla 5. Mensajes del protocolo MoEV

| Mensaje | Dirección | Contenido esencial | Frecuencia |
| --- | --- | --- | --- |
| HELLO / PROFILE | Nodo -> DHT | Clave pública, capacidades medidas (VRAM, RTT P95, benchmark firmado), versiones | Al arrancar y cada hora |
| PLAN | Guardianes -> implicados | Plan de sesión: slabs por etapa, claves de ronda, semillas de auditoría, modelo y cuantización | 1x por sesión |
| CHUNK | Cliente -> pool de prefill | Fragmento de prompt (IDs de token) + posición | 1x por chunk |
| KV_XFER | Prefill -> etapa 0 | Caché KV Int8 comprimida del contexto + hash de verificación | 1x por sesión |
| ROUND | Etapa i -> etapa i+1 | Activaciones Int8 del bloque (borradores + verificación) | 2x(K-1) por ronda |
| STREAM | Etapa K-1 -> cliente | Logits de verificación del bloque + receipt encadenado | 1x por ronda |
| AUDIT_REQ / VERDICT | Guardianes -> auditor -> Guardianes | Insumos de la ronda muestreada; veredicto firmado | 2-5 % de rondas |
| CREDIT_APPEND | Guardianes -> ledger | Entrada de crédito firmada por quórum (aporte o consumo) | Por ronda verificada / por consumo |
| REPAIR | Guardianes -> etapas | Reasignación de etapa + insumos del cliente para reconstruir KV | Bajo fallo |

## 5.3 Receipts encadenados

El receipt es la unidad mínima de confianza del sistema: una etapa no puede cobrar sin él y un auditor no puede juzgar sin él. Cada etapa, al terminar su tramo de una ronda, calcula un resumen BLAKE3 (truncado a 128 bits) de sus tensores de salida, lo encadena al receipt previo de la sesión (prev_hash) y lo firma con Ed25519. El encadenamiento impide reordenar, omitir o reutilizar rondas de otras sesiones; la firma impide la suplantación. El receipt viaja en el STREAM final al cliente y queda registrado en el ledger de guardianes; el cliente puede recomputar cualquier ronda por su cuenta si desconfía, porque posee los borradores y las claves.

| receipt = { |
| --- |
| session_id: u128,              // id de sesion firmado en el PLAN |
| round: u32, stage: u16,        // ronda y etapa emisoras |
| prev_hash: b128,               // BLAKE3-128 del receipt anterior |
| out_hash: b128,                // BLAKE3-128 de los tensores de salida (Int8 + escala) |
| accepted: u8,                  // borradores aceptados en la ronda (0..=k) |
| ts_ms: u64,                    // para metricas de latencia del planificador |
| sig: Ed25519(clave_etapa)      // firma sobre todos los campos |
| } |

| // Protocolo de ronda del comite (por cada ronda de decode) |
| --- |
| cliente:  drafts = draft_model.sample(contexto, k) |
| cliente:  act0 = embed(contexto + drafts)          // embeddings locales |
| para i en 0..K-1 (en cadena, QUIC stream por etapa): |
| etapa_i: recibe act_i (Int8) |
| etapa_i: out = forward_slab(act_i)               // denso+atencion+expertos del slab |
| etapa_i: h = BLAKE3(out); receipt_i = sign({..., out_hash=h, prev_hash=prev}) |
| etapa_i: envia act_{i+1} = quantize_int8(out) -> etapa_{i+1} |
| etapa_K-1: envia logits + receipt_{K-1} -> cliente |
| cliente:  tokens = sample_and_accept(logits, drafts)  // b ~ 1 + k*alpha emitidos |
| cliente:  verifica cadena de receipts; guarda insumos para auditoria |

# 6. Entregable 3: diseño del MoE distribuido

## 6.1 Rechazo cuantitativo de las topologías ingenuas

Dos alternativas son estructuralmente imposibles sobre WAN y el diseño las descarta con números. El expert parallelism puro (cada nodo aloja expertos completos y cada token cruza la red a los expertos elegidos) exige dos all-to-alls por capa MoE: con 48 capas MoE son 96 sincronizaciones por token; al RTT 20 ms del peor par, 1.920 ms. El pipeline denso de capas con N=64 etapas (el caso de un modelo grande en 64 voluntarios de 2 GB) paga 63 x 20 = 1.260 ms por token. Ambos están a un orden de magnitud del objetivo; la tabla 6 compara con el comité híbrido de MoEV.

Tabla 6. Sincronizaciones de red por token (RTT 20 ms; MoE-20B con 48 capas MoE; comité K=10 con especulación k=4, alpha=0,7)

| Topología | Sincronizaciones por token | Tiempo de red por token | Veredicto |
| --- | --- | --- | --- |
| Pipeline denso de capas (N=64) | 63 rondas x 1 token | 1.260 ms | Inviable interactivo |
| EP puro all-to-all (2 x L por token) | 96 all-to-alls | >= 1.920 ms (RTT del peor par) | Inviable sobre WAN |
| MoEV: comité K=10 + especulación | (K-1)/b = 2,37 efectivos | 47,4 ms | Viable (26,6x-40,5x mejor) |

La clave del comité es que cada etapa posee un slab contiguo de capas (atención + MLP densa + los expertos de esas capas), de modo que el único tránsito por token es una activación por salto, no un all-to-all. La activación dispersa del MoE no cambia la topología pero cambia las dimensiones: menos FLOP por nodo y menos presión de memoria, que es lo que permite que K sea pequeño.

## 6.2 Colocación de expertos y réplicas de los calientes

La colocación inicial de slabs sigue el criterio verificado de Parallax: optimizar latencia y throughput bajo las restricciones de memoria y ancho de banda de cada réplica, con selección de pipeline por petición — el planificador cose etapas de distintas réplicas disponibles según el RTT medido en ese momento. Sobre esa base, MoEV añade el término MoE: el router de cada capa registra la frecuencia de activación de cada experto (ventana móvil por sesión y global). Los expertos del decil superior (calientes) se replican (r_e = 2 por defecto) en etapas distintas o regiones distintas, y el plan de sesión fija qué réplica usa cada ronda; la elección es determinista por semilla del cliente, lo que permite auditarla.

La migración de expertos (por calor o por fallo) ocurre fuera de la ruta crítica: el almacén frío sirve los pesos a la etapa destino en segundo plano y el plan conmuta a la réplica nueva en la frontera de ronda. Como la inferencia no modifica pesos, no hay invalidación de caché ni consenso de coherencia: la réplica es bit a bit idéntica y su hash está anclado en el manifiesto del modelo firmado. Los stragglers se tratan con etapa espejo: si una etapa no responde dentro del timeout de ronda, la activación se reenvía a su espejo (cuando existe réplica del slab) o el cliente re-genera el bloque con k mayor para compensar la pérdida.

## 6.3 Caché KV distribuida

Cada etapa guarda el tramo de KV correspondiente a sus capas; el cliente retiene embeddings y el estado mínimo para reconstruir. Para el MoE-20B (GQA, 192 KiB/token totales), cada una de las 10 etapas almacena ~19,7 KiB por token: un contexto de 8k cuesta ~161 MB por etapa, dentro del 30 % de VRAM reservado. La reconstrucción tras fallo sigue el mecanismo verificado de Petals: el cliente reenvía sus insumos por etapa (activaciones recibidas por ronda) y la etapa de reemplazo recomputa su tramo de KV en una ronda de reparación fuera del conteo interactivo. Para la transferencia inicial desde el pool de prefill, la KV viaja en Int8 con compresión lossless: la figura 4 resume el coste verificado de esa operación (1,32x de SplitZip; 0,5x de volumen con la cuantización de Petals).

Figura 3. Huella de la caché KV (GQA, BF16) por contexto; la línea punteada marca la VRAM útil de un voluntario de 2 GB.

Figura 4. Tiempo de transferencia de la KV de un contexto de 32k por enlace; la desagregación prefill-decode exige moverla una vez por sesión, no por token.

# 7. Entregable 4: esquema criptográfico

## 7.1 Privacidad: qué ve cada rol

El requisito es que el operador que aporta cómputo no lea entradas ni salidas. La garantía base no se apoya en cifrado homomórfico (inviable para transformers sobre WAN con hardware de consumo) sino en división de la sensibilidad: el cliente posee la tabla de embeddings y el sampler, de modo que la red nunca ve el texto del prompt ni el texto generado — solo tensores intermedios Int8 y logits. La tabla 7 detalla qué ve cada rol y con qué garantía. El riesgo residual honesto es la inversión parcial de hidden states por una etapa comprometida; se mitiga, no elimina, con sesiones efímeras por tramos, relays de origen y el nivel TEE opcional.

Tabla 7. Visibilidad por rol y garantía asociada

| Rol | Qué ve | Garantía |
| --- | --- | --- |
| Etapas del comité | Hidden states Int8 de su tramo + logits de la última etapa | Nunca ve texto ni IDs de token; riesgo de inversión parcial declarado; TEE cierra el hueco donde esté disponible |
| Pool de prefill | IDs de token de su chunk | El punto más débil: chunks barajados y fragmentados entre nodos; TEE para sesiones sensibles; prefill local para prompts cortos |
| Guardianes | Metadatos del plan (sin contenido) | Quórum 3f+1; claves de sesión nunca en guardianes |
| Auditores | Insumos grabados de rondas muestreadas | Mismo material que las etapas; elección disjunta de la sesión |
| Cliente | Todo (es el dueño) | Claves y embeddings locales; puede re-computar y verificar |

El nivel TEE (AMD SEV-SNP / Intel TDX / SGX cuando el voluntario lo ofrece) añade attestation remota al onboarding: el nodo mide su entorno y las etapas sensibles solo se asignan a nodos atestados. No se exige universalmente porque la base de hardware voluntario no lo garantiza; el sistema lo trata como un tier de calidad que el cliente puede exigir por sesión (pagando más CU). Esta división en tiers es la respuesta honesta al trilema de verificabilidad: se eligen latencia baja y coste bajo, y la integridad se paga en probabilidad — estadística, no criptográfica, salvo TEE.

## 7.2 Integridad del cómputo: auditoría por muestreo

La integridad no depende de que la mayoría sea honesta. El mecanismo es: (i) receipts encadenados y firmados por ronda; (ii) auditoría asíncrona de una fracción a de rondas — el auditor recomputa el tramo muestreado con los insumos del ledger y compara el hash cuantizado (tolerancia para no determinismo de punto flotante entre GPUs: la comparación se hace sobre la activación Int8 con umbral, no sobre floats); (iii) escalada: un solo mismatch congela los créditos del nodo, marca la sesión y dispara el recomputo completo del tramo por un conjunto disjunto. La tabla 8 da la probabilidad de que R rondas tramposas pasen sin muestreo; con escalada automática, el fraude rentable requiere que TODAS las rondas tramposas caigan fuera de la muestra.

Tabla 8. P(no detectar) = (1 - a)^R para distintos régimenes de auditoría

| Tasa de auditoría a | R = 10 rondas | R = 25 | R = 50 | R = 100 |
| --- | --- | --- | --- | --- |
| 2 % (base) | 0,817 | 0,604 | 0,364 | 0,133 |
| 5 % (sesiones de valor) | 0,599 | 0,277 | 0,077 | 0,006 |
| 10 % (alto valor / sospecha) | 0,349 | 0,072 | 0,005 | <0,001 |

| // Auditoria adaptativa (guardianes, por ronda verificada) |
| --- |
| a = clamp(0.02 + 0.5*riesgo(sesion) + 0.03*valor_sesion_en_CU, 0.02, 0.10) |
| si RNG(semilla_cliente, round) < a: |
| auditor = elegir_nodo_fuera_de(conjunto_sesion, semilla_cliente) |
| auditor.recompute(insumos_ronda) -> out_hash' |
| si \|out_hash' - out_hash\| > tolerancia_int8: |
| congelar_creditos(nodo); marcar(sesion) |
| recomputar_tramo_por(conjunto_disjunto) |
| penalizar(nodo)  // reputacion EWMA con half-life 7 dias |

## 7.3 Primitivas y coste

Tabla 9. Primitivas criptográficas y su coste

| Primitiva | Uso | Coste añadido |
| --- | --- | --- |
| Ed25519 | Firma de receipts, planes y entradas de ledger | ~50 µs por firma; fuera de la ruta crítica (se emite con el stream) |
| BLAKE3-128 | Hash encadenado de activaciones de salida | µs por ronda; comparación con tolerancia Int8 |
| XChaCha20-Poly1305 | Cifrado de tramos de sesión entre cliente y etapas | Off-path: cifrado de stream QUIC ya integrado |
| QUIC + TLS 1.3 | Transporte por salto | 0 ms añadido frente a TCP crudo |
| HKDF(semilla del plan) | Deriva semillas de auditoría y de elección de réplicas (determinismo auditable) | Despreciable |
| Attestation TEE (opcional) | Tier alto por sesión | Una vez en onboarding (~segundos) |

El presupuesto de verificación pedido en los criterios de aceptación se cumple por construcción: las firmas y hashes se emiten en pipeline con el stream de la ronda (no bloquean el siguiente salto) y la auditoría es asíncrona, por lo que el coste de latencia añadido en la ruta crítica es 0 ms, y el coste de cómputo redundante es del 2-5 % absorbido por los auditores fuera de ruta. Frente a un adversario con hasta un 30 % de nodos, la selección de auditores es disjunta de la sesión y controlada por semilla del cliente, de modo que la colusión ejecutor-auditor exige coordinar contra una aleatoriedad que el propio beneficiario no controla.

# 8. Entregable 5: crédito de inferencia y asignación

## 8.1 Unidad de cuenta y conversión aporte a crédito

La unidad es el CU (crédito de inferencia): 1 CU = 1.000 tokens generados del modelo de referencia (MoE-20B). Es gastable por llamada (el cliente quema CU por token generado según el peso del modelo), transferible (entradas firmadas por quórum en el ledger replicado) y medible. La conversión de aporte a crédito solo reconoce trabajo con receipt verificado: CU_emitido = (tokens_verificados / 1000) x w_modelo x w_rol, con w_modelo = 0,4 / 1,0 / 8,0 para las clases 8B / 20B / 230B y w_rol = 1,0 (decode), 0,8 (prefill), 0,3 (almacenamiento frío), 1,2 (auditoría, por el coste de recomputo). Ejemplo: una sesión de 1.000 tokens con el MoE-20B consume 1,0 CU del cliente y emite ~1,0 CU repartido entre las 10 etapas del comité (~0,1 CU por etapa), el prefill y los auditores.

## 8.2 Medición sin auto-reporte

El aporte no se declara: se mide quien lo asigna. Un nodo solo puede ejecutar trabajo contenido en un PLAN firmado por el quórum de guardianes; el trabajo ejecutado queda testimoniado por receipts encadenados firmados por el propio ejecutor; y el crédito solo se liquida si la muestra de auditoría no detecta desviación. Inflar el crédito exigiría, simultáneamente, falsificar un plan de quórum, suplantar la clave Ed25519 de una etapa y sobrevivir a un muestreo cuya probabilidad de detección crece con el tamaño del fraude (tabla 8). La métrica de cómputo deja fuera el auto-reporte de FLOPS: lo que cuenta es el token verificado, no la capacidad nominal.

## 8.3 Algoritmo de asignación por perfil de aporte

Asignación y consumo están deliberadamente separados: el saldo de CU compra tokens, no compra rutas privilegiadas. Quién entra en el comité de una sesión lo decide el perfil medido del nodo, no su riqueza — una protección estructural contra la captura plutocrática de la ruta crítica. El perfil se compone de cuatro señales con suavizado EWMA y vidas medias asimétricas (sube lento, baja rápido): latencia (Q_lat, half-life 1 h, medida en las rondas reales), disponibilidad (Q_avail, 24 h), ancho de banda útil (Q_bw, medido en transferencias KV reales) y comportamiento en auditoría (Q_audit, 7 días). El score S = 0,35 Q_lat + 0,25 Q_avail + 0,2 Q_bw + 0,2 Q_audit gobierna la selección por rol: el comité exige GPU presente, RTT P95 bajo el presupuesto del plan y S > 0,6; el prefill y el almacenamiento tienen umbrales menores.

| // Planificador de una sesion (guardianes; determinista con semilla del cliente) |
| --- |
| candidatos = DHT.perfil_modelo() filtrado por: VRAM >= slab + KV, GPU_req, S > umbral(rol) |
| por cada etapa i en 0..K-1: |
| etapa[i] = argmin_S_costo(candidatos, restringido_a(RTT_P95 <= presupuesto/K, zonas_diversas)) |
| espejo[i] = elegir_réplica_si_existe(expertos_calientes(slab_i)) |
| auditores   = elegir_n(conjunto_disjunto_de(etapas), semilla_cliente, n = 2 + riesgo) |
| si no hay quorum de candidatos viables -> MODO_DEGRADADO(modelo_menor, K_menor) |
| emitir PLAN firmado; abrir ventana de objecion de 500 ms antes de la ronda 0 |

Resistencia a manipulación. Sybil: el perfil no puede fabricarse porque todas las señales se miden en trabajo real asignado; el onboarding exige ejecutar un benchmark reproducible (firmado por dos veteranos aleatorios) que fija el techo de capacidades reclamables, y la diversidad de subred/AS limita granjas de identidades. Aporte intermitente estratégico: la asimetría de las vidas medias hace que reconstruir Q_avail tarde días y perderlo una tarde; el juego de «aparecer solo en horas pico» degrada el score por debajo de los umbrales de comité. Colusión: los auditores se eligen por semilla del cliente en un conjunto disjunto de la sesión; los guardianes se rotan por arriendo con diversidad de AS y el cliente puede re-seleccionar comité si el plan le resulta sospechoso. El fraude residual siempre deja huella en receipts encadenados: la historia completa de una sesión es verificable a posteriori por cualquiera con las semillas.

# 9. Entregable 6: análisis de fallos y tolerancia bizantina

El sistema asume que hasta un 30 % de los nodos están caídos o se comportan mal al mismo tiempo, y que ese 30 % puede coordinarse. La defensa es en capas: la integridad del cómputo no depende de mayorías (auditoría por muestreo con conjunto disjunto, sección 7.2); la coordinación usa quórum Raft 3f+1 de guardianes filtrados por reputación (con 7 guardianes se toleran f=2 bizantinos en el plano de control); y la disponibilidad se protege con réplicas de etapa y reconstrucción de KV desde los insumos del cliente. La tabla 10 recorre los escenarios exigidos por el encargo.

Tabla 10. Escenarios de fallo, detección y respuesta

| Escenario | Detección | Respuesta | Coste para la sesión |
| --- | --- | --- | --- |
| Cae un guardián o el quórum entero | Timeout Raft / falta de latidos | Reelección (<1 s); sin quórum, modo cliente-orquestado: el cliente planifica desde la DHT y audita localmente | 0 ms en rondas ya planificadas; sesiones nuevas sufren cola breve |
| Una etapa devuelve resultados incorrectos | Auditoría de muestreo (mismatch de hash Int8) | Congelación de créditos, recomputo del tramo por conjunto disjunto, penalización de reputación | El token en curso se regenera; la sesión continúa con etapa de reemplazo |
| Una etapa se cae a mitad de sesión | Timeout de ronda | Etapa espejo (si hay réplica) o reconstrucción: el cliente reenvía sus insumos y la etapa nueva recomputa su KV (mecánica de Petals) | 1-2 rondas de reparación fuera del conteo interactivo |
| Partición de la red | Faltan latidos entre regiones | Comités regionales siguen operando de forma independiente; el ledger se reconcilia por receipts (fuente de verdad), no por orden global | Ninguno dentro de cada región; el crédito se reconcilia al reconectar |
| Experto caliente alojado en un nodo lento | Telemetría de rondas (p95 de etapa) | Migración off-path desde almacén frío o réplica; el plan conmuta en frontera de ronda | Ninguno si la réplica está precalentada |
| Guardián bizantino (<= f en el quórum) | El quórum rechaza sus propuestas; el cliente valida receipts | Sus planes no se emiten sin quórum; el cliente puede re-seleccionar comité con nueva semilla | Ninguno estructural; riesgo de censura parcial acotado a f |
| Agotamiento del pool (pocos nodos vivos) | DHT sin candidatos viables | Modo degradado (RD4): modelo menor, comité K menor, o modo solo en cliente | Calidad menor; el sistema no falla |
| Vendaval de abandonos (churn) | Métricas de disponibilidad EWMA | Histéresis de scores + reservas de réplica por etapa; admisión ralentizada para reconstruir inventario | Aumento de cola para sesiones nuevas |

La fiabilidad de una sesión completa depende de que las K etapas vivan todo su recorrido. Con el modelo de abandono voluntario declarado (0,5 % por minuto, sesión de referencia de 10 minutos; probabilidad por nodo 0,951), un comité de 10 etapas sin réplica completa la sesión el 60,7 % de las veces — insuficiente. La replicación por etapa corrige la curva de forma brutal: con 2 copias por etapa la probabilidad sube al 97,7 % y con 3 al 99,9 % (figura 5). Como las réplicas están precalentadas (mismos pesos, hash anclado), el coste de la réplica es memoria ociosa, no latencia: solo actúa en el momento del fallo.

Figura 5. Probabilidad de completar una sesión de 10 minutos según la profundidad del comité y la replicación por etapa (abandono voluntario modelado al 0,5 %/min).

# 10. Entregable 7: presupuesto de latencia

## 10.1 Fórmula y supuestos

El tiempo por token del comité es T = [(K-1) x RTT + T_comp_ronda + T_proto] / b, donde b = 1 + k x alpha es el bloque especulativo (k=4, alpha=0,7 -> b=3,8 por defecto), T_proto = 4 ms cubre los overheads de protocolo por ronda (acks QUIC, emisión de receipts en pipeline), y T_comp_ronda = 5 x FLOP_token / tasa_efectiva: cada ronda procesa k borradores más el token de verificación. Las tasas efectivas asumidas, deliberadamente conservadoras, son 2.700 GFLOPS para una GPU doméstica de 2-8 GB (30 % del pico FP16 de una clase RTX 3050) y 30 / 7 GFLOPS para CPU de 8 hilos / 1 hilo. El tamaño mínimo del comité es K = ceil(W / (0,7 x V_u)); la tabla 11 lo fija por modelo.

Tabla 11. Sizing mínimo del comité por modelo (Q4_K_M; VRAM útil con 30 % reservado a KV)

| Modelo | Pesos (GB) | K mínimo (nodos 2 GB) | K mínimo (nodos 8 GB) | KV por token |
| --- | --- | --- | --- | --- |
| MoE-8B (1B activos) | 4,7 | 4 | 1 | 128 KiB |
| MoE-20B (3B activos) | 11,5 | 10 | 3 | 192 KiB |
| MoE-40B (7B activos) | 23,0 | 19 | 5 | 192 KiB |
| Clase 230B (10B activos) | 120,0 | 96 | 25 | 248 KiB |

## 10.2 Tiempo por token por escenario

Tabla 12. Latencia por token del comité (objetivo < 500 ms)

| Modelo (nodos) | K | RTT 20 ms | RTT 100 ms | ¿Cumple? |
| --- | --- | --- | --- | --- |
| MoE-8B (2 GB) | 4 | 17,8 ms | 81,0 ms | Sí en ambos |
| MoE-20B (2 GB) | 10 | 51,3 ms | 240,8 ms | Sí en ambos |
| MoE-40B (2 GB) | 19 | 102,6 ms | 481,6 ms | Sí (marginal a 100 ms) |
| Clase 230B (2 GB) | 96 | 510,8 ms | 2.510,8 ms | No (ver 10.3) |
| MoE-8B (8 GB) | 1 | 2,0 ms | 2,0 ms | Sí (sin saltos) |
| MoE-20B (8 GB) | 3 | 14,5 ms | 56,6 ms | Sí en ambos |
| MoE-40B (8 GB) | 5 | 28,9 ms | 113,1 ms | Sí en ambos |
| Clase 230B (8 GB) | 25 | 137,1 ms | 642,4 ms | Sí a 20 ms; no a 100 ms sin ajustar k |

El caso 230B en nodos de 2 GB con RTT 20 ms falla por un margen del 2 %: 510,8 ms frente a 500. Existen tres palancas de diseño para cerrarlo, todas locales. Primera, alargar el bloque especulativo a k=6 (b = 5,2 con alpha=0,7): 510,8 x 3,8/5,2 = 373 ms. Segunda, reservar el comité a nodos de 8 GB (K=25): 137 ms. Tercera, exigir regiones de RTT < 20 ms para la clase alta (la ley de la tabla 2 ya lo indicaba: a RTT 10 ms el techo de modelo casi se duplica). Con RTT 100 ms, la clase 230B interactivo queda reservada a comités regionales de 8 GB con k ajustado (642,4 x 3,8/5,2 = 469 ms). Estas combinaciones son exactamente el espacio que la ley de escala declara viable; nada fuera de él se promete.

## 10.3 Escenarios de 100 y 1000 nodos

Tabla 13. Capacidad agregada por tamaño de red (MoE-20B interactivo; latencia idéntica en ambos casos)

| Escenario | Comités simultáneos (20B) | Comités (8B) | Resto de la red | Latencia/token |
| --- | --- | --- | --- | --- |
| 100 nodos, RTT 20 ms | 10 | 25 | ~50-60 nodos: prefill, réplicas, auditores, throughput | 51,3 ms |
| 100 nodos, RTT 100 ms | 10 | 25 | idem | 240,8 ms |
| 1000 nodos, RTT 20 ms | 100 | 250 | ~600-700 nodos fuera de ruta: throughput masivo, almacén frío, MoE-230B con nodos de 8 GB | 51,3 ms |
| 1000 nodos, RTT 100 ms | 100 | 250 | idem; sin 230B interactivo salvo enclaves regionales | 240,8 ms |

La lectura de la tabla 13 es la conclusión central del estudio: la latencia por token no mejora al añadir voluntarios; lo que mejora es el número de conversaciones interactivas simultáneas y la reserva de capacidad. Con 1000 nodos, la red puede además sostener un MoE-230B regional (96 etapas de 2 GB con RTT < 20 ms, o 25 etapas de 8 GB), serve cientos de sesiones asíncronas con réplicas pequeñas, y mantener réplicas de expertos calientes y auditores sin robar etapas a los comités activos.

## 10.4 Modo degradado: 5 nodos, RTT 100 ms

Tabla 14. Modo degradado (RD4): MoE-8B en comité K=4, RTT 100 ms

| Configuración | Cómputo por ronda | Tiempo por token | ¿Cumple <500 ms? |
| --- | --- | --- | --- |
| Etapas con GPU (2 GB) | 3,7 ms | 81,0 ms | Sí |
| Etapas con CPU 8 hilos | 333,3 ms | 167,7 ms | Sí |
| Etapas con CPU 1 hilo | 1.428,6 ms | 455,9 ms | Sí (marginal) |
| Degradación máxima: 1 nodo solo con denso 1,5B | - | 429 ms | Sí |

El criterio de aceptación se cumple en todos los sub-casos, incluido el peor hardware imaginado (un hilo de CPU por voluntario): la razón es que con K=4 y RTT 100 ms la red aporta 300 ms de los ~456, y el MoE-8B (1B activo) es tan barato de computar que incluso un hilo único lo sostiene. Si el presupuesto se tensara a 300 ms/token, el modo de un hilo pasaría a async y el sistema degradaría a CPU-8-hilos o a un denso 1,5B local — la cadena de degradación nunca termina en fallo (RD4).

# 11. Entregable 8: plan de implementación y elección de lenguaje

## 11.1 Decisión de lenguaje: Rust para el núcleo, Python para los agentes

La pregunta no es estética: el nodo MoEV parsea tensores binarios de extraños a velocidad de línea, corre en máquinas de voluntarios que nadie administra y debe desaparecer del sistema cuando la sesión acaba. La tabla 15 compara los tres candidatos en los criterios que de verdad importan. La decisión es Rust para el núcleo del nodo y del planificador, con un SDK en Python y una API HTTP compatible con OpenAI para los agentes. Go se queda fuera por fricción de cgo frente a llama.cpp y por su recolector de basura en el bucle de ronda; Python puro queda fuera de la ruta crítica por rendimiento y seguridad de memoria, pero gana el papel de lenguaje de integración: es donde viven los agentes, los benchmarks y la ciencia de datos del sistema.

Tabla 15. Comparación de lenguajes para el motor

| Criterio | Rust | Go | Python |
| --- | --- | --- | --- |
| Parseo seguro de activaciones hostiles (30 % bizantinos) | Memoria segura sin GC; parser sin copias | Seguro, pero GC en el bucle caliente | Riesgo alto y rendimiento insuficiente |
| Rendimiento en la ruta crítica (por ronda) | Equivalente a C; sin pausas | Bueno; pausas de GC medibles | Insuficiente (10-100x) |
| FFI a llama.cpp / GGUF | Crate llama-cpp-2 maduro | cgo con fricción y coste por llamada | Bindings viables con overhead |
| Distribución a voluntarios (binarios) | Binario estático multiplataforma (macOS/Windows/Linux/ARM) | También excelente | Requiere runtime e intérprete |
| Ecosistema de agentes e integración | Suficiente vía API/SDK | Suficiente | Nativo: SDK, benchmarks, notebooks |
| Energía y hardware viejo (objetivo del proyecto) | Máximo FLOP por vatio; útil en portátiles antiguos | Medio | Bajo |

La elección tiene además una lectura de propósito. Un mundo que quiere salvarse de un consumo desorbitado de IA no necesita más centros de datos: necesita que el cómputo ya comprado y apagado — el portátil de 2015, la torre del salón, la GPU que solo juega de noche — cuente de forma verificable. Rust hace que cada vatio rinda y que el nodo sea un binario de unos pocos MB que un voluntario instala y olvida; Python hace que un agente (o un estudiante) pueda incorporarse a la red en una tarde con pip install. La eficiencia no es aquí una virtud decorativa: es el requisito que convierte a mil voluntarios de 2 GB en infraestructura real en lugar de en una parábola.

## 11.2 Plan por fases

Tabla 16. Plan de implementación por fases (total estimado ~30 semanas)

| Fase | Duración | Entregable | Reutilización / notas |
| --- | --- | --- | --- |
| F0. Medición y baseline | 2 semanas | Harness de medición RTT x saltos sobre llama.cpp RPC; informe reproducible del suelo físico | llama.cpp RPC tal cual (GGML_RPC=ON); reproduce el dato verificado de ~0,2 tok/s en WAN |
| F1. Núcleo del nodo | 6 semanas | Nodo Rust: QUIC (quinn), slabs vía FFI llama-cpp-2, receipts encadenados, comité K manual | GGUF y grafo MoE de llama.cpp; transporte tipo Iroh para NAT |
| F2. Especulación y auditoría | 8 semanas | Draft model en cliente, verificación en comité, auditoría async con tolerancia Int8 | DASD como referencia algorítmica (mecánica verificada 2,6-2,8x) |
| F3. Pools fuera de ruta | 6 semanas | Pool de prefill paralelo, KV Int8 (SplitZip/estilo Petals), colocación tipo Parallax, modo degradado 5 nodos | Petals (reparación KV), Parallax (colocación/selección) |
| F4. Incentivos y control | 8 semanas | Guardianes Raft (openraft), DHT (libp2p), ledger de CU, hardening bizantino, benchmarks públicos | openraft y libp2p-rust; pool de throughput inspirado en Superfluid |

## 11.3 Riesgos de implementación

No determinismo de punto flotante entre GPUs: la auditoría compara activaciones Int8 con umbral de tolerancia, nunca floats crudos; el hash se calcula sobre la representación cuantizada.

Rendimiento CPU-only en el comité: aceptado y acotado: el planificador solo admite CPU de 8 hilos en K<=4 y modelos <=8B; el resto va a pools off-path.

Bootstrap de guardianes y adopción: arranque federado (lista de guardianes fundadores con arriendo y salida programada) y crédito inicial por onboarding verificado para resolver el arranque frío sin confianza permanente.

Complejidad del planificador: el determinismo por semilla del cliente y el registro de planes en el ledger convierten cada decisión de asignación en auditable a posteriori; se protege contra regresiones con los benchmarks de la F0.

# 12. Criterios de aceptación

Tabla 17. Verificación de los criterios de aceptación del encargo

| Criterio | Dónde se cumple | Resultado |
| --- | --- | --- |
| La ruta crítica de decode no supera K saltos justificados numéricamente | Secciones 3.2 y 10 | (K-1) saltos por ronda, K <= presupuesto x b / RTT; tablas 2 y 12 |
| La verificación no añade más latencia que su presupuesto | Sección 7.3 | 0 ms en ruta crítica; 2-5 % de cómputo async fuera de ruta |
| El crédito no puede inflarse sin detección y penalización | Sección 8.2 | Plan de quórum + receipts firmados + auditoría muestreada; P(no detectar) de la tabla 8 con escalada automática |
| Tokens correctos con un 30 % de nodos bizantinos | Secciones 7.2 y 9 | Auditores disjuntos por semilla del cliente, quórum 3f+1 filtrado, recomputo disjunto ante mismatch |
| Modo degradado con 5 nodos y RTT 100 ms | Sección 10.4 | 81,0 ms/token (GPU); 167,7 (CPU 8 h); 455,9 (CPU 1 h); nunca falla |

# 13. Referencias

Fuentes abiertas consultadas directamente durante este estudio (todas las URL fueron recuperadas y leídas en el proceso de verificación del capítulo 2):

[1] ggml-org/llama.cpp — tools/rpc README (backend RPC: TCP, pruebas de concepto, caché local, RDMA opcional). https://github.com/ggml-org/llama.cpp/blob/master/tools/rpc/README.md

[2] Patel, T. P. et al. — Distributed Adaptive Speculative Decoding (IEEE, 2026): -42 % de latencia E2E multi-GPU. https://ieeexplore.ieee.org/abstract/document/11459120

[3] Página del autor de DASD (aceleración 2,6-2,8x frente a decodificación autorregresiva). https://sivabayyavarapu.com/research/distributed-adaptive-speculative-decoding.html

[4] Guo, Y. et al. — SplitZip: Ultra Fast Lossless KV Compression for Disaggregated LLM Serving (arXiv 2605.01708). https://arxiv.org/abs/2605.01708

[5] Wan, Y. et al. — Turbo: Efficiently Serving Long-Context Large Language Models (SIGCOMM 2026). https://dl.acm.org/doi/10.1145/3789240.3829140

[6] Borzunov, A. et al. — Petals: Collaborative Inference and Fine-tuning of Large Models (arXiv 2209.01188; NeurIPS 2023). https://arxiv.org/abs/2209.01188

[7] Zhong, Y. et al. — DistServe: Disaggregating Prefill and Decoding for Goodput-optimized LLM Serving (OSDI 2024). https://arxiv.org/abs/2401.09670

[8] exo-explore/exo — tensor parallelism 1,8x/3,2x; FAQ de EXO Labs sobre RDMA sobre Thunderbolt 5. https://github.com/exo-explore/exo y https://exolabs.net/faq/what-is-rdma-over-thunderbolt-5

[9] Mesh-LLM/mesh-llm (GitHub) y Block: Buzz, sharing compute powered by MeshLLM. https://github.com/Mesh-LLM/mesh-llm y https://engineering.block.xyz/blog/buzz-sharing-compute-powered-by-meshllm

[10] SwarmLLM — inferencia P2P en navegador (WebGPU/WebRTC; 27B a ~2,5 tok/s). https://swarmllm.ai y https://ar-go.co/blog/ai-without-servers-browser-swarm-inference

[11] Rathnayaka, P. et al. — Superfluid: Local AI Server for Distributed LLM Inference (arXiv 2611.17753). https://arxiv.org/abs/2611.17753

[12] Tong, C. et al. — Efficient LLM Inference Service over Decentralized Environment (Parallax, arXiv 2509.26182). https://arxiv.org/abs/2509.26182

[13] b4rtaz/distributed-llama — nodo raíz que carga pesos y sincroniza estado. https://github.com/b4rtaz/distributed-llama

[14] r/LocalLLM — despliegue del RPC de llama.cpp sobre Internet público (múltiples round-trips por token; ~0,2 tok/s con RTT 30-80 ms). https://www.reddit.com/r/LocalLLM/comments/1sy46wy/

[15] Swarmbly AI — protocolo de fragmentación del problema citado en literatura académica (impuesto de coherencia no verificado). https://www.researchgate.net/publication/372915450

[16] Xinference — ficha de MiniMax-M2.5 (230B). https://inference.readthedocs.io/en/stable/models/builtin/llm/minimax-m2.5.html

[17] Documentación interna de exo sobre tensor parallelism y RDMA (comentarios de EXO Labs, 2026). https://x.com/exolabs/status/2002117326637051974
