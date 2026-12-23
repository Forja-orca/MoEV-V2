//! Compresión de la `KV` cache: `Int8` y `SplitZip` 4-bit (mandato C3).
//!
//! La `KV` cache es EL cuello de botella del prefill disagregado: dominar su
//! tamaño dominan los tiempos de transferencia (mandato REGLA 2: "comprímelo
//! y transfiérelo una vez"). El bloque de cuantización es simétrico por
//! grupos de 512 elementos con escala por bloque (half-away-from-zero,
//! saturación — mismas reglas de determinismo `S-34`/`R-3` que `moev-core`,
//! reutilizando `moev_core::int8::quantize_one`). Para 4-bit se empaquetan
//! dos nibbles por byte (`SplitZip`): valores en `[-7, 7]`, sesgo +8 por
//! nibble. El ratio exacto: `Int8` = 1 B/elem, `SplitZip` = 0,5 B/elem
//! (+ 4 B de escala por bloque de 512). Para el límite físico de la
//! cuantización agresiva ver [KIVI, arXiv 2402.02750].
//!
//! [KIVI, arXiv 2402.02750]: https://arxiv.org/abs/2402.02750

use moev_core::int8::quantize_one;
use std::fmt;

/// Elementos por bloque de cuantización (cada bloque tiene su escala f32).
pub const KV_BLOCK_ELEMS: usize = 512;

/// Codificaciones de `KV` soportadas por el `PPD`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KvEncoding {
    /// 8 bits por elemento (1 B/elem): sin pérdida perceptible en la
    /// atención (error ≤ escala/2 por bloque).
    Int8,
    /// `SplitZip` 4-bit: dos nibbles por byte (0,5 B/elem), valores en
    /// `[-7, 7]` con escala por bloque.
    SplitZip4,
}

impl KvEncoding {
    /// Elementos por byte de la parte de datos.
    #[must_use]
    pub const fn elems_per_byte(self) -> f64 {
        match self {
            Self::Int8 => 1.0,
            Self::SplitZip4 => 2.0,
        }
    }

    /// Rango cuántico simétrico: `Int8` usa `[-127, 127]`, `SplitZip4` usa
    /// `[-7, 7]`.
    #[must_use]
    pub const fn qmax(self) -> f32 {
        match self {
            Self::Int8 => 127.0,
            Self::SplitZip4 => 7.0,
        }
    }
}

impl fmt::Display for KvEncoding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Int8 => write!(f, "int8"),
            Self::SplitZip4 => write!(f, "splitzip4"),
        }
    }
}

/// Disposición de la `KV` cache del modelo de referencia: `layers` × 2
/// (`K` y `V`) × `d_kv` elementos por token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KvLayout {
    /// Número de capas del modelo.
    pub layers: u32,
    /// Dimensión `KV` por token y por capa (`GQA`: `d_kv ≤ d_model`).
    pub d_kv: u32,
}

impl KvLayout {
    /// Elementos de `KV` por token (K + V por capa).
    #[must_use]
    #[allow(clippy::cast_lossless)]
    pub const fn elems_per_token(&self) -> u64 {
        (self.layers as u64) * 2 * (self.d_kv as u64)
    }

    /// Bytes por token sin comprimir (fp16: 2 B/elem).
    #[must_use]
    #[allow(clippy::cast_lossless)]
    pub const fn bytes_per_token_fp16(&self) -> u64 {
        self.elems_per_token() * 2
    }

    /// Bytes de DATOS por token comprimidos con `enc` (sin escalas).
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn data_bytes_per_token(&self, enc: KvEncoding) -> f64 {
        let elems = self.elems_per_token() as f64;
        elems / enc.elems_per_byte()
    }

    /// Bytes EXACTOS para `tokens` tokens con `enc`, incluidas las escalas
    /// (4 B por bloque de [`KV_BLOCK_ELEMS`]) y la cabecera (1 B por blob).
    #[must_use]
    pub fn bytes_for_tokens(&self, tokens: u64, enc: KvEncoding) -> u64 {
        #[allow(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_possible_wrap
        )]
        // u64→f64 hasta 2^53 exacto (nuestros tamaños ≪); ceil→u64 de
        // valores no negativos finitos: sin truncamiento real (R-16)
        let elems = (tokens as f64 * self.elems_per_token() as f64).ceil() as u64;
        let data_bytes = match enc {
            KvEncoding::Int8 => elems,
            KvEncoding::SplitZip4 => elems.div_ceil(2),
        };
        let n_blocks = elems.div_ceil(KV_BLOCK_ELEMS as u64);
        data_bytes + n_blocks * 4 + 1
    }
}

/// Blob comprimido de `KV` (resultado de `KvCompressor::encode`).
#[derive(Debug, Clone, PartialEq)]
pub struct KvBlob {
    /// Codificación usada (para decodificar sin contexto externo).
    pub encoding: KvEncoding,
    /// Número de elementos originales.
    pub n_elems: u64,
    /// Escala f32 por bloque (una por [`KV_BLOCK_ELEMS`] elementos).
    pub scales: Vec<f32>,
    /// Datos: `Int8` → 1 byte por elemento (bit pattern de `i8`);
    /// `SplitZip4` → dos nibbles por byte (low = índice par).
    pub data: Vec<u8>,
}

/// Error de decodificación de `KV`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum KvError {
    /// El blob declara más elementos de los que sus datos contienen.
    ShortData,
    /// Codificación desconocida en el blob.
    BadEncoding,
}

impl fmt::Display for KvError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::ShortData => write!(f, "blob KV con datos más cortos que n_elems"),
            Self::BadEncoding => write!(f, "codificación KV desconocida"),
        }
    }
}

impl std::error::Error for KvError {}

/// Compresor `KV` determinista (mismo in → mismo blob, bit a bit).
#[derive(Debug, Clone, Copy)]
pub struct KvCompressor {
    encoding: KvEncoding,
}

impl KvCompressor {
    /// Compresor para la codificación dada.
    #[must_use]
    pub const fn new(encoding: KvEncoding) -> Self {
        Self { encoding }
    }

    /// Codifica `vals` (K y V intercalados o contiguos: solo importa la
    /// longitud) en un [`KvBlob`] con escala por bloque.
    // el empaquetado byte a byte ES el contrato del formato (i8↔u8 bit
    // pattern, nibbles): los casts de signo son exactos por diseño (R-16)
    /// Versión estricta de [`Self::encode`] que rechaza `NaN`/infinito antes de
    /// cuantizar (impide que `±Inf`/`NaN` eludan comprobaciones río abajo).
    ///
    /// # Errors
    /// Devuelve `Err(&'static str)` si algún elemento no es finito.
    pub fn try_encode(&self, vals: &[f32]) -> Result<KvBlob, &'static str> {
        if vals.iter().any(|v| !v.is_finite()) {
            return Err("KV contiene valores NaN o infinitos");
        }
        Ok(self.encode(vals))
    }

    #[allow(clippy::cast_sign_loss, clippy::cast_possible_wrap)]
    #[must_use]
    pub fn encode(&self, vals: &[f32]) -> KvBlob {
        let qmax = self.encoding.qmax();
        let mut scales = Vec::with_capacity(vals.len().div_ceil(KV_BLOCK_ELEMS));
        let mut qs = Vec::with_capacity(vals.len());
        for block in vals.chunks(KV_BLOCK_ELEMS) {
            let max_abs =
                block.iter().fold(
                    0.0_f32,
                    |m, v| {
                        if v.is_finite() {
                            m.max(v.abs())
                        } else {
                            m
                        }
                    },
                );
            // max_abs == 0 o no finito/subnormal → escala 1.0 (evita div/0 o flip en SplitZip4)
            let scale = if max_abs > 0.0 && max_abs.is_finite() {
                (max_abs / qmax).max(f32::MIN_POSITIVE)
            } else {
                1.0
            };
            scales.push(scale);
            let qcap: i8 = match self.encoding {
                KvEncoding::Int8 => 127,
                KvEncoding::SplitZip4 => 7,
            };
            for v in block {
                let q = quantize_one(*v, scale).clamp(-qcap, qcap);
                qs.push(q);
            }
        }
        // empaquetado por ÍNDICE DE ELEMENTO (no por bytes ya escritos):
        // SplitZip4 pone el elemento par en el nibble bajo y el impar en el
        // nibble alto del mismo byte
        let mut data = Vec::with_capacity(match self.encoding {
            KvEncoding::Int8 => qs.len(),
            KvEncoding::SplitZip4 => qs.len().div_ceil(2),
        });
        for (i, q) in qs.iter().enumerate() {
            match self.encoding {
                KvEncoding::Int8 => data.push(*q as u8),
                KvEncoding::SplitZip4 => {
                    let nib = ((*q).clamp(-7, 7) + 8) as u8 & 0x0f;
                    if i % 2 == 0 {
                        data.push(nib);
                    } else {
                        let pos = data.len() - 1;
                        data[pos] |= nib << 4;
                    }
                }
            }
        }
        KvBlob {
            encoding: self.encoding,
            n_elems: u64::try_from(vals.len()).unwrap_or(u64::MAX),
            scales,
            data,
        }
    }

    /// Decodifica el blob a f32. Inverso EXACTO de `encode` en la parte
    /// cuántica: `decode(encode(x))` es determinista bit a bit.
    ///
    /// # Errors
    /// Devuelve [`KvError::ShortData`] si los datos no alcanzan para
    /// `n_elems` (con empaquetado según la codificación) y
    /// [`KvError::BadEncoding`] si la codificación del blob no es válida.
    #[allow(
        clippy::cast_sign_loss,
        clippy::cast_possible_wrap,
        clippy::cast_precision_loss
    )]
    pub fn decode(&self, blob: &KvBlob) -> Result<Vec<f32>, KvError> {
        if blob.encoding != self.encoding {
            return Err(KvError::BadEncoding);
        }
        let needed = match blob.encoding {
            KvEncoding::Int8 => blob.n_elems,
            KvEncoding::SplitZip4 => blob.n_elems.div_ceil(2),
        };
        let expected_blocks =
            usize::try_from(blob.n_elems.div_ceil(KV_BLOCK_ELEMS as u64)).unwrap_or(usize::MAX);
        if u64::try_from(blob.data.len()).unwrap_or(u64::MAX) != needed
            || blob.scales.len() != expected_blocks
            || blob.scales.iter().any(|s| !s.is_finite() || *s <= 0.0)
        {
            return Err(KvError::ShortData);
        }
        if blob.encoding == KvEncoding::SplitZip4
            && blob.n_elems % 2 == 1
            && blob.data.last().is_some_and(|b| (b >> 4) != 0)
        {
            return Err(KvError::BadEncoding);
        }
        let mut out = Vec::with_capacity(usize::try_from(blob.n_elems).unwrap_or(0));
        let mut block_i = 0_usize;
        let mut in_block = 0_usize;
        for i in 0..blob.n_elems {
            if in_block == KV_BLOCK_ELEMS {
                block_i += 1;
                in_block = 0;
            }
            let scale = blob.scales.get(block_i).copied().unwrap_or(1.0);
            let idx = usize::try_from(i).unwrap_or(usize::MAX);
            let q_i32 = match blob.encoding {
                KvEncoding::Int8 => i32::from(blob.data[idx] as i8),
                KvEncoding::SplitZip4 => {
                    let byte = blob.data[idx / 2];
                    let nib = if idx % 2 == 0 { byte & 0x0f } else { byte >> 4 };
                    i32::from(nib) - 8
                }
            };
            // multiplicación f32 pura (sin fma): determinismo S-34; q está
            // acotado a [-127, 127] → la conversión a f32 es EXACTA (R-16)
            let v = q_i32 as f32 * scale;
            out.push(v);
            in_block += 1;
        }
        Ok(out)
    }
}
