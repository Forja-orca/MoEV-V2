# ADR-042 — Pipeline de prefill chunkizado con solapamiento (`MUT-L4`)

- **Estado:** Aceptado (`iter-94`, 2026-12-25).
- **Base:** `main` en `a569194` (tras merge de `PR #78`, `iter-94` PR-A).
- **Relacionados:** `ADR-041` (hardening `COLW1` + quórum configurable),
  [Sarathi-Serve] (`arXiv:2403.02310`), [DistServe] (`arXiv:2401.09670`).

## Contexto

En el prefill por chunks (`moev-prefill::chunk` / `multicall`), la ejecución
secuencial paga `T_comp + T_tx` por cada oleada. Para `32` chunks de `4.096`
tokens (131k totales) con `T_comp = 29,5 ms` y `T_tx = 10 ms`, eso suma
`1.264 ms` con `W = 1` o `316 ms` con `W = 4`, dejando ocioso el cómputo
durante la verificación/transferencia del chunk previo.

## Decisión

Añadir `moev-prefill::overlap` en Rust puro (`std::thread::scope` +
`std::sync::mpsc::sync_channel(1)`, sin nuevas dependencias y con
`#![forbid(unsafe_code)]`):

1. **`plan_overlap_pipeline(OverlapPipelineSpec)`:** modelo entero exacto de
   2 etapas (`waves = ceil(N / W)`, `ttft_seq_us`, `ttft_pipe_us`,
   `bubble_saved_us`, `ttft_reduction_mille`, `bubble_hidden_mille`).
2. **`run_overlapped_chunk_pipeline` vs `run_sequential_chunk_pipeline`:**
   solapa el cómputo de `i + 1` con el commit/transferencia de `i`, con
   backpressure acotado (`sync_channel(1)`) y orden estricto para garantizar
   **la misma raíz Merkle RFC 6962-BLAKE3** en ambos caminos.

## Consecuencias

- Modelo analítico validado frente a simulación de eventos discretos en
  `scripts/sim_iter94_overlap_prefill.py` (`W ∈ {1,2,4,8}`,
  `T_tx ∈ {1,10,50,100} ms`): `W=1, T_tx=10 ms` baja `1.264 ms → 954 ms`
  (`−24,5 %`, `96,8 %` de la etapa no dominante ocultada); `W=4` baja
  `316 ms → 246 ms` (`−22,1 %`).
- Test de reloj de pared real con `N = 8` (`12 ms` cómputo + `8 ms` commit):
  la ejecución solapada produce la misma raíz Merkle y reduce el tiempo real
  por encima del umbral conservador (`>= 18 %`; teórico `35 %`).
- Límite honesto: estas cifras son modelos de pipeline y prueba en loopback de
  hilos; el solapamiento sobre GPU/QUIC multi-host y la parte 2/2 PLE de
  `Qwen4-35B-A3B` siguen pendientes de hardware/descarga.

## Archivos

- `crates/moev-prefill/src/overlap.rs`
- `crates/moev-prefill/src/lib.rs`
- `scripts/sim_iter94_overlap_prefill.py`

[Sarathi-Serve]: https://arxiv.org/abs/2403.02310
[DistServe]: https://arxiv.org/abs/2401.09670
