//! `moev-prefill` — el prefill como núcleo de `MoEV` `v1.2` (mandato C1–C5).
//!
//! La física manda: el prefill es compute-bound y paralelizable por chunks;
//! el decode es memory-bound y secuencial. Este crate modela e implementa la
//! pieza nueva: `PPD` (Pool de Prefill Distribuido) — chunking del prompt,
//! ring attention entre nodos del grupo, compresión de la `KV` cache
//! (`Int8` / `SplitZip` 4-bit) y transferencia paralela al comité de decode
//! o al cliente. El modelo de coste es determinista (semilla fija) para que
//! los benchmarks de `bench-prefill` sean reproducibles bit a bit.
//!
//! Referencias normativas (todas verificadas en la iteración v1.2):
//! ring attention ([arXiv 2310.01889]), atención distribuida
//! ([DistFlashAttn, arXiv 2310.03294]), disagregación prefill/decode con
//! goodput ([DistServe, arXiv 2401.09670]), `KV`-centric ([Mooncake,
//! arXiv 2407.00079]), 2-bit KV ([KIVI, arXiv 2402.02750]) y la PR de
//! llama.cpp `#27058` (`server: add disaggregated prompt prefill over RPC`,
//! ABIERTA a fecha de esta iteración, sin merge).
//!
//! [arXiv 2310.01889]: https://arxiv.org/abs/2310.01889
//! [DistFlashAttn, arXiv 2310.03294]: https://arxiv.org/abs/2310.03294
//! [DistServe, arXiv 2401.09670]: https://arxiv.org/abs/2401.09670
//! [Mooncake, arXiv 2407.00079]: https://arxiv.org/abs/2407.00079
//! [KIVI, arXiv 2402.02750]: https://arxiv.org/abs/2402.02750

pub mod adaptive;
pub mod chunk;
pub mod executor;
pub mod gguf;
pub mod kv;
pub mod multicall;
pub mod overlap;
pub mod placement;
pub mod ring;
pub mod sched;
pub mod sim;
pub mod transfer;

pub use adaptive::{
    simulate_adaptive_decode, AdaptiveBScheduler, AdaptiveSimResult, AlphaTracker,
    MUT_L2_DECAY_MILLE, MUT_L2_INITIAL_ALPHA_MILLE, MUT_L2_K_DRAFTS, MUT_L2_TARGET_TOKENS,
    MUT_L2_TOLERANCE_PERMILLE,
};
pub use chunk::{ChunkError, ChunkPlan};
pub use executor::{
    monolithic_attention, run_tcp_ring_prefill, KvChunk, OnlineSoftmaxState, PrimaSchedulePlan,
    RingExecReport, TensorChunk,
};
pub use gguf::{
    ggml_bytes_per_element, ggml_tensor_bytes, ggml_type_layout, read_gguf_header, GgufError,
    GgufHeader, GgufSplit, GgufTensor, MetaValue, GGUF_MAGIC,
};
pub use kv::{KvBlob, KvCompressor, KvEncoding, KvLayout};
pub use multicall::{
    audit_coverage_ratio, open_chunks, select_chunks, tally_pool, verify_claim_activations,
    ChunkClaim, ChunkCost, ChunkOpening, McpError, McpPolicy, McpVerdict, PrefillCostModel,
    TraceCommitment, VerifierVote, DEFAULT_MCP_CALLS, DEFAULT_MCP_CHUNK_TOKENS,
    DEFAULT_MCP_THRESHOLD, DEFAULT_MCP_TOP_K, DEFAULT_MCP_VERIFIERS,
};
pub use overlap::{
    plan_overlap_pipeline, run_overlapped_chunk_pipeline, run_sequential_chunk_pipeline,
    OverlapError, OverlapPipelineSpec, OverlapSchedule, OverlappedChunkOutcome,
};
pub use placement::{
    cost_inputs, llama_server_args, plan_intranode, summarize_model, verify_plan, ModelSummary,
    NodeBudget, PlanError, MIB, MOE_CACHE_STEP_MIB, PLE_ROWS_PER_TOKEN,
};
pub use ring::{RingPlan, DEFAULT_D_KV, DEFAULT_D_MODEL, DEFAULT_LAYERS, DEFAULT_P_ACTIVE};
pub use sched::{assign_lpt, NodeClass, NodeSpec};
pub use sim::{ModelConfig, NetConfig, PoolSpec, SimResult, SimulateError, DEFAULT_SEED};
pub use transfer::TransferPlan;

/// Versión del diseño de prefill (`v1.2`) para trazabilidad en receipts/bench.
pub const PREFILL_DESIGN_VERSION: &str = "v1.2-prefill-nucleo";
