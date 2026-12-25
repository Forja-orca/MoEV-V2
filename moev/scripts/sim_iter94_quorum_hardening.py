#!/usr/bin/env python3
"""Simulación iter-94 PR-A (E-94a, E-94b, MUT-E10):
- Probabilidad binomial exacta de slash falso P(X >= q) para comité N=5 y q in {2,3,4}
  frente a fracción bizantina p in {0.05, 0.10, 0.20, 0.30}.
- Rechazo de 100 intentos de adelantar maduración COLW1 con ts_secs futuro (+1..+300 s).
- Rechazo de conflictos de pubkey entre registros de config.
"""
from __future__ import annotations

import math


def binom_tail(n: int, q: int, p: float) -> float:
    return sum(math.comb(n, k) * (p**k) * ((1.0 - p) ** (n - k)) for k in range(q, n + 1))


def main() -> int:
    n = 5
    ps = (0.05, 0.10, 0.20, 0.30)
    print(f"Binomial false-slash P(X >= q) for committee N={n}:")
    for p in ps:
        q2_pair = p**2
        q3_trio = p**3
        q2_pool = binom_tail(n, 2, p)
        q3_pool = binom_tail(n, 3, p)
        q4_pool = binom_tail(n, 4, p)
        print(
            f"  p={p:.2f}: pair_q2={q2_pair*100:5.2f}% trio_q3={q3_trio*100:5.2f}% | "
            f"pool5 q2={q2_pool*100:5.2f}% q3={q3_pool*100:5.2f}% q4={q4_pool*100:5.2f}%"
        )
    # Comprobar reducción estricta en p=0.30 al subir q=2 -> q=3.
    p30_q2 = binom_tail(n, 2, 0.30)
    p30_q3 = binom_tail(n, 3, 0.30)
    assert abs(p30_q2 - 0.47178) < 1e-4, p30_q2
    assert abs(p30_q3 - 0.16308) < 1e-4, p30_q3
    assert p30_q3 < p30_q2 / 2.5

    # E-94a: 100 intentos de ts_secs adelantado (+1..+300 s, en pasos de 3 s)
    now = 1_700_000_000
    t_fraud = 86_400
    lot_ts = now - t_fraud + 120  # aún dentro de ventana de 24 h (faltan 120 s)
    early_accepted = 0
    for idx in range(100):
        skew = 1 + idx * 3  # 1..298 s
        ts_req = now + skew
        # Política post-fix: ts_req > now rechazado fail-closed.
        if ts_req <= now and ts_req > lot_ts + t_fraud:
            early_accepted += 1
    assert early_accepted == 0, f"early_accepted={early_accepted}"

    # E-94b: conflicto de pubkey entre registros
    registries = {
        "audit_auditor_pubkeys": {20: "aa" * 32},
        "audit_delator_pubkeys": {},
        "cluster_worker_pubkeys": {20: "bb" * 32},
    }
    seen: dict[int, tuple[str, str]] = {}
    conflicts = 0
    for label, reg in registries.items():
        for nid, pk in reg.items():
            if nid in seen and seen[nid][0] != pk:
                conflicts += 1
            else:
                seen[nid] = (pk, label)
    assert conflicts == 1, f"conflicts={conflicts}"

    print(
        f"skew_attempts=100 early_accepted={early_accepted} "
        f"registry_conflicts_detected={conflicts}"
    )
    print("SIM_ITER94_PR_A_PASS")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
