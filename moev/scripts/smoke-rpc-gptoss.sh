#!/usr/bin/env bash
# smoke-rpc-gptoss.sh — prueba real (iter-47) de inferencia distribuida por capas
# con llama.cpp GGML_RPC=ON sobre gpt-oss-20b MXFP4 (12,11 GB, solo lectura).
# 2 procesos ggml-rpc-server + llama-server --rpc --split-mode layer -ngl 99 -lv 4
# + moev-gateway (chat_template="llama-server", chat_output="harmony", reasoning_effort="low").
#
# Alcance honesto: multi-proceso sobre loopback TCP (misma máquina). Para 2+
# máquinas físicas distintas en LAN/WireGuard, usar scripts/cluster_llama_rpc.py.
set -u

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
RPC_BIN="${RPC_BIN:-/d/moev-prueba-20261213/win/llama.cpp/build-rpc/bin/Release/ggml-rpc-server.exe}"
LLAMA_SERVER="${LLAMA_SERVER:-/d/moev-prueba-20261213/win/llama.cpp/build-rpc/bin/Release/llama-server.exe}"
MOEV_GATEWAY="${MOEV_GATEWAY:-/d/cargo-target/deep2/release/moev-gateway.exe}"
MOEV_GGUF="${MOEV_GGUF:-D:/Models/lmstudio-community/gpt-oss-20b-GGUF/gpt-oss-20b-MXFP4.gguf}"
GATEWAY_CFG="${GATEWAY_CFG:-$ROOT/config/gateway.gptoss-rpc.toml}"
WORK_DIR="${WORK_DIR:-/d/moev-prueba-20261213/rpc-gptoss}"
OUT_LOG="${OUT_LOG:-$ROOT/evidence/iter47-gptoss-20b-rpc-distributed-real.log}"
W1_PORT=50052
W2_PORT=50053
LLAMA_PORT=8080
GW_PORT=8087
LEDGER="moev-session-gptoss-rpc.moevlog"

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
      "$WORK_DIR/resp1.json" "$WORK_DIR/resp_mt.json" "$WORK_DIR/resp2.sse" \
      "$WORK_DIR/tpl.json"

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

SZ_BEFORE=$(stat -c '%s' "$MOEV_GGUF")
MT_BEFORE=$(stat -c '%Y' "$MOEV_GGUF")

sec "IDENTIDAD Y HASHES ($(date -u +%FT%TZ))"
log "scope: multi-process loopback TCP RPC (NOT separate physical machines)"
log "host: $(uname -srm) / $(hostname)"
log "gguf: $MOEV_GGUF (read-only original)"
log "gguf_size_bytes: $SZ_BEFORE"
log "gguf_mtime_before: $MT_BEFORE"
log "gguf_sha256: $(sha256sum "$MOEV_GGUF" | awk '{print $1}')"
log "rpc_server_sha256: $(sha256sum "$RPC_BIN" | awk '{print $1}')"
log "llama_server_sha256: $(sha256sum "$LLAMA_SERVER" | awk '{print $1}')"
log "moev_gateway_sha256: $(sha256sum "$MOEV_GATEWAY" | awk '{print $1}')"
log "llama_cpp_commit: $(git -C "$(dirname "$RPC_BIN")/../../.." rev-parse HEAD 2>/dev/null || echo desconocido)"

sec "ARRANQUE 2 WORKERS ggml-rpc-server (127.0.0.1:$W1_PORT, 127.0.0.1:$W2_PORT)"
"$RPC_BIN" -H 127.0.0.1 -p "$W1_PORT" -t 8 > "$WORK_DIR/w1.log" 2>&1 &
W1PID=$!
"$RPC_BIN" -H 127.0.0.1 -p "$W2_PORT" -t 8 > "$WORK_DIR/w2.log" 2>&1 &
W2PID=$!
sleep 2
log "w1_pid=$W1PID alive=$(kill -0 "$W1PID" 2>/dev/null && echo 1 || echo 0)"
log "w2_pid=$W2PID alive=$(kill -0 "$W2PID" 2>/dev/null && echo 1 || echo 0)"
cat "$WORK_DIR/w1.log" | tee -a "$OUT_LOG"
cat "$WORK_DIR/w2.log" | tee -a "$OUT_LOG"

sec "ARRANQUE llama-server --rpc 127.0.0.1:$W1_PORT,127.0.0.1:$W2_PORT --split-mode layer -ngl 99 -lv 4"
"$LLAMA_SERVER" -m "$MOEV_GGUF" \
  --rpc "127.0.0.1:$W1_PORT,127.0.0.1:$W2_PORT" \
  --split-mode layer -ngl 99 \
  --host 127.0.0.1 --port "$LLAMA_PORT" \
  -c 2048 -t 4 -tb 4 --no-warmup --no-webui -lv 4 \
  > "$WORK_DIR/llama-rpc.log" 2>&1 &
LPID=$!
READY=0; CODE=000
for _ in $(seq 1 240); do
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

sec "PROBE /apply-template CON chat_template_kwargs (reasoning_effort=low)"
curl -s --max-time 10 -H 'Content-Type: application/json' \
  -d '{"messages":[{"role":"user","content":"What is 2+2?"}],"chat_template_kwargs":{"reasoning_effort":"low"}}' \
  "http://127.0.0.1:$LLAMA_PORT/apply-template" > "$WORK_DIR/tpl.json"
python - "$WORK_DIR/tpl.json" <<'PY' | tee -a "$OUT_LOG"
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
p = d.get("prompt", "")
print("apply_template_len:", len(p))
print("gptoss_reasoning_effort_low_applied:", int("Reasoning: low" in p))
PY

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

sec "AUTH 401/200 Y CHAT HARMONY NO-STREAM SOBRE 2 WORKERS RPC (12 GB)"
C401=$(curl -s -o /dev/null -w '%{http_code}' -H 'Content-Type: application/json' \
  -d '{"model":"gpt-oss-20b","messages":[{"role":"user","content":"2+2"}],"max_tokens":32}' \
  "http://127.0.0.1:$GW_PORT/v1/chat/completions")
log "auth_without_key_http=$C401"
T0=$(date +%s%N)
C200=$(printf 'header = "Authorization: Bearer %s"\n' "$KEY" | curl -s -o "$WORK_DIR/resp1.json" -w '%{http_code}' --max-time 240 \
  -K - -H 'Content-Type: application/json' \
  -d '{"model":"gpt-oss-20b","messages":[{"role":"user","content":"What is 2+2? Reply with just one word."}],"max_tokens":96,"temperature":0.0}' \
  "http://127.0.0.1:$GW_PORT/v1/chat/completions")
T1=$(date +%s%N)
log "chat_non_stream_http=$C200 elapsed_ms=$(( (T1 - T0) / 1000000 ))"
python - "$WORK_DIR/resp1.json" <<'PY' | tee -a "$OUT_LOG"
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
c = d["choices"][0]["message"]["content"]
print("content:", repr(c))
print("harmony_no_channel_leak:", int("<|channel|>" not in c and "<|message|>" not in c))
print("usage:", json.dumps(d["usage"]))
PY

sec "MULTI-TURNO HARMONY SOBRE 2 WORKERS RPC"
C200_MT=$(printf 'header = "Authorization: Bearer %s"\n' "$KEY" | curl -s -o "$WORK_DIR/resp_mt.json" -w '%{http_code}' --max-time 240 \
  -K - -H 'Content-Type: application/json' \
  -d '{"model":"gpt-oss-20b","messages":[{"role":"user","content":"Remember the number 4."},{"role":"assistant","content":"Okay, I will remember 4."},{"role":"user","content":"What number did I tell you to remember? One word."}],"max_tokens":96,"temperature":0.0}' \
  "http://127.0.0.1:$GW_PORT/v1/chat/completions")
log "chat_multiturn_http=$C200_MT"
python - "$WORK_DIR/resp_mt.json" <<'PY' | tee -a "$OUT_LOG"
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
c = d["choices"][0]["message"]["content"]
print("mt_content:", repr(c))
print("mt_harmony_no_channel_leak:", int("<|channel|>" not in c and "<|message|>" not in c))
print("mt_usage:", json.dumps(d["usage"]))
PY

sec "STREAMING SSE HARMONY SOBRE 2 WORKERS RPC (CON CONCILIACION USAGE)"
printf 'header = "Authorization: Bearer %s"\n' "$KEY" | curl -sN --max-time 240 \
  -K - -H 'Content-Type: application/json' \
  -d '{"model":"gpt-oss-20b","messages":[{"role":"user","content":"Name the three primary colors in one short line."}],"max_tokens":128,"temperature":0.0,"stream":true}' \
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
txt = "".join(parts)
print("sse_bytes:", len(raw))
print("sse_has_done:", int(done))
print("sse_harmony_no_channel_leak:", int("<|channel|>" not in txt and "<|message|>" not in txt))
print("sse_text:", repr(txt))
PY
)

sec "MEMORIA/CPU DE PROCESOS, INTEGRIDAD GGUF Y LEDGER"
if command -v powershell.exe >/dev/null 2>&1; then
  log "--- process memory/cpu (ggml-rpc-server + llama-server) ---"
  powershell.exe -NoProfile -Command "Get-Process ggml-rpc-server,llama-server -ErrorAction SilentlyContinue | Where-Object { \$_.Path -like '*build-rpc*' } | Select-Object Id,ProcessName,@{N='WS_MB';E={[math]::Round(\$_.WorkingSet64/1MB,1)}},@{N='PM_MB';E={[math]::Round(\$_.PrivateMemorySize64/1MB,1)}},@{N='CPU_s';E={[math]::Round(\$_.CPU,2)}} | Format-Table -AutoSize" 2>/dev/null | tee -a "$OUT_LOG" || true
fi
SZ_AFTER=$(stat -c '%s' "$MOEV_GGUF")
MT_AFTER=$(stat -c '%Y' "$MOEV_GGUF")
UNCHANGED=$([ "$SZ_BEFORE" = "$SZ_AFTER" ] && [ "$MT_BEFORE" = "$MT_AFTER" ] && echo 1 || echo 0)
log "gguf_mtime_after: $MT_AFTER"
log "gguf_original_unchanged=$UNCHANGED"
log "ledger_bytes=$(stat -c '%s' "$WORK_DIR/$LEDGER" 2>/dev/null || echo 0)"
log "llama_rpc_timings:"
grep -iE "eval time|prompt eval|total time|sampling time" "$WORK_DIR/llama-rpc.log" | tail -10 | tee -a "$OUT_LOG" || true

sec "CHEQUEO DE FUGA DE KEY"
LEAKS=$(grep -c 'sk-moev-' "$OUT_LOG" || true)
log "sk_moev_occurrences=$LEAKS"
[ "$LEAKS" -eq 0 ] && [ "$UNCHANGED" -eq 1 ] && [ "$C401" = "401" ] && [ "$C200" = "200" ] && [ "$C200_MT" = "200" ] && [ "$SSE_OK" = "1" ] && echo "SMOKE_RPC_GPTOSS_OK" | tee -a "$OUT_LOG" || exit 1
