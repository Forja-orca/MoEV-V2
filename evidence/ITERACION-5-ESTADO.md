# ESTADO ITER-5 (cierre de sesión, 2026-12-08 ~19:5xZ) — honesto, REGLA CERO

## COMPLETADO CON EVIDENCIA (logs reales)
- Capa de operador RF1/RF2/RF3/RF6/RF7: 4 docs normativos + código
  (installer/install.sh EJECUTADO → evidence/operador-instalacion.log;
  updater/daemon A/B; healthcheck con selftest real).
- RF3 rollback: evidence/rollback-simulacion.log → ROLLBACK-SIM OK
  (versión rota rechazada por health check; current nunca conmutado).
- CI: .github/workflows/ci.yml 11 jobs (YAML validado).
- FIX bug F1-2 del harness (64B vs LEAF_SIZE=4096): dev properties VERDE.
- Clippy pedantic+nursery: 0 errores. cargo fmt: OK (FMT_OK en logs).
- QEMU arm64/armv7 EXTRAÍDOS (alternativa Debian pool; Docker Hub 401
  anónimo documentado con error exacto en SUPUESTOS S-45).
- Persistencia: git commits + tarballs (1930 el último) + moev.bundle.

## INCOMPLETO — causa exacta y comando de reanudación
1. **T1-A release all-targets: ROJO en diagnóstico.** La suite de
   propiedades corre >26 min en release (patrón shrink) aunque está VERDE
   en dev → fallo SOLO-release bajo investigación activa al cortar la
   sesión. Diagnóstico lanzado (build en /tmp/trel con PROPTEST_CASES=64):
   /tmp/prop-release-diag.log (volátil, /tmp se borra).
   REANUDAR EXACTO:
     cd download/moev && . ~/.cargo/env
     CARGO_TARGET_DIR=/tmp/trel PROPTEST_CASES=64 cargo test --release \
       -p moev-core --test properties -- --test-threads=1 --nocapture
   (el fallo imprime propiedad + caso mínimo; corregir y re-lanzar
   `bash scripts/verif-completa.sh` — ~2 h en 2 núcleos).
2. **T3 selftests QEMU:** binarios qemu-aarch64-static/qemu-arm-static
   listos en /tmp/qemu-extract (volátil: re-extraer con
   `python3 scripts/get_qemu_static.py both`). Falta cross-build musl +
   selftest: comandos en RECOVERY.md §4.
3. **T4 fuzz 10⁶×3 / T2 miri:** etapa en scripts/verif-completa.sh, no
   llegó a ejecutarse (T1-A bloqueada). Sin log verde = NO HECHO.
4. **T5 Camino A:** 3 push fallidos con errores exactos ya documentados
   (evidence/push-remotos-errores.txt); repo público sigue pendiente del
   operador (única tarea con cuenta).

## Regla aplicada
Nada de lo anterior se declara verde sin log. La iteración queda
INCOMPLETA en T1-A/T3/T4/T2 y COMPLETA en capa de operador + T5
(documentada) + persistencia.
