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

    /// `true` cuando ya transcurrió `T_FRAUDE_SECS` (24 h) desde la última actividad.
    #[must_use]
    pub const fn can_release_bond(last_activity_ts_secs: u64, now_ts_secs: u64) -> bool {
        now_ts_secs >= last_activity_ts_secs.saturating_add(T_FRAUDE_SECS)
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

    /// Aplica un veredicto firmado respetando `S-18` y gracia `S-31`.
    ///
    /// Conservación exacta en `Slashed`: `auditor_reward_milli + burned_milli == amount_milli`.
    ///
    /// # Errors
    /// [`AuditError::BadSignature`], [`AuditError::NotDisjoint`], o
    /// [`AuditError::WindowExpired`] si está fuera de `T_fraude`.
    ///
    /// # Seguridad (`iter-70`, P0)
    /// Falla cerrado si `self.auditor_keys` está vacío (nunca acepta un
    /// veredicto auto-firmado sin registro previo) y actualiza
    /// `last_activity_ts_secs` del auditor al acreditar recompensa.
    pub fn apply_verdict(
        &mut self,
        verdict: &AuditVerdict,
        auditor_vk: &VerifyingKey,
        receipt_ts_secs: u64,
        slash_fraction_mille: u32,
    ) -> Result<SlashOutcome, AuditError> {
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
                // 20 % recompensa al auditor honesto; 80 % quemado/fondo (conservación exacta).
                let auditor_reward_milli = amount_milli / 5;
                let burned_milli = amount_milli - auditor_reward_milli;
                self.burned_total_milli = self.burned_total_milli.saturating_add(burned_milli);
                let aud = self.accounts.entry(verdict.auditor_node_id).or_default();
                aud.balance_milli = aud.balance_milli.saturating_add(auditor_reward_milli);
                aud.last_activity_ts_secs = aud.last_activity_ts_secs.max(verdict.ts_secs);
                Ok(SlashOutcome::Slashed {
                    amount_milli,
                    auditor_reward_milli,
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
}
