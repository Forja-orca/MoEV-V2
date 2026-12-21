## Iteración 39 — ITER-37 del prompt de integración: cierre P0/P1, gateway↔ledger, desktop F2, streaming SSE (2026-12-19)

Objetivo: el prompt autocontenido "ITER-37 · Integración del motor" (auditoría
externa: P0-1..P0-5, P1-1..P1-3, desktop F2, docs/CI). El número canónico del
LEDGER es **iter-39** porque iter-37/38 ya registran la fusión de las dos
líneas temporales de este mismo día (crate gateway + LEDGER fusionado).

- **FASE 0 (entrada)**: sello — el MANIFEST plano (533 entradas) no está en
  disco ni como fichero remoto (queda el acta SUBIDA-2026-12-17.md); barrido
  equivalente local↔remoto byte a byte sobre el clone del HEAD 49544a8d…
  (sync del operador + commits iter-37/38 verificados): 538 OK / 14 DIVERGE /
  56 FALTA_LOCAL → restauración de los 70 desde el remoto (canónico, gates
  verdes del operador) → **608/608 byte-exactos, 0 divergencias**. Los 59
  solo-locales preservados (historial renombrado a docs/historial/, espejos
  .gz.b64, sidecars, evidencia iter-35/38). Hallazgo de canal: el renderizado
  de salida del entorno suprime la secuencia `[m` (`#[must_use]` se veía
  `#ust_use]`) — verificado con Python byte a byte + cargo check EXIT 0 +
  rustc parse: árbol ÍNTEGRO, mismo patrón documentado en iter-31
  (`branches: ain]`).
  → evidence/iter37-b0.1-sello.log
- **B0.2 baseline de entrada**: toolchain reconstruida desde la caché
  persistente (.toolchain: rustup 1.100.1 624 MB + registry 89 MB; las 255
  entradas src/ del registry estaban vaciadas por el reciclaje — regeneradas
  desde los .crate cacheados; índice crates.io regenerado). `cargo test
  --locked --workspace --release --no-fail-fast`: **209 passed, 0 failed,
  61 suites, EXIT 0**. → evidence/iter37-b0.2-baseline.log
- **B0.3 inventario**: presentes tras la restauración los 4 de comunidad
  (LICENSE/CONTRIBUTING/SECURITY/CODE_OF_CONDUCT en moev/) + ci.yml +
  DESKTOP_APP.md; faltan moev-desktop, docs/ADR-020, docs/AUDIT_FIXES.
  → evidence/iter37-b0.3-inventario.log
- **FASE 1 — P0/P1 cerrados** (orden del prompt, cada fix con su test
  adversarial negativo):
  - **P0-1** `on_proposal`: rechaza forks a la altura del high_qc. DESVIACIÓN
    DOCUMENTADA del diff literal de la auditoría: el `>=` literal también
    rechazaba el avance honesto más allá del high_qc (iss5_block_sync paso
    [5] FALLABA — liveness rota); predicado aplicado
    `parent.height <= qc.height && block.parent != qc.block` — el mismo
    ataque del informe queda rechazado (test adversarial PASA) y iss5 PASA.
    Justificación de seguridad: un bloque a h+1 con padre-fork no puede
    entrar en una réplica honesta (vía on_proposal el fork a h se rechaza;
    vía insert_block_from_peer exige QC encadenado y un fork no puede tener
    QC — asunción 3 del ADR-020). → evidence/iter37-b7-adversarial.log
  - **P0-2** one-chain documentado: 4 comentarios corregidos (0 menciones
    "dos-cadenas" en el crate) + `docs/ADR-020-commit-rule.md` (Aceptado,
    3 asunciones, two-chain como trabajo futuro).
    → evidence/iter37-b2-p0.2-adr020.log (sha ADR b6b7cc46…)
  - **P0-3** `ErasureCode::new`: bounds `k ≤ 128`, `r ≤ k` (MDS de Cauchy).
  - **P0-4** ya en iter-35 (frontera `μ_B ≥ λ`); aquí su puerta adversarial.
  - **P0-5** `MbbHandoff::new`: `debug_assert!` → `assert!` (barrera en
    release).
  - **P1-1** tests Sybil DHT con el node_id REAL insertado (el recálculo del
    hash simple contaba en bucket ajeno): properties.rs + pentest_sybil.rs.
  - **P1-2** `verify.rs` documentado como limitación (ver abajo).
  - **P1-3** `on_vote`: `voted: BTreeMap<u64, BTreeSet<NodeId>>` persistente
    (registro antes del bucket; el check del bucket queda como segunda
    barrera).
- **FASE 2 — gate adversarial permanente**: `crates/moev-consensus/tests/
  adversarial_negative.rs` (4 tests) + `crates/moev-core/tests/
  rotation_adversarial.rs` (3 tests), `#![forbid(unsafe_code)]`. **7/7 PASA
  con los fixes** y **5/5 casos "revertir fix → el test falla" demostrados**
  (P0-1, P0-3 ×2, P0-4, P0-5, P1-3) — vía Edit del entorno, NO escrituras
  python (las escrituras python vía FUSE no actualizan mtime de forma fiable
  y cargo puede reusar binario cacheado; la primera demo P0-1 dio falso
  "PASA" por caché y se repitió correctamente).
  → evidence/iter37-b7-adversarial.log · guion scripts/iter37-revert-demos.sh
- **FASE 3 — gateway↔ledger (B8)**: `SessionLogQuota` sobre el SessionLog de
  moev-core ([len][crc32][kind|payload], append+sync_all atómico); saldo
  reconstruido desde los registros al arrancar; ledger alterado RECHAZA el
  arranque (Storage, crc). Config `[quota] mode = "session-log"|"volatile"`
  (default TOML session-log; volatile en tests) + `log_path`. Consumo
  fail-closed: el cargo no persistido no se aplica en memoria. Trait
  `QuotaReader::is_persistent()` (la UI lo usa para el banner).
  Tests: `gateway_quota_persiste_tras_reinicio`,
  `gateway_quota_session_log_corrupto_se_rechaza`.
  → (capturado en la suite: 24/24 gateway tras B8+B13)
- **FASE 4 — desktop F2 (B9-B12)**: crate `crates/moev-desktop` (eframe/egui
  0.29, lib+bin, `unsafe_code=forbid`), gateway EMBEBIDO (un proceso; al
  cerrar la app muere el gateway), 4 pantallas como ViewModels puros
  (Dashboard/Cuota/Conexiones/Seguridad), tema oscuro, sin emojis. B11 modal
  de key de una sola vez (visible hasta marcar guardada; tercer cierre sin
  guardar → rotación). B12 banner de cuota volátil SOLO en modo volatile.
  **6/6 tests de ViewModel**. El árbol eframe (~250 crates) compila completo
  en el sandbox; el RENDER exige display X11/Wayland en runtime (la revisión
  manual de pantallas es tarea del operador con display).
  → evidence/iter37-b9-desktop-skeleton.log · evidence/iter37-b9-desktop-build.log
- **FASE 5 — streaming SSE (B13)**: `InferenceBackend::stream()` con deltas
  LAZY; DisabledBackend → 503; LlamaServerBackend → SSE del upstream
  (`data: {…}` / `[DONE]`); ruta `/v1/chat/completions` con stream:true →
  `text/event-stream` formato OpenAI, cierre `data: [DONE]\n\n`, error del
  upstream corta SIN [DONE]. Guard de cuota con la ESTIMACIÓN (max_tokens)
  cargada antes de abrir el stream (documentado; el ajuste fino por tokens
  reales llega con el binding de receipts F3). DESKTOP_APP.md §2 actualizado.
  → evidence/iter37-b13-streaming.log
- **FASE 5 — B14 receipts reales en /message: POSPUESTO con nota explícita**
  (permitido por los criterios de aceptación): un receipt REAL exige el
  runtime del comité con modelo (`LocalCommittee` firma receipts que
  comprometen activaciones del forward, no texto) — el gateway sin modelo no
  puede emitirlos sin fabricar la semántica (R8). `receipt_id` sigue `null`;
  el binding F3 lo implementa cuando el gateway corra contra el motor real.
- **FASE 6 — docs**: `docs/AUDIT_FIXES.md` (tabla P0-1..P1-3 con fix+test+
  evidencia + nota P0-1) · README raíz iter-39: PENDIENTE (staged, sesión
  siguiente) · ADR-020 (B2). LICENSE/CONTRIBUTING/SECURITY/CODE_OF_CONDUCT ya existían en
  el árbol del operador (verificados en B0.3).
- **FASE 7 — verificación final (B18)**: `cargo fmt --all -- --check` limpio;
  `cargo clippy --workspace --all-targets --locked --release` EXIT 0 (los
  lints preexistentes de moev-core/rotation ya los saldó la pasada del
  operador, 2026-12-18); `cargo test --locked --workspace --release
  --no-fail-fast`: **67 suites, 225 passed, 0 failed, WORKSPACE_EXIT=0**
  (209 de entrada + 2 B8 + 1 neto B13 + 7 adversariales + 6 desktop).
  → evidence/iter37-b18-final.log (sha 30b88e09…)
- **Afirmaciones verificadas**: ver tabla de arriba con sus logs; adicional:
  el crate moev-gateway sigue fail-closed (24/24 tras B8+B13) y moev-core sigue
  82/82 SIN cambios de comportamiento salvo los 3 fixes (P0-3/P0-5 +
  comentarios) — su suite completa (incl. iter33_dolores_cierre con la ley
  D1b y rotation_iss8b_mbb) sigue en verde.
- **Lo no verificado (no se afirma)**:
  - Render de las 4 pantallas egui: sin display en el sandbox (lógica
    verificada por ViewModel; revisión manual del operador pendiente).
  - B14 receipts reales: pospuesto (motivo arriba; `receipt_id` sigue null).
  - SSE contra llama-server REAL: verificado contra backend falso (el proxy
    LlamaServerBackend::stream consume el formato real documentado de
    llama.cpp; prueba E2E con llama-server viva queda para la máquina del
    operador, B-4 hardware).
  - P1-2: `verify.rs` implementa la semántica de SESIÓN ESPECULATIVA local
    (TinyModel + comité local de fixtures); NO es el path de consenso
    distribuido — los receipts que emite no son los del comité de producción.
    Limitación documentada aquí; F3 usará `moev_core::committee`.
  - miri (gate 5 de gates.sh): nightly ausente en el entorno reconstruido
    (solo toolchain 1.100.1 en caché) — gate declarado no ejecutado en esta
    iteración; sin afirmación de Miri.
- **Anclas de commits**: se registran al push (misma sesión; ver MEMORIA).

---

### Estado del push de iter-39 (2026-12-19, misma sesión)

Canal: API GitHub vía plugin (`push_files`), round-trip byte-exacto por raw.githubusercontent (protocolo iter-35/37; repo con objetos git SHA-256).

- **SUBIDO en esta sesión**:
  1. `review/iter39-safety-fixes.diff.gz.b64` — diff unificado de los 9 ficheros de SEGURIDAD (consenso lib.rs + adversarial_negative.rs, core erasure.rs + mbb.rs + rotation_adversarial.rs, dht properties.rs + pentest_sybil.rs, docs ADR-020 + AUDIT_FIXES) contra el HEAD base 49544a8d…; reconstrucción `base64 -d < f.gz.b64 | gunzip > f.diff`; aplicación `patch -p1 < f.diff` desde `moev/`. sha256 del .diff plano: d14ed555b81bcbb786a8… (completo en el staging local).
  2. `docs/historial/LEDGER-iter39-entrada-20261219.md` — ESTE fichero (la entrada iter-39 canónica; el moev/LEDGER.md remoto NO se toca esta sesión: su fusión con esta cola va con el push completo, receta MEMORIA §4).
- **STAGED EN EL SANDBOX (push pendiente, sesión siguiente)**: los ficheros de FEATURE — gateway (config/bridge/routes/backend/error/lib/Cargo.toml/tests: B8 cuota persistente + B13 SSE), crate completo crates/moev-desktop/ (B9-B12), Cargo.lock regenerado (+eframe tree y tokio-stream; regenerable con cargo test sin --locked), 7 logs de evidencia iter37-* (evidence/ local, shas en LEDGER), MEMORIA v4, README raíz iter-39 + CONTRIBUTING/SECURITY/CoC de raíz. Árbol local verificado: clippy EXIT 0, suite completa 225/225 passed (evidence/iter37-b18-final.log, sha 30b88e09…). Diffs completos: /tmp/iter39-final2.diff (102 KB) y árbol local /home/z/my-project/download/moev/.
