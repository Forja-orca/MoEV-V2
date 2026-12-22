# ITER-56 · Fase A — Diagnóstico de la brecha motor–economía

- **Estado**: Completo (solo lectura; sin cambios de código).
- **Fecha**: 2026-12-23
- **Rama**: `iter-56a` (base `main` `7cfe2f2`).
- **Complementa**: [`ADR-023-fair-cluster-economics.md`](ADR-023-fair-cluster-economics.md) (Fase B).
- **Principio epistémico**: cada cifra procede del código fuente o de un log real en `moev/evidence/`, con aritmética ejecutada en Python (nada estimado a mano). Las discrepancias con resúmenes previos o con cifras declaradas se señalan explícitamente.

---

## 1. Resumen ejecutivo

MoEV tiene hoy **dos mitades desconectadas**:

1. **Motor distribuido (`iter-46` / `iter-47`, `ggml-rpc-server` + `llama-server --rpc --split-mode layer`)**: reparte capas entre procesos worker y mantiene el modelo fuera del coordinador (`PM = 134,9 MB` en `OLMoE-1B-7B` y `PM = 317,2 MB` en `gpt-oss-20b`, frente a `~4,3 GB` y `~11,4 GB` en los workers).
2. **Capa económica (`crates/moev-core/src/credit.rs`, `iter-16 T7` / `iter-27 T6`)**: sigue midiendo `CU` por **tokens verificados × `w_modelo` × `w_rol`** sobre un único `node_id`, sin noción de clúster ni de `resource-hour` (`RH`).

Consecuencias verificadas:

- En la referencia publicada de `iter-27 T6` (`evidence/T6-economia-aporte.log`, `DESIGN_CREDIT_LEDGER.md §7`, cifras declaradas de *Ternary-Bonsai-2-9B*): **Prefill = `1.152,0 CU/h` (`80,00 h/h`)**, **Decode = `8,6 CU/h` (`0,60 h/h`)**, **Coordinador = `30,0 CU/h` (`2,08 h/h`)** → ratio **Prefill/Decode = `133,95×`** (y `16 GB` prefill vs `2 GB` coordinador = **`38,40×`**).
- En los **logs reales de CPU con prompts cortos** (`iter-44..47`, `iter-54b`, `24–105` tokens de prompt): la brecha medida ya es de **`1,80×` a `4,22×`** a favor de prefill, y en contexto largo simulado (`MoEV-Ref-M2`, `32K/128K` en `ROTACION_FRACTAL.md`) escala a **`347,7×–355,3×`**.
- **Objetivo `ADR-023`**: sustituir la unidad económica por **`resource-hour` (`RH`) derivada de tokens verificados ÷ rendimiento calibrado `ρ_ref`** (nunca por reloj de pared auto-reportado), llevando el ratio Prefill/Decode a **`1,00 : 1,00`** (`0,95 h/h` netos tras tasa de seguridad del `5 %`, `1,00 h/h` brutos) y convirtiendo al **clúster** en unidad económica de primera clase.

---

## 2. Estado actual del código (`credit.rs`, `bridge.rs`, `storage.rs`)

### 2.1 Fórmulas actuales (`crates/moev-core/src/credit.rs:81-97`)

- `cu_emitido_milli(tokens_verificados, w_modelo, w_rol) = tokens_verificados × w_modelo × w_rol / 1_000_000` (truncamiento entero hacia abajo; `1 CU = 1.000 mCU`).
- `cu_consumido_milli(tokens_generados, w_modelo) = tokens_generados × w_modelo / 1_000`.
- `w_modelo` (per-mille): `M8B = 400`, `M20B = 1.000`, `M230B = 8.000` (`SUPUESTOS.md S-16` añade `40B = 2.000` en diseño, aún no presente en el enum `WeightsModel`).
- `w_rol` (per-mille): `Decode = 1.000`, `Prefill = 800`, `Frio = 300`, `Auditoria = 1.200`.

### 2.2 Confirmación de la brecha de clúster

Verificado mediante búsqueda en `crates/moev-core/src/` y `crates/moev-gateway/src/`:

1. **No existe `cluster_id` ni cuenta de clúster** en `credit.rs` ni en `bridge.rs`. `CreditEntry` (`credit.rs:108-127`) solo contiene `node_id: u64` (un único nodo).
2. **No existe `HardwareClass` ni `resource-hour`** en `credit.rs`.
3. **No existe reparto proporcional entre workers + bonus de coordinación**; el gateway (`bridge.rs:222-231`) solo invoca `cu_consumido_milli` y `cu_emitido_milli(..., Rol::Decode)`.
4. **`SessionLog` (`crates/moev-core/src/storage.rs`)** solo usa los tipos:
   - `kind = 0`: receipt JSON (`bridge.rs:440`) / receipt binario (`moev-node/src/main.rs:201`).
   - `kind = 1`: registro de aporte/cuota (`bridge.rs:315, 454`).
   - `kind = 2`: débito/liquidación de cuota (`bridge.rs:369, 401`) / raíz (`moev-node/src/main.rs:203`).
   - **`kind = 3` está libre** para `cluster_credit` (Fase D).

---

## 3. Baseline declarado (`iter-27 T6`)

Fuente: `docs/DESIGN_CREDIT_LEDGER.md §7` y `evidence/T6-economia-aporte.log` (referencia de consumo: `MoE-8B @ 10 tok/s × 0,4 = 14,4 CU/h`; `MoE-20B @ 4 tok/s × 1,0 = 14,4 CU/h`):

| Rol (T6, *Ternary-Bonsai-2-9B* declarado) | CU/h emitidas | `h` de uso por `1 h` aportada (vs `14,4 CU/h`) | `tok/s` implícitos (si `w = 1,0`) |
|---|---:|---:|---:|
| Prefill (`w_rol = 800‰`) | `1.152,0` | **`80,00 h/h`** | `400,0 tok/s` |
| Decode (`w_rol = 1.000‰`) | `8,6` | **`0,60 h/h`** | `2,39 tok/s` |
| Coordinador (DHT+HotStuff+auditoría) | `30,0` | **`2,08 h/h`** | n/a |

- Ratio **Prefill / Decode** (T6): `1.152,0 / 8,6 =` **`133,95×`** (ratio implícito de `tok/s`: `167,4×`).
- Ratio **16 GB (prefill) / 2 GB (coordinador)** (T6): `1.152,0 / 30,0 =` **`38,40×`**.
- Nota honesta: `T6-economia-aporte.log` aclara que `1.152 / 8,6 / 30 CU/h` son entradas declaradas para *Ternary-Bonsai-2-9B* (sin entrada propia en `WeightsModel`), no mediciones con receipts.

---

## 4. Evidencia real medida (`iter-44..47`, `iter-54b`)

Hardware común: `DESKTOP-5KSRV3I`, CPU `Intel Xeon E5-2680 v4 @ 2,40 GHz` (sin GPU), `llama.cpp` commit `7de1119fa`, transporte **loopback TCP (`127.0.0.1`)**.

### 4.1 Tabla de tokens/hora y CU/hora bajo la fórmula legacy (`credit.rs`)

> Convención de tasas agregadas: `llama-server` calcula `eval tok/s` como `(n_eval − 1) / eval_s` porque el primer token se contabiliza en `prompt eval`. La tabla usa la suma de intervalos entre todas las tareas del log (`Σ prompt_tokens / Σ prompt_ms` y `Σ (n_eval − 1) / Σ eval_ms`), y se acompaña del rango reportado por tarea.

| Escenario (evidencia) | `w_modelo` | `pp` agg (`tok/s`) | `pp` (`tok/h`) | `tg` agg (`tok/s`) | `tg` (`tok/h`) | `pp` legacy (`CU/h`) | `tg` legacy (`CU/h`) | Ratio `pp/tg` | `pp` `h/h`* | `tg` `h/h`* |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `OLMoE-1B-7B` single (`iter44`) | `400‰` | `72,52` | `261.072` | `19,47` | `70.092` | `83,54` | `28,04` | **`2,98×`** | `5,80` | `1,95` |
| `OLMoE-1B-7B` 2w RPC (`iter46`) | `400‰` | `37,46` | `134.856` | `16,66` | `59.976` | `43,15` | `24,00` | **`1,80×`** | `3,00` | `1,67` |
| `gpt-oss-20b` single (`iter45`) | `1.000‰` | `28,19` | `101.484` | `5,72` | `20.592` | `81,20` | `20,60` | **`3,94×`** | `5,64` | `1,43` |
| `gpt-oss-20b` single (`iter54b`) | `1.000‰` | `47,33` | `170.388` | `8,98` | `32.328` | `136,30` | `32,33` | **`4,22×`** | `9,47` | `2,24` |
| `gpt-oss-20b` 2w RPC (`iter47`) | `1.000‰` | `20,00` | `72.000` | `6,28` | `22.608` | `57,61` | `22,60` | **`2,55×`** | `4,00` | `1,57` |
| `Qwen3-30B-A3B` single (`iter45`) | `1.000‰` | `19,65` | `70.740` | `6,47` | `23.292` | `56,59` | `23,28` | **`2,43×`** | `3,93` | `1,62` |

*\*`h/h` expresado frente a la referencia histórica `14,4 CU/h` de `iter-27 T6`. Rangos por tarea reportados por `llama-server`: `OLMoE` single `47,30–107,69` pp / `17,28–24,18` tg; `OLMoE` 2w RPC `29,60–42,73` pp / `13,52–16,82` tg; `gpt-oss-20b` single `iter45` `23,96–31,80` pp / `4,77–6,37` tg; `gpt-oss-20b` single `iter54b` `46,51–48,50` pp / `8,78–9,18` tg; `gpt-oss-20b` 2w RPC `18,75–20,64` pp / `5,83–6,62` tg; `Qwen3-30B-A3B` single `12,62–27,73` pp / `6,41–6,62` tg.*

### 4.2 Simulación de contexto largo (`MoEV-Ref-M2`, `ROTACION_FRACTAL.md`)

En prompts largos (donde prefill escala paralelamente y decode sigue siendo secuencial), la distorsión legacy se dispara aún más:

| Prompt simulado (`MoEV-Ref-M2`) | `E[S]` (doc) | `pp` (`tok/s`) | `pp` legacy (`CU/h`, `w=1,0`) | vs decode RPC `6,5 tok/s` (`23,4 CU/h`) | `h/h` vs T6 (`14,4 CU/h`) |
|---|---:|---:|---:|---:|---:|
| `32K` (`32.768` tok) | `11,6 s` | `2.824,8` | `8.135,5` | **`347,7×`** | `565,0 h/h` |
| `128K` (`131.072` tok) | `45,4 s` | `2.887,0` | `8.314,7` | **`355,3×`** | `577,4 h/h` |

*Estos valores de `MoEV-Ref-M2` provienen del simulador declarado en `SUPUESTOS.md S-46`, no de GPU física.*

### 4.3 Correcciones epistémicas respecto al enunciado de `iter-56`

Al contrastar el enunciado con los logs en disco se detectan **tres matices que deben quedar por escrito**:

1. **`24,63 tok/s` NO es `Qwen3-30B-A3B`**: en `docs/historial/LEDGER-iter43-entrada-20261221.md:53`, `24,63 tok/s` corresponde a **`OLMoE-1B-7B` en CPU**. En `evidence/iter45-qwen3-30b-a3b-real.log`, `Qwen3-30B-A3B` midió **`6,41–6,62 tok/s`** en eval (y `12,62–27,73 tok/s` en prompt eval).
2. **`Qwen3-30B-A3B` aún no tiene log de 2 workers RPC**: solo `olmoe-7b` (`iter-46`) y `gpt-oss-20b` (`iter-47`) se han ejecutado con `ggml-rpc-server`. `Qwen3-30B-A3B` (`18.556.685.824 B`) se ha verificado únicamente en single-node (`iter-45`).
3. **RTT real entre workers**: `iter-46` y `iter-47` corrieron en **un único host Windows por loopback TCP (`127.0.0.1`)**, NO en máquinas físicas separadas en LAN/WAN. Los logs no registran un ping/RTT separado (orden loopback `< 1 ms`). No se inventa ninguna cifra de RTT LAN.

### 4.4 Reparto de capas y memoria medido en `ggml-rpc-server` (`iter-46`, `iter-47`)

| Modelo RPC (2 workers loopback) | Capas offloaded | `RPC0` (`127.0.0.1:50052`) | `RPC1` (`127.0.0.1:50053`) | Coordinador `llama-server` | Splits / nodos |
|---|---:|---|---|---|---:|
| `OLMoE-1B-7B` (`iter46`) | `17/17` | pesos `2.165,91 MiB` · KV `72,00 MiB` · compute `116,12 MiB` (PM `2.382,5 MB`, CPU `20,06 s`) | pesos `1.795,45 MiB` · KV `56,00 MiB` · compute `80,10 MiB`* (PM `1.958,7 MB`, CPU `17,16 s`) | `CPU_Mapped` `55,27 MiB` · compute `44,13 MiB` (**PM `134,9 MB`**, CPU `7,62 s`) | `3` / `937` |
| `gpt-oss-20b` (`iter47`) | `25/25` | pesos `5.613,03 MiB` · KV `38,00 MiB` · compute `164,28 MiB` (PM `5.855,1 MB`, CPU `106,09 s`) | pesos `5.336,32 MiB` · KV `34,00 MiB` · compute `113,64 MiB`* (PM `5.520,5 MB`, CPU `96,44 s`) | `CPU_Mapped` `586,82 MiB` · compute `68,54 MiB` (**PM `317,2 MB`**, CPU `21,42 s`) | `3` / `1.353` |

*\*En `common_memory_breakdown_print` el log estimó `96 MiB` y `136 MiB` de compute en `RPC1`; `sched_reserve` reservó efectivamente `80,10 MiB` y `113,64 MiB`. En ambos modelos los pesos residen en los workers (`RPC0`+`RPC1`), confirmando el diseño del coordinador ligero.*

### 4.5 `cluster_llama_rpc.py` y ley de latencia

`scripts/cluster_llama_rpc.py` (endurecido en `iter-54b`) genera planes con `--split-mode layer` obligatorio (rechaza `tensor` en LAN/WAN), allowlist explícita RFC1918/ULA/link-local/CGNAT/loopback (sin `ip.is_private`), túnel SSH opcional y `q8_0` KV por defecto. Coincide con la ley fundacional `T_token ≈ Σ(t_cómputo) + (N − 1)·(RTT + t_transmisión)`: añadir nodos pequeños aumenta `N`, por lo que `iter-46` cae de `19,47 → 16,66 tok/s` en `OLMoE` (`−14,4 %`) y de `72,52 → 37,46 tok/s` en `pp` (`−48,3 %`) incluso en loopback por overhead de serialización y `splits = 3`.

---

## 5. Tasa de recurso implícita actual (`CU/h` por `RH`)

Si asignamos `1 RH/h` al coordinador (`H = 1,0`), `1,5 RH/h` a `Worker8GB`, `2,0 RH/h` a `Worker8GB_VRAM4` y `3,0 RH/h` a `Worker16GB_VRAM8`, los sistemas actuales producen estas tasas dispares por **`resource-hour`**:

| Rol / escenario legacy | `H` supuesto (`RH/h`) | `CU/h` legacy | **`CU/h` por `1 RH`** | Ratio frente a Decode `T6` (`5,73 CU/RH`) |
|---|---:|---:|---:|---:|
| Prefill `T6` (16 GB, declarado) | `3,0` | `1.152,0` | **`384,00`** | **`67,0×`** |
| Prefill `MoEV-Ref-M2 128K` (simulado, `16 GB+8 GB`) | `3,0` | `8.314,7` | **`2.771,57`** | **`483,7×`** |
| Decode `T6` (8 GB, declarado) | `1,5` | `8,6` | **`5,73`** | `1,00×` |
| Coordinador `T6` (2 GB, sin pesos) | `1,0` | `30,0` | **`30,00`** | `5,24×` |
| `gpt-oss-20b` 2w RPC `pp` (`iter47`, `5 RH`) | `5,0` | `57,61` | **`11,52`** | `2,01×` |
| `gpt-oss-20b` 2w RPC `tg` (`iter47`, `5 RH`) | `5,0` | `22,60` | **`4,52`** | `0,79×` |

**Conclusión de la Fase A**: el mecanismo legacy basado en tokens no es calibrable con un solo factor `w_rol` estático, porque el cociente `pp_tok/s ÷ tg_tok/s` varía en **dos órdenes de magnitud** según la longitud de prompt y el hardware (`1,8×` en prompts cortos de 20 tokens en CPU → `167×` en `T6` → `355×` en contexto `128K`). La **única** base estable y justa es **pagar y acreditar por `resource-hour` calibrada (`RH`)**, objeto de [`ADR-023-fair-cluster-economics.md`](ADR-023-fair-cluster-economics.md).

---

## 6. Checklist de aceptación — Fase A

- [x] Tabla de `CU/h` por rol con números reales (`§4.1`) y baseline `T6` (`§3`).
- [x] Tabla de `tokens/h` por rol con números reales (`§4.1`).
- [x] Ratio actual (`133,95×` en `T6`, `1,80×–4,22×` en CPU corto, `347,7×–355,3×` en `32K/128K` simulado) vs objetivo (`1,00 : 1,00`).
- [x] Confirmación en código de que la economía no reconoce clústeres ni `resource-hour` (`§2.2`).
- [x] Discrepancias con el enunciado (`24,63 tok/s`, ausencia de RPC en `Qwen3-30B-A3B`, loopback vs LAN) documentadas sin maquillar (`§4.3`).
- [x] Sin cambios de código en esta fase.
