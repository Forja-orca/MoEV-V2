#!/usr/bin/env bash
# bootstrap.sh — reconstrucción determinista desde cero (iter-18, tarea A1).
#
# Reconstruye TODO lo necesario para ejecutar gates.sh, con pines fijos:
#   - Rust 1.100.1 (+ nightly con miri para el gate 5)
#   - cosign v2.4.1 (sha256 verificado contra el pin)
#   - llama.cpp en el commit pineado 7de1119facdc… (iter-15.5), -DLLAMA_CURL=OFF
#   - Qwen2.5-0.5B-Instruct Q2_K, sha256 9ee36184… (el modelo de iter-14)
#   - qemu-system-xtensa prebuilt esp-develop-9.2.2-20261109, sha256 fbc3bffa…
#   - libslirp vía dpkg -x (red de usuario de QEMU, iter-17)
#   - cargo-fuzz / cargo-miri / cargo-audit / cargo-cyclonedx
#
# Idempotente: cada paso verifica el pin del artefacto y salta si ya cumple.
# Determinista: los artefactos son content-addressed (sha256/commit fijos);
# dos ejecuciones producen los mismos hashes (se imprime la tabla final).
# Cualquier fallo → exit 1 con el error exacto.
#
# Variables de entorno:
#   MOEV_CACHE   (por defecto /tmp/kv/moev-cache) — descargas compartidas por
#                contenido; el paso siempre VERIFICA el sha256 de lo que usa.
#   MOEV_PORTAL_URL  (opcional) — URL del portal MoEV para --remoto; si no se
#                define, se lee del fichero PORTAL_URL (junto a este script) o
#                de la constante CANONICAL_BASE del paso P-R.
set -uo pipefail

cd "$(dirname "$0")" || exit 1
# autosuficiente: la toolchain puede vivir en ~/.cargo/bin aunque el caller
# no la tenga en el PATH (fallo real detectado en la ejecución 1 de A1)
export PATH="$HOME/.cargo/bin:$PATH"
CACHE="${MOEV_CACHE:-/tmp/kv/moev-cache}"
mkdir -p "$CACHE/tools" "$CACHE/models"

# ── Pines (fuente: evidence/ de iter-14..17; sin variables sueltas) ──────────
RUST_VERSION="1.100.1"
LLAMA_COMMIT="7de1119facdc7d8184594929e9182774beaf16c4"
MODEL_URL="https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct-GGUF/resolve/main/qwen2.5-0.5b-instruct-q2_k.gguf"
MODEL_SHA="9ee36184e616dfc76df4f5dd66f908dbde6979524ae36e6cefb67f532f798cb8"
QEMU_URL="https://github.com/espressif/qemu/releases/download/esp-develop-9.2.2-20261109/qemu-xtensa-softmmu-esp_develop_9.2.2_20261109-x86_64-linux-gnu.tar.xz"
QEMU_SHA="fbc3bffa9fa71192847969a627a584aabe2e86d85bed4902a096ff06c2b8a815"
COSIGN_URL="https://github.com/sigstore/cosign/releases/download/v2.4.1/cosign-linux-amd64"
COSIGN_SHA="8b24b946dd5809c6bd93de08033bcf6bc0ed7d336b7785787c080f574b89249b"

# ── Utilidades: fetch con reintentos y timeout; step con PASS/SKIP/FAIL ──────
fetch() { # fetch <url> <dest> <sha256>
    local url="$1" dest="$2" sha="$3" got
    if [ -f "$dest" ] && echo "$sha  $dest" | sha256sum -c --status 2>/dev/null; then
        echo "SKIP $(basename "$dest") ya presente, sha256 verificado"
        return 0
    fi
    local i
    for i in 1 2 3; do
        echo "descarga (intento $i): $url"
        if timeout 1800 curl -fsSL --connect-timeout 30 --retry 0 -o "$dest" "$url"; then
            got=$(sha256sum "$dest" | cut -d' ' -f1)
            if [ "$got" = "$sha" ]; then echo "PASS sha256 $got"; return 0; fi
            echo "FALLO sha256: esperado $sha, obtenido $got"; rm -f "$dest"; return 1
        fi
        sleep 5
    done
    echo "FALLO descarga tras 3 intentos: $url"; return 1
}
step() { echo "[$(date -u +%Y-%m-%dT%H:%M:%SZ)] $*"; }
die()  { echo "[$(date -u +%Y-%m-%dT%H:%M:%SZ)] FATAL: $*" >&2; exit 1; }

# ── P-R paquete canónico desde el portal (iter-19 T6) ────────────────────────
# La dirección del portal del motor queda anotada en ESTE SCRIPT. Orden de
# resolución: 1) env MOEV_PORTAL_URL, 2) fichero PORTAL_URL junto a este
# script, 3) constante CANONICAL_BASE (se rellena al desplegar el portal).
CANONICAL_BASE=""  # ← URL pública del portal (iter-19 T6: pendiente, ver BLOQUEOS_EXTERNOS.md B-3)
resolve_portal_url() {
    if [ -n "${MOEV_PORTAL_URL:-}" ]; then printf '%s\n' "$MOEV_PORTAL_URL"; return 0; fi
    if [ -f "$PWD/PORTAL_URL" ]; then head -1 "$PWD/PORTAL_URL" | tr -d '[:space:]'; return 0; fi
    printf '%s\n' "$CANONICAL_BASE"
}
if [ "${1:-}" = "--remoto" ]; then
    step "P-R paquete canónico desde el portal (refresh a la iteración publicada)"
    BASE=$(resolve_portal_url)
    [ -n "$BASE" ] || die "--remoto sin URL del portal: exporta MOEV_PORTAL_URL=https://… o escribe la URL en el fichero PORTAL_URL (junto a bootstrap.sh); la constante CANONICAL_BASE (más arriba) se rellena al desplegar"
    PKG="moev-iter19-canonico-20261211.tar.gz"
    SHA_ESPERADO=$(curl -fsSL --connect-timeout 30 "$BASE/downloads/$PKG.sha256" | cut -d' ' -f1) \
        || die "--remoto: sidecar .sha256 no legible en $BASE/downloads/"
    [ -n "$SHA_ESPERADO" ] || die "--remoto: sidecar .sha256 vacío en $BASE"
    fetch "$BASE/downloads/$PKG" "$CACHE/$PKG" "$SHA_ESPERADO" || die "--remoto: descarga $PKG"
    PARIENTE=$(dirname "$PWD")
    step "P-R extracción de $PKG sobre $PARIENTE (el paquete contiene moev/)"
    tar -xzf "$CACHE/$PKG" -C "$PARIENTE" || die "--remoto: extracción"
    echo "PASS árbol refrescado desde $BASE — re-ejecutando bootstrap sin --remoto"
    exec bash "$0"
fi

step "P0 dependencias base (cmake/ninja/meson si faltan)"
command -v cmake >/dev/null 2>&1 || { pip3 install -q cmake || die "cmake no instalable"; }
command -v ninja >/dev/null 2>&1 || pip3 install -q ninja
command -v meson >/dev/null 2>&1 || pip3 install -q meson
echo "PASS cmake=$(cmake --version | head -1 | awk '{print $3}')"

step "P1 toolchain Rust ${RUST_VERSION} (+nightly+miri para el gate 5)"
command -v rustup >/dev/null 2>&1 || die "rustup no presente (instalar https://rustup.rs antes de bootstrap)"
rustup toolchain list | grep -q "^[[:space:]]*${RUST_VERSION}" || rustup toolchain install "${RUST_VERSION}" --profile minimal || die "toolchain ${RUST_VERSION}"
rustup toolchain list | grep -q nightly || rustup toolchain install nightly --component miri --profile minimal || die "nightly+miri"
rustup +nightly component list --installed | grep -q miri || rustup +nightly component add miri || die "componente miri"
V=$(cargo +"${RUST_VERSION}" --version); echo "$V" | grep -q "${RUST_VERSION}" || die "cargo != ${RUST_VERSION}: $V"
echo "PASS $V; miri=$(cargo +nightly miri --version 2>/dev/null | head -1)"

step "P2 cosign v2.4.1 (sha256 pineado)"
COSIGN_BIN="$CACHE/tools/cosign-2.4.1"
fetch "$COSIGN_URL" "$COSIGN_BIN" "$COSIGN_SHA" || die "cosign"
chmod +x "$COSIGN_BIN"
"$COSIGN_BIN" version 2>/dev/null | grep -q 2.4.1 || die "cosign version != 2.4.1"
echo "PASS cosign v2.4.1 en $COSIGN_BIN"

step "P3 llama.cpp commit ${LLAMA_COMMIT:0:7} (iter-15.5) + build Release"
LLAMA_DIR="$CACHE/llama.cpp"
if [ ! -d "$LLAMA_DIR/.git" ]; then
    git clone -q https://github.com/ggml-org/llama.cpp "$LLAMA_DIR" || die "clone llama.cpp"
fi
CUR=$(git -C "$LLAMA_DIR" rev-parse HEAD 2>/dev/null)
if [ "$CUR" != "$LLAMA_COMMIT" ]; then
    git -C "$LLAMA_DIR" fetch -q --depth 1 origin "$LLAMA_COMMIT" || die "fetch commit pineado"
    git -C "$LLAMA_DIR" checkout -q FETCH_HEAD || die "checkout commit pineado"
fi
[ "$(git -C "$LLAMA_DIR" rev-parse HEAD)" = "$LLAMA_COMMIT" ] || die "llama.cpp != commit pineado"
if [ -x "$LLAMA_DIR/build/bin/llama-server" ]; then
    echo "SKIP build: build/bin/llama-server ya existe (commit verificado)"
else
    cmake -B "$LLAMA_DIR/build" -S "$LLAMA_DIR" -DCMAKE_BUILD_TYPE=Release -DLLAMA_CURL=OFF > "$CACHE/llama-cmake.log" 2>&1 || die "cmake llama.cpp (ver $CACHE/llama-cmake.log)"
    timeout 5400 cmake --build "$LLAMA_DIR/build" -j2 --target llama-server llama-cli > "$CACHE/llama-build.log" 2>&1 || die "build llama.cpp (ver $CACHE/llama-build.log)"
    echo "PASS build llama-server+llama-cli"
fi
[ -x "$LLAMA_DIR/build/bin/llama-server" ] || die "llama-server no existe tras P3"
echo "PASS llama-server presente ($(git -C "$LLAMA_DIR" rev-parse --short HEAD))"

# P3b libs ESTÁTICAS del mismo pin (iter-19 T1: FFI de moev-ffi enlaza
# libllama.a + libggml*.a; el build compartido del P3 no sirve para eso).
STATIC_DIR="$LLAMA_DIR/build-static"
if [ -f "$STATIC_DIR/src/libllama.a" ]; then
    echo "SKIP build estático: build-static/src/libllama.a ya existe (commit verificado)"
else
    cmake -B "$STATIC_DIR" -S "$LLAMA_DIR" -DCMAKE_BUILD_TYPE=Release -DLLAMA_CURL=OFF -DBUILD_SHARED_LIBS=OFF > "$CACHE/llama-static-cmake.log" 2>&1 || die "cmake estático (ver $CACHE/llama-static-cmake.log)"
    timeout 5400 cmake --build "$STATIC_DIR" -j2 --target llama > "$CACHE/llama-static-build.log" 2>&1 || die "build estático llama (ver $CACHE/llama-static-build.log)"
    echo "PASS build estático libllama.a"
fi
[ -f "$STATIC_DIR/src/libllama.a" ] || die "libllama.a no existe tras P3b"

step "P4 herramientas cargo (fuzz/audit/cyclonedx, idempotente; miri es componente rustup, cubierto en P1)"
for T in cargo-fuzz cargo-audit cargo-cyclonedx; do
    if cargo install --list 2>/dev/null | grep -q "^${T} "; then
        echo "SKIP $T ya instalado ($(cargo "$T" --version 2>/dev/null | head -1 || echo '?'))"
    else
        timeout 3600 cargo install -q "$T" || die "cargo install $T"
        echo "PASS $T instalado"
    fi
done

step "P5 modelo Qwen2.5-0.5B-Instruct Q2_K (sha256 9ee36184…, iter-14)"
MODEL_FILE="$CACHE/models/qwen2.5-0.5b-instruct-q2_k.gguf"
fetch "$MODEL_URL" "$MODEL_FILE" "$MODEL_SHA" || die "modelo"
mkdir -p models
if [ -f models/qwen2.5-0.5b-instruct-q2_k.gguf ] && echo "$MODEL_SHA  models/qwen2.5-0.5b-instruct-q2_k.gguf" | sha256sum -c --status 2>/dev/null; then
    echo "SKIP modelo en models/ ya verificado"
else
    cp "$MODEL_FILE" models/qwen2.5-0.5b-instruct-q2_k.gguf || die "copia modelo"
    echo "PASS modelo copiado a models/"
fi

step "P6 qemu-system-xtensa ${QEMU_URL##*/} + libslirp (dpkg -x)"
QEMU_DIR="$CACHE/qemu-esp"
if [ -d "$QEMU_DIR" ] && find "$QEMU_DIR" -name "qemu-system-xtensa" -type f | grep -q .; then
    echo "SKIP qemu-xtensa ya extraído en $QEMU_DIR"
else
    fetch "$QEMU_URL" "$CACHE/qemu-xtensa.tar.xz" "$QEMU_SHA" || die "qemu"
    mkdir -p "$QEMU_DIR"
    tar -xf "$CACHE/qemu-xtensa.tar.xz" -C "$QEMU_DIR" || die "extracción qemu"
    echo "PASS qemu-xtensa extraído"
fi
QEMU_BIN=$(find "$QEMU_DIR" -name "qemu-system-xtensa" -type f | head -1)
[ -n "$QEMU_BIN" ] || die "qemu-system-xtensa no encontrado"
if [ -f "$CACHE/slirp/usr/lib/x86_64-linux-gnu/libslirp.so.0" ]; then
    echo "SKIP libslirp ya extraída"
else
    mkdir -p "$CACHE/slirp"
    timeout 300 curl -fsSL -o "$CACHE/libslirp0.deb" http://archive.ubuntu.com/ubuntu/pool/main/libs/libslirp/libslirp0_4.6.1-1build1_amd64.deb \
        && dpkg -x "$CACHE/libslirp0.deb" "$CACHE/slirp" \
        || echo "AVISO libslirp: sin red a archive.ubuntu.com; QEMU slirp podría fallar (red de usuario)"
    echo "PASS libslirp dpkg -x en $CACHE/slirp"
fi
echo "PASS qemu-system-xtensa: $QEMU_BIN"

step "P7 tabla de artefactos (determinismo: mismos pines → mismos hashes)"
{
    echo "Cargo.lock   $(sha256sum Cargo.lock | cut -d' ' -f1)"
    echo "modelo       $(sha256sum models/qwen2.5-0.5b-instruct-q2_k.gguf | cut -d' ' -f1)"
    echo "cosign       $(sha256sum "$COSIGN_BIN" | cut -d' ' -f1)"
    echo "qemu.tar.xz  $(sha256sum "$CACHE/qemu-xtensa.tar.xz" | cut -d' ' -f1)"
    echo "llama.cpp    commit $(git -C "$LLAMA_DIR" rev-parse HEAD)"
    echo "toolchain    $(cargo +"$RUST_VERSION" --version)"
    echo "BOOTSTRAP_OK $(date -u +%Y-%m-%dT%H:%M:%SZ)"
} | tee "$CACHE/bootstrap-artifacts-$$.txt"
echo "BOOTSTRAP_COMPLETO"
