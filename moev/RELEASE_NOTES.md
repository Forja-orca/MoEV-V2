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

## iter-20 (2026-12-12) — empalme de historia, perfiles de hardware, coste de red Qwen4
- **T0 reparación + D-44**: reciclaje #14 reparado desde el paquete iter-18 re-enviado (sha256
  `1c902f44…` verificado ×3); empaquetado canónico NORMALIZADO POR MODOS (`tar --mode`) e inmune
  al chmod del worktree — prueba A/B/C: árboles 644/755/mixtos → mismo paquete `d3585b17…`.
  Log: evidence/T0-reparacion-arbol-iter20.log.
- **T1 empalme**: `refs/iter18-restaurada/main` (4f11da0, iter-18 CIERRE) → `main` vía merge
  `-s ours` tras inspeccionar las 46 líneas de theirs (todas superadas por iter-19). Árbol sin
  cambios (diff vacío); la historia iter-11→18 es ancestro de main.
  Log: evidence/T1-empalme.log.
- **T2 comité con modelo REAL re-verificado**: INTEGRATION_OK pasos=6, 2 instancias FFI de
  Qwen2.5-0.5B Q2_K, 24/24 receipts BIT A BIT (4.632 B), decode greedy idéntico — BIT_A_BIT_PASS.
  Regresión detectada y corregida: P3b sin flag PIC (R_X86_64_PC32) → restaurado
  `-DCMAKE_POSITION_INDEPENDENT_CODE=ON`. Log: evidence/T2-qwen-en-comite-iter20.log.
- **T3 MockQwen4MoE (dims Qwen4-35B-A3B)**: **ROUTING_VIABLE** — RTT 100 ms → 208,7 ms/token
  (2-RTT conservador) < umbral 500 ms; throughput pipeline 8 nodos ≈ 74,6 tok/s CON CARGA
  UNIFORME (nota iter-22, métricas honestas: con hotspots Zipf(1.15) el mismo mock mide
  6,5-8,7 tok/s, y con la réplica ADAPTIVA del motor — ISS-7 cerrada — 8,8 tok/s con 8 nodos
  y 12,3 tok/s con 16; NO dimensionar con 74,6); serialización
  8 KB = 10,6 µs; 9 mensajes/token (top_k=8 + agregada). Log: evidence/T3-mock-qwen4-routing.log
  (uniforme), evidence/T2-mock-realista.log (Zipf), evidence/T1-iss7-replica.log (réplica).
- **T4 Ternary-Bonsai-2-9B Q2_0 = perfil `standard`**: BONSAI_LOAD_SKIP por RAM (3,9 Gi < 6 GB,
  regla del prompt) → BLOQUEO EXTERNO B-4. Pin OFICIAL del SHA256SUMS del repo HF:
  `1f884aa5…` (2,56 GB). T5 (bit a bit con bonsai): N/A condicionado a B-4.
  Log: evidence/T4-bonsai-carga.log.
- **T6 bootstrap con perfiles**: `--model tiny|standard|high` + `--dry-run` (plan con veredictos
  RAM/disco vivos) + guard EN REAL en P5 (standard → FATAL exit 1 sin descargar, verificado).
  Log: evidence/T6-bootstrap-perfiles.log.
- **T7 documentación de operador**: docs/HARDWARE_REQUIREMENTS.md (tabla de 3 perfiles con ORIGEN
  por dato) + docs/OPERATOR_GUIDE.md reescrita + scripts/moev status.
  Log: evidence/T7-guia-operador.log.
- **T8 paquete canónico v5**: `moev-iter20-canonico-20261212.tar.gz` con TODO lo anterior,
  bundle git dentro, sin `*`, empaquetado `--mode` reproducible (D-44); sha256 en el sidecar y
  en el portal. Log: evidence/T8-paquete-v5.log.

## iter-21 (2026-12-12) — determinismo cross-hardware, mock realista, cierre de bloqueos
- **T1 cross-hardware**: **CROSS_HW_PASS** — x86_64 nativo == aarch64-QEMU (rustup target
  aarch64-musl self-contained + qemu-aarch64 10.0.13 por dpkg -x): los 4 receipts del flujo
  core idénticos byte a byte. El test destapó y corrigió DOS bugs de portabilidad:
  raíces sobre f32 crudo (→ Int8, §11.3/S-34) y `ts` de pared dentro del cuerpo firmado
  (→ reloj lógico, §8.1); además `mul_add` explícito en la matemática compartida.
  **ADR-014**. 40 tests core verdes; FFI/Qwen BIT_A_BIT_PASS con hash INVARIANTE `74312d71…`.
  Log: evidence/T1-cross-hardware.log.
- **T2 mock realista**: **ROUTING_VIABLE_REALISTA** (p99 400 ms < 500 ms, Zipf(1.15) con
  top-8 = 55,6% de activaciones) — PERO throughput 6,5 tok/s (11,5× peor que el uniforme);
  16 nodos: 8,7 tok/s / p99 300 ms; réplica estática top-16 marginal → ISS-7 (réplica
  adaptativa). Log: evidence/T2-mock-realista.log.
- **T3 pin high**: **PIN_PENDING** — el repo del prompt (ISTA-DASLab/Qwen4-35B-A3B-GSQ-RCO-GGUF,
  API 200) solo publicó la parte 1 de 2 del IQ2_S (parte 2 → 404); parte 1 pineada por LFS
  `d7d93422…` (13,4 GB). B-6 con 3 desbloqueos. Log: evidence/T3-pin-high.log.
- **T4 B-2**: **B2_BLOCKED** re-verificado (sin remote/gh/docker/tokens; no se reintenta).
  Log: evidence/T4-b2.log.
- **T5 test de aceptación**: tests/acceptance/real-hardware.sh — **ACCEPTANCE_TINY_PASS** (6/6)
  y **ACCEPTANCE_STANDARD_SKIP** vía B-4 (exit 0). Log: evidence/T5-acceptance-sandbox.log.
- **T6 contenido v5**: **PAQUETE_COMPLETO** (9/9 + 192 evidencias + bundle + sin '*').
  Log: evidence/T6-contenido-paquete.log.
- **T7 B-3**: comando exacto + criterio + responsable + 2 min (sin reintentar deploy).
- **T8 paquete canónico v6**: `moev-iter21-canonico-20261212.tar.gz` con TODO lo anterior
  (receta --mode D-44 + exclusiones de política). Log: evidence/T8-paquete-v6.log.

## iter-22 (2026-12-12) — ISS-7 e ISS-6 cerradas EN EL MOTOR; B-5 ejecutado y medido

- **T1 ISS-7 (réplica adaptiva EN EL MOTOR)**: `moev-core/src/replica.rs` —
  ventana deslizante 512 tokens, umbral 20% (en TOKENS que activaron al
  experto; D-46: sobre llamadas es infactible, techo 1/top_k=12,5%),
  réplica en segundo nodo/slot, enrutamiento por cola menor con rotación
  determinista. **THROUGHPUT_IMPROVED**: 6,5 → 8,8 tok/s (8 nodos, +34%) y
  8,7 → 12,3 tok/s (16 nodos, +42%; objetivo ≥10 alcanzado). Punto de
  operación recomendado: 16 nodos + réplica adaptiva. Suite core 48 tests
  verde. Log: evidence/T1-iss7-replica.log.
- **T2 ISS-6 (bonsai cableado al motor)**: `moev-ffi/src/bonsai.rs`
  (`BonsaiModel`, feature `bonsai`, pin upstream 7de1119…, dominio
  `moev-bonsai-state-v1`, guard RAM ≥6 GB). BONSAI_FFI_COMPILED +
  BONSAI_FFI_TEST_PASS con proxy (12/12 receipts bit a bit) +
  BONSAI_FFI_SKIP (B-4) del 9B con comando de desbloqueo. real-hardware.sh
  paso 3 ya ejecuta el comité de producción en standard. Log:
  evidence/T2-iss6-bonsai.log.
- **T3 B-5 (FFI cross-arch) — EJECUTADO Y MEDIDO**: cross-toolchain aarch64
  completa en sandbox (receta: scripts/b5-ffi-cross-recipe.sh). BIT_A_BIT
  intra-máquina OK en ambas arqs; CROSS_DIGEST difiere → **FFI_CROSS_FAIL
  medido**: out_root del receipt 000 (logits f32 de kernels ggml por-arq).
  Desbloqueos a/b/c en BLOQUEOS_EXTERNOS.md. Log: evidence/T3-ffi-cross.log.
- **T4 T4-A**: transporte UART del firmware + puente host
  scripts/t4a-qemu-host.py (paridad 6/6 verificada) + patch_flash_rev.py.
  Gate completo T4A_BLOCKED (sin toolchain xtensa) con desbloqueo de 5
  pasos. Log: evidence/T4-esp32-uart.log.
- **T5 métricas honestas**: toda mención de 74,6 tok/s lleva contexto
  (uniforme vs Zipf 6,5-8,7 vs réplica adaptiva 8,8/12,3); los dos docs con
  cifras de dimensionado corregidos. Log: evidence/T5-metricas-honestas.log.
- **T6**: run-cross-hardware.sh crea .work (verificado desde árbol limpio:
  CROSS_HW_PASS). Log: evidence/T6-fix-script.log.
- **T7**: paquete canónico v7 `moev-iter22-canonico-20261212.tar.gz` (receta
  D-44 + exclusiones + bundle iter-22; verificación en
  evidence/T8-paquete-v7.log).
- **T8**: BLOQUEOS_EXTERNOS.md con comandos exactos para B-2 (Codeberg),
  B-4 (acceptance standard), B-5 (receta + 3 desbloqueos), B-6 (conversión
  propia), T4-A (5 pasos).

### Throughput honesto del enrutamiento (cifras VERIFICADAS, no aspiracionales)
- Mock uniforme (iter-20): 74,6 tok/s — SOLO con carga balanceada.
- Hotspots Zipf(1.15), pinning estático (iter-21): 6,5 tok/s (8 nodos) /
  8,7 tok/s (16 nodos).
- Hotspots Zipf(1.15) + réplica adaptiva DEL MOTOR (iter-22): **8,8 tok/s
  (8 nodos) / 12,3 tok/s (16 nodos)** — el rango a citar para el perfil
  high con ISS-7 cerrada. p99 ≤ 400 ms < 500 ms en todos los casos.
- **ADR-015 (iter-23)**: verificación FFI cross-hardware — contrato intra-máquina
  primario (BIT_A_BIT_PASS ×2 medido en ambas arqs), Int8 en el límite FFI como
  mejora futura condicionada, kernels deterministas descartados por FFI_CROSS_FAIL_STILL
  medido (iter-23 T1) con coste 5,5×. Ver DECISIONES.md ADR-015 y
  evidence/T1-b5a-kernels-deterministas.log / evidence/T2-adr-015.log.

## iter-23 (2026-12-12) — B-5(a) ejecutado: FAIL_STILL; ADR-015 cierra la deuda de diseño; comandos de hardware listos

- **T1**: rebuild determinista del pin en AMBAS arqs (GGML_NATIVE=OFF sin SIMD,
  -ffp-contract=off, mismo gcc 14.2.0-19) → **FFI_CROSS_FAIL_STILL** medido
  (x86_64 46f5150a… vs aarch64 66ef6d91…; BIT_A_BIT_PASS intra ×2; divergencia
  solo en out_root=logits). Micro-test de libm: bit-idéntico en las funciones
  calientes → libm descartada. Coste del modo determinista: 5,5×.
  Log: evidence/T1-b5a-kernels-deterministas.log.
- **T2 — ADR-015**: verificación FFI cross-hardware decidida y escrita:
  intra-máquina PRIMARIA, Int8 en el límite condicionada, (a) descartada.
  La portabilidad bit-a-bit cross-arch de la FFI NO se afirma; la del MOTOR
  sigue verificada (CROSS_HW_PASS iter-21). Log: evidence/T2-adr-015.log.
- **T3**: B-2 → B2_BLOCKED_FINAL (bloqueo de identidad; red OK). Comandos
  exactos para el usuario. Log: evidence/T3-b2-codeberg.log.
- **T4/T5/T6**: B-3/B-4/T4-A PREPARADOS a un comando (stage live verificado;
  flujo standard trazado con pin 1f884aa5; 5 comandos espup verificados).
  Logs: evidence/T4-b3-preparado.log, T5-b4-preparado.log, T6-t4a-preparado.log.
- **T7**: paquete v8 (verificación en evidence/T8-paquete-v8.log).
- **T8**: tabla de bloqueos iter-23 con comandos y responsables.

### Contrato de verificación FFI (resumen público tras ADR-015)
- GARANTIZADO y verificado: un nodo reproduce bit a bit la sesión que firma
  con el mismo GGUF en su máquina (x86_64 y aarch64, BIT_A_BIT_PASS ×2).
- NO garantizado (medido FAIL ×2 iteraciones): receipts portables bit a bit
  ENTRE arquitecturas en la capa FFI/Qwen. Motor propio: sí (ADR-014).
- **ADR-016 (iter-23 T0)**: Product Scope — producto principal MoEV Tiny Verified;
  nodos 2-4 GB = coordinador+verificador sin forward; inferencia real solo ≥6 GB (B-4);
  determinismo core fuerte (ADR-014) + FFI decidida en ADR-015 (B-5(a) ejecutado);
  extensiones standard/high documentadas con bloqueos B-4/B-6; gate de producto
  ACCEPTANCE_TINY_PASS. Ver DECISIONES.md ADR-016.
- **Gate de producto (iter-23 T4)**: ACCEPTANCE_TINY_PASS es el gate de producto
  de MoEV Tiny Verified — 6 pasos (modelo pineado, comité Qwen 0.5B vía FFI bit a
  bit, ruta bonsai, determinismo llama-cli ×2, CPU/GPU, status) con 0 fallos,
  verificado HOY (evidence/T4-acceptance-tiny.log). Fix del paso 6 (head -12:
  rol+capacidades en status) y del paso 3 (MOEV_LLAMA_BUILD explícito: tras un
  reciclaje del sandbox el fingerprint de cargo no re-corre build.rs).

## iter-24 (2026-12-12) — v1.5 = federación por handoff: contrato formal, ADR-017/018, modelo de escala

- **T1 — HANDOFF_CONTRACT_v1 formal** (docs/HANDOFF_CONTRACT.md, 16
  secciones): secuencia de 7 mensajes (CapacityQuery → CapacityOffer →
  HandoffRequest → HandoffOffer → HandoffAccept → HandoffReceiptBundle →
  HandoffSettle), máquina de estados con timeouts, anclaje HandoffAnchor
  SIN mezclar receipts de B en el ledger de A, prueba de deuda, verificación
  offline AC. Los 4 huecos del esqueleto cerrados: §13 layout binario byte
  a byte del anchor (256 B, convención del códec de receipt.rs/ADR-014)
  con ejemplo VERIFICADO (scripts/handoff_anchor_example.py →
  ANCHOR_EXAMPLE_PASS 9/9, firma de B verificada SOLO con pubkey, 2
  ejecuciones → mismo anchor_id 07dfa0c0…), §14 versionado
  (opcional=default → v1; obligatorio → v2), §15 directorio de clusters
  (CLUSTER_REGISTER/CAPACITY_PUBLISH/CLUSTER_DEREGISTER/CLUSTER_DEAD, PoW
  2¹⁶ + lease, nada de DHT interna), §16 contrato de determinismo por
  cluster (determinism_contract_hash en el anchor, política de A).
  NO implementado: mensajes/transporte = B-7.
  Log: evidence/T1-handoff-contract.log.
- **T2 — ADR-018**: v1.5 = federación de clusters v1 por handoff
  verificable; la v1.5 "clásica" (sharding + HotStuff jerárquico) queda
  DESCARTADA como opción paralela (coste de coordinación en red voluntaria,
  Sybil 1% = 100 atacantes, exigiría cross-arch bit a bit que ADR-015 NO
  garantiza). Ledger y CU global → v2. Log: evidence/T2-adr-018.log.
- **T3 — ADR-017 REESCRITA**: rangos v1 (100–1.000, un cluster, verificado)
  / v1.5 (1.000–10.000 como suma de islas; escala N_clusters) / v2 (>10.000
  o CU global). Compatibilidad: un nodo v1 se une a un cluster v1.5 sin
  cambiar código (gateway proxy). Honestidad: v1.5 NO es "un HotStuff a
  10.000". Log: evidence/T3-adr-017-federada.log.
- **T4 — modelo de escala**: scripts/scaling_model.py (salida determinista
  ×2) genera la tabla 100/1.000/10.000 por capa con fórmulas y puntos de
  ruptura R1-R5 (consenso plano rompe ~13.333 optimista / ~150-200 según
  literatura; ledger de red única necesita sharding a N≈4.521; CDN a
  N≈864; handoff 7 msgs ≈10 KB ≈533 ms). docs/SCALING_LIMITS.md con la
  salida EXACTA insertada del script. Log: evidence/T4-scaling-model.log.
- **T5 — docs/HANDOFF_SECURITY.md**: los 6 ataques del handoff con
  mitigación y riesgo residual DECLARADO (colusión con comité comprometido,
  rebote de identidad sin CU global, muestreo no exhaustivo — límites
  conocidos, no "resueltos"). Log: evidence/T5-handoff-security.log.
- **T7 — BLOQUEOS_EXTERNOS.md**: B-7 (v1.5 federada: 2–3 clusters reales,
  0 €, 2-3 iteraciones) y B-8 (v2: CU global/directorios regionales) +
  revisión del estado real de B-1..B-6 y T4-A tras iter-23.
  Log: evidence/T7-bloqueos.log.
- **T8 — paquete v9** con todos los documentos federados dentro
  (evidence/T8-paquete-v9.log).

### Rangos de escala (reajuste) — qué es v1, qué es v1.5, qué es v2

| Rango | Qué es | Mecanismo | Estado |
|---|---|---|---|
| **v1** (100–1.000 nodos) | MoEV Tiny Verified, UN cluster | HotStuff plano 4–21 réplicas + DHT + ledger replicado + CU local (iter-19..23, ADR-016) | VERIFICADO (ACCEPTANCE_TINY_PASS; el número de nodos por modelo de escala, no benchmark a 1.000) |
| **v1.5** (1.000–10.000 nodos, suma de islas) | federación por handoff: N_clusters × cluster v1 | HANDOFF_CONTRACT_v1 + ADR-018 (anchor 256 B, directorio con PoW, prueba de deuda) | DISEÑO DOCUMENTADO — NO implementado (B-7) |
| **v2** (>10.000 nodos o CU global) | federación planetaria: CU global, directorios regionales, colocación | fuera de scope de v1 y v1.5 | NO diseñado en detalle (B-8) |

- v1 (100–1.000 nodos): verificado en iter-19 a iter-22/23. Producto
  estable. Tiny Verified (ADR-016, gate ACCEPTANCE_TINY_PASS iter-23).
- v1.5 (1.000–10.000 nodos como suma de islas): HANDOFF_CONTRACT.md +
  ADR-018. **No implementado.** El contrato, el layout binario del anchor
  (con ejemplo verificado), el directorio, el versionado y el contrato de
  determinismo por cluster están documentados y con comandos de desbloqueo
  (B-7), pero los mensajes no se han ejecutado entre clusters reales.
- v2 (>10.000 nodos o CU global): fuera de scope de v1. B-8.
- Regla de compatibilidad: un nodo v1 puede unirse a un cluster v1.5 sin
  cambiar su código (HANDOFF_CONTRACT.md §12); la federación no rompe v1.
- Números y puntos de ruptura: docs/SCALING_LIMITS.md (script
  reproducible). Seguridad del desvío: docs/HANDOFF_SECURITY.md.

## iter-25 (2026-12-12) — auditoría v9, prototipo in-process del handoff, cierre de B-2/B-5(a)

- **Restauración post-reciclaje**: el sandbox revirtió la historia git a
  iter-19 con el árbol intacto; historia restaurada desde el bundle
  (commit d04fd87). El tar v9 original (ce9c026f…) se perdió; su sha queda
  en el sidecar. → evidence/T0-auditoria-v9.log
- **T0 auditoría v9**: sin secretos, sin .cargo/registry, sin caché —
  V9_CLEAN_CON_NOTA (los 8 hits del grep son falsos positivos verificados;
  contenido sin bundle 8,7 MB < 12 MB). → evidence/T0-auditoria-v9.log
- **T1 — prototipo IN-PROCESS del handoff: HANDOFF_PROTOCOL_OK_TINY**: los
  7 mensajes del contrato entre dos clusters aislados + directorio estático,
  firmas verificadas en cada frontera; códec ReceiptAnchor §13 en Rust
  BIT A BIT con el oráculo Python (anchor_id 07dfa0c0…); receipts REALES
  (193 B, comité de B, TinyMoE, reloj lógico); verificación §9.1-4 por A;
  HandoffSettle firmado; fraude rechazado SIN settle.
  crates/moev-core/tests/handoff_in_process.rs. →
  evidence/T1-handoff-in-process.log
- **T2 roles**: `--role federated --peers` (gateway §12 + directorio §15),
  `scripts/moev status` con capacidades, 4 roles en OPERATOR_GUIDE.md.
  → evidence/T2-roles.log
- **T3 B-2**: 5 intentos concretos (API/CLI) → **B2_BLOCKED_FINAL**:
  bloqueo de IDENTIDAD (API 401 "token is required", registro web-only
  404, tea "Error: no token set"); desbloqueo con paso 6b (.forgejo/
  workflows o Woodpecker). → evidence/T3-b2-codeberg.log
- **T4 B-5(a)**: **RESUELTO_MEDIDO** — ejecutado en iter-23 T1
  (FFI_CROSS_FAIL_STILL con Qwen REAL; ADR-015 vigente); no re-ejecutado
  (sin hipótesis nueva). → evidence/T4-b5a-estado.log
- **T5 paquete v10**: bundle regenerado desde la historia restaurada dentro;
  receta D-44 + --exclude='__pycache__'; docs de iter-25 dentro.
  → evidence/T5-paquete-v10.log

### Estado de v1.5 federada (reajuste de la tabla de rangos de iter-24)

| Rango | Qué es | Estado ACTUAL (iter-25) |
|---|---|---|
| **v1.5** | federación por handoff (ADR-018, HANDOFF_CONTRACT_v1) | **protocolo verificado IN-PROCESS (iter-25 T1: 7 mensajes, anchor bit a bit, receipts reales, settle, fraude rechazado); NO ejecutado entre máquinas reales (B-7 mitad 2: Qwen real + TCP + 2-3 clusters)** |
| v1 | 100–1.000 nodos, un cluster | verificado en iter-19..23 (sin cambios en iter-25) |
| v2 | >10.000 / CU global | fuera de scope (B-8, sin cambios) |

### Estado de los bloqueos (reajuste tras iter-25)

- **B-2**: B2_BLOCKED_FINAL (identidad, re-confirmado con 5 intentos concretos; desbloqueo exacto de 7 pasos en evidence/T3-b2-codeberg.log).
- **B-5(a)**: RESUELTO_MEDIDO (ejecutado iter-23 T1 con FAIL_STILL medido; decisión ADR-015). Sin pendientes.
- **B-7**: mitad 1 VERIFICADA (prototipo in-process); mitad 2 PENDIENTE (2–3 clusters reales + Qwen real + TCP).
- **B-8**: sin cambio (v2 fuera de scope).

## iter-26 (2026-12-12/13) — auditoría v10, gates reales, handoff TCP entre procesos, federated funcional, ISS-5

- **T0 auditoría v10**: V10_CLEAN — 0 secretos (grep estricto 0 hits),
  0 caché .cargo, 24,99 MB < 30 MB; el tar subido == sidecar a7927df8…
  bit a bit. Hallazgo no bloqueante: SCALING_SECURITY.md AUSENTE (deuda
  documental). → evidence/T0-auditoria-v10.log
- **T1 gates reales**: gate 8 ejecuta el flujo real cross-hardware (SKIP
  honesto sin qemu); gate 10 con glob dinámico y checks de la federación.
  Deuda de clippy pedantic/nursery saldada en TODO el workspace. gates.sh
  completo: **GATES_PASS=8/10 SKIP=2 FAILED=0**. → evidence/T1-gates.log
- **T2 verificador offline**: handoff_verify_offline.py —
  **OFFLINE_VERIFY_PASS** (3 pasos) con 3 fraudes rechazados. →
  evidence/T2-verificador.log
- **T3 handoff TCP (mitad 2 de B-7 en localhost)**: **HANDOFF_2CLUSTERS_
  PASS_TINY** — los 7 mensajes entre 3 PROCESOS reales sobre TCP
  (directorio §15 + cluster B con el pin real + gateway A); bundle MHVB
  verificado offline por el verificador Python (cross-lenguaje); 4 bugs de
  wire corregidos. Aceptación: bash tests/acceptance/handoff-2clusters.sh.
  → evidence/T3-handoff-tcp.log
- **T4 federated**: **FED_OK** — P-f arranca el directorio como daemon real;
  moev status muestra directory=listening y el comando exacto del gateway;
  bootstrap --role federated --peers ejecutado (exit 0). →
  evidence/T4-federated.log
- **T5 ISS-5**: **ISS5_CLOSED** — insert_block_from_peer + replay del caso
  Q6 (sync tras view-change con broadcast parcial; committed_height avanza).
  → evidence/T5-iss5.log
- **T6**: audit.toml con fecha de revisión (2027-03-12) y gate 6 que falla
  si dalek deja de ser 4.x. → evidence/T6-audit.log
- **T8 paquete v11**: bundle regenerado con la iteración dentro; receta
  D-44 + --exclude='__pycache__'. → evidence/T8-paquete-v11.log

### Estado v1.5 federada (reajuste tras iter-26)

| Rango | Estado ACTUAL (iter-26) |
|---|---|
| **v1.5** | protocolo verificado IN-PROCESS (iter-25) **Y sobre TCP entre 3 procesos reales en localhost (iter-26)**; NO ejecutado entre máquinas físicas (B-7: Qwen real + hardware) |
| v1 | verificado (sin cambios) |
| v2 | fuera de scope (B-8) |

### Estado de los bloqueos tras iter-26

- **B-2**: B2_BLOCKED_FINAL (identidad; NO se reintenta; 7 pasos en evidence/T3-b2-codeberg.log).
- **B-5(a)**: RESUELTO_MEDIDO (sin cambio desde iter-25).
- **B-7**: mitad 1 (protocolo+códecs) VERIFICADA; mitad 2 verificada EN LOCALHOST (TCP+procesos reales); entre MÁQUINAS = hardware (Qwen real, 2-3 nodos físicos).
- **ISS-5**: CERRADO (replay verificado; transporte del sync con B-7 hardware).
- **B-8**: sin cambio.

## iter-27 (2026-12-13) — cierre de iter-26, economía del aporte, 264K

- **T0**: suite COMPLETA de moev-consensus POST-ISS-5 — release y ci-debug,
  0 failed en ambas (evidence/T0-consensus-suite.log). El v11/RC queda
  verificado con su propio cambio.
- **T1**: docs/SCALING_SECURITY.md (deuda de iter-24) — Sybil/eclipse/
  colusión/DDoS/handoff por escala con números de scaling_model.py y
  declaración honesta; cap por ASN y réplicas de directorio añadidos a §15
  del contrato (no estaban: hallazgo documentado). → evidence/T1-scaling-security.log
- **T3**: handoff_verify_offline.py con dependencia DECLARADA — sin blake3:
  mensaje exacto + exit 2 (no fallback: el anchor_id debe ser reproducible);
  docs/PYTHON_DEPS.md. → evidence/T3-verify-offline-deps.log
- **T5**: 264K de contexto — kv_264k() en scaling_model.py + PREFILL_LIMITS
  §5 (Bonsai q8_0: 4,2 GB de KV en 8-10 GB RAM; DECLARADO, sin medición, B-9).
  → evidence/T5-264k.log
- **T6**: §7 Economía del aporte en DESIGN_CREDIT_LEDGER.md — 1 h de
  prefill = 80 h de uso; los t/s NO dependen del aporte (modelo, K, RTT);
  pregunta abierta de equidad (~40×) marcada como ADR pendiente. →
  evidence/T6-economia-aporte.log
- Estado: B-7 mitad 2 TCP localhost verificada (iter-26), máquinas
  físicas pendientes (B-9); ISS-5 cerrado; SCALING_SECURITY.md nuevo.

## iter-28 (2026-12-13) — entrega consolidada: un zip, todo en texto

- **T0**: TAR_UPLOAD_BLOCKED — 7 servicios públicos probados con sus errores
  exactos documentados; tmpfiles sube pero no deja verificar por curl y
  caduca en 60 min. → evidence/T0-tar-publico.log
- **T1**: paquete de revisión consolidado en UN archivo (8,0 MB, sin
  troceado por grupos): INDEX + 485 bloques byte-exactos, cada uno
  re-sha-verificado contra el tar v12. → evidence/T1-review-package.log
- **T2**: reensamblado verificado contra el tar canónico — 485/485 texto
  byte-a-byte + 68/68 binarios por sha256. → evidence/T2-reconstruccion.log
- **Entrega**: MOEV_v12_completo.zip — carpeta única con el árbol v12
  completo, el proyecto en texto (MOEV_REVIEW_TODO.md), LEEME.txt y los
  logs de la iteración; los 42 .md sueltos de iter-27 archivados en
  review-package/archivo-iter27/.
- Estado: v12 intacto; iter-28 es solo empaquetado/verificación; todos los
  derivados son sha-verificables contra el tar 2d757021.

## iter-29 (2026-12-13) — rotación fractal: el bucle matemático E→B→A→D→C

- **Modelo ejecutable** scripts/rotation_model.py: admisión por
  Pollaczek–Khinchine con tiempos medidos, power-of-two-choices jerárquico,
  DRR ponderado por aporte (cota 2q sin dependencia de N), handoff
  make-before-break (0 pérdidas vs 10.504 del break-before-make) y erasure
  coding binomial exacto (RS(20,12) recomendado). → evidence/T1-rotacion-model.log
- **docs/ROTACION_FRACTAL.md**: derivaciones completas con las 5 piezas,
  honestidad sobre lo no medido (§6). → ADR-019 en DECISIONES.md.
- **ISS-8**: portabilidad a Rust bloqueada solo por toolchain del sandbox
  (bootstrap la reconstruye); criterio de cierre cuantificado.
- Estado: v12 intacto (ficheros nuevos); contrato HANDOFF_CONTRACT §8
  SIN cambiar (la ventana MBB es propuesta de ADR-019).

## iter-30 (2026-12-13) — rotación fractal EN EL MOTOR + subida a GitHub
- **crates/moev-core/src/rotation/**: el bucle E→B→A→D→C ya es código del
  motor, no solo modelo — WDRR por aporte con la cota 2q (pesos reales de
  credit::Rol), d-elecciones (máx ≤ ln ln n/ln d + O(1) verificada a
  n=10⁶), dedup (epoch,seq) idempotente del handoff MBB y erasure
  Reed–Solomon Cauchy GF(2⁸) con MDS exhaustivo en RS(6,4) y RS(20,12)
  sobreviviendo 8 pérdidas.
- **tests/rotation_cierre_iss8.rs**: los 4 criterios cuantificados de
  ISS-8, verdes en cargo test -p moev-core (48 tests: 38 lib + 10
  integración).
- **Subida a GitHub** (github.com/Forja-orca/MoEV): historia completa vía
  subdirectory-filter, .gitignore reforzado (target/, bundles, modelos,
  estado de sesión), LICENSE Apache-2.0 preservada del remoto, auditoría
  de secretos y tamaños antes del push.
- ISS-8 → IMPLEMENTADO (ISS-8b: ventana MBB W=2 s, pendiente). ADR-019
  estado actualizado en DECISIONES.md.

## iter-31 (2026-12-13) — reconfirmación post-reciclaje; push GitHub pendiente de permisos
- moev-core **68/68** verde y moev-consensus **9/9** verde (ci-debug, ~35 s)
  en sandbox reciclado: la rotación fractal (fair.rs WDRR cota 2q,
  two_choices ln ln n, epoch_seq dedup, erasure RS Cauchy) sigue
  confirmada dentro del conjunto del motor.
- Corrección: ci.yml traía YAML corrupto (`branches: ain]`); arreglado.
- Hallazgo: el EXCEEDED-900s de consensus en iter-30 era contención de CPU;
  el perfil ci-debug sobra presupuesto en máquina desahogada (25× margen).
- Push a GitHub bloqueado por permisos del App (403 integration): falta
  añadir Forja-orca/MoEV al alcance del App o push manual con el bundle.
  Nada del árbol cambió por ello: el bundle git lleva la historia completa.

## iter-32 (2026-12-13) — ISS-8b CERRADO: ventana MBB en el motor (integrado en la reorganización del 2026-12-14)

- `rotation/mbb.rs` (`MbbPlan` con validación μ_A+μ_B ≥ λ y W ≥
  W_min = H + 3·RTT; `MbbHandoff` con xorshift64* sin dependencias) +
  `tests/rotation_iss8b_mbb.rs` (criterios a-d). Suite moev-core:
  **75/75 verdes** (12 binarios) según `evidence/T1-iss8b-mbb.log` del
  paquete de revisión v12.
- `docs/ROTACION_FRACTAL.md` actualizado a estado iter-32 (§4 MBB
  IMPLEMENTADO, ISS-8b cerrado).
- Origen de las piezas: solo existían como fragmentos de revisión pública
  (repo Forja-orca/MoEV, `review/v12/engine/`, commit `fd83e2a`); nunca
  se commitearon a la historia del motor. Integradas byte-a-byte (LF) en
  la reorganización del workspace del 2026-12-14.
- Pendiente: `HANDOFF_CONTRACT.md` §8.1 (ver ISSUES.md, ISS-8).

## iter-33 (2026-12-13) — cierre científico de los 5 dolores + Regla del 1% (integrado en la reorganización del 2026-12-14)

- `tests/iter33_dolores_cierre.rs`: D1 ley del buffer (pérdida =
  (λ·H−C)⁺, pendiente −1 exacta), D1b frontera neta μ_A+μ_B ≥ λ (pico
  ≈ ε·λ·(W−H)), D2 t_verif MEDIDA (7,87 ms/op, 500 muestras) →
  `T_VERIF_REF_S` pasa de constante-cero a cota de 10 ms con guard
  anti-regresión, D3 WDRR ON-OFF heterogéneo (cota 2q en su dominio),
  D4 cap de shards por dominio de fallo ≤ r, D5 ledger sobre TCP loopback
  real (dos hilos, framing canónico, replay inyectado por el cable).
- `mbb.rs` (actualización): `T_VERIF_REF_S` 0,0 → 0,01 (cota medida;
  H = 1,06 s, W_min = 1,51 s, λ·H = 10.600). Comentarios de
  `rotation_iss8b_mbb.rs` actualizados (sin cambios de semántica).
- `scripts/oraculo_iter33.py` + `docs/ITER33_INFORME.md` + evidence
  (`evidence/T1-oraculo-iter33.log`, `evidence/T2-T3-tests.log`). Suite
  moev-core: **81/81 verdes** (13 binarios) según el paquete.
- Origen de las piezas: paquete sellado
  `moev-iter33-dolores-regla1porciento.zip` (MANIFEST.sha256 copiado a
  `evidence/iter33-paquete-MANIFEST.sha256`); nunca commiteadas a la
  historia del motor. Integradas en la reorganización del 2026-12-14.
