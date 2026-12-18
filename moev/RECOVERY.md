# RECOVERY.md — reconstruir el proyecto desde cero en una máquina limpia

Procedimiento probado (la prueba real, con su log, está en
`evidence/A4-recovery-desde-canonico.log` y
`evidence/A7-reconstruccion-usuario.log`).

## 1. Requisitos previos

- Linux x86_64 (el sandbox de referencia es Debian/Ubuntu; en otras distros
  los nombres de paquetes del P0 pueden variar).
- Git, curl, python3. Sin estos no se puede continuar.
- ~6 GB de disco libres (toolchain Rust + nightly/miri + build de llama.cpp
  + modelo Q2_K ~400 MB + target/ de cargo).
- `rustup` instalado (https://rustup.rs). bootstrap.sh NO lo instala porque
  es el único requisito que depende de la máquina.

## 2. Procedimiento

```bash
# 1) Descargar el paquete canónico y su suma
#    (moev-iter18-canonico-20261211.tar.gz + .sha256)
sha256sum -c moev-iter18-canonico-20261211.tar.gz.sha256

# 2) Descomprimir en un directorio limpio
mkdir -p /tmp/recovery && tar -xzf moev-iter18-canonico-20261211.tar.gz -C /tmp/recovery

# 3) Reconstruir todo el entorno (idempotente; puede tardar ~30 min la
#    primera vez: compila llama.cpp y descarga toolchains/modelo)
cd /tmp/recovery/moev && bash bootstrap.sh

#    La última línea debe ser BOOTSTRAP_COMPLETO, y la tabla P7 debe mostrar
#    estos pines:
#      modelo       9ee36184e616dfc76df4f5dd66f908dbde6979524ae36e6cefb67f532f798cb8
#      cosign       8b24b946dd5809c6bd93de08033bcf6bc0ed7d336b7785787c080f574b89249b
#      qemu.tar.xz  fbc3bffa9fa71192847969a627a584aabe2e86d85bed4902a096ff06c2b8a815
#      llama.cpp    commit 7de1119facdc7d8184594929e9182774beaf16c4
#      toolchain    cargo 1.100.1

# 4) Ejecutar los 10 gates
bash gates.sh
#    Debe terminar con GATES_PASS=N/10 SKIP=… FAILED=…
#    exit 0 solo si FAILED=0.

# 5) Verificar el ledger
tail -60 LEDGER.md   # la última entrada debe ser la de la iteración más reciente
```

## 3. Si algo falla: diagnóstico exacto

| Síntoma | Causa probable | Comando para diagnosticar | Qué hacer |
|---|---|---|---|
| `P0` falla | sin cmake/ninja/meson | `pip3 install cmake ninja meson` | reejecutar bootstrap |
| `P1` falla con `nightly+miri` | red a static.rust-lang.org cortada | `rustup toolchain install nightly --component miri --profile minimal` | reintentar; sin nightly el gate 5 será FAIL (documentarlo en el ledger) |
| `P2/P6` falla de sha256 | release movida o proxy alterando binarios | `sha256sum <fichero>` contra el pin impreso | NO desactivar la verificación; reportar el sha obtenido |
| `P3` falla en cmake/build | dependencia del sistema ausente | `tail -30 /tmp/kv/moev-cache/llama-cmake.log` y `…/llama-build.log` | instalar las librerías que el log pida y reejecutar |
| `P5` falla | HuggingFace inaccesible | `curl -fsSI https://huggingface.co` | reintentar (fetch tiene 3 intentos) |
| gate 3 FAIL | regresión real en tests | `grep -B5 FAILED evidence/D1-tests.log` | el fallo es del código, no del entorno; abrir issue con el log |
| gate 5 FAIL (miri `unsupported operation`) | miri no soporta una operación SIMD/FFI del crate | `cargo +nightly miri test --lib -p <crate>` y ver la traza | documentar en LEDGER.md como limitación conocida, con la traza |
| gate 6 FAIL (cargo-audit) | aviso RustSec en dependencias | `cargo audit` sin `--deny warnings` | actualizar la dependencia o justificar en `audit.toml` con fecha |
| gate 10 SKIP | no hay paquete canónico adyacente | crear el paquete (A6) o exportar `MOEV_PKG=<ruta>` | SKIP es aceptable fuera del sandbox |

Nunca se afirma un gate sin su log: si el paso no dejó log, no existió.

## 4. Higiene de disco (iter-27 T4)

- **El gate 7 (fuzz-smoke) genera ~293 MB de caché temporal en
  `fuzz/target`** (medido en iter-26: el build del fuzz target con sus
  dependencias). Es REGENERABLE: si lo borras, el gate 7 lo reconstruye
  (el corpus de regresión en `fuzz/corpus/` — 328 KB — se conserva SIEMPRE;
  no es caché).
- **Limpieza AUTOMÁTICA**: desde iter-27, `gates.sh` elimina `fuzz/target`
  al FINAL de cada run (bloque de higiene, con mensaje de cuánto liberó).
  Si ejecutaste gates a mano y lo quieres liberar antes:
  `rm -rf fuzz/target` (≈293 MB recuperados).
- **El paquete canónico excluye** `fuzz/target` (y `__pycache__`) por la
  receta D-44 iter-26 — el usuario que recibe el tar NUNCA lo descarga;
  el coste de disco es SOLO para quien ejecuta gates en su máquina.
