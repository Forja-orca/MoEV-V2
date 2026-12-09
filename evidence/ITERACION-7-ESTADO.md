# ITERACION-7-ESTADO.md — ultimatum: diagnóstico + cierre de fase 1 (2026-12-08)

## COMPLETADO CON LOG (no declarar verde sin esto)

1. **T1 diagnóstico release-only** → `evidence/DIAGNOSTICO-RELEASE-ONLY.md`
   (veredicto: bug del harness F1-2 corregido en iter-5, sin bug del motor;
   hallazgo S-49 arreglado: PROPTEST_CASES ahora funcional).
2. **T2 Miri scoped 4/4 stages exit 0** → `evidence/miri-scoped.log`
   (core lib 6 tests ok, ffi ok, consensus ok, node bins ok). Dos fixes del
   SCRIPT aplicados y documentados dentro del script: moev-node es bin-only
   (`--lib`→`--bins`) y proptest necesita
   `MIRIFLAGS=-Zmiri-disable-isolation` (getcwd; NO es UB del motor).
3. **T5 push** → `evidence/push-remotos-v2-errores.txt`: 6 alternativas
   probadas con errores EXACTOS; canal público FUNCIONANTE
   (tmpfiles.org/w1ADRu0jMDkA/moev-workflow-publico.txt, expira 72 h);
   propuesta de pago documentada (Oracle Always Free / Fly.io).
4. **Saldo CU (mandato 3.4)**: `moev saldo` implementado y verificado
   (40 receipts aportados en el demo; clippy 0; unidades honestas del log).
5. **Gobierno**: SUPUESTOS S-49, DECISIONES D-13, CHANGELOG 0.2.1,
   RIESGOS R-16bis.

## EN CURSO AL CORTE (reanudación EXACTA — los procesos mueren con la sesión)

La suite completa de propiedades (1000 casos, seed fija) tarda HORAS en
2 núcleos (comité ≈ 2-4 s/caso). Al corte seguían en background con logs
parciales persistentes (`evidence/prop-release-full.log`,
`evidence/prop-dev-full.log`; corridas rápidas de 128 casos en
`evidence/prop-release-128.log` / `prop-dev-128.log` tras el fix S-49 y
`evidence/quick-suites.log`). NO hay fallo registrado en ellas: solo
duración. Reanudar (elige 128 para cerrar hoy o 1000 para la definitiva):

```bash
cd /home/z/my-project/download/moev && . "$HOME/.cargo/env"
# rápida (128 casos, ~20 min):
CARGO_TARGET_DIR=/tmp/tquick PROPTEST_CASES=128 cargo test --release -p moev-core --test properties -- --test-threads=2
CARGO_TARGET_DIR=/tmp/tquick PROPTEST_CASES=128 cargo test -p moev-core --test properties -- --test-threads=2
# definitiva (1000 casos, horas):
CARGO_TARGET_DIR=/tmp/trel cargo test --release -p moev-core --test properties -- --test-threads=2
CARGO_TARGET_DIR=/tmp/tdev cargo test -p moev-core --test properties -- --test-threads=2
```

## PENDIENTE PARA LA PRÓXIMA SESIÓN (con T1 cerrado, sin bloqueo)

- **T3 QEMU arm64/armv7**: build musl lanzado con nice (log
  `evidence/qemu-selftest.log`, al corte seguía compilando aarch64).
  Binarios qemu-aarch64-static/qemu-arm-static presentes en
  /tmp/qemu-extract (si no: `python3 /home/z/my-project/scripts/get_qemu_static.py both`).
  Reanudar EXACTO:
  ```bash
  CARGO_TARGET_DIR=/tmp/tqemu bash /tmp/qemu-t3.sh > evidence/qemu-selftest.log 2>&1
  # (el script está en /tmp: recrearlo de RECOVERY.md §4 si /tmp se limpió)
  ```
- **T4 fuzz 1e6 × 3**: `cargo +nightly fuzz run $t -- -runs=1000000
  -max_len=4096` para los 3 objetivos de fuzz/fuzz_targets (parse_activation,
  parse_receipt, verify_merkle_proof); log por objetivo + exit 0.

## REGLA CERO aplicada

Nada se declara verde sin log completo. T1: DIAGNOSTICADO (no hay bug
abierto). T2: VERDE. T5: COMPLETO. T3/T4: lanzados, sin log verde = NO
HECHO. Suite 1000: en curso reanudable.
