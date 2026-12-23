#!/usr/bin/env bash
# b5-ffi-cross-recipe.sh — receta COMPLETA y reproducible del experimento B-5
# (iter-22 T3): FFI/Qwen bit a bit entre x86_64 nativo y aarch64 bajo QEMU.
# Ejecutada Y VERIFICADA en el sandbox iter-22 (evidence/T3-ffi-cross.log):
# el resultado medido fue FFI_CROSS_FAIL (out_root diverge por kernels ggml
# por-arquitectura) — esta receta reproduce la medición; para INTENTAR el
# pase, descomentar el modo escalar del final (hipótesis a verificar).
#
# Requisitos: rustup target aarch64-unknown-linux-gnu, apt (debs), ~1,5 GB
# disco, ~35 min (build llama aarch64 ~25 min incluido).
set -euo pipefail
B5=${B5_DIR:-/home/z/my-project/.work/b5-cross}
LLAMA_SRC=${LLAMA_SRC:-/tmp/kv/moev-cache/llama.cpp}   # pin 7de1119… (P3)
DEBS="$B5/debs"; SYS="$B5/sysroot"; QROOT="$B5/qemu-root"
mkdir -p "$DEBS" "$SYS" "$QROOT/lib"

cd "$DEBS" || exit 1
apt-get download qemu-user gcc-aarch64-linux-gnu g++-aarch64-linux-gnu \
  cpp-aarch64-linux-gnu gcc-14-aarch64-linux-gnu g++-14-aarch64-linux-gnu \
  cpp-14-aarch64-linux-gnu gcc-14-aarch64-linux-gnu-base gcc-14-cross-base \
  gcc-14-base binutils-aarch64-linux-gnu libgcc-14-dev-arm64-cross \
  libstdc++-14-dev-arm64-cross libstdc++6-arm64-cross libatomic1-arm64-cross \
  libgomp1-arm64-cross libc6-arm64-cross libc6-dev-arm64-cross \
  linux-libc-dev-arm64-cross libasan8-arm64-cross liblsan0-arm64-cross \
  libhwasan0-arm64-cross libitm1-arm64-cross libgcc-s1-arm64-cross
for d in "$DEBS"/*.deb; do dpkg -x "$d" "$SYS/"; done

# (1) relativizar los linker scripts (rutas absolutas /usr/aarch64-linux-gnu/…
# duplican el sysroot de ld — causa exacta del primer fallo de enlace)
for f in "$SYS"/usr/aarch64-linux-gnu/lib/*.so; do
    sed -i 's|/usr/aarch64-linux-gnu/lib/||g; s|/usr/lib/aarch64-linux-gnu/||g' "$f"
done
# (2) symlinks dev que el runtime deb no trae (-lgomp, -latomic)
for l in libgomp libatomic; do
    [ -f "$SYS/usr/aarch64-linux-gnu/lib/$l.so" ] || ln -sf "$l.so.1" "$SYS/usr/aarch64-linux-gnu/lib/$l.so"
done
# (3) root para qemu -L (loader + runtime libs del target)
cp -a "$SYS"/usr/aarch64-linux-gnu/lib/*.so* "$QROOT/lib/"
cp -a "$SYS"/usr/lib/gcc-cross/aarch64-linux-gnu/14/libgcc_s.so.1 "$QROOT/lib/" 2>/dev/null || true

export LD_LIBRARY_PATH="$SYS/usr/lib/x86_64-linux-gnu:$SYS/usr/lib/aarch64-linux-gnu"
# (4) llama.cpp aarch64 estático (GGML_NATIVE=OFF + CPU_AARCH64=ON + sin OpenMP)
cmake -B "$B5/llama-aarch64" -S "$LLAMA_SRC" -DCMAKE_BUILD_TYPE=Release \
  -DLLAMA_CURL=OFF -DBUILD_SHARED_LIBS=OFF -DCMAKE_POSITION_INDEPENDENT_CODE=ON \
  -DGGML_NATIVE=OFF -DGGML_CPU_AARCH64=ON -DGGML_OPENMP=OFF \
  -DCMAKE_SYSTEM_NAME=Linux -DCMAKE_SYSTEM_PROCESSOR=aarch64 \
  -DCMAKE_C_COMPILER="$SYS/usr/bin/aarch64-linux-gnu-gcc-14" \
  -DCMAKE_CXX_COMPILER="$SYS/usr/bin/aarch64-linux-gnu-g++-14" \
  -DCMAKE_SYSROOT="$SYS/usr/aarch64-linux-gnu"
cmake --build "$B5/llama-aarch64" -j2 --target llama

# (5) FFI de moev-ffi para aarch64 + run bajo QEMU
cd /home/z/my-project/download/moev || exit 1
export MOEV_LLAMA_BUILD="$B5/llama-aarch64"
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER="$SYS/usr/bin/aarch64-linux-gnu-gcc-14"
export RUSTFLAGS="-C link-arg=--sysroot=$SYS/usr/aarch64-linux-gnu"
cargo test --locked -p moev-ffi --release --target aarch64-unknown-linux-gnu --features llama \
  --test qwen_en_comite --no-run
A64_BIN=$(find target/aarch64-unknown-linux-gnu/release -name "qwen_en_comite-*" -type f | head -1)
"$SYS/usr/bin/qemu-aarch64" -L "$QROOT" "$A64_BIN" --test-threads=1 --nocapture \
  | tee "$B5/qemu-run.log"

# (6) referencia x86_64 nativo
cargo test --locked -p moev-ffi --release --features llama --test qwen_en_comite -- --nocapture \
  | tee "$B5/x86-run.log"

# (7) comparación de digests
grep -o "digest=[0-9a-f]*" "$B5/x86-run.log" | cut -d= -f2 > "$B5/dig-x86.txt"
grep -o "digest=[0-9a-f]*" "$B5/qemu-run.log" | cut -d= -f2 > "$B5/dig-a64.txt"
if diff -q "$B5/dig-x86.txt" "$B5/dig-a64.txt" >/dev/null; then
    echo "FFI_CROSS_PASS: $(cat "$B5/dig-x86.txt") idéntico en ambas arqs"
else
    echo "FFI_CROSS_FAIL: x86_64=$(cat "$B5/dig-x86.txt") aarch64=$(cat "$B5/dig-a64.txt")"
    echo "causa medida (iter-22): out_root del receipt 000 diverge (+8) → logits f32 de"
    echo "ggml difieren por kernels por-arquitectura (AVX2/FMA vs NEON); BIT_A_BIT_PASS"
    echo "intra-máquina en AMBAS (el contrato de operador se cumple)."
fi

# HIPÓTESIS DE PASE (próximo intento, NO ejecutada en iter-22): kernels
# genéricos sin contraición FP en ambas arqs → evaluación IEEE secuencial:
#   cmake -DGGML_NATIVE=OFF -DGGML_CPU_AARCH64=OFF \
#     -DCMAKE_C_FLAGS="-ffp-contract=off -fno-fast-math" \
#     -DCMAKE_CXX_FLAGS="-ffp-contract=off -fno-fast-math" (EN AMBAS arqs)
# y re-ejecutar (5)-(7). Alternativa de diseño: raíces Int8 de los logits en
# el límite FFI (ADR-014 regla 1) — absorbe divergencias de ulp (cuidado con
# cruces de frontera de cuantización: P≈6e-7 por logit, ~0,7 esperados en
# 1,2M logits → no determinista al 100%).

# ── B-5(a) iter-23: intento de FFI_CROSS_PASS con kernels deterministas ──────
# Flags del intento (EJECUTADO en iter-23 T1: FFI_CROSS_FAIL_STILL — ver
# evidence/T1-b5a-kernels.log y scripts/b5a-rebuild-determinista.sh, que es la
# receta ejecutable completa con el micro-test de libm):
#   x86_64 (nativo):  cmake -DGGML_NATIVE=OFF -DGGML_CPU_AARCH64=OFF \
#                       -DGGML_OPENMP=OFF -DCMAKE_POSITION_INDEPENDENT_CODE=ON \
#                       -DCMAKE_C_FLAGS="-ffp-contract=off -fno-fast-math" \
#                       -DCMAKE_CXX_FLAGS="-ffp-contract=off -fno-fast-math"
#   aarch64 (cross):  idéntico + CMAKE_SYSTEM_NAME/PROCESSOR + sysroot
# Resultado medido (iter-22/23): con kernels por-arq (NEON) Y con kernels
# genéricos C sin SIMD ni contraición los digests difieren; divergencia
# exclusivamente en out_root (= blake3 de los logits f32); micro-test libm
# bit-idéntico en las funciones calientes (expf/logf/tanhf/sinf/cosf/sqrtf/
# powf) con las mismas flags en ambas arqs. Coste del modo determinista:
# 5,5× en carga x86_64. Decisión: ADR-015 (contrato intra-máquina primario).
