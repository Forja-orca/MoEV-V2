//! Plantillas de chat (F3): cómo se convierten los `messages` OpenAI en el
//! prompt que recibe el backend.
//!
//! Modos (`chat_template` en el TOML):
//! - `llama-server` (default): el gateway pide a llama-server
//!   `/apply-template` que renderice con la plantilla del propio GGUF
//!   (`tokenizer.chat_template`). Sirve para modelos cuya plantilla viene
//!   bien incrustada (Qwen3, gpt-oss, …).
//! - `olmo`: plantilla OLMo Instruct implementada aquí, byte a byte igual a
//!   la que renderiza llama-server `/apply-template` con la plantilla oficial
//!   de `allenai/OLMoE-1B-7B-0924-Instruct` (`tokenizer_config.json` →
//!   `chat_template`): `bos_token` (`<|endoftext|>`) + por mensaje
//!   `<|system|>\n{content}\n` | `<|user|>\n{content}\n` |
//!   `<|assistant|>\n{content}<|endoftext|>\n` y, si el último mensaje no es
//!   `assistant`, el prompt de generación `<|assistant|>\n`.
//! - `flatten`: sin plantilla (contrato F1, solo diagnóstico).

use crate::backend::ChatMessage;
use crate::error::GatewayError;

/// Plantilla de chat usada para construir el prompt del backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChatTemplate {
    /// Renderiza llama-server con la plantilla del GGUF (`/apply-template`).
    #[default]
    LlamaServer,
    /// Plantilla OLMo Instruct (allenai OLMoE-1B-7B-0924-Instruct).
    Olmo,
    /// Sin plantilla (F1): marcadores `### role:` (solo diagnóstico).
    Flatten,
}

impl ChatTemplate {
    /// Nombre TOML/`/health` del modo.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LlamaServer => "llama-server",
            Self::Olmo => "olmo",
            Self::Flatten => "flatten",
        }
    }

    /// Parsea el valor TOML de `chat_template`.
    ///
    /// # Errors
    /// [`GatewayError::Config`] si el valor no es uno de los modos conocidos.
    pub fn parse(s: &str) -> Result<Self, GatewayError> {
        match s {
            "llama-server" => Ok(Self::LlamaServer),
            "olmo" => Ok(Self::Olmo),
            "flatten" => Ok(Self::Flatten),
            _ => Err(GatewayError::Config(format!(
                "chat_template inválido: {s:?} (valores: \"llama-server\" | \"olmo\" | \"flatten\")"
            ))),
        }
    }
}

/// `bos_token` oficial de OLMoE-1B-7B-0924-Instruct.
pub const OLMO_BOS: &str = "<|endoftext|>";

/// Renderiza la plantilla OLMo Instruct (ver módulo).
///
/// # Errors
/// [`GatewayError::InvalidRequest`] si `messages` está vacío o hay un rol
/// distinto de `system`/`user`/`assistant` (fail-closed: no se inventa una
/// plantilla para roles desconocidos).
pub fn render_olmo(msgs: &[ChatMessage]) -> Result<String, GatewayError> {
    if msgs.is_empty() {
        return Err(GatewayError::InvalidRequest(
            "messages no puede estar vacío".into(),
        ));
    }
    let mut s = String::from(OLMO_BOS);
    let last = msgs.len() - 1;
    for (i, m) in msgs.iter().enumerate() {
        match m.role.as_str() {
            "system" => {
                s.push_str("<|system|>\n");
                s.push_str(&m.content);
                s.push('\n');
            }
            "user" => {
                s.push_str("<|user|>\n");
                s.push_str(&m.content);
                s.push('\n');
            }
            "assistant" => {
                s.push_str("<|assistant|>\n");
                s.push_str(&m.content);
                s.push_str(OLMO_BOS);
                s.push('\n');
            }
            other => {
                return Err(GatewayError::InvalidRequest(format!(
                    "rol no soportado por la plantilla olmo: {other:?} \
                     (válidos: system, user, assistant)"
                )));
            }
        }
        if i == last && m.role != "assistant" {
            s.push_str("<|assistant|>\n");
        }
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(role: &str, content: &str) -> ChatMessage {
        ChatMessage {
            role: role.into(),
            content: content.into(),
        }
    }

    #[test]
    fn olmo_un_turno_usuario() {
        let p = render_olmo(&[msg("user", "Hola")]).unwrap();
        // Byte a byte igual a llama-server /apply-template con el GGUF Instruct.
        assert_eq!(p, "<|endoftext|><|user|>\nHola\n<|assistant|>\n");
    }

    #[test]
    fn olmo_multiturno_con_sistema() {
        let p = render_olmo(&[
            msg("system", "Eres breve."),
            msg("user", "Hola"),
            msg("assistant", "¡Hola!"),
            msg("user", "¿Colores primarios?"),
        ])
        .unwrap();
        // Byte a byte igual a llama-server /apply-template con el GGUF Instruct.
        assert_eq!(
            p,
            "<|endoftext|><|system|>\nEres breve.\n<|user|>\nHola\n\
             <|assistant|>\n¡Hola!<|endoftext|>\n<|user|>\n¿Colores primarios?\n<|assistant|>\n"
        );
    }

    #[test]
    fn olmo_ultimo_assistant_sin_prompt_generacion() {
        let p = render_olmo(&[msg("user", "Hola"), msg("assistant", "Hi")]).unwrap();
        assert_eq!(
            p,
            "<|endoftext|><|user|>\nHola\n<|assistant|>\nHi<|endoftext|>\n"
        );
    }

    #[test]
    fn olmo_vacio_y_rol_desconocido_fallan() {
        assert!(matches!(
            render_olmo(&[]),
            Err(GatewayError::InvalidRequest(_))
        ));
        assert!(matches!(
            render_olmo(&[msg("tool", "x")]),
            Err(GatewayError::InvalidRequest(_))
        ));
    }

    #[test]
    fn parse_modos() {
        assert_eq!(ChatTemplate::default(), ChatTemplate::LlamaServer);
        assert_eq!(ChatTemplate::parse("olmo").unwrap(), ChatTemplate::Olmo);
        assert_eq!(
            ChatTemplate::parse("llama-server").unwrap(),
            ChatTemplate::LlamaServer
        );
        assert_eq!(
            ChatTemplate::parse("flatten").unwrap(),
            ChatTemplate::Flatten
        );
        assert!(ChatTemplate::parse("chatml").is_err());
    }
}
