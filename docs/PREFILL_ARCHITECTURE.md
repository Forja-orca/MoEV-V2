# PREFILL_ARCHITECTURE.md — el prefill como núcleo de MoEV v1.2 (2026-12-08)

**Mandato:** convertir el prefill en el servicio principal de la red
voluntaria. La física manda: el prefill es **compute-bound y paralelizable**
por chunks; el decode es **memory-bound y secuencial**. MoEV v1.2 invierte la
jerarquía de v1.1: el `PPD` (Pool de Prefill Distribuido) es el plano con más
nodos y más carga; el comité de decode queda como **servicio de continuación
opcional** para generar respuestas cortas. Este documento es normativo para
v1.2; todo el código vive en el crate `moev-prefill` y los números en
`PREFILL_BENCHMARKS.md` (medidos, no prometidos).

## 1. Diseño del PPD (mandato C1)

Tres roles de nodo, elegidos por el operador EN EL ARRANQUE (perfil por
defecto: **prefill** — es el que mejor aprovecha hardware heterogéneo porque
es compute-bound):

| Rol | Recurso que aporta | Trabajo | Volumen esperado |
|---|---|---|---|
| **Prefill** | FLOPS (GPU de cómputo; no hace falta mucha VRAM) | Chunks de tokens: pesos + atención causal local | La mayoría del pool |
| **Decode** | Ancho de banda de memoria y baja latencia | Comité corto (K etapas) para generación opcional | Minoritario |
| **KV-storage** | RAM/disco | Cachear `KV` de contextos largos reutilizables [F2] | Opcional |

El CLI ya lo implementa: `moev profile set prefill|decode|both` (por defecto
`prefill`, persistido en `<data-dir>/profile` — verificado en esta iteración).
El perfil degradado a la baja por hardware medido se conserva de v1.1
(OPERATOR_EXPERIENCE.md §1). **Criterio del mandato C1 cumplido:** el
operador elige prefill/decode/ambos en el arranque y el default es prefill.

## 2. Chunked prefill distribuido con context parallelism (C2)

Un prompt de `LL` tokens se divide en chunks de `CC` tokens (8K por defecto,
hasta 32K — `chunk.rs`). Cada chunk se asigna a un nodo del pool con el
scheduler heterogéneo (`sched.rs::assign_het`): chunks ordenados por FLOPs
descendente, cada uno al nodo que minimiza `carga/flops` — disciplina de
goodput de [DistServe] y scheduler de dos fases estilo [Parallax-decentralizado].
Como la atención es causal, el chunk i solo necesita la `KV` de los chunks
anteriores: los chunks son independientes en cómputo local y se coordinan con
**ring attention** (`ring.rs`) para compartir la atención cruzada sin
serializarse ([arXiv 2310.01889], con variantes verificadas en
[DistFlashAttn] y [TokenRing/DoubleRing]).

La latencia resultante es `max(tiempo de chunk) + agregación`, **no**
`Σ(tiempo de chunk)` — la simulación lo verifica contra el contrafactual en
serie (`transfer.rs` expone ambos; la propiedad
`prop_transfer_paralela_menor_o_igual_que_serie` lo garantiza).

**El límite físico honesto** (desarrollado con números en
`PREFILL_LIMITS.md`): en ring attention cada nodo mueve `(GG-1) × kv_propio`
bytes — es decir, cada participante termina moviendo ≈ el tamaño TOTAL de la
`KV` del prompt por su enlace. Con `KV` comprimida a 32 KB/token (4-bit
`SplitZip`), un prompt de 128K mueve ~4 GB por nodo: a 100 Mbps eso son
~5,4 min y a 10 Gbps ~0,4 s. El criterio `TTFT ≤ 30 s @ 128K/50 nodos` se
cumple con enlaces ≥ 1 Gbps, no a 100 Mbps — se documenta, no se maquilla.

## 3. KV cache transfer optimizada (C3)

El prefill produce la `KV` **comprimida una sola vez** (`kv.rs`): `Int8`
(1 B/elem) o `SplitZip` 4-bit (0,5 B/elem, dos nibbles por byte, escala por
bloque de 512 elementos, redondeo half-away-from-zero con las mismas reglas
de determinismo S-34/R-3 que `moev-core`). La transferencia al comité de
decode o al cliente es **paralela entre los productores** de cada chunk
(`transfer.rs::parallel_time_s = max(bytes_i/bw_i) + RTT`), nunca en serie.
Si el usuario solo quiere el contexto procesado (RAG, resumen, búsqueda), la
`KV` comprimida se entrega y el cliente la usa localmente — sin generación,
sin comité.

El desglose medido para 1M tokens está en `PREFILL_BENCHMARKS.md` §KV
(33,3 GB con `SplitZip` exactos: 32,77 GB de datos + 0,51 GB de escalas —
`kv_tamanos_exactos_y_monotonos` prueba el número bit a bit).

## 4. Decode como servicio de continuación opcional (C4)

El comité de decode de v1.1 (BFT corto, especulación, receipts) **sigue
existiendo intacto** — no se toca `moev-core`. Lo que cambia es su papel: se
activa SOLO si el usuario pide generación. Como el prefill ya hizo el trabajo
pesado, el comité puede ser más corto (K pequeño) y la especulación más
agresiva: 1-2 etapas para "leer y responder corto". **La métrica principal
pasa a ser el `TTFT`** (time to first token = prefill + transferencia `KV` +
primer paso de decode); los tokens/por/segundo del decode quedan como
métrica secundaria (3-5 t/s, sin cambio — mandato C4).

## 5. Reutilización, no reinención (C5)

| Fuente | Qué tomamos | Estado de verificación |
|---|---|---|
| [llama.cpp PR #27058] "server: add disaggregated prompt prefill over RPC" | Backend RPC del `PPD` para prefill disagregado (--prefill-node) | ✅ PR verificada en GitHub: EXISTE, **abierta, sin merge** (supersede #25675, issue #21266). La citamos con ese estado exacto: un revisor retiró un reporte de corrupción y señaló que el handoff "aún no se ha ejercitado" — la integramos como backend experimental con health check obligatorio (UPDATE_DESIGN.md §4) |
| [vLLM] (V1 engine) | Kernels de chunked prefill (activado por defecto en V1) | ✅ docs.vllm.ai |
| [SGLang] | `--chunked-prefill-size` como referencia de semántica de chunking | ✅ server arguments doc |
| [Mooncake] | Modelo disagregado KVCache-centric + transferencia de `KV` | ✅ arXiv 2407.00079 |
| [DistServe] | Scheduler por goodput prefill/decode | ✅ arXiv 2401.09670 / OSDI'24 |
| [Parallax decentralizado] | Selección por latencia en red descentralizada | ✅ arXiv 2509.26182 |
| [Ring Attention] | Esquema de anillo para atención cruzada de chunks | ✅ arXiv 2310.01889 |
| [DistFlashAttn] | Atención distribuida memory-efficient | ✅ arXiv 2310.03294 |
| [KIVI] | Límite físico de cuantización agresiva de `KV` (2-bit) | ✅ arXiv 2402.02750 |

## 6. Mapa del código (crate `moev-prefill`)

| Módulo | Responsabilidad | Invariante probado |
|---|---|---|
| `chunk.rs` | Plan de chunks causal (`LL` → chunks ≤ `CC`) | Suma de chunks = `LL` SIEMPRE (proptest 256 casos) |
| `kv.rs` | `Int8` / `SplitZip` 4-bit con escala por bloque | Roundtrip con error ≤ escala/2; tamaños exactos 1M tokens |
| `ring.rs` | Coste del anillo (cota sup/inf) y FLOPs | Cota inferior ≤ superior; monotonía en ancho de banda |
| `transfer.rs` | Transferencia paralela vs contrafactual en serie | paralela ≤ serie (proptest) |
| `sched.rs` | Asignación LPT homogénea + heterogénea | Todo chunk asignado exactamente una vez |
| `sim.rs` | Simulador determinista extremo a extremo | Misma semilla → mismos bits; `TTFT` ≥ cada componente |
| `bin/bench-prefill` | Matriz reproducible (JSON con semilla) | 36 puntos por configuración |

## 7. Fuentes (todas abiertas y verificadas en la iteración v1.2)

- [llama.cpp PR #27058]: https://github.com/ggml-org/llama.cpp/pull/27058
- [vLLM V1 guide]: https://docs.vllm.ai/en/v0.13.0/usage/v1_guide
- [SGLang server args]: https://sgl-project.github.io/advanced_features/server_arguments.html
- [Mooncake]: https://arxiv.org/abs/2407.00079 · código: https://github.com/kvcache-ai/Mooncake
- [DistServe]: https://arxiv.org/abs/2401.09670 · OSDI'24: https://www.usenix.org/system/files/osdi24-zhong-yinmin.pdf
- [Parallax decentralizado]: https://arxiv.org/abs/2509.26182
- [Ring Attention]: https://arxiv.org/abs/2310.01889
- [DistFlashAttn]: https://arxiv.org/abs/2310.03294
- [TokenRing/DoubleRing]: https://arxiv.org/html/2412.20501v1
- [KIVI]: https://arxiv.org/abs/2402.02750

[llama.cpp PR #27058]: https://github.com/ggml-org/llama.cpp/pull/27058
[vLLM V1 guide]: https://docs.vllm.ai/en/v0.13.0/usage/v1_guide
[SGLang server args]: https://sgl-project.github.io/advanced_features/server_arguments.html
[Mooncake]: https://arxiv.org/abs/2407.00079
[DistServe]: https://arxiv.org/abs/2401.09670
[Parallax decentralizado]: https://arxiv.org/abs/2509.26182
[Ring Attention]: https://arxiv.org/abs/2310.01889
[DistFlashAttn]: https://arxiv.org/abs/2310.03294
[TokenRing/DoubleRing]: https://arxiv.org/html/2412.20501v1
[KIVI]: https://arxiv.org/abs/2402.02750
