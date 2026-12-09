# PORTABILITY_MATRIX.md — qué corre en cada plataforma (iter-5, 2026-12-08)

**Regla del mandato:** no prometer portabilidad que no se pueda verificar.
Cada fila distingue tres estados: **VERIFICADO** (ejecutado con log en este
repo), **CI** (verificable vía workflow cuando exista repo público) y
**DISEÑO** (decision normativa, sin ejecución). El criterio transversal es
RF6: `moev selftest` verde en todas las plataformas declaradas.

## Matriz principal

| Plataforma | Qué se ejecuta | Cómo | Estado | Limitación honesta |
|---|---|---|---|---|
| **Linux x86_64** | Nodo completo (comité, prefill, auditoría) | binario estático musl / contenedor OCI | ✅ VERIFICADO (selftest + propiedades, `evidence/verif-completa.log`) | Ninguna relevante |
| **Linux ARM64** | Nodo completo | binario estático musl / OCI | ✅ VERIFICADO en QEMU (`evidence/qemu-selftests.log`); CI con cross | Sin binfmt en hosts sin QEMU |
| **Linux ARMv7** | Nodo completo | binario estático musl / OCI | ✅ VERIFICADO en QEMU (idem) | RAM mínima ~2 GB para perfiles altos |
| **Windows x86_64** | Nodo completo | contenedor Linux (WSL2) o binario nativo MSVC | ⏳ CI (jobs ya escritos en ci.yml: msvc + gnu) | Sin GPU CUDA en WSL2 para muchos modelos; fallback CPU |
| **macOS ARM64** | Nodo completo | binario nativo (aarch64-apple-darwin) | ⏳ CI (job darwin en ci.yml) | Sin CUDA; Metal solo modelos pequeños |
| **Android ARM64/ARMv7** | Nodo completo vía contenedor ligero | Termux + proot-distro (entregado); Podroid (alternativa del spec, no verificada) | ⏳ CI (emulador Android en ci.yml) + script `installer/android/termux-install.sh` | Sin TEE → Tier B (división de sensibilidad), nunca Tier A |
| **ESP32-S3 / C6** | **Solo relay y descubrimiento** | firmware mínimo en Rust `no_std` (diseño) | 📋 DISEÑO | No puede ejecutar MoE: 28,9M de parámetros caben en flash (evidencia TinyML), un MoE 8B+ NO cabe ni en flash ni en RAM. Rol honesto: infraestructura de red, no inferencia |
| **WebAssembly** | Auditor opcional | runtime `wasi-nn` | 📋 DISEÑO | Brecha hasta ~1,38× en CPU-only vs nativo y wasi-nn inmaduro: NO como runtime del comité de decode, sí como auditor de receipts |

## Comandos exactos por plataforma

```bash
# Linux x86_64 (instalación sin contenedor)
curl -fsSL https://get.moev.network | sh && moev selftest

# Linux ARM64/ARMv7 (cross-compile desde un host x86_64, o build nativo)
RUSTFLAGS="-C target-feature=+crt-static -C linker=rust-lld" \
  cargo build --release --target aarch64-unknown-linux-musl -p moev-node
RUSTFLAGS="-C target-feature=+crt-static -C linker=rust-lld" \
  cargo build --release --target armv7-unknown-linux-musleabihf -p moev-node

# Ejecutar selftest en ARM sin hardware real (QEMU user-mode, Debian pool)
/tmp/qemu-extract/qemu-aarch64-static \
  target/aarch64-unknown-linux-musl/release/moev selftest --data-dir /tmp/a64 --k 4
/tmp/qemu-extract/qemu-arm-static \
  target/armv7-unknown-linux-musleabihf/release/moev selftest --data-dir /tmp/a7 --k 4

# Windows: WSL2 (contenedor) — dentro de WSL2, el flujo Linux x86_64 arriba
# Windows: binario nativo MSVC — job de CI (cargo-xwin) o en local:
cargo build --release --target x86_64-pc-windows-msvc -p moev-node

# Android (Termux, sin root)
pkg install git && git clone <repo> && sh installer/android/termux-install.sh
```

## Notas honestas por plataforma

**Windows:** el binario MSVC se construye en CI con `cargo-xwin` (no se ha
ejecutado aquí porque el sandbox no tiene la toolchain Windows SDK — el
error de `cargo-xwin` ausente está en
`evidence/push-remotos-errores.txt`). El camino **verificable hoy** es
WSL2, donde el nodo Linux corre sin cambios y el selftest es idéntico.
**Android:** Termux + proot-distro es la vía entregada y cierta; el coste
de proot (syscall translation) se acepta en el perfil Eco/Balanceado y se
documenta como overhead medible en el bench [F2]. Podroid queda citada
como alternativa del spec PERO sin verificación (S-41 en SUPUESTOS.md):
no se declara verde sin logs. **ESP32:** la decisión de rol-relay es una
limitación física (flash ≤ 8–16 MB, RAM ≤ 2 MB con PSRAM en S3), no una
elección de producto; el firmware de descubrimiento hablando el protocolo
de control de `moev-net` es el alcance completo y honesto de esa
plataforma. **WASM:** auditoría de receipts (193 B, verificación offline)
es un caso donde el coste WASM es irrelevante y el sandboxing es una
ventaja real; para el comité de decode, la brecha de rendimiento lo
descarta.

## Verificación de esta matriz

| Afirmación | Método de verificación | Evidencia |
|---|---|---|
| Linux x86_64 selftest | ejecutado en sandbox | `evidence/verif-completa.log` T1-D |
| ARM64/ARMv7 selftest | QEMU user-mode, binarios musl estáticos | `evidence/qemu-selftests.log` T3 |
| Windows/Android/macOS | jobs de CI (`ci.yml`) listos para Camino A | Camino A (repo público) |
| Instalador POSIX | ejecutado en sandbox | `evidence/operador-instalacion.log` |
| Limitación ESP32/WASM | diseño + fuentes del spec | SUPUESTOS S-43/S-44 |
