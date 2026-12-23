#!/usr/bin/env bash
# T1 iter-21 — determinismo cross-hardware de la capa moev-core:
# x86_64 nativo vs aarch64 (musl estático) bajo QEMU user-mode.
# Uso: bash scripts/run-cross-hardware.sh [RUTA_QEMU_AARCH64]
set -euo pipefail
cd "$(dirname "$0")/.." || exit 1   # raíz moev/
export PATH="$HOME/.cargo/bin:$PATH"
# T6 iter-22: el CWD no hereda artefactos — crear .work si no existe ANTES de
# los redirects (sin esto el script falla con "No such file or directory").
mkdir -p .work

QEMU="${1:-}"
if [ -z "$QEMU" ]; then
    QEMU=$(command -v qemu-aarch64-static || command -v qemu-aarch64 || true)
fi
if [ -z "$QEMU" ]; then
    echo "FATAL: no hay qemu-aarch64 (instalar qemu-user / qemu-user-static)"; exit 1
fi
echo "qemu-aarch64: $QEMU ($("$QEMU" --version | head -1))"

echo "== build x86_64 nativo =="
cargo build --locked --release --example cross_hardware
BIN_X86="target/release/examples/cross_hardware"

echo "== build aarch64 (musl estático, enlazado con rust-lld) =="
RUSTFLAGS="-C target-feature=+crt-static -C linker=rust-lld" cargo build --locked --release --example cross_hardware --target aarch64-unknown-linux-musl
BIN_A64="target/aarch64-unknown-linux-musl/release/examples/cross_hardware"
file "$BIN_A64" | grep -q 'statically linked' || echo "AVISO: binario aarch64 no estático (qemu necesitará -L sysroot)"

echo "== ejecución x86_64 =="
"$BIN_X86" > .work/cross-x86_64.out

echo "== ejecución aarch64 bajo QEMU =="
"$QEMU" "$BIN_A64" > .work/cross-aarch64.out

echo "== diff (deben diferir SOLO la etiqueta ARQ) =="
grep -v '^CROSS_HW_TOTAL' .work/cross-x86_64.out > .work/cross-x86_64.cmp
grep -v '^CROSS_HW_TOTAL' .work/cross-aarch64.out > .work/cross-aarch64.cmp
if diff -u .work/cross-x86_64.cmp .work/cross-aarch64.cmp; then
    echo "CROSS_HW_PASS: $(grep -c '^RECEIPT 000' .work/cross-x86_64.cmp) sesión(es) con $(grep -c 'encode=' .work/cross-x86_64.cmp) receipts idénticos (x86_64 == aarch64)"
    exit 0
else
    diff -y .work/cross-x86_64.cmp .work/cross-aarch64.cmp | grep '|' | head -8
    echo "CROSS_HW_FAIL: primer punto de divergencia arriba"
    exit 1
fi
