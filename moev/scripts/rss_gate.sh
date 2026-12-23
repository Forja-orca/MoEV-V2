#!/usr/bin/env bash
# Q7 (iter-15) — gate de RSS 2 GB para CI.
#
# Uso:
#   rss_gate.sh <limit_MB> <archivo_con_MAX_HWM_KB>
# El archivo contiene la línea `MAX_HWM_KB=<kb>` producida por
# scripts/kvext_run.sh (muestreo /proc cada 0,5 s durante la carga del 32K).
#
# Exit 0 si el pico (VmHWM) queda bajo el límite; exit 1 si lo supera.
# Con el límite por defecto de 2048 MB el gate debe pasar con el run limpio
# de iter-15 (Q1); con un límite artificial bajo (p. ej. 500) debe FALLAR:
# así se demuestra que el gate dispara (exit != 0 simulado).
set -u
LIMIT_MB="${1:?uso: rss_gate.sh <limit_MB> <archivo_MAX_HWM>}"
DATA="${2:?uso: rss_gate.sh <limit_MB> <archivo_MAX_HWM>}"

case "$LIMIT_MB" in
    ''|*[!0-9]*|0)
        echo "RSS_GATE ERROR: limit_MB debe ser un entero positivo (recibido: $LIMIT_MB)" >&2
        exit 2
        ;;
esac
if [ ! -f "$DATA" ]; then
    echo "RSS_GATE ERROR: fichero no encontrado: $DATA" >&2
    exit 2
fi

HWM_KB=$(grep -oE 'MAX_HWM_KB=[0-9]+' "$DATA" | head -1 | cut -d= -f2)
if [ -z "${HWM_KB:-}" ]; then
    echo "RSS_GATE ERROR: no hay MAX_HWM_KB en $DATA" >&2
    exit 2
fi
HWM_MB=$((HWM_KB / 1024))
if [ "$HWM_KB" -gt $((LIMIT_MB * 1024)) ]; then
    echo "RSS_GATE FAIL hwm=${HWM_MB} MB > limite=${LIMIT_MB} MB (kb=${HWM_KB})"
    exit 1
fi
echo "RSS_GATE PASS hwm=${HWM_MB} MB <= limite=${LIMIT_MB} MB (kb=${HWM_KB})"
exit 0
