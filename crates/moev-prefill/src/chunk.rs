//! Chunking del prompt para el `PPD` (mandato C2).
//!
//! Un prompt de `LL` tokens se divide en chunks de `CC` tokens (por defecto
//! 8K, configurable hasta 32K). Los chunks son la unidad de asignación del
//! scheduler: cada uno se procesa en un nodo (o grupo) del pool y produce su
//! bloque de `KV`. La suma de las longitudes SIEMPRE es `LL` (invariante
//! probado con proptest), el último chunk es parcial y ningún chunk excede
//! `CC`.

use std::fmt;

/// Tamaño de chunk por defecto: 8192 tokens (mandato C2: 8K–32K).
pub const DEFAULT_CHUNK_TOKENS: u64 = 8192;

/// Tamaño máximo admitido de chunk (32K tokens).
pub const MAX_CHUNK_TOKENS: u64 = 32768;

/// Errores de construcción del plan de chunks.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ChunkError {
    /// El prompt está vacío: no hay nada que prefilar.
    EmptyPrompt,
    /// El tamaño de chunk es cero o excede [`MAX_CHUNK_TOKENS`].
    BadChunkSize(u64),
}

impl fmt::Display for ChunkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::EmptyPrompt => write!(f, "prompt vacío: el prefill no tiene trabajo"),
            Self::BadChunkSize(cs) => {
                write!(
                    f,
                    "tamaño de chunk inválido: {cs} (0 o > {MAX_CHUNK_TOKENS})"
                )
            }
        }
    }
}

impl std::error::Error for ChunkError {}

/// Un chunk del prompt: ventana causal `[start, start + len)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    /// Token inicial del chunk (0-based).
    pub start: u64,
    /// Número de tokens del chunk (≤ tamaño configurado).
    pub len: u64,
}

/// Plan de chunks completo para un prompt.
///
/// Determinista: mismo prompt y mismo tamaño producen el mismo plan (se
/// compara por igualdad en los tests de reproducibilidad del benchmark).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkPlan {
    prompt_len: u64,
    chunk_size: u64,
    chunks: Vec<Chunk>,
}

impl ChunkPlan {
    /// Construye el plan: `n = ceil(LL/CC)` chunks, el último parcial.
    ///
    /// # Errors
    /// Devuelve [`ChunkError::EmptyPrompt`] si `prompt_len == 0` y
    /// [`ChunkError::BadChunkSize`] si `chunk_size` es 0 o excede
    /// [`MAX_CHUNK_TOKENS`].
    pub fn new(prompt_len: u64, chunk_size: u64) -> Result<Self, ChunkError> {
        if prompt_len == 0 {
            return Err(ChunkError::EmptyPrompt);
        }
        if chunk_size == 0 || chunk_size > MAX_CHUNK_TOKENS {
            return Err(ChunkError::BadChunkSize(chunk_size));
        }
        let n_chunks = prompt_len.div_ceil(chunk_size);
        let mut chunks = Vec::with_capacity(usize::try_from(n_chunks).unwrap_or(usize::MAX));
        let mut start = 0;
        while start < prompt_len {
            let len = (prompt_len - start).min(chunk_size);
            chunks.push(Chunk { start, len });
            start += len;
        }
        Ok(Self {
            prompt_len,
            chunk_size,
            chunks,
        })
    }

    /// Número de chunks = `ceil(LL/CC)`.
    #[must_use]
    pub fn n_chunks(&self) -> u64 {
        u64::try_from(self.chunks.len()).unwrap_or(u64::MAX)
    }

    /// Longitud total del prompt (`LL`).
    #[must_use]
    pub const fn prompt_len(&self) -> u64 {
        self.prompt_len
    }

    /// Tamaño configurado del chunk (`CC`).
    #[must_use]
    pub const fn chunk_size(&self) -> u64 {
        self.chunk_size
    }

    /// El chunk `i` (orden causal), o `None` fuera de rango.
    #[must_use]
    pub fn chunk(&self, i: usize) -> Option<&Chunk> {
        self.chunks.get(i)
    }

    /// Itera los chunks en orden causal (0..n).
    pub fn iter(&self) -> impl Iterator<Item = &Chunk> {
        self.chunks.iter()
    }

    /// Longitud de los chunks de 0..i (para atención causal acumulada).
    /// Coste O(i); el scheduler la usa para el coste incremental de cada
    /// chunk (atención sobre el contexto ya prefiliado).
    #[must_use]
    pub fn ctx_before(&self, i: usize) -> u64 {
        self.chunks.iter().take(i).map(|c| c.len).sum::<u64>()
    }
}
