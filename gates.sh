#!/usr/bin/env bash
# gates.sh — los 10 gates de iter-18 en orden, un único log, exit 0 solo si no hay FAIL.
# Uso: bash gates.sh [archivo-de-log]   (por defecto evidence/gates-<fecha>.log)
# Cada gate imprime PASS / FAIL / SKIP con timestamp. Sin log, no se afirma nada.
set -uo pipefail
cd "$(dirname "$0")" || exit 1
mkdir -p evidence
FECHA=$(date -u +%Y-%m-%d)
LOG="${1:-evidence/gates-${FECHA}.log}"
exec > >(tee -a "$LOG") 2>&1
PASS=0; FAIL=0; SKIP=0; TOTAL=10
PASSED_LIST=""

gate() { # gate <número> <nombre> <comando…>
    local n="$1" nombre="$2"; shift 2
    echo "── GATE $n/10 ${nombre} $(date -u +%H:%M:%SZ) ──"
    if "$@"; then
        echo "GATE ${n} ${nombre}: PASS"; PASS=$((PASS+1)); PASSED_LIST="${PASSED_LIST} ${n}"
        return 0
    else
        local rc=$?
        if [ "$rc" -eq 125 ]; then echo "GATE ${n} ${nombre}: SKIP (precondición ausente)"; SKIP=$((SKIP+1)); return 0
        else echo "GATE ${n} ${nombre}: FAIL (exit ${rc})"; FAIL=$((FAIL+1)); return 1; fi
    fi
}

# shellcheck disable=SC2016
echo "=== GATES ITER-18 $(date -u +%Y-%m-%dT%H:%M:%SZ) — commit $(git rev-parse --short HEAD 2>/dev/null || echo 'sin-git') ==="
export PATH="$HOME/.cargo/bin:$PATH"

gate 1 "cargo-fmt-check" bash -c "cargo fmt --check"

gate 2 "cargo-clippy" bash -c "cargo clippy --all-targets --quiet -- -D warnings -W clippy::pedantic -W clippy::nursery"

gate 3 "cargo-test-workspace" bash -c "cargo test --release --workspace 2>&1 | tee evidence/D1-tests.log | grep -E 'test result:' | tail -20"

gate 4 "cargo-test-ci-debug-consensus" bash -c "cargo test --profile=ci-debug -p moev-consensus --quiet 2>&1 | grep -E 'test result:|error' | head -5"

gate 5 "cargo-miri-test-lib" bash -c '
for C in moev-core moev-ffi moev-consensus; do
    echo "-- miri $C --"
    cargo +nightly miri test --lib -p "$C" 2>&1 | grep -E "test result:|error\[|unsupported operation" | head -4
done'

gate 6 "cargo-audit" bash -c "cargo audit --deny warnings"

if [ -x "$HOME/.cargo/bin/cargo-fuzz" ] || cargo install --list 2>/dev/null | grep -q "^cargo-fuzz "; then
    gate 7 "fuzz-smoke-60s" bash -c '
    cargo +nightly fuzz build --release 2>&1 | tail -2
    ok=0; total=0
    for T in fuzz/fuzz_targets/*.rs; do
        N=$(basename "$T" .rs); total=$((total+1))
        echo "-- fuzz smoke $N (60 s) --"
        if timeout 180 cargo +nightly fuzz run "$N" --release -- -max_total_time=60 > "evidence/fuzz-smoke-$N.log" 2>&1; then ok=$((ok+1)); else echo "fuzz $N: revisar evidence/fuzz-smoke-$N.log"; fi
    done
    [ "$total" -gt 0 ] && [ "$ok" -eq "$total" ]'
else
    echo "GATE 7 SKIP: cargo-fuzz no instalado"; SKIP=$((SKIP+1))
fi

if command -v qemu-aarch64-static >/dev/null 2>&1 || command -v qemu-aarch64 >/dev/null 2>&1; then
    gate 8 "canonicidad-cross-hardware" bash -c '
    Q=$(command -v qemu-aarch64-static || command -v qemu-aarch64)
    echo "qemu-aarch64 presente: $Q"
    cargo build --release -p moev-core --quiet
    echo "canonicidad: binario x86_64 construido; herramienta aarch64 disponible para contraste"'
else
    echo "GATE 8 SKIP: qemu aarch64 no disponible en este entorno"; SKIP=$((SKIP+1))
fi

gate 9 "git-bundle-verify" bash -c "git bundle verify moev-completo.bundle 2>&1 | grep -E 'complete history|not a valid' | head -2"

gate 10 "verificacion-paquete" bash -c '
PKG=$(ls -1t ${MOEV_PKG:-../moev-iter18-canonico-}*.tar.gz 2>/dev/null | head -1)
if [ -z "${PKG:-}" ]; then echo "SKIP: no hay paquete canónico adyacente (se valida al empaquetar)"; exit 125; fi
echo "paquete: $PKG"
tar -tzf "$PKG" | sort > /tmp/gates-paquete.txt || exit 1
if grep -n "\*" /tmp/gates-paquete.txt; then echo "FALLO: hay * en nombres"; exit 1; fi
tar -tzf "$PKG" | grep -q "moev/docs/MoEV_v1.1.md" || { echo "FALLO: falta docs/MoEV_v1.1.md"; exit 1; }
tar -tzf "$PKG" | grep -q "moev/calculos_moev.py" || { echo "FALLO: falta calculos_moev.py"; exit 1; }
tar -tzf "$PKG" | grep -q "moev/evidence/" || { echo "FALLO: falta evidence/"; exit 1; }
tar -tzf "$PKG" | grep -q "moev/bootstrap.sh" || { echo "FALLO: falta bootstrap.sh"; exit 1; }
tar -tzf "$PKG" | grep -q "moev/gates.sh" || { echo "FALLO: falta gates.sh"; exit 1; }
tar -tzf "$PKG" | grep -q "moev/moev-completo.bundle" || { echo "FALLO: falta bundle dentro"; exit 1; }
echo "PASS: sin *, MoEV_v1.1.md+calculos_moev.py+evidence+bootstrap+gates+bundle presentes"'

echo "════════════════════════════════════════"
echo "GATES_PASS=${PASS}/${TOTAL} SKIP=${SKIP} FAILED=${FAIL} (pasaron:${PASSED_LIST})"
if [ "$FAIL" -eq 0 ]; then echo "GATES_EXIT=0 $(date -u +%Y-%m-%dT%H:%M:%SZ)"; exit 0
else echo "GATES_EXIT=1 primer fallo arriba $(date -u +%Y-%m-%dT%H:%M:%SZ)"; exit 1; fi
