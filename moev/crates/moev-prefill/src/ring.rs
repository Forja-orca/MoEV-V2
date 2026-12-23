//! Coste de ring attention para un grupo de prefill (mandato C2).
//!
//! En ring attention cada nodo del grupo tiene su chunk local y los pasos
//! van rotando el bloque de `KV` vecino: tras `GG-1` pasos cada nodo ha
//! computado la atención de sus queries contra la `KV` de TODO el grupo
//! ([arXiv 2310.01889]). El volumen que CADA nodo mueve es
//! `(GG-1) × kv_propio` — esa asimetría es el límite físico que domina en
//! redes voluntarias con enlaces de 100 Mbps (ver `PREFILL_LIMITS.md`).
//! Aquí solo está el MODELO de coste (superior sin solapado, inferior con
//! solapamiento perfecto); el kernel real vive en el backend GPU
//! (`vLLM`/`SGLang` como referencia de kernels chunked, y la PR `#27058` de
//! llama.cpp como backend RPC del `PPD`).
//!
//! [arXiv 2310.01889]: https://arxiv.org/abs/2310.01889

// u64→f64 en contadores de bytes/pasos: magnitudes ≪ 2^53, exactas; el
// modelo de coste requiere f64 para FLOPs y segundos (R-16)
#![allow(clippy::cast_precision_loss)]

/// `d_kv` del modelo de referencia (GQA): 1024 elementos.
pub const DEFAULT_D_KV: u32 = 1024;
/// `d_model` del modelo de referencia: 4096.
pub const DEFAULT_D_MODEL: u32 = 4096;
/// Capas del modelo de referencia: 32.
pub const DEFAULT_LAYERS: u32 = 32;
/// Parámetros activos por token (`MoE`) del modelo de referencia: 2.0e9.
/// Prefill = 2 × `p_active` FLOP por token (mac = 2 FLOP).
pub const DEFAULT_P_ACTIVE: f64 = 2.0e9;

/// Plan de anillo para un nodo del grupo (su chunk ya asignado).
#[derive(Debug, Clone, PartialEq)]
pub struct RingPlan {
    /// Pasos del anillo = `GG - 1` (con `GG` nodos en el grupo).
    pub steps: u64,
    /// Bytes de `KV` comprimida que este nodo reenvía en CADA paso.
    pub kv_bytes_per_step: u64,
    /// Ancho de banda del enlace del nodo (bytes/s).
    pub bandwidth_bps: f64,
    /// RTT del enlace (s).
    pub rtt_s: f64,
}

impl RingPlan {
    /// Construye el plan: `steps = group - 1`; con `group == 1` no hay
    /// anillo (chunk único: 0 pasos).
    #[must_use]
    pub const fn new(
        group_nodes: u64,
        kv_bytes_own_chunk: u64,
        bandwidth_bps: f64,
        rtt_s: f64,
    ) -> Self {
        let steps = group_nodes.saturating_sub(1);
        Self {
            steps,
            kv_bytes_per_step: kv_bytes_own_chunk,
            bandwidth_bps,
            rtt_s,
        }
    }

    /// Tiempo de anillo SIN solapamiento (cota SUPERIOR, conservadora):
    /// cada paso transfiere el bloque y espera el RTT.
    #[must_use]
    pub fn comm_time_upper_s(&self) -> f64 {
        let bw = self.bandwidth_bps.max(1.0);
        let bytes_time = self.steps as f64 * self.kv_bytes_per_step as f64 / bw;
        let rtt_total = self.steps as f64 * self.rtt_s;
        bytes_time + rtt_total
    }

    /// Tiempo de anillo con solapamiento PERFECTO con el cómputo (cota
    /// INFERIOR): manda el máximo entre bytes totales y la latencia
    /// acumulada de los pasos.
    #[must_use]
    pub fn comm_time_lower_s(&self) -> f64 {
        let bw = self.bandwidth_bps.max(1.0);
        let total_bytes = self.steps as f64 * self.kv_bytes_per_step as f64;
        let bytes_time = total_bytes / bw;
        let latency = self.steps as f64 * self.rtt_s;
        bytes_time.max(latency)
    }
}

/// FLOPs de pesos para prefill de `tokens` tokens: `2 × p_active × tokens`.
#[must_use]
pub fn weights_flops(tokens: u64, p_active: f64) -> f64 {
    let t = tokens as f64;
    2.0 * p_active * t
}

/// FLOPs de atención de `qlen` queries contra `ctx_len` tokens.
///
/// Fórmula estándar de prefill denso: `2 × (2 × qlen × ctx × d_model)`, donde
/// el doble 2×2 cubre `QK^T` y la mezcla de valores (`AV`).
#[must_use]
pub fn attention_flops(qlen: u64, ctx_len: u64, d_model: u32) -> f64 {
    let q = qlen as f64;
    let c = ctx_len as f64;
    let d = f64::from(d_model);
    2.0 * 2.0 * q * c * d
}
