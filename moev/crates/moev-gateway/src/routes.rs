//! Rutas del gateway: `/health` (sin auth), `/v1/models`,
//! `/v1/chat/completions` y `/message` (auth Bearer + rate limit + cuota).
//!
//! Toda la lógica de guardia pasa por [`authorize`]: extracción Bearer →
//! verificación en tiempo constante → rate limit por key. Los errores
//! (`GatewayError`) se mapean a errores OpenAI en `error.rs`.

use crate::auth::{self, AuthService, KeyId, KeyStore, OsKeychainStore, VolatileKeyStore};
use crate::backend::{ChatMessage, ChatRequest, InferenceBackend, LlamaServerBackend};
use crate::bridge::{QuotaReader, VolatileQuota};
use crate::config::{GatewayConfig, ModelClass};
use crate::error::GatewayError;
use crate::ratelimit::RateLimiter;
use crate::{GATEWAY_VERSION, QuotaSnapshot};
use axum::extract::State;
use axum::http::{header::AUTHORIZATION, HeaderMap};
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
        let quota: Arc<dyn QuotaReader> = Arc::new(VolatileQuota::new(cfg.quota_initial_milli));
        let backend: Arc<dyn InferenceBackend> = match &cfg.backend_url {
            Some(url) => Arc::new(LlamaServerBackend::new(url)),
            None => Arc::new(crate::backend::DisabledBackend),
        };
        Ok(Self {
            auth,
            config: Arc::new(cfg.clone()),
            quota,
            backend,
            limiter: Arc::new(RateLimiter::new(cfg.rate_limit_per_min)),
        })
    }
}

/// Router completo (sin bind: `run`/`moev-desktop` deciden el transporte).
pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/v1/models", get(models))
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
        "bind": st.config.bind.to_string(),
        "port": st.config.port,
    }))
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
) -> Result<Json<Value>, GatewayError> {
    let kid = authorize(&st, &headers)?;
    if req.stream == Some(true) {
        return Err(GatewayError::StreamingNoSoportado);
    }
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
    let out = st.backend.complete(&req, cap)?;
    // Cargo con los tokens REALES del backend (no la estimación).
    let real = crate::bridge::cu_consumido_milli_de(out.tokens_generated, class);
    let after = st.quota.consume(real);
    let prompt_tokens: u64 = req
        .messages
        .iter()
        .map(|m| crate::backend::estimacion_tokens(&m.content))
        .sum();
    Ok(Json(json!({
        "id": format!("chatcmpl-moev-{kid}"),
        "object": "chat.completion",
        "created": unix_now(),
        "model": req.model,
        "choices": [{"index": 0, "message": {"role": "assistant", "content": out.text}, "finish_reason": "stop"}],
        "usage": {
            "prompt_tokens": prompt_tokens,
            "completion_tokens": out.tokens_generated,
            "total_tokens": prompt_tokens.saturating_add(out.tokens_generated),
            "cu_used_milli": real,
            "saldo_milli": after.saldo_milli,
        },
    })))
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
        max_tokens: req.max_tokens,
        temperature: None,
    };
    let out = st.backend.complete(&creq, cap)?;
    let real = crate::bridge::cu_consumido_milli_de(out.tokens_generated, class);
    let after = st.quota.consume(real);
    Ok(Json(json!({
        "text": out.text,
        // Binding de receipts firmados: F3 (contrato DESKTOP_APP.md).
        "receipt_id": Value::Null,
        "cu_used_milli": real,
        "saldo_milli": after.saldo_milli,
        "model": req.model,
    })))
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}