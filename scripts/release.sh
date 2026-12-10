#!/usr/bin/env bash
# R3 (iter-15) — release script reproducible ÚNICO.
#   cargo clean → build --release → SBOM (CycloneDX) → cosign v2.4.1 → hash.
# Requisitos del mandato: dos ejecuciones con hash idéntico del binario y del
# .so, SBOM idéntico, firma verificada "Verified OK" con la versión pineada.
set -euo pipefail
export COSIGN_PASSWORD=""
cd "$(dirname "$0")/.."   # raíz del repo moev

# --- cosign pineado (Q3): hash exacto del binario + versión exacta ---
COSIGN="${COSIGN_BIN:-/home/z/my-project/tools/cosign-2.4.1}"
COSIGN_SHA256_ESPERADO="8b24b946dd5809c6bd93de08033bcf6bc0ed7d336b7785787c080f574b89249b"
echo "-- [0] cosign pineado --"
COSIGN_SHA256_REAL=$(sha256sum "$COSIGN" | cut -d' ' -f1)
if [ "$COSIGN_SHA256_REAL" != "$COSIGN_SHA256_ESPERADO" ]; then
    echo "FATAL: cosign no es el pineado (real=$COSIGN_SHA256_REAL esperado=$COSIGN_SHA256_ESPERADO)"
    exit 3
fi
COSIGN_VER=$("$COSIGN" version 2>/dev/null | grep -oE 'v[0-9]+\.[0-9]+\.[0-9]+' | head -1)
if [ "$COSIGN_VER" != "v2.4.1" ]; then
    echo "FATAL: cosign version=$COSIGN_VER, se exige v2.4.1"
    exit 3
fi
echo "cosign=$COSIGN sha256=$COSIGN_SHA256_REAL version=$COSIGN_VER"

# --- build limpio ---
echo "-- [1] cargo clean + build --release --workspace --"
cargo clean
cargo build --release --workspace
BIN=target/release/moev
SO=$(find target/release -maxdepth 1 -name 'libmoev_ffi.so' | head -1)
if [ ! -f "$BIN" ] || [ -z "$SO" ]; then
    echo "FATAL: faltan artefactos ($BIN / $SO)"
    exit 4
fi
BIN_SHA=$(sha256sum "$BIN" | cut -d' ' -f1)
SO_SHA=$(sha256sum "$SO" | cut -d' ' -f1)
echo "BIN sha256=$BIN_SHA ($BIN)"
echo "SO  sha256=$SO_SHA ($SO)"

# --- SBOM CycloneDX ---
echo "-- [2] SBOM (cargo cyclonedx) --"
cargo cyclonedx --output-format json --describe-binaries 2>/dev/null || cargo cyclonedx
SBOMS=$(find target -name '*.cdx.json' | sort)
if [ -z "$SBOMS" ]; then
    echo "FATAL: sin SBOM .cdx.json"
    exit 5
fi
for f in $SBOMS; do
    echo "SBOM $f sha256=$(sha256sum "$f" | cut -d' ' -f1)"
done

# --- firma con par ad-hoc (cualificador: NO identidad de producción; ver D-31) ---
echo "-- [3] firma cosign v2.4.1 (flags clásicos, --tlog-upload=false) --"
TMPKEY=$(mktemp -d)
( cd "$TMPKEY" && "$COSIGN" generate-key-pair >/dev/null 2>&1 )
SIG=$TMPKEY/moev.sig
"$COSIGN" sign-blob --key "$TMPKEY/cosign.key" --tlog-upload=false \
    --output-signature "$SIG" --output-certificate "$TMPKEY/cosign.pub.crt" "$BIN" >/dev/null
if "$COSIGN" verify-blob --key "$TMPKEY/cosign.pub" --signature "$SIG" \
    --insecure-ignore-tlog "$BIN" 2>&1 | tee /tmp/r3_verify.txt | grep -q "Verified OK"; then
    echo "VERIFY: Verified OK (blob $BIN sha256=$BIN_SHA)"
else
    cat /tmp/r3_verify.txt
    echo "FATAL: verificación cosign falló"
    exit 6
fi
rm -rf "$TMPKEY"

echo "-- R3 RUN COMPLETE --"
echo "RESUMEN BIN=$BIN_SHA SO=$SO_SHA"
