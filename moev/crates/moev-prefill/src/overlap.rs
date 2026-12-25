//! Pipeline de prefill chunkizado con solapamiento cómputo/transferencia (`MUT-L4`).
//!
//! Solapa el cómputo del chunk `i + 1` con la verificación/transferencia/commit
//! del chunk `i` mediante un canal acotado de doble búfer (`sync_channel(1)`),
//! preservando el orden estricto de las hojas y una raíz Merkle RFC 6962-BLAKE3
//! idéntica bit a bit a la ejecución secuencial.
//!
//! Referencias: [Sarathi-Serve] (`arXiv:2403.02310`) y [DistServe]
//! (`arXiv:2401.09670`).
//!
//! [Sarathi-Serve]: https://arxiv.org/abs/2403.02310
//! [DistServe]: https://arxiv.org/abs/2401.09670

use moev_core::transparency::{leaf_hash, merkle_tree_hash};
use std::fmt;
use std::sync::mpsc;
use std::thread;
use std::time::Instant;

/// Errores de validación del pipeline solapado (`MUT-L4`).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum OverlapError {
    /// El pipeline exige al menos 1 chunk.
    ZeroChunks,
    /// El pipeline exige al menos 1 worker paralelo.
    ZeroWorkers,
}

impl fmt::Display for OverlapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroChunks => write!(f, "el pipeline exige n_chunks >= 1"),
            Self::ZeroWorkers => write!(f, "el pipeline exige parallel_workers >= 1"),
        }
    }
}

impl std::error::Error for OverlapError {}

/// Especificación paramétrica de un prefill por chunks con solapamiento.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverlapPipelineSpec {
    /// Número total de chunks del prompt (`>= 1`).
    pub n_chunks: usize,
    /// Workers paralelos por oleada (`>= 1`).
    pub parallel_workers: usize,
    /// Coste de cómputo por oleada en microsegundos.
    pub compute_us: u64,
    /// Coste de verificación/transferencia/commit por oleada en microsegundos.
    pub transfer_us: u64,
}

/// Predicción analítica de `TTFT` y burbuja ocultada (aritmética entera).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverlapSchedule {
    /// Oleadas necesarias (`ceil(n_chunks / parallel_workers)`).
    pub waves: u64,
    /// `TTFT` secuencial sin solape (`us`).
    pub ttft_seq_us: u64,
    /// `TTFT` con pipeline de 2 etapas (`us`).
    pub ttft_pipe_us: u64,
    /// Tiempo de burbuja eliminado (`ttft_seq_us - ttft_pipe_us`, `us`).
    pub bubble_saved_us: u64,
    /// Reducción relativa de `TTFT` en per-mille (`0..=1000`).
    pub ttft_reduction_mille: u32,
    /// Fracción del tiempo no dominante ocultada (`(waves - 1) / waves`, per-mille).
    pub bubble_hidden_mille: u32,
}

/// Resultado de ejecutar un pipeline secuencial o solapado de chunks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverlappedChunkOutcome {
    /// Total de chunks procesados y confirmados.
    pub chunks_processed: usize,
    /// Raíz Merkle RFC 6962-BLAKE3 de los commits en orden causal estricto.
    pub merkle_root: [u8; 32],
    /// Tiempo total de pared en microsegundos.
    pub elapsed_us: u64,
}

/// Calcula la planificación analítica de solapamiento para `spec`.
///
/// # Errors
/// Devuelve [`OverlapError::ZeroChunks`] o [`OverlapError::ZeroWorkers`] si
/// alguno es cero.
pub fn plan_overlap_pipeline(spec: OverlapPipelineSpec) -> Result<OverlapSchedule, OverlapError> {
    if spec.n_chunks == 0 {
        return Err(OverlapError::ZeroChunks);
    }
    if spec.parallel_workers == 0 {
        return Err(OverlapError::ZeroWorkers);
    }
    let n = u64::try_from(spec.n_chunks).unwrap_or(u64::MAX);
    let w = u64::try_from(spec.parallel_workers).unwrap_or(u64::MAX);
    let waves = n.div_ceil(w);
    let ttft_seq_us = waves.saturating_mul(spec.compute_us.saturating_add(spec.transfer_us));
    let dominant = spec.compute_us.max(spec.transfer_us);
    let ttft_pipe_us = spec
        .compute_us
        .saturating_add(waves.saturating_sub(1).saturating_mul(dominant))
        .saturating_add(spec.transfer_us);
    let bubble_saved_us = ttft_seq_us.saturating_sub(ttft_pipe_us);
    let ttft_reduction_mille = if ttft_seq_us == 0 {
        0
    } else {
        let num = u128::from(bubble_saved_us).saturating_mul(1_000);
        u32::try_from(num / u128::from(ttft_seq_us)).unwrap_or(1_000)
    };
    let bubble_hidden_mille = {
        let num = u128::from(waves.saturating_sub(1)).saturating_mul(1_000);
        u32::try_from(num / u128::from(waves)).unwrap_or(1_000)
    };
    Ok(OverlapSchedule {
        waves,
        ttft_seq_us,
        ttft_pipe_us,
        bubble_saved_us,
        ttft_reduction_mille,
        bubble_hidden_mille,
    })
}

/// Ejecuta `n_chunks` de forma secuencial: cómputo `i`, commit `i`.
///
/// # Errors
/// Devuelve [`OverlapError::ZeroChunks`] si `n_chunks == 0`.
pub fn run_sequential_chunk_pipeline<F, G>(
    n_chunks: usize,
    mut compute_fn: F,
    mut commit_fn: G,
) -> Result<OverlappedChunkOutcome, OverlapError>
where
    F: FnMut(usize) -> Vec<u8>,
    G: FnMut(usize, Vec<u8>) -> [u8; 32],
{
    if n_chunks == 0 {
        return Err(OverlapError::ZeroChunks);
    }
    let start = Instant::now();
    let mut leaves = Vec::with_capacity(n_chunks);
    for idx in 0..n_chunks {
        let payload = compute_fn(idx);
        let digest = commit_fn(idx, payload);
        leaves.push(leaf_hash(&digest));
    }
    let merkle_root = merkle_tree_hash(&leaves);
    let elapsed_us = u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX);
    Ok(OverlappedChunkOutcome {
        chunks_processed: n_chunks,
        merkle_root,
        elapsed_us,
    })
}

/// Ejecuta `n_chunks` solapando el cómputo de `i + 1` con el commit de `i`
/// mediante `std::thread::scope` y un canal acotado `sync_channel(1)`.
///
/// El orden de las hojas Merkle es idéntico al de
/// [`run_sequential_chunk_pipeline`].
///
/// # Errors
/// Devuelve [`OverlapError::ZeroChunks`] si `n_chunks == 0`.
pub fn run_overlapped_chunk_pipeline<F, G>(
    n_chunks: usize,
    mut compute_fn: F,
    mut commit_fn: G,
) -> Result<OverlappedChunkOutcome, OverlapError>
where
    F: FnMut(usize) -> Vec<u8> + Send,
    G: FnMut(usize, Vec<u8>) -> [u8; 32] + Send,
{
    if n_chunks == 0 {
        return Err(OverlapError::ZeroChunks);
    }
    let start = Instant::now();
    let (tx, rx) = mpsc::sync_channel::<(usize, Vec<u8>)>(1);
    let leaves = thread::scope(|scope| {
        let producer = scope.spawn(move || {
            for idx in 0..n_chunks {
                let payload = compute_fn(idx);
                if tx.send((idx, payload)).is_err() {
                    break;
                }
            }
        });
        let mut out = Vec::with_capacity(n_chunks);
        for (idx, payload) in rx {
            let digest = commit_fn(idx, payload);
            out.push(leaf_hash(&digest));
        }
        let _ = producer.join();
        out
    });
    let merkle_root = merkle_tree_hash(&leaves);
    let elapsed_us = u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX);
    Ok(OverlappedChunkOutcome {
        chunks_processed: leaves.len(),
        merkle_root,
        elapsed_us,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn hash_payload(idx: usize, payload: &[u8]) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"MOEV-OVERLAP-1");
        hasher.update(&u64::try_from(idx).unwrap_or(0).to_le_bytes());
        hasher.update(payload);
        *hasher.finalize().as_bytes()
    }

    #[test]
    fn overlap_model_matches_131k_32chunks_predictions() {
        let s1 = plan_overlap_pipeline(OverlapPipelineSpec {
            n_chunks: 32,
            parallel_workers: 1,
            compute_us: 29_500,
            transfer_us: 10_000,
        })
        .expect("plan W=1");
        assert_eq!(s1.waves, 32);
        assert_eq!(s1.ttft_seq_us, 1_264_000);
        assert_eq!(s1.ttft_pipe_us, 954_000);
        assert_eq!(s1.bubble_saved_us, 310_000);
        assert_eq!(s1.ttft_reduction_mille, 245);
        assert_eq!(s1.bubble_hidden_mille, 968);

        let s4 = plan_overlap_pipeline(OverlapPipelineSpec {
            n_chunks: 32,
            parallel_workers: 4,
            compute_us: 29_500,
            transfer_us: 10_000,
        })
        .expect("plan W=4");
        assert_eq!(s4.waves, 8);
        assert_eq!(s4.ttft_seq_us, 316_000);
        assert_eq!(s4.ttft_pipe_us, 246_000);
        assert_eq!(s4.bubble_saved_us, 70_000);
        assert_eq!(s4.ttft_reduction_mille, 221);
        assert_eq!(s4.bubble_hidden_mille, 875);
    }

    #[test]
    fn overlap_executor_reduces_wall_clock_ttft_and_preserves_merkle_root() {
        let n_chunks = 8;
        let compute_dur = Duration::from_millis(12);
        let commit_dur = Duration::from_millis(8);
        let seq = run_sequential_chunk_pipeline(
            n_chunks,
            |idx| {
                thread::sleep(compute_dur);
                vec![u8::try_from(idx).unwrap_or(0); 32]
            },
            |idx, payload| {
                thread::sleep(commit_dur);
                hash_payload(idx, &payload)
            },
        )
        .expect("seq");
        let pipe = run_overlapped_chunk_pipeline(
            n_chunks,
            |idx| {
                thread::sleep(compute_dur);
                vec![u8::try_from(idx).unwrap_or(0); 32]
            },
            |idx, payload| {
                thread::sleep(commit_dur);
                hash_payload(idx, &payload)
            },
        )
        .expect("pipe");
        assert_eq!(pipe.chunks_processed, n_chunks);
        assert_eq!(pipe.merkle_root, seq.merkle_root);
        // Teórico: seq = 160 ms, pipe = 104 ms (-35 %). Umbral conservador >= 18 %.
        assert!(
            pipe.elapsed_us * 100 <= seq.elapsed_us * 82,
            "reducción insuficiente: pipe={}us seq={}us",
            pipe.elapsed_us,
            seq.elapsed_us
        );
    }

    #[test]
    fn overlap_rejects_zero_chunks_or_zero_workers() {
        assert_eq!(
            plan_overlap_pipeline(OverlapPipelineSpec {
                n_chunks: 0,
                parallel_workers: 1,
                compute_us: 100,
                transfer_us: 50,
            }),
            Err(OverlapError::ZeroChunks)
        );
        assert_eq!(
            plan_overlap_pipeline(OverlapPipelineSpec {
                n_chunks: 4,
                parallel_workers: 0,
                compute_us: 100,
                transfer_us: 50,
            }),
            Err(OverlapError::ZeroWorkers)
        );
        assert_eq!(
            run_sequential_chunk_pipeline(0, |_| Vec::new(), |_, _| [0_u8; 32]),
            Err(OverlapError::ZeroChunks)
        );
        assert_eq!(
            run_overlapped_chunk_pipeline(0, |_| Vec::new(), |_, _| [0_u8; 32]),
            Err(OverlapError::ZeroChunks)
        );
    }
}
