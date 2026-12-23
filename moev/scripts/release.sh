#!/usr/bin/env bash
# R3 (iter-15) — release script reproducible ÚNICO.
#   cargo clean → build --release → SBOM (CycloneDX) → cosign v2.4.1 → hash.
# Requisitos del mandato: dos ejecuciones con hash idéntico del binario y del
# .so, SBOM idéntico, firma verificada "Verified OK" con la versión pineada.
set -euo pipefail
cd "$(dirname "$0")/.." || exit 1   # raíz del repo moev
TMPKEY=""
VERIFY_OUT=""
trap 'rm -rf "${TMPKEY:-}" "${VERIFY_OUT:-}"' EXIT

# FASE 0.3 (D6): modo --check (verificación pin/entorno) y --keyless (Sigstore OIDC).
CHECK_MODE=0
KEYLESS_MODE=0
case "${1:-}" in
    --check) CHECK_MODE=1 ;;
    --keyless) KEYLESS_MODE=1 ;;
esac

# --- cosign (en PATH para OIDC keyless o binario pineado para dev local) ---
COSIGN="${COSIGN_BIN:-$(command -v cosign || echo /home/z/my-project/tools/cosign-2.4.1)}"
COSIGN_SHA256_ESPERADO="8b24b946dd5809c6bd93de08033bcf6bc0ed7d336b7785787c080f574b89249b"
echo "-- [0] cosign --"
if [ "$KEYLESS_MODE" = 0 ]; then
    if [ -z "${COSIGN_PASSWORD+x}" ]; then
        export COSIGN_PASSWORD=""
        echo "COSIGN_PASSWORD no definido → export COSIGN_PASSWORD=\"\" (par ad-hoc; NO identidad de producción)"
    else
        echo "COSIGN_PASSWORD definido por el entorno (longitud ${#COSIGN_PASSWORD})"
    fi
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
else
    echo "modo --keyless: usando Sigstore OIDC (Fulcio + Rekor) con $COSIGN"
fi
if [ "$CHECK_MODE" = 1 ]; then
    echo "-- release.sh --check OK (pin cosign + password verificados; sin build) --"
    exit 0
fi

# --- build limpio ---
echo "-- [1] cargo clean + build --release --workspace --locked --"
cargo clean
cargo build --locked --release -p moev-node -p moev-gateway -p moev-desktop -p moev-ffi
BIN=target/release/moev
GW_BIN=target/release/moev-gateway
DESK_BIN=target/release/moev-desktop
SO=$(find target/release -maxdepth 1 -name 'libmoev_ffi.so' | head -1)
if [ ! -f "$BIN" ] || [ ! -f "$GW_BIN" ] || [ ! -f "$DESK_BIN" ] || [ -z "$SO" ]; then
    echo "FATAL: faltan artefactos ($BIN / $GW_BIN / $DESK_BIN / $SO)"
    exit 4
fi
BIN_SHA=$(sha256sum "$BIN" | cut -d' ' -f1)
GW_SHA=$(sha256sum "$GW_BIN" | cut -d' ' -f1)
DESK_SHA=$(sha256sum "$DESK_BIN" | cut -d' ' -f1)
SO_SHA=$(sha256sum "$SO" | cut -d' ' -f1)
echo "BIN  sha256=$BIN_SHA ($BIN)"
echo "GW   sha256=$GW_SHA ($GW_BIN)"
echo "DESK sha256=$DESK_SHA ($DESK_BIN)"
echo "SO   sha256=$SO_SHA ($SO)"

# --- SBOM CycloneDX (fail-closed) ---
echo "-- [2] SBOM (cargo cyclonedx) --"
cargo cyclonedx --format json --describe binaries
mapfile -t SBOMS < <(find crates -name '*.cdx.json' | sort)
if [ "${#SBOMS[@]}" -eq 0 ]; then
    echo "FATAL: sin SBOM .cdx.json"
    exit 5
fi
for f in "${SBOMS[@]}"; do
    echo "SBOM $f sha256=$(sha256sum "$f" | cut -d' ' -f1)"
done

# --- firma cosign ---
if [ "$KEYLESS_MODE" = 1 ]; then
    echo "-- [3] firma Sigstore OIDC keyless (--bundle, Rekor público) --"
    for art in "$BIN" "$GW_BIN" "$DESK_BIN" "$SO" "${SBOMS[@]}"; do
        "$COSIGN" sign-blob --yes --bundle "${art}.sigstore.json" "$art"
    done
else
    echo "-- [3] firma cosign v2.4.1 ad-hoc (NO identidad de producción; ver .github/workflows/release.yml) --"
    umask 077
    TMPKEY=$(mktemp -d)
    ( cd "$TMPKEY" && "$COSIGN" generate-key-pair >/dev/null 2>&1 )
    SIG=$TMPKEY/moev.sig
    "$COSIGN" sign-blob --key "$TMPKEY/cosign.key" --tlog-upload=false \
        --output-signature "$SIG" --output-certificate "$TMPKEY/cosign.pub.crt" "$BIN" >/dev/null
    VERIFY_OUT=$(mktemp)
    if "$COSIGN" verify-blob --key "$TMPKEY/cosign.pub" --signature "$SIG" \
        --insecure-ignore-tlog "$BIN" > "$VERIFY_OUT" 2>&1 \
       && grep -F -q 'Verified OK' "$VERIFY_OUT"; then
        echo "VERIFY: Verified OK (blob $BIN sha256=$BIN_SHA)"
    else
        cat "$VERIFY_OUT"
        echo "FATAL: verificación cosign falló"
        exit 6
    fi
fi

echo "-- R3 RUN COMPLETE --"
echo "RESUMEN BIN=$BIN_SHA SO=$SO_SHA"
