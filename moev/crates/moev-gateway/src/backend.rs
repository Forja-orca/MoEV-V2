//! Backend de inferencia: trait con dos implementaciones (F1+B13).
//!
//! - [`DisabledBackend`]: sin `backend_url` en config → toda petición de
//!   chat devuelve 503 `backend_unavailable` (fail-closed, nunca se inventa
//!   una respuesta).
//! - [`LlamaServerBackend`]: proxy mínimo a llama-server (API `/completion`
//!   de llama.cpp) por `ureq`, no-streaming y streaming SSE (B13).
//!   F3 (iter-44): el prompt se construye con la plantilla de chat
//!   configurada ([`ChatTemplate`]): `llama-server` (`/apply-template` con la
//!   plantilla del GGUF), `olmo` (plantilla OLMo Instruct nativa) o
//!   `flatten` (F1, solo diagnóstico).
//!   F3b (iter-45): `chat_output = "harmony"` filtra la salida de gpt-oss
//!   ([`crate::harmony`]) y `reasoning_effort` se pasa a `/apply-template`.
//!
//! B13 (iter-41): el trait tiene `complete` (respuesta única) y `stream`
//! (deltas de TEXTO plano). El formato de cable SSE lo construye `routes`
//! — un único sitio decide la forma del evento OpenAI; el backend solo
//! produce contenido.

use crate::chat_template::{render_olmo, ChatTemplate};
use crate::error::GatewayError;
use crate::harmony::{extract_final, ChatOutput, HarmonyStream};
use serde::{Deserialize, Serialize};
use std::io::BufRead;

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

/// Salida incremental de streaming (B13 + iter-46).
///
/// Transporta tanto el texto visible (`Delta`) como el conteo REAL de tokens
/// reportado por el backend al finalizar (`Usage`). Esto cierra el hueco de
/// infra-facturación en modo Harmony streaming, donde los tokens de
/// razonamiento ocultos no aparecen en los deltas visibles pero sí en
/// `tokens_predicted` / `timings.predicted_n` de `llama-server`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamChunk {
    /// Delta de texto visible para el cliente SSE OpenAI.
    Delta(String),
    /// Conteo real total de tokens generados (incluye razonamiento oculto).
    Usage { tokens_generated: u64 },
}

/// Backend de inferencia.
pub trait InferenceBackend: Send + Sync {
    /// `cap` = tope duro de tokens por petición del gateway.
    ///
    /// # Errors
    /// [`GatewayError::BackendUnavailable`]/[`GatewayError::Backend`].
    fn complete(&self, req: &ChatRequest, cap: u32) -> Result<BackendOutput, GatewayError>;

    /// Streaming (B13 + iter-46): iterador de [`StreamChunk`] (deltas de texto
    /// plano y uso real opcional al cierre). El llamador construye los eventos
    /// SSE OpenAI y cierra con `[DONE]`.
    ///
    /// # Errors
    /// [`GatewayError::BackendUnavailable`] sin backend;
    /// [`GatewayError::Backend`] en fallo de conexión o chunk upstream
    /// ilegible.
    fn stream(
        &self,
        req: &ChatRequest,
        cap: u32,
    ) -> Result<Box<dyn Iterator<Item = Result<StreamChunk, GatewayError>> + Send>, GatewayError>;
}

/// Sin backend configurado: 503 en toda petición de chat.
#[derive(Debug, Default, Clone, Copy)]
pub struct DisabledBackend;

impl InferenceBackend for DisabledBackend {
    fn complete(&self, _req: &ChatRequest, _cap: u32) -> Result<BackendOutput, GatewayError> {
        Err(GatewayError::BackendUnavailable)
    }

    fn stream(
        &self,
        _req: &ChatRequest,
        _cap: u32,
    ) -> Result<Box<dyn Iterator<Item = Result<StreamChunk, GatewayError>> + Send>, GatewayError>
    {
        Err(GatewayError::BackendUnavailable)
    }
}

/// Proxy a llama-server (`http://127.0.0.1:8080` por defecto del operador).
pub struct LlamaServerBackend {
    url: String,
    chat_template: ChatTemplate,
    chat_output: ChatOutput,
    reasoning_effort: Option<String>,
    enable_thinking: Option<bool>,
}

impl LlamaServerBackend {
    #[must_use]
    pub fn new(url: &str, chat_template: ChatTemplate) -> Self {
        Self {
            url: url.trim_end_matches('/').to_string(),
            chat_template,
            chat_output: ChatOutput::Raw,
            reasoning_effort: None,
            enable_thinking: None,
        }
    }

    /// Configura el filtro de salida (F3b): `raw` o `harmony`.
    #[must_use]
    pub const fn with_output(mut self, chat_output: ChatOutput) -> Self {
        self.chat_output = chat_output;
        self
    }

    /// Nivel de esfuerzo de razonamiento que se envía a `/apply-template`
    /// (kwarg de plantilla; p. ej. gpt-oss: `low`, `medium`, `high`).
    #[must_use]
    pub fn with_reasoning_effort(mut self, reasoning_effort: Option<String>) -> Self {
        self.reasoning_effort = reasoning_effort;
        self
    }

    /// Kwarg de plantilla `enable_thinking` para `/apply-template`
    /// (Qwen3: `false` responde directo sin bloque de razonamiento).
    #[must_use]
    pub const fn with_enable_thinking(mut self, enable_thinking: Option<bool>) -> Self {
        self.enable_thinking = enable_thinking;
        self
    }

    /// Construye el prompt que se envía a `/completion` según la plantilla
    /// configurada (F3).
    fn render_prompt(&self, msgs: &[ChatMessage]) -> Result<String, GatewayError> {
        match self.chat_template {
            ChatTemplate::Flatten => Ok(flatten_messages(msgs)),
            ChatTemplate::Olmo => render_olmo(msgs),
            ChatTemplate::LlamaServer => self.apply_template(msgs),
        }
    }

    /// Pide a llama-server que renderice los mensajes con la plantilla
    /// incrustada en el GGUF (`tokenizer.chat_template`) vía `/apply-template`.
    /// Fail-closed: si el backend no expone la ruta o responde sin `prompt`,
    /// devuelve error en vez de degradar a un prompt aplanado.
    fn apply_template(&self, msgs: &[ChatMessage]) -> Result<String, GatewayError> {
        let mut body = serde_json::json!({"messages": msgs, "add_generation_prompt": true});
        // llama-server solo reenvía a la plantilla los kwargs de plantilla que
        // van en `chat_template_kwargs` (p. ej. `enable_thinking` de Qwen3;
        // `reasoning_effort` de gpt-oss también se acepta ahí).
        let mut kwargs = serde_json::Map::new();
        if let Some(effort) = &self.reasoning_effort {
            kwargs.insert("reasoning_effort".into(), serde_json::json!(effort));
        }
        if let Some(enable) = self.enable_thinking {
            kwargs.insert("enable_thinking".into(), serde_json::json!(enable));
        }
        if !kwargs.is_empty() {
            body["chat_template_kwargs"] = serde_json::Value::Object(kwargs);
        }
        let resp = ureq::post(&format!("{}/apply-template", self.url))
            .timeout(std::time::Duration::from_secs(30))
            .send_json(body)
            .map_err(|e| GatewayError::Backend(format!("llama-server /apply-template: {e}")))?;
        let v: serde_json::Value = resp
            .into_json()
            .map_err(|e| GatewayError::Backend(format!("apply-template no-JSON: {e}")))?;
        v.get("prompt")
            .and_then(serde_json::Value::as_str)
            .map(String::from)
            .ok_or_else(|| GatewayError::Backend("apply-template sin campo prompt".to_string()))
    }
}

impl InferenceBackend for LlamaServerBackend {
    fn complete(&self, req: &ChatRequest, cap: u32) -> Result<BackendOutput, GatewayError> {
        // Guard honesto: `complete` es la vía NO-streaming; las peticiones
        // con `stream: true` DEBEN ir por [`InferenceBackend::stream`]
        // (routes las enruta — si esto alguna vez salta, es un bug de
        // enrutado, no una condición de operación).
        if req.stream == Some(true) {
            return Err(GatewayError::StreamingNoSoportado);
        }
        let n_predict = req.max_tokens.unwrap_or(256).min(cap);
        let body = serde_json::json!({
            "prompt": self.render_prompt(&req.messages)?,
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
        let raw_text = v
            .get("content")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let text = match self.chat_output {
            ChatOutput::Raw => raw_text.to_string(),
            ChatOutput::Harmony => extract_final(raw_text),
        };
        let tokens = v
            .get("tokens_predicted")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or_else(|| estimacion_tokens(&text));
        Ok(BackendOutput {
            text,
            tokens_generated: tokens,
        })
    }

    fn stream(
        &self,
        req: &ChatRequest,
        cap: u32,
    ) -> Result<Box<dyn Iterator<Item = Result<StreamChunk, GatewayError>> + Send>, GatewayError>
    {
        let n_predict = req.max_tokens.unwrap_or(256).min(cap);
        let body = serde_json::json!({
            "prompt": self.render_prompt(&req.messages)?,
            "n_predict": n_predict,
            "temperature": req.temperature.unwrap_or(0.7),
            "stream": true,
        });
        let resp = ureq::post(&format!("{}/completion", self.url))
            .timeout(std::time::Duration::from_secs(120))
            .send_json(body)
            .map_err(|e| GatewayError::Backend(format!("llama-server: {e}")))?;
        let reader: Box<dyn std::io::Read + Send> = Box::new(resp.into_reader());
        Ok(Box::new(LlamaStreamIter {
            lines: std::io::BufReader::new(reader).lines(),
            done: false,
            output: self.chat_output,
            harmony: HarmonyStream::default(),
            reported_tokens: None,
            pending_usage: None,
        }))
    }
}

/// Iterador de deltas sobre el SSE de llama-server (`/completion` con
/// `stream: true`): cada línea `data: {...}` con campo `content` es un
/// delta; `stop: true` o `data: [DONE]` cierra emitiendo además `Usage` si
/// el servidor reportó `tokens_predicted` o `timings.predicted_n`.
struct LlamaStreamIter {
    lines: std::io::Lines<std::io::BufReader<Box<dyn std::io::Read + Send>>>,
    done: bool,
    output: ChatOutput,
    harmony: HarmonyStream,
    reported_tokens: Option<u64>,
    pending_usage: Option<u64>,
}

/// Extrae el conteo real de tokens generados de un evento JSON de llama-server.
fn extract_tokens_predicted(v: &serde_json::Value) -> Option<u64> {
    v.get("tokens_predicted")
        .and_then(serde_json::Value::as_u64)
        .or_else(|| {
            v.get("timings")
                .and_then(|t| t.get("predicted_n"))
                .and_then(serde_json::Value::as_u64)
        })
}

impl LlamaStreamIter {
    /// Cierra el filtro Harmony (si aplica), encola `Usage` si se reportó y
    /// devuelve el primer evento pendiente.
    fn finish_stream(&mut self) -> Option<Result<StreamChunk, GatewayError>> {
        self.done = true;
        self.pending_usage = self.reported_tokens.take();
        if self.output == ChatOutput::Harmony {
            let tail = self.harmony.finish();
            if !tail.is_empty() {
                return Some(Ok(StreamChunk::Delta(tail)));
            }
        }
        self.pending_usage
            .take()
            .map(|tokens_generated| Ok(StreamChunk::Usage { tokens_generated }))
    }
}

impl Iterator for LlamaStreamIter {
    type Item = Result<StreamChunk, GatewayError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return self
                .pending_usage
                .take()
                .map(|tokens_generated| Ok(StreamChunk::Usage { tokens_generated }));
        }
        loop {
            let line = match self.lines.next() {
                Some(Ok(l)) => l,
                Some(Err(e)) => {
                    self.done = true;
                    return Some(Err(GatewayError::Backend(format!("stream upstream: {e}"))));
                }
                None => return self.finish_stream(),
            };
            let data = line.trim();
            if data.is_empty() || !data.starts_with("data: ") {
                continue;
            }
            let data = &data["data: ".len()..];
            if data == "[DONE]" {
                return self.finish_stream();
            }
            let v: serde_json::Value = match serde_json::from_str(data) {
                Ok(v) => v,
                Err(e) => {
                    self.done = true;
                    return Some(Err(GatewayError::Backend(format!(
                        "chunk upstream no-JSON: {e}"
                    ))));
                }
            };
            if let Some(n) = extract_tokens_predicted(&v) {
                self.reported_tokens = Some(n);
            }
            let is_stop = v.get("stop").and_then(serde_json::Value::as_bool) == Some(true);
            let visible = v
                .get("content")
                .and_then(serde_json::Value::as_str)
                .filter(|c| !c.is_empty())
                .and_then(|content| match self.output {
                    ChatOutput::Raw => Some(content.to_string()),
                    ChatOutput::Harmony => {
                        let out = self.harmony.push(content);
                        (!out.is_empty()).then_some(out)
                    }
                });
            if is_stop {
                if let Some(text) = visible {
                    // Cierra en la siguiente llamada (flushing Harmony + Usage).
                    self.done = true;
                    self.pending_usage = self.reported_tokens.take();
                    return Some(Ok(StreamChunk::Delta(text)));
                }
                return self.finish_stream();
            }
            if let Some(text) = visible {
                return Some(Ok(StreamChunk::Delta(text)));
            }
        }
    }
}

/// Aplana los mensajes a un prompt con marcadores de rol (contrato F1,
/// conservado solo como modo de diagnóstico `chat_template = "flatten"`).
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
