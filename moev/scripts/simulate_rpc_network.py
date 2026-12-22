#!/usr/bin/env python3
"""simulate_rpc_network.py — simulador físico calibrado de llama.cpp GGML_RPC sobre LAN/WAN.

Compara `split-mode layer` vs `split-mode tensor` a través de enlaces reales:
  - Loopback TCP (0.05 ms RTT, 20 Gbps)
  - LAN 1 Gbps (0.5 ms RTT, 940 Mbps útil)
  - LAN 100 Mbps antigua (1.5 ms RTT, 92 Mbps útil)
  - WireGuard regional (12 ms RTT, 150 Mbps, overhead MTU 1360, pérdida 0.1%)
  - Tailscale P2P WAN (35 ms RTT, 80 Mbps, overhead MTU 1280, pérdida 0.5%)
  - WAN distante / DERP relay (120 ms RTT, 40 Mbps, pérdida 1.0%)

Física aplicada:
  - `layer` split: pesos se transfieren UNA vez al cargar (o desde `--cache` NVMe);
    durante decode cada transición entre workers envía `1 × hidden_dim × bytes_act`
    más `1 × RTT` por salto de etapa (para G workers = `G` transiciones ida+vuelta
    si el coordinador centraliza).
  - `tensor` split: cada capa sincroniza `2` all-reduces por token (`2 × L × G`
    barreras RTT) → colapsa en cuanto RTT > 1 ms.
  - Throughput TCP bajo pérdida (fórmula Mathis `MSS/(RTT*sqrt(p))` para Cubic vs
    techo por enlace en BBR sin colapso ante pérdidas ligeras).
  - Calibración con datos REALES medidos en iter-46 (`olmoe-7b` loopback:
    16.71 tok/s, `graph: splits = 3`, 2 workers).

Salida determinista (sin azar) y verificación por `--assert-physics`.
"""
from __future__ import annotations

import argparse
import json
import math
import sys

# Arquitectura real aproximada (bytes/elem f32 en activaciones RPC entre etapas).
MODELS = {
    "olmoe-7b": {"layers": 16, "hidden": 2048, "size_gb": 4.21, "t_compute_ms_cpu": 58.0, "measured_loopback_tps": 16.71},
    "gpt-oss-20b": {"layers": 24, "hidden": 2880, "size_gb": 12.11, "t_compute_ms_cpu": 175.0, "measured_loopback_tps": None},
    "qwen3-30b-a3b": {"layers": 48, "hidden": 2048, "size_gb": 18.56, "t_compute_ms_cpu": 150.0, "measured_loopback_tps": None},
    "qwen4-35b-a3b": {"layers": 40, "hidden": 2048, "size_gb": 22.0, "t_compute_ms_cpu": 140.0, "measured_loopback_tps": None},
}

LINKS = {
    "loopback": {"rtt_ms": 0.05, "bw_mbps": 20000.0, "mtu": 65535, "hdr_b": 40, "loss": 0.0, "bbr": True},
    "lan_1g": {"rtt_ms": 0.5, "bw_mbps": 940.0, "mtu": 1500, "hdr_b": 54, "loss": 0.0001, "bbr": True},
    "lan_100m": {"rtt_ms": 1.5, "bw_mbps": 92.0, "mtu": 1500, "hdr_b": 54, "loss": 0.0005, "bbr": True},
    "wireguard_reg": {"rtt_ms": 12.0, "bw_mbps": 150.0, "mtu": 1360, "hdr_b": 92, "loss": 0.001, "bbr": True},
    "tailscale_p2p": {"rtt_ms": 35.0, "bw_mbps": 80.0, "mtu": 1280, "hdr_b": 92, "loss": 0.005, "bbr": True},
    "wan_derp_120ms": {"rtt_ms": 120.0, "bw_mbps": 40.0, "mtu": 1280, "hdr_b": 92, "loss": 0.01, "bbr": False},
}

KV_FACTOR = {"f16": 2.0, "q8_0": 1.0, "q4_0": 0.5}


def effective_bw_bps(link: dict) -> float:
    payload_eff = max(0.5, (link["mtu"] - link["hdr_b"]) / link["mtu"])
    raw_bps = link["bw_mbps"] * 1e6 / 8.0 * payload_eff
    if link["loss"] > 0 and not link["bbr"]:
        # Mathis TCP Cubic bound (c=1.22) in bytes/s
        mss = max(512.0, link["mtu"] - link["hdr_b"])
        rtt_s = link["rtt_ms"] / 1000.0
        mathis = (1.22 * mss) / (rtt_s * math.sqrt(link["loss"]))
        return min(raw_bps, mathis)
    return raw_bps


def simulate_case(model_id: str, link_id: str, n_workers: int, split_mode: str, kv_type: str, ctx: int, cached: bool) -> dict:
    m = MODELS[model_id]
    l = LINKS[link_id]
    bw_bps = effective_bw_bps(l)
    rtt_ms = l["rtt_ms"]
    act_bytes = m["hidden"] * 4.0  # f32 residual activation tensor

    if split_mode == "layer":
        # En ggml-rpc coordinador centralizado: cada frontera entre splits paga RTT + serialización.
        # Con n_workers=2 hay 3 splits (coord->w1->w2->coord) = 2*n_workers - 1 transiciones aprox.
        n_hops = n_workers + 1 if n_workers >= 1 else 0
        # RPC síncrono de ggml-rpc añade micro-roundtrips de comando (~2 RTT/hop en layer split).
        sync_ms = n_hops * (rtt_ms * 1.0)
        xfer_ms = n_hops * (act_bytes / bw_bps) * 1000.0
    else:
        # tensor split: 2 all-reduces por capa (atención + FFN) entre todos los workers.
        n_hops = 2 * m["layers"] * max(1, n_workers)
        sync_ms = n_hops * rtt_ms
        xfer_ms = n_hops * (act_bytes / bw_bps) * 1000.0

    # Carga inicial de pesos desde coordinador (si no hay --cache local en el worker).
    load_bytes = m["size_gb"] * 1e9 * (0.05 if cached else 0.95)
    load_s = load_bytes / bw_bps

    # Memoria aproximada por worker (pesos + KV cache proporcional).
    kv_gb_total = m["layers"] * 2 * (m["hidden"] / 4.0) * ctx * KV_FACTOR[kv_type] / 1e9
    ram_per_worker_gb = (m["size_gb"] + kv_gb_total) / max(1, n_workers)

    total_ms_per_tok = m["t_compute_ms_cpu"] + sync_ms + xfer_ms
    tps = 1000.0 / total_ms_per_tok
    comm_share = (sync_ms + xfer_ms) / total_ms_per_tok
    verdict = "excelente" if comm_share < 0.15 else ("usable" if comm_share < 0.50 else "cuello_red")
    return {
        "model": model_id,
        "link": link_id,
        "workers": n_workers,
        "split_mode": split_mode,
        "kv_type": kv_type,
        "ctx": ctx,
        "cached": cached,
        "eff_bw_mbps": round(bw_bps * 8.0 / 1e6, 2),
        "compute_ms": round(m["t_compute_ms_cpu"], 2),
        "comm_ms": round(sync_ms + xfer_ms, 2),
        "comm_share_pct": round(comm_share * 100.0, 1),
        "pred_tok_s": round(tps, 2),
        "cold_load_s": round(load_s, 1),
        "est_ram_worker_gb": round(ram_per_worker_gb, 2),
        "verdict": verdict,
    }


def run_assertions() -> None:
    # 1. Calibración contra olmoe-7b real loopback (iter-46: 16.71 tok/s).
    c_lb = simulate_case("olmoe-7b", "loopback", 2, "layer", "f16", 1024, False)
    assert abs(c_lb["pred_tok_s"] - 16.71) < 1.5, f"Calibración olmoe loopback fuera de margen: {c_lb}"
    # 2. Layer split SIEMPRE vence a tensor split en LAN/WAN (RTT >= 0.5 ms).
    for lk in ("lan_1g", "lan_100m", "wireguard_reg", "tailscale_p2p", "wan_derp_120ms"):
        la = simulate_case("qwen3-30b-a3b", lk, 3, "layer", "q8_0", 4096, True)
        te = simulate_case("qwen3-30b-a3b", lk, 3, "tensor", "q8_0", 4096, True)
        assert la["pred_tok_s"] > te["pred_tok_s"] * 2.0, f"Física rota en {lk}: layer={la} tensor={te}"
    # 3. --cache reduce carga inicial >= 15x.
    no_c = simulate_case("gpt-oss-20b", "wireguard_reg", 2, "layer", "q8_0", 4096, False)
    with_c = simulate_case("gpt-oss-20b", "wireguard_reg", 2, "layer", "q8_0", 4096, True)
    assert no_c["cold_load_s"] >= with_c["cold_load_s"] * 15.0
    # 4. Cuantización KV q8_0 y q4_0 reducen RAM por worker frente a f16.
    r16 = simulate_case("qwen3-30b-a3b", "lan_1g", 4, "layer", "f16", 32768, True)
    r8 = simulate_case("qwen3-30b-a3b", "lan_1g", 4, "layer", "q8_0", 32768, True)
    r4 = simulate_case("qwen3-30b-a3b", "lan_1g", 4, "layer", "q4_0", 32768, True)
    assert r16["est_ram_worker_gb"] > r8["est_ram_worker_gb"] > r4["est_ram_worker_gb"]
    print("RPC_NET_SIM_ASSERT_PASS")


def main() -> int:
    ap = argparse.ArgumentParser(description="Simulador físico de llama.cpp GGML_RPC en LAN/WAN")
    ap.add_argument("--model", choices=sorted(MODELS), default="gpt-oss-20b")
    ap.add_argument("--workers", type=int, default=2)
    ap.add_argument("--kv-type", choices=sorted(KV_FACTOR), default="q8_0")
    ap.add_argument("--ctx", type=int, default=4096)
    ap.add_argument("--cached", action="store_true")
    ap.add_argument("--json", action="store_true")
    ap.add_argument("--assert-physics", action="store_true")
    args = ap.parse_args()

    if args.assert_physics:
        run_assertions()
        return 0

    rows = []
    for lk in LINKS:
        rows.append(simulate_case(args.model, lk, args.workers, "layer", args.kv_type, args.ctx, args.cached))
        rows.append(simulate_case(args.model, lk, args.workers, "tensor", args.kv_type, args.ctx, args.cached))

    if args.json:
        print(json.dumps(rows, indent=2))
        return 0

    print(f"# Simulación física GGML_RPC — {args.model}, {args.workers} workers, KV={args.kv_type}, ctx={args.ctx}, cache={args.cached}")
    print(f"{'Enlace':16s} {'Split':7s} {'BW_Mbps':8s} {'Comp_ms':8s} {'Comm_ms':8s} {'Red_%':6s} {'tok/s':7s} {'Load_s':7s} {'RAM/w_GB':8s} Veredicto")
    for r in rows:
        print(
            f"{r['link']:16s} {r['split_mode']:7s} {r['eff_bw_mbps']:8.1f} "
            f"{r['compute_ms']:8.1f} {r['comm_ms']:8.1f} {r['comm_share_pct']:6.1f} "
            f"{r['pred_tok_s']:7.2f} {r['cold_load_s']:7.1f} {r['est_ram_worker_gb']:8.2f} {r['verdict']}"
        )
    return 0


if __name__ == "__main__":
    sys.exit(main())
