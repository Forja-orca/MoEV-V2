# ADR-024 — Clases de hardware GPU y calibración `ρ_ref` (`iter-57`)

- **Estado**: Aceptada parcialmente (`GpuT4` medida en silicio real; `L4` y `A100` reservadas sin valores inventados)
- **Fecha**: 2026-12-23
- **Relación**: extiende [`ADR-023-fair-cluster-economics.md`](ADR-023-fair-cluster-economics.md) (que permanece inmutable con las clases CPU).
- **Evidencia real**: [`../evidence/iter57b-colab-t4-cuda-bench.log`](../evidence/iter57b-colab-t4-cuda-bench.log) (`pin #18`: `pins/ITER57B_COLAB_T4_PROOF.sha256`).

---

## 1. Contexto

`ADR-023` definió `ResourceUnit::ResourceHour` únicamente con clases CPU (`Coordinator = 1,0`, `Worker8GB = 1,5`, `Worker8GBVram4 = 2,0`, `Worker16GBVram8 = 3,0 RH/h`). Un operador que aporta una GPU real no tenía clase calibrada ni rendimiento de referencia `ρ_ref(modelo, rol, GPU)`.

## 2. Mediciones reales en Google Colab Pro (`Tesla T4`)

- **Hardware**: `NVIDIA Tesla T4` (`15.360 MiB` total / `14.913 MiB` libres, `compute_cap 7.5` `sm_75`, driver `580.82.07`), `2 vCPU Intel Xeon @ 2.00 GHz`, `12 GiB` RAM.
- **Motor**: `llama.cpp` pineado (`7de1119facdc7d8184594929e9182774beaf16c4`), `-DGGML_CUDA=ON -DGGML_RPC=ON -DCMAKE_CUDA_ARCHITECTURES=75`.
- **Modelo**: `olmoe-1b-7b-0924-instruct-q4_k_m.gguf` (`4.213.512.672 B`, SHA-256 `8c310f1435a1222338fd2d3d974975be9cd908180b644bab0c2a94da1ac32f3f`).

| Configuración (`llama-bench`) | `pp512` (`tok/s`) | `pp2048` (`tok/s`) | `tg` (`tok/s`) | Ratio `pp512 / tg` | `VRAM` usada | Speedup vs 2 vCPU |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| CPU (`-ngl 0`, `-t 2`, `r=3`, `tg64`) | `570,80 ± 20,43` | — | `9,96 ± 2,69` | `57,31×` | `0 MiB` | `1,00×` |
| **`Tesla T4` (`-ngl 99`, `r=5`, `tg128`)** | **`4.089,81 ± 248,85`** | **`3.994,26 ± 19,66`** | **`196,87 ± 1,56`** | **`20,77×`** | **`4.421 MiB`** | **`7,17×` prefill / `19,77×` decode** |
| `llama-server -ngl 99` (`c=2048`, smoke HTTP) | `93,74` (`11` tok) | — | `112,89` (`16` tok) | — | `4.421 MiB` | — |

> **Nota sobre la plantilla en el smoke HTTP**: se usó `/completion` crudo (sin `chat_template` OLMo), por lo que la continuación textual fue cruda (`" What?..."`); el propósito fue verificar offload CUDA, VRAM (`4.421 MiB` / `10.492 MiB` libres) y timings (`250,22 ms` total).

## 3. Decisión: `HardwareClass::GpuT4` (`8,0 RH/h`) y paridad `1:1`

1. **Multiplicador `RH/h` conservador**:
   - Contra nuestra referencia CPU local de servidor (`dual Xeon E5-2680 v4`, `16` hilos, `OLMoE-1B` `iter-43`: `24,63 tok/s` decode), la T4 entrega **`196,87 / 24,63 = 7,993×`**.
   - Se fija **`HardwareClass::GpuT4 = 8_000 mRH/h` (`8,0 RH/h`)**: con `BASE_MCU_PER_RH = 14_400`, rinde **`115,20 CU/h` brutos / `109,44 CU/h` netos** (`τ_total = 5 %`).
   - *Alternativa descartada por conservadurismo*: `12,0 RH/h` (`8,0 × 1,5` anclado a `Worker8GB = 1,5 RH/h` → `172,80 CU/h` brutos). Se prefiere `8,0 RH/h` hasta contrastar en modelos `20B–30B` sobre la propia T4.
2. **Rendimiento de referencia calibrado (`OLMoE-1B`, `sm_75`)**:
   - `GPU_T4_OLMOE_PREFILL_TOK_H = 14_723_299` (`4.089,81 × 3.600`).
   - `GPU_T4_OLMOE_DECODE_TOK_H  =    708_733` (`196,87 × 3.600`).
3. **Por qué `ρ_ref` DEBE ser por clase de hardware**:
   - El ratio crudo `Prefill / Decode` baja de **`57,31×` (CPU 2 vCPU)** a **`20,77×` (T4 CUDA)**.
   - Al dividir tokens verificados por `ρ_ref(modelo, rol, hardware_class)`, **1 hora de Prefill y 1 hora de Decode en T4 emiten exactamente `115.200 mCU` brutos (`ratio = 1,000000`)**, preservando la paridad `1:1` de `ADR-023`.
4. **Wire tag en `CLCR1` (`moev-core::cluster`)**:
   - `0 = Coordinator`, `1 = Worker8GB`, `2 = Worker8GBVram4`, `3 = Worker16GBVram8`, **`4 = GpuT4` (`"gpu-t4"`)**.
   - **Reservados sin implementar hasta medir silicio real**: `5 = gpu-l4` (`L4 24 GB`), `6 = gpu-a100` (`A100 40/80 GB`). No se inventan cifras para GPUs no medidas.

## 4. Consecuencias y compatibilidad

- **Cero regresión CPU-only**: `ADR-023`, las clases `0..=3` y el default `HardwareClass::Worker8GB` permanecen intactos.
- **`moev-ffi` (`57e`)**: `QwenModel::load()` conserva `n_gpu_layers = 0` (determinismo `B2` CPU); se añade `QwenModel::load_with_gpu_layers(path, n_ctx, n_gpu_layers)` y enlace opcional de `libggml-cuda.a`, `libggml-rpc.a` y `libnccl.so*` (autodetectado) en `build.rs`.
- **Límite honesto**: la calibración CUDA actual es sobre `OLMoE-1B` (`4,21 GB`, cabe entero en VRAM). Quedan pendientes mediciones GPU en `gpt-oss-20b` (`12,11 GB`), `qwen3-30b-a3b` (`18,56 GB`, split CPU+GPU), `L4` y `A100`.

## 5. Validación real `moev-ffi -ngl 99` en `Tesla T4` (`iter-57e`)

- **Evidencia**: [`../evidence/iter57e-colab-t4-ffi-ngl.log`](../evidence/iter57e-colab-t4-ffi-ngl.log) (`pin #19`: `pins/ITER57E_COLAB_T4_FFI_PROOF.sha256`).
- **Resultado (`cargo test --locked --release -p moev-ffi --features llama --test gpu_en_comite`)**:
  - `offloaded 17/17 layers to GPU` (`CUDA0 model buffer = 3.961,35 MiB`, `CPU_Mapped = 55,27 MiB`, `CUDA0 KV = 64,00 MiB`, `CUDA0 compute = 114,77 MiB`).
  - `cpu_ms = 2.217` vs `gpu_ms = 1.452` (incluyendo carga del modelo), `test gpu_offload_en_comite ... ok` (`5,54 s`).
  - `CPU_TOKENS = [7874, 15, 187, 187, 1276, 310, 253, 5347]` vs `GPU_TOKENS = [1737, 32, 187, 187, 1276, 310, 253, 4495]` (`5/8` idénticos; **`EXACT_TOKENS=false`**, **`EXACT_STATE_ROOT=false`**, **`EXACT_RECEIPT=false`**).
- **Consecuencia de diseño (crítica)**: el orden de reducción FP16/MMQ en CUDA `sm_75` diverge del SIMD CPU. La verificación bit a bit (`B2`/`Q5`) rige **únicamente entre nodos de la misma clase de hardware/backend** (`CPU↔CPU` o `GPU_T4↔GPU_T4`). La auditoría cruzada `CPU↔GPU` requiere una futura ADR de tolerancia sobre logits o comités homogéneos por clase.
- **Requisitos de enlazado Linux CUDA**: (a) compilar `llama.cpp` con `-DCMAKE_POSITION_INDEPENDENT_CODE=ON` si se enlaza el `cdylib` (`libmoev_ffi.so`); (b) `-lnccl` si `ggml-cuda` autodetectó NCCL (ya autodetectado en `build.rs`).
