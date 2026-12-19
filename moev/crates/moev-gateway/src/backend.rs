//! Backend de inferencia: trait con dos implementaciones (F1).
//!
//! - [`DisabledBackend`]: sin `backend_url` en config → toda petición de
//!   chat devuelve 503 `backend_unavailable` (fail-closed, nunca se inventa
//!   una respuesta).
//! - [`LlamaServerBackend`]: proxy mínimo a llama-server (API `/completion`
//!   de llama.cpp) por `ureq`. El chat template completo y el streaming son
//!   F3; aquí el contrato es honesto: prompt aplanado con marcadores de rol.

use crate::error::GatewayError;
use serde::{Deserialize, Serialize};

/// Mensaje en formato OpenAI.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

/// Petición de chat (formato OpenAI, subconjunto F0+F1).
#[derive(Debug, Clone, Deserialize)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    #[serde(default)]
    pub stream: Option<bool>,
    pub max_tokens: Option<u32>,
    pub temperature: Option<f64>,
}

/// Salida del backend: texto + tokens generados REALES si el backend los
/// reporta (llama-server `tokens_predicted`), estimación documentada si no.
#[derive(Debug, Clone)]
pub struct BackendOutput {
    pub text: String,
    pub tokens_generated: u64,
}

/// Backend de inferencia.
pub trait InferenceBackend: Send + Sync {
    /// `cap` = tope duro de tokens por petición del gateway.
    ///
    /// # Errors
    /// [`GatewayError::BackendUnavailable`]/[`GatewayError::Backend`].
    fn complete(&self, req: &ChatRequest, cap: u32) -> Result<BackendOutput, GatewayError>;
}

/// Sin backend configurado: 503 en toda petición de chat.
#[derive(Debug, Default, Clone, Copy)]
pub struct DisabledBackend;

impl InferenceBackend for DisabledBackend {
    fn complete(&self, _req: &ChatRequest, _cap: u32) -> Result<BackendOutput, GatewayError> {
        Err(GatewayError::BackendUnavailable)
    }
}

/// Proxy a llama-server (`http://127.0.0.1:8080` por defecto del operador).
pub struct LlamaServerBackend {
    url: String,
}

impl LlamaServerBackend {
    #[must_use]
    pub fn new(url: &str) -> Self {
        Self {
            url: url.trim_end_matches('/').to_string(),
        }
    }
}

impl InferenceBackend for LlamaServerBackend {
    fn complete(&self, req: &ChatRequest, cap: u32) -> Result<BackendOutput, GatewayError> {
        // Doble guard: la ruta ya lo rechaza; el backend no lo deja pasar.
        if req.stream == Some(true) {
            return Err(GatewayError::StreamingNoSoportado);
        }
        let n_predict = req.max_tokens.unwrap_or(256).min(cap);
        let body = serde_json::json!({
            "prompt": flatten_messages(&req.messages),
            "n_predict": n_predict,
            "temperature": req.temperature.unwrap_or(0.7),
            "stream": false,
        });
        let resp = ureq::post(&format!("{}/completion", self.url))
            .timeout(std::time::Duration::from_secs(120))
            .send_json(body)
            .map_err(|e| GatewayError::Backend(format!("llama-server: {e}")))?;
        let v: serde_json::Value = resp
            .into_json()
            .map_err(|e| GatewayError::Backend(format!("respuesta no-JSON: {e}")))?;
        let text = v
            .get("content")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string();
        let tokens = v
            .get("tokens_predicted")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or_else(|| estimacion_tokens(&text));
        Ok(BackendOutput {
            text,
            tokens_generated: tokens,
        })
    }
}

/// Aplana los mensajes a un prompt con marcadores de rol (contrato F1;
/// el chat template del modelo concreto llega en F3).
#[must_use]
pub fn flatten_messages(msgs: &[ChatMessage]) -> String {
    let mut s = String::new();
    for m in msgs {
        s.push_str("### ");
        s.push_str(&m.role);
        s.push_str(":\n");
        s.push_str(&m.content);
        s.push_str("\n\n");
    }
    s.push_str("### assistant:\n");
    s
}

/// Estimación ~4 B/token, DOCUMENTADA como estimación (llama-server suele
/// reportar `tokens_predicted`; esta vía es el fallback honesto).
#[must_use]
pub fn estimacion_tokens(text: &str) -> u64 {
    u64::try_from(text.len().div_ceil(4)).unwrap_or(u64::MAX)
}