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
use std::io::{BufRead, Read as _};

/// Mensaje en formato OpenAI.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

/// Opciones de streaming compatibles con OpenAI (`stream_options`).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct StreamOptions {
    #[serde(default)]
    pub include_usage: bool,
}

/// Petición de chat (formato OpenAI, subconjunto F0+F1+iter-48).
#[derive(Debug, Clone, Deserialize)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    #[serde(default)]
    pub stream: Option<bool>,
    #[serde(default)]
    pub stream_options: Option<StreamOptions>,
    pub max_tokens: Option<u32>,
    pub temperature: Option<f64>,
    #[serde(default)]
    pub stop: Option<Vec<String>>,
    #[serde(default)]
    pub seed: Option<u64>,
}

/// Salida del backend: texto + tokens generados REALES si el backend los
/// reporta (llama-server `tokens_predicted`), y tokens reales del prompt
/// (`tokens_evaluated` / `timings.prompt_n`, iter-48).
#[derive(Debug, Clone)]
pub struct BackendOutput {
    pub text: String,
    pub tokens_generated: u64,
    pub prompt_tokens: Option<u64>,
}

/// Salida incremental de streaming (B13 + iter-46 + iter-48).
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
    /// Conteo real total de tokens generados (incluye razonamiento oculto) y
    /// tokens reales del prompt si el backend los reportó.
    Usage {
        tokens_generated: u64,
        prompt_tokens: Option<u64>,
    },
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
/// Mantiene un `ureq::Agent` compartido para reutilizar conexiones TCP
/// keep-alive hacia `llama-server` (iter-48).
pub struct LlamaServerBackend {
    agent: ureq::Agent,
    url: String,
    chat_template: ChatTemplate,
    chat_output: ChatOutput,
    reasoning_effort: Option<String>,
    enable_thinking: Option<bool>,
    timeout_secs: u64,
}

impl LlamaServerBackend {
    fn build_agent(read_timeout_secs: u64) -> ureq::Agent {
        ureq::AgentBuilder::new()
            .redirects(0) // FE-14: impedir SSRF por redirect HTTP del backend.
            .timeout_connect(std::time::Duration::from_secs(10))
            .timeout_write(std::time::Duration::from_secs(30))
            .timeout_read(std::time::Duration::from_secs(read_timeout_secs))
            .build()
    }

    #[must_use]
    pub fn new(url: &str, chat_template: ChatTemplate) -> Self {
        let timeout_secs = 300;
        Self {
            agent: Self::build_agent(timeout_secs),
            url: url.trim_end_matches('/').to_string(),
            chat_template,
            chat_output: ChatOutput::Raw,
            reasoning_effort: None,
            enable_thinking: None,
            timeout_secs,
        }
    }

    /// Timeout (segundos) de `/completion`: GLOBAL en `complete()` (corta la
    /// petición completa si el backend no responde) y de inactividad por
    /// lectura (`timeout_read`, `SO_RCVTIMEO`) en `stream()` (no corta streams
    /// largos mientras sigan llegando tokens, iter-50).
    #[must_use]
    pub fn with_timeout_secs(mut self, timeout_secs: u64) -> Self {
        self.timeout_secs = timeout_secs;
        self.agent = Self::build_agent(timeout_secs);
        self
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
        let resp = self
            .agent
            .post(&format!("{}/apply-template", self.url))
            .timeout(std::time::Duration::from_secs(30))
            .send_json(body)
            .map_err(|e| GatewayError::Backend(format!("llama-server /apply-template: {e}")))?;
        let v = read_bounded_json(resp, "apply-template")?;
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
        let mut body = serde_json::json!({
            "prompt": self.render_prompt(&req.messages)?,
            "n_predict": n_predict,
            "temperature": req.temperature.unwrap_or(0.7),
            "cache_prompt": false,
            "stream": false,
        });
        if let Some(stop) = &req.stop {
            body["stop"] = serde_json::json!(stop);
        }
        if let Some(seed) = req.seed {
            body["seed"] = serde_json::json!(seed);
        }
        // No-stream (`complete`): timeout GLOBAL del pedido (iter-51 restaura
        // el `.timeout` que iter-50 había quitado también aquí; la doc seguía
        // diciendo "global en complete()"). En `stream()` NO se usa: el agente
        // aplica `timeout_read` por cada lectura del socket (idle por chunk).
        let resp = self
            .agent
            .post(&format!("{}/completion", self.url))
            .timeout(std::time::Duration::from_secs(self.timeout_secs))
            .send_json(body)
            .map_err(|e| GatewayError::Backend(format!("llama-server: {e}")))?;
        let v = read_bounded_json(resp, "respuesta")?;
        if let Some(err) = v.get("error") {
            let msg = err
                .get("message")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("error devuelto por llama-server");
            return Err(GatewayError::Backend(format!("llama-server: {msg}")));
        }
        let raw_text = v
            .get("content")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let text = match self.chat_output {
            ChatOutput::Raw => raw_text.to_string(),
            ChatOutput::Harmony => extract_final(raw_text),
        };
        // H-03 (`iter-54b`): el fallback sin `tokens_predicted` estima sobre
        // `raw_text` (incluye razonamiento Harmony oculto, no `text` vacío).
        let tokens = extract_tokens_predicted(&v).unwrap_or_else(|| estimacion_tokens(raw_text));
        let prompt_tokens = extract_tokens_evaluated(&v);
        Ok(BackendOutput {
            text,
            tokens_generated: tokens,
            prompt_tokens,
        })
    }

    fn stream(
        &self,
        req: &ChatRequest,
        cap: u32,
    ) -> Result<Box<dyn Iterator<Item = Result<StreamChunk, GatewayError>> + Send>, GatewayError>
    {
        let n_predict = req.max_tokens.unwrap_or(256).min(cap);
        let mut body = serde_json::json!({
            "prompt": self.render_prompt(&req.messages)?,
            "n_predict": n_predict,
            "temperature": req.temperature.unwrap_or(0.7),
            "cache_prompt": false,
            "stream": true,
        });
        if let Some(stop) = &req.stop {
            body["stop"] = serde_json::json!(stop);
        }
        if let Some(seed) = req.seed {
            body["seed"] = serde_json::json!(seed);
        }
        // Streaming SSE (iter-50): sin `.timeout(...)` global; `agent` aplica
        // `timeout_read` por cada lectura del socket (idle timeout por chunk).
        let resp = self
            .agent
            .post(&format!("{}/completion", self.url))
            .send_json(body)
            .map_err(|e| GatewayError::Backend(format!("llama-server: {e}")))?;
        let reader: Box<dyn std::io::Read + Send> = Box::new(resp.into_reader());
        Ok(Box::new(LlamaStreamIter {
            reader: std::io::BufReader::new(reader),
            done: false,
            output: self.chat_output,
            harmony: HarmonyStream::default(),
            reported_tokens: None,
            reported_prompt_tokens: None,
            pending_usage: None,
            raw_bytes: 0,
            non_data_lines: 0,
        }))
    }
}

/// Tope de cuerpo JSON devuelto por el backend (`2 MiB`, evita OOM upstream).
const MAX_BACKEND_JSON_BYTES: usize = 2 * 1024 * 1024;

/// Tope de líneas SSE consecutivas sin prefijo `data:` (evita bucle keepalive).
const MAX_CONSECUTIVE_NON_DATA_LINES: usize = 1_000;

/// Tope de longitud de una línea SSE upstream (`1 MiB`, `FE-14`).
const MAX_SSE_LINE_BYTES: usize = 1024 * 1024;

/// Lee y deserializa un cuerpo JSON del backend acotado a `MAX_BACKEND_JSON_BYTES`.
fn read_bounded_json(resp: ureq::Response, label: &str) -> Result<serde_json::Value, GatewayError> {
    let mut buf = Vec::new();
    resp.into_reader()
        .take((MAX_BACKEND_JSON_BYTES + 1) as u64)
        .read_to_end(&mut buf)
        .map_err(|e| GatewayError::Backend(format!("{label} lectura falló: {e}")))?;
    if buf.len() > MAX_BACKEND_JSON_BYTES {
        return Err(GatewayError::Backend(format!("{label} excede 2 MiB")));
    }
    serde_json::from_slice(&buf).map_err(|e| GatewayError::Backend(format!("{label} no-JSON: {e}")))
}

/// Iterador de deltas sobre el SSE de llama-server (`/completion` con
/// `stream: true`): cada línea `data: {...}` con campo `content` es un
/// delta; `stop: true` o `data: [DONE]` cierra drenando Harmony (iter-48) y
/// emitiendo además `Usage` si el servidor reportó `tokens_predicted` o
/// `timings.predicted_n` (o la estimación sobre bytes crudos upstream si no).
struct LlamaStreamIter {
    reader: std::io::BufReader<Box<dyn std::io::Read + Send>>,
    done: bool,
    output: ChatOutput,
    harmony: HarmonyStream,
    reported_tokens: Option<u64>,
    reported_prompt_tokens: Option<u64>,
    pending_usage: Option<(u64, Option<u64>)>,
    raw_bytes: usize,
    non_data_lines: usize,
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

/// Extrae el conteo real de tokens evaluados del prompt (`tokens_evaluated` /
/// `timings.prompt_n`).
fn extract_tokens_evaluated(v: &serde_json::Value) -> Option<u64> {
    v.get("tokens_evaluated")
        .and_then(serde_json::Value::as_u64)
        .or_else(|| {
            v.get("timings")
                .and_then(|t| t.get("prompt_n"))
                .and_then(serde_json::Value::as_u64)
        })
}

impl LlamaStreamIter {
    fn take_final_usage(&mut self) -> Option<(u64, Option<u64>)> {
        let prompt = self.reported_prompt_tokens.take();
        if let Some(n) = self.reported_tokens.take() {
            return Some((n, prompt));
        }
        // H-03 (`iter-54b`): si upstream omitió `tokens_predicted` y filtramos
        // Harmony, emitimos la estimación sobre `raw_bytes` (no solo `final`).
        if self.output == ChatOutput::Harmony && self.raw_bytes > 0 {
            let est = u64::try_from(self.raw_bytes.div_ceil(4)).unwrap_or(u64::MAX);
            return Some((est, prompt));
        }
        None
    }

    /// Cierra el filtro Harmony (si aplica), encola `Usage` si se reportó y
    /// devuelve el primer evento pendiente.
    fn finish_stream(&mut self) -> Option<Result<StreamChunk, GatewayError>> {
        self.done = true;
        self.pending_usage = self.take_final_usage();
        if self.output == ChatOutput::Harmony {
            let tail = self.harmony.finish();
            if !tail.is_empty() {
                return Some(Ok(StreamChunk::Delta(tail)));
            }
        }
        self.pending_usage
            .take()
            .map(|(tokens_generated, prompt_tokens)| {
                Ok(StreamChunk::Usage {
                    tokens_generated,
                    prompt_tokens,
                })
            })
    }
    /// Lee una línea SSE acotada a `MAX_SSE_LINE_BYTES` (UTF-8 válido).
    /// Devuelve `Ok(None)` en EOF.
    fn read_sse_line(&mut self) -> Result<Option<String>, GatewayError> {
        let mut buf = Vec::new();
        let mut limited = (&mut self.reader).take((MAX_SSE_LINE_BYTES + 1) as u64);
        let n = limited
            .read_until(b'\n', &mut buf)
            .map_err(|e| GatewayError::Backend(format!("stream upstream: {e}")))?;
        if n == 0 {
            return Ok(None);
        }
        if buf.len() > MAX_SSE_LINE_BYTES {
            return Err(GatewayError::Backend(
                "línea SSE upstream excede 1 MiB".into(),
            ));
        }
        String::from_utf8(buf)
            .map(Some)
            .map_err(|_| GatewayError::Backend("chunk SSE upstream no es UTF-8 válido".into()))
    }
}

impl Iterator for LlamaStreamIter {
    type Item = Result<StreamChunk, GatewayError>;

    #[allow(clippy::too_many_lines)]
    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return self
                .pending_usage
                .take()
                .map(|(tokens_generated, prompt_tokens)| {
                    Ok(StreamChunk::Usage {
                        tokens_generated,
                        prompt_tokens,
                    })
                });
        }
        loop {
            let line = match self.read_sse_line() {
                Ok(Some(line)) => line,
                Ok(None) => return self.finish_stream(),
                Err(e) => {
                    self.done = true;
                    return Some(Err(e));
                }
            };
            let data = line.trim();
            let Some(rest) = data.strip_prefix("data:") else {
                self.non_data_lines = self.non_data_lines.saturating_add(1);
                if self.non_data_lines > MAX_CONSECUTIVE_NON_DATA_LINES {
                    self.done = true;
                    return Some(Err(GatewayError::Backend(
                        "demasiadas líneas SSE keepalive consecutivas sin data:".into(),
                    )));
                }
                continue;
            };
            // Nota (iter-72, P1): NO reiniciar `non_data_lines` aquí — solo al recibir
            // contenido visible o `is_stop` (impide bucle infinito con `data: {"content":""}`).
            let data = rest.trim_start();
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
            if let Some(p) = extract_tokens_evaluated(&v) {
                self.reported_prompt_tokens = Some(p);
            }
            if let Some(err) = v.get("error") {
                self.done = true;
                let msg = err
                    .get("message")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("error devuelto por llama-server");
                return Some(Err(GatewayError::Backend(format!("llama-server: {msg}"))));
            }
            let is_stop = v.get("stop").and_then(serde_json::Value::as_bool) == Some(true);
            let visible = v
                .get("content")
                .and_then(serde_json::Value::as_str)
                .filter(|c| !c.is_empty())
                .and_then(|content| {
                    self.raw_bytes = self.raw_bytes.saturating_add(content.len());
                    match self.output {
                        ChatOutput::Raw => Some(content.to_string()),
                        ChatOutput::Harmony => {
                            let out = self.harmony.push(content);
                            (!out.is_empty()).then_some(out)
                        }
                    }
                });
            if is_stop {
                // Bug iter-48 corregido: drenar SIEMPRE `self.harmony.finish()`
                // aunque `visible` sea `Some(text)` para no perder cola buffeada.
                let mut combined = visible.unwrap_or_default();
                if self.output == ChatOutput::Harmony {
                    let tail = self.harmony.finish();
                    if !tail.is_empty() {
                        combined.push_str(&tail);
                    }
                }
                self.done = true;
                self.pending_usage = self.take_final_usage();
                if !combined.is_empty() {
                    return Some(Ok(StreamChunk::Delta(combined)));
                }
                return self
                    .pending_usage
                    .take()
                    .map(|(tokens_generated, prompt_tokens)| {
                        Ok(StreamChunk::Usage {
                            tokens_generated,
                            prompt_tokens,
                        })
                    });
            }
            if let Some(text) = visible {
                self.non_data_lines = 0;
                return Some(Ok(StreamChunk::Delta(text)));
            }
            self.non_data_lines = self.non_data_lines.saturating_add(1);
            if self.non_data_lines > MAX_CONSECUTIVE_NON_DATA_LINES {
                self.done = true;
                return Some(Err(GatewayError::Backend(
                    "demasiadas líneas SSE consecutivas sin contenido ni stop".into(),
                )));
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn make_iter(sse: &str, output: ChatOutput) -> LlamaStreamIter {
        let reader: Box<dyn std::io::Read + Send> = Box::new(Cursor::new(sse.as_bytes().to_vec()));
        LlamaStreamIter {
            reader: std::io::BufReader::new(reader),
            done: false,
            output,
            harmony: HarmonyStream::default(),
            reported_tokens: None,
            reported_prompt_tokens: None,
            pending_usage: None,
            raw_bytes: 0,
            non_data_lines: 0,
        }
    }

    #[test]
    fn stream_acepta_data_sin_espacio_y_estima_raw_bytes_en_harmony() {
        let raw = "<|channel|>analysis<|message|>0123456789012345678901234567890123456789";
        let sse = format!("data:{{\"content\":\"{raw}\",\"stop\":true}}\n");
        let items: Vec<_> = make_iter(&sse, ChatOutput::Harmony).collect();
        assert_eq!(items.len(), 1);
        match &items[0] {
            Ok(StreamChunk::Usage {
                tokens_generated, ..
            }) => {
                assert_eq!(
                    *tokens_generated,
                    u64::try_from(raw.len().div_ceil(4)).unwrap_or(0)
                );
            }
            other => panic!("esperado Usage por raw_bytes, got {other:?}"),
        }
    }

    #[test]
    fn stream_superficie_error_json_en_http_200() {
        let sse = "data: {\"error\":{\"message\":\"boom\"}}\n";
        let mut it = make_iter(sse, ChatOutput::Raw);
        let err = it.next().expect("un elemento").expect_err("error backend");
        assert!(matches!(err, GatewayError::Backend(_)));
    }
}
