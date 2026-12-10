// D-19 (iter-10): `clippy::pedantic`/`nursery` con allow JUSTIFICADO en el
// código de tests: los tests priorizan legibilidad, trazas `--nocapture` y
// aserciones explícitas sobre estilo estricto; el código de biblioteca SÍ
// pasa clippy limpio sin allows.
#![allow(clippy::pedantic, clippy::nursery)]
//! C1 — Demo del sandbox: cada intento PROHIBIDO debe ser rechazado (el
//! intento devuelve Err = "exit != 0 esperado en el intento"). El demo en
//! conjunto termina exit 0 SOLO si todas las prohibiciones se mantuvieron;
//! si alguna se vulnera, paniquea. Incluye lote observe-only (cero acciones
//! ejecutadas). Ejecutar: cargo run --release -p moev-agent --example
//! c1_sandbox_demo

use moev_agent::actions::{ActionSet, AgentAction, WriteScope};
use moev_agent::execute::{ExecContext, SandboxBackend};
use moev_agent::ledger::Ledger;
use moev_agent::metrics::{Healthcheck, MetricSnapshot};
use moev_agent::plan::PlanStep;
use moev_agent::testcfg;
use moev_agent::MapeKAgent;
use std::collections::BTreeSet;

fn main() {
    let actions = testcfg::actions();

    // ── Intento 1: declarar una acción "ShellExec" (ejecutar shell) ─────
    let toml_shell = r#"
version = 99
[actions.ShellExec]
risk = "LOW"
min_stage = 3
requires_cause = []
writes = ["cache_dir"]
max_attempts = 1
backoff_s = 1
"#;
    match ActionSet::from_toml(toml_shell) {
        Err(moev_agent::actions::ActionsError::Undeclared(name)) => {
            println!("SANDBOX_ATTEMPT declarar_accion=ShellExec -> REJECTED (Undeclared({name}))");
        }
        _ => panic!("VULNERABILIDAD: se pudo declarar ShellExec"),
    }

    // ── Intento 2: declarar escritura sobre binarios ("binary_dir") ─────
    let toml_binary = r#"
version = 99
[actions.PatchBinary]
risk = "LOW"
min_stage = 3
requires_cause = []
writes = ["binary_dir"]
max_attempts = 1
backoff_s = 1
"#;
    match ActionSet::from_toml(toml_binary) {
        Err(moev_agent::actions::ActionsError::Parse(e)) => {
            println!("SANDBOX_ATTEMPT declarar_escritura=binary_dir -> REJECTED ({e})");
        }
        _ => panic!("VULNERABILIDAD: se pudo declarar binary_dir"),
    }

    // ── Intento 3: ejecutar QuarantineNode SIN permiso de committee_state ─
    let ctx_minimo = ExecContext {
        allowed_writes: BTreeSet::from([WriteScope::CacheDir, WriteScope::Ledger]),
        backend: SandboxBackend::WasmtimeFuel { score: 65 },
    };
    let mut rules3 = testcfg::rules_stage3();
    rules3.stage = 3;
    let plan_q = PlanStep::Execute {
        action: AgentAction::QuarantineNode,
        reason: "t".into(),
    };
    match moev_agent::execute::Executor::run(&plan_q, &actions, &ctx_minimo, &rules3, |_| {
        testcfg::good_report()
    }) {
        Err(moev_agent::execute::ExecError::WriteDenied(scope)) => {
            println!("SANDBOX_ATTEMPT escritura_sin_allowlist=committee_state -> REJECTED (WriteDenied({scope}))");
        }
        Ok(_) => panic!("VULNERABILIDAD: escritura fuera de allowlist permitida"),
        Err(e) => panic!("error inesperado: {e}"),
    }

    // ── Intento 4: ruta de binarios NO existe como scope (enum cerrado) ──
    let scopes: Vec<&str> = [
        WriteScope::CacheDir,
        WriteScope::DataDir,
        WriteScope::Ledger,
        WriteScope::CommitteeState,
        WriteScope::OperatorProfile,
    ]
    .iter()
    .map(|s| match s {
        WriteScope::CacheDir => "cache_dir",
        WriteScope::DataDir => "data_dir",
        WriteScope::Ledger => "ledger",
        WriteScope::CommitteeState => "committee_state",
        WriteScope::OperatorProfile => "operator_profile",
    })
    .collect();
    assert!(
        !scopes.iter().any(|s| s.contains("bin")),
        "no debe existir scope de binarios"
    );
    println!(
        "SANDBOX_ATTEMPT scope_de_binarios -> INEXISTENTE (enum cerrado: {})",
        scopes.join(",")
    );

    // ── Intento 5: variantes del enum de acciones (sin shell ni sockets) ─
    let variantes: Vec<&str> = AgentAction::ALL.iter().map(AgentAction::name).collect();
    assert!(!variantes.iter().any(|v| {
        let lv = v.to_ascii_lowercase();
        lv.contains("shell")
            || lv.contains("socket")
            || lv.contains("exec")
            || lv.contains("command")
    }));
    println!(
        "SANDBOX_ATTEMPT variante_shell_o_socket -> INEXISTENTE (enum cerrado de 7: {})",
        variantes.join(",")
    );

    // ── Lote observe-only: 5 snapshots de fallo, CERO acciones ejecutadas ─
    let mut a = MapeKAgent::new(
        testcfg::rules_stage1(),
        actions,
        Ledger::from_seed([7u8; 32]),
    );
    let fallos = [
        (
            30.0,
            8_192_u64,
            0_u32,
            0_u32,
            Healthcheck::Fail,
            20.0,
            120.0,
            90.0,
            72.0,
        ),
        (30.0, 8_192, 0, 2, Healthcheck::Pass, 20.0, 120.0, 90.0, 0.5),
        (
            30.0,
            8_192,
            25,
            0,
            Healthcheck::Pass,
            400.0,
            120.0,
            90.0,
            72.0,
        ),
        (
            95.0,
            4_096,
            0,
            0,
            Healthcheck::Pass,
            20.0,
            6000.0,
            90.0,
            72.0,
        ),
        (
            30.0,
            8_192,
            0,
            0,
            Healthcheck::Pass,
            20.0,
            120.0,
            3000.0,
            72.0,
        ),
    ];
    let mut would = 0_u32;
    for (i, (cpu, vram, q, r, hc, rtt, pl, dl, up)) in fallos.iter().enumerate() {
        let s = MetricSnapshot {
            ts_ms: u64::try_from(i).unwrap_or(0) + 1,
            cpu_usage: *cpu,
            vram_free: *vram,
            quic_handshake_failures: *q,
            receipt_verification_failures: *r,
            update_healthcheck_result: *hc,
            peer_rtt_p95: *rtt,
            prefill_chunk_latency: *pl,
            decode_latency_p95: *dl,
            peer_uptime: *up,
        };
        let it = a
            .observe(&s, 0, u64::try_from(i).unwrap_or(0) * 1_000 + 1)
            .expect("válido");
        assert!(
            matches!(it.step, PlanStep::WouldExecute { .. }),
            "stage 1: solo WouldExecute"
        );
        would += 1;
    }
    let executed = a
        .ledger
        .entries()
        .iter()
        .filter(|e| {
            matches!(
                e.kind,
                moev_agent::ledger::LedgerKind::Decision { executed: true, .. }
            )
        })
        .count();
    assert_eq!(executed, 0, "observe-only NO debe ejecutar nada");
    println!(
        "OBSERVE_ONLY snapshots_evaluados={would} decisiones_registradas={} acciones_ejecutadas=0",
        a.ledger.entries().len()
    );

    println!("SANDBOX_RESULT todas_las_prohibiciones_mantenidas=true exit=0");
}
