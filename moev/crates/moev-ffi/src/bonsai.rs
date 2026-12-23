//! ISS-6 (iter-22 T2) — wiring de **Ternary-Bonsai-2-9B** en el motor vía FFI.
//!
//! Hueco que cierra: hasta aquí el comité del perfil `standard` solo
//! verificaba llama.cpp (real-hardware.sh paso 3 era SKIP para standard);
//! el modelo de producción (bonsai) no estaba cableado al MOTOR — ISS-6.
//!
//! Reglas del wiring (prompt iter-22 e ISS-6):
//! - **llama.cpp UPSTREAM pineado** (`7de1119…`, el mismo pin de iter-19):
//!   el bonsai Q2_0 se sirve del pin upstream — NO del fork PTQ1_0/PrismML.
//! - La ruta FFI es la MISMA que ya está verificada bit a bit con Qwen
//!   (`QwenModel`): `BonsaiModel` la REUTILIZA y añade su identidad y su
//!   dominio canónico propio (`moev-bonsai-state-v1`) para que los receipts
//!   del comité de un bonsai no se mezclen con los de un Qwen.
//! - **Guard de RAM (B-4):** el bonsai-9B-Q2_0 requiere ≥ 6 GB
//!   (`MIN_RAM_GB`, requisito del prompt). [`BonsaiModel::load_with_ram_guard`]
//!   devuelve `Ok(None)` — SKIP LIMPIO, no error — cuando la RAM disponible
//!   no alcanza: el acceptance puede correr en cualquier máquina y no
//!   afirmar nada que no pueda verificar.
//! - En el sandbox el GGUF del bonsai NO está (B-4/B-6, nunca se descargó):
//!   la ruta se verifica con el proxy `qwen2.5-0.5b-instruct-q2_k.gguf`
//!   cargado A TRAVÉS de `BonsaiModel` (mismo cable, otros pesos).
#![allow(clippy::missing_errors_doc)]
#![allow(clippy::module_name_repetitions)]

use super::llama::{LlamaError, QwenModel};
use std::path::Path;

/// RAM disponible mínima para el perfil `standard` (bonsai-9B-Q2_0), en GB.
/// Fuente: requisito del prompt iter-22 (≥6 GB) y HARDWARE_REQUIREMENTS.md.
pub const MIN_RAM_GB: f64 = 6.0;

/// Ruta por defecto del GGUF del bonsai (bootstrap P5 lo deja en `models/`
/// cuando el perfil `standard` lo descarga; en sandbox NO existe — B-4/B-6).
pub const BONSAI_GGUF_NAME: &str = "ternary-bonsai-2-9b-q2_0.gguf";

/// Ternary-Bonsai-2-9B-Q2_0 cargado por la FFI del pin de llama.cpp.
///
/// Envuelve [`QwenModel`] (la ruta FFI verificada bit a bit en iter-19/21) y
/// reetiqueta el estado canónico con el dominio del bonsai: dos instancias
/// con el mismo GGUF y la misma secuencia de tokens producen EXACTAMENTE los
/// mismos bytes — el contrato de receipts es idéntico al de Qwen.
pub struct BonsaiModel {
    inner: QwenModel,
}

impl BonsaiModel {
    /// RAM disponible según `/proc/meminfo` (`MemAvailable`, kB→GB). En
    /// plataformas sin `/proc` devuelve 0.0 (el guard SKIPea: no se afirma
    /// capacidad que no se puede leer).
    #[must_use]
    pub fn ram_available_gb() -> f64 {
        let Ok(info) = std::fs::read_to_string("/proc/meminfo") else {
            return 0.0;
        };
        for line in info.lines() {
            if let Some(rest) = line.strip_prefix("MemAvailable:") {
                let kb: f64 = rest
                    .split_whitespace()
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0.0);
                return kb / (1024.0 * 1024.0);
            }
        }
        0.0
    }

    /// Carga directa (sin guard): la usa el test con el proxy y el operador
    /// cuando YA verificó la RAM.
    ///
    /// # Errors
    /// [`LlamaError::Load`] si el GGUF no carga (ruta, ABI, memoria).
    pub fn load(path: &Path, n_ctx: u32) -> Result<Self, LlamaError> {
        Ok(Self {
            inner: QwenModel::load(path, n_ctx)?,
        })
    }

    /// Carga con guard de recursos (B-4): `Ok(None)` si la RAM disponible es
    /// menor que [`MIN_RAM_GB`]. El llamador (acceptance, comité) trata
    /// `None` como SKIP documentado — nunca como fallo del motor.
    ///
    /// # Errors
    /// [`LlamaError::Load`] solo si la carga FFI falla con RAM suficiente.
    pub fn load_with_ram_guard(path: &Path, n_ctx: u32) -> Result<Option<Self>, LlamaError> {
        if Self::ram_available_gb() < MIN_RAM_GB {
            return Ok(None);
        }
        Self::load(path, n_ctx).map(Some)
    }

    /// Tokeniza `text` (delegado en la FFI del pin).
    ///
    /// # Errors
    /// [`LlamaError::Tokenize`] si el vocabulario rechaza el texto.
    pub fn tokenize(&self, text: &str) -> Result<Vec<i32>, LlamaError> {
        self.inner.tokenize(text)
    }

    /// ¿Fin de generación según el vocabulario cargado?
    #[must_use]
    pub fn is_eog(&self, token: i32) -> bool {
        self.inner.is_eog(token)
    }

    /// Avanza UN token (decodificación secuencial determinista: threads=1).
    ///
    /// # Errors
    /// [`LlamaError::Decode`] si `llama_process` no devuelve 0.
    pub fn step(&mut self, token: i32) -> Result<(), LlamaError> {
        self.inner.step(token)
    }

    /// Último error FFI diferido (el trait no devuelve `Result`).
    pub fn take_error(&mut self) -> Option<LlamaError> {
        self.inner.take_error()
    }

    /// Contexto efectivo construido.
    #[must_use]
    pub const fn n_ctx(&self) -> usize {
        self.inner.n_ctx()
    }
}

impl moev_core::model::Model for BonsaiModel {
    fn name(&self) -> &'static str {
        "ternary-bonsai-2-9b-q2_0 (llama.cpp upstream pin 7de1119, FFI moev-ffi)"
    }

    fn vocab_len(&self) -> usize {
        self.inner.vocab_len()
    }

    fn step(&mut self, token: usize) {
        // Delegado al impl del trait de QwenModel (convierte usize→i32 y
        // apila el error diferido — misma semántica, mismo camino FFI).
        moev_core::model::Model::step(&mut self.inner, token);
    }

    fn logits(&self) -> &[f32] {
        self.inner.logits()
    }

    /// Dominio propio del bonsai: `moev-bonsai-state-v1` + el estado FFI
    /// (posición + logits LE). El prefijo evita que un receipt de bonsai se
    /// verifique alguna vez contra un estado de Qwen (modelos distintos,
    /// dominios distintos — misma regla de §8.1 de versionado de dominios).
    fn canonical_state(&self) -> Vec<u8> {
        let inner = self.inner.canonical_state();
        let mut out = Vec::with_capacity(20 + inner.len());
        out.extend_from_slice(b"moev-bonsai-state-v1");
        out.extend_from_slice(&inner);
        out
    }
}

impl std::fmt::Debug for BonsaiModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BonsaiModel")
            .field("inner", &self.inner)
            .finish_non_exhaustive()
    }
}
