//! MockQwen4MoE (iter-20 T3) — réplica de las DIMENSIONES de Qwen4-35B-A3B
//! para medir el coste de RED del enrutamiento MoE (tamaños de mensaje,
//! serialización, latencia, throughput), NO el cómputo: los tensores son
//! `Vec<f32>` vacíos y la "red" es un sleep de RTT simulado.
//!
//! ORIGEN de las dimensiones: prompt iter-20 (spec del proyecto). El repo
//! `Qwen/Qwen4-35B-A3B` existe en HuggingFace (API consultada 2026-12-12,
//! arch `qwen4_moe`); las dimensiones exactas quedan fijadas por el prompt:
//! hidden=2048, layers=40, num_experts=256, top_k=8, moe_intermediate=512.

/// Dimensión oculta (vector token→experto: `hidden × 4 B` = 8 KB).
pub const HIDDEN: usize = 2048;
/// Capas del modelo (documento del prompt; el modelo por capa se documenta en el test).
pub const LAYERS: usize = 40;
/// Expertos totales del `MoE`.
pub const NUM_EXPERTS: usize = 256;
/// Expertos activados por token (enrutamiento).
pub const TOP_K: usize = 8;
/// Dimensión intermedia del experto (respuesta experto→coordinador: `× 4 B` = 2 KB).
pub const MOE_INTERMEDIATE: usize = 512;
const F32_BYTES: usize = core::mem::size_of::<f32>();

/// Réplica de las dimensiones de Qwen4-35B-A3B. Sin pesos: los tensores que
/// produce son `Vec<f32>` de longitud cero; solo interesan los TAMAÑOS.
#[derive(Debug, Clone, Copy)]
pub struct MockQwen4MoE;

impl Default for MockQwen4MoE {
    fn default() -> Self {
        Self::new()
    }
}

impl MockQwen4MoE {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    /// Tamaño del mensaje token→experto: `hidden × 4 bytes` = 8 KB.
    #[must_use]
    pub const fn token_msg_bytes() -> usize {
        HIDDEN * F32_BYTES
    }

    /// Tamaño de la respuesta experto→coordinador: `moe_intermediate × 4` = 2 KB.
    #[must_use]
    pub const fn expert_reply_bytes() -> usize {
        MOE_INTERMEDIATE * F32_BYTES
    }

    /// Mensajes por token según el spec medido: `top_k` envíos + 1 respuesta agregada.
    #[must_use]
    pub const fn msgs_per_token() -> usize {
        TOP_K + 1
    }

    /// Etiqueta de dimensiones para logs.
    #[must_use]
    pub fn dims_label() -> String {
        format!(
            "hidden={HIDDEN} layers={LAYERS} num_experts={NUM_EXPERTS} top_k={TOP_K} moe_intermediate={MOE_INTERMEDIATE}"
        )
    }

    /// "Token" del mock: `Vec<f32>` de longitud cero (la capacidad es lo que cuenta).
    #[must_use]
    pub const fn zero_token() -> Vec<f32> {
        Vec::new()
    }

    /// "Respuesta de experto" del mock: `Vec<f32>` de longitud cero.
    #[must_use]
    pub const fn zero_reply() -> Vec<f32> {
        Vec::new()
    }

    /// Serialización f32→little-endian sin unsafe (mide el coste por byte).
    pub fn encode_le(v: &[f32], out: &mut Vec<u8>) {
        out.clear();
        out.reserve(v.len() * F32_BYTES);
        for x in v {
            out.extend_from_slice(&x.to_le_bytes());
        }
    }
}

/// RNG determinista `SplitMix64` (sin dependencias externas): la MISMA
/// secuencia en toda ISA y en todo runner — requisito del mock realista
/// (T2 iter-21): sin determinismo no hay medición válida.
pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    #[must_use]
    pub const fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniforme `[0,1)` con 53 bits de mantisa.
    #[must_use]
    pub fn next_f64(&mut self) -> f64 {
        // cast u64→f64 (53 bits tras el shift): la mantisa f64 los representa
        // EXACTOS — sin pérdida (justificación de cast_precision_loss).
        #[allow(clippy::cast_precision_loss)]
        {
            (self.next_u64() >> 11) as f64 * (1.0_f64 / (1_u64 << 53) as f64)
        }
    }
}

/// Distribución Zipf sobre los `n` expertos: `p(i) ∝ 1/(i+1)^s` — el modelo
/// estándar de hotspots en `MoE` real (unos pocos expertos concentran la mayor
/// parte de las activaciones).
///
/// Determinista: CDF precalculada y muestreo ponderado sin reemplazo.
pub struct ZipfExperts {
    /// Exponente de la ley (1.1–1.3 típico en `MoE`, prompt iter-21 T2).
    pub s: f64,
    cdf: Vec<f64>,
}

impl ZipfExperts {
    #[must_use]
    pub fn new(s: f64, n: usize) -> Self {
        // cast usize→f64 del índice: solo alimenta una PROBABILIDAD de
        // benchmark (no afeta bit a bit de receipts — justificación).
        #[allow(clippy::cast_precision_loss)]
        let mut w: Vec<f64> = (1..=n).map(|i| 1.0_f64 / (i as f64).powf(s)).collect();
        let total: f64 = w.iter().sum();
        for x in &mut w {
            *x /= total;
        }
        let mut cdf = Vec::with_capacity(n);
        let mut acc = 0.0_f64;
        for x in &w {
            acc += *x;
            cdf.push(acc.min(1.0));
        }
        Self { s, cdf }
    }

    /// Probabilidad del experto `i` (0-indexado).
    #[must_use]
    pub fn p(&self, i: usize) -> f64 {
        if i == 0 {
            self.cdf[0]
        } else {
            self.cdf[i] - self.cdf[i - 1]
        }
    }

    /// Muestrea `k` expertos DISTINTOS según la distribución (sin reemplazo).
    #[must_use]
    pub fn sample_top_k(&self, rng: &mut SplitMix64, k: usize) -> Vec<usize> {
        let mut chosen = vec![false; self.cdf.len()];
        let mut out = Vec::with_capacity(k);
        while out.len() < k {
            let u = rng.next_f64();
            let idx = self
                .cdf
                .binary_search_by(|p| p.partial_cmp(&u).unwrap_or(std::cmp::Ordering::Less))
                .unwrap_or_else(|i| i)
                .min(self.cdf.len() - 1);
            if !chosen[idx] {
                chosen[idx] = true;
                out.push(idx);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::{MockQwen4MoE, SplitMix64, ZipfExperts};

    #[test]
    fn dimensiones_y_rng_deterministas() {
        assert_eq!(MockQwen4MoE::token_msg_bytes(), 8_192);
        assert_eq!(MockQwen4MoE::expert_reply_bytes(), 2_048);
        assert_eq!(MockQwen4MoE::msgs_per_token(), 9);
        let mut a = SplitMix64::new(42);
        let mut b = SplitMix64::new(42);
        for _ in 0..100 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
    }

    #[test]
    fn zipf_sin_reemplazo() {
        let z = ZipfExperts::new(1.2, 256);
        let mut rng = SplitMix64::new(7);
        let k = z.sample_top_k(&mut rng, 8);
        assert_eq!(k.len(), 8);
        let uniq: std::collections::HashSet<usize> = k.iter().copied().collect();
        assert_eq!(uniq.len(), 8, "sin reemplazo");
        assert!(z.p(0) > z.p(1), "hotspot: p(0) > p(1)");
    }
}
