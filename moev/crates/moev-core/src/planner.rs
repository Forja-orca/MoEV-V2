//! Planificador determinista on-path (`Spec v1.0 §3.2–§3.3, §10`).
//!
//! Implementa `S-1..S-6`, `S-24`, `S-29`, `S-30`: sizing dinámico de `K`,
//! bloque especulativo `b = 1 + k * alpha`, presupuesto `500 ms/token`, FSM de
//! modo degradado `RD4` (Tabla 14), y cableado real con
//! [`crate::committee::LocalCommittee::for_class`] y
//! [`crate::audit::select_disjoint_auditors`].
//!
//! Todas las estimaciones temporales usan aritmética entera en décimas de ms
//! (`d_ms = 0.1 ms`) o `u128` sin floats no deterministas.

#![forbid(unsafe_code)]

use crate::audit::{select_disjoint_auditors, AuditError};
use crate::committee::{CommitteeCandidate, LocalCommittee};
use crate::credit::HardwareClass;
use crate::error::CoreError;
use crate::platform::sim::SimClock;
use std::fmt;

/// Presupuesto interactivo por token (`S-1`): `500 ms` = `5_000` décimas de ms.
pub const BUDGET_MS: u64 = 500;
/// Overhead de protocolo por ronda (`S-2`): `4 ms`.
pub const T_PROTO_MS: u64 = 4;
/// Tasa efectiva de referencia GPU (`S-3`, RTX 3050 30 % pico FP16): `2_700 GFLOPS`.
pub const GFLOPS_GPU_REF: u64 = 2_700;
/// Tasa efectiva CPU 8 hilos (`S-3`): `30 GFLOPS`.
pub const GFLOPS_CPU8_REF: u64 = 30;
/// Tasa efectiva CPU 1 hilo (`S-3`): `7 GFLOPS`.
pub const GFLOPS_CPU1_REF: u64 = 7;

/// Perfil de modelo para leyes de `K` (`Tabla 11` / `Tabla 12`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelFootprint {
    /// Pesos en MB (`1000 MB = 1 GB`, p. ej. `4_700` = `4.7 GB`).
    pub weights_mb: u64,
    /// Parámetros activos por token en `M` (`1_000` = `1B` activos).
    pub active_params_m: u64,
}

impl ModelFootprint {
    pub const MOE_8B: Self = Self {
        weights_mb: 4_700,
        active_params_m: 1_000,
    };
    pub const MOE_20B: Self = Self {
        weights_mb: 11_500,
        active_params_m: 3_000,
    };
    pub const MOE_40B: Self = Self {
        weights_mb: 23_000,
        active_params_m: 7_000,
    };
    pub const MOE_230B: Self = Self {
        weights_mb: 120_000,
        active_params_m: 10_000,
    };
}

/// Bloque especulativo **exacto de Leviathan et al. (2023)** en per-mille.
///
/// Calcula `E[b] = sum_{j=0..k} alpha^j = (1 - alpha^(k+1)) / (1 - alpha)`.
/// Para `k = 4, alpha = 700` devuelve `2_773` (`2,773` tokens/ronda), corrigiendo
/// la sobreestimación de ~37 % de `1 + k * alpha` (`3_800`).
#[must_use]
pub fn leviathan_block_mille(k_drafts: u32, alpha_mille: u32) -> u32 {
    let a = u128::from(alpha_mille.min(1_000));
    let mut sum: u128 = 1_000;
    let mut term: u128 = 1_000;
    for _ in 0..k_drafts {
        term = (term * a + 500) / 1_000;
        sum = sum.saturating_add(term);
    }
    u32::try_from(sum).unwrap_or(u32::MAX)
}

/// Bloque especulativo lineal legado `b = 1 + k * alpha` (`Spec v1.0 Tabla 2/12/14`).
#[must_use]
pub const fn speculative_block_mille(k_drafts: u32, alpha_mille: u32) -> u32 {
    1_000_u32.saturating_add(k_drafts.saturating_mul(alpha_mille))
}

/// `K_min = ceil(W / (0.7 * V_u))` (`Tabla 11`, `S-4`: `V_u = 1_800 MB` o `7_000 MB`).
#[must_use]
pub const fn k_min_memory(weights_mb: u64, usable_vram_mb: u64) -> u64 {
    let eff = usable_vram_mb * 7 / 10;
    if eff == 0 {
        return u64::MAX;
    }
    weights_mb.div_ceil(eff)
}

/// `K_max` estricto bajo presupuesto `B` ms y overhead `T_proto`:
/// `floor((B * b - T_proto) / RTT) + 1`.
#[must_use]
pub fn k_max_latency(budget_ms: u64, b_mille: u32, rtt_ms: u64) -> u64 {
    if rtt_ms == 0 {
        return u64::MAX;
    }
    let lhs = u128::from(budget_ms).saturating_mul(u128::from(b_mille));
    let proto = u128::from(T_PROTO_MS).saturating_mul(1_000);
    if lhs < proto {
        return 1;
    }
    let hops = (lhs - proto) / (u128::from(rtt_ms).saturating_mul(1_000));
    u64::try_from(hops.saturating_add(1)).unwrap_or(u64::MAX)
}

/// Tiempo de cómputo por ronda en **décimas de ms** (`0.1 ms`):
/// `(k_drafts + 1) * 2 * active_params_B / GFLOPS * 1000`.
#[must_use]
pub fn t_comp_round_tenths_ms(active_params_m: u64, k_drafts: u32, eff_gflops: u64) -> u64 {
    if eff_gflops == 0 {
        return u64::MAX;
    }
    // 2 FLOPs/param * (active_params_m * 1e6) * (k+1) / (eff_gflops * 1e9) * 10_000 (0.1 ms)
    // = 20 * active_params_m * (k+1) / eff_gflops.
    let num = u128::from(20_u64)
        .saturating_mul(u128::from(active_params_m))
        .saturating_mul(u128::from(k_drafts.saturating_add(1)));
    let den = u128::from(eff_gflops);
    u64::try_from(num.div_ceil(den)).unwrap_or(u64::MAX)
}

/// Tiempo esperado por token en décimas de ms (`0.1 ms`, Leviathan exacto).
///
/// Usa `b = (1 - α^{k+1}) / (1 - α)`, evitando el sesgo optimista ~37 % de la
/// aproximación lineal `1 + k·α` (ver `SIMULATION_UNTRUSTED_WORLD.md`).
#[must_use]
pub fn token_latency_leviathan_tenths_ms(
    k_stages: u64,
    rtt_ms: u64,
    active_params_m: u64,
    k_drafts: u32,
    alpha_mille: u32,
    eff_gflops: u64,
) -> u64 {
    let b = leviathan_block_mille(k_drafts, alpha_mille);
    token_latency_with_b_tenths_ms(k_stages, rtt_ms, active_params_m, k_drafts, b, eff_gflops)
}

fn token_latency_with_b_tenths_ms(
    k_stages: u64,
    rtt_ms: u64,
    active_params_m: u64,
    k_drafts: u32,
    b_mille: u32,
    eff_gflops: u64,
) -> u64 {
    if b_mille == 0 || eff_gflops == 0 {
        return u64::MAX;
    }
    let g = u128::from(eff_gflops);
    let net_num = u128::from(k_stages.saturating_sub(1))
        .saturating_mul(u128::from(rtt_ms))
        .saturating_mul(10)
        .saturating_mul(g);
    // Sin redondeo intermedio de `T_comp` (evita sesgo +0.1 ms antes de dividir por `b`).
    let comp_num = u128::from(20_u64)
        .saturating_mul(u128::from(active_params_m))
        .saturating_mul(u128::from(k_drafts.saturating_add(1)));
    let proto_num = u128::from(T_PROTO_MS).saturating_mul(10).saturating_mul(g);
    let total_num = net_num
        .saturating_add(comp_num)
        .saturating_add(proto_num)
        .saturating_mul(1_000);
    let den = g.saturating_mul(u128::from(b_mille));
    u64::try_from((total_num + den / 2) / den).unwrap_or(u64::MAX)
}

/// Tiempo esperado por token en **décimas de ms** (`0.1 ms`) usando la
/// aproximación lineal histórica de Spec v1.0 (`b = 1 + k·α`):
/// `[(K - 1) * RTT + T_comp_round + T_proto] / b`.
///
/// Para admisión conservadora en producción usar [`token_latency_leviathan_tenths_ms`].
#[must_use]
pub fn token_latency_tenths_ms(
    k_stages: u64,
    rtt_ms: u64,
    active_params_m: u64,
    k_drafts: u32,
    alpha_mille: u32,
    eff_gflops: u64,
) -> u64 {
    let b = speculative_block_mille(k_drafts, alpha_mille);
    token_latency_with_b_tenths_ms(k_stages, rtt_ms, active_params_m, k_drafts, b, eff_gflops)
}

/// Estados de la FSM de modo degradado (`RD4`, `Tabla 14`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DegradedMode {
    /// Comité normal dentro del presupuesto interactivo (`< 500 ms/token`).
    Normal { k_stages: u64, k_drafts: u32 },
    /// Ajuste adaptativo de borradores (`k = 6`, p. ej. 230B a RTT 100 ms).
    ExtendedSpeculative { k_stages: u64, k_drafts: u32 },
    /// Comité pequeño (`MoE-8B`, `K = 4`, GPU/CPU 8h/CPU 1h, Tabla 14).
    SmallCommittee { k_stages: u64, est_tenths_ms: u64 },
    /// Último recurso: 1 solo nodo local con modelo denso 1.5B (`~429 ms`, nunca falla).
    SingleNodeDense1_5B { est_ms: u64 },
}

/// Selector `RD4` conservador basado en `leviathan_block_mille` exacto
/// (evita sobreestimar el throughput ~37 % frente a Spec v1.0 lineal).
#[must_use]
pub fn choose_degraded_mode_leviathan(
    model: ModelFootprint,
    usable_vram_mb: u64,
    rtt_ms: u64,
    alpha_mille: u32,
    eff_gflops: u64,
    available_nodes: usize,
) -> DegradedMode {
    if available_nodes == 0 {
        return DegradedMode::SingleNodeDense1_5B { est_ms: 429 };
    }
    let k_min = k_min_memory(model.weights_mb, usable_vram_mb);
    if available_nodes as u64 >= k_min {
        let lat_k4 = token_latency_leviathan_tenths_ms(
            k_min,
            rtt_ms,
            model.active_params_m,
            4,
            alpha_mille,
            eff_gflops,
        );
        if lat_k4 <= BUDGET_MS * 10 {
            return DegradedMode::Normal {
                k_stages: k_min,
                k_drafts: 4,
            };
        }
        let lat_k6 = token_latency_leviathan_tenths_ms(
            k_min,
            rtt_ms,
            model.active_params_m,
            6,
            alpha_mille,
            eff_gflops,
        );
        if lat_k6 <= BUDGET_MS * 10 {
            return DegradedMode::ExtendedSpeculative {
                k_stages: k_min,
                k_drafts: 6,
            };
        }
    }
    let k8 = k_min_memory(ModelFootprint::MOE_8B.weights_mb, usable_vram_mb);
    if available_nodes >= 4 && k8 <= 4 {
        let est = token_latency_leviathan_tenths_ms(
            4,
            rtt_ms,
            ModelFootprint::MOE_8B.active_params_m,
            4,
            alpha_mille,
            eff_gflops,
        );
        if est <= BUDGET_MS * 10 {
            return DegradedMode::SmallCommittee {
                k_stages: 4,
                est_tenths_ms: est,
            };
        }
    }
    DegradedMode::SingleNodeDense1_5B { est_ms: 429 }
}

/// Selecciona un modo viable (la cadena `RD4` **nunca** termina en error).
#[must_use]
pub fn choose_degraded_mode(
    model: ModelFootprint,
    usable_vram_mb: u64,
    rtt_ms: u64,
    alpha_mille: u32,
    eff_gflops: u64,
    available_nodes: usize,
) -> DegradedMode {
    if available_nodes == 0 {
        return DegradedMode::SingleNodeDense1_5B { est_ms: 429 };
    }
    let k_min = k_min_memory(model.weights_mb, usable_vram_mb);
    if available_nodes as u64 >= k_min {
        let lat_k4 = token_latency_tenths_ms(
            k_min,
            rtt_ms,
            model.active_params_m,
            4,
            alpha_mille,
            eff_gflops,
        );
        if lat_k4 <= BUDGET_MS * 10 {
            return DegradedMode::Normal {
                k_stages: k_min,
                k_drafts: 4,
            };
        }
        let lat_k6 = token_latency_tenths_ms(
            k_min,
            rtt_ms,
            model.active_params_m,
            6,
            alpha_mille,
            eff_gflops,
        );
        if lat_k6 <= BUDGET_MS * 10 {
            return DegradedMode::ExtendedSpeculative {
                k_stages: k_min,
                k_drafts: 6,
            };
        }
    }
    // Fallback RD4: MoE-8B con K=4 solo si cabe en memoria y presupuesto 500 ms.
    let k8 = k_min_memory(ModelFootprint::MOE_8B.weights_mb, usable_vram_mb);
    if available_nodes >= 4 && k8 <= 4 {
        let est = token_latency_tenths_ms(
            4,
            rtt_ms,
            ModelFootprint::MOE_8B.active_params_m,
            4,
            alpha_mille,
            eff_gflops,
        );
        if est <= BUDGET_MS * 10 {
            return DegradedMode::SmallCommittee {
                k_stages: 4,
                est_tenths_ms: est,
            };
        }
    }
    DegradedMode::SingleNodeDense1_5B { est_ms: 429 }
}

/// Plan completo determinista (`S-30`): comité homogéneo + auditores disjuntos.
#[derive(Debug, Clone)]
pub struct CommitteePlan {
    pub committee: LocalCommittee,
    pub auditors: Vec<u64>,
    pub mode: DegradedMode,
    pub est_tenths_ms: u64,
}

/// Error de planificación (falla si ni el comité homogéneo ni auditores son viables).
#[derive(Debug)]
pub enum PlanError {
    Committee(CoreError),
    Audit(AuditError),
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Committee(e) => write!(f, "comité inválido: {e}"),
            Self::Audit(e) => write!(f, "auditoría inválida: {e}"),
        }
    }
}

impl std::error::Error for PlanError {}

/// Construye un plan determinista (`S-30`) enlazando `LocalCommittee::for_class`
/// (`iter-58a`) y `select_disjoint_auditors` (`S-29`).
///
/// # Errors
/// Devuelve [`PlanError`] si no hay suficientes candidatos homogéneos para
/// etapas o auditores disjuntos.
#[allow(clippy::too_many_arguments)]
pub fn plan_committee(
    candidates: &[CommitteeCandidate],
    hw_class: HardwareClass,
    model: ModelFootprint,
    usable_vram_mb: u64,
    rtt_ms: u64,
    alpha_mille: u32,
    eff_gflops: u64,
    session_seed: &[u8],
    epoch_beacon: &[u8; 32],
    session_id: u128,
    risk_extra_auditors: usize,
) -> Result<CommitteePlan, PlanError> {
    let mut unique_ids = std::collections::BTreeSet::new();
    let pool_count = candidates
        .iter()
        .filter(|c| c.hw_class == hw_class && unique_ids.insert(c.node_id))
        .count();
    let mode = choose_degraded_mode_leviathan(
        model,
        usable_vram_mb,
        rtt_ms,
        alpha_mille,
        eff_gflops,
        pool_count,
    );
    let k_stages = match mode {
        DegradedMode::Normal { k_stages, .. }
        | DegradedMode::ExtendedSpeculative { k_stages, .. }
        | DegradedMode::SmallCommittee { k_stages, .. } => {
            usize::try_from(k_stages).unwrap_or(1).max(1)
        }
        DegradedMode::SingleNodeDense1_5B { .. } => 1,
    };
    let k_drafts = match mode {
        DegradedMode::ExtendedSpeculative { k_drafts, .. }
        | DegradedMode::Normal { k_drafts, .. } => k_drafts,
        _ => 4,
    };
    let (committee, stage_ids) = LocalCommittee::for_class(
        session_seed,
        session_id,
        candidates,
        k_stages,
        0,
        SimClock::new(),
        Some(hw_class),
    )
    .map_err(PlanError::Committee)?;
    let auditors = select_disjoint_auditors(
        candidates,
        &stage_ids,
        &[],
        hw_class,
        epoch_beacon,
        risk_extra_auditors,
    )
    .map_err(PlanError::Audit)?;
    let est_tenths_ms = match mode {
        DegradedMode::SmallCommittee { est_tenths_ms, .. } => est_tenths_ms,
        DegradedMode::SingleNodeDense1_5B { est_ms } => est_ms.saturating_mul(10),
        DegradedMode::Normal { .. } | DegradedMode::ExtendedSpeculative { .. } => {
            token_latency_tenths_ms(
                k_stages as u64,
                rtt_ms,
                model.active_params_m,
                k_drafts,
                alpha_mille,
                eff_gflops,
            )
        }
    };
    Ok(CommitteePlan {
        committee,
        auditors,
        mode,
        est_tenths_ms,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tablas_2_11_12_y_14_reproducidas() {
        let b = speculative_block_mille(4, 700);
        assert_eq!(b, 3_800);
        // Tabla 2 estricta floor((B*b - T_proto)/RTT) + 1.
        assert_eq!(k_max_latency(500, b, 10), 190);
        assert_eq!(k_max_latency(500, b, 20), 95);
        assert_eq!(k_max_latency(500, b, 50), 38);
        assert_eq!(k_max_latency(500, b, 100), 19);
        assert_eq!(k_max_latency(500, b, 150), 13);

        // Tabla 11.
        assert_eq!(k_min_memory(ModelFootprint::MOE_8B.weights_mb, 1_800), 4);
        assert_eq!(k_min_memory(ModelFootprint::MOE_20B.weights_mb, 1_800), 10);
        assert_eq!(k_min_memory(ModelFootprint::MOE_20B.weights_mb, 7_000), 3);
        assert_eq!(k_min_memory(ModelFootprint::MOE_40B.weights_mb, 1_800), 19);
        assert_eq!(k_min_memory(ModelFootprint::MOE_230B.weights_mb, 7_000), 25);

        // Tabla 12 (20B 2GB K=10 → 51.3 ms @ 20 ms, 240.8 ms @ 100 ms).
        assert_eq!(
            token_latency_tenths_ms(10, 20, 3_000, 4, 700, GFLOPS_GPU_REF),
            513
        );
        assert_eq!(
            token_latency_tenths_ms(10, 100, 3_000, 4, 700, GFLOPS_GPU_REF),
            2_408
        );
        // 230B 8GB K=25 RTT=100 ms → k=6 baja de 642.4 ms a <= 500 ms.
        assert!(token_latency_tenths_ms(25, 100, 10_000, 4, 700, GFLOPS_GPU_REF) > 5_000);
        assert!(token_latency_tenths_ms(25, 100, 10_000, 6, 700, GFLOPS_GPU_REF) <= 5_000);

        // Tabla 14 (RD4: 5 nodos, MoE-8B, K=4, RTT=100 ms).
        assert_eq!(
            token_latency_tenths_ms(4, 100, 1_000, 4, 700, GFLOPS_GPU_REF),
            810
        );
        assert_eq!(
            token_latency_tenths_ms(4, 100, 1_000, 4, 700, GFLOPS_CPU8_REF),
            1_677
        );
        assert_eq!(
            token_latency_tenths_ms(4, 100, 1_000, 4, 700, GFLOPS_CPU1_REF),
            4_559
        );
        // Leviathan exacto (b = 2.7731 vs lineal 3.8000): 70.4 ms vs 51.3 ms
        // (coincide exacto con `scripts/simulate_untrusted_world.py`).
        assert_eq!(
            token_latency_leviathan_tenths_ms(10, 20, 3_000, 4, 700, GFLOPS_GPU_REF),
            704
        );
        assert!(
            token_latency_leviathan_tenths_ms(10, 20, 3_000, 4, 700, GFLOPS_GPU_REF)
                > token_latency_tenths_ms(10, 20, 3_000, 4, 700, GFLOPS_GPU_REF)
        );
    }

    #[test]
    fn degraded_mode_nunca_falla_y_plan_es_disjunto() {
        assert_eq!(
            choose_degraded_mode(
                ModelFootprint::MOE_230B,
                1_800,
                100,
                700,
                GFLOPS_CPU1_REF,
                5
            ),
            DegradedMode::SmallCommittee {
                k_stages: 4,
                est_tenths_ms: 4_559,
            }
        );
        assert_eq!(
            choose_degraded_mode(
                ModelFootprint::MOE_230B,
                1_800,
                200,
                700,
                GFLOPS_CPU1_REF,
                2
            ),
            DegradedMode::SingleNodeDense1_5B { est_ms: 429 }
        );

        let cands: Vec<CommitteeCandidate> = (1..=8)
            .map(|id| CommitteeCandidate {
                node_id: id,
                hw_class: HardwareClass::Worker8GB,
                score: 900,
            })
            .collect();
        let plan = plan_committee(
            &cands,
            HardwareClass::Worker8GB,
            ModelFootprint::MOE_8B,
            1_800,
            20,
            700,
            GFLOPS_GPU_REF,
            b"sess-seed",
            &[0xBB; 32],
            77,
            0,
        )
        .expect("plan ok");
        assert_eq!(plan.committee.stages.len(), 4);
        assert_eq!(plan.auditors.len(), 2);
        let stage_ids: Vec<u64> = plan.committee.stages.iter().map(|s| s.node_id).collect();
        for a in &plan.auditors {
            assert!(!stage_ids.contains(a));
        }
    }
}
