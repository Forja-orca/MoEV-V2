#!/usr/bin/env bash
# Soak 24 h de MoEV con checkpoint JSONL, log y manifest verificable (iter-79).
#
# NO se ejecuta en CI (GitHub Actions limita cada job a 6 h): se lanza en un
# host con el gateway real y el modelo servido, p. ej.:
#   MOEV_GATEWAY_KEY=... bash scripts/soak_24h.sh \
#     --gateway-url http://127.0.0.1:8087 --model olmoe-7b \
#     --checkpoint evidence/soak-24h.jsonl --log evidence/soak-24h.log \
#     --ledger-path /ruta/session.moevlog
#
# La API key se lee de la variable de entorno nombrada por `--api-key-env` y
# nunca se imprime. El manifest declara `full_24h = true` solo si el soak
# terminó con exit 0 y `elapsed_seconds >= 86400`.
set -euo pipefail

GATEWAY_URL="http://127.0.0.1:8087"
API_KEY_ENV="MOEV_GATEWAY_KEY"
MODEL="olmoe-7b"
CHECKPOINT="soak-24h.jsonl"
LOG_PATH="soak-24h.log"
LEDGER_PATH=""
PROCESS_FILTER="build-rpc"
DURATION_HOURS="24"
DURATION_SECONDS=""
INTERVAL_SECONDS="2.0"
MANIFEST=""
PYTHON_BIN="${PYTHON:-python}"

usage() {
  cat <<'EOF'
Uso: soak_24h.sh [opciones]
  --gateway-url URL        URL del gateway (defecto http://127.0.0.1:8087)
  --api-key-env NOMBRE     Variable de entorno con la API key (defecto MOEV_GATEWAY_KEY)
  --model MODELO           Modelo a consultar (defecto olmoe-7b)
  --checkpoint RUTA        JSONL de checkpoints (defecto soak-24h.jsonl)
  --log RUTA               Log de salida (defecto soak-24h.log)
  --ledger-path RUTA       Ledger de sesión para muestrear tamaño/CRC (opcional)
  --process-filter TEXTO   Filtro de procesos para RSS (defecto build-rpc)
  --duration-hours H       Duración en horas (defecto 24)
  --duration-seconds S     Duración en segundos (anula --duration-hours; smoke)
  --interval-seconds S     Intervalo entre pasos (defecto 2.0)
  --manifest RUTA          Manifest JSON (defecto <checkpoint>.manifest.json)
  -h, --help               Muestra esta ayuda
EOF
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --gateway-url) GATEWAY_URL="$2"; shift 2 ;;
    --api-key-env) API_KEY_ENV="$2"; shift 2 ;;
    --model) MODEL="$2"; shift 2 ;;
    --checkpoint) CHECKPOINT="$2"; shift 2 ;;
    --log) LOG_PATH="$2"; shift 2 ;;
    --ledger-path) LEDGER_PATH="$2"; shift 2 ;;
    --process-filter) PROCESS_FILTER="$2"; shift 2 ;;
    --duration-hours) DURATION_HOURS="$2"; shift 2 ;;
    --duration-seconds) DURATION_SECONDS="$2"; shift 2 ;;
    --interval-seconds) INTERVAL_SECONDS="$2"; shift 2 ;;
    --manifest) MANIFEST="$2"; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    *) echo "ERROR: opción desconocida: $1" >&2; usage >&2; exit 2 ;;
  esac
done

if ! command -v "$PYTHON_BIN" >/dev/null 2>&1; then
  echo "ERROR: no se encontró el intérprete '$PYTHON_BIN' (use PYTHON=...)." >&2
  exit 2
fi
if [ -z "${!API_KEY_ENV:-}" ]; then
  echo "ERROR: la variable de entorno $API_KEY_ENV está vacía o no definida (no se imprime su valor)." >&2
  exit 2
fi
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SOAK_PY="$SCRIPT_DIR/soak_cluster.py"
if [ ! -f "$SOAK_PY" ]; then
  echo "ERROR: falta $SOAK_PY" >&2
  exit 2
fi
if [ -z "$MANIFEST" ]; then
  MANIFEST="${CHECKPOINT}.manifest.json"
fi
mkdir -p "$(dirname "$CHECKPOINT")" "$(dirname "$LOG_PATH")" "$(dirname "$MANIFEST")"

ARGS=(--gateway-url "$GATEWAY_URL" --api-key-env "$API_KEY_ENV" --model "$MODEL"
      --interval-seconds "$INTERVAL_SECONDS" --process-filter "$PROCESS_FILTER"
      --checkpoint "$CHECKPOINT")
if [ -n "$LEDGER_PATH" ]; then
  ARGS+=(--ledger-path "$LEDGER_PATH")
fi
if [ -n "$DURATION_SECONDS" ]; then
  ARGS+=(--duration-seconds "$DURATION_SECONDS")
  REQUESTED_SECONDS="$DURATION_SECONDS"
else
  ARGS+=(--duration-hours "$DURATION_HOURS")
  REQUESTED_SECONDS="$(awk -v h="$DURATION_HOURS" 'BEGIN { printf "%.0f", h * 3600 }')"
fi

START_UTC="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
START_EPOCH="$(date -u +%s)"
set +e
"$PYTHON_BIN" "$SOAK_PY" "${ARGS[@]}" 2>&1 | tee "$LOG_PATH"
SOAK_EXIT="${PIPESTATUS[0]}"
set -e
END_UTC="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
END_EPOCH="$(date -u +%s)"
ELAPSED="$((END_EPOCH - START_EPOCH))"

CKPT_SHA="null"
CKPT_BYTES=0
CKPT_LINES=0
if [ -f "$CHECKPOINT" ]; then
  CKPT_BYTES="$(wc -c < "$CHECKPOINT" | tr -d ' ')"
  CKPT_LINES="$(wc -l < "$CHECKPOINT" | tr -d ' ')"
  if command -v sha256sum >/dev/null 2>&1; then
    CKPT_SHA="\"$(sha256sum "$CHECKPOINT" | awk '{print $1}')\""
  elif command -v shasum >/dev/null 2>&1; then
    CKPT_SHA="\"$(shasum -a 256 "$CHECKPOINT" | awk '{print $1}')\""
  fi
fi
FULL_24H=false
if [ "$SOAK_EXIT" -eq 0 ] && [ "$ELAPSED" -ge 86400 ]; then
  FULL_24H=true
fi

cat > "$MANIFEST" <<EOF
{
  "spec": "MOEV-SOAK-24H-1",
  "gateway_url": "$GATEWAY_URL",
  "model": "$MODEL",
  "requested_seconds": $REQUESTED_SECONDS,
  "elapsed_seconds": $ELAPSED,
  "interval_seconds": $INTERVAL_SECONDS,
  "start_utc": "$START_UTC",
  "end_utc": "$END_UTC",
  "exit_code": $SOAK_EXIT,
  "full_24h": $FULL_24H,
  "checkpoint": "$CHECKPOINT",
  "checkpoint_bytes": $CKPT_BYTES,
  "checkpoint_lines": $CKPT_LINES,
  "checkpoint_sha256": $CKPT_SHA,
  "log": "$LOG_PATH"
}
EOF
echo "soak_24h: exit=$SOAK_EXIT elapsed=${ELAPSED}s full_24h=$FULL_24H manifest=$MANIFEST"
exit "$SOAK_EXIT"
