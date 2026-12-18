//! Simulador determinista de extremo a extremo del `PPD` (mandato C2/C3 y
//! métricas `TTFT`).
//!
//! Modelo declarado (SUPUESTOS `S-46`): pool voluntario heterogéneo con
//! mezcla fija por semilla; modelo de referencia `MoEV-Ref-M2` (`MoE` con
//! 2.0e9 parámetros activos por token, 32 capas, `d_kv` 1024); red con RTT
//! uniforme y ancho de banda por clase de nodo o uniforme (criterio del
//! mandato). El tiempo total de contexto (`TTFT` de contexto) se compone de:
//!
//! 1. `prefill_wall_s` — cómputo del nodo más lento con trabajo (max, no suma:
//!    los chunks corren en paralelo);
//! 2. `ring_comm_s` — anillo de `KV` por grupo (cota superior sin solapado y
//!    cota inferior con solapamiento perfecto);
//! 3. `kv_transfer_s` — entrega paralela de la `KV` comprimida
//!    ([Mooncake] como referencia de transferencia `KV`-centric);
//! 4. un RTT final de agregación al comité de decode o cliente.
//!
//! Todo es determinista con semilla fija: dos ejecuciones con la misma
//! semilla producen los mismos bits (propiedad probada).
//!
//! [Mooncake]: https://arxiv.org/abs/2407.00079

use crate::chunk::ChunkPlan;
use crate::kv::{KvEncoding, KvLayout};
use crate::ring::{
    attention_flops, weights_flops, RingPlan, DEFAULT_D_KV, DEFAULT_D_MODEL, DEFAULT_LAYERS,
    DEFAULT_P_ACTIVE,
};
use crate::sched::{assign_het, NodeClass, NodeSpec};
use crate::transfer::TransferPlan;
use std::fmt;

/// Semilla por defecto de TODOS los benchmarks (reproducibilidad).
pub const DEFAULT_SEED: u64 = 20_261_208;

/// Modelo de referencia `MoEV-Ref-M2` (declarado en SUPUESTOS `S-46`).
#[derive(Debug, Clone, Copy)]
pub struct ModelConfig {
    /// Parámetros activos por token (prefill: 2 × esto FLOP/token).
    pub p_active: f64,
    /// Capas del modelo.
    pub layers: u32,
    /// Dimensión `KV` por capa (`GQA`).
    pub d_kv: u32,
    /// Dimensión del modelo (para FLOPs de atención).
    pub d_model: u32,
}

impl Default for ModelConfig {
    #[allow(clippy::missing_const_for_fn)]
    fn default() -> Self {
        Self {
            p_active: DEFAULT_P_ACTIVE,
            layers: DEFAULT_LAYERS,
            d_kv: DEFAULT_D_KV,
            d_model: DEFAULT_D_MODEL,
        }
    }
}

impl ModelConfig {
    /// Disposición `KV` de este modelo.
    #[must_use]
    pub const fn kv_layout(&self) -> KvLayout {
        KvLayout {
            layers: self.layers,
            d_kv: self.d_kv,
        }
    }
}

/// Configuración de red del pool.
#[derive(Debug, Clone, Copy)]
pub struct NetConfig {
    /// RTT uniforme de la red (s).
    pub rtt_s: f64,
    /// Codificación de `KV` para transferencia y anillo.
    pub kv_encoding: KvEncoding,
    /// Si `Some(bw)`: TODOS los nodos usan ese ancho de banda (modo del
    /// criterio del mandato, p. ej. 100 Mbps). Si `None`: ancho de banda
    /// por clase de nodo (pool voluntario realista).
    pub uniform_bw: Option<f64>,
}

/// Mezcla de clases de hardware del pool (fracciones; resto = `Cpu`).
#[derive(Debug, Clone, Copy)]
pub struct ClassMix {
    /// Fracción de `GpuHigh`.
    pub gpu_high: f64,
    /// Fracción de `GpuMid`.
    pub gpu_mid: f64,
}

impl Default for ClassMix {
    fn default() -> Self {
        // mezcla voluntaria declarada (S-46): 15% GPU alta, 45% GPU media
        Self {
            gpu_high: 0.15,
            gpu_mid: 0.45,
        }
    }
}

/// Especificación del pool simulado.
#[derive(Debug, Clone, Copy)]
pub struct PoolSpec {
    /// Número de nodos del pool.
    pub n_nodes: u64,
    /// Semilla determinista para la composición de clases.
    pub seed: u64,
    /// Mezcla de clases.
    pub mix: ClassMix,
}

/// Errores de simulación.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SimulateError {
    /// Pool sin nodos.
    EmptyPool,
    /// Error del plan de chunks (prompt vacío, chunk inválido).
    Chunk(String),
}

impl fmt::Display for SimulateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::EmptyPool => write!(f, "pool vacío: no hay nodos que donen cómputo"),
            Self::Chunk(ref e) => write!(f, "plan de chunks inválido: {e}"),
        }
    }
}

impl std::error::Error for SimulateError {}

/// LCG determinista (Knuth MMIX): misma semilla → misma secuencia.
#[derive(Debug)]
pub struct Lcg {
    state: u64,
}

impl Lcg {
    /// Nuevo LCG con la semilla dada.
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// Siguiente valor u64 de la secuencia.
    pub const fn next_u64(&mut self) -> u64 {
        self.state = self
            .state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.state
    }

    /// Siguiente valor uniforme en `[0, 1)`.
    #[allow(clippy::cast_precision_loss)]
    // u64→f64 para muestreo uniforme: la pérdida de precisión no afecta al
    // determinismo (misma semilla → mismo resultado) (R-16)
    pub fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1_u64 << 53) as f64
    }
}

/// Resultado de una simulación (componentes en segundos).
#[derive(Debug, Clone, PartialEq)]
pub struct SimResult {
    /// Longitud del prompt (`LL`).
    pub prompt_len: u64,
    /// Nodos del pool.
    pub n_nodes: u64,
    /// Nodos que PARTICIPAN en el prefill (con chunks asignados).
    pub n_participating: u64,
    /// Número de chunks.
    pub n_chunks: u64,
    /// Tamaño de chunk usado (`CC`).
    pub chunk_size: u64,
    /// Pared de cómputo del prefill (el nodo más lento con trabajo).
    pub prefill_wall_s: f64,
    /// Anillo de `KV`: cota superior (sin solapado).
    pub ring_comm_s: f64,
    /// Anillo de `KV`: cota inferior (solapamiento perfecto).
    pub ring_comm_lower_s: f64,
    /// Transferencia paralela de `KV` al decode/cliente.
    pub kv_transfer_s: f64,
    /// `TTFT` de contexto (cota superior): 1+2+3+RTT final.
    pub ttft_s: f64,
    /// `TTFT` de contexto (cota inferior, anillo solapado).
    pub ttft_lower_s: f64,
    /// Throughput agregado de prefill (tokens/s de pared de cómputo).
    pub aggregate_tok_s: f64,
    /// Bytes totales de `KV` comprimida transferidos (una sola vez).
    pub kv_bytes_total: u64,
    /// Composición del pool por clase `(clase, nodos)`.
    pub pool_mix: Vec<(String, u64)>,
}

/// Ejecuta la simulación completa para un prompt de `prompt_len` tokens.
///
/// # Errors
/// Devuelve [`SimulateError::EmptyPool`] con 0 nodos y
/// [`SimulateError::Chunk`] si el plan de chunks no puede construirse.
#[allow(clippy::too_many_lines)]
pub fn simulate(
    model: &ModelConfig,
    net: &NetConfig,
    pool: &PoolSpec,
    prompt_len: u64,
    chunk_size: u64,
) -> Result<SimResult, SimulateError> {
    if pool.n_nodes == 0 {
        return Err(SimulateError::EmptyPool);
    }
    let plan =
        ChunkPlan::new(prompt_len, chunk_size).map_err(|e| SimulateError::Chunk(e.to_string()))?;

    // población determinista del pool
    let mut rng = Lcg::new(pool.seed);
    let mut nodes = Vec::with_capacity(usize::try_from(pool.n_nodes).unwrap_or(0));
    for id in 0..pool.n_nodes {
        let r = rng.next_f64();
        let class = if r < pool.mix.gpu_high {
            NodeClass::GpuHigh
        } else if r < pool.mix.gpu_high + pool.mix.gpu_mid {
            NodeClass::GpuMid
        } else {
            NodeClass::Cpu
        };
        nodes.push(NodeSpec {
            id: u32::try_from(id).unwrap_or(u32::MAX),
            class,
        });
    }
    let bw_of = |c: NodeClass| net.uniform_bw.unwrap_or_else(|| c.bandwidth_bps());

    // coste de cada chunk en FLOPs (causal: contexto acumulado) y asignación
    let mut chunk_flops = Vec::with_capacity(usize::try_from(plan.n_chunks()).unwrap_or(0));
    for (i, c) in plan.iter().enumerate() {
        let ctx = plan.ctx_before(i);
        let w = weights_flops(c.len, model.p_active);
        let a = attention_flops(c.len, ctx + c.len, model.d_model);
        // suma de términos en variables (sin fma: determinismo S-34)
        chunk_flops.push(w + a);
    }
    let assign = assign_het(&chunk_flops, &nodes);

    // cómputo por nodo: FLOPs asignados / flops del nodo → pared = max
    let mut node_flops = vec![0.0_f64; nodes.len()];
    for (ci, &flops) in chunk_flops.iter().enumerate() {
        if let Some(nid) = assign[ci] {
            if let Some(pos) = nodes.iter().position(|n| n.id == nid) {
                node_flops[pos] += flops;
            }
        }
    }
    let prefill_wall_s = nodes
        .iter()
        .zip(node_flops.iter())
        .map(|(n, f)| f / n.class.flops())
        .fold(0.0_f64, f64::max);

    // participantes = nodos con al menos un chunk
    let n_participating = node_flops.iter().filter(|f| **f > 0.0).count();
    let group_size = u64::try_from(n_participating).unwrap_or(1);

    // anillo de KV: cada participante reenvía SU bloque comprimido GG-1 veces
    let layout = model.kv_layout();
    let mut ring_upper = 0.0_f64;
    let mut ring_lower = 0.0_f64;
    let mut kv_bytes_total = 0_u64;
    let mut transfer = TransferPlan::new(net.rtt_s);
    for (pos, n) in nodes.iter().enumerate() {
        if node_flops[pos] <= 0.0 {
            continue; // sin chunks: no participa en el anillo ni en la entrega
        }
        let qlen = {
            // tokens asignados a este nodo (suma de sus chunks)
            let mut t = 0_u64;
            for (ci, &nid) in assign.iter().enumerate() {
                if nid == Some(n.id) {
                    if let Some(c) = plan.chunk(ci) {
                        t += c.len;
                    }
                }
            }
            t
        };
        let kv_bytes = layout.bytes_for_tokens(qlen, net.kv_encoding);
        kv_bytes_total += kv_bytes;
        let bw = bw_of(n.class);
        let ring_plan = RingPlan::new(group_size, kv_bytes, bw, net.rtt_s);
        ring_upper = ring_upper.max(ring_plan.comm_time_upper_s());
        ring_lower = ring_lower.max(ring_plan.comm_time_lower_s());
        transfer.push(kv_bytes, bw);
    }
    let kv_transfer_s = transfer.parallel_time_s();

    // TTFT de contexto = cómputo + anillo + entrega KV + RTT de agregación
    let rtt_final = net.rtt_s;
    let ttft_s = prefill_wall_s + ring_upper + kv_transfer_s + rtt_final;
    let ttft_lower_s = prefill_wall_s.max(ring_lower) + kv_transfer_s + rtt_final;
    #[allow(clippy::cast_precision_loss)]
    // prompt_len (u64 ≤ 2^53 en el benchmark) → f64: exacto en el rango
    // usado; el determinismo no depende de la precisión (R-16)
    let aggregate_tok_s = prefill_wall_s.max(1e-12).recip() * prompt_len as f64;

    // composición del pool por clase (orden fijo para el JSON)
    let mut pool_mix = Vec::new();
    for (name, class) in [
        ("gpu-high", NodeClass::GpuHigh),
        ("gpu-mid", NodeClass::GpuMid),
        ("cpu", NodeClass::Cpu),
    ] {
        let count = nodes.iter().filter(|n| n.class == class).count();
        pool_mix.push((name.to_string(), u64::try_from(count).unwrap_or(0)));
    }

    Ok(SimResult {
        prompt_len,
        n_nodes: pool.n_nodes,
        n_participating: u64::try_from(n_participating).unwrap_or(u64::MAX),
        n_chunks: plan.n_chunks(),
        chunk_size,
        prefill_wall_s,
        ring_comm_s: ring_upper,
        ring_comm_lower_s: ring_lower,
        kv_transfer_s,
        ttft_s,
        ttft_lower_s,
        aggregate_tok_s,
        kv_bytes_total,
        pool_mix,
    })
}
