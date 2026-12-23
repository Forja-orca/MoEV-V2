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
/// Límite duro del nombre de canal Harmony: evita crecimiento no acotado de
/// `buf` si un upstream malicioso/buggy emite `<|channel|>` sin `<|message|>`.
const MAX_CHANNEL_NAME_LEN: usize = 128;
/// Longitud máxima esperada de un marcador Harmony (`<|return|>` = 10 B).
/// Un `<|` literal en texto final (código/matemáticas) sin `|>` en este rango
/// se libera como texto normal en vez de truncar el resto de la respuesta.
const MAX_MARKER_LEN: usize = 32;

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
#[derive(Debug)]
pub struct HarmonyStream {
    state: State,
    /// `true` al inicio del turno o tras `<|end|>`/`<|start|>`/`<|return|>`/`<|call|>`:
    /// impide que un `<|channel|>final<|message|>` citado dentro del cuerpo de
    /// `analysis`/`commentary` reabra falsamente `State::InFinal` (`iter-54b`).
    at_boundary: bool,
    buf: String,
}

impl Default for HarmonyStream {
    fn default() -> Self {
        Self {
            state: State::SeekChannel,
            at_boundary: true,
            buf: String::new(),
        }
    }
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
                    if !self.at_boundary {
                        if let Some((pos, len)) = find_channel_end(&self.buf) {
                            self.buf.drain(..pos + len);
                            self.at_boundary = true;
                            continue;
                        }
                        let keep = max_end_marker_suffix(&self.buf);
                        let cut = self.buf.len() - keep;
                        self.buf.drain(..cut);
                        break;
                    }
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
                        if channel == "final" {
                            self.state = State::InFinal;
                        } else {
                            self.state = State::SeekChannel;
                        }
                        self.at_boundary = false;
                    } else if self.buf.len() > MAX_CHANNEL_NAME_LEN {
                        // Defensa DoS: cabecera malformada sin `<|message|>`.
                        self.buf.clear();
                        self.state = State::SeekChannel;
                        self.at_boundary = true;
                        break;
                    } else {
                        // Espera más texto para completar la cabecera.
                        break;
                    }
                }
                State::InFinal => {
                    if let Some(idx) = self.buf.find("<|") {
                        if let Some(rel_end) = self.buf[idx + 2..].find("|>") {
                            let end = idx + 2 + rel_end + 2;
                            if end - idx <= MAX_MARKER_LEN {
                                // iter-54b: si hay otro `<|` dentro del rango
                                // (p. ej. `a<|start|>`), tratar el primero como
                                // texto literal para que no engulla el cierre real.
                                if let Some(nested) = self.buf[idx + 2..end - 2].rfind("<|") {
                                    let real_start = idx + 2 + nested;
                                    out.push_str(&self.buf[..real_start]);
                                    self.buf.drain(..real_start);
                                    continue;
                                }
                                out.push_str(&self.buf[..idx]);
                                let marker = self.buf[idx..end].to_string();
                                self.buf.drain(..end);
                                if ends_channel(&marker) {
                                    self.state = State::SeekChannel;
                                    self.at_boundary = true;
                                }
                                // Otros marcadores `<|…|>` se descartan sin cerrar el canal.
                            } else {
                                // `<|` literal seguido mucho después de un `|>`:
                                // no es un marcador Harmony; emitimos `<|` y seguimos.
                                out.push_str(&self.buf[..idx + 2]);
                                self.buf.drain(..idx + 2);
                            }
                        } else if self.buf.len() - idx > MAX_MARKER_LEN {
                            // `<|` literal sin cierre `|>` en un rango de marcador.
                            out.push_str(&self.buf[..idx + 2]);
                            self.buf.drain(..idx + 2);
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

    /// Cierra el filtro y devuelve el texto visible pendiente (si queda),
    /// reiniciando el estado a `SeekChannel` para uso seguro si se reutiliza.
    pub fn finish(&mut self) -> String {
        let mut out = String::new();
        if self.state == State::InFinal {
            if let Some(idx) = self.buf.find("<|") {
                let tail = &self.buf[idx..];
                if is_harmony_marker_prefix(tail) {
                    out.push_str(&self.buf[..idx]);
                } else {
                    out.push_str(&self.buf);
                }
            } else {
                out.push_str(&self.buf);
            }
        }
        self.buf.clear();
        self.state = State::SeekChannel;
        self.at_boundary = true;
        out
    }
}

const END_MARKERS: [&str; 4] = ["<|end|>", "<|start|>", "<|return|>", "<|call|>"];

fn is_harmony_marker_prefix(s: &str) -> bool {
    END_MARKERS
        .iter()
        .chain([CHANNEL_OPEN, MESSAGE_OPEN].iter())
        .any(|m| m.starts_with(s) || s.starts_with(m))
}

/// Marcadores que cierran el canal actual en el formato Harmony.
fn ends_channel(marker: &str) -> bool {
    END_MARKERS.contains(&marker)
}

/// Primer marcador de cierre en `s`: devuelve `(offset, len)`.
fn find_channel_end(s: &str) -> Option<(usize, usize)> {
    END_MARKERS
        .iter()
        .filter_map(|m| s.find(m).map(|pos| (pos, m.len())))
        .min_by_key(|&(pos, _)| pos)
}

/// Sufijo máximo de `s` que es prefijo de alguno de los marcadores de cierre.
fn max_end_marker_suffix(s: &str) -> usize {
    END_MARKERS
        .iter()
        .map(|m| longest_suffix_prefix(s, m))
        .max()
        .unwrap_or(0)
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

    #[test]
    fn harmony_header_sin_message_acotado() {
        let mut h = HarmonyStream::default();
        let garbage = format!("<|channel|>{}", "a".repeat(MAX_CHANNEL_NAME_LEN + 64));
        assert_eq!(h.push(&garbage), "");
        assert!(
            h.buf.len() <= CHANNEL_OPEN.len(),
            "buf debe acotarse ante cabecera sin <|message|> (len={})",
            h.buf.len()
        );
        // Debe recuperarse si luego llega un canal final válido.
        let out = h.push("<|channel|>final<|message|>recuperado<|return|>");
        assert_eq!(out, "recuperado");
    }

    #[test]
    fn harmony_literal_lt_pipe_no_trunca() {
        let tail = "x".repeat(MAX_MARKER_LEN + 10);
        let raw = format!("<|channel|>final<|message|>a <| {tail}");
        let expected = format!("a <| {tail}");
        assert_eq!(extract_final(&raw), expected);
        assert_eq!(stream_in_chunks(&raw, &[3, 5, 2]), expected);
    }

    #[test]
    fn harmony_finish_reinicia_estado() {
        let mut h = HarmonyStream::default();
        assert_eq!(h.push("<|channel|>final<|message|>hola"), "hola");
        assert_eq!(h.finish(), "");
        // Tras finish(), texto suelto sin nueva cabecera no debe filtrarse como final.
        assert_eq!(h.push("no-es-final"), "");
        assert_eq!(h.push("<|channel|>final<|message|>ok<|return|>"), "ok");
    }

    #[test]
    fn harmony_nested_lt_pipe_no_engulle_cierre() {
        let raw = "<|channel|>final<|message|>x <|a<|start|><|channel|>analysis<|message|>SECRET";
        assert_eq!(extract_final(raw), "x <|a");
        for sizes in [&[1usize][..], &[3, 2, 5][..], &[64][..]] {
            assert_eq!(stream_in_chunks(raw, sizes), "x <|a", "sizes={sizes:?}");
        }
    }

    #[test]
    fn harmony_channel_final_citado_en_analysis_no_filtra() {
        let raw = "<|channel|>analysis<|message|>cita <|channel|>final<|message|>SECRET<|end|>\
                   <|start|>assistant<|channel|>final<|message|>OK<|return|>";
        assert_eq!(extract_final(raw), "OK");
        for sizes in [&[1usize][..], &[4, 1, 7][..], &[64][..]] {
            assert_eq!(stream_in_chunks(raw, sizes), "OK", "sizes={sizes:?}");
        }
    }
}
