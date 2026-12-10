# ITERACION-15-ESTADO — 2026-12-10

## Verificado con log (se puede afirmar)

| Ítem | Afirmación | Log |
|---|---|---|
| Tarea 0 | Historial purgado con git-filter-repo: `.git` 312 MB → 2,7 MB (0,81 s), 29 commits, 0 commits tocan *.tar.gz/*.zip/*.bundle/.env; `.gitignore` duro (D-29); `.env` strip + ignorado (D-30); bundle completo 2,4 MB con `git bundle verify` OK y clone test 29/29 commits + 375/375 ficheros; backups restaurados en download/backups/ fuera de git | tarea0-git-fix.log |
| Q2 | Fix UTC formatter (`civil(d)` sin re-escala días/1000) + test t6b 10-min RELOJ REAL: 600,02 s, 120/120 eventos, 0 acciones, 0 falsos positivos, fechas UTC válidas `2026-12-10T02:05:11Z → 02:15:11Z`, elapsed monotónico (assert en bucle) | robot-observe-10min-fixutc.log |
| Q5 | Canonicidad cross-hardware: cadena de receipts idéntica BYTE A BYTE en Python x86_64 (referencia), Rust x86_64 nativo y Rust aarch64-musl bajo qemu-aarch64-static — `Q5_RECEIPT_FINAL=e0c7131d…` en los tres; test Rust 1/1 contra constantes de la referencia; paso Q5 añadido al CI | q5-canonicidad.log + q5-referencia-python.log |
| Q6 | Caos view-change extendido 6/6 (2 previos + 4 nuevos): caída durante prepare (cadena 1→2 extendida, prefijo preservado), durante commit (2→4 con QC(h4) arrastrado), líder en cascada (vistas 1→2 monotónicas, 1→2 extendida), partición mayoría/minoría durante VC (saneo por replay propuesta+VC+votos, minoría alcanza committed=2, ronda final 1→3 con las 4 réplicas y sin bifurcación) | q6-caos-viewchange.log |
| Q8 | PoW 2⁴ bajo restricción objetivo (taskset 2 núcleos + ulimit -v 2 GiB): 2 µs por identidad (20 trials, sanity leading_zero_bits=4 cumple), throughput medido; decisión CON DATOS: mantener 2⁴ (umbral 5 s superado por factor ~10⁶); cualificador S-58: taskset+ulimit NO es cgroup real ni hardware de voluntario (pendiente T9) | q8-pow-bench.log |
| Q3 | cosign v2.4.1 pineado por sha256 (8b24b946…), GitVersion v2.4.1, roundtrip sign-blob/verify-blob con flags clásicos → «Verified OK»; pin verificado en release.sh (falta por ejecutar: ver R3) | q3-cosign-pin.log |
| Q4 | D-31: procedimiento exacto de identidad de producción (Sigstore keyless con OIDC+Fulcio+Rekor; alternativa KMS/HSM); el RC NO es release de producción | DECISIONES.md D-31 |
| CI | ci.yml ampliado: paso Q5 (x86_64 vs aarch64 bajo qemu con diff de hashes) + job rss-gate (Q7) | .github/workflows/ci.yml |
| Docs | D-29/D-30/D-31, R-27, ISS-5 (brecha block-sync descubierta por Q6), S-58, PARALELISMO.md, ENTORNO iter-15 | DECISIONES/RIESGOS/ISSUES/SUPUESTOS |

## En curso al cerrar / recogido al final

| Ítem | Estado | Log |
|---|---|---|
| Q1 | **NO COMPLETADO**: el run 32K q8_0 limpio (única carga del sandbox, iniciado 02:16Z) seguía en prefill al cierre del turno y fue interrumpido por el reciclaje del sandbox. Q1 interrumpido a los ~55 min de prefill; sin tokens verificados; solo RSS pico parcial ~902 MB (924008 KB, bajo 2 GB, tendencia estable). Evidencia insuficiente para afirmar latencia o tok/s. NO hay timing final ni MAX_HWM final — NO se afirma nada del claim 137,07 ms/tok. Reanudación exacta: `sh scripts/q1_limpio.sh` (~55-70 min, exclusividad CPU) tras reinstalar toolchain + `q1_preparar.sh` | q1-32k-limpio-parcial.log |
| Q7 | Script + job de CI LISTOS; la EJECUCIÓN del gate sobre el run completo de Q1 NO ocurrió (Q1 interrumpido). Desbloqueo: completar Q1 y correr `scripts/q7_gate.sh` (a) 2048 MB → exit 0, (b) 500 MB → exit 1 | scripts/rss_gate.sh + ci.yml (job rss-gate) |
| T4-A | **NO INICIADO el build** (fase C post-Q1; se priorizó la exclusividad de CPU de Q1). Clon listo (`t4a-espressif-qemu/`, depth 1) y script `scripts/t4a_build.sh` (configure --target-list=xtensa-softmmu → make -j2, errores verbatim al log). Desbloqueo: `sh scripts/t4a_build.sh` (~45-60 min en 2 núcleos); riesgo conocido: dependencias de compilación (glib/pixman dev) — el script las sondea y registra el error exacto con comando | scripts/t4a_build.log (se crea al ejecutar) |
| R1 | **NO LANZADO** (fase C). Driver listo: `scripts/r1_driver.sh` (sesiones bench_loop/fault_sim/DHT/runbooks + pool mínimo llama-server 4K con health-check; STOP file; 24 h objetivo). Cualificador permanente declarado en R-27: el sandbox no permite procesos entre turnos → 24 h continuas requieren VM dedicada | /home/z/my-project/r1/r1-continuous.log (se crea al lanzar) |
| R3 | **NO EJECUTADO** (necesita ~30 min exclusivos de cargo clean×2+build×2). Script listo: `scripts/release.sh` con pin de cosign v2.4.1 verificado por sha256+version (el mismo pin demostrado en Q3), cargo clean → build → SBOM cargo-cyclonedx → firma ad-hoc → Verified OK. NOTA: requiere `cargo install cargo-cyclonedx` (pendiente). Desbloqueo: dos ejecuciones y diff de BIN/SO/SBOM | evidence/ (r3, al ejecutar) |

## Notas de iteración

- Reciclaje #5: sin rustup ni /tmp/kv — toolchain reinstalada (misma versión
  1.100.1 exacta), llama.cpp reconstruido y modelo re-descargado con la
  receta persistida.
- t6b corrió solapado con builds (625 s reales vs 600 s mínimos): sus
  asserts son de conteo/monotonicidad, no de latencia — declarado en
  PARALELISMO.md.
- Descubrimiento Q6 → ISS-5: broadcast incompleto + muerte del líder antes del
  QC deja réplicas con tips distintos y SIN PROGRESO hasta block-sync
  (moev-net). Prefijo comprometido nunca se rompe (verificado en los 4
  escenarios). PROHÍBE afirmar «el view-change recupera cualquier caída».
