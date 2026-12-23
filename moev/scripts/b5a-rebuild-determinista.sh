#!/usr/bin/env bash
# b5a-rebuild-determinista.sh — B-5(a) iter-23 T1: ¿kernels deterministas
# cierran la portabilidad FFI? Rebuild de llama.cpp 7de1119 en x86_64 y
# aarch64 con GGML_NATIVE=OFF (sin FindSIMD → sin AVX/NEON), switches SIMD
# OFF explícitos, OpenMP OFF y -ffp-contract=off -fno-fast-math; luego
# qwen_en_comite en ambas arqs y comparación de CROSS_DIGEST.
# Receta ejecutable de nuevo por el próximo operador sin editar nada.
set -uo pipefail
B5=/home/z/my-project/.work/b5-cross
SRC="$B5/llama.cpp-src"
SYS="$B5/sysroot"
QROOT="$B5/qemu-root"
MOEV=/home/z/my-project/download/moev
export PATH="$SYS/usr/bin:$PATH"
export LD_LIBRARY_PATH="$SYS/usr/lib/x86_64-linux-gnu:$SYS/usr/lib/aarch64-linux-gnu"

DET_C="-ffp-contract=off -fno-fast-math"
DET_SW="-DGGML_NATIVE=OFF -DGGML_OPENMP=OFF -DBUILD_SHARED_LIBS=OFF \
 -DCMAKE_POSITION_INDEPENDENT_CODE=ON -DGGML_AVX=OFF -DGGML_AVX2=OFF \
 -DGGML_AVX512=OFF -DGGML_FMA=OFF -DGGML_F16C=OFF -DGGML_SSE42=OFF \
 -DGGML_BMI2=OFF -DGGML_AVX_VNNI=OFF -DGGML_CPU_AARCH64=OFF"

echo "== [1] rebuild x86_64 determinista (nativo, sin SIMD) =="
cmake -B "$B5/llama-x86-det" -S "$SRC" -DCMAKE_BUILD_TYPE=Release -DLLAMA_CURL=OFF \
  $DET_SW -DCMAKE_C_FLAGS="$DET_C" -DCMAKE_CXX_FLAGS="$DET_C" \
  > "$B5/cmake-x86-det.log" 2>&1 || { tail -5 "$B5/cmake-x86-det.log"; exit 1; }
cmake --build "$B5/llama-x86-det" -j2 --target llama > "$B5/build-x86-det.log" 2>&1 \
  || { tail -15 "$B5/build-x86-det.log"; exit 1; }
[ -f "$B5/llama-x86-det/src/libllama.a" ] || { echo "FATAL: falta libllama.a x86"; exit 1; }
echo "x86_64 determinista OK: $(du -h "$B5/llama-x86-det/src/libllama.a" | cut -f1)"
df -h / | awk 'NR==2{print "disco: "$4" libres"}'

echo "== [2] rebuild aarch64 determinista (cross, sin SIMD) =="
cmake -B "$B5/llama-a64-det" -S "$SRC" -DCMAKE_BUILD_TYPE=Release -DLLAMA_CURL=OFF \
  $DET_SW -DCMAKE_C_FLAGS="$DET_C" -DCMAKE_CXX_FLAGS="$DET_C" \
  -DCMAKE_SYSTEM_NAME=Linux -DCMAKE_SYSTEM_PROCESSOR=aarch64 \
  -DCMAKE_C_COMPILER="$SYS/usr/bin/aarch64-linux-gnu-gcc-14" \
  -DCMAKE_CXX_COMPILER="$SYS/usr/bin/aarch64-linux-gnu-g++-14" \
  -DCMAKE_SYSROOT="$SYS/usr/aarch64-linux-gnu" \
  > "$B5/cmake-a64-det.log" 2>&1 || { tail -5 "$B5/cmake-a64-det.log"; exit 1; }
cmake --build "$B5/llama-a64-det" -j2 --target llama > "$B5/build-a64-det.log" 2>&1 \
  || { tail -15 "$B5/build-a64-det.log"; exit 1; }
[ -f "$B5/llama-a64-det/src/libllama.a" ] || { echo "FATAL: falta libllama.a aarch64"; exit 1; }
echo "aarch64 determinista OK: $(du -h "$B5/llama-a64-det/src/libllama.a" | cut -f1)"
df -h / | awk 'NR==2{print "disco: "$4" libres"}'

cd "$MOEV" || exit 1
echo "== [3] test FFI x86_64 (libllama determinista) =="
export MOEV_LLAMA_BUILD="$B5/llama-x86-det"
/home/z/.cargo/bin/cargo test --locked -p moev-ffi --release --features llama \
  --test qwen_en_comite -- --nocapture > "$B5/x86-det-run.log" 2>&1 \
  || { tail -10 "$B5/x86-det-run.log"; exit 1; }
grep -E "CROSS_DIGEST|BIT_A_BIT_PASS" "$B5/x86-det-run.log" | head -3

echo "== [4] test FFI aarch64 bajo QEMU (libllama determinista) =="
export MOEV_LLAMA_BUILD="$B5/llama-a64-det"
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER="$SYS/usr/bin/aarch64-linux-gnu-gcc-14"
export RUSTFLAGS="-C link-arg=--sysroot=$SYS/usr/aarch64-linux-gnu"
/home/z/.cargo/bin/cargo test --locked -p moev-ffi --release --target aarch64-unknown-linux-gnu \
  --features llama --test qwen_en_comite --no-run > "$B5/cargo-a64-det.log" 2>&1 \
  || { tail -10 "$B5/cargo-a64-det.log"; exit 1; }
A64_BIN=$(find target/aarch64-unknown-linux-gnu/release -name "qwen_en_comite-*" -type f | head -1)
"$SYS/usr/bin/qemu-aarch64" -L "$QROOT" "$A64_BIN" --test-threads=1 --nocapture \
  > "$B5/a64-det-run.log" 2>&1 \
  || { tail -10 "$B5/a64-det-run.log"; exit 1; }
grep -E "CROSS_DIGEST|BIT_A_BIT_PASS" "$B5/a64-det-run.log" | head -3

echo "== [5] comparación CROSS_DIGEST =="
grep -o "digest=[0-9a-f]*" "$B5/x86-det-run.log" | cut -d= -f2 | head -1 > "$B5/dig-x86-det.txt"
grep -o "digest=[0-9a-f]*" "$B5/a64-det-run.log" | cut -d= -f2 | head -1 > "$B5/dig-a64-det.txt"
X=$(cat "$B5/dig-x86-det.txt"); A=$(cat "$B5/dig-a64-det.txt")
echo "x86_64 = $X"; echo "aarch64 = $A"
if [ "$X" = "$A" ] && [ -n "$X" ]; then
    echo "FFI_CROSS_PASS: digest idéntico con kernels deterministas (x86_64 == aarch64)"
else
    echo "FFI_CROSS_FAIL_STILL: los digests difieren incluso sin SIMD ni contraición FP"
fi
