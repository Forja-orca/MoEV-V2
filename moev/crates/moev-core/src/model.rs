//! Modelo TinyMoE del fixture de Fase 1 y tokens de referencia (§3.3 v1.1).
//!
//! Diseño S-34/R-15: los pesos canónicos del master son los valores
//! DEQUANTIZADOS de la cuantización Int8 con escala fija 0,01 — así el camino
//! cuantizado reproduce el master bit a bit (dequant(quant(w)) == w por
//! construcción) y la igualdad con la referencia densa es una propiedad real,
//! no probabilística. El draft (Some(bits)) cuantiza MÁS grueso: solo afecta
//! a α (aceptación), nunca a la corrección (el comité verifica contra el
//! master).
//!
//! `mul_add` EXPLÍCITO en las funciones compartidas de las rutas (R-15,
//! evolucionado por ADR-014): ambas rutas (master/especulativa y densa) usan
//! EXACTAMENTE las mismas funciones, y el fma explícito está CORRECTAMENTE
//! REDONDEADO en toda ISA (`fmadd` en aarch64; `fmaf` de libm en x86_64 sin
//! FMA3 — ambos definidos por IEEE con resultado único) → producto punto bit
//! a bit idéntico entre arquitecturas. Sin fma explícito, el backend contrae
//! mul+add en FMA SEGÚN LA ISA (medido en iter-21 T1: x86_64 vs aarch64 bajo
//! QEMU divergen desde el receipt 000) y los receipts dejan de ser portables.
//!
//! **Trait [`Model`] (iter-19 T1):** superficie uniforme del motor para el
//! comité. `TinyModel` lo implementa con su estado μ interno; el modelo REAL
//! (`moev_ffi::llama::QwenModel`, feature `llama` de moev-ffi, llama.cpp
//! pineado) lo implementa con su KV cache. El contrato de receipts es el
//! mismo para ambos: `canonical_state()` = bytes canónicos del estado, y
//! `greedy_token()` = la MISMA regla de argmax estable en ambas rutas.

// El trait `Model` y `ModelConfig` repiten el nombre del módulo `model` —
// allow cosmético con el mismo justificativo de verify.rs (D-19).
#![allow(clippy::module_name_repetitions)]

/// Configuración del modelo de prueba.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelConfig {
    /// Capas del transformer simulado (slabs del comité).
    pub layers: usize,
    /// Dimensión del estado μ.
    pub d_model: usize,
    /// Tamaño de vocabulario.
    pub vocab: usize,
    /// Escala Int8 declarada (S-34).
    pub scale: f32,
}

impl ModelConfig {
    /// Fixture `TinyMoE`: 4 capas, d=8, vocab=64, escala 0,01.
    #[must_use]
    pub const fn tiny() -> Self {
        Self {
            layers: 4,
            d_model: 8,
            vocab: 64,
            scale: 0.01,
        }
    }
}

/// Trait del motor (iter-19 T1): lo implementan `TinyModel` y el modelo real.
///
/// El modelo real llega vía FFI de llama.cpp (`moev_ffi::llama::QwenModel`).
/// El comité emite receipts sobre `canonical_state()` y decide tokens con
/// `greedy_token()` — la MISMA interfaz para el modelo de juguete y el real.
pub trait Model {
    /// Identificador canónico del modelo (entra en logs, no en receipts:
    /// el receipt es sobre el estado, no sobre el nombre — B2).
    fn name(&self) -> &'static str;

    /// Tamaño del vocabulario (nº de logits por paso).
    fn vocab_len(&self) -> usize;

    /// Avanza UN token: actualiza el estado interno y deja disponibles los
    /// logits del siguiente paso en [`Model::logits`].
    fn step(&mut self, token: usize);

    /// Logits del último [`Model::step`] (vacíos antes del primero).
    fn logits(&self) -> &[f32];

    /// Bytes canónicos del estado actual (`out_root` de receipts). Para
    /// `TinyModel`: serialización LE del estado μ. Para el modelo real:
    /// dominio `moev-qwen-state-v1` + posición + logits LE.
    fn canonical_state(&self) -> Vec<u8>;

    /// Token greedy: argmax ESTABLE sobre los logits (misma función en
    /// ambas rutas — `moev_core::int8::stable_argmax`, empates → menor índice).
    fn greedy_token(&self) -> usize {
        crate::int8::stable_argmax(self.logits())
    }
}

/// Modelo de prueba: pesos por capa + embedding + unembedding.
#[derive(Debug, Clone)]
pub struct TinyModel {
    /// Semilla de origen (para reconstruir el master canónico del draft).
    pub seed: Vec<u8>,
    /// Configuración.
    pub config: ModelConfig,
    /// Pesos por capa (`d_model` × `d_model`), valores canónicos.
    pub weights: Vec<Vec<Vec<f32>>>,
    /// Sesgos por capa.
    pub biases: Vec<Vec<f32>>,
    /// Embedding de tokens (`vocab` × `d_model`).
    pub embedding: Vec<Vec<f32>>,
    /// Unembedding (`vocab` × `d_model`) para logits.
    pub unembedding: Vec<Vec<f32>>,
    /// Estado μ interno (arranca en 0,5 — §3.3).
    state: Vec<f32>,
    /// Logits del último paso del trait.
    last_logits: Vec<f32>,
}

impl TinyModel {
    /// Construye el modelo desde una semilla. Con `quant_bits = None` el
    /// modelo ES el master canónico (pesos = dequant(quant(w, 0,01))). Con
    /// `Some(bits)` (draft) los pesos se cuantizan a esa resolución gruesa.
    #[must_use]
    pub fn from_seed(seed: &[u8], config: ModelConfig, quant_bits: Option<u8>) -> Self {
        let stream = blake3::Hasher::new_derive_key("moev-model-v1")
            .update(seed)
            .finalize();
        let mut gen = ByteStream {
            state: stream.as_bytes().to_owned(),
            pos: 0,
        };
        let d = config.d_model;
        let mk = |gen: &mut ByteStream, n: usize| -> Vec<f32> {
            (0..n).map(|_| gen.next_f32()).collect()
        };
        let mut weights = Vec::with_capacity(config.layers);
        let mut biases = Vec::with_capacity(config.layers);
        for _ in 0..config.layers {
            let w: Vec<Vec<f32>> = (0..d)
                .map(|_| {
                    let row = mk(&mut gen, d);
                    canon(&row, config.scale, quant_bits)
                })
                .collect();
            let b = canon(&mk(&mut gen, d), config.scale, quant_bits);
            weights.push(w);
            biases.push(b);
        }
        let embedding: Vec<Vec<f32>> = (0..config.vocab)
            .map(|_| canon(&mk(&mut gen, d), config.scale, quant_bits))
            .collect();
        let unembedding: Vec<Vec<f32>> = (0..config.vocab)
            .map(|_| canon(&mk(&mut gen, d), config.scale, quant_bits))
            .collect();
        Self {
            seed: seed.to_vec(),
            config,
            weights,
            biases,
            embedding,
            unembedding,
            state: vec![0.5_f32; d],
            last_logits: Vec::new(),
        }
    }

    /// Forward de UNA capa (compartida por todas las rutas — R-15):
    /// `y[j] = relu(Σ_i W[j][i]·x[i] + b[j]) + x[j]` (residual).
    #[must_use]
    pub fn layer_forward(&self, layer: usize, input: &[f32]) -> Vec<f32> {
        let w = &self.weights[layer];
        let b = &self.biases[layer];
        input
            .iter()
            .enumerate()
            .map(|(j, _)| {
                // fma explícito (ADR-014): correctly-rounded en toda ISA —
                // sin él el backend contrae mul+add según la arquitectura.
                let mut dot = 0.0_f32;
                for (wij, xi) in w[j].iter().zip(input.iter()) {
                    dot = wij.mul_add(*xi, dot);
                }
                relu(dot + b[j]) + input[j]
            })
            .collect()
    }

    /// Forward completo (todas las capas) — logits sobre el vocabulario.
    #[must_use]
    pub fn forward_logits(&self, state: &[f32]) -> Vec<f32> {
        let mut h = state.to_vec();
        for l in 0..self.config.layers {
            h = self.layer_forward(l, &h);
        }
        self.unembedding
            .iter()
            .map(|row| {
                // fma explícito (ADR-014) — igual que layer_forward.
                let mut dot = 0.0_f32;
                for (a, b) in row.iter().zip(h.iter()) {
                    dot = a.mul_add(*b, dot);
                }
                dot
            })
            .collect()
    }

    /// Actualiza el estado μ con un token (compartida por rutas — R-15).
    #[must_use]
    pub fn apply_token(&self, state: &[f32], token_idx: usize) -> Vec<f32> {
        let emb = &self.embedding[token_idx % self.config.vocab];
        state
            .iter()
            .zip(emb.iter())
            .map(|(s, e)| s.mul_add(0.75_f32, *e)) // fma explícito (ADR-014)
            .collect()
    }
}

impl Model for TinyModel {
    fn name(&self) -> &'static str {
        "tinymoe-4x8-v1"
    }

    fn vocab_len(&self) -> usize {
        self.config.vocab
    }

    fn step(&mut self, token: usize) {
        self.state = Self::apply_token(self, &self.state, token);
        self.last_logits = Self::forward_logits(self, &self.state);
    }

    fn logits(&self) -> &[f32] {
        &self.last_logits
    }

    fn canonical_state(&self) -> Vec<u8> {
        serialize_f32(&self.state)
    }
}

/// Valores canónicos: master = dequant(quant(w, 0,01)); draft = cuantización
/// gruesa a `bits` bits. `None` = sin draft (devuelve el canonico Int8 master).
fn canon(values: &[f32], scale: f32, quant_bits: Option<u8>) -> Vec<f32> {
    quant_bits.map_or_else(
        || {
            let t = crate::int8::Tensor::quantize_with_scale(1, 0, 0, values, values.len(), scale)
                .expect("valores finitos");
            t.dequantize()
        },
        |bits| {
            let shift = u32::from(bits.clamp(1, 16) - 1);
            let levels = f32::from((1_u16 << shift) - 1).max(1.0);
            let s = 1.0 / levels;
            values
                .iter()
                .map(|v| {
                    let q = crate::int8::quantize_one(*v, s);
                    let lim = i8::try_from((1_u16 << shift).saturating_sub(1).min(127))
                        .unwrap_or(127);
                    f32::from(q.clamp(-lim, lim)) * s
                })
                .collect()
        },
    )
}

/// `ReLU` determinista.
const fn relu(x: f32) -> f32 {
    if x > 0.0 {
        x
    } else {
        0.0
    }
}

/// Serialización fija de un estado f32 (LE) — misma convención LE que
/// `verify::serialize_int8`, que CUANTIZA a Int8 antes de hashear (ADR-014):
/// el estado es arch-idéntico gracias al fma explícito y la cuantización
/// añade la tolerancia declarada del spec para hardware heterogéneo.
pub(crate) fn serialize_f32(state: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(state.len() * 4);
    for v in state {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

pub use crate::int8::stable_argmax;

/// Generador determinista de bytes desde el hash de la semilla.
struct ByteStream {
    state: [u8; 32],
    pos: usize,
}

impl ByteStream {
    fn next_f32(&mut self) -> f32 {
        if self.pos + 4 > self.state.len() {
            let next = blake3::hash(&self.state).as_bytes().to_owned();
            self.state = next;
            self.pos = 0;
        }
        let word = u32::from_le_bytes(
            self.state[self.pos..self.pos + 4]
                .try_into()
                .expect("ventana de 4 B"),
        );
        self.pos += 4;
        // iter-63 (P1 fix): word >> 8 es un entero de 24 bits [0, 2^24 - 1],
        // NO de 16 bits. Dividir por u16::MAX saturaba ~99,3 % de pesos a +1,27.
        #[allow(clippy::cast_precision_loss)]
        {
            (word >> 8) as f32 / 16_777_215.0_f32 - 0.5_f32
        }
    }
}
