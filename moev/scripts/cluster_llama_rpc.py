#!/usr/bin/env python3
"""cluster_llama_rpc.py — generador seguro y listo para LAN/WAN de clusters llama.cpp RPC para MoEV.

Objetivo: unir hardware modesto/reciclado (RAM/VRAM agregadas) para servir los
modelos MoE Apache-2.0 de `config/models.toml` mediante `llama.cpp` (`GGML_RPC=ON`).

Guardas de seguridad (fail-closed):
  - `ggml-rpc` NO tiene autenticación ni cifrado integrados. Este script
    RECHAZA por defecto direcciones públicas (no-loopback / no-RFC1918 / no-ULA /
    no-CGNAT-Tailscale `100.64.0.0/10`) salvo `--allow-public-insecure`.
  - Perfiles `wireguard` y `tailscale` añaden recomendaciones MTU (1280/1360),
    TCP BBR, firewall por interfaz de túnel, `--cache` en NVMe/disco rápido y
    KV cuantizada (`-ctk q8_0 -ctv q8_0`) para reducir bytes por paso.
  - Siempre usar `--split-mode layer` (NUNCA `tensor` sobre LAN/WAN).

Ejemplo (2-3 PCs en LAN o Tailscale):
  python scripts/cluster_llama_rpc.py --model qwen3-30b-a3b \\
      --gguf /models/Qwen3-30B-A3B-Q4_K_M.gguf \\
      --workers 192.168.1.50:50052,192.168.1.51:50052 \\
      --profile lan --kv-type q8_0 --cache-dir /var/lib/moev/rpc-cache
"""
from __future__ import annotations

import argparse
import ipaddress
import math
import pathlib
import re
import shlex
import sys
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent
TAILSCALE_CGNAT = ipaddress.ip_network("100.64.0.0/10")

PROFILE_DEFAULTS = {
    "loopback": {"mtu": 65535, "iface": "lo", "notes": "Pruebas locales en una máquina."},
    "lan": {
        "mtu": 1500,
        "iface": "eth0",
        "notes": "LAN privada/VLAN dedicada (<5 ms RTT). Restringir puerto 50052 a la subred.",
    },
    "wireguard": {
        "mtu": 1360,
        "iface": "wg0",
        "notes": "Túnel WireGuard cifrado (MTU 1360, UDP directo, TCP BBR recomendado).",
    },
    "tailscale": {
        "mtu": 1280,
        "iface": "tailscale0",
        "notes": "Tailscale P2P (verificar `tailscale status` -> direct, sin DERP relay; MTU 1280).",
    },
}


SAFE_V4_NETS = (
    ipaddress.ip_network("10.0.0.0/8"),
    ipaddress.ip_network("172.16.0.0/12"),
    ipaddress.ip_network("192.168.0.0/16"),
    ipaddress.ip_network("100.64.0.0/10"),  # Tailscale CGNAT
    ipaddress.ip_network("169.254.0.0/16"),  # link-local IPv4
)
SAFE_V6_NETS = (
    ipaddress.ip_network("fc00::/7"),  # IPv6 ULA
    ipaddress.ip_network("fe80::/10"),  # link-local IPv6
)
HOST_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._:-]*$")
IMDS_V4 = ipaddress.ip_address("100.100.100.200")
IMDS_V6 = ipaddress.ip_address("fd00:ec2::254")
LINK_LOCAL_V4 = ipaddress.ip_network("169.254.0.0/16")
LINK_LOCAL_V6 = ipaddress.ip_network("fe80::/10")


def ps_quote(val: str) -> str:
    return "'" + val.replace("'", "''") + "'"


def is_safe_private_host(host: str) -> bool:
    if host in ("localhost", "127.0.0.1", "::1"):
        return True
    try:
        ip = ipaddress.ip_address(host)
    except ValueError:
        return False
    if isinstance(ip, ipaddress.IPv6Address):
        if ip.ipv4_mapped is not None:
            ip = ip.ipv4_mapped
        elif ip == IMDS_V6 or ip in LINK_LOCAL_V6:
            return False
        elif ip.packed[:12] == b"\x00" * 12 and not ip.is_unspecified and not ip.is_loopback:
            ip = ipaddress.IPv4Address(ip.packed[12:])
    # NO depender de ip.is_private (Python devuelve True para 0.0.0.0, :: y RFC 5737).
    # Bloquear IMDS cloud (169.254.0.0/16, 100.100.100.200, fd00:ec2::254) y fe80::/10.
    if ip.is_unspecified or ip.is_multicast or ip.is_reserved:
        return False
    if ip.is_loopback:
        return True
    if isinstance(ip, ipaddress.IPv4Address):
        if ip in LINK_LOCAL_V4 or ip == IMDS_V4:
            return False
        return any(ip in net for net in SAFE_V4_NETS)
    return any(ip in net for net in SAFE_V6_NETS)


def parse_worker(entry: str, allow_public: bool) -> tuple[str, int]:
    if ":" not in entry:
        raise ValueError(f"Worker inválido (esperado host:puerto): {entry!r}")
    host, port_s = entry.rsplit(":", 1)
    host = host.strip("[]")
    if not host or not HOST_RE.match(host):
        raise ValueError(f"Host inválido: {host!r}")
    port = int(port_s)
    if not (1 <= port <= 65535):
        raise ValueError(f"Puerto inválido: {port}")
    if not allow_public and not is_safe_private_host(host):
        raise ValueError(
            f"RECHAZADO (fail-closed): {host} no es IP privada/loopback/Tailscale CGNAT "
            "(0.0.0.0, ::, multicast y rangos reservados también se rechazan). "
            "ggml-rpc carece de autenticación; usa WireGuard/Tailscale/VLAN o pasa "
            "--allow-public-insecure bajo tu responsabilidad."
        )
    return host, port


def validate_tensor_split(spec: str | None, n_workers: int) -> str | None:
    if not spec:
        return None
    parts = [p.strip() for p in spec.split(",") if p.strip()]
    vals = [float(p) for p in parts]
    if any(not math.isfinite(v) or v <= 0 for v in vals):
        raise ValueError("--tensor-split exige valores finitos y positivos.")
    if len(vals) not in (n_workers, n_workers + 1):
        raise ValueError(
            f"--tensor-split tiene {len(vals)} pesos; esperado {n_workers} (solo workers) "
            f"o {n_workers + 1} (workers + host)."
        )
    return ",".join(f"{v:g}" for v in vals)


def load_model(model_id: str) -> dict:
    data = tomllib.loads((ROOT / "config/models.toml").read_text(encoding="utf-8"))
    for m in data["model"]:
        if m["id"] == model_id or m.get("gateway_alias") == model_id:
            return m
    valid = ", ".join(m["id"] for m in data["model"])
    raise KeyError(f"Modelo desconocido: {model_id!r} (disponibles: {valid})")


def build_plan(args: argparse.Namespace) -> str:
    model = load_model(args.model)
    workers = [
        parse_worker(w.strip(), args.allow_public_insecure)
        for w in args.workers.split(",")
        if w.strip()
    ]
    if not workers:
        raise ValueError("Se requiere al menos un worker RPC.")
    if not args.allow_public_insecure and not is_safe_private_host(args.bind):
        raise ValueError(
            f"RECHAZADO (fail-closed): --bind {args.bind} es público; deja 127.0.0.1 "
            "o usa IP privada/túnel (moev-gateway se encarga de la auth Bearer)."
        )
    if not (1 <= args.port <= 65535):
        raise ValueError(f"--port inválido: {args.port}")
    if args.ctx <= 0 or args.worker_threads <= 0 or args.coord_threads <= 0 or args.ngl < 0:
        raise ValueError("--ctx y threads deben ser > 0; --ngl debe ser >= 0.")
    ts_arg = validate_tensor_split(args.tensor_split, len(workers))
    prof = PROFILE_DEFAULTS[args.profile]
    rpc_arg = ",".join(f"[{h}]:{p}" if ":" in h else f"{h}:{p}" for h, p in workers)
    coord_rpc_arg = (
        ",".join(f"127.0.0.1:{15000 + i}" for i in range(1, len(workers) + 1))
        if args.ssh_tunnel
        else rpc_arg
    )

    kv_flags = ""
    if args.kv_type != "f16":
        kv_flags = f" -ctk {args.kv_type} -ctv {args.kv_type}"
    ts_flags = f" --tensor-split {ts_arg}" if ts_arg else ""
    cache_flag = " --cache" if args.cache_dir else ""
    cache_env_sh = f"LLAMA_CACHE={shlex.quote(args.cache_dir)} " if args.cache_dir else ""
    ngl_flag = f" -ngl {args.ngl}" if args.ngl is not None else " -ngl 99"

    lines = [
        f"# MoEV Cluster Plan — {model['id']} ({model['repo']}, {model['license']})",
        f"# Params: {model['total_params_b']}B total / {model['active_params_b']}B activos · ~{model['approx_size_gb']} GB ({model['recommended_quant']})",
        f"# Perfil: {args.profile} — {prof['notes']}",
        f"# Workers ({len(workers)}): {rpc_arg}",
        f"# KV cache: {args.kv_type} · split-mode: layer (evitar tensor en LAN/WAN)",
        "# Seguridad: ggml-rpc sin auth nativa → bind SOLO en IP de LAN/VPN + firewall.",
        "",
    ]
    if args.profile in ("wireguard", "tailscale"):
        lines += [
            "# 0. Ajuste de red recomendado en Linux (WireGuard/Tailscale):",
            f"#    sudo ip link set dev {prof['iface']} mtu {prof['mtu']}",
            "#    sudo sysctl -w net.core.default_qdisc=fq net.ipv4.tcp_congestion_control=bbr",
            "#    (si usas Tailscale: confirmar conexión directa UDP en `tailscale status`, NO DERP)",
            "",
        ]
    lines.append("# 1. En cada máquina worker (compilada con -DGGML_RPC=ON):")
    for idx, (h, p) in enumerate(workers, 1):
        lines.append(
            f"# Worker {idx} ({h}:{p}):"
        )
        lines.append(
            f"bash scripts/join-rpc-worker.sh --host {shlex.quote(h)} --port {p} --threads {args.worker_threads}"
            + (f" --cache-dir {shlex.quote(args.cache_dir)}" if args.cache_dir else "")
        )
        lines.append(
            f"#   (manual: {cache_env_sh}ggml-rpc-server -H {shlex.quote(h)} -p {p} -t {args.worker_threads}{cache_flag})"
        )
        lines.append(
            f"#   (Windows PowerShell: .\\scripts\\join-rpc-worker.ps1 -BindHost {ps_quote(h)} -Port {p} -Threads {args.worker_threads}"
            + (f" -CacheDir {ps_quote(args.cache_dir)}" if args.cache_dir else "")
            + ")"
        )
    if args.ssh_tunnel:
        lines += [
            "",
            "# 1b. Alternativa sin VPN (túnel SSH cifrado desde el coordinador):",
            *[
                f"ssh -N -o BatchMode=yes -o StrictHostKeyChecking=yes -o ExitOnForwardFailure=yes -o ServerAliveInterval=30 -L {shlex.quote(f'{15000 + i}:' + (f'[{h}]' if ':' in h else h) + f':{p}')} {shlex.quote('usuario@' + h)} &"
                for i, (h, p) in enumerate(workers, 1)
            ],
            f"#    Paso 2 apunta ya al túnel local: --rpc {coord_rpc_arg}",
        ]
    bind_url_host = f"[{args.bind}]" if ":" in args.bind else args.bind
    lines += [
        "",
        "# 2. En el nodo coordinador (llama-server detrás de moev-gateway):",
        f"llama-server -m {shlex.quote(args.gguf)} --rpc {shlex.quote(coord_rpc_arg)} "
        f"--split-mode layer{ngl_flag}{ts_flags}{kv_flags} "
        f"--ctx-size {args.ctx} -t {args.coord_threads} -tb {args.coord_threads} "
        f"--host {shlex.quote(args.bind)} --port {args.port} -lv 4",
        "",
        "# 3. Firewall recomendado en cada worker (permitir SOLO IP del coordinador):",
        *[
            f"#    Linux ufw (puerto {p}):   sudo ufw allow in on {prof['iface']} from <COORD_IP> to any port {p} proto tcp"
            for p in sorted({p for _, p in workers})
        ],
        *[
            f"#    Windows PS (puerto {p}):  New-NetFirewallRule -DisplayName 'MoEV-RPC-{p}' -Direction Inbound -Protocol TCP -LocalPort {p} -RemoteAddress <COORD_IP> -Action Allow"
            for p in sorted({p for _, p in workers})
        ],
        "",
        "# 4. Conectar moev-gateway (gateway.toml, sin secretos):",
        f'backend_url = "http://{bind_url_host}:{args.port}"',
        f'models = ["{model["id"]}", "{model["gateway_alias"]}"]',
        "",
        "# 5. Verificar descarga real de capas en -lv 4:",
        "#    Buscar: 'offloaded X/X layers', 'RPC0[<ip>:<puerto>] model buffer size', 'splits ='",
    ]
    return "\n".join(lines) + "\n"


def main() -> int:
    ap = argparse.ArgumentParser(description="Orquestador seguro llama.cpp RPC LAN/WAN para MoEV")
    ap.add_argument("--model", required=True, help="ID o alias de config/models.toml")
    ap.add_argument("--gguf", required=True, help="Ruta al archivo GGUF en el coordinador")
    ap.add_argument("--workers", required=True, help="Lista coma-separada host:puerto")
    ap.add_argument("--profile", choices=sorted(PROFILE_DEFAULTS), default="lan")
    ap.add_argument("--kv-type", choices=("f16", "q8_0", "q4_0"), default="q8_0")
    ap.add_argument("--cache-dir", default=None, help="Directorio local rápido para cache de pesos RPC")
    ap.add_argument("--tensor-split", default=None, help="Pesos asimétricos coma-separados (ej. 3,1)")
    ap.add_argument("--ngl", type=int, default=99, help="Capas a descargar (default: 99)")
    ap.add_argument("--worker-threads", type=int, default=4)
    ap.add_argument("--coord-threads", type=int, default=4)
    ap.add_argument("--bind", default="127.0.0.1", help="Bind de llama-server (default: 127.0.0.1)")
    ap.add_argument("--port", type=int, default=8080, help="Puerto de llama-server (default: 8080)")
    ap.add_argument("--ctx", type=int, default=4096, help="Contexto n_ctx (default: 4096)")
    ap.add_argument("--ssh-tunnel", action="store_true", help="Emitir comandos de túnel SSH cifrado")
    ap.add_argument("--out", default=None, help="Guardar el plan en un fichero")
    ap.add_argument("--allow-public-insecure", action="store_true")
    args = ap.parse_args()

    plan = build_plan(args)
    if args.out:
        pathlib.Path(args.out).write_text(plan, encoding="utf-8", newline="\n")
    sys.stdout.write(plan)
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Exception as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        sys.exit(1)
