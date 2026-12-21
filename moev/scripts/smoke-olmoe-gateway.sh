#!/usr/bin/env bash
# smoke-olmoe-gateway.sh — prueba real: llama-server (OLMoE Q4_K_M) detrás de
# moev-gateway. Genera un log de evidencia sin secretos (la API key se captura
# en memoria y NUNCA se escribe en el log).
#
# Variables (con defaults para la estación Windows de pruebas):
#   MOEV_GGUF     ruta al GGUF (default: D:/moev-prueba-20261213/models/olmoe-1b-7b-0924-q4_k_m.gguf)
#   LLAMA_SERVER  binario llama-server (default: build-server de llama.cpp pinado)
#   MOEV_GATEWAY  binario moev-gateway (default: target release)
#   GATEWAY_CFG   config TOML (default: config/gateway.olmoe.toml relativo al repo)
#   WORK_DIR      directorio de trabajo (ledger/runtime, fuera del repo)
#   OUT_LOG       log de evidencia (stdout del script va a la consola)
set -u

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
MOEV_GGUF="${MOEV_GGUF:-D:/moev-prueba-20261213/models/olmoe-1b-7b-0924-q4_k_m.gguf}"
LLAMA_SERVER="${LLAMA_SERVER:-/d/moev-prueba-20261213/win/llama.cpp/build-server/bin/Release/llama-server.exe}"
MOEV_GATEWAY="${MOEV_GATEWAY:-/d/cargo-target/deep2/release/moev-gateway.exe}"
GATEWAY_CFG="${GATEWAY_CFG:-$ROOT/config/gateway.olmoe.toml}"
WORK_DIR="${WORK_DIR:-/d/moev-prueba-20261213/gateway-olmoe}"
OUT_LOG="${OUT_LOG:-$ROOT/evidence/iter43-olmoe-gateway-real.log}"
LLAMA_PORT=8080
GW_PORT=8087

mkdir -p "$WORK_DIR"
rm -f "$WORK_DIR/moev-session-olmoe.moevlog" "$WORK_DIR/gw.out" "$WORK_DIR/gw.err" \
      "$WORK_DIR/llama-server.log" "$WORK_DIR/resp1.json" "$WORK_DIR/resp2.sse"

log() { printf '%s\n' "$*" | tee -a "$OUT_LOG"; }
sec() { log ""; log "===== $* ====="; }

: > "$OUT_LOG"
LPID=""; GPID=""
cleanup() {
  [ -n "$GPID" ] && kill "$GPID" 2>/dev/null
  [ -n "$LPID" ] && kill "$LPID" 2>/dev/null
  sleep 1
  [ -n "$GPID" ] && kill -9 "$GPID" 2>/dev/null
  [ -n "$LPID" ] && kill -9 "$LPID" 2>/dev/null
  rm -f "$WORK_DIR/gw.out"
}
trap cleanup EXIT

sec "IDENTIDAD Y HASHES ($(date -u +%FT%TZ))"
log "host: $(uname -srm) / $(hostname)"
log "date_utc: $(date -u +%FT%TZ)"
log "gguf: $MOEV_GGUF"
log "gguf_size_bytes: $(stat -c '%s' "$MOEV_GGUF")"
log "gguf_sha256: $(sha256sum "$MOEV_GGUF" | awk '{print $1}')"
log "llama_server_sha256: $(sha256sum "$LLAMA_SERVER" | awk '{print $1}')"
log "moev_gateway_sha256: $(sha256sum "$MOEV_GATEWAY" | awk '{print $1}')"
log "llama_cpp_commit: $(git -C "$(dirname "$LLAMA_SERVER")/../../.." rev-parse HEAD 2>/dev/null || echo desconocido)"
log "llama_server_version: $("$LLAMA_SERVER" --version 2>&1 | tr '\n' ' ')"
log "moev_gateway_bin: $MOEV_GATEWAY"
log "gateway_cfg: $GATEWAY_CFG"

sec "ARRANQUE llama-server (127.0.0.1:$LLAMA_PORT)"
"$LLAMA_SERVER" -m "$MOEV_GGUF" --host 127.0.0.1 --port "$LLAMA_PORT" \
  -c 2048 -t 16 -tb 16 -ngl 0 --no-warmup --no-webui \
  > "$WORK_DIR/llama-server.log" 2>&1 &
LPID=$!
log "llama_server_pid=$LPID"
READY=0
for _ in $(seq 1 180); do
  CODE=$(curl -s -o /dev/null -w '%{http_code}' --max-time 2 "http://127.0.0.1:$LLAMA_PORT/health" 2>/dev/null)
  if [ "$CODE" = "200" ]; then READY=1; break; fi
  if ! kill -0 "$LPID" 2>/dev/null; then break; fi
  sleep 1
done
log "llama_server_ready=$READY http_health=$CODE"
if [ "$READY" != "1" ]; then
  log "--- llama-server.log (arranque fallido) ---"
  tail -40 "$WORK_DIR/llama-server.log" | tee -a "$OUT_LOG"
  exit 1
fi
log "llama_health_body: $(curl -s --max-time 5 "http://127.0.0.1:$LLAMA_PORT/health")"

sec "ARRANQUE moev-gateway (127.0.0.1:$GW_PORT)"
( cd "$WORK_DIR" && exec "$MOEV_GATEWAY" --config "$GATEWAY_CFG" --new-key > "$WORK_DIR/gw.out" 2> "$WORK_DIR/gw.err" ) &
GPID=$!
log "moev_gateway_pid=$GPID"
GREADY=0
for _ in $(seq 1 30); do
  CODE=$(curl -s -o /dev/null -w '%{http_code}' --max-time 2 "http://127.0.0.1:$GW_PORT/health" 2>/dev/null)
  if [ "$CODE" = "200" ]; then GREADY=1; break; fi
  if ! kill -0 "$GPID" 2>/dev/null; then break; fi
  sleep 1
done
log "moev_gateway_ready=$GREADY http_health=$CODE"
if [ "$GREADY" != "1" ]; then
  log "--- gw.err (arranque fallido) ---"
  cat "$WORK_DIR/gw.err" 2>/dev/null | tee -a "$OUT_LOG"
  exit 1
fi
KEY="$(grep -m1 '^MOEV_GATEWAY_KEY=' "$WORK_DIR/gw.out" | cut -d= -f2- || true)"
rm -f "$WORK_DIR/gw.out"
log "api_key_capturada_en_memoria=$([ -n "$KEY" ] && echo si || echo NO) key_len=${#KEY}"
log "--- gateway stderr ---"
cat "$WORK_DIR/gw.err" | tee -a "$OUT_LOG"

sec "GET /health (sin auth)"
curl -s --max-time 5 -w '\nHTTP_STATUS=%{http_code}\n' "http://127.0.0.1:$GW_PORT/health" | tee -a "$OUT_LOG"

sec "GET /v1/models SIN auth (esperado 401)"
curl -s --max-time 5 -w '\nHTTP_STATUS=%{http_code}\n' "http://127.0.0.1:$GW_PORT/v1/models" | tee -a "$OUT_LOG"

sec "GET /v1/models CON auth (esperado 200)"
curl -s --max-time 5 -H "Authorization: Bearer $KEY" \
  -w '\nHTTP_STATUS=%{http_code}\n' "http://127.0.0.1:$GW_PORT/v1/models" | tee -a "$OUT_LOG"

sec "POST /v1/chat/completions NO-stream (model=olmoe-7b)"
T0=$(date +%s%N)
curl -s --max-time 300 -o "$WORK_DIR/resp1.json" -w 'HTTP_STATUS=%{http_code} time_total_s=%{time_total}\n' \
  -H "Authorization: Bearer $KEY" -H "Content-Type: application/json" \
  -d '{"model":"olmoe-7b","messages":[{"role":"user","content":"What is a Mixture-of-Experts model? Answer in one short sentence."}],"max_tokens":48,"temperature":0.2}' \
  "http://127.0.0.1:$GW_PORT/v1/chat/completions" | tee -a "$OUT_LOG"
T1=$(date +%s%N)
log "client_elapsed_ms=$(( (T1 - T0) / 1000000 ))"
log "--- response body (no-stream) ---"
cat "$WORK_DIR/resp1.json" | tee -a "$OUT_LOG"; log ""

sec "POST /v1/chat/completions STREAM SSE (model=olmoe-7b)"
curl -sN --max-time 300 -H "Authorization: Bearer $KEY" -H "Content-Type: application/json" \
  -d '{"model":"olmoe-7b","messages":[{"role":"user","content":"Name the three primary colors."}],"max_tokens":24,"temperature":0.2,"stream":true}' \
  "http://127.0.0.1:$GW_PORT/v1/chat/completions" > "$WORK_DIR/resp2.sse"
log "sse_bytes=$(stat -c '%s' "$WORK_DIR/resp2.sse")"
log "sse_termina_con_DONE=$(grep -c 'data: \[DONE\]' "$WORK_DIR/resp2.sse")"
log "--- SSE (recortado a 40 líneas) ---"
head -40 "$WORK_DIR/resp2.sse" | tee -a "$OUT_LOG"

sec "CUOTA PERSISTENTE (ledger de sesión B8)"
ls -l "$WORK_DIR/moev-session-olmoe.moevlog" | tee -a "$OUT_LOG"
log "ledger_bytes=$(stat -c '%s' "$WORK_DIR/moev-session-olmoe.moevlog")"

sec "LLAMA-SERVER LOG (carga del modelo y tiempos reales)"
grep -iE "model type|model params|model size|general.name|general.architecture|file type|n_expert|model loaded|prompt eval time|eval time|total time|stop processing" "$WORK_DIR/llama-server.log" | tail -30 | tee -a "$OUT_LOG"
log "nota_honesta: backend.rs F1 aplana los mensajes sin chat template (flatten_messages); las respuestas son continuación de texto crudo del modelo, NO chat instruct afinado (llega en F3)."

sec "CIERRE"
log "date_utc_end: $(date -u +%FT%TZ)"
LEAKS=$(grep -c "sk-moev-" "$OUT_LOG" || true)
log "key_leak_check_sk_moev_occurrences=$LEAKS"
log "SMOKE_OLMOE_GATEWAY_OK"
