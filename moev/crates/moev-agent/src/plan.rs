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

/// Estado interno del FSM (transiciones según el §5 del diseño).
#[derive(Debug, Clone, Copy, PartialEq)]
enum FsmState {
    Idle,
    Cooldown { action: AgentAction, until_ms: u64 },
    CircuitOpen { action: AgentAction },
}

#[derive(Debug, Clone)]
pub struct Planner {
    state: FsmState,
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
            state: FsmState::Idle,
            attempts: BTreeMap::new(),
            breaker_max_attempts: rules.budget.breaker_max_attempts,
            breaker_window_ms: rules.budget.breaker_window_s * 1_000,
            backoff_base_s: rules.budget.backoff_base_s,
        }
    }

    /// Propone el siguiente paso ante una decisión. Determinista dada la
    /// historia (attempts) y `now_ms` monotónico.
    pub fn propose(
        &mut self,
        decision: &crate::rules::Decision,
        actions: &ActionSet,
        stage: u8,
        now_ms: u64,
    ) -> PlanStep {
        // Circuit abierto por escalado previo: solo ticket hasta fin de ventana.
        if let FsmState::CircuitOpen { action } = self.state {
            let (count, started) = self.attempts.get(&action).copied().unwrap_or((0, now_ms));
            if now_ms.saturating_sub(started) < self.breaker_window_ms {
                return PlanStep::EscalateTicket {
                    action,
                    attempts: count,
                };
            }
            self.state = FsmState::Idle;
            self.attempts.remove(&action);
        }
        // Cooldown: esperar hasta fin de backoff.
        if let FsmState::Cooldown { action, until_ms } = self.state {
            if now_ms < until_ms {
                return PlanStep::Cooldown { action, until_ms };
            }
            self.state = FsmState::Idle;
        }
        let Some(outcome) = decision.primary.clone() else {
            return PlanStep::NoCause;
        };
        let Some(action) = AgentAction::from_name(&outcome.suggest) else {
            return PlanStep::GuardFailed {
                action: AgentAction::OpenDiagnosticTicket,
                reason: format!("acción sugerida no declarada: {}", outcome.suggest),
            };
        };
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
            self.state = FsmState::CircuitOpen { action };
            return PlanStep::EscalateTicket {
                action,
                attempts: count,
            };
        }
        // Guarda 3: backoff por intento previo fallido (exponencial
        // 30→60→120 s; el cooldown real lo fija el Verificador al revertir).
        let _backoff_ms = self.backoff_base_s * 1_000 * u64::from(count.max(1));
        self.state = FsmState::Idle;
        self.attempts.insert(
            action,
            (count + 1, if in_window { started } else { now_ms }),
        );
        PlanStep::Execute {
            action,
            reason: outcome.rule_id,
        }
    }

    /// El Verificador revirtió: fijar cooldown exponencial 30→60→120 s.
    pub fn register_rollback(&mut self, action: AgentAction, now_ms: u64) {
        let (count, _) = self.attempts.get(&action).copied().unwrap_or((1, now_ms));
        let backoff_ms = self.backoff_base_s * 1_000 * u64::from(count);
        self.state = FsmState::Cooldown {
            action,
            until_ms: now_ms + backoff_ms,
        };
    }

    #[must_use]
    pub const fn state_name(&self) -> &'static str {
        match self.state {
            FsmState::Idle => "IDLE",
            FsmState::Cooldown { .. } => "COOLDOWN",
            FsmState::CircuitOpen { .. } => "CIRCUIT_OPEN",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fsm_estados_nombres() {
        let rules = crate::testcfg::rules();
        let p = Planner::new(&rules);
        assert_eq!(p.state_name(), "IDLE");
    }
}
