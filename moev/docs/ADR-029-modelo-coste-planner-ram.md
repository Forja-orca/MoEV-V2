# ADR-029 — Modelo de coste del planner (G1–G5): RAM, baseline GPU, mmap y TTFT

- **Estado:** aceptado (`iter-82`, 2026-12-24); validado con Qwen3-30B-A3B y medido con Qwen4-35B-A3B (cuello y memoria se sostienen; TTFT no transferible sin recalibrar).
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
- **Validación Qwen4-35B-A3B (`evidence/iter82-qwen4-real.log`):** parte 1 Q3_K_XL +
  `ngram-Q8_0` como `--ple` (`--lazy-mode on`, `-ot per_layer_token_embd=CPU`), 2081 tokens:
  - 24 GiB (2 GPU, `n_cpu_moe=0`): cuello `gpu_compute`; TTFT 2 943,7 ms vs 1 394 ms
    (+111,2 %); VRAM total 19 060 vs 19 047 MiB (+0,1 %); RAM privada 19 565 vs 20 811 MiB
    (−6,0 %); decode 6,35–36,97 tok/s.
  - 12 GiB (`n_cpu_moe=17`, `moe-cache-mib=256`): cuello `ram_bandwidth`; TTFT 28 643,4 ms
    vs 9 602 ms (+198,3 %); tasa efectiva implícita 13,52 GB/s vs 40,323 GB/s; VRAM 12 310
    vs 13 625 MiB (plan `fits=false`, cupo igual); RAM WS 16 413,4 y privada 13 923,4 vs
    26 489 MiB; decode 8,49–8,74 tok/s.
  - Conclusión: la dirección del cuello y los presupuestos de memoria se sostienen; el perfil
    GPU/RAM de `iter81_node` está calibrado con Qwen3-30B-A3B y no da TTFT cuantitativo para
    Qwen4 (capas híbridas, fallback CPU de conv, splits multi-GPU, PLE perezosa y decode no
    modelados). Recalibrar por arquitectura antes de usar el TTFT de Qwen4 como predicción.
- **Evidencia:** `evidence/iter82-cost-model.log`, `evidence/iter82-ram-bw.log`,
  `evidence/iter82-qwen4-real.log`, `evidence/iter81-placement-real.log`, tests
  `coste_iter81_plan_a_23_59_s_y_plan_b_1_25_s`, `coste_rechaza_perfil_o_expertos_incoherentes`,
  `cost_inputs_y_estimacion_12gb_vs_24gb`, `gguf_v3_lee_metadatos_tensores_y_tamanos` y
  `gguf_lee_shard_ple_secundario_sin_arquitectura`.
