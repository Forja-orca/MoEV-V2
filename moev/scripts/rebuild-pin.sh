#!/usr/bin/env bash
# rebuild-pin.sh — iter-23 T4: reconstruir el pin del bootstrap (P3 + P3b) en
# /tmp/kv/moev-cache a partir del SOURCE persistente del pin 7de1119
# (.work/b5-cross/llama.cpp-src), tras un reciclaje del sandbox que borró /tmp.
# Mismas flags del bootstrap original (Release, SIMD por defecto del pin).
set -u
SRC=/home/z/my-project/.work/b5-cross/llama.cpp-src
CACHE=/tmp/kv/moev-cache
mkdir -p "$CACHE"
LN="$CACHE/llama.cpp"

echo "== P3 llama.cpp $LN (source persistente, sin re-clonar) =="
mkdir -p "$LN"
# el source es un árbol SIN .git (recortado): copiamos el árbol de trabajo
cp -r "$SRC/." "$LN/"
if [ ! -x "$LN/build/bin/llama-server" ]; then
    cmake -B "$LN/build" -S "$LN" -DCMAKE_BUILD_TYPE=Release -DLLAMA_CURL=OFF \
        > "$CACHE/llama-cmake.log" 2>&1 || { tail -5 "$CACHE/llama-cmake.log"; exit 1; }
    timeout 5400 cmake --build "$LN/build" -j2 --target llama-server llama-cli \
        > "$CACHE/llama-build.log" 2>&1 || { tail -15 "$CACHE/llama-build.log"; exit 1; }
fi
[ -x "$LN/build/bin/llama-server" ] && [ -x "$LN/build/bin/llama-cli" ] || { echo "FATAL: falta llama-server/llama-cli"; exit 1; }
echo "PASS llama-server+llama-cli"
df -h / | awk 'NR==2{print "disco: "$4" libres"}'

echo "== P3b estático (FFI) =="
if [ ! -f "$LN/build-static/src/libllama.a" ]; then
    cmake -B "$LN/build-static" -S "$LN" -DCMAKE_BUILD_TYPE=Release -DLLAMA_CURL=OFF \
        -DBUILD_SHARED_LIBS=OFF -DCMAKE_POSITION_INDEPENDENT_CODE=ON \
        > "$CACHE/llama-static-cmake.log" 2>&1 || { tail -5 "$CACHE/llama-static-cmake.log"; exit 1; }
    timeout 5400 cmake --build "$LN/build-static" -j2 --target llama \
        > "$CACHE/llama-static-build.log" 2>&1 || { tail -15 "$CACHE/llama-static-build.log"; exit 1; }
fi
[ -f "$LN/build-static/src/libllama.a" ] || { echo "FATAL: falta libllama.a"; exit 1; }
echo "PASS libllama.a estático"
df -h / | awk 'NR==2{print "disco: "$4" libres"}'
echo "PIN_OK $(date -u +%Y-%m-%dT%H:%M:%SZ)"
