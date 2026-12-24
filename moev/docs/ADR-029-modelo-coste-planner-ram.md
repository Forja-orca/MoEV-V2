# ADR-029 — Modelo de coste del planner (G1–G5): RAM, baseline GPU, mmap y TTFT

- **Estado:** aceptado (`iter-82`, 2026-12-24).
- **Contexto:** la medición real de `iter-81` (`evidence/iter81-placement-real.log`) mostró que
  `PLAN1` acierta la VRAM por bytes, pero subestima la RAM del host y no predice el TTFT
  cuando hay expertos en CPU: con Qwen3-30B-A3B Q4_K_M en 2× RTX 3060 12 GiB, el Plan A
  (1 GPU, `-ncmoe 20`) midió 23,59 s de TTFT y 12 790 MiB privados; el Plan B (2 GPUs,
  `n_cpu_moe=0`) midió 1,25 s y 19 901 MiB privados.
- **Decisión:**
  1. `PLAN1` no cambia de formato ni de decisión de colocación. Se añade en
     `moev-core::placement` un modelo de coste puro y determinista:
     `estimate_cost(&PlacementPlan, &CostInputs, &CostProfile) -> CostEstimate`.
  2. Fórmulas:
     - **G4 (RAM):** `TTFT = max(2·params_activos·tokens / GPU, tráfico_RAM / BW)`, con
       `tráfico_RAM = tokens · expertos_activos · bytes_offloaded / expert_count` y
       `bytes_offloaded` = suma de `per_layer_routed` de las capas con bit
       `LAYER_MEDIUM_EXPERTS_RAM`.
     - **G1:** `ram_with_overhead += 1,5 GiB` (contexto CUDA).
     - **G2:** `vram_with_baseline = vram_planned + 1 354 MiB` (baseline de escritorio medido).
     - **G3:** `ram_with_overhead += mmap_weights_bytes` (todos los tensores menos la tabla
       `PLE` perezosa) como cota conservadora.
     - **G5:** `kv_total = kv_bytes_per_token · ctx_tokens` (ya estaba en `PLAN1`; se expone).
  3. Perfil por defecto `CostProfile::iter81_node()`: GPU `10_110` mili-TFLOP/s, RAM
     `40_323` MB/s (tasa efectiva calibrada con el Plan A; ver `S-79`), contexto CUDA
     `1,5 GiB`, baseline `1 354 MiB`.
  4. `moev-prefill::placement::cost_inputs` deriva `CostInputs` del resumen GGUF
     (`active_params` estimado por dimensiones de tensor, sin embedding de token ni PLE) y del
     plan. La CLI `moev placement` añade `--prompt-tokens` (default 512) e imprime
     `ttft_ms`, `bottleneck`, `gpu_compute_ms`, `ram_experts_ms`, `vram_with_baseline_mib`,
     `ram_with_overhead_mib`, `kv_total_mib` y `fits_*`.
  5. `read_gguf_header` lee también metadatos enteros con signo (tipos 1, 3, 5, 6): el
     `split.tensors.count` de ISTA es `i32`. Sin esto, un split incompleto podía pasar el
     control y solo fallaba después por `MissingPleTable`.
  6. La CLI lee también la cabecera de `--ple` al resumir el modelo, para planificar Qwen4 con
     la tabla n-gram como segundo shard.
- **Consecuencias:**
  - Reproduce la medición de `iter-81`: Plan A `23 591 ms` (medido `23 590,9 ms`), Plan B
    `1 252 ms` (medido `1 252,3 ms`).
  - Con G2, el total de VRAM de B pasa de +6,0 % a +1,1 % (PASS); G1+G3 dan −1,3 % en la RAM
    de B (PASS). En A, G2 y G3 son conservadores (+16,8 % VRAM, +108 % RAM).
  - La tasa de RAM es efectiva, no una medición física: el benchmark sintético da
    22,6–27,5 GB/s (`dot`) y la tasa calibrada 40,3 GB/s; la diferencia se atribuye a
    reutilización de expertos en un lote (`S-79`).
  - `PLAN1` sigue siendo un compromiso de colocación, no un recibo de ejecución; el blow-up
    del TTFT solo se predice con el perfil de hardware y el tamaño de prompt dados.
- **Evidencia:** `evidence/iter82-cost-model.log`, `evidence/iter82-ram-bw.log`,
  `evidence/iter81-placement-real.log`, tests `coste_iter81_plan_a_23_59_s_y_plan_b_1_25_s`,
  `coste_rechaza_perfil_o_expertos_incoherentes`, `cost_inputs_y_estimacion_12gb_vs_24gb` y
  `gguf_v3_lee_metadatos_tensores_y_tamanos`.
