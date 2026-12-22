# Modelos MoE de licencia libre para MoEV (`config/models.toml`)

Objetivo del proyecto: permitir que cualquier escuela, comunidad o persona con
hardware antiguo o reciclado pueda unirse y ejecutar **al menos 3 modelos MoE de
licencia permisiva (Apache-2.0)** sin depender de una GPU de centro de datos.

## 1. Los 3 modelos MoE principales (Apache-2.0) + tier federado

| ID en gateway | Repositorio oficial | Licencia | Total / Activos | Tamaño GGUF aprox. | Nodos 2 GB (útil 1,25 GB) | Nodos 8 GB (útil 4,8 GB) | Rol en MoEV |
|---|---|---|---:|---:|---:|---:|---|
| `olmoe-7b` (`tiny`) | `allenai/OLMoE-1B-7B-0924-Instruct` | **Apache-2.0** | 7B / **1B** | 4,21 GB reales (`Q4_K_M`) | 4 | 1 | **Borde / entrada**: portátiles antiguos, 4–6 GB RAM. Pesos, código y datos abiertos (Ai2). **Verificado en disco local y servido como chat instruct por llama-server tras moev-gateway con chat template (2026-12-22)**. |
| `gpt-oss-20b` (`standard`) | `openai/gpt-oss-20b` | **Apache-2.0** | 21B / **3,6B** | ~12–14 GB (4-bit) / ~16 GB (MXFP4) | 12 | 3 | **Cluster doméstico rápido**: excelente relación calidad/RAM en 3 nodos de 8 GB. |
| `qwen3-30b-a3b` (`standard`) | `Qwen/Qwen3-30B-A3B` | **Apache-2.0** | 30,5B / **3,3B** | ~18–20 GB (Q4_K_M) | 16 | 4 | **Razonamiento / código**: 3,3B activos → inferencia ágil en 4 PCs reciclados de 8 GB. |
| `qwen3-235b-a22b` (`high`, bonus) | `Qwen/Qwen3-235B-A22B` | **Apache-2.0** | 235B / **22B** | ~80–130 GB (3–4 bit) | 96 | 24 | **Federación comunitaria**: inteligencia frontera repartida en 24 nodos de 8 GB. |

## 2. Modelo de verificación local (CI / smoke-test determinista)

- `Qwen/Qwen2.5-0.5B-Instruct-GGUF` (`Q2_K`, **395,8 MiB**, sha256
  `9ee36184e616dfc76df4f5dd66f908dbde6979524ae36e6cefb67f532f798cb8`).
- **Único modelo verificado bit-a-byte hoy en disco real** (sandbox 2 vCPU/4 GB y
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
- Honestidad: `gpt-oss-20b` y `qwen3-30b-a3b` **no están descargados ni
  medidos** en este host. Sus hashes exactos se añaden a `pins/` cuando se
  ejecuten en silicio real.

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
