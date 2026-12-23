#!/usr/bin/env python3
"""calc_onpath.py — verificador determinista de leyes on-path (Spec v1.0) y
correcciones de prefill multi-llamada (`MATH_ONPATH.md`, `MULTI_CALL_PREFILL.md`)."""
from __future__ import annotations

import math
import sys

BUDGET_MS = 500.0
T_PROTO_MS = 4.0
ALPHA = 0.7
B_DEF = 1.0 + 4.0 * ALPHA
GFLOPS_GPU = 2700.0
GFLOPS_CPU8 = 30.0
GFLOPS_CPU1 = 7.0


def k_max_strict(budget_ms: float, b: float, rtt_ms: float) -> int:
    return math.floor((budget_ms * b - T_PROTO_MS) / rtt_ms) + 1


def t_tok_ms(k: int, rtt_ms: float, active_b: float, k_drafts: int, gflops: float) -> float:
    b = 1.0 + k_drafts * ALPHA
    t_comp = ((k_drafts + 1) * 2.0 * active_b / gflops) * 1000.0
    return ((k - 1) * rtt_ms + t_comp + T_PROTO_MS) / b


def main() -> int:
    assert abs(B_DEF - 3.8) < 1e-12
    assert [k_max_strict(BUDGET_MS, B_DEF, r) for r in (10, 20, 50, 100, 150)] == [190, 95, 38, 19, 13]
    assert round(t_tok_ms(10, 20, 3.0, 4, GFLOPS_GPU), 1) == 51.3
    assert round(t_tok_ms(10, 100, 3.0, 4, GFLOPS_GPU), 1) == 240.8
    assert round(t_tok_ms(4, 100, 1.0, 4, GFLOPS_GPU), 1) == 81.0
    assert round(t_tok_ms(4, 100, 1.0, 4, GFLOPS_CPU8), 1) == 167.7
    assert round(t_tok_ms(4, 100, 1.0, 4, GFLOPS_CPU1), 1) == 455.9
    assert t_tok_ms(25, 100, 10.0, 4, GFLOPS_GPU) > 500.0
    assert t_tok_ms(25, 100, 10.0, 6, GFLOPS_GPU) <= 500.0
    # Multi-call prefill checks (gpt-oss-20b)
    p_active, layers, d_model, n_kv, head_dim = 3.6e9, 24, 2880, 8, 64
    assert abs(131072 / (131072 + 500) - 0.996200) < 1e-5
    assert abs((5 * 131072 * 2 * p_active) / 1e15 - 4.718592) < 1e-4
    assert abs((5 * 4000 * 2 * p_active) / 1e12 - 144.0) < 1e-6
    assert abs((2 * layers * n_kv * head_dim * 0.5) * 131072 / 1e9 - 1.610612736) < 1e-6
    ffn_131k = 2 * p_active * 131072
    attn_full_131k = 4 * layers * d_model * (131072 ** 2)
    assert attn_full_131k / (ffn_131k + attn_full_131k) > 0.83
    print("CALC_ONPATH_PASS")
    return 0


if __name__ == "__main__":
    sys.exit(main())
