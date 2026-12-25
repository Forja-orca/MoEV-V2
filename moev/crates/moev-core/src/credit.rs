//! Entregable 5 (§8 de la spec) — crédito de inferencia (CU) y asignación
//! por perfil de aporte (iter-16, T7).
//!
//! Unidad: 1 CU = 1.000 tokens verificados del modelo de referencia
//! (MoE-20B). Todo en punto fijo ENTERO: 1 CU = 1000 mCU — la aritmética de
//! ledger no usa floats (determinismo cross-hardware, cf. Q5 iter-15).
//!
//! Conversión (§8.1): CU_emitido = (tokens_verificados / 1000) × w_modelo ×
//! w_rol, con w_modelo ∈ {0,4 (8B), 1,0 (20B), 8,0 (230B)} y w_rol ∈
//! {1,0 decode, 0,8 prefill, 0,3 almacenamiento frío, 1,2 auditoría}.
//! En per-mille: w_modelo ∈ {400, 1000, 8000}, w_rol ∈ {1000, 800, 300, 1200}.
//!
//! Medición sin auto-reporte (§8.2): el crédito solo se liquida con
//! (1) PLAN firmado por quórum de guardianes, (2) receipts encadenados del
//! ejecutor, (3) auditoría por muestreo sin desviación. Este módulo NO
//! confía en conteos declarados por el nodo: `CreditEntry` referencia los
//! receipts que el ledger ya verificó.
//!
//! Asignación (§8.3): el saldo compra tokens, NO rutas. Score
//! S = 0,35·Q_lat + 0,25·Q_avail + 0,2·Q_bw + 0,2·Q_audit (EWMA con vidas
//! medias asimétricas: sube lento, baja rápido) gobierna la entrada al
//! comité (S > 600 per-mille y requisitos del plan); prefill/almacenamiento
//! con umbrales menores (D-32: 400/300, calibración del operador pendiente).

use crate::audit::{AuditError, BountyPolicy, SAMPLING_CHALLENGER_ID, T_FRAUDE_SECS};
use blake3::Hasher;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use std::collections::{BTreeMap, VecDeque};

/// Peso del modelo en per-mille (§8.1): 8B → 0,4; 20B → 1,0; 230B → 8,0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeightsModel {
    /// MoE-8B.
    M8B,
    /// MoE-20B (modelo de referencia: w = 1,0).
    M20B,
    /// MoE-230B.
    M230B,
}

impl WeightsModel {
    /// Peso en per-mille.
    #[must_use]
    pub const fn per_mille(self) -> u32 {
        match self {
            Self::M8B => 400,
            Self::M20B => 1_000,
            Self::M230B => 8_000,
        }
    }
}

/// Peso del rol en per-mille (§8.1 legacy: decode 1,0; prefill 0,8; frío 0,3;
/// auditoría 1,2; coordinador 1,0). Para la economía justa `ADR-023` usar
/// [`Rol::adr023_per_mille`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rol {
    /// Decode (etapa del comité).
    Decode,
    /// Prefill.
    Prefill,
    /// Almacenamiento frío de KV.
    Frio,
    /// Auditoría (recomputo).
    Auditoria,
    /// Coordinador de clúster (`ADR-023`: orquestación sin pesos residentes).
    Coordinator,
}

impl Rol {
    /// Peso legacy en per-mille (`iter-16 §8.1`, compatibilidad de `CreditEntry`
    /// y pruebas históricas `WDRR`).
    #[must_use]
    pub const fn per_mille(self) -> u32 {
        match self {
            Self::Decode | Self::Coordinator => 1_000,
            Self::Prefill => 800,
            Self::Frio => 300,
            Self::Auditoria => 1_200,
        }
    }

    /// Factor de rol bajo `ADR-023` (`iter-56b`, paridad `1:1` Prefill/Decode).
    #[must_use]
    pub const fn adr023_per_mille(self) -> u32 {
        match self {
            Self::Decode | Self::Prefill | Self::Coordinator => 1_000,
            Self::Frio => 600,
            Self::Auditoria => 1_200,
        }
    }
}

/// Unidad económica del protocolo (`ADR-023`): la contabilidad permanece en
/// `CU` (`1 CU = 1.000 mCU`), calibrada por `resource-hour` derivada de tokens
/// verificados ÷ rendimiento de referencia `ρ_ref`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ResourceUnit {
    /// Hora de recurso ponderada por clase de hardware y factor de rol.
    #[default]
    ResourceHour,
}

impl ResourceUnit {
    /// Identificador canónico para `/health` y registros.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ResourceHour => "resource-hour",
        }
    }
}

/// Clase de hardware para `ADR-023` (CPU) y `ADR-024` (GPU calibrada,
/// en milli-RH por hora `mRH/h`).
///
/// Solo `GpuT4` está medida en silicio real (`iter-57b`); `L4` y `A100`
/// quedan reservadas en `ADR-024` hasta medir hardware real.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HardwareClass {
    /// Coordinador ligero sin pesos residentes (`1,0 RH/h`).
    Coordinator,
    /// CPU + `8 GB` RAM (`1,5 RH/h`).
    #[default]
    Worker8GB,
    /// `8 GB` RAM + `4 GB` VRAM (`2,0 RH/h`).
    Worker8GBVram4,
    /// `16 GB` RAM + `8 GB` VRAM (`3,0 RH/h`).
    Worker16GBVram8,
    /// `NVIDIA Tesla T4` `15 GiB` VRAM `sm_75` (`8,0 RH/h`, `ADR-024` `iter-57b`).
    GpuT4,
}

impl HardwareClass {
    /// Multiplicador base en `mRH/h` (`1_000 = 1,0 RH/h`).
    #[must_use]
    pub const fn rh_per_hour_mille(self) -> u32 {
        match self {
            Self::Coordinator => 1_000,
            Self::Worker8GB => 1_500,
            Self::Worker8GBVram4 => 2_000,
            Self::Worker16GBVram8 => 3_000,
            Self::GpuT4 => 8_000,
        }
    }

    /// Nombre canónico para configuración TOML y `/health`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Coordinator => "coordinator",
            Self::Worker8GB => "worker-8gb",
            Self::Worker8GBVram4 => "worker-8gb-vram4",
            Self::Worker16GBVram8 => "worker-16gb-vram8",
            Self::GpuT4 => "gpu-t4",
        }
    }

    /// Parsea la clase desde texto (`coordinator`, `worker-8gb`,
    /// `worker-8gb-vram4`, `worker-16gb-vram8`, `gpu-t4`).
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "coordinator" => Some(Self::Coordinator),
            "worker-8gb" => Some(Self::Worker8GB),
            "worker-8gb-vram4" => Some(Self::Worker8GBVram4),
            "worker-16gb-vram8" => Some(Self::Worker16GBVram8),
            "gpu-t4" => Some(Self::GpuT4),
            _ => None,
        }
    }
}

/// Rendimiento de referencia calibrado en `Tesla T4` (`OLMoE-1B`, `pp512`, `iter-57b`).
pub const GPU_T4_OLMOE_PREFILL_TOK_H: u64 = 14_723_299;
/// Rendimiento de referencia calibrado en `Tesla T4` (`OLMoE-1B`, `tg128`, `iter-57b`).
pub const GPU_T4_OLMOE_DECODE_TOK_H: u64 = 708_733;

/// Especificación efectiva de hardware de un nodo (`ADR-023`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NodeHardware {
    /// Clase base de memoria/cómputo.
    pub class: HardwareClass,
    /// Modificador `TEE_TierA` (`+20 %` por hardware escaso verificado, `S-10`).
    pub tee_tier_a: bool,
}

impl NodeHardware {
    /// Constructor `const`.
    #[must_use]
    pub const fn new(class: HardwareClass, tee_tier_a: bool) -> Self {
        Self { class, tee_tier_a }
    }

    /// `mRH/h` efectivo tras aplicar el modificador `TEE_TierA` (`× 1_200 / 1_000`).
    #[must_use]
    pub const fn rh_per_hour_mille(self) -> u32 {
        let base = self.class.rh_per_hour_mille();
        if self.tee_tier_a {
            base * TEE_TIER_A_MULT_MILLE / 1_000
        } else {
            base
        }
    }
}

/// Tarifa base `ADR-023`: `14_400 mCU/RH` (`14,4 CU/RH`, calibrada a `iter-27 T6`).
pub const BASE_MCU_PER_RH: u64 = 14_400;
/// Tasa de auditoría (`SUPUESTOS.md S-18`): `3 %` (`30‰`).
pub const FEE_AUDIT_MILLE: u32 = 30;
/// Fondo de redundancia/espejo (`SUPUESTOS.md S-31`): `2 %` (`20‰`).
pub const FEE_MIRROR_MILLE: u32 = 20;
/// Tasa total retenida antes de repartir al clúster (`5 %` = `50‰`).
pub const TOTAL_FEE_MILLE: u32 = FEE_AUDIT_MILLE + FEE_MIRROR_MILLE;
/// Bonus por defecto para el coordinador en clúster multi-worker (`+15 %` en `N = 8`).
pub const COORD_BONUS_MILLE: u32 = 150;
/// Doble techo duro del bonus del coordinador (`≤ 25 %` peso y `≤ 25 %` del pool neto).
pub const COORD_BONUS_CAP_MILLE: u32 = 250;
/// Multiplicador por hardware `TEE_TierA` (`+20 %`, `SUPUESTOS.md S-10`).
pub const TEE_TIER_A_MULT_MILLE: u32 = 1_200;

/// Bonus escalado del coordinador (Opción A, 100 % entero, sin floats):
/// `min(COORD_BONUS_CAP_MILLE, 150 * isqrt(worker_count * 1_000_000 / 8) / 1_000)`.
///
/// - `worker_count < 2`: `0` (single-node o par no reciben bonus de orquestación).
/// - `N = 2` → `75‰`, `N = 4` → `106‰`, `N = 8` → `150‰`, `N = 16` → `212‰`,
///   `N >= 23` → tope duro `250‰`.
#[must_use]
pub fn scaled_coord_bonus_mille(worker_count: usize) -> u32 {
    if worker_count < 2 {
        return 0;
    }
    let scaled = u128::try_from(worker_count)
        .unwrap_or(u128::MAX)
        .saturating_mul(1_000_000)
        / 8;
    let root = scaled.isqrt();
    let raw = u128::from(COORD_BONUS_MILLE).saturating_mul(root) / 1_000;
    u32::try_from(raw)
        .unwrap_or(COORD_BONUS_CAP_MILLE)
        .min(COORD_BONUS_CAP_MILLE)
}

/// Miembro participante de un clúster para reparto `ADR-023`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClusterMember {
    /// Identificador del nodo.
    pub node_id: u64,
    /// Hardware efectivo aportado.
    pub hw: NodeHardware,
    /// Rol ejercido en la sesión.
    pub rol: Rol,
}

/// Resultado contable exacto (sin inflación) de repartir `gross_milli` en un clúster.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClusterAllocation {
    /// Cargo bruto al usuario (`mCU`).
    pub gross_milli: u64,
    /// Tasa de seguridad retenida (`τ_audit + τ_arranque`, `5 %`, `mCU`).
    pub fee_milli: u64,
    /// Pool neto distribuible (`gross_milli - fee_milli`, `mCU`).
    pub net_pool_milli: u64,
    /// Pares `(node_id, share_milli)` en el mismo orden que los miembros recibidos.
    pub shares: Vec<(u64, u64)>,
    /// Porción extra asignada al coordinador por orquestación (`0` si `N < 2` workers).
    pub coord_bonus_milli: u64,
    /// Polvo residual de truncamiento entero (`0 <= dust <= N`, destinado a `τ_arranque`).
    pub dust_milli: u64,
}

/// Crédito bruto `ADR-023` en `mCU` derivado de tokens verificados (anti-gaming).
///
/// Nunca usa reloj de pared auto-reportado: `RH = T / ρ_ref(modelo, rol, hw)`.
/// Devuelve `0` si `rho_ref_tok_h == 0` y satura a `u64::MAX` sin panic.
/// Versión *fail-closed* de [`cu_emitido_rh_milli`]: rechaza `rho_ref_tok_h == 0`.
///
/// # Errors
/// Devuelve `Err` si `rho_ref_tok_h == 0`.
pub fn try_cu_emitido_rh_milli(
    tokens_verificados: u64,
    rho_ref_tok_h: u64,
    hw: NodeHardware,
    rol: Rol,
) -> Result<u64, &'static str> {
    if rho_ref_tok_h == 0 {
        return Err("rho_ref_tok_h no puede ser 0");
    }
    Ok(cu_emitido_rh_milli(
        tokens_verificados,
        rho_ref_tok_h,
        hw,
        rol,
    ))
}

#[must_use]
pub fn cu_emitido_rh_milli(
    tokens_verificados: u64,
    rho_ref_tok_h: u64,
    hw: NodeHardware,
    rol: Rol,
) -> u64 {
    if rho_ref_tok_h == 0 {
        return 0;
    }
    let num = u128::from(tokens_verificados)
        .saturating_mul(u128::from(BASE_MCU_PER_RH))
        .saturating_mul(u128::from(hw.rh_per_hour_mille()))
        .saturating_mul(u128::from(rol.adr023_per_mille()));
    let den = u128::from(rho_ref_tok_h).saturating_mul(1_000_000);
    u64::try_from(num / den).unwrap_or(u64::MAX)
}

/// Consumo bruto `ADR-023` en `mCU` por fases de prefill y decode sobre `cluster_eff_rh_mille`.
///
/// Fail-closed: si una fase tiene `tokens > 0` y su `rho_ref` es `0`, devuelve
/// `Err` en lugar de conceder inferencia gratuita.
///
/// # Errors
/// Devuelve `String` si alguna fase activa (`tokens > 0`) tiene `rho_ref == 0`.
pub fn cu_consumido_rh_milli(
    tokens_prefill: u64,
    rho_pp_tok_h: u64,
    tokens_decode: u64,
    rho_tg_tok_h: u64,
    cluster_eff_rh_mille: u64,
) -> Result<u64, String> {
    let phase = |tokens: u64, rho: u64, label: &str| -> Result<u64, String> {
        if tokens == 0 {
            return Ok(0);
        }
        if rho == 0 {
            return Err(format!("rho_ref_{label} debe ser > 0 cuando tokens > 0"));
        }
        let num = u128::from(tokens)
            .saturating_mul(u128::from(BASE_MCU_PER_RH))
            .saturating_mul(u128::from(cluster_eff_rh_mille));
        let den = u128::from(rho).saturating_mul(1_000);
        Ok(u64::try_from(num / den).unwrap_or(u64::MAX))
    };
    let pp = phase(tokens_prefill, rho_pp_tok_h, "prefill")?;
    let tg = phase(tokens_decode, rho_tg_tok_h, "decode")?;
    Ok(pp.saturating_add(tg))
}

/// Distribuye `gross_milli` entre los miembros de un clúster bajo `ADR-023`.
///
/// Garantías enteras (cero inflación):
/// - Rechaza `node_id` duplicados (un mismo nodo físico no puede fingir ser
///   `>= 2` workers para cobrar bonus ni múltiples participaciones).
/// - `fee_milli = floor(gross_milli × TOTAL_FEE_MILLE / 1_000)`
/// - `net_pool_milli = gross_milli - fee_milli`
/// - Bonus de coordinador solo si hay exactamente 1 `Rol::Coordinator` y `>= 2` workers
///   distintos, acotado a `min(bonus_mille, COORD_BONUS_CAP_MILLE)` y a `25 %` del `net_pool_milli`.
/// - `Σ shares + dust_milli + fee_milli == gross_milli`.
///
/// # Errors
/// Devuelve `String` si hay algún `node_id` duplicado en `members`.
pub fn distribuir_cluster_cu(
    gross_milli: u64,
    members: &[ClusterMember],
    bonus_mille: u32,
) -> Result<ClusterAllocation, String> {
    let mut seen_ids = std::collections::BTreeSet::new();
    for m in members {
        if !seen_ids.insert(m.node_id) {
            return Err(format!(
                "node_id duplicado en distribución de clúster: {}",
                m.node_id
            ));
        }
    }
    let fee_milli =
        u64::try_from(u128::from(gross_milli) * u128::from(TOTAL_FEE_MILLE) / 1_000).unwrap_or(0);
    let net_pool_milli = gross_milli.saturating_sub(fee_milli);
    let coord_count = members.iter().filter(|m| m.rol == Rol::Coordinator).count();
    let worker_count = members.len().saturating_sub(coord_count);
    let eligible_bonus = if coord_count == 1 && worker_count >= 2 {
        bonus_mille.min(COORD_BONUS_CAP_MILLE)
    } else {
        0
    };

    let mut base_weights = Vec::with_capacity(members.len());
    let mut eff_weights = Vec::with_capacity(members.len());
    let mut w_sum: u128 = 0;
    for m in members {
        // ADR-023 Ejemplo 6 permite que un nodo mayor actúe como Coordinator
        // (el bonus adicional queda doblemente acotado al 25% de `net_pool_milli`).
        let base_w = u128::from(m.hw.rh_per_hour_mille())
            .saturating_mul(u128::from(m.rol.adr023_per_mille()))
            / 1_000;
        let eff_w = if m.rol == Rol::Coordinator && eligible_bonus > 0 {
            base_w.saturating_mul(u128::from(1_000_u32.saturating_add(eligible_bonus))) / 1_000
        } else {
            base_w
        };
        base_weights.push(base_w);
        eff_weights.push(eff_w);
        w_sum = w_sum.saturating_add(eff_w);
    }

    if w_sum == 0 {
        return Ok(ClusterAllocation {
            gross_milli,
            fee_milli,
            net_pool_milli,
            shares: members.iter().map(|m| (m.node_id, 0)).collect(),
            coord_bonus_milli: 0,
            dust_milli: net_pool_milli,
        });
    }

    let net_u128 = u128::from(net_pool_milli);
    let max_bonus_milli =
        u64::try_from(net_u128 * u128::from(COORD_BONUS_CAP_MILLE) / 1_000).unwrap_or(u64::MAX);
    let mut shares = Vec::with_capacity(members.len());
    let mut distributed = 0_u64;
    let mut coord_bonus_milli = 0_u64;
    for (idx, m) in members.iter().enumerate() {
        let raw_share = u64::try_from(net_u128 * eff_weights[idx] / w_sum).unwrap_or(u64::MAX);
        let share = if m.rol == Rol::Coordinator && eligible_bonus > 0 {
            let base_share = u64::try_from(net_u128 * base_weights[idx] / w_sum).unwrap_or(0);
            let bonus = raw_share.saturating_sub(base_share).min(max_bonus_milli);
            coord_bonus_milli = bonus;
            base_share.saturating_add(bonus)
        } else {
            raw_share
        };
        distributed = distributed.saturating_add(share);
        shares.push((m.node_id, share));
    }
    let dust_milli = net_pool_milli.saturating_sub(distributed);
    Ok(ClusterAllocation {
        gross_milli,
        fee_milli,
        net_pool_milli,
        shares,
        coord_bonus_milli,
        dust_milli,
    })
}

/// Conversión aporte → crédito (§8.1) en mCU (1 CU = 1000 mCU).
/// Truncamiento entero documentado: el ledger NUNCA redondea hacia arriba.
#[must_use]
pub fn cu_emitido_milli(tokens_verificados: u64, w_modelo: WeightsModel, w_rol: Rol) -> u64 {
    u64::try_from(
        u128::from(tokens_verificados)
            * u128::from(w_modelo.per_mille())
            * u128::from(w_rol.per_mille())
            / 1_000_000,
    )
    .unwrap_or(u64::MAX)
}

/// Consumo del cliente (§8.1): quema CU por token generado según el peso del
/// modelo. Misma aritmética entera.
#[must_use]
pub fn cu_consumido_milli(tokens_generados: u64, w_modelo: WeightsModel) -> u64 {
    u64::try_from(u128::from(tokens_generados) * u128::from(w_modelo.per_mille()) / 1_000)
        .unwrap_or(u64::MAX)
}

/// Entrada del ledger de crédito — proto del mensaje `CREDIT_APPEND`.
///
/// Tabla 5 de la spec: `Guardianes` → ledger, firmada por quórum, por ronda
/// verificada o por consumo. Encadenada (`prev_hash` `BLAKE3-128`, igual
/// convención que los receipts §5.3) y firmada Ed25519 por el guardián
/// emisor; la entrada solo se aplica con quórum (la verificación de quórum
/// vive en moev-consensus, el ledger aquí).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreditEntry {
    /// Id de sesión firmado en el PLAN (u128 como el receipt §5.3).
    pub session_id: u128,
    /// Nodo que aporta o consume.
    pub node_id: u64,
    /// Tokens VERIFICADOS que respaldan la entrada (aporte) o generados
    /// (consumo). Nunca declarados: provienen del ledger de receipts.
    pub tokens: u64,
    /// Clase del modelo de la sesión.
    pub w_modelo: WeightsModel,
    /// Rol del aporte (para `Aporte`); `None` = consumo del cliente.
    pub rol: Option<Rol>,
    /// Delta en mCU (aporte > 0; consumo se registra como negativo vía
    /// `es_consumo`).
    pub cu_milli: u64,
    /// BLAKE3-128 del hash de la entrada anterior del ledger de crédito.
    pub prev_hash: [u8; 16],
    /// Firma Ed25519 del guardián emisor sobre todos los campos.
    pub sig: [u8; 64],
}

impl CreditEntry {
    fn to_sign_bytes(&self, es_consumo: bool) -> Vec<u8> {
        let mut b = Vec::with_capacity(96);
        b.extend_from_slice(&self.session_id.to_le_bytes());
        b.extend_from_slice(&self.node_id.to_le_bytes());
        b.extend_from_slice(&self.tokens.to_le_bytes());
        b.extend_from_slice(&self.w_modelo.per_mille().to_le_bytes());
        b.push(self.rol.map_or(0xFF, |r| match r {
            Rol::Decode => 0,
            Rol::Prefill => 1,
            Rol::Frio => 2,
            Rol::Auditoria => 3,
            Rol::Coordinator => 4,
        }));
        b.push(u8::from(es_consumo));
        b.extend_from_slice(&self.cu_milli.to_le_bytes());
        b.extend_from_slice(&self.prev_hash);
        b
    }

    /// Hash BLAKE3-128 de la entrada (para encadenar).
    #[must_use]
    pub fn hash128(&self, es_consumo: bool) -> [u8; 16] {
        let mut h = Hasher::new();
        h.update(&self.to_sign_bytes(es_consumo));
        let d = h.finalize();
        let mut out = [0_u8; 16];
        out.copy_from_slice(&d.as_bytes()[..16]);
        out
    }

    /// Crea y firma una entrada de APORTE con la clave del guardián.
    ///
    /// La conversión satura a `u64::MAX` (no puede desbordar), por eso no
    /// devuelve `Result`.
    #[must_use]
    pub fn nuevo_aporte(
        session_id: u128,
        node_id: u64,
        tokens_verificados: u64,
        w_modelo: WeightsModel,
        rol: Rol,
        prev_hash: [u8; 16],
        key: &ed25519_dalek::SigningKey,
    ) -> Self {
        let cu = cu_emitido_milli(tokens_verificados, w_modelo, rol);
        let e = Self {
            session_id,
            node_id,
            tokens: tokens_verificados,
            w_modelo,
            rol: Some(rol),
            cu_milli: cu,
            prev_hash,
            sig: [0_u8; 64],
        };
        Self::firmar(e, false, key)
    }

    /// Crea y firma una entrada de CONSUMO del cliente.
    ///
    /// # Panics
    ///
    /// Si la firma no puede aplicarse (no ocurre con `u64` razonables: el
    /// consumo se satura a `u64::MAX` antes de firmar).
    #[must_use]
    pub fn nuevo_consumo(
        session_id: u128,
        node_id: u64,
        tokens_generados: u64,
        w_modelo: WeightsModel,
        prev_hash: [u8; 16],
        key: &ed25519_dalek::SigningKey,
    ) -> Self {
        let cu = cu_consumido_milli(tokens_generados, w_modelo);
        let e = Self {
            session_id,
            node_id,
            tokens: tokens_generados,
            w_modelo,
            rol: None,
            cu_milli: cu,
            prev_hash,
            sig: [0_u8; 64],
        };
        Self::firmar(e, true, key)
    }

    fn firmar(mut e: Self, es_consumo: bool, key: &ed25519_dalek::SigningKey) -> Self {
        e.sig = key.sign(&e.to_sign_bytes(es_consumo)).to_bytes();
        e
    }

    /// Verifica firma + coherencia del delta con la conversión (§8.1: la
    /// entrada NO puede declarar un CU distinto del que resulta de los
    /// tokens verificados que referencia).
    ///
    /// # Errors
    /// Devuelve `String` con la razón exacta si la entrada es inválida.
    pub fn verificar(
        &self,
        es_consumo: bool,
        vk: &ed25519_dalek::VerifyingKey,
    ) -> Result<(), String> {
        let cu_esperado = if es_consumo {
            cu_consumido_milli(self.tokens, self.w_modelo)
        } else {
            match self.rol {
                Some(r) => cu_emitido_milli(self.tokens, self.w_modelo, r),
                None => return Err("aporte sin rol".into()),
            }
        };
        if self.cu_milli != cu_esperado {
            return Err(format!(
                "delta {} != conversión {} (tokens={})",
                self.cu_milli, cu_esperado, self.tokens
            ));
        }
        vk.verify_strict(
            &self.to_sign_bytes(es_consumo),
            &ed25519_dalek::Signature::from_bytes(&self.sig),
        )
        .map_err(|_| "firma inválida".to_string())
    }
}

/// Señal del perfil (§8.3) con EWMA entera y vidas medias asimétricas:
/// `hl_up` (sube lento) y `hl_down` (baja rápido) en segundos. Valor en
/// per-mille (0..=1000).
#[derive(Debug, Clone, Copy)]
pub struct Ewma {
    /// Valor actual en per-mille.
    pub valor: u32,
    /// Vida media AL SUBIR (lenta) en segundos.
    pub hl_up: u64,
    /// Vida media AL BAJAR (rápida) en segundos.
    pub hl_down: u64,
}

impl Ewma {
    /// Nueva señal en `valor` inicial.
    #[must_use]
    pub const fn nueva(valor: u32, hl_up: u64, hl_down: u64) -> Self {
        Self {
            valor,
            hl_up,
            hl_down,
        }
    }

    /// Un paso de DECAY puro tras `dt_secs` sin evento: por cada vida media
    /// completa el valor cae a la mitad en `O(1)` (`>>`), más resto lineal
    /// de la siguiente mitad (`rem / (2 * hl)` en `u128`, determinista y sin
    /// bucles acotables por `DoS`).
    pub fn decaer(&mut self, dt_secs: u64, bajando: bool) {
        let hl = if bajando { self.hl_down } else { self.hl_up };
        if hl == 0 {
            if dt_secs > 0 {
                self.valor = 0;
            }
            return;
        }
        let shifts = (dt_secs / hl).min(32);
        if shifts == 32 {
            self.valor = 0;
            return;
        }
        self.valor >>= shifts;
        let restante = dt_secs % hl;
        if restante > 0 {
            // Resto lineal de la siguiente mitad: valor * (restante / (2 * hl)).
            let den = u128::from(hl) * 2;
            let caida =
                u32::try_from(u128::from(self.valor) * u128::from(restante) / den).unwrap_or(0);
            self.valor -= caida.min(self.valor);
        }
    }

    /// Evento medido (no auto-reportado): mezcla el sample (acotado a
    /// `0..=1_000`) con el decay del intervalo. `peso_evento` en per-mille
    /// (`0..=1_000`; `500` = `50 %`).
    pub fn evento(&mut self, sample: u32, dt_secs: u64, peso_evento: u32) {
        let sample = sample.min(1_000);
        let peso_evento = peso_evento.min(1_000);
        // El decay respeta la dirección de la señal (`hl_up` al subir, `hl_down` al bajar).
        self.decaer(dt_secs, sample < self.valor);
        // Mezcla conservadora hacia arriba (amortiguada); peso 0 no infla reputación.
        if sample > self.valor && peso_evento > 0 {
            let delta = u64::from(sample - self.valor);
            let avance =
                u32::try_from((delta * u64::from(peso_evento) / 1_000).max(1)).unwrap_or(u32::MAX);
            self.valor += avance.min(sample - self.valor);
        } else if sample < self.valor {
            self.valor = sample; // una medición mala cae al valor medido
        }
    }
}

/// Señales del perfil de un nodo (§8.3).
#[derive(Debug, Clone, Copy)]
pub struct Perfil {
    /// Latencia medida en rondas reales (half-life 1 h en la spec; aquí
    /// `hl_up`=4 h lenta, `hl_down`=1 h rápida).
    pub q_lat: Ewma,
    /// Disponibilidad (24 h según spec; asimetría 4× como `Q_lat`).
    pub q_avail: Ewma,
    /// Ancho de banda útil medido en transferencias KV reales (la spec no
    /// fija half-life: D-32 asume 6 h/1,5 h — calibración del operador).
    pub q_bw: Ewma,
    /// Comportamiento en auditoría (7 días según spec).
    pub q_audit: Ewma,
}

impl Perfil {
    /// Score `S` en per-mille: 0,35·`Q_lat` + 0,25·`Q_avail` + 0,2·`Q_bw`
    /// + 0,2·`Q_audit` (pesos ×10⁻² en per-mille: 350/250/200/200).
    #[must_use]
    pub fn score(&self) -> u32 {
        let s = 350 * u64::from(self.q_lat.valor)
            + 250 * u64::from(self.q_avail.valor)
            + 200 * u64::from(self.q_bw.valor)
            + 200 * u64::from(self.q_audit.valor);
        u32::try_from(s / 1000).unwrap_or(0)
    }
}

/// Umbrales de entrada por rol (§8.3: comité S>0,6 y requisitos del plan;
/// prefill/almacenamiento "umbrales menores" — D-32 fija 0,4/0,3).
#[derive(Debug, Clone, Copy)]
pub struct Umbrales {
    /// Comité/decode: S mínimo en per-mille (spec: 600).
    pub decode: u32,
    /// Prefill (D-32: 400).
    pub prefill: u32,
    /// Almacenamiento frío (D-32: 300).
    pub frio: u32,
}

impl Default for Umbrales {
    fn default() -> Self {
        Self {
            decode: 600,
            prefill: 400,
            frio: 300,
        }
    }
}

/// Selección determinista por semilla del cliente (§8.3 + §6.2).
///
/// Entre los nodos ELEGIBLES (`S` ≥ umbral del rol), ordena por
/// blake3(semilla || `node_id`) y devuelve los `k` primeros — auditable y
/// anti-captura: la riqueza no compra ruta, el perfil medido habilita.
#[must_use]
pub fn seleccionar_por_rol(
    nodos: &[(u64, &Perfil)],
    rol: Rol,
    umbrales: &Umbrales,
    k: usize,
    semilla_cliente: &[u8],
) -> Vec<u64> {
    let umbral = match rol {
        Rol::Decode | Rol::Auditoria | Rol::Coordinator => umbrales.decode,
        Rol::Prefill => umbrales.prefill,
        Rol::Frio => umbrales.frio,
    };
    let mut seen = std::collections::BTreeSet::new();
    let mut elegibles: Vec<(u64, [u8; 32])> = nodos
        .iter()
        .filter(|(id, p)| p.score() >= umbral && seen.insert(*id))
        .map(|(id, _)| {
            let mut h = Hasher::new();
            h.update(semilla_cliente);
            h.update(&id.to_le_bytes());
            (*id, h.finalize().into())
        })
        .collect();
    elegibles.sort_by_key(|a| a.1);
    elegibles.into_iter().take(k).map(|(id, _)| id).collect()
}

/// Acumulador fraccional en micro-CU (`1 mCU = 1_000 µCU`, `iter-63`).
///
/// Impide que contribuyentes pequeños con tareas cortas (p. ej. `0,4 mCU/tarea`)
/// pierdan el 100 % de sus ingresos por truncamiento entero `dust_milli`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SubMcuAccumulator {
    remainders_ucu: std::collections::BTreeMap<u64, u64>,
}

impl SubMcuAccumulator {
    /// Crea un acumulador vacío.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            remainders_ucu: std::collections::BTreeMap::new(),
        }
    }

    /// Añade `amount_ucu` al nodo y devuelve los `mCU` enteros ya liquidables.
    pub fn credit_ucu(&mut self, node_id: u64, amount_ucu: u64) -> u64 {
        let entry = self.remainders_ucu.entry(node_id).or_insert(0);
        let total = entry.saturating_add(amount_ucu);
        let payable_mcu = total / 1_000;
        *entry = total % 1_000;
        payable_mcu
    }

    /// Resto pendiente en `µCU` (`0..1_000`) para un nodo.
    #[must_use]
    pub fn pending_ucu(&self, node_id: u64) -> u64 {
        self.remainders_ucu.get(&node_id).copied().unwrap_or(0)
    }
}

/// Política de cuota altruista financiada por el fondo de seguridad (`iter-63`).
///
/// Permite que personas **sin GPU ni hardware propio** reciban inferencia útil
/// acotada diariamente desde la fracción solidaria de `τ_total` (`5 %`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AltruisticQuotaPolicy {
    /// Fracción del bruto total destinada a cuota altruista en per-mille (def. `20‰` = `2 %`).
    pub gross_share_mille: u32,
    /// Máximo de `mCU` asignables por usuario sin hardware y día.
    pub daily_cap_per_user_mcu: u64,
}

impl Default for AltruisticQuotaPolicy {
    fn default() -> Self {
        Self {
            gross_share_mille: 20,
            daily_cap_per_user_mcu: 1_200,
        }
    }
}

impl AltruisticQuotaPolicy {
    /// Fondo solidario por hora en `mCU` a partir del bruto horario del clúster.
    #[must_use]
    pub fn pool_mcu_from_gross(&self, gross_mcu: u64) -> u64 {
        let share = self.gross_share_mille.min(TOTAL_FEE_MILLE);
        u64::try_from(u128::from(gross_mcu) * u128::from(share) / 1_000).unwrap_or(u64::MAX)
    }

    /// Cuota diaria efectiva por usuario dado el fondo y número de usuarios.
    #[must_use]
    pub fn daily_user_quota_mcu(&self, daily_pool_mcu: u64, active_users: u64) -> u64 {
        if active_users == 0 {
            return 0;
        }
        (daily_pool_mcu / active_users).min(self.daily_cap_per_user_mcu)
    }
}

/// Modo de contribución voluntaria de un nodo (`ADR-026`, `iter-74`).
///
/// Sustituye a la «Regla del 1%» (`iter-33`, `DEPRECATED`): no hay porcentaje
/// fijo ni un tope justificado por la física. El consentimiento es binario y
/// la cantidad es una decisión separada del usuario.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContributionMode {
    /// Por defecto: solo se dona cuando el dispositivo está ocioso (sin
    /// usuario activo y enchufado). No consume porcentaje de uso activo.
    IdleOnly,
    /// Opt-in explícito: autoriza además hasta `max_percent` (`0..=100`) de
    /// uso activo.
    OptInActive {
        /// Porcentaje máximo de uso activo autorizado (`0..=100`).
        max_percent: u8,
    },
}

/// Política de contribución voluntaria (`ADR-026`, `iter-74`).
///
/// * `consent == false` ⇒ no se dona nada y el usuario puede salir en
///   cualquier momento sin perder el CU ya acumulado (no hay *clawback*).
/// * `consent == true` + [`ContributionMode::IdleOnly`] (default al
///   consentir) ⇒ solo se dona en ociosidad; el uso activo no se toca.
/// * [`ContributionMode::OptInActive`] ⇒ el usuario elige `0..=100`; no hay
///   tope impuesto por el proyecto.
/// * El crédito (`CU`) se calcula sobre el trabajo **realmente donado**
///   (`cu_emitido_rh_milli`), sea cual sea el porcentaje elegido.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContributionPolicy {
    /// Consentimiento explícito y revocable (`RGPD` arts. 6–7, `ePrivacy` 5.3).
    pub consent: bool,
    /// Modo de donación (ocioso por defecto; opt-in para uso activo).
    pub mode: ContributionMode,
}

impl Default for ContributionPolicy {
    fn default() -> Self {
        Self {
            consent: false,
            mode: ContributionMode::IdleOnly,
        }
    }
}

impl ContributionPolicy {
    /// Consentimiento explícito con el default honesto: solo en ociosidad.
    #[must_use]
    pub const fn consented_idle_only() -> Self {
        Self {
            consent: true,
            mode: ContributionMode::IdleOnly,
        }
    }

    /// Opt-in explícito para donar también en uso activo hasta `max_percent`.
    /// Devuelve `None` si `max_percent > 100`.
    #[must_use]
    pub const fn opt_in_active(max_percent: u8) -> Option<Self> {
        if max_percent <= 100 {
            Some(Self {
                consent: true,
                mode: ContributionMode::OptInActive { max_percent },
            })
        } else {
            None
        }
    }

    /// Porcentaje máximo de uso activo autorizado (`0` sin consentimiento o
    /// en modo solo-ocioso).
    #[must_use]
    pub const fn active_cap_percent(self) -> u8 {
        if self.consent {
            match self.mode {
                ContributionMode::IdleOnly => 0,
                ContributionMode::OptInActive { max_percent } => max_percent,
            }
        } else {
            0
        }
    }

    /// `true` si el nodo puede donar en el estado actual (`idle` = ocioso y
    /// enchufado). Sin consentimiento nunca dona; con solo-ocioso solo dona
    /// en ociosidad; con opt-in ≥ 1 también en uso activo.
    #[must_use]
    pub const fn may_contribute(self, idle: bool) -> bool {
        self.consent && (idle || self.active_cap_percent() > 0)
    }

    /// Salida inmediata: revoca el consentimiento y conserva el modo elegido.
    /// El CU ya acumulado no se toca.
    #[must_use]
    pub const fn revoke(self) -> Self {
        Self {
            consent: false,
            mode: self.mode,
        }
    }

    /// Crédito a acreditar por trabajo REALMENTE donado (`mCU`, `ADR-023`).
    ///
    /// `0` sin consentimiento o sin tokens verificados; en otro caso delega
    /// en [`cu_emitido_rh_milli`] (nunca usa reloj de pared).
    #[must_use]
    pub fn credit_for_donated_work(
        self,
        tokens_verificados: u64,
        rho_ref_tok_h: u64,
        hw: NodeHardware,
        rol: Rol,
    ) -> u64 {
        if !self.consent || tokens_verificados == 0 {
            return 0;
        }
        cu_emitido_rh_milli(tokens_verificados, rho_ref_tok_h, hw, rol)
    }
}

/// Recompensa por auditoría (`ADR-027`, `iter-76`).
///
/// Fracción del valor `CU` del trabajo auditado que recibe **cada auditor**
/// por un veredicto `Valid` (`10 %` = `100‰`). Se paga con el fondo de
/// auditoría ya retenido (`FEE_AUDIT_MILLE = 30‰` en
/// [`distribuir_cluster_cu`]), nunca con emisión nueva: la verificación es
/// barata y no puede acuñar CU.
pub const AUDIT_REWARD_MILLE: u32 = 100;

/// Recompensa por verificación de correctness (`AUCC1`, `iter-79`).
///
/// Mismo `10 %` del CU auditado por verificador `Valid`, con el mismo fondo y
/// tope duro. No se emite CU nuevo; el pago se registra como `AUPC1`
/// (`kind = 13`) con deduplicación separada de `AUPA1`.
pub const CORRECTNESS_REWARD_MILLE: u32 = 100;

/// Resultado de repartir la recompensa de auditoría de una verificación.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuditPayout {
    /// Total pagado a los auditores (`mCU`); nunca mayor que el fondo disponible.
    pub total_milli: u64,
    /// Parte por auditor (`mCU`); el polvo de truncamiento queda en el fondo.
    pub per_auditor_milli: u64,
    /// `true` si la recompensa deseada superaba el fondo y se aplicó el tope.
    pub capped: bool,
}

fn cu_auditoria_con_tasa(cu_auditado_milli: u64, reward_mille: u32) -> u64 {
    u64::try_from(u128::from(cu_auditado_milli) * u128::from(reward_mille) / 1_000)
        .unwrap_or(u64::MAX)
}

/// Recompensa deseada por auditor para un trabajo auditado de
/// `cu_auditado_milli` (truncamiento entero hacia abajo, nunca a favor del nodo).
#[must_use]
pub fn cu_auditoria_milli(cu_auditado_milli: u64) -> u64 {
    cu_auditoria_con_tasa(cu_auditado_milli, AUDIT_REWARD_MILLE)
}

/// Recompensa deseada por verificador de correctness (`AUCC1`, `iter-79`).
#[must_use]
pub fn cu_auditoria_correctness_milli(cu_auditado_milli: u64) -> u64 {
    cu_auditoria_con_tasa(cu_auditado_milli, CORRECTNESS_REWARD_MILLE)
}

fn recompensa_con_tasa(
    cu_auditado_milli: u64,
    auditores: u64,
    fee_disponible_milli: u64,
    reward_mille: u32,
) -> AuditPayout {
    let per_auditor_deseado = cu_auditoria_con_tasa(cu_auditado_milli, reward_mille);
    let deseado = per_auditor_deseado.saturating_mul(auditores);
    let total = deseado.min(fee_disponible_milli);
    let per_auditor_milli = total.checked_div(auditores).unwrap_or(0);
    AuditPayout {
        total_milli: per_auditor_milli.saturating_mul(auditores),
        per_auditor_milli,
        capped: total < deseado,
    }
}

/// Reparte la recompensa de auditoría (`cu_auditado_milli`, `auditores`) con
/// tope duro en el fondo de auditoría disponible (`fee_disponible_milli`).
///
/// Conservación exacta: `total_milli <= fee_disponible_milli` y
/// `total_milli == per_auditor_milli * auditores` (el polvo y el exceso
/// quedan en el fondo).
#[must_use]
pub fn recompensa_auditoria_milli(
    cu_auditado_milli: u64,
    auditores: u64,
    fee_disponible_milli: u64,
) -> AuditPayout {
    recompensa_con_tasa(
        cu_auditado_milli,
        auditores,
        fee_disponible_milli,
        AUDIT_REWARD_MILLE,
    )
}

/// Reparte la recompensa de correctness (`AUCC1`, `iter-79`) con la misma
/// conservación exacta y tope duro en el fondo disponible.
#[must_use]
pub fn recompensa_auditoria_correctness_milli(
    cu_auditado_milli: u64,
    verificadores: u64,
    fee_disponible_milli: u64,
) -> AuditPayout {
    recompensa_con_tasa(
        cu_auditado_milli,
        verificadores,
        fee_disponible_milli,
        CORRECTNESS_REWARD_MILLE,
    )
}

/// Retención de auditoría de una liquidación de clúster (`mCU`):
/// `floor(gross_milli × FEE_AUDIT_MILLE / 1_000)`.
#[must_use]
pub fn fee_auditoria_milli(gross_milli: u64) -> u64 {
    u64::try_from(u128::from(gross_milli) * u128::from(FEE_AUDIT_MILLE) / 1_000).unwrap_or(u64::MAX)
}

/// Resultado de liquidar un certificado `AUDC1` sobre el fondo de auditoría.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuditSettlement {
    /// Pago calculado (`0` si el fondo está vacío o el certificado ya se pagó).
    pub payout: AuditPayout,
    /// `true` si esta llamada aplicó el pago y marcó el certificado/receipt.
    pub applied: bool,
    /// `true` si el `certificate_id` ya estaba liquidado (replay).
    pub duplicate: bool,
    /// `true` si el receipt ya tenía recompensa (otro certificado del mismo receipt).
    pub already_paid_receipt: bool,
}

/// Libro de doble entrada del fondo de auditoría (`ADR-027` addendum `iter-77`).
///
/// Invariantes (ver [`Self::conserves`]):
///
/// - `gross_settled = net_pool_settled + mirror_fee_milli + audit_fund_retained`
/// - `audit_fund_retained = audit_fund_remaining + paid_total + paid_correctness_milli`
/// - `paid_total = Σ auditor_balances_milli`
/// - `paid_correctness_milli = Σ correctness_balances_milli`
///
/// El fondo no es emisión nueva: es la parte `FEE_AUDIT_MILLE` (`3 %`) ya
/// retenida de cada liquidación de clúster. El pago se trunca al disponible:
/// el exceso no crea deuda exigible ni garantía.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuditFundLedger {
    /// Σ bruto liquidado en clúster (`mCU`).
    pub gross_settled_milli: u64,
    /// Σ pool neto repartido a los nodos del clúster (`mCU`).
    pub net_pool_settled_milli: u64,
    /// Σ fee espejo/arranque (`FEE_MIRROR_MILLE`, `mCU`).
    pub mirror_fee_milli: u64,
    /// Fondo de auditoría constituido (`FEE_AUDIT_MILLE` del bruto, `mCU`).
    pub audit_fund_retained_milli: u64,
    /// Fondo de auditoría disponible tras pagos (`mCU`).
    pub audit_fund_remaining_milli: u64,
    /// Total pagado a auditores de integridad (`mCU`).
    pub paid_total_milli: u64,
    /// Saldo acumulado por `auditor_node_id` (`mCU`).
    pub auditor_balances_milli: std::collections::BTreeMap<u64, u64>,
    /// Total pagado a verificadores de correctness (`mCU`, `iter-79`).
    pub paid_correctness_milli: u64,
    /// Saldo acumulado por verificador de correctness (`mCU`, `iter-79`).
    pub correctness_balances_milli: std::collections::BTreeMap<u64, u64>,
    settled_certificates: std::collections::BTreeSet<[u8; 32]>,
    paid_receipts: std::collections::BTreeSet<[u8; 32]>,
    settled_correctness_certificates: std::collections::BTreeSet<[u8; 32]>,
    paid_correctness_receipts: std::collections::BTreeSet<[u8; 32]>,
}

impl AuditFundLedger {
    /// Acredita una liquidación de clúster ya verificada (`CLCR1`): separa la
    /// parte de auditoría (`fee_auditoria_milli(gross)`) del resto del fee
    /// (`mirror_fee_milli`). Devuelve lo abonado al fondo de auditoría.
    ///
    /// # Errors
    /// Si `gross_milli != fee_milli + net_pool_milli`.
    pub fn credit_settlement(
        &mut self,
        gross_milli: u64,
        fee_milli: u64,
        net_pool_milli: u64,
    ) -> Result<u64, &'static str> {
        if gross_milli != fee_milli.saturating_add(net_pool_milli) {
            return Err("liquidación de clúster incoherente: gross != fee + net_pool");
        }
        let audit_part = fee_auditoria_milli(gross_milli).min(fee_milli);
        let mirror_part = fee_milli - audit_part;
        self.gross_settled_milli = self.gross_settled_milli.saturating_add(gross_milli);
        self.net_pool_settled_milli = self.net_pool_settled_milli.saturating_add(net_pool_milli);
        self.mirror_fee_milli = self.mirror_fee_milli.saturating_add(mirror_part);
        self.audit_fund_retained_milli = self.audit_fund_retained_milli.saturating_add(audit_part);
        self.audit_fund_remaining_milli =
            self.audit_fund_remaining_milli.saturating_add(audit_part);
        Ok(audit_part)
    }

    /// Liquida la recompensa de un `AUDC1` una sola vez por `certificate_id` y
    /// una sola vez por `receipt_hash`. El pago se trunca al fondo disponible
    /// (`payout.capped == true`): el exceso queda como 0 y no crea deuda.
    pub fn settle_certificate(
        &mut self,
        certificate_id: [u8; 32],
        receipt_hash: [u8; 32],
        cu_auditado_milli: u64,
        auditor_ids: &[u64],
    ) -> AuditSettlement {
        let zero = AuditPayout {
            total_milli: 0,
            per_auditor_milli: 0,
            capped: false,
        };
        let empty = AuditSettlement {
            payout: zero,
            applied: false,
            duplicate: false,
            already_paid_receipt: false,
        };
        if auditor_ids.is_empty() || auditor_ids.len() > MAX_PAYOUT_AUDITORS {
            return empty;
        }
        let Ok(auditores) = u64::try_from(auditor_ids.len()) else {
            return empty;
        };
        let mut sorted = auditor_ids.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        if sorted.len() != auditor_ids.len() {
            return empty;
        }
        if self.settled_certificates.contains(&certificate_id) {
            return AuditSettlement {
                payout: zero,
                applied: false,
                duplicate: true,
                already_paid_receipt: false,
            };
        }
        if self.paid_receipts.contains(&receipt_hash) {
            return AuditSettlement {
                payout: zero,
                applied: false,
                duplicate: false,
                already_paid_receipt: true,
            };
        }
        let payout = recompensa_auditoria_milli(
            cu_auditado_milli,
            auditores,
            self.audit_fund_remaining_milli,
        );
        self.settled_certificates.insert(certificate_id);
        self.paid_receipts.insert(receipt_hash);
        self.audit_fund_remaining_milli = self
            .audit_fund_remaining_milli
            .saturating_sub(payout.total_milli);
        self.paid_total_milli = self.paid_total_milli.saturating_add(payout.total_milli);
        for &nid in &sorted {
            let bal = self.auditor_balances_milli.entry(nid).or_insert(0);
            *bal = bal.saturating_add(payout.per_auditor_milli);
        }
        AuditSettlement {
            payout,
            applied: true,
            duplicate: false,
            already_paid_receipt: false,
        }
    }

    /// Liquida la recompensa de un `AUCC1` (`iter-79`) una sola vez por
    /// `certificate_id` y una sola vez por `receipt_hash` en el conjunto de
    /// correctness; el fondo disponible es el mismo que el de integridad y el
    /// pago se trunca al disponible (sin deuda).
    pub fn settle_correctness_certificate(
        &mut self,
        certificate_id: [u8; 32],
        receipt_hash: [u8; 32],
        cu_auditado_milli: u64,
        verifier_ids: &[u64],
    ) -> AuditSettlement {
        let zero = AuditPayout {
            total_milli: 0,
            per_auditor_milli: 0,
            capped: false,
        };
        let empty = AuditSettlement {
            payout: zero,
            applied: false,
            duplicate: false,
            already_paid_receipt: false,
        };
        if verifier_ids.is_empty() || verifier_ids.len() > MAX_PAYOUT_AUDITORS {
            return empty;
        }
        let Ok(verificadores) = u64::try_from(verifier_ids.len()) else {
            return empty;
        };
        let mut sorted = verifier_ids.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        if sorted.len() != verifier_ids.len() {
            return empty;
        }
        if self
            .settled_correctness_certificates
            .contains(&certificate_id)
        {
            return AuditSettlement {
                payout: zero,
                applied: false,
                duplicate: true,
                already_paid_receipt: false,
            };
        }
        if self.paid_correctness_receipts.contains(&receipt_hash) {
            return AuditSettlement {
                payout: zero,
                applied: false,
                duplicate: false,
                already_paid_receipt: true,
            };
        }
        let payout = recompensa_auditoria_correctness_milli(
            cu_auditado_milli,
            verificadores,
            self.audit_fund_remaining_milli,
        );
        self.settled_correctness_certificates.insert(certificate_id);
        self.paid_correctness_receipts.insert(receipt_hash);
        self.audit_fund_remaining_milli = self
            .audit_fund_remaining_milli
            .saturating_sub(payout.total_milli);
        self.paid_correctness_milli = self
            .paid_correctness_milli
            .saturating_add(payout.total_milli);
        for &nid in &sorted {
            let bal = self.correctness_balances_milli.entry(nid).or_insert(0);
            *bal = bal.saturating_add(payout.per_auditor_milli);
        }
        AuditSettlement {
            payout,
            applied: true,
            duplicate: false,
            already_paid_receipt: false,
        }
    }

    /// Saldo acumulado de un verificador de correctness (`mCU`).
    #[must_use]
    pub fn auditor_correctness_balance(&self, node_id: u64) -> u64 {
        self.correctness_balances_milli
            .get(&node_id)
            .copied()
            .unwrap_or(0)
    }

    /// Saldo acumulado de un auditor (`mCU`).
    #[must_use]
    pub fn auditor_balance(&self, node_id: u64) -> u64 {
        self.auditor_balances_milli
            .get(&node_id)
            .copied()
            .unwrap_or(0)
    }

    /// Comprueba los tres cuadres de doble entrada del libro.
    #[must_use]
    pub fn conserves(&self) -> bool {
        let emitido = self
            .net_pool_settled_milli
            .saturating_add(self.mirror_fee_milli)
            .saturating_add(self.audit_fund_retained_milli);
        let fondo = self
            .audit_fund_remaining_milli
            .saturating_add(self.paid_total_milli)
            .saturating_add(self.paid_correctness_milli);
        let saldos = self
            .auditor_balances_milli
            .values()
            .copied()
            .fold(0_u64, u64::saturating_add);
        let saldos_correctness = self
            .correctness_balances_milli
            .values()
            .copied()
            .fold(0_u64, u64::saturating_add);
        self.gross_settled_milli == emitido
            && self.audit_fund_retained_milli == fondo
            && self.paid_total_milli == saldos
            && self.paid_correctness_milli == saldos_correctness
    }
}

/// Lote de ganancias pendientes de un trabajador (`iter-85`, OIM
/// `arXiv:2611.01865`): el pago queda en la ventana de confirmación de 24 h y
/// sirve como colateral (`E`) antes de poder retirarse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EarningLot {
    pub amount_milli: u64,
    pub ts_secs: u64,
}

/// Resultado de un slash sobre ganancias pendientes (`EarningsCollateralLedger`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CollateralSlash {
    pub slashed_milli: u64,
    pub auditor_reward_milli: u64,
    pub whistleblower_reward_milli: u64,
    pub burned_milli: u64,
}

/// Libro de ganancias pendientes como colateral («earnings as collateral»,
/// `iter-85`, `MUT-E1`; OIM arXiv:2611.01865 §5).
///
/// Un trabajador sin capital acumula pagos en `lots`; mientras están dentro de
/// la ventana `T_FRAUDE_SECS` son colateral embargable (`pending_milli`). Al
/// cumplir la ventana pasan a `withdrawable` y dejan de ser colateral. Un
/// fraude confirmado slashea una fracción de lo pendiente y reparte el importe
/// entre auditor, delator opcional y quema, conservando el total:
/// `accrued_total = pending + withdrawable + bounties + burned_total`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct EarningsCollateralLedger {
    lots: BTreeMap<u64, VecDeque<EarningLot>>,
    withdrawable: BTreeMap<u64, u64>,
    bounties: BTreeMap<u64, u64>,
    withdrawn: BTreeMap<u64, u64>,
    accrued_total_milli: u64,
    burned_total_milli: u64,
    slashed_total_milli: u64,
    withdrawn_total_milli: u64,
}

impl EarningsCollateralLedger {
    /// acredita un pago pendiente (`amount_milli`) en `ts_secs`. Los lotes
    /// con el mismo timestamp se fusionan para acotar memoria.
    pub fn accrue(&mut self, node_id: u64, amount_milli: u64, ts_secs: u64) {
        if amount_milli == 0 {
            return;
        }
        let lots = self.lots.entry(node_id).or_default();
        if let Some(last) = lots.back_mut() {
            if last.ts_secs == ts_secs {
                last.amount_milli = last.amount_milli.saturating_add(amount_milli);
            } else {
                lots.push_back(EarningLot {
                    amount_milli,
                    ts_secs,
                });
            }
        } else {
            lots.push_back(EarningLot {
                amount_milli,
                ts_secs,
            });
        }
        self.accrued_total_milli = self.accrued_total_milli.saturating_add(amount_milli);
    }

    /// Colateral pendiente (embargable) del nodo: suma de sus lotes.
    #[must_use]
    pub fn pending_milli(&self, node_id: u64) -> u64 {
        self.lots.get(&node_id).map_or(0, |lots| {
            lots.iter()
                .fold(0_u64, |acc, lot| acc.saturating_add(lot.amount_milli))
        })
    }

    /// Ganancias ya fuera de la ventana y disponibles para retirar.
    #[must_use]
    pub fn withdrawable_milli(&self, node_id: u64) -> u64 {
        self.withdrawable.get(&node_id).copied().unwrap_or(0)
    }

    /// Bounties acumulados por un auditor o delator (`mCU`).
    #[must_use]
    pub fn bounty_milli(&self, node_id: u64) -> u64 {
        self.bounties.get(&node_id).copied().unwrap_or(0)
    }

    /// Total ya retirado por el nodo (`COLW1`, `mCU`).
    #[must_use]
    pub fn withdrawn_milli(&self, node_id: u64) -> u64 {
        self.withdrawn.get(&node_id).copied().unwrap_or(0)
    }

    /// Valida sin mutar el libro que el nodo pueda retirar `earnings_milli`
    /// de saldo retirable y `bounty_milli` de bounties (`MUT-E9`).
    ///
    /// # Errors
    /// [`AuditError::BadRecord`] si el importe total es 0 o
    /// [`AuditError::InsufficientBond`] si falta saldo disponible.
    pub fn quote_withdrawal(
        &self,
        node_id: u64,
        earnings_milli: u64,
        bounty_milli: u64,
    ) -> Result<u64, AuditError> {
        let total = earnings_milli
            .checked_add(bounty_milli)
            .ok_or(AuditError::BadRecord("COLW1 overflow en importe"))?;
        if total == 0 {
            return Err(AuditError::BadRecord("COLW1 importe debe ser > 0"));
        }
        let avail_earnings = self.withdrawable_milli(node_id);
        if earnings_milli > avail_earnings {
            return Err(AuditError::InsufficientBond {
                have_milli: avail_earnings,
                needed_milli: earnings_milli,
            });
        }
        let avail_bounty = self.bounty_milli(node_id);
        if bounty_milli > avail_bounty {
            return Err(AuditError::InsufficientBond {
                have_milli: avail_bounty,
                needed_milli: bounty_milli,
            });
        }
        Ok(total)
    }

    /// Aplica un retiro firmado `COLW1` (madurando primero los lotes vencidos
    /// a `rec.ts_secs` para replay determinista al reiniciar).
    ///
    /// # Errors
    /// [`AuditError::BadRecord`] o [`AuditError::InsufficientBond`].
    pub fn apply_recorded_withdrawal(
        &mut self,
        rec: &CollateralWithdrawalRecord,
    ) -> Result<u64, AuditError> {
        rec.validate_fields()?;
        if rec.earnings_milli > 0 {
            let _ = self.release_matured(rec.node_id, rec.ts_secs);
        }
        let total = self.quote_withdrawal(rec.node_id, rec.earnings_milli, rec.bounty_milli)?;
        if rec.earnings_milli > 0 {
            let entry = self.withdrawable.entry(rec.node_id).or_insert(0);
            *entry = entry.saturating_sub(rec.earnings_milli);
        }
        if rec.bounty_milli > 0 {
            let entry = self.bounties.entry(rec.node_id).or_insert(0);
            *entry = entry.saturating_sub(rec.bounty_milli);
        }
        let wd = self.withdrawn.entry(rec.node_id).or_insert(0);
        *wd = wd.saturating_add(total);
        self.withdrawn_total_milli = self.withdrawn_total_milli.saturating_add(total);
        Ok(total)
    }

    /// Mueve a `withdrawable` los lotes cuya ventana de confirmación
    /// (`T_FRAUDE_SECS`) venció **estrictamente** (`now > ts + T`). En el borde
    /// exacto aún se admite un desafío (`can_challenge` es inclusivo); liberar
    /// en la igualdad abría una carrera de 1 s entre retirada y desafío
    /// (`iter-87`, `MUT-E3b`). Devuelve lo liberado.
    pub fn release_matured(&mut self, node_id: u64, now_secs: u64) -> u64 {
        let mut released = 0_u64;
        if let Some(lots) = self.lots.get_mut(&node_id) {
            while let Some(front) = lots.front() {
                if front.ts_secs.saturating_add(T_FRAUDE_SECS) >= now_secs {
                    break;
                }
                if let Some(lot) = lots.pop_front() {
                    released = released.saturating_add(lot.amount_milli);
                }
            }
        }
        if released > 0 {
            let entry = self.withdrawable.entry(node_id).or_insert(0);
            *entry = entry.saturating_add(released);
        }
        released
    }

    /// Calcula sin mutar el libro el reparto de un slash de `fraction_mille`
    /// sobre las ganancias pendientes del nodo.
    ///
    /// # Errors
    /// [`AuditError::BadBountyPolicy`], [`AuditError::NotDisjoint`] o
    /// [`AuditError::InsufficientBond`] si no hay colateral pendiente.
    pub fn quote_slash(
        &self,
        node_id: u64,
        fraction_mille: u32,
        auditor_node_id: u64,
        challenger_node_id: Option<u64>,
        bounty: BountyPolicy,
    ) -> Result<CollateralSlash, AuditError> {
        if !bounty.conserves() {
            return Err(AuditError::BadBountyPolicy);
        }
        if auditor_node_id == node_id {
            return Err(AuditError::NotDisjoint(auditor_node_id));
        }
        if let Some(ch) = challenger_node_id {
            if ch == node_id || ch == auditor_node_id {
                return Err(AuditError::NotDisjoint(ch));
            }
        }
        let pending = self.pending_milli(node_id);
        if pending == 0 {
            return Err(AuditError::InsufficientBond {
                have_milli: 0,
                needed_milli: 1,
            });
        }
        let frac = fraction_mille.min(1_000);
        let slashed = u64::try_from(u128::from(pending) * u128::from(frac) / 1_000)
            .unwrap_or(pending)
            .min(pending);
        let share = |mille: u32| -> u64 {
            u64::try_from(u128::from(slashed) * u128::from(mille.min(1_000)) / 1_000)
                .unwrap_or(slashed)
                .min(slashed)
        };
        let auditor_reward = share(bounty.auditor_mille);
        let whistleblower_reward = if challenger_node_id.is_some() {
            share(bounty.whistleblower_mille)
        } else {
            0
        };
        let burned = slashed
            .saturating_sub(auditor_reward)
            .saturating_sub(whistleblower_reward);
        Ok(CollateralSlash {
            slashed_milli: slashed,
            auditor_reward_milli: auditor_reward,
            whistleblower_reward_milli: whistleblower_reward,
            burned_milli: burned,
        })
    }

    /// Slashea `fraction_mille` de las ganancias pendientes del nodo por
    /// fraude confirmado, empezando por los lotes más antiguos. `auditor` y
    /// `challenger` deben ser disjuntos del acusado. El importe se reparte con
    /// `BountyPolicy` y el polvo de redondeo va a quema; se conserva el total.
    ///
    /// # Errors
    /// [`AuditError::BadBountyPolicy`], [`AuditError::NotDisjoint`] o
    /// [`AuditError::InsufficientBond`] si no hay colateral pendiente.
    pub fn slash_fraud(
        &mut self,
        node_id: u64,
        fraction_mille: u32,
        auditor_node_id: u64,
        challenger_node_id: Option<u64>,
        bounty: BountyPolicy,
    ) -> Result<CollateralSlash, AuditError> {
        let quoted = self.quote_slash(
            node_id,
            fraction_mille,
            auditor_node_id,
            challenger_node_id,
            bounty,
        )?;
        self.apply_recorded_slash(&CollateralSlashRecord {
            challenge_id: [0_u8; 32],
            accused_node_id: node_id,
            auditor_node_id,
            challenger_node_id,
            fraction_mille: fraction_mille.min(1_000),
            slashed_milli: quoted.slashed_milli,
            auditor_reward_milli: quoted.auditor_reward_milli,
            whistleblower_reward_milli: quoted.whistleblower_reward_milli,
            burned_milli: quoted.burned_milli,
            ts_secs: 0,
            bounty,
        })?;
        Ok(quoted)
    }

    /// Aplica un slash ya calculado y persistido (`COLS1`), quitando
    /// exactamente `slashed_milli` de los lotes más antiguos. No recalcula la
    /// fracción: el replay debe reproducir el mismo importe que el original.
    ///
    /// # Errors
    /// [`AuditError::BadRecord`], [`AuditError::NotDisjoint`] o
    /// [`AuditError::InsufficientBond`] si el registro no cuadra o no hay
    /// pendiente suficiente para aplicar.
    pub fn apply_recorded_slash(
        &mut self,
        rec: &CollateralSlashRecord,
    ) -> Result<CollateralSlash, AuditError> {
        rec.validate()?;
        let pending = self.pending_milli(rec.accused_node_id);
        if pending < rec.slashed_milli {
            return Err(AuditError::InsufficientBond {
                have_milli: pending,
                needed_milli: rec.slashed_milli,
            });
        }
        let mut to_remove = rec.slashed_milli;
        if let Some(lots) = self.lots.get_mut(&rec.accused_node_id) {
            while to_remove > 0 {
                let Some(front) = lots.front_mut() else {
                    break;
                };
                let take = front.amount_milli.min(to_remove);
                front.amount_milli -= take;
                to_remove -= take;
                if front.amount_milli == 0 {
                    lots.pop_front();
                }
            }
        }
        self.slashed_total_milli = self.slashed_total_milli.saturating_add(rec.slashed_milli);
        self.burned_total_milli = self.burned_total_milli.saturating_add(rec.burned_milli);
        let aud = self.bounties.entry(rec.auditor_node_id).or_insert(0);
        *aud = aud.saturating_add(rec.auditor_reward_milli);
        if let Some(ch) = rec.challenger_node_id {
            let wb = self.bounties.entry(ch).or_insert(0);
            *wb = wb.saturating_add(rec.whistleblower_reward_milli);
        }
        Ok(CollateralSlash {
            slashed_milli: rec.slashed_milli,
            auditor_reward_milli: rec.auditor_reward_milli,
            whistleblower_reward_milli: rec.whistleblower_reward_milli,
            burned_milli: rec.burned_milli,
        })
    }

    /// Total acumulado en bounties (`mCU`).
    #[must_use]
    pub fn bounties_total_milli(&self) -> u64 {
        self.bounties
            .values()
            .copied()
            .fold(0_u64, u64::saturating_add)
    }

    /// Total pendiente en todos los nodos (`mCU`).
    #[must_use]
    pub fn pending_total_milli(&self) -> u64 {
        self.lots
            .values()
            .flat_map(|lots| lots.iter())
            .fold(0_u64, |acc, lot| acc.saturating_add(lot.amount_milli))
    }

    /// Total retirable en todos los nodos (`mCU`).
    #[must_use]
    pub fn withdrawable_total_milli(&self) -> u64 {
        self.withdrawable
            .values()
            .copied()
            .fold(0_u64, u64::saturating_add)
    }

    /// Cuadre de conservación: `accrued = pending + withdrawable + bounties + withdrawn + burned`.
    #[must_use]
    pub fn conserves(&self) -> bool {
        self.accrued_total_milli
            == self
                .pending_total_milli()
                .saturating_add(self.withdrawable_total_milli())
                .saturating_add(self.bounties_total_milli())
                .saturating_add(self.withdrawn_total_milli)
                .saturating_add(self.burned_total_milli)
    }

    /// Total retirado histórico (`COLW1`, `mCU`).
    #[must_use]
    pub const fn withdrawn_total_milli(&self) -> u64 {
        self.withdrawn_total_milli
    }

    /// Total acumulado histórico (`mCU`).
    #[must_use]
    pub const fn accrued_total_milli(&self) -> u64 {
        self.accrued_total_milli
    }

    /// Total slasheado histórico (`mCU`).
    #[must_use]
    pub const fn slashed_total_milli(&self) -> u64 {
        self.slashed_total_milli
    }

    /// Total quemado histórico (`mCU`).
    #[must_use]
    pub const fn burned_total_milli(&self) -> u64 {
        self.burned_total_milli
    }
}

/// Cabecera mágica de los registros de liquidación de auditoría (`AUPA1`).
pub const AUDIT_PAYOUT_MAGIC: &[u8; 5] = b"AUPA1";
/// Cabecera mágica de los registros de slash de colateral (`COLS1`).
pub const COLLATERAL_SLASH_MAGIC: &[u8; 5] = b"COLS1";
/// Tamaño fijo de un registro `COLS1` (`5 + 32 + 8×2 + 1 + 8 + 4 + 8×4 + 8 + 2×3`).
pub const COLLATERAL_SLASH_BYTES: usize = 112;
/// Fracción de ganancias pendientes que se slashea por fraude confirmado.
pub const COLLATERAL_FRAUD_SLASH_MILLE: u32 = 1_000;

/// Registro canónico `COLS1` (`SessionLog kind = 14`, `KIND_COLLATERAL_SLASH`).
///
/// Deja evidencia reproducible de un slash de colateral de ganancias: qué
/// desafío lo motivó, quién auditó, quién delató (si hubo testigo), qué
/// fracción/importe se slasheó, el reparto exacto y la política usada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CollateralSlashRecord {
    pub challenge_id: [u8; 32],
    pub accused_node_id: u64,
    pub auditor_node_id: u64,
    pub challenger_node_id: Option<u64>,
    pub fraction_mille: u32,
    pub slashed_milli: u64,
    pub auditor_reward_milli: u64,
    pub whistleblower_reward_milli: u64,
    pub burned_milli: u64,
    pub ts_secs: u64,
    pub bounty: BountyPolicy,
}

impl CollateralSlashRecord {
    fn validate(&self) -> Result<(), AuditError> {
        if self.fraction_mille == 0 || self.fraction_mille > 1_000 {
            return Err(AuditError::BadRecord("COLS1 fraction_mille inválida"));
        }
        if self.slashed_milli == 0 {
            return Err(AuditError::BadRecord("COLS1 slashed_milli debe ser > 0"));
        }
        if !self.bounty.conserves() {
            return Err(AuditError::BadBountyPolicy);
        }
        if self.auditor_node_id == self.accused_node_id {
            return Err(AuditError::NotDisjoint(self.auditor_node_id));
        }
        if let Some(ch) = self.challenger_node_id {
            if ch == self.accused_node_id || ch == self.auditor_node_id {
                return Err(AuditError::NotDisjoint(ch));
            }
        }
        let share = |mille: u32| -> u64 {
            u64::try_from(u128::from(self.slashed_milli) * u128::from(mille) / 1_000)
                .unwrap_or(self.slashed_milli)
                .min(self.slashed_milli)
        };
        let expected_aud = share(self.bounty.auditor_mille);
        let expected_whis = if self.challenger_node_id.is_some() {
            share(self.bounty.whistleblower_mille)
        } else {
            0
        };
        let expected_burn = self
            .slashed_milli
            .saturating_sub(expected_aud)
            .saturating_sub(expected_whis);
        if self.auditor_reward_milli != expected_aud
            || self.whistleblower_reward_milli != expected_whis
            || self.burned_milli != expected_burn
        {
            return Err(AuditError::BadRecord("COLS1 reparto no cuadra"));
        }
        Ok(())
    }

    /// Serializa `COLS1` en 112 bytes canónicos little-endian.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(COLLATERAL_SLASH_BYTES);
        b.extend_from_slice(COLLATERAL_SLASH_MAGIC);
        b.extend_from_slice(&self.challenge_id);
        b.extend_from_slice(&self.accused_node_id.to_le_bytes());
        b.extend_from_slice(&self.auditor_node_id.to_le_bytes());
        b.push(u8::from(self.challenger_node_id.is_some()));
        b.extend_from_slice(&self.challenger_node_id.unwrap_or(0).to_le_bytes());
        b.extend_from_slice(&self.fraction_mille.to_le_bytes());
        b.extend_from_slice(&self.slashed_milli.to_le_bytes());
        b.extend_from_slice(&self.auditor_reward_milli.to_le_bytes());
        b.extend_from_slice(&self.whistleblower_reward_milli.to_le_bytes());
        b.extend_from_slice(&self.burned_milli.to_le_bytes());
        b.extend_from_slice(&self.ts_secs.to_le_bytes());
        let pol = |v: u32| u16::try_from(v.min(1_000)).unwrap_or(1_000);
        b.extend_from_slice(&pol(self.bounty.auditor_mille).to_le_bytes());
        b.extend_from_slice(&pol(self.bounty.whistleblower_mille).to_le_bytes());
        b.extend_from_slice(&pol(self.bounty.burned_mille).to_le_bytes());
        b
    }

    /// Decodifica `COLS1` de forma estricta (longitud, magia, bandera, política
    /// y cuadre exacto del reparto).
    ///
    /// # Errors
    /// [`AuditError::BadRecord`] o [`AuditError::BadBountyPolicy`].
    pub fn decode_strict(buf: &[u8]) -> Result<Self, AuditError> {
        if buf.len() != COLLATERAL_SLASH_BYTES {
            return Err(AuditError::BadRecord("COLS1 longitud inválida"));
        }
        if &buf[..5] != COLLATERAL_SLASH_MAGIC {
            return Err(AuditError::BadRecord("magia != COLS1"));
        }
        let u64_at = |off: usize| -> Result<u64, AuditError> {
            let arr: [u8; 8] = buf[off..off + 8]
                .try_into()
                .map_err(|_| AuditError::BadRecord("COLS1 truncado"))?;
            Ok(u64::from_le_bytes(arr))
        };
        let u32_at = |off: usize| -> Result<u32, AuditError> {
            let arr: [u8; 4] = buf[off..off + 4]
                .try_into()
                .map_err(|_| AuditError::BadRecord("COLS1 truncado"))?;
            Ok(u32::from_le_bytes(arr))
        };
        let u16_at = |off: usize| -> Result<u16, AuditError> {
            let arr: [u8; 2] = buf[off..off + 2]
                .try_into()
                .map_err(|_| AuditError::BadRecord("COLS1 truncado"))?;
            Ok(u16::from_le_bytes(arr))
        };
        let mut challenge_id = [0_u8; 32];
        challenge_id.copy_from_slice(&buf[5..37]);
        let has_challenger = buf[53];
        let challenger_node_id = match has_challenger {
            0 => None,
            1 => Some(u64_at(54)?),
            _ => return Err(AuditError::BadRecord("COLS1 bandera challenger inválida")),
        };
        let bounty = BountyPolicy {
            auditor_mille: u32::from(u16_at(106)?),
            whistleblower_mille: u32::from(u16_at(108)?),
            burned_mille: u32::from(u16_at(110)?),
        };
        let rec = Self {
            challenge_id,
            accused_node_id: u64_at(37)?,
            auditor_node_id: u64_at(45)?,
            challenger_node_id,
            fraction_mille: u32_at(62)?,
            slashed_milli: u64_at(66)?,
            auditor_reward_milli: u64_at(74)?,
            whistleblower_reward_milli: u64_at(82)?,
            burned_milli: u64_at(90)?,
            ts_secs: u64_at(98)?,
            bounty,
        };
        rec.validate()?;
        Ok(rec)
    }
}

/// Cabecera mágica del registro de retiro de colateral/bounties (`COLW1`, `kind = 17`).
pub const COLLATERAL_WITHDRAWAL_MAGIC: &[u8; 5] = b"COLW1";
/// Dominio de firma para retiros `COLW1`.
const WITHDRAWAL_DOMAIN: &[u8] = b"MOEV-COLW-V1";
/// Tamaño exacto de un registro `COLW1`: `5 + 32 + 8×4 + 32 + 64 = 165 B`.
pub const COLLATERAL_WITHDRAWAL_BYTES: usize = 5 + 32 + 8 + 8 + 8 + 8 + 32 + 64;

/// Registro canónico firmado `COLW1` (`SessionLog kind = 17`, `MUT-E9`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CollateralWithdrawalRecord {
    pub withdrawal_id: [u8; 32],
    pub node_id: u64,
    pub earnings_milli: u64,
    pub bounty_milli: u64,
    pub ts_secs: u64,
    pub node_pubkey: [u8; 32],
    pub sig: [u8; 64],
}

impl CollateralWithdrawalRecord {
    fn validate_fields(&self) -> Result<(), AuditError> {
        if self.node_id == 0 || self.node_id == SAMPLING_CHALLENGER_ID {
            return Err(AuditError::BadRecord("COLW1 node_id reservado"));
        }
        let total = self
            .earnings_milli
            .checked_add(self.bounty_milli)
            .ok_or(AuditError::BadRecord("COLW1 overflow en importe"))?;
        if total == 0 {
            return Err(AuditError::BadRecord("COLW1 importe debe ser > 0"));
        }
        Ok(())
    }

    /// Bytes canónicos firmados (`108 B`, dominio `MOEV-COLW-V1`).
    #[must_use]
    pub fn signing_bytes(
        withdrawal_id: [u8; 32],
        node_id: u64,
        earnings_milli: u64,
        bounty_milli: u64,
        ts_secs: u64,
        node_pubkey: [u8; 32],
    ) -> [u8; 108] {
        let mut msg = [0_u8; 12 + 32 + 8 + 8 + 8 + 8 + 32];
        msg[..12].copy_from_slice(WITHDRAWAL_DOMAIN);
        msg[12..44].copy_from_slice(&withdrawal_id);
        msg[44..52].copy_from_slice(&node_id.to_le_bytes());
        msg[52..60].copy_from_slice(&earnings_milli.to_le_bytes());
        msg[60..68].copy_from_slice(&bounty_milli.to_le_bytes());
        msg[68..76].copy_from_slice(&ts_secs.to_le_bytes());
        msg[76..108].copy_from_slice(&node_pubkey);
        msg
    }

    /// Firma un retiro `COLW1`.
    ///
    /// # Errors
    /// [`AuditError::BadRecord`] si `node_id` está reservado o el importe es inválido.
    pub fn sign(
        withdrawal_id: [u8; 32],
        node_id: u64,
        earnings_milli: u64,
        bounty_milli: u64,
        ts_secs: u64,
        key: &SigningKey,
    ) -> Result<Self, AuditError> {
        let node_pubkey = key.verifying_key().to_bytes();
        let rec = Self {
            withdrawal_id,
            node_id,
            earnings_milli,
            bounty_milli,
            ts_secs,
            node_pubkey,
            sig: [0_u8; 64],
        };
        rec.validate_fields()?;
        let msg = Self::signing_bytes(
            withdrawal_id,
            node_id,
            earnings_milli,
            bounty_milli,
            ts_secs,
            node_pubkey,
        );
        Ok(Self {
            sig: key.sign(&msg).to_bytes(),
            ..rec
        })
    }

    /// Verifica identidad, campos y firma Ed25519 estricta contra `expected_vk`.
    ///
    /// # Errors
    /// [`AuditError::BadRecord`] o [`AuditError::BadSignature`].
    pub fn verify_signature(&self, expected_vk: &VerifyingKey) -> Result<(), AuditError> {
        self.validate_fields()?;
        if expected_vk.to_bytes() != self.node_pubkey {
            return Err(AuditError::BadSignature);
        }
        let msg = Self::signing_bytes(
            self.withdrawal_id,
            self.node_id,
            self.earnings_milli,
            self.bounty_milli,
            self.ts_secs,
            self.node_pubkey,
        );
        let sig = Signature::from_bytes(&self.sig);
        expected_vk
            .verify_strict(&msg, &sig)
            .map_err(|_| AuditError::BadSignature)
    }

    /// Codifica en exactamente [`COLLATERAL_WITHDRAWAL_BYTES`] bytes (`165 B`).
    #[must_use]
    pub fn encode(&self) -> [u8; COLLATERAL_WITHDRAWAL_BYTES] {
        let mut out = [0_u8; COLLATERAL_WITHDRAWAL_BYTES];
        out[..5].copy_from_slice(COLLATERAL_WITHDRAWAL_MAGIC);
        out[5..37].copy_from_slice(&self.withdrawal_id);
        out[37..45].copy_from_slice(&self.node_id.to_le_bytes());
        out[45..53].copy_from_slice(&self.earnings_milli.to_le_bytes());
        out[53..61].copy_from_slice(&self.bounty_milli.to_le_bytes());
        out[61..69].copy_from_slice(&self.ts_secs.to_le_bytes());
        out[69..101].copy_from_slice(&self.node_pubkey);
        out[101..165].copy_from_slice(&self.sig);
        out
    }

    /// Decodifica estrictamente un `COLW1` verificando magia, longitud, campos
    /// y firma Ed25519 estricta.
    ///
    /// # Errors
    /// [`AuditError::BadRecord`] o [`AuditError::BadSignature`].
    pub fn decode_strict(buf: &[u8]) -> Result<Self, AuditError> {
        if buf.len() != COLLATERAL_WITHDRAWAL_BYTES {
            return Err(AuditError::BadRecord("COLW1 longitud != 165 B"));
        }
        if &buf[..5] != COLLATERAL_WITHDRAWAL_MAGIC {
            return Err(AuditError::BadRecord("magia != COLW1"));
        }
        let u64_at = |off: usize| -> Result<u64, AuditError> {
            let arr: [u8; 8] = buf[off..off + 8]
                .try_into()
                .map_err(|_| AuditError::BadRecord("COLW1 truncado"))?;
            Ok(u64::from_le_bytes(arr))
        };
        let mut withdrawal_id = [0_u8; 32];
        withdrawal_id.copy_from_slice(&buf[5..37]);
        let mut node_pubkey = [0_u8; 32];
        node_pubkey.copy_from_slice(&buf[69..101]);
        let mut sig = [0_u8; 64];
        sig.copy_from_slice(&buf[101..165]);
        let rec = Self {
            withdrawal_id,
            node_id: u64_at(37)?,
            earnings_milli: u64_at(45)?,
            bounty_milli: u64_at(53)?,
            ts_secs: u64_at(61)?,
            node_pubkey,
            sig,
        };
        let vk =
            VerifyingKey::from_bytes(&rec.node_pubkey).map_err(|_| AuditError::BadSignature)?;
        rec.verify_signature(&vk)?;
        Ok(rec)
    }
}
/// Cabecera mágica de los registros de liquidación de correctness (`AUPC1`).
pub const AUDIT_CORRECTNESS_PAYOUT_MAGIC: &[u8; 5] = b"AUPC1";
/// Tamaño de cabecera fija `AUPA1` (sin entradas): `5 + 32 + 32 + 8×3 + 1 + 2`.
const AUDIT_PAYOUT_HEADER_BYTES: usize = 96;
/// Tope de entradas de auditor por registro `AUPA1` (defensa de decodificación).
pub const MAX_PAYOUT_AUDITORS: usize = 64;

/// Registro canónico `AUPA1` (`SessionLog kind = 9`, `KIND_AUDIT_PAYOUT`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditPayoutRecord {
    /// `certificate_id` del `AUDC1` liquidado.
    pub certificate_id: [u8; 32],
    /// `receipt_hash` auditado (una recompensa por receipt).
    pub receipt_hash: [u8; 32],
    /// CU auditado del receipt (`mCU`).
    pub cu_auditado_milli: u64,
    /// Parte por auditor (`mCU`).
    pub per_auditor_milli: u64,
    /// Total pagado (`mCU`) = `per_auditor_milli × entradas`.
    pub total_milli: u64,
    /// `true` si la recompensa deseada superaba el fondo y se truncó.
    pub capped: bool,
    /// `(auditor_node_id, mCU)` pagados, ordenados por `node_id`.
    pub entries: Vec<(u64, u64)>,
}

fn le_u64(bytes: &[u8]) -> Result<u64, &'static str> {
    let arr: [u8; 8] = bytes.try_into().map_err(|_| "AUPA1 truncado")?;
    Ok(u64::from_le_bytes(arr))
}

impl AuditPayoutRecord {
    /// Construye el registro a partir del resultado de
    /// [`AuditFundLedger::settle_certificate`].
    #[must_use]
    pub fn from_settlement(
        certificate_id: [u8; 32],
        receipt_hash: [u8; 32],
        cu_auditado_milli: u64,
        payout: AuditPayout,
        auditor_ids: &[u64],
    ) -> Self {
        let mut sorted = auditor_ids.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        let entries = sorted
            .into_iter()
            .map(|id| (id, payout.per_auditor_milli))
            .collect();
        Self {
            certificate_id,
            receipt_hash,
            cu_auditado_milli,
            per_auditor_milli: payout.per_auditor_milli,
            total_milli: payout.total_milli,
            capped: payout.capped,
            entries,
        }
    }

    fn encode_with_magic(&self, magic: [u8; 5]) -> Result<Vec<u8>, &'static str> {
        if self.entries.is_empty() || self.entries.len() > MAX_PAYOUT_AUDITORS {
            return Err("número de auditores fuera de rango");
        }
        let count =
            u16::try_from(self.entries.len()).map_err(|_| "número de auditores fuera de rango")?;
        let mut out = Vec::with_capacity(AUDIT_PAYOUT_HEADER_BYTES + self.entries.len() * 16);
        out.extend_from_slice(&magic);
        out.extend_from_slice(&self.certificate_id);
        out.extend_from_slice(&self.receipt_hash);
        out.extend_from_slice(&self.cu_auditado_milli.to_le_bytes());
        out.extend_from_slice(&self.per_auditor_milli.to_le_bytes());
        out.extend_from_slice(&self.total_milli.to_le_bytes());
        out.push(u8::from(self.capped));
        out.extend_from_slice(&count.to_le_bytes());
        for (nid, amount) in &self.entries {
            out.extend_from_slice(&nid.to_le_bytes());
            out.extend_from_slice(&amount.to_le_bytes());
        }
        Ok(out)
    }

    /// Serializa `AUPA1` (pago de integridad) en binario canónico little-endian.
    ///
    /// # Errors
    /// Si el número de entradas está fuera de `1..=MAX_PAYOUT_AUDITORS`.
    pub fn encode(&self) -> Result<Vec<u8>, &'static str> {
        self.encode_with_magic(*AUDIT_PAYOUT_MAGIC)
    }

    /// Serializa `AUPC1` (pago de correctness, `kind = 13`) y valida el cuadre
    /// con [`CORRECTNESS_REWARD_MILLE`].
    ///
    /// # Errors
    /// Si el número de entradas está fuera de rango o el cuadre no cumple.
    pub fn encode_correctness(&self) -> Result<Vec<u8>, &'static str> {
        self.validate_with_rate(CORRECTNESS_REWARD_MILLE)?;
        self.encode_with_magic(*AUDIT_CORRECTNESS_PAYOUT_MAGIC)
    }

    /// Decodifica `AUPA1` de forma estricta: magia, longitud exacta, tope de
    /// auditores, orden estricto, importes y coherencia con la recompensa.
    ///
    /// # Errors
    /// Cualquier violación de formato o de cuadre.
    pub fn decode_strict(buf: &[u8]) -> Result<Self, &'static str> {
        Self::decode_with_magic(buf, *AUDIT_PAYOUT_MAGIC, AUDIT_REWARD_MILLE)
    }

    /// Decodifica `AUPC1` (pago de correctness, `kind = 13`) de forma estricta.
    ///
    /// # Errors
    /// Cualquier violación de formato o de cuadre con la tasa de correctness.
    pub fn decode_correctness_strict(buf: &[u8]) -> Result<Self, &'static str> {
        Self::decode_with_magic(
            buf,
            *AUDIT_CORRECTNESS_PAYOUT_MAGIC,
            CORRECTNESS_REWARD_MILLE,
        )
    }

    fn decode_with_magic(
        buf: &[u8],
        magic: [u8; 5],
        reward_mille: u32,
    ) -> Result<Self, &'static str> {
        if buf.len() < AUDIT_PAYOUT_HEADER_BYTES {
            return Err("pago de auditoría truncado");
        }
        if buf[..5] != magic {
            return Err("magia de pago de auditoría inválida");
        }
        let certificate_id: [u8; 32] = buf[5..37]
            .try_into()
            .map_err(|_| "pago de auditoría truncado")?;
        let receipt_hash: [u8; 32] = buf[37..69]
            .try_into()
            .map_err(|_| "pago de auditoría truncado")?;
        let cu_auditado_milli = le_u64(&buf[69..77])?;
        let per_auditor_milli = le_u64(&buf[77..85])?;
        let total_milli = le_u64(&buf[85..93])?;
        let capped = match buf[93] {
            0 => false,
            1 => true,
            _ => return Err("capped de pago de auditoría inválido"),
        };
        let count_bytes: [u8; 2] = buf[94..96]
            .try_into()
            .map_err(|_| "pago de auditoría truncado")?;
        let count = usize::from(u16::from_le_bytes(count_bytes));
        if count == 0 || count > MAX_PAYOUT_AUDITORS {
            return Err("número de auditores fuera de rango");
        }
        if buf.len() != AUDIT_PAYOUT_HEADER_BYTES + count * 16 {
            return Err("longitud de pago de auditoría inválida");
        }
        let mut entries = Vec::with_capacity(count);
        let mut prev: Option<u64> = None;
        for chunk in buf[AUDIT_PAYOUT_HEADER_BYTES..].as_chunks::<16>().0 {
            let nid = le_u64(&chunk[..8])?;
            let amount = le_u64(&chunk[8..16])?;
            if prev.is_some_and(|p| nid <= p) {
                return Err("auditores de pago no ordenados o duplicados");
            }
            if amount != per_auditor_milli {
                return Err("importe de pago != per_auditor_milli");
            }
            prev = Some(nid);
            entries.push((nid, amount));
        }
        let rec = Self {
            certificate_id,
            receipt_hash,
            cu_auditado_milli,
            per_auditor_milli,
            total_milli,
            capped,
            entries,
        };
        rec.validate_with_rate(reward_mille)?;
        Ok(rec)
    }

    fn validate(&self) -> Result<(), &'static str> {
        self.validate_with_rate(AUDIT_REWARD_MILLE)
    }

    fn validate_with_rate(&self, reward_mille: u32) -> Result<(), &'static str> {
        let n =
            u64::try_from(self.entries.len()).map_err(|_| "número de auditores fuera de rango")?;
        if self.entries.is_empty() || self.entries.len() > MAX_PAYOUT_AUDITORS {
            return Err("número de auditores fuera de rango");
        }
        if self.total_milli != self.per_auditor_milli.saturating_mul(n) {
            return Err("total de pago != per_auditor * auditores");
        }
        let sum = self
            .entries
            .iter()
            .try_fold(0_u64, |acc, (_, amount)| acc.checked_add(*amount))
            .ok_or("suma de pago desbordada")?;
        if sum != self.total_milli {
            return Err("suma de entradas de pago != total");
        }
        let deseado = cu_auditoria_con_tasa(self.cu_auditado_milli, reward_mille).saturating_mul(n);
        if self.total_milli > deseado {
            return Err("pago > recompensa deseada");
        }
        if self.capped != (self.total_milli < deseado) {
            return Err("capped de pago incoherente");
        }
        Ok(())
    }

    /// Reaplica el registro sobre un libro reconstruido en orden de ledger.
    /// Valida doble pago y que el fondo disponible cubra el total registrado.
    ///
    /// # Errors
    /// Si el registro es incoherente, repite certificado/receipt o el fondo no
    /// alcanza.
    pub fn apply_to(&self, ledger: &mut AuditFundLedger) -> Result<(), &'static str> {
        self.validate()?;
        if ledger.settled_certificates.contains(&self.certificate_id) {
            return Err("certificado AUPA1 duplicado");
        }
        if ledger.paid_receipts.contains(&self.receipt_hash) {
            return Err("receipt ya pagado en AUPA1");
        }
        if ledger.audit_fund_remaining_milli < self.total_milli {
            return Err("fondo de auditoría insuficiente en replay AUPA1");
        }
        ledger.settled_certificates.insert(self.certificate_id);
        ledger.paid_receipts.insert(self.receipt_hash);
        ledger.audit_fund_remaining_milli -= self.total_milli;
        ledger.paid_total_milli = ledger.paid_total_milli.saturating_add(self.total_milli);
        for (nid, amount) in &self.entries {
            let bal = ledger.auditor_balances_milli.entry(*nid).or_insert(0);
            *bal = bal.saturating_add(*amount);
        }
        Ok(())
    }

    /// Reaplica un `AUPC1` (pago de correctness) sobre un libro reconstruido.
    /// Valida doble pago en el conjunto de correctness y que el fondo cubra el
    /// total registrado.
    ///
    /// # Errors
    /// Si el registro es incoherente, repite certificado/receipt de correctness
    /// o el fondo no alcanza.
    pub fn apply_correctness_to(&self, ledger: &mut AuditFundLedger) -> Result<(), &'static str> {
        self.validate_with_rate(CORRECTNESS_REWARD_MILLE)?;
        if ledger
            .settled_correctness_certificates
            .contains(&self.certificate_id)
        {
            return Err("certificado AUPC1 duplicado");
        }
        if ledger
            .paid_correctness_receipts
            .contains(&self.receipt_hash)
        {
            return Err("receipt ya pagado en AUPC1");
        }
        if ledger.audit_fund_remaining_milli < self.total_milli {
            return Err("fondo de auditoría insuficiente en replay AUPC1");
        }
        ledger
            .settled_correctness_certificates
            .insert(self.certificate_id);
        ledger.paid_correctness_receipts.insert(self.receipt_hash);
        ledger.audit_fund_remaining_milli -= self.total_milli;
        ledger.paid_correctness_milli = ledger
            .paid_correctness_milli
            .saturating_add(self.total_milli);
        for (nid, amount) in &self.entries {
            let bal = ledger.correctness_balances_milli.entry(*nid).or_insert(0);
            *bal = bal.saturating_add(*amount);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEMILLA: &[u8] = b"semilla-cliente-test-iter16";

    #[test]
    fn cu_conversion_exacta_seccion_8_1() {
        // Ejemplo de la spec: 1.000 tokens con MoE-20B → 1,0 CU consumido.
        assert_eq!(cu_consumido_milli(1_000, WeightsModel::M20B), 1_000);
        // Emitido: 1.000 tokens decode 20B → 1,0 CU (se reparte ~0,1 CU/etapa).
        assert_eq!(
            cu_emitido_milli(1_000, WeightsModel::M20B, Rol::Decode),
            1_000
        );
        // 8B: w 0,4 → 0,4 CU; 230B: w 8,0 → 8 CU.
        assert_eq!(cu_consumido_milli(1_000, WeightsModel::M8B), 400);
        assert_eq!(cu_consumido_milli(1_000, WeightsModel::M230B), 8_000);
        // Roles: prefill 0,8, frío 0,3, auditoría 1,2.
        assert_eq!(
            cu_emitido_milli(1_000, WeightsModel::M20B, Rol::Prefill),
            800
        );
        assert_eq!(cu_emitido_milli(1_000, WeightsModel::M20B, Rol::Frio), 300);
        assert_eq!(
            cu_emitido_milli(1_000, WeightsModel::M20B, Rol::Auditoria),
            1_200
        );
        // Truncamiento entero hacia abajo (nunca a favor del nodo).
        assert_eq!(cu_consumido_milli(1, WeightsModel::M8B), 0);
        assert_eq!(cu_emitido_milli(1, WeightsModel::M8B, Rol::Frio), 0);
        assert_eq!(cu_emitido_milli(999, WeightsModel::M20B, Rol::Decode), 999);
    }

    #[test]
    fn credit_entry_firma_y_contra_inflado() {
        let key = ed25519_dalek::SigningKey::from_bytes(&[7_u8; 32]);
        let vk = key.verifying_key();
        let e = CreditEntry::nuevo_aporte(
            42,
            3,
            1_000,
            WeightsModel::M20B,
            Rol::Decode,
            [0_u8; 16],
            &key,
        );
        e.verificar(false, &vk).expect("entrada válida");
        // Contra-inflado (§8.2): declarar más CU que la conversión NO pasa.
        let mut inflada = e.clone();
        inflada.cu_milli += 1;
        assert!(
            inflada.verificar(false, &vk).is_err(),
            "delta alterado debe rechazarse"
        );
        // Firma alterada.
        let mut falsa = e.clone();
        falsa.sig[0] ^= 1;
        assert!(falsa.verificar(false, &vk).is_err());
        // Consumo del cliente.
        let c = CreditEntry::nuevo_consumo(42, 99, 500, WeightsModel::M20B, e.hash128(false), &key);
        assert_eq!(c.cu_milli, 500);
        c.verificar(true, &vk).expect("consumo válido");
    }

    #[test]
    fn ewma_sube_lento_baja_rapido() {
        let mut p = Ewma::nueva(200, 4 * 3_600, 3_600);
        // Evento excelente tras 1 h: sube POCO (hl_up lenta, mezcla 50 %).
        p.evento(1_000, 3_600, 500);
        let tras_subir = p.valor;
        assert!(tras_subir < 800, "sube lento: {tras_subir} < 800");
        // Sin eventos 1 h (dt igual): decae a la mitad aprox (hl_down).
        let v0 = p.valor;
        p.decaer(3_600, true);
        assert!(p.valor < v0, "decae con hl_down rápida");
        // Medición mala: cae AL VALOR medido inmediatamente.
        p.evento(100, 0, 500);
        assert_eq!(p.valor, 100, "baja rápido");
    }

    #[test]
    fn score_y_seleccion_determinista_anti_riqueza() {
        let mk = |lat, av, bw, au| Perfil {
            q_lat: Ewma::nueva(lat, 4 * 3_600, 3_600),
            q_avail: Ewma::nueva(av, 96 * 3_600, 24 * 3_600),
            q_bw: Ewma::nueva(bw, 6 * 3_600, 1_500 * 6),
            q_audit: Ewma::nueva(au, 28 * 24 * 3_600, 7 * 24 * 3_600),
        };
        // Nodo sano: S alto; nodo con ancho de banda y auditoría a 0: S bajo.
        let sano = mk(900, 900, 900, 900);
        let malo = mk(900, 900, 0, 0);
        let s_sano = sano.score();
        let s_malo = malo.score();
        assert!(s_sano >= 600, "sano elegible para comité: {s_sano}");
        assert!(
            s_malo < 600,
            "bw+auditoría a 0 excluyen del comité: {s_malo}"
        );
        assert_eq!(
            s_sano - s_malo,
            360,
            "0,2 × 900 × 2 señales = 360 per-mille exactos"
        );

        // Selección: solo elegibles, determinista con la semilla, k limitado.
        let p100 = mk(1_000, 1_000, 1_000, 1_000);
        let nodos: Vec<(u64, &Perfil)> = (1..=8_u64).map(|i| (i, &p100)).collect();
        let a = seleccionar_por_rol(&nodos, Rol::Decode, &Umbrales::default(), 3, SEMILLA);
        let b = seleccionar_por_rol(&nodos, Rol::Decode, &Umbrales::default(), 3, SEMILLA);
        assert_eq!(a.len(), 3);
        assert_eq!(a, b, "misma semilla → misma selección (auditable)");
        assert_ne!(
            a,
            seleccionar_por_rol(
                &nodos,
                Rol::Decode,
                &Umbrales::default(),
                3,
                b"otra-semilla"
            ),
            "semilla distinta → comité distinto"
        );
        // Nodo con S bajo NO entra aunque haya plazas.
        let mixto: Vec<(u64, &Perfil)> = vec![(1, &p100), (2, &malo), (3, &p100)];
        let sel = seleccionar_por_rol(&mixto, Rol::Decode, &Umbrales::default(), 3, SEMILLA);
        assert!(!sel.contains(&2), "el nodo excluido no entra: {sel:?}");
        assert_eq!(sel.len(), 2);
    }

    #[test]
    fn ewma_hl_cero_no_cuelga() {
        let mut p = Ewma::nueva(500, 0, 0);
        p.decaer(10, true);
        assert_eq!(p.valor, 0);
        let mut p2 = Ewma::nueva(500, 0, 0);
        p2.decaer(0, false);
        assert_eq!(p2.valor, 500);
    }

    #[test]
    fn test_resource_hour_prefill_breakeven() {
        let w8 = NodeHardware::new(HardwareClass::Worker8GB, false);
        assert_eq!(ResourceUnit::ResourceHour.as_str(), "resource-hour");
        // 1 h de prefill calibrado (iter-47: 72.000 tok/h) → 21.600 mCU brutos.
        let gross = cu_emitido_rh_milli(72_000, 72_000, w8, Rol::Prefill);
        assert_eq!(gross, 21_600);
        let alloc = distribuir_cluster_cu(
            gross,
            &[ClusterMember {
                node_id: 1,
                hw: w8,
                rol: Rol::Prefill,
            }],
            COORD_BONUS_MILLE,
        )
        .expect("distribución válida");
        assert_eq!(alloc.fee_milli, 1_080);
        assert_eq!(alloc.net_pool_milli, 20_520);
        assert_eq!(alloc.shares, vec![(1, 20_520)]);
        assert_eq!(alloc.coord_bonus_milli, 0);
        assert_eq!(alloc.dust_milli, 0);
    }

    #[test]
    fn test_resource_hour_decode_breakeven() {
        let w8 = NodeHardware::new(HardwareClass::Worker8GB, false);
        // 1 h de prefill (iter-47: 72.000 tok/h) vs 1 h de decode (22.608 tok/h):
        // ratio exacto 1:1 (vs 133,95× en iter-27 T6).
        let pp = cu_emitido_rh_milli(72_000, 72_000, w8, Rol::Prefill);
        let tg = cu_emitido_rh_milli(22_608, 22_608, w8, Rol::Decode);
        assert_eq!(pp, 21_600);
        assert_eq!(tg, 21_600);
        assert_eq!(
            pp, tg,
            "Prefill y Decode deben empatar 1:1 por resource-hour"
        );
        // Consumo de un usuario por 1 h de fase prefill vs 1 h de fase decode.
        let h_w8 = u64::from(w8.rh_per_hour_mille());
        let cons_pp = cu_consumido_rh_milli(72_000, 72_000, 0, 22_608, h_w8).expect("pp");
        let cons_tg = cu_consumido_rh_milli(0, 72_000, 22_608, 22_608, h_w8).expect("tg");
        assert_eq!(cons_pp, 21_600);
        assert_eq!(cons_tg, 21_600);
        // Precio por 1.000 tokens: Decode es 3,18× más caro (no más barato).
        let pp_1k = cu_consumido_rh_milli(1_000, 72_000, 0, 22_608, h_w8).expect("pp1k");
        let tg_1k = cu_consumido_rh_milli(0, 72_000, 1_000, 22_608, h_w8).expect("tg1k");
        assert_eq!(pp_1k, 300);
        assert_eq!(tg_1k, 955);
        assert!(tg_1k > pp_1k * 3);
    }

    #[test]
    fn test_cluster_cu_distribution_proportional() {
        let coord = NodeHardware::new(HardwareClass::Coordinator, false);
        let w8 = NodeHardware::new(HardwareClass::Worker8GB, false);
        let w8v4 = NodeHardware::new(HardwareClass::Worker8GBVram4, false);
        let w16v8 = NodeHardware::new(HardwareClass::Worker16GBVram8, false);

        // ADR-023 Ejemplo 3: 8×8 GB + 1 Coordinador (13,0 RH/h → 187,200 CU brutos).
        let mut members8 = vec![ClusterMember {
            node_id: 0,
            hw: coord,
            rol: Rol::Coordinator,
        }];
        for id in 1..=8_u64 {
            members8.push(ClusterMember {
                node_id: id,
                hw: w8,
                rol: Rol::Decode,
            });
        }
        let alloc8 = distribuir_cluster_cu(187_200, &members8, COORD_BONUS_MILLE).expect("alloc8");
        assert_eq!(alloc8.fee_milli, 9_360);
        assert_eq!(alloc8.net_pool_milli, 177_840);
        assert_eq!(alloc8.shares[0], (0, 15_552));
        for id in 1..=8_u64 {
            let idx = usize::try_from(id).expect("índice");
            assert_eq!(alloc8.shares[idx], (id, 20_285));
        }
        assert_eq!(alloc8.dust_milli, 8);
        assert_eq!(alloc8.coord_bonus_milli, 2_029);

        // ADR-023 Ejemplo 5 heterogéneo: Coord 1,0 + W8V4 2,0 + W16V8 3,0 = 6,0 RH.
        let hetero = [
            ClusterMember {
                node_id: 10,
                hw: coord,
                rol: Rol::Coordinator,
            },
            ClusterMember {
                node_id: 11,
                hw: w8v4,
                rol: Rol::Decode,
            },
            ClusterMember {
                node_id: 12,
                hw: w16v8,
                rol: Rol::Decode,
            },
        ];
        let alloc_h = distribuir_cluster_cu(86_400, &hetero, COORD_BONUS_MILLE).expect("hetero");
        assert_eq!(
            alloc_h.shares,
            vec![(10, 15_348), (11, 26_692), (12, 40_039)]
        );
        assert_eq!(alloc_h.dust_milli, 1);
    }

    #[test]
    fn test_cluster_cu_balance() {
        let coord = NodeHardware::new(HardwareClass::Coordinator, false);
        let w8 = NodeHardware::new(HardwareClass::Worker8GB, false);
        for n_workers in 1..=16_u64 {
            let mut members = vec![ClusterMember {
                node_id: 0,
                hw: coord,
                rol: Rol::Coordinator,
            }];
            for id in 1..=n_workers {
                members.push(ClusterMember {
                    node_id: id,
                    hw: w8,
                    rol: Rol::Decode,
                });
            }
            let total_rh = 1_000_u64 + n_workers * 1_500_u64;
            let gross = BASE_MCU_PER_RH * total_rh / 1_000;
            let alloc = distribuir_cluster_cu(gross, &members, COORD_BONUS_MILLE).expect("alloc");
            let sum_shares: u64 = alloc.shares.iter().map(|(_, s)| *s).sum();
            assert_eq!(
                sum_shares + alloc.dust_milli + alloc.fee_milli,
                gross,
                "ley de conservación exacta para N={n_workers}"
            );
            assert!(
                sum_shares <= gross * u64::from(1_000 - TOTAL_FEE_MILLE) / 1_000,
                "cero inflación para N={n_workers}"
            );
            assert!(
                alloc.dust_milli <= members.len() as u64,
                "dust acotado por N miembros para N={n_workers}"
            );
            if n_workers == 16 {
                // ADR-023 Ejemplo 4: 16×8 GB M230B.
                assert_eq!(gross, 360_000);
                assert_eq!(alloc.net_pool_milli, 342_000);
                assert_eq!(alloc.shares[0], (0, 15_638));
                assert_eq!(alloc.shares[1], (1, 20_397));
                assert_eq!(alloc.dust_milli, 10);
            }
        }
    }

    #[test]
    fn test_single_node_penalty_vs_cluster() {
        let coord = NodeHardware::new(HardwareClass::Coordinator, false);
        let w8 = NodeHardware::new(HardwareClass::Worker8GB, false);
        // Single-node: sin bonus de coordinación incluso si pide bonus absurdo.
        let solo_coord = distribuir_cluster_cu(
            14_400,
            &[ClusterMember {
                node_id: 1,
                hw: coord,
                rol: Rol::Coordinator,
            }],
            9_999,
        )
        .expect("solo");
        assert_eq!(solo_coord.coord_bonus_milli, 0);
        // 1 coord + 1 solo worker (< 2 workers): tampoco hay bonus multi-worker.
        let pair = distribuir_cluster_cu(
            36_000,
            &[
                ClusterMember {
                    node_id: 1,
                    hw: coord,
                    rol: Rol::Coordinator,
                },
                ClusterMember {
                    node_id: 2,
                    hw: w8,
                    rol: Rol::Decode,
                },
            ],
            COORD_BONUS_MILLE,
        )
        .expect("pair");
        assert_eq!(pair.coord_bonus_milli, 0);
        // Clúster real (>= 2 workers): bonus aplicado y acotado a 25 % si intentan inflarlo.
        let trio = [
            ClusterMember {
                node_id: 1,
                hw: coord,
                rol: Rol::Coordinator,
            },
            ClusterMember {
                node_id: 2,
                hw: w8,
                rol: Rol::Decode,
            },
            ClusterMember {
                node_id: 3,
                hw: w8,
                rol: Rol::Decode,
            },
        ];
        let normal = distribuir_cluster_cu(57_600, &trio, COORD_BONUS_MILLE).expect("normal");
        assert_eq!(normal.shares[0], (1, 15_163));
        assert!(normal.coord_bonus_milli > 0);
        let inflated = distribuir_cluster_cu(57_600, &trio, 50_000).expect("inflated");
        let capped = distribuir_cluster_cu(57_600, &trio, COORD_BONUS_CAP_MILLE).expect("capped");
        assert_eq!(inflated, capped, "bonus debe quedar acotado a 25 %");
        assert!(
            inflated.coord_bonus_milli <= inflated.net_pool_milli * 250 / 1_000,
            "techo duro sobre pool neto"
        );
    }

    #[test]
    fn test_resource_hour_zero_rho_and_overflow_safe() {
        let w8 = NodeHardware::new(HardwareClass::Worker8GB, false);
        assert_eq!(cu_emitido_rh_milli(10_000, 0, w8, Rol::Decode), 0);
        assert!(cu_consumido_rh_milli(10_000, 0, 0, 1_000, 1_500).is_err());
        assert!(cu_consumido_rh_milli(0, 1_000, 10_000, 0, 1_500).is_err());
        assert_eq!(cu_consumido_rh_milli(0, 0, 0, 0, 1_500), Ok(0));
        assert_eq!(
            cu_emitido_rh_milli(
                u64::MAX,
                1,
                NodeHardware::new(HardwareClass::Worker16GBVram8, true),
                Rol::Auditoria
            ),
            u64::MAX
        );
        // Sin miembros: todo va a dust, sin panic ni división por cero.
        let empty = distribuir_cluster_cu(1_000, &[], COORD_BONUS_MILLE).expect("empty");
        assert_eq!(empty.fee_milli, 50);
        assert_eq!(empty.dust_milli, 950);
        assert_eq!(empty.shares, Vec::<(u64, u64)>::new());
    }

    #[test]
    fn test_cluster_rechaza_node_id_duplicado_y_ewma_fc14() {
        let coord = NodeHardware::new(HardwareClass::Coordinator, false);
        let w8 = NodeHardware::new(HardwareClass::Worker8GB, false);
        let dup = [
            ClusterMember {
                node_id: 7,
                hw: coord,
                rol: Rol::Coordinator,
            },
            ClusterMember {
                node_id: 7,
                hw: w8,
                rol: Rol::Decode,
            },
            ClusterMember {
                node_id: 8,
                hw: w8,
                rol: Rol::Decode,
            },
        ];
        assert!(distribuir_cluster_cu(57_600, &dup, COORD_BONUS_MILLE).is_err());

        // FC-14: monotonicidad en dt = hl - 1 vs dt = hl y terminación O(1) en u64::MAX.
        let mut a = Ewma::nueva(1_000, 1_000, 1_000);
        a.decaer(999, true);
        let mut b = Ewma::nueva(1_000, 1_000, 1_000);
        b.decaer(1_000, true);
        assert_eq!(b.valor, 500);
        assert!(
            a.valor >= b.valor,
            "dt=hl-1 ({}) no debe caer bajo dt=hl ({})",
            a.valor,
            b.valor
        );
        assert!(
            a.valor <= 505,
            "aproximación lineal de la mitad: {}",
            a.valor
        );
        let mut c = Ewma::nueva(1_000, 1, 1);
        c.decaer(u64::MAX, true);
        assert_eq!(c.valor, 0);
        c.evento(50_000, 0, 50_000);
        assert!(c.valor <= 1_000);
    }

    #[test]
    fn test_cluster_extreme_tee_bonus_cap() {
        // ADR-023 Ejemplo 6: Coord TEE 3,6 RH + 2×Worker8GB 1,5 RH = 6,6 RH.
        let coord_tee = NodeHardware::new(HardwareClass::Worker16GBVram8, true);
        assert_eq!(coord_tee.rh_per_hour_mille(), 3_600);
        let w8 = NodeHardware::new(HardwareClass::Worker8GB, false);
        let alloc = distribuir_cluster_cu(
            95_040,
            &[
                ClusterMember {
                    node_id: 1,
                    hw: coord_tee,
                    rol: Rol::Coordinator,
                },
                ClusterMember {
                    node_id: 2,
                    hw: w8,
                    rol: Rol::Decode,
                },
                ClusterMember {
                    node_id: 3,
                    hw: w8,
                    rol: Rol::Decode,
                },
            ],
            COORD_BONUS_MILLE,
        )
        .expect("extreme");
        assert_eq!(alloc.net_pool_milli, 90_288);
        assert_eq!(alloc.shares, vec![(1, 52_351), (2, 18_968), (3, 18_968)]);
        assert_eq!(alloc.dust_milli, 1);
        assert!(alloc.coord_bonus_milli <= alloc.net_pool_milli * 250 / 1_000);
        assert_eq!(
            HardwareClass::parse("worker-16gb-vram8"),
            Some(HardwareClass::Worker16GBVram8)
        );
        assert_eq!(HardwareClass::parse("gpu-h100"), None);
    }

    #[test]
    fn gpu_t4_prefill_decode_parity_1_to_1_and_no_unmeasured_classes() {
        let t4 = NodeHardware::new(HardwareClass::GpuT4, false);
        assert_eq!(t4.rh_per_hour_mille(), 8_000);
        assert_eq!(HardwareClass::parse("gpu-t4"), Some(HardwareClass::GpuT4));
        assert_eq!(HardwareClass::GpuT4.as_str(), "gpu-t4");
        // ADR-024: L4/A100 reservadas hasta medir silicio real.
        assert_eq!(HardwareClass::parse("gpu-l4"), None);
        assert_eq!(HardwareClass::parse("gpu-a100"), None);

        let prefill = cu_emitido_rh_milli(
            GPU_T4_OLMOE_PREFILL_TOK_H,
            GPU_T4_OLMOE_PREFILL_TOK_H,
            t4,
            Rol::Prefill,
        );
        let decode = cu_emitido_rh_milli(
            GPU_T4_OLMOE_DECODE_TOK_H,
            GPU_T4_OLMOE_DECODE_TOK_H,
            t4,
            Rol::Decode,
        );
        assert_eq!(prefill, 115_200);
        assert_eq!(decode, 115_200);
        assert_eq!(prefill, decode);
    }

    #[test]
    fn gpu_t4_mixed_cluster_conservation_and_cpu_untouched() {
        let coord = NodeHardware::new(HardwareClass::Coordinator, false);
        let t4 = NodeHardware::new(HardwareClass::GpuT4, false);
        let w8 = NodeHardware::new(HardwareClass::Worker8GB, false);
        // Clúster mixto: Coord (1,0) + T4 (8,0) + Worker8GB (1,5) = 10,5 RH -> 151.200 mCU/h.
        let alloc = distribuir_cluster_cu(
            151_200,
            &[
                ClusterMember {
                    node_id: 0,
                    hw: coord,
                    rol: Rol::Coordinator,
                },
                ClusterMember {
                    node_id: 1,
                    hw: t4,
                    rol: Rol::Decode,
                },
                ClusterMember {
                    node_id: 2,
                    hw: w8,
                    rol: Rol::Prefill,
                },
            ],
            scaled_coord_bonus_mille(2),
        )
        .expect("mixed");
        let sum: u64 = alloc.shares.iter().map(|(_, s)| *s).sum();
        assert_eq!(alloc.gross_milli, alloc.net_pool_milli + alloc.fee_milli);
        assert_eq!(alloc.net_pool_milli, sum + alloc.dust_milli);
        // La GPU T4 (8,0 RH) debe recibir estrictamente más que el Worker8GB (1,5 RH).
        assert!(alloc.shares[1].1 > alloc.shares[2].1 * 5);
        // CPU-only ADR-023 intacto.
        assert_eq!(HardwareClass::Worker8GB.rh_per_hour_mille(), 1_500);
    }

    #[test]
    fn sub_mcu_accumulator_y_cuota_altruista() {
        let mut acc = SubMcuAccumulator::new();
        let mut paid = 0_u64;
        for _ in 0..500 {
            paid += acc.credit_ucu(7, 400);
        }
        assert_eq!(paid, 200);
        assert_eq!(acc.pending_ucu(7), 0);

        let pol = AltruisticQuotaPolicy::default();
        let pool_h = pol.pool_mcu_from_gross(1000 * 14_400);
        assert_eq!(pool_h, 288_000);
        assert_eq!(pol.daily_user_quota_mcu(pool_h * 24, 200), 1_200);
        assert_eq!(pol.daily_user_quota_mcu(pool_h * 24, 0), 0);
    }

    #[test]
    fn contribution_policy_ocioso_por_defecto_opt_in_y_salida() {
        let hw = NodeHardware::new(HardwareClass::Coordinator, false);

        // Default: sin consentimiento no se dona nada (ni en ociosidad).
        let d = ContributionPolicy::default();
        assert!(!d.consent);
        assert!(!d.may_contribute(true));
        assert_eq!(d.active_cap_percent(), 0);
        assert_eq!(d.credit_for_donated_work(1_000, 10_000, hw, Rol::Decode), 0);

        // Consentimiento + default honesto: solo ocioso, uso activo intacto.
        let idle = ContributionPolicy::consented_idle_only();
        assert!(idle.may_contribute(true));
        assert!(!idle.may_contribute(false));
        assert_eq!(idle.active_cap_percent(), 0);

        // Opt-in: el usuario elige 0..=100; no hay tope impuesto.
        let opt5 = ContributionPolicy::opt_in_active(5).expect("5 % válido");
        assert!(opt5.may_contribute(false));
        assert!(opt5.may_contribute(true));
        assert_eq!(opt5.active_cap_percent(), 5);
        assert_eq!(
            ContributionPolicy::opt_in_active(100)
                .expect("100 % válido")
                .active_cap_percent(),
            100
        );
        assert!(ContributionPolicy::opt_in_active(101).is_none());

        // Salida inmediata: revocar corta la donación; el CU ya devengado no
        // se recalcula aquí (no hay clawback).
        let revoked = opt5.revoke();
        assert!(!revoked.may_contribute(true));
        assert_eq!(revoked.active_cap_percent(), 0);
        assert_eq!(
            revoked.credit_for_donated_work(1_000, 10_000, hw, Rol::Decode),
            0
        );

        // El crédito es lineal sobre el trabajo REALMENTE donado.
        let expected = cu_emitido_rh_milli(1_000, 10_000, hw, Rol::Auditoria);
        assert!(expected > 0);
        assert_eq!(
            idle.credit_for_donated_work(1_000, 10_000, hw, Rol::Auditoria),
            expected
        );
        assert_eq!(idle.credit_for_donated_work(0, 10_000, hw, Rol::Decode), 0);
    }

    #[test]
    fn pago_auditoria_fraccion_del_cu_auditado_y_tope_en_fondo() {
        // 1.000 mCU auditados → 100 mCU por auditor (10 %), truncando a la baja.
        assert_eq!(cu_auditoria_milli(1_000), 100);
        assert_eq!(cu_auditoria_milli(999), 99);
        assert_eq!(cu_auditoria_milli(0), 0);
        assert_eq!(cu_auditoria_milli(u64::MAX), 1_844_674_407_370_955_161);

        // Escenario base: bruto 1.000.000 mCU → fondo de auditoría 30.000 mCU
        // (3 %); muestreo p0 = 20‰ → 20.000 mCU auditados; 2 auditores ×
        // 10 % → 4.000 mCU (13,3 % del fondo).
        let fee_pool = 1_000_000_u64 * u64::from(FEE_AUDIT_MILLE) / 1_000;
        assert_eq!(fee_pool, 30_000);
        let base = recompensa_auditoria_milli(20_000, 2, fee_pool);
        assert_eq!(
            base,
            AuditPayout {
                total_milli: 4_000,
                per_auditor_milli: 2_000,
                capped: false,
            }
        );
        assert!(base.total_milli <= fee_pool);

        // Crisis (p = 500‰, 500.000 mCU auditados): el deseo (100.000) supera
        // el fondo (30.000) → tope duro; el pago no puede exceder el fondo.
        let crisis = recompensa_auditoria_milli(500_000, 2, fee_pool);
        assert!(crisis.capped);
        assert_eq!(crisis.total_milli, fee_pool);
        assert_eq!(crisis.per_auditor_milli, 15_000);
        assert!(crisis.total_milli <= fee_pool);

        // Sin auditores o sin fondo: pago 0 y conservación.
        assert_eq!(
            recompensa_auditoria_milli(1_000, 0, fee_pool),
            AuditPayout {
                total_milli: 0,
                per_auditor_milli: 0,
                capped: false,
            }
        );
        assert_eq!(
            recompensa_auditoria_milli(1_000, 2, 0),
            AuditPayout {
                total_milli: 0,
                per_auditor_milli: 0,
                capped: true,
            }
        );

        // Polvo: 3 auditores y fondo 290 → 96 por auditor (288 pagados), 2
        // mCU quedan en el fondo.
        let dust = recompensa_auditoria_milli(1_000, 3, 290);
        assert_eq!(dust.total_milli % 3, 0);
        assert_eq!(dust.total_milli, 288);
        assert!(dust.total_milli <= 290);
        assert!(dust.capped);
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn liquidacion_auditoria_doble_entrada_tope_sin_deuda_y_replay_aupa1() {
        let mut l = AuditFundLedger::default();
        assert!(l.conserves());

        // Clúster bruto 800.000 mCU (fee 5 % = 40.000; neto 760.000).
        // Fondo de auditoría: floor(800.000 × 30‰) = 24.000; espejo: 16.000.
        let audit = l
            .credit_settlement(800_000, 40_000, 760_000)
            .expect("CLCR1 coherente");
        assert_eq!(audit, 24_000);
        assert_eq!(l.audit_fund_retained_milli, 24_000);
        assert_eq!(l.audit_fund_remaining_milli, 24_000);
        assert_eq!(l.mirror_fee_milli, 16_000);
        assert_eq!(l.net_pool_settled_milli, 760_000);
        assert_eq!(l.gross_settled_milli, 800_000);
        assert!(l.conserves());
        assert!(l.credit_settlement(100, 5, 90).is_err());

        // AUDC1 con receipt de 40.000 mCU y 2 auditores: 4.000 c/u = 8.000 total.
        let s1 = l.settle_certificate([0xA1; 32], [0xB1; 32], 40_000, &[2, 3]);
        assert!(s1.applied && !s1.duplicate && !s1.already_paid_receipt);
        assert!(!s1.payout.capped);
        assert_eq!(s1.payout.per_auditor_milli, 4_000);
        assert_eq!(s1.payout.total_milli, 8_000);
        assert_eq!(l.audit_fund_remaining_milli, 16_000);
        assert_eq!(l.auditor_balance(2), 4_000);
        assert_eq!(l.auditor_balance(3), 4_000);
        assert_eq!(l.auditor_balance(99), 0);
        assert_eq!(l.paid_total_milli, 8_000);
        assert!(l.conserves());

        // Replay del mismo certificado: no-op.
        let dup = l.settle_certificate([0xA1; 32], [0xB1; 32], 40_000, &[2, 3]);
        assert!(dup.duplicate && !dup.applied);
        assert_eq!(dup.payout.total_milli, 0);
        assert_eq!(l.auditor_balance(2), 4_000);

        // Otro certificado del mismo receipt: no paga dos veces.
        let again = l.settle_certificate([0xA2; 32], [0xB1; 32], 40_000, &[2, 3, 4]);
        assert!(again.already_paid_receipt && !again.applied);
        assert_eq!(l.auditor_balance(4), 0);
        assert_eq!(l.paid_total_milli, 8_000);

        // Crisis: 500.000 mCU auditados, 2 auditores → deseo 100.000 > fondo
        // 16.000: tope duro 16.000 (8.000 c/u); el exceso NO crea deuda.
        let s2 = l.settle_certificate([0xA3; 32], [0xB3; 32], 500_000, &[2, 3]);
        assert!(s2.applied && s2.payout.capped);
        assert_eq!(s2.payout.per_auditor_milli, 8_000);
        assert_eq!(s2.payout.total_milli, 16_000);
        assert_eq!(l.audit_fund_remaining_milli, 0);
        assert_eq!(l.auditor_balance(2), 12_000);
        assert_eq!(l.auditor_balance(3), 12_000);
        assert!(l.conserves());

        // Fondo vacío: pago 0 marcado capped, sin saldo negativo ni deuda.
        let s3 = l.settle_certificate([0xA4; 32], [0xB4; 32], 100_000, &[5, 6]);
        assert!(s3.applied && s3.payout.capped);
        assert_eq!(s3.payout.total_milli, 0);
        assert_eq!(l.audit_fund_remaining_milli, 0);
        assert_eq!(l.auditor_balance(5), 0);
        assert!(l.conserves());

        // Replay desde registros AUPA1: el libro reconstruido da los mismos saldos.
        let r1 =
            AuditPayoutRecord::from_settlement([0xA1; 32], [0xB1; 32], 40_000, s1.payout, &[3, 2]);
        let r2 =
            AuditPayoutRecord::from_settlement([0xA3; 32], [0xB3; 32], 500_000, s2.payout, &[2, 3]);
        let r3 =
            AuditPayoutRecord::from_settlement([0xA4; 32], [0xB4; 32], 100_000, s3.payout, &[5, 6]);
        let mut replay = AuditFundLedger::default();
        replay
            .credit_settlement(800_000, 40_000, 760_000)
            .expect("fondo");
        for rec in [&r1, &r2, &r3] {
            let bytes = rec.encode().expect("encode AUPA1");
            let dec = AuditPayoutRecord::decode_strict(&bytes).expect("decode AUPA1");
            assert_eq!(&dec, rec);
            dec.apply_to(&mut replay).expect("replay AUPA1");
        }
        assert_eq!(replay, l);
        assert!(replay.conserves());

        // Un AUPA1 calculado con fondo 0 sigue siendo válido y replay-safe
        // aunque después llegue otra liquidación de clúster (orden del ledger).
        let zero = AuditPayoutRecord::from_settlement(
            [0xA5; 32],
            [0xB5; 32],
            100_000,
            recompensa_auditoria_milli(100_000, 2, 0),
            &[7, 8],
        );
        let zbytes = zero.encode().expect("encode AUPA1 cero");
        let zdec = AuditPayoutRecord::decode_strict(&zbytes).expect("decode AUPA1 cero");
        assert!(zdec.capped);
        assert_eq!(zdec.total_milli, 0);
        let mut late = AuditFundLedger::default();
        late.credit_settlement(800_000, 40_000, 760_000)
            .expect("fondo");
        zdec.apply_to(&mut late)
            .expect("replay cero con fondo posterior");
        assert!(late.conserves());

        // Decodificación estricta: magia, longitud, capped, orden y count.
        let bytes = r1.encode().expect("encode");
        let mut bad_magic = bytes.clone();
        bad_magic[0] = b'X';
        assert!(AuditPayoutRecord::decode_strict(&bad_magic).is_err());
        assert!(AuditPayoutRecord::decode_strict(&bytes[..bytes.len() - 1]).is_err());
        let mut bad_capped = bytes.clone();
        bad_capped[93] = 2;
        assert!(AuditPayoutRecord::decode_strict(&bad_capped).is_err());
        let swapped = AuditPayoutRecord {
            entries: vec![(3, 4_000), (2, 4_000)],
            certificate_id: r1.certificate_id,
            receipt_hash: r1.receipt_hash,
            cu_auditado_milli: r1.cu_auditado_milli,
            per_auditor_milli: r1.per_auditor_milli,
            total_milli: r1.total_milli,
            capped: r1.capped,
        };
        let sbytes = swapped.encode().expect("encode desordenado");
        assert!(AuditPayoutRecord::decode_strict(&sbytes).is_err());
        let mut count0 = bytes.clone();
        count0[94] = 0;
        count0[95] = 0;
        assert!(AuditPayoutRecord::decode_strict(&count0).is_err());
        let mut bad_amount = bytes;
        bad_amount[AUDIT_PAYOUT_HEADER_BYTES + 8] ^= 1;
        assert!(AuditPayoutRecord::decode_strict(&bad_amount).is_err());
        let empty = AuditPayoutRecord {
            entries: Vec::new(),
            certificate_id: r1.certificate_id,
            receipt_hash: r1.receipt_hash,
            cu_auditado_milli: r1.cu_auditado_milli,
            per_auditor_milli: r1.per_auditor_milli,
            total_milli: r1.total_milli,
            capped: r1.capped,
        };
        assert!(empty.encode().is_err());
    }
}

#[cfg(test)]
mod collateral_tests {
    use super::*;

    #[test]
    fn earnings_collateral_lotes_ventana_slash_y_conservacion() {
        let mut l = EarningsCollateralLedger::default();
        l.accrue(7, 1_000, 100);
        l.accrue(7, 2_000, 100); // mismo ts → lote fusionado de 3.000
        l.accrue(7, 4_000, 2_000);
        assert_eq!(l.pending_milli(7), 7_000);
        assert_eq!(l.release_matured(7, 100 + T_FRAUDE_SECS - 1), 0);
        assert_eq!(
            l.release_matured(7, 100 + T_FRAUDE_SECS),
            0,
            "borde exacto: aún se puede desafiar; no se libera"
        );
        assert_eq!(l.release_matured(7, 101 + T_FRAUDE_SECS), 3_000);
        assert_eq!(l.withdrawable_milli(7), 3_000);
        assert_eq!(l.pending_milli(7), 4_000);

        // Slash del 50 % de 4.000 = 2.000: 10 % auditor, 10 % delator, 80 % quema.
        let out = l
            .slash_fraud(7, 500, 99, Some(77), BountyPolicy::WHISTLEBLOWER)
            .expect("slash");
        assert_eq!(out.slashed_milli, 2_000);
        assert_eq!(out.auditor_reward_milli, 200);
        assert_eq!(out.whistleblower_reward_milli, 200);
        assert_eq!(out.burned_milli, 1_600);
        assert_eq!(l.pending_milli(7), 2_000);
        assert_eq!(l.bounty_milli(99), 200);
        assert_eq!(l.bounty_milli(77), 200);
        assert_eq!(l.burned_total_milli(), 1_600);
        assert_eq!(l.slashed_total_milli(), 2_000);
        assert!(l.conserves());

        // Sin delator, reparto legacy 20 % auditor / 80 % quema sobre 2.000.
        let legacy = l
            .slash_fraud(7, 1_000, 99, None, BountyPolicy::LEGACY)
            .expect("legacy");
        assert_eq!(legacy.slashed_milli, 2_000);
        assert_eq!(legacy.auditor_reward_milli, 400);
        assert_eq!(legacy.whistleblower_reward_milli, 0);
        assert_eq!(legacy.burned_milli, 1_600);
        assert_eq!(l.pending_milli(7), 0);
        assert_eq!(l.bounty_milli(99), 600);
        assert_eq!(l.burned_total_milli(), 3_200);
        // El segundo slash consumió el lote pendiente restante: no hay nada
        // más que liberar de la ventana anterior.
        assert_eq!(l.release_matured(7, 2_001 + T_FRAUDE_SECS), 0);
        assert_eq!(l.withdrawable_milli(7), 3_000);
        l.accrue(7, 1_000, 5_000);
        assert_eq!(l.pending_milli(7), 1_000);
        assert_eq!(l.release_matured(7, 5_000 + T_FRAUDE_SECS), 0);
        assert_eq!(l.release_matured(7, 5_001 + T_FRAUDE_SECS), 1_000);
        assert_eq!(l.withdrawable_milli(7), 4_000);
        assert!(l.conserves());
        assert_eq!(l.accrued_total_milli(), 8_000);

        // Errores fail-closed: disjunción, política y ausencia de colateral.
        assert_eq!(
            l.slash_fraud(7, 1_000, 99, Some(7), BountyPolicy::WHISTLEBLOWER),
            Err(AuditError::NotDisjoint(7))
        );
        assert_eq!(
            l.slash_fraud(7, 1_000, 7, None, BountyPolicy::WHISTLEBLOWER),
            Err(AuditError::NotDisjoint(7))
        );
        assert_eq!(
            l.slash_fraud(
                7,
                1_000,
                99,
                None,
                BountyPolicy {
                    auditor_mille: 100,
                    whistleblower_mille: 100,
                    burned_mille: 700,
                }
            ),
            Err(AuditError::BadBountyPolicy)
        );
        assert_eq!(
            l.slash_fraud(8, 1_000, 99, None, BountyPolicy::LEGACY),
            Err(AuditError::InsufficientBond {
                have_milli: 0,
                needed_milli: 1,
            })
        );
    }
}

#[cfg(test)]
mod correctness_tests {
    use super::*;

    #[test]
    fn liquidacion_correctness_doble_entrada_tope_y_aupc1() {
        let mut l = AuditFundLedger::default();
        l.credit_settlement(800_000, 40_000, 760_000)
            .expect("fondo");
        // 3 verificadores de correctness: 40.000 × 10 % × 3 = 12.000.
        let out = l.settle_correctness_certificate([0xC1; 32], [0x11; 32], 40_000, &[2, 3, 4]);
        assert!(out.applied && !out.duplicate);
        assert_eq!(out.payout.per_auditor_milli, 4_000);
        assert_eq!(out.payout.total_milli, 12_000);
        assert_eq!(l.audit_fund_remaining_milli, 12_000);
        assert_eq!(l.paid_correctness_milli, 12_000);
        assert_eq!(l.auditor_correctness_balance(3), 4_000);
        assert_eq!(l.paid_total_milli, 0);
        // El mismo receipt aún puede tener pago de integridad (2 × 4.000 = 8.000).
        let integ = l.settle_certificate([0xD1; 32], [0x11; 32], 40_000, &[2, 3]);
        assert!(integ.applied);
        assert_eq!(integ.payout.total_milli, 8_000);
        assert_eq!(l.paid_total_milli, 8_000);
        assert_eq!(l.audit_fund_remaining_milli, 4_000);
        assert!(l.conserves());
        // Replays: ni doble pago de correctness ni de integridad.
        assert!(
            l.settle_correctness_certificate([0xC1; 32], [0x11; 32], 40_000, &[2, 3, 4])
                .duplicate
        );
        assert!(
            l.settle_correctness_certificate([0xC2; 32], [0x11; 32], 40_000, &[2, 3, 4])
                .already_paid_receipt
        );
        // Codec AUPC1 + replay sobre libro nuevo.
        let rec = AuditPayoutRecord::from_settlement(
            [0xC1; 32],
            [0x11; 32],
            40_000,
            out.payout,
            &[2, 3, 4],
        );
        let bytes = rec.encode_correctness().expect("AUPC1");
        let decoded = AuditPayoutRecord::decode_correctness_strict(&bytes).expect("decode AUPC1");
        assert_eq!(decoded, rec);
        assert!(AuditPayoutRecord::decode_strict(&bytes).is_err());
        assert!(
            AuditPayoutRecord::decode_correctness_strict(&rec.encode().expect("AUPA1")).is_err()
        );
        let mut l2 = AuditFundLedger::default();
        l2.credit_settlement(800_000, 40_000, 760_000)
            .expect("fondo");
        decoded.apply_correctness_to(&mut l2).expect("replay");
        assert_eq!(l2.paid_correctness_milli, 12_000);
        assert_eq!(l2.auditor_correctness_balance(2), 4_000);
        assert_eq!(l2.audit_fund_remaining_milli, 12_000);
        assert!(l2.conserves());
        // Tope duro: 500.000 auditado → deseo 4 × 5.000 = 20.000 > fondo 12.000.
        let capped =
            l2.settle_correctness_certificate([0xC3; 32], [0x12; 32], 500_000, &[2, 3, 4, 5]);
        assert!(capped.applied && capped.payout.capped);
        assert_eq!(capped.payout.total_milli, 12_000);
        assert_eq!(capped.payout.per_auditor_milli, 3_000);
        assert_eq!(l2.audit_fund_remaining_milli, 0);
        assert!(l2.conserves());
        // Fondo 0: pago 0 marcado capped, sin saldo negativo ni deuda.
        let zero = l2.settle_correctness_certificate([0xC4; 32], [0x13; 32], 40_000, &[2, 3, 4]);
        assert!(zero.applied && zero.payout.total_milli == 0 && zero.payout.capped);
        assert!(l2.conserves());
        // Veredictos vacío o con ids duplicados: no aplica.
        assert!(
            !l.settle_correctness_certificate([0xC5; 32], [0x14; 32], 40_000, &[])
                .applied
        );
        assert!(
            !l.settle_correctness_certificate([0xC6; 32], [0x15; 32], 40_000, &[7, 7])
                .applied
        );
    }
}

#[cfg(test)]
mod collateral_record_tests {
    use super::*;

    #[test]
    #[allow(clippy::too_many_lines)]
    fn collateral_slash_record_roundtrip_replay_y_estricto() {
        let mut l = EarningsCollateralLedger::default();
        l.accrue(7, 10_000, 100);
        l.accrue(7, 20_000, 200);
        let quoted = l
            .quote_slash(7, 500, 2, Some(3), BountyPolicy::WHISTLEBLOWER)
            .expect("quote");
        assert_eq!(quoted.slashed_milli, 15_000);
        assert_eq!(quoted.auditor_reward_milli, 1_500);
        assert_eq!(quoted.whistleblower_reward_milli, 1_500);
        assert_eq!(quoted.burned_milli, 12_000);
        assert_eq!(l.pending_milli(7), 30_000, "quote no muta");
        let rec = CollateralSlashRecord {
            challenge_id: [0x77; 32],
            accused_node_id: 7,
            auditor_node_id: 2,
            challenger_node_id: Some(3),
            fraction_mille: 500,
            slashed_milli: quoted.slashed_milli,
            auditor_reward_milli: quoted.auditor_reward_milli,
            whistleblower_reward_milli: quoted.whistleblower_reward_milli,
            burned_milli: quoted.burned_milli,
            ts_secs: 300,
            bounty: BountyPolicy::WHISTLEBLOWER,
        };
        let bytes = rec.encode();
        assert_eq!(bytes.len(), COLLATERAL_SLASH_BYTES);
        let decoded = CollateralSlashRecord::decode_strict(&bytes).expect("COLS1");
        assert_eq!(decoded, rec);
        // Magia, longitud, bandera, reparto o política alterados se rechazan.
        let mut bad = bytes.clone();
        bad[0] = b'X';
        assert!(CollateralSlashRecord::decode_strict(&bad).is_err());
        assert!(
            CollateralSlashRecord::decode_strict(&bytes[..COLLATERAL_SLASH_BYTES - 1]).is_err()
        );
        let mut bad = bytes.clone();
        bad[53] = 2;
        assert!(CollateralSlashRecord::decode_strict(&bad).is_err());
        let mut bad = bytes.clone();
        bad[74] ^= 1;
        assert!(CollateralSlashRecord::decode_strict(&bad).is_err());
        let mut bad = bytes;
        bad[106..108].copy_from_slice(&500_u16.to_le_bytes());
        assert!(CollateralSlashRecord::decode_strict(&bad).is_err());
        // Replay fiel: apply_recorded_slash == slash_fraud en libros gemelos.
        let mut l2 = l.clone();
        let mut l3 = l.clone();
        let out2 = l2.apply_recorded_slash(&decoded).expect("apply");
        let out3 = l3
            .slash_fraud(7, 500, 2, Some(3), BountyPolicy::WHISTLEBLOWER)
            .expect("slash");
        assert_eq!(out2, out3);
        assert_eq!(l2, l3);
        assert_eq!(l2.pending_milli(7), 15_000);
        assert_eq!(l2.bounty_milli(2), 1_500);
        assert_eq!(l2.bounty_milli(3), 1_500);
        assert_eq!(l2.burned_total_milli(), 12_000);
        assert_eq!(l2.accrued_total_milli(), 30_000);
        assert!(l2.conserves());
        // Sin testigo, el 10 % de delator va a quema (auditor 10 %, quema 90 %).
        let mut l4 = EarningsCollateralLedger::default();
        l4.accrue(7, 10_000, 100);
        let mut no_w = rec;
        no_w.challenger_node_id = None;
        no_w.auditor_reward_milli = 1_500;
        no_w.whistleblower_reward_milli = 0;
        no_w.burned_milli = 13_500;
        // slashed_milli=15.000 no cabe en 10.000 → InsufficientBond.
        assert!(matches!(
            l4.apply_recorded_slash(&no_w),
            Err(AuditError::InsufficientBond { .. })
        ));
        // Registro inválido: slashed 0 o delator = acusado.
        let mut zero = rec;
        zero.slashed_milli = 0;
        assert!(matches!(
            l4.apply_recorded_slash(&zero),
            Err(AuditError::BadRecord(_))
        ));
        let mut same = rec;
        same.challenger_node_id = Some(7);
        assert!(matches!(
            l4.apply_recorded_slash(&same),
            Err(AuditError::NotDisjoint(7))
        ));
    }

    #[test]
    fn colw1_roundtrip_retiro_conservacion_y_replay() {
        let mut l = EarningsCollateralLedger::default();
        let k7 = SigningKey::from_bytes(&[0x77_u8; 32]);
        let k2 = SigningKey::from_bytes(&[0x22_u8; 32]);
        l.accrue(7, 20_000, 1_000);
        l.accrue(8, 10_000, 1_000);
        let slash = l
            .slash_fraud(8, 1_000, 2, None, BountyPolicy::WHISTLEBLOWER)
            .expect("slash 8");
        assert_eq!(slash.auditor_reward_milli, 1_000);
        assert!(l.conserves());

        // Antes de madurar (> 24 h estricto) no se puede retirar ganancias.
        let early = CollateralWithdrawalRecord::sign(
            [0x11_u8; 32],
            7,
            20_000,
            0,
            1_000 + T_FRAUDE_SECS,
            &k7,
        )
        .expect("early");
        assert!(l.apply_recorded_withdrawal(&early).is_err());

        // Tras madurar estrictamente se retiran ganancias y se conserva el libro.
        let wd7 = CollateralWithdrawalRecord::sign(
            [0x12_u8; 32],
            7,
            20_000,
            0,
            1_000 + T_FRAUDE_SECS + 1,
            &k7,
        )
        .expect("wd7");
        let bytes7 = wd7.encode();
        assert_eq!(bytes7.len(), COLLATERAL_WITHDRAWAL_BYTES);
        assert_eq!(
            CollateralWithdrawalRecord::decode_strict(&bytes7).expect("decode wd7"),
            wd7
        );
        assert_eq!(
            l.apply_recorded_withdrawal(&wd7).expect("apply wd7"),
            20_000
        );
        assert_eq!(l.withdrawable_milli(7), 0);
        assert_eq!(l.withdrawn_milli(7), 20_000);
        assert!(l.conserves());

        // Retiro de bounty del auditor 2.
        let wd2 = CollateralWithdrawalRecord::sign([0x13_u8; 32], 2, 0, 1_000, 1_000 + 100, &k2)
            .expect("wd2");
        assert_eq!(l.apply_recorded_withdrawal(&wd2).expect("apply wd2"), 1_000);
        assert_eq!(l.bounty_milli(2), 0);
        assert_eq!(l.withdrawn_total_milli(), 21_000);
        assert!(l.conserves());

        // Sobregiro y manipulación de firma rechazados.
        assert!(l.quote_withdrawal(2, 0, 1).is_err());
        let mut bad = bytes7;
        bad[COLLATERAL_WITHDRAWAL_BYTES - 1] ^= 0xFF;
        assert!(CollateralWithdrawalRecord::decode_strict(&bad).is_err());
    }
}
