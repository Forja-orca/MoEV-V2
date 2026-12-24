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
        CoreError::BrokenChain(format!("placement: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        hex_encode, PlacementError, PlacementPlan, LAYER_MEDIUM_DENSE_VRAM,
        LAYER_MEDIUM_EXPERTS_RAM, LAYER_MEDIUM_PLE_SSD, PLACEMENT_PLAN_MAGIC,
        PLACEMENT_PLAN_VERSION,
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
}
