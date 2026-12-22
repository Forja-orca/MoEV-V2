//! Rutas del gateway: `/health` (sin auth), `/v1/models`,
//! `/v1/chat/completions` y `/message` (auth Bearer + rate limit + cuota).
//!
//! Toda la lógica de guardia pasa por [`authorize`]: extracción Bearer →
//! verificación en tiempo constante → rate limit por key. Los errores
//! (`GatewayError`) se mapean a errores OpenAI en `error.rs`.

use crate::auth::{self, AuthService, KeyId, KeyStore, OsKeychainStore, VolatileKeyStore};
use crate::backend::{ChatMessage, ChatRequest, InferenceBackend, LlamaServerBackend, StreamChunk};
use crate::bridge::{QuotaReader, SessionLogQuota, VolatileQuota};
use crate::config::{GatewayConfig, ModelClass, QuotaMode};
use crate::error::GatewayError;
use crate::ratelimit::RateLimiter;
use crate::receipts::ReceiptSigner;
use crate::GATEWAY_VERSION;
use axum::extract::rejection::JsonRejection;
use axum::extract::{DefaultBodyLimit, FromRequest, Path, Request, State};
use axum::http::{header::AUTHORIZATION, HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

/// Secuencia monotónica para garantizar ids SSE únicos en el mismo segundo.
fn next_stream_seq() -> u64 {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    SEQ.fetch_add(1, Ordering::Relaxed)
}

/// Guarda RAII que libera el hold de cuota si el hilo SSE aborta (p. ej.
/// panic) antes de invocar [`liquidar_stream`].
struct HoldGuard {
    quota: Arc<dyn QuotaReader>,
    held_milli: u64,
    active: bool,
}

impl HoldGuard {
    const fn disarm(&mut self) {
        self.active = false;
    }
}

impl Drop for HoldGuard {
    fn drop(&mut self) {
        if self.active {
            self.quota.release(self.held_milli);
        }
    }
}

/// Tope global del cuerpo HTTP antes de deserializar JSON (2 MiB).
///
/// Basado en RFC 9110 §15.5.14 y OWASP API4:2023: cubre un prompt de 1 MiB con
/// escape JSON y evita DoS por memoria en cualquier endpoint (iter-52, F-51-07).
pub const MAX_HTTP_BODY_BYTES: usize = 2 * 1024 * 1024;

/// Extractor JSON compatible con OpenAI (iter-52, F-51-07): convierte
/// cualquier `JsonRejection` de Axum (cuerpo > 2 MiB → 413, Content-Type
/// ausente → 415, JSON malformado/campos faltantes → 400/422) en un sobre
/// JSON `{"error": {"message", "type", "code"}}` en lugar de texto plano.
struct OpenAiJson<T>(T);

impl<S, T> FromRequest<S> for OpenAiJson<T>
where
    Json<T>: FromRequest<S, Rejection = JsonRejection>,
    S: Send + Sync,
{
    type Rejection = Response;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match Json::<T>::from_request(req, state).await {
            Ok(Json(value)) => Ok(Self(value)),
            Err(rejection) => {
                let status = rejection.status();
                let (code, etype) = match status {
                    StatusCode::PAYLOAD_TOO_LARGE => ("payload_too_large", "invalid_request_error"),
                    StatusCode::UNSUPPORTED_MEDIA_TYPE => {
                        ("unsupported_media_type", "invalid_request_error")
                    }
                    _ => ("invalid_request", "invalid_request_error"),
                };
                let raw_msg = rejection.body_text();
                let msg: String = raw_msg.chars().take(256).collect();
                let body = json!({"error": {"message": msg, "type": etype, "code": code}});
                Err((status, Json(body)).into_response())
            }
        }
    }
}

/// Tope de streams SSE concurrentes (hilos OS): al saturar se responde 503
/// `server_overloaded` en vez de agotar hilos (iter-49).
pub const MAX_CONCURRENT_STREAMS: usize = 64;

fn stream_semaphore() -> Arc<tokio::sync::Semaphore> {
    static SEM: OnceLock<Arc<tokio::sync::Semaphore>> = OnceLock::new();
    Arc::clone(SEM.get_or_init(|| Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_STREAMS))))
}

/// Estado compartido de las rutas (F2 `moev-desktop` lo construye igual).
pub struct AppState {
    pub auth: Arc<AuthService>,
    pub config: Arc<GatewayConfig>,
    pub quota: Arc<dyn QuotaReader>,
    pub backend: Arc<dyn InferenceBackend>,
    pub limiter: Arc<RateLimiter>,
    pub receipts: Arc<ReceiptSigner>,
}

impl AppState {
    /// Construye el estado desde la config: keychain del SO por defecto,
    /// volátil SOLO con `volatile_keys = true`; backend llama-server si hay
    /// `backend_url`, si no `DisabledBackend` (503 fail-closed).
    ///
    /// # Errors
    /// Config inválida o fallo del almacén al cargar digestos.
    pub fn from_config(cfg: &GatewayConfig) -> Result<Self, GatewayError> {
        let store: Arc<dyn KeyStore> = if cfg.volatile_keys {
            Arc::new(VolatileKeyStore::default())
        } else {
            #[cfg(feature = "os-keychain")]
            {
                Arc::new(OsKeychainStore::new(&cfg.key_service))
            }
            #[cfg(not(feature = "os-keychain"))]
            {
                return Err(GatewayError::Config(
                    "volatile_keys = false pero la feature os-keychain está desactivada en esta \
                     compilación"
                        .into(),
                ));
            }
        };
        let auth = Arc::new(AuthService::new(store)?);
        // Cuota (B8): session-log = saldo persistente sobre el ledger de
        // sesión (un ledger corrupto RECHAZA el arranque — fail-closed);
        // volatile = saldo en memoria (tests/sandbox).
        let quota: Arc<dyn QuotaReader> = match cfg.quota_mode {
            QuotaMode::Volatile => Arc::new(VolatileQuota::new(cfg.quota_initial_milli)),
            QuotaMode::SessionLog => Arc::new(SessionLogQuota::open(
                &cfg.quota_log_path,
                cfg.quota_initial_milli,
            )?),
        };
        let backend: Arc<dyn InferenceBackend> = match &cfg.backend_url {
            Some(url) => Arc::new(
                LlamaServerBackend::new(url, cfg.chat_template)
                    .with_output(cfg.chat_output)
                    .with_reasoning_effort(cfg.reasoning_effort.clone())
                    .with_enable_thinking(cfg.enable_thinking)
                    .with_timeout_secs(cfg.backend_timeout_secs),
            ),
            None => Arc::new(crate::backend::DisabledBackend),
        };
        // Clave de receipts: persistente si hay ruta configurada (los receipts
        // siguen verificando tras reiniciar); si no, efímera (dev/tests).
        let receipts = match &cfg.receipt_key_path {
            Some(path) => ReceiptSigner::load_or_create_file(path).map_err(GatewayError::Config)?,
            None => ReceiptSigner::generate(),
        };
        Ok(Self {
            auth,
            config: Arc::new(cfg.clone()),
            quota,
            backend,
            limiter: Arc::new(RateLimiter::new(cfg.rate_limit_per_min)),
            receipts: Arc::new(receipts),
        })
    }
}

/// Router completo (sin bind: `run`/`moev-desktop` deciden el transporte).
pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/v1/models", get(models))
        .route("/v1/receipts/{id}", get(get_receipt))
        .route("/v1/chat/completions", post(chat_completions))
        .route("/message", post(message))
        .layer(DefaultBodyLimit::max(MAX_HTTP_BODY_BYTES))
        .layer(axum::middleware::from_fn(crate::audit::audit_mw))
        // CORS CERRADO por diseño (revisión P7, 2026-12-17): `CorsLayer::new()`
        // no emite NINGUNA cabecera Access-Control-Allow-Origin → la política
        // de mismo origen de los navegadores bloquea todo acceso cross-origin.
        // Los clientes reales (curl, harnesses, egui) no usan CORS. Si una
        // futura UI web lo necesitara, se abre EXPLÍCITAMENTE aquí — nunca
        // por defecto.
        .layer(tower_http::cors::CorsLayer::new())
        .with_state(Arc::new(state))
}

/// Guardia común: Bearer → tiempo constante → rate limit por key.
fn authorize(state: &AppState, headers: &HeaderMap) -> Result<KeyId, GatewayError> {
    let hv = headers
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .ok_or(GatewayError::Auth)?;
    let raw = auth::strip_bearer(hv)?;
    let id = state.auth.verify(raw)?;
    if let Some(ra) = state.limiter.check(&id) {
        return Err(GatewayError::RateLimited {
            retry_after_secs: ra,
        });
    }
    Ok(id)
}

/// `GET /health` — SIN auth (transparencia del nodo; sin secretos).
async fn health(State(st): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({
        "status": "ok",
        "version": GATEWAY_VERSION,
        "models": st.config.models,
        "volatile_keys": st.config.volatile_keys,
        "quota_mode": st.config.quota_mode.as_str(),
        "chat_template": st.config.chat_template.as_str(),
        "chat_output": st.config.chat_output.as_str(),
        "reasoning_effort": st.config.reasoning_effort,
        "enable_thinking": st.config.enable_thinking,
        "bind": st.config.bind.to_string(),
        "port": st.config.port,
        "receipt_pubkey": st.receipts.pubkey_hex(),
        "receipt_key_persistent": st.config.receipt_key_path.is_some(),
        "max_concurrent_streams": MAX_CONCURRENT_STREAMS,
    }))
}

/// Cobro mínimo de 1 mCU por generación no vacía (`iter-54a`): evita el abuso
/// de inferencia gratuita en `M8B` (`1–2` tokens * 400 / 1000 == `0 mCU`) con
/// `saldo_milli == 0`, manteniendo intacta la aritmética entera de
/// `moev_core::credit::cu_consumido_milli` para valores >= 1 mCU.
fn billable_milli(tokens: u64, class: ModelClass) -> u64 {
    let raw = crate::bridge::cu_consumido_milli_de(tokens, class);
    if tokens > 0 {
        raw.max(1)
    } else {
        0
    }
}

/// Rechaza IDs que no siguen el formato `rcpt-<hex minúsculo>` antes de
/// escanear el ledger en disco (`iter-54a`).
fn is_valid_receipt_id(id: &str) -> bool {
    let Some(rest) = id.strip_prefix("rcpt-") else {
        return false;
    };
    (8..=59).contains(&rest.len())
        && rest
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// `GET /v1/receipts/{id}` — auth + rate limit; devuelve el receipt firmado.
async fn get_receipt(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, GatewayError> {
    authorize(&st, &headers)?;
    if !is_valid_receipt_id(&id) {
        return Err(GatewayError::NotFound(format!("receipt {id}")));
    }
    let rcpt = match st.receipts.get(&id) {
        Some(r) => r,
        // Receipts de un proceso anterior: caen fuera del índice en memoria
        // (tope 4096) pero siguen en el ledger `kind = 0`.
        None => st
            .quota
            .find_receipt_json(&id)
            .and_then(|bytes| serde_json::from_slice::<crate::receipts::SignedReceipt>(&bytes).ok())
            .filter(crate::receipts::SignedReceipt::verify)
            .ok_or_else(|| GatewayError::NotFound(format!("receipt {id}")))?,
    };
    Ok(Json(serde_json::to_value(rcpt).unwrap_or(Value::Null)))
}

/// `GET /v1/models` — auth + rate limit.
async fn models(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, GatewayError> {
    authorize(&st, &headers)?;
    let data: Vec<Value> = st
        .config
        .models
        .iter()
        .map(|m| json!({"id": m, "object": "model", "owned_by": "moev"}))
        .collect();
    Ok(Json(json!({"object": "list", "data": data})))
}

/// Validación de entrada (iter-49): límites explícitos para no pasar
/// valores absurdos al backend ni gastar cuota con peticiones inválidas.
fn validar_peticion(req: &ChatRequest, cap: u32) -> Result<(), GatewayError> {
    if cap == 0 {
        return Err(GatewayError::Config("max_tokens_cap debe ser > 0".into()));
    }
    if req.messages.is_empty() {
        return Err(GatewayError::InvalidRequest(
            "messages no puede estar vacío".into(),
        ));
    }
    let mut total = 0usize;
    for m in &req.messages {
        if m.role.trim().is_empty() {
            return Err(GatewayError::InvalidRequest("rol de mensaje vacío".into()));
        }
        total = total.saturating_add(m.content.len());
    }
    if total > 1_048_576 {
        return Err(GatewayError::InvalidRequest(
            "contenido de messages excede 1 MiB".into(),
        ));
    }
    if req.max_tokens == Some(0) {
        return Err(GatewayError::InvalidRequest(
            "max_tokens debe ser >= 1".into(),
        ));
    }
    if let Some(t) = req.temperature {
        if !t.is_finite() || !(0.0..=2.0).contains(&t) {
            return Err(GatewayError::InvalidRequest(
                "temperature fuera de rango [0, 2]".into(),
            ));
        }
    }
    if let Some(stop) = &req.stop {
        if stop.len() > 4 {
            return Err(GatewayError::InvalidRequest(
                "stop admite como máximo 4 secuencias".into(),
            ));
        }
        if stop.iter().any(|s| s.is_empty() || s.len() > 256) {
            return Err(GatewayError::InvalidRequest(
                "cada secuencia de stop debe medir 1..=256 bytes".into(),
            ));
        }
    }
    Ok(())
}

async fn chat_completions(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    OpenAiJson(req): OpenAiJson<ChatRequest>,
) -> Result<Response, GatewayError> {
    let kid = authorize(&st, &headers)?;
    let cap = st.config.max_tokens_cap;
    validar_peticion(&req, cap)?;
    let class = ModelClass::from_name(&req.model)
        .filter(|_| st.config.models.contains(&req.model))
        .ok_or_else(|| GatewayError::ModelNotFound(req.model.clone()))?;
    let n_solicitado = req.max_tokens.unwrap_or(256).min(cap);
    // Guard pre-petición ATÓMICO: reserva (hold) de la ESTIMACIÓN máxima
    // (max_tokens) bajo el mutex de cuota. Dos peticiones concurrentes ya no
    // pueden superar el saldo con la misma foto del snapshot.
    let estimado = billable_milli(u64::from(n_solicitado), class);
    st.quota.reserve(estimado)?;
    if req.stream == Some(true) {
        return chat_stream_sse(&st, &kid, &req, class, cap, estimado);
    }
    let out = match st.backend.complete(&req, cap) {
        Ok(out) => out,
        Err(e) => {
            st.quota.release(estimado);
            return Err(e);
        }
    };
    // Cargo con los tokens REALES del backend (mínimo 1 mCU si generó >= 1) y
    // liquidación del hold en una sola operación.
    let real = billable_milli(out.tokens_generated, class);
    let after = st.quota.settle(estimado, out.tokens_generated, real)?;
    let prompt_tokens: u64 = out.prompt_tokens.unwrap_or_else(|| {
        req.messages
            .iter()
            .map(|m| crate::backend::estimacion_tokens(&m.content))
            .sum()
    });
    let prompt_joined = join_prompt_messages(&req.messages);
    let receipt = st.receipts.issue(
        &req.model,
        &prompt_joined,
        std::slice::from_ref(&out.text),
        out.tokens_generated,
        real,
        unix_now(),
    );
    if let Ok(bytes) = serde_json::to_vec(&receipt) {
        if let Err(e) = st.quota.record_receipt_json(&bytes) {
            eprintln!(
                "AVISO receipt {} no persistido en el ledger: {e}",
                receipt.receipt_id
            );
        }
    }
    let _ = kid;
    Ok(Json(json!({
        "id": format!("chatcmpl-{}", receipt.receipt_id),
        "object": "chat.completion",
        "created": unix_now(),
        "model": req.model,
        "receipt_id": receipt.receipt_id,
        "receipt": receipt,
        "choices": [{"index": 0, "message": {"role": "assistant", "content": out.text}, "finish_reason": "stop"}],
        "usage": {
            "prompt_tokens": prompt_tokens,
            "completion_tokens": out.tokens_generated,
            "total_tokens": prompt_tokens.saturating_add(out.tokens_generated),
            "cu_used_milli": real,
            "saldo_milli": after.saldo_milli,
        },
    }))
    .into_response())
}

/// Streaming SSE (B13 + iter-46): el backend entrega [`StreamChunk`]; aquí
/// se construye el formato de cable OpenAI (`data: {chunk}\n\n` …
/// `data: [DONE]\n\n`). La cuota se carga de forma acumulada (`bytes/4` por
/// progreso visible, evitando sobrecobrar chunks de 1 byte) y al recibir
/// `StreamChunk::Usage { tokens_generated }` se liquida la diferencia exacta
/// `real - ya_cargado` (cerrando el hueco de infra-facturación de Harmony
/// streaming cuando hay razonamiento oculto). Un hilo dedicado bombea el
/// iterador síncrono del backend al canal asíncrono; si el cliente desconecta,
/// el hilo termina al fallar `blocking_send`.
struct StreamFooter {
    id: String,
    model: String,
    prompt_joined: String,
    class: ModelClass,
    include_usage: bool,
    quota: Arc<dyn QuotaReader>,
    receipts: Arc<ReceiptSigner>,
}

impl StreamFooter {
    fn emit(
        &self,
        tx: &tokio::sync::mpsc::Sender<Result<Event, GatewayError>>,
        emitted_chunks: &[String],
        billed_tokens: u64,
        prompt_tokens: u64,
    ) {
        let billed_milli = billable_milli(billed_tokens, self.class);
        let receipt = self.receipts.issue(
            &self.model,
            &self.prompt_joined,
            emitted_chunks,
            billed_tokens,
            billed_milli,
            unix_now(),
        );
        if let Ok(bytes) = serde_json::to_vec(&receipt) {
            if let Err(e) = self.quota.record_receipt_json(&bytes) {
                eprintln!(
                    "AVISO receipt {} no persistido en el ledger: {e}",
                    receipt.receipt_id
                );
            }
        }
        let fin = json!({
            "id": self.id,
            "object": "chat.completion.chunk",
            "created": unix_now(),
            "model": self.model,
            "receipt_id": receipt.receipt_id,
            "receipt": receipt,
            "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}],
        });
        let s = serde_json::to_string(&fin).unwrap_or_default();
        let _ = tx.blocking_send(Ok(Event::default().data(s)));
        if self.include_usage {
            let saldo_milli = self.quota.snapshot().saldo_milli;
            let uev = json!({
                "id": self.id,
                "object": "chat.completion.chunk",
                "created": unix_now(),
                "model": self.model,
                "choices": [],
                "usage": {
                    "prompt_tokens": prompt_tokens,
                    "completion_tokens": billed_tokens,
                    "total_tokens": prompt_tokens.saturating_add(billed_tokens),
                    "cu_used_milli": billed_milli,
                    "saldo_milli": saldo_milli,
                },
            });
            let us = serde_json::to_string(&uev).unwrap_or_default();
            let _ = tx.blocking_send(Ok(Event::default().data(us)));
        }
        let _ = tx.blocking_send(Ok(Event::default().data("[DONE]")));
    }
}

/// Liquida el hold del stream UNA sola vez (bandera `settled`): el cliente
/// puede desconectarse o el backend fallar en cualquier punto y el hold no
/// debe quedar colgado ni cargarse dos veces.
fn liquidar_stream(
    quota: &Arc<dyn QuotaReader>,
    class: ModelClass,
    held_milli: u64,
    tokens: u64,
    settled: &mut bool,
    hold_guard: &mut HoldGuard,
) -> Result<(), GatewayError> {
    if *settled {
        return Ok(());
    }
    let milli = billable_milli(tokens, class);
    // Ambas implementaciones reales (`VolatileQuota`, `SessionLogQuota`)
    // liberan `held_milli` incluso si `append` falla en disco.
    hold_guard.disarm();
    quota.settle(held_milli, tokens, milli)?;
    *settled = true;
    Ok(())
}

/// iter-50: confiar en el conteo REAL positivo del backend (en iter-49
/// `a.max(est_tokens)` sobrecobró +37,5 % en OLMoE real: 44 vs 32 tok).
/// Solo se cae a la estimación 4 B/tok si falta `Usage` o reporta 0.
const fn billed_stream_tokens(actual: Option<u64>, est_tokens: u64) -> u64 {
    match actual {
        Some(a) if a > 0 => a,
        _ => est_tokens,
    }
}

fn pump_stream_events(
    deltas: Box<dyn Iterator<Item = Result<StreamChunk, GatewayError>> + Send>,
    tx: &tokio::sync::mpsc::Sender<Result<Event, GatewayError>>,
    footer: &StreamFooter,
    estimado: u64,
    est_prompt_tokens: u64,
) {
    let mut hold_guard = HoldGuard {
        quota: Arc::clone(&footer.quota),
        held_milli: estimado,
        active: true,
    };
    let mut visible_bytes = 0usize;
    let mut est_tokens = 0u64;
    let mut actual_usage_tokens: Option<u64> = None;
    let mut actual_prompt_tokens: Option<u64> = None;
    let mut emitted_chunks: Vec<String> = Vec::new();
    let mut settled = false;
    for chunk in deltas {
        match chunk {
            Ok(StreamChunk::Delta(text)) => {
                visible_bytes = visible_bytes.saturating_add(text.len());
                est_tokens = u64::try_from(visible_bytes.div_ceil(4)).unwrap_or(u64::MAX);
                emitted_chunks.push(text.clone());
                let ev = json!({
                    "id": footer.id,
                    "object": "chat.completion.chunk",
                    "created": unix_now(),
                    "model": footer.model,
                    "choices": [{"index": 0, "delta": {"content": text}, "finish_reason": null}],
                });
                let s = serde_json::to_string(&ev).unwrap_or_default();
                if tx.blocking_send(Ok(Event::default().data(s))).is_err() {
                    let _ = liquidar_stream(
                        &footer.quota,
                        footer.class,
                        estimado,
                        est_tokens,
                        &mut settled,
                        &mut hold_guard,
                    );
                    return;
                }
            }
            Ok(StreamChunk::Usage {
                tokens_generated,
                prompt_tokens,
            }) => {
                actual_usage_tokens = Some(tokens_generated);
                if prompt_tokens.is_some() {
                    actual_prompt_tokens = prompt_tokens;
                }
            }
            Err(e) => {
                let _ = liquidar_stream(
                    &footer.quota,
                    footer.class,
                    estimado,
                    billed_stream_tokens(actual_usage_tokens, est_tokens),
                    &mut settled,
                    &mut hold_guard,
                );
                let _ = tx.blocking_send(Err(e));
                return;
            }
        }
    }
    let billed_tokens = billed_stream_tokens(actual_usage_tokens, est_tokens);
    if let Err(e) = liquidar_stream(
        &footer.quota,
        footer.class,
        estimado,
        billed_tokens,
        &mut settled,
        &mut hold_guard,
    ) {
        let _ = tx.blocking_send(Err(e));
        return;
    }
    let prompt_tokens = actual_prompt_tokens.unwrap_or(est_prompt_tokens);
    footer.emit(tx, &emitted_chunks, billed_tokens, prompt_tokens);
}

fn chat_stream_sse(
    st: &AppState,
    kid: &str,
    req: &ChatRequest,
    class: ModelClass,
    cap: u32,
    estimado: u64,
) -> Result<Response, GatewayError> {
    // Tope de concurrencia: el permiso vive mientras vive el hilo emisor.
    let permit = stream_semaphore()
        .try_acquire_owned()
        .map_err(|_| GatewayError::Overloaded)?;
    let deltas = match st.backend.stream(req, cap) {
        Ok(d) => d,
        Err(e) => {
            st.quota.release(estimado);
            return Err(e);
        }
    };
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Event, GatewayError>>(64);
    let est_prompt_tokens: u64 = req
        .messages
        .iter()
        .map(|m| crate::backend::estimacion_tokens(&m.content))
        .sum();
    let footer = StreamFooter {
        id: format!("chatcmpl-moev-{kid}-{}-{}", unix_now(), next_stream_seq()),
        model: req.model.clone(),
        prompt_joined: join_prompt_messages(&req.messages),
        class,
        include_usage: req.stream_options.as_ref().is_some_and(|o| o.include_usage),
        quota: Arc::clone(&st.quota),
        receipts: Arc::clone(&st.receipts),
    };
    std::thread::spawn(move || {
        let _permit = permit;
        pump_stream_events(deltas, &tx, &footer, estimado, est_prompt_tokens);
    });
    let stream = tokio_stream::wrappers::ReceiverStream::new(rx);
    Ok(Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response())
}

/// Petición propia `/message` (para harnesses que no hablan OpenAI).
#[derive(Debug, Deserialize)]
struct MessageRequest {
    model: String,
    prompt: String,
    /// Registrado para trazabilidad; el binding con receipts llega en F3.
    #[allow(dead_code)]
    session_id: Option<String>,
    max_tokens: Option<u32>,
}

async fn message(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    OpenAiJson(req): OpenAiJson<MessageRequest>,
) -> Result<Json<Value>, GatewayError> {
    // El KeyId entra solo en la guardia (rate limit); la respuesta /message
    // no lo expone (el binding de receipts F3 decidirá la forma final).
    authorize(&st, &headers)?;
    // Mismos límites de entrada que /v1/chat/completions (iter-51): /message
    // no tenía tope de prompt ni rechazaba max_tokens = 0.
    if req.prompt.len() > 1_048_576 {
        return Err(GatewayError::InvalidRequest("prompt excede 1 MiB".into()));
    }
    if req.max_tokens == Some(0) {
        return Err(GatewayError::InvalidRequest(
            "max_tokens debe ser >= 1".into(),
        ));
    }
    let class = ModelClass::from_name(&req.model)
        .filter(|_| st.config.models.contains(&req.model))
        .ok_or_else(|| GatewayError::ModelNotFound(req.model.clone()))?;
    let cap = st.config.max_tokens_cap;
    let n_solicitado = req.max_tokens.unwrap_or(256).min(cap);
    let estimado = billable_milli(u64::from(n_solicitado), class);
    st.quota.reserve(estimado)?;
    let creq = ChatRequest {
        model: req.model.clone(),
        messages: vec![ChatMessage {
            role: "user".into(),
            content: req.prompt.clone(),
        }],
        stream: Some(false),
        stream_options: None,
        max_tokens: req.max_tokens,
        temperature: None,
        stop: None,
        seed: None,
    };
    let out = match st.backend.complete(&creq, cap) {
        Ok(out) => out,
        Err(e) => {
            st.quota.release(estimado);
            return Err(e);
        }
    };
    let real = billable_milli(out.tokens_generated, class);
    let after = st.quota.settle(estimado, out.tokens_generated, real)?;
    let receipt = st.receipts.issue(
        &req.model,
        &req.prompt,
        std::slice::from_ref(&out.text),
        out.tokens_generated,
        real,
        unix_now(),
    );
    if let Ok(bytes) = serde_json::to_vec(&receipt) {
        if let Err(e) = st.quota.record_receipt_json(&bytes) {
            eprintln!(
                "AVISO receipt {} no persistido en el ledger: {e}",
                receipt.receipt_id
            );
        }
    }
    Ok(Json(json!({
        "text": out.text,
        "receipt_id": receipt.receipt_id,
        "receipt": receipt,
        "cu_used_milli": real,
        "saldo_milli": after.saldo_milli,
        "model": req.model,
    })))
}

fn join_prompt_messages(messages: &[ChatMessage]) -> String {
    let mut out = String::new();
    for m in messages {
        out.push_str(&m.role);
        out.push(':');
        out.push_str(&m.content);
        out.push('\n');
    }
    out
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
