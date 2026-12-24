# ONPATH_VS_OFFPATH.md — Separación arquitectónica de MoEV

| Capa | Componentes en `MoEV-V2` | ¿Añade RTT por token? | Estado real |
| --- | --- | --- | --- |
| **On-path (ruta crítica del token)** | Comité de decode `K` etapas (`ggml-rpc-server` / `llama-server --rpc --split-mode layer`), KV cache **local** en cada worker, activaciones pequeñas entre etapas, `planner.rs` (`K_min`/`K_max`/`RD4`), **speculative decoding distribuido** (`b = 1 + k·α`) | **Sí** (`(K - 1) · RTT / b`) | Layer split + KV local verificados en loopback (12–18 GB, `-97 %` RAM coord) y LAN física 2 hosts (`INFORME-B9.md`). **Pendiente:** speculative decoding multi-host real sobre QUIC TLS 1.3 (`SpeculativeSession` aún es single-process). |
| **Off-path (asíncrono / control)** | Consenso `HotStuff-2` two-chain (`ADR-022`), crédito `resource-hour` (`ADR-023`/`024`), `CLCR1` (`kind = 3`), receipts Ed25519 + log de transparencia RFC 6962, auditoría adaptativa `S-15`/`S-29` (`AUDV1` `kind = 4`), privacidad `ADR-025`, `DHT` Kademlia, `moev-prefill` Ring-Attention | **No** (0 ms en ruta crítica del token; solo cómputo async `2–5 %` y control plane) | Implementado y verificado en CI (5/5 jobs, `Miri`, `aarch64 QEMU`, `Windows MSVC`) + `HotStuff-2` TCP cross-OS (`11.78 ms` voto medio) + `moev-handoff` LAN (`86.61 ms`, `TinyMoE`). |

## Regla de diseño

Ningún avance en capas off-path sustituye la viabilidad física del on-path:
- La latencia por token depende de `RTT`, `K` y `b`, **no** del número total de nodos voluntarios (`Tabla 13`).
- Añadir nodos aumenta **capacidad concurrente** (número de comités simultáneos), réplicas y auditores disjuntos.

## Roles duales (`ADR-027`, `iter-76`)

La misma separación permite dos roles sin cambiar la arquitectura:

- **Rico (`role = "inference"` o `"hybrid"`)**: sirve inferencia on-path y paga `CU` por `resource-hour`; aloja `/v1/audit/*` para que otros verifiquen sus receipts.
- **Pobre (`role = "auditor"` + `moev auditor start`)**: solo CPU; no sirve inferencia (`403 inference_disabled_for_role`, `/v1/models` vacío), verifica receipts/transparencia/certificados (`AUDC1`, `kind = 8`) y cobra del fondo de auditoría (`10 %` del CU auditado por auditor, con tope en el `3 %` retenido). No necesita GPU, pesos, `moev-ffi` ni `moev daemon`. El loop `moev auditor start` (`iter-77`) hace el ciclo desatendido: pide trabajos, verifica el receipt y su inclusión RFC 6962, firma `AUDV1` y lo envía; el gateway rico agrega `AUDC1` al alcanzar el umbral y liquida el pago con doble entrada (`AUPA1`, `kind = 9`) truncado al fondo disponible sin deuda; el certificado se descarga con `GET /v1/audit/certificate/{receipt_hash}` (auth, `ETag`, caché inmutable). `iter-78` añade recovery idempotente `AUDC1`→`AUPA1` (arranque, on-read, replay; `audit_payouts_recovered`), fija el alcance **integridad/no correctness** (Art. 12 sí; Art. 14/seguro no) y la beta `moev-prefill::multicall` para re-ejecución de prefill por pool (núcleo probado, sin cablear aún a `AUDC1` ni benchmark real).
- Guía operativa y límites: `docs/ROLES_DUAL.md` y `docs/ADR-027-dual-role-auditor-certificate-pay.md`.

## Correctness muestral (`AUCC1`, `iter-79`)

`iter-79` cablea `moev-prefill::multicall` (off-path) al gateway sin tocar la ruta on-path: el rico compromete una traza `MCP` (`AUCT1`, `kind = 12`, raíz Merkle recalculada por el gateway), el gateway sirve la muestra determinista (`select_chunks` + aperturas RFC 6962), los verificadores registrados re-ejecutan esos chunks de prefill y firman `AUCV1` (`kind = 11`), y al alcanzar el umbral default `3` con **mayoría estricta** (`threshold × 2 > claves`) el gateway agrega `AUCC1` (`kind = 10`) y liquida `AUPC1` (`kind = 13`) del mismo fondo del `3 %` con tope duro. La verificación de correctness es cómputo asíncrono de verificadores con pesos; no añade RTT por token a la inferencia. Límites: correctitud **muestral** (no decode, no chunks no muestreados, no Art. 14/15), E2E con activaciones sintéticas, colusión `≥ threshold` no detectable, TEE real en `iter-80`.

## Placement intra-nodo, `b` adaptativo y modelo de coste (`iter-80`/`iter-81`/`iter-82`)

- **Off-path (planificación):** `moev placement` lee la cabecera GGUF y emite un `PLAN1` con argumentos de `llama-server` (`-ngl`, `-ncmoe`/`-cmoe`, `--moe-cache-mib`, `--lazy-mode on`, `-ot per_layer_token_embd=CPU`). No añade RTT ni cómputo a la inferencia; es un compromiso de colocación, no un recibo de ejecución. `iter-82` añade `estimate_cost` (G1–G5, off-path): TTFT = max(GPU, RAM), VRAM con baseline, RAM con contexto CUDA + mmap y KV lineal; reproduce el Plan A (23,59 s) y el Plan B (1,25 s) de `iter-81`. `iter-83` añade el perfil `qwen4_iter82` (seleccionado por `for_architecture("qwen4*")`) y la línea `cost_profile`: 24 GiB predice 2 944 ms vs 2 943,68 medidos (+0,011 %) y 12 GiB 28 644 ms vs 28 643,39 (+0,002 %); `iter81_node` queda intacto para Qwen3. Límite: calibración local de dos puntos; la tasa de 12 GiB agrupa CPU+RAM y no modela PLE SSD (1,16–4,33 s pesimistas con caché fría), capas híbridas, fallback de conv, splits multi-GPU ni decode.
- **On-path (consenso):** `iter-83` `MUT-C1` sustituye la prohibición por altura por voto por vista + rango de QC `(altura, vista)` (HotStuff-2/DiemBFT/Aptos), corrigiendo un halt de liveness tras view-change sin QC; `locked` por vista (`MUT-C2`) sigue planeado. Evidencia: `tests/adversarial_negative.rs`, `ADR-030`.
- **On-path (decisión de latencia):** `MUT-L2` (`moev-prefill::adaptive`) estima `alpha` online por EMA y deriva `b_eff` con Leviathan exacto; `AdaptiveBScheduler` usa `b_eff` para latencia por token y `K_max`. Es API de librería (no cableada al gateway). Evidencia: la fórmula lineal `1+k·alpha` falla el umbral del 10 %, Leviathan lo cumple.
- **Medido (on-path real, fuera de MoEV gateway):** `evidence/iter81-placement-real.log` con `llama-server` CUDA 2.89.0 y Qwen3-30B-A3B en 2× RTX 3060: VRAM del proceso dentro del plan A/B, decode 5,05 tok/s (1 GPU, `-ncmoe 20`) frente a 63,2 tok/s (2 GPUs, todo en VRAM); RAM de host y TTFT con offload no están modelados por el plan.
