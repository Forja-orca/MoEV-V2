//! Salida de chat (F3b): cómo se convierte el texto crudo del backend en el
//! texto visible para el cliente.
//!
//! Modos (`chat_output` en el TOML):
//! - `raw` (default): el texto de llama-server se devuelve tal cual (OLMoE,
//!   Qwen3 en modo instruct normal, …).
//! - `harmony`: los modelos gpt-oss generan el formato Harmony
//!   (`<|channel|>analysis<|message|>…<|end|><|start|>assistant<|channel|>final<|message|>respuesta`).
//!   El gateway oculta los canales internos (analysis, commentary, …) y
//!   entrega SOLO el texto del canal `final`. Los tokens generados que se
//!   contabilizan siguen siendo los REALES de llama-server (`tokens_predicted`),
//!   incluido el razonamiento oculto.
//!
//! Fail-closed: no se inventa texto. Si el modelo no llega a emitir el canal
//! `final` (p. ej. `max_tokens` agotado durante `analysis`), la respuesta es
//! vacía. En modo `raw` no se toca nada.

/// Modo de salida de chat del gateway.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChatOutput {
    /// Texto crudo de llama-server (default).
    #[default]
    Raw,
    /// Extrae solo el canal `final` del formato Harmony (gpt-oss).
    Harmony,
}

impl ChatOutput {
    /// Nombre TOML/`/health` del modo.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Raw => "raw",
            Self::Harmony => "harmony",
        }
    }

    /// Parsea el valor TOML de `chat_output`.
    ///
    /// # Errors
    /// [`crate::GatewayError::Config`] si el valor no es uno de los modos conocidos.
    pub fn parse(s: &str) -> Result<Self, crate::GatewayError> {
        match s {
            "raw" => Ok(Self::Raw),
            "harmony" => Ok(Self::Harmony),
            _ => Err(crate::GatewayError::Config(format!(
                "chat_output inválido: {s:?} (valores: \"raw\" | \"harmony\")"
            ))),
        }
    }
}

const CHANNEL_OPEN: &str = "<|channel|>";
const MESSAGE_OPEN: &str = "<|message|>";

/// Estados del filtro Harmony en streaming.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum State {
    /// Antes de un canal (preámbulo, razonamiento ya cerrado, marcadores).
    #[default]
    SeekChannel,
    /// Dentro de la cabecera `<|channel|>{nombre}` esperando `<|message|>`.
    ReadChannelName,
    /// Emitiendo el contenido del canal `final`.
    InFinal,
}

/// Filtro incremental de salida Harmony: acepta el texto en trozos de
/// cualquier tamaño (tokens sueltos, marcas partidas entre trozos) y devuelve
/// solo el texto visible del canal `final`.
#[derive(Debug, Default)]
pub struct HarmonyStream {
    state: State,
    buf: String,
}

impl HarmonyStream {
    /// Alimenta un trozo de texto del backend y devuelve el texto visible
    /// (posiblemente vacío) ya listo para el cliente.
    pub fn push(&mut self, chunk: &str) -> String {
        self.buf.push_str(chunk);
        let mut out = String::new();
        loop {
            match self.state {
                State::SeekChannel => {
                    if let Some(idx) = self.buf.find(CHANNEL_OPEN) {
                        self.buf.drain(..idx + CHANNEL_OPEN.len());
                        self.state = State::ReadChannelName;
                    } else {
                        // Descarta el preámbulo/no-final; conserva solo un sufijo
                        // que pueda ser el comienzo partido de `<|channel|>`.
                        let keep = longest_suffix_prefix(&self.buf, CHANNEL_OPEN);
                        let cut = self.buf.len() - keep;
                        self.buf.drain(..cut);
                        break;
                    }
                }
                State::ReadChannelName => {
                    if let Some(idx) = self.buf.find(MESSAGE_OPEN) {
                        let channel = self.buf[..idx].trim().to_ascii_lowercase();
                        self.buf.drain(..idx + MESSAGE_OPEN.len());
                        self.state = if channel == "final" {
                            State::InFinal
                        } else {
                            State::SeekChannel
                        };
                    } else {
                        // Espera más texto para completar la cabecera.
                        break;
                    }
                }
                State::InFinal => {
                    if let Some(idx) = self.buf.find("<|") {
                        if let Some(rel_end) = self.buf[idx + 2..].find("|>") {
                            let end = idx + 2 + rel_end + 2;
                            out.push_str(&self.buf[..idx]);
                            let marker = self.buf[idx..end].to_string();
                            self.buf.drain(..end);
                            if ends_channel(&marker) {
                                self.state = State::SeekChannel;
                            }
                            // Otros marcadores `<|…|>` se descartan sin cerrar el canal.
                        } else {
                            // Marca partida: emite lo anterior y espera el resto.
                            out.push_str(&self.buf[..idx]);
                            self.buf.drain(..idx);
                            break;
                        }
                    } else {
                        // Conserva un posible '<' final (inicio de marca partida).
                        let cut = self.buf.strip_suffix('<').map_or(self.buf.len(), str::len);
                        out.push_str(&self.buf[..cut]);
                        self.buf.drain(..cut);
                        break;
                    }
                }
            }
        }
        out
    }

    /// Cierra el filtro y devuelve el texto visible pendiente (si queda).
    pub fn finish(&mut self) -> String {
        let mut out = String::new();
        if self.state == State::InFinal {
            let cut = self.buf.find("<|").unwrap_or(self.buf.len());
            out.push_str(&self.buf[..cut]);
        }
        self.buf.clear();
        out
    }
}

/// Marcadores que cierran el canal actual en el formato Harmony.
fn ends_channel(marker: &str) -> bool {
    matches!(marker, "<|end|>" | "<|start|>" | "<|return|>" | "<|call|>")
}

/// Longitud del sufijo más largo de `s` que es prefijo de `pattern`.
fn longest_suffix_prefix(s: &str, pattern: &str) -> usize {
    let max = s.len().min(pattern.len().saturating_sub(1));
    (1..=max)
        .rev()
        .find(|&n| s.is_char_boundary(s.len() - n) && pattern.starts_with(&s[s.len() - n..]))
        .unwrap_or(0)
}

/// Extrae el texto visible del canal `final` de una respuesta Harmony.
///
/// Si el texto no trae ninguna cabecera `<|channel|>`, se devuelve tal cual
/// (no se pierde una respuesta plana de un modelo que no usa Harmony).
#[must_use]
pub fn extract_final(text: &str) -> String {
    if !text.contains(CHANNEL_OPEN) {
        return text.to_string();
    }
    let mut h = HarmonyStream::default();
    let mut out = h.push(text);
    out.push_str(&h.finish());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream_in_chunks(text: &str, sizes: &[usize]) -> String {
        let mut filter = HarmonyStream::default();
        let mut out = String::new();
        let mut rest = text;
        let mut step = 0usize;
        while !rest.is_empty() {
            let want = sizes[step % sizes.len()].max(1).min(rest.len());
            // Corta en frontera de carácter UTF-8 válida.
            let mut cut = want;
            while !rest.is_char_boundary(cut) {
                cut -= 1;
            }
            let (piece, tail) = rest.split_at(cut);
            out.push_str(&filter.push(piece));
            rest = tail;
            step += 1;
        }
        out.push_str(&filter.finish());
        out
    }

    #[test]
    fn harmony_extrae_solo_final() {
        let raw = "<|channel|>analysis<|message|>The user asks 2+2.<|end|>\
                   <|start|>assistant<|channel|>final<|message|>four";
        assert_eq!(extract_final(raw), "four");
    }

    #[test]
    fn harmony_sin_final_es_vacio() {
        let raw = "<|channel|>analysis<|message|>truncado a medias";
        assert_eq!(extract_final(raw), "");
    }

    #[test]
    fn harmony_respuesta_plana_pasa_tal_cual() {
        assert_eq!(extract_final("hola mundo"), "hola mundo");
    }

    #[test]
    fn harmony_stream_igual_que_entero_con_cualquier_troceo() {
        let raw = "<|channel|>analysis<|message|>pienso <|cosa|> y calculo<|end|>\
                   <|start|>assistant<|channel|>final<|message|>La respuesta es 4.<|return|>";
        let whole = extract_final(raw);
        assert_eq!(whole, "La respuesta es 4.");
        for sizes in [&[1usize][..], &[2, 3, 1][..], &[7][..], &[5, 1, 11, 2][..]] {
            assert_eq!(stream_in_chunks(raw, sizes), whole, "sizes={sizes:?}");
        }
    }

    #[test]
    fn harmony_stream_final_directo_sin_start() {
        let raw = "<|channel|>final<|message|>respuesta directa";
        assert_eq!(stream_in_chunks(raw, &[1]), "respuesta directa");
        assert_eq!(stream_in_chunks(raw, &[64]), "respuesta directa");
    }

    #[test]
    fn parse_chat_output() {
        assert_eq!(ChatOutput::default(), ChatOutput::Raw);
        assert_eq!(ChatOutput::parse("raw").unwrap(), ChatOutput::Raw);
        assert_eq!(ChatOutput::parse("harmony").unwrap(), ChatOutput::Harmony);
        assert!(ChatOutput::parse("xml").is_err());
    }
}
