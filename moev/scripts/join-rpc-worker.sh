#!/usr/bin/env bash
# join-rpc-worker.sh — arranca un worker ggml-rpc-server seguro (fail-closed).
# Rechaza bind a 0.0.0.0 o IPs públicas salvo --allow-public-insecure.
set -euo pipefail

HOST=""
PORT=50052
THREADS=4
CACHE_DIR=""
RPC_BIN="${RPC_BIN:-ggml-rpc-server}"
ALLOW_PUBLIC=0

while [ $# -gt 0 ]; do
  case "$1" in
    --host) [ $# -ge 2 ] || { echo "ERROR: falta valor para --host" >&2; exit 2; }; HOST="$2"; shift 2 ;;
    --port) [ $# -ge 2 ] || { echo "ERROR: falta valor para --port" >&2; exit 2; }; PORT="$2"; shift 2 ;;
    --threads) [ $# -ge 2 ] || { echo "ERROR: falta valor para --threads" >&2; exit 2; }; THREADS="$2"; shift 2 ;;
    --cache-dir) [ $# -ge 2 ] || { echo "ERROR: falta valor para --cache-dir" >&2; exit 2; }; CACHE_DIR="$2"; shift 2 ;;
    --bin) [ $# -ge 2 ] || { echo "ERROR: falta valor para --bin" >&2; exit 2; }; RPC_BIN="$2"; shift 2 ;;
    --allow-public-insecure) ALLOW_PUBLIC=1; shift ;;
    -h|--help)
      echo "Uso: $0 --host <IP_PRIVADA_O_VPN> [--port 50052] [--threads 4] [--cache-dir DIR] [--bin RUTA]"
      exit 0 ;;
    *) echo "ERROR: argumento desconocido: $1" >&2; exit 2 ;;
  esac
done

if [ -z "$HOST" ]; then
  echo "ERROR: --host obligatorio (IP de LAN privada, WireGuard o Tailscale; nunca 0.0.0.0/:: por defecto)." >&2
  exit 2
fi

PY_BIN=""
if command -v python3 >/dev/null 2>&1; then
  PY_BIN="python3"
elif command -v python >/dev/null 2>&1; then
  PY_BIN="python"
else
  echo "ERROR: se requiere python3 o python para validar --host/--port/--threads (fail-closed)." >&2
  exit 1
fi

"$PY_BIN" - "$HOST" "$PORT" "$THREADS" "$ALLOW_PUBLIC" <<'PY' || exit 1
import ipaddress, sys
host, port_s, threads_s, allow = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4] == "1"
port = int(port_s)
if not (1 <= port <= 65535):
    raise SystemExit(f"Puerto inválido: {port}")
threads = int(threads_s)
if threads < 1:
    raise SystemExit(f"Threads inválido: {threads}")
host_clean = host.strip("[]")
if host_clean not in ("localhost", "127.0.0.1", "::1") and not allow:
    ip = ipaddress.ip_address(host_clean)
    if isinstance(ip, ipaddress.IPv6Address):
        if ip.ipv4_mapped is not None:
            ip = ip.ipv4_mapped
        elif ip == ipaddress.ip_address("fd00:ec2::254") or ip in ipaddress.ip_network("fe80::/10"):
            raise SystemExit(f"RECHAZADO (fail-closed): {host} es IMDS/link-local IPv6.")
        elif ip.packed[:12] == b"\x00" * 12 and not ip.is_unspecified and not ip.is_loopback:
            ip = ipaddress.IPv4Address(ip.packed[12:])
    # NO confiar en ip.is_private (incluye 0.0.0.0, :: y RFC 5737).
    # Bloquear IMDS cloud (169.254.0.0/16, 100.100.100.200, fd00:ec2::254, FE-20).
    imds_net = ipaddress.ip_network("169.254.0.0/16")
    alibaba_imds = ipaddress.ip_address("100.100.100.200")
    if ip.is_unspecified or ip.is_multicast or ip.is_reserved or (isinstance(ip, ipaddress.IPv4Address) and (ip in imds_net or ip == alibaba_imds)):
        raise SystemExit(f"RECHAZADO (fail-closed): {host} es unspecified/multicast/reservada/IMDS.")
    v4_nets = (
        ipaddress.ip_network("10.0.0.0/8"),
        ipaddress.ip_network("172.16.0.0/12"),
        ipaddress.ip_network("192.168.0.0/16"),
        ipaddress.ip_network("100.64.0.0/10"),
    )
    v6_nets = (ipaddress.ip_network("fc00::/7"),)
    safe = ip.is_loopback or (
        any(ip in n for n in v4_nets) if isinstance(ip, ipaddress.IPv4Address) else any(ip in n for n in v6_nets)
    )
    if not safe:
        raise SystemExit(f"RECHAZADO (fail-closed): {host} no es IP privada/loopback/VPN y ggml-rpc no autentica.")
PY

BIND_ADDR="${HOST#[}"
BIND_ADDR="${BIND_ADDR%]}"
ARGS=(-H "$BIND_ADDR" -p "$PORT" -t "$THREADS")
if [ -n "$CACHE_DIR" ]; then
  mkdir -p "$CACHE_DIR"
  export LLAMA_CACHE="$CACHE_DIR"
  ARGS+=(-c)
fi

echo "[moev-worker] Iniciando $RPC_BIN ${ARGS[*]}"
echo "[moev-worker] Recuerda limitar TCP $PORT en el firewall solo a la IP del coordinador."
exec "$RPC_BIN" "${ARGS[@]}"
