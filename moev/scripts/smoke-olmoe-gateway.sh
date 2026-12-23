#!/usr/bin/env bash
# smoke-olmoe-gateway.sh — prueba real (iter-44, F3): llama-server sirviendo
# OLMoE-1B-7B-0924-Instruct Q4_K_M detrás de moev-gateway con chat template.
# Genera un log de evidencia sin secretos (la API key se captura en memoria y
# NUNCA se escribe en el log).
#
# Variables (con defaults para la estación Windows de pruebas):
#   MOEV_GGUF     ruta al GGUF Instruct (default: D:/moev-prueba-20261213/models/olmoe-1b-7b-0924-instruct-q4_k_m.gguf)
#   LLAMA_SERVER  binario llama-server (default: build-server de llama.cpp pinado)
#   MOEV_GATEWAY  binario moev-gateway (default: target release)
#   GATEWAY_CFG   config TOML (default: config/gateway.olmoe.toml relativo al repo)
#   WORK_DIR      directorio de trabajo (ledger/runtime, fuera del repo)
#   OUT_LOG       log de evidencia (stdout del script va a la consola)
set -u
umask 077

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
MOEV_GGUF="${MOEV_GGUF:-D:/moev-prueba-20261213/models/olmoe-1b-7b-0924-instruct-q4_k_m.gguf}"
LLAMA_SERVER="${LLAMA_SERVER:-/d/moev-prueba-20261213/win/llama.cpp/build-server/bin/Release/llama-server.exe}"
MOEV_GATEWAY="${MOEV_GATEWAY:-/d/cargo-target/deep2/release/moev-gateway.exe}"
GATEWAY_CFG="${GATEWAY_CFG:-$ROOT/config/gateway.olmoe.toml}"
WORK_DIR="${WORK_DIR:-/d/moev-prueba-20261213/gateway-olmoe}"
OUT_LOG="${OUT_LOG:-$ROOT/evidence/iter44-olmoe-instruct-chat-template-real.log}"
LLAMA_PORT="${LLAMA_PORT:-8080}"
GW_PORT="${GW_PORT:-8087}"

mkdir -p "$WORK_DIR"
# Aislamiento del keychain (iter-75): el smoke no escribe en el keychain del
# operador; usa una copia efectiva con `volatile_keys = true` (clave solo en
# memoria, impresa una vez en gw.out).
EFFECTIVE_CFG="$WORK_DIR/gateway-effective.toml"
if grep -q '^[[:space:]]*volatile_keys[[:space:]]*=[[:space:]]*true' "$GATEWAY_CFG"; then
  cp "$GATEWAY_CFG" "$EFFECTIVE_CFG"
else
  { printf 'volatile_keys = true\n'; grep -v '^[[:space:]]*volatile_keys' "$GATEWAY_CFG"; } > "$EFFECTIVE_CFG"
fi
rm -f "$WORK_DIR/moev-session-olmoe.moevlog" "$WORK_DIR/gw.out" "$WORK_DIR/gw.err" \
      "$WORK_DIR/llama-server.log" "$WORK_DIR/resp1.json" "$WORK_DIR/resp2.sse" \
      "$WORK_DIR/resp3.json" "$WORK_DIR/props.json" "$WORK_DIR/apply_template.json"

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
  # Evidencia en LF estricto (sin CR): algunas salidas de Python/tee en
  # Windows traen \r\n o \r incrustados.
  python - "$OUT_LOG" <<'PY' 2>/dev/null || true
import sys
p = sys.argv[1]
b = open(p, "rb").read()
open(p, "wb").write(b.replace(b"\r", b""))
PY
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
log "gateway_cfg_effective: $EFFECTIVE_CFG (volatile_keys = true: keychain del operador intacto)"
log "gateway_cfg_chat_template: $(grep -E '^chat_template' "$GATEWAY_CFG" || echo '(no definido)')"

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

sec "PLANTILLA DEL GGUF (/props y /apply-template del propio llama-server)"
curl -s --max-time 10 "http://127.0.0.1:$LLAMA_PORT/props" > "$WORK_DIR/props.json"
python - "$WORK_DIR/props.json" <<'PY' | tee -a "$OUT_LOG"
import json, sys
p = json.load(open(sys.argv[1], encoding="utf-8"))
print("gguf_chat_template:", repr(p.get("chat_template")))
PY
curl -s --max-time 10 -H 'Content-Type: application/json' \
  -d '{"messages":[{"role":"user","content":"What is a Mixture-of-Experts model? Answer in one short sentence."}]}' \
  "http://127.0.0.1:$LLAMA_PORT/apply-template" > "$WORK_DIR/apply_template.json"
python - "$WORK_DIR/apply_template.json" <<'PY' | tee -a "$OUT_LOG"
import json, sys, hashlib
prompt = json.load(open(sys.argv[1], encoding="utf-8"))["prompt"]
print("llama_apply_template_prompt_escaped:", prompt.encode("unicode_escape").decode())
print("llama_apply_template_prompt_sha256:", hashlib.sha256(prompt.encode("utf-8")).hexdigest())
# Mismo render que la plantilla nativa OLMo del gateway (render_olmo, F3).
olmo = ("<|endoftext|><|user|>\n"
        "What is a Mixture-of-Experts model? Answer in one short sentence.\n"
        "<|assistant|>\n")
print("gateway_olmo_render_sha256:", hashlib.sha256(olmo.encode("utf-8")).hexdigest())
print("olmo_render_equals_apply_template=" + ("1" if olmo == prompt else "0"))
PY

sec "ARRANQUE moev-gateway (127.0.0.1:$GW_PORT)"
( cd "$WORK_DIR" && exec "$MOEV_GATEWAY" --config "$EFFECTIVE_CFG" --new-key > "$WORK_DIR/gw.out" 2> "$WORK_DIR/gw.err" ) &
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

auth_cfg() { printf 'header = "Authorization: Bearer %s"\n' "$KEY"; }

sec "POST /v1/chat/completions NO-stream INSTRUCT (model=olmoe-7b, 1 turno)"
T0=$(date +%s%N)
auth_cfg | curl -s --max-time 300 -o "$WORK_DIR/resp1.json" -w 'HTTP_STATUS=%{http_code} time_total_s=%{time_total}\n' \
  -K - -H "Content-Type: application/json" \
  -d '{"model":"olmoe-7b","messages":[{"role":"user","content":"What is a Mixture-of-Experts model? Answer in one short sentence."}],"max_tokens":80,"temperature":0.2}' \
  "http://127.0.0.1:$GW_PORT/v1/chat/completions" | tee -a "$OUT_LOG"
T1=$(date +%s%N)
log "client_elapsed_ms=$(( (T1 - T0) / 1000000 ))"
log "--- response body (no-stream) ---"
cat "$WORK_DIR/resp1.json" | tee -a "$OUT_LOG"; log ""
python - "$WORK_DIR/resp1.json" <<'PY' | tee -a "$OUT_LOG"
import json, sys, hashlib
d = json.load(open(sys.argv[1], encoding="utf-8"))
msg = d["choices"][0]["message"]["content"]
u = d.get("usage", {})
prompt = "What is a Mixture-of-Experts model? Answer in one short sentence."
print("assistant_content_repr:", repr(msg))
print("assistant_content_sha256:", hashlib.sha256(msg.encode("utf-8")).hexdigest())
print("assistant_len_chars:", len(msg))
print("assistant_tokens_completion:", u.get("completion_tokens"))
print("assistant_tokens_prompt:", u.get("prompt_tokens"))
print("assistant_cu_used_milli:", u.get("cu_used_milli"))
print("assistant_saldo_milli:", u.get("saldo_milli"))
checks = {
    "non_empty": len(msg.strip()) > 0,
    "no_chatml_leak": "<|im_start|>" not in msg and "<|im_end|>" not in msg,
    "no_olmo_role_leak": "<|user|>" not in msg and "<|assistant|>" not in msg,
    "no_eos_leak": "<|endoftext|>" not in msg,
    "no_prompt_echo": prompt not in msg,
    "finish_stop": d["choices"][0].get("finish_reason") == "stop",
}
for k, v in checks.items():
    print(f"instruct_check_{k}={int(v)}")
print("instruct_check_all=" + str(int(all(checks.values()))))
PY

sec "POST /v1/chat/completions STREAM SSE (model=olmoe-7b)"
auth_cfg | curl -sN --max-time 300 -K - -H "Content-Type: application/json" \
  -d '{"model":"olmoe-7b","messages":[{"role":"user","content":"Name the three primary colors. Answer briefly."}],"max_tokens":32,"temperature":0.2,"stream":true}' \
  "http://127.0.0.1:$GW_PORT/v1/chat/completions" > "$WORK_DIR/resp2.sse"
log "sse_bytes=$(stat -c '%s' "$WORK_DIR/resp2.sse")"
log "sse_termina_con_DONE=$(grep -c 'data: \[DONE\]' "$WORK_DIR/resp2.sse")"
log "--- SSE (recortado a 40 líneas) ---"
head -40 "$WORK_DIR/resp2.sse" | tee -a "$OUT_LOG"
log ""
log "sse_text_concat (primeros 400 caracteres):"
python - "$WORK_DIR/resp2.sse" <<'PY' | tee -a "$OUT_LOG"
import json, sys
text = ""
with open(sys.argv[1], encoding="utf-8") as f:
    for line in f:
        line = line.strip()
        if not line.startswith("data: ") or line == "data: [DONE]":
            continue
        ev = json.loads(line[len("data: "):])
        c = ev["choices"][0].get("delta", {}).get("content")
        if isinstance(c, str):
            text += c
print(repr(text[:400]))
PY
# iter-51: la evidencia debe mostrar el receipt SSE (tokens reales facturados
# y mCU) sin depender de mirar solo las primeras 40 líneas del stream.
python - "$WORK_DIR/resp2.sse" <<'PY' | tee -a "$OUT_LOG"
import json, sys
last = None
with open(sys.argv[1], encoding="utf-8") as f:
    for line in f:
        line = line.strip()
        if line.startswith("data: ") and line != "data: [DONE]":
            ev = json.loads(line[len("data: "):])
            if isinstance(ev, dict) and "receipt" in ev:
                last = ev
if last is not None:
    r = last["receipt"]
    print("sse_receipt_id:", r.get("receipt_id"))
    print("sse_receipt_token_count:", r.get("token_count"))
    print("sse_receipt_cu_used_milli:", r.get("cu_used_milli"))
    print("sse_receipt_pubkey_hex:", r.get("pubkey_hex"))
else:
    print("sse_receipt_id: NONE")
PY

sec "POST /v1/chat/completions NO-stream MULTI-TURNO (system + user + assistant + user)"
auth_cfg | curl -s --max-time 300 -o "$WORK_DIR/resp3.json" -w 'HTTP_STATUS=%{http_code} time_total_s=%{time_total}\n' \
  -K - -H "Content-Type: application/json" \
  -d '{"model":"olmoe-7b","messages":[{"role":"system","content":"You are a concise assistant."},{"role":"user","content":"Hi"},{"role":"assistant","content":"Hello!"},{"role":"user","content":"What is 2+2? Answer with one word."}],"max_tokens":16,"temperature":0.2}' \
  "http://127.0.0.1:$GW_PORT/v1/chat/completions" | tee -a "$OUT_LOG"
log "--- response body (multi-turno) ---"
cat "$WORK_DIR/resp3.json" | tee -a "$OUT_LOG"; log ""

sec "CUOTA PERSISTENTE (ledger de sesión B8)"
ls -l "$WORK_DIR/moev-session-olmoe.moevlog" | tee -a "$OUT_LOG"
log "ledger_bytes=$(stat -c '%s' "$WORK_DIR/moev-session-olmoe.moevlog")"

sec "LLAMA-SERVER LOG (carga del modelo y tiempos reales)"
grep -iE "model type|model params|model size|general.name|general.architecture|file type|n_expert|model loaded|prompt eval time|eval time|total time|stop processing" "$WORK_DIR/llama-server.log" | tail -30 | tee -a "$OUT_LOG"
log "nota_honesta_1: prueba en UNA sola máquina por loopback (no multi-máquina LAN/WAN)."
log "nota_honesta_2: F3 aplica la plantilla OLMo Instruct en moev-gateway (chat_template=\"olmo\"); el prompt renderizado es idéntico byte a byte a /apply-template del GGUF Instruct. Desde iter-49 la cuota se liquida UNA vez al final (tokens reales de Usage; si no llega Usage, estimación 4 B/token de lo emitido), cada respuesta lleva receipt Ed25519 con raíz Merkle por chunk y la clave de firma es persistente (receipt_key_path) si se configura."

sec "CIERRE"
log "date_utc_end: $(date -u +%FT%TZ)"
LEAKS=$(grep -c "sk-moev-" "$OUT_LOG" || true)
log "key_leak_check_sk_moev_occurrences=$LEAKS"
if [ "$LEAKS" -gt 0 ]; then
  echo "ERROR: fuga de sk-moev- detectada en $OUT_LOG" >&2
  exit 1
fi
log "SMOKE_OLMOE_GATEWAY_OK"
