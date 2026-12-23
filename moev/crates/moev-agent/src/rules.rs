//! C2 Analyze — reglas tipadas y clasificador puro (árbol de fallos).
//!
//! Las condiciones del TOML se parsean UNA vez al cargar la config a un
//! enum tipado (`Cond`); el motor nunca evalúa cadenas en runtime.

use crate::metrics::{Healthcheck, MetricSnapshot};
use serde::Deserialize;

/// Métricas consumibles por las reglas (nombres del esquema).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetricName {
    CpuUsage,
    VramFree,
    QuicHandshakeFailures,
    ReceiptVerificationFailures,
    UpdateHealthcheckResult,
    PeerRttP95,
    PrefillChunkLatency,
    DecodeLatencyP95,
    PeerUptime,
}

/// Causa raíz del árbol de fallos (enum cerrado: no hay "otra").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Hash, Ord, PartialOrd)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RootCause {
    UpdateBroken,
    ByzantineNewPeer,
    NetworkDegraded,
    PrefillOverload,
    DecodeDegraded,
    ResourceExhaustion,
}

/// Confianza determinista: constante de la regla, no un número aprendido.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Confidence {
    #[serde(alias = "High")]
    High,
    #[serde(alias = "Medium")]
    Medium,
}

/// Condición tipada sobre una métrica numérica o enum.
#[derive(Debug, Clone, PartialEq)]
pub enum Cond {
    Gt(f64),
    Lt(f64),
    Le(f64),
    Eq(f64),
    EqStr(&'static str),
}

impl Cond {
    /// Parsea `"gt 10"` / `"lt 1.0"` / `"le 90.0"` / `"eq FAIL"` del TOML.
    pub fn parse(s: &str) -> Option<Self> {
        let (op, val) = s.split_once(' ')?;
        match op {
            "gt" => val
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .map(Cond::Gt),
            "lt" => val
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .map(Cond::Lt),
            "le" => val
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .map(Cond::Le),
            "eq" if val == "FAIL" => Some(Self::EqStr("FAIL")),
            "eq" if val == "PASS" => Some(Self::EqStr("PASS")),
            "eq" => val
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .map(Cond::Eq),
            _ => None,
        }
    }

    fn holds_f64(&self, v: f64) -> bool {
        match self {
            Self::Gt(t) => v > *t,
            Self::Lt(t) => v < *t,
            Self::Le(t) => v <= *t,
            // Justificado: `t` es un literal de config (healthcheck exacto),
            // no un resultado acumulado de cómputo float.
            #[allow(clippy::float_cmp)]
            Self::Eq(t) => v == *t,
            Self::EqStr(_) => false,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawRule {
    pub metric: MetricName,
    pub condition: String,
    #[serde(default)]
    pub window_s: Option<u64>,
    #[serde(default)]
    pub and_metric: Option<MetricName>,
    #[serde(default)]
    pub and_condition: Option<String>,
    #[serde(default)]
    pub sustained_windows: Option<u32>,
    pub root_cause: RootCause,
    pub confidence: Confidence,
    pub suggest: String,
    #[serde(default)]
    pub fallback_suggest: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Rule {
    pub id: String,
    pub metric: MetricName,
    pub cond: Cond,
    pub and_metric: Option<MetricName>,
    pub and_cond: Option<Cond>,
    pub sustained_windows: u32,
    pub root_cause: RootCause,
    pub confidence: Confidence,
    pub suggest: String,
    pub fallback_suggest: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RawRuleSet {
    pub version: u32,
    pub operational_stage: u8,
    pub eval_order: Vec<String>,
    pub metrics: serde::de::IgnoredAny,
    #[serde(flatten)]
    pub rules: BTreeMap<String, RawRule>,
    pub agent_budget: RawBudget,
}

use std::collections::BTreeMap;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawBudget {
    pub loop_interval_s_min: u64,
    pub max_ram_mb: u64,
    pub max_cpu_percent_rest: u8,
    pub verifier_timeout_s: u64,
    pub breaker_max_attempts: u32,
    pub breaker_window_s: u64,
    pub backoff_base_s: u64,
}

#[derive(Debug, Clone)]
pub struct RuleSet {
    pub version: u32,
    pub stage: u8,
    pub order: Vec<String>,
    pub rules: BTreeMap<String, Rule>,
    pub budget: RawBudget,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RulesError {
    Parse(String),
    UnknownCondition(String),
    UnknownRuleInOrder(String),
}

impl RuleSet {
    /// Carga el TOML de reglas a tipos; errores claros ante config corrupta.
    ///
    /// # Errors
    /// [`RulesError::Parse`] ante TOML inválido; [`RulesError::UnknownCondition`]
    /// ante una condición no tipable; [`RulesError::UnknownRuleInOrder`] si
    /// `eval_order` cita una regla inexistente.
    pub fn from_toml(raw: &str) -> Result<Self, RulesError> {
        let doc: RawRuleSet = toml::from_str(raw).map_err(|e| RulesError::Parse(e.to_string()))?;
        let mut rules = BTreeMap::new();
        for (id, r) in &doc.rules {
            let cond = Cond::parse(&r.condition)
                .ok_or_else(|| RulesError::UnknownCondition(format!("{id}:{}", r.condition)))?;
            let and_cond = match r.and_condition.as_deref() {
                None => None,
                Some(s) => Some(
                    Cond::parse(s).ok_or_else(|| RulesError::UnknownCondition(s.to_string()))?,
                ),
            };
            rules.insert(
                id.clone(),
                Rule {
                    id: id.clone(),
                    metric: r.metric,
                    cond,
                    and_metric: r.and_metric,
                    and_cond,
                    sustained_windows: r.sustained_windows.unwrap_or(1),
                    root_cause: r.root_cause,
                    confidence: r.confidence,
                    suggest: r.suggest.clone(),
                    fallback_suggest: r.fallback_suggest.clone(),
                },
            );
        }
        for id in &doc.eval_order {
            if !rules.contains_key(id) {
                return Err(RulesError::UnknownRuleInOrder(id.clone()));
            }
        }
        Ok(Self {
            version: doc.version,
            stage: doc.operational_stage,
            order: doc.eval_order,
            rules,
            budget: doc.agent_budget,
        })
    }

    fn metric_value(s: &MetricSnapshot, m: MetricName) -> Option<f64> {
        match m {
            MetricName::CpuUsage => Some(s.cpu_usage),
            MetricName::VramFree => Some(f64::from(u32::try_from(s.vram_free).unwrap_or(u32::MAX))),
            MetricName::QuicHandshakeFailures => Some(f64::from(s.quic_handshake_failures)),
            MetricName::ReceiptVerificationFailures => {
                Some(f64::from(s.receipt_verification_failures))
            }
            MetricName::PeerRttP95 => Some(s.peer_rtt_p95),
            MetricName::PrefillChunkLatency => Some(s.prefill_chunk_latency),
            MetricName::DecodeLatencyP95 => Some(s.decode_latency_p95),
            MetricName::PeerUptime => Some(s.peer_uptime),
            MetricName::UpdateHealthcheckResult => None,
        }
    }
}

/// Decisión del clasificador: causa primaria (regla ganadora por orden de
/// evaluación) + causas secundarias registradas. PURA y determinista.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub primary: Option<Outcome>,
    pub secondary: Vec<Outcome>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub rule_id: String,
    pub root_cause: RootCause,
    pub confidence: Confidence,
    pub suggest: String,
    pub fallback_suggest: Option<String>,
}

/// Clasifica un snapshot con contador de ventanas sostenidas (estado del
/// Monitor para R-RES-006). Sin RNG ni reloj: misma entrada → misma salida.
#[must_use]
pub fn classify(s: &MetricSnapshot, rules: &RuleSet, cpu_sustained_windows: u32) -> Decision {
    let health_fail = s.update_healthcheck_result == Healthcheck::Fail;
    let mut primary: Option<Outcome> = None;
    let mut secondary = Vec::new();
    for id in &rules.order {
        let r = &rules.rules[id];
        let met = match r.metric {
            MetricName::UpdateHealthcheckResult => r.cond == Cond::EqStr("FAIL") && health_fail,
            m => MetricSnapshotValueCheck::check(s, m, &r.cond),
        } && (r.sustained_windows == 1 || cpu_sustained_windows >= r.sustained_windows)
            && r.and_metric
                .zip(r.and_cond.as_ref())
                .is_none_or(|(m, c)| MetricSnapshotValueCheck::check(s, m, c));
        if !met {
            continue;
        }
        let out = Outcome {
            rule_id: r.id.clone(),
            root_cause: r.root_cause,
            confidence: r.confidence,
            suggest: r.suggest.clone(),
            fallback_suggest: r.fallback_suggest.clone(),
        };
        if primary.is_none() {
            primary = Some(out);
        } else {
            secondary.push(out);
        }
    }
    Decision { primary, secondary }
}

/// Helper privado para evaluar condiciones sobre el snapshot.
struct MetricSnapshotValueCheck;

impl MetricSnapshotValueCheck {
    fn check(s: &MetricSnapshot, m: MetricName, c: &Cond) -> bool {
        match (m, c) {
            // R-RES-006 compara vram_free (MB) vía f64 sobre u32::MAX cap
            (MetricName::VramFree, _) => {
                RuleSet::metric_value(s, m).is_some_and(|v| c.holds_f64(v))
            }
            (MetricName::UpdateHealthcheckResult, _) => false,
            _ => RuleSet::metric_value(s, m).is_some_and(|v| c.holds_f64(v)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_condiciones_toml() {
        assert_eq!(Cond::parse("gt 10"), Some(Cond::Gt(10.0)));
        assert_eq!(Cond::parse("le 90.0"), Some(Cond::Le(90.0)));
        assert_eq!(Cond::parse("eq FAIL"), Some(Cond::EqStr("FAIL")));
        assert_eq!(Cond::parse("ignora"), None);
    }
}
