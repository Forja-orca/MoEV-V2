#!/usr/bin/env bash
# handoff-2clusters.sh (iter-26 T3) — aceptación del handoff entre DOS
# PROCESOS reales sobre TCP: directorio estático + cluster ejecutor (B) +
# cluster gateway (A), los 7 mensajes del contrato, bundle MHVB en disco y
# verificación OFFLINE con scripts/handoff_verify_offline.py (T2).
#
# Uso: bash tests/acceptance/handoff-2clusters.sh
# Salida: HANDOFF_2CLUSTERS_PASS_TINY (modelo TinyMoE; Qwen real = B-7 hw)
set -euo pipefail
M="$(cd "$(dirname "$0")/../.." && pwd)"
BIN="$M/target/debug/moev-handoff"
[ -x "$BIN" ] || BIN="$M/target/release/moev-handoff"
[ -x "$BIN" ] || { echo "FALLO: construye primero (cargo build -p moev-net --bin moev-handoff)"; exit 1; }
WORK=$(mktemp -d /tmp/handoff-2clusters.XXXXXX)
trap 'kill $DIR_PID $B_PID 2>/dev/null || true; rm -rf "$WORK"' EXIT

SEED_A=$(printf '33%.0s' $(seq 32))
SEED_B=$(printf '11%.0s' $(seq 32))
PIN=9ee36184e616dfc76df4f5dd66f908dbde6979524ae36e6cefb67f532f798cb8
PUB_A=$("$BIN" keygen --seed-hex "$SEED_A")
PUB_B=$("$BIN" keygen --seed-hex "$SEED_B")
printf '101|127.0.0.1:9101|%s|%s\n202|127.0.0.1:9102|%s|%s\n' \
    "$PIN" "$PUB_A" "$PIN" "$PUB_B" > "$WORK/peers.txt"

"$BIN" directory --port 9150 --peers "$WORK/peers.txt" & DIR_PID=$!
"$BIN" cluster --id 202 --peers "$WORK/peers.txt" --seed-hex "$SEED_B" & B_PID=$!
sleep 0.4
"$BIN" cluster --id 101 --gateway --dir 127.0.0.1:9150 \
    --peers "$WORK/peers.txt" --seed-hex "$SEED_A" --session 8001 \
    --out "$WORK/handoff-bundle.mhvb" --ledger "$WORK/ledger-a.log" 2>&1
echo "--- ledger de A:"; cat "$WORK/ledger-a.log"
echo "--- verificación offline (T2, cross-lenguaje sobre el bundle de Rust):"
python3 "$M/scripts/handoff_verify_offline.py" "$WORK/handoff-bundle.mhvb"
echo "HANDOFF_2CLUSTERS_ACCEPTANCE_OK"
