# PREFILL_LIMITS.md — qué se puede prometer y qué no (v1.2, 2026-12-08)

**Regla del mandato:** no prometer milisegundos para 1M tokens; prometer decenas de segundos a MINUTOS cuando la física lo permita, y decir con números cuando no. Todos los números salen del mismo JSON que `PREFILL_BENCHMARKS.md`.

## 1. El límite físico que NO desaparece (S-48)

En cualquier esquema de atención cruzada de chunks (ring, jerárquico, gather), cada participante mueve Ω(bytes de `KV` del prompt) por su enlace. Con `KV` comprimida a splitzip4, la `KV` total es:

| Prompt | `KV` comprimida total | A 100 Mbps por nodo | A 1 Gbps | A 10 Gbps |
|---|---|---|---|---|
| 8K | 0.27 GB | 3 s | 0 s | 0 s |
| 32K | 1.09 GB | 11 s | 1 s | 0 s |
| 128K | 4.36 GB | 44 s | 4 s | 0 s |
| 1M | 33.28 GB | 5.5 min | 33 s | 3 s |

Consecuencia: los criterios de 30 s (128K) y 10 s (KV 1M) **requieren enlaces de ≥1 Gbps** en el pool. A 100 Mbps el orden es de minutos — y eso NO es un fallo del diseño: es la frontera de Shannon del enlace. KIVI ([arXiv 2402.02750]) muestra que bajar a 2-bit `KV` dividiría por 2 — con coste de calidad documentado; 2-bit queda FUERA del criterio por honestidad.

## 2. Evaluación honesta de los criterios del mandato (cota superior, S-47)

| Criterio | Red declarada | Resultado medido | Veredicto |
|---|---|---|---|
| TTFT 128K ≤ 30 s | 50 nodos, 10Gbps | 2.4 s (objetivo ≤ 30 s) | ✅ CUMPLE |
| TTFT 128K ≤ 30 s | 50 nodos, 1Gbps | 6.3 s (objetivo ≤ 30 s) | ✅ CUMPLE |
| TTFT 128K ≤ 30 s | 50 nodos, 100Mbps | 45.6 s (objetivo ≤ 30 s) | ❌ NO cumple a este ancho de banda |
| TTFT 1M ≤ 5 min | 100 nodos, 10Gbps | 2.1 min (objetivo ≤ 300 s) | ✅ CUMPLE |
| TTFT 1M ≤ 5 min | 100 nodos, 1Gbps | 3.0 min (objetivo ≤ 300 s) | ✅ CUMPLE |
| TTFT 1M ≤ 5 min | 100 nodos, 100Mbps | 11.4 min (objetivo ≤ 300 s) | ❌ NO cumple a este ancho de banda |
| TTFT 1M ≤ 5 min (50 nodos) | 50 nodos, 10Gbps | 2.7 min (objetivo ≤ 300 s) | ✅ CUMPLE |

- `KV` 1M tokens @100 nodos a 1 Gbps: **0.6 s** — el criterio de `KV` ≤ 10 s se cumple a ≥1 Gbps con 100 productores paralelos; a 100 Mbps NO (5.7 s).

## 3. Órdenes de magnitud vs un nodo (lo que SÍ se promete)

Un nodo de portátil/mini-PC (~0,8 TFLOPS, la clase `cpu` del pool) prefiliendo 128K tokens con `MoEV-Ref-M2` tardaría: 2×2.0e9×131072 FLOP ÷ 8e11 ≈ **10,9 min solo de pesos**, más la atención — y 1M tokens sería **~83 min solo de pesos** (más el problema de memoria del contexto: la `KV` fp16 de 1M tokens son 128 GB, imposibles en ese hardware). El `PPD` de 50-100 nodos con enlaces de 1-10 Gbps entrega lo mismo en segundos a minutos. Esa es la promesa de v1.2: **órdenes de magnitud, con números, no milisegundos**.

## 4. Lo que NO se puede prometer hoy (honestidad del mandato)

- **RTT de 50 ms × pasos de anillo**: con grupos grandes (GG=100) la latencia acumulada del anillo son segundos — el solapamiento (cota inferior) la oculta solo si los kernels lo implementan (vLLM/SGLang tienen la referencia; llama.cpp PR #27058 aún está abierta y sin merge, con el handoff sin ejercitar según sus propios revisores).

- **1M tokens a 30 s**: no con enlaces voluntarios de 100 Mbps; requiere ≥1 Gbps por productor o 2-bit `KV` (con coste de calidad). Se declara como requisito de red, no como propiedad del software.

- **Nodos CPU en el comité**: el scheduler heterogéneo los aparta de chunks grandes (correcto); en un pool SIN GPUs el `TTFT` lo domina la clase `cpu` — el benchmark lo muestra cambiando la mezcla (S-46).

- **Los números son del SIMULADOR con parámetros declarados (S-46)**: el modelo de coste es determinista y reproducible, pero la validación final en silicio (bench real con vLLM/SGLang + PR #27058 sobre RPC) queda para la integración — con el health check obligatorio de UPDATE_DESIGN.md §4.


[arXiv 2402.02750]: https://arxiv.org/abs/2402.02750

## 5. 264K de contexto (iter-27 T5 — pregunta del operador)

**Qué es esta tabla**: la KV **LOCAL sin comprimir** que un nodo necesita
en RAM para sostener 264K tokens de contexto con cada modelo. NO es la KV
comprimida del ring de la §1 (que mide TRANSFERENCIA de red, otra cosa).
Los totales FP16 son CONSTANTES DECLARADAS (pregunta del operador,
iter-27); la aritmética la hace `scripts/scaling_model.py` (`kv_264k`),
que verifica en código la coherencia de cuantización (q8_0 = FP16/2,
4-bit = FP16/4) y calcula los bytes/token implícitos:

| Modelo @264K (270.336 tokens) | FP16 | q8_0 | 4-bit | KB/tok FP16 |
|---|---|---|---|---|
| Ternary-Bonsai-2-9B | 8,4 GB | 4,2 GB | 2,1 GB | 30,3 |
| Qwen4-35B-A3B (MoE, A3B activos) | 5,3 GB | 2,6 GB | 1,3 GB | 19,1 |

**Recomendación**: Ternary-Bonsai-2-9B con **q8_0** — 4,2 GB de KV que
caben en la clase 8-10 GB RAM (con el GGUF Q2_0 del modelo, ~6 GB en
disco, paginado; el balanceo exacto RAM↔disco es de implementación).
Qwen4-35B-A3B con q8_0 (2,6 GB) es aún más ligera en KV por su GQA
agresivo — pero exige el FFI y la clase de hardware del perfil standard.

**Honestidad**: números de un MODELO (constantes declaradas + aritmética
verificada en código), NO una medición end-to-end — sostener 264K reales
exige hardware (bloqueo B-9). El límite físico de transferencia de la §1
sigue aplicando: 264K por el ring a 100 Mbps es del orden de ~1,5 min
(escala lineal de 44 s @128K), a 1 Gbps ~9 s.
