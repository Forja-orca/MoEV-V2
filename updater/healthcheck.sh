#!/usr/bin/env bash
# healthcheck.sh — health check post-actualización (RF3).
# (1) selftest completo del núcleo; (2) handshake con ≥3 nodos [F2: se salta
# en Fase 1 con aviso]; presupuesto 120 s. Exit 0 = saludable.
set -u
BIN="${1:?uso: healthcheck.sh <binario-ranura>}"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
if timeout 100 "$BIN" selftest --data-dir "$TMP" --k 4 > "$TMP/selftest.log" 2>&1; then
  if grep -q "SELFTEST OK" "$TMP/selftest.log"; then
    echo "healthcheck: SELFTEST OK (ranura nueva sana)" >&2
    # handshake ≥3 nodos: requiere red P2P (F2). En Fase 1 se documenta el skip.
    echo "healthcheck: handshake ≥3 nodos — SKIP Fase 1 (F2)" >&2
    exit 0
  fi
fi
echo "healthcheck: FALLIDO — log en $TMP (no se conmuta ranura)" >&2
exit 1
