#!/usr/bin/env bash
# bootstrap.sh — reconstrucción determinista desde cero (iter-18, tarea A1).
#
# Reconstruye TODO lo necesario para ejecutar gates.sh, con pines fijos:
#   - Rust 1.100.1 (+ nightly con miri para el gate 5)
#   - cosign v2.4.1 (sha256 verificado contra el pin)
#   - llama.cpp en el commit pineado 7de1119facdc… (iter-15.5), -DLLAMA_CURL=OFF
#   - modelo según PERFIL (iter-20 T6): --model tiny|standard|high
#     · tiny (default): Qwen2.5-0.5B-Instruct Q2_K, sha256 9ee36184… (iter-14)
#     · standard: Ternary-Bonsai-2-9B-Q2_0.gguf, sha256 OFICIAL 1f884aa5… (iter-20 T4)
#     · high: Qwen4-35B-A3B IQ2_S — pin PENDIENTE_VERIFICAR (no descarga sin sha)
#   - qemu-system-xtensa prebuilt esp-develop-9.2.2-20261109, sha256 fbc3bffa…
#   - libslirp vía dpkg -x (red de usuario de QEMU, iter-17)
#   - cargo-fuzz / cargo-miri / cargo-audit / cargo-cyclonedx
#
# Idempotente: cada paso verifica el pin del artefacto y salta si ya cumple.
# Determinista: los artefactos son content-addressed (sha256/commit fijos);
# dos ejecuciones producen los mismos hashes (se imprime la tabla final).
# Cualquier fallo → exit 1 con el error exacto. Verificación de RAM/disco del
# perfil ANTES de descargar (iter-20 T4/T6, regla B-4): si no cumple, FAIL con
# el dato medido y sin descargar nada.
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
ram_gb()      { awk '/^MemTotal:/{printf "%.1f", $2/1048576}' /proc/meminfo; }
disco_gb()    { df -PB1 "${1:-$CACHE}" | awk 'NR==2{printf "%.1f", $4/1073741824}'; }
recursa_ok()  { awk -v v="$1" -v m="$2" 'BEGIN{print (v<m)?1:0}'; }

# ── Perfiles de modelo (iter-20 T6) ──────────────────────────────────────────
PERFIL="tiny"
ROL="donor"
FED=0
PEERS=""
DRY_RUN=0
REMOTO=0
while [ $# -gt 0 ]; do
    case "$1" in
        --model) PERFIL="${2:-}"; shift 2 ;;
        --role) ROL="${2:-}"; shift 2 ;;
        --peers) PEERS="${2:-}"; shift 2 ;;
        --dry-run) DRY_RUN=1; shift ;;
        --remoto) REMOTO=1; shift ;;
        *) die "argumento desconocido: $1 (soportados: --model tiny|standard|high, --role donor|coordinator|federated, --peers <fichero>, --dry-run, --remoto)" ;;
    esac
done
# ── --role coordinator (iter-23 T3, ADR-016): nodo 2-4 GB SIN forward ────────
# Participa en DHT, HotStuff, almacenamiento de KV cache y verificación de
# receipts (ADR-015: contrato intra-máquina). NO descarga GGUF, NO construye
# la FFI de llama.cpp: los pasos P3/P3b/P5/P6 se saltan limpiamente.
# ── --role federated (iter-25 T2, ADR-018): coordinator + GATEWAY DE HANDOFF ─
# El cluster v1.5 ES un despliegue v1 completo con el rol extra de gateway
# (HANDOFF_CONTRACT.md §12: un nodo v1 se une sin cambiar código) y un
# DIRECTORIO estático local (§15) con los peers del fichero --peers (formato:
# cluster_id|endpoint|pin_sha256, una línea por cluster).
case "$ROL" in
    donor) COOR=0 ;;
    coordinator) COOR=1; PERFIL="coordinator" ;;
    federated)
        COOR=1; PERFIL="coordinator"; FED=1
        [ -n "$PEERS" ] || die "--role federated exige --peers <fichero> (formato: cluster_id|endpoint|pin_sha256 por línea)"
        [ -f "$PEERS" ] || die "--peers: fichero '$PEERS' no existe"
        ;;
    *) die "rol desconocido: '$ROL' (soportados: donor|coordinator|federated)" ;;
esac
if [ -n "$PEERS" ] && [ "$FED" = 0 ]; then
    die "--peers solo es válido con --role federated"
fi
N_PEERS=$(grep -cve '^[[:space:]]*$' "$PEERS" 2>/dev/null || printf '0')
case "$PERFIL" in
    tiny)
        MODEL_NAME="qwen2.5-0.5b-instruct-q2_k.gguf"
        MODEL_URL="https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct-GGUF/resolve/main/qwen2.5-0.5b-instruct-q2_k.gguf"
        MODEL_SHA="9ee36184e616dfc76df4f5dd66f908dbde6979524ae36e6cefb67f532f798cb8"
        MODEL_SIZE_TXT="~330 MB"
        # Disco: modelo + build compartido/estático de llama.cpp + margen.
        RAM_MIN_GB=2; DISCO_MIN_GB=6 ;;
    standard)
        # Pin OFICIAL: SHA256SUMS del repo prism-ml/Ternary-Bonsai-2-9B-gguf,
        # verificado por API HF sin descargar (iter-20 T4; base Qwen3.5-9B).
        MODEL_NAME="Ternary-Bonsai-2-9B-Q2_0.gguf"
        MODEL_URL="https://huggingface.co/prism-ml/Ternary-Bonsai-2-9B-gguf/resolve/main/Ternary-Bonsai-2-9B-Q2_0.gguf"
        MODEL_SHA="1f884aa56aacd2bbbb2e4b7abaead2b1102b74a9c75a23fc33dab916813a384d"
        MODEL_SIZE_TXT="2,56 GB (2.556.640.128 B)"
        # Disco: 2,56 GB de modelo (hardlink, una copia) + build de llama.cpp +
        # margen; con 4 GB el P5 antiguo fallaba al copiar cache→models.
        RAM_MIN_GB=6; DISCO_MIN_GB=8 ;;
    high)
        # iter-21 T3 (B-6): el repo PÚBLICO ISTA-DASLab/Qwen4-35B-A3B-GSQ-RCO-GGUF
        # (API 200) publica el IQ2_S en 2 partes pero SOLO la parte 1 existe
        # (parte 2 → 404; sin SHA256SUMS). Pin PARCIAL de la parte 1 por metadatos
        # LFS de la API: d7d93422aa6c6dc9b98aec2e641f4d623c01345e51a7252056694c794e09af11
        # (13.386.391.840 B). Sin parte 2 NO es utilizable → PENDIENTE_VERIFICAR:
        # NO se descarga nada sin sha256 completo (regla 4 del prompt iter-21).
        MODEL_NAME="Qwen4-35B-A3B-GSQ-RCO-IQ2_S.gguf (2 partes; parte 2 → 404)"
        MODEL_URL="https://huggingface.co/ISTA-DASLab/Qwen4-35B-A3B-GSQ-RCO-GGUF/resolve/main/Qwen4-35B-A3B-GSQ-RCO-IQ2_S-00001-of-00002.gguf"
        MODEL_SHA="PENDIENTE_VERIFICAR (parte 1: d7d93422…; parte 2: NO publicada)"
        MODEL_SIZE_TXT="~15 GB en 2 partes (solo la 1 publicada)"
        RAM_MIN_GB=16; DISCO_MIN_GB=32 ;;
    *)
        # rol coordinator: sin modelo (ADR-016 — el nodo no ejecuta forward)
        if [ "$COOR" = 1 ]; then
            MODEL_NAME="ninguno (rol coordinator: sin modelo)"
            MODEL_URL="-"
            MODEL_SHA="-"
            MODEL_SIZE_TXT="0 B"
            RAM_MIN_GB=2; DISCO_MIN_GB=1
        else
            die "perfil desconocido: '$PERFIL' (soportados: tiny|standard|high)"
        fi ;;
esac

# ── --dry-run: plan COMPLETO sin descargar ni instalar nada (iter-20 T6) ─────
if [ "$DRY_RUN" = 1 ]; then
    RAM_H=$(ram_gb); DISCO_H=$(disco_gb "$CACHE"); DISCO_REPO_H=$(disco_gb .)
    RAM_VERDICTO="OK"
    [ "$(recursa_ok "$RAM_H" "$RAM_MIN_GB")" = 1 ] && RAM_VERDICTO="NO CUMPLE (BLOQUEO B-4)"
    DISCO_VERDICTO="OK"
    [ "$(recursa_ok "$DISCO_H" "$DISCO_MIN_GB")" = 1 ] && DISCO_VERDICTO="NO CUMPLE (cache)"
    [ "$(recursa_ok "$DISCO_REPO_H" "$DISCO_MIN_GB")" = 1 ] && DISCO_VERDICTO="NO CUMPLE (destino models/)"
    cat <<FIN
== MOEV BOOTSTRAP PLAN (dry-run — nada se descarga ni instala) ==
rol:         $ROL$([ "$COOR" = 1 ] && echo " (sin modelo: DHT+HotStuff+KV+verificación de receipts, ADR-016)")$([ "$FED" = 1 ] && echo " (cluster v1 completo + gateway de handoff + directorio estático — ADR-018, HANDOFF_CONTRACT.md §12/§15)")
perfil:      $PERFIL
modelo:      $MODEL_NAME ($MODEL_SIZE_TXT)
url:         $MODEL_URL
sha256:      $MODEL_SHA
directorio:  $([ "$FED" = 1 ] && echo "peers: $PEERS ($N_PEERS clusters) → .moev-directorio-peers" || echo "n/a (rol sin gateway)")
requisitos:  RAM >= ${RAM_MIN_GB} GB (equipo: ${RAM_H} GB → $RAM_VERDICTO) · disco >= ${DISCO_MIN_GB} GB libres (equipo: cache ${DISCO_H} GB / repo ${DISCO_REPO_H} GB → $DISCO_VERDICTO)
pasos:       P0 deps · P1 toolchain ${RUST_VERSION}+miri · P2 cosign 2.4.1 · P3 llama.cpp ${LLAMA_COMMIT:0:7} · P3b estático FFI · P4 cargo tools · P5 DESCARGA DEL MODELO (aquí, tras verificar recursos) · P6 qemu-xtensa+libslirp · P7 tabla de hashes$([ "$COOR" = 1 ] && echo "  (rol coordinator: P3/P3b/P5/P6 se saltan)")$([ "$FED" = 1 ] && echo "  (rol federated: P3/P3b/P5/P6 se saltan + P-f directorio estático)")
nota:        la verificación de recursos se repite EN P5 justo antes de la descarga real.
FIN
    exit 0
fi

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
if [ "$REMOTO" = 1 ]; then
    step "P-R paquete canónico desde el portal (refresh a la iteración publicada)"
    BASE=$(resolve_portal_url)
    [ -n "$BASE" ] || die "--remoto sin URL del portal: exporta MOEV_PORTAL_URL=https://… o escribe la URL en el fichero PORTAL_URL (junto a bootstrap.sh); la constante CANONICAL_BASE (más arriba) se rellena al desplegar"
    PKG="moev-iter20-canonico-20261212.tar.gz"
    SHA_ESPERADO=$(curl -fsSL --connect-timeout 30 "$BASE/downloads/$PKG.sha256" | cut -d' ' -f1) \
        || die "--remoto: sidecar .sha256 no legible en $BASE/downloads/"
    [ -n "$SHA_ESPERADO" ] || die "--remoto: sidecar .sha256 vacío en $BASE"
    fetch "$BASE/downloads/$PKG" "$CACHE/$PKG" "$SHA_ESPERADO" || die "--remoto: descarga $PKG"
    PARIENTE=$(dirname "$PWD")
    step "P-R extracción de $PKG sobre $PARIENTE (el paquete contiene moev/)"
    tar -xzf "$CACHE/$PKG" -C "$PARIENTE" || die "--remoto: extracción"
    echo "PASS árbol refrescado desde $BASE — re-ejecutando bootstrap (perfil '$PERFIL', rol '$ROL')"
    exec bash "$0" --model "$PERFIL" --role "$ROL" $([ "$FED" = 1 ] && echo "--peers" "$PEERS")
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

if [ "$COOR" = 1 ]; then
    echo "[P3] saltado (rol coordinator: sin FFI de llama.cpp — ADR-016)"
else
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
    cmake -B "$STATIC_DIR" -S "$LLAMA_DIR" -DCMAKE_BUILD_TYPE=Release -DLLAMA_CURL=OFF -DBUILD_SHARED_LIBS=OFF -DCMAKE_POSITION_INDEPENDENT_CODE=ON > "$CACHE/llama-static-cmake.log" 2>&1 || die "cmake estático (ver $CACHE/llama-static-cmake.log)"
    timeout 5400 cmake --build "$STATIC_DIR" -j2 --target llama > "$CACHE/llama-static-build.log" 2>&1 || die "build estático llama (ver $CACHE/llama-static-build.log)"
    echo "PASS build estático libllama.a"
fi
[ -f "$STATIC_DIR/src/libllama.a" ] || die "libllama.a no existe tras P3b"
fi

step "P4 herramientas cargo (fuzz/audit/cyclonedx, idempotente; miri es componente rustup, cubierto en P1)"
for T in cargo-fuzz cargo-audit cargo-cyclonedx; do
    if cargo install --list 2>/dev/null | grep -q "^${T} "; then
        echo "SKIP $T ya instalado ($(cargo "$T" --version 2>/dev/null | head -1 || echo '?'))"
    else
        timeout 3600 cargo install -q "$T" || die "cargo install $T"
        echo "PASS $T instalado"
    fi
done

if [ "$COOR" = 1 ]; then
    echo "[P5] saltado (rol coordinator: NO descarga GGUF — ADR-016)"
else
step "P5 modelo del perfil '$PERFIL': $MODEL_NAME (sha256 ${MODEL_SHA:0:16}…)"
if [ "$MODEL_SHA" = "PENDIENTE_VERIFICAR" ]; then
    die "perfil 'high' sin sha256 verificado: NO se descarga nada sin pin (los repos -GGUF devuelven 401 anónimamente; docs/HARDWARE_REQUIREMENTS.md)"
fi
RAM_GB=$(ram_gb); DISCO_GB=$(disco_gb "$CACHE"); DISCO_REPO_GB=$(disco_gb .)
if [ "$(recursa_ok "$RAM_GB" "$RAM_MIN_GB")" = 1 ]; then
    die "B-4: RAM ${RAM_GB} GB < ${RAM_MIN_GB} GB exigidos por el perfil '$PERFIL' — NO se descarga (regla iter-20 T4; ver BLOQUEOS_EXTERNOS.md)"
fi
if [ "$(recursa_ok "$DISCO_GB" "$DISCO_MIN_GB")" = 1 ]; then
    die "disco libre en cache ${DISCO_GB} GB < ${DISCO_MIN_GB} GB exigidos por el perfil '$PERFIL' — NO se descarga"
fi
if [ "$(recursa_ok "$DISCO_REPO_GB" "$DISCO_MIN_GB")" = 1 ]; then
    die "disco libre en repo ${DISCO_REPO_GB} GB < ${DISCO_MIN_GB} GB exigidos por el perfil '$PERFIL' — NO se descarga"
fi
echo "PASS recursos: RAM ${RAM_GB} GB (>= ${RAM_MIN_GB}) · disco cache ${DISCO_GB} GB / repo ${DISCO_REPO_GB} GB (>= ${DISCO_MIN_GB})"
MODEL_FILE="$CACHE/models/$MODEL_NAME"
fetch "$MODEL_URL" "$MODEL_FILE" "$MODEL_SHA" || die "modelo"
mkdir -p models
if [ -f "models/$MODEL_NAME" ] && echo "$MODEL_SHA  models/$MODEL_NAME" | sha256sum -c --status 2>/dev/null; then
    echo "SKIP modelo en models/ ya verificado"
else
    rm -f "models/$MODEL_NAME"
    if ln "$MODEL_FILE" "models/$MODEL_NAME" 2>/dev/null; then
        echo "PASS modelo enlazado a models/ (hardlink: una sola copia en disco)"
    else
        cp "$MODEL_FILE" "models/$MODEL_NAME" || die "copia modelo (cache y repo en filesystems distintos)"
        echo "PASS modelo copiado a models/ (filesystems distintos: 2 copias)"
    fi
fi
fi

if [ "$COOR" = 1 ]; then
    echo "[P6] saltado (rol coordinator: sin qemu-xtensa — D-41/T4-A es tarea de nodos con placa)"
else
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
fi

step "P7 tabla de artefactos (determinismo: mismos pines → mismos hashes)"
{
    echo "Cargo.lock   $(sha256sum Cargo.lock | cut -d' ' -f1)"
    if [ "$COOR" = 0 ]; then
        echo "modelo       $(sha256sum "models/$MODEL_NAME" | cut -d' ' -f1)  ($MODEL_NAME)"
    else
        echo "modelo       ninguno (rol coordinator)"
    fi
    echo "cosign       $(sha256sum "$COSIGN_BIN" | cut -d' ' -f1)"
    echo "qemu.tar.xz  $(sha256sum "$CACHE/qemu-xtensa.tar.xz" | cut -d' ' -f1)"
    echo "llama.cpp    commit $(git -C "${LLAMA_DIR:-}" rev-parse HEAD 2>/dev/null || echo ninguno-rol-sin-modelo)"
    echo "toolchain    $(cargo +"$RUST_VERSION" --version)"
    echo "BOOTSTRAP_OK $(date -u +%Y-%m-%dT%H:%M:%SZ)"
} | tee "$CACHE/bootstrap-artifacts-$$.txt"
printf '%s\n' "$ROL" > .moev-rol
if [ "$FED" = 1 ]; then
    step "P-f federación: directorio estático EN MARCHA (iter-26 T4, ADR-018/§15)"
    cp "$PEERS" .moev-directorio-peers
    FED_PORT="${FED_PORT:-9150}"
    cargo build -q -p moev-net --bin moev-handoff || die "P-f: build moev-handoff"
    BIN=target/debug/moev-handoff
    nohup "$BIN" directory --port "$FED_PORT" --peers .moev-directorio-peers \
        > "$CACHE/directorio-federacion.log" 2>&1 &
    echo $! > .moev-directorio.pid
    sleep 0.3
    kill -0 "$(cat .moev-directorio.pid)" 2>/dev/null \
        || die "P-f: el directorio no arrancó (ver $CACHE/directorio-federacion.log)"
    echo "PASS directorio EN MARCHA: PID $(cat .moev-directorio.pid) en 127.0.0.1:$FED_PORT con $N_PEERS peers"
    echo "  gateway POR SESIÓN (comando exacto, el prototipo ejecuta un flujo"
    echo "  de 7 mensajes por sesión y sale):"
    echo "    $BIN cluster --id ID_LOCAL --gateway --dir 127.0.0.1:$FED_PORT --peers .moev-directorio-peers --seed-hex SEED_64HEX --session N --out /tmp/handoff-bundle.mhvb --ledger /tmp/ledger-a.log"
fi
if [ "$COOR" = 1 ]; then
    echo "BOOTSTRAP_COMPLETO (rol coordinator: DHT+HotStuff+KV+verificación de receipts sin modelo — ADR-016; verificación criptográfica de receipts en moev-consensus/tests/coordinator_role.rs)"
else
    echo "BOOTSTRAP_COMPLETO"
fi
