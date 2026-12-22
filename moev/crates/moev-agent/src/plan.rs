//! C3 Plan — FSM del planificador con backoff y circuit-breaker.
//!
//! En stage 1 (observe-only) el planificador NUNCA devuelve Execute: solo
//! `WouldExecute` (lo que HARÍA, registrado en el ledger).

use crate::actions::{ActionSet, AgentAction};
use crate::rules::RuleSet;
use std::collections::BTreeMap;

/// Paso que el planificador produce para el executor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanStep {
    /// Sin causa primaria: nada que hacer.
    NoCause,
    /// Stage ≥ 2, guardas cumplidas: ejecutar.
    Execute { action: AgentAction, reason: String },
    /// Stage 1: registrar lo que haría, NO ejecutar.
    WouldExecute { action: AgentAction, reason: String },
    /// Guarda fallida: motivo registrado.
    GuardFailed { action: AgentAction, reason: String },
    /// En cooldown por backoff tras fallo/rollback.
    Cooldown { action: AgentAction, until_ms: u64 },
    /// Circuit-breaker abierto tras N fallos: escalar a ticket.
    EscalateTicket { action: AgentAction, attempts: u32 },
}

/// Estado interno del FSM por acción (iter-55a): un cooldown o breaker
/// abierto en la acción A no bloquea una acción independiente B.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActionFsm {
    Cooldown { until_ms: u64 },
    CircuitOpen,
}

#[derive(Debug, Clone)]
pub struct Planner {
    action_states: BTreeMap<AgentAction, ActionFsm>,
    /// (acción) → (intentos, inicio de ventana ms)
    attempts: BTreeMap<AgentAction, (u32, u64)>,
    pub breaker_max_attempts: u32,
    pub breaker_window_ms: u64,
    pub backoff_base_s: u64,
}

impl Planner {
    #[must_use]
    pub const fn new(rules: &RuleSet) -> Self {
        Self {
            action_states: BTreeMap::new(),
            attempts: BTreeMap::new(),
            breaker_max_attempts: rules.budget.breaker_max_attempts,
            breaker_window_ms: rules.budget.breaker_window_s.saturating_mul(1_000),
            backoff_base_s: rules.budget.backoff_base_s,
        }
    }

    /// Calcula el backoff exponencial en ms (`base * 2^(count-1)`, acotado).
    fn backoff_ms_for(&self, count: u32) -> u64 {
        let exp = count.saturating_sub(1).min(10);
        self.backoff_base_s
            .saturating_mul(1_000)
            .saturating_mul(1_u64 << exp)
    }

    /// Propone el siguiente paso ante una decisión. Determinista dada la
    /// historia por acción (`action_states`, `attempts`) y `now_ms` monotónico.
    pub fn propose(
        &mut self,
        decision: &crate::rules::Decision,
        actions: &ActionSet,
        stage: u8,
        now_ms: u64,
    ) -> PlanStep {
        let Some(outcome) = decision.primary.clone() else {
            return PlanStep::NoCause;
        };
        let Some(action) = AgentAction::from_name(&outcome.suggest) else {
            return PlanStep::GuardFailed {
                action: AgentAction::OpenDiagnosticTicket,
                reason: format!("acción sugerida no declarada: {}", outcome.suggest),
            };
        };
        // Estado FSM aislado por acción: solo bloquea `action`, no otras.
        if let Some(st) = self.action_states.get(&action).copied() {
            match st {
                ActionFsm::CircuitOpen => {
                    let (count, started) =
                        self.attempts.get(&action).copied().unwrap_or((0, now_ms));
                    if now_ms.saturating_sub(started) < self.breaker_window_ms {
                        return PlanStep::EscalateTicket {
                            action,
                            attempts: count,
                        };
                    }
                    self.action_states.remove(&action);
                    self.attempts.remove(&action);
                }
                ActionFsm::Cooldown { until_ms } => {
                    if now_ms < until_ms {
                        return PlanStep::Cooldown { action, until_ms };
                    }
                    self.action_states.remove(&action);
                }
            }
        }
        // Stage 1 (observe-only): registra lo que HARÍA antes de las guardas
        // de ejecución (el registro es el propósito del modo).
        if stage == 1 {
            return PlanStep::WouldExecute {
                action,
                reason: outcome.rule_id,
            };
        }
        // Guarda 1: causa requerida por la acción (spec de agent_actions.toml).
        if !actions.proclamable(action, outcome.root_cause, stage) {
            return PlanStep::GuardFailed {
                action,
                reason: "precondición (causa/stage) no cumplida".to_string(),
            };
        }
        // Guarda 2: circuit-breaker por intentos en ventana.
        let (count, started) = self.attempts.get(&action).copied().unwrap_or((0, now_ms));
        let in_window = now_ms.saturating_sub(started) < self.breaker_window_ms;
        let count = if in_window { count } else { 0 };
        if count >= self.breaker_max_attempts {
            self.action_states.insert(action, ActionFsm::CircuitOpen);
            return PlanStep::EscalateTicket {
                action,
                attempts: count,
            };
        }
        self.attempts.insert(
            action,
            (
                count.saturating_add(1),
                if in_window { started } else { now_ms },
            ),
        );
        PlanStep::Execute {
            action,
            reason: outcome.rule_id,
        }
    }

    /// El Verificador aceptó la reparación: reinicia intentos y cooldown de esa acción.
    pub fn register_accept(&mut self, action: AgentAction) {
        self.attempts.remove(&action);
        if matches!(
            self.action_states.get(&action),
            Some(ActionFsm::Cooldown { .. })
        ) {
            self.action_states.remove(&action);
        }
    }

    /// El Verificador revirtió: fija cooldown exponencial `30→60→120 s` sin
    /// degradar nunca un `CircuitOpen` ya abierto.
    pub fn register_rollback(&mut self, action: AgentAction, now_ms: u64) {
        if matches!(
            self.action_states.get(&action),
            Some(ActionFsm::CircuitOpen)
        ) {
            return;
        }
        let (count, _) = self.attempts.get(&action).copied().unwrap_or((1, now_ms));
        let backoff_ms = self.backoff_ms_for(count);
        self.action_states.insert(
            action,
            ActionFsm::Cooldown {
                until_ms: now_ms.saturating_add(backoff_ms),
            },
        );
    }

    #[must_use]
    pub fn state_name(&self) -> &'static str {
        if self
            .action_states
            .values()
            .any(|s| matches!(s, ActionFsm::CircuitOpen))
        {
            "CIRCUIT_OPEN"
        } else if self
            .action_states
            .values()
            .any(|s| matches!(s, ActionFsm::Cooldown { .. }))
        {
            "COOLDOWN"
        } else {
            "IDLE"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::{Confidence, Decision, Outcome, RootCause};

    #[test]
    fn fsm_estados_nombres() {
        let rules = crate::testcfg::rules();
        let p = Planner::new(&rules);
        assert_eq!(p.state_name(), "IDLE");
    }

    #[test]
    fn backoff_exponencial_y_fsm_por_accion() {
        let mut rules = crate::testcfg::rules();
        rules.budget.backoff_base_s = 30;
        let actions = crate::testcfg::actions();
        let mut p = Planner::new(&rules);
        assert_eq!(p.backoff_ms_for(1), 30_000);
        assert_eq!(p.backoff_ms_for(2), 60_000);
        assert_eq!(p.backoff_ms_for(3), 120_000);

        let dec_a = Decision {
            primary: Some(Outcome {
                rule_id: "R-A".into(),
                root_cause: RootCause::ResourceExhaustion,
                confidence: Confidence::High,
                suggest: AgentAction::ClearCache.name().into(),
                fallback_suggest: None,
            }),
            secondary: Vec::new(),
        };
        let dec_b = Decision {
            primary: Some(Outcome {
                rule_id: "R-B".into(),
                root_cause: RootCause::UpdateBroken,
                confidence: Confidence::High,
                suggest: AgentAction::OpenDiagnosticTicket.name().into(),
                fallback_suggest: None,
            }),
            secondary: Vec::new(),
        };

        // Agotar breaker en A y verificar que B NO queda bloqueada.
        for _ in 0..p.breaker_max_attempts {
            assert!(matches!(
                p.propose(&dec_a, &actions, 2, 1_000),
                PlanStep::Execute { .. }
            ));
        }
        assert!(matches!(
            p.propose(&dec_a, &actions, 2, 1_000),
            PlanStep::EscalateTicket { .. }
        ));
        assert_eq!(p.state_name(), "CIRCUIT_OPEN");
        // register_rollback no debe degradar CircuitOpen → Cooldown.
        p.register_rollback(AgentAction::ClearCache, 1_000);
        assert_eq!(p.state_name(), "CIRCUIT_OPEN");
        // Acción independiente B sigue ejecutándose (no bloqueada por A).
        assert!(matches!(
            p.propose(&dec_b, &actions, 2, 1_000),
            PlanStep::Execute { .. }
        ));
        // register_accept limpia intentos de B.
        p.register_accept(AgentAction::OpenDiagnosticTicket);
        assert!(!p.attempts.contains_key(&AgentAction::OpenDiagnosticTicket));
    }
}
