# Evidencia de clúster RPC real — `iter-56d` (`gpt-oss-20b` y `Qwen3-30B-A3B`)

- **Log canónico**: [`../evidence/iter56d-rpc-cluster-real.log`](../evidence/iter56d-rpc-cluster-real.log) (`47.302 B`, LF, `CR=0`, `sk_moev_occurrences=0`)
- **Pin SHA-256 (#17 en `ci-raiz.yml`)**: `271664c273a31e0d9f225d0f2aa08fa56eb3ed2ad9168cabdb83398722419f1b` ([`../pins/ITER56_CLUSTER_PROOF.sha256`](../pins/ITER56_CLUSTER_PROOF.sha256))
- **Gateway medido**: `moev-gateway iter-56e-hardened` (`PM_MB = 4,2 MB`, `WS_MB = 9,5 MB`)
- **Hardware**: `2× Intel(R) Xeon(R) CPU E5-2680 v4 @ 2.40GHz` (`28` núcleos físicos / `56` lógicos), `223,88 GB` RAM total (`~62,8 GB` libres), CPU sin GPU, `-t 16 -tb 16 --ctx-size 2048`.

> **Declaración epistémica explícita (alcance real)**
> - **Multi-proceso sobre TCP loopback en UNA sola estación física Windows** (`127.0.0.1:50052` + `127.0.0.1:50053` → `llama-server :8094` → `moev-gateway :8095`), **NO** 2+ máquinas físicas separadas en LAN/WAN.
> - El registro `SessionLog kind = 3` (`CLCR1`) se emite con `shards_merkle_root = 0x00…00` porque `ggml-rpc` aún no devuelve receipts firmados por shard desde cada worker remoto.
> - El GGUF original `D:/Models/lmstudio-community/gpt-oss-20b-GGUF/gpt-oss-20b-MXFP4.gguf` se abrió en **solo lectura** (`12.109.565.632 B`, `mtime = 1756766331` antes y después, `gguf_original_unchanged=1`).
> - Esta ejecución **cierra el hueco de log RPC faltante de `Qwen3-30B-A3B`** documentado en [`ITER56_DIAGNOSTICO.md`](ITER56_DIAGNOSTICO.md).

---

## 1. Comparativa *single-node* vs clúster de 2 workers RPC loopback (`-t 16`)

| Modelo (GGUF) | Modo | Coord `llama-server` `PM_MB` | Worker 1 `PM_MB` (`model buffer`) | Worker 2 `PM_MB` (`model buffer`) | Gateway `PM_MB` | `eval_avg` (`tok/s`) | `prompt_eval_avg` (`tok/s`) | Grafo / Capas |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| `gpt-oss-20b` (`12,11 GB`, Harmony) | Single-node | `10.120,7 MB` | — | — | `4,2 MB` | **`7,21`** (`[7,55, 7,09, 6,99]`) | `33,98` | `1353` nodos, `splits=1`, `25/25` (`CPU_REPACK 9.682 MiB`) |
| `gpt-oss-20b` (`12,11 GB`, Harmony) | **2w RPC loopback** | **`318,1 MB` (`−96,9 %`)** | `5.854,9 MB` (`5.613,03 MiB`) | `5.520,9 MB` (`5.336,32 MiB`) | `4,2 MB` | **`3,71`** (`[3,63, 3,77, 3,74]`) | `20,63` | `1353` nodos, `splits=3`, **`25/25` offloaded** |
| `qwen3-30b-a3b` (`18,56 GB`, ChatML) | Single-node | `13.969,0 MB` | — | — | `4,2 MB` | **`9,32`** (`[8,58, 9,86, 9,52]`) | `29,60` (`[17,54, 39,08, 32,19]`) | `3033` nodos, `splits=1`, `49/49` (`CPU_REPACK 13.432,50 MiB`) |
| `qwen3-30b-a3b` (`18,56 GB`, ChatML) | **2w RPC loopback** (`16 MiB` stack) | **`271,4 MB` (`−98,1 %`)** | `9.266,2 MB` (`8.975,63 MiB`) | `8.794,8 MB` (`8.548,79 MiB`) | `4,2 MB` | **`5,12`** (`[3,36, 5,31, 6,70]`) | `25,45` (`[23,96, 31,39, 21,01]`) | `3033` nodos, `splits=3`, **`49/49` offloaded** |

### Lectura honesta de la física medida

1. **Tesis de memoria confirmada**: *"nadie carga el modelo solo"*. El coordinador pasa de **`10,12 GB` → `318,1 MB` (`−96,9 %`)** en `gpt-oss-20b` y de **`13,97 GB` → `271,4 MB` (`−98,1 %`)** en `qwen3-30b-a3b`. Un coordinador modesto puede orquestar modelos de `12–18+ GB` repartiendo pesos y caché KV entre workers.
2. **Coste honesto de latencia en CPU loopback**: en los 2 modelos, el split RPC en la misma CPU reduce `eval_avg` en `~45–49 %` (`7,21 → 3,71` y `9,32 → 5,12 tok/s`) porque `ggml-rpc` desactiva el layout `CPU_REPACK` local y añade 2 saltos TCP/serialización por token. Cuando la RAM de un solo nodo basta, *single-node* gana en latencia; cuando el modelo excede la RAM individual, el clúster lo hace **posible**.
3. **Resolución de contexto / plantilla**:
   - `gpt-oss-20b` Harmony (`reasoning_effort=low`): `req1="4"`, `req2="7"`, `sse="red, blue, yellow"`, `no_channel_or_think_leak=1`, `transparency_tree_size=3`.
   - `qwen3-30b-a3b` ChatML (`enable_thinking=false`): `req1="Four"`, `req2="7"`, `sse="Red, Blue, Yellow"`, `no_channel_or_think_leak=1`, `transparency_tree_size=3`.

### 1.1 Requisitos mínimos de hardware por máquina física (derivados de `PM_MB` medido)

| Modelo (GGUF) | `PM_MB` medido total (coord + workers) | Coordinador (solo orquestación + `moev-gateway`) | Topología mínima real de workers |
| --- | ---: | --- | --- |
| `olmoe-7b` Instruct (`4,21 GB`, `iter-46`) | `~4,3 GB` | `≥ 2 GB` RAM libre | **1×8 GB** o **2×4 GB** |
| `gpt-oss-20b` MXFP4 (`12,11 GB`, `iter-56d`) | `11.693,9 MB` (`318,1 + 5.854,9 + 5.520,9`) | `≥ 2 GB` RAM libre (`318 MB` `llama-server` + `4,2 MB` gateway) | **2×8 GB** (con margen ~`2,1–2,5 GB` para SO/KV por worker) |
| `qwen3-30b-a3b` Q4_K_M (`18,56 GB`, `iter-56d`) | `18.332,4 MB` (`271,4 + 9.266,2 + 8.794,8`) | `≥ 2 GB` RAM libre (`271 MB` `llama-server` + `4,2 MB` gateway) | **2×12 GB** o **3×8 GB** (**NO cabe en 2×8 GB**: `9,27` y `8,79 GB` `PM_MB` superan `8 GB` por worker) |

> **Nota**: con `ctx_size > 2048` o sin `-ctk q8_0 -ctv q8_0`, añade margen adicional para caché KV y buffers de cómputo en cada worker.

---

## 2. Hallazgo real de producción en Windows: `STATUS_STACK_OVERFLOW` (`0xC00000FD`)

Durante la primera ejecución de `qwen3-rpc-2w` con los binarios MSVC pineados (`build-rpc/bin/Release/{llama-server,ggml-rpc-server}.exe`):

- El servidor cargó **todas las 48 capas (`49/49` offloaded)** y reservó el grafo (`3033` nodos, `splits = 3`) en `1 m 46 s`, pero terminó con **`3221225725` (`0xC00000FD`, `STATUS_STACK_OVERFLOW`)** justo tras `llama threadpool init` (tanto con warmup por defecto como con `--no-warmup -np 1`).
- La inspección directa de la cabecera PE32+ confirmó la causa raíz: ambos binarios MSVC tienen **`SizeOfStackReserve = 1.048.576 B` (`1,00 MiB`)**, frente a `8 MiB` habituales en Linux.
- **Solución verificada sin tocar los binarios originales**: en una copia temporal en scratch (`SizeOfStackReserve = 16 MiB`, `16.777.216 B`), `qwen3-rpc-2w` arrancó, sirvió las 3 peticiones (no-stream, multi-turno y SSE) y cerró limpiamente en **`2 m 04 s`**.
- **Recomendación para operadores Windows**: compilar `llama-server` y `ggml-rpc-server` con flag de enlazador MSVC `/STACK:16777216` al servir modelos MoE profundos (`≥ 40` capas) vía `ggml-rpc`.

---

## 3. Verificación binaria `SessionLog kind = 3` (`CLCR1`) y conservación exacta

Decodificación directa desde el fichero `.moevlog` real (verificando cabecera `MOEVLOG1`, `CRC-32` por frame, magia `CLCR1`, cero bytes sobrantes y `gross == net_pool + fee`, `fee == floor(gross × 50 / 1000)`, `net_pool == Σ shares + dust`):

| Caso | Petición | `gross` (mCU) | `fee` (mCU) | `net_pool` (mCU) | `coord_bonus` (mCU) | Coord `node 0` | Worker 1 `node 1` | Worker 2 `node 2` | `dust` (mCU) | Conservación |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| `gptoss-rpc-2w` | `req1` (`16` tok) | `16` | `0` | `16` | `1` | `4` | `5` | `5` | `2` | `4+5+5+2+0 = 16` ✓ |
| `gptoss-rpc-2w` | `req2` (`15` tok) | `15` | `0` | `15` | `0` | `3` | `5` | `5` | `2` | `3+5+5+2+0 = 15` ✓ |
| `gptoss-rpc-2w` | `req3` SSE (`27` tok) | `27` | `1` | `26` | `0` | `6` | `9` | `9` | `2` | `6+9+9+2+1 = 27` ✓ |
| `qwen3-rpc-2w` | `req1` (`2` tok) | `2` | `0` | `2` | `0` | `0` | `0` | `0` | `2` | `0+0+0+2+0 = 2` ✓ |
| `qwen3-rpc-2w` | `req2` (`2` tok) | `2` | `0` | `2` | `0` | `0` | `0` | `0` | `2` | `0+0+0+2+0 = 2` ✓ |
| `qwen3-rpc-2w` | `req3` SSE (`6` tok) | `6` | `0` | `6` | `0` | `1` | `2` | `2` | `1` | `1+2+2+1+0 = 6` ✓ |

**Lectura del redondeo entero**: en micro-peticiones de `2–27 mCU`, el polvo entero (`1–2 mCU`) absorbe exactamente la fracción sobrante y se destina a `τ_arranque`, garantizando **cero inflación** incluso a escalas mínimas. En sesiones sostenidas (`187.200 mCU` / `8×8 GB`, `360.000 mCU` / `16×8 GB`), `dust_milli = 8 mCU` (`< 0,005 %`).
