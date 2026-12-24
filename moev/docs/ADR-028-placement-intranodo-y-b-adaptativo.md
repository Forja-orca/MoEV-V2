# ADR-028 — Colocación intra-nodo por medio (`PLAN1`) y bloque especulativo adaptativo (`MUT-L2`)

- **Estado:** aceptado (`iter-80`/`iter-81`, 2026-12-24).
- **Contexto:** `PLAN1` (`moev-core::placement`, `moev-prefill::{gguf, placement}`,
  `moev placement`) decide colocación por bytes (VRAM/RAM/SSD) desde la cabecera GGUF.
  `iter-81` añade `moev-prefill::adaptive` para estimar `alpha` online y usa el bloque
  especulativo exacto de Leviathan en el scheduler de latencia.

## Decisiones

1. **`PLAN1` es compromiso de colocación, no ejecución ni predicción de tok/s.**
   `vram_planned_bytes` es una cota de bytes (densas + `KV` + `reserve_vram_bytes` +
   expertos en GPU + caché). Medido con `llama-server` CUDA real sobre Qwen3-30B-A3B
   (2× RTX 3060): el delta de VRAM del proceso queda por debajo del plan (−16 % con
   1 GPU y `-ncmoe 20`; −1 % con 2 GPUs y `n_cpu_moe = 0`). El total bruto de
   `nvidia-smi` incluye el baseline de otros procesos (1,3 GiB) y no está en el plan.
2. **La RAM del plan necesita margen del host.** Medido: `PrivateMemorySize64`
   12,5–19,4 GiB frente a `ram_planned_mib` 7,4 GiB / 410 MiB. El plan no incluye
   buffers de cómputo, memoria fijada de CUDA ni WorkingSet del `mmap`. Hasta que el
   modelo de coste los incluya, el operador debe pasar un presupuesto de RAM con
   margen (referencia medida: plan + 8 GiB) o comprobar el proceso real.
3. **El coste de CPU de los expertos offloaded no está en el plan.** Con `-ncmoe 20`
   el prefill 2081 tok baja de 1662 a 88 tok/s y el decode de 63,2 a 5,05 tok/s
   (18,8× / 12,6×). El plan decide bytes; la velocidad requiere un modelo de coste de
   CPU/RAM (candidato `iter-82`). Criterio de este repo: en 2× RTX 3060 (24 GiB) el
   modelo completo cabe en VRAM; 12 GiB es modo degradado.
4. **`MUT-L2` usa Leviathan exacto con `alpha` EMA, no `1 + k·alpha`.**
   `AlphaTracker` estima `alpha` con la razón de medias `E[aceptados] /
   (E[aceptados] + E[rechazo])` (dos EMAs, decaimiento 985 per-mille, truncado entero);
   `AdaptiveBScheduler::b_eff_mille()` usa `leviathan_block_mille(k, alpha_ema)`.
   La fórmula lineal se conserva solo para comparación. Evidencia: 4 alpha canónicos,
   Leviathan 0,2–2,7 % de error (PASS ≤ 10 %), lineal 11,7–54,7 % (FAIL); 32 semillas
   por alpha, media 2,3–5,1 % (122/128 ≤ 10 %).
5. **Alcance del runtime:** `adaptive` es API de librería (no cableada al gateway);
   la medición real de placement la ejecuta el operador con `llama-server` y
   `scripts/measure_placement_llamaserver.py`. No se añade `--execute` a `moev placement`
   en esta iteración.

## Consecuencias

- Positivas: `PLAN1` validado por bytes en hardware real; `b` adaptativo disponible con
  una ley de latencia coherente con `MATH_ONPATH.md`/`planner.rs`; evidencia reproducible
  (`scripts/sim_iter81_b_adaptive.py`, `scripts/measure_placement_llamaserver.py`).
- Costes/limitaciones: el plan sobreestima el rendimiento cuando hay offload a CPU y
  subestima la RAM del host; `MUT-L2` no mide `alpha` real de un draft; Qwen4-35B
  (PLE/SSD) seguía sin parte 2/2 y sin medición en `iter-81` (medido en `iter-82`).
