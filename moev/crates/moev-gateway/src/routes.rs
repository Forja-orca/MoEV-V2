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
use crate::{QuotaSnapshot, GATEWAY_VERSION};
use axum::extract::{Path, State};
use axum::http::{header::AUTHORIZATION, HeaderMap};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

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
                    .with_enable_thinking(cfg.enable_thinking),
            ),
            None => Arc::new(crate::backend::DisabledBackend),
        };
        Ok(Self {
            auth,
            config: Arc::new(cfg.clone()),
            quota,
            backend,
            limiter: Arc::new(RateLimiter::new(cfg.rate_limit_per_min)),
            receipts: Arc::new(ReceiptSigner::generate()),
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
    }))
}

/// `GET /v1/receipts/{id}` — auth + rate limit; devuelve el receipt firmado.
async fn get_receipt(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, GatewayError> {
    authorize(&st, &headers)?;
    let rcpt = st
        .receipts
        .get(&id)
        .ok_or_else(|| GatewayError::NotFound(format!("receipt {id}")))?;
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

async fn chat_completions(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<ChatRequest>,
) -> Result<Response, GatewayError> {
    let kid = authorize(&st, &headers)?;
    let class = ModelClass::from_name(&req.model)
        .filter(|_| st.config.models.contains(&req.model))
        .ok_or_else(|| GatewayError::ModelNotFound(req.model.clone()))?;
    let cap = st.config.max_tokens_cap;
    let n_solicitado = req.max_tokens.unwrap_or(256).min(cap);
    // Guard pre-petición: la ESTIMACIÓN (max_tokens) no puede exceder el saldo.
    let estimado = crate::bridge::cu_consumido_milli_de(u64::from(n_solicitado), class);
    let snap = st.quota.snapshot();
    if snap.saldo_milli < i64::try_from(estimado).unwrap_or(i64::MAX) {
        return Err(GatewayError::InsufficientQuota {
            saldo_milli: snap.saldo_milli,
            necesario_milli: estimado,
        });
    }
    if req.stream == Some(true) {
        return chat_stream_sse(&st, &kid, &req, class, cap);
    }
    let out = st.backend.complete(&req, cap)?;
    // Cargo con los tokens REALES del backend (no la estimación).
    let real = crate::bridge::cu_consumido_milli_de(out.tokens_generated, class);
    let after = st.quota.consume_tokens(out.tokens_generated, real)?;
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
        let _ = st.quota.record_receipt_json(&bytes);
    }
    Ok(Json(json!({
        "id": format!("chatcmpl-moev-{kid}"),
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
        let billed_milli = crate::bridge::cu_consumido_milli_de(billed_tokens, self.class);
        let receipt = self.receipts.issue(
            &self.model,
            &self.prompt_joined,
            emitted_chunks,
            billed_tokens,
            billed_milli,
            unix_now(),
        );
        if let Ok(bytes) = serde_json::to_vec(&receipt) {
            let _ = self.quota.record_receipt_json(&bytes);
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

fn chat_stream_sse(
    st: &AppState,
    kid: &str,
    req: &ChatRequest,
    class: ModelClass,
    cap: u32,
) -> Result<Response, GatewayError> {
    let deltas = st.backend.stream(req, cap)?;
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Event, GatewayError>>(64);
    let est_prompt_tokens: u64 = req
        .messages
        .iter()
        .map(|m| crate::backend::estimacion_tokens(&m.content))
        .sum();
    let footer = StreamFooter {
        id: format!("chatcmpl-moev-{kid}-{}", unix_now()),
        model: req.model.clone(),
        prompt_joined: join_prompt_messages(&req.messages),
        class,
        include_usage: req.stream_options.as_ref().is_some_and(|o| o.include_usage),
        quota: Arc::clone(&st.quota),
        receipts: Arc::clone(&st.receipts),
    };
    std::thread::spawn(move || {
        let mut visible_bytes = 0usize;
        let mut charged_tokens = 0u64;
        let mut actual_usage_tokens: Option<u64> = None;
        let mut actual_prompt_tokens: Option<u64> = None;
        let mut emitted_chunks: Vec<String> = Vec::new();
        for chunk in deltas {
            match chunk {
                Ok(StreamChunk::Delta(text)) => {
                    visible_bytes = visible_bytes.saturating_add(text.len());
                    let est_total = u64::try_from(visible_bytes.div_ceil(4)).unwrap_or(u64::MAX);
                    let delta_tokens = est_total.saturating_sub(charged_tokens);
                    if delta_tokens > 0 {
                        let milli = crate::bridge::cu_consumido_milli_de(delta_tokens, class);
                        if let Err(e) = footer.quota.consume_tokens(delta_tokens, milli) {
                            let _ = tx.blocking_send(Err(e));
                            return;
                        }
                        charged_tokens = charged_tokens.saturating_add(delta_tokens);
                    }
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
                    let remainder = tokens_generated.saturating_sub(charged_tokens);
                    if remainder > 0 {
                        let milli = crate::bridge::cu_consumido_milli_de(remainder, class);
                        if let Err(e) = footer.quota.consume_tokens(remainder, milli) {
                            let _ = tx.blocking_send(Err(e));
                            return;
                        }
                        charged_tokens = charged_tokens.saturating_add(remainder);
                    }
                }
                Err(e) => {
                    let _ = tx.blocking_send(Err(e));
                    return;
                }
            }
        }
        let billed_tokens = actual_usage_tokens.unwrap_or(charged_tokens);
        let prompt_tokens = actual_prompt_tokens.unwrap_or(est_prompt_tokens);
        footer.emit(&tx, &emitted_chunks, billed_tokens, prompt_tokens);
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
    Json(req): Json<MessageRequest>,
) -> Result<Json<Value>, GatewayError> {
    // El KeyId entra solo en la guardia (rate limit); la respuesta /message
    // no lo expone (el binding de receipts F3 decidirá la forma final).
    authorize(&st, &headers)?;
    let class = ModelClass::from_name(&req.model)
        .filter(|_| st.config.models.contains(&req.model))
        .ok_or_else(|| GatewayError::ModelNotFound(req.model.clone()))?;
    let cap = st.config.max_tokens_cap;
    let n_solicitado = req.max_tokens.unwrap_or(256).min(cap);
    let estimado = crate::bridge::cu_consumido_milli_de(u64::from(n_solicitado), class);
    let snap: QuotaSnapshot = st.quota.snapshot();
    if snap.saldo_milli < i64::try_from(estimado).unwrap_or(i64::MAX) {
        return Err(GatewayError::InsufficientQuota {
            saldo_milli: snap.saldo_milli,
            necesario_milli: estimado,
        });
    }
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
    let out = st.backend.complete(&creq, cap)?;
    let real = crate::bridge::cu_consumido_milli_de(out.tokens_generated, class);
    let after = st.quota.consume_tokens(out.tokens_generated, real)?;
    let receipt = st.receipts.issue(
        &req.model,
        &req.prompt,
        std::slice::from_ref(&out.text),
        out.tokens_generated,
        real,
        unix_now(),
    );
    if let Ok(bytes) = serde_json::to_vec(&receipt) {
        let _ = st.quota.record_receipt_json(&bytes);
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
