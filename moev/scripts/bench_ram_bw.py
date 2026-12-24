#!/usr/bin/env python3
"""Benchmark sintético de lectura de RAM con numpy (iter-82, G4).

Mide el ancho de banda de lectura de RAM en esta máquina:
- `par_sum`: `numpy.sum` sobre trozos de un array float64 de 1 GiB con 1, 4, 14
  y 28 hilos (numpy libera el GIL); cota inferior práctica.
- `dot`: producto escalar `numpy.dot(a, ones)` (BLAS; lee dos arrays de 1 GiB).
- `copy`: `numpy.copyto(b, a)` sobre 1 GiB (cuenta lectura + escritura).

Es una lectura secuencial sintética, no el patrón aleatorio de expertos de un
MoE. El modelo de coste usa una tasa efectiva de 40_323 MB/s
(`CostProfile::iter81_node().ram_bandwidth_mb_s`) calibrada con el Plan A de
iter-81; este benchmark da la referencia física de lectura.

Uso: python scripts/bench_ram_bw.py
"""

import threading
import time

import numpy as np

N_BYTES = 1 << 30  # 1 GiB en float64
THREADS = (1, 4, 14, 28)
REPS = 3


def bench_par_sum(a, n_threads):
    n = len(a)
    best = 0.0
    for _ in range(REPS):
        chunk = n // n_threads
        out = [0.0] * n_threads

        def work(i):
            start = i * chunk
            end = n if i == n_threads - 1 else (i + 1) * chunk
            out[i] = float(a[start:end].sum())

        t0 = time.perf_counter()
        ts = [threading.Thread(target=work, args=(i,)) for i in range(n_threads)]
        for t in ts:
            t.start()
        for t in ts:
            t.join()
        dt = time.perf_counter() - t0
        assert abs(sum(out) - n) < 1.0
        best = max(best, N_BYTES / dt / 1e9)
    return best


def bench_min_time(fn, bytes_moved):
    best = float("inf")
    for _ in range(REPS):
        t0 = time.perf_counter()
        fn()
        best = min(best, time.perf_counter() - t0)
    return bytes_moved / best / 1e9


def main():
    a = np.ones(N_BYTES // 8, dtype=np.float64)
    b = np.empty_like(a)
    ones = np.ones_like(a)
    for nt in THREADS:
        print(f"threads={nt} read_RAM_GBs={bench_par_sum(a, nt):.2f}", flush=True)
    dot_gbs = bench_min_time(lambda: float(np.dot(a, ones)), 2 * N_BYTES)
    print(f"dot_2arrays_GBs={dot_gbs:.2f}", flush=True)
    copy_gbs = bench_min_time(lambda: np.copyto(b, a), 2 * N_BYTES)
    print(f"copy_rw_GBs={copy_gbs:.2f}", flush=True)


if __name__ == "__main__":
    main()
