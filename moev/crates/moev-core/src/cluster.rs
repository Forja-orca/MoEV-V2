//! Clúster como unidad económica de primera clase (`ADR-023`, `iter-56c`).
//!
//! Incluye:
//! - [`compute_cluster_id`]: hash canónico `BLAKE3("MOEV-CLUSTER-1" || …)`.
//! - [`ShardReceipt`]: comprobante por nodo firmado con Ed25519 (`verify_strict`).
//! - [`ClusterReceipt`]: recibo agregado del coordinador con raíz Merkle
//!   (`merkle::root_from_leaf_hashes`, promoción impar) y verificación integral
//!   de conservación (`cero inflación`).
//! - [`ClusterCreditRecord`]: codificación binaria canónica para `SessionLog`
//!   `kind = 3` (`KIND_CLUSTER_CREDIT`), sin dependencias extra ni floats.

#![forbid(unsafe_code)]

use crate::credit::{
    distribuir_cluster_cu, scaled_coord_bonus_mille, ClusterMember, HardwareClass, NodeHardware,
    Rol,
};
use crate::merkle::root_from_leaf_hashes;
use blake3::Hasher;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use std::collections::BTreeSet;

const CLUSTER_ID_DOMAIN: &[u8] = b"MOEV-CLUSTER-1";
const SHARD_DOMAIN: &[u8] = b"MOEV-SHARD-1";
const SHARD_DOMAIN_V2: &[u8] = b"MOEV-SHARD-2";
const SHARD_V2_MAGIC: &[u8; 5] = b"SHRD2";
const CLUSTER_RCPT_DOMAIN: &[u8] = b"MOEV-CLUSTER-RCPT-1";
const RECORD_MAGIC: &[u8; 5] = b"CLCR1";

/// Modo honesto de atestación de un shard (`PR-K`, `iter-68`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttestationMode {
    /// Ejecución nativa verificada en proceso vía `moev-ffi`.
    NativeFfi = 0,
    /// Sidecar envolviendo `ggml-rpc-server` loopback (no inspecciona pesos/KV).
    RpcSidecar = 1,
    /// Auto-declarado por el operador (sin prueba independiente).
    SelfReported = 2,
}

impl AttestationMode {
    /// Convierte el tag binario de `SHRD2`.
    #[must_use]
    pub const fn from_tag(tag: u8) -> Option<Self> {
        match tag {
            0 => Some(Self::NativeFfi),
            1 => Some(Self::RpcSidecar),
            2 => Some(Self::SelfReported),
            _ => None,
        }
    }

    /// Nombre canónico expuesto en API/JSON.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NativeFfi => "native-ffi",
            Self::RpcSidecar => "rpc-sidecar",
            Self::SelfReported => "self-reported",
        }
    }
}

/// Comprobante de shard V2 (`MOEV-SHARD-2` / `SHRD2`): vincula `work_root`
/// (`TOPLOC` / raíz Merkle de activaciones) y [`AttestationMode`] explícito.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShardReceiptV2 {
    pub base: ShardReceipt,
    pub work_root: [u8; 32],
    pub attestation_mode: AttestationMode,
}

impl ShardReceiptV2 {
    /// Bytes canónicos firmables con separación de dominio `MOEV-SHARD-2`.
    #[must_use]
    pub fn canonical_bytes(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(145);
        b.extend_from_slice(SHARD_DOMAIN_V2);
        b.extend_from_slice(&self.base.cluster_id);
        b.extend_from_slice(&self.base.session_id.to_le_bytes());
        b.extend_from_slice(&self.base.node_id.to_le_bytes());
        b.push(hw_tag(self.base.hw.class));
        b.push(u8::from(self.base.hw.tee_tier_a));
        b.push(rol_tag(self.base.rol));
        b.extend_from_slice(&self.base.layer_start.to_le_bytes());
        b.extend_from_slice(&self.base.layer_end.to_le_bytes());
        b.extend_from_slice(&self.base.cu_earned_milli.to_le_bytes());
        b.extend_from_slice(&self.base.ts_secs.to_le_bytes());
        b.extend_from_slice(&self.work_root);
        b.push(self.attestation_mode as u8);
        b
    }

    /// Crea y firma un `ShardReceiptV2`.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn sign(
        cluster_id: [u8; 32],
        session_id: u128,
        node_id: u64,
        hw: NodeHardware,
        rol: Rol,
        layer_start: u16,
        layer_end: u16,
        cu_earned_milli: u64,
        ts_secs: u64,
        work_root: [u8; 32],
        attestation_mode: AttestationMode,
        key: &SigningKey,
    ) -> Self {
        let mut r = Self {
            base: ShardReceipt {
                cluster_id,
                session_id,
                node_id,
                hw,
                rol,
                layer_start,
                layer_end,
                cu_earned_milli,
                ts_secs,
                pubkey: key.verifying_key().to_bytes(),
                sig: [0_u8; 64],
            },
            work_root,
            attestation_mode,
        };
        r.base.sig = key.sign(&r.canonical_bytes()).to_bytes();
        r
    }

    /// Verifica la firma `MOEV-SHARD-2` con `verify_strict`.
    ///
    /// # Errors
    /// Error si la clave pública o firma son inválidas.
    pub fn verify(&self) -> Result<(), String> {
        let vk =
            VerifyingKey::from_bytes(&self.base.pubkey).map_err(|_| "pubkey shard v2 inválida")?;
        let sig = Signature::from_bytes(&self.base.sig);
        vk.verify_strict(&self.canonical_bytes(), &sig)
            .map_err(|_| "firma shard v2 inválida".to_string())
    }

    /// Codificación binaria canónica `SHRD2` (213 B exactos).
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(213);
        out.extend_from_slice(SHARD_V2_MAGIC);
        out.extend_from_slice(&self.base.cluster_id);
        out.extend_from_slice(&self.base.session_id.to_le_bytes());
        out.extend_from_slice(&self.base.node_id.to_le_bytes());
        out.push(hw_tag(self.base.hw.class));
        out.push(u8::from(self.base.hw.tee_tier_a));
        out.push(rol_tag(self.base.rol));
        out.extend_from_slice(&self.base.layer_start.to_le_bytes());
        out.extend_from_slice(&self.base.layer_end.to_le_bytes());
        out.extend_from_slice(&self.base.cu_earned_milli.to_le_bytes());
        out.extend_from_slice(&self.base.ts_secs.to_le_bytes());
        out.extend_from_slice(&self.work_root);
        out.push(self.attestation_mode as u8);
        out.extend_from_slice(&self.base.pubkey);
        out.extend_from_slice(&self.base.sig);
        out
    }

    /// Decodificación estricta `SHRD2` (213 B exactos — sin bytes extra).
    ///
    /// # Errors
    /// Error si magic, longitud, tags o firma fallan.
    pub fn decode_strict(buf: &[u8]) -> Result<Self, String> {
        const LEN: usize = 5 + 32 + 16 + 8 + 3 + 2 + 2 + 8 + 8 + 32 + 1 + 32 + 64;
        if buf.len() != LEN || &buf[..5] != SHARD_V2_MAGIC {
            return Err("registro SHRD2 inválido".into());
        }
        let cluster_id: [u8; 32] = buf[5..37].try_into().map_err(|_| "cluster_id")?;
        let session_id = u128::from_le_bytes(buf[37..53].try_into().map_err(|_| "session_id")?);
        let node_id = u64::from_le_bytes(buf[53..61].try_into().map_err(|_| "node_id")?);
        let hw_class = hw_from_tag(buf[61]).ok_or("hw_class inválido")?;
        if buf[62] > 1 {
            return Err("tee_tier_a inválido".into());
        }
        let rol = rol_from_tag(buf[63]).ok_or("rol inválido")?;
        let layer_start = u16::from_le_bytes(buf[64..66].try_into().map_err(|_| "layer_start")?);
        let layer_end = u16::from_le_bytes(buf[66..68].try_into().map_err(|_| "layer_end")?);
        let cu_earned_milli = u64::from_le_bytes(buf[68..76].try_into().map_err(|_| "cu")?);
        let ts_secs = u64::from_le_bytes(buf[76..84].try_into().map_err(|_| "ts")?);
        let work_root: [u8; 32] = buf[84..116].try_into().map_err(|_| "work_root")?;
        let attestation_mode = AttestationMode::from_tag(buf[116]).ok_or("attestation_mode")?;
        let pubkey: [u8; 32] = buf[117..149].try_into().map_err(|_| "pubkey")?;
        let sig: [u8; 64] = buf[149..213].try_into().map_err(|_| "sig")?;
        let rec = Self {
            base: ShardReceipt {
                cluster_id,
                session_id,
                node_id,
                hw: NodeHardware::new(hw_class, buf[62] == 1),
                rol,
                layer_start,
                layer_end,
                cu_earned_milli,
                ts_secs,
                pubkey,
                sig,
            },
            work_root,
            attestation_mode,
        };
        rec.verify()?;
        Ok(rec)
    }
}

/// Calcula `cluster_id = BLAKE3("MOEV-CLUSTER-1" || coord_id || len || sorted(workers) || model)`.
///
/// # Errors
/// Devuelve `String` si `model_id` está vacío o si `worker_ids` contiene duplicados.
pub fn compute_cluster_id(
    coordinator_id: u64,
    worker_ids: &[u64],
    model_id: &str,
) -> Result<[u8; 32], String> {
    if model_id.trim().is_empty() {
        return Err("model_id vacío".into());
    }
    let mut sorted = worker_ids.to_vec();
    sorted.sort_unstable();
    for pair in sorted.windows(2) {
        if pair[0] == pair[1] {
            return Err(format!("worker_id duplicado en cluster_id: {}", pair[0]));
        }
    }
    let count = u32::try_from(sorted.len()).map_err(|_| "demasiados workers".to_string())?;
    let mlen = u32::try_from(model_id.len()).map_err(|_| "model_id demasiado largo".to_string())?;
    let mut h = Hasher::new();
    h.update(CLUSTER_ID_DOMAIN);
    h.update(&coordinator_id.to_le_bytes());
    h.update(&count.to_le_bytes());
    for wid in sorted {
        h.update(&wid.to_le_bytes());
    }
    h.update(&mlen.to_le_bytes());
    h.update(model_id.as_bytes());
    Ok(*h.finalize().as_bytes())
}

const fn hw_tag(class: HardwareClass) -> u8 {
    match class {
        HardwareClass::Coordinator => 0,
        HardwareClass::Worker8GB => 1,
        HardwareClass::Worker8GBVram4 => 2,
        HardwareClass::Worker16GBVram8 => 3,
        HardwareClass::GpuT4 => 4,
    }
}

const fn hw_from_tag(tag: u8) -> Option<HardwareClass> {
    match tag {
        0 => Some(HardwareClass::Coordinator),
        1 => Some(HardwareClass::Worker8GB),
        2 => Some(HardwareClass::Worker8GBVram4),
        3 => Some(HardwareClass::Worker16GBVram8),
        4 => Some(HardwareClass::GpuT4),
        // Tags 5 (gpu-l4) y 6 (gpu-a100) reservados en ADR-024 hasta medición real.
        _ => None,
    }
}

const fn rol_tag(rol: Rol) -> u8 {
    match rol {
        Rol::Decode => 0,
        Rol::Prefill => 1,
        Rol::Frio => 2,
        Rol::Auditoria => 3,
        Rol::Coordinator => 4,
    }
}

const fn rol_from_tag(tag: u8) -> Option<Rol> {
    match tag {
        0 => Some(Rol::Decode),
        1 => Some(Rol::Prefill),
        2 => Some(Rol::Frio),
        3 => Some(Rol::Auditoria),
        4 => Some(Rol::Coordinator),
        _ => None,
    }
}

/// Comprobante firmado por un nodo participante (worker o coordinador) sobre su shard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShardReceipt {
    /// Clúster al que pertenece el shard.
    pub cluster_id: [u8; 32],
    /// Sesión de inferencia.
    pub session_id: u128,
    /// Identificador del nodo.
    pub node_id: u64,
    /// Hardware efectivo del nodo (`ADR-023`).
    pub hw: NodeHardware,
    /// Rol desempeñado en la sesión.
    pub rol: Rol,
    /// Primera capa servida (inclusiva; `0` si solo coordina).
    pub layer_start: u16,
    /// Última capa servida (exclusiva; `0` si solo coordina).
    pub layer_end: u16,
    /// Crédito asignado al shard en `mCU`.
    pub cu_earned_milli: u64,
    /// Marca temporal lógica/unix en segundos.
    pub ts_secs: u64,
    /// Clave pública Ed25519 del nodo.
    pub pubkey: [u8; 32],
    /// Firma Ed25519 sobre [`Self::canonical_bytes`].
    pub sig: [u8; 64],
}

impl ShardReceipt {
    /// Bytes canónicos firmables con separación de dominio `MOEV-SHARD-1`.
    #[must_use]
    pub fn canonical_bytes(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(112);
        b.extend_from_slice(SHARD_DOMAIN);
        b.extend_from_slice(&self.cluster_id);
        b.extend_from_slice(&self.session_id.to_le_bytes());
        b.extend_from_slice(&self.node_id.to_le_bytes());
        b.push(hw_tag(self.hw.class));
        b.push(u8::from(self.hw.tee_tier_a));
        b.push(rol_tag(self.rol));
        b.extend_from_slice(&self.layer_start.to_le_bytes());
        b.extend_from_slice(&self.layer_end.to_le_bytes());
        b.extend_from_slice(&self.cu_earned_milli.to_le_bytes());
        b.extend_from_slice(&self.ts_secs.to_le_bytes());
        b
    }

    /// Crea y firma un `ShardReceipt` con la clave del nodo.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn sign(
        cluster_id: [u8; 32],
        session_id: u128,
        node_id: u64,
        hw: NodeHardware,
        rol: Rol,
        layer_start: u16,
        layer_end: u16,
        cu_earned_milli: u64,
        ts_secs: u64,
        key: &SigningKey,
    ) -> Self {
        let mut r = Self {
            cluster_id,
            session_id,
            node_id,
            hw,
            rol,
            layer_start,
            layer_end,
            cu_earned_milli,
            ts_secs,
            pubkey: key.verifying_key().to_bytes(),
            sig: [0_u8; 64],
        };
        r.sig = key.sign(&r.canonical_bytes()).to_bytes();
        r
    }

    /// Verifica la firma con `verify_strict` (RFC 8032 / `FC-06`).
    ///
    /// # Errors
    /// Devuelve `String` si la clave pública o la firma son inválidas.
    pub fn verify(&self) -> Result<(), String> {
        let vk = VerifyingKey::from_bytes(&self.pubkey).map_err(|_| "pubkey shard inválida")?;
        let sig = Signature::from_bytes(&self.sig);
        vk.verify_strict(&self.canonical_bytes(), &sig)
            .map_err(|_| "firma shard inválida".to_string())
    }

    /// Hash de hoja RFC 6962 §2.1 (`0x00 || canonical_bytes || pubkey || sig`).
    #[must_use]
    pub fn leaf_hash(&self) -> [u8; 32] {
        let mut h = Hasher::new();
        h.update(&[0x00]);
        h.update(&self.canonical_bytes());
        h.update(&self.pubkey);
        h.update(&self.sig);
        *h.finalize().as_bytes()
    }
}

/// Recibo agregado del coordinador con árbol Merkle RFC 6962 sobre los shards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClusterReceipt {
    /// Identificador canónico del clúster.
    pub cluster_id: [u8; 32],
    /// Sesión de inferencia.
    pub session_id: u128,
    /// Identificador del coordinador firmante.
    pub coordinator_id: u64,
    /// Identificador del modelo servido.
    pub model_id: String,
    /// Cargo bruto al usuario (`mCU`).
    pub gross_milli: u64,
    /// Tasa total de seguridad retenida (`5 %`, `mCU`).
    pub fee_milli: u64,
    /// Pool neto distribuible (`mCU`).
    pub net_pool_milli: u64,
    /// Polvo residual de truncamiento entero (`mCU`).
    pub dust_milli: u64,
    /// Bonus extra asignado al coordinador (`mCU`).
    pub coord_bonus_milli: u64,
    /// Comprobantes individuales de cada nodo participante.
    pub shards: Vec<ShardReceipt>,
    /// Mapa de reparto verificado `(node_id, cu_milli)`.
    pub distribution: Vec<(u64, u64)>,
    /// Raíz Merkle `BLAKE3` (`0x00`/`0x01`) de `shards`.
    pub shards_merkle_root: [u8; 32],
    /// Marca temporal lógica/unix en segundos.
    pub ts_secs: u64,
    /// Clave pública Ed25519 del coordinador.
    pub coordinator_pubkey: [u8; 32],
    /// Firma Ed25519 del coordinador sobre [`Self::canonical_bytes`].
    pub coordinator_sig: [u8; 64],
}

#[allow(clippy::too_many_lines)]
fn validate_shards_and_alloc(
    cluster_id: [u8; 32],
    session_id: u128,
    coordinator_id: u64,
    model_id: &str,
    gross_milli: u64,
    shards: &[ShardReceipt],
    expected_worker_pks: Option<&std::collections::BTreeMap<u64, VerifyingKey>>,
) -> Result<(crate::credit::ClusterAllocation, [u8; 32]), String> {
    if model_id.is_empty() {
        return Err("cluster receipt sin model_id".into());
    }
    if shards.is_empty() {
        return Err("cluster receipt sin shards".into());
    }
    let mut seen = BTreeSet::new();
    let mut members = Vec::with_capacity(shards.len());
    let mut leaf_hashes = Vec::with_capacity(shards.len());
    let mut worker_ids = Vec::with_capacity(shards.len());
    let mut layer_ranges: Vec<(u16, u16)> = Vec::with_capacity(shards.len());
    let mut coord_count = 0_usize;
    for s in shards {
        if s.cluster_id != cluster_id {
            return Err(format!("shard node={} de otro cluster_id", s.node_id));
        }
        if s.session_id != session_id {
            return Err(format!("shard node={} de otra session_id", s.node_id));
        }
        if !seen.insert(s.node_id) {
            return Err(format!("shard node_id duplicado: {}", s.node_id));
        }
        if let Some(pks) = expected_worker_pks {
            let expected = pks
                .get(&s.node_id)
                .ok_or_else(|| format!("pubkey no pineada para node={}", s.node_id))?;
            if s.pubkey != expected.to_bytes() {
                return Err(format!("pubkey inesperada para node={}", s.node_id));
            }
        }
        if s.rol == Rol::Coordinator {
            coord_count += 1;
            if s.node_id != coordinator_id {
                return Err(format!(
                    "shard coordinador {} != coordinator_id {coordinator_id}",
                    s.node_id
                ));
            }
            if s.layer_start != 0 || s.layer_end != 0 {
                return Err(format!(
                    "shard coordinador debe declarar capas 0..0 (recibido {}..{})",
                    s.layer_start, s.layer_end
                ));
            }
        } else {
            worker_ids.push(s.node_id);
            if s.layer_end <= s.layer_start {
                return Err(format!(
                    "rango de capas inválido en worker {}: {}..{}",
                    s.node_id, s.layer_start, s.layer_end
                ));
            }
            layer_ranges.push((s.layer_start, s.layer_end));
        }
        s.verify()?;
        members.push(ClusterMember {
            node_id: s.node_id,
            hw: s.hw,
            rol: s.rol,
        });
        leaf_hashes.push(s.leaf_hash());
    }
    if shards.len() > 1 && coord_count != 1 {
        return Err(format!(
            "clúster multi-nodo exige exactamente 1 coordinador (encontrados: {coord_count})"
        ));
    }
    if worker_ids.is_empty() {
        return Err("cluster receipt sin workers".into());
    }
    let expected_cid = compute_cluster_id(coordinator_id, &worker_ids, model_id)?;
    if expected_cid != cluster_id {
        return Err("cluster_id no coincide con compute_cluster_id(coord, workers, model)".into());
    }
    // Verifica cobertura no solapada, contigua y arrancando en capa 0 entre workers.
    layer_ranges.sort_unstable();
    if layer_ranges[0].0 != 0 {
        return Err(format!(
            "rango de capas debe empezar en 0 (empieza en {})",
            layer_ranges[0].0
        ));
    }
    for pair in layer_ranges.windows(2) {
        if pair[0].1 != pair[1].0 {
            return Err(format!(
                "rango de capas no contiguo/solapado: {}..{} y {}..{}",
                pair[0].0, pair[0].1, pair[1].0, pair[1].1
            ));
        }
    }
    let bonus = scaled_coord_bonus_mille(worker_ids.len());
    let alloc = distribuir_cluster_cu(gross_milli, &members, bonus)?;
    for (s, &(node_id, share)) in shards.iter().zip(alloc.shares.iter()) {
        if s.node_id != node_id || s.cu_earned_milli != share {
            return Err(format!(
                "cu_earned shard node={} ({}) != reparto ADR-023 ({share})",
                s.node_id, s.cu_earned_milli
            ));
        }
    }
    let root = root_from_leaf_hashes(&leaf_hashes).map_err(|e| format!("merkle shards: {e}"))?;
    Ok((alloc, root))
}

impl ClusterReceipt {
    /// Bytes canónicos firmables por el coordinador (`MOEV-CLUSTER-RCPT-1`).
    #[must_use]
    pub fn canonical_bytes(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(200 + self.model_id.len() + self.distribution.len() * 16);
        b.extend_from_slice(CLUSTER_RCPT_DOMAIN);
        b.extend_from_slice(&self.cluster_id);
        b.extend_from_slice(&self.session_id.to_le_bytes());
        b.extend_from_slice(&self.coordinator_id.to_le_bytes());
        let mlen = u32::try_from(self.model_id.len()).unwrap_or(u32::MAX);
        b.extend_from_slice(&mlen.to_le_bytes());
        b.extend_from_slice(self.model_id.as_bytes());
        b.extend_from_slice(&self.gross_milli.to_le_bytes());
        b.extend_from_slice(&self.fee_milli.to_le_bytes());
        b.extend_from_slice(&self.net_pool_milli.to_le_bytes());
        b.extend_from_slice(&self.dust_milli.to_le_bytes());
        b.extend_from_slice(&self.coord_bonus_milli.to_le_bytes());
        b.extend_from_slice(&self.shards_merkle_root);
        b.extend_from_slice(&self.ts_secs.to_le_bytes());
        let dlen = u32::try_from(self.distribution.len()).unwrap_or(u32::MAX);
        b.extend_from_slice(&dlen.to_le_bytes());
        for (nid, share) in &self.distribution {
            b.extend_from_slice(&nid.to_le_bytes());
            b.extend_from_slice(&share.to_le_bytes());
        }
        b
    }

    /// Agrega shards firmados, valida el reparto `ADR-023` (Opción A `isqrt`) y firma.
    ///
    /// # Errors
    /// Devuelve `String` si algún shard es inválido, duplicado o no coincide con el reparto.
    #[allow(clippy::too_many_arguments)]
    pub fn build_and_sign(
        cluster_id: [u8; 32],
        session_id: u128,
        coordinator_id: u64,
        model_id: &str,
        gross_milli: u64,
        shards: Vec<ShardReceipt>,
        ts_secs: u64,
        coordinator_key: &SigningKey,
    ) -> Result<Self, String> {
        let (alloc, root) = validate_shards_and_alloc(
            cluster_id,
            session_id,
            coordinator_id,
            model_id,
            gross_milli,
            &shards,
            None,
        )?;
        if shards.len() > 1 {
            let coord_pk = coordinator_key.verifying_key().to_bytes();
            let Some(coord_shard) = shards.iter().find(|s| s.rol == Rol::Coordinator) else {
                return Err("falta shard coordinador".into());
            };
            if coord_shard.pubkey != coord_pk {
                return Err("pubkey de coordinador != shard coordinador".into());
            }
        } else if let Some(solo) = shards.first() {
            let coord_pk = coordinator_key.verifying_key().to_bytes();
            if solo.node_id != coordinator_id || solo.pubkey != coord_pk {
                return Err("shard single-node debe coincidir con coordinator_id y pubkey".into());
            }
        }
        let mut r = Self {
            cluster_id,
            session_id,
            coordinator_id,
            model_id: model_id.to_string(),
            gross_milli: alloc.gross_milli,
            fee_milli: alloc.fee_milli,
            net_pool_milli: alloc.net_pool_milli,
            dust_milli: alloc.dust_milli,
            coord_bonus_milli: alloc.coord_bonus_milli,
            shards,
            distribution: alloc.shares,
            shards_merkle_root: root,
            ts_secs,
            coordinator_pubkey: coordinator_key.verifying_key().to_bytes(),
            coordinator_sig: [0_u8; 64],
        };
        r.coordinator_sig = coordinator_key.sign(&r.canonical_bytes()).to_bytes();
        Ok(r)
    }

    /// Verifica el recibo completo: coordinador (`verify_strict`), shards, Merkle y conservación.
    ///
    /// # Errors
    /// Devuelve `String` con la causa exacta del rechazo ante cualquier manipulación.
    pub fn verify(&self, expected_coordinator_pk: &VerifyingKey) -> Result<(), String> {
        self.verify_internal(expected_coordinator_pk, None)
    }

    /// Verifica además cada shard contra un mapa externo de claves públicas pineadas
    /// (`iter-59a`: evita claves efímeras inventadas por un coordinador malicioso).
    ///
    /// # Errors
    /// Devuelve `String` si alguna clave, firma, cobertura o conservación falla.
    pub fn verify_with_worker_keys(
        &self,
        expected_coordinator_pk: &VerifyingKey,
        expected_worker_pks: &std::collections::BTreeMap<u64, VerifyingKey>,
    ) -> Result<(), String> {
        self.verify_internal(expected_coordinator_pk, Some(expected_worker_pks))
    }

    fn verify_internal(
        &self,
        expected_coordinator_pk: &VerifyingKey,
        expected_worker_pks: Option<&std::collections::BTreeMap<u64, VerifyingKey>>,
    ) -> Result<(), String> {
        if self.coordinator_pubkey != expected_coordinator_pk.to_bytes() {
            return Err("pubkey de coordinador inesperada".into());
        }
        let sig = Signature::from_bytes(&self.coordinator_sig);
        expected_coordinator_pk
            .verify_strict(&self.canonical_bytes(), &sig)
            .map_err(|_| "firma de coordinador inválida".to_string())?;
        if self.shards.len() > 1 {
            let Some(coord_shard) = self.shards.iter().find(|s| s.rol == Rol::Coordinator) else {
                return Err("falta shard coordinador".into());
            };
            if coord_shard.pubkey != expected_coordinator_pk.to_bytes() {
                return Err("pubkey de coordinador != shard coordinador".into());
            }
        } else if let Some(single) = self.shards.first() {
            if single.node_id != self.coordinator_id
                || single.pubkey != expected_coordinator_pk.to_bytes()
            {
                return Err(
                    "shard único debe pertenecer y estar firmado por el coordinador".into(),
                );
            }
        }
        let (alloc, root) = validate_shards_and_alloc(
            self.cluster_id,
            self.session_id,
            self.coordinator_id,
            &self.model_id,
            self.gross_milli,
            &self.shards,
            expected_worker_pks,
        )?;
        if root != self.shards_merkle_root {
            return Err("raíz Merkle de shards no coincide".into());
        }
        let dist_matches = alloc.shares == self.distribution;
        if alloc.fee_milli != self.fee_milli
            || alloc.net_pool_milli != self.net_pool_milli
            || alloc.dust_milli != self.dust_milli
            || alloc.coord_bonus_milli != self.coord_bonus_milli
            || !dist_matches
        {
            return Err("reparto ADR-023 no coincide con shards".into());
        }
        let sum_shares: u64 = self
            .distribution
            .iter()
            .try_fold(0_u64, |acc, (_, s)| acc.checked_add(*s))
            .ok_or_else(|| "overflow sumando reparto".to_string())?;
        let total = sum_shares
            .checked_add(self.dust_milli)
            .and_then(|v| v.checked_add(self.fee_milli))
            .ok_or_else(|| "overflow en ecuación de conservación".to_string())?;
        if total != self.gross_milli {
            return Err("violación de ley de conservación".into());
        }
        Ok(())
    }

    /// Construye el registro binario compacto para `SessionLog` `kind = 3`.
    #[must_use]
    pub fn to_credit_record(&self) -> ClusterCreditRecord {
        let participants = self
            .shards
            .iter()
            .map(|s| (s.node_id, s.hw, s.rol, s.cu_earned_milli))
            .collect();
        ClusterCreditRecord {
            session_id: self.session_id,
            cluster_id: self.cluster_id,
            coordinator_id: self.coordinator_id,
            gross_milli: self.gross_milli,
            fee_milli: self.fee_milli,
            net_pool_milli: self.net_pool_milli,
            dust_milli: self.dust_milli,
            coord_bonus_milli: self.coord_bonus_milli,
            ts_secs: self.ts_secs,
            shards_merkle_root: self.shards_merkle_root,
            participants,
        }
    }
}

/// Registro canónico para `SessionLog` `kind = 3` (`KIND_CLUSTER_CREDIT`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClusterCreditRecord {
    /// Sesión de inferencia.
    pub session_id: u128,
    /// Identificador canónico del clúster.
    pub cluster_id: [u8; 32],
    /// Nodo coordinador.
    pub coordinator_id: u64,
    /// Cargo bruto (`mCU`).
    pub gross_milli: u64,
    /// Tasa total de seguridad (`5 %`, `mCU`).
    pub fee_milli: u64,
    /// Pool neto (`mCU`).
    pub net_pool_milli: u64,
    /// Polvo entero (`mCU`).
    pub dust_milli: u64,
    /// Bonus del coordinador (`mCU`).
    pub coord_bonus_milli: u64,
    /// Timestamp (segundos).
    pub ts_secs: u64,
    /// Raíz Merkle de los shards (`[0; 32]` en gateway sin shards remotos aún).
    pub shards_merkle_root: [u8; 32],
    /// Participantes `(node_id, hw, rol, cu_milli)`.
    pub participants: Vec<(u64, NodeHardware, Rol, u64)>,
}

impl ClusterCreditRecord {
    /// Serializa a bytes canónicos `CLCR1` (little-endian, sin floats).
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(145 + self.participants.len() * 19);
        b.extend_from_slice(RECORD_MAGIC);
        b.extend_from_slice(&self.session_id.to_le_bytes());
        b.extend_from_slice(&self.cluster_id);
        b.extend_from_slice(&self.coordinator_id.to_le_bytes());
        b.extend_from_slice(&self.gross_milli.to_le_bytes());
        b.extend_from_slice(&self.fee_milli.to_le_bytes());
        b.extend_from_slice(&self.net_pool_milli.to_le_bytes());
        b.extend_from_slice(&self.dust_milli.to_le_bytes());
        b.extend_from_slice(&self.coord_bonus_milli.to_le_bytes());
        b.extend_from_slice(&self.ts_secs.to_le_bytes());
        b.extend_from_slice(&self.shards_merkle_root);
        let count = u32::try_from(self.participants.len()).unwrap_or(u32::MAX);
        b.extend_from_slice(&count.to_le_bytes());
        for (nid, hw, rol, share) in &self.participants {
            b.extend_from_slice(&nid.to_le_bytes());
            b.push(hw_tag(hw.class));
            b.push(u8::from(hw.tee_tier_a));
            b.push(rol_tag(*rol));
            b.extend_from_slice(&share.to_le_bytes());
        }
        b
    }

    /// Decodifica y valida conservación exacta, ausencia de duplicados y cero bytes sobrantes.
    ///
    /// # Errors
    /// Devuelve `String` si la cabecera, tags, longitud o conservación fallan.
    ///
    /// # Panics
    /// No hace panic en ejecución normal: cada ventana se valida con `HEADER`
    /// y `expected_len` antes de leer.
    /// Decodifica y verifica estrictamente un registro `CLCR1`.
    ///
    /// # Errors
    /// Error si el magic/versión/longitud o cualquier invariante ADR-023 falla.
    #[allow(clippy::too_many_lines)]
    pub fn decode_strict(buf: &[u8]) -> Result<Self, String> {
        const HEADER: usize = 5 + 16 + 32 + 8 * 7 + 32 + 4;
        if buf.len() < HEADER || &buf[..5] != RECORD_MAGIC {
            return Err("cabecera CLCR1 inválida".into());
        }
        let mut off = 5_usize;
        let take_u64 = |o: &mut usize| -> u64 {
            let v = u64::from_le_bytes(buf[*o..*o + 8].try_into().expect("8 B"));
            *o += 8;
            v
        };
        let session_id = u128::from_le_bytes(buf[off..off + 16].try_into().expect("16 B"));
        off += 16;
        let cluster_id: [u8; 32] = buf[off..off + 32].try_into().expect("32 B");
        off += 32;
        let coordinator_id = take_u64(&mut off);
        let gross_milli = take_u64(&mut off);
        let fee_milli = take_u64(&mut off);
        let net_pool_milli = take_u64(&mut off);
        let dust_milli = take_u64(&mut off);
        let coord_bonus_milli = take_u64(&mut off);
        let ts_secs = take_u64(&mut off);
        let shards_merkle_root: [u8; 32] = buf[off..off + 32].try_into().expect("32 B");
        off += 32;
        let count = u32::from_le_bytes(buf[off..off + 4].try_into().expect("4 B")) as usize;
        off += 4;
        let expected_len = count
            .checked_mul(19)
            .and_then(|n| HEADER.checked_add(n))
            .ok_or_else(|| "overflow longitud CLCR1".to_string())?;
        if buf.len() != expected_len {
            return Err("longitud CLCR1 exacta no coincide".into());
        }
        let mut seen = BTreeSet::new();
        let mut participants = Vec::with_capacity(count);
        let mut sum_shares = 0_u64;
        for _ in 0..count {
            let nid = take_u64(&mut off);
            if !seen.insert(nid) {
                return Err(format!("node_id duplicado en CLCR1: {nid}"));
            }
            let hw_class = hw_from_tag(buf[off]).ok_or("hw_class tag inválido")?;
            let tee_byte = buf[off + 1];
            if tee_byte > 1 {
                return Err("tee_tier_a tag inválido".into());
            }
            let rol = rol_from_tag(buf[off + 2]).ok_or("rol tag inválido")?;
            off += 3;
            let share = take_u64(&mut off);
            sum_shares = sum_shares
                .checked_add(share)
                .ok_or("overflow sumando shares CLCR1")?;
            participants.push((nid, NodeHardware::new(hw_class, tee_byte == 1), rol, share));
        }
        if participants.is_empty() {
            return Err("CLCR1 sin participantes".into());
        }
        let expected_total = net_pool_milli
            .checked_add(fee_milli)
            .ok_or("overflow gross = net_pool + fee")?;
        if gross_milli != expected_total {
            return Err("gross != net_pool + fee".into());
        }
        let expected_net = sum_shares
            .checked_add(dust_milli)
            .ok_or("overflow net_pool = Σ shares + dust")?;
        if net_pool_milli != expected_net {
            return Err("net_pool != Σ shares + dust".into());
        }
        // Tasa de seguridad ADR-023 <= 5% (u128 anti-overflow) y bonus <= 25%.
        let max_fee = u64::try_from(
            u128::from(gross_milli) * u128::from(crate::credit::TOTAL_FEE_MILLE) / 1_000,
        )
        .unwrap_or(u64::MAX);
        if fee_milli != max_fee {
            return Err("fee_milli no coincide con tasa exacta ADR-023 (5%)".into());
        }
        let max_bonus = u64::try_from(
            u128::from(net_pool_milli) * u128::from(crate::credit::COORD_BONUS_CAP_MILLE) / 1_000,
        )
        .unwrap_or(u64::MAX);
        if coord_bonus_milli > max_bonus {
            return Err("coord_bonus_milli excede cap 25% ADR-023".into());
        }
        if participants.len() < 3 && coord_bonus_milli > 0 {
            return Err(
                "coord_bonus_milli exige >= 3 participantes (1 coord + >= 2 workers)".into(),
            );
        }
        let max_dust = u64::try_from(participants.len()).unwrap_or(u64::MAX);
        if dust_milli > max_dust {
            return Err("dust_milli excede cota N mCU".into());
        }
        // PR-K (iter-68): verificar también el reparto exacto ADR-023 por
        // participante (impide alterar pesos entre nodos manteniendo la suma).
        let coord_count = participants
            .iter()
            .filter(|(_, _, r, _)| *r == Rol::Coordinator)
            .count();
        if participants.len() > 1 && coord_count != 1 {
            return Err("CLCR1 multi-nodo exige exactamente 1 coordinador".into());
        }
        let worker_count = participants
            .iter()
            .filter(|(_, _, r, _)| *r != Rol::Coordinator)
            .count();
        let expected_bonus_rate = scaled_coord_bonus_mille(worker_count);
        let members: Vec<ClusterMember> = participants
            .iter()
            .map(|(nid, hw, rol, _)| ClusterMember {
                node_id: *nid,
                hw: *hw,
                rol: *rol,
            })
            .collect();
        let expected_alloc = distribuir_cluster_cu(gross_milli, &members, expected_bonus_rate)?;
        if coord_bonus_milli != expected_alloc.coord_bonus_milli {
            return Err("coord_bonus_milli no coincide con fórmula ADR-023 isqrt".into());
        }
        for ((nid, _, _, share), &(enid, eshare)) in
            participants.iter().zip(expected_alloc.shares.iter())
        {
            if *nid != enid || *share != eshare {
                return Err(format!(
                    "share CLCR1 node={nid} ({share}) != reparto ADR-023 ({eshare})"
                ));
            }
        }
        Ok(Self {
            session_id,
            cluster_id,
            coordinator_id,
            gross_milli,
            fee_milli,
            net_pool_milli,
            dust_milli,
            coord_bonus_milli,
            ts_secs,
            shards_merkle_root,
            participants,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credit::COORD_BONUS_CAP_MILLE;
    use crate::storage::{SessionLog, KIND_CLUSTER_CREDIT};

    fn key(seed: u8) -> SigningKey {
        SigningKey::from_bytes(&[seed; 32])
    }

    fn build_cluster_receipt(
        n_workers: usize,
        worker_hw: NodeHardware,
        gross_milli: u64,
    ) -> (ClusterReceipt, SigningKey) {
        let coord_key = key(100);
        let worker_ids: Vec<u64> = (1..=n_workers as u64).collect();
        let cid = compute_cluster_id(0, &worker_ids, "gpt-oss-20b").expect("cid");
        let coord_hw = NodeHardware::new(HardwareClass::Coordinator, false);
        let mut members = vec![ClusterMember {
            node_id: 0,
            hw: coord_hw,
            rol: Rol::Coordinator,
        }];
        for &wid in &worker_ids {
            members.push(ClusterMember {
                node_id: wid,
                hw: worker_hw,
                rol: Rol::Decode,
            });
        }
        let bonus = scaled_coord_bonus_mille(n_workers);
        let alloc = distribuir_cluster_cu(gross_milli, &members, bonus).expect("alloc");
        let mut shards = vec![ShardReceipt::sign(
            cid,
            42,
            0,
            coord_hw,
            Rol::Coordinator,
            0,
            0,
            alloc.shares[0].1,
            1_797_980_000,
            &coord_key,
        )];
        for (idx, &wid) in worker_ids.iter().enumerate() {
            let wk = key(u8::try_from(idx + 1).expect("seed"));
            let start = u16::try_from(idx * 2).expect("layer");
            let end = start + 2;
            shards.push(ShardReceipt::sign(
                cid,
                42,
                wid,
                worker_hw,
                Rol::Decode,
                start,
                end,
                alloc.shares[idx + 1].1,
                1_797_980_000,
                &wk,
            ));
        }
        let rcpt = ClusterReceipt::build_and_sign(
            cid,
            42,
            0,
            "gpt-oss-20b",
            gross_milli,
            shards,
            1_797_980_000,
            &coord_key,
        )
        .expect("rcpt");
        (rcpt, coord_key)
    }

    #[test]
    fn test_cluster_receipt_verify() {
        let w8 = NodeHardware::new(HardwareClass::Worker8GB, false);
        let (rcpt, coord_key) = build_cluster_receipt(2, w8, 57_600);
        rcpt.verify(&coord_key.verifying_key())
            .expect("cadena válida");
        // cluster_id es independiente del orden de workers.
        let a = compute_cluster_id(0, &[2, 1], "gpt-oss-20b").expect("a");
        let b = compute_cluster_id(0, &[1, 2], "gpt-oss-20b").expect("b");
        assert_eq!(a, b);
    }

    #[test]
    fn test_cluster_receipt_tampering() {
        let w8 = NodeHardware::new(HardwareClass::Worker8GB, false);
        let (rcpt, coord_key) = build_cluster_receipt(2, w8, 57_600);
        let vk = coord_key.verifying_key();

        let mut bad_cu = rcpt.clone();
        bad_cu.shards[1].cu_earned_milli += 1;
        assert!(bad_cu.verify(&vk).is_err());

        let mut bad_root = rcpt.clone();
        bad_root.shards_merkle_root[0] ^= 0xFF;
        assert!(bad_root.verify(&vk).is_err());

        let mut bad_coord = rcpt.clone();
        bad_coord.coordinator_sig[0] ^= 1;
        assert!(bad_coord.verify(&vk).is_err());

        let mut bad_dist = rcpt;
        bad_dist.distribution[1].1 += 1;
        assert!(bad_dist.verify(&vk).is_err());
    }

    // Bajo Miri, firmar y verificar 8-24 claves Ed25519 añade ~5 min de
    // aritmética de curva redundante; las rutas Ed25519/Merkle/CLCR1 siguen
    // cubiertas por `test_cluster_receipt_verify`, `_tampering` y
    // `test_single_node_cluster_still_works`.
    #[cfg(not(miri))]
    #[test]
    fn test_cluster_cu_distribution_8_nodes() {
        let w8 = NodeHardware::new(HardwareClass::Worker8GB, false);
        let (rcpt, coord_key) = build_cluster_receipt(8, w8, 187_200);
        rcpt.verify(&coord_key.verifying_key()).expect("valid 8");
        assert_eq!(scaled_coord_bonus_mille(8), 150);
        assert_eq!(rcpt.distribution[0], (0, 15_552));
        for &(_, share) in rcpt.distribution.iter().take(9).skip(1) {
            assert_eq!(share, 20_285);
        }
        assert_eq!(rcpt.dust_milli, 8);
    }

    #[cfg(not(miri))]
    #[test]
    fn test_cluster_cu_distribution_16_nodes_scaled_bonus() {
        let w8 = NodeHardware::new(HardwareClass::Worker8GB, false);
        let (rcpt, coord_key) = build_cluster_receipt(16, w8, 360_000);
        rcpt.verify(&coord_key.verifying_key()).expect("valid 16");
        assert_eq!(scaled_coord_bonus_mille(16), 212);
        assert_eq!(rcpt.distribution[0], (0, 16_440));
        assert_eq!(rcpt.distribution[1].1, 20_347);
        assert_eq!(rcpt.dust_milli, 8);
        assert!(
            rcpt.distribution[0].1 > 15_552,
            "coordinar 16 workers debe rendir más que 8"
        );
    }

    #[test]
    fn test_coordinator_bonus_capped() {
        assert_eq!(scaled_coord_bonus_mille(0), 0);
        assert_eq!(scaled_coord_bonus_mille(1), 0);
        assert_eq!(scaled_coord_bonus_mille(2), 75);
        assert_eq!(scaled_coord_bonus_mille(4), 106);
        assert_eq!(scaled_coord_bonus_mille(24), COORD_BONUS_CAP_MILLE);
        assert_eq!(scaled_coord_bonus_mille(100), COORD_BONUS_CAP_MILLE);
        #[cfg(not(miri))]
        {
            let w8 = NodeHardware::new(HardwareClass::Worker8GB, false);
            let (rcpt, coord_key) = build_cluster_receipt(24, w8, 532_800);
            rcpt.verify(&coord_key.verifying_key()).expect("valid 24");
            assert!(rcpt.coord_bonus_milli <= rcpt.net_pool_milli * 250 / 1_000);
        }
    }

    #[test]
    fn test_single_node_cluster_still_works() {
        let w8 = NodeHardware::new(HardwareClass::Worker8GB, false);
        let coord_key = key(77);
        let cid = compute_cluster_id(1, &[1], "olmoe-7b").expect("cid");
        let alloc = distribuir_cluster_cu(
            21_600,
            &[ClusterMember {
                node_id: 1,
                hw: w8,
                rol: Rol::Decode,
            }],
            scaled_coord_bonus_mille(1),
        )
        .expect("alloc");
        assert_eq!(alloc.coord_bonus_milli, 0);
        let shard = ShardReceipt::sign(
            cid,
            99,
            1,
            w8,
            Rol::Decode,
            0,
            17,
            alloc.shares[0].1,
            1_797_980_000,
            &coord_key,
        );
        let rcpt = ClusterReceipt::build_and_sign(
            cid,
            99,
            1,
            "olmoe-7b",
            21_600,
            vec![shard],
            1_797_980_000,
            &coord_key,
        )
        .expect("rcpt");
        rcpt.verify(&coord_key.verifying_key()).expect("single ok");

        // Roundtrip en SessionLog kind = 3 (KIND_CLUSTER_CREDIT).
        let rec = rcpt.to_credit_record();
        let encoded = rec.encode();
        let dir = std::env::temp_dir().join(format!("moev-clcr-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("cluster.moevlog");
        let mut log = SessionLog::create(&path).expect("create");
        log.append(KIND_CLUSTER_CREDIT, &encoded).expect("append");
        let reopened = SessionLog::open(&path).expect("reopen");
        assert_eq!(reopened.records().len(), 1);
        assert_eq!(reopened.records()[0].kind, KIND_CLUSTER_CREDIT);
        let decoded =
            ClusterCreditRecord::decode_strict(&reopened.records()[0].payload).expect("decode");
        assert_eq!(decoded, rec);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_cluster_credit_record_rejects_inflation_and_trailing_bytes() {
        let w8 = NodeHardware::new(HardwareClass::Worker8GB, false);
        let (rcpt, _) = build_cluster_receipt(2, w8, 57_600);
        let mut bytes = rcpt.to_credit_record().encode();
        bytes.push(0xAA);
        assert!(ClusterCreditRecord::decode_strict(&bytes).is_err());

        let mut forged = rcpt.to_credit_record();
        forged.participants[1].3 += 1;
        assert!(ClusterCreditRecord::decode_strict(&forged.encode()).is_err());

        // ADR-024: hw_tag 4 (GpuT4) ida y vuelta; tags reservados 5/6 (L4/A100) rechazados.
        assert_eq!(hw_tag(HardwareClass::GpuT4), 4);
        assert_eq!(hw_from_tag(4), Some(HardwareClass::GpuT4));
        assert_eq!(hw_from_tag(5), None);
        assert_eq!(hw_from_tag(6), None);
    }

    #[test]
    fn test_clcr1_overflow_and_pinned_worker_keys_rejected() {
        let w8 = NodeHardware::new(HardwareClass::Worker8GB, false);
        let (rcpt, coord_key) = build_cluster_receipt(2, w8, 57_600);
        // Overflow que saturating_add aceptaba en versión anterior -> rechazado ahora.
        let mut overflow = rcpt.to_credit_record();
        overflow.gross_milli = u64::MAX;
        overflow.net_pool_milli = u64::MAX;
        overflow.fee_milli = 100;
        assert!(ClusterCreditRecord::decode_strict(&overflow.encode()).is_err());

        // Clave externa pineada distinta -> rechazado.
        let mut pinned = std::collections::BTreeMap::new();
        pinned.insert(0, coord_key.verifying_key());
        pinned.insert(1, key(1).verifying_key());
        pinned.insert(2, key(2).verifying_key());
        assert!(rcpt
            .verify_with_worker_keys(&coord_key.verifying_key(), &pinned)
            .is_ok());
        pinned.insert(2, key(99).verifying_key());
        assert!(rcpt
            .verify_with_worker_keys(&coord_key.verifying_key(), &pinned)
            .is_err());

        // cluster_id alterado -> rechazado.
        let mut bad_cid = rcpt;
        bad_cid.cluster_id[0] ^= 0xFF;
        assert!(bad_cid.verify(&coord_key.verifying_key()).is_err());
    }

    // Ya verificado bajo Miri en PR #35; se omite aquí para evitar repetir
    // múltiples firmas Ed25519 bajo el intérprete en CI.
    #[allow(clippy::too_many_lines)]
    #[cfg(not(miri))]
    #[test]
    fn test_shard_v2_shrd2_y_cuatro_huecos_cluster_cerrados() {
        let w8 = NodeHardware::new(HardwareClass::Worker8GB, false);
        let c_hw = NodeHardware::new(HardwareClass::Coordinator, false);
        let coord_key = key(100);
        let w1_key = key(1);
        let w2_key = key(2);
        let cid = compute_cluster_id(0, &[1, 2], "gpt-oss-20b").expect("cid");

        // SHRD2 roundtrip + rechazo de mutación y modo honesto RpcSidecar.
        let s2 = ShardReceiptV2::sign(
            cid,
            55,
            1,
            w8,
            Rol::Decode,
            0,
            12,
            20_000,
            1_797_980_000,
            [0xAB; 32],
            AttestationMode::RpcSidecar,
            &w1_key,
        );
        let enc = s2.encode();
        assert_eq!(ShardReceiptV2::decode_strict(&enc).expect("shrd2 ok"), s2);
        let mut bad = enc;
        bad[100] ^= 0x01;
        assert!(ShardReceiptV2::decode_strict(&bad).is_err());

        // Hueco 1: coordinador con rango distinto de 0..0 rechazado.
        let members = vec![
            ClusterMember {
                node_id: 0,
                hw: c_hw,
                rol: Rol::Coordinator,
            },
            ClusterMember {
                node_id: 1,
                hw: w8,
                rol: Rol::Decode,
            },
            ClusterMember {
                node_id: 2,
                hw: w8,
                rol: Rol::Decode,
            },
        ];
        let alloc = distribuir_cluster_cu(57_600, &members, scaled_coord_bonus_mille(2)).unwrap();
        let bad_coord_range = vec![
            ShardReceipt::sign(
                cid,
                1,
                0,
                c_hw,
                Rol::Coordinator,
                0,
                1,
                alloc.shares[0].1,
                1,
                &coord_key,
            ),
            ShardReceipt::sign(
                cid,
                1,
                1,
                w8,
                Rol::Decode,
                0,
                2,
                alloc.shares[1].1,
                1,
                &w1_key,
            ),
            ShardReceipt::sign(
                cid,
                1,
                2,
                w8,
                Rol::Decode,
                2,
                4,
                alloc.shares[2].1,
                1,
                &w2_key,
            ),
        ];
        assert!(ClusterReceipt::build_and_sign(
            cid,
            1,
            0,
            "gpt-oss-20b",
            57_600,
            bad_coord_range,
            1,
            &coord_key
        )
        .is_err());

        // Hueco 2: workers que no arrancan en capa 0 rechazados.
        let bad_start = vec![
            ShardReceipt::sign(
                cid,
                1,
                0,
                c_hw,
                Rol::Coordinator,
                0,
                0,
                alloc.shares[0].1,
                1,
                &coord_key,
            ),
            ShardReceipt::sign(
                cid,
                1,
                1,
                w8,
                Rol::Decode,
                2,
                4,
                alloc.shares[1].1,
                1,
                &w1_key,
            ),
            ShardReceipt::sign(
                cid,
                1,
                2,
                w8,
                Rol::Decode,
                4,
                6,
                alloc.shares[2].1,
                1,
                &w2_key,
            ),
        ];
        assert!(ClusterReceipt::build_and_sign(
            cid,
            1,
            0,
            "gpt-oss-20b",
            57_600,
            bad_start,
            1,
            &coord_key
        )
        .is_err());

        // Hueco 3: single-node con clave ajena rechazado en verify().
        let cid1 = compute_cluster_id(1, &[1], "olmoe-7b").unwrap();
        let alloc1 = distribuir_cluster_cu(
            21_600,
            &[ClusterMember {
                node_id: 1,
                hw: w8,
                rol: Rol::Decode,
            }],
            0,
        )
        .unwrap();
        let single_shard = ShardReceipt::sign(
            cid1,
            9,
            1,
            w8,
            Rol::Decode,
            0,
            17,
            alloc1.shares[0].1,
            1,
            &w2_key,
        );
        // iter-70 (P1): build_and_sign rechaza ahora directamente el shard single-node
        // con pubkey ajena al coordinador (antes solo lo rechazaba verify()).
        assert!(ClusterReceipt::build_and_sign(
            cid1,
            9,
            1,
            "olmoe-7b",
            21_600,
            vec![single_shard],
            1,
            &coord_key,
        )
        .is_err());

        // Hueco 4: CLCR1 con shares intercambiados manteniendo suma exacta rechazado.
        let (good_rcpt, _) = build_cluster_receipt(2, w8, 57_600);
        let mut swapped = good_rcpt.to_credit_record();
        swapped.participants[0].3 += 10;
        swapped.participants[1].3 -= 10;
        assert!(ClusterCreditRecord::decode_strict(&swapped.encode()).is_err());
    }
}
