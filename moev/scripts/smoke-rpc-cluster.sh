#!/usr/bin/env bash
# smoke-rpc-cluster.sh — prueba real (iter-46) de inferencia distribuida por capas
# con llama.cpp GGML_RPC=ON: 2 procesos ggml-rpc-server + llama-server --rpc
# --split-mode layer + moev-gateway delante, sirviendo OLMoE-1B-7B-0924-Instruct Q4_K_M.
#
# Alcance honesto: multi-proceso sobre loopback TCP (misma máquina). Para 2+
# máquinas físicas distintas en LAN/WireGuard, usar scripts/cluster_llama_rpc.py.
set -u

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
RPC_BIN="${RPC_BIN:-/d/moev-prueba-20261213/win/llama.cpp/build-rpc/bin/Release/ggml-rpc-server.exe}"
LLAMA_SERVER="${LLAMA_SERVER:-/d/moev-prueba-20261213/win/llama.cpp/build-rpc/bin/Release/llama-server.exe}"
MOEV_GATEWAY="${MOEV_GATEWAY:-/d/cargo-target/deep2/release/moev-gateway.exe}"
MOEV_GGUF="${MOEV_GGUF:-D:/moev-prueba-20261213/models/olmoe-1b-7b-0924-instruct-q4_k_m.gguf}"
GATEWAY_CFG="${GATEWAY_CFG:-$ROOT/config/gateway.olmoe-rpc.toml}"
WORK_DIR="${WORK_DIR:-/d/moev-prueba-20261213/rpc-olmoe}"
OUT_LOG="${OUT_LOG:-$ROOT/evidence/iter46-olmoe-rpc-distributed-real.log}"
W1_PORT=50052
W2_PORT=50053
LLAMA_PORT=8080
GW_PORT=8087
LEDGER="moev-session-olmoe-rpc.moevlog"

mkdir -p "$WORK_DIR"
# Aislamiento del keychain (iter-75): copia efectiva con `volatile_keys = true`.
EFFECTIVE_CFG="$WORK_DIR/gateway-effective.toml"
if grep -q '^[[:space:]]*volatile_keys[[:space:]]*=[[:space:]]*true' "$GATEWAY_CFG"; then
  cp "$GATEWAY_CFG" "$EFFECTIVE_CFG"
else
  { printf 'volatile_keys = true\n'; grep -v '^[[:space:]]*volatile_keys' "$GATEWAY_CFG"; } > "$EFFECTIVE_CFG"
fi
rm -f "$WORK_DIR/$LEDGER" "$WORK_DIR/gw.out" "$WORK_DIR/gw.err" \
      "$WORK_DIR/w1.log" "$WORK_DIR/w2.log" "$WORK_DIR/llama-rpc.log" \
      "$WORK_DIR/resp1.json" "$WORK_DIR/resp2.sse"

log() { printf '%s\n' "$*" | tee -a "$OUT_LOG"; }
sec() { log ""; log "===== $* ====="; }

: > "$OUT_LOG"
W1PID=""; W2PID=""; LPID=""; GPID=""
cleanup() {
  for p in "$GPID" "$LPID" "$W1PID" "$W2PID"; do
    [ -n "$p" ] && kill "$p" 2>/dev/null || true
  done
  sleep 1
  for p in "$GPID" "$LPID" "$W1PID" "$W2PID"; do
    [ -n "$p" ] && kill -9 "$p" 2>/dev/null || true
  done
  rm -f "$WORK_DIR/gw.out"
  python - "$OUT_LOG" <<'PY' 2>/dev/null || true
import sys
p = sys.argv[1]
b = open(p, "rb").read()
open(p, "wb").write(b.replace(b"\r", b""))
PY
}
trap cleanup EXIT

sec "IDENTIDAD Y HASHES ($(date -u +%FT%TZ))"
log "scope: multi-process loopback TCP RPC (NOT separate physical machines)"
log "host: $(uname -srm) / $(hostname)"
log "gguf: $MOEV_GGUF"
log "gguf_sha256: $(sha256sum "$MOEV_GGUF" | awk '{print $1}')"
log "rpc_server_sha256: $(sha256sum "$RPC_BIN" | awk '{print $1}')"
log "llama_server_sha256: $(sha256sum "$LLAMA_SERVER" | awk '{print $1}')"
log "moev_gateway_sha256: $(sha256sum "$MOEV_GATEWAY" | awk '{print $1}')"
log "llama_cpp_commit: $(git -C "$(dirname "$RPC_BIN")/../../.." rev-parse HEAD 2>/dev/null || echo desconocido)"

sec "ARRANQUE 2 WORKERS ggml-rpc-server (127.0.0.1:$W1_PORT, 127.0.0.1:$W2_PORT)"
"$RPC_BIN" -H 127.0.0.1 -p "$W1_PORT" -t 4 > "$WORK_DIR/w1.log" 2>&1 &
W1PID=$!
"$RPC_BIN" -H 127.0.0.1 -p "$W2_PORT" -t 4 > "$WORK_DIR/w2.log" 2>&1 &
W2PID=$!
sleep 2
log "w1_pid=$W1PID alive=$(kill -0 "$W1PID" 2>/dev/null && echo 1 || echo 0)"
log "w2_pid=$W2PID alive=$(kill -0 "$W2PID" 2>/dev/null && echo 1 || echo 0)"
log "--- w1.log ---"
cat "$WORK_DIR/w1.log" | tee -a "$OUT_LOG"
log "--- w2.log ---"
cat "$WORK_DIR/w2.log" | tee -a "$OUT_LOG"

sec "ARRANQUE llama-server --rpc 127.0.0.1:$W1_PORT,127.0.0.1:$W2_PORT --split-mode layer"
"$LLAMA_SERVER" -m "$MOEV_GGUF" \
  --rpc "127.0.0.1:$W1_PORT,127.0.0.1:$W2_PORT" \
  --split-mode layer -ngl 99 \
  --host 127.0.0.1 --port "$LLAMA_PORT" \
  -c 1024 -t 4 -tb 4 --no-warmup --no-webui -lv 4 \
  > "$WORK_DIR/llama-rpc.log" 2>&1 &
LPID=$!
READY=0; CODE=000
for _ in $(seq 1 180); do
  CODE=$(curl -s -o /dev/null -w '%{http_code}' --max-time 2 "http://127.0.0.1:$LLAMA_PORT/health" 2>/dev/null || true)
  if [ "$CODE" = "200" ]; then READY=1; break; fi
  if ! kill -0 "$LPID" 2>/dev/null; then break; fi
  sleep 1
done
log "llama_rpc_ready=$READY http_health=$CODE"
log "--- llama-rpc.log (RPC offload evidence, -lv 4) ---"
grep -iE "device_info|RPC0|RPC1|successfully fit|using device RPC|offload|model buffer|kv buffer|compute buffer|splits =|error|fail|warning" "$WORK_DIR/llama-rpc.log" | head -80 | tee -a "$OUT_LOG" || true
RPC_W1_BUF=$(grep -c '127\.0\.0\.1:50052.*model buffer size' "$WORK_DIR/llama-rpc.log" || true)
RPC_W2_BUF=$(grep -c '127\.0\.0\.1:50053.*model buffer size' "$WORK_DIR/llama-rpc.log" || true)
log "rpc_worker1_model_buffer_lines=$RPC_W1_BUF rpc_worker2_model_buffer_lines=$RPC_W2_BUF"
if [ "$READY" != "1" ] || [ "$RPC_W1_BUF" -lt 1 ] || [ "$RPC_W2_BUF" -lt 1 ]; then
  log "--- llama-rpc.log (tail on failure) ---"
  tail -40 "$WORK_DIR/llama-rpc.log" | tee -a "$OUT_LOG"
  exit 1
fi

sec "ARRANQUE moev-gateway (127.0.0.1:$GW_PORT)"
( umask 077; cd "$WORK_DIR" && exec "$MOEV_GATEWAY" --config "$EFFECTIVE_CFG" --new-key > "$WORK_DIR/gw.out" 2> "$WORK_DIR/gw.err" ) &
GPID=$!
GREADY=0
for _ in $(seq 1 30); do
  CODE=$(curl -s -o /dev/null -w '%{http_code}' --max-time 2 "http://127.0.0.1:$GW_PORT/health" 2>/dev/null || true)
  if [ "$CODE" = "200" ]; then GREADY=1; break; fi
  if ! kill -0 "$GPID" 2>/dev/null; then break; fi
  sleep 1
done
log "moev_gateway_ready=$GREADY"
log "health: $(curl -s --max-time 5 "http://127.0.0.1:$GW_PORT/health")"
KEY="$(grep -m1 '^MOEV_GATEWAY_KEY=' "$WORK_DIR/gw.out" | cut -d= -f2- || true)"
rm -f "$WORK_DIR/gw.out"
if [ "$GREADY" != "1" ] || [ -z "$KEY" ]; then
  cat "$WORK_DIR/gw.err" | tee -a "$OUT_LOG"
  exit 1
fi

sec "AUTH 401/200 Y CHAT REAL DISTRIBUIDO POR RPC"
C401=$(curl -s -o /dev/null -w '%{http_code}' -H 'Content-Type: application/json' \
  -d '{"model":"olmoe-7b","messages":[{"role":"user","content":"2+2"}],"max_tokens":16}' \
  "http://127.0.0.1:$GW_PORT/v1/chat/completions")
log "auth_without_key_http=$C401"
T0=$(date +%s%N)
C200=$(printf 'header = "Authorization: Bearer %s"\n' "$KEY" | curl -s -o "$WORK_DIR/resp1.json" -w '%{http_code}' --max-time 180 \
  -K - -H 'Content-Type: application/json' \
  -d '{"model":"olmoe-7b","messages":[{"role":"user","content":"What is a Mixture-of-Experts model? Answer in one short sentence."}],"max_tokens":48,"temperature":0.0}' \
  "http://127.0.0.1:$GW_PORT/v1/chat/completions")
T1=$(date +%s%N)
log "chat_non_stream_http=$C200 elapsed_ms=$(( (T1 - T0) / 1000000 ))"
python - "$WORK_DIR/resp1.json" <<'PY' | tee -a "$OUT_LOG"
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
print("content:", repr(d["choices"][0]["message"]["content"]))
print("usage:", json.dumps(d["usage"]))
PY

sec "MULTI-TURNO REAL DISTRIBUIDO POR RPC"
C200_MT=$(printf 'header = "Authorization: Bearer %s"\n' "$KEY" | curl -s -o "$WORK_DIR/resp_mt.json" -w '%{http_code}' --max-time 180 \
  -K - -H 'Content-Type: application/json' \
  -d '{"model":"olmoe-7b","messages":[{"role":"system","content":"You are concise."},{"role":"user","content":"My favorite number is 4."},{"role":"assistant","content":"Got it."},{"role":"user","content":"What is my favorite number? Reply with just the digit."}],"max_tokens":16,"temperature":0.0}' \
  "http://127.0.0.1:$GW_PORT/v1/chat/completions")
log "chat_multiturn_http=$C200_MT"
python - "$WORK_DIR/resp_mt.json" <<'PY' | tee -a "$OUT_LOG"
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
print("mt_content:", repr(d["choices"][0]["message"]["content"]))
print("mt_usage:", json.dumps(d["usage"]))
PY

sec "STREAMING SSE REAL DISTRIBUIDO POR RPC"
printf 'header = "Authorization: Bearer %s"\n' "$KEY" | curl -sN --max-time 180 \
  -K - -H 'Content-Type: application/json' \
  -d '{"model":"olmoe-7b","messages":[{"role":"user","content":"Name the three primary colors in one short line."}],"max_tokens":24,"temperature":0.0,"stream":true}' \
  "http://127.0.0.1:$GW_PORT/v1/chat/completions" > "$WORK_DIR/resp2.sse"
SSE_OK=$(python - "$WORK_DIR/resp2.sse" <<'PY' | tee -a "$OUT_LOG" | awk '/^sse_has_done:/{print $2}'
import json, sys
raw = open(sys.argv[1], encoding="utf-8").read()
done = "data: [DONE]" in raw
parts = []
for line in raw.splitlines():
    if line.startswith("data: ") and line != "data: [DONE]":
        obj = json.loads(line[6:])
        c = obj.get("choices", [{}])[0].get("delta", {}).get("content")
        if c: parts.append(c)
print("sse_bytes:", len(raw))
print("sse_has_done:", int(done))
print("sse_text:", repr("".join(parts)))
PY
)

sec "MEMORIA/CPU DE PROCESOS, WORKERS POST-INFERENCIA Y LEDGER"
if command -v powershell.exe >/dev/null 2>&1; then
  log "--- process memory/cpu (ggml-rpc-server + llama-server) ---"
  powershell.exe -NoProfile -Command "Get-Process ggml-rpc-server,llama-server -ErrorAction SilentlyContinue | Where-Object { \$_.Path -like '*build-rpc*' } | Select-Object Id,ProcessName,@{N='WS_MB';E={[math]::Round(\$_.WorkingSet64/1MB,1)}},@{N='PM_MB';E={[math]::Round(\$_.PrivateMemorySize64/1MB,1)}},@{N='CPU_s';E={[math]::Round(\$_.CPU,2)}} | Format-Table -AutoSize" 2>/dev/null | tee -a "$OUT_LOG" || true
fi
log "ledger_bytes=$(stat -c '%s' "$WORK_DIR/$LEDGER" 2>/dev/null || echo 0)"
log "w1_log_tail:"
tail -10 "$WORK_DIR/w1.log" | tee -a "$OUT_LOG"
log "w2_log_tail:"
tail -10 "$WORK_DIR/w2.log" | tee -a "$OUT_LOG"
log "llama_rpc_timings:"
grep -iE "eval time|prompt eval|total time|sampling time" "$WORK_DIR/llama-rpc.log" | tail -10 | tee -a "$OUT_LOG" || true

sec "CHEQUEO DE FUGA DE KEY"
LEAKS=$(grep -c 'sk-moev-' "$OUT_LOG" || true)
log "sk_moev_occurrences=$LEAKS"
[ "$LEAKS" -eq 0 ] && [ "$C401" = "401" ] && [ "$C200" = "200" ] && [ "$C200_MT" = "200" ] && [ "$SSE_OK" = "1" ] && echo "SMOKE_RPC_OK" | tee -a "$OUT_LOG" || exit 1
