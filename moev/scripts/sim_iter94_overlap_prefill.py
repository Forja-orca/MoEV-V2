#!/usr/bin/env python3
"""Simulación iter-94 PR-B (MUT-L4): pipeline de prefill chunkizado con solapamiento.

Compara la fórmula analítica con simulación de eventos discretos (2 etapas:
cómputo y verificación/transferencia) sobre W in {1, 2, 4, 8} y
T_tx in {1, 10, 50, 100} ms. Referencias: Sarathi-Serve (arXiv:2403.02310) y
DistServe (arXiv:2401.09670).
"""
from __future__ import annotations

import math


def analytical(n_chunks: int, workers: int, t_comp_us: int, t_tx_us: int) -> tuple[int, int, int]:
    waves = math.ceil(n_chunks / workers)
    seq = waves * (t_comp_us + t_tx_us)
    pipe = t_comp_us + (waves - 1) * max(t_comp_us, t_tx_us) + t_tx_us
    saved = seq - pipe
    return seq, pipe, saved


def discrete_event(n_chunks: int, workers: int, t_comp_us: int, t_tx_us: int) -> tuple[int, int]:
    waves = math.ceil(n_chunks / workers)
    # Secuencial
    seq_t = 0
    for _ in range(waves):
        seq_t += t_comp_us + t_tx_us
    # Pipeline 2 etapas (cola capacidad 1 -> backpressure natural)
    comp_end = 0
    tx_end = 0
    for _ in range(waves):
        comp_end += t_comp_us
        tx_start = max(comp_end, tx_end)
        tx_end = tx_start + t_tx_us
    return seq_t, tx_end


def main() -> int:
    n_chunks = 32
    t_comp_us = 29_500
    print(f"Overlapped prefill sweep (N={n_chunks} chunks, T_comp={t_comp_us/1000:.1f} ms):")
    for workers in (1, 2, 4, 8):
        for tx_ms in (1, 10, 50, 100):
            t_tx_us = tx_ms * 1_000
            a_seq, a_pipe, saved = analytical(n_chunks, workers, t_comp_us, t_tx_us)
            d_seq, d_pipe = discrete_event(n_chunks, workers, t_comp_us, t_tx_us)
            assert a_seq == d_seq and a_pipe == d_pipe, (
                f"mismatch W={workers} tx={tx_ms}: {(a_seq, a_pipe)} vs {(d_seq, d_pipe)}"
            )
            red_pct = (saved * 100.0) / a_seq
            print(
                f"  W={workers} T_tx={tx_ms:3d}ms -> seq={a_seq/1000:7.1f}ms "
                f"pipe={a_pipe/1000:7.1f}ms saved={saved/1000:6.1f}ms ({red_pct:4.1f}%)"
            )
    # Verificar las dos cotas clave del plan (W=1 y W=4, T_tx=10 ms).
    seq1, pipe1, saved1 = analytical(32, 1, 29_500, 10_000)
    assert (seq1, pipe1, saved1) == (1_264_000, 954_000, 310_000)
    seq4, pipe4, saved4 = analytical(32, 4, 29_500, 10_000)
    assert (seq4, pipe4, saved4) == (316_000, 246_000, 70_000)
    print("SIM_ITER94_PR_B_PASS")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
