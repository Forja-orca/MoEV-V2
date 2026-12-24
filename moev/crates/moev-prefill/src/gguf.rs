//! Lector mínimo de cabeceras `GGUF` v2/v3 (`iter-80`).
//!
//! Lee solo la cabecera (metadatos y tabla de tensores, sin tocar los pesos)
//! para que el planificador de colocación conozca el tamaño real de cada
//! tensor, la arquitectura y el reparto en shards (`split.count`/`split.no`).
//! No usa `unsafe` ni dependencias externas.
//!
//! Límites fail-closed: versión distinta de 2/3, tipo `ggml` desconocido,
//! tensor con elementos no divisibles por su bloque o cabecera truncada
//! devuelven error. Un shard ausente (`split.count > 1` y no se pasa la parte
//! 2/2) se detecta aguas arriba comparando `split.tensors.count` con los
//! tensores leídos.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufReader, Read};

/// Magia de un fichero `GGUF`.
pub const GGUF_MAGIC: [u8; 4] = *b"GGUF";
/// Máximo de tensores aceptados en una cabecera.
pub const MAX_GGUF_TENSORS: usize = 100_000;
/// Máximo de pares clave/valor de metadatos.
pub const MAX_GGUF_KV: usize = 10_000;
/// Máximo de dimensiones de un tensor.
pub const MAX_GGUF_DIMS: usize = 8;
/// Longitud máxima de una cadena de metadatos o nombre de tensor.
pub const MAX_GGUF_STRING: usize = 16 * 1024 * 1024;
/// Máximo de elementos de un array de metadatos que se materializa.
pub const MAX_GGUF_ARRAY: usize = 2_000_000;

/// Errores del lector `GGUF`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GgufError {
    /// Error de E/S o fichero truncado.
    Io(String),
    /// Magia distinta de `GGUF`.
    BadMagic,
    /// Versión no soportada (solo 2 y 3).
    UnsupportedVersion(u32),
    /// Tipo de metadato desconocido.
    BadMetaType(u32),
    /// Tipo `ggml` desconocido.
    UnsupportedTensorType(u32),
    /// Cabecera fuera de límites.
    Limit(&'static str),
    /// Tensor con tamaño incoherente.
    BadTensor(&'static str),
    /// Metadato requerido ausente o de tipo incorrecto.
    MissingMeta(&'static str),
}

impl core::fmt::Display for GgufError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Io(s) => write!(f, "GGUF E/S: {s}"),
            Self::BadMagic => write!(f, "GGUF: magia inválida"),
            Self::UnsupportedVersion(v) => write!(f, "GGUF: versión no soportada {v}"),
            Self::BadMetaType(t) => write!(f, "GGUF: tipo de metadato desconocido {t}"),
            Self::UnsupportedTensorType(t) => write!(f, "GGUF: tipo de tensor no soportado {t}"),
            Self::Limit(s) => write!(f, "GGUF: límite excedido ({s})"),
            Self::BadTensor(s) => write!(f, "GGUF: tensor inválido ({s})"),
            Self::MissingMeta(s) => write!(f, "GGUF: metadato ausente ({s})"),
        }
    }
}

impl std::error::Error for GgufError {}

/// Valor de metadato que el planificador necesita.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MetaValue {
    /// Entero sin signo.
    U64(u64),
    /// Booleano.
    Bool(bool),
    /// Cadena UTF-8.
    Str(String),
    /// Array de enteros sin signo.
    ArrayU64(Vec<u64>),
    /// Array de booleanos.
    ArrayBool(Vec<bool>),
    /// Valor presente pero no usado por el planificador.
    Other,
}

impl MetaValue {
    fn as_u64(&self) -> Option<u64> {
        match self {
            Self::U64(v) => Some(*v),
            Self::ArrayU64(v) => v.first().copied(),
            _ => None,
        }
    }
}

/// Información de reparto en shards (`split.count`/`split.no`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GgufSplit {
    /// Índice de este shard (0-based).
    pub no: u32,
    /// Número total de shards.
    pub count: u32,
    /// Tensores totales sumados en todos los shards.
    pub tensors_count: u64,
}

/// Tensor de la tabla `GGUF` (sin datos).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GgufTensor {
    /// Nombre completo (`blk.0.ffn_gate_exps.weight`, ...).
    pub name: String,
    /// Dimensiones (`ne[0]`, `ne[1]`, ...).
    pub dims: Vec<u64>,
    /// Tipo `ggml` (`GGML_TYPE_*`).
    pub ggml_type: u32,
    /// Offset relativo al inicio de la sección de datos.
    pub offset: u64,
    /// Tamaño real en bytes de los datos del tensor.
    pub n_bytes: u64,
}

/// Cabecera `GGUF` resuelta para el planificador.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GgufHeader {
    /// Versión del formato (2 o 3).
    pub version: u32,
    /// `general.architecture` (p. ej. `qwen4exp`, `qwen3moe`).
    pub architecture: String,
    /// `general.name` (o la arquitectura si falta).
    pub name: String,
    /// `<arch>.block_count`.
    pub block_count: u16,
    /// `<arch>.expert_count`.
    pub expert_count: u32,
    /// `<arch>.expert_used_count`.
    pub expert_used_count: u32,
    /// `<arch>.context_length`.
    pub context_length: Option<u32>,
    /// `<arch>.attention.head_count_kv` (primer valor si es array).
    pub head_count_kv: Option<u64>,
    /// `<arch>.attention.key_length`.
    pub key_length: Option<u64>,
    /// `<arch>.attention.value_length`.
    pub value_length: Option<u64>,
    /// `<arch>.attention.recurrent_layers` (capas SSM/DeltaNet; `false` = atención completa).
    pub recurrent_layers: Option<Vec<bool>>,
    /// `<arch>.full_attention_interval` (alternativa si no hay `recurrent_layers`).
    pub full_attention_interval: Option<u32>,
    /// `<arch>.nextn_predict_layers` (capas MTP).
    pub nextn_predict_layers: u32,
    /// `<arch>.ple.layers` (índices de capas con tabla `PLE`).
    pub ple_layers: Vec<u16>,
    /// `<arch>.ple.heads_per_ngram`.
    pub ple_heads_per_ngram: Option<u64>,
    /// `<arch>.ple.ngram_size`.
    pub ple_ngram_size: Option<u64>,
    /// Tensores de la cabecera.
    pub tensors: Vec<GgufTensor>,
    /// Reparto en shards, si el fichero lo declara.
    pub split: Option<GgufSplit>,
}

/// Tabla `(elementos_por_bloque, bytes_por_bloque)` de los tipos `ggml`
/// soportados (valores de `ggml/src/ggml-common.h` del `llama.cpp` pinado).
#[must_use]
pub const fn ggml_type_layout(ty: u32) -> Option<(u64, u64)> {
    match ty {
        0 | 26 => Some((1, 4)),      // F32, I32
        1 | 25 | 30 => Some((1, 2)), // F16, I16, BF16
        2 | 20 => Some((32, 18)),    // Q4_0, IQ4_NL
        3 => Some((32, 20)),         // Q4_1
        6 => Some((32, 22)),         // Q5_0
        7 => Some((32, 24)),         // Q5_1
        8 => Some((32, 34)),         // Q8_0
        9 => Some((32, 36)),         // Q8_1
        10 => Some((256, 84)),       // Q2_K
        11 | 21 => Some((256, 110)), // Q3_K, IQ3_S
        12 => Some((256, 144)),      // Q4_K
        13 => Some((256, 176)),      // Q5_K
        14 => Some((256, 210)),      // Q6_K
        15 => Some((256, 292)),      // Q8_K
        16 | 35 => Some((256, 66)),  // IQ2_XXS, TQ2_0
        17 => Some((256, 74)),       // IQ2_XS
        18 => Some((256, 98)),       // IQ3_XXS
        19 => Some((256, 50)),       // IQ1_S
        22 => Some((256, 82)),       // IQ2_S
        23 => Some((256, 136)),      // IQ4_XS
        24 | 43 => Some((1, 1)),     // I8, F8_E4M3
        27 | 28 => Some((1, 8)),     // I64, F64
        29 => Some((256, 56)),       // IQ1_M
        34 => Some((256, 54)),       // TQ1_0
        39 => Some((32, 17)),        // MXFP4
        40 => Some((64, 36)),        // NVFP4
        41 => Some((128, 18)),       // Q1_0
        42 => Some((64, 18)),        // Q2_0
        _ => None,
    }
}

/// Bytes por elemento (redondeado hacia arriba) de un tipo `ggml`; `None` si
/// el tipo es desconocido.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn ggml_bytes_per_element(ty: u32) -> Option<f64> {
    ggml_type_layout(ty).map(|(blck, size)| size as f64 / blck as f64)
}

/// Calcula el tamaño en bytes de un tensor a partir de sus dimensiones y tipo.
///
/// # Errors
/// Devuelve [`GgufError::UnsupportedTensorType`] o [`GgufError::BadTensor`].
pub fn ggml_tensor_bytes(dims: &[u64], ty: u32) -> Result<u64, GgufError> {
    let (blck, size) = ggml_type_layout(ty).ok_or(GgufError::UnsupportedTensorType(ty))?;
    let mut ne: u64 = 1;
    for d in dims {
        ne = ne
            .checked_mul(*d)
            .ok_or(GgufError::BadTensor("producto de dimensiones desborda"))?;
    }
    if ne == 0 || !ne.is_multiple_of(blck) {
        return Err(GgufError::BadTensor(
            "elementos no divisibles por el bloque",
        ));
    }
    let nblocks = ne / blck;
    nblocks
        .checked_mul(size)
        .ok_or(GgufError::BadTensor("tamaño de tensor desborda"))
}

fn read_exact(r: &mut impl Read, buf: &mut [u8]) -> Result<(), GgufError> {
    r.read_exact(buf).map_err(|e| GgufError::Io(e.to_string()))
}

fn rd_u8(r: &mut impl Read) -> Result<u8, GgufError> {
    let mut b = [0_u8; 1];
    read_exact(r, &mut b)?;
    Ok(b[0])
}

fn rd_u16(r: &mut impl Read) -> Result<u16, GgufError> {
    let mut b = [0_u8; 2];
    read_exact(r, &mut b)?;
    Ok(u16::from_le_bytes(b))
}

fn rd_u32(r: &mut impl Read) -> Result<u32, GgufError> {
    let mut b = [0_u8; 4];
    read_exact(r, &mut b)?;
    Ok(u32::from_le_bytes(b))
}

fn rd_u64(r: &mut impl Read) -> Result<u64, GgufError> {
    let mut b = [0_u8; 8];
    read_exact(r, &mut b)?;
    Ok(u64::from_le_bytes(b))
}

fn rd_string(r: &mut impl Read) -> Result<String, GgufError> {
    let len = usize::try_from(rd_u64(r)?).map_err(|_| GgufError::Limit("longitud de cadena"))?;
    if len > MAX_GGUF_STRING {
        return Err(GgufError::Limit("cadena de metadatos"));
    }
    let mut buf = vec![0_u8; len];
    read_exact(r, &mut buf)?;
    String::from_utf8(buf).map_err(|_| GgufError::Io("cadena UTF-8 inválida".into()))
}

fn skip_value(r: &mut impl Read, ty: u32) -> Result<(), GgufError> {
    match ty {
        0 | 1 | 7 => {
            read_exact(r, &mut [0_u8; 1])?;
        }
        2 | 3 => {
            read_exact(r, &mut [0_u8; 2])?;
        }
        4..=6 => {
            read_exact(r, &mut [0_u8; 4])?;
        }
        8 => {
            let _ = rd_string(r)?;
        }
        9 => {
            let elem = rd_u32(r)?;
            let count = rd_u64(r)?;
            if count > u64::try_from(MAX_GGUF_ARRAY * 16).unwrap_or(u64::MAX) {
                return Err(GgufError::Limit("array de metadatos"));
            }
            for _ in 0..count {
                skip_value(r, elem)?;
            }
        }
        10..=12 => {
            read_exact(r, &mut [0_u8; 8])?;
        }
        _ => return Err(GgufError::BadMetaType(ty)),
    }
    Ok(())
}

fn signed_to_meta(v: i64) -> MetaValue {
    u64::try_from(v).map_or(MetaValue::Other, MetaValue::U64)
}

fn read_meta_value(r: &mut impl Read, ty: u32) -> Result<MetaValue, GgufError> {
    match ty {
        0 => Ok(MetaValue::U64(u64::from(rd_u8(r)?))),
        1 => Ok(signed_to_meta(i64::from(i8::from_le_bytes([rd_u8(r)?])))),
        2 => Ok(MetaValue::U64(u64::from(rd_u16(r)?))),
        3 => {
            let mut b = [0_u8; 2];
            read_exact(r, &mut b)?;
            Ok(signed_to_meta(i64::from(i16::from_le_bytes(b))))
        }
        4 => Ok(MetaValue::U64(u64::from(rd_u32(r)?))),
        5 => {
            let mut b = [0_u8; 4];
            read_exact(r, &mut b)?;
            Ok(signed_to_meta(i64::from(i32::from_le_bytes(b))))
        }
        6 => {
            let mut b = [0_u8; 8];
            read_exact(r, &mut b)?;
            Ok(signed_to_meta(i64::from_le_bytes(b)))
        }
        10 => Ok(MetaValue::U64(rd_u64(r)?)),
        7 => Ok(MetaValue::Bool(rd_u8(r)? != 0)),
        8 => Ok(MetaValue::Str(rd_string(r)?)),
        9 => {
            let elem = rd_u32(r)?;
            let count = usize::try_from(rd_u64(r)?).map_err(|_| GgufError::Limit("array"))?;
            if count > MAX_GGUF_ARRAY {
                return Err(GgufError::Limit("array de metadatos"));
            }
            match elem {
                0 | 2 | 4 | 10 => {
                    let mut v = Vec::with_capacity(count);
                    for _ in 0..count {
                        let x = match elem {
                            0 => u64::from(rd_u8(r)?),
                            2 => u64::from(rd_u16(r)?),
                            4 => u64::from(rd_u32(r)?),
                            _ => rd_u64(r)?,
                        };
                        v.push(x);
                    }
                    Ok(MetaValue::ArrayU64(v))
                }
                7 => {
                    let mut v = Vec::with_capacity(count);
                    for _ in 0..count {
                        v.push(rd_u8(r)? != 0);
                    }
                    Ok(MetaValue::ArrayBool(v))
                }
                _ => {
                    for _ in 0..count {
                        skip_value(r, elem)?;
                    }
                    Ok(MetaValue::Other)
                }
            }
        }
        11 | 12 => {
            skip_value(r, ty)?;
            Ok(MetaValue::Other)
        }
        _ => Err(GgufError::BadMetaType(ty)),
    }
}

fn interesting_key(key: &str) -> bool {
    key == "general.architecture"
        || key == "general.name"
        || key.starts_with("split.")
        || key.ends_with(".block_count")
        || key.ends_with(".expert_count")
        || key.ends_with(".expert_used_count")
        || key.ends_with(".context_length")
        || key.ends_with(".attention.head_count_kv")
        || key.ends_with(".attention.key_length")
        || key.ends_with(".attention.value_length")
        || key.ends_with(".attention.recurrent_layers")
        || key.ends_with(".full_attention_interval")
        || key.ends_with(".nextn_predict_layers")
        || key.ends_with(".ple.layers")
        || key.ends_with(".ple.heads_per_ngram")
        || key.ends_with(".ple.ngram_size")
}

fn meta_u64(meta: &BTreeMap<String, MetaValue>, key: &str) -> Option<u64> {
    meta.get(key).and_then(MetaValue::as_u64)
}

/// Lee y resuelve la cabecera `GGUF` de un fichero.
///
/// # Errors
/// Devuelve [`GgufError`] si el fichero no existe, no es `GGUF` v2/v3, excede
/// los límites o tiene metadatos/tensores incoherentes.
#[allow(clippy::too_many_lines)]
pub fn read_gguf_header(path: &std::path::Path) -> Result<GgufHeader, GgufError> {
    let file = File::open(path).map_err(|e| GgufError::Io(format!("{}: {e}", path.display())))?;
    let mut r = BufReader::new(file);
    let mut magic = [0_u8; 4];
    read_exact(&mut r, &mut magic)?;
    if magic != GGUF_MAGIC {
        return Err(GgufError::BadMagic);
    }
    let version = rd_u32(&mut r)?;
    if version != 2 && version != 3 {
        return Err(GgufError::UnsupportedVersion(version));
    }
    let n_tensors = usize::try_from(rd_u64(&mut r)?).map_err(|_| GgufError::Limit("tensores"))?;
    if n_tensors > MAX_GGUF_TENSORS {
        return Err(GgufError::Limit("número de tensores"));
    }
    let n_kv = usize::try_from(rd_u64(&mut r)?).map_err(|_| GgufError::Limit("metadatos"))?;
    if n_kv > MAX_GGUF_KV {
        return Err(GgufError::Limit("número de metadatos"));
    }
    let mut meta: BTreeMap<String, MetaValue> = BTreeMap::new();
    for _ in 0..n_kv {
        let key = rd_string(&mut r)?;
        let ty = rd_u32(&mut r)?;
        if interesting_key(&key) {
            let value = read_meta_value(&mut r, ty)?;
            meta.insert(key, value);
        } else {
            skip_value(&mut r, ty)?;
        }
    }
    let mut tensors = Vec::with_capacity(n_tensors);
    for _ in 0..n_tensors {
        let name = rd_string(&mut r)?;
        if name.is_empty() || name.len() > 256 {
            return Err(GgufError::BadTensor("nombre de tensor"));
        }
        let nd = usize::try_from(rd_u32(&mut r)?).map_err(|_| GgufError::BadTensor("dims"))?;
        if nd == 0 || nd > MAX_GGUF_DIMS {
            return Err(GgufError::BadTensor("número de dimensiones"));
        }
        let mut dims = Vec::with_capacity(nd);
        for _ in 0..nd {
            dims.push(rd_u64(&mut r)?);
        }
        let ggml_type = rd_u32(&mut r)?;
        let offset = rd_u64(&mut r)?;
        let n_bytes = ggml_tensor_bytes(&dims, ggml_type)?;
        tensors.push(GgufTensor {
            name,
            dims,
            ggml_type,
            offset,
            n_bytes,
        });
    }
    let split = match (
        meta_u64(&meta, "split.count"),
        meta_u64(&meta, "split.no"),
        meta_u64(&meta, "split.tensors.count"),
    ) {
        (Some(count), Some(no), Some(tensors_count)) => Some(GgufSplit {
            no: u32::try_from(no).map_err(|_| GgufError::Limit("split.no"))?,
            count: u32::try_from(count).map_err(|_| GgufError::Limit("split.count"))?,
            tensors_count,
        }),
        _ => None,
    };
    // Un shard secundario (p. ej. la tabla n-gram PLE de Qwen4) puede contener solo
    // su tensor, con split.no > 0 y sin arquitectura ni block_count propios.
    let secondary = split.is_some_and(|s| s.no > 0);
    let architecture = match meta.get("general.architecture") {
        Some(MetaValue::Str(s)) if !s.is_empty() => s.clone(),
        _ if secondary => String::new(),
        _ => return Err(GgufError::MissingMeta("general.architecture")),
    };
    let name = match meta.get("general.name") {
        Some(MetaValue::Str(s)) if !s.is_empty() => s.clone(),
        _ if architecture.is_empty() => "ple-shard".into(),
        _ => architecture.clone(),
    };
    let block_count = match meta_u64(&meta, &format!("{architecture}.block_count")) {
        Some(v) => {
            let b = u16::try_from(v).map_err(|_| GgufError::Limit("block_count"))?;
            if b == 0 || b > 512 {
                return Err(GgufError::Limit("block_count"));
            }
            b
        }
        None if secondary => 0,
        None => return Err(GgufError::MissingMeta("block_count")),
    };
    let expert_count =
        u32::try_from(meta_u64(&meta, &format!("{architecture}.expert_count")).unwrap_or(0))
            .map_err(|_| GgufError::Limit("expert_count"))?;
    let expert_used_count =
        u32::try_from(meta_u64(&meta, &format!("{architecture}.expert_used_count")).unwrap_or(0))
            .map_err(|_| GgufError::Limit("expert_used_count"))?;
    let context_length = meta_u64(&meta, &format!("{architecture}.context_length"))
        .and_then(|v| u32::try_from(v).ok());
    let head_count_kv = meta_u64(&meta, &format!("{architecture}.attention.head_count_kv"));
    let key_length = meta_u64(&meta, &format!("{architecture}.attention.key_length"));
    let value_length = meta_u64(&meta, &format!("{architecture}.attention.value_length"));
    let recurrent_layers = match meta.get(&format!("{architecture}.attention.recurrent_layers")) {
        Some(MetaValue::ArrayBool(v)) => Some(v.clone()),
        _ => None,
    };
    let full_attention_interval =
        meta_u64(&meta, &format!("{architecture}.full_attention_interval"))
            .and_then(|v| u32::try_from(v).ok());
    let nextn_predict_layers = u32::try_from(
        meta_u64(&meta, &format!("{architecture}.nextn_predict_layers")).unwrap_or(0),
    )
    .map_err(|_| GgufError::Limit("nextn_predict_layers"))?;
    let ple_layers = match meta.get(&format!("{architecture}.ple.layers")) {
        Some(MetaValue::ArrayU64(v)) => {
            let mut out = Vec::with_capacity(v.len());
            for x in v {
                let layer = u16::try_from(*x).map_err(|_| GgufError::Limit("ple.layers"))?;
                if layer >= block_count {
                    return Err(GgufError::Limit("ple.layers"));
                }
                out.push(layer);
            }
            out
        }
        _ => Vec::new(),
    };
    let ple_heads_per_ngram = meta_u64(&meta, &format!("{architecture}.ple.heads_per_ngram"));
    let ple_ngram_size = meta_u64(&meta, &format!("{architecture}.ple.ngram_size"));
    Ok(GgufHeader {
        version,
        architecture,
        name,
        block_count,
        expert_count,
        expert_used_count,
        context_length,
        head_count_kv,
        key_length,
        value_length,
        recurrent_layers,
        full_attention_interval,
        nextn_predict_layers,
        ple_layers,
        ple_heads_per_ngram,
        ple_ngram_size,
        tensors,
        split,
    })
}

#[cfg(test)]
#[allow(clippy::cast_possible_truncation)]
mod tests {
    use super::{
        ggml_tensor_bytes, read_gguf_header, GgufError, GgufHeader, GgufTensor, MetaValue,
        GGUF_MAGIC,
    };
    use std::io::Write as _;
    use std::path::PathBuf;

    fn put_str(out: &mut Vec<u8>, s: &str) {
        out.extend_from_slice(&(s.len() as u64).to_le_bytes());
        out.extend_from_slice(s.as_bytes());
    }

    fn kv_u32(out: &mut Vec<u8>, key: &str, v: u32) {
        put_str(out, key);
        out.extend_from_slice(&4_u32.to_le_bytes());
        out.extend_from_slice(&v.to_le_bytes());
    }

    fn kv_str(out: &mut Vec<u8>, key: &str, v: &str) {
        put_str(out, key);
        out.extend_from_slice(&8_u32.to_le_bytes());
        put_str(out, v);
    }

    fn kv_i32(out: &mut Vec<u8>, key: &str, v: i32) {
        put_str(out, key);
        out.extend_from_slice(&5_u32.to_le_bytes());
        out.extend_from_slice(&v.to_le_bytes());
    }

    /// Shard PLE secundario mínimo: sin arquitectura ni `block_count`, `split.no = 1`,
    /// un solo tensor `per_layer_token_embd.weight`.
    fn synthetic_ple_shard() -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&GGUF_MAGIC);
        out.extend_from_slice(&3_u32.to_le_bytes());
        out.extend_from_slice(&1_u64.to_le_bytes()); // un tensor
        out.extend_from_slice(&3_u64.to_le_bytes()); // tres metadatos
        kv_i32(&mut out, "split.no", 1);
        kv_i32(&mut out, "split.count", 2);
        kv_i32(&mut out, "split.tensors.count", 9);
        put_str(&mut out, "per_layer_token_embd.weight");
        out.extend_from_slice(&2_u32.to_le_bytes());
        out.extend_from_slice(&4_u64.to_le_bytes());
        out.extend_from_slice(&2_u64.to_le_bytes());
        out.extend_from_slice(&0_u32.to_le_bytes()); // F32
        out.extend_from_slice(&0_u64.to_le_bytes());
        out
    }

    fn kv_bool_array(out: &mut Vec<u8>, key: &str, v: &[bool]) {
        put_str(out, key);
        out.extend_from_slice(&9_u32.to_le_bytes());
        out.extend_from_slice(&7_u32.to_le_bytes());
        out.extend_from_slice(&(v.len() as u64).to_le_bytes());
        for b in v {
            out.push(u8::from(*b));
        }
    }

    fn kv_u32_array(out: &mut Vec<u8>, key: &str, v: &[u32]) {
        put_str(out, key);
        out.extend_from_slice(&9_u32.to_le_bytes());
        out.extend_from_slice(&4_u32.to_le_bytes());
        out.extend_from_slice(&(v.len() as u64).to_le_bytes());
        for x in v {
            out.extend_from_slice(&x.to_le_bytes());
        }
    }

    /// Construye un `GGUF` v3 mínimo con dos tensores y un array ignorado.
    #[allow(clippy::too_many_lines)]
    fn synthetic_gguf() -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&GGUF_MAGIC);
        out.extend_from_slice(&3_u32.to_le_bytes());
        out.extend_from_slice(&2_u64.to_le_bytes()); // tensores
        out.extend_from_slice(&15_u64.to_le_bytes()); // metadatos
        kv_str(&mut out, "general.architecture", "qwen4exp");
        kv_str(&mut out, "general.name", "Qwen4 test");
        kv_u32(&mut out, "qwen4exp.block_count", 2);
        kv_u32(&mut out, "qwen4exp.expert_count", 256);
        kv_u32(&mut out, "qwen4exp.expert_used_count", 8);
        kv_u32(&mut out, "qwen4exp.context_length", 1_048_576);
        kv_u32(&mut out, "qwen4exp.attention.head_count_kv", 2);
        kv_u32(&mut out, "qwen4exp.attention.key_length", 256);
        kv_u32(&mut out, "qwen4exp.attention.value_length", 256);
        kv_bool_array(
            &mut out,
            "qwen4exp.attention.recurrent_layers",
            &[true, false],
        );
        kv_u32_array(&mut out, "qwen4exp.ple.layers", &[1]);
        // `split.tensors.count` real es i32 (tipo 5): debe leerse, no saltarse.
        kv_i32(&mut out, "split.no", 0);
        kv_i32(&mut out, "split.count", 2);
        kv_i32(&mut out, "split.tensors.count", 9);
        // Array ignorado (tipo cadena) para probar el salto sin materializar.
        put_str(&mut out, "tokenizer.ggml.tokens");
        out.extend_from_slice(&9_u32.to_le_bytes());
        out.extend_from_slice(&8_u32.to_le_bytes());
        out.extend_from_slice(&3_u64.to_le_bytes());
        for t in ["a", "bb", "ccc"] {
            put_str(&mut out, t);
        }
        // Tensor 1: F32 [4, 8] = 128 B.
        put_str(&mut out, "blk.0.ffn_gate_exps.weight");
        out.extend_from_slice(&2_u32.to_le_bytes());
        out.extend_from_slice(&4_u64.to_le_bytes());
        out.extend_from_slice(&8_u64.to_le_bytes());
        out.extend_from_slice(&0_u32.to_le_bytes());
        out.extend_from_slice(&0_u64.to_le_bytes());
        // Tensor 2: Q8_0 [64, 2] = 4 bloques de 34 B = 136 B.
        put_str(&mut out, "blk.1.attn_q.weight");
        out.extend_from_slice(&2_u32.to_le_bytes());
        out.extend_from_slice(&64_u64.to_le_bytes());
        out.extend_from_slice(&2_u64.to_le_bytes());
        out.extend_from_slice(&8_u32.to_le_bytes());
        out.extend_from_slice(&128_u64.to_le_bytes());
        out
    }

    fn temp_path(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("moev-gguf-{tag}-{}.gguf", std::process::id()))
    }

    fn parse_bytes(tag: &str, bytes: &[u8]) -> Result<GgufHeader, GgufError> {
        let path = temp_path(tag);
        let mut f = std::fs::File::create(&path).expect("crear temporal");
        f.write_all(bytes).expect("escribir temporal");
        drop(f);
        let res = read_gguf_header(&path);
        let _ = std::fs::remove_file(&path);
        res
    }

    #[test]
    fn gguf_v3_lee_metadatos_tensores_y_tamanos() {
        let bytes = synthetic_gguf();
        let h = parse_bytes("ok", &bytes).expect("cabecera válida");
        assert_eq!(h.version, 3);
        assert_eq!(h.architecture, "qwen4exp");
        assert_eq!(h.name, "Qwen4 test");
        assert_eq!(h.block_count, 2);
        assert_eq!(h.expert_count, 256);
        assert_eq!(h.expert_used_count, 8);
        assert_eq!(h.context_length, Some(1_048_576));
        assert_eq!(h.head_count_kv, Some(2));
        assert_eq!(h.recurrent_layers, Some(vec![true, false]));
        assert_eq!(h.ple_layers, vec![1]);
        assert_eq!(h.tensors.len(), 2);
        let t0 = &h.tensors[0];
        assert_eq!(t0.ggml_type, 0);
        assert_eq!(t0.n_bytes, 128);
        let t1 = &h.tensors[1];
        assert_eq!(t1.ggml_type, 8);
        assert_eq!(t1.n_bytes, 136);
        assert_eq!(t1.offset, 128);
        assert_eq!(
            h.split,
            Some(super::GgufSplit {
                no: 0,
                count: 2,
                tensors_count: 9
            })
        );
    }

    #[test]
    fn gguf_lee_shard_ple_secundario_sin_arquitectura() {
        let h = parse_bytes("ple-shard", &synthetic_ple_shard()).expect("shard PLE");
        assert_eq!(h.architecture, "");
        assert_eq!(h.name, "ple-shard");
        assert_eq!(h.block_count, 0);
        assert_eq!(h.tensors.len(), 1);
        assert_eq!(h.tensors[0].name, "per_layer_token_embd.weight");
        assert_eq!(h.tensors[0].n_bytes, 32);
        assert_eq!(
            h.split,
            Some(super::GgufSplit {
                no: 1,
                count: 2,
                tensors_count: 9
            })
        );
    }

    #[test]
    fn gguf_rechaza_magia_version_y_tipo_desconocido() {
        let mut bad = synthetic_gguf();
        bad[0] = b'X';
        assert_eq!(parse_bytes("magic", &bad), Err(GgufError::BadMagic));
        let mut bad = synthetic_gguf();
        bad[4..8].copy_from_slice(&9_u32.to_le_bytes());
        assert_eq!(
            parse_bytes("ver", &bad),
            Err(GgufError::UnsupportedVersion(9))
        );
        assert!(matches!(
            ggml_tensor_bytes(&[4, 4], 99),
            Err(GgufError::UnsupportedTensorType(99))
        ));
        assert!(matches!(
            ggml_tensor_bytes(&[3], 8),
            Err(GgufError::BadTensor(_))
        ));
        assert_eq!(super::ggml_type_layout(12), Some((256, 144)));
        assert_eq!(super::ggml_type_layout(39), Some((32, 17)));
        assert!(super::ggml_bytes_per_element(30).is_some_and(|b| (b - 2.0).abs() < 1e-12));
        // Truncado a mitad de cabecera.
        let bytes = synthetic_gguf();
        assert!(matches!(
            parse_bytes("trunc", &bytes[..bytes.len() / 2]),
            Err(GgufError::Io(_))
        ));
        // MetaValue auxiliar para cubrir el acceso ArrayU64.
        assert_eq!(MetaValue::ArrayU64(vec![7, 8]).as_u64(), Some(7));
        let tensor = GgufTensor {
            name: "t".into(),
            dims: vec![1],
            ggml_type: 0,
            offset: 0,
            n_bytes: 4,
        };
        assert_eq!(tensor.n_bytes, 4);
    }
}
