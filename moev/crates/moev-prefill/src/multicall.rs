//! Verificación de correctness por prefill multi-llamada (`MCP`, beta `iter-78`).
//!
//! `MCP` es el núcleo verificable de la opción «5 nodos pobres re-ejecutan el
//! prefill del transcript y comparan con el rico»: el rico compromete una
//! huella `TOPLOC` por chunk del transcript `prompt || output` en una raíz
//! Merkle RFC 6962; el reto (semilla derivada de la raíz y del receipt) abre
//! `calls` chunks; cada verificador del pool re-ejecuta el prefill
//! teacher-forced, extrae su propia huella `TOPLOC` y la compara con
//! tolerancia (`TopLocTolerance`); el pool decide por umbral estricto
//! (default `3-de-5`).
//!
//! **Alcance honesto:** este módulo implementa protocolo, compromiso Merkle,
//! muestreo determinista, comparación `TOPLOC`, recuento del pool y modelo de
//! coste corregido (`H2..H7`); se prueba de extremo a extremo con el ejecutor
//! Ring-Attention TCP sobre tensores sintéticos (`executor.rs`) y con modelos
//! de coste, **no** con pesos reales ni GPUs. No está cableado aún a los
//! receipts ni a `AUDC1` del gateway. El pool necesita los pesos (o shards:
//! `gpt-oss-20b` MXFP4 ≈ 12,1 GB → ≈ 2,42 GB/nodo en 5 nodos) y horas de
//! cómputo en contextos de 128k a 1 TFLOP/s. Tampoco detecta decoding
//! especulativo barato ni colusión de `≥ threshold` verificadores.
//!
//! Referencias: `TOPLOC` ([arXiv 2501.16007]), `VeriLLM`
//! ([arXiv 2509.24257]), prefill-forgery y commit-before-challenge
//! (`Seal, Then Sample`, [arXiv 2609.27367]; `FlashProve-Next`,
//! [arXiv 2611.33741]); límites de zkML a escala LLM (`zkLLM`,
//! [arXiv 2404.16109]).
//!
//! [arXiv 2501.16007]: https://arxiv.org/abs/2501.16007
//! [arXiv 2509.24257]: https://arxiv.org/abs/2509.24257
//! [arXiv 2609.27367]: https://arxiv.org/abs/2609.27367
//! [arXiv 2611.33741]: https://arxiv.org/abs/2611.33741
//! [arXiv 2404.16109]: https://arxiv.org/abs/2404.16109

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::suboptimal_flops
)]

use crate::chunk::MAX_CHUNK_TOKENS;
use moev_core::toploc::{
    extract_toploc, verify_toploc, TopLocProof, TopLocTolerance, MAX_TOPLOC_K,
};
use moev_core::transparency::{leaf_hash, merkle_tree_hash, InclusionProof};
use std::collections::BTreeSet;
use std::fmt;

/// Dominio de las hojas `ChunkClaim` (`MCP`).
pub const MCP_DOMAIN: &[u8] = b"MOEV-MCP-1";
/// Dominio de la selección determinista de chunks por reto.
pub const MCP_SELECT_DOMAIN: &[u8] = b"MOEV-MCP-SELECT-1";
/// Chunk por defecto de la beta multi-llamada (alineado con `H4`/`H5`).
pub const DEFAULT_MCP_CHUNK_TOKENS: u64 = 4_000;
/// Número de llamadas de verificación por defecto (5 nodos del pool).
pub const DEFAULT_MCP_CALLS: usize = 5;
/// Tamaño por defecto del pool de verificadores.
pub const DEFAULT_MCP_VERIFIERS: usize = 5;
/// Umbral por defecto del pool (`3-de-5`, mayoría estricta).
pub const DEFAULT_MCP_THRESHOLD: usize = 3;
/// `k` por defecto de la huella `TOPLOC` por chunk.
pub const DEFAULT_MCP_TOP_K: usize = 16;

/// Errores de construcción, apertura, selección o recuento de `MCP`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum McpError {
    /// Política inválida (tamaño de chunk, llamadas, umbral o `k`).
    InvalidPolicy(&'static str),
    /// Transcript vacío: no hay chunks que comprometer o abrir.
    EmptyTranscript,
    /// Diseño de chunks incoherente (índices, huecos, longitudes u overflow).
    InvalidChunkLayout(&'static str),
    /// Índice de chunk fuera de rango.
    IndexOutOfRange,
    /// La apertura no prueba pertenencia a la raíz comprometida.
    InclusionMismatch,
    /// Conjunto de votos inválido (tamaño o verificador duplicado).
    InvalidVoteSet(&'static str),
}

impl fmt::Display for McpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPolicy(msg) => write!(f, "política MCP inválida: {msg}"),
            Self::EmptyTranscript => write!(f, "transcript vacío: no hay chunks"),
            Self::InvalidChunkLayout(msg) => write!(f, "diseño de chunks inválido: {msg}"),
            Self::IndexOutOfRange => write!(f, "índice de chunk fuera de rango"),
            Self::InclusionMismatch => write!(f, "apertura MCP no pertenece a la raíz"),
            Self::InvalidVoteSet(msg) => write!(f, "votos MCP inválidos: {msg}"),
        }
    }
}

impl std::error::Error for McpError {}

/// Política de la beta multi-llamada: pool, umbral, chunk, `top-k` y tolerancia.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct McpPolicy {
    /// Tokens por chunk comprometido (`1..=MAX_CHUNK_TOKENS`).
    pub chunk_tokens: u64,
    /// Chunks abiertos/re-ejecutados por reto (`>= 1`).
    pub calls: usize,
    /// Tamaño del pool de verificadores (`>= 2`).
    pub verifiers: usize,
    /// Umbral de mayoría estricta (`threshold * 2 > verifiers`).
    pub threshold: usize,
    /// Entradas `TOPLOC` por chunk (`1..=MAX_TOPLOC_K`).
    pub top_k: usize,
    /// Tolerancia de comparación `CPU↔GPU`/cuantización (`TOPLOC`).
    pub tolerance: TopLocTolerance,
}

impl Default for McpPolicy {
    fn default() -> Self {
        Self {
            chunk_tokens: DEFAULT_MCP_CHUNK_TOKENS,
            calls: DEFAULT_MCP_CALLS,
            verifiers: DEFAULT_MCP_VERIFIERS,
            threshold: DEFAULT_MCP_THRESHOLD,
            top_k: DEFAULT_MCP_TOP_K,
            tolerance: TopLocTolerance::default(),
        }
    }
}

impl McpPolicy {
    /// Valida la política: chunk, llamadas, pool, mayoría estricta y `top-k`.
    ///
    /// # Errors
    /// [`McpError::InvalidPolicy`] si algún parámetro está fuera de rango.
    pub const fn validate(&self) -> Result<(), McpError> {
        if self.chunk_tokens == 0 || self.chunk_tokens > MAX_CHUNK_TOKENS {
            return Err(McpError::InvalidPolicy("chunk_tokens fuera de 1..=32768"));
        }
        if self.calls == 0 {
            return Err(McpError::InvalidPolicy("calls debe ser >= 1"));
        }
        if self.verifiers < 2 {
            return Err(McpError::InvalidPolicy("verifiers debe ser >= 2"));
        }
        if self.threshold < 2 || self.threshold > self.verifiers {
            return Err(McpError::InvalidPolicy("threshold fuera de 2..=verifiers"));
        }
        if self.threshold.saturating_mul(2) <= self.verifiers {
            return Err(McpError::InvalidPolicy(
                "threshold debe ser mayoría estricta (threshold*2 > verifiers)",
            ));
        }
        if self.top_k == 0 || self.top_k > MAX_TOPLOC_K {
            return Err(McpError::InvalidPolicy("top_k fuera de 1..=256"));
        }
        Ok(())
    }
}

/// Huella `TOPLOC` de un chunk del transcript, con su ventana y su índice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkClaim {
    /// Índice consecutivo del chunk (`0..chunk_count`).
    pub index: u32,
    /// Offset global del primer token del chunk.
    pub start: u64,
    /// Tokens del chunk (`1..=chunk_tokens`; el último puede ser parcial).
    pub len: u64,
    /// Huella compacta de las activaciones de salida del chunk.
    pub proof: TopLocProof,
}

impl ChunkClaim {
    /// Construye la huella de un chunk a partir de sus activaciones `f32`.
    #[must_use]
    pub fn new(index: u32, start: u64, len: u64, activations: &[f32], top_k: usize) -> Self {
        Self {
            index,
            start,
            len,
            proof: extract_toploc(activations, top_k),
        }
    }

    /// Bytes canónicos de la hoja (con dominio `MOEV-MCP-1`).
    #[must_use]
    pub fn canonical_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64 + self.proof.entries.len() * 7);
        out.extend_from_slice(MCP_DOMAIN);
        out.extend_from_slice(&self.index.to_le_bytes());
        out.extend_from_slice(&self.start.to_le_bytes());
        out.extend_from_slice(&self.len.to_le_bytes());
        out.extend_from_slice(&self.proof.dim.to_le_bytes());
        let count = u32::try_from(self.proof.entries.len()).unwrap_or(u32::MAX);
        out.extend_from_slice(&count.to_le_bytes());
        for entry in &self.proof.entries {
            out.extend_from_slice(&entry.index.to_le_bytes());
            out.push(entry.sign);
            out.push(entry.exp);
            out.push(entry.mantissa_hi);
        }
        out.extend_from_slice(&self.proof.digest);
        out
    }

    /// Hash de hoja RFC 6962 (`BLAKE3(0x00 || canonical_bytes)`).
    #[must_use]
    pub fn leaf_hash(&self) -> [u8; 32] {
        leaf_hash(&self.canonical_bytes())
    }
}

/// Compromiso Merkle del transcript completo (`chunk_count` hojas `ChunkClaim`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceCommitment {
    /// Tokens totales del transcript comprometido (`prompt || output`).
    pub transcript_tokens: u64,
    /// Tokens por chunk (el último puede ser parcial).
    pub chunk_tokens: u64,
    /// Número de chunks comprometidos.
    pub chunk_count: u32,
    /// Raíz Merkle RFC 6962 sobre los hashes de hoja de los chunks.
    pub root: [u8; 32],
}

impl TraceCommitment {
    /// Construye el compromiso desde los chunks en orden y valida el diseño
    /// contiguo (`index` consecutivo, `start` acumulado, `len <= chunk_tokens`).
    ///
    /// # Errors
    /// [`McpError::EmptyTranscript`], [`McpError::InvalidPolicy`] o
    /// [`McpError::InvalidChunkLayout`].
    pub fn from_claims(claims: &[ChunkClaim], chunk_tokens: u64) -> Result<Self, McpError> {
        if claims.is_empty() {
            return Err(McpError::EmptyTranscript);
        }
        if chunk_tokens == 0 || chunk_tokens > MAX_CHUNK_TOKENS {
            return Err(McpError::InvalidPolicy("chunk_tokens fuera de 1..=32768"));
        }
        let mut expected_start = 0_u64;
        for (pos, claim) in claims.iter().enumerate() {
            if usize::try_from(claim.index).ok() != Some(pos) {
                return Err(McpError::InvalidChunkLayout(
                    "índices de chunk no consecutivos",
                ));
            }
            if claim.start != expected_start {
                return Err(McpError::InvalidChunkLayout(
                    "start de chunk no coincide con el offset acumulado",
                ));
            }
            if claim.len == 0 || claim.len > chunk_tokens {
                return Err(McpError::InvalidChunkLayout(
                    "len de chunk fuera de 1..=chunk_tokens",
                ));
            }
            expected_start = expected_start
                .checked_add(claim.len)
                .ok_or(McpError::InvalidChunkLayout("overflow de tokens"))?;
        }
        let leaves: Vec<[u8; 32]> = claims.iter().map(ChunkClaim::leaf_hash).collect();
        let root = merkle_tree_hash(&leaves);
        let chunk_count = u32::try_from(claims.len())
            .map_err(|_| McpError::InvalidChunkLayout("demasiados chunks"))?;
        Ok(Self {
            transcript_tokens: expected_start,
            chunk_tokens,
            chunk_count,
            root,
        })
    }

    /// `true` si la ventana del chunk encaja con la geometría comprometida.
    #[must_use]
    pub fn chunk_layout_ok(&self, claim: &ChunkClaim) -> bool {
        let idx = u64::from(claim.index);
        idx < u64::from(self.chunk_count)
            && claim.start == idx.saturating_mul(self.chunk_tokens)
            && claim.len > 0
            && claim.len <= self.chunk_tokens
    }
}

/// Apertura de un chunk: la hoja y su ruta de auditoría hacia la raíz.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkOpening {
    /// Hoja abierta por el rico.
    pub claim: ChunkClaim,
    /// Ruta de auditoría RFC 6962 desde la hoja a la raíz.
    pub audit_path: Vec<[u8; 32]>,
}

impl ChunkOpening {
    /// Verifica que la hoja y su ruta reconstruyen la raíz del compromiso.
    #[must_use]
    pub fn verify(&self, commitment: &TraceCommitment) -> bool {
        if !commitment.chunk_layout_ok(&self.claim) {
            return false;
        }
        let proof = InclusionProof {
            leaf_index: u64::from(self.claim.index),
            tree_size: u64::from(commitment.chunk_count),
            audit_path: self.audit_path.clone(),
        };
        proof
            .verify_leaf_hash(&self.claim.leaf_hash(), &commitment.root)
            .is_ok()
    }
}

const fn largest_pow2_lt(n: usize) -> usize {
    let mut k = 1_usize;
    while k < n - k {
        k <<= 1;
    }
    k
}

fn build_audit_path(leaves: &[[u8; 32]], idx: usize) -> Vec<[u8; 32]> {
    if leaves.len() <= 1 {
        return Vec::new();
    }
    let k = largest_pow2_lt(leaves.len());
    if idx < k {
        let mut path = build_audit_path(&leaves[..k], idx);
        path.push(merkle_tree_hash(&leaves[k..]));
        path
    } else {
        let mut path = build_audit_path(&leaves[k..], idx - k);
        path.push(merkle_tree_hash(&leaves[..k]));
        path
    }
}

/// Selecciona `calls` índices distintos de chunk de forma determinista a
/// partir de `root` y `receipt_hash` (reto verificable por ambas partes).
///
/// # Errors
/// [`McpError::EmptyTranscript`] si `n_chunks == 0` o
/// [`McpError::InvalidPolicy`] si `calls == 0` o `n_chunks > u32::MAX`.
pub fn select_chunks(
    root: &[u8; 32],
    receipt_hash: &[u8; 32],
    calls: usize,
    n_chunks: usize,
) -> Result<Vec<u32>, McpError> {
    if n_chunks == 0 {
        return Err(McpError::EmptyTranscript);
    }
    if calls == 0 {
        return Err(McpError::InvalidPolicy("calls debe ser >= 1"));
    }
    if n_chunks > u32::MAX as usize {
        return Err(McpError::InvalidPolicy("demasiados chunks"));
    }
    let take = calls.min(n_chunks);
    let mut pool: Vec<u32> = (0..n_chunks)
        .map(|i| u32::try_from(i).unwrap_or(u32::MAX))
        .collect();
    let mut out = Vec::with_capacity(take);
    for step in 0..take {
        let mut hasher = blake3::Hasher::new();
        hasher.update(MCP_SELECT_DOMAIN);
        hasher.update(root);
        hasher.update(receipt_hash);
        hasher.update(&(step as u64).to_le_bytes());
        let digest = hasher.finalize();
        let mut buf = [0_u8; 8];
        buf.copy_from_slice(&digest.as_bytes()[..8]);
        let remaining = pool.len();
        let offset = usize::try_from(u64::from_le_bytes(buf) % remaining as u64).unwrap_or(0);
        out.push(pool.swap_remove(offset));
    }
    Ok(out)
}

/// Abre los `indices` seleccionados y verifica cada apertura contra
/// `commitment`. El conjunto de `claims` debe reconstruir exactamente el
/// compromiso.
///
/// # Errors
/// [`McpError::InclusionMismatch`] si los claims no reconstruyen el
/// compromiso o una apertura no verifica; [`McpError::IndexOutOfRange`] si un
/// índice no existe.
pub fn open_chunks(
    claims: &[ChunkClaim],
    commitment: &TraceCommitment,
    indices: &[u32],
) -> Result<Vec<ChunkOpening>, McpError> {
    let rebuilt = TraceCommitment::from_claims(claims, commitment.chunk_tokens)?;
    if rebuilt.root != commitment.root
        || rebuilt.chunk_count != commitment.chunk_count
        || rebuilt.transcript_tokens != commitment.transcript_tokens
    {
        return Err(McpError::InclusionMismatch);
    }
    let leaves: Vec<[u8; 32]> = claims.iter().map(ChunkClaim::leaf_hash).collect();
    let mut out = Vec::with_capacity(indices.len());
    for &index in indices {
        let pos = usize::try_from(index).map_err(|_| McpError::IndexOutOfRange)?;
        let Some(claim) = claims.get(pos) else {
            return Err(McpError::IndexOutOfRange);
        };
        if claim.index != index {
            return Err(McpError::InvalidChunkLayout(
                "claim no coincide con el índice pedido",
            ));
        }
        let opening = ChunkOpening {
            claim: claim.clone(),
            audit_path: build_audit_path(&leaves, pos),
        };
        if !opening.verify(commitment) {
            return Err(McpError::InclusionMismatch);
        }
        out.push(opening);
    }
    Ok(out)
}

/// Voto de un verificador del pool tras re-ejecutar su prefill asignado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerifierVote {
    /// Identificador estable del verificador en el pool.
    pub verifier_id: u32,
    /// `true` si todas sus huellas comparadas quedaron dentro de tolerancia.
    pub accepted: bool,
    /// Solapamiento mínimo observado en per-mille (diagnóstico).
    pub overlap_mille: u32,
}

/// Resultado del recuento del pool multi-llamada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpVerdict {
    /// Alcanzó el umbral de votos aceptados.
    Accepted,
    /// Alcanzó el umbral de votos que detectaron mismatch.
    Mismatch,
    /// Ningún lado alcanzó el umbral (pool incompleto o dividido).
    Inconclusive,
}

/// Recuenta los votos del pool con mayoría estricta (`threshold * 2 > verifiers`).
///
/// # Errors
/// [`McpError::InvalidPolicy`] o [`McpError::InvalidVoteSet`].
pub fn tally_pool(votes: &[VerifierVote], policy: &McpPolicy) -> Result<McpVerdict, McpError> {
    policy.validate()?;
    if votes.len() != policy.verifiers {
        return Err(McpError::InvalidVoteSet(
            "el número de votos debe ser igual a verifiers",
        ));
    }
    let mut seen = BTreeSet::new();
    for vote in votes {
        if !seen.insert(vote.verifier_id) {
            return Err(McpError::InvalidVoteSet("verifier_id duplicado"));
        }
    }
    let accepted = votes.iter().filter(|v| v.accepted).count();
    let rejected = votes.len() - accepted;
    if accepted >= policy.threshold {
        Ok(McpVerdict::Accepted)
    } else if rejected >= policy.threshold {
        Ok(McpVerdict::Mismatch)
    } else {
        Ok(McpVerdict::Inconclusive)
    }
}

/// Compara las activaciones re-ejecutadas por un verificador con la huella
/// `TOPLOC` comprometida por el rico. Devuelve `(aceptado, overlap_mille)`.
#[must_use]
pub fn verify_claim_activations(
    claim: &ChunkClaim,
    activations: &[f32],
    policy: &McpPolicy,
) -> (bool, u32) {
    let candidate = extract_toploc(activations, policy.top_k);
    let result = verify_toploc(&claim.proof, &candidate, policy.tolerance);
    (result.accepted, result.overlap_mille)
}

/// Modelo de coste del prefill para `gpt-oss-20b` y la beta multi-llamada.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PrefillCostModel {
    /// Parámetros activos por token (`gpt-oss-20b`: 3,6e9).
    pub p_active: f64,
    /// Capas (`24`).
    pub layers: u32,
    /// Dimensión del modelo (`2880`).
    pub d_model: u32,
    /// Cabezas `KV` (`8`).
    pub n_kv_heads: u32,
    /// Dimensión de cabeza (`64`).
    pub head_dim: u32,
}

/// FLOPs y fracción de atención de un chunk/transcript.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChunkCost {
    /// FLOPs lineales/FFN `2 · P_active · T`.
    pub linear_flops: f64,
    /// FLOPs de atención causal `2 · L · d · T²` o completa `4 · L · d · T²`.
    pub attention_flops: f64,
    /// Suma `linear + atención`.
    pub total_flops: f64,
    /// Fracción de la atención sobre el total (`0..=1`).
    pub attention_fraction: f64,
}

impl PrefillCostModel {
    /// Perfil `gpt-oss-20b` usado en `MULTI_CALL_PREFILL.md`.
    #[must_use]
    pub const fn gpt_oss_20b() -> Self {
        Self {
            p_active: 3.6e9,
            layers: 24,
            d_model: 2880,
            n_kv_heads: 8,
            head_dim: 64,
        }
    }

    /// FLOPs lineales/FFN: `2 · P_active · T`.
    #[must_use]
    pub fn linear_flops(&self, tokens: u64) -> f64 {
        2.0 * self.p_active * tokens as f64
    }

    /// FLOPs de atención (`causal=true`: ≈ mitad de la matriz, `2·L·d·T²`).
    #[must_use]
    pub fn attention_flops(&self, tokens: u64, causal: bool) -> f64 {
        let factor = if causal { 2.0 } else { 4.0 };
        let t = tokens as f64;
        factor * f64::from(self.layers) * f64::from(self.d_model) * t * t
    }

    /// Coste completo (lineal + atención) de un prefill de `tokens`.
    #[must_use]
    pub fn chunk_cost(&self, tokens: u64, causal: bool) -> ChunkCost {
        let linear_flops = self.linear_flops(tokens);
        let attention_flops = self.attention_flops(tokens, causal);
        let total_flops = linear_flops + attention_flops;
        let attention_fraction = if total_flops > 0.0 {
            attention_flops / total_flops
        } else {
            0.0
        };
        ChunkCost {
            linear_flops,
            attention_flops,
            total_flops,
            attention_fraction,
        }
    }

    /// Bytes de `KV` por token en `Q4` (`0,5 B/valor`, `K` + `V`).
    #[must_use]
    pub fn kv_bytes_per_token_q4(&self) -> u64 {
        u64::from(self.layers) * 2 * u64::from(self.n_kv_heads) * u64::from(self.head_dim) / 2
    }

    /// Bytes de `KV` `Q4` para `tokens`.
    #[must_use]
    pub fn kv_bytes_q4(&self, tokens: u64) -> u64 {
        self.kv_bytes_per_token_q4().saturating_mul(tokens)
    }

    /// Segundos de `calls` prefills completos de `tokens` a `throughput_flops`.
    #[must_use]
    pub fn multicall_seconds(
        &self,
        tokens: u64,
        calls: usize,
        throughput_flops: f64,
        causal: bool,
    ) -> f64 {
        let total = self.chunk_cost(tokens, causal).total_flops * calls as f64;
        total / throughput_flops.max(1.0)
    }
}

/// Fracción de cobertura `prompt / (prompt + generado)` (`H2`).
#[must_use]
pub fn audit_coverage_ratio(prompt_tokens: u64, generated_tokens: u64) -> f64 {
    let total = prompt_tokens.saturating_add(generated_tokens);
    if total == 0 {
        0.0
    } else {
        prompt_tokens as f64 / total as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::executor::{run_tcp_ring_prefill, KvChunk, TensorChunk};
    use crate::kv::KvEncoding;

    fn synth_activations(n: usize, seed: u64) -> Vec<f32> {
        let mut state = seed;
        (0..n)
            .map(|_| {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                let unit = ((state >> 33) as f32) / (1_u32 << 31) as f32;
                (unit - 1.0) * 4.0
            })
            .collect()
    }

    fn synth_chunks(n_chunks: usize, len: usize, top_k: usize) -> Vec<ChunkClaim> {
        (0..n_chunks)
            .map(|i| {
                let acts = synth_activations(len * 8, 7 + i as u64);
                ChunkClaim::new(
                    u32::try_from(i).expect("idx"),
                    (i * len) as u64,
                    len as u64,
                    &acts,
                    top_k,
                )
            })
            .collect()
    }

    fn qkv(rank: usize, start: usize, seq: usize, d_head: usize) -> (TensorChunk, KvChunk) {
        let small = |seed: u64| -> Vec<f32> {
            synth_activations(seq * d_head, seed)
                .into_iter()
                .map(|x| x * 0.05)
                .collect()
        };
        let q = TensorChunk::new(rank, start, seq, d_head, small(100 + rank as u64)).expect("q");
        let k = TensorChunk::new(rank, start, seq, d_head, small(200 + rank as u64)).expect("k");
        let v = TensorChunk::new(rank, start, seq, d_head, small(300 + rank as u64)).expect("v");
        (q, KvChunk { k, v })
    }

    #[test]
    fn mcp_modelo_de_coste_h2_h4_h5_h6_h7() {
        let model = PrefillCostModel::gpt_oss_20b();
        assert!((audit_coverage_ratio(131_072, 500) - 0.996_200).abs() < 1e-6);

        // 5 × 131.072: 4.7186 PFLOP lineales = 4.718,6 s = 78,64 min a 1 TFLOP/s.
        let linear_5x131k = 5.0 * model.linear_flops(131_072);
        assert!((linear_5x131k / 1e12 - 4.718_592e3).abs() < 1e-3);
        let seconds_linear = model.multicall_seconds(131_072, 5, 1e12, false);
        assert!(seconds_linear > 4_700.0);
        // Con atención causal el coste real es mayor (71,6 % de atención).
        let causal = model.chunk_cost(131_072, true);
        assert!(causal.attention_fraction > 0.71);
        let secs_causal = model.multicall_seconds(131_072, 5, 1e12, true);
        assert!((secs_causal - 16_593.3).abs() < 1.0);
        assert!((secs_causal / 60.0 - 276.555).abs() < 0.01);
        // Atención completa: 83,4 % y ≈ 7,91 h para 5 llamadas.
        let full = model.chunk_cost(131_072, false);
        assert!(full.attention_fraction > 0.83);
        let secs_full = model.multicall_seconds(131_072, 5, 1e12, false);
        assert!((secs_full / 3_600.0 - 7.907_7).abs() < 0.01);

        // H4: 5 × 4.000 → 144 TFLOP lineales (144 s a 1 TFLOP/s); con atención
        // causal el total sube a ≈ 155,06 s.
        let h4_linear = 5.0 * model.linear_flops(4_000);
        assert!((h4_linear / 1e12 - 144.0).abs() < 1e-9);
        let h4_causal = model.multicall_seconds(4_000, 5, 1e12, true);
        assert!((h4_causal - 155.06).abs() < 0.05);

        // H5: 5 × 2.000 → 72 TFLOP (72 s); 4.000 en 1 llamada → 28,8 TFLOP
        // (28,8 s a 1 TFLOP/s; 4,8 s a 6 TFLOP/s).
        let h5 = 5.0 * model.linear_flops(2_000);
        assert!((h5 / 1e12 - 72.0).abs() < 1e-9);
        let h5_single = model.linear_flops(4_000);
        assert!((h5_single / 1e12 - 28.8).abs() < 1e-9);
        assert!((h5_single / 6e12 - 4.8).abs() < 1e-9);

        // H6: KV Q4 = 12.288 B/token; 131.072 tokens = 1.611 GB = 1,50 GiB.
        assert_eq!(model.kv_bytes_per_token_q4(), 12_288);
        let kv = model.kv_bytes_q4(131_072);
        assert_eq!(kv, 1_610_612_736);
        assert!((kv as f64 / 1e9 - 1.610_612_736).abs() < 1e-9);
        assert!((kv as f64 / 1_073_741_824.0 - 1.5).abs() < 1e-12);
    }

    #[test]
    fn mcp_politica_mayoria_estricta_y_votos() {
        let policy = McpPolicy::default();
        policy.validate().expect("default válido");
        assert_eq!(policy.threshold, 3);
        assert_eq!(policy.verifiers, 5);

        let mut bad = policy;
        bad.threshold = 2;
        assert!(matches!(bad.validate(), Err(McpError::InvalidPolicy(_))));
        let mut bad2 = policy;
        bad2.top_k = 0;
        assert!(bad2.validate().is_err());
        let mut bad3 = policy;
        bad3.chunk_tokens = MAX_CHUNK_TOKENS + 1;
        assert!(bad3.validate().is_err());

        let vote = |id, accepted| VerifierVote {
            verifier_id: id,
            accepted,
            overlap_mille: if accepted { 1_000 } else { 0 },
        };
        let all_ok = [
            vote(1, true),
            vote(2, true),
            vote(3, true),
            vote(4, true),
            vote(5, true),
        ];
        assert_eq!(
            tally_pool(&all_ok, &policy).expect("tally"),
            McpVerdict::Accepted
        );
        let three_bad = [
            vote(1, true),
            vote(2, true),
            vote(3, false),
            vote(4, false),
            vote(5, false),
        ];
        assert_eq!(
            tally_pool(&three_bad, &policy).expect("tally"),
            McpVerdict::Mismatch
        );
        // Pool par 4 con umbral 3: 2-2 es Inconclusive (sin doble quórum).
        let mut even = policy;
        even.verifiers = 4;
        even.threshold = 3;
        even.validate().expect("4-de-3 válido");
        let tied = [vote(1, true), vote(2, true), vote(3, false), vote(4, false)];
        assert_eq!(
            tally_pool(&tied, &even).expect("tally"),
            McpVerdict::Inconclusive
        );
        let dup = [
            vote(1, true),
            vote(1, true),
            vote(3, true),
            vote(4, true),
            vote(5, true),
        ];
        assert!(tally_pool(&dup, &policy).is_err());
        assert!(tally_pool(&all_ok[..4], &policy).is_err());
    }

    #[test]
    fn mcp_seleccion_determinista_unica_y_sensible() {
        let root = [0x11_u8; 32];
        let receipt = [0x22_u8; 32];
        let a = select_chunks(&root, &receipt, 5, 33).expect("select");
        let b = select_chunks(&root, &receipt, 5, 33).expect("select");
        assert_eq!(a, b);
        assert_eq!(a.len(), 5);
        let mut uniq = a.clone();
        uniq.sort_unstable();
        uniq.dedup();
        assert_eq!(uniq.len(), 5);
        assert!(a.iter().all(|&i| i < 33));
        let other = select_chunks(&root, &[0x23_u8; 32], 5, 33).expect("select");
        assert_ne!(a, other);
        let all = select_chunks(&root, &receipt, 99, 3).expect("select");
        assert_eq!(all.len(), 3);
        let mut sorted = all;
        sorted.sort_unstable();
        assert_eq!(sorted, vec![0, 1, 2]);
        assert!(select_chunks(&root, &receipt, 0, 3).is_err());
        assert!(select_chunks(&root, &receipt, 1, 0).is_err());
    }

    #[test]
    fn mcp_merkle_apertura_y_manipulacion() {
        let policy = McpPolicy::default();
        for n in 1_usize..=7 {
            let claims = synth_chunks(n, 4, policy.top_k);
            let commitment = TraceCommitment::from_claims(&claims, 4).expect("commit");
            assert_eq!(commitment.chunk_count, u32::try_from(n).expect("n"));
            assert_eq!(commitment.transcript_tokens, (n * 4) as u64);
            let all: Vec<u32> = (0..n).map(|i| u32::try_from(i).expect("i")).collect();
            let openings = open_chunks(&claims, &commitment, &all).expect("open");
            for (idx, opening) in openings.iter().enumerate() {
                assert!(opening.verify(&commitment), "n={n} idx={idx}");
            }
        }
        let claims = synth_chunks(5, 4, policy.top_k);
        let commitment = TraceCommitment::from_claims(&claims, 4).expect("commit");
        let openings = open_chunks(&claims, &commitment, &[0, 4]).expect("open");
        // Manipular la hoja rompe la inclusión.
        let mut malo = openings[1].clone();
        malo.claim.len += 1;
        assert!(!malo.verify(&commitment));
        // Manipular la ruta rompe la inclusión.
        malo = openings[0].clone();
        malo.audit_path[0][0] ^= 0x55;
        assert!(!malo.verify(&commitment));
        // Índice fuera de rango.
        assert_eq!(
            open_chunks(&claims, &commitment, &[5]),
            Err(McpError::IndexOutOfRange)
        );
        // Otro compromiso no valida la apertura.
        let mut otro = commitment;
        otro.root[0] ^= 1;
        assert!(!openings[0].verify(&otro));
        // Diseño inválido: hueco, índice no consecutivo, len 0, len > chunk.
        let mut gap = claims.clone();
        gap[2].start += 1;
        assert!(matches!(
            TraceCommitment::from_claims(&gap, 4),
            Err(McpError::InvalidChunkLayout(_))
        ));
        let mut bad_idx = claims.clone();
        bad_idx[1].index = 7;
        assert!(TraceCommitment::from_claims(&bad_idx, 4).is_err());
        let mut zero = claims.clone();
        zero[0].len = 0;
        assert!(TraceCommitment::from_claims(&zero, 4).is_err());
        assert!(matches!(
            TraceCommitment::from_claims(&claims, 3),
            Err(McpError::InvalidChunkLayout(_))
        ));
        assert_eq!(
            TraceCommitment::from_claims(&[], 4),
            Err(McpError::EmptyTranscript)
        );
    }

    #[test]
    fn mcp_toploc_detecta_activacion_alterada() {
        let policy = McpPolicy::default();
        let acts = synth_activations(256, 99);
        let claim = ChunkClaim::new(0, 0, 4, &acts, policy.top_k);
        let (ok, overlap) = verify_claim_activations(&claim, &acts, &policy);
        assert!(ok);
        assert_eq!(overlap, 1_000);
        // Alteración grande (escala x2): cambia exponentes fuera de tolerancia.
        let altered: Vec<f32> = acts.iter().map(|v| v * 2.0).collect();
        let (ok_bad, _) = verify_claim_activations(&claim, &altered, &policy);
        assert!(!ok_bad);
        // Vector vacío: no coincide la dimensión.
        let (ok_empty, _) = verify_claim_activations(&claim, &[], &policy);
        assert!(!ok_empty);
    }

    #[test]
    fn mcp_ring_recheck_real_detecta_bloque_alterado() {
        let policy = McpPolicy::default();
        let g = 5_usize;
        let seq = 2_usize;
        let d_head = 8_usize;
        let mut queries = Vec::with_capacity(g);
        let mut kvs = Vec::with_capacity(g);
        for rank in 0..g {
            let (q, kv) = qkv(rank, rank * seq, seq, d_head);
            queries.push(q);
            kvs.push(kv);
        }
        let report =
            run_tcp_ring_prefill(queries.clone(), kvs.clone(), true, Some(KvEncoding::Int8))
                .expect("ring honesto");
        assert_eq!(report.outputs.len(), g);
        let claims: Vec<ChunkClaim> = report
            .outputs
            .iter()
            .enumerate()
            .map(|(i, out)| {
                ChunkClaim::new(
                    u32::try_from(i).expect("idx"),
                    (i * seq) as u64,
                    seq as u64,
                    out,
                    policy.top_k,
                )
            })
            .collect();
        let commitment = TraceCommitment::from_claims(&claims, seq as u64).expect("commit");
        let indices = select_chunks(&commitment.root, &[0xAB; 32], 5, 5).expect("select");
        let openings = open_chunks(&claims, &commitment, &indices).expect("open");
        assert_eq!(openings.len(), 5);
        for opening in &openings {
            assert!(opening.verify(&commitment));
        }
        // Re-ejecución honesta (mismos tensores): todas las huellas pasan.
        let honest =
            run_tcp_ring_prefill(queries.clone(), kvs.clone(), true, Some(KvEncoding::Int8))
                .expect("ring honesto 2");
        for (i, out) in honest.outputs.iter().enumerate() {
            let (ok, _) = verify_claim_activations(&claims[i], out, &policy);
            assert!(ok, "chunk honesto {i} debe pasar");
        }
        // Bloque KV alterado en el nodo 2 (K=0 → atención uniforme, V=40):
        // la comparación de activaciones debe detectarlo.
        let mut bad_kvs = kvs;
        bad_kvs[2].k.data.fill(0.0);
        bad_kvs[2].v.data.fill(40.0);
        let bad = run_tcp_ring_prefill(queries, bad_kvs, true, Some(KvEncoding::Int8))
            .expect("ring alterado");
        let rejected = bad
            .outputs
            .iter()
            .enumerate()
            .filter(|(i, out)| !verify_claim_activations(&claims[*i], out, &policy).0)
            .count();
        assert!(rejected >= 1, "el bloque KV alterado debe detectarse");
    }
}
