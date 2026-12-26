//! Plan de colocación intra-nodo por medio (`PLAN1`, `iter-80`).
//!
//! El plan reparte un modelo `MoE` entre los tres medios de un nodo:
//! **VRAM** (capas densas y expertos enrutados que caben en GPU), **RAM**
//! (expertos enrutados que no caben en VRAM, embeddings y MTP) y **SSD**
//! (tabla `PLE` de n-gramas, leída bajo demanda con `mmap`).
//!
//! El plan es determinista y se codifica en binario estricto (`PLAN1`) con un
//! resumen `BLAKE3` (`plan_hash`). El gateway o un operador pueden verificar
//! el plan recomputándolo desde la cabecera `GGUF` del modelo
//! (`moev-prefill::placement`), sin confiar en el JSON declarado.
//!
//! Límites honestos: el plan describe **dónde se coloca cada tensor**, no
//! prueba la ejecución por capa de un motor externo (`llama.cpp` no emite
//! recibos por capa); `PLAN1` es un compromiso de colocación, no un recibo de
//! cómputo.

#![allow(clippy::module_name_repetitions)]

use crate::error::CoreError;
use ed25519_dalek::{Signature, Signer, VerifyingKey};

/// Magia del plan binario de colocación.
pub const PLACEMENT_PLAN_MAGIC: [u8; 5] = *b"PLAN1";
/// Versión del formato `PLAN1`.
pub const PLACEMENT_PLAN_VERSION: u16 = 1;
/// Máximo de bloques (capas) modelados en un plan.
pub const MAX_PLACEMENT_LAYERS: u16 = 512;
/// Longitud máxima del `model_id`.
pub const MAX_PLACEMENT_MODEL_ID: usize = 128;
/// Longitud máxima de la arquitectura `GGUF`.
pub const MAX_PLACEMENT_ARCH: usize = 64;
/// Base de puntos básicos (1 = 0,01 %) para `moe_cache_cpu_share_bps`.
pub const PLACEMENT_BPS_DENOM: u16 = 10_000;
/// Capa con su parte densa en VRAM (bit 0 de `layers[i]`).
pub const LAYER_MEDIUM_DENSE_VRAM: u8 = 1 << 0;
/// Capa con expertos enrutados en RAM (bit 1 de `layers[i]`).
pub const LAYER_MEDIUM_EXPERTS_RAM: u8 = 1 << 1;
/// Capa con tabla `PLE` en SSD (bit 2 de `layers[i]`).
pub const LAYER_MEDIUM_PLE_SSD: u8 = 1 << 2;
/// Máscara válida de bits de medio por capa.
pub const LAYER_MEDIUM_MASK: u8 =
    LAYER_MEDIUM_DENSE_VRAM | LAYER_MEDIUM_EXPERTS_RAM | LAYER_MEDIUM_PLE_SSD;

/// Errores del plan de colocación.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlacementError {
    /// Magia incorrecta.
    BadMagic,
    /// Versión no soportada.
    BadVersion(u16),
    /// Registro truncado o con bytes sobrantes.
    BadLength,
    /// Cadena UTF-8 inválida.
    BadUtf8,
    /// Identificador, arquitectura o conteo fuera de límites.
    BadField(&'static str),
    /// Invariante del plan incumplida.
    Invariant(&'static str),
}

impl core::fmt::Display for PlacementError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::BadMagic => write!(f, "PLAN1: magia inválida"),
            Self::BadVersion(v) => write!(f, "PLAN1: versión no soportada {v}"),
            Self::BadLength => write!(f, "PLAN1: longitud inválida"),
            Self::BadUtf8 => write!(f, "PLAN1: cadena UTF-8 inválida"),
            Self::BadField(s) => write!(f, "PLAN1: campo inválido ({s})"),
            Self::Invariant(s) => write!(f, "PLAN1: invariante incumplida ({s})"),
        }
    }
}

impl std::error::Error for PlacementError {}

/// Plan de colocación intra-nodo (`PLAN1`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacementPlan {
    /// Identificador del modelo en el gateway (p. ej. `qwen4-35b-a3b`).
    pub model_id: String,
    /// Arquitectura `GGUF` (p. ej. `qwen4exp`, `qwen3moe`).
    pub architecture: String,
    /// Número de bloques del modelo (`blk.0`..`blk.N-1`, incluye MTP si existe).
    pub block_count: u16,
    /// Número de capas con expertos enrutados.
    pub moe_layer_count: u16,
    /// Número de capas iniciales cuyos expertos enrutados van a RAM
    /// (`-ncmoe N` de `llama.cpp`; `0` = todos en VRAM; `block_count` = `-cmoe`).
    pub n_cpu_moe: u16,
    /// Capas cuya parte densa va en VRAM (`0` = inferencia en CPU).
    pub gpu_layers: u16,
    /// Contexto planificado (tokens).
    pub ctx_tokens: u32,
    /// Bytes de `KV` por token del plan.
    pub kv_bytes_per_token: u64,
    /// Bytes de tabla `PLE` leídos por token (0 si no hay `PLE`).
    pub ple_bytes_per_token: u64,
    /// Presupuesto total de VRAM (suma de GPUs).
    pub vram_budget_bytes: u64,
    /// Presupuesto de RAM anfitrión (0 = no se comprueba).
    pub ram_budget_bytes: u64,
    /// Reserva de VRAM (buffers de cómputo, estado fijo, fragmentación).
    pub reserve_vram_bytes: u64,
    /// Bytes de la parte densa (atención/SSM/HC, expertos compartidos, `PLE` pequeño).
    pub dense_bytes: u64,
    /// Bytes totales de expertos enrutados.
    pub routed_expert_bytes: u64,
    /// Bytes de la tabla `PLE` (shard externo o tensor `per_layer_token_embd`).
    pub ple_table_bytes: u64,
    /// Bytes de embeddings de token y cabeza de salida (RAM).
    pub embed_head_bytes: u64,
    /// Bytes de capas MTP / `nextn` (RAM).
    pub mtp_bytes: u64,
    /// Bytes planificados en VRAM (denso + expertos GPU + KV + reserva + caché).
    pub vram_planned_bytes: u64,
    /// Bytes planificados en RAM (expertos offloaded + embeddings + MTP + otro).
    pub ram_planned_bytes: u64,
    /// Caché de expertos en VRAM (`--moe-cache-mib`), 0 si no aplica.
    pub moe_cache_mib: u32,
    /// Porcentaje (en puntos básicos) de fallos de caché que computa la CPU.
    pub moe_cache_cpu_share_bps: u16,
    /// `true` si la tabla `PLE` se lee de SSD bajo demanda (`--lazy-mode on`).
    pub lazy_ple: bool,
    /// Un byte por bloque: bits [`LAYER_MEDIUM_DENSE_VRAM`],
    /// [`LAYER_MEDIUM_EXPERTS_RAM`] y [`LAYER_MEDIUM_PLE_SSD`].
    pub layers: Vec<u8>,
    /// Firma Ed25519 opcional del operador sobre `encode_body()`.
    pub sig: Option<Signature>,
}

fn put_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put_str(out: &mut Vec<u8>, s: &str) -> Result<(), PlacementError> {
    let len = u16::try_from(s.len()).map_err(|_| PlacementError::BadField("longitud de cadena"))?;
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(s.as_bytes());
    Ok(())
}

struct Cursor<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], PlacementError> {
        let end = self.pos.checked_add(n).ok_or(PlacementError::BadLength)?;
        if end > self.buf.len() {
            return Err(PlacementError::BadLength);
        }
        let slice = &self.buf[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, PlacementError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, PlacementError> {
        let b: [u8; 2] = self
            .take(2)?
            .try_into()
            .map_err(|_| PlacementError::BadLength)?;
        Ok(u16::from_le_bytes(b))
    }

    fn u32(&mut self) -> Result<u32, PlacementError> {
        let b: [u8; 4] = self
            .take(4)?
            .try_into()
            .map_err(|_| PlacementError::BadLength)?;
        Ok(u32::from_le_bytes(b))
    }

    fn u64(&mut self) -> Result<u64, PlacementError> {
        let b: [u8; 8] = self
            .take(8)?
            .try_into()
            .map_err(|_| PlacementError::BadLength)?;
        Ok(u64::from_le_bytes(b))
    }

    fn str(&mut self) -> Result<String, PlacementError> {
        let len = usize::from(self.u16()?);
        let bytes = self.take(len)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| PlacementError::BadUtf8)
    }
}

impl PlacementPlan {
    /// Bytes canónicos del plan (sin firma).
    ///
    /// # Errors
    /// Devuelve [`PlacementError::BadField`] si una cadena excede su límite.
    pub fn encode_body(&self) -> Result<Vec<u8>, PlacementError> {
        let mut out = Vec::with_capacity(256 + self.layers.len());
        out.extend_from_slice(&PLACEMENT_PLAN_MAGIC);
        put_u16(&mut out, PLACEMENT_PLAN_VERSION);
        put_str(&mut out, &self.model_id)?;
        put_str(&mut out, &self.architecture)?;
        put_u16(&mut out, self.block_count);
        put_u16(&mut out, self.moe_layer_count);
        put_u16(&mut out, self.n_cpu_moe);
        put_u16(&mut out, self.gpu_layers);
        put_u32(&mut out, self.ctx_tokens);
        put_u64(&mut out, self.kv_bytes_per_token);
        put_u64(&mut out, self.ple_bytes_per_token);
        put_u64(&mut out, self.vram_budget_bytes);
        put_u64(&mut out, self.ram_budget_bytes);
        put_u64(&mut out, self.reserve_vram_bytes);
        put_u64(&mut out, self.dense_bytes);
        put_u64(&mut out, self.routed_expert_bytes);
        put_u64(&mut out, self.ple_table_bytes);
        put_u64(&mut out, self.embed_head_bytes);
        put_u64(&mut out, self.mtp_bytes);
        put_u64(&mut out, self.vram_planned_bytes);
        put_u64(&mut out, self.ram_planned_bytes);
        put_u32(&mut out, self.moe_cache_mib);
        put_u16(&mut out, self.moe_cache_cpu_share_bps);
        out.push(u8::from(self.lazy_ple));
        out.extend_from_slice(&self.layers);
        Ok(out)
    }

    /// Hash `BLAKE3` del plan sin firma (32 B).
    ///
    /// # Errors
    /// Propaga el error de [`PlacementPlan::encode_body`].
    pub fn plan_hash(&self) -> Result<[u8; 32], PlacementError> {
        Ok(*blake3::hash(&self.encode_body()?).as_bytes())
    }

    /// Hash del plan en hexadecimal minúsculo (64 caracteres).
    ///
    /// # Errors
    /// Propaga el error de [`PlacementPlan::encode_body`].
    pub fn plan_hash_hex(&self) -> Result<String, PlacementError> {
        Ok(hex_encode(&self.plan_hash()?))
    }

    /// Codifica el plan firmado (`encode_body() || sig[64]`).
    ///
    /// # Errors
    /// Propaga el error de [`PlacementPlan::encode_body`].
    pub fn encode_signed(&self) -> Result<Vec<u8>, PlacementError> {
        let mut out = self.encode_body()?;
        if let Some(sig) = &self.sig {
            out.extend_from_slice(&sig.to_bytes());
        }
        Ok(out)
    }

    /// Firma el plan con la clave del operador (Ed25519 sobre `encode_body()`).
    ///
    /// # Errors
    /// Propaga el error de [`PlacementPlan::encode_body`].
    pub fn sign_with(&mut self, key: &ed25519_dalek::SigningKey) -> Result<(), PlacementError> {
        let body = self.encode_body()?;
        self.sig = Some(key.sign(&body));
        Ok(())
    }

    /// Verifica la firma Ed25519 estricta del plan (si existe).
    ///
    /// # Errors
    /// Devuelve [`PlacementError::Invariant`] si no hay firma o no verifica.
    pub fn verify_signature(&self, pk: &VerifyingKey) -> Result<(), PlacementError> {
        let sig = self
            .sig
            .as_ref()
            .ok_or(PlacementError::Invariant("sin firma"))?;
        let body = self.encode_body()?;
        pk.verify_strict(&body, sig)
            .map_err(|_| PlacementError::Invariant("firma Ed25519 inválida"))
    }

    /// Decodifica un plan estricto (`body` o `body || sig[64]`).
    ///
    /// # Errors
    /// Devuelve [`PlacementError`] si magia, versión, longitudes, invariantes
    /// o bytes sobrantes no son válidos.
    #[allow(clippy::too_many_lines)]
    pub fn decode_strict(bytes: &[u8]) -> Result<Self, PlacementError> {
        let mut c = Cursor { buf: bytes, pos: 0 };
        if c.take(PLACEMENT_PLAN_MAGIC.len())? != PLACEMENT_PLAN_MAGIC {
            return Err(PlacementError::BadMagic);
        }
        let version = c.u16()?;
        if version != PLACEMENT_PLAN_VERSION {
            return Err(PlacementError::BadVersion(version));
        }
        let model_id = c.str()?;
        let architecture = c.str()?;
        let block_count = c.u16()?;
        let moe_layer_count = c.u16()?;
        let n_cpu_moe = c.u16()?;
        let gpu_layers = c.u16()?;
        let ctx_tokens = c.u32()?;
        let kv_bytes_per_token = c.u64()?;
        let ple_bytes_per_token = c.u64()?;
        let vram_budget_bytes = c.u64()?;
        let ram_budget_bytes = c.u64()?;
        let reserve_vram_bytes = c.u64()?;
        let dense_bytes = c.u64()?;
        let routed_expert_bytes = c.u64()?;
        let ple_table_bytes = c.u64()?;
        let embed_head_bytes = c.u64()?;
        let mtp_bytes = c.u64()?;
        let vram_planned_bytes = c.u64()?;
        let ram_planned_bytes = c.u64()?;
        let moe_cache_mib = c.u32()?;
        let moe_cache_cpu_share_bps = c.u16()?;
        let lazy_ple = match c.u8()? {
            0 => false,
            1 => true,
            _ => return Err(PlacementError::BadField("lazy_ple")),
        };
        let layer_count = usize::from(block_count);
        let layers = c.take(layer_count)?.to_vec();
        let sig = match bytes.len().saturating_sub(c.pos) {
            0 => None,
            64 => {
                let raw = c.take(64)?;
                let arr: [u8; 64] = raw.try_into().map_err(|_| PlacementError::BadLength)?;
                Some(Signature::from_bytes(&arr))
            }
            _ => return Err(PlacementError::BadLength),
        };
        let plan = Self {
            model_id,
            architecture,
            block_count,
            moe_layer_count,
            n_cpu_moe,
            gpu_layers,
            ctx_tokens,
            kv_bytes_per_token,
            ple_bytes_per_token,
            vram_budget_bytes,
            ram_budget_bytes,
            reserve_vram_bytes,
            dense_bytes,
            routed_expert_bytes,
            ple_table_bytes,
            embed_head_bytes,
            mtp_bytes,
            vram_planned_bytes,
            ram_planned_bytes,
            moe_cache_mib,
            moe_cache_cpu_share_bps,
            lazy_ple,
            layers,
            sig,
        };
        plan.validate()?;
        Ok(plan)
    }

    /// Comprueba las invariantes internas del plan.
    ///
    /// # Errors
    /// Devuelve [`PlacementError::BadField`] o [`PlacementError::Invariant`].
    #[allow(clippy::too_many_lines)]
    pub fn validate(&self) -> Result<(), PlacementError> {
        if self.model_id.is_empty() || self.model_id.len() > MAX_PLACEMENT_MODEL_ID {
            return Err(PlacementError::BadField("model_id"));
        }
        if self.architecture.is_empty() || self.architecture.len() > MAX_PLACEMENT_ARCH {
            return Err(PlacementError::BadField("architecture"));
        }
        if self.block_count == 0 || self.block_count > MAX_PLACEMENT_LAYERS {
            return Err(PlacementError::BadField("block_count"));
        }
        if self.moe_layer_count > self.block_count {
            return Err(PlacementError::BadField("moe_layer_count"));
        }
        if self.n_cpu_moe > self.block_count {
            return Err(PlacementError::BadField("n_cpu_moe"));
        }
        if self.gpu_layers > self.block_count {
            return Err(PlacementError::BadField("gpu_layers"));
        }
        if self.moe_cache_cpu_share_bps > PLACEMENT_BPS_DENOM {
            return Err(PlacementError::BadField("moe_cache_cpu_share_bps"));
        }
        if self.layers.len() != usize::from(self.block_count) {
            return Err(PlacementError::Invariant("layers.len != block_count"));
        }
        let mut ple_layers = 0_usize;
        for (i, bits) in self.layers.iter().enumerate() {
            if bits & !LAYER_MEDIUM_MASK != 0 {
                return Err(PlacementError::Invariant("bits de medio desconocidos"));
            }
            if bits & LAYER_MEDIUM_PLE_SSD != 0 {
                ple_layers += 1;
            }
            let in_gpu = i < usize::from(self.gpu_layers);
            if in_gpu != (bits & LAYER_MEDIUM_DENSE_VRAM != 0) {
                return Err(PlacementError::Invariant(
                    "bit denso incoherente con gpu_layers",
                ));
            }
        }
        if self.lazy_ple {
            if self.ple_table_bytes == 0 || ple_layers == 0 || self.ple_bytes_per_token == 0 {
                return Err(PlacementError::Invariant("PLE perezoso sin tabla/capa"));
            }
        } else if ple_layers != 0 {
            return Err(PlacementError::Invariant("capa PLE sin lazy_ple"));
        }
        if self.vram_budget_bytes > 0 && self.vram_planned_bytes > self.vram_budget_bytes {
            return Err(PlacementError::Invariant("vram_planned > vram_budget"));
        }
        if self.ram_budget_bytes > 0 && self.ram_planned_bytes > self.ram_budget_bytes {
            return Err(PlacementError::Invariant("ram_planned > ram_budget"));
        }
        let experts_ram_layers = self
            .layers
            .iter()
            .filter(|b| *b & LAYER_MEDIUM_EXPERTS_RAM != 0)
            .count();
        if experts_ram_layers > usize::from(self.moe_layer_count) {
            return Err(PlacementError::Invariant(
                "más capas con expertos en RAM que capas MoE",
            ));
        }
        if self.gpu_layers == 0 && self.vram_planned_bytes != 0 {
            return Err(PlacementError::Invariant(
                "gpu_layers = 0 con VRAM planificada",
            ));
        }
        Ok(())
    }

    /// Número de capas con expertos enrutados en RAM según `layers`.
    #[must_use]
    pub fn experts_ram_layers(&self) -> u16 {
        let n = self
            .layers
            .iter()
            .filter(|b| *b & LAYER_MEDIUM_EXPERTS_RAM != 0)
            .count();
        u16::try_from(n).unwrap_or(u16::MAX)
    }
}

/// Perfil de coste del nodo para el modelo de rendimiento (`iter-82`/`iter-83`).
///
/// Hay dos perfiles calibrados en la misma máquina (2× RTX 3060 12 GiB, Xeon
/// E5-2680 v4, 224 GiB RAM) y no son constantes universales:
/// - `iter81_node`: Qwen3-30B-A3B `Q4_K_M` (`evidence/iter81-placement-real.log`).
/// - `qwen4_iter82_node`: Qwen4-35B-A3B `Q3_K_XL` + tabla n-gram `Q8_0`
///   (`evidence/iter82-qwen4-real.log`, recalibrado en `iter-83`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CostProfile {
    /// Tasa efectiva de cómputo GPU en mili-TFLOP/s (`1_000` = 1 TFLOP/s).
    pub gpu_effective_tflops_milli: u64,
    /// Tasa efectiva de servicio de expertos en RAM en MB/s (`1 MB` = 10^6 B).
    pub ram_bandwidth_mb_s: u64,
    /// RAM del host que ocupa el contexto CUDA (G1).
    pub cuda_context_ram_bytes: u64,
    /// VRAM que ocupan otros procesos antes de cargar el modelo (G2).
    pub gpu_baseline_vram_bytes: u64,
}

impl CostProfile {
    /// Perfil medido en el nodo de `iter-81`.
    ///
    /// - `gpu_effective_tflops_milli = 10_110`: Plan B, 12,66 TFLOP de prefill en
    ///   1,252 s con 3,04B parámetros activos.
    /// - `ram_bandwidth_mb_s = 40_323`: Plan A, 951,25 GB de tráfico de expertos
    ///   (`tokens × expertos_activos × bytes_offloaded / expert_count`) en 23,591 s.
    ///   Es una tasa efectiva: el benchmark sintético (`dot` de dos arrays) dio
    ///   22,6–27,5 GB/s en esta máquina (`evidence/iter82-ram-bw.log`); el tráfico
    ///   de peor caso sobrecuenta ~1,5–1,8× porque no modela la reutilización de
    ///   expertos dentro de un lote.
    /// - `cuda_context_ram_bytes = 1,5 GiB` (G1).
    /// - `gpu_baseline_vram_bytes = 1_354 MiB` medidos con `nvidia-smi` antes del Plan A (G2).
    #[must_use]
    pub const fn iter81_node() -> Self {
        Self {
            gpu_effective_tflops_milli: 10_110,
            ram_bandwidth_mb_s: 40_323,
            cuda_context_ram_bytes: 1_610_612_736,
            gpu_baseline_vram_bytes: 1_419_771_904,
        }
    }

    /// Perfil Qwen4-35B-A3B calibrado con las mediciones reales de `iter-82`.
    ///
    /// Modelo `Q3_K_XL` (18 772 705 568 B) + tabla n-gram `Q8_0`
    /// (21 760 487 424 B de tensor), 2081 tokens de prefill, `--ple` y
    /// `--lazy-mode on`, `llama-server` LM Studio 2.89.0 CUDA 13:
    /// - `gpu_effective_tflops_milli = 4_786`: 24 GiB (todo en VRAM) midió
    ///   2 943,68 ms con `active_params = 3 385 106 304`; el modelo predice
    ///   2 943,76 ms (`2·params·2081 / 4,786 TFLOP/s`).
    /// - `ram_bandwidth_mb_s = 13_517`: 12 GiB (`n_cpu_moe=17`, 5 953 814 528 B
    ///   de expertos en RAM) midió 28 643,39 ms; tráfico de 387 184 001 024 B
    ///   → 28 644,23 ms predichos (el campo es entero MB/s).
    /// - `cuda_context_ram_bytes = 1,5 GiB` y `gpu_baseline_vram_bytes = 1 354 MiB`
    ///   se mantienen de G1/G2.
    ///
    /// La tasa GPU baja respecto a `iter81_node` porque el modelo no modela las
    /// capas híbridas de Qwen4, el fallback CPU de la conv depthwise, el reparto
    /// multi-GPU ni la PLE perezosa; la tasa RAM es la efectiva de su tráfico.
    #[must_use]
    pub const fn qwen4_iter82_node() -> Self {
        Self {
            gpu_effective_tflops_milli: 4_786,
            ram_bandwidth_mb_s: 13_517,
            cuda_context_ram_bytes: 1_610_612_736,
            gpu_baseline_vram_bytes: 1_419_771_904,
        }
    }

    /// Nombre corto del perfil para informes y CLI.
    ///
    /// Solo asigna un nombre calibrado si **todos** los campos coinciden con un
    /// perfil conocido; cualquier otra combinación es `custom` (evita que un
    /// perfil con la misma GPU y otra RAM se etiquete como `qwen4_iter82`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        if self.gpu_effective_tflops_milli == 4_786
            && self.ram_bandwidth_mb_s == 13_517
            && self.cuda_context_ram_bytes == 1_610_612_736
            && self.gpu_baseline_vram_bytes == 1_419_771_904
        {
            "qwen4_iter82"
        } else if self.gpu_effective_tflops_milli == 10_110
            && self.ram_bandwidth_mb_s == 40_323
            && self.cuda_context_ram_bytes == 1_610_612_736
            && self.gpu_baseline_vram_bytes == 1_419_771_904
        {
            "iter81"
        } else {
            "custom"
        }
    }

    /// Elige el perfil calibrado según la arquitectura `GGUF`.
    ///
    /// `qwen4*` usa el perfil Qwen4 (`qwen4_iter82_node`); el resto conserva
    /// el perfil de `iter-81` sin cambios.
    #[must_use]
    pub fn for_architecture(architecture: &str) -> Self {
        if architecture.starts_with("qwen4") {
            Self::qwen4_iter82_node()
        } else {
            Self::iter81_node()
        }
    }
}

/// Entradas del modelo de coste que no están en `PLAN1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CostInputs {
    /// Tokens de entrada del prefill para predecir el TTFT.
    pub prompt_tokens: u32,
    /// Parámetros activos por token (densos + expertos activos + cabeza de salida).
    pub active_params: u64,
    /// Expertos enrutados por capa.
    pub expert_count: u32,
    /// Expertos activos por token.
    pub expert_used_count: u32,
    /// Bytes de expertos enrutados que están en RAM.
    pub routed_offloaded_bytes: u64,
    /// Bytes de pesos mapeados con `mmap` (sin la tabla `PLE` perezosa).
    pub mmap_weights_bytes: u64,
}

/// Cuello de botella dominante del TTFT.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CostBottleneck {
    /// El prefill está limitado por el cómputo GPU.
    GpuCompute,
    /// El prefill está limitado por los expertos en RAM.
    RamBandwidth,
}

impl CostBottleneck {
    /// Nombre corto para informes.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::GpuCompute => "gpu_compute",
            Self::RamBandwidth => "ram_bandwidth",
        }
    }
}

/// Predicción de coste para un plan (`iter-82`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CostEstimate {
    /// Tiempo de cómputo GPU del prefill (ms).
    pub gpu_compute_ms: u64,
    /// Tiempo de expertos descargados a RAM (ms); `0` si no hay offload.
    pub ram_experts_ms: u64,
    /// TTFT previsto: máximo de los dos términos anteriores (ms).
    pub ttft_ms: u64,
    /// Cuello de botella dominante.
    pub bottleneck: CostBottleneck,
    /// Tráfico estimado de expertos en RAM (bytes).
    pub expert_traffic_bytes: u64,
    /// Bytes de `KV` para el contexto del plan (G5).
    pub kv_total_bytes: u64,
    /// VRAM del plan más el baseline de otros procesos (G2).
    pub vram_with_baseline_bytes: u64,
    /// RAM del plan más contexto CUDA (G1) y pesos mapeados (G3).
    pub ram_with_overhead_bytes: u64,
    /// RAM privada no recuperable (pesos en RAM + contexto CUDA; las páginas
    /// file-backed de `mmap` para VRAM y la `PLE` perezosa en SSD son recuperables por el SO).
    pub ram_private_bytes: u64,
    /// `true` si `vram_with_baseline_bytes` cabe en el presupuesto (0 = sin tope).
    pub fits_vram_with_baseline: bool,
    /// `true` si `ram_with_overhead_bytes` cabe en el presupuesto (0 = sin tope).
    pub fits_ram_with_overhead: bool,
    /// `true` si `ram_private_bytes` cabe en el presupuesto (0 = sin tope); umbral real de OOM con `--load-mode mmap`.
    pub fits_ram_private: bool,
}

fn div_round_u64(num: u128, den: u128) -> u64 {
    let q = (num + den / 2) / den;
    u64::try_from(q).unwrap_or(u64::MAX)
}

/// Estima TTFT, VRAM con baseline y RAM con sobrecoste para un plan.
///
/// - **G4 (RAM bandwidth):** `TTFT = max(2·params_activos·tokens / GPU, tráfico_expertos_RAM / BW)`,
///   con `tráfico = tokens · expertos_activos · bytes_offloaded / expert_count`.
/// - **G1 (contexto CUDA):** suma `cuda_context_ram_bytes` a la RAM.
/// - **G2 (baseline GPU):** suma `gpu_baseline_vram_bytes` a la VRAM.
/// - **G3 (mmap):** suma `mmap_weights_bytes` a la RAM (cota conservadora; los
///   pesos mapeados cuentan en el `WorkingSet` aunque no siempre en la RAM privada).
/// - **G5 (KV):** `kv_total_bytes = kv_bytes_per_token · ctx_tokens`.
///
/// # Errors
/// Devuelve [`PlacementError::BadField`] si el perfil tiene tasas cero o las
/// entradas de expertos son incoherentes, y las invariantes de [`PlacementPlan`].
pub fn estimate_cost(
    plan: &PlacementPlan,
    inputs: &CostInputs,
    profile: &CostProfile,
) -> Result<CostEstimate, PlacementError> {
    plan.validate()?;
    if profile.gpu_effective_tflops_milli == 0 {
        return Err(PlacementError::BadField("gpu_effective_tflops_milli"));
    }
    if profile.ram_bandwidth_mb_s == 0 {
        return Err(PlacementError::BadField("ram_bandwidth_mb_s"));
    }
    if inputs.routed_offloaded_bytes > 0 && inputs.expert_used_count > 0 {
        if inputs.expert_count == 0 {
            return Err(PlacementError::BadField("expert_count"));
        }
        if u64::from(inputs.expert_used_count) > u64::from(inputs.expert_count) {
            return Err(PlacementError::BadField("expert_used_count"));
        }
    }
    let prompt = u128::from(inputs.prompt_tokens);
    let flops = 2_u128 * u128::from(inputs.active_params) * prompt;
    let gpu_den = u128::from(profile.gpu_effective_tflops_milli) * 1_000_000;
    let gpu_compute_ms = div_round_u64(flops, gpu_den);
    let expert_traffic = if inputs.expert_count == 0 || inputs.expert_used_count == 0 {
        0_u128
    } else {
        prompt * u128::from(inputs.routed_offloaded_bytes) * u128::from(inputs.expert_used_count)
            / u128::from(inputs.expert_count)
    };
    let ram_den = u128::from(profile.ram_bandwidth_mb_s) * 1_000;
    let ram_experts_ms = div_round_u64(expert_traffic, ram_den);
    let (ttft_ms, bottleneck) = if ram_experts_ms > gpu_compute_ms {
        (ram_experts_ms, CostBottleneck::RamBandwidth)
    } else {
        (gpu_compute_ms, CostBottleneck::GpuCompute)
    };
    let kv_total = u128::from(plan.kv_bytes_per_token) * u128::from(plan.ctx_tokens);
    let vram_with_baseline =
        u128::from(plan.vram_planned_bytes) + u128::from(profile.gpu_baseline_vram_bytes);
    let ram_private =
        u128::from(plan.ram_planned_bytes) + u128::from(profile.cuda_context_ram_bytes);
    let ram_with_overhead = ram_private + u128::from(inputs.mmap_weights_bytes);
    let vram = u64::try_from(vram_with_baseline).unwrap_or(u64::MAX);
    let ram_priv = u64::try_from(ram_private).unwrap_or(u64::MAX);
    let ram = u64::try_from(ram_with_overhead).unwrap_or(u64::MAX);
    Ok(CostEstimate {
        gpu_compute_ms,
        ram_experts_ms,
        ttft_ms,
        bottleneck,
        expert_traffic_bytes: u64::try_from(expert_traffic).unwrap_or(u64::MAX),
        kv_total_bytes: u64::try_from(kv_total).unwrap_or(u64::MAX),
        vram_with_baseline_bytes: vram,
        ram_with_overhead_bytes: ram,
        ram_private_bytes: ram_priv,
        fits_vram_with_baseline: plan.vram_budget_bytes == 0 || vram <= plan.vram_budget_bytes,
        fits_ram_with_overhead: plan.ram_budget_bytes == 0 || ram <= plan.ram_budget_bytes,
        fits_ram_private: plan.ram_budget_bytes == 0 || ram_priv <= plan.ram_budget_bytes,
    })
}

/// Hexadecimal minúsculo de un array de bytes.
#[must_use]
pub fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(char::from(HEX[usize::from(b >> 4)]));
        s.push(char::from(HEX[usize::from(b & 0x0f)]));
    }
    s
}

/// Convierte un error de colocación en [`CoreError`] (compatibilidad con
/// utilidades que devuelven el error del núcleo).
impl From<PlacementError> for CoreError {
    fn from(e: PlacementError) -> Self {
        Self::BrokenChain(format!("placement: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        estimate_cost, hex_encode, CostBottleneck, CostInputs, CostProfile, PlacementError,
        PlacementPlan, LAYER_MEDIUM_DENSE_VRAM, LAYER_MEDIUM_EXPERTS_RAM, LAYER_MEDIUM_PLE_SSD,
        PLACEMENT_PLAN_MAGIC, PLACEMENT_PLAN_VERSION,
    };

    fn plan_base() -> PlacementPlan {
        PlacementPlan {
            model_id: "qwen4-35b-a3b".into(),
            architecture: "qwen4exp".into(),
            block_count: 4,
            moe_layer_count: 3,
            n_cpu_moe: 2,
            gpu_layers: 4,
            ctx_tokens: 32_768,
            kv_bytes_per_token: 20_480,
            ple_bytes_per_token: 2_176,
            vram_budget_bytes: 24 * 1024 * 1024 * 1024,
            ram_budget_bytes: 200 * 1024 * 1024 * 1024,
            reserve_vram_bytes: 1024 * 1024 * 1024,
            dense_bytes: 2_000_000_000,
            routed_expert_bytes: 12_000_000_000,
            ple_table_bytes: 21_760_487_616,
            embed_head_bytes: 1_000_000_000,
            mtp_bytes: 10_000_000,
            vram_planned_bytes: 5_000_000_000,
            ram_planned_bytes: 7_000_000_000,
            moe_cache_mib: 256,
            moe_cache_cpu_share_bps: 0,
            lazy_ple: true,
            layers: vec![
                LAYER_MEDIUM_DENSE_VRAM | LAYER_MEDIUM_EXPERTS_RAM,
                LAYER_MEDIUM_DENSE_VRAM | LAYER_MEDIUM_EXPERTS_RAM | LAYER_MEDIUM_PLE_SSD,
                LAYER_MEDIUM_DENSE_VRAM,
                LAYER_MEDIUM_DENSE_VRAM | LAYER_MEDIUM_PLE_SSD,
            ],
            sig: None,
        }
    }

    #[test]
    fn plan1_roundtrip_y_hash_estable() {
        let p = plan_base();
        p.validate().expect("plan válido");
        let enc = p.encode_body().expect("encode");
        assert_eq!(&enc[..5], &PLACEMENT_PLAN_MAGIC);
        assert_eq!(
            u16::from_le_bytes(enc[5..7].try_into().expect("ver")),
            PLACEMENT_PLAN_VERSION
        );
        let p2 = PlacementPlan::decode_strict(&enc).expect("decode");
        assert_eq!(p, p2);
        assert_eq!(p.plan_hash().expect("hash"), p2.plan_hash().expect("hash"));
        assert_eq!(p.plan_hash_hex().expect("hex").len(), 64);
        assert_eq!(p.experts_ram_layers(), 2);
        // Determinismo: mismo plan, mismos bytes.
        assert_eq!(enc, p2.encode_body().expect("encode2"));
        // Bytes sobrantes o truncados se rechazan.
        let mut extra = enc.clone();
        extra.push(0);
        assert_eq!(
            PlacementPlan::decode_strict(&extra),
            Err(PlacementError::BadLength)
        );
        let mut bad_magic = enc.clone();
        bad_magic[0] = b'X';
        assert_eq!(
            PlacementPlan::decode_strict(&bad_magic),
            Err(PlacementError::BadMagic)
        );
        let mut bad_ver = enc;
        bad_ver[5] = 9;
        assert!(matches!(
            PlacementPlan::decode_strict(&bad_ver),
            Err(PlacementError::BadVersion(_))
        ));
    }

    #[test]
    fn plan1_invariantes_y_firma_ed25519() {
        let key = ed25519_dalek::SigningKey::from_bytes(&[7_u8; 32]);
        let mut p = plan_base();
        p.sign_with(&key).expect("firma");
        let pk = key.verifying_key();
        p.verify_signature(&pk).expect("firma válida");
        let enc = p.encode_signed().expect("encode firmado");
        let p2 = PlacementPlan::decode_strict(&enc).expect("decode firmado");
        assert!(p2.sig.is_some());
        p2.verify_signature(&pk).expect("firma tras decode");
        // Alterar un campo invalida la firma.
        let mut tampered = p.clone();
        tampered.moe_cache_mib += 1;
        assert!(tampered.verify_signature(&pk).is_err());
        // Invariantes.
        let mut bad = plan_base();
        bad.n_cpu_moe = 5;
        assert!(matches!(
            bad.validate(),
            Err(PlacementError::BadField("n_cpu_moe"))
        ));
        let mut bad = plan_base();
        bad.vram_planned_bytes = bad.vram_budget_bytes + 1;
        assert!(matches!(bad.validate(), Err(PlacementError::Invariant(_))));
        let mut bad = plan_base();
        bad.lazy_ple = false;
        assert!(matches!(bad.validate(), Err(PlacementError::Invariant(_))));
        let mut bad = plan_base();
        bad.layers[2] &= !LAYER_MEDIUM_DENSE_VRAM;
        assert!(matches!(bad.validate(), Err(PlacementError::Invariant(_))));
        let mut bad = plan_base();
        bad.layers[1] = 0x80;
        assert!(matches!(bad.validate(), Err(PlacementError::Invariant(_))));
        let mut bad = plan_base();
        bad.moe_cache_cpu_share_bps = 10_001;
        assert!(matches!(
            bad.validate(),
            Err(PlacementError::BadField("moe_cache_cpu_share_bps"))
        ));
        assert_eq!(hex_encode(&[0x00, 0xab, 0xff]), "00abff");
    }

    fn qwen3_like_plan(
        n_cpu_moe: u16,
        vram_gib: u64,
        vram_planned_mib: u64,
        ram_planned_mib: u64,
    ) -> PlacementPlan {
        const MIB: u64 = 1024 * 1024;
        let mut layers = vec![LAYER_MEDIUM_DENSE_VRAM; 48];
        for bits in layers.iter_mut().take(usize::from(n_cpu_moe)) {
            *bits |= LAYER_MEDIUM_EXPERTS_RAM;
        }
        PlacementPlan {
            model_id: "qwen3-30b-a3b".into(),
            architecture: "qwen3moe".into(),
            block_count: 48,
            moe_layer_count: 48,
            n_cpu_moe,
            gpu_layers: 48,
            ctx_tokens: 8192,
            kv_bytes_per_token: 98_304,
            ple_bytes_per_token: 0,
            vram_budget_bytes: vram_gib * 1024 * MIB,
            ram_budget_bytes: 32 * 1024 * MIB,
            reserve_vram_bytes: 1024 * MIB,
            dense_bytes: 567_263_232,
            routed_expert_bytes: 17_553_162_240,
            ple_table_bytes: 0,
            embed_head_bytes: 430_282_752,
            mtp_bytes: 0,
            vram_planned_bytes: vram_planned_mib * MIB,
            ram_planned_bytes: ram_planned_mib * MIB,
            moe_cache_mib: if n_cpu_moe > 0 { 128 } else { 0 },
            moe_cache_cpu_share_bps: 0,
            lazy_ple: false,
            layers,
            sig: None,
        }
    }

    /// Reproduce la medición de iter-81: Plan A (20/48 capas en CPU) = 23,59 s
    /// de TTFT limitado por RAM; Plan B (todo en GPU) = 1,25 s limitado por GPU.
    #[test]
    fn coste_iter81_plan_a_23_59_s_y_plan_b_1_25_s() {
        const MIB: u64 = 1024 * 1024;
        let profile = CostProfile::iter81_node();
        let plan_a = qwen3_like_plan(20, 12, 12_225, 7_385);
        let plan_b = qwen3_like_plan(0, 24, 19_072, 410);
        let base = CostInputs {
            prompt_tokens: 2081,
            active_params: 3_041_865_728,
            expert_count: 128,
            expert_used_count: 8,
            routed_offloaded_bytes: 0,
            mmap_weights_bytes: 18_550_716_416,
        };
        let inputs_a = CostInputs {
            routed_offloaded_bytes: 7_313_817_600,
            ..base
        };
        let a = estimate_cost(&plan_a, &inputs_a, &profile).expect("coste A");
        let b = estimate_cost(&plan_b, &base, &profile).expect("coste B");
        assert_eq!(a.gpu_compute_ms, 1_252);
        assert_eq!(b.gpu_compute_ms, 1_252);
        assert_eq!(a.ram_experts_ms, 23_591);
        assert_eq!(b.ram_experts_ms, 0);
        assert_eq!(a.ttft_ms, 23_591);
        assert_eq!(b.ttft_ms, 1_252);
        assert_eq!(a.bottleneck, CostBottleneck::RamBandwidth);
        assert_eq!(b.bottleneck, CostBottleneck::GpuCompute);
        assert_eq!(a.bottleneck.as_str(), "ram_bandwidth");
        assert_eq!(b.bottleneck.as_str(), "gpu_compute");
        // G4: el tráfico de expertos coincide con la medición (951,25 GB).
        assert_eq!(a.expert_traffic_bytes, 951_253_401_600);
        // G5: KV lineal ya modelada; 8192 tokens × 98 304 B = 768 MiB.
        assert_eq!(a.kv_total_bytes, 768 * MIB);
        assert_eq!(b.kv_total_bytes, 768 * MIB);
        // G2: baseline GPU de 1354 MiB.
        assert_eq!(a.vram_with_baseline_bytes, (12_225 + 1_354) * MIB);
        assert_eq!(b.vram_with_baseline_bytes, (19_072 + 1_354) * MIB);
        assert!(!a.fits_vram_with_baseline);
        assert!(b.fits_vram_with_baseline);
        // G1 + G3: RAM con contexto CUDA (1,5 GiB) y mmap de pesos.
        assert_eq!(
            a.ram_with_overhead_bytes,
            7_385 * MIB + profile.cuda_context_ram_bytes + base.mmap_weights_bytes
        );
        assert_eq!(
            b.ram_with_overhead_bytes,
            410 * MIB + profile.cuda_context_ram_bytes + base.mmap_weights_bytes
        );
        assert!(a.fits_ram_with_overhead);
        assert!(b.fits_ram_with_overhead);
    }

    fn qwen4_measured_plan(
        n_cpu_moe: u16,
        vram_gib: u64,
        vram_planned_mib: u64,
        ram_planned_mib: u64,
    ) -> PlacementPlan {
        const MIB: u64 = 1024 * 1024;
        let mut layers = vec![LAYER_MEDIUM_DENSE_VRAM; 41];
        layers[1] |= LAYER_MEDIUM_PLE_SSD;
        for bits in layers.iter_mut().take(usize::from(n_cpu_moe)) {
            *bits |= LAYER_MEDIUM_EXPERTS_RAM;
        }
        PlacementPlan {
            model_id: "qwen4-35b-a3b".into(),
            architecture: "qwen4exp".into(),
            block_count: 41,
            moe_layer_count: 41,
            n_cpu_moe,
            gpu_layers: 41,
            ctx_tokens: 8192,
            kv_bytes_per_token: 20_480,
            ple_bytes_per_token: 2_176,
            vram_budget_bytes: vram_gib * 1024 * MIB,
            ram_budget_bytes: 128 * 1024 * MIB,
            reserve_vram_bytes: 1024 * MIB,
            dense_bytes: 2_065_534_464,
            routed_expert_bytes: 15_246_295_040,
            ple_table_bytes: 21_760_487_424,
            embed_head_bytes: 1_434_296_320,
            mtp_bytes: 7_151_616,
            vram_planned_bytes: vram_planned_mib * MIB,
            ram_planned_bytes: ram_planned_mib * MIB,
            moe_cache_mib: if n_cpu_moe > 0 { 256 } else { 0 },
            moe_cache_cpu_share_bps: 0,
            lazy_ple: true,
            layers,
            sig: None,
        }
    }

    /// Reproduce la medición real de Qwen4 de iter-82 con el perfil calibrado:
    /// 24 GiB → 2 944 ms (medido 2 943,68); 12 GiB → 28 644 ms (medido
    /// 28 643,39; el perfil entero de 13 517 MB/s redondea +0,6 ms). El perfil
    /// de iter-81 sigue dando 1 394 / 9 602 ms para los mismos datos.
    #[test]
    fn coste_qwen4_iter82_24g_y_12g_reproducen_medicion_real() {
        const MIB: u64 = 1024 * 1024;
        let profile = CostProfile::qwen4_iter82_node();
        let plan_24 = qwen4_measured_plan(0, 24, 17_693, 1_382);
        let plan_12 = qwen4_measured_plan(17, 12, 12_271, 7_060);
        let base = CostInputs {
            prompt_tokens: 2081,
            active_params: 3_385_106_304,
            expert_count: 256,
            expert_used_count: 8,
            routed_offloaded_bytes: 0,
            mmap_weights_bytes: 18_761_698_816,
        };
        let inputs_12 = CostInputs {
            routed_offloaded_bytes: 5_953_814_528,
            ..base
        };
        let e24 = estimate_cost(&plan_24, &base, &profile).expect("coste Qwen4 24 GiB");
        assert_eq!(e24.gpu_compute_ms, 2_944);
        assert_eq!(e24.ram_experts_ms, 0);
        assert_eq!(e24.ttft_ms, 2_944);
        assert_eq!(e24.bottleneck, CostBottleneck::GpuCompute);
        assert_eq!(e24.expert_traffic_bytes, 0);
        assert_eq!(e24.kv_total_bytes, 160 * MIB);
        assert_eq!(e24.vram_with_baseline_bytes, (17_693 + 1_354) * MIB);
        assert_eq!(
            e24.ram_with_overhead_bytes,
            1_382 * MIB + profile.cuda_context_ram_bytes + base.mmap_weights_bytes
        );
        assert!(e24.fits_vram_with_baseline);
        assert!(e24.fits_ram_with_overhead);
        let e12 = estimate_cost(&plan_12, &inputs_12, &profile).expect("coste Qwen4 12 GiB");
        assert_eq!(e12.gpu_compute_ms, 2_944);
        assert_eq!(e12.ram_experts_ms, 28_644);
        assert_eq!(e12.ttft_ms, 28_644);
        assert_eq!(e12.bottleneck, CostBottleneck::RamBandwidth);
        assert_eq!(e12.expert_traffic_bytes, 387_184_001_024);
        assert_eq!(e12.kv_total_bytes, 160 * MIB);
        assert_eq!(e12.vram_with_baseline_bytes, (12_271 + 1_354) * MIB);
        assert_eq!(
            e12.ram_with_overhead_bytes,
            7_060 * MIB + profile.cuda_context_ram_bytes + inputs_12.mmap_weights_bytes
        );
        assert!(!e12.fits_vram_with_baseline);
        assert!(e12.fits_ram_with_overhead);
        // El perfil anterior no se toca: mismos datos, predicciones de iter-82.
        let old = CostProfile::iter81_node();
        let old24 = estimate_cost(&plan_24, &base, &old).expect("coste Qwen4 24 GiB iter-81");
        let old12 = estimate_cost(&plan_12, &inputs_12, &old).expect("coste Qwen4 12 GiB iter-81");
        assert_eq!((old24.gpu_compute_ms, old24.ttft_ms), (1_394, 1_394));
        assert_eq!((old12.gpu_compute_ms, old12.ram_experts_ms), (1_394, 9_602));
        assert_eq!(old12.ttft_ms, 9_602);
    }

    #[test]
    fn perfil_por_arquitectura_qwen4_vs_iter81() {
        assert_eq!(
            CostProfile::for_architecture("qwen4exp"),
            CostProfile::qwen4_iter82_node()
        );
        assert_eq!(
            CostProfile::for_architecture("qwen3moe"),
            CostProfile::iter81_node()
        );
        assert_eq!(CostProfile::qwen4_iter82_node().as_str(), "qwen4_iter82");
        assert_eq!(CostProfile::iter81_node().as_str(), "iter81");
        let custom = CostProfile {
            gpu_effective_tflops_milli: 4_786,
            ram_bandwidth_mb_s: 40_323,
            ..CostProfile::qwen4_iter82_node()
        };
        assert_eq!(custom.as_str(), "custom");
    }

    #[test]
    fn coste_rechaza_perfil_o_expertos_incoherentes() {
        let plan = qwen3_like_plan(20, 12, 12_225, 7_385);
        let inputs = CostInputs {
            prompt_tokens: 16,
            active_params: 1_000_000,
            expert_count: 128,
            expert_used_count: 8,
            routed_offloaded_bytes: 1_000_000,
            mmap_weights_bytes: 0,
        };
        let mut bad = CostProfile::iter81_node();
        bad.gpu_effective_tflops_milli = 0;
        assert_eq!(
            estimate_cost(&plan, &inputs, &bad),
            Err(PlacementError::BadField("gpu_effective_tflops_milli"))
        );
        let mut bad = CostProfile::iter81_node();
        bad.ram_bandwidth_mb_s = 0;
        assert_eq!(
            estimate_cost(&plan, &inputs, &bad),
            Err(PlacementError::BadField("ram_bandwidth_mb_s"))
        );
        let no_count = CostInputs {
            expert_count: 0,
            ..inputs
        };
        assert_eq!(
            estimate_cost(&plan, &no_count, &CostProfile::iter81_node()),
            Err(PlacementError::BadField("expert_count"))
        );
        let too_many = CostInputs {
            expert_used_count: 129,
            ..inputs
        };
        assert_eq!(
            estimate_cost(&plan, &too_many, &CostProfile::iter81_node()),
            Err(PlacementError::BadField("expert_used_count"))
        );
        // Sin offload, expert_count = 0 no es un error (no hay tráfico RAM).
        let no_offload = CostInputs {
            routed_offloaded_bytes: 0,
            expert_count: 0,
            ..inputs
        };
        let e =
            estimate_cost(&plan, &no_offload, &CostProfile::iter81_node()).expect("sin offload");
        assert_eq!(e.ram_experts_ms, 0);
    }

    /// Reproduce la medición real de `iter-96b` en Colab `Tesla T4`
    /// (`15 GiB VRAM`, `12 GiB RAM`, `Qwen4-35B-A3B IQ2_S` + `ngram-Q8_0` PLE):
    /// el `WorkingSet` conservador con `mmap` supera `12 GiB` (`fits_ram_with_overhead = false`),
    /// pero la RAM privada no recuperable (`1 318 + 1 536 = 2 854 MiB`) cabe sobradamente
    /// (`fits_ram_private = true`), explicando por qué el modelo sí corrió.
    #[test]
    fn coste_qwen4_t4_12gb_ram_cabe_en_ram_privada_con_mmap_ple() {
        const MIB: u64 = 1024 * 1024;
        const GIB: u64 = 1024 * MIB;
        let profile = CostProfile::qwen4_iter82_node();
        let mut plan = qwen4_measured_plan(0, 15, 12_541, 1_318);
        plan.ctx_tokens = 4_096;
        plan.ram_budget_bytes = 12 * GIB;
        let inputs = CostInputs {
            prompt_tokens: 512,
            active_params: 3_385_106_304,
            expert_count: 256,
            expert_used_count: 8,
            routed_offloaded_bytes: 0,
            mmap_weights_bytes: 12_756 * MIB,
        };
        let e = estimate_cost(&plan, &inputs, &profile).expect("coste Qwen4 T4 12 GiB RAM");
        assert_eq!(e.ram_private_bytes, (1_318 + 1_536) * MIB);
        assert!(e.fits_ram_private);
        assert!(!e.fits_ram_with_overhead);
        // Con un presupuesto de 2 GiB ni siquiera la RAM privada no recuperable cabe.
        let mut tight = plan;
        tight.ram_budget_bytes = 2 * GIB;
        let e_tight = estimate_cost(&tight, &inputs, &profile).expect("coste Qwen4 2 GiB RAM");
        assert!(!e_tight.fits_ram_private);
    }
}
