//! Planificador de colocación intra-nodo por medio (`iter-80`).
//!
//! Toma la cabecera real de un `GGUF` (`crate::gguf`) y un presupuesto de
//! medios (`NodeBudget`) y decide:
//!
//! - **VRAM**: capas densas (`-ngl`), expertos enrutados que caben en GPU y
//!   caché de expertos (`--moe-cache-mib`).
//! - **RAM**: primeros `N` capas cuyos expertos enrutados van a CPU
//!   (`-ncmoe N` / `-cmoe`), embeddings y MTP.
//! - **SSD**: tabla `PLE` de n-gramas (`--lazy-mode on`,
//!   `-ot per_layer_token_embd=CPU`, `--load-mode mmap`).
//!
//! La decisión es determinista y produce un `PLAN1`
//! (`moev_core::placement::PlacementPlan`) cuyo hash se puede recomputar.
//! Límites: el modelo de coste de VRAM es una cota de bytes (sin medir
//! fragmentación real ni el estado fijo `DeltaNet`, que debe ir en
//! `reserve_vram_bytes`); el plan no ejecuta el motor ni prueba recepción por
//! capa.

use crate::gguf::{ggml_tensor_bytes, GgufError, GgufHeader};
use moev_core::placement::{
    CostInputs, PlacementError, PlacementPlan, LAYER_MEDIUM_DENSE_VRAM, LAYER_MEDIUM_EXPERTS_RAM,
    LAYER_MEDIUM_PLE_SSD, PLACEMENT_BPS_DENOM,
};
use std::collections::BTreeSet;

/// Filas de la tabla `PLE` que lee cada token en `Qwen4-35B-A3B` (16 filas de
/// 128 valores; `arXiv`/HF, `iter-80`).
pub const PLE_ROWS_PER_TOKEN: u64 = 16;
/// Tamaño de un MiB en bytes.
pub const MIB: u64 = 1024 * 1024;
/// Granularidad de `--moe-cache-mib` (múltiplo de 64 MiB).
pub const MOE_CACHE_STEP_MIB: u32 = 64;

/// Resumen de un modelo a partir de una o dos cabeceras `GGUF` (modelo +
/// shard `PLE`/parte 2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelSummary {
    /// `general.name` del shard principal.
    pub model_name: String,
    /// `general.architecture`.
    pub architecture: String,
    /// Bloques del modelo (incluye MTP si existe).
    pub block_count: u16,
    /// Capas con al menos un tensor de expertos enrutados.
    pub moe_layers: u16,
    /// Expertos por capa (`expert_count`).
    pub expert_count: u32,
    /// Expertos activos por token (`expert_used_count`).
    pub expert_used_count: u32,
    /// Parámetros activos estimados por token (densos + expertos activos +
    /// cabeza de salida; sin embedding de token ni tabla `PLE`).
    pub active_params: u64,
    /// `context_length` declarado.
    pub context_length: Option<u32>,
    /// Bytes de expertos enrutados por bloque (`len = block_count`).
    pub per_layer_routed: Vec<u64>,
    /// Bytes densos por bloque (`len = block_count`; atención/SSM/HC,
    /// expertos compartidos y proyecciones `PLE` pequeñas).
    pub per_layer_dense: Vec<u64>,
    /// Bytes de la tabla `PLE` (shard externo o tensor
    /// `per_layer_token_embd`).
    pub ple_table_bytes: u64,
    /// Dimensiones de la tabla `PLE` (`ne[0]` = dimensión de cada fila).
    pub ple_table_dims: Option<Vec<u64>>,
    /// Tipo `ggml` de la tabla `PLE`.
    pub ple_table_type: Option<u32>,
    /// Capas con tabla `PLE` en SSD.
    pub ple_layers: Vec<u16>,
    /// Bytes de `token_embd` + `output` (RAM).
    pub embed_head_bytes: u64,
    /// Bytes de capas MTP / `nextn` (RAM).
    pub mtp_bytes: u64,
    /// Otros tensores (normas finales, `output_hc`, ...).
    pub other_bytes: u64,
    /// Bytes de `KV` por token a `f16` (`None` si faltan metadatos).
    pub kv_bytes_per_token_f16: Option<u64>,
    /// Bytes de `KV` por token a `Q8_0`.
    pub kv_bytes_per_token_q8_0: Option<u64>,
    /// Shards esperados (`split.count` o 1).
    pub split_expected: u32,
    /// Shards presentes (únicos `split.no` vistos, o 1).
    pub split_seen: u32,
    /// Tensores vistos en los ficheros leídos.
    pub tensors_seen: usize,
    /// Tensores esperados (`split.tensors.count` o los vistos).
    pub tensors_expected: u64,
}

impl ModelSummary {
    /// Bytes totales de la parte densa (sin expertos enrutados).
    #[must_use]
    pub fn dense_total_bytes(&self) -> u64 {
        self.per_layer_dense
            .iter()
            .copied()
            .fold(0_u64, u64::saturating_add)
    }

    /// Bytes totales de expertos enrutados.
    #[must_use]
    pub fn routed_experts_total_bytes(&self) -> u64 {
        self.per_layer_routed
            .iter()
            .copied()
            .fold(0_u64, u64::saturating_add)
    }

    /// Bytes de pesos mapeados con `mmap` (todo menos la tabla `PLE` perezosa).
    #[must_use]
    pub fn mmap_weights_bytes(&self) -> u64 {
        self.dense_total_bytes()
            .saturating_add(self.routed_experts_total_bytes())
            .saturating_add(self.embed_head_bytes)
            .saturating_add(self.mtp_bytes)
            .saturating_add(self.other_bytes)
    }

    /// Bytes de tabla `PLE` leídos por token (`16` filas × `ne[0]` × tipo).
    ///
    /// # Errors
    /// Devuelve [`PlanError::Inconsistent`] si hay tabla `PLE` sin dimensiones
    /// o tipo, o [`PlanError::Gguf`] si el tamaño no es divisible por bloque.
    pub fn ple_bytes_per_token(&self) -> Result<u64, PlanError> {
        if self.ple_table_bytes == 0 {
            return Ok(0);
        }
        let dims = self
            .ple_table_dims
            .as_ref()
            .ok_or(PlanError::Inconsistent("tabla PLE sin dimensiones"))?;
        let row_elems = dims
            .first()
            .copied()
            .ok_or(PlanError::Inconsistent("PLE dims"))?;
        let ty = self
            .ple_table_type
            .ok_or(PlanError::Inconsistent("tabla PLE sin tipo"))?;
        Ok(ggml_tensor_bytes(&[PLE_ROWS_PER_TOKEN, row_elems], ty)?)
    }
}

/// Presupuesto de medios del nodo para un plan intra-nodo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NodeBudget {
    /// VRAM total utilizable (suma de GPUs; 0 = solo CPU).
    pub vram_bytes: u64,
    /// RAM anfitriona disponible para pesos (0 = no se comprueba).
    pub ram_bytes: u64,
    /// Reserva de VRAM: buffers de cómputo, estado fijo (`DeltaNet`) y margen.
    pub reserve_vram_bytes: u64,
    /// Contexto planificado en tokens.
    pub ctx_tokens: u32,
    /// `KV` por token declarada por el operador (0 = usar `f16` del modelo).
    pub kv_bytes_per_token: u64,
    /// Porcentaje en puntos básicos de fallos de caché que computa la CPU.
    pub moe_cache_cpu_share_bps: u16,
}

/// Error del planificador o del resumen de modelo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    /// Error al leer `GGUF`.
    Gguf(GgufError),
    /// Shards o tensores incompletos (parte 2/2 ausente).
    IncompleteSplit {
        /// Shards esperados.
        expected: u32,
        /// Shards presentes.
        seen: u32,
        /// Tensores leídos.
        tensors_seen: usize,
        /// Tensores esperados.
        tensors_expected: u64,
    },
    /// Modelo `Qwen4` sin tabla `PLE` (shard ausente o cuantización sin tabla).
    MissingPleTable,
    /// Modelo sin capas o sin tensores.
    EmptyModel,
    /// Resumen incoherente.
    Inconsistent(&'static str),
    /// La VRAM no alcanza ni para la parte densa más la reserva.
    InsufficientVram {
        /// Bytes necesarios.
        need_bytes: u64,
        /// Bytes disponibles.
        budget_bytes: u64,
    },
    /// La RAM no alcanza para los pesos que se piden en RAM.
    InsufficientRam {
        /// Bytes necesarios.
        need_bytes: u64,
        /// Bytes disponibles.
        budget_bytes: u64,
    },
    /// El plan recomputado no coincide con el plan declarado.
    Mismatch(&'static str),
    /// Error de formato `PLAN1`.
    Plan(PlacementError),
}

impl core::fmt::Display for PlanError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Gguf(e) => write!(f, "{e}"),
            Self::IncompleteSplit {
                expected,
                seen,
                tensors_seen,
                tensors_expected,
            } => write!(
                f,
                "GGUF incompleto: {seen}/{expected} shards y {tensors_seen}/{tensors_expected} tensores (falta la parte 2/2 o la tabla PLE)"
            ),
            Self::MissingPleTable => write!(
                f,
                "modelo Qwen4 sin tabla PLE: descarga el shard de n-gramas (--ple) o la parte 2/2"
            ),
            Self::EmptyModel => write!(f, "modelo vacío: sin tensores o sin bloques"),
            Self::Inconsistent(s) => write!(f, "resumen de modelo incoherente: {s}"),
            Self::InsufficientVram {
                need_bytes,
                budget_bytes,
            } => write!(
                f,
                "VRAM insuficiente: necesita {need_bytes} B y el presupuesto es {budget_bytes} B"
            ),
            Self::InsufficientRam {
                need_bytes,
                budget_bytes,
            } => write!(
                f,
                "RAM insuficiente: necesita {need_bytes} B y el presupuesto es {budget_bytes} B"
            ),
            Self::Mismatch(s) => write!(f, "plan no coincide con el recomputado ({s})"),
            Self::Plan(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for PlanError {}

impl From<GgufError> for PlanError {
    fn from(e: GgufError) -> Self {
        Self::Gguf(e)
    }
}

impl From<PlacementError> for PlanError {
    fn from(e: PlacementError) -> Self {
        Self::Plan(e)
    }
}

fn block_index(name: &str) -> Option<usize> {
    let rest = name.strip_prefix("blk.")?;
    let (idx, _) = rest.split_once('.')?;
    idx.parse::<usize>().ok()
}

/// Construye el [`ModelSummary`] a partir de una o varias cabeceras `GGUF`
/// (el shard principal y, si existe, el shard `PLE`/parte 2).
///
/// # Errors
/// Devuelve [`PlanError::Inconsistent`] si los shards no comparten
/// arquitectura o bloques, o [`PlanError::EmptyModel`] si no hay tensores.
#[allow(clippy::too_many_lines)]
pub fn summarize_model(headers: &[GgufHeader]) -> Result<ModelSummary, PlanError> {
    let primary = headers
        .iter()
        .find(|h| !h.architecture.is_empty() && h.split.is_none_or(|s| s.no == 0))
        .or_else(|| headers.iter().find(|h| !h.architecture.is_empty()))
        .ok_or(PlanError::EmptyModel)?;
    for h in headers {
        // Shard secundario solo-PLE: sin arquitectura ni block_count propios.
        if h.architecture.is_empty() && h.block_count == 0 {
            continue;
        }
        if h.architecture != primary.architecture || h.block_count != primary.block_count {
            return Err(PlanError::Inconsistent(
                "shards con arquitectura o block_count distintos",
            ));
        }
    }
    let block_count = primary.block_count;
    let block_count_usize = usize::from(block_count);
    let mut per_layer_routed = vec![0_u64; block_count_usize];
    let mut per_layer_dense = vec![0_u64; block_count_usize];
    let mut ple_table_bytes = 0_u64;
    let mut ple_table_dims: Option<Vec<u64>> = None;
    let mut ple_table_type: Option<u32> = None;
    let mut embed_head_bytes = 0_u64;
    let mut mtp_bytes = 0_u64;
    let mut other_bytes = 0_u64;
    let mut dense_elems = 0_u64;
    let mut routed_elems = 0_u64;
    let mut output_elems = 0_u64;
    let mut tensors_seen = 0_usize;
    for h in headers {
        tensors_seen += h.tensors.len();
        for t in &h.tensors {
            let name = t.name.as_str();
            let elems = t.dims.iter().copied().fold(1_u64, u64::saturating_mul);
            if name.contains("per_layer_token_embd") {
                ple_table_bytes = ple_table_bytes.saturating_add(t.n_bytes);
                ple_table_dims = Some(t.dims.clone());
                ple_table_type = Some(t.ggml_type);
            } else if name.contains("nextn") {
                mtp_bytes = mtp_bytes.saturating_add(t.n_bytes);
            } else if let Some(layer) = block_index(name) {
                if layer >= block_count_usize {
                    mtp_bytes = mtp_bytes.saturating_add(t.n_bytes);
                } else if name.contains("shexp") {
                    per_layer_dense[layer] = per_layer_dense[layer].saturating_add(t.n_bytes);
                    dense_elems = dense_elems.saturating_add(elems);
                } else if name.contains("_exps.") || name.ends_with("_exps.weight") {
                    per_layer_routed[layer] = per_layer_routed[layer].saturating_add(t.n_bytes);
                    routed_elems = routed_elems.saturating_add(elems);
                } else {
                    per_layer_dense[layer] = per_layer_dense[layer].saturating_add(t.n_bytes);
                    dense_elems = dense_elems.saturating_add(elems);
                }
            } else if name.starts_with("token_embd") || name == "output.weight" {
                embed_head_bytes = embed_head_bytes.saturating_add(t.n_bytes);
                if name == "output.weight" {
                    output_elems = output_elems.saturating_add(elems);
                }
            } else {
                other_bytes = other_bytes.saturating_add(t.n_bytes);
            }
        }
    }
    if tensors_seen == 0 {
        return Err(PlanError::EmptyModel);
    }
    let moe_layers = u16::try_from(per_layer_routed.iter().filter(|b| **b > 0).count())
        .map_err(|_| PlanError::Inconsistent("moe_layers"))?;
    if moe_layers == 0 {
        return Err(PlanError::Inconsistent("modelo sin expertos enrutados"));
    }
    let mut split_expected = 1_u32;
    let mut split_nos: BTreeSet<u32> = BTreeSet::new();
    let mut tensors_expected = 0_u64;
    for h in headers {
        if let Some(s) = h.split {
            split_expected = split_expected.max(s.count);
            split_nos.insert(s.no);
            tensors_expected = tensors_expected.max(s.tensors_count);
        }
    }
    let split_seen = if split_nos.is_empty() {
        1
    } else {
        u32::try_from(split_nos.len()).map_err(|_| PlanError::Inconsistent("split_seen"))?
    };
    if tensors_expected == 0 {
        tensors_expected =
            u64::try_from(tensors_seen).map_err(|_| PlanError::Inconsistent("tensors_seen"))?;
    }
    let mut ple_layers = primary.ple_layers.clone();
    if ple_layers.is_empty() && ple_table_bytes > 0 {
        ple_layers.push(u16::from(block_count > 1));
    }
    // KV: solo las capas de atención completa del modelo principal (sin MTP).
    let nextn = u16::try_from(primary.nextn_predict_layers).unwrap_or(0);
    let active_layers = usize::from(block_count.saturating_sub(nextn));
    let full_attn_layers = primary
        .recurrent_layers
        .as_ref()
        .map_or(active_layers, |rec| {
            rec.iter().take(active_layers).filter(|r| !**r).count()
        });
    let (kv_f16, kv_q8) = match (
        primary.head_count_kv,
        primary.key_length,
        primary.value_length,
    ) {
        (Some(hkv), Some(klen), Some(vlen)) => {
            let layers = u64::try_from(full_attn_layers).unwrap_or(0);
            let elems = layers
                .saturating_mul(hkv)
                .saturating_mul(klen.saturating_add(vlen));
            let q8 = elems.div_ceil(32).saturating_mul(34);
            (Some(elems.saturating_mul(2)), Some(q8))
        }
        _ => (None, None),
    };
    let active_routed_elems = if primary.expert_count == 0 {
        0_u64
    } else {
        u64::try_from(
            u128::from(routed_elems) * u128::from(primary.expert_used_count)
                / u128::from(primary.expert_count),
        )
        .unwrap_or(u64::MAX)
    };
    let active_params = dense_elems
        .saturating_add(active_routed_elems)
        .saturating_add(output_elems);
    Ok(ModelSummary {
        model_name: primary.name.clone(),
        architecture: primary.architecture.clone(),
        block_count,
        moe_layers,
        expert_count: primary.expert_count,
        expert_used_count: primary.expert_used_count,
        active_params,
        context_length: primary.context_length,
        per_layer_routed,
        per_layer_dense,
        ple_table_bytes,
        ple_table_dims,
        ple_table_type,
        ple_layers,
        embed_head_bytes,
        mtp_bytes,
        other_bytes,
        kv_bytes_per_token_f16: kv_f16,
        kv_bytes_per_token_q8_0: kv_q8,
        split_expected,
        split_seen,
        tensors_seen,
        tensors_expected,
    })
}

fn round_down_cache_mib(bytes: u64) -> u32 {
    let mib = bytes / MIB;
    let step = u64::from(MOE_CACHE_STEP_MIB);
    let rounded = (mib / step) * step;
    u32::try_from(rounded).unwrap_or(u32::MAX)
}

/// Calcula el plan intra-nodo determinista para un modelo y un presupuesto.
///
/// # Errors
/// Devuelve [`PlanError::IncompleteSplit`] si falta un shard,
/// [`PlanError::MissingPleTable`] si un `Qwen4` no tiene tabla `PLE`,
/// [`PlanError::InsufficientVram`] / [`PlanError::InsufficientRam`] si no cabe,
/// o errores de metadatos.
#[allow(clippy::too_many_lines)]
pub fn plan_intranode(
    model_id: &str,
    summary: &ModelSummary,
    budget: &NodeBudget,
) -> Result<PlacementPlan, PlanError> {
    if summary.split_expected > 1 && summary.split_seen < summary.split_expected {
        return Err(PlanError::IncompleteSplit {
            expected: summary.split_expected,
            seen: summary.split_seen,
            tensors_seen: summary.tensors_seen,
            tensors_expected: summary.tensors_expected,
        });
    }
    if summary.tensors_expected > 0
        && u64::try_from(summary.tensors_seen).unwrap_or(0) != summary.tensors_expected
    {
        return Err(PlanError::IncompleteSplit {
            expected: summary.split_expected.max(1),
            seen: summary.split_seen.max(1),
            tensors_seen: summary.tensors_seen,
            tensors_expected: summary.tensors_expected,
        });
    }
    if summary.architecture.starts_with("qwen4") && summary.ple_table_bytes == 0 {
        return Err(PlanError::MissingPleTable);
    }
    if summary.block_count == 0 || summary.moe_layers == 0 {
        return Err(PlanError::EmptyModel);
    }
    if budget.ctx_tokens == 0 {
        return Err(PlanError::Inconsistent("ctx_tokens = 0"));
    }
    if budget.moe_cache_cpu_share_bps > moev_core::placement::PLACEMENT_BPS_DENOM {
        return Err(PlanError::Inconsistent("moe_cache_cpu_share_bps > 10000"));
    }
    let block_count = summary.block_count;
    let dense_total = summary.dense_total_bytes();
    let routed_total = summary.routed_experts_total_bytes();
    let kv_bpt = if budget.kv_bytes_per_token > 0 {
        budget.kv_bytes_per_token
    } else {
        summary
            .kv_bytes_per_token_f16
            .ok_or(PlanError::Inconsistent(
                "KV desconocida; indica --kv-bytes-per-token",
            ))?
    };
    let kv_total = kv_bpt
        .checked_mul(u64::from(budget.ctx_tokens))
        .ok_or(PlanError::Inconsistent("KV total desborda"))?;
    let lazy_ple = summary.ple_table_bytes > 0;
    let ple_bpt = summary.ple_bytes_per_token()?;
    let mut gpu_layers = 0_u16;
    let mut n_cpu_moe = block_count;
    let mut moe_cache_mib = 0_u32;
    let mut vram_planned = 0_u64;
    let mut gpu_experts = 0_u64;
    if budget.vram_bytes == 0 {
        // Solo CPU: todas las capas y expertos en RAM.
        ram_check(
            dense_total
                .saturating_add(routed_total)
                .saturating_add(summary.embed_head_bytes)
                .saturating_add(summary.mtp_bytes)
                .saturating_add(summary.other_bytes),
            budget.ram_bytes,
        )?;
    } else {
        let base = dense_total
            .saturating_add(kv_total)
            .saturating_add(budget.reserve_vram_bytes);
        if base > budget.vram_bytes {
            return Err(PlanError::InsufficientVram {
                need_bytes: base,
                budget_bytes: budget.vram_bytes,
            });
        }
        let remaining = budget.vram_bytes - base;
        if routed_total <= remaining {
            gpu_experts = routed_total;
            n_cpu_moe = 0;
        } else {
            let need_offload = routed_total - remaining;
            let mut acc = 0_u64;
            let mut prefix = block_count;
            for (i, bytes) in summary.per_layer_routed.iter().enumerate() {
                acc = acc.saturating_add(*bytes);
                if acc >= need_offload {
                    prefix = u16::try_from(i + 1)
                        .map_err(|_| PlanError::Inconsistent("prefijo de capas"))?;
                    break;
                }
            }
            if acc < need_offload {
                return Err(PlanError::InsufficientVram {
                    need_bytes: base.saturating_add(routed_total),
                    budget_bytes: budget.vram_bytes,
                });
            }
            n_cpu_moe = prefix;
            gpu_experts = routed_total - acc;
            let leftover = budget
                .vram_bytes
                .saturating_sub(base.saturating_add(gpu_experts));
            let cache = round_down_cache_mib(leftover);
            moe_cache_mib = cache;
            vram_planned = base
                .saturating_add(gpu_experts)
                .saturating_add(u64::from(cache).saturating_mul(MIB));
            if vram_planned > budget.vram_bytes {
                return Err(PlanError::Inconsistent("caché excede la VRAM"));
            }
        }
        if gpu_experts == routed_total {
            vram_planned = base.saturating_add(gpu_experts);
        }
        gpu_layers = block_count;
        let offloaded = routed_total - gpu_experts;
        ram_check(
            offloaded
                .saturating_add(summary.embed_head_bytes)
                .saturating_add(summary.mtp_bytes)
                .saturating_add(summary.other_bytes),
            budget.ram_bytes,
        )?;
    }
    let experts_offloaded = routed_total - gpu_experts;
    let ram_planned = experts_offloaded
        .saturating_add(summary.embed_head_bytes)
        .saturating_add(summary.mtp_bytes)
        .saturating_add(summary.other_bytes)
        .saturating_add(if gpu_layers == 0 { dense_total } else { 0 });
    let mut layers = vec![0_u8; usize::from(block_count)];
    for (i, bits) in layers.iter_mut().enumerate() {
        if u16::try_from(i).unwrap_or(u16::MAX) < gpu_layers {
            *bits |= LAYER_MEDIUM_DENSE_VRAM;
        }
        if summary.per_layer_routed.get(i).copied().unwrap_or(0) > 0
            && u16::try_from(i).unwrap_or(u16::MAX) < n_cpu_moe
        {
            *bits |= LAYER_MEDIUM_EXPERTS_RAM;
        }
        if lazy_ple && summary.ple_layers.iter().any(|l| usize::from(*l) == i) {
            *bits |= LAYER_MEDIUM_PLE_SSD;
        }
    }
    let plan = PlacementPlan {
        model_id: model_id.to_string(),
        architecture: summary.architecture.clone(),
        block_count,
        moe_layer_count: summary.moe_layers,
        n_cpu_moe,
        gpu_layers,
        ctx_tokens: budget.ctx_tokens,
        kv_bytes_per_token: kv_bpt,
        ple_bytes_per_token: ple_bpt,
        vram_budget_bytes: budget.vram_bytes,
        ram_budget_bytes: budget.ram_bytes,
        reserve_vram_bytes: budget.reserve_vram_bytes,
        dense_bytes: dense_total,
        routed_expert_bytes: routed_total,
        ple_table_bytes: summary.ple_table_bytes,
        embed_head_bytes: summary.embed_head_bytes,
        mtp_bytes: summary.mtp_bytes,
        vram_planned_bytes: vram_planned,
        ram_planned_bytes: ram_planned,
        moe_cache_mib,
        moe_cache_cpu_share_bps: budget.moe_cache_cpu_share_bps,
        lazy_ple,
        layers,
        sig: None,
    };
    plan.validate()?;
    Ok(plan)
}

const fn ram_check(need: u64, budget: u64) -> Result<(), PlanError> {
    if budget > 0 && need > budget {
        return Err(PlanError::InsufficientRam {
            need_bytes: need,
            budget_bytes: budget,
        });
    }
    Ok(())
}

/// Argumentos de `llama-server` derivados del plan (sin `-m`).
///
/// Incluye `-ngl`, `-fa on`, `-c`, `--load-mode mmap`, `--fit off`, la
/// colocación `PLE` (`--lazy-mode on`, `-ot per_layer_token_embd=CPU`,
/// `--ple`), el offload de expertos (`-ncmoe N` / `-cmoe`) y la caché
/// (`--moe-cache-mib`, `--moe-cache-cpu-share`).
///
/// # Errors
/// Devuelve [`PlacementError`] si el plan no pasa [`PlacementPlan::validate`].
pub fn llama_server_args(
    plan: &PlacementPlan,
    model_path: &str,
    ple_path: Option<&str>,
) -> Result<Vec<String>, PlacementError> {
    plan.validate()?;
    let mut args: Vec<String> = Vec::new();
    args.push("-m".into());
    args.push(model_path.into());
    if plan.lazy_ple {
        if let Some(p) = ple_path {
            args.push("--ple".into());
            args.push(p.into());
        }
    }
    let ngl = if plan.gpu_layers == plan.block_count {
        "99".to_string()
    } else {
        plan.gpu_layers.to_string()
    };
    args.push("-ngl".into());
    args.push(ngl);
    args.push("-fa".into());
    args.push("on".into());
    args.push("-c".into());
    args.push(plan.ctx_tokens.to_string());
    args.push("--fit".into());
    args.push("off".into());
    args.push("--load-mode".into());
    args.push("mmap".into());
    if plan.lazy_ple {
        args.push("--lazy-mode".into());
        args.push("on".into());
        args.push("-ot".into());
        args.push("per_layer_token_embd=CPU".into());
    }
    if plan.n_cpu_moe >= plan.block_count {
        args.push("-cmoe".into());
    } else if plan.n_cpu_moe > 0 {
        args.push("-ncmoe".into());
        args.push(plan.n_cpu_moe.to_string());
    }
    if plan.moe_cache_mib > 0 {
        args.push("--moe-cache-mib".into());
        args.push(plan.moe_cache_mib.to_string());
        let share = f64::from(plan.moe_cache_cpu_share_bps) / f64::from(PLACEMENT_BPS_DENOM);
        args.push("--moe-cache-cpu-share".into());
        args.push(format!("{share:.4}"));
    }
    Ok(args)
}

/// Construye las entradas del modelo de coste (`iter-82`) desde el plan y el
/// resumen: expertos en RAM según `layers`, parámetros activos y bytes `mmap`.
#[must_use]
pub fn cost_inputs(plan: &PlacementPlan, summary: &ModelSummary, prompt_tokens: u32) -> CostInputs {
    let routed_offloaded_bytes = plan
        .layers
        .iter()
        .enumerate()
        .filter(|(_, bits)| **bits & LAYER_MEDIUM_EXPERTS_RAM != 0)
        .map(|(i, _)| summary.per_layer_routed.get(i).copied().unwrap_or(0))
        .fold(0_u64, u64::saturating_add);
    CostInputs {
        prompt_tokens,
        active_params: summary.active_params,
        expert_count: summary.expert_count,
        expert_used_count: summary.expert_used_count,
        routed_offloaded_bytes,
        mmap_weights_bytes: summary.mmap_weights_bytes(),
    }
}

/// Verifica un plan declarado recomputándolo desde el modelo y el presupuesto.
///
/// # Errors
/// Devuelve [`PlanError::Mismatch`] si algún campo o el hash difieren, o el
/// error del recomputo.
pub fn verify_plan(
    plan: &PlacementPlan,
    summary: &ModelSummary,
    budget: &NodeBudget,
) -> Result<(), PlanError> {
    let recomputed = plan_intranode(&plan.model_id, summary, budget)?;
    let mut declared = plan.clone();
    declared.sig = None;
    if declared != recomputed {
        return Err(PlanError::Mismatch("campos del plan"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]

    use super::{
        cost_inputs, llama_server_args, plan_intranode, summarize_model, verify_plan, ModelSummary,
        NodeBudget, PlanError, MIB, PLE_ROWS_PER_TOKEN,
    };
    use crate::gguf::{GgufHeader, GgufSplit, GgufTensor};
    use moev_core::placement::{
        estimate_cost, CostBottleneck, CostProfile, LAYER_MEDIUM_DENSE_VRAM, LAYER_MEDIUM_PLE_SSD,
    };

    fn qwen4_like_summary(split_expected: u32, split_seen: u32) -> ModelSummary {
        let blocks = 41_usize;
        let mut routed = vec![0_u64; blocks];
        // 40 capas MoE; la última (bloque 40) es MTP. Total ~12.562 GB.
        for (i, slot) in routed.iter_mut().enumerate().take(40) {
            *slot = if i % 2 == 0 { 314_000_000 } else { 314_100_000 };
        }
        let dense = vec![34_000_000_u64; blocks];
        ModelSummary {
            model_name: "Qwen4 35B A3B test".into(),
            architecture: "qwen4exp".into(),
            block_count: 41,
            moe_layers: 40,
            expert_count: 256,
            expert_used_count: 8,
            active_params: 3_000_000_000,
            context_length: Some(1_048_576),
            per_layer_routed: routed,
            per_layer_dense: dense,
            ple_table_bytes: 21_760_487_616,
            ple_table_dims: Some(vec![128, 160_003_584]),
            ple_table_type: Some(8), // Q8_0
            ple_layers: vec![1],
            embed_head_bytes: 1_443_000_000,
            mtp_bytes: 10_000_000,
            other_bytes: 5_000_000,
            kv_bytes_per_token_f16: Some(20_480),
            kv_bytes_per_token_q8_0: Some(10_880),
            split_expected,
            split_seen,
            tensors_seen: if split_seen >= split_expected {
                912
            } else {
                911
            },
            tensors_expected: 912,
        }
    }

    fn has_pair(args: &[String], a: &str, b: &str) -> bool {
        args.windows(2)
            .any(|w| w.first().is_some_and(|x| x == a) && w.get(1).is_some_and(|x| x == b))
    }

    #[test]
    fn ple_bytes_por_token_q8_y_bf16() {
        let s = qwen4_like_summary(1, 1);
        // 16 filas × 128 valores a Q8_0: 2048/32 × 34 = 2176 B.
        assert_eq!(s.ple_bytes_per_token().expect("ple"), 2_176);
        let mut bf16 = s;
        bf16.ple_table_type = Some(30); // BF16
        assert_eq!(bf16.ple_bytes_per_token().expect("ple bf16"), 4_096);
        assert_eq!(PLE_ROWS_PER_TOKEN, 16);
    }

    #[test]
    fn plan_24gb_cabe_todo_en_vram() {
        let s = qwen4_like_summary(1, 1);
        let gib = 1024_u64 * MIB;
        let budget = NodeBudget {
            // 2 × RTX 3060 12 GB.
            vram_bytes: 24 * gib,
            ram_bytes: 200 * gib,
            reserve_vram_bytes: 2 * gib,
            ctx_tokens: 32_768,
            kv_bytes_per_token: 0,
            moe_cache_cpu_share_bps: 0,
        };
        let p = plan_intranode("qwen4-35b-a3b", &s, &budget).expect("plan 24 GB");
        assert_eq!(p.n_cpu_moe, 0);
        assert_eq!(p.gpu_layers, 41);
        assert!(p.lazy_ple);
        assert_eq!(p.ple_bytes_per_token, 2_176);
        assert_eq!(p.experts_ram_layers(), 0);
        assert_eq!(p.moe_cache_mib, 0);
        assert!(p.vram_planned_bytes <= budget.vram_bytes);
        assert_eq!(
            p.layers[1] & (LAYER_MEDIUM_DENSE_VRAM | LAYER_MEDIUM_PLE_SSD),
            LAYER_MEDIUM_DENSE_VRAM | LAYER_MEDIUM_PLE_SSD
        );
        let args = llama_server_args(&p, "model.gguf", Some("ngram.gguf")).expect("args");
        assert!(has_pair(&args, "-ngl", "99"));
        assert!(has_pair(&args, "--lazy-mode", "on"));
        assert!(has_pair(&args, "-ot", "per_layer_token_embd=CPU"));
        assert!(has_pair(&args, "--ple", "ngram.gguf"));
        assert!(!args.iter().any(|a| a == "-ncmoe" || a == "-cmoe"));
        verify_plan(&p, &s, &budget).expect("verify");
    }

    #[test]
    fn plan_12gb_offload_expertos_a_ram_y_cache() {
        let s = qwen4_like_summary(1, 1);
        let gib = 1024_u64 * MIB;
        let budget = NodeBudget {
            vram_bytes: 12 * gib,
            ram_bytes: 64 * gib,
            reserve_vram_bytes: 512 * MIB,
            ctx_tokens: 32_768,
            kv_bytes_per_token: 0,
            moe_cache_cpu_share_bps: 0,
        };
        let p = plan_intranode("qwen4-35b-a3b", &s, &budget).expect("plan 12 GB");
        assert!(p.n_cpu_moe > 0 && p.n_cpu_moe < 41, "ncmoe={}", p.n_cpu_moe);
        assert_eq!(p.experts_ram_layers(), p.moe_layer_count.min(p.n_cpu_moe));
        assert!(p.moe_cache_mib > 0 && p.moe_cache_mib.is_multiple_of(super::MOE_CACHE_STEP_MIB));
        assert!(p.vram_planned_bytes <= budget.vram_bytes);
        assert!(p.ram_planned_bytes > 0);
        let args = llama_server_args(&p, "model.gguf", Some("ngram.gguf")).expect("args");
        assert!(args.iter().any(|a| a == "-ncmoe"));
        assert!(args.iter().any(|a| a == "--moe-cache-mib"));
        assert!(args.iter().any(|a| a == "per_layer_token_embd=CPU"));
        verify_plan(&p, &s, &budget).expect("verify");
        // Un presupuesto de RAM menor que los expertos offloaded falla cerrado.
        let tight = NodeBudget {
            ram_bytes: 1024 * MIB,
            ..budget
        };
        assert!(matches!(
            plan_intranode("qwen4-35b-a3b", &s, &tight),
            Err(PlanError::InsufficientRam { .. })
        ));
    }

    #[test]
    fn plan_cpu_only_y_args_cmoe() {
        let s = qwen4_like_summary(1, 1);
        let budget = NodeBudget {
            vram_bytes: 0,
            ram_bytes: 256 * MIB * 1024,
            reserve_vram_bytes: 0,
            ctx_tokens: 4096,
            kv_bytes_per_token: 0,
            moe_cache_cpu_share_bps: 0,
        };
        let p = plan_intranode("qwen4-35b-a3b", &s, &budget).expect("plan CPU");
        assert_eq!(p.gpu_layers, 0);
        assert_eq!(p.n_cpu_moe, 41);
        assert_eq!(p.vram_planned_bytes, 0);
        assert_eq!(p.experts_ram_layers(), 40);
        assert!(p.ram_planned_bytes > s.routed_experts_total_bytes());
        let args = llama_server_args(&p, "model.gguf", None).expect("args");
        assert!(has_pair(&args, "-ngl", "0"));
        assert!(args.iter().any(|a| a == "-cmoe"));
        assert!(!args.iter().any(|a| a == "--ple"));
        verify_plan(&p, &s, &budget).expect("verify");
    }

    #[test]
    fn plan_rechaza_shard_ausente_ple_ausente_y_vram_corta() {
        let inc = qwen4_like_summary(2, 1);
        let budget = NodeBudget {
            vram_bytes: 24 * MIB * 1024,
            ram_bytes: 0,
            reserve_vram_bytes: 0,
            ctx_tokens: 4096,
            kv_bytes_per_token: 0,
            moe_cache_cpu_share_bps: 0,
        };
        assert!(matches!(
            plan_intranode("m", &inc, &budget),
            Err(PlanError::IncompleteSplit {
                expected: 2,
                seen: 1,
                ..
            })
        ));
        let mut no_ple = qwen4_like_summary(1, 1);
        no_ple.ple_table_bytes = 0;
        no_ple.ple_table_dims = None;
        no_ple.ple_table_type = None;
        assert_eq!(
            plan_intranode("m", &no_ple, &budget),
            Err(PlanError::MissingPleTable)
        );
        let s = qwen4_like_summary(1, 1);
        let tiny = NodeBudget {
            vram_bytes: 1024 * MIB,
            ..budget
        };
        assert!(matches!(
            plan_intranode("m", &s, &tiny),
            Err(PlanError::InsufficientVram { .. })
        ));
        // Contexto que no cabe en VRAM: kv total domina.
        let huge_ctx = NodeBudget {
            vram_bytes: 3 * 1024 * MIB,
            reserve_vram_bytes: 512 * MIB,
            ctx_tokens: 200_000,
            ..budget
        };
        assert!(matches!(
            plan_intranode("m", &s, &huge_ctx),
            Err(PlanError::InsufficientVram { .. })
        ));
    }

    #[test]
    fn plan_detecta_manipulacion_al_verificar() {
        let s = qwen4_like_summary(1, 1);
        let budget = NodeBudget {
            vram_bytes: 12 * MIB * 1024,
            ram_bytes: 64 * MIB * 1024,
            reserve_vram_bytes: 1024 * MIB,
            ctx_tokens: 32_768,
            kv_bytes_per_token: 0,
            moe_cache_cpu_share_bps: 0,
        };
        let p = plan_intranode("m", &s, &budget).expect("plan");
        let mut edited = p.clone();
        edited.moe_cache_mib = edited.moe_cache_mib.saturating_add(64);
        assert!(matches!(
            verify_plan(&edited, &s, &budget),
            Err(PlanError::Mismatch(_))
        ));
        let enc = p.encode_signed().expect("encode");
        let dec = moev_core::placement::PlacementPlan::decode_strict(&enc).expect("decode");
        verify_plan(&dec, &s, &budget).expect("verify tras decode");
    }

    #[test]
    fn cost_inputs_y_estimacion_12gb_vs_24gb() {
        let s = qwen4_like_summary(1, 1);
        let gib = 1024_u64 * MIB;
        let budget_24 = NodeBudget {
            vram_bytes: 24 * gib,
            ram_bytes: 200 * gib,
            reserve_vram_bytes: 2 * gib,
            ctx_tokens: 32_768,
            kv_bytes_per_token: 0,
            moe_cache_cpu_share_bps: 0,
        };
        let plan_24 = plan_intranode("qwen4-35b-a3b", &s, &budget_24).expect("plan 24 GB");
        let inputs_24 = cost_inputs(&plan_24, &s, 512);
        assert_eq!(inputs_24.routed_offloaded_bytes, 0);
        assert_eq!(inputs_24.active_params, 3_000_000_000);
        assert_eq!(inputs_24.mmap_weights_bytes, s.mmap_weights_bytes());
        let profile = CostProfile::iter81_node();
        let e24 = estimate_cost(&plan_24, &inputs_24, &profile).expect("coste 24 GB");
        assert_eq!(e24.ram_experts_ms, 0);
        assert_eq!(e24.ttft_ms, e24.gpu_compute_ms);
        assert_eq!(e24.bottleneck, CostBottleneck::GpuCompute);
        // G5: 32 768 tokens × 20 480 B = 640 MiB.
        assert_eq!(e24.kv_total_bytes, 640 * MIB);
        assert_eq!(
            e24.vram_with_baseline_bytes,
            plan_24.vram_planned_bytes + profile.gpu_baseline_vram_bytes
        );
        assert_eq!(
            e24.ram_with_overhead_bytes,
            plan_24.ram_planned_bytes + profile.cuda_context_ram_bytes + s.mmap_weights_bytes()
        );
        // Con 12 GiB hay expertos en RAM y el prefill de 512 tokens pasa a RAM.
        let budget_12 = NodeBudget {
            vram_bytes: 12 * gib,
            ram_bytes: 200 * gib,
            reserve_vram_bytes: 512 * MIB,
            ctx_tokens: 32_768,
            kv_bytes_per_token: 0,
            moe_cache_cpu_share_bps: 0,
        };
        let plan_12 = plan_intranode("qwen4-35b-a3b", &s, &budget_12).expect("plan 12 GB");
        let inputs_12 = cost_inputs(&plan_12, &s, 512);
        assert!(inputs_12.routed_offloaded_bytes > 0);
        let e12 = estimate_cost(&plan_12, &inputs_12, &profile).expect("coste 12 GB");
        assert!(e12.ram_experts_ms > e12.gpu_compute_ms);
        assert_eq!(e12.bottleneck, CostBottleneck::RamBandwidth);
        assert!(e12.ttft_ms > e24.ttft_ms);
    }

    /// Resumen con los bytes reales de Qwen4-35B-A3B `Q3_K_XL` + `ngram-Q8_0`
    /// (cabeceras leídas en iter-82): `active_params = 3 385 106 304`,
    /// 41 capas `MoE`, 5 953 814 528 B en las primeras 17 capas.
    fn qwen4_real_summary() -> ModelSummary {
        let routed = vec![
            291_504_128,
            291_504_128,
            318_767_104,
            381_681_664,
            346_030_080,
            291_504_128,
            373_293_056,
            373_293_056,
            373_293_056,
            346_030_080,
            373_293_056,
            346_030_080,
            346_030_080,
            373_293_056,
            373_293_056,
            373_293_056,
            381_681_664,
            373_293_056,
            373_293_056,
            427_819_008,
            373_293_056,
            427_819_008,
            373_293_056,
            373_293_056,
            373_293_056,
            427_819_008,
            373_293_056,
            427_819_008,
            373_293_056,
            373_293_056,
            373_293_056,
            381_681_664,
            427_819_008,
            400_556_032,
            346_030_080,
            346_030_080,
            373_293_056,
            346_030_080,
            346_030_080,
            427_819_008,
            452_984_832,
        ];
        let dense = vec![
            50_541_312, 92_648_192, 50_541_312, 48_053_248, 50_541_312, 50_541_312, 50_541_312,
            48_053_248, 50_541_312, 50_541_312, 50_541_312, 48_053_248, 50_541_312, 50_541_312,
            50_541_312, 48_053_248, 50_541_312, 50_541_312, 50_541_312, 48_053_248, 50_541_312,
            50_541_312, 50_541_312, 48_053_248, 50_541_312, 50_541_312, 50_541_312, 48_053_248,
            50_541_312, 50_541_312, 50_541_312, 48_053_248, 50_541_312, 50_541_312, 50_541_312,
            48_053_248, 50_541_312, 50_541_312, 50_541_312, 48_053_248, 26_655_744,
        ];
        ModelSummary {
            model_name: "Qwen4 35B A3B".into(),
            architecture: "qwen4exp".into(),
            block_count: 41,
            moe_layers: 41,
            expert_count: 256,
            expert_used_count: 8,
            active_params: 3_385_106_304,
            context_length: Some(1_048_576),
            per_layer_routed: routed,
            per_layer_dense: dense,
            ple_table_bytes: 21_760_487_424,
            ple_table_dims: Some(vec![128, 160_003_584]),
            ple_table_type: Some(8),
            ple_layers: vec![1],
            embed_head_bytes: 1_434_296_320,
            mtp_bytes: 7_151_616,
            other_bytes: 8_421_376,
            kv_bytes_per_token_f16: Some(20_480),
            kv_bytes_per_token_q8_0: Some(10_880),
            split_expected: 2,
            split_seen: 2,
            tensors_seen: 912,
            tensors_expected: 912,
        }
    }

    #[test]
    fn cost_inputs_qwen4_recalibrado_reproduce_ttft_medido() {
        let s = qwen4_real_summary();
        let gib = 1024_u64 * MIB;
        let budget = |vram_gib: u64| NodeBudget {
            vram_bytes: vram_gib * gib,
            ram_bytes: 128 * gib,
            reserve_vram_bytes: 1024 * MIB,
            ctx_tokens: 8192,
            kv_bytes_per_token: 0,
            moe_cache_cpu_share_bps: 0,
        };
        let profile = CostProfile::for_architecture(&s.architecture);
        assert_eq!(profile, CostProfile::qwen4_iter82_node());
        let plan_24 = plan_intranode("qwen4-35b-a3b", &s, &budget(24)).expect("plan 24 GiB");
        let plan_12 = plan_intranode("qwen4-35b-a3b", &s, &budget(12)).expect("plan 12 GiB");
        assert_eq!(plan_24.n_cpu_moe, 0);
        assert_eq!(plan_12.n_cpu_moe, 17);
        let inputs_24 = cost_inputs(&plan_24, &s, 2081);
        let inputs_12 = cost_inputs(&plan_12, &s, 2081);
        assert_eq!(inputs_24.active_params, 3_385_106_304);
        assert_eq!(inputs_24.routed_offloaded_bytes, 0);
        assert_eq!(inputs_12.routed_offloaded_bytes, 5_953_814_528);
        assert_eq!(
            inputs_24.mmap_weights_bytes, 18_761_698_816,
            "todos los tensores menos la tabla PLE"
        );
        let e24 = estimate_cost(&plan_24, &inputs_24, &profile).expect("coste 24 GiB");
        let e12 = estimate_cost(&plan_12, &inputs_12, &profile).expect("coste 12 GiB");
        assert_eq!(
            (e24.gpu_compute_ms, e24.ram_experts_ms, e24.ttft_ms),
            (2_944, 0, 2_944)
        );
        assert_eq!(
            (e12.gpu_compute_ms, e12.ram_experts_ms, e12.ttft_ms),
            (2_944, 28_644, 28_644)
        );
        assert_eq!(e24.bottleneck, CostBottleneck::GpuCompute);
        assert_eq!(e12.bottleneck, CostBottleneck::RamBandwidth);
        assert_eq!(e12.expert_traffic_bytes, 387_184_001_024);
        assert_eq!(e24.kv_total_bytes, 160 * MIB);
        assert_eq!(e12.kv_total_bytes, 160 * MIB);
        // Mismos datos con el perfil de iter-81: 1 394 ms y 9 602 ms (no se toca).
        let old = CostProfile::iter81_node();
        let old24 = estimate_cost(&plan_24, &inputs_24, &old).expect("coste 24 GiB iter-81");
        let old12 = estimate_cost(&plan_12, &inputs_12, &old).expect("coste 12 GiB iter-81");
        assert_eq!(old24.ttft_ms, 1_394);
        assert_eq!(old12.ttft_ms, 9_602);
        assert_eq!(old12.bottleneck, CostBottleneck::RamBandwidth);
    }

    #[test]
    fn summarize_clasifica_tensores_y_detecta_split() {
        let tensor = |name: &str, dims: Vec<u64>, ty: u32, n: u64| GgufTensor {
            name: name.into(),
            dims,
            ggml_type: ty,
            offset: 0,
            n_bytes: n,
        };
        let h = GgufHeader {
            version: 3,
            architecture: "qwen4exp".into(),
            name: "Qwen4".into(),
            block_count: 2,
            expert_count: 256,
            expert_used_count: 8,
            context_length: Some(1_048_576),
            head_count_kv: Some(2),
            key_length: Some(256),
            value_length: Some(256),
            recurrent_layers: Some(vec![true, false]),
            full_attention_interval: None,
            nextn_predict_layers: 0,
            ple_layers: vec![1],
            ple_heads_per_ngram: Some(8),
            ple_ngram_size: Some(3),
            tensors: vec![
                tensor("blk.0.ffn_gate_exps.weight", vec![1], 0, 100),
                tensor("blk.0.ffn_up_exps.weight", vec![1], 0, 50),
                tensor("blk.0.ffn_gate_shexp.weight", vec![1], 0, 10),
                tensor("blk.0.attn_q.weight", vec![1], 0, 20),
                tensor("blk.0.nextn.eh_proj.weight", vec![1], 0, 5),
                tensor("token_embd.weight", vec![1], 0, 30),
                tensor("output.weight", vec![1], 0, 7),
                tensor("output_norm.weight", vec![1], 0, 2),
            ],
            split: Some(GgufSplit {
                no: 0,
                count: 2,
                tensors_count: 9,
            }),
        };
        let s = summarize_model(std::slice::from_ref(&h)).expect("resumen");
        assert_eq!(s.block_count, 2);
        assert_eq!(s.moe_layers, 1);
        assert_eq!(s.per_layer_routed, vec![150, 0]);
        assert_eq!(s.per_layer_dense, vec![30, 0]);
        assert_eq!(s.embed_head_bytes, 37);
        assert_eq!(s.mtp_bytes, 5);
        assert_eq!(s.other_bytes, 2);
        assert_eq!(s.split_expected, 2);
        assert_eq!(s.split_seen, 1);
        assert_eq!(s.tensors_seen, 8);
        assert_eq!(s.tensors_expected, 9);
        // Con un shard secundario PLE (sin arquitectura/block_count) el split se completa.
        let mut ple_shard = h.clone();
        ple_shard.architecture = String::new();
        ple_shard.name = "ple-shard".into();
        ple_shard.block_count = 0;
        ple_shard.expert_count = 0;
        ple_shard.expert_used_count = 0;
        ple_shard.tensors = vec![tensor(
            "per_layer_token_embd.weight",
            vec![128, 160_003_584],
            8,
            21_760_487_616,
        )];
        ple_shard.split = Some(GgufSplit {
            no: 1,
            count: 2,
            tensors_count: 9,
        });
        let full = summarize_model(&[h, ple_shard]).expect("primario + PLE");
        assert_eq!(full.tensors_seen, 9);
        assert_eq!(full.tensors_expected, 9);
        assert_eq!(full.split_seen, 2);
        assert_eq!(full.ple_table_bytes, 21_760_487_616);
        assert_eq!(full.architecture, "qwen4exp");
        assert_eq!(full.block_count, 2);
        // Activos: dense 2 + routed 2×8/256 (0) + output 1 = 3.
        assert_eq!(s.active_params, 3);
        // 2 bloques, 1 capa de atención completa (la 2.ª es recurrente) × 2 kv × 512 × 2 B.
        assert_eq!(s.kv_bytes_per_token_f16, Some(2_048));
        assert_eq!(s.kv_bytes_per_token_q8_0, Some(32 * 34));
        assert_eq!(
            summarize_model(&[]).expect_err("vacío"),
            PlanError::EmptyModel
        );
    }
}
