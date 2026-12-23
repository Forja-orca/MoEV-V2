//! moev-agent — Agente Reactivo Determinista (MAPE-K, sin `GenAI`).
//!
//! Actor propone, Verificador determinista dispone. El bucle:
//! Monitor (esquema tipado) → Analyze (árbol de fallos puro) →
//! Plan (FSM con guardas/backoff/breaker) → Execute (sandbox mínimo) →
//! Verifier (golden state) → ledger firmado (Knowledge).
//!
//! Stage 1 = observe-only: evalúa y registra lo que HARÍA, no ejecuta
//! (default de la release 1; el agente no puede auto-promoverse).

pub mod actions;
pub mod egress;
pub mod execute;
pub mod ledger;
pub mod metrics;
pub mod plan;
pub mod rules;
pub mod verify;

/// Configs versionadas embebidas para tests: lo que el motor parsea es
/// EXACTAMENTE lo que el operador lee (criterio de aceptación).
pub mod testcfg {
    use crate::actions::ActionSet;
    use crate::execute::{ExecContext, ExecReport, SandboxBackend};
    use crate::rules::RuleSet;
    use std::collections::BTreeSet;

    pub const RULES_TOML: &str = include_str!("../../../config/agent_rules.toml");
    pub const ACTIONS_TOML: &str = include_str!("../../../config/agent_actions.toml");

    /// Reglas parseadas de la config embebida (lo mismo que lee el operador).
    ///
    /// # Panics
    /// Solo si la config versionada del repo deja de parsear — y eso rompe el
    /// build de la CI, que es exactamente el canal de fallo deseado.
    #[must_use]
    pub fn rules() -> RuleSet {
        RuleSet::from_toml(RULES_TOML).expect("config/agent_rules.toml válida")
    }

    #[must_use]
    pub fn rules_stage1() -> RuleSet {
        let mut r = rules();
        r.stage = 1;
        r
    }

    #[must_use]
    pub fn rules_stage3() -> RuleSet {
        let mut r = rules();
        r.stage = 3;
        r
    }

    /// Acciones parseadas de la config embebida (lo mismo que lee el operador).
    ///
    /// # Panics
    /// Solo si la config versionada del repo deja de parsear (rompe la CI).
    #[must_use]
    pub fn actions() -> ActionSet {
        ActionSet::from_toml(ACTIONS_TOML).expect("config/agent_actions.toml válida")
    }

    #[must_use]
    pub fn full_writes() -> BTreeSet<crate::actions::WriteScope> {
        use crate::actions::WriteScope::{
            CacheDir, CommitteeState, DataDir, Ledger, OperatorProfile,
        };
        BTreeSet::from([CacheDir, DataDir, Ledger, CommitteeState, OperatorProfile])
    }

    #[must_use]
    pub fn full_ctx() -> ExecContext {
        ExecContext {
            allowed_writes: full_writes(),
            backend: SandboxBackend::WasmtimeFuel { score: 65 },
        }
    }

    /// Reporte de efecto EXITOSO (golden cumplido) para harneses.
    #[must_use]
    pub const fn good_report() -> ExecReport {
        ExecReport {
            action: crate::actions::AgentAction::ClearCache,
            backend: "wasmtime-fuel",
            backend_score: 65,
            post_health_ok: true,
            post_selftest_ok: true,
            post_handshake_peers: 3,
            writes_done: vec![],
        }
    }
}

use actions::{ActionSet, AgentAction};
use execute::{ExecContext, ExecReport, Executor};
use ledger::{Ledger, LedgerKind};
use metrics::{MetricSnapshot, MonitorError, STALENESS_MAX_MS};
use plan::{PlanStep, Planner};
use rules::{Decision, RuleSet};
use verify::{DeterministicVerifier, GoldenState, Verdict};

/// Resultado de UNA iteración completa del bucle MAPE-K.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IterationReport {
    pub decision: Decision,
    pub step: PlanStep,
    pub loop_us: u64,
}

/// El agente: bucle MAPE-K + ledger. El Verificador se instancia aparte
/// (proceso externo en producción; mismo binario, componente distinto).
pub struct MapeKAgent {
    pub rules: RuleSet,
    pub actions: ActionSet,
    pub planner: Planner,
    pub verifier: DeterministicVerifier,
    pub ledger: Ledger,
}

impl MapeKAgent {
    #[must_use]
    pub const fn new(rules: RuleSet, actions: ActionSet, ledger: Ledger) -> Self {
        let verifier =
            DeterministicVerifier::new(rules.budget.verifier_timeout_s.saturating_mul(1_000));
        let planner = Planner::new(&rules);
        Self {
            rules,
            actions,
            planner,
            verifier,
            ledger,
        }
    }

    /// UNA iteración de observación: Monitor → Analyze → Plan (+ ledger).
    /// En stage 1 devuelve `WouldExecute` y NO ejecuta nada.
    ///
    /// # Errors
    /// [`MonitorError`] si el snapshot viola el esquema (sensor mentiroso):
    /// la iteración NO se clasifica y la violación queda en el ledger.
    pub fn observe(
        &mut self,
        snap: &MetricSnapshot,
        cpu_sustained_windows: u32,
        now_ms: u64,
    ) -> Result<IterationReport, MonitorError> {
        let t0 = std::time::Instant::now();
        // C4 caos iter-9 (chaos-latency): staleness — un snapshot del futuro
        // o viejo (> STALENESS_MAX_MS) es un reloj mentiroso y se rechaza
        // antes de envenenar el árbol de fallos.
        if snap.ts_ms > now_ms || now_ms.saturating_sub(snap.ts_ms) > STALENESS_MAX_MS {
            return Err(MonitorError::OutOfRange(
                "snapshot obsoleto o del futuro".to_string(),
            ));
        }
        if let Err(err) = snap.validate() {
            // PR-J (iter-67): usar LedgerKind::SchemaViolation (no Decision).
            let _ = self.ledger.try_append(
                now_ms,
                LedgerKind::SchemaViolation {
                    detail: format!("{err:?}"),
                },
            );
            return Err(err);
        }
        let decision = rules::classify(snap, &self.rules, cpu_sustained_windows); // C2
                                                                                  // PR-J (iter-67): comprobar capacidad ANTES de mutar el estado del planner.
        if self.ledger.is_degraded() || self.ledger.at_capacity() {
            let _ = self.ledger.try_append(
                now_ms,
                LedgerKind::Decision {
                    rule_id: "ledger-full".to_string(),
                    action: "none".to_string(),
                    executed: false,
                },
            );
            let step = PlanStep::GuardFailed {
                action: crate::actions::AgentAction::OpenDiagnosticTicket,
                reason: "ledger lleno (disk full): degradación controlada a no-ejecutar"
                    .to_string(),
            };
            let t_loop = u64::try_from(t0.elapsed().as_micros()).unwrap_or(u64::MAX);
            return Ok(IterationReport {
                decision,
                step,
                loop_us: t_loop,
            });
        }
        let step = self
            .planner
            .propose(&decision, &self.actions, self.rules.stage, now_ms); // C3
        let (rule, action, executed) = match (&step, &decision.primary) {
            (PlanStep::Execute { action, .. }, Some(o)) => {
                // iter-64: en `observe()` la acción aún NO se ha ejecutado; el
                // resultado real queda registrado en `verify_repair()`.
                (o.rule_id.clone(), action.name().to_string(), false)
            }
            // WouldExecute + GuardFailed/EscalateTicket (caos iter-9/10):
            // el ledger registra la acción CONCRETA propuesta/guardada/
            // escalada (auditoría), no un "none" opaco; executed=false en
            // los tres.
            (
                PlanStep::WouldExecute { action, .. }
                | PlanStep::GuardFailed { action, .. }
                | PlanStep::EscalateTicket { action, .. },
                Some(o),
            ) => (o.rule_id.clone(), action.name().to_string(), false),
            (_, Some(o)) => (o.rule_id.clone(), "none".to_string(), false),
            (_, None) => ("none".to_string(), "none".to_string(), false),
        };
        let registro = LedgerKind::Decision {
            rule_id: rule,
            action,
            executed,
        };
        let loop_us = u64::try_from(t0.elapsed().as_micros()).unwrap_or(u64::MAX);
        if self.ledger.try_append(now_ms, registro).is_err() {
            // Primer append que desborda: la iteración ya se clasificó; se
            // devuelve degradación para que la SIGUIENTE iteración no ejecute.
            return Ok(IterationReport {
                decision,
                step: PlanStep::GuardFailed {
                    action: crate::actions::AgentAction::OpenDiagnosticTicket,
                    reason: "ledger lleno (disk full): degradación controlada a no-ejecutar"
                        .to_string(),
                },
                loop_us,
            });
        }
        Ok(IterationReport {
            decision,
            step,
            loop_us,
        })
    }

    /// Ejecuta un paso (solo stage ≥ 2 y `PlanStep::Execute`) y devuelve el
    /// reporte para el Verificador. El efecto lo inyecta el backend real.
    ///
    /// # Errors
    /// [`ExecError`] ante acción no declarada, stage 1, backend insuficiente
    /// o escritura fuera de la allowlist del sandbox (ver C4 del diseño).
    pub fn run_repair(
        &self,
        step: &PlanStep,
        ctx: &ExecContext,
        effect: impl FnOnce(&AgentAction) -> ExecReport,
    ) -> Result<ExecReport, execute::ExecError> {
        Executor::run(step, &self.actions, ctx, &self.rules, effect)
    }

    /// Veredicto del Verificador + registro firmado en el ledger.
    /// Si revierte, el planificador fija el cooldown exponencial.
    pub fn verify_repair(&mut self, report: &ExecReport, started_ms: u64, now_ms: u64) -> Verdict {
        let post = GoldenState {
            health_check_pass: report.post_health_ok,
            selftest_ok: report.post_selftest_ok,
            handshaked_peers: report.post_handshake_peers,
        };
        let verdict = self.verifier.verify(&post, started_ms, now_ms);
        let reason = match verdict {
            Verdict::Accept => "golden".to_string(),
            Verdict::Rollback { reason } => format!("{reason:?}"),
        };
        if let Err(err) = self.ledger.try_append(
            now_ms,
            LedgerKind::Verdict {
                action: report.action.name().to_string(),
                accepted: verdict == Verdict::Accept,
                reason,
            },
        ) {
            eprintln!("AVISO moev-agent: veredicto no persistido en ledger: {err:?}");
        }
        if verdict.is_rollback() {
            self.planner.register_rollback(report.action, now_ms);
        } else {
            self.planner.register_accept(report.action);
        }
        verdict
    }
}
