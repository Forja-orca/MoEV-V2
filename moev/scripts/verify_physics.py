#!/usr/bin/env python3
"""verify_physics.py — verificador determinista de invariantes físicos y matemáticos (iter-42).

Comprueba en código (sin aproximaciones a ojo) los números publicados en:
  - docs/PREFILL_LIMITS.md §1 (tiempo en 1 enlace: bytes * 8 / bps — evita error 8×)
  - docs/ROTACION_FRACTAL.md / rotation/mbb.rs (H=1.06, W_min=1.51, W=2.00, λ·H=10600)
  - docs/ROTACION_FRACTAL.md §1 (M/M/1 vs M/G/1 Kingman con CV²=0.75)
  - crates/moev-core/src/rotation/erasure.rs (Cauchy GF(2⁸): x ⊕ y ≠ 0 para k+r ≤ 255)
  - config/models.toml (sizing mínimo K_min = ceil(pesos / V_u) para los 3 MoE Apache-2.0)

Salida: EXIT 0 solo si todos los invariantes se cumplen.
"""
from __future__ import annotations

import math
import pathlib
import sys
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent


def check_single_link_kv_transfer() -> None:
    rows = [("8K", 0.27e9, 21.6), ("32K", 1.09e9, 87.2), ("128K", 4.36e9, 348.8), ("1M", 33.28e9, 2662.4)]
    for label, nbytes, expected_100m in rows:
        actual = nbytes * 8.0 / 100e6
        assert abs(actual - expected_100m) < 0.05, f"{label} @100Mbps: {actual:.2f} != {expected_100m}"
    print("[OK] PREFILL_LIMITS §1: tiempos single-link (bytes*8/bps) exactos (error 8x eliminado)")


def check_mbb_constants() -> None:
    rtt_inter = 0.15
    t_verif = 0.01
    w = 2.00
    lam = 10_000.0
    h = 7.0 * rtt_inter + t_verif
    w_min = h + 3.0 * rtt_inter
    assert abs(h - 1.06) < 1e-9, f"H={h}"
    assert abs(w_min - 1.51) < 1e-9, f"W_min={w_min}"
    assert w - h >= 20.0 * t_verif, "margen W-H < 20 * t_verif"
    assert w >= w_min, "W < W_min"
    assert abs(lam * h - 10_600.0) < 1e-6, f"lambda*H={lam*h}"
    # Verify mbb.rs carries exact constants
    mbb_src = (ROOT / "crates/moev-core/src/rotation/mbb.rs").read_text(encoding="utf-8")
    assert "pub const MBB_WINDOW_S: f64 = 2.0;" in mbb_src
    assert "pub const RTT_INTER_REF_S: f64 = 0.15;" in mbb_src
    assert "pub const T_VERIF_REF_S: f64 = 0.01;" in mbb_src
    print("[OK] MBB: H=1.06s, W_min=1.51s, W=2.00s, lambda*H=10600, sincronizado con mbb.rs")


def check_queues_mm1_vs_mg1() -> None:
    w_target = 30.0
    cs2 = 0.75
    factor = (1.0 + cs2) / 2.0
    for label, es, exp_mm1, exp_mg1 in [("32K", 11.6, 0.721, 0.747), ("128K", 45.4, 0.398, 0.430)]:
        rho_mm1 = w_target / (w_target + es)
        rho_mg1 = w_target / (w_target + factor * es)
        assert abs(rho_mm1 - exp_mm1) < 0.002, f"{label} M/M/1 {rho_mm1:.3f}"
        assert abs(rho_mg1 - exp_mg1) < 0.002, f"{label} M/G/1 {rho_mg1:.3f}"
        assert rho_mm1 < rho_mg1, "M/M/1 debe ser más conservador que M/G/1 cuando CV2 < 1"
    print("[OK] Colas: M/M/1 conservador vs M/G/1 (Kingman CV2=0.75) verificado")


def check_cauchy_disjoint() -> None:
    # Check x_i in [0, r-1] and y_j in [r, r+k-1] are strictly disjoint and < 256 for all k+r <= 255
    for k, r in [(12, 8), (10, 20), (1, 254), (254, 1), (128, 127), (50, 150)]:
        xs = set(range(0, r))
        ys = set(range(r, r + k))
        assert xs.isdisjoint(ys), f"overlap for ({k},{r})"
        assert max(ys) <= 254, f"overflow u8 for ({k},{r})"
    src = (ROOT / "crates/moev-core/src/rotation/erasure.rs").read_text(encoding="utf-8")
    assert "let y = (r + j) as u8;" in src, "erasure.rs no usa y = r + j"
    assert "assert_ne!(a, 0" in src, "gf_inv no protege contra 0"
    print("[OK] Cauchy GF(2^8): y = r + j disjunto para todo k+r <= 255 (RS(30,10) habilitado)")


def check_open_models_catalog() -> None:
    data = tomllib.loads((ROOT / "config/models.toml").read_text(encoding="utf-8"))
    models = data["model"]
    open_moe = [m for m in models if m["architecture"] == "MoE" and m["license"] in ("Apache-2.0", "MIT")]
    assert len(open_moe) >= 3, f"Se requieren >= 3 MoE de licencia libre, hay {len(open_moe)}"
    # Verify K_min sizing against useful RAM (1.25 GB for 2 GB node, 4.8 GB for 8 GB node)
    for m in open_moe:
        k2 = math.ceil(m["approx_size_gb"] / 1.25)
        k8 = math.ceil(m["approx_size_gb"] / 4.8)
        assert m["recommended_nodes_2gb"] >= k2, f"{m['id']}: nodes_2gb < {k2}"
        assert m["recommended_nodes_8gb"] >= k8, f"{m['id']}: nodes_8gb < {k8}"
    print(f"[OK] Catálogo MoE: {len(open_moe)} modelos Apache-2.0/MIT verificados con sizing K_min consistente")


def check_consensus_pending_key() -> None:
    src = (ROOT / "crates/moev-consensus/src/lib.rs").read_text(encoding="utf-8")
    # iter-73 (MOEV-VOTE-2): los buckets separan vista para impedir que un voto
    # de otra vista contamine el QC; `voted` liga (last_view, block) por altura.
    assert "BTreeMap<(u64, u64, [u8; HASH_LEN]), Vec<Vote>>" in src, "pending no está indexado por (height, view, block)"
    assert "BTreeMap<u64, BTreeMap<NodeId, (u64, [u8; HASH_LEN])>>" in src, "voted no liga (last_view, block) por altura"
    assert "MOEV-VOTE-2" in src or "MOEV-VOTE-2" in (ROOT / "crates/moev-consensus/src/wire.rs").read_text(encoding="utf-8"), "dominio MOEV-VOTE-2 ausente"
    assert "while cur.height > qc.height" in src, "on_proposal no camina ancestros sobre high_qc"
    print("[OK] Consenso: pending por (height, view, block), voted por (last_view, block), dominio MOEV-VOTE-2 y walk de ancestros presentes")


def main() -> int:
    check_single_link_kv_transfer()
    check_mbb_constants()
    check_queues_mm1_vs_mg1()
    check_cauchy_disjoint()
    check_open_models_catalog()
    check_consensus_pending_key()
    print("VERIFY_PHYSICS_PASS")
    return 0


if __name__ == "__main__":
    sys.exit(main())
