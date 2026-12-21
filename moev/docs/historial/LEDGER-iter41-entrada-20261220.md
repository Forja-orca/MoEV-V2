## Iteración 41 — 2026-12-20 (el FEATURE iter-39 perdido se REGENERA desde su spec: B8+B13+desktop vuelven al árbol)

Contexto: el operador guardó a salvo el zip integral de iter-40 y pidió
continuar. La distancia abierta era el FEATURE de iter-39 declarado
PERDIDO en FASE 0 (gateway B8/B13, crate moev-desktop F2, MEMORIA v4,
6 de los 7 logs iter37-b*) — sin espejo, «no recuperables». La
Especificación completa de esos bloques SOBREVIVE en el prompt ITER-37
conservado en `upload/` del sandbox (FASE 3 bloques B8-B12, FASE 5
bloque B13): la reconstrucción parte de la spec original, no de una
invención. Esta iteración ejecuta esa regeneración y la verificación
completa del árbol resultante.

- **FASE 0 — procedencia de la spec (A9)**: los bloques B8, B9, B10,
  B11, B12 y B13 se leyeron del prompt ITER-37 (`upload/`), incluyendo
  sus tests requeridos (`gateway_quota_persiste_tras_reinicio`,
  `gateway_quota_session_log_corrupto_se_rechaza`,
  `chat_stream_devuelve_sse_valido`, `chat_stream_cierra_con_done`,
  `chat_stream_sin_backend_devuelve_503`, los 4 ViewModels B10, los 2
  de modal B11 y los 2 de banner B12). NADA se inventa: lo que la spec
  pedía y este árbol implementa se lista arriba; las decisiones de
  implementación que la spec dejaba abiertas se documentan abajo.
- **FASE 1 — B8, cuota persistente sobre el ledger REAL**:
  `bridge::SessionLogQuota` sobre `moev_core::storage::SessionLog`
  (append-only, CRC32). Registros de cuota: `kind=1` (aporte) y
  `kind=2` (consumo) con payload JSON `{"tokens":T,"milli":M}`;
  reconstrucción al arrancar = Σkind1 − Σkind2 (otras kinds se
  ignoran: el ledger es compartido). Un ledger corrupto RECHAZA el
  arranque con `GatewayError::Storage("crc inválido")` (mapeo fiel de
  `CoreError::Storage`, fail-closed). El cargo es FALLABLE
  (`consume_tokens -> Result`): si el append falla, el consumo no
  acontece — sin saldo fantasma. Trait `QuotaReader` += `consume_tokens`,
  `is_persistent`, `flush_ledger` (hook de cierre F2); trait
  `QuotaWriter` con `record_aporte` (para receipts F3). Config: `[quota]
  mode = "session-log" | "volatile"` (default session-log, producción) +
  `path`; `VolatileQuota` queda para tests. Un reinicio NUNCA re-aporta:
  el aporte sale de los registros.
- **FASE 2 — B13, streaming SSE OpenAI**: `InferenceBackend::stream`
  devuelve deltas de TEXTO plano; el formato de cable lo construye la
  ruta en UN único sitio (`chat_stream_sse`): eventos
  `chat.completion.chunk` con `delta.content`, chunk final
  `finish_reason=stop`, cierre `data: [DONE]`. Backend llama-server:
  proxy del SSE upstream (`/completion` con `stream: true`, parse
  línea a línea, cierre por `stop`/`[DONE]` upstream). Cargo de cuota
  POR CHUNK (estimación ~4 B/token DOCUMENTADA como estimación; los
  tokens REALES por petición llegan con receipts F3). Bomba
  hilo→mpsc→`ReceiverStream` (hilo dedicado; el iterador síncrono del
  backend no bloquea el runtime tokio). Sin backend → 503
  fail-closed. El test `chat_stream_501` (contrato viejo) se RETIRA:
  lo sustituyen los 3 tests B13 de la spec.
- **FASE 3 — F2 desktop (crate `crates/moev-desktop`)**: eframe/egui
  0.29, gateway EMBEBIDO en el mismo proceso (task tokio + UI en el
  hilo principal; al cerrar la app muere el gateway). 4 pantallas
  (Dashboard, Cuota, Conexiones, Seguridad) con ViewModels PUROS
  (`viewmodel.rs`): la UI solo renderiza. Modal de key de una sola vez
  (`key_modal.rs`, B11): checkbox obligatorio «He guardado la key»,
  contador de cierres sin guardar, ROTACIÓN automática al tercero
  (test: la anterior queda invalidada). Banner de cuota volátil (B12):
  aparece SOLO si `is_persistent() == false` — con B8 en session-log no
  hay banner. Cuota session-log con hook `flush_ledger` en
  `on_exit` (el append ya hace sync_all por registro). Lints:
  `unsafe_code = forbid`. Render NO verificado (sin display en sandbox):
  la lógica ViewModel/modal/banner está 8/8 testeada sin display; la
  verificación visual manual sigue pendiente, COMO YA DECLARABA MEMORIA §6.
- **FASE 4 — verificación (medida en este sandbox, no heredada)**:
  - `cargo fmt --all --check` workspace: EXIT 0.
  - `cargo clippy -p moev-gateway -p moev-desktop --all-targets
    -- -D warnings`: EXIT 0.
  - `cargo test --locked -p moev-gateway`: **25 passed, 0 failed**
    (20 F0+F1 sin el 501 retirado + 2 B8 + 3 B13) — 3 corridas
    consecutivas en verde durante el desarrollo.
  - `cargo test --locked -p moev-desktop`: **8 passed, 0 failed**
    (4 ViewModels + 2 banner + 2 modal).
  - Workspace COMPLETO en ci-debug (2 vCPU): `cargo build --locked
    --workspace --profile ci-debug` EXIT 0 (7m51s) y
    `cargo test --locked --workspace --profile ci-debug` EXIT 0 →
    **64 suites · 228 PASSED · 0 FAILED · 2 ignored** (los ignorados
    exigen modelo GGUF/display en runtime). Composición honesta del
    salto 216 → 228: +2 B8, +3 B13, +8 desktop, −1 (`chat_stream_501`,
    contrato viejo sustituido por los 3 tests B13).
  - Evidencia: `evidence/iter41-b8-b13-gateway.log` (gates fmt + clippy
    + gateway 25/25 + desktop 8/8, ambos `--locked`) y
    `evidence/iter41-workspace-completo.log` (workspace entero).
- **Decisiones de implementación que la spec dejaba abiertas**:
  - Payload de los registros de cuota: JSON self-describing (serde_json,
    ya dependencia) en vez de binario custom — legible por auditoría,
    coste de bytes mayor asumido.
  - Cargo por chunk en streaming: estimación ~4 B/token (los deltas de
    llama-server no traen `tokens_predicted` por chunk); el ajuste fino
    contra tokens reales llega con receipts F3.
  - Desktop data-dir: `./moev-desktop-data` (relativo al cwd) — el
    instalador F5/F6 lo moverá al data-dir de plataforma.
  - `eframe::glow` (default features 0.29): sin wgpu — backend GL.
- **Lo pendiente declarado (no se afirma)**:
  - Render de las 4 pantallas con display real (X11/Wayland) — exige
    entorno gráfico; la lógica está testeada, el dibujo no.
  - B14 (receipts reales en `/message`, exige comité con modelo),
    B-9 (red multi-nodo real), Miri (nightly), fusión del LEDGER
    monolítico (canal de contenido ~30 KB, receta MEMORIA §4).
  - Push: los commits de esta iteración van a la MISMA rama
    `iter40-aplicacion-diff` (la fusión a `main` vía PR exige canal con
    credenciales, igual que el push de iter-40e).
- **Veredicto**: FEATURE_REGENERADO_EN_ARBOLO — la distancia entre el
  LEDGER histórico (225 del árbol perdido) y el árbol público se cierra
  por REGENERACIÓN verificable desde la spec, no por resta de claims:
  cada bloque perdido vuelve con su spec y sus tests.
