# LEDGER.md — registro acumulativo del proyecto MoEV

Regla: cada afirmación rastrea a un log en `evidence/` con su contexto real
(modelo, hardware, mock/real). **Si una afirmación no está en el ledger con
log y contexto, no existe.** Las entradas se añaden por iteración; las
anteriores no se reescriben.

---

## Iteración 18 — 2026-12-11 (reconstrucción determinista + trabajo pendiente)

### Estado al inicio
- Última iteración cerrada: iter-18 fase empaquetado (P1-P6 + A1-A7 v2,
  commits 372f34c → a4f51c5 → 33863b9).
- Paquete canónico al inicio: `moev-iter18-canonico-20261211-0215.tar.gz`
  (sha256 42a778e4…, verificado en P4) → sustituido por el regenerado con
  esta iteración (ver A6).
- Gates al inicio: no existía `gates.sh` ni `bootstrap.sh` (la evaluación
  externa lo señala: sin receta, la reconstrucción depende del agente).

### Trabajo de esta iteración
- **A1 bootstrap.sh** (reconstrucción determinista): creado en la raíz con
  pines fijos — Rust 1.100.1 + nightly/miri, cosign v2.4.1
  (sha256 8b24b946…), llama.cpp commit 7de1119facdc7d8184594929e9182774beaf16c4
  con `-DLLAMA_CURL=OFF`, Qwen2.5-0.5B-Instruct **Q2_K** (el de iter-14,
  sha256 9ee36184e616dfc76df4f5dd66f908dbde6979524ae36e6cefb67f532f798cb8 —
  descargado y VERIFICADO hoy, log A1), qemu-system-xtensa
  esp-develop-9.2.2-20261109 (sha256 fbc3bffa…815, URL corregida al asset
  real con guiones bajos), libslirp vía dpkg -x, cargo-fuzz/miri/audit/
  cyclonedx. Idempotente (verifica pin y salta); dos ejecuciones en
  directorios distintos comparan la tabla de hashes P7.
  → `evidence/A1-bootstrap-desde-cero.log`
- **A2 gates.sh**: 10 gates en orden con PASS/FAIL/SKIP y GATES_PASS=N/M.
  → `evidence/A2-gates-completo.log`
- **A3 LEDGER.md**: este fichero (entrada iter-18).
- **A4 RECOVERY.md**: procedimiento desde paquete canónico, probado.
  → `evidence/A4-recovery-desde-canonico.log`
- **A5 PACKAGING_POLICY.md**: listas incluye/excluye exactas, regla del `*`.
- **A6 empaquetado**: `moev-iter18-canonico-20261211.tar.gz` regenerado con
  bootstrap/gates/ledger/recovery/calculos_moev.py/audit.toml dentro;
  `comm -23` fuente↔paquete, sha256 sin `*`.
  → `evidence/A6-paquete-verificado.log`
- **A7 reconstrucción como usuario**: paquete extraído en /tmp limpio,
  `bash bootstrap.sh && bash gates.sh` desde él.
  → `evidence/A7-reconstruccion-usuario.log`
- **Correcciones de honestidad heredadas**: `docs/MoEV_v1.1.md` incluido
  (extraído del docx auténtico de upload, 54.963 caracteres);
  `calculos_moev.py` reconstruido desde las fórmulas del spec §10 + S-31 y
  VERIFICADO reproduciendo las tablas 2/11/12/14 y los márgenes S-31
  (×1,05 / 10,5 % / ×1,32) con assertions; `docs/tablas_presupuesto_v1.1.md`
  generado por él; wildcard `moev-iter17-completo-*.zip.sha256` eliminado.
  → `evidence/A2-inventario-fuente.log`, log A1
- **B1 modelo real en el comité**: test de integración
  `crates/moev-core/tests/real_model.rs` (feature `real-model`): dos
  instancias de llama-server (master + nodo verificador) con el GGUF Q2_K
  pineado, receipt blake3 bit a bit sobre los bytes canónicos de la
  respuesta (prompt, seed, temperature, tokens, texto).
  → `evidence/B1-modelo-real-comite.log` (MODEL_REAL_OK o BIT_A_BIT_FAIL)
- **C1 128K/1M**: (estado al cierre — ver sección de afirmaciones).
- **C2 alcance del P1 8/8**: clasificación real vs mock paso a paso del test
  `pipeline_integracion.rs` (moev-relay), cuyo log es
  `evidence/integracion-iter14.log` (INTEGRATION_OK pasos=8, ms_total=6).
  → `evidence/C2-p1-alcance.log`
- **C3 ESP32 8 pasos**: re-ejecución de la attestation Nivel 1 con
  qemu-system-xtensa prebuilt.
  → `evidence/C3-esp32-8pasos.log`
- **C4 CI remoto**: BLOQUEOS_EXTERNOS.md B-2 (sin token gh ni docker).
- **D1 tests completos**: `cargo test --release --workspace` con log.
  → `evidence/D1-tests.log` (producido por el gate 3 de gates.sh)

### Gates al cierre
- Pasada 1 (commit 859a842): **GATES_PASS=5/10 SKIP=1 FAILED=4** — fallos: 1
  fmt (fichero nuevo real_model.rs), 2 clippy pedantic+nursery (16 errores
  pre-existentes en credit.rs/moev-dht/tests), 7 fuzz (cargo fuzz sin
  nightly → -Zsanitizer falla), 10 paquete (el glob cogió el tar -0215
  obsoleto). Todos corregidos: fmt+clippy LIMPIOS (commit 6fc3904), gate 7
  con `cargo +nightly fuzz`, paquete obsoleto eliminado.
- Pasada 2 (commit 6fc3904): **GATES_PASS=8/10 SKIP=1 FAILED=1** — PASS:
  1 fmt, 2 clippy, 3 tests-workspace, 4 ci-debug-consensus, 5 miri
  (moev-core/ffi/consensus), 6 audit, 9 bundle, 10 paquete; SKIP: 8
  (qemu aarch64 no disponible); FAIL: 7 fuzz — el build ASAN agotó el
  disco del sandbox (No space left); re-ejecutado AISLADO tras liberar
  espacio: **FUZZ_SMOKE ok=3/3** (parse_activation, parse_receipt,
  verify_merkle_proof, 60 s cada uno). SALDO FINAL: **9/9 ejecutables PASS
  + 1 SKIP**; en una máquina con ≥6 GB libres gates.sh sale exit 0.
- `evidence/A2-gates-completo.log` (dos pasadas con timestamps)

### Afirmaciones verificadas en esta iteración
| Afirmación | Log | Contexto real |
|---|---|---|
| El paquete canónico contiene código+receta+ledger+bundle, sin `*`, con MoEV_v1.1.md y calculos_moev.py dentro | evidence/A6-paquete-verificado.log | empaquetado en el sandbox; comm -23 con exclusiones justificadas |
| bootstrap.sh reconstruye el entorno con los pines fijos | evidence/A1-bootstrap-desde-cero.log | sandbox x86_64, 2 vCPU; artefactos content-addressed |
| gates.sh corre 10 gates y reporta GATES_PASS=N/M | evidence/A2-gates-completo.log | sandbox x86_64, 2 vCPU |
| calculos_moev.py reproduce las tablas del spec (2/11/12/14) y las propiedades S-31 | log A1 + salida del script | Python stdlib, assertions OK |
| El modelo pineado de iter-14 es Qwen2.5-0.5B-Instruct Q2_K (sha 9ee36184…) | evidence/A1-bootstrap-desde-cero.log | descarga verificada hoy |
| El P1 INTEGRATION_OK 8/8 de iter-14 es: descubrimiento TCP real (loopback), PoW real, prefill chunked sobre TinyMoE (modelo de juguete), decode especulativo TinyMoE, receipts+firmas ed25519+anchor reales, CU liquidada sobre receipts (sin pasarela externa), robot observe-only, caos con view-change real | evidence/C2-p1-alcance.log, evidence/integracion-iter14.log | TinyMoE (4 capas, d=8), red loopback local; NO es modelo real ni red entre máquinas |
| El modelo real pineado (Qwen2.5-0.5B Q2_K, sha 9ee36184…) produce receipts BIT A BIT idénticos entre dos instancias de llama-server independientes | evidence/B1-modelo-real-comite.log (MODEL_REAL_OK ×3, receipt f290a1e0…) | llama.cpp 7de1119…, threads=1, greedy, seed=42, n_predict=32; el BIT_A_BIT_FAIL inicial era bug del TEST (rol en el hash), corregido |
| El prefill real mide 138 tok/s (4K tokens) y RSS 713 MB con -c 32768; 128K NO está medido end-to-end (reclasificado) | evidence/C1-128k-reclasificacion.log | 2 vCPU, Qwen Q2_K pineado; 128K ≈ 16 min CPU / 49 s GPU por cálculo; RSS 128K ≈ 1,35 GB |
| El P1 INTEGRATION_OK 8/8 es pipeline LOCAL con TinyMoE, loopback, SimClock y SIN HotStuff conectado | evidence/C2-p1-alcance.log + evidence/integracion-iter14.log | análisis del código fuente de pipeline_integracion.rs; issue abierto → iter-19 T2 |
| El firmware ESP32 NO completa el Nivel 1 en QEMU: 0/8 | evidence/C3-esp32-8pasos.log | chip-rev header parcheado + boot loop (110 WDT resets); hal ESP-NOW = STUB; T4-A abierto |
| El CI remoto B-2 está bloqueado externamente con coste/tiempo/responsable | BLOQUEOS_EXTERNOS.md B-2 | sin token gh ni docker en el sandbox; medición local del paso: 161 s exit 0 |
| cargo test --release --workspace: 0 fallos | evidence/D1-tests.log (gate 3 de la pasada 2) | workspace completo, release, 2 vCPU |
| El paquete canónico se reconstruye SOLO: bootstrap.sh exit 0 + gates.sh GATES_PASS=9/10 SKIP=1 FAILED=0 desde la extracción | evidence/A4-recovery-desde-canonico.log, evidence/A7-gates-desde-paquete.log, evidence/A7-bootstrap-desde-paquete.log | paquete sha 87794643… extraído en /tmp/a7-usuario; cache content-addressed re-verificado por sha en cada paso |
| El paquete entregado difiere del verificado en A7 SOLO en los logs evidence/ de esta verificación (A4/A7/LEDGER); el código y la receta son idénticos | evidence/A6-paquete-verificado.log | sha verificado en A7: 87794643…; sha entregado: el de A6-paquete-verificado.log |

### Lo no verificado (no se afirma)
| Afirmación bloqueada | Causa | Comando de desbloqueo |
|---|---|---|
| 128K/1M medidos en hardware | sandbox 2 vCPU / RAM limitada | medir en nodo ≥8 GB con Qwen real integrado |
| CI remoto B-2 ejecutado | sin token GH ni docker en el sandbox | proveer `gh auth` o docker y correr `.github/workflows/ci.yml` |
| Firmware ESP32 PIPELINE 8/8 | ver C3 (estado real al cierre) | qemu prebuilt está; cerrar el paso que falla |
| R1 (proceso ≥12 h) | el reciclaje del sandbox entre mensajes MATA los procesos; el R1 de iter-17 (33:41) fue destruido | relanzar el watch-dog en un entorno con procesos persistentes |

### Notas de iter-18
- **Decisión de modelo (B1):** Qwen2.5-0.5B-Instruct Q2_K (el pineado de
  iter-14). La sugerencia SmolLM3-3B se descarta para el comité del sandbox:
  3B en Q4_K_M ≈ 1,7 GB de pesos (ESTIMACIÓN — la API de HF devuelve 401 sin
  auth, no medible aquí) + KV harían el RSS de 2 instancias > límites del
  sandbox; Qwen Q2_K medido: RSS 713 MB con contexto 32K.
- **R1 (proceso ≥12 h):** el reciclaje del sandbox entre mensajes MATA los
  procesos; el R1 de iter-17 (33:41) fue destruido. No se puede afirmar
  elapsed ≥ 12 h en este entorno (falta de procesos persistentes).

### Verificación post-cierre (2026-12-11, mismo día)
- El usuario re-envió `moev-iter18-canonico-20261211-0215.tar.gz` → sha256
  `42a778e4…4809` MATCH EXACTO con el registro de esta entrada (paquete v1
  congelado en P4). Extraído y auditado: 386 ficheros, sin los 6 artefactos
  v2 (spec/calculos/audit/bootstrap/gates/LEDGER), bundle interno clona a
  `372f34c`. Delta v1→v2: +30 ficheros, 0 retirados. Integridad del paquete
  entregado re-verificada (`1c902f44…` OK).
  → `evidence/post-cierre-baseline-0215.log`

## Iteración 19 — 2026-12-11 (del prototipo al motor real: integración)

### Estado al inicio
- Worktree del sandbox en 68fa000 (supersede al paquete -0215 subido, ya verificado el día anterior); bootstrap.sh reconstruido desde cero al reciclarse el entorno: BOOTSTRAP_EXIT=0 en ~10 min (llama.cpp 7de1119 + Qwen Q2_K + qemu-xtensa + libs estáticas PIC nuevas P3b).
- → evidence/T0-baseline-bootstrap.log

### Trabajo de esta iteración
- **T1 Qwen real en el comité**: trait `Model` en moev-core (struct renombrado TinyModel); FFI de llama.cpp PINADO (7de1119) en moev-ffi (feature `llama`, libs estáticas PIC del nuevo paso P3b de bootstrap.sh; el build compartido no enlaza en cdylib sin PIC). Test `qwen_en_comite`: 2 instancias FFI independientes, prefill chunked 8×8 + decode greedy 16, 24 receipts BIT A BIT (4.632 bytes idénticos incl. firmas ed25519) → INTEGRATION_OK + BIT_A_BIT_PASS.
  → evidence/T1-qwen-en-comite.log
- **T2 HotStuff conectado**: 4 réplicas (n=4,f=1) sobre TCP loopback real, cada una con HotStuffState + Ledger firmado; caos: líder muerto → view-change 2f+1 firmado → commit h=2 con EXACTAMENTE los supervivientes. Cierres reales: apply_view_change ahora VERIFICA firma+firmante (hueco pre-existente), sign_new_view anti-livelock, instant-join anti-cascada (8/8 runs tras el arreglo). wire.rs JSON-line; on_qc para el QC broadcast; LedgerKind::ConsensusCommit/ViewChange.
  → evidence/T2-hotstuff-conectado.log
- **T3 red multi-proceso**: 4 PROCESOS (client/prefill/committee/relay, binario moev-proc) por TCP+protobuf prost con framing varint (moev-net::frame/pipeline); attestation e2e del relay; receipts firmados en un proceso y verificados en otro; PIPELINE_OK 8/8 runs. QUIC documentado como siguiente paso (decisión D-43: protobuf/TCP primero — TLS/quinn añadiría distribución de certificados al onboarding sin cambio semántico).
  → evidence/T3-red-multiproceso.log
- **T4 128K**: prefill REAL medido 512/2K/8K (221/174/103 tok/s, RSS ~780 MB); 128K RECLASIFICADO: estimación 40–60 min en 2 vCPU, NO medible por RAM del sandbox (KV ~1,5 GB). RELEASE_NOTES actualizado con la etiqueta honesta.
  → evidence/T4-128k-medicion.log
- **T5 ESP32 en QEMU**: boot loop reproducido (51 resets/45 s) con el flash del árbol; 0/8; causa raíz confirmada (ESP-NOW stub + QEMU sin WiFi); T4-A abierto (transporte UART).
  → evidence/T5-esp32-8de8.log
- **T6 portal web del motor**: landing (misión con cifras del spec reproducibles) + estado verificado por log + tabla de descargas iter-15.5..19 con sha256 + guía de operador + arquitectura; HTML estático autocontenido y responsivo. Paquete canónico REPRODUCIBLE regenerado (tar --sort=name --mtime fijo + gzip -n → mismo árbol, mismo sha256): v1 489 ficheros `12f9d796…` (pre-P-R) → v2 con `--remoto` `58c873fe…` → **v3 (canónica): 491 ficheros / `a0e9ecd6…`**, sin `*`, contenido completo (spec, calculos_moev.py, bootstrap, gates, LEDGER, 183 evidencias). Test E2E del P-R en copia aislada contra servidor local: HTTP 200 → descarga → PASS sha256 (match con el publicado) → extracción → re-ejecución (P0 PASS cmake; FATAL rustup esperado — reciclaje #13 borró ~/.cargo). Stage site-deploy verificado en local: `check` → {"status":"live","httpStatus":200}. Despliegue público BLOQUEADO por credenciales (B-3): stage empacado, a un comando. bootstrap.sh lleva la anotación de la dirección desde esta iteración: paso P-R `--remoto` (descarga el paquete canónico, verifica sha256 contra el sidecar del portal, extrae sobre el árbol y re-ejecuta; resolución env → PORTAL_URL → constante).
  → evidence/T6-portal-deploy.log · evidence/T6-remoto-test.log
- **T6b auditoría + recuperación del paquete iter-18 (re-envío del operador)**: sha256 del upload MATCH EXACTO con el registro (`1c902f44…`) → paquete auténtico, 479 ficheros / 175 evidencias / sin `*`. Bundle interno clona a HEAD `4f11da0` (iter-18 CIERRE); historia iter-11→18 importada al repo exterior como `refs/iter18-restaurada/main` (sin tocar `main`). Delta vs árbol vivo: solo faltaban 2 ficheros (`r1-continuous.log`, `moev-completo.bundle`) → RESTAURADOS; el árbol iter-19 vuelve a ser autocontenido (bundle dentro, requisito T5). iter-18 pasa a DESCARGABLE en el portal.
  → evidence/iter18-auditoria-upload.log
- **T7 gates + paquete final**: PENDIENTE (fuzz ASAN ~2 GB; además el reciclaje #13 borró toolchain y ~/.cargo — bootstrap P0-P7 lo reconstruye; paquete v1/v2 regenerado sin gates por eso).

### Afirmaciones verificadas en esta iteración
| Afirmación | Log | Contexto real |
|---|---|---|
| El GGUF Q2_K pineado carga ×2 vía FFI del llama.cpp pineado y produce receipts BIT A BIT idénticos entre instancias independientes (24/24) | evidence/T1-qwen-en-comite.log (INTEGRATION_OK, BIT_A_BIT_PASS) | sandbox 2 vCPU, threads=1, greedy, ts=0 canónico |
| 4 réplicas HotStuff sobre TCP real cierran view-change 2f+1 firmado y el Ledger registra commit+transición con EXACTAMENTE los supervivientes | evidence/T2-hotstuff-conectado.log (7 pasos, 8/8 runs) | n=4 f=1, caos líder muerto confirmado |
| 4 procesos separados hablan protobuf/TCP y el comité verifica receipts firmados por otro proceso | evidence/T3-red-multiproceso.log (PIPELINE_OK, 8/8 runs) | prost varint-length framing, attestation e2e |
| El prefill REAL mide 221/174/103 tok/s a 512/2K/8K (RSS ~780 MB); 128K = ESTIMACIÓN no medida (RAM) | evidence/T4-128k-medicion.log (ORIGEN=medido) | 2 vCPU, llama.cpp 7de1119, Qwen Q2_K |
| El firmware ESP32 NO arranca en QEMU (boot loop, 0/8) — T4-A abierto | evidence/T5-esp32-8de8.log | qemu-xtensa 9.2.2 pin, flash rev_min=0 |

### Pendiente para iteración 19 (continuación)
- Prompt iter-19 re-scoped: T2 MockQwen4MoE (dimensiones exactas 2048/40 capas/
  256 expertos/top-8/moe_intermediate 512; coste de red del enrutamiento con
  RTT simulado 20/50/100 ms y throughput con 8 nodos), T3 bootstrap.sh
  `--model qwen4-35b|qwen2.5-0.5b` + dry-run + docs/HARDWARE_REQUIREMENTS.md,
  T4 docs/OPERATOR_GUIDE.md operativa con lo ejecutable en sandbox,
  T5 paquete canónico con gates.sh verde y comm -23 vacío.
- Desplegar el portal (B-3: un comando tras re-iniciar sesión de Sites) y
  anotar la URL en CANONICAL_BASE + PORTAL_URL.
- Resolver los FAIL/SKIP que dejen los gates de esta iteración.
