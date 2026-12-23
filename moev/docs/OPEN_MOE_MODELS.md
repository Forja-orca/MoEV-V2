# Modelos MoE de licencia libre para MoEV (`config/models.toml`)

Objetivo del proyecto: permitir que cualquier escuela, comunidad o persona con
hardware antiguo o reciclado pueda unirse y ejecutar **al menos 3 modelos MoE de
licencia permisiva (Apache-2.0)** sin depender de una GPU de centro de datos.

## 1. Los 3 modelos MoE principales (Apache-2.0) + tier federado

| ID en gateway | Repositorio oficial | Licencia | Total / Activos | Tamaño GGUF aprox. | Nodos 2 GB (útil 1,25 GB) | Nodos 8 GB (útil 4,8 GB) | Rol en MoEV |
|---|---|---|---:|---:|---:|---:|---|
| `olmoe-7b` (`tiny`) | `allenai/OLMoE-1B-7B-0924-Instruct` | **Apache-2.0** | 7B / **1B** | 4,21 GB reales (`Q4_K_M`) | 4 | 1 | **Borde / entrada**: portátiles antiguos, 4–6 GB RAM. Pesos, código y datos abiertos (Ai2). **Verificado en disco local y servido como chat instruct por llama-server tras moev-gateway con chat template (2026-12-22)**. |
| `gpt-oss-20b` (`standard`) | `openai/gpt-oss-20b` | **Apache-2.0** | 21B / **3,6B** | 12,11 GB reales (`MXFP4`) | 12 | 3 | **Cluster doméstico rápido**: excelente relación calidad/RAM en 3 nodos de 8 GB. **Verificado en disco local (original de `D:/Models`, solo lectura) y servido con plantilla Harmony por llama-server tras moev-gateway (2026-12-22)**. |
| `qwen3-30b-a3b` (`standard`) | `Qwen/Qwen3-30B-A3B` | **Apache-2.0** | 30,5B / **3,3B** | 18,56 GB reales (`Q4_K_M`) | 16 | 4 | **Razonamiento / código**: 3,3B activos → inferencia ágil en 4 PCs reciclados de 8 GB. **Verificado en disco local y servido con plantilla ChatML (sin thinking) por llama-server tras moev-gateway (2026-12-22)**. |
| `qwen3-235b-a22b` (`high`, bonus) | `Qwen/Qwen3-235B-A22B` | **Apache-2.0** | 235B / **22B** | ~80–130 GB (3–4 bit) | 96 | 24 | **Federación comunitaria**: inteligencia frontera repartida en 24 nodos de 8 GB. |

## 2. Modelo de verificación local (CI / smoke-test determinista)

- `Qwen/Qwen2.5-0.5B-Instruct-GGUF` (`Q2_K`, **395,8 MiB**, sha256
  `9ee36184e616dfc76df4f5dd66f908dbde6979524ae36e6cefb67f532f798cb8`).
- **Único modelo con prueba de recibos bit-a-bit en comité `moev-ffi`** (sandbox 2 vCPU/4 GB y
  estación Windows Xeon E5-2680 v4 — ver `evidence/real-win-s1-20261213.log`).
- **`olmoe-7b` Q4_K_M Instruct (verificado 2026-12-22, iter-44)**:
  `olmoe-1b-7b-0924-instruct-q4_k_m.gguf`, 4.213.512.672 B, SHA-256
  `8c310f1435a1222338fd2d3d974975be9cd908180b644bab0c2a94da1ac32f3f` (coincide
  con el LFS oid del repo HF `allenai/OLMoE-1B-7B-0924-Instruct-GGUF`). Pin:
  `pins/OLMOE_INSTRUCT_MODEL_HASH.txt`. Servido por `llama-server` (llama.cpp
  pin `7de1119fa`) detrás de `moev-gateway` (`config/gateway.olmoe.toml`,
  `chat_template = "olmo"`): plantilla OLMo Instruct renderizada en el gateway
  (idéntica byte a byte a `/apply-template` del GGUF, SHA-256 del prompt
  `871de5a0…`), auth Bearer (401 sin key, 200 con key), cuota `session-log`
  descontada (13 + 0 mCU en no-stream, saldo 999.999.984), SSE que cierra con
  `[DONE]`, respuestas instruct reales (p. ej. 34 tokens: «A Mixture-of-Experts
  model is a probabilistic model that uses multiple expert networks…»;
  multi-turno «4»). Evidencia real:
  `evidence/iter44-olmoe-instruct-chat-template-real.log` (hash en
  `pins/OLMOE_INSTRUCT_GATEWAY_PROOF.sha256`). **Límite honesto**: prueba en UNA
  máquina (loopback); el GGUF base de iter-43 (`pins/OLMOE_MODEL_HASH.txt`) se
  conserva solo como histórico: no es instruct.
- **`gpt-oss-20b` MXFP4 (verificado 2026-12-22, iter-45)**:
  `gpt-oss-20b-MXFP4.gguf`, 12.109.565.632 B, SHA-256
  `65d06d31a3977d553cb3af137b5c26b5f1e9297a6aaa29ae7caa98788cde53ab` (coincide
  con el LFS oid de `lmstudio-community/gpt-oss-20b-GGUF`, base
  `openai/gpt-oss-20b`). Pin: `pins/GPTOSS_MODEL_HASH.txt`. El archivo YA estaba
  en `D:/Models/lmstudio-community/gpt-oss-20b-GGUF/` y se abrió en **solo
  lectura**: tamaño y mtime (`1756766331`) iguales antes y después. Plantilla
  Harmony incrustada en el GGUF (`/apply-template`, 15.812 caracteres; admite
  `reasoning_effort`), `chat_output = "harmony"` (F3b: el gateway oculta los
  canales internos `analysis`/`commentary` y entrega solo `final`; los tokens
  contabilizados siguen siendo los reales de llama-server, con razonamiento
  oculto incluido) y `reasoning_effort = "low"` (en `chat_template_kwargs`).
  No-stream: «Four» (16 tokens reales, 6,48 s, 16 mCU descontados, eval
  4,77–6,01 tok/s CPU, prompt eval 24–32 tok/s); SSE: `Red, blue, and yellow.`
  (1.5 KB, cierra con `[DONE]`, sin fugas de `<|channel|>`); multi-turno:
  «Four.» (19 tokens). Evidencia real: `evidence/iter45-gptoss-20b-real.log`
  (hash en `pins/GPTOSS_GATEWAY_PROOF.sha256`).
- **`qwen3-30b-a3b` Q4_K_M (verificado 2026-12-22, iter-45)**:
  `Qwen3-30B-A3B-Q4_K_M.gguf`, 18.556.685.824 B, SHA-256
  `0d003f6662faee786ed5da3e31b29c978de5ae5d275c8794c606a7f3c01aa8f5` (coincide
  con el LFS oid de `Qwen/Qwen3-30B-A3B-GGUF`, revisión
  `e4d4bafdfb96a411a163846265362aceb0b9c63a`). Pin:
  `pins/QWEN3_30B_A3B_MODEL_HASH.txt`. `D:/Models` no tenía un GGUF completo de
  Qwen3-30B-A3B, así que se descargó a `D:/moev-prueba-20261213/models/`
  (`evidence/iter45-qwen3-30b-a3b-download.log`); no se tocó ningún original de
  `D:/Models`. Plantilla ChatML del GGUF (`/apply-template`, 4.100 caracteres).
  Hallazgo real: `enable_thinking` **solo** llega a la plantilla si va dentro de
  `chat_template_kwargs` (en top-level llama-server lo ignora y Qwen3 razona en
  ` thinking…` hasta agotar `max_tokens`); el gateway envía ahora los kwargs de
  plantilla en `chat_template_kwargs` y `enable_thinking = false` produce
  `<|im_start|>assistant\n<think>\n\n</think>\n\n…`. No-stream: «Four» (2 tokens, 2,46 s,
  2 mCU descontados, eval 6,62 tok/s CPU, prompt eval 12,6 tok/s); SSE:
  `Red, Blue, Yellow.` (cierra con `[DONE]`); multi-turno: «4» (2 tokens,
  2,01 s). Evidencia real: `evidence/iter45-qwen3-30b-a3b-real.log` (hash en
  `pins/QWEN3_GATEWAY_PROOF.sha256`).
- **iter-46 — Inferencia distribuida real por capas (`llama.cpp` `GGML_RPC=ON`) y facturación SSE exacta**:
  `olmoe-7b` Q4_K_M Instruct servido a través de `moev-gateway` (`iter-46-rpc-stream-usage`)
  → `llama-server --rpc 127.0.0.1:50052,127.0.0.1:50053 --split-mode layer -ngl 99 -lv 4`
  → **2 procesos `ggml-rpc-server` independientes** en loopback TCP (`config/gateway.olmoe-rpc.toml`,
  `scripts/smoke-rpc-cluster.sh`). `offloaded 17/17 layers to GPU` (`RPC0[127.0.0.1:50052]`:
  2.165,91 MiB modelo / 72 MiB KV / 116,12 MiB compute, PM 2.382,5 MB, CPU 20,06 s;
  `RPC0[127.0.0.1:50053]`: 1.795,45 MiB modelo / 56 MiB KV / 80,10 MiB compute,
  PM 1.958,7 MB, CPU 17,16 s; coordinador `llama-server`: PM 134,9 MB, CPU 7,62 s;
  `graph: nodes = 937, splits = 3`). Auth 401/200, no-stream instruct (48 tokens, 19 mCU,
  eval 16,71 tok/s), multi-turno «4», SSE (`[DONE]`, 2.538 B), ledger 391 B,
  `sk_moev_occurrences=0`. Evidencia: `evidence/iter46-olmoe-rpc-distributed-real.log`
  (`pins/OLMOE_RPC_PROOF.sha256`).
- **iter-47 — Prueba real de 12,11 GB (`gpt-oss-20b` MXFP4) repartida en 2 workers `GGML_RPC=ON` + receipts firmados**:
  El GGUF original `D:/Models/lmstudio-community/gpt-oss-20b-GGUF/gpt-oss-20b-MXFP4.gguf`
  (solo lectura, `mtime 1756766331` intacto, `gguf_original_unchanged=1`) se repartió
  en 2 procesos `ggml-rpc-server` (`scripts/smoke-rpc-gptoss.sh`,
  `config/gateway.gptoss-rpc.toml`): **`25/25` capas** descargadas (`RPC0[127.0.0.1:50052]`:
  `5.613,03 MiB` modelo / `38 MiB` KV / `164,28 MiB` compute, PM `5.855,1 MB`, CPU `106,09 s`;
  `RPC0[127.0.0.1:50053]`: `5.336,32 MiB` modelo / `34 MiB` KV / `113,64 MiB` compute,
  PM `5.520,5 MB`, CPU `96,44 s`; coordinador `llama-server`: PM `317,2 MB`, CPU `21,42 s`;
  `graph: nodes = 1353, splits = 3`). `/apply-template` confirmó
  `gptoss_reasoning_effort_low_applied: 1`; auth 401/200, no-stream `'4'` (`16` tokens,
  `16 mCU`, eval `5,83 tok/s`), multi-turno `'4'` (`16` tokens, `16 mCU`, eval `6,62 tok/s`),
  SSE `'Red, blue, and yellow.'` (`1.578 B`, `[DONE]`, `eval 6,40 tok/s`), cero fugas
  `<|channel|>`, `sk_moev_occurrences=0`. Evidencia:
  `evidence/iter47-gptoss-20b-rpc-distributed-real.log` (`pins/GPTOSS_RPC_PROOF.sha256`).
- **Límite honesto**: todas las pruebas corrieron en UNA estación física
  (loopback TCP, CPU sin GPU). El streaming SSE concilia `tokens_predicted` real
  al cierre (`StreamChunk::Usage`, `iter-46`) y desde `iter-47` todas las respuestas
  (`/v1/chat/completions`, chunk final SSE y `/message`) incluyen **receipts
  firmados Ed25519 con raíz Merkle BLAKE3 por chunk emitido** consultables en
  `GET /v1/receipts/{id}` y persistidos en `.moevlog` (`kind = 0`). El tier
  federado `qwen3-235b-a22b` **no está descargado ni medido**.

## 3. Física real de RAM vs cómputo en MoE

En un modelo MoE:
1. **Memoria (RAM + VRAM)** debe alojar **todos** los expertos (p. ej. ~19 GB para
   `qwen3-30b-a3b` Q4_K_M). Si un nodo no cabe solo, `llama.cpp` RPC o
   `prima.cpp` PRP **agrega la memoria** de varios nodos antiguos.
2. **Cómputo por token** solo evalúa el *router* + los expertos **activos** (~3,3B
   en vez de 30,5B → ~9× menos FLOPs/token que un denso equivalente).
3. **Red**: `llama.cpp` `ggml-rpc` **no autentica** por defecto → ejecutar solo
   en LAN privada, VLAN o túnel cifrado (WireGuard/Tailscale), nunca expuesto a
   Internet abierto. Usar `scripts/cluster_llama_rpc.py` para generar y validar
   comandos seguros.

## 4. Cómo activarlos en el gateway

```bash
# 1. llama-server sirviendo OLMoE Instruct Q4_K_M en loopback
llama-server -m /ruta/olmoe-1b-7b-0924-instruct-q4_k_m.gguf \
  --host 127.0.0.1 --port 8080 -c 2048 -t 16 -ngl 0

# 2. moev-gateway delante (config de referencia: config/gateway.olmoe.toml)
#    La API key se muestra UNA vez por stdout (MOEV_GATEWAY_KEY=...)
moev-gateway --config config/gateway.olmoe.toml

# 3. prueba real reproducible (deja evidence/ iter44 sin secretos)
bash scripts/smoke-olmoe-gateway.sh
```

`config/gateway.olmoe.toml` fija `bind = "127.0.0.1"`, `port = 8087`,
`models = ["olmoe-7b", "tiny"]`, `backend_url = "http://127.0.0.1:8080"`,
`chat_template = "olmo"` y cuota `session-log` persistente. Modos de
`chat_template`: `olmo` (plantilla OLMo Instruct nativa del gateway),
`llama-server` (por defecto: `/apply-template` con la plantilla del GGUF) y
`flatten` (F1, solo diagnóstico). Los alias `tiny`, `standard` y `high` siguen
funcionando para compatibilidad con clientes y tests existentes.

Para gpt-oss-20b y qwen3-30b-a3b (iter-45, ambos con `chat_template =
"llama-server"` y dos plantillas GGUF distintas):

```bash
# gpt-oss-20b (config/gateway.gptoss.toml: chat_output="harmony", reasoning_effort="low")
bash scripts/smoke-moe-gateway.sh gptoss
# qwen3-30b-a3b (config/gateway.qwen3.toml: chat_output="raw", enable_thinking=false)
bash scripts/smoke-moe-gateway.sh qwen3
```

Opciones nuevas del TOML/`/health`: `chat_output` (`raw` | `harmony`),
`reasoning_effort` (kwarg de plantilla, p. ej. gpt-oss) y `enable_thinking`
(kwarg booleano, p. ej. Qwen3). Todos se envían en
`chat_template_kwargs` de `/apply-template`.

## 5. Candidatos MoE de nueva generación evaluados (verificados en Hugging Face API, **no descargados**)

Según la API pública de Hugging Face consultada el `2026-12-22` (no se ha descargado ninguno):

| Repositorio HF | Licencia real (HF) | Arquitectura / aptitud para reparto de capas | Estado en MoEV |
|---|---|---|---|
| `Qwen/Qwen4-35B-A3B` | **`apache-2.0`** (abierta, sin gate) | `qwen4_moe_text`, **40 capas**, 256 expertos (`8` activos/token, ~3,8B activos), **56,8B** params safetensors (~35B principales + ~20,5B n-gram `PLE` descargables a RAM/CPU), atención híbrida 3:1 Gated DeltaNet (estado fijo, KV mínimo) + QSA, contexto 1M. Excelente candidato para reparto por capas; el pin de `llama.cpp` `7de1119fa` incluye `LLM_ARCH_QWEN4EXP` (`qwen4exp`). | **Candidato Apache-2.0 recomendado** (no descargado). |
| `Qwen/Qwen3.8-Flash-Next` | `other` (**Qwen Community License 1.0**) | Preview experimental híbrida (~125B–180B con tablas n-gram). Restricciones comerciales (>100M MAU o >20M USD/mes y cláusula MaaS). | Solo referencia arquitectónica (**no** entra en el catálogo Apache-2.0). |
| `mistralai/NemoChonk-Nano-95B-A7B-Preview` | `other` (**`mistral-5-ecosystem-open-weight-license`**) | Preview multimodal (~95,2B total / ~6,7–7B activos), atención lineal+dispersa, MTP, 1M contexto. `config.json` no publicado (404). | Solo referencia arquitectónica (**no** Apache-2.0). |
| `mistralai/NemoChonk-Flash-422B-A24B-Preview` | `other` (**`mistral-5-ecosystem-open-weight-license`**) | Preview multimodal (~422B total / ~24B activos), GDP mixers, atención dispersa, torre Pixtral. `config.json` no publicado (404). | Solo referencia arquitectónica (**no** Apache-2.0). |
