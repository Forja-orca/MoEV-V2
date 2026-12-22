#!/usr/bin/env python3
"""cluster_llama_rpc.py — generador seguro de topologías llama.cpp RPC para MoEV.

Objetivo: unir hardware modesto/reciclado (RAM/VRAM agregadas) para servir los
modelos MoE Apache-2.0 de `config/models.toml` mediante `llama.cpp` (`GGML_RPC=ON`).

Guardas de seguridad (fail-closed):
  - `ggml-rpc` NO tiene autenticación integrada. Este script RECHAZA por defecto
    direcciones públicas (no-loopback / no-RFC1918 / no-ULA) salvo que el
    operador pase explícitamente `--allow-public-insecure`.
  - En producción multi-máquina debe usarse sobre LAN aislada, VLAN o túnel
    cifrado (WireGuard / Tailscale) y autenticar el tráfico al usuario mediante
    `moev-gateway` (`Authorization: Bearer sk-moev-...`).

Ejemplo:
  python scripts/cluster_llama_rpc.py --model qwen3-30b-a3b \\
      --gguf /models/Qwen3-30B-A3B-Q4_K_M.gguf \\
      --workers 192.168.1.50:50052,192.168.1.51:50052,192.168.1.52:50052
"""
from __future__ import annotations

import argparse
import ipaddress
import pathlib
import sys
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent


def is_private_or_loopback(host: str) -> bool:
    if host in ("localhost", "127.0.0.1", "::1"):
        return True
    try:
        ip = ipaddress.ip_address(host)
    except ValueError:
        return False
    return ip.is_loopback or ip.is_private or ip.is_link_local


def parse_worker(entry: str, allow_public: bool) -> tuple[str, int]:
    if ":" not in entry:
        raise ValueError(f"Worker inválido (esperado host:puerto): {entry!r}")
    host, port_s = entry.rsplit(":", 1)
    host = host.strip("[]")
    port = int(port_s)
    if not (1 <= port <= 65535):
        raise ValueError(f"Puerto inválido: {port}")
    if not allow_public and not is_private_or_loopback(host):
        raise ValueError(
            f"RECHAZADO (fail-closed): {host} no es IP privada/loopback. "
            "ggml-rpc carece de autenticación; usa WireGuard/VLAN o pasa "
            "--allow-public-insecure bajo tu responsabilidad."
        )
    return host, port


def load_model(model_id: str) -> dict:
    data = tomllib.loads((ROOT / "config/models.toml").read_text(encoding="utf-8"))
    for m in data["model"]:
        if m["id"] == model_id or m.get("gateway_alias") == model_id:
            return m
    valid = ", ".join(m["id"] for m in data["model"])
    raise KeyError(f"Modelo desconocido: {model_id!r} (disponibles: {valid})")


def main() -> int:
    ap = argparse.ArgumentParser(description="Orquestador seguro llama.cpp RPC para MoEV")
    ap.add_argument("--model", required=True, help="ID de config/models.toml (p.ej. qwen3-30b-a3b)")
    ap.add_argument("--gguf", required=True, help="Ruta al archivo GGUF en el coordinador")
    ap.add_argument("--workers", required=True, help="Lista coma-separada host:puerto de rpc-server")
    ap.add_argument("--bind", default="127.0.0.1", help="Bind de llama-server (default: 127.0.0.1)")
    ap.add_argument("--port", type=int, default=8080, help="Puerto de llama-server (default: 8080)")
    ap.add_argument("--ctx", type=int, default=8192, help="Contexto n_ctx (default: 8192)")
    ap.add_argument("--allow-public-insecure", action="store_true")
    args = ap.parse_args()

    model = load_model(args.model)
    workers = [parse_worker(w.strip(), args.allow_public_insecure) for w in args.workers.split(",") if w.strip()]
    if not workers:
        raise ValueError("Se requiere al menos un worker RPC.")
    rpc_arg = ",".join(f"{h}:{p}" for h, p in workers)

    print(f"# MoEV Cluster Plan — {model['id']} ({model['repo']}, {model['license']})")
    print(f"# Params: {model['total_params_b']}B total / {model['active_params_b']}B activos · ~{model['approx_size_gb']} GB ({model['recommended_quant']})")
    print(f"# Workers ({len(workers)}): {rpc_arg}")
    print(f"# Seguridad: ggml-rpc sin auth nativa → usar solo en LAN privada / WireGuard / VLAN.")
    print()
    print("# 1. En cada máquina worker (compilada con -DGGML_RPC=ON):")
    for h, p in workers:
        print(f"ggml-rpc-server --host {h} --port {p}")
    print()
    print("# 2. En el nodo coordinador (llama-server detrás de moev-gateway):")
    print(
        f"llama-server -m {args.gguf} --rpc {rpc_arg} "
        f"--split-mode layer --ctx-size {args.ctx} "
        f"--host {args.bind} --port {args.port}"
    )
    print()
    print("# 3. Conectar moev-gateway (gateway.toml):")
    print(f'backend_url = "http://{args.bind}:{args.port}"')
    print(f'models = ["{model["id"]}", "{model["gateway_alias"]}"]')
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Exception as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        sys.exit(1)
