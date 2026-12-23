#!/usr/bin/env bash
# smoke-moe-gateway.sh — prueba real (iter-45): llama-server sirviendo un
# modelo MoE Apache-2.0 con su plantilla del GGUF detrás de moev-gateway.
# Perfiles: gptoss | qwen3 (olmoe tiene su propio script histórico iter-44).
# El GGUF se usa SOLO EN LECTURA: nunca se escribe ni se modifica el original.
# Genera un log de evidencia sin secretos (la API key se captura en memoria y
# NUNCA se escribe en el log).
#
# Uso: bash scripts/smoke-moe-gateway.sh gptoss|qwen3
# Variables opcionales: MOEV_GGUF, LLAMA_SERVER, MOEV_GATEWAY, GATEWAY_CFG,
# WORK_DIR, OUT_LOG, LLAMA_PORT, GW_PORT.
set -u
umask 077

PROFILE="${1:-}"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
LLAMA_SERVER="${LLAMA_SERVER:-/d/moev-prueba-20261213/win/llama.cpp/build-server/bin/Release/llama-server.exe}"
MOEV_GATEWAY="${MOEV_GATEWAY:-/d/cargo-target/deep2/release/moev-gateway.exe}"
LLAMA_PORT="${LLAMA_PORT:-8080}"
GW_PORT="${GW_PORT:-8087}"

case "$PROFILE" in
  gptoss)
    MODEL_ID="gpt-oss-20b"
    MOEV_GGUF="${MOEV_GGUF:-D:/Models/lmstudio-community/gpt-oss-20b-GGUF/gpt-oss-20b-MXFP4.gguf}"
    GATEWAY_CFG="${GATEWAY_CFG:-$ROOT/config/gateway.gptoss.toml}"
    WORK_DIR="${WORK_DIR:-/d/moev-prueba-20261213/gateway-gptoss}"
    OUT_LOG="${OUT_LOG:-$ROOT/evidence/iter45-gptoss-20b-real.log}"
    LEDGER="moev-session-gptoss.moevlog"
    MAXTOK=160
    STREAM_MAXTOK=240
    ;;
  qwen3)
    MODEL_ID="qwen3-30b-a3b"
    MOEV_GGUF="${MOEV_GGUF:-D:/moev-prueba-20261213/models/Qwen3-30B-A3B-Q4_K_M.gguf}"
    GATEWAY_CFG="${GATEWAY_CFG:-$ROOT/config/gateway.qwen3.toml}"
    WORK_DIR="${WORK_DIR:-/d/moev-prueba-20261213/gateway-qwen3}"
    OUT_LOG="${OUT_LOG:-$ROOT/evidence/iter45-qwen3-30b-a3b-real.log}"
    LEDGER="moev-session-qwen3.moevlog"
    MAXTOK=64
    STREAM_MAXTOK=96
    ;;
  *)
    echo "uso: bash scripts/smoke-moe-gateway.sh gptoss|qwen3" >&2
    exit 2
    ;;
esac

mkdir -p "$WORK_DIR"
# Aislamiento del keychain (iter-75): copia efectiva con `volatile_keys = true`.
EFFECTIVE_CFG="$WORK_DIR/gateway-effective.toml"
if grep -q '^[[:space:]]*volatile_keys[[:space:]]*=[[:space:]]*true' "$GATEWAY_CFG"; then
  cp "$GATEWAY_CFG" "$EFFECTIVE_CFG"
else
  { printf 'volatile_keys = true\n'; grep -v '^[[:space:]]*volatile_keys' "$GATEWAY_CFG"; } > "$EFFECTIVE_CFG"
fi
rm -f "$WORK_DIR/$LEDGER" "$WORK_DIR/gw.out" "$WORK_DIR/gw.err" \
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

GGUF_SIZE_BEFORE="$(stat -c '%s' "$MOEV_GGUF")"
GGUF_MTIME_BEFORE="$(stat -c '%Y' "$MOEV_GGUF")"

sec "IDENTIDAD Y HASHES ($(date -u +%FT%TZ))"
log "profile: $PROFILE"
log "model_id: $MODEL_ID"
log "host: $(uname -srm) / $(hostname)"
log "date_utc: $(date -u +%FT%TZ)"
log "gguf: $MOEV_GGUF"
log "gguf_size_bytes: $GGUF_SIZE_BEFORE"
log "gguf_mtime_epoch_before: $GGUF_MTIME_BEFORE"
log "gguf_sha256: $(sha256sum "$MOEV_GGUF" | awk '{print $1}')"
log "llama_server_sha256: $(sha256sum "$LLAMA_SERVER" | awk '{print $1}')"
log "moev_gateway_sha256: $(sha256sum "$MOEV_GATEWAY" | awk '{print $1}')"
log "llama_cpp_commit: $(git -C "$(dirname "$LLAMA_SERVER")/../../.." rev-parse HEAD 2>/dev/null || echo desconocido)"
log "llama_server_version: $("$LLAMA_SERVER" --version 2>&1 | tr '\n' ' ')"
log "gateway_cfg: $GATEWAY_CFG"
log "gateway_cfg_effective: $EFFECTIVE_CFG (volatile_keys = true: keychain del operador intacto)"
log "gateway_cfg_chat_template: $(grep -E '^chat_template' "$GATEWAY_CFG" || echo '(no definido)')"
log "gateway_cfg_chat_output: $(grep -E '^chat_output' "$GATEWAY_CFG" || echo '(no definido)')"
log "gateway_cfg_reasoning_effort: $(grep -E '^reasoning_effort' "$GATEWAY_CFG" || echo '(no definido)')"
log "gateway_cfg_enable_thinking: $(grep -E '^enable_thinking' "$GATEWAY_CFG" || echo '(no definido)')"

sec "ARRANQUE llama-server (127.0.0.1:$LLAMA_PORT)"
"$LLAMA_SERVER" -m "$MOEV_GGUF" --host 127.0.0.1 --port "$LLAMA_PORT" \
  -c 2048 -t 16 -tb 16 -ngl 0 --no-warmup --no-webui \
  > "$WORK_DIR/llama-server.log" 2>&1 &
LPID=$!
log "llama_server_pid=$LPID"
READY=0; CODE=000
for _ in $(seq 1 300); do
  CODE=$(curl -s -o /dev/null -w '%{http_code}' --max-time 2 "http://127.0.0.1:$LLAMA_PORT/health" 2>/dev/null || true)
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
print("gguf_model_alias:", p.get("model_alias"))
print("gguf_model_ftype:", p.get("model_ftype"))
print("gguf_chat_template_len:", len(p.get("chat_template") or ""))
print("gguf_chat_template_head:", repr((p.get("chat_template") or "")[:260]))
print("gguf_chat_template_caps:", json.dumps(p.get("chat_template_caps") or {}, ensure_ascii=False))
PY
APPLY_BODY='{"messages":[{"role":"user","content":"What is a Mixture-of-Experts model? Answer in one short sentence."}],"add_generation_prompt":true}'
if [ "$PROFILE" = "gptoss" ]; then
  APPLY_BODY='{"messages":[{"role":"user","content":"What is a Mixture-of-Experts model? Answer in one short sentence."}],"add_generation_prompt":true,"chat_template_kwargs":{"reasoning_effort":"low"}}'
elif [ "$PROFILE" = "qwen3" ]; then
  APPLY_BODY='{"messages":[{"role":"user","content":"What is a Mixture-of-Experts model? Answer in one short sentence."}],"add_generation_prompt":true,"chat_template_kwargs":{"enable_thinking":false}}'
fi
curl -s --max-time 10 -H 'Content-Type: application/json' \
  -d "$APPLY_BODY" \
  "http://127.0.0.1:$LLAMA_PORT/apply-template" > "$WORK_DIR/apply_template.json"
python - "$WORK_DIR/apply_template.json" "$PROFILE" <<'PY' | tee -a "$OUT_LOG"
import json, sys, hashlib
d = json.load(open(sys.argv[1], encoding="utf-8"))
profile = sys.argv[2]
prompt = d.get("prompt")
if not isinstance(prompt, str):
    print("llama_apply_template_ERROR:", d)
else:
    print("llama_apply_template_prompt_len:", len(prompt))
    print("llama_apply_template_prompt_escaped:", prompt.encode("unicode_escape").decode()[:1200])
    print("llama_apply_template_prompt_sha256:", hashlib.sha256(prompt.encode("utf-8")).hexdigest())
    if profile == "qwen3":
        has_empty_think = "<think>\n\n</think>" in prompt
        print("qwen3_enable_thinking_false_applied:", int(has_empty_think))
    elif profile == "gptoss":
        has_low_effort = "Reasoning: low" in prompt
        print("gptoss_reasoning_effort_low_applied:", int(has_low_effort))
PY

sec "ARRANQUE moev-gateway (127.0.0.1:$GW_PORT)"
( cd "$WORK_DIR" && exec "$MOEV_GATEWAY" --config "$EFFECTIVE_CFG" --new-key > "$WORK_DIR/gw.out" 2> "$WORK_DIR/gw.err" ) &
GPID=$!
log "moev_gateway_pid=$GPID"
GREADY=0; CODE=000
for _ in $(seq 1 30); do
  CODE=$(curl -s -o /dev/null -w '%{http_code}' --max-time 2 "http://127.0.0.1:$GW_PORT/health" 2>/dev/null || true)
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

sec "GET /v1/models CON auth (esperado 200)"
auth_cfg | curl -s --max-time 5 -w '\nHTTP_STATUS=%{http_code}\n' -K - "http://127.0.0.1:$GW_PORT/v1/models" | tee -a "$OUT_LOG"

sec "POST /v1/chat/completions NO-stream INSTRUCT (model=$MODEL_ID, 1 turno)"
T0=$(date +%s%N)
auth_cfg | curl -s --max-time 300 -o "$WORK_DIR/resp1.json" -w 'HTTP_STATUS=%{http_code} time_total_s=%{time_total}\n' \
  -K - -H "Content-Type: application/json" \
  -d "{\"model\":\"$MODEL_ID\",\"messages\":[{\"role\":\"user\",\"content\":\"What is 2+2? Answer with one word.\"}],\"max_tokens\":$MAXTOK,\"temperature\":0.2}" \
  "http://127.0.0.1:$GW_PORT/v1/chat/completions" | tee -a "$OUT_LOG"
T1=$(date +%s%N)
log "client_elapsed_ms=$(( (T1 - T0) / 1000000 ))"
log "--- response body (no-stream) ---"
cat "$WORK_DIR/resp1.json" | tee -a "$OUT_LOG"; log ""
python - "$WORK_DIR/resp1.json" <<'PY' | tee -a "$OUT_LOG"
import json, sys, hashlib
d = json.load(open(sys.argv[1], encoding="utf-8"))
ch = d["choices"][0]
msg = ch["message"]["content"]
u = d.get("usage", {})
prompt = "What is 2+2? Answer with one word."
print("assistant_content_repr:", repr(msg))
print("assistant_content_sha256:", hashlib.sha256(msg.encode("utf-8")).hexdigest())
print("assistant_len_chars:", len(msg))
print("finish_reason:", ch.get("finish_reason"))
print("assistant_tokens_completion:", u.get("completion_tokens"))
print("assistant_tokens_prompt:", u.get("prompt_tokens"))
print("assistant_cu_used_milli:", u.get("cu_used_milli"))
print("assistant_saldo_milli:", u.get("saldo_milli"))
low = msg.strip().lower()
checks = {
    "non_empty": len(low) > 0,
    "answer_is_four": low in ("4", "four", "4.", "four.") or "four" in low,
    "no_harmony_leak": "<|channel|>" not in msg and "<|message|>" not in msg and "<|start|>" not in msg,
    "no_role_leak": all(t not in msg for t in ("<|user|>", "<|assistant|>", "<|im_start|>", "<|im_end|>", "<|endoftext|>")),
    "no_special_leak": all(t not in msg for t in ("<|end|>", "<|return|>", "<think>", "</think>")),
    "no_prompt_echo": prompt not in msg,
    "finish_stop": ch.get("finish_reason") == "stop",
}
for k, v in checks.items():
    print(f"instruct_check_{k}={int(v)}")
print("instruct_check_all=" + str(int(all(checks.values()))))
PY

sec "POST /v1/chat/completions STREAM SSE (model=$MODEL_ID)"
auth_cfg | curl -sN --max-time 300 -K - -H "Content-Type: application/json" \
  -d "{\"model\":\"$MODEL_ID\",\"messages\":[{\"role\":\"user\",\"content\":\"Name the three primary colors. Answer briefly.\"}],\"max_tokens\":$STREAM_MAXTOK,\"temperature\":0.2,\"stream\":true}" \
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
print("sse_text_repr:", repr(text[:400]))
checks = {
    "non_empty": len(text.strip()) > 0,
    "no_harmony_leak": "<|channel|>" not in text and "<|message|>" not in text and "<|start|>" not in text,
    "no_think_leak": "<think>" not in text and "</think>" not in text,
    "no_special_leak": all(t not in text for t in ("<|end|>", "<|return|>", "<|im_start|>", "<|im_end|>")),
}
for k, v in checks.items():
    print(f"sse_check_{k}={int(v)}")
print("sse_check_all=" + str(int(all(checks.values()))))
PY

sec "POST /v1/chat/completions NO-stream MULTI-TURNO (system + user + assistant + user)"
auth_cfg | curl -s --max-time 300 -o "$WORK_DIR/resp3.json" -w 'HTTP_STATUS=%{http_code} time_total_s=%{time_total}\n' \
  -K - -H "Content-Type: application/json" \
  -d "{\"model\":\"$MODEL_ID\",\"messages\":[{\"role\":\"system\",\"content\":\"You are a concise assistant.\"},{\"role\":\"user\",\"content\":\"Hi\"},{\"role\":\"assistant\",\"content\":\"Hello!\"},{\"role\":\"user\",\"content\":\"What is 2+2? Answer with one word.\"}],\"max_tokens\":$MAXTOK,\"temperature\":0.2}" \
  "http://127.0.0.1:$GW_PORT/v1/chat/completions" | tee -a "$OUT_LOG"
log "--- response body (multi-turno) ---"
cat "$WORK_DIR/resp3.json" | tee -a "$OUT_LOG"; log ""

sec "CUOTA PERSISTENTE (ledger de sesión B8)"
ls -l "$WORK_DIR/$LEDGER" | tee -a "$OUT_LOG"
log "ledger_bytes=$(stat -c '%s' "$WORK_DIR/$LEDGER")"

sec "LLAMA-SERVER LOG (carga del modelo y tiempos reales)"
grep -iE "model type|model params|model size|general.name|general.architecture|file type|n_expert|model loaded|prompt eval time|eval time|total time|stop processing" "$WORK_DIR/llama-server.log" | tail -30 | tee -a "$OUT_LOG"

sec "INTEGRIDAD DEL GGUF ORIGINAL (solo lectura)"
GGUF_SIZE_AFTER="$(stat -c '%s' "$MOEV_GGUF")"
GGUF_MTIME_AFTER="$(stat -c '%Y' "$MOEV_GGUF")"
log "gguf_size_bytes_after: $GGUF_SIZE_AFTER"
log "gguf_mtime_epoch_after: $GGUF_MTIME_AFTER"
log "gguf_original_unchanged=$([ "$GGUF_SIZE_BEFORE" = "$GGUF_SIZE_AFTER" ] && [ "$GGUF_MTIME_BEFORE" = "$GGUF_MTIME_AFTER" ] && echo 1 || echo 0)"

log "nota_honesta_1: prueba en UNA sola máquina por loopback (no multi-máquina LAN/WAN)."
log "nota_honesta_2: chat_template=\"llama-server\" renderiza con /apply-template del GGUF; chat_output=\"harmony\" oculta analysis y entrega solo el canal final (gpt-oss). El streaming sigue cargando cuota por estimación ~4 B/token por chunk (los receipts firmados por token son posteriores)."
log "nota_honesta_3: el GGUF original se abrió en solo lectura; el script no escribe en su carpeta."

sec "CIERRE"
log "date_utc_end: $(date -u +%FT%TZ)"
LEAKS=$(grep -c "sk-moev-" "$OUT_LOG" || true)
log "key_leak_check_sk_moev_occurrences=$LEAKS"
if [ "$LEAKS" -gt 0 ]; then
  echo "ERROR: fuga de sk-moev- detectada en $OUT_LOG" >&2
  exit 1
fi
log "SMOKE_MOE_GATEWAY_OK profile=$PROFILE model=$MODEL_ID"
