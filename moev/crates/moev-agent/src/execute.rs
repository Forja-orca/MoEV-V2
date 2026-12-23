//! C4 Execute — executor en sandbox de capacidades mínimas.
//!
//! El executor NO interpreta cadenas: recibe `AgentAction` (enum cerrado).
//! Las prohibiciones estructurales son: sin shell (no existe el camino de
//! código), sin sockets arbitrarios (solo IPC unix local hacia el
//! Verificador) y sin escritura sobre binarios (el scope no existe en el
//! enum `WriteScope` y la allowlist del contexto valida cada escritura).

use crate::actions::{ActionSet, AgentAction, WriteScope};
use crate::plan::PlanStep;
use crate::rules::RuleSet;
use std::collections::BTreeSet;

/// Backend de aislamiento declarado (`docs/ISOLATION_MATRIX.md`, scores 0-100).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SandboxBackend {
    /// WASM wasmtime + fuel metering (recomendado Linux con/sin KVM).
    WasmtimeFuel { score: u8 },
    /// Process: seccomp + landlock + namespaces (mínimo Linux).
    ProcessSeccompLandlock { score: u8 },
    /// microVM KVM (Linux con KVM, acciones High).
    MicroVmKvm { score: u8 },
    /// Windows: `AppContainer` + Job Objects + WFP (sin microVM).
    AppContainerWfp { score: u8 },
    /// Android: `VpnService` + `SELinux` app sandbox (sin microVM).
    AndroidVpnService { score: u8 },
}

impl SandboxBackend {
    #[must_use]
    pub const fn score(&self) -> u8 {
        match *self {
            Self::WasmtimeFuel { score }
            | Self::ProcessSeccompLandlock { score }
            | Self::MicroVmKvm { score }
            | Self::AppContainerWfp { score }
            | Self::AndroidVpnService { score } => score,
        }
    }

    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::WasmtimeFuel { .. } => "wasmtime-fuel",
            Self::ProcessSeccompLandlock { .. } => "process-seccomp-landlock",
            Self::MicroVmKvm { .. } => "microvm-kvm",
            Self::AppContainerWfp { .. } => "appcontainer-wfp",
            Self::AndroidVpnService { .. } => "vpn-service-selinux",
        }
    }
}

/// Contexto de ejecución: rutas que el backend permite tocar. Cualquier
/// escritura fuera de esta allowlist es denegada y registrada.
#[derive(Debug, Clone)]
pub struct ExecContext {
    pub allowed_writes: BTreeSet<WriteScope>,
    pub backend: SandboxBackend,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecError {
    /// La acción no está registrada en `agent_actions.toml`.
    Undeclared(String),
    /// Escritura fuera de la allowlist del sandbox.
    WriteDenied(&'static str),
    /// El agente está en stage 1: no ejecuta NADA.
    ObserveOnly,
    /// Acción High en backend con score insuficiente (matriz de aislamiento).
    BackendTooWeak { needed: u8, have: u8 },
}

impl core::fmt::Display for ExecError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Undeclared(a) => write!(f, "acción no declarada: {a}"),
            Self::WriteDenied(s) => write!(f, "escritura denegada: {s}"),
            Self::ObserveOnly => write!(f, "stage 1 observe-only: no ejecuta acciones"),
            Self::BackendTooWeak { needed, have } => {
                write!(f, "backend insuficiente: requiere {needed}, hay {have}")
            }
        }
    }
}

/// Reporte de la acción aplicada (el Verificador decide si sirvió).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecReport {
    pub action: AgentAction,
    pub backend: &'static str,
    pub backend_score: u8,
    /// Estado POST de los tres campos del golden (health, selftest, pares).
    pub post_health_ok: bool,
    pub post_selftest_ok: bool,
    pub post_handshake_peers: u32,
    pub writes_done: Vec<WriteScope>,
}

/// Executor: valida TODAS las guardas antes de "aplicar" la acción.
///
/// La aplicación real en producción es la operación del backend
/// (WASI/wasmtime o syscalls filtradas); aquí el efecto lo inyecta el harnés
/// de simulación para probar el bucle completo de manera determinista.
pub struct Executor;

impl Executor {
    /// Ejecuta un paso con todas las guardas (declaro, stage, backend, rutas).
    ///
    /// # Errors
    /// [`ExecError::Undeclared`] si la acción no está en `agent_actions.toml`;
    /// [`ExecError::ObserveOnly`] en stage 1; [`ExecError::BackendTooWeak`]
    /// si el score del backend no cubre el riesgo; [`ExecError::WriteDenied`]
    /// si un ámbito de escritura no está en la allowlist del contexto.
    pub fn run(
        plan: &PlanStep,
        actions: &ActionSet,
        ctx: &ExecContext,
        rules: &RuleSet,
        effect: impl FnOnce(&AgentAction) -> ExecReport,
    ) -> Result<ExecReport, ExecError> {
        let PlanStep::Execute { action, .. } = plan else {
            // Stage 1 (observe-only) y cualquier paso no-Execute NUNCA aplican.
            if matches!(plan, PlanStep::WouldExecute { .. }) {
                return Err(ExecError::ObserveOnly);
            }
            return Err(ExecError::Undeclared("no-execute".to_string()));
        };
        // Guarda 1: la acción debe estar declarada en la config versionada.
        let spec = actions
            .spec(*action)
            .ok_or_else(|| ExecError::Undeclared(action.name().to_string()))?;
        // Guarda 2: stage ≥ min_stage (el agente NO puede auto-promoverse).
        if rules.stage < spec.min_stage {
            return Err(ExecError::ObserveOnly);
        }
        // Guarda 3: riesgo alto exige backend con score suficiente
        // (RestartSubsystem/RevertUpdate ≥50 según ISOLATION_MATRIX).
        let needed = if spec.risk == crate::actions::Risk::High {
            50
        } else {
            0
        };
        let have = u16::from(ctx.backend.score());
        if u16::from(needed) > have {
            return Err(ExecError::BackendTooWeak {
                needed,
                have: ctx.backend.score(),
            });
        }
        // Guarda 4: los ámbitos de escritura declarados deben estar en la
        // allowlist del contexto (binarios: fuera por construcción).
        for w in &spec.writes {
            if !ctx.allowed_writes.contains(w) {
                return Err(ExecError::WriteDenied(scope_name(*w)));
            }
        }
        let mut rep = effect(action);
        for w in &rep.writes_done {
            if !ctx.allowed_writes.contains(w) {
                return Err(ExecError::WriteDenied(scope_name(*w)));
            }
        }
        rep.backend = ctx.backend.name();
        rep.backend_score = ctx.backend.score();
        Ok(rep)
    }
}

const fn scope_name(w: WriteScope) -> &'static str {
    match w {
        WriteScope::CacheDir => "cache_dir",
        WriteScope::DataDir => "data_dir",
        WriteScope::Ledger => "ledger",
        WriteScope::CommitteeState => "committee_state",
        WriteScope::OperatorProfile => "operator_profile",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testcfg;

    #[test]
    fn stage1_nunca_ejecuta() {
        let rules = testcfg::rules_stage1();
        let actions = testcfg::actions();
        let ctx = testcfg::full_ctx();
        let plan = PlanStep::WouldExecute {
            action: AgentAction::ClearCache,
            reason: "t".into(),
        };
        let err = Executor::run(&plan, &actions, &ctx, &rules, |_| testcfg::good_report())
            .expect_err("observe-only debe denegar");
        assert_eq!(err, ExecError::ObserveOnly);
    }

    #[test]
    fn backend_debil_denega_accion_high() {
        let rules = testcfg::rules_stage3();
        let actions = testcfg::actions();
        let ctx = ExecContext {
            allowed_writes: testcfg::full_writes(),
            backend: SandboxBackend::AndroidVpnService { score: 35 },
        };
        let plan = PlanStep::Execute {
            action: AgentAction::RevertUpdate,
            reason: "t".into(),
        };
        let err = Executor::run(&plan, &actions, &ctx, &rules, |_| testcfg::good_report())
            .expect_err("score 35 < 50 exigido");
        assert!(matches!(
            err,
            ExecError::BackendTooWeak {
                needed: 50,
                have: 35
            }
        ));
    }
}
