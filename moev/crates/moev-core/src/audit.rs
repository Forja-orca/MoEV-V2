//! Auditoría adaptativa, disjunción, ventana de fraude y slashing.
//!
//! Cierra `Hueco 2` de Spec v1.0 (`§7.2–§7.4`, `§8.4–§8.5`, `S-15`, `S-18`,
//! `S-28`, `S-29`, `S-31`). 100 % entero y determinista (cero floats,
//! `#![forbid(unsafe_code)]`).
//! Referencias de diseño verificadas:
//! - *Proof of Sampling / spML* (`arXiv:2405.00295`),
//! - *VeriLLM* (`arXiv:2509.24257`),
//! - *TOPLOC* (tolerancia ante no-determinismo FP entre hardware homogéneo),
//! - *Verde / RepOps* (`arXiv:2502.19405`).

#![forbid(unsafe_code)]

use crate::committee::CommitteeCandidate;
use crate::credit::HardwareClass;
use blake3::Hasher;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Dominio de firma para desafíos de auditoría.
const CHALLENGE_DOMAIN: &[u8] = b"MOEV-AUDIT-CHAL-1";
/// Dominio de firma para veredictos de auditoría.
const VERDICT_DOMAIN: &[u8] = b"MOEV-AUDIT-VERD-1";
/// Dominio PRF para decisión de muestreo.
const PRF_DOMAIN: &[u8] = b"MOEV-AUDIT-PRF-1";
/// Dominio PRF para selección disjunta de auditores.
const SELECT_DOMAIN: &[u8] = b"MOEV-AUDITOR-SEL-1";
/// Cabecera mágica de registro `SessionLog kind = 4` (`KIND_AUDIT_EVENT`).
pub const AUDIT_RECORD_MAGIC: &[u8; 5] = b"AUDV1";
/// Cabecera mágica del certificado agregado de verificación `AUDC1` (`kind = 8`).
pub const AUDIT_CERT_MAGIC: &[u8; 5] = b"AUDC1";
/// Cabecera mágica del desafío de auditoría persistido `AUCH1` (`kind = 15`).
pub const AUDIT_CHALLENGE_MAGIC: &[u8; 5] = b"AUCH1";
/// Tamaño fijo de un registro `AUCH1` (`5 + 32×2 + 8×5 + 32 + 64`).
pub const AUDIT_CHALLENGE_BYTES: usize = 205;
/// Dominio de firma para reclamos de delator (`DELA1`, `iter-92`, `MUT-E7`).
const DELATOR_DOMAIN: &[u8] = b"MOEV-DELA-V1";
/// Cabecera mágica del reclamo firmado de delator `DELA1` (`kind = 16`).
pub const DELATOR_CLAIM_MAGIC: &[u8; 5] = b"DELA1";
/// Tamaño máximo de la evidencia opcional embebida en un `DELA1` (cota `DoS`).
pub const MAX_DELATOR_EVIDENCE_BYTES: usize = 256;
/// Tamaño mínimo de un `DELA1`: magia 5 + challenge 32 + `node_id` 8 + pk 32 + ts 8 + `ev_len` u16 + sig 64.
pub const DELATOR_CLAIM_MIN_BYTES: usize = 5 + 32 + 8 + 32 + 8 + 2 + 64;
/// Mínimo de auditores disjuntos para un certificado válido (`2-de-N` como mínimo).
pub const AUDIT_CERT_MIN_AUDITORS: usize = 2;
/// Umbral por defecto de certificados (`3-de-5`, mayoría estricta; `iter-79`).
/// El operador puede fijar `2` si solo tiene dos auditores configurados.
pub const AUDIT_CERT_DEFAULT_THRESHOLD: usize = 3;
/// Máximo de veredictos admitidos en un certificado (cota `DoS` de decodificación).
pub const MAX_CERT_VERDICTS: usize = 64;
/// Tamaño fijo de un veredicto serializado en `AUDC1` (122 B).
const CERT_VERDICT_BYTES: usize = 32 + 8 + 8 + 1 + 1 + 8 + 64;
/// Cabecera fija de `AUDC1`: magia 5 + receipt 32 + acusado 8 + retador 8 + ts 8 + count u16.
const CERT_HEADER_BYTES: usize = 5 + 32 + 8 + 8 + 8 + 2;
/// Tamaño máximo de un `AUDC1` canónico (`63 + 64 × 122 = 7.871 B`).
pub const AUDIT_CERT_MAX_BYTES: usize = CERT_HEADER_BYTES + MAX_CERT_VERDICTS * CERT_VERDICT_BYTES;
/// Retador reservado del muestreo protocolario (`iter-77`).
///
/// El gateway rico define un desafío determinista por receipt muestreado con
/// `challenger_node_id = SAMPLING_CHALLENGER_ID` y
/// `created_ts_secs = receipt.ts_secs`, sin firma de retador. No puede ser
/// el `node_id` de un nodo real.
pub const SAMPLING_CHALLENGER_ID: u64 = u64::MAX;

/// Ventana de fraude y retención de insumos (`S-18`, `S-28`): 24 h.
pub const T_FRAUDE_SECS: u64 = 24 * 3_600;
/// Bloqueo mínimo de fianza tras última actividad (`S-18`): 1 h.
pub const T_LOCK_SECS: u64 = 3_600;
/// Fianza mínima estándar (`S-18`): 10 CU = 10.000 mCU.
pub const MIN_BOND_STANDARD_MCU: u64 = 10_000;
/// Fianza mínima de nodo de alto valor / guardián (`S-18`): 50 CU = 50.000 mCU.
pub const MIN_BOND_HIGH_MCU: u64 = 50_000;
/// Etapas verificadas de gracia para mismatches no atribuibles (`S-31`).
pub const GRACE_VERIFIED_STAGES: u64 = 50;
/// Al tercer mismatch no atribuible durante gracia, se congela la fianza (`S-31`).
pub const MAX_UNATTRIBUTED_STRIKES: u8 = 3;

/// Regla OIM de «ganancias como colateral» (arXiv:2611.01865, §5).
///
/// `p · d · (B + E) ≥ γ · r`; `p_j = min{1, κγ/(d(j + B/r))}` en arranque
/// en frío. Valores por defecto en per-mille: γ = 1,000 (ganancia conservadora
/// igual al pago), d = 900 (90 % de detección), κ = 2,000 (factor de
/// seguridad 2×) y ventana W = 24 h (`T_FRAUDE_SECS`, no los 7 días del
/// ejemplo del paper; ambos se comparan en la simulación `iter-85`).
pub const OIM_GAIN_MILLE: u32 = 1_000;
/// Tasa de detección del juez por defecto (`d = 0,9`).
pub const OIM_DETECTION_MILLE: u32 = 900;
/// Factor de seguridad por defecto (`κ = 2`).
pub const OIM_SAFETY_MILLE: u32 = 2_000;
/// Ventana de confirmación por defecto (24 h, `S-18`).
pub const OIM_WINDOW_SECS: u64 = T_FRAUDE_SECS;
/// Referencia de valor para el riesgo `high_value_mille` derivado del recibo:
/// `1.000.000 mCU = 1.000 CU` produce `high_value_mille = 1.000`.
pub const HIGH_VALUE_FULL_CU_MILLI: u64 = 1_000_000;

/// Política de reparto de un slash (`amount = auditor + whistleblower + burned`).
///
/// Las fracciones están en per-mille y deben sumar exactamente `1.000`.
/// `LEGACY` conserva el reparto histórico 20 % auditor / 80 % quemado;
/// `WHISTLEBLOWER` añade un 10 % al delator y deja 10 % al auditor y 80 %
/// quemado (incentivo a reportar sin inflación; Polkadot/Web3 Foundation y
/// Proof of Diligence usan órdenes del 10 % para reporters).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BountyPolicy {
    pub auditor_mille: u32,
    pub whistleblower_mille: u32,
    pub burned_mille: u32,
}

impl BountyPolicy {
    /// Reparto histórico: 20 % auditor, 0 % delator, 80 % quemado.
    pub const LEGACY: Self = Self {
        auditor_mille: 200,
        whistleblower_mille: 0,
        burned_mille: 800,
    };
    /// Reparto con bounty al delator: 10 % auditor, 10 % delator, 80 % quemado.
    pub const WHISTLEBLOWER: Self = Self {
        auditor_mille: 100,
        whistleblower_mille: 100,
        burned_mille: 800,
    };

    /// `true` si las tres fracciones suman exactamente `1.000` per-mille.
    #[must_use]
    pub const fn conserves(self) -> bool {
        self.auditor_mille
            .saturating_add(self.whistleblower_mille)
            .saturating_add(self.burned_mille)
            == 1_000
    }
}

/// Parámetros enteros de la regla OIM de auditoría por colateral
/// (`arXiv:2611.01865`, Proposiciones 1–2 y Corolarios 1–2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OimAuditParams {
    /// Ganancia privada del tramposo como fracción del pago (`γ`, per-mille).
    pub gain_mille: u32,
    /// Probabilidad de que un juez detecte un cheat auditado (`d`, per-mille).
    pub detection_mille: u32,
    /// Factor de seguridad `κ` (per-mille; `2.000` = 2×).
    pub safety_mille: u32,
    /// Ventana de confirmación `W` en segundos.
    pub window_secs: u64,
}

impl Default for OimAuditParams {
    fn default() -> Self {
        Self {
            gain_mille: OIM_GAIN_MILLE,
            detection_mille: OIM_DETECTION_MILLE,
            safety_mille: OIM_SAFETY_MILLE,
            window_secs: OIM_WINDOW_SECS,
        }
    }
}

impl OimAuditParams {
    /// Probabilidad mínima de auditoría en partes por millón (ppm) que hace
    /// que trampear no tenga ganancia esperada positiva con colateral `B + E`.
    ///
    /// `p_ppm = ceil(1.000 · κ·γ·r / (d·(B + E)))`, saturada a `1.000.000`.
    /// Sin colateral (`B + E = 0`) o sin detección (`d = 0`) se falla cerrado
    /// auditando siempre.
    #[must_use]
    pub fn probability_ppm(&self, reward_milli: u64, bond_milli: u64, pending_milli: u64) -> u32 {
        let collateral = bond_milli.saturating_add(pending_milli);
        if collateral == 0 || self.detection_mille == 0 {
            return 1_000_000;
        }
        let num = u128::from(self.safety_mille)
            .saturating_mul(u128::from(self.gain_mille))
            .saturating_mul(u128::from(reward_milli))
            .saturating_mul(1_000);
        let den = u128::from(self.detection_mille).saturating_mul(u128::from(collateral));
        if den == 0 {
            return 1_000_000;
        }
        let p = num.saturating_add(den - 1) / den;
        u32::try_from(p.min(1_000_000)).unwrap_or(1_000_000)
    }

    /// Probabilidad mínima de auditoría en per-mille (derivada de
    /// [`Self::probability_ppm`], redondeada hacia arriba y saturada a 1.000).
    #[must_use]
    pub fn probability_mille(&self, reward_milli: u64, bond_milli: u64, pending_milli: u64) -> u32 {
        let ppm = self.probability_ppm(reward_milli, bond_milli, pending_milli);
        let mille = u128::from(ppm).saturating_add(999) / 1_000;
        u32::try_from(mille.min(1_000)).unwrap_or(1_000)
    }

    /// Probabilidad de arranque en frío en ppm para el `job_index`-ésimo
    /// trabajo (1-based): `E_j = j·r`, `p_j = min{1, κγ/(d(j + B/r))}`.
    #[must_use]
    pub fn cold_start_probability_ppm(
        &self,
        job_index: u64,
        reward_milli: u64,
        bond_milli: u64,
    ) -> u32 {
        let j = job_index.max(1);
        let pending = reward_milli.saturating_mul(j);
        self.probability_ppm(reward_milli, bond_milli, pending)
    }

    /// Probabilidad de arranque en frío para el `job_index`-ésimo trabajo
    /// (1-based; `0` se trata como el primero): el pago del trabajo actual ya
    /// está en la ventana, `E_j = j · r`, y `p_j = min{1, κγ/(d(j + B/r))}`
    /// (Corolario 2 de OIM). La primera tarea con `B = 0` puede no quedar
    /// deterrada si `d < γ`; para eso está [`Self::required_bond_milli`].
    #[must_use]
    pub fn cold_start_probability_mille(
        &self,
        job_index: u64,
        reward_milli: u64,
        bond_milli: u64,
    ) -> u32 {
        let j = job_index.max(1);
        let pending = reward_milli.saturating_mul(j);
        let ppm = self.probability_ppm(reward_milli, bond_milli, pending);
        let mille = u128::from(ppm).saturating_add(999) / 1_000;
        u32::try_from(mille.min(1_000)).unwrap_or(1_000)
    }

    /// Fianza mínima para que la primera tarea sea auditable con probabilidad
    /// `≤ 1`: `B ≥ max(0, γ/d − 1) · r` (Corolario 2). Devuelve `u64::MAX` si
    /// `d = 0` (fail-closed).
    #[must_use]
    pub fn required_bond_milli(&self, reward_milli: u64) -> u64 {
        if self.detection_mille == 0 {
            return u64::MAX;
        }
        if self.gain_mille <= self.detection_mille {
            return 0;
        }
        let num = u128::from(self.gain_mille - self.detection_mille)
            .saturating_mul(u128::from(reward_milli));
        let den = u128::from(self.detection_mille);
        u64::try_from(num.saturating_add(den - 1) / den).unwrap_or(u64::MAX)
    }

    /// Comprueba la condición de deterrencia de la Proposición 1:
    /// `p_mille · d_mille · (B + E) ≥ γ_mille · r · 1.000` (aritmética entera).
    #[must_use]
    pub fn deters(
        &self,
        p_mille: u32,
        reward_milli: u64,
        bond_milli: u64,
        pending_milli: u64,
    ) -> bool {
        let lhs = u128::from(p_mille.min(1_000))
            .saturating_mul(u128::from(self.detection_mille))
            .saturating_mul(u128::from(bond_milli.saturating_add(pending_milli)));
        let rhs = u128::from(self.gain_mille)
            .saturating_mul(u128::from(reward_milli))
            .saturating_mul(1_000);
        lhs >= rhs
    }

    /// Carga de auditoría en régimen (Corolario 1): `p·λ = κγ/(d·W_days)`
    /// auditorías por trabajador y día, en mili-auditorías/día. Devuelve
    /// `u64::MAX` si `d = 0` o `W = 0`.
    #[must_use]
    pub fn steady_audits_per_day_milli(&self) -> u64 {
        if self.detection_mille == 0 || self.window_secs == 0 {
            return u64::MAX;
        }
        let num = u128::from(self.safety_mille)
            .saturating_mul(u128::from(self.gain_mille))
            .saturating_mul(86_400);
        let den = u128::from(self.detection_mille).saturating_mul(u128::from(self.window_secs));
        u64::try_from(num.saturating_add(den - 1) / den).unwrap_or(u64::MAX)
    }

    /// Participación (Proposición 2): existe tasa factible si `f/d ≤ ε/γ`,
    /// es decir `f_mille · γ_mille ≤ ε_mille · d_mille`.
    #[must_use]
    pub fn feasible(&self, false_flag_mille: u32, epsilon_mille: u32) -> bool {
        u128::from(false_flag_mille).saturating_mul(u128::from(self.gain_mille))
            <= u128::from(epsilon_mille).saturating_mul(u128::from(self.detection_mille))
    }
}

/// Estrato de una cartera de auditoría muestreada por coste y riesgo
/// (estratificación cost-weighting de `FlashProve-Next` arXiv:2611.33741).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuditStratum {
    /// Número de unidades auditables del estrato.
    pub count: u64,
    /// Coste comprometido total del estrato (`mCU` o unidades de coste).
    pub cost_milli: u64,
    /// Riesgo relativo del estrato en per-mille (`0..=1.000`).
    pub risk_mille: u32,
}

/// Errores de auditoría y slashing (fail-closed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuditError {
    /// No hay suficientes auditores disjuntos y homogéneos para `n = 2 + risk`.
    InsufficientAuditors { needed: usize, available: usize },
    /// Desafío fuera de la ventana de fraude `T_fraude = 24 h`.
    WindowExpired,
    /// Firma Ed25519 inválida o no canónica (`verify_strict`).
    BadSignature,
    /// Auto-auditoría o nodo presente en etapas/espejos de la sesión (`S-29`).
    NotDisjoint(u64),
    /// Longitudes de activaciones incompatibles.
    LengthMismatch { expected: usize, observed: usize },
    /// Fianza insuficiente o cuenta congelada.
    InsufficientBond { have_milli: u64, needed_milli: u64 },
    /// Fianza aún bloqueada por ventana `T_lock` / `T_fraude`.
    BondLocked,
    /// Registro `AUDV1` o certificado `AUDC1` malformado.
    BadRecord(&'static str),
    /// Certificado `AUDC1` con menos auditores disjuntos que el umbral.
    CertificateThreshold { needed: usize, valid: usize },
    /// Certificado con dos veredictos del mismo auditor.
    DuplicateAuditor(u64),
    /// Certificado firmado por un auditor no registrado.
    UnknownAuditor(u64),
    /// Certificado con veredictos que no son `Valid` (no es prueba de cumplimiento).
    CertificateNotClean,
    /// Política de reparto de slash inválida (fracciones no suman 1.000‰).
    BadBountyPolicy,
}

impl fmt::Display for AuditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InsufficientAuditors { needed, available } => {
                write!(f, "auditores insuficientes: {available} < {needed}")
            }
            Self::WindowExpired => write!(f, "ventana de fraude de 24 h expirada"),
            Self::BadSignature => write!(f, "firma Ed25519 de auditoría inválida"),
            Self::NotDisjoint(id) => write!(f, "auditor {id} no disjunto de sesión/espejo"),
            Self::LengthMismatch { expected, observed } => {
                write!(f, "longitud Int8 incompatible: {observed} != {expected}")
            }
            Self::InsufficientBond {
                have_milli,
                needed_milli,
            } => write!(f, "fianza insuficiente: {have_milli} < {needed_milli} mCU"),
            Self::BondLocked => write!(f, "fianza bloqueada durante T_lock/T_fraude"),
            Self::BadRecord(why) => write!(f, "registro AUDV1/AUDC1 inválido: {why}"),
            Self::CertificateThreshold { needed, valid } => {
                write!(
                    f,
                    "certificado AUDC1 con {valid} auditores < umbral {needed}"
                )
            }
            Self::DuplicateAuditor(id) => {
                write!(f, "certificado AUDC1 con auditor duplicado: {id}")
            }
            Self::UnknownAuditor(id) => {
                write!(f, "certificado AUDC1 con auditor no registrado: {id}")
            }
            Self::CertificateNotClean => {
                write!(
                    f,
                    "certificado AUDC1 con veredicto no válido (no es prueba de cumplimiento)"
                )
            }
            Self::BadBountyPolicy => {
                write!(
                    f,
                    "política de bounty inválida: las fracciones no suman 1.000‰"
                )
            }
        }
    }
}

impl std::error::Error for AuditError {}

/// Factores multiplicativos de riesgo para muestreo adaptativo (`S-15`).
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RiskFactors {
    /// Nodo nuevo (`< 50` etapas verificadas): `×4`.
    pub is_new_node: bool,
    /// Reputación baja (`Q_audit` degradado): `×2`.
    pub low_reputation: bool,
    /// Señal de anomalía en `[0, 1000]` → `×(1 + 2·a)`.
    pub anomaly_mille: u32,
    /// Señal de colusión repetida entre pares: `×1.5`.
    pub collusion_signal: bool,
    /// Valor relativo de la sesión en `[0, 1000]` → `×(1 + 0.5·v)`.
    pub high_value_mille: u32,
    /// Modo crisis (tasa de fraude elevada en la red): `×5`.
    pub crisis_mode: bool,
}

/// Política de muestreo adaptativo (`SUPUESTOS.md S-15`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SamplingPolicy {
    /// Probabilidad base en per-mille (`20` = `2 %`).
    pub p0_mille: u32,
    /// Mínimo en per-mille (`10` = `1 %`).
    pub p_min_mille: u32,
    /// Máximo en per-mille (`500` = `50 %`).
    pub p_max_mille: u32,
}

impl Default for SamplingPolicy {
    fn default() -> Self {
        Self {
            p0_mille: 20,
            p_min_mille: 10,
            p_max_mille: 500,
        }
    }
}

impl SamplingPolicy {
    /// Probabilidad efectiva de auditoría en per-mille, saturada en `[p_min, p_max]`.
    #[must_use]
    pub fn probability_mille(&self, risk: &RiskFactors) -> u32 {
        let mut p = u128::from(self.p0_mille);
        if risk.is_new_node {
            p = p.saturating_mul(4_000) / 1_000;
        }
        if risk.low_reputation {
            p = p.saturating_mul(2_000) / 1_000;
        }
        let anomaly_mult = 1_000_u128.saturating_add(u128::from(risk.anomaly_mille.min(1_000)) * 2);
        p = p.saturating_mul(anomaly_mult) / 1_000;
        if risk.collusion_signal {
            p = p.saturating_mul(1_500) / 1_000;
        }
        let value_mult =
            1_000_u128.saturating_add(u128::from(risk.high_value_mille.min(1_000)) / 2);
        p = p.saturating_mul(value_mult) / 1_000;
        if risk.crisis_mode {
            p = p.saturating_mul(5_000) / 1_000;
        }
        u32::try_from(p)
            .unwrap_or(self.p_max_mille)
            .clamp(self.p_min_mille, self.p_max_mille)
    }

    /// Decisión determinista `BLAKE3` PRF a partir de un beacon post-ronda.
    #[must_use]
    pub fn should_audit(
        &self,
        beacon: &[u8; 32],
        receipt_id: &[u8],
        risk: &RiskFactors,
    ) -> (bool, u32) {
        let p_mille = self.probability_mille(risk);
        let mut h = Hasher::new();
        h.update(PRF_DOMAIN);
        h.update(beacon);
        h.update(receipt_id);
        let digest = h.finalize();
        let mut buf = [0_u8; 8];
        buf.copy_from_slice(&digest.as_bytes()[..8]);
        let draw = u64::from_le_bytes(buf) % 1_000;
        (draw < u64::from(p_mille), p_mille)
    }

    /// Decisión determinista con resolución micro (`p_ppm` en partes por millón,
    /// `0..=1.000.000`), necesaria para la regla OIM en alto caudal donde la
    /// probabilidad baja de 1‰ (p. ej. 16 ppm con `λ = 20.000/d`, `W = 7 d`).
    #[must_use]
    pub fn should_audit_ppm(
        &self,
        beacon: &[u8; 32],
        receipt_id: &[u8],
        p_ppm: u32,
    ) -> (bool, u32) {
        let p_ppm = p_ppm.min(1_000_000);
        let mut h = Hasher::new();
        h.update(PRF_DOMAIN);
        h.update(beacon);
        h.update(receipt_id);
        let digest = h.finalize();
        let mut buf = [0_u8; 8];
        buf.copy_from_slice(&digest.as_bytes()[..8]);
        let draw = u64::from_le_bytes(buf) % 1_000_000;
        (draw < u64::from(p_ppm), p_ppm)
    }
}

/// Deriva los factores de riesgo `S-15` que un recibo expone objetivamente.
///
/// `high_value_mille` crece con `cu_used_milli` hasta `1.000` en
/// [`HIGH_VALUE_FULL_CU_MILLI`]. El resto de factores (nodo nuevo, reputación,
/// anomalía, colusión, crisis) requieren estado persistido por trabajador y no
/// se inventan aquí; el gateway usa este riesgo de valor para muestrear.
#[must_use]
pub fn risk_factors_for_value(cu_used_milli: u64) -> RiskFactors {
    let capped = cu_used_milli.min(HIGH_VALUE_FULL_CU_MILLI);
    let high_value_mille = u32::try_from(capped / 1_000).unwrap_or(1_000).min(1_000);
    RiskFactors {
        high_value_mille,
        ..RiskFactors::default()
    }
}

/// Reparte `budget_samples` entre estratos de coste/riesgo de forma determinista.
///
/// Mínimo 1 muestra por estrato no vacío si el presupuesto lo
/// permite, y el resto proporcional a `count · cost_milli · max(risk, 1)` con
/// resto mayor (desempate por peso y orden). Evita que un estrato pequeño pero
/// caro (p. ej. generación, ~5 % del coste en `FlashProve-Next`) quede diluido
/// a cero en presupuestos pequeños. Devuelve un vector paralelo a `strata`.
#[must_use]
pub fn allocate_stratified_samples(budget_samples: u64, strata: &[AuditStratum]) -> Vec<u64> {
    let mut alloc = vec![0_u64; strata.len()];
    if budget_samples == 0 || strata.is_empty() {
        return alloc;
    }
    let active: Vec<usize> = strata
        .iter()
        .enumerate()
        .filter(|(_, s)| s.count > 0)
        .map(|(i, _)| i)
        .collect();
    if active.is_empty() {
        return alloc;
    }
    let weight = |i: usize| -> u128 {
        let s = &strata[i];
        let risk = u128::from(s.risk_mille.clamp(1, 1_000));
        u128::from(s.count)
            .saturating_mul(u128::from(s.cost_milli))
            .saturating_mul(risk)
    };
    let mut remaining = budget_samples;
    let Ok(active_len) = u64::try_from(active.len()) else {
        return alloc;
    };
    if remaining < active_len {
        let mut order = active;
        order.sort_by(|&a, &b| weight(b).cmp(&weight(a)).then(a.cmp(&b)));
        let take = usize::try_from(remaining).unwrap_or(usize::MAX);
        for &i in order.iter().take(take) {
            alloc[i] = 1;
        }
        return alloc;
    }
    for &i in &active {
        alloc[i] = 1;
        remaining -= 1;
    }
    while remaining > 0 {
        let eligible: Vec<usize> = active
            .iter()
            .copied()
            .filter(|&i| alloc[i] < strata[i].count)
            .collect();
        if eligible.is_empty() {
            break;
        }
        let total_w = eligible
            .iter()
            .fold(0_u128, |acc, &i| acc.saturating_add(weight(i)));
        if total_w == 0 {
            for &i in &eligible {
                if remaining == 0 {
                    break;
                }
                alloc[i] += 1;
                remaining -= 1;
            }
            continue;
        }
        let mut assigned = 0_u64;
        let mut remainders: Vec<(u128, usize)> = Vec::with_capacity(eligible.len());
        for &i in &eligible {
            let w = weight(i);
            let numerator = u128::from(remaining).saturating_mul(w);
            let cap = strata[i].count - alloc[i];
            let share = u64::try_from(numerator / total_w).unwrap_or(cap).min(cap);
            alloc[i] += share;
            assigned = assigned.saturating_add(share);
            remainders.push((numerator % total_w, i));
        }
        remaining = remaining.saturating_sub(assigned);
        if remaining > 0 {
            remainders.sort_by(|a, b| {
                b.0.cmp(&a.0)
                    .then_with(|| weight(b.1).cmp(&weight(a.1)))
                    .then(a.1.cmp(&b.1))
            });
            let mut progressed = false;
            for (_, i) in remainders {
                if remaining == 0 {
                    break;
                }
                if alloc[i] < strata[i].count {
                    alloc[i] += 1;
                    remaining -= 1;
                    progressed = true;
                }
            }
            if !progressed {
                break;
            }
        }
    }
    alloc
}

/// Selecciona `n = 2 + risk_extra` auditores homogéneos y estrictamente
/// disjuntos de las etapas activas y sus espejos (`S-29`, `ADR-024 §5`).
///
/// # Errors
/// Devuelve [`AuditError::InsufficientAuditors`] si el pool disjunto homogéneo
/// no alcanza `2 + risk_extra`.
pub fn select_disjoint_auditors(
    candidates: &[CommitteeCandidate],
    stage_nodes: &[u64],
    mirror_nodes: &[u64],
    target_class: HardwareClass,
    beacon: &[u8; 32],
    risk_extra: usize,
) -> Result<Vec<u64>, AuditError> {
    let needed = 2_usize.saturating_add(risk_extra);
    let excluded: BTreeSet<u64> = stage_nodes
        .iter()
        .chain(mirror_nodes.iter())
        .copied()
        .collect();
    let mut seen = BTreeSet::new();
    let mut pool: Vec<([u8; 32], u64)> = candidates
        .iter()
        .filter(|c| c.hw_class == target_class && !excluded.contains(&c.node_id))
        .filter(|c| seen.insert(c.node_id))
        .map(|c| {
            let mut h = Hasher::new();
            h.update(SELECT_DOMAIN);
            h.update(beacon);
            h.update(&c.node_id.to_le_bytes());
            (*h.finalize().as_bytes(), c.node_id)
        })
        .collect();
    if pool.len() < needed {
        return Err(AuditError::InsufficientAuditors {
            needed,
            available: pool.len(),
        });
    }
    pool.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    Ok(pool.into_iter().take(needed).map(|(_, id)| id).collect())
}

/// Resultado de comparar activaciones `Int8` con umbral de tolerancia (`R-3`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToleranceVerdict {
    Exact,
    WithinTolerance { max_delta: u8, mismatches: usize },
    Mismatch { max_delta: u8, mismatches: usize },
}

/// Compara vectores `Int8` en aritmética entera exacta (`abs_diff`).
///
/// # Errors
/// Devuelve [`AuditError::LengthMismatch`] si `expected.len() != observed.len()`.
pub fn verify_int8_tolerance(
    expected: &[i8],
    observed: &[i8],
    max_elem_delta: u8,
    max_mismatches: usize,
) -> Result<ToleranceVerdict, AuditError> {
    if expected.len() != observed.len() {
        return Err(AuditError::LengthMismatch {
            expected: expected.len(),
            observed: observed.len(),
        });
    }
    let mut max_delta = 0_u8;
    let mut mismatches = 0_usize;
    for (&e, &o) in expected.iter().zip(observed.iter()) {
        let d = e.abs_diff(o);
        if d > max_delta {
            max_delta = d;
        }
        if d > max_elem_delta {
            mismatches = mismatches.saturating_add(1);
        }
    }
    if max_delta == 0 {
        Ok(ToleranceVerdict::Exact)
    } else if mismatches <= max_mismatches && max_delta <= max_elem_delta.saturating_add(1) {
        Ok(ToleranceVerdict::WithinTolerance {
            max_delta,
            mismatches,
        })
    } else {
        Ok(ToleranceVerdict::Mismatch {
            max_delta,
            mismatches,
        })
    }
}

/// `challenge_id` canónico de `AuditChallenge`:
/// `BLAKE3("MOEV-AUDIT-CHAL-1" || receipt_hash || acusado || retador || created_ts)`.
///
/// Se incluye en el certificado `AUDC1` para que un verificador externo lo
/// recalcule sin confiar en el emisor.
#[must_use]
pub fn challenge_id_for(
    receipt_hash: [u8; 32],
    accused_node_id: u64,
    challenger_node_id: u64,
    created_ts_secs: u64,
) -> [u8; 32] {
    let mut h = Hasher::new();
    h.update(CHALLENGE_DOMAIN);
    h.update(&receipt_hash);
    h.update(&accused_node_id.to_le_bytes());
    h.update(&challenger_node_id.to_le_bytes());
    h.update(&created_ts_secs.to_le_bytes());
    *h.finalize().as_bytes()
}

/// Desafío de auditoría firmado con Ed25519 (`verify_strict`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditChallenge {
    pub challenge_id: [u8; 32],
    pub receipt_hash: [u8; 32],
    pub accused_node_id: u64,
    pub challenger_node_id: u64,
    pub receipt_ts_secs: u64,
    pub created_ts_secs: u64,
    pub sig: [u8; 64],
}

impl AuditChallenge {
    fn sign_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(CHALLENGE_DOMAIN.len() + 96);
        out.extend_from_slice(CHALLENGE_DOMAIN);
        out.extend_from_slice(&self.challenge_id);
        out.extend_from_slice(&self.receipt_hash);
        out.extend_from_slice(&self.accused_node_id.to_le_bytes());
        out.extend_from_slice(&self.challenger_node_id.to_le_bytes());
        out.extend_from_slice(&self.receipt_ts_secs.to_le_bytes());
        out.extend_from_slice(&self.created_ts_secs.to_le_bytes());
        out
    }

    /// Crea y firma un desafío comprobando disjunción y ventana `T_fraude = 24 h`.
    ///
    /// # Errors
    /// [`AuditError::NotDisjoint`] si el retador se audita a sí mismo;
    /// [`AuditError::WindowExpired`] si `created_ts_secs > receipt_ts_secs + T_FRAUDE_SECS`.
    pub fn sign(
        receipt_hash: [u8; 32],
        accused_node_id: u64,
        challenger_node_id: u64,
        receipt_ts_secs: u64,
        created_ts_secs: u64,
        key: &SigningKey,
    ) -> Result<Self, AuditError> {
        if accused_node_id == challenger_node_id {
            return Err(AuditError::NotDisjoint(challenger_node_id));
        }
        if !FraudWindow::can_challenge(receipt_ts_secs, created_ts_secs) {
            return Err(AuditError::WindowExpired);
        }
        let mut c = Self {
            challenge_id: challenge_id_for(
                receipt_hash,
                accused_node_id,
                challenger_node_id,
                created_ts_secs,
            ),
            receipt_hash,
            accused_node_id,
            challenger_node_id,
            receipt_ts_secs,
            created_ts_secs,
            sig: [0_u8; 64],
        };
        c.sig = key.sign(&c.sign_bytes()).to_bytes();
        Ok(c)
    }

    /// Verifica estrictamente la firma Ed25519, disjunción y ventana de fraude.
    ///
    /// # Errors
    /// Devuelve [`AuditError`] si cualquier invariante falla.
    pub fn verify(&self, vk: &VerifyingKey, now_ts_secs: u64) -> Result<(), AuditError> {
        if self.accused_node_id == self.challenger_node_id {
            return Err(AuditError::NotDisjoint(self.challenger_node_id));
        }
        if !FraudWindow::can_challenge(self.receipt_ts_secs, now_ts_secs) {
            return Err(AuditError::WindowExpired);
        }
        self.verify_signature(vk)
    }

    /// Verifica solo la firma Ed25519 (`verify_strict`) sobre los campos
    /// canónicos; lo usa el replay `AUCH1` tras comprobar ventana y
    /// disjunción con `created_ts_secs`, sin reexigir la ventana a `now`.
    fn verify_signature(&self, vk: &VerifyingKey) -> Result<(), AuditError> {
        let sig = Signature::from_bytes(&self.sig);
        vk.verify_strict(&self.sign_bytes(), &sig)
            .map_err(|_| AuditError::BadSignature)
    }
}

/// Resultado firmado por un auditor externo disjunto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerdictKind {
    Valid = 0,
    FraudAttributed = 1,
    MismatchUnattributed = 2,
}

impl VerdictKind {
    #[must_use]
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Valid),
            1 => Some(Self::FraudAttributed),
            2 => Some(Self::MismatchUnattributed),
            _ => None,
        }
    }
}

/// Veredicto de auditoría firmado Ed25519.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditVerdict {
    pub challenge_id: [u8; 32],
    pub accused_node_id: u64,
    pub auditor_node_id: u64,
    pub kind: VerdictKind,
    pub max_delta: u8,
    pub ts_secs: u64,
    pub sig: [u8; 64],
}

impl AuditVerdict {
    fn sign_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(VERDICT_DOMAIN.len() + 64);
        out.extend_from_slice(VERDICT_DOMAIN);
        out.extend_from_slice(&self.challenge_id);
        out.extend_from_slice(&self.accused_node_id.to_le_bytes());
        out.extend_from_slice(&self.auditor_node_id.to_le_bytes());
        out.push(self.kind as u8);
        out.push(self.max_delta);
        out.extend_from_slice(&self.ts_secs.to_le_bytes());
        out
    }

    /// Emite y firma un veredicto rechazando auto-auditoría (`S-29`).
    ///
    /// # Errors
    /// [`AuditError::NotDisjoint`] si `accused_node_id == auditor_node_id`.
    pub fn sign(
        challenge_id: [u8; 32],
        accused_node_id: u64,
        auditor_node_id: u64,
        kind: VerdictKind,
        max_delta: u8,
        ts_secs: u64,
        key: &SigningKey,
    ) -> Result<Self, AuditError> {
        if accused_node_id == auditor_node_id {
            return Err(AuditError::NotDisjoint(auditor_node_id));
        }
        let mut v = Self {
            challenge_id,
            accused_node_id,
            auditor_node_id,
            kind,
            max_delta,
            ts_secs,
            sig: [0_u8; 64],
        };
        v.sig = key.sign(&v.sign_bytes()).to_bytes();
        Ok(v)
    }

    /// Verifica firma estricta Ed25519 y disjunción del auditor.
    ///
    /// # Errors
    /// [`AuditError::NotDisjoint`] o [`AuditError::BadSignature`].
    pub fn verify(&self, vk: &VerifyingKey) -> Result<(), AuditError> {
        if self.accused_node_id == self.auditor_node_id {
            return Err(AuditError::NotDisjoint(self.auditor_node_id));
        }
        let sig = Signature::from_bytes(&self.sig);
        vk.verify_strict(&self.sign_bytes(), &sig)
            .map_err(|_| AuditError::BadSignature)
    }
}

/// Ventana temporal de fraude y desbloqueo de fianza (`S-18`, `S-28`).
pub struct FraudWindow;

impl FraudWindow {
    /// `true` si `receipt_ts <= now_ts <= receipt_ts + T_FRAUDE_SECS` (24 h).
    #[must_use]
    pub const fn can_challenge(receipt_ts_secs: u64, now_ts_secs: u64) -> bool {
        now_ts_secs >= receipt_ts_secs
            && now_ts_secs <= receipt_ts_secs.saturating_add(T_FRAUDE_SECS)
    }

    /// `true` solo cuando la ventana de `T_FRAUDE_SECS` (24 h) venció
    /// estrictamente (`now > last_activity + T`). En el borde exacto aún se
    /// admite un desafío (`can_challenge` es inclusivo), así que la fianza no
    /// se libera hasta un segundo después (`iter-87`, `MUT-E3b`).
    #[must_use]
    pub const fn can_release_bond(last_activity_ts_secs: u64, now_ts_secs: u64) -> bool {
        now_ts_secs > last_activity_ts_secs.saturating_add(T_FRAUDE_SECS)
    }
}

/// Estado de fianza de un nodo en custodia (`EscrowLedger`, `S-18` / `S-31`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BondAccount {
    pub balance_milli: u64,
    pub verified_stages: u64,
    pub unattributed_strikes: u8,
    pub frozen: bool,
    pub last_activity_ts_secs: u64,
}

/// Acción resultante de aplicar un veredicto a [`EscrowLedger`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlashOutcome {
    NoAction,
    GraceRecorded {
        strikes: u8,
    },
    FrozenPendingCommittee {
        strikes: u8,
    },
    Slashed {
        amount_milli: u64,
        auditor_reward_milli: u64,
        whistleblower_reward_milli: u64,
        burned_milli: u64,
    },
}

/// Libro contable entero de fianzas y slashing (cero inflación).
#[derive(Debug, Default)]
pub struct EscrowLedger {
    accounts: BTreeMap<u64, BondAccount>,
    /// Veredictos ya aplicados `(challenge_id, auditor_node_id)` (`iter-63`, anti-replay).
    seen_verdicts: std::collections::BTreeSet<([u8; 32], u64)>,
    /// Registro opcional de claves públicas de auditores autorizados (`iter-63`).
    auditor_keys: BTreeMap<u64, VerifyingKey>,
    /// Total quemado / retenido en el fondo de seguridad.
    pub burned_total_milli: u64,
}

impl EscrowLedger {
    /// Registra la clave pública verificada de un auditor autorizado (`iter-63`).
    pub fn register_auditor(&mut self, node_id: u64, vk: VerifyingKey) {
        self.auditor_keys.insert(node_id, vk);
    }

    /// Exonera/descongela una cuenta tras revisión del comité (`iter-63`).
    pub fn unfreeze_by_committee(&mut self, node_id: u64) -> bool {
        let Some(acct) = self.accounts.get_mut(&node_id) else {
            return false;
        };
        if !acct.frozen {
            return false;
        }
        acct.frozen = false;
        acct.unattributed_strikes = 0;
        true
    }

    /// Deposita fianza para `node_id`.
    pub fn deposit(&mut self, node_id: u64, amount_milli: u64, ts_secs: u64) {
        let acct = self.accounts.entry(node_id).or_default();
        acct.balance_milli = acct.balance_milli.saturating_add(amount_milli);
        acct.last_activity_ts_secs = acct.last_activity_ts_secs.max(ts_secs);
    }

    /// Incrementa etapas verificadas (determina la gracia `< 50` de `S-31`).
    pub fn record_verified_stage(&mut self, node_id: u64, ts_secs: u64) {
        let acct = self.accounts.entry(node_id).or_default();
        acct.verified_stages = acct.verified_stages.saturating_add(1);
        acct.last_activity_ts_secs = acct.last_activity_ts_secs.max(ts_secs);
    }

    /// Lee el estado actual de la fianza de un nodo.
    #[must_use]
    pub fn account(&self, node_id: u64) -> BondAccount {
        self.accounts.get(&node_id).copied().unwrap_or_default()
    }

    /// Aplica un veredicto firmado respetando `S-18` y gracia `S-31`
    /// (reparto histórico 20 % auditor / 80 % quemado, sin delator).
    ///
    /// Conservación exacta en `Slashed`: `auditor_reward_milli +
    /// whistleblower_reward_milli + burned_milli == amount_milli`.
    ///
    /// # Errors
    /// [`AuditError::BadSignature`], [`AuditError::NotDisjoint`], o
    /// [`AuditError::WindowExpired`] si está fuera de `T_fraude`.
    pub fn apply_verdict(
        &mut self,
        verdict: &AuditVerdict,
        auditor_vk: &VerifyingKey,
        receipt_ts_secs: u64,
        slash_fraction_mille: u32,
    ) -> Result<SlashOutcome, AuditError> {
        self.apply_verdict_with_bounty(
            verdict,
            auditor_vk,
            receipt_ts_secs,
            slash_fraction_mille,
            None,
            BountyPolicy::LEGACY,
        )
    }

    /// Aplica un veredicto firmado con reparto de bounty explícito (`iter-85`,
    /// `MUT-E1`). Si `challenger_node_id` es `Some`, el delator debe ser
    /// disjunto del acusado y del auditor y recibe `bounty.whistleblower_mille`
    /// del importe slasheado; el resto se reparte entre auditor y quema con
    /// conservación exacta (el polvo de redondeo va a quema).
    ///
    /// # Errors
    /// Además de las de [`Self::apply_verdict`], devuelve
    /// [`AuditError::BadBountyPolicy`] si las fracciones no suman 1.000‰ y
    /// [`AuditError::NotDisjoint`] si el delator coincide con acusado/auditor.
    ///
    /// # Seguridad (`iter-70`, P0)
    /// Falla cerrado si `self.auditor_keys` está vacío (nunca acepta un
    /// veredicto auto-firmado sin registro previo) y actualiza
    /// `last_activity_ts_secs` del auditor al acreditar recompensa.
    pub fn apply_verdict_with_bounty(
        &mut self,
        verdict: &AuditVerdict,
        auditor_vk: &VerifyingKey,
        receipt_ts_secs: u64,
        slash_fraction_mille: u32,
        challenger_node_id: Option<u64>,
        bounty: BountyPolicy,
    ) -> Result<SlashOutcome, AuditError> {
        if !bounty.conserves() {
            return Err(AuditError::BadBountyPolicy);
        }
        if let Some(ch) = challenger_node_id {
            if ch == verdict.accused_node_id || ch == verdict.auditor_node_id {
                return Err(AuditError::NotDisjoint(ch));
            }
        }
        let Some(expected_vk) = self.auditor_keys.get(&verdict.auditor_node_id) else {
            return Err(AuditError::BadSignature);
        };
        if expected_vk.as_bytes() != auditor_vk.as_bytes() {
            return Err(AuditError::BadSignature);
        }
        verdict.verify(auditor_vk)?;
        if !FraudWindow::can_challenge(receipt_ts_secs, verdict.ts_secs) {
            return Err(AuditError::WindowExpired);
        }
        // iter-66: comprobar existencia del acusado ANTES de insertar en
        // `seen_verdicts` para evitar envenenamiento de deduplicación.
        if !self.accounts.contains_key(&verdict.accused_node_id) {
            return Ok(SlashOutcome::NoAction);
        }
        // iter-63 (P0 anti-replay / double-slash): un mismo auditor solo puede
        // puntuar una vez por `challenge_id`.
        if !self
            .seen_verdicts
            .insert((verdict.challenge_id, verdict.auditor_node_id))
        {
            return Err(AuditError::BadSignature);
        }
        let Some(acct) = self.accounts.get_mut(&verdict.accused_node_id) else {
            return Ok(SlashOutcome::NoAction);
        };
        acct.last_activity_ts_secs = acct.last_activity_ts_secs.max(verdict.ts_secs);
        match verdict.kind {
            VerdictKind::Valid => {
                acct.verified_stages = acct.verified_stages.saturating_add(1);
                Ok(SlashOutcome::NoAction)
            }
            VerdictKind::MismatchUnattributed => {
                if acct.verified_stages < GRACE_VERIFIED_STAGES {
                    acct.unattributed_strikes = acct.unattributed_strikes.saturating_add(1);
                    if acct.unattributed_strikes >= MAX_UNATTRIBUTED_STRIKES {
                        acct.frozen = true;
                        Ok(SlashOutcome::FrozenPendingCommittee {
                            strikes: acct.unattributed_strikes,
                        })
                    } else {
                        Ok(SlashOutcome::GraceRecorded {
                            strikes: acct.unattributed_strikes,
                        })
                    }
                } else {
                    acct.frozen = true;
                    Ok(SlashOutcome::FrozenPendingCommittee {
                        strikes: acct.unattributed_strikes.saturating_add(1),
                    })
                }
            }
            VerdictKind::FraudAttributed => {
                let frac = u128::from(slash_fraction_mille.min(1_000));
                let amount_milli = u64::try_from(u128::from(acct.balance_milli) * frac / 1_000)
                    .unwrap_or(acct.balance_milli)
                    .min(acct.balance_milli);
                acct.balance_milli -= amount_milli;
                acct.frozen = true;
                let share = |mille: u32| -> u64 {
                    u64::try_from(u128::from(amount_milli) * u128::from(mille.min(1_000)) / 1_000)
                        .unwrap_or(amount_milli)
                        .min(amount_milli)
                };
                let auditor_reward_milli = share(bounty.auditor_mille);
                let whistleblower_reward_milli = if challenger_node_id.is_some() {
                    share(bounty.whistleblower_mille)
                } else {
                    0
                };
                let burned_milli = amount_milli
                    .saturating_sub(auditor_reward_milli)
                    .saturating_sub(whistleblower_reward_milli);
                self.burned_total_milli = self.burned_total_milli.saturating_add(burned_milli);
                let aud = self.accounts.entry(verdict.auditor_node_id).or_default();
                aud.balance_milli = aud.balance_milli.saturating_add(auditor_reward_milli);
                aud.last_activity_ts_secs = aud.last_activity_ts_secs.max(verdict.ts_secs);
                if let Some(ch) = challenger_node_id {
                    let wb = self.accounts.entry(ch).or_default();
                    wb.balance_milli = wb.balance_milli.saturating_add(whistleblower_reward_milli);
                    wb.last_activity_ts_secs = wb.last_activity_ts_secs.max(verdict.ts_secs);
                }
                Ok(SlashOutcome::Slashed {
                    amount_milli,
                    auditor_reward_milli,
                    whistleblower_reward_milli,
                    burned_milli,
                })
            }
        }
    }

    /// Libera fianza si no está congelada y venció `T_fraude` (`24 h`).
    ///
    /// # Errors
    /// [`AuditError::BondLocked`] si está congelada o dentro de la ventana de 24 h;
    /// [`AuditError::InsufficientBond`] si `amount_milli > balance_milli`.
    pub fn release_if_unlocked(
        &mut self,
        node_id: u64,
        amount_milli: u64,
        now_ts_secs: u64,
    ) -> Result<u64, AuditError> {
        let Some(acct) = self.accounts.get_mut(&node_id) else {
            return Err(AuditError::InsufficientBond {
                have_milli: 0,
                needed_milli: amount_milli,
            });
        };
        if acct.frozen || !FraudWindow::can_release_bond(acct.last_activity_ts_secs, now_ts_secs) {
            return Err(AuditError::BondLocked);
        }
        if acct.balance_milli < amount_milli {
            return Err(AuditError::InsufficientBond {
                have_milli: acct.balance_milli,
                needed_milli: amount_milli,
            });
        }
        acct.balance_milli -= amount_milli;
        Ok(acct.balance_milli)
    }
}

/// Registro binario canónico `AUCH1` para `SessionLog kind = 15`
/// (`KIND_AUDIT_CHALLENGE`, `iter-87`, `MUT-E3a`).
///
/// Persiste la evidencia de un desafío aceptado para que sobreviva reinicios:
/// deduplicación por `challenge_id`, congelación de retirada del acusado y
/// resolución `FraudAttributed` dentro de la ventana de 24 h desde `seen_at`.
/// Incluye pubkey del firmante y firma Ed25519 para que el replay verifique
/// el desafío sin confiar solo en campos canónicos (`iter-87`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuditChallengeRecord {
    pub challenge_id: [u8; 32],
    pub receipt_hash: [u8; 32],
    pub accused_node_id: u64,
    pub challenger_node_id: u64,
    pub receipt_ts_secs: u64,
    pub created_ts_secs: u64,
    pub seen_at_secs: u64,
    pub challenger_pubkey: [u8; 32],
    pub sig: [u8; 64],
}

impl AuditChallengeRecord {
    fn validate(&self) -> Result<(), AuditError> {
        if self.accused_node_id == self.challenger_node_id {
            return Err(AuditError::NotDisjoint(self.challenger_node_id));
        }
        if self.challenge_id
            != challenge_id_for(
                self.receipt_hash,
                self.accused_node_id,
                self.challenger_node_id,
                self.created_ts_secs,
            )
        {
            return Err(AuditError::BadRecord("AUCH1 challenge_id no canónico"));
        }
        if !FraudWindow::can_challenge(self.receipt_ts_secs, self.created_ts_secs) {
            return Err(AuditError::WindowExpired);
        }
        let vk = VerifyingKey::from_bytes(&self.challenger_pubkey)
            .map_err(|_| AuditError::BadSignature)?;
        let challenge = AuditChallenge {
            challenge_id: self.challenge_id,
            receipt_hash: self.receipt_hash,
            accused_node_id: self.accused_node_id,
            challenger_node_id: self.challenger_node_id,
            receipt_ts_secs: self.receipt_ts_secs,
            created_ts_secs: self.created_ts_secs,
            sig: self.sig,
        };
        challenge.verify_signature(&vk)
    }

    /// Codifica exactamente `5 + 32×2 + 8×5 + 32 + 64 = 205` bytes little-endian.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(AUDIT_CHALLENGE_BYTES);
        out.extend_from_slice(AUDIT_CHALLENGE_MAGIC);
        out.extend_from_slice(&self.challenge_id);
        out.extend_from_slice(&self.receipt_hash);
        out.extend_from_slice(&self.accused_node_id.to_le_bytes());
        out.extend_from_slice(&self.challenger_node_id.to_le_bytes());
        out.extend_from_slice(&self.receipt_ts_secs.to_le_bytes());
        out.extend_from_slice(&self.created_ts_secs.to_le_bytes());
        out.extend_from_slice(&self.seen_at_secs.to_le_bytes());
        out.extend_from_slice(&self.challenger_pubkey);
        out.extend_from_slice(&self.sig);
        out
    }

    /// Decodifica estrictamente (longitud exacta, magia, `challenge_id`
    /// canónico, disjunción, ventana de fraude y firma Ed25519 del retador).
    ///
    /// # Errors
    /// [`AuditError::BadRecord`], [`AuditError::NotDisjoint`],
    /// [`AuditError::WindowExpired`] o [`AuditError::BadSignature`].
    pub fn decode_strict(buf: &[u8]) -> Result<Self, AuditError> {
        if buf.len() != AUDIT_CHALLENGE_BYTES {
            return Err(AuditError::BadRecord("AUCH1 longitud != 205 B"));
        }
        if &buf[..5] != AUDIT_CHALLENGE_MAGIC {
            return Err(AuditError::BadRecord("magia != AUCH1"));
        }
        let u64_at = |off: usize| -> Result<u64, AuditError> {
            let arr: [u8; 8] = buf[off..off + 8]
                .try_into()
                .map_err(|_| AuditError::BadRecord("AUCH1 truncado"))?;
            Ok(u64::from_le_bytes(arr))
        };
        let mut challenge_id = [0_u8; 32];
        challenge_id.copy_from_slice(&buf[5..37]);
        let mut receipt_hash = [0_u8; 32];
        receipt_hash.copy_from_slice(&buf[37..69]);
        let mut challenger_pubkey = [0_u8; 32];
        challenger_pubkey.copy_from_slice(&buf[109..141]);
        let mut sig = [0_u8; 64];
        sig.copy_from_slice(&buf[141..205]);
        let rec = Self {
            challenge_id,
            receipt_hash,
            accused_node_id: u64_at(69)?,
            challenger_node_id: u64_at(77)?,
            receipt_ts_secs: u64_at(85)?,
            created_ts_secs: u64_at(93)?,
            seen_at_secs: u64_at(101)?,
            challenger_pubkey,
            sig,
        };
        rec.validate()?;
        Ok(rec)
    }
}

/// Reclamo firmado de delator (`DELA1` / `DelaV1`, `SessionLog kind = 16`,
/// `iter-92`, `MUT-E7`).
///
/// Impide el cobro de bounty por delatores autodeclarados: exige firma
/// Ed25519 estricta del nodo delator, registro previo (nunca anónimo),
/// disjunción respecto al acusado y a los auditores, y unicidad por
/// `challenge_id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelatorClaim {
    pub challenge_id: [u8; 32],
    pub delator_node_id: u64,
    pub delator_pubkey: [u8; 32],
    pub evidence: Vec<u8>,
    pub ts_secs: u64,
    pub sig: [u8; 64],
}

/// Alias público de [`DelatorClaim`] conforme a la nomenclatura de `ADR-037`.
pub type DelaV1 = DelatorClaim;

impl DelatorClaim {
    /// Bytes canónicos firmados (separación de dominio `MOEV-DELA-V1`).
    #[must_use]
    pub fn signing_bytes(
        challenge_id: [u8; 32],
        delator_node_id: u64,
        delator_pubkey: [u8; 32],
        evidence: &[u8],
        ts_secs: u64,
    ) -> Vec<u8> {
        let mut msg =
            Vec::with_capacity(DELATOR_DOMAIN.len() + 32 + 8 + 32 + 2 + evidence.len() + 8);
        msg.extend_from_slice(DELATOR_DOMAIN);
        msg.extend_from_slice(&challenge_id);
        msg.extend_from_slice(&delator_node_id.to_le_bytes());
        msg.extend_from_slice(&delator_pubkey);
        let ev_len = u16::try_from(evidence.len()).unwrap_or(u16::MAX);
        msg.extend_from_slice(&ev_len.to_le_bytes());
        msg.extend_from_slice(evidence);
        msg.extend_from_slice(&ts_secs.to_le_bytes());
        msg
    }

    /// Construye y firma un reclamo `DELA1`.
    ///
    /// # Errors
    /// [`AuditError::BadRecord`] si `delator_node_id` está reservado o
    /// `evidence` excede [`MAX_DELATOR_EVIDENCE_BYTES`].
    pub fn sign(
        challenge_id: [u8; 32],
        delator_node_id: u64,
        evidence: Vec<u8>,
        ts_secs: u64,
        key: &SigningKey,
    ) -> Result<Self, AuditError> {
        if delator_node_id == 0 || delator_node_id == SAMPLING_CHALLENGER_ID {
            return Err(AuditError::BadRecord("DELA1 delator_node_id reservado"));
        }
        if evidence.len() > MAX_DELATOR_EVIDENCE_BYTES {
            return Err(AuditError::BadRecord("DELA1 evidencia excede límite"));
        }
        let delator_pubkey = key.verifying_key().to_bytes();
        let msg = Self::signing_bytes(
            challenge_id,
            delator_node_id,
            delator_pubkey,
            &evidence,
            ts_secs,
        );
        let sig = key.sign(&msg).to_bytes();
        Ok(Self {
            challenge_id,
            delator_node_id,
            delator_pubkey,
            evidence,
            ts_secs,
            sig,
        })
    }

    /// Verifica identidad y firma Ed25519 estricta contra `expected_vk`.
    ///
    /// # Errors
    /// [`AuditError::BadRecord`] o [`AuditError::BadSignature`].
    pub fn verify_signature(&self, expected_vk: &VerifyingKey) -> Result<(), AuditError> {
        if self.delator_node_id == 0 || self.delator_node_id == SAMPLING_CHALLENGER_ID {
            return Err(AuditError::BadRecord("DELA1 delator_node_id reservado"));
        }
        if self.evidence.len() > MAX_DELATOR_EVIDENCE_BYTES {
            return Err(AuditError::BadRecord("DELA1 evidencia excede límite"));
        }
        if expected_vk.to_bytes() != self.delator_pubkey {
            return Err(AuditError::BadSignature);
        }
        let msg = Self::signing_bytes(
            self.challenge_id,
            self.delator_node_id,
            self.delator_pubkey,
            &self.evidence,
            self.ts_secs,
        );
        let sig = Signature::from_bytes(&self.sig);
        expected_vk
            .verify_strict(&msg, &sig)
            .map_err(|_| AuditError::BadSignature)
    }

    /// Codifica en binario canónico `DELA1`.
    ///
    /// # Errors
    /// [`AuditError::BadRecord`] si la evidencia excede el máximo.
    pub fn encode(&self) -> Result<Vec<u8>, AuditError> {
        if self.evidence.len() > MAX_DELATOR_EVIDENCE_BYTES {
            return Err(AuditError::BadRecord("DELA1 evidencia excede límite"));
        }
        let ev_len = u16::try_from(self.evidence.len())
            .map_err(|_| AuditError::BadRecord("DELA1 longitud evidencia"))?;
        let mut out = Vec::with_capacity(DELATOR_CLAIM_MIN_BYTES + self.evidence.len());
        out.extend_from_slice(DELATOR_CLAIM_MAGIC);
        out.extend_from_slice(&self.challenge_id);
        out.extend_from_slice(&self.delator_node_id.to_le_bytes());
        out.extend_from_slice(&self.delator_pubkey);
        out.extend_from_slice(&self.ts_secs.to_le_bytes());
        out.extend_from_slice(&ev_len.to_le_bytes());
        out.extend_from_slice(&self.evidence);
        out.extend_from_slice(&self.sig);
        Ok(out)
    }

    /// Decodifica estrictamente un `DELA1` y verifica su firma Ed25519.
    ///
    /// # Errors
    /// [`AuditError::BadRecord`] o [`AuditError::BadSignature`].
    pub fn decode_strict(buf: &[u8]) -> Result<Self, AuditError> {
        if buf.len() < DELATOR_CLAIM_MIN_BYTES {
            return Err(AuditError::BadRecord("DELA1 truncado"));
        }
        if &buf[..5] != DELATOR_CLAIM_MAGIC {
            return Err(AuditError::BadRecord("magia != DELA1"));
        }
        let ev_len = u16::from_le_bytes([buf[85], buf[86]]) as usize;
        if ev_len > MAX_DELATOR_EVIDENCE_BYTES {
            return Err(AuditError::BadRecord("DELA1 evidencia excede límite"));
        }
        let expected_len = DELATOR_CLAIM_MIN_BYTES + ev_len;
        if buf.len() != expected_len {
            return Err(AuditError::BadRecord("DELA1 longitud no exacta"));
        }
        let mut challenge_id = [0_u8; 32];
        challenge_id.copy_from_slice(&buf[5..37]);
        let delator_node_id = u64::from_le_bytes(
            buf[37..45]
                .try_into()
                .map_err(|_| AuditError::BadRecord("DELA1 node_id"))?,
        );
        let mut delator_pubkey = [0_u8; 32];
        delator_pubkey.copy_from_slice(&buf[45..77]);
        let ts_secs = u64::from_le_bytes(
            buf[77..85]
                .try_into()
                .map_err(|_| AuditError::BadRecord("DELA1 ts_secs"))?,
        );
        let ev_end = 87 + ev_len;
        let evidence = buf[87..ev_end].to_vec();
        let mut sig = [0_u8; 64];
        sig.copy_from_slice(&buf[ev_end..ev_end + 64]);
        let rec = Self {
            challenge_id,
            delator_node_id,
            delator_pubkey,
            evidence,
            ts_secs,
            sig,
        };
        let vk =
            VerifyingKey::from_bytes(&rec.delator_pubkey).map_err(|_| AuditError::BadSignature)?;
        rec.verify_signature(&vk)?;
        Ok(rec)
    }
}

/// Comprueba elegibilidad completa de un reclamo `DELA1` (`MUT-E7`):
/// firma Ed25519 estricta, no auto-reporte del acusado, no colusión con
/// auditores y ausencia de doble reclamo sobre el mismo `challenge_id`.
///
/// # Errors
/// [`AuditError::BadSignature`], [`AuditError::NotDisjoint`] o
/// [`AuditError::BadRecord`].
pub fn verify_delator_eligibility(
    claim: &DelatorClaim,
    expected_vk: &VerifyingKey,
    accused_node_id: u64,
    auditor_ids: &BTreeSet<u64>,
    already_claimed: bool,
) -> Result<(), AuditError> {
    claim.verify_signature(expected_vk)?;
    if claim.delator_node_id == accused_node_id {
        return Err(AuditError::NotDisjoint(claim.delator_node_id));
    }
    if auditor_ids.contains(&claim.delator_node_id) {
        return Err(AuditError::NotDisjoint(claim.delator_node_id));
    }
    if already_claimed {
        return Err(AuditError::BadRecord("delator ya reclamó este challenge"));
    }
    Ok(())
}

/// Registro binario canónico `AUDV1` para `SessionLog kind = 4` (`KIND_AUDIT_EVENT`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEventRecord {
    pub challenge_id: [u8; 32],
    pub accused_node_id: u64,
    pub auditor_node_id: u64,
    pub kind: VerdictKind,
    pub max_delta: u8,
    pub ts_secs: u64,
    pub sig: [u8; 64],
}

impl AuditEventRecord {
    /// Codifica exactamente `5 + 32 + 8 + 8 + 1 + 1 + 8 + 64 = 127` bytes.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(127);
        out.extend_from_slice(AUDIT_RECORD_MAGIC);
        out.extend_from_slice(&self.challenge_id);
        out.extend_from_slice(&self.accused_node_id.to_le_bytes());
        out.extend_from_slice(&self.auditor_node_id.to_le_bytes());
        out.push(self.kind as u8);
        out.push(self.max_delta);
        out.extend_from_slice(&self.ts_secs.to_le_bytes());
        out.extend_from_slice(&self.sig);
        out
    }

    /// Decodifica estrictamente (sin bytes sobrantes).
    ///
    /// # Errors
    /// [`AuditError::BadRecord`] si longitud, magia o `kind` son inválidos.
    pub fn decode_strict(buf: &[u8]) -> Result<Self, AuditError> {
        if buf.len() != 127 {
            return Err(AuditError::BadRecord("longitud != 127 B"));
        }
        if &buf[..5] != AUDIT_RECORD_MAGIC {
            return Err(AuditError::BadRecord("magia != AUDV1"));
        }
        let mut challenge_id = [0_u8; 32];
        challenge_id.copy_from_slice(&buf[5..37]);
        let accused_arr: [u8; 8] = buf[37..45]
            .try_into()
            .map_err(|_| AuditError::BadRecord("accused_node_id"))?;
        let auditor_arr: [u8; 8] = buf[45..53]
            .try_into()
            .map_err(|_| AuditError::BadRecord("auditor_node_id"))?;
        let accused_node_id = u64::from_le_bytes(accused_arr);
        let auditor_node_id = u64::from_le_bytes(auditor_arr);
        let kind = VerdictKind::from_u8(buf[53]).ok_or(AuditError::BadRecord("kind inválido"))?;
        let max_delta = buf[54];
        let ts_arr: [u8; 8] = buf[55..63]
            .try_into()
            .map_err(|_| AuditError::BadRecord("ts_secs"))?;
        let ts_secs = u64::from_le_bytes(ts_arr);
        let mut sig = [0_u8; 64];
        sig.copy_from_slice(&buf[63..127]);
        Ok(Self {
            challenge_id,
            accused_node_id,
            auditor_node_id,
            kind,
            max_delta,
            ts_secs,
            sig,
        })
    }
}

/// Certificado agregado de verificación (`AUDC1`, `ADR-027`, `iter-76`).
///
/// Agrega `≥ 2` veredictos `Valid` de auditores **distintos** y disjuntos
/// sobre el mismo `receipt_hash`. Es la prueba que un nodo rico puede
/// presentar (compliance, seguro, reputación) de que `N` auditores externos
/// verificaron su receipt. El verificador solo hace hash + firma Ed25519 +
/// Merkle: no recomputa el modelo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditCertificate {
    /// Hash del receipt auditado.
    pub receipt_hash: [u8; 32],
    /// Nodo acusado/auditado (dueño del receipt).
    pub accused_node_id: u64,
    /// Nodo que abrió el desafío.
    pub challenger_node_id: u64,
    /// Marca del desafío (la del `AuditChallenge` original).
    pub created_ts_secs: u64,
    /// Veredictos `Valid` firmados por auditores distintos.
    pub verdicts: Vec<AuditVerdict>,
}

impl AuditCertificate {
    /// `challenge_id` canónico derivado de los campos del certificado.
    #[must_use]
    pub fn challenge_id(&self) -> [u8; 32] {
        challenge_id_for(
            self.receipt_hash,
            self.accused_node_id,
            self.challenger_node_id,
            self.created_ts_secs,
        )
    }

    /// Identificador estable del certificado: `BLAKE3(encode())` (anti-replay).
    #[must_use]
    pub fn certificate_id(&self) -> [u8; 32] {
        *blake3::hash(&self.encode()).as_bytes()
    }

    /// Verifica el certificado contra claves de auditor registradas.
    ///
    /// Exige `threshold.max(AUDIT_CERT_MIN_AUDITORS)` auditores distintos,
    /// todos con veredicto `Valid`, misma sesión (`challenge_id` y acusado),
    /// sin auto-auditoría, uno solo por `auditor_node_id` y firma Ed25519
    /// estricta. Devuelve el número de auditores válidos.
    ///
    /// # Errors
    /// [`AuditError::BadRecord`] si excede el máximo de veredictos o un
    /// veredicto no coincide con el certificado; [`AuditError::CertificateNotClean`]
    /// si algún veredicto no es `Valid`; [`AuditError::DuplicateAuditor`] si un
    /// auditor repite; [`AuditError::UnknownAuditor`] si falta su clave;
    /// [`AuditError::NotDisjoint`] o [`AuditError::BadSignature`] si la firma o
    /// disjunción falla; [`AuditError::CertificateThreshold`] si no se alcanza
    /// el umbral efectivo.
    pub fn verify(
        &self,
        auditor_keys: &BTreeMap<u64, VerifyingKey>,
        threshold: usize,
    ) -> Result<usize, AuditError> {
        if self.verdicts.len() > MAX_CERT_VERDICTS {
            return Err(AuditError::BadRecord("demasiados veredictos en AUDC1"));
        }
        let needed = threshold.max(AUDIT_CERT_MIN_AUDITORS);
        let expected = self.challenge_id();
        let mut seen = BTreeSet::new();
        for verdict in &self.verdicts {
            if verdict.kind != VerdictKind::Valid {
                return Err(AuditError::CertificateNotClean);
            }
            if verdict.challenge_id != expected || verdict.accused_node_id != self.accused_node_id {
                return Err(AuditError::BadRecord(
                    "veredicto no coincide con el certificado",
                ));
            }
            if !seen.insert(verdict.auditor_node_id) {
                return Err(AuditError::DuplicateAuditor(verdict.auditor_node_id));
            }
            let Some(vk) = auditor_keys.get(&verdict.auditor_node_id) else {
                return Err(AuditError::UnknownAuditor(verdict.auditor_node_id));
            };
            verdict.verify(vk)?;
        }
        if seen.len() < needed {
            return Err(AuditError::CertificateThreshold {
                needed,
                valid: seen.len(),
            });
        }
        Ok(seen.len())
    }

    /// Codifica `AUDC1` canónico:
    /// `[AUDC1][receipt 32][acusado 8][retador 8][ts 8][count u16][veredictos × 122]`.
    /// Los veredictos se limitan a [`MAX_CERT_VERDICTS`] para que la salida sea
    /// siempre decodificable por [`Self::decode_strict`].
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let n = self.verdicts.len().min(MAX_CERT_VERDICTS);
        let count = u16::try_from(n).unwrap_or(u16::MAX);
        let mut out = Vec::with_capacity(CERT_HEADER_BYTES + n * CERT_VERDICT_BYTES);
        out.extend_from_slice(AUDIT_CERT_MAGIC);
        out.extend_from_slice(&self.receipt_hash);
        out.extend_from_slice(&self.accused_node_id.to_le_bytes());
        out.extend_from_slice(&self.challenger_node_id.to_le_bytes());
        out.extend_from_slice(&self.created_ts_secs.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        for verdict in self.verdicts.iter().take(n) {
            out.extend_from_slice(&verdict.challenge_id);
            out.extend_from_slice(&verdict.accused_node_id.to_le_bytes());
            out.extend_from_slice(&verdict.auditor_node_id.to_le_bytes());
            out.push(verdict.kind as u8);
            out.push(verdict.max_delta);
            out.extend_from_slice(&verdict.ts_secs.to_le_bytes());
            out.extend_from_slice(&verdict.sig);
        }
        out
    }

    /// Decodifica estrictamente un `AUDC1` (sin bytes sobrantes).
    ///
    /// # Errors
    /// [`AuditError::BadRecord`] si la longitud, la magia, la cuenta de
    /// veredictos o el `kind` de algún veredicto son inválidos.
    pub fn decode_strict(buf: &[u8]) -> Result<Self, AuditError> {
        if buf.len() > AUDIT_CERT_MAX_BYTES {
            return Err(AuditError::BadRecord("AUDC1 excede el tamaño máximo"));
        }
        if buf.len() < CERT_HEADER_BYTES {
            return Err(AuditError::BadRecord("AUDC1 truncado"));
        }
        if &buf[..5] != AUDIT_CERT_MAGIC {
            return Err(AuditError::BadRecord("magia != AUDC1"));
        }
        let mut receipt_hash = [0_u8; 32];
        receipt_hash.copy_from_slice(&buf[5..37]);
        let accused_arr: [u8; 8] = buf[37..45]
            .try_into()
            .map_err(|_| AuditError::BadRecord("AUDC1 accused_node_id"))?;
        let challenger_arr: [u8; 8] = buf[45..53]
            .try_into()
            .map_err(|_| AuditError::BadRecord("AUDC1 challenger_node_id"))?;
        let created_arr: [u8; 8] = buf[53..61]
            .try_into()
            .map_err(|_| AuditError::BadRecord("AUDC1 created_ts_secs"))?;
        let count_arr: [u8; 2] = buf[61..63]
            .try_into()
            .map_err(|_| AuditError::BadRecord("AUDC1 count"))?;
        let count = usize::from(u16::from_le_bytes(count_arr));
        if count == 0 {
            return Err(AuditError::BadRecord("AUDC1 sin veredictos"));
        }
        if count > MAX_CERT_VERDICTS {
            return Err(AuditError::BadRecord("AUDC1 excede MAX_CERT_VERDICTS"));
        }
        let expected_len = CERT_HEADER_BYTES + count * CERT_VERDICT_BYTES;
        if buf.len() != expected_len {
            return Err(AuditError::BadRecord(
                "longitud AUDC1 no coincide con count",
            ));
        }
        let mut verdicts = Vec::with_capacity(count);
        for i in 0..count {
            let base = CERT_HEADER_BYTES + i * CERT_VERDICT_BYTES;
            let off = &buf[base..base + CERT_VERDICT_BYTES];
            let mut challenge_id = [0_u8; 32];
            challenge_id.copy_from_slice(&off[..32]);
            let accused_arr: [u8; 8] = off[32..40]
                .try_into()
                .map_err(|_| AuditError::BadRecord("veredicto accused_node_id"))?;
            let auditor_arr: [u8; 8] = off[40..48]
                .try_into()
                .map_err(|_| AuditError::BadRecord("veredicto auditor_node_id"))?;
            let kind = VerdictKind::from_u8(off[48])
                .ok_or(AuditError::BadRecord("veredicto kind inválido"))?;
            let ts_arr: [u8; 8] = off[50..58]
                .try_into()
                .map_err(|_| AuditError::BadRecord("veredicto ts_secs"))?;
            let mut sig = [0_u8; 64];
            sig.copy_from_slice(&off[58..122]);
            verdicts.push(AuditVerdict {
                challenge_id,
                accused_node_id: u64::from_le_bytes(accused_arr),
                auditor_node_id: u64::from_le_bytes(auditor_arr),
                kind,
                max_delta: off[49],
                ts_secs: u64::from_le_bytes(ts_arr),
                sig,
            });
        }
        Ok(Self {
            receipt_hash,
            accused_node_id: u64::from_le_bytes(accused_arr),
            challenger_node_id: u64::from_le_bytes(challenger_arr),
            created_ts_secs: u64::from_le_bytes(created_arr),
            verdicts,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sampling_policy_multiplicadores_s15_y_curva_deteccion() {
        let pol = SamplingPolicy::default();
        assert_eq!(pol.probability_mille(&RiskFactors::default()), 20);
        let max_risk = RiskFactors {
            is_new_node: true,
            low_reputation: true,
            anomaly_mille: 1_000,
            collusion_signal: true,
            high_value_mille: 1_000,
            crisis_mode: true,
        };
        assert_eq!(pol.probability_mille(&max_risk), 500);
        let new_only = RiskFactors {
            is_new_node: true,
            ..RiskFactors::default()
        };
        assert_eq!(pol.probability_mille(&new_only), 80);

        // Prueba empírica (1 - a)^R: R = 100 rondas al 5 % (a = 50‰) → P(escape) = 0.95^100 ≈ 0.59 %.
        let pol_5 = SamplingPolicy {
            p0_mille: 50,
            p_min_mille: 10,
            p_max_mille: 500,
        };
        let mut hits = 0_u32;
        let trials = 2_000_u32;
        for i in 0..trials {
            let beacon = *blake3::hash(&i.to_le_bytes()).as_bytes();
            if pol_5
                .should_audit(&beacon, b"rcpt-1", &RiskFactors::default())
                .0
            {
                hits += 1;
            }
        }
        // Esperado: 100 hits sobre 2000 (tolerancia amplia determinista [60, 145]).
        assert!((60..=145).contains(&hits), "hits fuera de rango: {hits}");
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn oim_colateral_bounty_y_muestreo_estratificado() {
        let oim = OimAuditParams::default();
        assert_eq!(oim.probability_mille(1_000, 0, 0), 1_000);
        assert_eq!(oim.cold_start_probability_mille(0, 1_000, 0), 1_000);
        // Tras 20 tareas de 1 CU, E = 20 CU: p = ceil(2·1·1 / (0,9·20)) = 112‰.
        assert_eq!(oim.cold_start_probability_mille(20, 1_000, 0), 112);
        assert_eq!(oim.cold_start_probability_ppm(20, 1_000, 0), 111_112);
        // A λ=20.000/d la tasa OIM baja de 1‰; ppm conserva 112 ppm.
        assert_eq!(oim.cold_start_probability_ppm(20_000, 1_000, 0), 112);
        assert_eq!(oim.cold_start_probability_mille(20_000, 1_000, 0), 1);
        assert!(oim.deters(112, 1_000, 0, 20_000));
        assert_eq!(oim.required_bond_milli(1_000), 112);
        // Primera tarea: con B=0 no deterra a γ=1,d=0.9; con B=112 mCU sí.
        assert_eq!(oim.cold_start_probability_mille(1, 1_000, 0), 1_000);
        assert!(!oim.deters(1_000, 1_000, 0, 1_000));
        assert!(oim.deters(1_000, 1_000, 112, 1_000));
        assert_eq!(oim.steady_audits_per_day_milli(), 2_223);
        let oim_7d = OimAuditParams {
            window_secs: 7 * 86_400,
            ..OimAuditParams::default()
        };
        assert_eq!(oim_7d.steady_audits_per_day_milli(), 318);
        // Prop 2: f/d <= ε/γ; con ε = 1 %, d = 0,9, γ = 1 → f <= 0,9 %.
        assert!(oim.feasible(9, 10));
        assert!(!oim.feasible(10, 10));
        // Riesgo por valor del recibo: 0 → 0; 40 CU → 40‰; 1.000 CU → 1.000‰.
        assert_eq!(risk_factors_for_value(0).high_value_mille, 0);
        assert_eq!(risk_factors_for_value(40_000).high_value_mille, 40);
        assert_eq!(risk_factors_for_value(1_000_000).high_value_mille, 1_000);
        assert_eq!(risk_factors_for_value(9_000_000).high_value_mille, 1_000);
        let pol = SamplingPolicy::default();
        assert_eq!(pol.probability_mille(&risk_factors_for_value(0)), 20);
        assert_eq!(
            pol.probability_mille(&risk_factors_for_value(1_000_000)),
            30
        );
        // PRF micro: muestras a 500.000 ppm (50 %) → mitad positivas.
        // Miri interpreta BLAKE3 ~100× más lento: 200 muestras bastan para el
        // contraste estadístico y evitan acercarse al timeout de 25 min.
        let trials: u32 = if cfg!(miri) { 200 } else { 10_000 };
        let mut hits = 0_u32;
        for i in 0..trials {
            let beacon = *blake3::hash(&i.to_le_bytes()).as_bytes();
            if pol.should_audit_ppm(&beacon, b"rcpt-ppm", 500_000).0 {
                hits += 1;
            }
        }
        let expected = trials / 2;
        let lo = expected - expected * 15 / 100;
        let hi = expected + expected * 15 / 100;
        assert!((lo..=hi).contains(&hits), "hits ppm: {hits} en {trials}");

        // Estratificación por coste/riesgo: no diluir el estrato pequeño.
        let strata = [
            AuditStratum {
                count: 1_000,
                cost_milli: 950_000,
                risk_mille: 1_000,
            },
            AuditStratum {
                count: 50,
                cost_milli: 50_000,
                risk_mille: 1_000,
            },
        ];
        assert_eq!(allocate_stratified_samples(1, &strata), vec![1, 0]);
        assert_eq!(allocate_stratified_samples(2, &strata), vec![1, 1]);
        assert_eq!(allocate_stratified_samples(10, &strata), vec![9, 1]);
        assert_eq!(allocate_stratified_samples(20, &strata), vec![19, 1]);
        let full = allocate_stratified_samples(5_000, &strata);
        assert_eq!(full, vec![1_000, 50]);
        assert_eq!(full.iter().sum::<u64>(), 1_050);
        let risk = [
            AuditStratum {
                count: 100,
                cost_milli: 10_000,
                risk_mille: 1_000,
            },
            AuditStratum {
                count: 100,
                cost_milli: 10_000,
                risk_mille: 100,
            },
        ];
        let risk_alloc = allocate_stratified_samples(50, &risk);
        assert!(risk_alloc[0] > risk_alloc[1]);
        assert_eq!(risk_alloc.iter().sum::<u64>(), 50);

        // Bounty al delator: 10 % auditor + 10 % delator + 80 % quema.
        let k_aud = SigningKey::from_bytes(&[0x21; 32]);
        let vk_aud = k_aud.verifying_key();
        let mut ledger = EscrowLedger::default();
        ledger.register_auditor(99, vk_aud);
        ledger.deposit(10, 10_000, 1_000);
        let v = AuditVerdict::sign(
            [0x77; 32],
            10,
            99,
            VerdictKind::FraudAttributed,
            5,
            1_500,
            &k_aud,
        )
        .expect("veredicto");
        assert_eq!(
            ledger.apply_verdict_with_bounty(
                &v,
                &vk_aud,
                1_000,
                1_000,
                Some(10),
                BountyPolicy::WHISTLEBLOWER,
            ),
            Err(AuditError::NotDisjoint(10))
        );
        assert_eq!(
            ledger.apply_verdict_with_bounty(
                &v,
                &vk_aud,
                1_000,
                1_000,
                Some(77),
                BountyPolicy {
                    auditor_mille: 100,
                    whistleblower_mille: 100,
                    burned_mille: 700,
                },
            ),
            Err(AuditError::BadBountyPolicy)
        );
        let out = ledger
            .apply_verdict_with_bounty(
                &v,
                &vk_aud,
                1_000,
                1_000,
                Some(77),
                BountyPolicy::WHISTLEBLOWER,
            )
            .expect("slash con delator");
        assert_eq!(
            out,
            SlashOutcome::Slashed {
                amount_milli: 10_000,
                auditor_reward_milli: 1_000,
                whistleblower_reward_milli: 1_000,
                burned_milli: 8_000,
            }
        );
        assert_eq!(ledger.account(99).balance_milli, 1_000);
        assert_eq!(ledger.account(77).balance_milli, 1_000);
        assert_eq!(ledger.burned_total_milli, 8_000);
    }

    #[test]
    fn select_disjoint_auditors_exige_disjuncion_y_homogeneidad() {
        let cands = vec![
            CommitteeCandidate {
                node_id: 1,
                hw_class: HardwareClass::Worker8GB,
                score: 900,
            },
            CommitteeCandidate {
                node_id: 2,
                hw_class: HardwareClass::Worker8GB,
                score: 900,
            },
            CommitteeCandidate {
                node_id: 3,
                hw_class: HardwareClass::Worker8GB,
                score: 900,
            },
            CommitteeCandidate {
                node_id: 4,
                hw_class: HardwareClass::Worker8GB,
                score: 900,
            },
            CommitteeCandidate {
                node_id: 5,
                hw_class: HardwareClass::GpuT4,
                score: 950,
            },
        ];
        let picked =
            select_disjoint_auditors(&cands, &[1], &[2], HardwareClass::Worker8GB, &[0xAA; 32], 0)
                .expect("deben elegirse 3 y 4");
        assert_eq!(picked.len(), 2);
        assert!(picked.contains(&3) && picked.contains(&4));
        assert!(!picked.contains(&5), "GPU no debe auditar CPU");
        assert!(select_disjoint_auditors(
            &cands,
            &[1, 3],
            &[2],
            HardwareClass::Worker8GB,
            &[0xAA; 32],
            0,
        )
        .is_err());
    }

    #[allow(clippy::too_many_lines)]
    #[test]
    fn slashing_conservacion_gracia_s31_ventana_24h_y_audv1() {
        let k_aud = SigningKey::from_bytes(&[0x11; 32]);
        let vk_aud = k_aud.verifying_key();
        let mut ledger = EscrowLedger::default();
        ledger.deposit(10, MIN_BOND_STANDARD_MCU, 1_000);

        // iter-70 (P0): sin auditores registrados, incluso un veredicto válido falla cerrado.
        let v_unreg = AuditVerdict::sign(
            [0xFE; 32],
            10,
            99,
            VerdictKind::FraudAttributed,
            40,
            1_500,
            &k_aud,
        )
        .expect("veredicto");
        assert_eq!(
            ledger.apply_verdict(&v_unreg, &vk_aud, 1_000, 1_000),
            Err(AuditError::BadSignature)
        );
        ledger.register_auditor(99, vk_aud);

        // Auto-auditor rechazado (S-29).
        assert_eq!(
            AuditVerdict::sign(
                [1; 32],
                10,
                10,
                VerdictKind::FraudAttributed,
                5,
                2_000,
                &k_aud
            ),
            Err(AuditError::NotDisjoint(10))
        );

        // Gracia S-31: 2 mismatches no atribuibles no congelan; el 3º congela.
        for s in 1..=3_u8 {
            let v = AuditVerdict::sign(
                [s; 32],
                10,
                99,
                VerdictKind::MismatchUnattributed,
                2,
                1_500,
                &k_aud,
            )
            .expect("veredicto");
            let out = ledger.apply_verdict(&v, &vk_aud, 1_000, 1_000).expect("ok");
            if s < 3 {
                assert_eq!(out, SlashOutcome::GraceRecorded { strikes: s });
                assert!(!ledger.account(10).frozen);
            } else {
                assert_eq!(out, SlashOutcome::FrozenPendingCommittee { strikes: 3 });
                assert!(ledger.account(10).frozen);
            }
        }

        // Fraude atribuido dentro de 24 h: slashing exacto sin inflación.
        let v_fraud = AuditVerdict::sign(
            [9; 32],
            10,
            99,
            VerdictKind::FraudAttributed,
            40,
            2_000,
            &k_aud,
        )
        .expect("fraud");
        let outcome = ledger
            .apply_verdict(&v_fraud, &vk_aud, 1_000, 1_000)
            .expect("slash");
        assert_eq!(
            outcome,
            SlashOutcome::Slashed {
                amount_milli: 10_000,
                auditor_reward_milli: 2_000,
                whistleblower_reward_milli: 0,
                burned_milli: 8_000,
            }
        );
        assert_eq!(ledger.account(99).balance_milli, 2_000);
        assert_eq!(ledger.burned_total_milli, 8_000);

        // Expiración > 24 h rechazada.
        let v_late = AuditVerdict::sign(
            [10; 32],
            10,
            99,
            VerdictKind::FraudAttributed,
            40,
            1_000 + T_FRAUDE_SECS + 1,
            &k_aud,
        )
        .expect("late");
        assert_eq!(
            ledger.apply_verdict(&v_late, &vk_aud, 1_000, 1_000),
            Err(AuditError::WindowExpired)
        );

        // Desbloqueo normal solo tras 24 h.
        ledger.deposit(20, 5_000, 1_000);
        assert_eq!(
            ledger.release_if_unlocked(20, 1_000, 1_000 + T_FRAUDE_SECS - 1),
            Err(AuditError::BondLocked)
        );
        assert_eq!(
            ledger.release_if_unlocked(20, 1_000, 1_000 + T_FRAUDE_SECS),
            Err(AuditError::BondLocked),
            "en el borde exacto aún se puede desafiar; no se libera"
        );
        assert_eq!(
            ledger.release_if_unlocked(20, 1_000, 1_001 + T_FRAUDE_SECS),
            Ok(4_000)
        );

        // Roundtrip binario AUDV1 estricto.
        let ev = AuditEventRecord {
            challenge_id: v_fraud.challenge_id,
            accused_node_id: v_fraud.accused_node_id,
            auditor_node_id: v_fraud.auditor_node_id,
            kind: v_fraud.kind,
            max_delta: v_fraud.max_delta,
            ts_secs: v_fraud.ts_secs,
            sig: v_fraud.sig,
        };
        let bytes = ev.encode();
        assert_eq!(AuditEventRecord::decode_strict(&bytes).expect("decode"), ev);
        assert!(AuditEventRecord::decode_strict(&bytes[..100]).is_err());
    }

    #[test]
    fn auch1_desafio_persistido_roundtrip_estricto_y_borde() {
        let receipt_hash = [0x5A_u8; 32];
        let accused = 7_u64;
        let challenger = 9_u64;
        let receipt_ts = 10_000_u64;
        let created_ts = receipt_ts + T_FRAUDE_SECS;
        // Borde inclusivo: el desafío aún es válido en receipt + 24 h.
        assert!(FraudWindow::can_challenge(receipt_ts, created_ts));
        assert!(!FraudWindow::can_challenge(receipt_ts, created_ts + 1));
        // La liberación es estricta: en el borde aún está bloqueada.
        assert!(!FraudWindow::can_release_bond(
            receipt_ts,
            receipt_ts + T_FRAUDE_SECS
        ));
        assert!(FraudWindow::can_release_bond(
            receipt_ts,
            receipt_ts + T_FRAUDE_SECS + 1
        ));
        let key = SigningKey::from_bytes(&[0x33_u8; 32]);
        let signed = AuditChallenge::sign(
            receipt_hash,
            accused,
            challenger,
            receipt_ts,
            created_ts,
            &key,
        )
        .expect("firma desafío borde");
        let rec = AuditChallengeRecord {
            challenge_id: signed.challenge_id,
            receipt_hash,
            accused_node_id: accused,
            challenger_node_id: challenger,
            receipt_ts_secs: receipt_ts,
            created_ts_secs: created_ts,
            seen_at_secs: created_ts + 5,
            challenger_pubkey: *key.verifying_key().as_bytes(),
            sig: signed.sig,
        };
        let bytes = rec.encode();
        assert_eq!(bytes.len(), AUDIT_CHALLENGE_BYTES);
        assert_eq!(bytes.len(), 205);
        assert_eq!(&bytes[..5], &AUDIT_CHALLENGE_MAGIC[..]);
        assert_eq!(
            AuditChallengeRecord::decode_strict(&bytes).expect("decode"),
            rec
        );
        // Longitud y magia estrictas.
        assert!(AuditChallengeRecord::decode_strict(&bytes[..204]).is_err());
        let mut trailing = bytes.clone();
        trailing.push(0);
        assert!(AuditChallengeRecord::decode_strict(&trailing).is_err());
        let mut bad_magic = bytes.clone();
        bad_magic[0] = b'X';
        assert!(AuditChallengeRecord::decode_strict(&bad_magic).is_err());
        // challenge_id no canónico.
        let mut bad_id = bytes.clone();
        bad_id[5] ^= 0x01;
        assert!(AuditChallengeRecord::decode_strict(&bad_id).is_err());
        // Firma o pubkey alteradas.
        let mut bad_sig = bytes.clone();
        bad_sig[141] ^= 0x01;
        assert_eq!(
            AuditChallengeRecord::decode_strict(&bad_sig),
            Err(AuditError::BadSignature)
        );
        let mut bad_pk = bytes;
        bad_pk[109] ^= 0x01;
        assert!(AuditChallengeRecord::decode_strict(&bad_pk).is_err());
        // Auto-desafío.
        let auto = AuditChallengeRecord {
            challenger_node_id: accused,
            challenge_id: challenge_id_for(receipt_hash, accused, accused, created_ts),
            ..rec
        };
        assert_eq!(
            AuditChallengeRecord::decode_strict(&auto.encode()),
            Err(AuditError::NotDisjoint(accused))
        );
        // Fuera de la ventana de fraude.
        let expired = AuditChallengeRecord {
            created_ts_secs: receipt_ts + T_FRAUDE_SECS + 1,
            challenge_id: challenge_id_for(
                receipt_hash,
                accused,
                challenger,
                receipt_ts + T_FRAUDE_SECS + 1,
            ),
            ..rec
        };
        assert_eq!(
            AuditChallengeRecord::decode_strict(&expired.encode()),
            Err(AuditError::WindowExpired)
        );
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn certificado_audc1_agrega_validos_y_rechaza_ataques() {
        let k_acc = SigningKey::from_bytes(&[1_u8; 32]);
        let k2 = SigningKey::from_bytes(&[2_u8; 32]);
        let k3 = SigningKey::from_bytes(&[3_u8; 32]);
        let mut keys = BTreeMap::new();
        keys.insert(1_u64, k_acc.verifying_key());
        keys.insert(2_u64, k2.verifying_key());
        keys.insert(3_u64, k3.verifying_key());

        let receipt_hash = [0xAB_u8; 32];
        let accused = 1_u64;
        let challenger = 8_u64;
        let created = 1_000_u64;
        let cid = challenge_id_for(receipt_hash, accused, challenger, created);
        // El challenge_id del certificado coincide con el que firma AuditChallenge.
        let ch = AuditChallenge::sign(
            receipt_hash,
            accused,
            challenger,
            created - 1,
            created,
            &k_acc,
        )
        .expect("challenge");
        assert_eq!(ch.challenge_id, cid);

        let verd2 = AuditVerdict::sign(cid, accused, 2, VerdictKind::Valid, 0, created + 1, &k2)
            .expect("verd2");
        let verd3 = AuditVerdict::sign(cid, accused, 3, VerdictKind::Valid, 0, created + 2, &k3)
            .expect("verd3");
        let cert = AuditCertificate {
            receipt_hash,
            accused_node_id: accused,
            challenger_node_id: challenger,
            created_ts_secs: created,
            verdicts: vec![verd2.clone(), verd3.clone()],
        };
        assert_eq!(cert.challenge_id(), cid);

        // Roundtrip binario AUDC1 estricto (307 B = 63 + 2 × 122).
        let bytes = cert.encode();
        assert_eq!(bytes.len(), 63 + 2 * 122);
        assert_eq!(&bytes[..5], &AUDIT_CERT_MAGIC[..]);
        assert_eq!(
            AuditCertificate::decode_strict(&bytes).expect("decode"),
            cert
        );
        assert_eq!(cert.certificate_id(), *blake3::hash(&bytes).as_bytes());

        // 2-de-3 válido: devuelve el número de auditores distintos.
        assert_eq!(cert.verify(&keys, 2).expect("2-de-3"), 2);
        // Umbral 3 no alcanzado; umbral 1 se eleva al mínimo 2.
        assert_eq!(
            cert.verify(&keys, 3),
            Err(AuditError::CertificateThreshold {
                needed: 3,
                valid: 2
            })
        );
        let make = |verdicts: Vec<AuditVerdict>| AuditCertificate {
            receipt_hash,
            accused_node_id: accused,
            challenger_node_id: challenger,
            created_ts_secs: created,
            verdicts,
        };
        let solo = make(vec![verd2.clone()]);
        assert_eq!(
            solo.verify(&keys, 1),
            Err(AuditError::CertificateThreshold {
                needed: 2,
                valid: 1
            })
        );
        // Auditor duplicado (mismo node_id dos veces).
        let dup = make(vec![verd2.clone(), verd2.clone()]);
        assert_eq!(dup.verify(&keys, 2), Err(AuditError::DuplicateAuditor(2)));
        // Auditor no registrado.
        let mut keys_sin_2 = BTreeMap::new();
        keys_sin_2.insert(3_u64, k3.verifying_key());
        assert_eq!(
            cert.verify(&keys_sin_2, 2),
            Err(AuditError::UnknownAuditor(2))
        );
        // Firma alterada.
        let mut verd2_bad = verd2.clone();
        verd2_bad.sig[0] ^= 0x01;
        let bad = make(vec![verd2_bad, verd3.clone()]);
        assert_eq!(bad.verify(&keys, 2), Err(AuditError::BadSignature));
        // Auto-auditoría: auditor == acusado (verify rechaza antes de la firma).
        let mut self_v = verd3;
        self_v.auditor_node_id = accused;
        let self_cert = make(vec![verd2.clone(), self_v]);
        assert_eq!(
            self_cert.verify(&keys, 2),
            Err(AuditError::NotDisjoint(accused))
        );
        // Veredicto no limpio: no es prueba de cumplimiento.
        let fraud = AuditVerdict::sign(
            cid,
            accused,
            3,
            VerdictKind::FraudAttributed,
            5,
            created + 4,
            &k3,
        )
        .expect("fraud");
        let mixed = make(vec![verd2.clone(), fraud]);
        assert_eq!(mixed.verify(&keys, 2), Err(AuditError::CertificateNotClean));
        // challenge_id incoherente con el receipt declarado.
        let other_cid = challenge_id_for([0xCD_u8; 32], accused, challenger, created);
        let verd_wrong = AuditVerdict::sign(
            other_cid,
            accused,
            3,
            VerdictKind::Valid,
            0,
            created + 5,
            &k3,
        )
        .expect("wrong");
        let incoherent = make(vec![verd2, verd_wrong]);
        assert_eq!(
            incoherent.verify(&keys, 2),
            Err(AuditError::BadRecord(
                "veredicto no coincide con el certificado"
            ))
        );
        // Decodificación estricta: magia, longitud, count y kind inválidos.
        let mut bad_magic = bytes.clone();
        bad_magic[0] = b'X';
        assert!(AuditCertificate::decode_strict(&bad_magic).is_err());
        assert!(AuditCertificate::decode_strict(&bytes[..bytes.len() - 1]).is_err());
        let mut trailing = bytes.clone();
        trailing.push(0);
        assert!(AuditCertificate::decode_strict(&trailing).is_err());
        let mut zero_count = bytes.clone();
        zero_count[61..63].copy_from_slice(&0_u16.to_le_bytes());
        assert!(AuditCertificate::decode_strict(&zero_count).is_err());
        let mut too_many = bytes.clone();
        too_many[61..63].copy_from_slice(&65_u16.to_le_bytes());
        assert!(AuditCertificate::decode_strict(&too_many).is_err());
        let mut bad_kind = bytes;
        bad_kind[63 + 48] = 9;
        assert!(AuditCertificate::decode_strict(&bad_kind).is_err());
    }

    #[test]
    fn dela_v1_roundtrip_elegibilidad_y_falsacion() {
        let challenge_id = [0xA1_u8; 32];
        let accused = 7_u64;
        let k9 = SigningKey::from_bytes(&[0x91_u8; 32]);
        let vk9 = k9.verifying_key();
        let claim = DelatorClaim::sign(challenge_id, 9, b"proof-bytes".to_vec(), 1_000, &k9)
            .expect("sign DELA1");
        let encoded = claim.encode().expect("encode DELA1");
        assert_eq!(
            DelatorClaim::decode_strict(&encoded).expect("decode DELA1"),
            claim
        );

        let mut auditors = BTreeSet::new();
        auditors.insert(2_u64);
        auditors.insert(3_u64);
        assert!(verify_delator_eligibility(&claim, &vk9, accused, &auditors, false).is_ok());
        assert_eq!(
            verify_delator_eligibility(&claim, &vk9, 9, &auditors, false),
            Err(AuditError::NotDisjoint(9))
        );
        auditors.insert(9);
        assert_eq!(
            verify_delator_eligibility(&claim, &vk9, accused, &auditors, false),
            Err(AuditError::NotDisjoint(9))
        );
        auditors.remove(&9);
        assert!(verify_delator_eligibility(&claim, &vk9, accused, &auditors, true).is_err());

        // Falsación: 100 intentos de firma inválida / clave incorrecta (5 en Miri).
        let n = if cfg!(miri) { 5_u8 } else { 100_u8 };
        let mut accepted = 0_u32;
        for i in 0..n {
            let mut mutated = encoded.clone();
            let last = mutated.len() - 1;
            mutated[last] ^= 1_u8.wrapping_add(i);
            if DelatorClaim::decode_strict(&mutated).is_ok() {
                accepted += 1;
            }
        }
        assert_eq!(accepted, 0);
        // Evidencia por encima del máximo se rechaza.
        assert!(DelatorClaim::sign(
            challenge_id,
            9,
            vec![0_u8; MAX_DELATOR_EVIDENCE_BYTES + 1],
            1_000,
            &k9
        )
        .is_err());
    }
}
