# RELEASE_NOTES.md — snapshot canónico iter-18 (2026-12-11, v2 reconstrucción determinista)

Cada afirmación tiene log en `evidence/` y entrada en `LEDGER.md`. Contexto
real obligatorio en cada afirmación (TinyMoE ≠ modelo real; simulador ≠
benchmark; mock ≠ consenso real).

## Añadido en iter-18 v2 (reconstrucción determinista, evaluación externa)

- **bootstrap.sh** (A1): reconstrucción desde cero con pines fijos
  (Rust 1.100.1+nightly/miri, cosign v2.4.1 sha 8b24b946…, llama.cpp
  commit 7de1119… con -DLLAMA_CURL=OFF, Qwen2.5-0.5B Q2_K sha 9ee36184…
  — el de iter-14 —, qemu-system-xtensa esp_develop_9.2.2 sha fbc3bffa…,
  libslirp dpkg -x, cargo-fuzz/miri/audit/cyclonedx). Verificado con dos
  ejecuciones en directorios distintos: 6/6 hashes de artefactos
  IDÉNTICOS — `evidence/A1-bootstrap-desde-cero.log`.
- **gates.sh** (A2): 10 gates con GATES_PASS=N/M. Pasada final:
  **9/9 ejecutables PASS + 1 SKIP** (gate 8: qemu aarch64 no disponible
  en el sandbox) — `evidence/A2-gates-completo.log`. El gate 7 (fuzz
  smoke 60 s ×3) falló en la pasada completa por disco lleno del sandbox
  y pasó aislado: FUZZ_SMOKE ok=3/3.
- **LEDGER.md** (A3), **RECOVERY.md** probado desde el paquete (A4),
  **PACKAGING_POLICY.md** con listas incluye/excluye exactas (A5).
- **calculos_moev.py** (A5): reconstruido desde las fórmulas del spec §10
  y S-31; reproduce las tablas 2/11/12/14 con assertions
  (`python3 calculos_moev.py` → docs/tablas_presupuesto_v1.1.md).
- **B1/B2 — modelo real en el comité**: **MODEL_REAL_OK ×3** — dos
  instancias independientes de llama-server (commit pineado 7de1119…) con
  el GGUF Q2_K pineado producen receipts blake3 BIT A BIT idénticos
  (`f290a1e0…`), conditions: threads=1, greedy, seed=42. El BIT_A_BIT_FAIL
  inicial fue un bug del TEST (el rol entraba en el hash), corregido y
  documentado como ADR-013 — `evidence/B1-modelo-real-comite.log`.
- **C1 — 128K/1M reclasificados (C1.b)**: medición real 138 tok/s (prefill
  4K, CPU 2 hilos); 128K ≈ 16 min CPU / ~49 s GPU por cálculo; RSS 128K
  ≈ 1,35 GB. "128K ≤ 30 s" se RETIRA — `evidence/C1-128k-reclasificacion.log`.
- **C2 — alcance del 8/8**: pipeline local con TinyMoE, loopback y SimClock;
  **HotStuff (moev-consensus) NO está conectado** al pipeline (issue →
  iter-19 T2) — `evidence/C2-p1-alcance.log`.
- **C3 — ESP32 en QEMU: 0/8, T4-A ABIERTO**: bootloader rechazaba la app
  (chip-rev v3.0 vs v0.0, parchado y documentado) y tras el parche boot
  loop (110 WDT resets); causa raíz: hal ESP-NOW = STUB + QEMU sin modelo
  WiFi — `evidence/C3-esp32-8pasos.log`.
- **C4 — CI remoto B-2**: bloqueo externo formal con coste/tiempo/
  responsable en `BLOQUEOS_EXTERNOS.md`.
- **D1**: `cargo test --release --workspace` 0 fallos (gate 3) —
  `evidence/D1-tests.log`.
- Paquete canónico regenerado: `moev-iter18-canonico-20261211.tar.gz`
  sha256 `87794643…`, 416 ficheros, `comm -23` fuente↔paquete VACÍO, sin
  `*` en nombres, 12 obligatorios dentro (incl. bootstrap.sh, gates.sh,
  LEDGER.md, RECOVERY.md, calculos_moev.py, audit.toml, bundle DENTRO) —
  `evidence/A6-paquete-verificado.log`; reconstrucción como usuario
  verificada — `evidence/A4-recovery-desde-canonico.log` y
  `evidence/A7-reconstruccion-usuario.log`.


## Verificado en iter-18 (con log)

- **T1**: reciclaje #12 confirmado (R1 muerto, toolchain y llama perdidos);
  R1 reiniciado con `nohup setsid` (PID 25703, 01:51:37Z) y verificado con
  `ps` — `evidence/r1-continuous.log`.
- **T4**: `RECOVERY.md` actualizado con el procedimiento real del reciclaje
  #12 + test de rollback VERIFICADO (`git reset --hard` a commit anterior +
  `git fsck` + status 0 + retorno seguro) — `evidence/t4-recovery-test.log`,
  commit `e579be1`.
- **T3.c**: B-2 (CI remoto GitHub Actions) formalizado como bloqueo externo
  con coste (0 €), tiempo (5 min), responsable (operador con repo remoto) y
  criterio de desbloqueo exacto (`gh run list --workflow ci.yml`); T3.a sin
  credenciales y T3.b sin docker documentados como intentos —
  `BLOQUEOS_EXTERNOS.md`, commit `5b31c92`.
- **T5**: `cargo audit --deny warnings` exit 0 — 188 dependencias, 0
  vulnerabilidades, DB de 1640 advisories — `evidence/t5-cargo-audit-fresco.log`;
  `cargo update --dry-run`: 4 updates compatibles disponibles (combine
  4.6.10, cpufeatures 0.3.2, rand 0.10.5, schannel 0.1.31), decisión de NO
  aplicar (lockfile congelado, D-40) — `evidence/t5-cargo-update-dryrun.log`.
- **T2 (parcial, honesto)**: el firmware `moev-esp32-relay` para
  `xtensa-esp32-none-elf` COMPLETA la compilación (ELF 8.548 bytes, exit 0),
  con esp-hal 1.3 + build-std core/alloc del fork esp-rs v1.100.0.0 + el
  crosstool-NG gcc 16.2 (sha256 verificado) + esp-bootloader-esp-idf 0.7.0.
  El ELF arranca en QEMU 9.2.2 (esp-develop, sha256 verificado): ROM boot +
  bootloader ESP-IDF 2nd stage + carga del app a IRAM (output verificado en
  el run de las 02:07/02:10Z de esta sesión). El `PIPELINE OK` 8/8
  attestations NO se cerró: el run end-to-end quedó interrumpido por la
  llegada del mandato de empaquetado; el estado exacto del último intento
  está en `evidence/t2-pipeline-qemu.log` (0/8, host sin frames — el app
  ejecuta pero no se verificó la salida del relay). T4-A sigue ABIERTO.
- **Empaquetado**: inventario del árbol fuente (380 ficheros, 12 MB) en
  `evidence/P1-inventario-fuente.log`; política de exclusiones con tamaños
  medidos en `docs/PACKAGING_POLICY.md`; verificación cruzada fuente↔paquete
  en `evidence/P3-diferencia-fuente-paquete.log`; verificación de usuario
  sobre el paquete extraído en `evidence/P4-verificacion-usuario.log`.

## Heredado de iter-17 (sin cambios, logs de esa iteración)

- N4 bundle 55/55 complete history; N5 RUSTSEC-2026-0620 verificada
  empíricamente; N1.b ci-debug 161 s; N2.a run fresco 600,02 s (120/120);
  N6.b qemu operativo; D-37 reciclaje #11.

## Bloqueos abiertos (con coste/tiempo/responsable)

- **B-2** (CI remoto): ver `BLOQUEOS_EXTERNOS.md` — 0 €, 5 min, operador.
- **T4-A** (PIPELINE 8/8 en QEMU): el firmware compila y bootea; falta el
  run end-to-end. Sin hardware externo requerido.
- **R1 12/24 h**: R1 reiniciado tras el reciclaje #12; la ventana continua
  se recoge cuando el sandbox no recicle antes (R-27).

## Reclasificación honesta iter-18 (C1.b, evaluación externa)

- Las cifras de prefill largo (128K/1M) venían de cálculo (spec §10 / calculos_moev.py),
  NO de medición end-to-end. Medición real en el sandbox (log `evidence/C1-128k-reclasificacion.log`):
  prefill 4000 tokens en 29.046 ms = 138 tok/s (CPU 2 hilos, Qwen2.5-0.5B Q2_K pineado,
  llama.cpp 7de1119…).
- **128K: NO medido end-to-end.** Por cálculo: ~49 s en GPU clase spec (2700 GFLOPS);
  ~16 min en CPU 2 hilos (extrapolación lineal de la medición); RSS ~1.3 GB.
  La antigua afirmación "128K ≤ 30 s" se RETIRA.
- **1M tokens: fuera de alcance** (KV ≈ 6,5 GB) — requiere el comité distribuido real.

## iter-19 (2026-12-11) — T4 honestidad de métricas
- Prefill REAL medido (llama.cpp 7de1119, Qwen Q2_K pineado, 2 vCPU): 512 tok → 221 tok/s, 2K → 174 tok/s, 8K → 103 tok/s (RSS ~780 MB). Log: evidence/T4-128k-medicion.log (ORIGEN=medido).
- **128K: Tiempo ESTIMADO por cálculo (≈40–60 min en 2 vCPU), NO medido en hardware real** — el KV f16 de 128K (~1,5 GB) excede la RAM del sandbox (2,2 GB disponibles). Límite físico documentado; desbloqueo: nodo con ≥4 GB libres.
- ESP32 en QEMU: boot loop reproducido (51 resets/45 s), 0/8 — T4-A (UART transport) sigue abierto (evidence/T5-esp32-8de8.log).
