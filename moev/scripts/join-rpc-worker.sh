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
    --host) HOST="$2"; shift 2 ;;
    --port) PORT="$2"; shift 2 ;;
    --threads) THREADS="$2"; shift 2 ;;
    --cache-dir) CACHE_DIR="$2"; shift 2 ;;
    --bin) RPC_BIN="$2"; shift 2 ;;
    --allow-public-insecure) ALLOW_PUBLIC=1; shift ;;
    -h|--help)
      echo "Uso: $0 --host <IP_PRIVADA_O_VPN> [--port 50052] [--threads 4] [--cache-dir DIR] [--bin RUTA]"
      exit 0 ;;
    *) echo "ERROR: argumento desconocido: $1" >&2; exit 2 ;;
  esac
done

if [ -z "$HOST" ]; then
  echo "ERROR: --host obligatorio (IP de LAN privada, WireGuard o Tailscale; nunca 0.0.0.0 por defecto)." >&2
  exit 2
fi

python3 - "$HOST" "$PORT" "$ALLOW_PUBLIC" <<'PY' || exit 1
import ipaddress, sys
host, port_s, allow = sys.argv[1], sys.argv[2], sys.argv[3] == "1"
port = int(port_s)
if not (1 <= port <= 65535):
    raise SystemExit(f"Puerto inválido: {port}")
if host == "0.0.0.0" and not allow:
    raise SystemExit("RECHAZADO (fail-closed): 0.0.0.0 expone ggml-rpc sin auth en todas las interfaces.")
if host not in ("localhost", "127.0.0.1", "::1") and not allow:
    ip = ipaddress.ip_address(host)
    ts = ipaddress.ip_network("100.64.0.0/10")
    safe = ip.is_loopback or ip.is_private or ip.is_link_local or (isinstance(ip, ipaddress.IPv4Address) and ip in ts)
    if not safe:
        raise SystemExit(f"RECHAZADO (fail-closed): {host} es pública y ggml-rpc no autentica.")
PY

ARGS=(-H "$HOST" -p "$PORT" -t "$THREADS")
if [ -n "$CACHE_DIR" ]; then
  mkdir -p "$CACHE_DIR"
  export LLAMA_CACHE="$CACHE_DIR"
  ARGS+=(-c)
fi

echo "[moev-worker] Iniciando $RPC_BIN ${ARGS[*]}"
echo "[moev-worker] Recuerda limitar TCP $PORT en el firewall solo a la IP del coordinador."
exec "$RPC_BIN" "${ARGS[@]}"
