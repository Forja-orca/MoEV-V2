# PARALELISMO.md — reglas de ejecución concurrente (iter-15)

## Lo que corrió en paralelo en iter-15 (verificado por timestamps de logs)

| Ventana | Tareas simultáneas | Consecuencia |
|---|---|---|
| Minuto 0–5 | Recon + clon espressif/qemu (I/O) + reinstalación toolchain (red) | Sin conflicto: I/O puro |
| Fase A | t6b 10-min (reloj real) + builds Q5/Q8 + caos Q6 + cosign Q3 | El test t6b sufrió latencia de wakeup por los builds (600 s mínimos → ~625 s reales); sus asserts (eventos=120, 0 acciones, 0 FP, elapsed monotónico y ≥600 s) siguen válidos |
| Fase B (Q1) | **EXCLUSIVIDAD**: el run 32K q8_0 limpio corre SOLO; ninguna compilación ni test en paralelo | La medición limpia exige máquina idle — regla dura de esta iteración |
| Fase C | R1 (sesiones continuas) + build T4-A + release.sh ×2 | Ninguna medición de latencia en juego: solo correcciones y hashes |

## Reglas que dejan esta iteración (y se aplican hacia adelante)

1. **Toda medición de timing (Q1, Q8, bench_loop) exige exclusividad de
   CPU** — se anuncian en el log con `carga_previa: ninguna` y su ventana
   no solapa con builds ni tests.
2. **Los tests de reloj real (T6/t6b) toleran carga** pero la declaran: su
   criterio es de conteo y monotonicidad, no de latencia puntual.
3. **Los builds de larga duración (T4-A, cargo clean ×2 de R3) se lanzan en
   background con log en fichero** — nunca en primer plano esperando: el
   turno del agente avanza con el resto de tareas mientras compilan.
4. **Las tareas I/O (clones, descargas de modelo/cosign) siempre van en
   background desde el minuto uno** — son gratis en CPU.
5. Subagentes: prohibido para trabajo `cargo` (2 núcleos, contención
   mutua); reservado a lectura/documentación. En iter-15 no se usaron:
   la serialización fue total por el cuello de CPU.

## iter-17
R1 corriendo en paralelo con los builds release/ci-debug (cualificador: métricas de sesiones bajo contención CPU 2 cores; sesiones=critério de salud, no latencia).

### Iter-18
- Mientras el bootstrap reinstalaba la toolchain (cargo/llama), corrieron en
  paralelo: espup/fork xtensa download, T4 test de recovery (git-only) y
  T3.c (B-2, sin docker verificado).
- El build del firmware (10+ intentos de linker con log en /tmp/fw-build*.log)
  corrió en background mientras se escribían RECOVERY.md y BLOQUEOS_EXTERNOS.md.
- El empaquetado P1-P6 se ejecutó en serie al llegar el mandato; el último
  run del T2 (150 s) corrió en background durante P1-P3.
