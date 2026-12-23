//! C3/C4 — espacio de acciones FINITO y tipado + registro desde TOML.
//!
//! No existe variante para shell, sockets arbitrarios ni escritura del
//! binario: una acción no declarada en `config/agent_actions.toml` se
//! rechaza (criterio de aceptación: espacio finito).

use crate::rules::RootCause;
use serde::Deserialize;
use std::collections::BTreeMap;

/// Las SIETE acciones declaradas. Enum cerrado: compilar añade una acción
/// nueva, ninguna otra vía existe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub enum AgentAction {
    ClearCache,
    OpenDiagnosticTicket,
    RestartSubsystem,
    EvictPeer,
    RevertUpdate,
    ChangeProfile,
    QuarantineNode,
}

impl AgentAction {
    pub const ALL: [Self; 7] = [
        Self::ClearCache,
        Self::OpenDiagnosticTicket,
        Self::RestartSubsystem,
        Self::EvictPeer,
        Self::RevertUpdate,
        Self::ChangeProfile,
        Self::QuarantineNode,
    ];

    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::ClearCache => "ClearCache",
            Self::OpenDiagnosticTicket => "OpenDiagnosticTicket",
            Self::RestartSubsystem => "RestartSubsystem",
            Self::EvictPeer => "EvictPeer",
            Self::RevertUpdate => "RevertUpdate",
            Self::ChangeProfile => "ChangeProfile",
            Self::QuarantineNode => "QuarantineNode",
        }
    }

    /// Desde cadena SOLO si coincide con el enum (el registro nunca ejecuta
    /// una acción que no sea una variante de este tipo).
    #[must_use]
    pub fn from_name(s: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|a| a.name() == s)
    }
}

/// Ámbitos de escritura declarables (el directorio de binarios NO existe
/// como variante: no se puede declarar ni permitir).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WriteScope {
    CacheDir,
    DataDir,
    Ledger,
    CommitteeState,
    OperatorProfile,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Risk {
    #[serde(alias = "Low")]
    Low,
    #[serde(alias = "Medium")]
    Medium,
    #[serde(alias = "High")]
    High,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawActionSet {
    pub version: u32,
    pub actions: BTreeMap<String, RawAction>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawAction {
    pub risk: Risk,
    pub min_stage: u8,
    #[serde(default)]
    pub precondition: Option<String>,
    #[serde(default)]
    pub requires_cause: Vec<RootCause>,
    #[serde(default)]
    pub effect: Option<String>,
    #[serde(default)]
    pub rollback: Option<String>,
    #[serde(default)]
    pub writes: Vec<WriteScope>,
    pub max_attempts: u32,
    pub backoff_s: u64,
}

#[derive(Debug, Clone)]
pub struct ActionSpec {
    pub action: AgentAction,
    pub risk: Risk,
    pub min_stage: u8,
    pub requires_cause: Vec<RootCause>,
    pub writes: Vec<WriteScope>,
    pub max_attempts: u32,
    pub backoff_s: u64,
}

#[derive(Debug, Clone)]
pub struct ActionSet {
    pub version: u32,
    pub actions: BTreeMap<AgentAction, ActionSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionsError {
    Parse(String),
    Undeclared(String),
}

impl ActionSet {
    /// Carga el TOML de acciones a tipos.
    ///
    /// # Errors
    /// [`ActionsError::Parse`] si el TOML está corrupto; [`ActionsError::Undeclared`]
    /// si una tabla `[actions.X]` no corresponde a una variante del enum.
    pub fn from_toml(raw: &str) -> Result<Self, ActionsError> {
        let doc: RawActionSet =
            toml::from_str(raw).map_err(|e| ActionsError::Parse(e.to_string()))?;
        let mut actions = BTreeMap::new();
        for (name, r) in &doc.actions {
            let a = AgentAction::from_name(name)
                .ok_or_else(|| ActionsError::Undeclared(name.clone()))?;
            actions.insert(
                a,
                ActionSpec {
                    action: a,
                    risk: r.risk,
                    min_stage: r.min_stage,
                    requires_cause: r.requires_cause.clone(),
                    writes: r.writes.clone(),
                    max_attempts: r.max_attempts,
                    backoff_s: r.backoff_s,
                },
            );
        }
        Ok(Self {
            version: doc.version,
            actions,
        })
    }

    /// La acción es PROCLAMABLE si está registrada y su `requires_cause`
    /// incluye la causa raíz (o requiere ninguna).
    #[must_use]
    pub fn proclamable(&self, a: AgentAction, cause: RootCause, stage: u8) -> bool {
        self.actions.get(&a).is_some_and(|s| {
            (s.requires_cause.is_empty() || s.requires_cause.contains(&cause))
                && stage >= s.min_stage
        })
    }

    #[must_use]
    pub fn spec(&self, a: AgentAction) -> Option<&ActionSpec> {
        self.actions.get(&a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rechaza_accion_no_declarada() {
        assert!(AgentAction::from_name("ShellExec").is_none());
        assert!(AgentAction::from_name("RunCommand").is_none());
        assert!(AgentAction::from_name("PatchBinary").is_none());
        assert!(AgentAction::from_name("ClearCache").is_some());
    }

    #[test]
    fn enum_cerrado_siete_variantes() {
        assert_eq!(AgentAction::ALL.len(), 7);
    }
}
