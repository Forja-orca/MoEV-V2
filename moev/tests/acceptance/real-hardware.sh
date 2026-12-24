#!/usr/bin/env bash
# tests/acceptance/real-hardware.sh — test de ACEPTACIÓN de MoEV en hardware real
# (iter-21 T5). Ejecutable por el operador en su portátil SIN dependencias más
# allá de las del bootstrap (rustup + bash + curl; el resto lo instala bootstrap).
#
# Uso:
#   bash tests/acceptance/real-hardware.sh --model tiny      (2-4 GB RAM; sandbox/CI)
#   bash tests/acceptance/real-hardware.sh --model standard  (portátil ≥6 GB RAM; B-4 parcial)
#   [--tokens N] [--skip-bootstrap]
#
# Qué verifica: bootstrap idempotente con guard de recursos → modelo del perfil
# presente (nombre exacto, no el primer *.gguf) → comité FFI con modelo real bit
# a bit (tiny: Qwen+Bonsai proxy; standard: gate bonsai-9B o SKIP B-4) →
# generación de N tokens ×2 idéntica con -c 2048 (determinismo intra-
# máquina, llama-cli del pin) → scripts/moev status legible → resumen con
# tok/s, RSS y VRAM. Salidas: ACCEPTANCE_<MODELO>_PASS / _SKIP (B-4) / FAIL.
set -uo pipefail
cd "$(dirname "$0")/../.." || exit 1   # raíz del árbol moev/
export PATH="$HOME/.cargo/bin:$PATH"

MODELO=tiny
TOKENS=10
SKIP_BOOT=0
while [ $# -gt 0 ]; do
    case "$1" in
        --model) MODELO="${2:-tiny}"; shift 2 ;;
        --tokens) TOKENS="${2:-10}"; shift 2 ;;
        --skip-bootstrap) SKIP_BOOT=1; shift ;;
        *) echo "uso: bash tests/acceptance/real-hardware.sh [--model tiny|standard] [--tokens N] [--skip-bootstrap]"; exit 1 ;;
    esac
done

# El perfil fija QUÉ GGUF debe existir: antes se tomaba el primer `models/*.gguf`
# y, tras instalar dos perfiles, el test podía cargar el modelo equivocado.
case "$MODELO" in
    tiny) GGUF_ESPERADO="models/qwen2.5-0.5b-instruct-q2_k.gguf" ;;
    standard) GGUF_ESPERADO="models/Ternary-Bonsai-2-9B-Q2_0.gguf" ;;
    *) echo "uso: bash tests/acceptance/real-hardware.sh [--model tiny|standard] [--tokens N] [--skip-bootstrap]"; exit 1 ;;
esac

FALLOS=0
PASO=0
ok()   { echo "[ACEPT] PASS  $*"; }
fail() { echo "[ACEPT] FAIL  $*"; FALLOS=$((FALLOS + 1)); }
paso() { PASO=$((PASO + 1)); echo "[ACEPT] --- paso $PASO: $* ---"; }

echo "[ACEPT] ==============================================="
echo "[ACEPT] MoEV test de aceptación — perfil '$MODELO' — $(date -u +%Y-%m-%dT%H:%M:%SZ)"
echo "[ACEPT] host: $(uname -sm) · $(nproc 2>/dev/null || echo '?') vCPU · RAM $(free -h 2>/dev/null | awk '/^Mem:/{print $2}') · disco $(df -h . 2>/dev/null | awk 'NR==2{print $4}')"
echo "[ACEPT] ==============================================="

# ── paso 1: bootstrap (idempotente; el guard de recursos puede dar SKIP B-4) ──
paso "bootstrap --model $MODELO (idempotente, guard de recursos)"
BOOT_LOG=$(mktemp)
if [ "$SKIP_BOOT" = 1 ]; then
    echo "[ACEPT]       (omitido por --skip-bootstrap)"
else
    if bash bootstrap.sh --model "$MODELO" > "$BOOT_LOG" 2>&1; then
        ok "bootstrap exit 0 ($(grep -c '^PASS\|^SKIP' "$BOOT_LOG") pasos PASS/SKIP)"
    elif grep -q "B-4" "$BOOT_LOG"; then
        grep "FATAL" "$BOOT_LOG" | head -1
        echo "[ACEPT] ==============================================="
        echo "[ACEPT] ACCEPTANCE_$(echo "$MODELO" | tr '[:lower:]' '[:upper:]')_SKIP — B-4: recursos insuficientes en este equipo"
        echo "[ACEPT] (esto es un resultado CORRECTO del guard: ejecutar en hardware real ≥6 GB RAM, ver BLOQUEOS_EXTERNOS.md B-4)"
        rm -f "$BOOT_LOG"
        exit 0
    else
        tail -3 "$BOOT_LOG"
        fail "bootstrap exit != 0 sin B-4 (ver $BOOT_LOG)"
    fi
fi
rm -f "$BOOT_LOG"

# ── paso 2: modelo presente ──
paso "modelo del perfil en models/"
GGUF="$GGUF_ESPERADO"
if [ -f "$GGUF" ]; then
    ok "modelo: $GGUF ($(du -h "$GGUF" | cut -f1), sha256 $(sha256sum "$GGUF" | cut -c1-16)…)"
else
    fail "falta $GGUF en models/ para el perfil '$MODELO' (bootstrap P5 no completó)"
fi

# ── paso 3: comité FFI bit a bit (ISS-6 iter-22: tiny verifica Qwen + la RUTA
#    del bonsai con proxy; standard ejecuta el comité del modelo de producción
#    con guard de RAM — BONSAI_FFI_STANDARD_PASS o BONSAI_FFI_SKIP B-4 limpio) ──
paso "comité con modelo REAL vía FFI (INTEGRATION_OK + BIT_A_BIT_PASS)"
if ! command -v cargo >/dev/null 2>&1; then
    fail "cargo ausente (instalar rustup; bootstrap P1 pinea la toolchain)"
elif [ "$MODELO" = "tiny" ]; then
    # iter-23: fijar el build estático del pin EXPLÍCITAMENTE (mecanismo
    # documentado del build.rs, candidato 1): tras un reciclaje del sandbox
    # el fingerprint de cargo no re-corre build.rs al reaparecer build-static.
    for C in "${MOEV_CACHE:-/tmp/kv/moev-cache}/llama.cpp/build-static" \
             "/home/z/my-project/.kv-cache/llama.cpp/build-static" \
             "/tmp/kv/moev-cache/llama.cpp/build-static"; do
        if [ -f "$C/src/libllama.a" ]; then export MOEV_LLAMA_BUILD="$C"; break; fi
    done
    [ -n "${MOEV_LLAMA_BUILD:-}" ] || echo "[ACEPT] AVISO: sin build-static del pin en disco (P3b); el test FFI enlazará solo si MOEV_LLAMA_BUILD ya está fijado"
    FFI_LOG=$(mktemp)
    if cargo test -p moev-ffi --test qwen_en_comite --release --features llama -- --nocapture > "$FFI_LOG" 2>&1 \
        && grep -q "INTEGRATION_OK" "$FFI_LOG" && grep -q "BIT_A_BIT_PASS" "$FFI_LOG"; then
        ok "comité Qwen: 2 instancias FFI, receipts bit a bit"
    else
        tail -3 "$FFI_LOG"
        fail "comité FFI sin INTEGRATION_OK/BIT_A_BIT_PASS (ver $FFI_LOG)"
    fi
    rm -f "$FFI_LOG"
    # ISS-6 (iter-22 T2): la RUTA FFI del bonsai se verifica con el proxy
    # (el cable nuevo cargado a través de BonsaiModel, pesos pequeños).
    BON_LOG=$(mktemp)
    if cargo test -p moev-ffi --test bonsai_en_comite --release --features bonsai -- --nocapture > "$BON_LOG" 2>&1 \
        && grep -q "BONSAI_FFI_TEST_PASS" "$BON_LOG"; then
        ok "ruta FFI del bonsai verificada con proxy (BONSAI_FFI_TEST_PASS, dominio moev-bonsai-state-v1)"
    else
        tail -3 "$BON_LOG"
        fail "ruta bonsai sin BONSAI_FFI_TEST_PASS (ver $BON_LOG)"
    fi
    rm -f "$BON_LOG"
else
    # standard (ISS-6): comité del modelo de PRODUCCIÓN con guard de RAM.
    # El gate es interno: ≥6 GB RAM + GGUF presente → comité bit a bit;
    # si no → BONSAI_FFI_SKIP (B-4), que es un resultado CORRECTO.
    BON_LOG=$(mktemp)
    if cargo test -p moev-ffi --test bonsai_en_comite --release --features bonsai bonsai_9b_gate_standard -- --nocapture > "$BON_LOG" 2>&1; then
        if grep -q "BONSAI_FFI_STANDARD_PASS" "$BON_LOG"; then
            ok "comité bonsai-9B: 2 instancias FFI, receipts bit a bit (BONSAI_FFI_STANDARD_PASS)"
        elif grep -q "BONSAI_FFI_SKIP" "$BON_LOG"; then
            grep "BONSAI_FFI_SKIP" "$BON_LOG" | head -1
            ok "SKIP limpio B-4 del wiring ISS-6 (guard de RAM/GGUF: resultado correcto, el paso 4 cubre carga y determinismo con llama-cli)"
        else
            tail -3 "$BON_LOG"
            fail "gate bonsai sin veredicto BONSAI_FFI_* (ver $BON_LOG)"
        fi
    else
        tail -3 "$BON_LOG"
        fail "gate bonsai exit != 0 (ver $BON_LOG)"
    fi
    rm -f "$BON_LOG"
fi

# ── paso 4: generación de N tokens ×2 idéntica (determinismo intra-máquina) ──
paso "generación de $TOKENS tokens ×2 — salida idéntica (llama-cli del pin, threads=1 greedy seed fija)"
LLAMA="${MOEV_CACHE:-/tmp/kv/moev-cache}/llama.cpp/build/bin/llama-cli"
if [ -x "$LLAMA" ] && [ -n "$GGUF" ]; then
    OUT1=$(mktemp); OUT2=$(mktemp); TIME1=$(mktemp); TIME2=$(mktemp)
    run_llama() { # $1 = outfile, $2 = timefile
        if command -v /usr/bin/time >/dev/null 2>&1; then
            /usr/bin/time -v "$LLAMA" -m "$GGUF" -p "MoEV acceptance test" -n "$TOKENS" -c 2048 -t 1 --temp 0 --seed 42 -ngl 0 \
                > "$1" 2> "$2"
        else
            "$LLAMA" -m "$GGUF" -p "MoEV acceptance test" -n "$TOKENS" -c 2048 -t 1 --temp 0 --seed 42 -ngl 0 \
                > "$1" 2> "$2"
        fi
    }
    if run_llama "$OUT1" "$TIME1" && run_llama "$OUT2" "$TIME2"; then
        # quitar las líneas de timing (varían SIEMPRE) y comparar el resto
        grep -vE 'timing|time$|load time|eval time|total time|ms / |tok/s|t/s|llama_perf|\[ Prompt:' "$OUT1" > "$OUT1.cmp"
        grep -vE 'timing|time$|load time|eval time|total time|ms / |tok/s|t/s|llama_perf|\[ Prompt:' "$OUT2" > "$OUT2.cmp"
        if diff -q "$OUT1.cmp" "$OUT2.cmp" >/dev/null; then
            ok "salida de 2 ejecuciones IDÉNTICA (intra-máquina bit a bit del texto)"
        else
            diff "$OUT1.cmp" "$OUT2.cmp" | head -5
            fail "las 2 ejecuciones difieren (ver $OUT1.cmp vs $OUT2.cmp)"
        fi
        if command -v /usr/bin/time >/dev/null 2>&1; then
            RSS1=$(grep 'Maximum resident' "$TIME1" | awk '{print $6}' | head -1)
            TPS=$(grep -oE '[0-9.]+ tokens per second' "$TIME1" 2>/dev/null | tail -1)
            grep -E 'eval time' "$TIME1" | tail -2 || true
            ok "RSS máx ≈ ${RSS1:-n/a} kB · velocidad: ${TPS:-ver líneas eval time arriba}"
        else
            grep -E 'eval time' "$TIME1" | tail -2 || true
            ok "RSS n/a (/usr/bin/time no instalado); velocidad en las líneas eval time"
        fi
    else
        tail -3 "$TIME1" 2>/dev/null || true
        fail "llama-cli no completó (¿arquitectura del GGUF soportada por el pin? para Ternary-Bonsai se necesita upstream b11556+, ISS-6/B-4)"
    fi
    rm -f "$OUT1" "$OUT2" "$TIME1" "$TIME2" "$OUT1.cmp" "$OUT2.cmp"
else
    fail "llama-cli ausente en ${MOEV_CACHE:-/tmp/kv/moev-cache} (bootstrap P3) o sin modelo"
fi

# ── paso 5: VRAM (si hay GPU) ──
paso "VRAM"
if command -v nvidia-smi >/dev/null 2>&1; then
    nvidia-smi --query-gpu=name,memory.used,memory.total --format=csv,noheader | head -1
    ok "GPU detectada (ver arriba)"
else
    ok "n/a — nodo solo CPU (esperado en perfiles tiny/standard)"
fi

# ── paso 6: estado legible ──
# iter-23 T3: el status muestra rol+capacidades (ADR-016) → 11 líneas; el
# criterio es LEGIBLE, no un tope de 8 (head -8 con SIGPIPE → exit 141).
paso "scripts/moev status"
bash scripts/moev status | head -12 && ok "status legible" || fail "status falló"

# ── resumen ──
echo "[ACEPT] ==============================================="
if [ "$FALLOS" = 0 ]; then
    echo "[ACEPT] ACCEPTANCE_$(echo "$MODELO" | tr '[:lower:]' '[:upper:]')_PASS — $PASO pasos verificados, 0 fallos"
    exit 0
else
    echo "[ACEPT] ACCEPTANCE_FAIL — $FALLOS fallo(s) de $PASO pasos"
    exit 1
fi
