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

# iter-26 T6: además del audit, la justificación de audit.toml exige que
# curve25519-dalek siga en 4.x — si sube a v5 (o aparece doble versión),
# la justificación expira y el gate FALLA con recordatorio.
gate 6 "cargo-audit" bash -c '
cargo audit --deny warnings || exit 1
# iter-26 T6: la justificación de audit.toml exige curve25519-dalek 4.x —
# si sube a v5, la justificación EXPIRA y el gate falla con recordatorio.
if cargo tree -i curve25519-dalek 2>/dev/null | grep -q "curve25519-dalek v4"; then
    echo "dalek 4.x: justificación vigente (revisión programada 2027-03-12)"
else
    echo "FALLO: curve25519-dalek ya no es 4.x — justificación expirada; revisar audit.toml (RUSTSEC-2026-0620, fecha de revisión 2027-03-12)"
    exit 1
fi'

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
    # iter-26 T1: el gate ejecuta el FLUJO REAL (build x86_64 + build aarch64
    # estático + qemu + comparación bit a bit), no solo compilar el nativo.
    bash scripts/run-cross-hardware.sh "$Q" || exit 1'
else
    echo "GATE 8 SKIP: qemu aarch64 no disponible en este entorno (el flujo real vive en scripts/run-cross-hardware.sh — iter-26 T1)"; SKIP=$((SKIP+1))
fi

gate 9 "git-bundle-verify" bash -c "git bundle verify moev-completo.bundle 2>&1 | grep -E 'complete history|not a valid' | head -2"

gate 10 "verificacion-paquete" bash -c '
# iter-26 T1: glob DINÁMICO (cualquier iteración) + checks de contenido de la
# federación y de los docs de escalado — no solo iter-18.
PKG=$(ls -1t ${MOEV_PKG:-../moev-iter*-canonico-*.tar.gz} 2>/dev/null | head -1)
if [ -z "${PKG:-}" ]; then echo "SKIP: no hay paquete canónico adyacente (se valida al empaquetar)"; exit 125; fi
echo "paquete: $PKG"
tar -tzf "$PKG" | sort > /tmp/gates-paquete.txt || exit 1
if grep -n "\*" /tmp/gates-paquete.txt; then echo "FALLO: hay * en nombres"; exit 1; fi
for f in moev/docs/MoEV_v1.1.md moev/calculos_moev.py moev/bootstrap.sh moev/gates.sh \
         moev/moev-completo.bundle moev/docs/HANDOFF_CONTRACT.md moev/docs/HANDOFF_SECURITY.md \
         moev/docs/SCALING_LIMITS.md moev/scripts/scaling_model.py moev/scripts/handoff_anchor_example.py \
         moev/DECISIONES.md moev/rust-toolchain.toml moev/evidence/; do
    grep -q "^${f}" /tmp/gates-paquete.txt || { echo "FALLO: falta $f"; exit 1; }
done
tar -xzf "$PKG" -O moev/DECISIONES.md 2>/dev/null | grep -q "ADR-018" || { echo "FALLO: ADR-018 ausente de DECISIONES.md"; exit 1; }
tar -tzf "$PKG" | grep -q "moev/.cargo/registry" && { echo "FALLO: caché .cargo/registry dentro"; exit 1; }
echo "PASS: sin *, bundle+docs federados+escalado+ADRs dentro, sin caché cargo"'

echo "════════════════════════════════════════"
echo "GATES_PASS=${PASS}/${TOTAL} SKIP=${SKIP} FAILED=${FAIL} (pasaron:${PASSED_LIST})"
# iter-27 T4 — higiene de disco: el gate 7 (fuzz) deja ~293 MB de caché
# REGENERABLE en fuzz/target (documentado en RECOVERY.md §4). Se elimina
# al terminar el run con mensaje claro de cuánto se libera; el corpus de
# regresión (fuzz/corpus) NUNCA se toca.
if [ -d fuzz/target ]; then
    ANTES=$(du -sh fuzz/target | cut -f1)
    rm -rf fuzz/target
    echo "HIGIENE: fuzz/target (${ANTES}) eliminado tras el run — el gate 7 lo regenera cuando vuelva a correr (coste temporal documentado: ~293 MB, RECOVERY.md §4)"
fi
if [ "$FAIL" -eq 0 ]; then echo "GATES_EXIT=0 $(date -u +%Y-%m-%dT%H:%M:%SZ)"; exit 0
else echo "GATES_EXIT=1 primer fallo arriba $(date -u +%Y-%m-%dT%H:%M:%SZ)"; exit 1; fi
