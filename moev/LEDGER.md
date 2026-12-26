# LEDGER.md — registro acumulativo del proyecto MoEV

Regla: cada afirmación rastrea a un log en `evidence/` con su contexto real
(modelo, hardware, mock/real). **Si una afirmación no está en el ledger con
log y contexto, no existe.** Las entradas se añaden por iteración; las
anteriores no se reescriben.

> **Nota de lectura** (iter-23 T2): los logs de `evidence/` de iter-1 a
> iter-17 **preceden** a la regla epistémica estricta (iter-18 en adelante).
> Se leen exclusivamente con el contexto de su iteración (qué se había
> verificado entonces, qué mocks había, qué reglas no existían aún). Las
> afirmaciones públicas posteriores a iter-18 siguen la regla "solo se afirma
> con log + contexto real".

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

## Iteración 20 — 2026-12-12 (empalme de historia, perfiles de hardware, MockQwen4MoE)

### T0 reparación de árbol tras reciclaje #14 + empaquetado inmune a modos
- Efectos del reciclaje MEDIDOS: 373 ficheros quedaron a modo 755 (diff vs HEAD solo de modo, 0
  inserciones/borrados), desaparecieron del disco `moev-completo.bundle`, `evidence/r1-continuous.log`
  y ambos paquetes canónicos, y `~/.cargo` fue borrado. Reparación: bundle + r1 extraídos del paquete
  iter-18 re-enviado (upload re-verificado: sha256 `1c902f44…`, MATCH con sidecar), paquete iter-18
  re-copiado del upload, modos restaurados a los de HEAD (71 ficheros). Bundle re-verificado:
  `git bundle verify` → HEAD `4f11da0`, "The bundle records a complete history".
- Hallazgo + decisión (D-44): el v4 `b8da7712…` se había construido desde el árbol con los modos 755
  del reciclaje; normalizado el árbol a 644, el MISMO contenido produce otro hash → la reproducibilidad
  byte a byte dependía de los modos del worktree, que el sandbox altera en cada reciclaje. Corregido
  de raíz en la receta: `tar --mode=a-x,u+rwX,go+rX,go-w` (ficheros 644, directorios 755 DENTRO del
  paquete). PRUEBA A/B/C sobre el mismo contenido: árbol 644 → `d3585b17…`, árbol todo-755 →
  `d3585b17…`, árbol modos-HEAD → `d3585b17…` (idénticos) → empaquetado inmune a chmod. El paquete
  iter-19 queda regenerado como **v4.1 `d3585b17…`** (mismo contenido que v4; sidecar y portal
  actualizados).
  → evidence/T0-reparacion-arbol-iter20.log

### Trabajo de esta iteración
- **T1 empalme**: merge `-s ours` de `refs/iter18-restaurada/main` (4f11da0, iter-18 CIERRE) a
  main — historias relacionadas (base ca1a71d); las 46 líneas de theirs inspectadas una a una y
  TODAS superadas por iter-19 (API `Model` como struct pre-trait rename, "Pendiente iter-19"
  viejo del LEDGER, sidecar 87794643 pre-v2); árbol resultante SIN cambios (git diff HEAD^1 HEAD
  = 0 líneas) y 4f11da0 alcanzable como ancestro de main.
  → evidence/T1-empalme.log · commits cd18919 (T0) + 9805c05 (merge)
- **T3 MockQwen4MoE**: dimensiones de Qwen4-35B-A3B (hidden 2048 / 40 capas / 256 expertos /
  top-8 / moe_intermediate 512); token→experto 8.192 B, experto→coordinador 2.048 B, 9 mensajes/
  token; serialización 8 KB = 10,6 µs; latencia por token con 8 expertos EN PARALELO (hilos
  reales): 33,5 / 64,8 / 109,8 ms (1-RTT) y 56,9 / 114,8 / 208,7 ms (2-RTT conservador) a RTT
  20/50/100 ms; throughput con pipeline de 8 nodos ≈ 230 / 118 / 74,6 tok/s. **ROUTING_VIABLE**
  (208,7 ms < umbral 500 ms con RTT 100 ms). El repo Qwen/Qwen4-35B-A3B existe en HF (200).
  → evidence/T3-mock-qwen4-routing.log
- **T4 Ternary-Bonsai-2-9B Q2_0**: **BONSAI_LOAD_SKIP** — regla del prompt ejecutada ANTES de
  descargar: df -h 7,9 GB libres (OK) pero free -h 3,9 Gi total (< 6 GB exigidos) → no se
  descarga, BLOQUEO EXTERNO B-4 con coste/tiempo/responsable. Pin OFICIAL verificado por API HF
  SIN descargar: repo prism-ml/Ternary-Bonsai-2-9B-gguf (base Qwen3.5-9B), fichero
  Ternary-Bonsai-2-9B-Q2_0.gguf = 2.556.640.128 B (2,56 GB, cifra del prompt confirmada),
  sha256 del SHA256SUMS del propio repo `1f884aa5…`. Perfil `standard` preparado en bootstrap.sh
  con verificación RAM/disco previa. T5 bit a bit con Bonsai: N/A condicionado a B-4.
  → evidence/T4-bonsai-carga.log · BLOQUEOS_EXTERNOS.md B-4
- **T7 documentación de operador**: docs/HARDWARE_REQUIREMENTS.md (tabla EXACTA de 3 perfiles con
  ORIGEN por dato: medido / HF-verificado / referencia externa) + docs/OPERATOR_GUIDE.md
  REESCRITA (elegir perfil con --dry-run, instalar, verificar integridad, `scripts/moev status`,
  red multi-proceso moev-proc, aportar/saldo CU, perfil high como referencia externa; la guía
  iter-14 se conserva comprimida en §8) + scripts/moev (status sin cargo: modelo+sha, pin llama,
  toolchain, RAM/disco, gates) — bash -n OK y status ejecutado con captura.
  → evidence/T7-guia-operador.log
- **T2 re-verificación de T1 iter-19 (estado incierto del prompt → VERIFICADO)**: el test del
  comité con Qwen2.5-0.5B REAL vía FFI pasó completo: INTEGRATION_OK pasos=6, 2 instancias FFI
  reales (n_ctx=512, carga 470 ms), prefill chunked 8×8 → 24 receipts firmados, el nodo reproduce
  24/24 BIT A BIT (4.632 bytes), decode greedy 16 bit a bit, cadenas verificadas en ambas
  direcciones — BIT_A_BIT_PASS (5,76 s). En el camino se detectó y corrigió una REGRESIÓN: el P3b
  de bootstrap.sh había perdido el flag PIC de iter-19 (R_X86_64_PC32 al enlazar la cdylib) →
  restaurado `-DCMAKE_POSITION_INDEPENDENT_CODE=ON` y estáticas reconstruidas.
  → evidence/T2-qwen-en-comite-iter20.log
- **T6 bootstrap con tres perfiles**: `--model tiny|standard|high` + `--dry-run` con plan completo
  y veredictos RAM/disco VIVOS del equipo; el guard se repite EN REAL en P5 justo antes de
  descargar — probado con `standard`: P0-P4 SKIP por idempotencia y P5 → `FATAL: B-4: RAM 3.9 GB
  < 6 GB … NO se descarga` con exit real 1 (verificado sin tubería; $CACHE/models sigue sin el
  bonsai). Pin oficial del bonsai integrado; `high` con PENDIENTE_VERIFICAR (401 anónimo);
  `--remoto` preserva el perfil y apunta ya al paquete iter-20.
  → evidence/T6-bootstrap-perfiles.log
- **T8 paquete canónico v5**: `moev-iter20-canonico-20261212.tar.gz` — mismo árbol de esta
  iteración (T0-T7 + esta evidencia), empaquetado REPRODUCIBLE con `--mode` (D-44): 450 ficheros
  (192 evidencias + 258 fuente), bundle git DENTRO, sin `*` en nombres, con docs/MoEV_v1.1.md y
  calculos_moev.py. comm -23 (fuente, sin regenerables de política: target/, *.gguf, models/,
  flash-img.bin) = 0; el disco tenía 55 ficheros regenerables de esta sesión que la política
  excluye (era la primera vez que se empaquetaba tras compilar). sha256 en el sidecar junto al
  tar y en el portal (el paquete no puede contener su propio hash).
  → evidence/T8-paquete-v5.log

### Afirmaciones verificadas en esta iteración
| Afirmación | Log | Contexto real |
|---|---|---|
| `main` contiene la historia completa iter-11→18 (4f11da0 ancestro) con el árbol SIN cambios | evidence/T1-empalme.log (diff HEAD^1 HEAD = 0 líneas) | merge -s ours tras inspeccionar las 46 líneas de theirs (todas superadas) |
| El enrutamiento MoE de Qwen4-35B-A3B es **VIABLE**: 208,7 ms/token con RTT 100 ms (< 500 ms) y ~74,6 tok/s con pipeline de 8 nodos | evidence/T3-mock-qwen4-routing.log (ROUTING_VIABLE, 4/4 tests) | mock con hilos reales + RTT simulado; serialización 8 KB = 10,6 µs |
| El comité reproduce BIT A BIT un modelo REAL vía FFI: INTEGRATION_OK, 24/24 receipts idénticos (4.632 B) | evidence/T2-qwen-en-comite-iter20.log (BIT_A_BIT_PASS) | Qwen2.5-0.5B Q2_K, 2 instancias, n_ctx=512, threads=1/greedy/seed fija |
| bootstrap.sh verifica RAM/disco ANTES de descargar: perfil standard → FATAL exit 1 SIN descargar en el sandbox | evidence/T6-bootstrap-perfiles.log ([5], exit_real_standard=1) | guard duplicado en dry-run y P5; regla B-4 del prompt |
| El empaquetado canónico es inmune al chmod del worktree (reciclaje-proof) | evidence/T0-reparacion-arbol-iter20.log (A==B==C d3585b17) | --mode=a-x,u+rwX,go+rX,go-w; árboles 644/755/mixtos → mismo paquete |
| El pin del perfil standard es el OFICIAL del repo HF (no inventado) | evidence/T4-bonsai-carga.log ([3]) | SHA256SUMS de prism-ml/Ternary-Bonsai-2-9B-gguf consultado por API: 1f884aa5…, 2.556.640.128 B |

### Pendiente para iteración 20 (continuación)
- B-3: desplegar el portal (1 comando tras re-login de Sites) y anotar la URL en
  CANONICAL_BASE + PORTAL_URL (el stage ya lleva iter-19 v4.1 + iter-20 v5).
- ISS-6: wiring FFI de Ternary-Bonsai (feature `bonsai`) en un nodo ≥6 GB RAM (B-4).
- T4-A ESP32 (transporte UART) sigue abierto; gates completa (fuzz ASAN) en nodo con más RAM.
- Fuente GGUF verificable para el pin del perfil high (Qwen4-35B-A3B IQ2_S; los repos -GGUF
  devuelven 401 anónimamente).

## Iteración 21 — 2026-12-12 (determinismo cross-hardware, mock realista, cierre de bloqueos)

### Trabajo de esta iteración
- **T1 determinismo cross-hardware**: x86_64 nativo vs aarch64 (musl estático + rust-lld) bajo
  QEMU user 10.0.13 (dpkg -x, patrón libslirp; sin instalación system-wide) — el MISMO flujo
  (comité + TinyMoE + 4 receipts firmados) produce receipts IDÉNTICOS byte a byte. El test
  ENCONTRÓ DOS BUGS REALES de portabilidad antes de pasar: (a) raíces de receipts sobre f32
  crudo → `serialize_int8` (§11.3/S-34); (b) `ts` de PARED (`Instant::now`) dentro del cuerpo
  FIRMADO → reloj LÓGICO de tick fijo (§8.1). Además: `mul_add` explícito en la matemática
  compartida (fma correctly-rounded en toda ISA). Todo documentado como **ADR-014**.
  Regresión: 40 tests core verdes; FFI/Qwen re-verificado BIT_A_BIT_PASS con hash INVARIANTE
  `74312d71…` (su dominio canónico `moev-qwen-state-v1` no cambia). La capa FFI/Qwen
  cross-arch (llama aarch64) queda B-5.
  → evidence/T1-cross-hardware.log
- **T2 mock realista**: Zipf(1.15) sobre 256 expertos (p(e1)=0.230, top-8 = 55,6% de
  activaciones) + colas por nodo (1 llamada/RTT, FIFO) — determinista (SplitMix64).
  p50=200 ms, p99=400 ms < 500 ms → **ROUTING_VIABLE_REALISTA**; PERO el throughput colapsa
  74,6 → 6,5 tok/s (nodo caliente: 1,53 llamadas/token serializan) — 16 nodos: p99 300 ms y
  8,7 tok/s; réplica ESTÁTICA top-16 marginal (6,8). ISS-7: réplica ADAPTIVA. Fuente empírica
  futura evaluada SIN descargar: DavidAU/Qwen2.5-MOE-2X1.5B (API 200; exige llama
  instrumentado).
  → evidence/T2-mock-realista.log
- **T3 pin del perfil high**: **PIN_PENDING** — el repo del prompt
  ISTA-DASLab/Qwen4-35B-A3B-GSQ-RCO-GGUF EXISTE y es público (API 200), pero el IQ2_S va en
  2 partes y SOLO la parte 1 está publicada (parte 2 → 404; sin SHA256SUMS). Parte 1 pineada
  por metadatos LFS: `d7d93422…` (13,39 GB). Mirrors bartowski/mradermacher → 401 anónimo.
  Desbloqueos en B-6; `bootstrap.sh --model high` mantiene el guard (no descarga nada sin
  sha completo; dry-run verificado).
  → evidence/T3-pin-high.log
- **T4 B-2 CI remoto**: **B2_BLOCKED** re-verificado (git remote VACÍO, sin gh/docker/tokens);
  comando de desbloqueo + responsable + fecha en B-2 y en el log. No se reintenta (regla 5).
  → evidence/T4-b2.log
- **T5 test de aceptación**: tests/acceptance/real-hardware.sh — **ACCEPTANCE_TINY_PASS**
  (6/6: bootstrap 16 PASS/SKIP + comité FFI bit a bit 24/24 + 10 tokens ×2 idénticos +
  status legible) y **ACCEPTANCE_STANDARD_SKIP** vía B-4 (exit 0 — el guard NO es un fallo).
  Dos bugs del propio script corregidos y documentados. Listo para el primer portátil
  con ≥6 GB RAM.
  → evidence/T5-acceptance-sandbox.log
- **T6 contenido del paquete v5**: **PAQUETE_COMPLETO** — 9/9 requeridos (spec, calculos,
  bundle, docs hardware/guía, bootstrap, gates, LEDGER, RELEASE_NOTES) + 192 evidencias +
  sin '*'.
  → evidence/T6-contenido-paquete.log
- **T7 B-3**: sin reintentar; BLOQUEOS_EXTERNOS lleva el comando exacto, el criterio de
  desbloqueo (URL → CANONICAL_BASE + PORTAL_URL → regenerar paquete), responsable y 2 min;
  el stage (reconstruido y live en iter-20 T9) se sincroniza con v6 en T8 de esta iteración.
- **T8 paquete canónico v6**: `moev-iter21-canonico-20261212.tar.gz` — árbol iter-21 completo,
  receta `--mode` (D-44) + exclusiones de política; bundle git DENTRO, sin '*', comm -23
  vacío sobre fuente sin regenerables. sha256 en el sidecar y en el portal (los conteos
  exactos de ficheros/evidencias están en evidence/T8-paquete-v6.log — el paquete no puede
  contener su propio hash).

### Afirmaciones verificadas en esta iteración
| Afirmación | Log | Contexto real |
|---|---|---|
| Los receipts de la capa core son IDÉNTICOS entre x86_64 y aarch64-QEMU (4/4 byte a byte) | evidence/T1-cross-hardware.log (CROSS_HW_PASS) | tras ADR-014: Int8-roots + mul_add explícito + reloj lógico; 2 bugs reales encontrados y corregidos |
| El enrutamiento con hotspots cabe en latencia (p99 400 ms < 500 ms) pero NO escala en throughput (6,5 vs 74,6 tok/s del mock uniforme) | evidence/T2-mock-realista.log (ROUTING_VIABLE_REALISTA + ISS-7) | Zipf(1.15); 16 nodos mejoran a p99 300 ms / 8,7 tok/s |
| El IQ2_S del repo público del prompt está INCOMPLETO (solo parte 1 de 2; parte 2 → 404) | evidence/T3-pin-high.log (PIN_PENDING) | parte 1 pineada por LFS `d7d93422…`; mirrors gated → 401 |
| El workflow ci.yml NUNCA se ejecutó (repo sin remote) y no hay gh/docker/token | evidence/T4-b2.log (B2_BLOCKED) | lo único verificado sigue siendo N1.b local (161 s, exit 0) |
| Un operador verifica MoEV end-to-end con UN comando (tiny) y el guard B-4 frena standard SIN descargar | evidence/T5-acceptance-sandbox.log (ACCEPTANCE_TINY_PASS 6/6 + ACCEPTANCE_STANDARD_SKIP) | tests/acceptance/real-hardware.sh |
| El paquete v5 contiene TODO lo necesario | evidence/T6-contenido-paquete.log (PAQUETE_COMPLETO) | 9/9 + 192 evidencias + bundle + sin '*' sobre sha256 8e88b078… |

### Pendiente para iteración 21 (continuación)
- B-3: deploy del portal tras re-login (1 comando) → URL a CANONICAL_BASE + PORTAL_URL.
- B-4/ISS-6: `bash tests/acceptance/real-hardware.sh --model standard` en portátil ≥6 GB
  (test ya preparado) + feature `bonsai` + comité de Ternary-Bonsai.
- B-5: capa FFI/Qwen cross-arch (cross-gcc aarch64 o máquina arm64 real).
- B-6: parte 2 del IQ2_S (autor) / token para mirrors gated / conversión propia.
- ISS-7: réplica ADAPTIVA de expertos + balanceo por cola (bancada:
  crates/moev-core/tests/mock_qwen4_hotspots.rs, determinista).
- DavidAU/Qwen2.5-MOE-2X1.5B como fuente empírica de distribución de expertos (requiere
  llama.cpp instrumentado con dump de gates).

## Iteración 22 — 2026-12-12 (ISS-7 e ISS-6 cerradas EN EL MOTOR; B-5 ejecutado y medido; T4-A desbloqueado en el árbol)

Cierre de esta iteración: la réplica adaptiva de expertos dejó de ser un
hallazgo del mock y es CÓDIGO DEL MOTOR; el bonsai está cableado al comité
vía FFI; la capa FFI/Qwen cross-arch se ejecutó por primera vez y su
divergencia quedó MEDIDA con causa pinpointada (antes era un "no se puede");
el transporte UART del ESP32 y su puente host están en el árbol con la
paridad de protocolo verificada; la documentación pública no dice "74,6
tok/s" sin contexto. Lo no verificable en sandbox sigue declarado con
comando de desbloqueo exacto (B-2/B-3/B-4/B-6/T4-A).

- **T1 ISS-7 CERRADA (réplica adaptiva EN EL MOTOR)**: `moev-core/src/replica.rs`
  (`AdaptiveReplicaRouter`: ventana deslizante N=512, umbral 20% de TOKENS
  que activaron al experto, réplica en segundo nodo/slot, enrutamiento por
  COLA MENOR con desempate por rotación determinista, rebalance en borde de
  ventana con histéresis a umbral/2). **THROUGHPUT_IMPROVED**: 6,5 → 8,8
  tok/s (+34%) con 8 nodos y 8,7 → **12,3 tok/s** (+42%, objetivo ≥10
  alcanzado) con 16 nodos; baseline reproduce iter-21 exacto (6,5 tok/s,
  1,53 llam/token); réplica adaptiva > réplica estática de iter-21 (6,8).
  Hallazgo de diseño **D-46**: el umbral del 20% sobre LLAMADAS es
  infactible con top_k=8 sin reemplazo (techo 1/top_k=12,5%) — la primera
  ejecución con esa lectura dio cero réplicas y se documentó la causa;
  la lectura operativa es sobre TOKENS. Suite core completa en verde
  (48 tests). ISS-7 → CERRADA en ISSUES.md.
  → evidence/T1-iss7-replica.log
- **T2 ISS-6 CERRADA (bonsai cableado al motor)**: `moev-ffi/src/bonsai.rs`
  (`BonsaiModel`, feature `bonsai=["llama"]`, pin UPSTREAM 7de1119…, Q2_0 —
  NO PTQ1_0/fork PrismML; dominio canónico propio `moev-bonsai-state-v1`;
  guard de RAM ≥6 GB con SKIP limpio). Verificado con PROXY
  (qwen2.5-0.5b cargado A TRAVÉS de BonsaiModel): **BONSAI_FFI_COMPILED** +
  **BONSAI_FFI_TEST_PASS** (12/12 receipts bit a bit entre 2 instancias) +
  gate del 9B → **BONSAI_FFI_SKIP (B-4)** con comando de desbloqueo.
  real-hardware.sh paso 3: el perfil standard ya NO es SKIP intencional —
  ejecuta el comité de producción (BONSAI_FFI_STANDARD_PASS en ≥6 GB).
  → evidence/T2-iss6-bonsai.log
- **T3 B-5 EJECUTADO Y MEDIDO (FFI cross-arch)**: la barrera de iter-21 era
  falsa — 22 debs (122 MB) + cross-gcc 14.2 + relativización de linker
  scripts + llama.cpp aarch64 estático (GGML_NATIVE=OFF, CPU_AARCH64=ON,
  OPENMP=OFF) + cargo --target aarch64-unknown-linux-gnu + qemu-aarch64
  10.0.13. **BIT_A_BIT_PASS intra-máquina en AMBAS arqs** (INTEGRATION_OK
  ×2), pero **CROSS_DIGEST difiere** → **FFI_CROSS_FAIL medido**: primer
  divergente = out_root del receipt 000 (+8) — session/prev/in_root
  idénticos; out_root = blake3(logits f32) → kernels ggml por-arquitectura
  (AVX2/FMA vs NEON). Desbloqueos a/b/c documentados (kernels idénticos con
  -ffp-contract=off; raíces Int8 en el límite FFI; contrato intra-máquina).
  Receta reproducible: scripts/b5-ffi-cross-recipe.sh (~35 min). El test
  qwen_en_comite ahora imprime CROSS_DIGEST de los 24 receipts.
  → evidence/T3-ffi-cross.log
- **T4 T4-A (ESP32 UART)**: transporte UART del firmware YA implementado
  (hal_uart, feature default) + puente host NUEVO scripts/t4a-qemu-host.py
  con paridad verificada en sandbox (dorado blake3 byte-a-byte, framing,
  codec, coreografía de tramo, attestation recompute, mutación: 6/6) +
  scripts/patch_flash_rev.py verificado (0x012C→0x0000 sintético). Gate
  completo **T4A_BLOCKED** con causa exacta (sin toolchain xtensa en el
  sandbox reciclado — D-41) y desbloqueo de 5 pasos (espup → build →
  flash-img → patch → QEMU/placa).
  → evidence/T4-esp32-uart.log
- **T5 métricas honestas**: RELEASE_NOTES T3-iter20 anota 74,6 = CARGA
  UNIFORME + rango Zipf + réplica adaptiva del motor (NO dimensionar con
  74,6); HARDWARE_REQUIREMENTS high actualizado con 8,8/12,3 tok/s
  verificados y punto de operación recomendado (16 nodos). OPERATOR_GUIDE y
  MoEV_v1.1 auditados: sin cifras propias de enrutamiento que corregir.
  → evidence/T5-metricas-honestas.log
- **T6 fix run-cross-hardware.sh**: `mkdir -p .work` antes de los redirects;
  verificado ejecutándolo desde la raíz SIN .work/ (mv fuera, grep -c = 0):
  **CROSS_HW_PASS** (4 receipts idénticos x86_64 == aarch64-QEMU).
  → evidence/T6-fix-script.log
- **T7 paquete canónico v7**: `moev-iter22-canonico-20261212.tar.gz` — receta
  `--mode` (D-44) + exclusiones de política (incluida moev/.work) + bundle
  regenerado con la historia iter-22. Verificación comm -23/-13 y conteos en
  evidence/T8-paquete-v7.log (el paquete no puede contener su propio hash).
- **T8 bloqueos con comando exacto**: B-2 cierre FINAL (Codeberg, ~10 min,
  B2_BLOCKED_FINAL), B-4 actualizado (gate del bonsai ya cableado; comando
  real-hardware.sh --model standard), B-5 actualizado (ejecutado y medido,
  ver T3), B-6 con conversión propia EXACTA (convert_hf_to_gguf.py +
  llama-quantize IQ2_S + nota GSQ-RCO), T4-A con los 5 comandos.
  → BLOQUEOS_EXTERNOS.md (secciones iter-22)

### Afirmaciones verificadas en esta iteración
| Afirmación | Log | Contexto real |
|---|---|---|
| La réplica adaptiva es CÓDIGO DEL MOTOR y mejora el throughput medido: 6,5→8,8 (8 nodos) y 8,7→12,3 tok/s (16 nodos, ≥10 alcanzado) | evidence/T1-iss7-replica.log (THROUGHPUT_IMPROVED) | ventana 512, umbral 20% en TOKENS (D-46), cola menor + rotación; baseline reproduce iter-21 |
| El umbral del 20% sobre LLAMADAS jamás dispara con top_k=8 (techo 12,5%): primera ejecución = 0 réplicas | evidence/T1-iss7-replica.log + DECISIONES.md D-46 | lectura factible = tokens que activaron al experto |
| La ruta FFI del bonsai compila y pasa bit a bit con proxy; el 9B espera hardware (B-4) con gate ya cableado | evidence/T2-iss6-bonsai.log (BONSAI_FFI_COMPILED + BONSAI_FFI_TEST_PASS + BONSAI_FFI_SKIP) | BonsaiModel + dominio moev-bonsai-state-v1; 12/12 receipts |
| La capa FFI/Qwen NO es bit-a-bit portable entre arqs HOY: divergencia MEDIDA en out_root (logits ggml) con intra-máquina OK en ambas | evidence/T3-ffi-cross.log (FFI_CROSS_FAIL) | x86_64 bbee3117… vs aarch64 c242ebc4…; receta scripts/b5-ffi-cross-recipe.sh |
| El lado HOST del puente ESP32-UART respeta byte a byte el protocolo del firmware | evidence/T4-esp32-uart.log (T4A_HOST_PARITY 6/6) | NO es ESP32_8_8_PASS: gate completo T4A_BLOCKED (sin toolchain xtensa) |
| Ningún doc público dice "74,6 tok/s" sin contexto; el rango con réplica adaptiva es 8,8/12,3 | evidence/T5-metricas-honestas.log (SIN_MENTIRAS) | RELEASE_NOTES + HARDWARE_REQUIREMENTS corregidos; 2 docs sin cifras propias |
| El script cross-hardware corre desde un árbol sin .work/ | evidence/T6-fix-script.log (CROSS_HW_PASS) | mkdir -p .work añadido |

### Pendiente para iteración 23
- B-5 (a): rebuild llama.cpp con -ffp-contract=off + sin SIMD en AMBAS arqs y
  re-ejecutar scripts/b5-ffi-cross-recipe.sh → ¿FFI_CROSS_PASS?
- B-3: deploy del portal (1 comando tras re-login) + fila iter-22 → v8.
- B-4/ISS-6: `bash tests/acceptance/real-hardware.sh --model standard` en
  portátil ≥6 GB → BONSAI_FFI_STANDARD_PASS (el gate ya está cableado).
- T4-A: espup en nodo con disco (~1 GB) → los 8 pasos con el puente host.
- B-2: push a Codeberg → primer run de ci.yml (criterio N1.a).
- DavidAU/Qwen2.5-MOE (fuente empírica de expertos): requiere llama.cpp
  instrumentado (dump de gates) — mejora futura, NO parte del cierre ISS-7.

## Iteración 23 — 2026-12-12 (B-5(a) ejecutado: FAIL_STILL; ADR-015 cierra la deuda de diseño; todo lo humano preparado a un comando)

- **T1 B-5(a) EJECUTADO — FFI_CROSS_FAIL_STILL**: rebuild del pin 7de1119 en
  AMBAS arquitecturas con kernels genéricos C (GGML_NATIVE=OFF sin FindSIMD,
  switches SIMD OFF, GGML_OPENMP=OFF) y -ffp-contract=off -fno-fast-math,
  mismo gcc 14.2.0-19 host y cross. Los digests SIGUEN difiriendo
  (x86_64 46f5150a… vs aarch64 66ef6d91…) con BIT_A_BIT_PASS intra-máquina ×2.
  Divergencia exclusivamente en out_root del receipt 000 (= logits). Micro-test
  de libm con las mismas flags: bit-idéntico en expf/logf/tanhf/sinf/cosf/
  sqrtf/powf y en el compuesto rmsnorm-softmax (única divergencia: signo del
  NaN de logf(-1.5), dominio inválido no llamado por el forward) → libm
  DESCARTADA como causa. Coste medido del modo determinista: 5,5× en carga
  x86_64 (35,2 s vs 6,4 s). Causa residual localizada a la capa ggml/llama
  (rutas #if por-arq, selección de instrucciones, NEON-baseline) — discriminar
  exige bisect por capa fuera de alcance.
  → evidence/T1-b5a-kernels-deterministas.log · scripts/b5a-rebuild-determinista.sh
- **T2 ADR-015 (decisión de diseño que B-5 obliga)**: contrato intra-máquina
  PRIMARIO (medido verde en ambas arqs), raíces Int8 en el límite FFI como
  mejora futura CONDICIONADA (~0,7 cruces/sesión declarado — amortigua, no
  garantiza), kernels deterministas DESCARTADOS (FAIL_STILL + 5,5×).
  Consecuencia pública: NO se afirma portabilidad bit-a-bit cross-arch de la
  capa FFI; la capa MOTOR sí (CROSS_HW_PASS iter-21, ADR-014).
  → evidence/T2-adr-015.log · DECISIONES.md ADR-015 (referenciada en RELEASE_NOTES)
- **T3 B-2 B2_BLOCKED_FINAL**: red a Codeberg verificada (HTTP 200 + ls-remote);
  el bloqueo es de IDENTIDAD (registro web). 4 comandos exactos para el
  usuario + adaptación del workflow (Forgejo acepta ci.yml; Woodpecker exige
  .woodpecker.yml) + criterio de cierre (primer run exit 0).
  → evidence/T3-b2-codeberg.log
- **T4 B3_PREPARADO**: stage live (HTTP 200) con iter-18..22 + fila iter-22;
  comando de deploy de un solo paso documentado; sin reintento (regla).
  → evidence/T4-b3-preparado.log
- **T5 B4_PREPARADO**: flujo --model standard trazado (pin 1f884aa5 en
  bootstrap, gate BONSAI_FFI_STANDARD_PASS en paso 3, guard de RAM); comando
  único listo para ≥6 GB RAM. → evidence/T5-b4-preparado.log
- **T6 T4A_PREPARADO**: los 5 comandos verificados (TOML del firmware OK con
  uart-transport default, py_compile ×2, patch sintético OK, selftest 6/6,
  pin qemu-xtensa presente). → evidence/T6-t4a-preparado.log
- **T7 paquete canónico v8**: moev-iter23-canonico-20261212.tar.gz — receta
  D-44 + exclusiones + bundle iter-23; verificación en evidence/T8-paquete-v8.log.
- **T8**: BLOQUEOS_EXTERNOS con tabla iter-23 (B-2/B-3/B-4/B-5/T4-A/B-6 con
  comandos y responsables). → BLOQUEOS_EXTERNOS.md
- **D-47**: limpieza del índice git al inicio (4429 pre-staged del snapshot).

### Afirmaciones verificadas en esta iteración
| Afirmación | Log | Contexto real |
|---|---|---|
| Los kernels deterministas (sin SIMD, sin contraición, IEEE-strict) NO cierran la portabilidad FFI: FAIL_STILL con out_root divergiendo | evidence/T1-b5a-kernels-deterministas.log | rebuild completo en ambas arqs, mismo gcc 14.2.0-19; BIT_A_BIT_PASS intra ×2 |
| libm NO es la causa (micro-test bit-idéntico en las funciones calientes del forward) | evidence/T1-b5a-kernels-deterministas.log §4 | 12 valores × 6 funciones + compuesto, mismas flags en ambas arqs |
| El modo determinista cuesta ~5,5× en carga (35,2 s vs 6,4 s) | evidence/T1-b5a-kernels-deterministas.log §6 | medida en x86_64; QEMU domina la comparación ARM |
| La decisión de verificación FFI está ESCRITA: intra-máquina primaria, Int8 condicionada, (a) descartada | evidence/T2-adr-015.log + DECISIONES.md ADR-015 | referenciada desde RELEASE_NOTES iter-23 |
| B-2 cerrado como BLOCKED_FINAL con comando exacto (bloqueo de identidad) | evidence/T3-b2-codeberg.log | red OK, registro web imposible en sandbox |
| B-3/B-4/T4-A quedan a UN COMANDO del usuario/operador | evidence/T4-b3-preparado.log, T5-b4-preparado.log, T6-t4a-preparado.log | stage live verificado; bash -n y trazas del flujo; 5 comandos T4A |

### Pendiente para iteración 24 (todo fuera del sandbox)
- Usuario: Codeberg (B-2, ~10 min) y deploy del portal tras re-login (B-3, ~2 min).
- Primer operador ≥6 GB RAM: acceptance standard (B-4) → BONSAI_FFI_STANDARD_PASS.
- Primer operador con espup/placa: los 5 comandos T4-A → ESP32_8_8_PASS.
- B-6: pendiente de la parte 2 del IQ2_S o conversión propia.
- Opcional (fuera del cierre): bisect por capa ggml para discriminar la causa
  residual de ADR-015.

## Iteración 23-b (corregida) — 2026-12-12 (ejecución de la formalización: ADR-016 + modo coordinador + gate de producto)

Continúa la iteración 23 del mismo día. La versión corregida del prompt fija el
orden T0-T8 y la regla de no preguntar; las tareas ya ejecutadas en la primera
pasada (B-5(a), B-2, B-3, B-4, T4-A, v8) se re-referencian, y las nuevas
se ejecutan aquí:

- **T0 ADR-016 (BLOQUEANTE)**: Product Scope — MoEV Tiny Verified producto
  principal; nodos 2-4 GB = coordinador+verificador SIN forward; inferencia
  real solo ≥6 GB (B-4); determinismo core fuerte (ADR-014) + FFI decidida
  (ADR-015); extensiones standard/high documentadas (B-4/B-6); gate de
  producto ACCEPTANCE_TINY_PASS. Referenciada en RELEASE_NOTES +
  HARDWARE_REQUIREMENTS + OPERATOR_GUIDE. → evidence/T0-adr-016.log
- **T1 B-5(a) RESULTADO incorporado**: la receta oficial
  scripts/b5-ffi-cross-recipe.sh lleva ahora las flags deterministas de
  ambas arqs; el log T1 documenta la discriminación de causas (cuantización,
  libm y SIMD descartadas; fuente residual por-arq). → evidence/T1-b5a-kernels.log
- **T2 Nota epistémica** al inicio del LEDGER (antes de iter-18).
  → evidence/T2-nota-epistemica.log
- **T3 Modo coordinador (--role coordinator) — COORDINADOR_OK**: test de
  aceptación con 4 réplicas HotStuff sobre TCP real (réplica 0 SIN modelo):
  DHT (admisión PoW + descubrimiento con diversidad ASN), HotStuff completo
  (commit h=1 4/4 con quórum 3), verificación CRIPTOGRÁFICA de la cadena de
  4 receipts del nodo con modelo 77 (rechaza cadena corrupta y firma
  impostora), KV persistido en SessionLog, Ledger del coordinador con
  Verdict+ConsensusCommit. Bootstrap: --role coordinator salta P3/P3b/P5/P6
  (sin GGUF ni FFI) y marca .moev-rol; scripts/moev status muestra el rol y
  sus capacidades. → evidence/T3-modo-coordinador.log · crates/moev-consensus/tests/coordinator_role.rs
- **T4 ACCEPTANCE_TINY_PASS — gate de producto verificado HOY**: 6 pasos,
  0 fallos, tras reconstruir el pin borrado por el reciclaje del sandbox
  (scripts/rebuild-pin.sh) y fijar MOEV_LLAMA_BUILD en el paso 3 del
  acceptance. Gate documentado en RELEASE_NOTES y OPERATOR_GUIDE.
  → evidence/T4-acceptance-tiny.log
- **T5/T6**: B2_BLOCKED_FINAL re-verificado (codeberg HTTP 200 + ls-remote)
  y los 3 bloques de comandos preparados (stage live, bash -n, 5 comandos
  T4-A). → evidence/T5-b2-codeberg.log · evidence/T6-comandos-preparados.log
- **T7 paquete v8 (2ª pasada)**: moev-iter23-canonico-20261212.tar.gz
  regenerado con T0-T8 de la versión corregida. → evidence/T8-paquete-v8.log
- **T8 deuda documental**: docs/RECEIPTS_VS_LITERATURE.md — contraste de
  diseño con zkSNARKs, signed inference receipts, EAR (IETF) y TEE+hashing;
  qué hace MoEV igual, qué distinto y 4 mejoras asequibles (ancla periódica,
  frescura ADR-013 anclada al consenso, bit TEE en `flags`, Int8 límite
  ADR-015). NO bloqueante, sin métricas externas afirmadas.
- **Reciclaje del sandbox documentado**: /tmp/kv/moev-cache desapareció a
  mitad de iteración; scripts/rebuild-pin.sh reconstruye P3+P3b desde el
  source persistente del pin; dos fixes de robustez del acceptance (paso 3 y
  paso 6).

### Afirmaciones verificadas en la iteración 23-b
| Afirmación | Log |
|---|---|
| ADR-016 Product Scope escrita y referenciada en 3 docs | evidence/T0-adr-016.log |
| El modo coordinador verifica receipts criptográficamente SIN modelo dentro de un consenso de 4 réplicas (COORDINADOR_OK) y rechaza 2 tamperings | evidence/T3-modo-coordinador.log |
| El bootstrap ofrece --role coordinator (sin GGUF ni FFI) y scripts/moev status muestra rol+capacidades | evidence/T3-modo-coordinador.log §2-3 |
| ACCEPTANCE_TINY_PASS (6 pasos, 0 fallos) — gate de producto | evidence/T4-acceptance-tiny.log |
| B-2 cerrado como BLOCKED_FINAL con comandos exactos (re-verificado hoy) | evidence/T5-b2-codeberg.log |
| B-3/B-4/T4-A PREPARADOS con comandos verificados | evidence/T6-comandos-preparados.log |
| Contraste con literatura documentado sin afirmar métricas externas | docs/RECEIPTS_VS_LITERATURE.md |

---

## Iteración 24 — 2026-12-12 (v1.5 = federación por handoff: contrato formal, ADR-017/018, modelo de escala)

Continúa desde el cierre de iter-23-b (v8 4173a333, e4b0a7f). El prompt de
la iteración sustituye la v1.5 "clásica" (sharding + HotStuff jerárquico)
por **v1.5 = federación de clusters v1 mediante handoff verificable**; el
esqueleto del contrato de handoff del turno anterior se acepta como base
normativa y se formaliza aquí. No se implementa nada nuevo: se documenta,
se calcula, se decide y se dejan comandos de desbloqueo.

- **T1 HANDOFF_CONTRACT_v1 formal (BLOQUEANTE)**: docs/HANDOFF_CONTRACT.md
  con las secciones 0–12 del esqueleto + los 4 huecos cerrados: §13 layout
  binario byte a byte del HandoffAnchor (256 B = 192 B de cuerpo en
  offsets fijos LE + 64 B de firma Ed25519, la MISMA convención del códec
  de receipt.rs/ADR-014) con ejemplo VERIFICADO; §14 versionado
  (opcional+default → v1, obligatorio → v2, rechazo limpio con fallback);
  §15 directorio de clusters (CLUSTER_REGISTER/CAPACITY_PUBLISH/
  CLUSTER_DEREGISTER/CLUSTER_DEAD, PoW de cluster 2^16 + lease, NADA de
  DHT interna); §16 contrato de determinismo por cluster
  (determinism_contract_hash en el anchor offset 104..136, política de A).
  Ejemplo binario: scripts/handoff_anchor_example.py — códec ESPEJO de
  receipt.rs (193 B), cadena de 2 receipts con reglas
  prev_hash/in_root verificadas sobre los bytes, pin real de producción
  tiny 9ee36184…, ANCHOR_EXAMPLE_PASS 9/9, firma de B verificada SOLO con
  la clave pública, determinismo 2 ejecuciones → mismo anchor_id
  07dfa0c0…. → evidence/T1-handoff-contract.log
- **T2 ADR-018**: v1.5 = federación por handoff verificable; la v1.5
  clásica queda DESCARTADA como opción paralela (coste de coordinación en
  red voluntaria, Sybil 1% = 100 atacantes, exigiría cross-arch bit a bit
  NO garantizado — ADR-015). El trabajo de ingeniería pasa al contrato de
  handoff; ledger y CU global → v2. → evidence/T2-adr-018.log
- **T3 ADR-017 REESCRITA**: rangos v1 (100–1.000, un cluster, verificado)
  / v1.5 (1.000–10.000 como suma de islas; el número que escala es
  N_clusters) / v2 (>10.000 o CU global, fuera de scope). Compatibilidad:
  nodo v1 → cluster v1.5 sin cambiar código (gateway proxy, §12).
  Honestidad: v1.5 NO es "un HotStuff a 10.000". →
  evidence/T3-adr-017-federada.log
- **T4 modelo de escala**: scripts/scaling_model.py (salida determinista
  verificada ×2) genera la tabla de N ∈ {100, 1000, 10000} por capa (DHT,
  HotStuff, ledger, CU, modelo, P2P) + columna federada (a 10.000: 10
  clusters × 1.000; handoff/sesión 7 msgs ≈ 10 KB ≈ 533 ms con RTT inter
  150 ms; política default: desviar SOLO >80% carga y coste handoff <
  coste local). Puntos de ruptura R1-R5: consenso plano rompe a N≈13.333
  (cota OPTIMISTA del modelo; literatura práctica ~150-200 réplicas), CDN
  a N≈864, sharding de red única a N≈4.521, bootstrap regional por
  SPOF/disponibilidad. docs/SCALING_LIMITS.md con la salida EXACTA del
  script insertada (sin transcripción manual). →
  evidence/T4-scaling-model.log
- **T5 HANDOFF_SECURITY.md**: 6 ataques con escenario/detección/
  mitigación/riesgo RESIDUAL declarado (colusión con comité comprometido
  indistinguible; rebote de identidad sin CU global; muestreo no
  exhaustivo; liveness del directorio; Sybil de clusters mediocre pero no
  imposible; pin spoofing por muestreo). → evidence/T5-handoff-security.log
- **T6 RELEASE_NOTES**: sección iter-24 con "Rangos de escala (reajuste)"
  (v1 verificado / v1.5 diseño documentado no implementado / v2 fuera de
  scope). → evidence/T6-rangos.log
- **T7 BLOQUEOS**: B-7 (v1.5 federada: 2–3 clusters reales, 0 €, 2-3
  iteraciones, desbloqueo exacto en 3 pasos con el oráculo del anchor) y
  B-8 (v2: CU global, 10.000+ nodos, fuera de scope) + revisión del
  estado real de B-1..B-6/T4-A tras iter-23 (ningún cambio real). →
  evidence/T7-bloqueos.log
- **T8 paquete v9**: moev-iter24-canonico-20261212.tar.gz (receta D-44
  --mode + exclusiones; bundle dentro; docs federados dentro; sin `*`;
  comm -23 con la excepción auto-referencial documentada). →
  evidence/T8-paquete-v9.log

### Afirmaciones verificadas en la iteración 24
| Afirmación | Log |
|---|---|
| HANDOFF_CONTRACT_v1 formal con 16 secciones (0–12 + huecos 1-4) | evidence/T1-handoff-contract.log |
| El HandoffAnchor de 256 B decodifica y su firma de B verifica SOLO con la clave pública; 3 alteraciones rechazadas; determinista ×2 (ANCHOR_EXAMPLE_PASS 9/9) | evidence/T1-handoff-contract.log |
| El códec del ejemplo reutiliza la convención de receipt.rs (reglas de cadena prev_hash/in_root verificadas en los bytes) | evidence/T1-handoff-contract.log |
| ADR-018: UNA v1.5 (federada), clásica descartada con razones, v2 fuera de scope | evidence/T2-adr-018.log |
| ADR-017 reescrita: rangos v1/v1.5/v2 + compatibilidad + honestidad | evidence/T3-adr-017-federada.log |
| Tabla de escala 100/1000/10000 generada por script reproducible (determinista ×2) con fórmulas y puntos de ruptura R1-R5 | evidence/T4-scaling-model.log |
| A 10.000 el consenso plano NO soporta (ruptura modelo ≈13.333 optimista, literatura ~150-200) → federación, no HotStuff plano | evidence/T4-scaling-model.log |
| 6 ataques del handoff con mitigación y residual declarado | evidence/T5-handoff-security.log |
| Rangos v1/v1.5/v2 en RELEASE_NOTES con estado honesto por rango | evidence/T6-rangos.log |
| B-7 (v1.5, 2-3 clusters reales) y B-8 (v2) con comando exacto y revisión B-1..B-6 sin cambios | evidence/T7-bloqueos.log |
| Paquete v9 completo con los documentos federados dentro | evidence/T8-paquete-v9.log |

**Lo que la iter-24 NO afirma**: que v1.5 funcione (no implementado — B-7);
que v2 exista (B-8); que 1.000 o 10.000 nodos se hayan ejecutado (los
números de escala son MODELO con fórmulas, no benchmark). "Diseñado para
escalar" no es "escala".

---

## Iteración 25 — 2026-12-12 (auditoría v9, prototipo in-process del handoff, cierre de B-2/B-5(a))

Continúa desde iter-24 (federación documentada). NOTA DE RESTAURACIÓN: el
sandbox recicló entre iter-24 y iter-25 revirtiendo la historia git a
8907ea4 (iter-19) con el ÁRBOL INTACTO; la historia se restauró desde el
bundle (fetch main=f7a727c + reset --hard) y el tar v9 original (ce9c026f…)
se perdió — su sha queda en el sidecar y la auditoría T0 se ejecutó sobre
la reconstrucción. Regla del prompt: "diseñado para federar" no es
"federar"; "documentado" no es "implementado".

- **T-pre restauración**: historia iter-20→24 recuperada del bundle
  (e08c700→f7a727c completos) + re-commit del log T8-v9 y sidecars 22-24.
  → commit d04fd87 (mensajería íntegra en el commit)
- **T0 auditoría del v9**: batería de secretos/caché/tamaño sobre la
  reconstrucción — sin secretos (8 hits del grep = falsos positivos
  verificados uno a uno), sin .cargo/registry ni .cargo/git, sin
  .pem/.key/.env, contenido sin bundle 8,7 MB. **V9_CLEAN_CON_NOTA** (el
  tar original se perdió; el bundle del árbol quedó en versión iter-23-b
  por restauración tardía → v10 regenera). → evidence/T0-auditoria-v9.log
- **T1 prototipo IN-PROCESS del handoff (la tarea más importante)**:
  crates/moev-core/tests/handoff_in_process.rs — **HANDOFF_PROTOCOL_OK_TINY**:
  los 7 mensajes del contrato (§3) entre dos clusters aislados + directorio
  estático, con firma verificada en cada frontera; códec ReceiptAnchor §13
  en Rust **BIT A BIT con el oráculo Python** (anchor_id 07dfa0c0…);
  receipts REALES (193 B, comité de 4 etapas de B, TinyMoE 3 rondas, reloj
  lógico ADR-014); A verifica con verify_chain_with_keys + §9.1-4; settle
  firmado por A; fraude (cu_used alterado) rechazado SIN settle. Decisión
  documentada: se siguió el contrato (anchor firmado por B, mensaje 6) donde
  el prompt decía "anchor firmado por A" — es lo que hace posible el
  criterio AC. Mitad 1 de B-7 verificada; mitad 2 (Qwen real + TCP +
  clusters reales) sigue abierta. → evidence/T1-handoff-in-process.log
- **T2 roles**: bootstrap.sh --role federated --peers (gateway §12 +
  directorio §15, dry-run con plan P-f, rechazos de argumentos) +
  scripts/moev status con capacidades honestas + OPERATOR_GUIDE.md con los
  4 roles (node/coordinator/federated/standard) + .moev-rol y
  .moev-directorio-peers en .gitignore. → evidence/T2-roles.log
- **T3 B-2**: 5 intentos concretos HOY (API 200 Forgejo 17.0.0; POST repos
  → 401 "token is required"; sign-up API → 404 web-only; tea 0.16.0
  instalado y funcional pero "Error: no token set") → **B2_BLOCKED_FINAL**
  re-confirmado: bloqueo de IDENTIDAD, no de red ni de herramientas;
  añadido paso 6b (.forgejo/workflows o Woodpecker) al desbloqueo.
  → evidence/T3-b2-codeberg.log
- **T4 B-5(a)**: verificado que SE EJECUTÓ en iter-23 T1 con resultado
  medido (FFI_CROSS_FAIL_STILL: x86_64 46f5150a… vs aarch64 66ef6d91…,
  BIT_A_BIT_PASS intra ×2 con Qwen REAL, coste 5,5×) y decisión ADR-015.
  Estado: RESUELTO_MEDIDO, no re-ejecutado (regla: sin hipótesis nueva no
  se reintenta). → evidence/T4-b5a-estado.log
- **T5 paquete v10**: moev-iter25-canonico-20261212.tar.gz (receta D-44 +
  --exclude='__pycache__' nuevo; bundle regenerado desde la historia
  restaurada DENTRO; docs federados dentro; sin `*`). →
  evidence/T5-paquete-v10.log

### Afirmaciones verificadas en la iteración 25
| Afirmación | Log |
|---|---|
| Historia git iter-20→24 restaurada desde el bundle tras reciclaje; v9 original perdido con sha conservado | commit d04fd87 + evidence/T0-auditoria-v9.log |
| v9 (reconstrucción) sin secretos ni caché de cargo; V9_CLEAN_CON_NOTA | evidence/T0-auditoria-v9.log |
| HANDOFF_PROTOCOL_OK_TINY: 7 mensajes, anchor bit a bit con el oráculo, receipts reales verificados, settle firmado, fraude rechazado | evidence/T1-handoff-in-process.log |
| --role federated --peers funcional en dry-run; status muestra rol y capacidades; 4 roles en la guía | evidence/T2-roles.log |
| B2_BLOCKED_FINAL re-confirmado con 5 intentos concretos (identidad) | evidence/T3-b2-codeberg.log |
| B-5(a) RESUELTO_MEDIDO (FAIL_STILL medido en iter-23, ADR-015 vigente) | evidence/T4-b5a-estado.log |
| Paquete v10 autocontenido con los docs de iter-25 y bundle restaurado dentro | evidence/T5-paquete-v10.log |

**Lo que la iter-25 NO afirma**: que el handoff funcione entre máquinas
(in-process ≠ inter-máquinas — B-7 mitad 2); que Qwen real emita receipts
de handoff (el prototipo usa TinyMoE); que B-2 esté cerrado (identidad);
que la federación esté implementada (protocolo verificado, transporte y
clusters reales no).

---

## Iteración 26 — 2026-12-12/13 (auditoría v10, gates reales, handoff TCP entre procesos, federated funcional, ISS-5)

Continúa desde iter-25 (protocolo verificado in-process). NOTA: el sandbox
recicló de nuevo entre iteraciones (HEAD revertido a 8907ea4, árbol intacto);
la historia se restauró desde el bundle DENTRO del v10 subido por el
operador (sha256 verificado contra sidecar: bit a bit) — commit 869d1df.

- **T0 auditoría v10 (bloqueante)**: el tar subido == sidecar a7927df8…;
  0 secretos (grep estricto, 0 hits), 0 caché .cargo, 24,99 MB < 30 MB,
  11/12 docs requeridos + 4 ADRs dentro. Hallazgo no bloqueante:
  SCALING_SECURITY.md AUSENTE (deuda documental registrada, no fabricada).
  → **V10_CLEAN** · evidence/T0-auditoria-v10.log
- **T1 gates reales**: gate 8 ejecuta el flujo REAL
  (scripts/run-cross-hardware.sh) y gate 10 con glob dinámico + checks de
  la federación; deuda de clippy PEDANTIC/NURSERY saldada en TODO el
  workspace (45+ lints en moev-core/ffi/net/consensus acumulados desde
  iter-18 — sin una sola corrida de gates); gates.sh completo:
  **GATES_PASS=8/10 SKIP=2 FAILED=0, GATES_EXIT=0** (gate 8 SKIP sin qemu
  con causa; gate 10 SKIP sin paquete adyacente — PASSA al empaquetar v11,
  verificado en T8). → evidence/T1-gates.log
- **T2 verificador offline**: scripts/handoff_verify_offline.py — 3 pasos
  (cadena de B, anchor con request_digest de PRODUCCIÓN, input commitment);
  **OFFLINE_VERIFY_PASS** + 3 fraudes rechazados (FAIL_STEP_1/2/3).
  → evidence/T2-verificador.log
- **T3 handoff TCP entre DOS PROCESOS (mitad 2 de B-7 en localhost)**:
  crates/moev-net/src/bin/moev-handoff.rs — directorio estático §15 + cluster
  ejecutor B (pin 9ee36184…) + gateway A (policy 0.0) como 3 procesos sobre
  TCP real; los 7 mensajes firmados en cada frontera; bundle MHVB verificado
  OFFLINE por el verificador Python (cross-lenguaje); anchor_id 702d04c5…
  idéntico en ledger de A = bundle = verificador; 4 bugs de wire
  corregidos y documentados. → **HANDOFF_2CLUSTERS_PASS_TINY** ·
  evidence/T3-handoff-tcp.log · aceptación: bash
  tests/acceptance/handoff-2clusters.sh
- **T4 --role federated FUNCIONAL (no stub)**: P-f construye moev-handoff y
  arranca el directorio como daemon real (pidfile + puerto); scripts/moev
  status sondea el puerto y muestra directory=listening + comando exacto del
  gateway por sesión; run completo de bootstrap --role federated --peers:
  exit 0 con log. → **FED_OK** · evidence/T4-federated.log
- **T5 ISS-5 CERRADO (10 iteraciones desde iter-15)**:
  HotStuffState::insert_block_from_peer (quórum del QC justificante,
  encadenado estricto, idempotente, high_qc avanza) + test de replay del
  caso mínimo de Q6: bug reproducido → sync → R3 vota → committed_height
  avanza a la altura que estaba sin QC. → **ISS5_CLOSED** ·
  evidence/T5-iss5.log · ISSUES.md §ISS-5 actualizado
- **T6 audit.toml**: fecha de revisión de RUSTSEC-2026-0620 (2027-03-12) +
  comando; gate 6 falla si curve25519-dalek deja de ser 4.x (simulación
  v5 verificada; la sección [audit] fue RECHAZADA por cargo audit —
  recordatorio como comentarios TOML). → evidence/T6-audit.log
- **T8 paquete v11**: bundle regenerado desde la historia restaurada (con
  iter-26 dentro) + receta D-44 + --exclude='__pycache__'. →
  evidence/T8-paquete-v11.log

### Afirmaciones verificadas en la iteración 26
| Afirmación | Log |
|---|---|
| v10 auditado: V10_CLEAN (0 secretos, 0 caché, 24,99 MB; tar subido == sidecar) | evidence/T0-auditoria-v10.log |
| gates.sh con gate 8 real y gate 10 dinámico: GATES_PASS=8/10 SKIP=2 FAILED=0 | evidence/T1-gates.log |
| OFFLINE_VERIFY_PASS del verificador de 3 pasos + 3 fraudes rechazados | evidence/T2-verificador.log |
| HANDOFF_2CLUSTERS_PASS_TINY: 7 mensajes sobre TCP entre 3 procesos reales, bundle verificado offline (cross-lenguaje) | evidence/T3-handoff-tcp.log |
| FED_OK: bootstrap --role federated ejecutado (exit 0), directory listening, status con comando de gateway | evidence/T4-federated.log |
| ISS5_CLOSED: replay del caso Q6 con recuperación y committed_height avanzando | evidence/T5-iss5.log |
| audit.toml con fecha 2027-03-12; gate 6 falla si dalek != 4.x (simulado) | evidence/T6-audit.log |
| Paquete v11 autocontenido (bundle con iter-26 dentro, comm vacío, sin *) | evidence/T8-paquete-v11.log |

**Lo que la iter-26 NO afirma**: receipts de handoff emitidos por Qwen
REAL (el tramo usa TinyMoE — rebuild P3 en el proceso B = hardware);
handoff entre MÁQUINAS FÍSICAS distintas (localhost TCP — el
HANDOFF_2CLUSTERS_PASS sin _TINY queda con hardware); el transporte del
block-sync de ISS-5 entre réplicas (entry point verificado, red con B-7);
B-2 cerrado (identidad del operador — no se reintenta).

---

## Iteración 27 — 2026-12-13 (cierre de iter-26, economía del aporte, 264K)

Restauración: el árbol SOBREVIVIÓ al reciclaje (HEAD 53dac09); solo el
toolchain se reinstaló. El v11 subido por el operador == sidecar 5c444b1d
(bit a bit).

- **T0 suite COMPLETA de consensus POST-ISS-5 (bloqueante)**: release y
  ci-debug, --test-threads=2 — **15 passed / 0 failed EN AMBAS** (lib 0,
  chaos 6, coordinator_role 1, hotstuff_ledger_red 1, iss5_block_sync 1,
  pentest_consensus 1, properties 5 proptests ×1000 casos, doctests 0).
  Nota honesta del camino: mi primer conteo de "21 esperados" era ERRÓNEO
  (lib tiene 0 unit tests; hotstuff_ledger_red es 1 test de 6 pasos) —
  corregido en el log con la re-captura definitiva con cabeceras Running.
  Además el gate 2 de iter-27 cazó 3 lints del código post-ISS-5 que el
  gate 2 de iter-26 nunca vio (T4-fix). → evidence/T0-consensus-suite.log
  + T0-consensus-suite-definitivo.log
- **T1 SCALING_SECURITY.md** (deuda de iter-24): Sybil (números reales del
  modelo: 2⁴ trivial, 2²⁰ = 0,2/2,1/21,0 s CPU a 100/1.000/10.000),
  eclipse (réplicas + ASN mínimos DECLARADO), colusión (66/75/90% por daño
  agregado), DDoS, handoff (los 6 ataques referenciados) + declaración de
  lo NO resuelto. HALLAZGO: cap por ASN y réplicas del directorio NO
  estaban en §15 del contrato — añadidos (normativo; el prototipo TCP
  aún no los aplica). → evidence/T1-scaling-security.log
- **T2 ciclo de vida federated**: scripts/moev moev-directory
  start|stop|status y moev-cluster start|stop|status — superficie operativa
  7 → 9 familias JUSTIFICADA en OPERATOR_EXPERIENCE §5 (7 de nodo intactas
  + 2 de federación). Aceptación completa: running→stopped→not running,
  idempotencia, y flujo de sesión COMPLETO con cluster B real
  (OFFLINE_VERIFY_PASS anchor 409c669d…). HALLAZGO honesto: el peers file
  de la demo de iter-26 tenía pubkeys=pin (artefacto de prueba, no código
  enviado) — regenerado con keygen. → evidence/T2-federated-lifecycle.log
- **T3 dependencia declarada**: handoff_verify_offline.py sin blake3 →
  mensaje con el comando exacto + exit 2 (NO fallback: el anchor_id debe
  ser reproducible bit a bit); docs/PYTHON_DEPS.md; virtualenv de
  aceptación sin blake3 → exit 2, con blake3 → OFFLINE_VERIFY_PASS.
  → evidence/T3-verify-offline-deps.log
- **T4 higiene de fuzz/target**: gates.sh con bloque de higiene final —
  run definitivo **GATES_PASS=9/10 SKIP=1 FAILED=0 GATES_EXIT=0** (gate 3
  y gate 4 ci-debug PASAN con el código ISS-5; gate 10 PASS contra el v11
  adyacente) y limpieza VERIFICADA: du antes 293M → después NO EXISTE.
  RECOVERY.md §4 documenta el coste temporal. → evidence/T4-gates-fuzz-clean.log
- **T5 264K**: kv_264k() en scaling_model.py (constantes DECLARADAS del
  operador + aritmética verificada en código) + PREFILL_LIMITS §5 —
  Bonsai 9B: 8,4/4,2/2,1 GB; Qwen4: 5,3/2,6/1,3 GB; recomendación q8_0 en
  clase 8-10 GB RAM; sin medición end-to-end (B-9). → evidence/T5-264k.log
- **T6 economía del aporte**: §7 en DESIGN_CREDIT_LEDGER.md — consumo
  14,4 CU/h (ambos modelos por definición de CU), conversión 1 h aportada
  → X h de uso (prefill **80,0 h** · decode 0,60 h · coordinador 2,08 h),
  declaración explícita (los t/s NO dependen del aporte: modelo, K, RTT),
  pregunta abierta de equidad (~40×; prefill rinde ~134× más que decode)
  marcada ADR PENDIENTE. → evidence/T6-economia-aporte.log
- **T7**: B-7 refinado (TCP localhost verificada, físico→B-9), **B-9
  NUEVO** (handoff entre máquinas + 264K end-to-end + cap ASN/réplicas del
  directorio: 0 €, 1-2 iteraciones, comando de partida), B-2/B-3/B-5(a)/B-8
  sin cambio, ISS-5 verificado cerrado. → evidence/T7-bloqueos.log
- **T8 paquete v12**: bundle regenerado con iter-27; receta D-44 +
  exclusiones (__pycache__, fuzz/target); GATE10_PASS explícito contra
  v12. → evidence/T8-paquete-v12.log

### Afirmaciones verificadas en la iteración 27
| Afirmación | Log |
|---|---|
| Suite consensus completa POST-ISS-5: 15/0 en release y ci-debug | evidence/T0-consensus-suite-definitivo.log |
| SCALING_SECURITY.md con 5 secciones + números del modelo + límites honestos | evidence/T1-scaling-security.log |
| moev-directory/moev-cluster start|stop|status funcionales con flujo real | evidence/T2-federated-lifecycle.log |
| Verificador offline sin blake3 → comando exacto + exit 2; con blake3 → PASS | evidence/T3-verify-offline-deps.log |
| gates.sh 9/10 (SKIP 1 con causa) + limpieza automática 293M→0 | evidence/T4-gates-fuzz-clean.log |
| Tabla 264K generada por scaling_model.py + §5 en PREFILL_LIMITS | evidence/T5-264k.log |
| §7 economía del aporte con aritmética en código y ADR pendiente marcado | evidence/T6-economia-aporte.log |
| BLOQUEOS con B-9 nuevo y comando de partida | evidence/T7-bloqueos.log |
| Paquete v12 autocontenido con SCALING_SECURITY.md y §7 dentro | evidence/T8-paquete-v12.log |

**Lo que la iter-27 NO afirma**: handoff entre máquinas físicas ni 264K
medido end-to-end (B-9: constantes declaradas, no mediciones); el cap por
ASN implementado en el prototipo TCP (normativo en §15, pendiente de
código); los CU/h de emisión con receipts reales (cifras declaradas del
operador; la conversión 1h→Xh es aritmética verificada sobre ellas).

### T9 iter-27 — paquete de revisión en TEXTO (respuesta al operador)
El arnés del revisor no acepta binarios: se generó el paquete de revisión en
texto plano desde el v12 extraído (no del árbol vivo) en
download/review-package/ — MOEV_01_INDEX.md (índice + tree completo con
sha256 de los 553 ficheros + tree_hash 8f45f49a… + receta de
reconstrucción), core-10 MOEV_02..10 (no-evidence íntegro + 30 logs
recientes con regla ≤100L íntegro / >100L 60+20 + inventario de los 250
logs con sha y 1ª línea), MOEV_09b 14 partes con la evidence ÍNTEGRA
(5,4 MB) y variante alternativa MOEV_part_01..12_of_12 a ≤245 KB. Los 68
binarios (bundle 33 MB, corpus de fuzz, 1 log no-UTF8) quedan excluidos
del texto con su sha256 en el INDEX. VERIFICADO: re-parse byte-exacto de
todo lo generado — 776 bloques íntegros sha-verificados + 4 truncados (2
logs únicos >100L × 2 variantes) con sha declarado == original, 0
mismatches, cobertura completa 485/485 (265 con bloque + 220 por
inventario + 250 íntegros en 09b). → evidence/T_REVIEW_PACKAGE.log.
Hallazgos del camino arreglados antes de entregar: parser inicial tragaba
bloques, los corpus contienen marcadores falsos del propio formato, un log
con \r sueltos exigía lectura por bytes, y 09b llevaba los recientes
truncados. El v12 (2d757021…) sigue siendo el artefacto de DESPLIEGUE.

### T9b iter-27 — reubicación del paquete de revisión
Los 37 .md (INDEX + core-10 + 09b ×14 + tamaño fijo ×12) pasaron a la raíz
de download/ para descarga directa; en review-package/ solo queda material
de trabajo. Sin cambios de contenido — verificación de T9 intacta.

### T9c iter-27 — sincronización del repo con v12 (hallazgo de T9b)
Al commitear la reubicación (T9b) el índice arrastró ficheros que llevaban
SIN commitear desde iter-26/27: la disciplina de git add con rutas estrechas
dejó fuera 12 fuentes con las correcciones de clippy (mock_qwen4.rs,
replica.rs, verify.rs, sim.rs, lib.rs, coordinator_role.rs, bonsai,
cross_hardware, handoff_in_process, iss7, hotspots, routing), D1-tests.log,
3 fuzz-smoke y moev-completo.bundle. VERIFICADO contra el tar v12: los 16
son byte-idénticos (sha256 == sha del v12) — el repo quedó rezagado, no el
árbol. Este commit sincroniza además gates-2026-12-13.log y 12 entradas del
corpus de fuzz que están en v12 pero faltaban en git, y los scripts del
generador del paquete de revisión. upload/ (5 ficheros del operador) y
review-package/ (material de trabajo) quedan FUERA del repo.

### T9d iter-27 — respuesta a la revisión del grupo 10 (2026-12-13)
1. TRUNCADO: MOEV_10_TESTS_FIRMWARE.md está ÍNTEGRO en disco (138.473 B,
   30 bloques, verify OK); lo truncó el transporte del revisor a ~75 KB.
   Reempaquetado a ≤55 KB por scripts/split_group10.py: MOEV_10a_FIRMWARE_
   part1..3 (metadata+README / Cargo.lock / src/main.rs COMPLETO con su mod
   tests), MOEV_10b_TESTS_ACCEPTANCE, MOEV_10c_FUZZ — spans byte-exactos,
   re-sha-verificados contra v12 (776 OK · 0 mismatch · VEREDICTO OK).
2. ESP-HAL — la "contradicción" se disuelve con las dos eras: iter-11/17
   compiló con esp-hal 1.0.0-rc.0 + esp-wifi 0.15.1 exit 0 (ISSUES.md B4,
   CHANGELOG:198, evidence/nivel2-esp32s3-iter12.log:20); el manifest v12
   declara esp-hal 1.3 SIN esp-wifi/esp-alloc en el grafo porque la
   unificación de features con esp-wifi 0.15 falla (exit 101,
   __esp_wifi_builtin_scheduler: evidence/esp32-check-iter11.log:63-72,
   esp32-check.log:67-81) y README §8 lo declara NO COMPILADO. Manifests
   distintos, ambas afirmaciones ciertas. v13: validar el pinning al
   desbloquear la toolchain (ya estaba en el plan del README §7).
3. FRAGMENTACIÓN ESP-NOW: el revisor tiene razón — NO está en
   BLOQUEOS_EXTERNOS.md (grep sin matches; solo README invariante #6 y
   B-4/B-6 del prompt). Acción v13: incorporarla a BLOQUEOS_EXTERNOS.md
   junto con la implementación del formato [0xC0DE][idx][cnt][seq].
4. read_ready() #[instability::unstable], acople esp_app_desc↔
   esp-bootloader-esp-idf 0.7.0 y -Tlinkall.x del build.rs: deuda ya
   declarada (README §8); se listan como checks obligatorios del primer
   cargo check/espflash tras desbloqueo.
5. benches/ NO existe en el árbol v12 (el índice del grupo 10 declara 30
   ficheros = firmware 6 + tests/acceptance 2 + fuzz 22); los
   crates/*/tests (38 bloques) van en los core ya entregados: 02=9,
   03=3, 04=10, 05=16.

## Iteración 28 — 2026-12-13 (entrega consolidada: un zip, todo en texto)

- **T0 público**: TAR_UPLOAD_BLOCKED — tmpfiles.org sube el tar (upload OK)
  pero su /dl/ es curl-inverificable (302 → página viewer de 2.873 B, tanto
  plain como tokenizada; retención 60 min); 0x0.st, catbox.moe y
  transfer.sh inalcanzables (connect timeout 120-130 s); file.io 301
  Cloudflare + timeout 90 s; envs.sh 302 sin cuerpo; uguu.se sin DNS
  (evidence/T0-tar-publico.log con el error exacto de cada uno). Decisión
  del operador: abandono de la vía pública, entrega local en zip.
- **T1 archivo único**: MOEV_REVIEW_TODO.md — 8.007.971 B, part 1 of 1, SIN
  troceado por grupos: INDEX verbatim (tree 553 ficheros con sha256) + 485
  bloques byte-exactos ordenados por ruta. Origen: los 42 .md de iter-27
  (dedup por ruta, gana la versión NO truncada; 0 conflictos de sha).
  Los 42 .md sueltos se ARCHIVAN en review-package/archivo-iter27/
  (evidence/T1-review-package.log).
- **T2 reensamblado**: REVIEW_RECONSTRUYE_V12 — comparación directa contra
  el tar canónico: 485/485 ficheros de texto BYTE A BYTE idénticos al
  miembro del tar + 68/68 binarios por sha256 contra _meta.json
  (evidence/T2-reconstruccion.log; scripts/verify_reconstruccion.py).
- **Entrega**: MOEV_v12_completo.zip (26.775.339 B, 625 miembros, CRC OK)
  → carpeta con: moev/ (árbol v12 COMPLETO extraído del tar canónico),
  MOEV_REVIEW_TODO.md, LEEME.txt, _meta.json, sidecar .sha256 y logs
  evidence-iter28/. El tar.gz y su sidecar siguen en download/ raíz.
- Estado: v12 intacto (ningún fichero del árbol cambió); iter-28 solo
  empaquetado y verificación; el zip y el .md único son derivados
  sha-verificables del tar 2d757021.

## Iteración 29 — 2026-12-13 (rotación fractal: matemática del bucle E→B→A→D→C)

- **T1 modelo ejecutable**: scripts/rotation_model.py (semilla 2718) —
  5 piezas con teorema detrás y números de entrada MEDIDOS/declarados:
  [E] admisión P-K (32K: λ_admit 224/h, 128K: 32/h; el criterio de 30 s liga
  antes que la RAM), [B] 2-elecciones (d=2: carga máx 4 a n=10⁶ vs 9 con
  d=1), [A] DRR por aporte (cota 2q ∝N-independiente; ciclo jerárquico
  220 ms vs plano 2,00 s que ROMPE el límite), [D] handoff MBB (BBM pierde
  10.504 receipts ≈ λ·H teórico; MBB 0 en 200/200), [C] erasure binomial
  exacta (RS(20,12): 1,67× y 1,7e-03 pérdidas/año vs rep 3 1,1/año).
  3 bugs encontrados y corregidos EN el desarrollo (índice/carga en [B],
  KB→GB en [E], gaps-vs-tiempos en [D]) — el log muestra la versión final
  verificada (evidence/T1-rotacion-model.log).
- **T2 Rust**: cargo ausente (reciclaje #13; bootstrap P0-P7 lo reconstruye)
  → ISS-8 ABIERTO con criterio de cierre cuantificado (evidence/T2-sin-cargo.log).
- **T3 docs**: docs/ROTACION_FRACTAL.md (derivaciones completas + §6 qué NO
  está hecho), ADR-019 en DECISIONES.md, ISS-8 en ISSUES.md
  (evidence/T3-docs.log). v12 intacto: todo el trabajo es fichero nuevo
  encima del paquete canónico.

## Iteración 30 — 2026-12-13 (rotación fractal EN EL MOTOR + subida a GitHub)
- **T0 toolchain**: rustup 1.29.3 + Rust 1.100.1 (pin de bootstrap P1)
  reconstruidos tras el reciclaje; `cargo +1.100.1` operativo.
- **T1/T2 motor**: módulo `crates/moev-core/src/rotation/` — fair.rs (WDRR
  con pesos de credit::Rol y cap 2·Q_i), two_choices.rs (xorshift64\*,
  d-elecciones + jerárquico), epoch_seq.rs (dedup idempotente),
  erasure.rs (RS Cauchy GF(2⁸), MDS). Integración: `pub mod rotation` en
  lib.rs, `CoreError::Rotation(String)` en error.rs. 3 fallos de test
  encontrados y CORREGIDOS durante el desarrollo (métrica de la cota 2q
  mal escalada ×2, cota jerárquica multiplicativa no aditiva) — el log
  final muestra la versión corregida.
- **T3 verificación**: cargo test -p moev-core VERDE (48 tests: 38 lib +
  10 integración) con los 4 criterios de ISS-8
  (tests/rotation_cierre_iss8.rs). Hallazgo: coste_serializacion (iter-20,
  <100 µs/8 KB) falla SOLO con la suite completa corriendo a la vez
  (contención de CPU del sandbox) — verde en máquina desahogada
  (mock_qwen4_routing 4/4, 17,7 s).
- **Suite workspace**: 16 suites ok en la primera pasada; moev-consensus
  (proptest HotStuff) EXCEDE el presupuesto de este sandbox: 45+ CPU-min
  en debug sin terminar (protocolo propio de la CI del proyecto para este
  caso: EXCEEDED-900s → registrar en ESTADO). El gate de consenso lo
  ejecutan los runners reales de GitHub Actions tras el push
  (.github/workflows/ci.yml, timeout 900 s, perfil ci-debug).
- **T4 subida**: github.com/Forja-orca/MoEV — repo construido por
  subdirectory-filter (download/moev → raíz, historia completa), .gitignore
  reforzado, LICENSE Apache-2.0 preservada del remoto, README nuevo con
  banner (docs/moev-banner.png: orca —realismo digital— disolviéndose en
  capas de dibujo técnico; 4 intentos, elegido el de anatomía íntegra),
  auditoría de secretos y tamaños antes del push (evidence/T4-github.log).
  ISS-8 → IMPLEMENTADO; ISS-8b (MBB W=2 s) nueva tarea.

## Iteración 31 — 2026-12-13 (reconfirmación post-reciclaje + bloqueo de permisos GitHub)
- **Contexto**: sandbox reciclado entre sesiones. El mandato vigente exige
  la rotación fractal "probada, debugueada, verificada y confirmada dentro
  del conjunto de todo el motor": una reconfirmación en entorno limpio es
  la parte "confirmada" del ciclo. Toolchain pineada 1.100.1 sobrevivió al
  reciclaje (~/.rustup), cero reconstrucción necesaria.
- **T1 moev-core**: cargo test --locked -p moev-core VERDE **68/68**
  (38 lib + 30 integración; en iter-30 se contaron 48 porque la suite
  corría parcialmente) — incluidos los 4 criterios de ISS-8:
  cota WDRR 2q en saturación, máximo ln ln n con 2-elecciones, replay
  (epoch,seq) idempotente, RS(20,12) reconstruye con 8 pérdidas.
  evidence/iter31-T1-moevcore-reconfirm.log
- **T2 moev-consensus**: cargo test --locked --profile ci-debug VERDE
  **9/9** en ~35 s de reloj (proptest properties 33,3 s). HALLAZGO que
  corrige la nota de iter-30: el EXCEEDED-900s fue CONTENCIÓN de CPU del
  sandbox (suite completa a la vez, perfil debug), no coste intrínseco;
  en máquina desahogada el presupuesto de 900 s sobra por 25×. El diseño
  del perfil ci-debug queda VALIDADO, no solo tolerado.
  evidence/iter31-T2-consensus-reconfirm.log
- **T3 push GitHub — BLOQUEO EXTERNO NUEVO (B-10)**: el App/plugin GitHub
  del sandbox NO tiene permiso de escritura sobre Forja-orca/MoEV: la
  creación del tree devuelve `403 Resource not accessible by integration`.
  Lectura OK (ls-remote 200; remoto = placeholder Initial commit 213c4f84,
  LICENSE + README 40 B). Mandato: NO se reintenta con los mismos
  parámetros. Salida operativa: añadir el repo al alcance del App
  (Settings → Applications → GitHub integration) o push manual desde el
  bundle git (download/moev-historia-completa.bundle, historia completa
  de 60 commits). evidence/iter31-T3-github-permisos.log
- **Fix incluido**: .github/workflows/ci.yml tenía YAML corrupto
  (`branches: ain]` → `branches: [main]`); el workflow no parseaba —
  detectado al preparar el push, corregido y validado con parser YAML
  (commit de fix en la historia local).
- **Veredicto**: MOTOR CONFIRMADO en entorno limpio — la rotación fractal
  (ADR-019) sigue probada/debugueada/verificada/confirmada dentro del
  conjunto (moev-core + moev-consensus verdes sobre el árbol exacto del
  clone). v12 y el paquete iter-28 (MOEV_REVIEW_TODO.md,
  REVIEW_RECONSTRUYE_V12) intactos.

## Iteración 32 — 2026-12-13 (iter-28 cerrado con el operador + ISS-8b cerrado en el motor)
- **Contexto**: el operador RESTAURÓ el tar canónico v12
  (upload/moev-iter27-canonico-20261213(1).tar.gz → 25.143.904 B, sha256
  2d757021… byte-exacto contra sidecar y _meta.json) y aportó el ZIP
  MOEV_v12_completo.zip (26.775.339 B, sha 048999ab…, 625 ficheros). La
  cadena de custodia queda re-sellada sin reconstrucciones.
- **T0 ronda 2 (evidencia exacta)**: tmpfiles.org acepta el binario
  (HTTP 200) pero la descarga devuelve HTML de 2.876 B (302 → página, sin
  round-trip de sha); 0x0.st y transfer.sh connection timeout; file.io
  timeout a 300 s. VEREDICTO: TAR_UPLOAD_BLOCKED (ronda 2),
  evidence/T0-tar-publico.log. Canal durable ADOPTADO: el repo GitHub.
- **GitHub DESBLOQUEADO (B-10 resuelto)**: el 403 "Resource not accessible
  by integration" de iter-31 desapareció tras ampliar el operador el
  alcance del App. Primer commit REAL del proyecto:
  a5d770b (review/v12/README.md). La carpeta UNA queda publicada en
  github.com/Forja-orca/MoEV/tree/main/review/v12.
- **T1 plan B por bytes**: MOEV_REVIEW_part_01..04_of_04.md (2.001.993 /
  2.001.993 / 2.001.992 / 2.001.993 B; ≤2,5 MB), cabecera verbatim
  "part N of M, bytes [a..b], files [x..y]", un solo nivel, sin grupos
  lógicos. Recomposición (quitar línea 1 + concatenar) = 8.007.971 B
  byte-idénticos al MOEV_REVIEW_TODO.md canónico. evidence/T1-review-package.log
- **T2 RE-CONFIRMADO**: contra el tar restaurado, 485/485 bloques de texto
  BYTE A BYTE + 68/68 binarios por sha → REVIEW_RECONSTRUYE_V12; cadena de
  4 partes también verificada. evidence/T2-reconstruccion.log
- **LAB — ISS-8b CERRADO**: la ventana make-before-break W=2 s ya es motor
  y contrato: crates/moev-core/src/rotation/mbb.rs (MbbPlan con validación
  demostrable μ_A+μ_B ≥ λ y W ≥ W_min = H+3·RTT; MbbHandoff simulador
  determinista xorshift64*; sin dependencias nuevas; unsafe prohibido) +
  tests/rotation_iss8b_mbb.rs (criterios a-d) + HANDOFF_CONTRACT §8.1.
  Suite completa moev-core: 75/75 verde (12 binarios, 0 fallos) — probada,
  debugueada, verificada y confirmada dentro del conjunto.
  evidence/T1-iss8b-mbb.log
- **Docs**: ISSUES.md ISS-8b → CERRADO; DECISIONES.md ADR-019 [D]
  actualizada (propuesta → motor+contrato); RELEASE_NOTES iter-32.
- **Veredicto**: ENTREGA_CERRADA_ITER_28 + ISS8B_CERRADO — el bucle
  fractal E→B→A→D→C está completo en las cinco piezas; el canal público
  durable es la carpeta review/v12 del repo (el binario viaja por el ZIP
  del operador con su sha sellado).

## Iteración 33 — 2026-12-13 (ITERACIÓN 28 cerrada: entrega pública del paquete de revisión v12)
- **T0 (bloqueante) — TAR_UPLOAD_BLOCKED, errores exactos por servicio**:
  cadena prescrita tmpfiles→0x0.st→file.io→transfer.sh con round-trip sha256
  (éxito solo si el GET devuelve los bytes EXACTOS del tar): tmpfiles sube
  (HTTP 200) pero su /dl/ devuelve HTML de 2.873 B (sha MISMATCH — reproduce
  la ronda 1); 0x0.st y transfer.sh: Network unreachable (Errno 101, salida
  del sandbox); file.io: HTTP 200 con la landing HTML en vez del JSON de su
  API. Disciplina de salida aplicada: veredicto + error EXACTO de cada
  servicio en evidence/T0-tar-publico.log.
- **T1 — T1_OK**: MOEV_REVIEW_TODO.md (8.007.971 B, sha 6ce432028f02ecb9…)
  troceado en 4 PARTES FIJAS POR BYTES (2.001.993 / 2.001.993 / 2.001.992 /
  2.001.993 B — todas ≤2,5 MB), cabeceras verbatim `part N of M, bytes
  [a..b], files [x..y]`, UN solo nivel, sin troceado anidado, sin grupos
  lógicos (fronteras solo aritméticas), cobertura contigua [0..8007971].
  evidence/T1-review-package.log
- **T2 — REVIEW_RECONSTRUYE_V12**: recomposición independiente (quitar línea
  1 de cada parte, concatenar en orden 1→4) → 8.007.971 B con sha256
  IDÉNTICO al paquete original; cabeceras en orden y rangos contiguos
  verificados. evidence/T2-reconstruccion.log
- **T3 — docs y canal público**: RELEASE_NOTES.md actualizado (iter-33) y
  publicado en github.com/Forja-orca/MoEV junto con el MANIFEST de
  integridad del paquete (evidence/review-v12-MANIFEST.sha256, 553 entradas
  = 485 texto + 68 binarios) y los 4 logs de evidencia (T0-T3). LEDGER.md
  actualizado localmente (esta entrada, canónica para el próximo paquete);
  su push va con la sincronización completa del árbol.
- **Canal de entrega efectivo**: github.com/Forja-orca/MoEV — carpeta
  review/v12 (README de recomposición, evidencias T0-T3, motor ISS-8b con
  mbb.rs + criterios, ROTACION_FRACTAL.md) + partes descargables de la
  sesión; el ZIP del operador MOEV_v12_completo.zip (048999ab81edb666…) lleva
  el tar binario (2d7570216add593ed7d2c66c77c1f0665bee47ebfe97b888f1bc7aab400bc8e1).
  ISS-8b sigue CERRADO (iter-32): ventana MBB W=2 s en motor y contrato.
- **Corrección iter-33 (misma sesión)**: la copia íntegra del MANIFEST
  publicada en GitHub contenía errores de transcripción del canal del agente
  (57.060 B vs 56.975 B canónicos); retirada y sustituida por un puntero con
  las anclas de integridad clave. El manifest canónico (553 entradas) viaja
  dentro del paquete v12 y se verifica con sha256sum -c.
  evidence/T3-docs.log (bloque CORRECCIÓN).

## Iteración 34 — 2026-12-16 (reconfirmación post-reciclaje + empaquetado sellado del paquete iter-33)

- **Reconfirmación fresca en sandbox nuevo**: el toolchain volvió a
  desaparecer con el reciclaje; reconstruido con el método canónico (rustup
  estático + pin 1.100.1, RECOVERY.md) y la suite de moev-core re-ejecutada
  COMPLETA con `cargo test --locked -p moev-core`: 13 binarios OK, **81
  tests verdes, 0 fallos, exit 0**. Refuerza la evidencia del run final
  previo (iter33-entrega/evidence/T2-T3-tests.log, post-fix del assert que
  codificaba el cero). Copia de evidencia moev: evidence/D1b-suite-iter34-
  fresco.log; en el paquete: evidence/T4-suite-fresca-iter34.log.
- **Empaquetado sellado**: MANIFEST.sha256 regenerado sobre iter33-entrega
  (7 ficheros: informe + engine/{iter33_dolores_cierre.rs, mbb.rs} + 3 logs
  de evidencia + oráculo; `sha256sum -c` OK) y zip construido y verificado
  BYTE A BYTE (8 miembros re-leídos del zip y comparados contra el origen):
  `moev-iter33-dolores-regla1porciento.zip` (35.285 B), sha256
  1acc2612ee8d24797ca1da18e8141e9e0f7527dcef162c320da03d7d7bc9b63a, con
  sidecar `.zip.sha256` verificado. El oráculo iter-33 re-ejecutado en el
  sandbox nuevo (cota 2q en dominio: 0 violaciones; cap ≤ r: mejora ×1667).
- **Hallazgo μ_B ≥ λ**: queda PROPUESTO (informe §3, evidencia D1b) para la
  iteración siguiente — la corrección de `MbbPlan::validate()` no se aplica
  en cierre de contrato; el test D1b ya es la barrera cuantitativa que falla
  si alguien aprueba un plan insostenible sin el check.
- **Veredicto**: PAQUETE_ITER33_SELLADO + SUITE_81/81_RECONFIRMADA.

## Iteración 35 — 2026-12-17 (validate() exige μ_B ≥ λ: la ley D1b se convierte en PUERTA + estado del motor en GitHub)

- **La corrección propuesta en iter-34 queda APLICADA** (barrera D1b):
  `MbbPlan::validate()` exige AHORA las dos condiciones de capacidad —
  solape `μ_A + μ_B ≥ λ` (drift ≤ 0, sin cambios) **Y** sostenimiento
  post-solape `μ_B ≥ λ` (NUEVA, frontera INCLUSIVA: `μ_B = λ` es drift 0).
  Justificación cuantitativa: desde el cierre de A (`t ≥ H`) B sirve
  SOLO; con `μ_B = λ(1−ε)` la ley medida por D1b da pico
  `≈ ε·λ·(W−H)` en el solape y crecimiento SIN cota tras `W` → desborde
  del buffer de 1.000. iter-32/33 aceptaban planes de esa clase — la
  propia referencia 6.000/6.000 lo era: ε = 0,4 → pico ≈ ε·λ·(W−H) =
  3.760 > buffer 1.000, y cola no acotada después del cierre de A.
- **API** (`crates/moev-core/src/rotation/mbb.rs`): nuevo
  `MbbError::CapacidadPostSolapeInsuficiente { lambda, mu_b }` y
  `MbbPlan::sostenible_post_solape()`; `viable()` conserva su semántica
  documentada (condición del SOLAPE — sin cambiar llamadores existentes).
  Orden de rechazo fail-closed: capacidad del solape → sostenimiento →
  ventana. Doc de módulo (`rotation/mod.rs`) actualizada.
- **Tests**: nuevo `rotation::mbb::tests::plan_rechaza_b_solo_insostenible_iter35`
  (rechaza la referencia antigua 6.000/6.000 y el déficit ε = 0,12 de
  dolor1b; frontera exacta μ_B = λ aceptada). `dolor1b` verifica ahora
  que la PUERTA rechaza los planes deficitarios y SIGUE midiendo la ley
  con el simulador local (que no pasa por la puerta). La referencia del
  contrato pasa a μ_B = λ = 10.000 — la misma elección que `plan_sim()`
  de `tests/rotation_iss8b_mbb.rs` ya usaba desde iter-33 («Plan
  SOSTENIBLE… B sostiene λ en régimen»); H, W_min, λ·H = 10.600 y
  λ·W = 20.000 NO cambian. Las constantes selladas iter-33 no se tocan.
  **Suite: 82 tests (42 lib + 40 integración) VERDES en debug Y release,
  exit 0 en ambos perfiles** (81 previos + 1 nuevo; toolchain pin 1.100.1).
  → evidence/iter35-mbb-muB-ge-lambda.log ·
  patch: evidence/iter35-mbb-validate-muB-ge-lambda.patch
- **Estado en GitHub (CORREGIDO 2026-12-17)**: la versión anterior de esta
  entrada afirmaba un repo `Forja-orca/MoEV-motor` que NUNCA llegó a
  crearse (verificado por API el 2026-12-17: la cuenta sólo tiene
  `tylluan` y `MoEV`) — afirmación sin log, retirada. Lo REAL, con el
  permiso explícito del operador («subir la última versión total que
  tengamos íntegra») y el plugin GitHub autenticado como Forja-orca
  (resuelve el B-10 de iter-31, 403): empuje ADITIVO del árbol del motor
  COMPLETO a **Forja-orca/MoEV** bajo el prefijo `moev/` — la línea de
  entrega pública existente (LICENSE, README, RELEASE_NOTES, evidence/,
  iter35/, review/) queda INTACTA. Canal: API GitHub por lotes
  (`push_files`), verificación byte a byte por blob-sha256 de cada
  fichero y del árbol completo. Los 68 binarios (corpus fuzz, banner,
  log P4) y los 16 ficheros de texto > 60 KB (14 de kv-ext-runs y 2 CDX
  de SBOM) viajan como ESPEJOS etiquetados (`*.gz.b64`, chunks de
  banner) reconstruibles con `base64 -d | gunzip`; cada fichero queda
  verificado por sha256 en el MANIFEST `SUBIDA-2026-12-17.sha256`.
  El HISTÓRICO git (55+ commits, historias no relacionadas) sigue
  siendo push manual del operador.
  → evidence/iter35-github-push.log
- **Verificación fresca (2026-12-17, re-ejecución en sandbox reciclado)**:
  toolchain reinstalada desde cero (rustup-init local, pin 1.100.1) y
  suite `cargo test --locked -p moev-core --no-fail-fast`: **82/82 VERDES
  en debug (DEBUG_EXIT=0) y 82/82 en release (RELEASE_EXIT=0)** —
  confirma la PUERTA en ambos perfiles sobre entorno reconstruido.
  → evidence/iter35-baseline-fresco-20261217-debug.log ·
  evidence/iter35-baseline-fresco-20261217-release.log
- **Workspace COMPLETO (2026-12-17, gate D1 canónico)**:
  `cargo test --workspace --release --locked --no-fail-fast`:
  **188 tests PASSED, 0 FAILED, 58 suites, WORKSPACE_RELEASE_EXIT=0**,
  incl. `pentest_receipts ... ok` explícito. En debug el workspace corre
  parcial (51 tests de 16 suites, 0 fallos) y los proptests de
  moev-consensus en debug puro NO son viables (>60 min; de ahí el perfil
  `ci-debug` de iter-17) — el conteo canónico del workspace se toma en
  release (gate D1). La base no cae: 81 (iter-34 core) → 82 (iter-35
  core) → 188 (workspace release).
  → evidence/iter35-baseline-workspace-20261217-release.log ·
  evidence/iter35-baseline-workspace-20261217-debug-PARCIAL.log
- **Veredicto**: PUERTA_μB≥λ_APLICADA + SUITE_82/82_RECONFIRMADA
  (debug+release, 2026-12-16 y re-verificada 2026-12-17) + ARBOL_EN_GITHUB.
- **Restauración post-reciclaje del árbol (2026-12-17, carga completa a
  GitHub)**: el reciclaje del sandbox degradó ficheros en disco. Se
  verificó el árbol contra el estado pool sellado
  (`SUBIDA-2026-12-17.sha256`, 533 entradas): 497 exactas de partida;
  restauración con bytes verificados de 17 ficheros desde el oráculo v12
  (`MOEV_v12_completo`), 7 sidecars de paquetes desde `upload/`/
  `download/` y `docs/ITER35_INFORME.md` desde el paquete iter-35
  (504/533 exactas al final; las 15 restantes son docs legítimamente
  más nuevas: LEDGER/DECISIONES/ISSUES/BLOQUEOS/RELEASE_NOTES + este
  árbol de publicación). NO recuperables los bytes pool de
  `crates/moev-core/src/lib.rs` (19973fed…) y `error.rs` (9eec9eaf…):
  reconstruidos con comentario en el propio fichero — lib.rs = oráculo
  v12 (ab84da73…, declara `mock_qwen4`) + `pub mod rotation;`
  (integrado iter-32); error.rs = oráculo + variante
  `CoreError::Rotation(String)` con la firma exacta de sus 13 usos en
  `rotation/*.rs`. El reciclaje además había dejado un
  `moev-net/Cargo.toml` pre-iter-26 que rompía la consistencia del lock:
  restaurado con bytes del oráculo y `Cargo.lock` eb222fcc… verificado
  CONSISTENTE (`cargo metadata` sin diff). Suite re-ejecutada tras la
  restauración: `evidence/iter35-regresion-final.log`.

---

## Iteración 36 — Gateway local para la app de escritorio (F0+F1, en revisión)

**Objetivo**: el operador pidió la app de escritorio (egui como UI; Rune
como capa de reglas, no interfaz — propuesta revisada 2026-12-17). F0+F1 =
esqueleto del gateway con el contrato de seguridad completo, ANTES de meter
la UI. El diff viaja aparte para revisión del operador antes de cualquier
integración a la línea canónica.

- **F0 `crates/moev-gateway`** (nuevo, librería): axum 0.8 en
  `127.0.0.1:8787` (loopback fail-closed; un bind no-loopback exige
  `allow_remote_bind`), endpoints `/health` (sin auth), `/v1/models`,
  `/v1/chat/completions` y `/message`; auth Bearer con keys `sk-moev-…`
  generadas en memoria y mostradas UNA vez; el almacén (`KeyStore`) guarda
  SOLO digestos SHA-256 — ni el keychain del SO (feature `os-keychain`,
  default ON) ve la key cruda; comparación en tiempo constante (subtle)
  sin salida temprana; rate limit 429 con `Retry-After` por key; config
  TOML que RECHAZA claves de secreto (fail-closed); rotación de keys en
  caliente; `stream:true` → 501 (F3).
- **F1 puente con el motor**: el consumo se contabiliza con las funciones
  puras de `moev_core::credit` (`cu_consumido_milli`/`cu_emitido_milli`,
  §8.1 — la MISMA aritmética entera del comité, sin contadores propios);
  saldo en `QuotaReader` volátil (F1); el trait ya es el contrato para
  `LedgerQuotaReader` sobre `SessionLog` cuando moev-node publique la
  codificación del ledger de crédito (iter-37). Backend: trait
  `InferenceBackend` con `DisabledBackend` (503 fail-closed sin config) y
  proxy mínimo a llama-server (`/completion`, ureq).
- **Tests**: 17 nuevos (`tests/gateway_tests.rs`): auth 401 ×3, /health
  sin auth, /v1/models con formato de key, rate limit 429+Retry-After,
  cuota insuficiente 429 `insufficient_quota`, cargo real 40 mCU para 100
  tokens tiny/M8B, backend 503, stream 501, modelo 404, config sin
  secretos, bind no-loopback, keys volátiles sin persistencia, rotación
  invalida la anterior. Clippy nivel CI (`--no-deps`, `-D warnings -W
  pedantic -W nursery`): 0 errores. Suite moev-core: 82/82 SIN CAMBIOS.
  → evidence/iter36-gateway-f0f1.log
- **Cargo.lock**: deps nuevas (axum, keyring, tower…; subtle/sha2/ureq ya
  estaban) — el pin 1.100.1 no cambia.
- **Nota honesta**: clippy SIN --no-deps señala lints pedantic
  preexistentes en moev-core/src/rotation/{erasure,mbb,epoch_seq}.rs
  (estado previo al gateway; el CI de Actions aún no corre en el repo).
  Fuera del alcance F0+F1 — reportado para iter-37.
- **Estado del empuje a GitHub** (hilo paralelo): solo01+solo02 en main
  (b87e3acb, 951054c4, 6619846d) verificados 14/14 blob-sha256;
  BLOQUEOS_EXTERNOS.md sellado recuperado localmente (mdzip+\n reproduce
  `3e9f6d3b…` exacto); la continuación (solo03+) requiere reexponer el
  canal de escritura GitHub en el sandbox.
- **Veredicto**: F0+F1_COMPLETADOS — DIFF_EN_REVISION_DEL_OPERADOR (sin
  merge a la línea canónica hasta el visto bueno).

### Iteración 36 — CIERRE de F0+F1 tras revisión del operador (2026-12-17)

El operador firmó sign-off condicional con 8 preguntas de verificación
(P1-P8). Respuestas y hardening aplicado ANTES de dar luz verde a F2:

- **P1 (CSPRNG)**: `getrandom::getrandom(&mut buf)` explícito en
  `generate_key` (auth.rs:38) — cumplido de fábrica, sin cambios.
- **P3 (tiempo constante)**: `verify()` reescrito SIN branches por
  entrada: bucle completo sin salida temprana + selección del id por
  máscara constante (`hit=1 → conserva i`). La única decisión de flujo
  sobre el resultado es construir el `Result` final tras el agregado.
- **P5 (auditoría)**: implementada (era F4, subida por revisión): módulo
  `audit.rs` — middleware con línea JSON por petición a stdout: `ts`,
  `method`, `path`, `status`, `dur_ms`, `key_id` (8 hex del SHA-256 de la
  cabecera; jamás la key cruda ni cuerpos). Función pura testeable
  (`audit_line`) + test `audit_line_sin_secretos`.
- **P7 (CORS/bind)**: `CorsLayer::new()` — cero cabeceras CORS emitidas
  (cerrado por diseño, los navegadores quedan bloqueados); aviso
  EXPLÍCITO al arrancar con bind no-loopback.
- **P4 (rate limit)**: documentado volátil/por-key + tope duro de 4096
  subjects con denegación fail-closed (un subject solo entra con key
  VÁLIDA; el cap es cinturón y tirantes). Test `rate_limit_map_acotado`.
- **P6 (schema OpenAI)**: campos desconocidos (`n`, `top_p`, `stop`,
  `presence_penalty`, `frequency_penalty`) se ACEPTAN y se IGNORAN
  (serde default) — test `chat_campos_openai_desconocidos_ignorados`;
  `stream:true` sigue → 501.
- **P2 (key perdida)**: intencional y documentado en
  `docs/DESKTOP_APP.md` §1.2 — no hay recuperación, solo rotación.
- **P8 (receipts)**: confirmado — F1 no verifica receipts en NINGÚN
  endpoint; F3 introduce receipts reales con comité.
- **§6.2**: lista fail-closed ampliada 7→10 (`credentials`, `auth`,
  `bearer` — captura secciones `[auth]`); test añadido.
- **C2 (cuota volátil)**: requisito F2-2 fijado en `docs/DESKTOP_APP.md`
  §3.2 (banner obligatorio en la pantalla Cuota).
- **C3 (CI)**: verificado que `ci.yml` lintea el workspace completo sin
  `--no-deps` (líneas 36/97) y fallaría con los lints preexistentes de
  `moev-core/src/rotation/` → decisión B del operador: fixear en commit
  separado en iter-37.
- **C1 (FUSE)**: incidente del 2026-12-17 (~17:30-18:30 UTC, 93 ficheros
  perdidos y restaurados byte-exacto desde el espejo PolarFS con sha256
  contra el sello; 0 sin fuente). Si reaparece en iter-37 → diagnosticar
  el mount (comparar `/home/z/my-project` vs `/tmp/my-project`, remontar)
  y NO asumir que los tests verdes implican árbol íntegro: barrer el
  sello SIEMPRE antes de firmar una iteración.
- **Nuevos tests**: 21 en total (17 + 4 de hardening). Clippy nivel CI
  (`--no-deps`): 0 errores. moev-core 82/82 sin cambios. Regresión
  release del workspace completo re-ejecutada tras el hardening (209
  esperados) → evidence/iter36-gateway-f0f1.log +
  evidence/iter36-release-workspace-f0f1.log.
- **Veredicto**: F0+F1_CERRADO_TRAS_REVISION — luz verde a F2 con los
  requisitos de `docs/DESKTOP_APP.md` §3.

## Iteración 37 — Fusión de las dos líneas temporales y rescate a GitHub (2026-12-19)

Contexto: el árbol V1 (589 ficheros) quedó salvado en GitHub por el sync
del operador (commit `eb11ba57`, 2026-12-18, gates verdes en su máquina:
clippy estricto EXIT 0, fmt EXIT 0, moev-core 82/82, workspace EXIT 0).
Esta sesión completa la fusión subiendo la línea V2 (gateway iter-36):

- **Descubrimiento de formato**: el repo GitHub usa objetos git SHA-256
  (los IDs de blob de la API son de 64 hex = sha256("blob N\\0"+contenido)).
  Verificación round-trip byte-exacto por curl de raw.githubusercontent +
  gitblob local: **11/11 ficheros del crate moev-gateway OK**.
- **Subido**: `moev/crates/moev-gateway/` completo (Cargo.toml + 8 src +
  tests/gateway_tests.rs, 21 tests F0+F1) — commits `622480c0` + `9e3fe3c1`.
- **Subido tras el crate**: `moev/evidence/iter36-gateway-f0f1.log`,
  `moev/evidence/iter36-release-workspace-f0f1.log`,
  `moev/docs/DESKTOP_APP.md` y
  `moev/docs/historial/LEDGER-continuacion-sandbox-20261219.md` (la cola
  canónica de este LEDGER desde iter-32, byte-exacta).
- **MEMORIA_SESIONES.md** en la raíz del repo (`a630bb83`) + actualización
  v2 de esta sesión con el estado de la fusión.
- **LEDGER remoto**: el `moev/LEDGER.md` de GitHub (blob `f8953783…`,
  94.861 B) es la versión del sync del operador: prefijo compartido con el
  local verificado byte a byte (0..80378) + cola propia del operador
  (14.482 B, sha256 `fa330b00…`, 214 líneas únicas: su cuenta de iter-32/33
  y la reorganización del workspace con verificación Windows). NO se
  sobrescribe a ciegas (regla A9): la continuación canónica del sandbox
  queda archivada en docs/historial/ y la fusión completa del LEDGER queda
  documentada como tarea (receta en MEMORIA_SESIONES.md §4).
- **Delta de Cargo NO aplicado al árbol remoto** (decisión explícita): el
  crate queda INERTE hasta aplicar el diff `iter36-moev-gateway-f0f1.diff`
  (alta del miembro en Cargo.toml + deps nuevas en Cargo.lock; 77.513 B,
  copia local en el sandbox y en poder del operador — fue la base de la
  revisión F0+F1). Sin el delta, cargo ignora el crate: los gates del
  árbol sincronizado siguen intactos.
- **MoEV-V2**: verificado que NO existe como repo bajo Forja-orca (solo
  `tylluan` y `MoEV`). La línea V2 vive dentro de `Forja-orca/MoEV`.
- **Pendientes**: (1) fusionar las dos colas del LEDGER (receta en
  MEMORIA §4); (2) aplicar el delta de Cargo y re-verificar
  `cargo test --locked --workspace` con el gateway activo; (3) subir el
  diff a `review/` cuando el ancho de banda de sesión lo permita;
  (4) F2 (app de escritorio) según `docs/DESKTOP_APP.md` §3.
- **Anclas de commits de esta fusión (2026-12-19)**: `a630bb83` (MEMORIA
  v1) · `622480c0` + `9e3fe3c1` (crate gateway) · `5720187` (evidencia +
  DESKTOP_APP.md) · `5226ed65` (cola LEDGER en docs/historial/ + MEMORIA
  v2 raíz) · `fad1b5c4` (copia canónica MEMORIA en moev/docs/) ·
  `e28240fa` (corrección de integridad del log de regresión: '0 passed'
  → '1 passed' en iss5_block_sync, detectada por el barrido round-trip).
- **Verificación final**: barrido round-trip curl de 17 ficheros + ancla
  del LEDGER remoto → 18/18 OK, 0 fallos — FUSION_VERIFICADA
  → evidence/iter37-verificacion-final.log

## Iteración 38 — Cierre de la fusión: LEDGER canónico único + delta de Cargo preparado (2026-12-19)

Objetivo (usuario): "fusionar el proyecto en uno solo (era su objetivo desde
el principio) y preservar todo en GitHub para no volver a perderlo".

- **Frontera del prefijo CORREGIDA**: el prefijo común verificado byte a
  byte es 80.379 B (la MEMORIA registraba 0..80378; desajuste de 1). Con
  P=80379: cola del operador = 14.482 B sha256 `fa330b00…` MATCH exacto con
  el registro de la MEMORIA; cola canónica del sandbox = 22.629 B, y el
  archivo `docs/historial/LEDGER-continuacion-sandbox-20261219.md`
  (22.004 B) es byte-exacto con sus primeros 22.004 B. Remoto
  `moev/LEDGER.md`: 94.861 B (curl, sha256 `df7f13b6…`); local: 103.008 B.
- **Hallazgo nuevo (Cargo)**: el lock del sync del operador (52.616 B, 204
  paquetes, windows-targets 0.52.6) NO es el baseline del diff iter-36:
  `patch` falla 2/2 hunks de Cargo.lock y `git apply` falla además en el
  pseudo-cabecera informativo del diff (`diff --git a/Cargo.toml (alta del
  miembro)`, sin hunks). El delta REAL de Cargo.toml es exactamente UNA
  línea: `"crates/moev-gateway"` en `workspace.members` (verificado remoto
  vs sandbox). El lock canónico del sandbox (62.924 B, 231 paquetes,
  sha256 `313f8ca1…`) trae las 27 deps nuevas del gateway (axum, tokio,
  tower, tower-http, keyring, ureq…) y 9 bumps windows-* (0.52.6→0.53.x).
- **Decisión documentada**: sustitución ÍNTEGRA del par Cargo remoto por el
  par canónico del sandbox (Cargo.toml 1.322 B sha256 `5aec1ad4…` +
  Cargo.lock 62.924 B sha256 `313f8ca1…`) — es el estado con el que iter-36
  selló 21 tests del gateway y la regresión release del workspace
  (209 passed). `--locked` reproducible. La ejecución local de cargo no es
  posible en esta sesión (binario cargo perdido en el reciclaje del
  sandbox); la máquina del operador ejecutará sus gates al hacer pull
  (flujo habitual: clippy estricto, fmt, moev-core 82/82, workspace).
- **LEDGER_final construido y sellado localmente**: prefijo (80.379 B) +
  cola sandbox (22.629 B, iter-32→38) + APÉNDICE "Cuenta del operador
  (sync 2026-12-18)" con los 14.482 B byte-intactos en bloque cercado (su
  cola arranca completando el encabezado de iter-32; el `## ` compartido
  quedó en el cuerpo común).
- **Push: BLOQUEADO en esta sesión.** El canal de escritura GitHub no
  respondió tras intentos repetidos (lectura pública OK vía curl; la
  escritura exige el canal del plugin). Todo el material queda preparado,
  sellado y con MANIFEST en `iter38-stage/` del sandbox: LEDGER_final →
  `moev/LEDGER.md`, par Cargo → `moev/Cargo.toml` + `moev/Cargo.lock`,
  MEMORIA v3 → raíz y `moev/docs/`, estado de esta verificación como
  `moev/evidence/iter38-fusion-preparada.log`, y el diff iter-36 pendiente
  de `review/iter36-moev-gateway-f0f1.diff`. El push queda como UN solo
  paso siguiendo `iter38-stage/PUSH_PLAN.md` cuando el canal se reexponga.
- **Anclas de commit**: PENDIENTES hasta el push.

---

# Apéndice — Cuenta del operador (sync 2026-12-18)

Cola propia del `moev/LEDGER.md` remoto (sincronizado por el operador,
94.861 B): bytes 80.379..94.861, conservados ÍNTEGROS y byte-exactos
(14.482 B, sha256 `fa330b00951eda1947a07d2f72da977b3c99ec3e33839bc3d74f6fbe5289868a`). La cola arranca completando el
encabezado de iter-32 cuyo prefijo `## ` compartido quedó en el cuerpo
común de este LEDGER; se reproduce tal cual, sin reindentar, como cuenta
histórica del mismo tramo desde la máquina del operador (regla A9: no se
sobrescribe, se archiva con origen documentado).

```text
iter-32 (2026-12-13) — ISS-8b: ventana MBB en el motor (integrado 2026-12-14)

- **Qué es**: cierre de ISS-8b — la ventana make-before-break W = 2,00 s
  pasa de propuesta (ADR-019) a CÓDIGO EN EL MOTOR. Las piezas
  (`rotation/mbb.rs`, `rotation/mod.rs` con `pub mod mbb`,
  `tests/rotation_iss8b_mbb.rs`, `docs/ROTACION_FRACTAL.md` estado
  iter-32) se generaron en el sandbox y SOLO viajaron como fragmentos de
  revisión pública (repo Forja-orca/MoEV, `review/v12/engine/`, commit
  `fd83e2a`); nunca se commitearon a la historia del motor. En la
  reorganización del workspace (2026-12-14) se integraron byte-a-byte
  (blobs LF extraídos con `git cat-file`, verificados contra el
  MANIFEST del paquete).
- **Evidencia original** (del paquete de revisión v12, evidence/T0-T3):
  suite `cargo test --locked -p moev-core` **75/75 verdes** (12
  binarios); criterio (a): MBB pierde 0 en 200/200 handoffs Poisson
  (λ = 10.000 rec/s), BBM pierde ≈ λ·H ≈ 10.500 en 200/200 (Poisson
  confirmada); criterio (c): `W_min = H + 3·RTT = 1,50 s ≤ W = 2,00 s`,
  planes insuficientes RECHAZADOS con error tipado; criterio (d): pico de
  cola ≤ cota de Lyapunov λ·H·1,1 + 100 en 50/50 trials.
- **Pendiente known**: `HANDOFF_CONTRACT.md` §8.1 (referenciada por
  `docs/ROTACION_FRACTAL.md`) no viaja en ningún paquete local —
  recuperable solo desde el sandbox original o reescribiéndola desde el
  código ya implementado (`MbbPlan::validate()` + `EpochSeqGuard`).

## iter-33 (2026-12-13) — cierre científico de los 5 dolores + Regla del 1% (integrado 2026-12-14)

- **Qué es**: los 5 dolores de la revisión externa dejan de ser
  afirmaciones y pasan a leyes cuantitativas falsables, cada una con su
  test verde; la Regla del 1% se investiga de abajo arriba (física,
  termodinámica, telecom, biología) y cierra con la conclusión jurídica
  UE: robar el 1% es delito; consentir el 1% es un producto — el ledger
  de crédito. Informe completo: `docs/ITER33_INFORME.md` (20.011 B).
- **Piezas integradas** (paquete sellado
  `moev-iter33-dolores-regla1porciento.zip`, MANIFEST copiado a
  `evidence/iter33-paquete-MANIFEST.sha256`):
  `tests/iter33_dolores_cierre.rs` (D1, D1b, D2, D3, D4, D5),
  `rotation/mbb.rs` actualizado (`T_VERIF_REF_S` 0,0 → 0,01: el dolor 2
  —constante-cero presentada como medida— se cierra midiendo 7,87 ms/op
  en BLAKE3+Ed25519 perfil debug, 500 muestras, con guard
  anti-regresión), `scripts/oraculo_iter33.py`,
  `evidence/T1-oraculo-iter33.log`, `evidence/T2-T3-tests.log`.
- **Evidencia original**: suite `cargo test --locked -p moev-core`
  **81/81 verdes** (13 binarios, 6 nuevos de dolores) —
  `evidence/T2-T3-tests.log`; oráculo T1 verde —
  `evidence/T1-oraculo-iter33.log`. D1: pérdida = (λ·H−C)⁺ con
  pendiente −1 exacta y frontera neta en μ_A+μ_B = λ (pico ≈
  ε·λ·(W−H)). D5: dos hilos TCP reales sobre loopback, 250 mensajes +
  replay inyectado por el cable → cero dobles registros.

## Reorganización del workspace (2026-12-14) — verificación local en Windows

- **Contexto**: reorganización profesional del workspace
  (deduplicación con hashes verificados, archivo histórico en
  `archive/`, integración de piezas iter-32/33 que solo existían
  fuera de la historia del motor). Este commit añade la verificación
  local de la suite integrada en la máquina del operador.
- **Máquina**: Windows 11 Pro (build 26300), 2× Intel Xeon E5-2680 v4
  @ 2,40 GHz (Broadwell, 2016; 28 hilos lógicos), 224 GB RAM.
  Toolchain 1.100.1 (rust-toolchain.toml).
- **Resultado debug** (`cargo test --locked -p moev-core
  --no-fail-fast`): **79/81 verdes, 2 fallos** — ambos son tests de
  PRESUPUESTO DE TIMING en perfil debug, fail-closed en este hardware:
  * `dolor2_t_verif_medida_y_guard` (iter33_dolores_cierre): la
    verificación de anchor REAL (BLAKE3 `chain_root` + 1 Ed25519,
    cadena de 64 receipts, 500 muestras) costó 16,19–16,25 ms/op,
    por encima de la cota `T_VERIF_REF_S` = 10 ms. El sandbox CI
    midió 7,87 ms/op; el guard exige cota ≥ medida y aquí no se
    cumple. Medida estable entre dos corridas (16,25 / 16,19).
  * `coste_serializacion` (mock_qwen4_routing): serializar 8 KB =
    267 µs/op > presupuesto de 100 µs.
  Evidencia: `evidence/reorg-20261214-debug.log` (y
  `reorg-20261214-debug-failfast.log` de la primera corrida).
- **Resultado release** (`cargo test --release --locked -p
  moev-core --no-fail-fast`): **81/81 VERDES**, 0 errores de
  compilación, 13 binarios. Evidencia:
  `evidence/reorg-20261214-release.log`.
- **Conclusión**: la integración iter-32/33 es correcta — el código
  no cambió respecto a los paquetes sellados (hashes cotejados contra
  el MANIFEST del zip iter-33 y contra los blobs LF del repo público
  para las piezas iter-32). Los 2 fallos en debug son presupuestos de
  rendimiento calibrados en el hardware del sandbox CI, NO
  regresiones: en RELEASE la suite completa pasa. Hipótesis fuerte
  para el fallo del "primer test en REAL" del operador: los tests con
  asserts temporales (dolor2, coste_serializacion, y cualquier otro
  presupuesto de timing) fallan en hardware más lento o en perfil
  debug. Candidatos de arreglo (decisión del autor): ejecutar los
  tests de presupuesto en release, calibrar cotas por hardware, o
  subir las cotas con margen medido. Detalle en NEXT_STEPS.md del
  workspace.
- **Estado del repo**: rama `main`, 4 commits de la reorganización
  (.gitattributes, iter-32, iter-33, esta verificación). El remote
  `origin` apunta al bundle histórico local (archive/historial-git/);
  el remoto GitHub Forja-orca/MoEV NO se ha tocado (sin push, por
  indicación del operador).
- **Debugging REAL — causa raíz establecida (2026-12-14, post-reorganización)**:
  el operador confirmó que el "primer test en REAL" son los 2 tests de
  presupuesto de timing diagnosticados en la entrada anterior
  (`dolor2_t_verif_medida_y_guard`, `coste_serializacion`). Causa raíz
  establecida con instrumentación por componente (test de diagnóstico
  temporal, borrado tras medir; NO forma parte de la suite): en perfil debug,
  `ed25519-dalek` (aritmética de cuerpo de Curve25519 sin optimizar) domina
  dolor2 con el **91%** del coste (13,8 de 15,1 ms/op); BLAKE3 `pure` aporta
  solo 8,5% (1,29 ms); `encode_le` 229 µs en debug (85× más lento que
  release, 2,68 µs). La cota `T_VERIF_REF_S=0.01` se calibró con la medición
  debug del sandbox CI (7,8 ms/op) con margen de solo 1,28×; esta máquina
  (Xeon E5-2680 v4 Broadwell 2016) es ~2× más lenta que el hardware de GitHub
  Actions (Ice Lake 2021+) en aritmética criptica sin optimizar → 15-18 ms
  > cota 10 ms. **NO es regresión ni bug del motor**: código idéntico byte a
  byte a los paquetes sellados iter-32/33; en RELEASE la suite pasa 81/81 en
  esta misma máquina con margen 37-82×. El guard fail-closed funcionó como
  diseñó (detectó que la cota no cubre la medida en ese perfil/hardware).
  Hipótesis refutadas con medición: BLAKE3 como cuello de botella, regresión,
  flakiness. Evidencia: `evidence/debug-real-20261214.log` (commit `a78eb9e`).
- **Fix aplicado (decisión del operador, opción (a))**: el ASSERT de
  presupuesto de dolor2 y coste_serializacion se gatea en
  `cfg!(not(debug_assertions))` — se verifica en **release** (el perfil en que
  corre el motor); en debug se imprime la medición como telemetría. Los guards
  independientes del perfil (`T_VERIF_REF_S > 0.0`, margen ×20 de la ventana,
  `buf.len()==8192`) siguen **siempre activos**. Las constantes selladas
  (`T_VERIF_REF_S=0.01`, λ·H=10600) **no se tocaron** (solo arnés de test).
  Verificado en la máquina del operador: `cargo test -p moev-core` debug 81/81
  + release 81/81, EXIT 0; telemetría confirmada (debug imprime, release
  verifica). Commit `01ec301`. Detalle y opciones de arreglo en NEXT_STEPS.md
  §1-§2 del workspace.

## iter-35 (2026-12-16) — validate() MBB exige μ_B ≥ λ: la frontera post-cierre de D1b pasa a ser vinculante

- **Cambio de contrato (fail-closed)**: `MbbPlan::validate()`
  (`crates/moev-core/src/rotation/mbb.rs`) añade la frontera
  `μ_B ≥ λ` con la variante nueva
  `MbbError::SostenimientoInsuficiente { lambda, mu_b }` y el predicado
  `MbbPlan::sostenible()`. Orden de gates: solape (`μ_A+μ_B ≥ λ`) →
  sostenimiento (`μ_B ≥ λ`, inclusive) → ventana (`W ≥ W_min`).
  Fail-closed ante NaN (comparación falsa → error, nunca ventana).
- **Motivo (ley medida, no supuesta)**: la condición de cero pérdidas era
  demostrable para el SOLAPE pero declarativa para el TRAMO POST-CIERRE.
  D1b (iter-33) midió la pendiente: pico de cola ≈ `ε·λ·(W−H)` con
  `ε = 1 − μ_B/λ`; con ε = 0,12 (μ_B = 8.800 < λ = 10.000) el buffer de
  1.000 slots desborda → pérdidas reales tras el cierre con el solape
  "viable". El plan de referencia iter-32 (μ_B = 6.000) padecía exactamente
  ese hueco: validaba y perdía. iter-35 cierra el hueco en el gate.
- **Ficheros** (3, sellado iter-33 sustituido por iter-35):
  `crates/moev-core/src/rotation/mbb.rs`
  (c5356683… → `9d2e1fd1df1bae5071ef57e0d8b85bba5cce2e7d108ec6858320a2436ee52f67`),
  `crates/moev-core/src/rotation/mod.rs`
  (f8414da1… → `de43d624aa1955dc5f1e5982cfa1db1440397c5d140b8e5f3aea02bbaaf2bca1`;
  añade re-export `T_VERIF_REF_S`, pendiente cosmetic NEXT_STEPS §3),
  `crates/moev-core/tests/iter33_dolores_cierre.rs`
  (c2fc9ee4… → `35fda4814fc5c5e8fbf34e20a870a280da4681af6c60c8a28f7a61589e7bfbc3`;
  D1b ahora verifica el RECHAZO de los 3 planes deficitarios y la frontera
  inclusive μ_B = λ; la medición de la ley queda intacta).
- **Tests mbb.rs**: referencia sostenible `referencia(10⁴, 6·10³, 10⁴)`
  (H/W_min/λ·H/λ·W intactos); test NUEVO
  `plan_rechaza_b_no_sostenible_frontera_iter35` (frontera + inclusive +
  NaN fail-closed).
- **Verificación sandbox**: harness sin dependencias (mbb.rs bit-idéntico,
  stub de EpochSeqGuard) → 4/4 debug, 4/4 release, clippy --all-targets
  limpio. Evidencia: `evidence/iter35-harness-cargo-test.log`.
- **Verificado en máquina del operador (2026-12-18)**: el hueco que quedaba
  por comprobar era real y está cerrado. `tests/rotation_iss8b_mbb.rs` sí
  construía planes con μ_B < λ: `plan_sim()` y el plan de la (c) pasan a
  `referencia(10⁴, 6·10³, 10⁴)`; en la (c) el plan `lento` sube μ_B a λ
  (1.000) para seguir llegando a la puerta de ventana
  (`VentanaInsuficiente`) en vez de ser rechazado antes por sostenimiento, y
  el plan `corto` (μ_A+μ_B = 6.000 < λ) sigue rechazándose por la puerta de
  solape (`CapacidadInsuficiente`) — eso documenta el orden de gates.
  `tests/rotation_cierre_iss8.rs` no construye planes MBB, así que no le
  afecta. Gates de la CI sobre el workspace: `cargo clippy --all-targets
  --locked -- -D warnings -W clippy::pedantic -W clippy::nursery` → EXIT 0 y
  `cargo fmt --all --check` → EXIT 0. `cargo test --locked -p moev-core`:
  82/82 en debug y 82/82 en `--release` (el assert de cota de D2, que solo
  corre en release, pasa).
- **Suite completa del workspace: CERRADA EN VERDE (2026-12-18)**:
  `cargo test --locked --workspace` → EXIT 0, todos los bloques
  `test result: ok`, 0 fallos (t6/t6b ignorados por diseño). Lo dominó
  `moev-consensus` en debug: `prop_safety_contiguous_commits` tardó
  10.321,66 s (≈2,9 h) en esta máquina — el `--profile ci-debug` con
  `timeout 900` del job de consenso es lo que lo hace viable en CI.
- **Sellos movidos por la pasada de lints**, obligada para que el repo pase su
  propia CI y sin cambio de comportamiento (mbb.rs y D1b siguen en verde):
  `mbb.rs` 9d2e1fd1… →
  `3abaa0e943af3a1cd8772e0f3a4ffeb384a6a7fdaf111fa63d43c1efebe78350`
  (rustfmt + `const fn` + allows justificados);
  `tests/iter33_dolores_cierre.rs` 35fda481… →
  `80c57e1f0dc389e34d2d11fbf5856eff79c14f5352c4b734077bcd25102e561e`
  (rustfmt + allows + el guard de `T_VERIF_REF_S` pasa a `assert!` dentro de
  un bloque `const`: se comprueba al compilar, no en runtime, y es el remedio
  que el propio lint proponía). `mod.rs` conserva
  `de43d624aa1955dc5f1e5982cfa1db1440397c5d140b8e5f3aea02bbaaf2bca1`.
- **Acta de publicación (2026-12-18, empuje a Forja-orca/MoEV)**:
  - El repo público usa **formato de objetos SHA-256** (shas de 64 hex) y el
    repo de trabajo de este workspace es SHA-1: git rechaza mezclar
    algoritmos, así que los 64 commits del histórico local **no se pueden
    volcar** en el público. El histórico íntegro queda en
    `archive/historial-git/moev-historia-completa.bundle` y no se sube (lo
    excluye `.gitignore`: 23 MB de entregable pesado).
  - Sync del árbol: `moev/` público tenía 61 ficheros; pasa a 591 = los 589
    del repo local + los 2 espejos de evidencia que solo existían en público,
    conservados **byte-exactos** (blobs `78178420…` y `6b5d522d…`,
    verificados contra el HEAD previo).
  - Divergencia real hallada: 46 ficheros públicos estaban en **CRLF** pese a
    `* text=auto eol=lf` (contaminación de `autocrlf=true` en Windows, justo
    lo que ese `.gitattributes` declara). Su contenido es idéntico: verificado
    comparando con fines de línea normalizados. Solo hubo 4 diferencias
    reales, y en las cuatro manda el árbol local: `.gitignore` (el público
    estaba truncado y con una línea duplicada), `CHANGELOG.md` y `README.md`
    (público = versión previa al move a `docs/historial/` y al README
    bilingüe) y `mbb.rs` (público = versión previa a la frontera iter-35).
  - Se añade `moev/.gitattributes` (en el público faltaba) con la excepción
    `*.b64`/`*.gz -text` para que la normalización no rompa los sellos de los
    espejos de evidencia.
  - Los 9 `ITERACION-*-ESTADO.md` de la raíz de `moev/` pasan a
    `docs/historial/` (git los reconoce como renombramientos).
  - **Hueco de CI conocido y no resuelto**: la raíz del repo público no tiene
    `.github`, así que los 13 jobs de `moev/.github/workflows/ci.yml` **no se
    ejecutan nunca** en GitHub. Se añade un job raíz delgado (fmt --check,
    clippy pedantic+nursery, test y test --release sobre `moev/`) **sin tocar**
    ese ci.yml; activar la matriz completa exige decidir el layout del repo.
- **Entrega pública**: paquete aditivo `iter35/` en Forja-orca/MoEV
  (engine + test + informe + evidencia + MANIFEST); `review/v12` sellado
  intacto.
```

---

## Iteración 53 — 2026-12-22 (`TwoChain` por defecto, matriz CI ampliada y consolidación documental)

Las actas detalladas de `iter-36..iter-53` viven en `docs/historial/`.

| Cambio | ID | Archivo(s) | Evidencia |
| --- | --- | --- | --- |
| Default `CommitRule::TwoChain` (`ADR-021`, HotStuff-2) en `CommitRule::default()` y `HotStuffState::new(...)`; `OneChain` (`ADR-020`) solo opt-in (`HotStuffState::new_one_chain(...)`, advertido como no-BFT-completo bajo partición) | M53-01 (H-01) | `crates/moev-consensus/src/lib.rs`, `tests/{iter49_gc,coordinator_role,hotstuff_ledger_red,iss5_block_sync,hotstuff2_two_chain,adversarial_negative}.rs` | `evidence/iter53-workspace-gates.log` |
| Tests release `moev-core` y `moev-consensus` bajo `qemu-aarch64-static` además de `selftest` + `Q5_RECEIPT_FINAL` | M53-02 (H-02) | `.github/workflows/ci-raiz.yml` | run CI [`51158844841`](https://github.com/Forja-orca/MoEV-V2/actions/runs/51158844841) (`success`, 8m43s, 118/118) |
| Branch protection `enforce_admins: true` | M53-03 (H-07) | GitHub API `branches/main/protection` | verificado vía API (`{"enabled": true}`) |
| Jobs `windows-msvc` (`ci-debug` workspace) y `miri` (`--lib` en `core`, `ffi`, `consensus`, `MIRIFLAGS=-Zmiri-disable-isolation`, `timeout-minutes: 15`, escalado `cfg(miri)` en `two_choices::tests`) | M53-04 (H-06) | `.github/workflows/ci-raiz.yml`, `crates/moev-core/src/rotation/two_choices.rs` | run CI [`51158844841`](https://github.com/Forja-orca/MoEV-V2/actions/runs/51158844841): `windows-msvc` 4m17s `success`, `miri` 7m41s `success` (45/45 + 6/6 + 0/0) |
| Consolidación documental: `moev/SECURITY.md` → stub apuntando a `../SECURITY.md`; `moev/CONTRIBUTING.md` y `moev/CODE_OF_CONDUCT.md` eliminados (byte-idénticos a la raíz); `ADR-020` marcado superado; `ADR-021` marcado default; READMEs actualizados | Docs | `SECURITY.md`, `moev/SECURITY.md`, `README.md`, `moev/README.md`, `moev/README.es.md`, `docs/ADR-020-commit-rule.md`, `docs/ADR-021-hotstuff2-two-chain.md` | `git diff` + verificación `grep` sin `"one-chain default"` |

### Afirmaciones verificadas en la iteración 53

| Afirmación | Log / Fuente |
| --- | --- |
| `CommitRule::default() == TwoChain` y `HotStuffState::new(...).commit_rule == TwoChain`; `OneChain` solo vía `new_one_chain` | `evidence/iter53-workspace-gates.log` (`default_commit_rule_es_two_chain_y_one_chain_es_opt_in`, `commit_rule_default_two_chain_documentada`, `one_chain_sigue_siendo_opt_in_explicito`) |
| `fmt`, `clippy` (`pedantic`+`nursery`), `ci-debug` (**69 suites, 305 passed, 0 failed, 2 ignored**), `release-core` (**45 suites, 247 passed, 0 failed**), física, simulador RPC, **11/11 pins** | `evidence/iter53-workspace-gates.log` |
| `moev-consensus` + `gates` + `windows-msvc` + `linux-aarch64` (con tests release `moev-core` + `moev-consensus` bajo QEMU) verdes en GitHub Actions | runs `51152235524` y `51154802021` |
| Job `miri` (51/51 tests sin UB) y activación API `enforce_admins: true` (`M53-03`) confirmados | run [`51158844841`](https://github.com/Forja-orca/MoEV-V2/actions/runs/51158844841) + `gh api` (`{"enabled": true}`) |

- **Acta y detalle**: [`docs/AUDIT_ITER53.md`](docs/AUDIT_ITER53.md) · [`docs/historial/LEDGER-iter53-entrada-20261222.md`](docs/historial/LEDGER-iter53-entrada-20261222.md) · [`evidence/iter53-workspace-gates.log`](evidence/iter53-workspace-gates.log).

---

## Iteración 54a — 2026-12-22 (5 fixes P1 críticos vía PR)

| Cambio | Archivo(s) | Evidencia |
| --- | --- | --- |
| `getrandom` fail-closed, `canonical_bytes` con prefijos de longitud, `verify_strict`, hex minúsculo estricto, validación `rcpt-<hex>` + `verify()` en ledger | `crates/moev-gateway/src/receipts.rs`, `routes.rs` | `evidence/iter54a-workspace-gates.log` (`canonical_bytes_delimita_hashes_y_rechaza_hex_mayusculas`) |
| Separación RFC 6962 §2.1 (`0x00` hoja / `0x01` nodo interno) + validación `leaves.len() == n_leaves` | `crates/moev-core/src/merkle.rs` | `evidence/iter54a-workspace-gates.log` (`rfc6962_separacion_dominio_bloquea_segunda_preimagen_y_valida_n_leaves`) |
| `FUTURE_VIEW_WINDOW = 50` (`ConsensusError::FutureView`), `on_vote` rechaza `height <= committed_height` (`committed_height > 0`), doc stale | `crates/moev-consensus/src/lib.rs` | `evidence/iter54a-workspace-gates.log` (`apply_view_change_rechaza_salto_futuro_y_on_vote_rechaza_altura_comprometida`) |
| `billable_milli`: mínimo `1 mCU` por generación `>= 1` token, rechazo `429` con `saldo_milli == 0` | `crates/moev-gateway/src/routes.rs` | `evidence/iter54a-workspace-gates.log` (`m8b_minimo_1_mcu_rechazo_saldo_cero_y_receipt_id_invalido`) |
| Frame único `[len][crc][kind][payload]` + rollback `set_len(old_len)` + `sync_all()` en error | `crates/moev-core/src/storage.rs` | `evidence/iter54a-workspace-gates.log` (`append_frame_unico_layout_y_reapertura`) |
| Smoke real aislado `OLMoE-1B-7B-0924-Instruct` (`127.0.0.1:8090/8091`) + pin #12 | `evidence/iter54a-olmoe-gateway-real.log`, `pins/ITER54A_OLMOE_GATEWAY_PROOF.sha256`, `.github/workflows/ci-raiz.yml` | `SMOKE_OLMOE_GATEWAY_OK`, `SHA-256 3a5f3c10…8c27`, `12/12` pins |

- **Acta y detalle**: [`docs/AUDIT_ITER54A.md`](docs/AUDIT_ITER54A.md) · [`docs/historial/LEDGER-iter54a-entrada-20261222.md`](docs/historial/LEDGER-iter54a-entrada-20261222.md) · PR [#8](https://github.com/Forja-orca/MoEV-V2/pull/8) mergeado (`830ec6c`, CI run [`51166302276`](https://github.com/Forja-orca/MoEV-V2/actions/runs/51166302276) 5/5 `success`, 12/12 pins).

---

## Iteración 54b — 2026-12-22 (P1 moderados + P2: `gateway`, `desktop`, `scripts`)

| Cambio | Archivo(s) | Evidencia |
| --- | --- | --- |
| `auth_mw` antes de `OpenAiJson`, `try_acquire_owned()` antes de `reserve()`, `HoldGuard` inmediato, `spawn_blocking`, `billed_stream_tokens` al desconectar, comentario `429` vs `402`, `iter-54b-hardened` | `crates/moev-gateway/src/{routes,error,lib}.rs`, `tests/gateway_tests.rs` | `evidence/iter54b-workspace-gates.log` (`stream_overloaded_503_no_fuga_hold_de_cuota`, `peticion_sin_auth_con_cuerpo_gigante_devuelve_401_antes_de_buffer`) |
| FSM Harmony: frontera `at_boundary` + `rfind("<|")` en `InFinal` | `crates/moev-gateway/src/harmony.rs` | `evidence/iter54b-workspace-gates.log` + `evidence/iter54b-gptoss-harmony-real.log` |
| HTTP 200 JSON `"error"`, `data:` sin espacio y fallback `H-03` sobre `raw_text`/`raw_bytes` | `crates/moev-gateway/src/backend.rs` | `evidence/iter54b-workspace-gates.log` |
| `mutate_lock` (`generate_and_store`/`rotate`) y limpieza rama muerta | `crates/moev-gateway/src/{auth,ratelimit}.rs` | `evidence/iter54b-workspace-gates.log` |
| `KeyModal::empty_saved()`, limpieza key en memoria y backdrop bloqueante | `crates/moev-desktop/src/{key_modal,main}.rs` | `evidence/iter54b-workspace-gates.log` (`moev-desktop` 8/8) |
| Allowlist IP privada explícita, `math.isfinite`, `shlex.quote`/`ps_quote`, `--ssh-tunnel` (IPv6 sin corchetes en destino OpenSSH), guards `.sh` | `scripts/{cluster_llama_rpc.py,join-rpc-worker.sh}` | matriz fail-closed `RC=1/2` + `bash -n` |
| Smokes reales `OLMoE-1B` y `gpt-oss-20b` Harmony (`127.0.0.1:8090/8091`) + pins #13 y #14 | `evidence/iter54b-{olmoe-gateway,gptoss-harmony}-real.log`, `pins/ITER54B_*.sha256`, `.github/workflows/ci-raiz.yml` | `SMOKE_OLMOE_GATEWAY_OK` (`999999973`), `SMOKE_MOE_GATEWAY_OK` (`999999936`, `gguf_original_unchanged=1`), `14/14` pins |

- **Acta y detalle**: [`docs/AUDIT_ITER54B.md`](docs/AUDIT_ITER54B.md) · [`docs/historial/LEDGER-iter54b-entrada-20261222.md`](docs/historial/LEDGER-iter54b-entrada-20261222.md) · PR [#9](https://github.com/Forja-orca/MoEV-V2/pull/9) mergeado (`e8fb836`, CI run [`51173631495`](https://github.com/Forja-orca/MoEV-V2/actions/runs/51173631495) 5/5 `success`, 14/14 pins; firmado retroactivamente).

---

## Iteración 55b — 2026-12-22 (`H-04` log de transparencia RFC 6962 completo, PR abierto)

| Cambio | Archivo(s) | Evidencia |
| --- | --- | --- |
| `MTH` RFC 6962 §2.1 (`0x00`/`0x01`, `k < n - k`), frontera `peaks` `O(log n)`, `InclusionProof`, `ConsistencyProof`, `SignedTreeHead` (`MOEV-CT-STH-1`, `verify_strict`) | `crates/moev-core/src/{transparency,lib}.rs` | `evidence/iter55b-workspace-gates.log` (exhaustivo `1..=32` + negativos) |
| `MAX_TRANSPARENCY_LEAVES = 65_536`, `log_persisted = false`, `log_capped`, anti-colisión `receipt_id`, `checkpoint` atómico en `/consistency`, `OpenAiQuery<T>`, `spawn_blocking` y 3 endpoints HTTP protegidos por `auth_mw` | `crates/moev-gateway/src/{receipts,routes,lib}.rs`, `tests/gateway_tests.rs` | `evidence/iter55b-workspace-gates.log` (`gateway_tests` 58/58) |
| Smoke real `OLMoE-1B` RFC 6962 (`127.0.0.1:8090/8091`) + pin #15 | `evidence/iter55b-olmoe-transparency-real.log`, `pins/ITER55B_OLMOE_TRANSPARENCY_PROOF.sha256`, `.github/workflows/ci-raiz.yml` | `SMOKE_ITER55B_OLMOE_TRANSPARENCY_OK` (`b4ec1fc5…b8f2`, `15/15` pins) |

- **Acta y detalle**: [`docs/AUDIT_ITER55B.md`](docs/AUDIT_ITER55B.md) · [`docs/historial/LEDGER-iter55b-entrada-20261222.md`](docs/historial/LEDGER-iter55b-entrada-20261222.md) · PR [#10](https://github.com/Forja-orca/MoEV-V2/pull/10) mergeado (`7cfe2f2`, CI run [`51180862836`](https://github.com/Forja-orca/MoEV-V2/actions/runs/51180862836) 5/5 `success`, 15/15 pins; firmado).

---

## Iteración 55a — 2026-12-22 (flecos, `moev-node`, `moev-agent`, `soak_cluster.py` y `N1–N4`, PR abierto)

| Cambio | Archivo(s) | Evidencia |
| --- | --- | --- |
| `Retry-After` analítico racional exacto (`u128`, sin flotantes ni `#[allow]`) | `crates/moev-gateway/src/ratelimit.rs` | `evidence/iter55a-workspace-gates.log` (`retry_after_analitico_coincide_con_primer_segundo_permitido`) |
| `log_capped` **fail-closed (`503`, P1)** + `hold_guard` dentro de `spawn_blocking(settle)` + `iter-55a-hardened` | `crates/moev-gateway/src/{receipts,routes,lib}.rs`, `tests/gateway_tests.rs` | `evidence/iter55a-workspace-gates.log` (`log_capped_rechaza_fail_closed_503`, `gateway_tests` 59/59) |
| `auth.rs` hex minúsculo y digesto corrupto fail-closed; `config.rs` valida `models` y `backend_url` | `crates/moev-gateway/src/{auth,config}.rs` | `evidence/iter55a-workspace-gates.log` (`CLIPPY_RERUN_EXIT=0`) |
| `moev-node saldo` fail-closed (`RC=1` ante `.moevlog` corrupto) + saldo `i128` + doc `profile` | `crates/moev-node/src/main.rs` | `SALDO_MISSING_RC=0`, `SALDO_CORRUPT_RC=1` |
| `moev-agent` FSM por acción, backoff exponencial (`30→60→120 s`), `register_accept`, `try_append`, `is_finite()` | `crates/moev-agent/src/{plan,lib,rules}.rs` | `evidence/iter55a-workspace-gates.log` (`moev-agent` 18/18) |
| `join-rpc-worker.sh` autodetect `python3`/`python`; `soak_cluster.py` env var PS + firma real Ed25519 + pin #16 | `scripts/{join-rpc-worker.sh,soak_cluster.py}`, `evidence/iter55a-olmoe-soak-real.jsonl`, `pins/ITER55A_OLMOE_SOAK_ED25519_PROOF.sha256` | Git Bash sin shim OK; soak `5/5` `ed25519` (`d5dbefa6…2888`, `16/16` pins) |
| Docs `N1–N4`: 3 pasos verificación, `pubkey_hex` pineada, log volátil, `auth_mw` vs público | `docs/TRANSPARENCY.md`, `SECURITY.md`, `README.md`, `moev/README*.md` | `git diff` + `CR=0` |

- **Acta y detalle**: [`docs/AUDIT_ITER55A.md`](docs/AUDIT_ITER55A.md) · [`docs/historial/LEDGER-iter55a-entrada-20261222.md`](docs/historial/LEDGER-iter55a-entrada-20261222.md) · PR [#11](https://github.com/Forja-orca/MoEV-V2/pull/11) mergeado (`295182b`, CI run [`51190085816`](https://github.com/Forja-orca/MoEV-V2/actions/runs/51190085816) 5/5 `success`, 16/16 pins).

---

## Iteración 56 — 2026-12-23 (unificación motor + economía `ADR-023`, endurecimiento `iter-56e` y evidencia RPC `2w` `gpt-oss-20b` + `qwen3-30b-a3b`)

| Cambio | Archivo(s) | Evidencia |
| --- | --- | --- |
| `iter-56a`: diagnóstico epistémico (3 correcciones) + `ADR-023` (`RH`, paridad `1:1`, `τ_total=5%`, cero inflación) + `S-60..S-63` | `docs/ITER56_DIAGNOSTICO.md`, `docs/ADR-023-fair-cluster-economics.md`, `SUPUESTOS.md` | PR [#12](https://github.com/Forja-orca/MoEV-V2/pull/12) (`8a0bb95`, CI `51196734434` 5/5 `success`) |
| `iter-56b`: `ResourceUnit::ResourceHour`, `HardwareClass` CPU, `Rol::Coordinator`, `distribuir_cluster_cu`, fixes `FC-14`/`FC-15`, hooks `/health` | `crates/moev-core/src/credit.rs`, `crates/moev-gateway/src/{config,bridge,routes}.rs`, `tests/gateway_tests.rs` | PR [#13](https://github.com/Forja-orca/MoEV-V2/pull/13) (`0ac7454`, CI `51199284671` 5/5 `success`) |
| `iter-56c`: `SessionLog kind = 3` (`CLCR1`), `ShardReceipt`/`ClusterReceipt` Merkle RFC 6962, Opción A `scaled_coord_bonus_mille(N)`, cabecera `X-Cluster-Id`, aclaración `15.552` vs `15.732`, optimización Miri loops 8–24 nodos | `crates/moev-core/src/{cluster,credit,storage,lib}.rs`, `crates/moev-gateway/src/{bridge,routes,lib}.rs`, `docs/AUDIT_FULL_WORKFLOW_ITER56.md` | PR [#14](https://github.com/Forja-orca/MoEV-V2/pull/14) (`100397f`, CI `51209155472` 5/5 `success`, Miri `13m40s` 0 UB) |
| `iter-56e`: endurecimiento post-auditoría (`FC-06..21`, `FE-03..27`), `GATEWAY_VERSION = "iter-56e-hardened"`, `miri: 25m` | `moev-{core,consensus,dht,net,ffi,agent,gateway}`, `scripts/*`, `.github/{workflows/ci-raiz.yml,dependabot.yml}` | PR [#15](https://github.com/Forja-orca/MoEV-V2/pull/15) (`6487036`, CI `51212643046` 5/5 `success`, Miri `12m26s` 0 UB) |
| `iter-56d`: benchmark real single-node vs 2w RPC loopback (`gpt-oss-20b` `PM` `10.120,7→318,1 MB`, `eval 3,71 tok/s`; `qwen3-30b-a3b` `PM` `13.969,0→271,4 MB`, `eval 5,12 tok/s`), `6/6` `CLCR1` verificados, hallazgo PE MSVC `/STACK:16777216`, pin #17 y docs sincronizados | `evidence/iter56d-rpc-cluster-real.log`, `pins/ITER56_CLUSTER_PROOF.sha256`, `docs/{ITER56_CLUSTER_EVIDENCE,AUDIT_ITER56,ROTACION_FRACTAL,LAN_WAN_RPC_GUIDE}.md`, `SECURITY.md`, `README.md`, `moev/README*.md`, `.github/workflows/ci-raiz.yml` | `ITER56D_RPC_CLUSTER_OK`, `sk_moev_occurrences=0`, `gguf_original_unchanged=1`, `SHA-256 271664c2…9f1b` (`17/17` pins) |

- **Acta y detalle**: [`docs/AUDIT_ITER56.md`](docs/AUDIT_ITER56.md) · [`docs/ITER56_CLUSTER_EVIDENCE.md`](docs/ITER56_CLUSTER_EVIDENCE.md) · [`docs/AUDIT_FULL_WORKFLOW_ITER56.md`](docs/AUDIT_FULL_WORKFLOW_ITER56.md) · [`docs/historial/LEDGER-iter56-entrada-20261223.md`](docs/historial/LEDGER-iter56-entrada-20261223.md).

---

## Iteración 57 — 2026-12-23 (calibración GPU `Tesla T4`, `ADR-024`, `moev-ffi -ngl` y enmienda `ADR-014`)

| Cambio | Archivo(s) | Evidencia |
| --- | --- | --- |
| `iter-57b/c/d`: benchmark real `Tesla T4` (`pp512 = 4.089,81`, `tg128 = 196,87 tok/s`), `ADR-024`, `HardwareClass::GpuT4` (`8,0 RH/h`, `hw_tag = 4`, paridad `1:1`), `load_with_gpu_layers`, pin #18 | `evidence/iter57b-colab-t4-cuda-bench.log`, `pins/ITER57B_COLAB_T4_PROOF.sha256`, `docs/ADR-024-gpu-hardware-classes.md`, `crates/moev-core/src/{credit,cluster}.rs`, `crates/moev-ffi/{build.rs,src/llama.rs,tests/gpu_en_comite.rs}`, `crates/moev-gateway/src/config.rs` | PR [#19](https://github.com/Forja-orca/MoEV-V2/pull/19) (`53daa67`, CI 5/5 `success`, `18/18` pins) |
| `iter-57e`: `moev-ffi -ngl 99` real en `Tesla T4` (`17/17` capas, `3.961,35 MiB`, `EXACT_TOKENS=false`, `EXACT_RECEIPT=false` `CPU↔CUDA sm_75`), autodetección `libnccl.so*`, `ADR-024 §5`, pin #19 | `evidence/iter57e-colab-t4-ffi-ngl.log`, `pins/ITER57E_COLAB_T4_FFI_PROOF.sha256`, `crates/moev-ffi/build.rs`, `docs/ADR-024-gpu-hardware-classes.md`, `.github/workflows/ci-raiz.yml` | PR [#20](https://github.com/Forja-orca/MoEV-V2/pull/20) (`575435a`, CI `51239216861` 5/5 `success`, `19/19` pins `OK`) |
| `iter-57f`: enmienda documental «homogéneo por clase» en `ADR-014`, `SECURITY.md`, `HANDOFF_SECURITY.md`, `README.md`, `moev/README*.md` y badge `iter--57` | `DECISIONES.md`, `SECURITY.md`, `docs/HANDOFF_SECURITY.md`, `README.md`, `moev/README.md`, `moev/README.es.md`, `LEDGER.md` | PR #21 (`9f8c9ea`, solo docs) |

---

## Iteraciones 58–62 — 2026-12-23 (comités homogéneos, `ADR-022`, hardening dual, auditoría adaptativa, `ADR-025`, planificador on-path y prueba física `B-9`)

| Iteración / PR | Cambio principal | Evidencia / CI |
| --- | --- | --- |
| `iter-58a+58d` · PR [#22](https://github.com/Forja-orca/MoEV-V2/pull/22) (`ead4907`) | `LocalCommittee::for_class` / `new_for_class` / `verify_homogeneous_roster` / `HeterogeneousCommittee` (Opción A) | Mergeado en `main` |
| `iter-58b` · PR [#23](https://github.com/Forja-orca/MoEV-V2/pull/23) (`1b64d83`) | `gpu_en_comite.rs` extendido a cadena completa de 8 receipts con `verify_chain_with_keys` + negativo `out_root` | Mergeado en `main` |
| `iter-59a` · PR [#24](https://github.com/Forja-orca/MoEV-V2/pull/24) (`b82dcf4`) | `ADR-022` (`SafeNode`, quórum `2f+1` TC, enlace `high_qc`, `FUTURE_HEIGHT_WINDOW`, caos 30 % bizantino `n=13, f=4`), `cluster.rs` `checked_add` + claves pineadas, `moev-handoff` `verify_strict` (`FC-06`), `moev-node` `KIND_*` + `for_class` | CI `51265223736` (`5/5 success`) |
| `iter-59b` · PR [#25](https://github.com/Forja-orca/MoEV-V2/pull/25) (`3d22f8d`) | Gateway `FE-01/02/15/25`, `/metrics` OpenMetrics `0.0.4`, IMDS `169.254.0.0/16` en `config.rs` y `join-rpc-worker.{sh,ps1}`, `moev-core`/`moev-prefill`/`moev-ffi`/`moev-agent`/`moev-desktop` (`zeroize`, `oneshot`), `git rm t4a_clone.log` | CI `51269253220` (`5/5 success`) |
| `iter-60` · PR [#26](https://github.com/Forja-orca/MoEV-V2/pull/26) (`1cde376`) | Auditoría adaptativa `moev-core::audit` (`S-15/18/28/29/31`), `SessionLog kind = 4` (`AUDV1`), `/v1/audit/{status,challenge,verdict}` | CI `51274765327` (`5/5 success`) |
| `iter-61` · PR [#27](https://github.com/Forja-orca/MoEV-V2/pull/27) (`8021f16`) | `ADR-025` (`privacy.rs`, `TierA` fail-closed sin TEE), `planner.rs` (leyes on-path + `RD4`, exact `u128` sin redondeo intermedio), `MATH_ONPATH.md`, `ONPATH_VS_OFFPATH.md`, `MULTI_CALL_PREFILL.md`, `scripts/calc_onpath.py` | CI `51278501859` (`5/5 success`) |
| `iter-62` · PR #28 | `docs/INFORME-B9.md` (LAN física `192.168.1.128` ↔ `192.168.1.50`, `94,23/94,51 Mbps`, handoff `86,61 ms`, `ufw` + procesos limpios), `calc_onpath.py` + `shellcheck` + `cargo-audit` en CI, `gpu_en_comite.rs` con `new_for_class`, `deny.toml` (`Apache-2.0`), smoke real `OLMoE-1B` (`30,23 tok/s`, `tier-a` `400`, `tier-b` `200`, `/proof`, `/checkpoint`, `/v1/audit/status`, `/metrics`, `sk-moev-`=`0`) + pin #20 | `evidence/iter62-olmoe-full-smoke-real.log`, `pins/ITER62_OLMOE_FULL_SMOKE_PROOF.sha256` (`b1a675ef…a730`) |

---

## Iteraciones 63–65 — 2026-12-23 (endurecimiento para mundo no confiable, `TOPLOC`, economía altruista y entrega `iter-65`)

| Iteración / PR | Cambio principal | Evidencia / CI |
| --- | --- | --- |
| `iter-63` · PR [#29](https://github.com/Forja-orca/MoEV-V2/pull/29) (`f9bc46f`) | Fix P0 `HotStuff-2` `v=0 → v=1` (`local_voted_height` + `backfill_committed` + regresión `no_doble_propuesta_conflictiva_entre_vistas_sin_qc`), `moev-core::toploc` (`arXiv:2501.16007`), `SubMcuAccumulator` (`µCU`) y `AltruisticQuotaPolicy`, `audit.rs` (`seen_verdicts`, `register_auditor`), `cluster.rs` (`u128`, `>=3` participantes), `moev-prefill` (deadlock TCP ring + fix `8×` bits-vs-bytes + `assign_het` ECT), `moev-ffi` (`Once` init, sin `unsafe` en `buffer.rs`, `moev_abi_version()`), `scripts/simulate_untrusted_world.py` | CI `51290567081` (`6/6 success`) |
| `iter-64` · PR [#30](https://github.com/Forja-orca/MoEV-V2/pull/30) (`9975632`) | `moev-net` (`frame.rs` lecturas incrementales 64 KiB, `moev-handoff` timeouts sin `.expect`), `moev-relay` (`unsafe_code = "forbid"`, firma E2E Ed25519 `MOEV-RELAY-CHUNK-1`), `moev-dht` (validación IP col-2 en respuesta WHOIS Cymru, `insert_attested` comprueba `bool`), `moev-node` (CLI estricta, `selftest` no destructivo, `profile set` atómico, `bench` real), `moev-agent` (`unsafe_code = "forbid"`, `SchemaViolation`, `executed: false` honesto) | CI `51295640187` (`6/6 success`) |
| `iter-65` · PR #31 (pendiente CI) | `moev-gateway` (`iter-65-hardened`: `tee_attested: false` estructural, `nosniff`/`no-store`, `/message` + SSE `privacy_disclosure`, semáforo compartido, `audit_allowed_pubkeys` + dedup + `MAX_AUDIT_EVENTS = 10_000`, `cache_prompt: false`, JSON acotado 2 MiB, tope keepalive SSE, IMDS extendido/IPv4 no canónico, `SIGTERM` Unix), `moev-desktop` (`Visuals` 1 vez, sin clonar key por frame, estado honesto sin backend, `confirm_rotate`, `Tier B`, IPv6 bracket), scripts endurecidos (`t4a-qemu-host.py`, `rss_gate.sh`, `nftables-moev.sh`, `smoke-*.sh`, `soak_cluster.py`, `cluster_llama_rpc.py`, `join-rpc-worker.{sh,ps1}`, `handoff_verify_offline.py`, `release.sh`, `b5*.sh`, `run-cross-hardware.sh`), `git rm moev/audit.toml`, `docs/SIMULATION_UNTRUSTED_WORLD.md`, `RESEARCH_SYNTHESIS.md`, `SECURITY.md`, `RIESGOS.md`, `ci-raiz.yml` (`simulate_untrusted_world.py`, `--deny unsound --deny yanked`, release tests ampliados, pin #21) | `evidence/iter65-olmoe-final-smoke-real.log`, `pins/ITER65_OLMOE_FINAL_SMOKE_PROOF.sha256` |


---

## Iteraciones 66–69 — 2026-12-23 (`PR-I..PR-L`: persistencia `R-28`, `moev daemon` QUIC mTLS, `TOPLOC TPLC1`, `drand`, `SHRD2`, `egui 0.38.1` / `R-30` y entrega `iter-69-final`)

| Iteración / PR | Cambio principal | Evidencia / CI |
| --- | --- | --- |
| `iter-66` · PR [#32](https://github.com/Forja-orca/MoEV-V2/pull/32) (`280351f`) | `R-28` persistencia RFC 6962-BLAKE3 (`CTLF1` `kind=5`, `CTSH1` `kind=6`, lock exclusivo `<log>.lock`, marca alta externa `<log>.hwm`), fixes P0 `moev-core` (`audit`, `planner`, `committee`, `verify`, `int8`), `moev profile set`, SSRF DNS, `.github/workflows/release.yml` Sigstore OIDC keyless + atestación SLSA | CI 6/6 `success` |
| `iter-67` · PR [#33](https://github.com/Forja-orca/MoEV-V2/pull/33) (`cf0cd1e`) | `moev-net` `quinn 0.11` + `rustls 0.23` mTLS TLS 1.3 (X.509 v3 / PKCS#8 Ed25519 en Rust puro, `PeerTrust::Allowlist`, `0` crates nuevas), `HotStuff-2` `sign_new_view()` (`2f+1` antes de avanzar vista) + `on_proposal_from_leader`, admisión DHT firmada, `SlidingReplayWindowU64`, `moev daemon` unificado (`default = ["daemon"]` en `moev-node`) + test E2E 4 nodos QUIC loopback | CI `51370971437` (`6/6 success`) |
| `iter-68` · PR [#35](https://github.com/Forja-orca/MoEV-V2/pull/35) (`6229f92`) | `TopLocPolyProof` (`TPLC1`) sobre $p = 2^{31}-1$ (`dim = 151.936`, distancia lineal `(exp<<8)\|mant_hi`, dedup), `FLAG_RECOMPUTE`/`FLAG_TOPLOC_COMMIT`, `drand quicknet` (`drand-verify 0.6`, BLS12-381 RFC 9380, `DRND1` `kind=7`, vector oficial Ronda 1), `ShardReceiptV2` (`SHRD2`, `AttestationMode`), `POST /v1/cluster/receipt`, `moev-rpc-shim`, fix orden enlace GNU `ld` en `moev-ffi/build.rs` | CI `51377457160` (`6/6 success`, Miri `21m22s` 0 UB) |
| `iter-69` · `PR-L` (`iter-69-egui38-r30-beta-final`) | `moev-desktop` migrado a `eframe`/`egui 0.38.1` (`glow`, `quick-xml` solo `0.41.0` → **`R-30` cerrado**, `RUSTSEC-2026-0194/-0195` eliminados de `.cargo/audit.toml`), `moev-gateway --init` (`iter-69-final`, sin secretos, rechaza sobrescritura), guarda `NaN`/inf en `moev-prefill::executor`, `bench-prefill` fail-closed, `simulate_untrusted_world.py` ampliado a 8 dominios (`docs/SIMULATION_UNTRUSTED_WORLD.md`), nueva portada luminosa `docs/moev-hero.png` (`1344×756`), READMEs públicos actualizados (`child` → `people` en `README.md` raíz), smoke real `OLMoE-1B` con reinicio `R-28` (`tree_size=2`, `log_persisted=true`, `.hwm` `149 B`, `15,91/18,07 tok/s`, `sk-moev-`=`0`) + **pin #22** | `evidence/iter69-olmoe-final-smoke-real.log`, `pins/ITER69_OLMOE_FINAL_SMOKE_PROOF.sha256` (`dc9605b6…05a4`) |

---

## Iteraciones 70–75 — 2026-12-23 (`PR-M..PR-R`: auditoría fresca 3×, P0 `TOPLOC`/`audit`/`daemon`, `drand` en vivo ronda `35081333`, CI SHA-pineada, pin #23, `MOEV-VOTE-2` y `ADR-026`)

| Iteración / PR | Cambio principal | Evidencia / CI |
| --- | --- | --- |
| `iter-70` · `PR-M` (PR [#37](https://github.com/Forja-orca/MoEV-V2/pull/37), `2a1abac`) | `TOPLOC` P0 (`len == coeffs.len()`, `c < p`, dedup/stuffing, heap acotado `k`), `audit.rs` P0 fail-closed sin auditores registrados + `last_activity_ts_secs`, `drand.rs` `SHA-256` antes del pairing + `is_round_fresh`, `cluster.rs` `coord_count == 1` + single-node `build_and_sign`, `planner.rs` Leviathan + dedup, `credit.rs` `try_cu_emitido_rh_milli`, `transparency`/`storage` `OsString` + contador + `sync_parent_dir`, `consensus` `Block::hash()` stack + QC dedup + `apply_view_change_quorum` tolerante, `prefill` `total_cmp`/`1e20` overflow/`try_encode`/`.max(1.0)`/`u128`, sims 12 dominios | `SIMULATE_UNTRUSTED_WORLD_PASS` (12 dominios), CI `51393719798` (`6/6 pass`) |
| `iter-71` · `PR-N` (PR [#38](https://github.com/Forja-orca/MoEV-V2/pull/38), `078147a`) | Panic DoS UTF-8 hex (`is_ascii()` + `as_chunks::<2>()`), `moev daemon` (`apply_view_change` local bajo `f=1`, `DaemonRelay` vinculado a `(peer_id mTLS, session_id)` FIFO `1024` con verificación previa a inserción/expulsión + test de regresión, `BlockSyncReq` unicast ordenado max `16`, `prune_committed(32)`, tope `64` conn, timeout lectura, `worker_threads(4)`, `SIGTERM`, `DaemonConfig::validate`), `moev-rpc-shim` estricto, `quic_config.rs` DER X.509 v3 + `intermediates.is_empty()` + límites QUIC, `profile.rs` `MIN_PROFILE_BYTES=38` + dedup/cap `tiers`, `moev-proc` fix panic, WHOIS filtro no-global + UTF-8 lossy, `moev-agent` `ledger.rs` `mode(0o600)` + symlink + `16 MiB` + temporales únicos (`pid+seq`), `identity.rs` `ErrorKind::NotFound` fail-closed + temporales únicos | CI `51397974405` (`6/6 pass`, Miri `16m53s`, `gates` `15m15s`, `windows-msvc` `12m27s`, `aarch64` `8m20s`) |
| `iter-72` · `PR-O` (PR [#39](https://github.com/Forja-orca/MoEV-V2/pull/39)) | `drand_relays` SSRF guard dedicado (`is_blocked_drand_host`, `\`), `.redirects(0)` + `16 KiB`, **polling en vivo opt-in `drand quicknet`** (`spawn_blocking`, 60 s backoff, `last_persisted_round`, `DRND1` `kind=7`, reverse-scan, `beacon_scope` dinámico), `LlamaStreamIter` cap frames vacíos, `seen_cluster_sessions` cap + rollback, `desktop` rutas relativas `data_dir`, `soak_cluster.py --resume`, `cluster_llama_rpc.py`, `join-rpc-worker.ps1`, `RIESGOS.md` (`R-25b`/`R-26b`), `RESEARCH_SYNTHESIS.md` (`iter-72`), `ci-raiz.yml` SHA-pineado (`11/11` crates release + `moev-core --no-default-features`), smoke real `OLMoE-1B` + **`drand` mainnet ronda `35081333`** + reinicio offline (`tree_size=1`, `drand-verified`) + **pin #23** | `evidence/iter72-olmoe-drand-final-smoke-real.log`, `pins/ITER72_OLMOE_DRAND_FINAL_SMOKE_PROOF.sha256` (`93920f03…a4cb`) |
| `iter-73` · `PR-P` (PR [#40](https://github.com/Forja-orca/MoEV-V2/pull/40), `4a2c7fe`) | `Vote` + `WireVote` (`MOEV-VOTE-2`) + `qc_digest` (`MOEV-QC-2`) ligan `view: u64`, `on_proposal` firma con `self.view`, `on_vote` acota `vote.view` (`FUTURE_VIEW_WINDOW`), separa buckets `(height, view, block)` y permite re-votar el mismo bloque en vista mayor (`voted: height → voter → (last_view, block)`, sin deadlock ni equivocación), `verify_qc` exige vista homogénea; `ATK5` (`BadSignature` con `NodeId(3)` fresco) + `vote_view_binding_impide_replay_y_mezcla_en_qc` + `repropuesta_mismo_bloque_tras_view_change_alcanza_quorum_sin_deadlock`; `CHANGELOG.md` actualizado `iter-18` → `iter-73` | PR [#40](https://github.com/Forja-orca/MoEV-V2/pull/40) (merge `15fe581`), CI `51408074604` (`6/6 success`, tras `2614c23` actualizar `scripts/verify_physics.py`) |
| `iter-74` · `PR-Q` (PR [#41](https://github.com/Forja-orca/MoEV-V2/pull/41), `9d8ca11`) | **`ADR-026`**: retirada de la «Regla del 1%» como concepto operativo (número arbitrario + Landauer como techo); se conservan consentimiento, crédito y salida en **ocioso por defecto + opt-in 0..=100 % + CU sobre lo donado + salida instantánea**; `moev_core::credit::{ContributionMode, ContributionPolicy}` + test; `docs/ITER33_INFORME.md` con aviso `DEPRECATED` (histórico intacto), nota en `SCALING_SECURITY.md`, `SUPUESTOS.md` `S-44`, índice `DECISIONES.md`; `seen_challenges` gana TTL `3_600 s` + poda `prune_seen_challenges` + test; dominio 13 en `simulate_untrusted_world.py` (13 dominios) y §13 en `SIMULATION_UNTRUSTED_WORLD.md`; READMEs a `iter-74` | PR [#41](https://github.com/Forja-orca/MoEV-V2/pull/41) (merge `8cddcc9`) · CI `51410626655` (`6/6 success`) · `evidence/iter74-workspace-gates.log`, `evidence/iter74-sim-untrusted-world.log` |
| `iter-75` · `PR-R` (PR [#42](https://github.com/Forja-orca/MoEV-V2/pull/42), `e9a413e`) | Los 4 smokes de gateway (`smoke-olmoe-gateway.sh`, `smoke-moe-gateway.sh`, `smoke-rpc-cluster.sh`, `smoke-rpc-gptoss.sh`) usan una copia efectiva `$WORK_DIR/gateway-effective.toml` con `volatile_keys = true` (copia si ya está; si no, lo antepone y elimina el previo) y lanzan el gateway con ella: el keychain del operador no se toca; smoke OLMoE real en `8092/8093` con config de entrada sin `volatile_keys` (`SMOKE_OLMOE_GATEWAY_OK`, `sse_receipt_token_count=32`, `cu=12`, `sk-moev-`=0) | `evidence/iter75-smoke-keychain-isolation.log` (`200bfa5f…4e5c`), `docs/AUDIT_ITER75.md` | PR [#42](https://github.com/Forja-orca/MoEV-V2/pull/42) (merge `050769f`), CI `51412618540` (`6/6 success`) |

## Iteración 76 — 2026-12-23 (`PR-S`: roles duales, `ADR-027`, `AUDC1` y pago CU de auditoría)

| Iteración / PR | Cambio principal | Evidencia / CI |
| --- | --- | --- |
| `iter-76` · `PR-S` (PR [#44](https://github.com/Forja-orca/MoEV-V2/pull/44), `750fcc3`) | **`ADR-027`** y `docs/ROLES_DUAL.md`: `moev_core::role::NodeRole` (`inference | auditor | hybrid`); `moev-gateway` con `role` TOML + `--role`, rechazo fail-closed de `backend_url` en auditor, `403 inference_disabled_for_role` en `/message` y `/v1/chat/completions`, `/v1/models` vacío, `/health` con `node_role`/`can_infer`/`can_audit`; `AuditCertificate` `AUDC1` (`kind = 8`, `challenge_id_for`, `verify` ≥ 2 auditores distintos `Valid`, `encode`/`decode_strict`, tope 64 veredictos, `AUDIT_CERT_MAX_BYTES = 7.871`), `POST /v1/audit/certificate` con `audit_auditor_pubkeys` + `audit_certificate_threshold` + dedup `seen_certificates` + persistencia `SessionLogQuota`; `credit`: `AUDIT_REWARD_MILLE = 100`, `cu_auditoria_milli`, `recompensa_auditoria_milli` con tope en `FEE_AUDIT_MILLE = 30‰`; `moev profile set auditor`; dominio 14 de simulación; READMEs `iter-76` | `evidence/iter76-gates.log` (`07acd185…9388`), `docs/AUDIT_ITER76.md` | PR [#44](https://github.com/Forja-orca/MoEV-V2/pull/44) (merge `27fe616`), CI `51423429891` (`6/6 success`) |

## Iteración 77 — 2026-12-23 (`PR-T`: dualidad operativa — loop `moev auditor start`, liquidación `AUPA1`, `GET` de certificado)

| Iteración / PR | Cambio principal | Evidencia / CI |
| --- | --- | --- |
| `iter-77a` · `PR-T` (PR [#46](https://github.com/Forja-orca/MoEV-V2/pull/46), `755f976`) | Loop desatendido del auditor: `moev auditor start` (`--rich-url`, `--node-id`, `--key-file`/`--data-dir`, `--interval-secs`, `--once`; API key solo por `MOEV_AUDITOR_API_KEY`; `http://` solo loopback), `moev_gateway::auditor` (verifica `challenge_id`, firma Ed25519, `leaf_hash`, inclusión RFC 6962 contra checkpoint firmado; firma `AUDV1` `Valid`/`MismatchUnattributed`; POST verdict), `GET /v1/audit/work` (muestreados `p0 = 20‰` sin `AUDC1`, desafío determinista `challenger = SAMPLING_CHALLENGER_ID = u64::MAX`, `created = receipt.ts_secs`), `node_id` en config, auto-agregación `AUDC1` al umbral con `audit_auditor_pubkeys`, caché por receipt, feature `auditor` (default) | `evidence/iter77a-gates.log` (`03a57563…921e`), CI `51445410654` (`6/6 success`) |
| `iter-77b` · `PR-T` (PR [#47](https://github.com/Forja-orca/MoEV-V2/pull/47), `eaf1975`) | Liquidación doble entrada (`AuditFundLedger`, `AUPA1` `kind = 9`, `credit_settlement`, `settle_certificate`, `apply_to`), pago truncado al fondo **sin deuda exigible ni garantía**, `/v1/audit/status` con fondo/pagado/saldos y `audit_pool_conserves`/`audit_pool_no_debt`, `GET /v1/audit/certificate/{receipt_hash}` (auth, `ETag`, caché inmutable; middleware `or_insert("no-store")`), dominio 15 de simulación, docs `docs/AUDIT_ITER77.md`, `ADR-027` addendum, `ROLES_DUAL.md`, `S-65`, READMEs `iter-77` | `evidence/iter77b-gates.log` (`fd3c064e…1a31`), CI `51449337090` (`6/6 success`) |
| `iter-77c` · PR [#48](https://github.com/Forja-orca/MoEV-V2/pull/48) (`e6f8b52`) | Registro post-merge de `PR-T` (CI 6/6) | `main` |

## Iteración 78 — 2026-12-23 (recovery `AUDC1`→`AUPA1`, alcance del certificado, beta `MCP`)

| Iteración / PR | Cambio principal | Evidencia / CI |
| --- | --- | --- |
| `iter-78` · PR [#49](https://github.com/Forja-orca/MoEV-V2/pull/49) (`df0655a`, squash; rama `iter-78-recovery-multicall`) | Recovery idempotente `AUDC1`→`AUPA1` al arrancar, on-read y replay de `POST` (`QuotaReader::receipt_json_snapshot`, `audit_fund_ledger_strict`, `recover_pending_audit_payouts`, `audit_payouts_recovered`); posicionamiento integridad/no correctness (Art. 12 sí; Art. 14/seguro no) en `ROLES_DUAL.md`, `ADR-027` addendum, `AUDIT_ITER78.md`, `SUPUESTOS.md` `S-66..S-68`; beta `moev-prefill::multicall` (`TOPLOC`, Merkle RFC 6962, selección determinista, aperturas, tally `3-de-5`, coste con atención) + 6 tests; E2E `iter78_recovery_audc1_sin_aupa1_al_reiniciar_y_on_read`; dominio 16 de simulación; READMEs badge `iter--78` | `evidence/iter78-gates.log` (`1933afef…9aef`, 4.745 bytes, 70 líneas LF, 0 CR): `FMT/CORE_NODEFAULT/NODE_NODEFAULT/CLIPPY_WORKSPACE=0`, `TESTS=27 suites / 267 passed / 0 failed`, `VERIFY_PHYSICS/CALC_ONPATH/SIM_RPC/SIM/SIM_O=0` | CI `51460734909` (`6/6 success`: gates, consensus, Windows MSVC, Miri, aarch64 QEMU, cargo-audit) |

## Iteración 79 — 2026-12-23 (cableado `MCP`→gateway `AUCT1`/`AUCV1`/`AUCC1`/`AUPC1`, umbral default `3`, wrapper de soak 24 h)

| Iteración / PR | Cambio principal | Evidencia / CI |
| --- | --- | --- |
| `iter-79` · PR [#51](https://github.com/Forja-orca/MoEV-V2/pull/51) (`ecaaf2f`, squash; rama `iter-79-correctness-wiring`) | Cableado `MCP`: `moev-core::correctness` (`AUCV1` `kind = 11`, `AUCC1` `kind = 10`, `correctness_trace_id`, límites, verificación estricta), `AUPC1` (`kind = 13`) y libro de doble entrada extendido (`retenido = disponible + paid_total + paid_correctness_milli`, dedup propio, tope duro sin deuda, recovery al arrancar/on-read/replay); `moev-gateway` con dep `moev-prefill`, `AUCT1` (`kind = 12`, raíz Merkle recalculada, geometría/`TOPLOC`/modelo/ventana 24 h), endpoints `POST /v1/audit/correctness/commit`, `GET …/sample/{trace_id}`, `GET …/work`, `POST …/verdict`, `GET …/certificate/{trace_id}` (`ETag`, caché inmutable), muestra determinista `select_chunks` servida por el gateway, umbral de correctness con mayoría estricta (`3-de-5`), `/v1/audit/status` con contadores y saldos de correctness; default `AUDIT_CERT_DEFAULT_THRESHOLD = 3`; `scripts/soak_24h.sh`; E2E `iter79_correctness_e2e_3_de_5_certifica_paga_y_negativos`, `iter79_recovery_aucc1_sin_aupc1_al_reiniciar`, `iter79_correctness_exige_mayoria_estricta` + unit tests de core; dominio 17 de simulación; docs `AUDIT_ITER79.md`, `ADR-027` addendum `iter-79`, `ROLES_DUAL.md`, `MULTI_CALL_PREFILL.md §6`, `RECEIPTS_VS_LITERATURE.md §7`, `S-69..S-72`, READMEs `iter--79` | `evidence/iter79-gates.log` (`85a71d2f…1f55e`, 5.002 bytes, 74 líneas LF, 0 CR): `FMT/CORE_NODEFAULT/NODE_NODEFAULT/CLIPPY_WORKSPACE=0`, `TESTS=27 suites / 272 passed / 0 failed`, `VERIFY_PHYSICS/CALC_ONPATH/SIM_RPC/SIM/SIM_O=0` | CI `51475716964` (`6/6 success`: gates, consensus, Windows MSVC, Miri, aarch64 QEMU, cargo-audit) |

## Iteración 80 — 2026-12-24 (`PLAN1`: planificador de colocación intra-nodo + `moev placement` + corrección TFLOP/GFLOP)

| Iteración / PR | Cambio principal | Evidencia / CI |
| --- | --- | --- |
| `iter-80` · PR [#53](https://github.com/Forja-orca/MoEV-V2/pull/53) (`a381de6`, squash; rama `iter-80-placement`) | `moev-core::placement` (`PLAN1`: binario estricto, `plan_hash` BLAKE3, firma Ed25519 opcional), `moev-prefill::gguf` (lector de cabecera GGUF sin cargar pesos) y `moev-prefill::placement` (`plan_intranode`, `verify_plan`, `llama_server_args`), CLI `moev placement` (`moev-node`), falla cerrado ante split incompleto (`MissingPleTable`), modelo denso (`sin expertos enrutados`) o KV desconocida. README EN/ES: sección «latencia amortizada» y portada nueva. **Corrección:** prefill de 131k tokens con ~3B activos = **786 TFLOP** (no GFLOP): TTFT limitado por cómputo (~196 s a 4 TFLOP/s agregados); la razón prefill/decode (~262×) y el RTT (~0,16 %) no cambian. Se retiran «~800 ms TTFT» y «19 t/s en K=2» (sin base). | `evidence/iter80-placement-real.log` (`dc3c2b9987f35f3bdc8635f816ea015bc96df4319c2ac2ffb83f2e60392e6f06`): planes sobre GGUF reales (OLMoE-1B-7B, gpt-oss-20b, Qwen3-30B-A3B, MiniCPM5-15B-A2.5B) con 6 y 12 GiB; Qwen4-35B parte 1/2 rechazado. `evidence/iter80-tests-release.log` (`f5bf90c7e3a563758d05433a82cc3505a91b26d0e2f9bbded18205edb348424c`): `cargo test --release --workspace` = 77 suites / 423 passed / 0 failed; `fmt --check` y `clippy --workspace --all-targets -D warnings` limpios. |

**Límites honestos (iter-80):** `PLAN1` es un compromiso de colocación, no un recibo de cómputo. No se ejecutó ningún modelo con el plan: los planes son aritmética sobre cabeceras GGUF y presupuestos declarados; no hay medición de tok/s ni de CUDA en esta iteración. La suite en debug no se completó (el test de propiedades tarda >27 min en debug); el gate oficial es `--release`. CI de GitHub: `51494109498` falló en `gates` por `clippy::use_self` en `moev-core::placement`; corregido en `a00c06a` (clippy pedantic/nursery en `gguf.rs`, `placement.rs` y `placement_cli.rs`); CI `51496477775` **6/6 `success`**; merge squash `a381de6`.

## Iteración 81 — 2026-12-24 (`MUT-L2`: b adaptativo con alpha EMA; medición real de `PLAN1` con `llama-server` CUDA)

| Iteración / PR | Cambio principal | Evidencia / CI |
| --- | --- | --- |
| `iter-81` (rama `iter-81-mut-l2-placement`) | `moev-prefill::adaptive`: `AlphaTracker` (dos EMAs `acc`/`rej`, razón de medias insesgada, decaimiento 985, truncado entero), `AdaptiveBScheduler` con `b_eff = leviathan_block_mille(k, alpha_ema)` para latencia y `K_max`, `simulate_adaptive_decode` determinista; `scripts/sim_iter81_b_adaptive.py`; `scripts/measure_placement_llamaserver.py`; dominio 18 de simulación. **Veredicto MUT-L2**: lineal `1+k·alpha` FAIL (11,7–54,7 %), Leviathan exacto PASS (0,2–2,7 %; 122/128 ≤ 10 % en 32 semillas). **Medición real** (Qwen3-30B-A3B Q4_K_M, `llama-server` LM Studio 2.89.0 CUDA 13, 2× RTX 3060 12 GiB): A (12 GiB, `-ncmoe 20`, caché 128 MiB) VRAM delta 10 267 ≤ 12 225 PASS, decode 5,04–5,09 tok/s, prefill 88,2 tok/s (TTFT 23,59 s FAIL); B (24 GiB, `n_cpu_moe=0`) VRAM delta 18 880 ≤ 19 072 PASS, decode 62,35–64,33 tok/s, prefill 1661,7 tok/s (TTFT 1,25 s PASS); RAM privada 12 790 / 19 901 MiB vs plan 7 385 / 410 MiB FAIL. Docs: `AUDIT_ITER81.md`, `ADR-028`, `S-73..S-77`, `SIMULATION §18`, `HARDWARE_REQUIREMENTS`, `OPERATOR_GUIDE §7bis`, `ONPATH`, `CHANGELOG`, READMEs `iter--81`. | `evidence/iter81-b-adaptive.log` (`c6fa6ed1c847ea006c60067d04d37811ae471a8cca0cecc0cf7ed7a628ec27e7`, 4 239 B, 0 CR); `evidence/iter81-placement-real.log` (`2569ecbebe6f9494baa782fd67c11e156da7516621923f78843cf82deb9be9f1`, 7 061 B, 0 CR); `evidence/iter81-gates.log` (`f98f3c32f34622c6a667585cbe050d257759bb5fa1e6b0c3dde1646caad2652a`, 368 B, 0 CR): `FMT=0`, `CLIPPY=0` (core+prefill+node), `TESTS_PREFILL_DEBUG=0` y `RELEASE=0` (24 passed / 0 failed), `PYCOMPILE=0`, `SIM_B_ADAPTIVE=0`, `SIM=0` (18 dominios), `SIM_O=0`. CI `51499898330` **6/6 `success`** (Miri 16m47s, gates 11m4s, aarch64 6m41s, Windows MSVC 5m53s, consensus 1m12s, cargo-audit 17s); merge squash `6841ff9`. |

**Límites honestos (iter-81):** `MUT-L2` simula `alpha` Bernoulli constante; no mide `alpha` real de un modelo borrador ni el coste del draft, y no está cableado al gateway. `PLAN1` no modela CPU (expertos offloaded), buffers de host ni baseline de GPU: por eso acierta la VRAM y falla la RAM y el TTFT con `-ncmoe 20`. La medición real usa el backend CUDA de LM Studio 2.89.0 (el pin `7de1119` es CPU-only), un `llama-server` lanzado a mano (no el gateway), una ejecución por configuración. Qwen4-35B-A3B (PLE-en-SSD) sigue sin parte 2/2.

## Iteración 82 — 2026-12-24 (modelo de coste del planner G1–G5, lectura GGUF con signo y Qwen4 PLE)

| Iteración / PR | Cambio principal | Evidencia / CI |
| --- | --- | --- |
| `iter-82` (rama `iter-82-coste-planner-qwen4`) | `moev-core::placement::estimate_cost` (G1–G5) con `CostProfile::iter81_node()` (GPU 10 110 mili-TFLOP/s, RAM 40 323 MB/s efectivos, CUDA ctx 1,5 GiB, baseline GPU 1 354 MiB): `TTFT = max(GPU, RAM)` (G4), VRAM con baseline (G2), RAM con contexto CUDA + pesos `mmap` sin PLE (G1+G3), KV lineal expuesta (G5, ya en `PLAN1`). `moev-prefill::cost_inputs`, `ModelSummary.active_params`/`mmap_weights_bytes`; CLI `moev placement --prompt-tokens` lee cabecera `--ple` e imprime TTFT/cuello/presupuestos. `read_gguf_header` lee enteros con signo (tipos 1/3/5/6): `split.tensors.count` i32 de Qwen4 ya no se pierde → `IncompleteSplit` 911/912 en vez de `MissingPleTable`; admite shard secundario solo-PLE (`split.no > 0`) sin `general.architecture`/`block_count`. `scripts/bench_ram_bw.py`. Qwen4-35B-A3B medido real (parte 1 Q3_K_XL + ngram-Q8_0 como `--ple`, `--lazy-mode on`, 2× RTX 3060): 24 GiB TTFT 2 943,7 ms vs 1 394 (×2,11), VRAM total 19 060 vs 19 047 MiB (+0,1 %), RAM privada 19 565 vs 20 811 MiB (−6,0 %); 12 GiB (`n_cpu_moe=17`) TTFT 28 643,4 ms vs 9 602 (×2,98), WS 16 413 vs 26 489 MiB. Docs: `AUDIT_ITER82.md`, `ADR-029`, `S-78..S-84`, `OPERATOR_GUIDE §7ter`, `HARDWARE_REQUIREMENTS`, `ONPATH`, `CHANGELOG`, READMEs `iter--82`. | `evidence/iter82-cost-model.log` (`21c47f30ade0be4697253300bde2b30dadcd95a04064a395bb9ef123840e258c`, 5 856 B, 0 CR); `evidence/iter82-ram-bw.log` (`f47f1ebf58b4e1450a0517bf6550d9e35f178d85b0503749cec1516636c1dd54`, 1 210 B, 0 CR); `evidence/iter82-qwen4-real.log` (`50d4e0b58c87822b2d36d3e08ef1c18872c190eca6a7f95f708ee3621ca341e9`, 15 211 B, 0 CR): Qwen4 real 24 GiB y 12 GiB; `evidence/iter82-gates.log` (`7375a91bcecdbbe486a53d9998c7e9159239b7f97dc31ec5d8bd000f5fde1fc9`, 1 114 B, 0 CR): `FMT=0`, `CLIPPY=0`, `CORE=0` (4 passed), `PREFILL_DEBUG=0` y `PREFILL_RELEASE=0` (26 passed), `NODE=0` (3 passed), `PYCOMPILE=0`. PR #56 (`6e11502`): CI `51512716092` 6/6; merge squash `808d171`. |

**Límites honestos (iter-82):** el perfil de coste está calibrado con la medición de `iter-81` en esta máquina (2× RTX 3060, Xeon E5-2680 v4); la tasa de RAM (40,3 GB/s) es efectiva y el benchmark sintético da 22,6–27,5 GB/s (`S-79`); G3 (`mmap` completo) y G2 en el Plan A son cotas conservadoras; el modelo no modela ancho de banda de SSD para la tabla PLE ni la cola de decode; `PLAN1` no cambia de formato ni de decisión de colocación. Qwen4-35B-A3B se midió real con la tabla PLE (`--ple`/`--lazy-mode`): el cuello y los presupuestos de memoria se sostienen, pero el perfil calibrado con Qwen3 subestima el TTFT ×2,11 (24 GiB) y ×2,98 (12 GiB) y sobreestima RAM; no se declara calibrado para Qwen4 (capas híbridas, fallback CPU de conv, splits multi-GPU, PLE perezosa y decode no modelados). `llama-server` ignora el bloque MTP `blk.40` y manda la conv depthwise de capa 1 a CPU.

## Iteración 83 — 2026-12-24 (perfil Qwen4 calibrado, voto por vista y relectura/investigación)

| Iteración / PR | Cambio principal | Evidencia / CI |
| --- | --- | --- |
| `iter-83` · PR [#58](https://github.com/Forja-orca/MoEV-V2/pull/58) (`bf9da61`, squash `3a175ab`; rama `iter-83-qwen4-perfil-calibrado`) | `moev-core::placement`: `CostProfile::qwen4_iter82_node()` (GPU 4 786 mili-TFLOP/s, RAM efectiva 13 517 MB/s), `for_architecture("qwen4*")`, `as_str()` por igualdad completa (`custom` si no) y tests `coste_qwen4_iter82_24g_y_12g_reproducen_medicion_real`, `perfil_por_arquitectura_qwen4_vs_iter81`; `iter81_node` intacto (Plan A 23 591 ms / Plan B 1 252 ms). `moev-prefill::placement`: `qwen4_real_summary()` y test `cost_inputs_qwen4_recalibrado_reproduce_ttft_medido`; CLI `cost_profile=...`. Calibración Qwen4 (2081 tok, Q3_K_XL + ngram-Q8_0): 24 GiB 2 944 ms vs 2 943,68 (+0,011 %); 12 GiB `n_cpu_moe=17` 28 644 ms vs 28 643,39 (+0,002 %). `moev-consensus` (`MUT-C1`, `ADR-030`): voto por vista y `high_qc` por rango `(altura, vista)`; test `on_vote_acepta_bloque_distinto_en_vista_superior_y_forma_qc`. `scripts/sim_iter83_cost_profile.py` (cobertura de expertos, tráfico 65,03×, cota CPU ~204 GFLOP/s, PLE SSD 1,16–4,33 s, sensibilidad ±1 %). Docs: `AUDIT_ITER83.md`, addendum `ADR-029`, `ADR-030`, S-85..S-87, `HARDWARE_REQUIREMENTS`, `OPERATOR_GUIDE §7ter`, `BLOQUEOS_EXTERNOS` B-6, `ONPATH_VS_OFFPATH`, `RESEARCH_SYNTHESIS`, `SIMULATION §19`, `CHANGELOG`, `DECISIONES`, READMEs `iter--83`. | `evidence/iter83-qwen4-calibration.log` (`a873ea08fce870345a30061963f29eacd03874aee8cb26397a903968fbb9e743`, 4 628 B, 62 líneas LF, 0 CR): CLI release 24/12 GiB + simulación; `evidence/iter83-sim-cost.log` (`9ab538916eceb2479c0729a924b7db398ed0310c768be27ff6ee2cfadc0907e9`, 2 014 B, 0 CR): `SIM_ITER83_COST_PASS`; `evidence/iter83-gates.log` (`94ab6bd8b3677e706f5ce6b9b7da5da1220ffafb774d4e79878ac50a83e15b52`, 841 B, 0 CR): `FMT=0`, `CLIPPY=0` (consensus+core+prefill+node pedantic/nursery), `CORE=0` (6 passed), `PREFILL=0` (42 passed, release), `NODE=0` (3 passed), `CONSENSUS_RELEASE=0` (38 passed en 11 suites), `PYCOMPILE=0`, `SIM=0`, `SIM -O=0`, `BUILD=0`. CI `51526322391` sobre `bf9da61` **6/6 `success`** (gates 11m26s, Miri 10m27s, Windows MSVC 3m55s, aarch64 QEMU 11m37s, consensus 1m19s, cargo-audit 19s); merge squash `3a175ab`. |

**Límites honestos (iter-83):** el perfil Qwen4 es una calibración local de dos puntos y un prompt (2081 tokens) en 2× RTX 3060 12 GiB + Xeon E5-2680 v4; la tasa 13 517 MB/s agrupa CPU+RAM (el tráfico ingenuo 387,18 GB sobrecuenta 65,03× los 5,95 GB de una pasada; la cota CPU de 17/41 capas es ~204 GFLOP/s) y no es ancho de banda DRAM medido; el término PLE SSD no está en el TTFT (pesimista 1,16–4,33 s con caché fría y filas únicas); no se modelan capas híbridas, fallback CPU de conv, splits multi-GPU ni decode. `MUT-C1` corrige liveness; `locked` sigue por `(hash, altura)` (`MUT-C2` pendiente). TEE real, soak 24 h WAN, auditoría externa, HSM físico, multi-máquina real y pipeline P2P cifrado siguen siendo bloqueos externos.
## Iteración 84 — 2026-12-24 (lock por vista `MUT-C2`, Bonsai medido en CPU, bootstrap frugal)

| Iteración / PR | Cambio principal | Evidencia / CI |
| --- | --- | --- |
| `iter-84` · PR [#60](https://github.com/Forja-orca/MoEV-V2/pull/60) (`b66c1e0`, squash `cd55667`; rama `iter-84-lock-rank-bonsai`) | `moev-consensus` (`MUT-C2`, `ADR-031`): `LockedQC { hash, height, view }` sustituye el lock `(hash, altura)`; `apply_qc_commit` reemplaza el lock si el padre tiene más altura o, a igual altura, vista de QC estrictamente mayor; `on_proposal` exige extensión por altura y hash y `high_qc` conserva el rango `(altura, vista)` de `ADR-030`. Tests `qc_conflictivo_misma_altura_de_vista_mayor_reemplaza_lock_y_converge`, `qc_conflictivo_misma_altura_de_vista_menor_no_reemplaza_lock` y propiedad `prop_convergencia_forks_misma_altura` (256 casos, semilla fija); aserciones de `hotstuff2_two_chain.rs` adaptadas. Perfil `standard` Bonsai Q2_0 medido en CPU real (GGUF 2 556 640 128 B, sha256 `1f884aa5…a384d` verificado; llama.cpp avx2 2.89.0 `-ngl 0`, `-c 2048/4096`): decode 1,94 / ~3,4 / 5,0–5,55 tok/s y prefill 2,25 / 4,2–4,6 / 8,2–9,2 tok/s con 2 / 4 / 8 hilos; WS 2 680–3 048 MiB; carga 4,6–4,7 s; chat corto real con `enable_thinking=false` 31 tokens en 5,42 s (TTFT 2,82 s), determinismo 2/2. `bootstrap.sh`: umbrales 6/8/32 GB en caché y repo, hardlink caché→`models/`; `real-hardware.sh`: `GGUF_ESPERADO` por perfil y `-c 2048`. `scripts/sim_iter84_bonsai_lock.py` normal y `-O` → `SIM_ITER84_PASS` (memoria 3,63/3,88/4,38/7,38 GiB, disco 5,113 GB, 56/56 forks convergen con lock nuevo vs 0/56 viejo, 35/35 intactos, quórum 3/4 pasa de 2 a 4 votos, invariante 10 000 QCs). Docs: `AUDIT_ITER84.md`, `ADR-031`, notas `ADR-021`/`ADR-030`, S-88..S-90, `HARDWARE_REQUIREMENTS`, `OPERATOR_GUIDE` (standard CPU, `-c`, thinking), `BLOQUEOS_EXTERNOS` B-4 parcial, `ISSUES` §8.1 resuelto, `RESEARCH_SYNTHESIS` addendum, `SIMULATION_UNTRUSTED_WORLD §20`, `CHANGELOG`, `DECISIONES`, READMEs `iter--84`. | `evidence/iter84-bonsai-standard.log` (`f6db144a7cfe37b461b686461fe0869b8c39978d6f74033ab16f60c5054be86b`, 4 747 B, 69 líneas LF, 0 CR); `evidence/iter84-sim-bonsai-lock.log` (`f5a52f0d241a1776003e65770fc80c130400431d676ff206648b026a3e74ca81`, 3 334 B, 48 líneas, 0 CR); `evidence/iter84-bootstrap-dryrun.log` (`043a9520264b2ca382ae709814ebf0a7a0c5f8b086824f7ba88696116a37bc8e`, 1 451 B, 19 líneas, 0 CR); `evidence/iter84-gates.log` (`baaa4426186e0bebe06a565571cd95e38a13b67d9a0a1df5fb99a7143364a7a6`, 1 172 B, 11 líneas, 0 CR): `FMT=0`, `CLIPPY=0` (pedantic/nursery), `CONSENSUS=0` (41 passed, 0 failed; 11 suites de integración + lib + doctests), `PYCOMPILE=0`, `SIM=0`, `SIM_O=0`, `BASH_N=0`, `BUILD=0`. CI `51537813572` sobre `b66c1e0` **6/6 `success`** (gates 7m52s, Miri 11m27s, Windows MSVC 5m10s, aarch64 QEMU 7m17s, consensus 1m26s, cargo-audit 18s); merge squash `cd55667`. |

**Límites honestos (iter-84):** B-4 sigue **parcial**: Bonsai se midió en un host de 224 GiB RAM (2× Xeon E5-2680 v4), no en un portátil real de 4–6 GB; el runtime fue llama.cpp avx2 2.89.0 de LM Studio, no el binario de `bootstrap.sh`; falta el gate FFI `BONSAI_FFI_STANDARD_PASS` (build-static Linux del pin). No se afirma que 4 GB basten. La referencia ~6 tok/s solo se aproxima con 8 hilos (5,0–5,55); el prefill CPU (~9 tok/s) limita prompts largos; con thinking por defecto y `max_tokens` corto el `content` queda vacío. `bootstrap.sh` completo no se ejecutó en Windows ni se probó el hardlink en Linux real; `real-hardware.sh` solo pasó `bash -n` y revisión. `MUT-C2` no añade `justifyQC` explícito a la propuesta (usa la vista del QC que dispara el lock), no tiene verificación TLA+ ni prueba en red multi-máquina real; la propiedad proptest usa semilla fija. `MUT-L4` (PLE SSD/caché fría y calibración Qwen4) y `MUT-E1` (economía de contribuyentes sin recursos) siguen pendientes; TEE real, soak 24 h WAN, auditoría externa, HSM físico, multi-máquina real y P2P cifrado siguen siendo bloqueos externos.

## Iteración 85 — 2026-12-24 (colateral de ganancias OIM, bounty al delator y muestreo estratificado `MUT-E1`)

| Iteración / PR | Cambio principal | Evidencia / CI |
| --- | --- | --- |
| `iter-85` · PR [#62](https://github.com/Forja-orca/MoEV-V2/pull/62) (`22e7ed4`, squash `10a4b4a`; rama `iter-85-oim-collateral`) | `moev-core::audit` (`MUT-E1`, `ADR-032`): `OimAuditParams` (`γ=1`, `d=0,9`, `κ=2`, `W=24 h`; `p_ppm = ceil(1.000·κγr/(d(B+E)))`, arranque en frío `p_j = min{1, κγ/(d(j+B/r))}` con `E_j=j·r` y primera tarea auditada, fianza mínima 112 mCU para `r=1 CU`, carga 2,2222/día, factibilidad `f/d≤ε/γ`); `SamplingPolicy::should_audit_ppm` (PRF `BLAKE3` `%1.000.000`) resuelve tasas <1‰; `BountyPolicy::{LEGACY, WHISTLEBLOWER}` (20/0/80 y 10/10/80) con `EscrowLedger::apply_verdict_with_bounty`; `AuditStratum`/`allocate_stratified_samples` (≥1 muestra por estrato no vacío, resto `count·coste·riesgo` con resto mayor); `risk_factors_for_value(cu_used_milli)` (`high_value_mille = min(1.000, cu_mCU/1.000)`, tope 1.000 CU). `moev-core::credit`: `EarningsCollateralLedger` (`accrue`, `release_matured` a los 24 h, `slash_fraud` con reparto auditor/delator/quema y conservación `accrued = pending + withdrawable + bounties + burned`). `moev-gateway`: `receipt_audit_decision` muestrea con riesgo por valor (40 CU → 20‰, 900 CU → 29‰); `GET /v1/audit/status` publica parámetros OIM, bounty y estratificación. `scripts/sim_iter85_oim_collateral.py` normal y `-O` → `SIM_ITER85_PASS` (carga W=1 d vs 7 d: 2,2222 vs 0,3175 auditorías/día; arranque exacto 11,63/16,75/21,87 y 15,95/21,08/26,26 vs aprox 12,22/17,34/22,46 y 16,55/21,66/26,78; margen de deterrencia ≤0; colateral 7.000→200+200+1.600; estratos `[1,1]`/`[9,1]`/`[19,1]`/`[49,1]`; resolución ppm 63× vs per-mille a λ=20.000/d). Docs: `AUDIT_ITER85.md`, `ADR-032`, addendum `ADR-027`, S-91..S-93, `RESEARCH_SYNTHESIS` addendum, `SIMULATION_UNTRUSTED_WORLD §21`, `CHANGELOG`, `DECISIONES`, READMEs `iter--85`. | `evidence/iter85-sim-oim.log` (`ad4f0fce1776851b416908cc75627aed321a16aef6136451abe13491c849a113`, 2 236 B, 34 líneas LF, 0 CR); `evidence/iter85-gates.log` (`4112d474cb970819f2e8d90eb29a9a9db6daf2178098f5b428666df875680afa`, 1 201 B, 10 líneas LF, 0 CR): `FMT=0`, `CLIPPY=0` (core+gateway pedantic/nursery), core 145 passed, gateway 108 passed (29 lib + 79 integración), `PYCOMPILE=0`, `SIM=0`, `SIM_O=0`, `BUILD=0`. CI `51547988046` sobre `22e7ed4` **6/6 `success`** (Miri 15m12s, gates 12m2s, aarch64 QEMU 8m27s, Windows MSVC 4m33s, consensus 1m17s, cargo-audit 16s); squash `10a4b4a`. |

**Límites honestos (iter-85):** `EarningsCollateralLedger` y `BountyPolicy` son primitivas de motor probadas por tests y simulación, pero el gateway aún no las persiste ni liquida en `/v1/audit/verdict` (no hay endpoint de depósitos/fianzas ni `SessionLog` de lotes); el único cableado real es el riesgo por valor en `receipt_audit_decision` y la exposición de política en `GET /v1/audit/status`. El resto de factores `S-15` (nodo nuevo, reputación, anomalía, crisis) requiere estado persistido por trabajador. El modelo OIM asume juez racional `d=0,9`, sin colusión ni acusaciones falsas coordinadas; `W` no es configurable en el gateway (24 h en motor; 7 días solo en simulación). La simulación es determinista y no sustituye una red multi-máquina real. `MUT-L4` (PLE SSD/caché fría y Qwen4), `MUT-V1` (tolerancia hardware), B-4 (portátil 4–6 GB + FFI `BONSAI_FFI_STANDARD_PASS`) y los bloqueos externos (TEE real, soak 24 h WAN, auditoría externa, HSM físico, multi-máquina real y P2P cifrado) siguen pendientes.

## Iteración 86 — 2026-12-24 (colateral `COLS1` persistente, binding de auditor y congelación por desafío `MUT-E2`)

| Iteración / PR | Cambio principal | Evidencia / CI |
| --- | --- | --- |
| `iter-86` · PR [#64](https://github.com/Forja-orca/MoEV-V2/pull/64) (`03189d9`, squash `a0b7077`; rama `iter-86-colateral-cols1`) | `moev-core` (`MUT-E2b/c`, `ADR-033`): `KIND_COLLATERAL_SLASH = 14`, `COLS1` (112 B, `decode_strict` con reparto exacto y polvo a quema), `COLLATERAL_FRAUD_SLASH_MILLE = 1_000`, `CollateralSlashRecord`, `EarningsCollateralLedger::quote_slash`/`apply_recorded_slash` (replay con importe grabado; `slash_fraud` reutiliza ambos); test ppm con `cfg!(miri)` (200 vs 10.000, banda ±15 %). `moev-gateway` (`MUT-E2a/b`): `QuotaReader` persiste/lee `kind = 14` y `collateral_replay_records` en orden de append `CLCR1`/`COLS1`; `AuditReplayGuard` hidrata colateral con dedup por `challenge_id` y `collateral_write_lock`; `POST /v1/cluster/receipt` acumula participantes (`collateral_accrued_milli`); `POST /v1/audit/verdict` liga `auditor_node_id ↔ pubkey` registrada antes del dedup (bloquea envenenamiento), exige desafío conocido y acusado coherente para `FraudAttributed`, slashea una sola vez el 100 % con `BountyPolicy::WHISTLEBLOWER` (10/10/80; 10/0/90 sin delator real) y devuelve campos de colateral; `GET /v1/earnings/collateral/{node_id}` expone pendiente/retirable/bounties/totales y congela la retirada mientras hay desafío abierto (`release_frozen_by_challenge`); `CHALLENGE_TTL_SECS = T_FRAUDE_SECS` (24 h); `GET /v1/audit/status` publica totales y política. `scripts/sim_iter86_collateral_wiring.py` normal y `-O` → `SIM_ITER86_PASS` (5.000 mCU → 500+500+4.000; 10/0/90 sin delator; polvo 1→0/0/1; replay idempotente; matriz de auth; carrera de retirada sin/con freeze: 24,05 h impune vs bloqueo hasta 47,90 h; Ethereum 27,31 h; 10.000→200 hashes = 50×). Docs: `AUDIT_ITER86.md`, `ADR-033`, addendum `ADR-032`, S-94..S-96, `RESEARCH_SYNTHESIS` addendum, `SIMULATION_UNTRUSTED_WORLD §22`, `CHANGELOG`, `DECISIONES`, READMEs `iter--86`. | `evidence/iter86-sim-collateral.log` (`e5df4b8a4a01788fb088905f21d3d66ed7a8a50492a69bb06f28dc2bd51b77bc`, 1 662 B, 24 líneas LF, 0 CR); `evidence/iter86-gates.log` (`b2e4ce024bf49d39c31e0f2e33468c0c6c8dc0cdef5c522260d15475adfe9a73`, 1 353 B, 11 líneas LF, 0 CR): `FMT=0`, `CLIPPY=0` (core+gateway pedantic/nursery), core 146 passed, gateway 109 passed (29 lib + 80 integración), `PYCOMPILE=0`, `SIM=0`, `SIM_O=0`, `BUILD=0` (1m50s). CI `51562380742` sobre `03189d9` **6/6 `success`** (Miri 11m22s, gates 11m19s, aarch64 QEMU 11m42s, Windows MSVC 5m10s, consensus 1m13s, cargo-audit 18s); squash `a0b7077`. |

**Límites honestos (iter-86):** los desafíos siguen en memoria y no se persisten (un reinicio pierde desafíos abiertos y su congelación; reenviar sólo es posible dentro de la ventana de 24 h del recibo); cualquier auditor registrado puede slashear con un `FraudAttributed` válido sin quórum de slash (el umbral sólo gobierna certificado/pago y la configuración de claves es confianza del operador); `challenger_node_id` es autodeclarado y un auditor registrado puede usar un alias para cobrar también el 10 % de delator en contabilidad (sybil; sin endpoint de retiro de bounties); `AUDV1`→`COLS1` son dos appends no transaccionales y un crash entre ambos deja el veredicto sin slash sin recalcular; no hay endpoint de retiro de colateral ni de bounties. La mejora Miri (11m22s vs 15m12s/21m33s de iter-85) incluye toda la suite y no aísla el test ppm; la reducción de 50× es de llamadas PRF. `MUT-L4`, `MUT-V1`, B-4 (portátil 4–6 GB + FFI `BONSAI_FFI_STANDARD_PASS`) y los bloqueos externos (TEE real, soak 24 h WAN, auditoría externa, HSM físico, multi-máquina real y P2P cifrado) siguen pendientes.

## Iteración 87 — 2026-12-24 (desafíos persistidos `AUCH1`, frescura TTL y borde estricto de liberación `MUT-E3`)

| Iteración / PR | Cambio principal | Evidencia / CI |
| --- | --- | --- |
| `iter-87` · PR [#66](https://github.com/Forja-orca/MoEV-V2/pull/66) (`ded2b39`, squash `cd76c71`; rama `iter-87-persistencia-auch1`) | `moev-core` (`MUT-E3a/b`, `ADR-034`): `KIND_AUDIT_CHALLENGE = 15`; `AUCH1` firmado de 205 B (magia 5 + `challenge_id` 32 + `receipt_hash` 32 + acusado/retador/`receipt_ts`/`created_ts`/`seen_at` `5×8` + pubkey del retador 32 + firma Ed25519 64) con `encode`/`decode_strict`/`validate` (canonicalidad de `challenge_id`, disjunción, ventana de fraude y firma Ed25519 estricta); `FraudWindow::can_release_bond` estricto (`>`); `EarningsCollateralLedger::release_matured` libera solo con `now > ts + 24 h` (cierra la carrera de 1 s en el borde con `can_challenge` inclusivo); tests `auch1_desafio_persistido_roundtrip_estricto_y_borde` y de borde de colateral/fianza. `moev-gateway` (`MUT-E3a/b`): `QuotaReader` añade `record_audit_challenge`/`audit_challenge_records`/`audit_challenge_count` (`kind = 15`); `AuditReplayGuard::from_quota` hidrata solo `AUCH1` frescos (`now - seen_at <= 24 h`, tope `MAX_AUDIT_EVENTS`); `challenge_write_lock` serializa check→append durable (`spawn_blocking`, `sync_all`)→alta en memoria antes del ACK; respuesta con `challenge_persisted`, `persisted_kind = 15`, `challenge_seen_at_secs`; `const fn challenge_entry_fresh`/`lookup_fresh_challenge` se aplican a `FraudAttributed`, `challenge_freeze_open` y `maybe_build_certificate`; un desafío caducado → 400 sin fraude, sin freeze y sin certificado; `/v1/audit/status` publica `audit_challenges_persisted`, `audit_challenges_fresh`, `audit_challenge_kind`, `challenge_ttl_secs`, `challenge_freshness_rule` y `collateral_release_rule`; E2E `iter86_colateral_ganancias_slash_bounty_replay_y_poisoning` ampliado (3 desafíos persistidos/frescos; tras reinicio freeze de nodos 13 y 7 con lote tardío pendiente, duplicado 400 sin segundo `AUCH1`, `FraudAttributed` directo 200 y sin doble slash); test `iter78_recovery_audc1_sin_aupa1_al_reiniciar_y_on_read` estabilizado (selecciona el job de 40 000 mCU en vez de asumir `jobs[0]`, porque la financiación de 800 000 mCU también puede muestrearse ~29‰; lo destapó el primer CI). `scripts/sim_iter87_challenge_persistence.py` normal y `-O` → `SIM_ITER87_PASS` (codec firmado 205 B; reinicio con freeze y veredicto directo; desafío viejo antes 200/freeze vs nuevo 400/sin freeze; borde exacto antes libera 6 000 en igualdad vs nuevo 0; rejilla de reinicios 4/6 vs 0/6 sin persistencia; 1 slot de carrera `p≈1,157×10⁻⁵` → 0; durabilidad y EIP-2982 27,31 h). Docs: `AUDIT_ITER87.md`, `ADR-034`, addendum `ADR-033`, S-97..S-101, `RESEARCH_SYNTHESIS` addendum, `SIMULATION_UNTRUSTED_WORLD §23`, `CHANGELOG`, `DECISIONES`, READMEs `iter--87`. | `evidence/iter87-sim-challenge.log` (`06ad6e2a53b43bb77feaaf6e2f9c97e2926e0d4f57ba6230472653937b901dcb`, 1 897 B, 19 líneas LF, 0 CR); `evidence/iter87-gates.log` (`c3cce5b4b72db69ccd26383839c54e3c54e5939595827c77802e0d1b78b60ca0`, 2 249 B, 30 líneas LF, 0 CR): fmt 0, clippy pedantic/nursery 0 (core+gateway), core 147 passed, gateway 111 passed (31 lib + 80 integración), py_compile 0, sim normal y `-O` `SIM_ITER87_PASS`, build release workspace 0 (55,87 s). CI `51582307692` sobre `ded2b39` **6/6 `success`** (Miri 11m39s, gates 9m27s, aarch64 QEMU 11m49s, Windows MSVC 5m42s, consensus 1m13s, audit 23s); squash `cd76c71`. |

**Límites honestos (iter-87):** los desafíos sintéticos de `GET /v1/audit/work` no se persisten y se regeneran determinísticamente dentro de la ventana de 24 h del recibo; `SessionLog` usa CRC-32 para corrupción accidental y no es un log tamper-proof replicado (un atacante con control del disco puede borrar/truncar `AUCH1`, y no hay test de inyección de crash/torn-write); la respuesta de `POST /v1/audit/challenge` declara la frontera de durabilidad pero no es un recibo firmado; el TTL se mide desde `seen_at`, de modo que un desafío abierto al final de la ventana del recibo puede resolverse hasta 24 h después (freeze máximo ~48 h); el gateway sigue siendo operador confiable (no es un bulletin board distribuido). Siguen abiertos: auditor registrado sin quórum de slash, `challenger_node_id` autodeclarado (sybil contable), crash `AUDV1`→`COLS1` como dual-write sin recovery (`arXiv:2608.00501` prueba que la recuperación solo-origen no puede cerrarlo) y ausencia de endpoint de retiro de colateral/bounties. `MUT-L4` (coste CPU/RAM/PLE SSD Qwen4), `MUT-V1` (tolerancia hardware), B-4 (portátil 4–6 GB + FFI `BONSAI_FFI_STANDARD_PASS`) y los bloqueos externos (TEE real, soak 24 h WAN, auditoría externa, HSM físico, multi-máquina real y P2P cifrado) siguen pendientes.

## Iteración 92 — 2026-12-25 (`MUT-E7` delator verificado `DELA1` + `SessionLog` tamper-proof `MOEVLOG2` / `.sl.hwm`)

| Iteración / PR | Cambio principal | Evidencia / CI |
| --- | --- | --- |
| `iter-92` · PR-A [#74](https://github.com/Forja-orca/MoEV-V2/pull/74) (squash `ed2930b`) | `MUT-E7` (`ADR-037`): `KIND_DELATOR_CLAIM = 16`, `DelatorClaim` (`DelaV1`, magia `DELA1`, dominio `MOEV-DELA-V1`, evidencia ≤ 256 B, Ed25519 estricta), registro explícito `audit_delator_pubkeys` en `GatewayConfig`, endpoint `POST /v1/audit/delator` con no-auto-reporte, no-colusión con auditores y dedup serializada (`delator_write_lock`). `verified_delator_for_slash` obligatorio en `post_audit_verdict` y `recover_pending_collateral_slashes`: sin `DELA1` válido el delator recibe `0` y el 10 % se quema (reparto 10/0/90). `scripts/sim_iter92_delator.py` (`0/100` falsos delatores cobran). | `evidence/iter92-dela-v1.log` (`25e3bb97be8b0b210ab612109fa5124adbe4f0eb5531d73d7a58dedecb486124`); CI `51713069966` **6/6 `success`** (Miri 9m11s, gates 9m18s, aarch64 QEMU 8m52s, Windows MSVC 4m56s, consensus 1m10s, cargo-audit 19s). |
| `iter-92` · PR-B [#75](https://github.com/Forja-orca/MoEV-V2/pull/75) (squash `52c57e2`) | `SessionLog` tamper-proof (`ADR-038`): formato `MOEVLOG2` (cabecera `MOEVLOG2` + pubkey 32 B; frame `[len][kind][payload][merkle_root 32][sig 64]` sin CRC-32), raíz Merkle incremental RFC 6962-BLAKE3 (`O(log n)`), firma Ed25519 estricta por registro y fichero externo atómico `<log>.sl.hwm` (`SLHWM1`, 142 B) anti-rollback/anti-fork. Downgrade `MOEVLOG1`→`MOEVLOG2` rechazado fail-closed. `AppState::from_config` activa `MOEVLOG2` automáticamente con `receipt_key_path`; `/health` y `/v1/audit/status` exponen `session_log_tamper_proof`. 5 tests `test_sessionlog_*` + E2E `iter92_sessionlog_tamper_proof_cols1_y_rollback_falla_cerrado` + `scripts/sim_iter92_tamper_proof.py` (`100/100` rechazados). | `evidence/iter92-tamper-proof.log` (`c18d62121425bd0bfd6a23b3430fb6a383ce43b5476477f93828446f2a9126a1`); CI `51715724496` **6/6 `success`** (Miri 10m38s, gates 10m13s, aarch64 QEMU 8m7s, Windows MSVC 6m19s, consensus 1m6s, cargo-audit 20s). |

**Límites honestos (iter-92):** `Qwen4-35B-A3B` parte 2/2 (tabla PLE) sigue sin descargar en `D:\Models\ISTA-DASLab\Qwen4-35B-A3B-GSQ-RCO-GGUF` (solo parte 1/2 + `mmproj`); queda para `iter-93`. `SLASH_QUORUM = 2` sigue fijo en código, dual-write `AUDV1`→`COLS1` sin outbox (`MUT-E8`), sin endpoint de retiro (`MUT-E9`), registro de delatores estático en config y sin testigo externo para borrado simultáneo de `.moevlog` + `.sl.hwm` con robo de clave.

## Iteración 93 — 2026-12-25 (reconciliación `MUT-E8`, cierre `Q4`, threat model y retiros firmados `MUT-E9` / `COLW1`)

| Iteración / PR | Cambio principal | Evidencia / CI |
| --- | --- | --- |
| `iter-93` · PR-A [#76](https://github.com/Forja-orca/MoEV-V2/pull/76) (squash `6b71e5f`) | `MUT-E8` + cierre `Q4` + Threat Model (`ADR-039`): `pending_slash_challenges` y `reconcile_pending_collateral_slashes` on-read bajo `collateral_write_lock` (camino rápido `O(1)` si vacío), bloquea liberación madura si `collateral_pending_reconcile > 0`; `post_audit_delator` y `verified_delator_for_slash` exigen `delator_node_id == entry.challenger_node_id` y rechazan `SAMPLING_CHALLENGER_ID`; threat model single-TCB `MOEVLOG2` / `.sl.hwm` explicitado. E2E `test_dela_v1_front_running_rechazado` y `test_mut_e8_enospc_entre_audv1_y_cols1_reconcilia_on_read_sin_doble_slash` (`FaultInjectingQuota`); `scripts/sim_iter93_outbox_recovery.py` (`scenarios=100 lost=0 doubles=0 leaked_release=0 front_runs_paid=0`). | `evidence/iter93-mut-e8.log` (`05a1cbbe90732e9676c818fccb1fdeae6063405ee2e8f687296f261f9278f188`); CI `51719751151` **6/6 `success`** (Miri 13m18s, gates 9m13s, aarch64 QEMU 10m27s, Windows MSVC 5m46s, consensus 1m27s, cargo-audit 16s). |
| `iter-93` · PR-B [#77](https://github.com/Forja-orca/MoEV-V2/pull/77) (squash `65ccb3b`) | `MUT-E9` (`ADR-040`): `KIND_COLLATERAL_WITHDRAWAL = 17`, `CollateralWithdrawalRecord` (`COLW1`, 165 B exactos, Ed25519 estricta dominio `MOEV-COLW-V1` 108 B), conservación extendida en `EarningsCollateralLedger` (`accrued = pending + withdrawable + bounties + withdrawn + burned`), `quote_withdrawal`/`apply_recorded_withdrawal`, replay cronológico en `bridge.rs`, endpoint `POST /v1/earnings/withdraw` persist-before-commit con gate `MUT-E8`, freeze por desafío abierto, dedup por `withdrawal_id` y claves registradas; telemetría en `/v1/earnings/collateral/{node_id}` y `/v1/audit/status`. 5 E2E `test_colw1_*`, unit test `colw1_roundtrip_retiro_conservacion_y_replay` y `scripts/sim_iter93_withdrawals.py` (`attacks=100 bad_paid=0 withdrawn=52000 burned=48000 conserves=True`). | `evidence/iter93-mut-e9.log` (`81d084a67432f9071811aa37b92c7ba3830f7a77af8bd5374d413871842182ef`); CI `51721692849` **6/6 `success`** (Miri 13m22s, gates 8m59s, aarch64 QEMU 9m7s, Windows MSVC 4m7s, consensus 1m3s, cargo-audit 17s). |

**Límites honestos (iter-93):** `SLASH_QUORUM = 2` sigue fijo en código; los registros de claves (`audit_auditor_pubkeys`, `audit_delator_pubkeys`, `cluster_worker_pubkeys`) siguen siendo estáticos en config; el gateway es TCB single-signer con `.sl.hwm` en el mismo directorio que `.moevlog` (sin multi-sig ni ancla externa); `COLW1` registra el retiro en el ledger local (sin liquidación on-chain ni bancaria externa); `Qwen4-35B-A3B` parte 2/2 (tabla PLE) sigue sin descargar en `D:\Models\ISTA-DASLab\Qwen4-35B-A3B-GSQ-RCO-GGUF`. Siguen pendientes `MUT-L4`, `V1`, `B-4` y soak 24 h WAN.

## Iteración 94 — 2026-12-25 (hardening `COLW1`, quórum configurable `MUT-E10`, overlap `MUT-L4` y sincronización de portadas `DOC-94`)

| Iteración / PR | Cambio principal | Evidencia / CI |
| --- | --- | --- |
| `iter-94` · PR-A [#78](https://github.com/Forja-orca/MoEV-V2/pull/78) (squash `a569194`) | `E-94a`, `E-94b`, `MUT-E10` (`ADR-041`): `post_earnings_withdraw` rechaza `req.ts_secs > now` (sin bypass `+300 s` de ventana de 24 h); re-comprobación de `pending_slash_challenges` dentro de `collateral_write_lock`; rechazo fail-closed de conflicto de pubkey entre `audit_auditor_pubkeys`, `audit_delator_pubkeys` y `cluster_worker_pubkeys` (`GatewayConfig::validate` + `registered_withdrawal_vk`); `audit_slash_quorum` configurable (`2..=64`, default `2`) propagado a `AuditReplayGuard`, `post_audit_verdict`, `recover_pending_collateral_slashes` y telemetría. Tests en `config.rs` (2) y `gateway_tests.rs` (3 E2E) + `scripts/sim_iter94_quorum_hardening.py` (`skew_attempts=100 early_accepted=0 registry_conflicts_detected=1`, `SIM_ITER94_PR_A_PASS`). | `evidence/iter94-hardening-quorum.log` (`a0f83ebce0f4f6bb8beec27f32d7b362fb427d69cf007c1368924f5ccf83a897`); CI `51725068114` **6/6 `success`** (Miri 17m14s, gates 9m33s tras rerun de flake de 15 s en `daemon_quic_loopback`, aarch64 QEMU 8m32s, Windows MSVC 5m13s, consensus 1m27s, cargo-audit 18s). |
| `iter-94` · PR-B [#79](https://github.com/Forja-orca/MoEV-V2/pull/79) (squash `43722fc`) | `MUT-L4` (`ADR-042`): `moev-prefill::overlap` (Rust puro, `#![forbid(unsafe_code)]`, `std::thread::scope` + `sync_channel(1)`), modelo entero `plan_overlap_pipeline`, ejecutores `run_sequential_chunk_pipeline`/`run_overlapped_chunk_pipeline` con misma raíz Merkle RFC 6962-BLAKE3, 3 unit tests + `scripts/sim_iter94_overlap_prefill.py` (`W=1`: `1.264→954 ms`, `−24,5 %`; `W=4`: `316→246 ms`, `−22,1 %`; `SIM_ITER94_PR_B_PASS`). `DOC-94`: sincronizados `README.md` raíz, `moev/README.md` y `moev/README.es.md` a `iter-94` (`moev-banner-latency.jpg`, amortización `786 TFLOP`, `MOEVLOG2`, `DELA1`, `COLW1`, `MUT-E10`, `overlap`). | `evidence/iter94-overlap-readme.log` (`325ef031889ae8e33c23700227929b0ec1d625e5bc02a593aa9f7fc9bafdc0d0`); CI `51729773749` **6/6 `success`** (Miri 19m41s, gates 10m17s, aarch64 QEMU 8m16s, Windows MSVC 5m27s, consensus 1m21s, cargo-audit 20s). |

**Límites honestos (iter-94):** registros de claves estáticos en config; gateway TCB single-signer con `.sl.hwm` en el mismo directorio que `.moevlog` (`ADR-039`); `COLW1` es liquidación en ledger local (no on-chain/bancaria); `moev-prefill::overlap` medido en CPU/hilos y simulación (pendiente GPU/QUIC multi-host); `Qwen4-35B-A3B` parte 2/2 (PLE) sigue sin descargar; multi-host WAN, soak 24 h WAN, TEE real, auditoría externa y `B-4` siguen pendientes.

## Iteración 95 — 2026-12-25 (cierre `Q6` `C1–C3`, release multi-plataforma, `QUICKSTART.md` y revisión interna de seguridad)

| Iteración / PR | Cambio principal | Evidencia / CI |
| --- | --- | --- |
| `iter-95` · PR [#80](https://github.com/Forja-orca/MoEV-V2/pull/80) (squash `a9f6bca`) | Cierre `Q6` (`C1–C3`): E2E `test_q6_c2_cols1_persistido_sin_apply_en_memoria_hidrata_al_reiniciar` (simula crash exacto entre `record_collateral_slash` y `apply_recorded_slash`; `AuditReplayGuard::from_quota` re-aplica todo `COLS1` desde `collateral_replay_records()`, `pending=0`, bounties exactos, `conserves=true`, `recovered=0`). Release multi-plataforma `.github/workflows/release.yml` (`linux-x86_64`, `windows-x86_64`, `linux-aarch64` musl estático; **19/19 actions SHA-pinned**, Sigstore OIDC keyless + SLSA). Onboarding `QUICKSTART.md` (5 pasos, hardware modesto → `auditor`/`hybrid`, verificación `SHA256SUMS`+Sigstore, `MOEVLOG2`, `COLW1`, soak 24 h) y badges `iter--95`. Revisión interna `docs/SECURITY_REVIEW_ITER95.md` y `docs/AUDIT_ITER95.md`. `self_certifying_node_ids` diferido a `iter-96+`. | `evidence/iter95-beta-readiness.log` (`618a34577c1521089accade908d0b283be723a5ad663d8f2515e232990311e9d`); CI `51809458532` **6/6 `success`** (Miri 15m53s, gates 9m19s, aarch64 QEMU 8m30s, Windows MSVC 5m35s, consensus 1m24s, cargo-audit 18s). |

**Límites honestos (iter-95):** revisión interna (no auditoría externa independiente de terceros); `release.yml` validado sintácticamente (ejecución real en `workflow_dispatch` o tag `v*`); soak 24 h pendiente de host dedicado; `Qwen4-35B-A3B` parte 2/2 (PLE) sigue sin descargarse en `D:\Models\ISTA-DASLab\Qwen4-35B-A3B-GSQ-RCO-GGUF`; `self_certifying_node_ids` en `iter-96+`; TEE real, HSM físico y liquidación externa pendientes.

## Iteración 96a — 2026-12-25 (`Q6-C3` fail-closed, fix `cargo-cyclonedx` en `release.yml` tras run real y hallazgo `Qwen4` `ngram/`)

| Iteración / PR | Cambio principal | Evidencia / CI |
| --- | --- | --- |
| `iter-96a` · PR [#81](https://github.com/Forja-orca/MoEV-V2/pull/81) (squash `9686631`) | `Q6-C3` fail-closed: `validate_collateral_replay_strict` en `AppState::from_config` (valida estrictamente `CLCR1` + `COLS1` + `COLW1` + `conserves()`; un `COLS1` corrupto/no aplicable aborta el arranque) + E2E `test_q6_c3_cols1_corrupto_en_log_rechaza_arranque_fail_closed`. Fix real de `.github/workflows/release.yml` (`--output-prefix` → `--override-filename sbom` tras fallo real en run `51814156875`). Segundo run **`51817378228`** (`workflow_dispatch`, `dry_run=true`, sin tag) **4/4 `success`** (`dist-linux-x86_64` 14,57 MB, `dist-windows-x86_64` 11,13 MB, `dist-linux-aarch64` 449 KB, firma Sigstore OIDC + SLSA). | `evidence/iter96-c3-fail-closed.log` (`34f43aba945c8b63bde6e10979a48b628140b0c39b066283a410b3c9151c94bc`); CI `51815062413` **6/6 `success`** (Miri 16m38s, aarch64 QEMU 11m51s, gates 9m19s, Windows MSVC 6m4s, consensus 1m17s, cargo-audit 16s); `release.yml` `51817378228` **4/4 `success`**. |
| `iter-96b` (`feat/iter96b-colab-t4-evidence`) | Primera medición real de `Qwen4-35B-A3B` (`IQ2_S` `13 GiB` + `ngram-Q8_0` `21 GiB` symlink `00002-of-00002`, `56,38B` params) en Google Colab Pro **`Tesla T4`** (`15 GiB` VRAM, `12 GiB` RAM, `llama-b13712` CUDA 12.8 precompilado, **19m 47s**, runtime desconectado y eliminado): `-ngl 99` `41/41` capas en GPU, VRAM **`11.973 MiB`** (`2.940 MiB` libres vs `12.541 MiB` predicho), **`24,49 GB`** `read_bytes` SSD (`mmap`), `pp512` **`99,25 ± 4,73 tok/s`**, `pp2048` **`127,58 ± 4,21 tok/s`**, `tg128` **`36,25 ± 0,79 tok/s`**. Fix real detectado en vivo: `GATEWAY_VERSION` `"iter-72-final"` → `"iter-96b"` (`lib.rs`, `gateway_tests.rs`). | `evidence/iter96b-colab-t4-qwen4-ple.log` (`9de5b99bda224ec54ce81b90e68b761880c11f50d06f296b52a1d7d5814b21a7`, pin `pins/ITER96B_COLAB_T4_QWEN4_PLE_PROOF.sha256`). |

**Límites honestos (iter-96b):** en Colab `/v1/chat/completions` devolvió vacío (silenciado por `|| true`; `/health` y `/v1/audit/status` sí respondieron con `session_log_tamper_proof: true`); `moev placement` dio falso negativo `fits_ram_with_overhead=false` (`15.610 MiB`) pese a correr en `12 GiB` vía `mmap` (pendiente recalibrar overhead PLE); `BLOQUE 2` (`t4-pair` + `B-4`) y `BLOQUE 3` (smoke 120 s) se saltaron por el tope de presupuesto (`1187s >= 1080s`); soak 24 h entre las 2 máquinas físicas del operador, auditoría externa, tag `v0.1.0-alpha`, HSM, TEE y `self_certifying_node_ids` siguen pendientes.

## Iteración 97a / 97b — 2026-12-26 (RAM privada `mmap`, catálogo `qwen4-35b-a3b`, prerelease y diagnóstico real `BLOQUE 2`/`3` en `Tesla T4`)

| Iteración / PR | Cambio principal | Evidencia / CI |
| --- | --- | --- |
| `iter-97a` · PR [#83](https://github.com/Forja-orca/MoEV-V2/pull/83) (squash `349c8b5`) | `ram_private_bytes` / `fits_ram_private` en `moev-core::placement` y `moev placement` (sin romper `ADR-029`, +test `coste_qwen4_t4_12gb_ram_cabe_en_ram_privada_con_mmap_ple`). Catálogo `qwen4-35b-a3b` / `Qwen/Qwen4-35B-A3B` en `ModelClass::from_name`, validación fail-closed en `GatewayConfig::validate()`, entrada honesta en `config/models.toml`, `GATEWAY_VERSION = "iter-97"`, test E2E `test_iter97_qwen4_35b_a3b_sirve_chat_completions_con_recibo`. Auto-`prerelease` en `.github/workflows/release.yml` y `README.md` a `iter-97` (sin cortar tag). | `evidence/iter97a-placement-gateway-fix.log`; CI `51873807432` **6/6 `success`** sin flakes (Miri 15m26s, gates 12m5s, aarch64 QEMU 10m54s, Windows MSVC 4m27s, consensus 1m21s, cargo-audit 20s). |
| `iter-97b` (`feat/iter97b-colab-t4-b2-b3-evidence`) | Sesión corta Google Colab Pro **`Tesla T4`** (`592 s` / **`9m 52s`**, runtime desconectado y eliminado en `final_step_135.png`, repo `349c8b5`). `BLOQUE 0` OK (`37 s`). `BLOQUE 2`: 3 GGUF verificados por SHA-256 (`olmoe` `8c310f14...`, `qwen2.5` `9ee36184...`, `Ternary-Bonsai-2-9B-Q2_0` `1f884aa5...`), **`cmake` falló con `RC=2`** por `librdmacm` faltante con `-DGGML_RPC=ON` → `t4-pair` y `B-4` saltados. `BLOQUE 3`: `moev-gateway` compilado (`3m 17s`), `/health` HTTP `200` (`version: "iter-97"`, `session_log_tamper_proof: true`), smoke `/v1/chat/completions` + `iters 1..30` HTTP `502` por `llama-server /apply-template: status code 503` durante carga inicial; **`iter 31` (`elapsed_s=133.29`) HTTP `200`**, `latency_ms=73109.07`, `receipt_id="rcpt-e4851be6cb94f1e7"`, `receipt_sig_verified=true` (`ed25519`), `saldo_milli=9999996`, RSS `6.6 MB`. | `evidence/iter97b-colab-t4-b2-b3.log` (`652b3cf6b27ac010346865df9963ef19322d2fa9ec65bbec6b30b0164ce94295`, pin `pins/ITER97B_COLAB_T4_B2_B3_PROOF.sha256`); `docs/AUDIT_ITER97.md`. |

**Veredicto honesto (`iter-97`):** **NO-GO todavía para `v0.1.0-alpha`** (no se cortó tag). Siguen abiertos `t4-pair` (`iter-58c`) y `B-4` (`-DGGML_RPC=OFF` elimina el fallo `rdmacm`), repetir `soak_cluster.py` esperando `/health` HTTP `200` de `llama-server`, `soak_24h.sh` en ≥2 máquinas físicas, `Qwen4` parte 2/2 en `D:\Models`, auditoría externa, `self_certifying_node_ids`, HSM y TEE.
