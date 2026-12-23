//! Nodo de `MoEV` (binario): selftest del núcleo y bench de sesión.

#![forbid(unsafe_code)]

use moev_core::committee::{CommitteeCandidate, LocalCommittee};
use moev_core::credit::HardwareClass;
use moev_core::model::{ModelConfig, TinyModel};
use moev_core::platform::sim::SimClock;
use moev_core::storage::{
    SessionLog, KIND_CLUSTER_CREDIT, KIND_QUOTA_APORTE, KIND_QUOTA_CONSUMO, KIND_RECEIPT,
};
use moev_core::verify::{reference_greedy_tokens, SpeculativeSession};
use std::path::PathBuf;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cmd = args.get(1).map_or("help", String::as_str);
    match cmd {
        "selftest" => selftest(&parse_opts(&args)),
        "bench" => bench(&parse_opts(&args)),
        "profile" => profile(&parse_opts(&args), &args),
        "saldo" => saldo(&parse_opts(&args)),
        _ => {
            eprintln!(
                "uso: moev <selftest|bench|profile|saldo> [--data-dir RUTA] [--k N] [--rounds N] [--rtt-ms N]"
            );
            std::process::exit(2);
        }
    }
}

/// Roles de donación del nodo (mandato v1.2 C1: prefill-first).
const ROLES: [&str; 3] = ["prefill", "decode", "both"];

/// Saldo de `CU` visible para el operador (mandato v1.2 3.4): lee el log
/// local de sesión y muestra cuánto aporta y cuánto consume.
///
/// Unidades HONESTAS del log local: 1 receipt verificado = 1 unidad de
/// cómputo donado (prefill/decode); 1 token decodificado = 1 unidad
/// consumida (este modelo usa 1 byte por token, así que el payload de los
/// registros de tipo 1 son tokens). El ledger de red con tasas reales de
/// `CU` llega con el DHT de v1.3 — aquí se muestra el saldo LOCAL sin
/// inventar conversiones. Fail-closed (`iter-55a`): si el fichero existe pero
/// está corrupto o ilegible, sale con código `1` en vez de reportar saldo `0`.
fn saldo(opts: &Opts) {
    use moev_core::storage::SessionLog;
    let path = opts.data_dir.join("selftest.moevlog");
    if !path.exists() {
        println!("saldo CU: log local vacío en {}", path.display());
        println!("  aportado: 0 receipts · consumido: 0 tokens · saldo: 0");
        println!("  (ejecuta `moev bench` o `moev selftest` para generar aportación real)");
        return;
    }
    let log = match SessionLog::open(&path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!(
                "ERROR saldo CU: log corrupto o ilegible en {}: {e}",
                path.display()
            );
            std::process::exit(1);
        }
    };
    let records = log.records();
    let receipts = records.iter().filter(|r| r.kind == KIND_RECEIPT).count();
    let aportes = records
        .iter()
        .filter(|r| r.kind == KIND_QUOTA_APORTE)
        .count();
    let consumos = records
        .iter()
        .filter(|r| r.kind == KIND_QUOTA_CONSUMO)
        .count();
    let cluster_credits = records
        .iter()
        .filter(|r| r.kind == KIND_CLUSTER_CREDIT)
        .count();
    println!(
        "saldo local ({}): receipts(kind=0)={receipts} · aportes(kind=1)={aportes} · consumos(kind=2)={consumos} · cluster_credit(kind=3)={cluster_credits}",
        path.display()
    );
}

/// Perfil de donación del operador: `moev profile [set prefill|decode|both]`.
///
/// El rol por defecto es `prefill` (el prefill es compute-bound y paralelizable:
/// aprovecha mejor el hardware heterogéneo); `decode` queda como servicio de
/// continuación opcional. El rol se persiste en `<data-dir>/profile` para que
/// arranques sucesivos lo reutilicen.
fn profile(opts: &Opts, args: &[String]) {
    let sub = args.get(2).map(String::as_str);
    let path = opts.data_dir.join("profile");
    let current = std::fs::read_to_string(&path)
        .map(|s| s.trim().to_string())
        .ok()
        .filter(|s| ROLES.contains(&s.as_str()))
        .unwrap_or_else(|| "prefill".to_string());
    match sub {
        // `moev profile set ROLE`: persiste el rol para los arranques siguientes
        Some("set") => match args.get(3).map(String::as_str) {
            Some(role) if ROLES.contains(&role) => {
                std::fs::create_dir_all(&opts.data_dir).expect("data dir");
                let tmp = opts.data_dir.join("profile.tmp");
                std::fs::write(&tmp, role).expect("escribir perfil temporal");
                std::fs::rename(&tmp, &path).expect("persistir perfil de forma atómica");
                println!("perfil fijado: {role} (persistido en {})", path.display());
            }
            Some(other) => {
                eprintln!("rol inválido: {other} (roles: prefill|decode|both)");
                std::process::exit(2);
            }
            None => {
                eprintln!("uso: moev profile set prefill|decode|both");
                std::process::exit(2);
            }
        },
        _ => {
            println!("perfil actual: {current} (roles: prefill|decode|both — por defecto prefill)");
        }
    }
}

struct Opts {
    data_dir: PathBuf,
    k: usize,
    rounds: usize,
    rtt_ms: u64,
}

fn parse_opts(args: &[String]) -> Opts {
    let mut o = Opts {
        data_dir: PathBuf::from("/tmp/moev-data"),
        k: 4,
        rounds: 30,
        rtt_ms: 0,
    };
    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--data-dir" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("ERROR: falta valor para --data-dir");
                    std::process::exit(2);
                };
                o.data_dir = PathBuf::from(v);
            }
            "--k" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("ERROR: falta valor para --k");
                    std::process::exit(2);
                };
                o.k = v.parse().unwrap_or_else(|_| {
                    eprintln!("ERROR: --k inválido: {v}");
                    std::process::exit(2);
                });
            }
            "--rounds" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("ERROR: falta valor para --rounds");
                    std::process::exit(2);
                };
                o.rounds = v.parse().unwrap_or_else(|_| {
                    eprintln!("ERROR: --rounds inválido: {v}");
                    std::process::exit(2);
                });
            }
            "--rtt-ms" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("ERROR: falta valor para --rtt-ms");
                    std::process::exit(2);
                };
                o.rtt_ms = v.parse().unwrap_or_else(|_| {
                    eprintln!("ERROR: --rtt-ms inválido: {v}");
                    std::process::exit(2);
                });
            }
            other => {
                eprintln!("ERROR: argumento desconocido: {other}");
                std::process::exit(2);
            }
        }
        i += 1;
    }
    o
}

/// Semilla del fixture de selftest (misma en todas las plataformas).
const SELFTEST_SEED: &[u8] = b"moev-selftest-v1";

fn build_local_homogeneous_committee(session_id: u128, k: usize) -> LocalCommittee {
    // Cableado real de `iter-58a` (`ADR-024 §5`): selecciona un comité
    // estrictamente homogéneo vía `LocalCommittee::for_class`.
    let candidates: Vec<CommitteeCandidate> = (0..k)
        .map(|i| CommitteeCandidate {
            node_id: u64::try_from(i + 1).unwrap_or(1),
            hw_class: HardwareClass::Worker8GB,
            score: 800,
        })
        .collect();
    let classes: Vec<HardwareClass> = candidates.iter().map(|c| c.hw_class).collect();
    let req = LocalCommittee::verify_homogeneous_roster(&classes).expect("roster local homogéneo");
    let (committee, _ids) = LocalCommittee::for_class(
        SELFTEST_SEED,
        session_id,
        &candidates,
        k,
        0,
        SimClock::new(),
        Some(req),
    )
    .expect("comité homogéneo local");
    committee
}

fn selftest(opts: &Opts) {
    eprintln!("INFO  selftest: iniciando verificación completa del núcleo");
    let k = opts.k.max(1);
    let committee = build_local_homogeneous_committee(1, k);
    let draft = TinyModel::from_seed(SELFTEST_SEED, ModelConfig::tiny(), Some(6));
    let mut session = SpeculativeSession::new(1, committee, draft, 4, 3);
    let stats = session.run_until(40).expect("sesión del selftest");

    // 1. igualdad bit a bit con la referencia densa (contrato central F1)
    let reference = reference_greedy_tokens(
        &TinyModel::from_seed(SELFTEST_SEED, ModelConfig::tiny(), None),
        3,
        usize::try_from(stats.tokens).unwrap_or(0),
    )
    .expect("referencia");
    assert_eq!(
        reference,
        session.tokens().to_vec(),
        "divergencia con la referencia"
    );

    // 2. estructura de la cadena + firmas por etapa
    session.verify_session_chain().expect("cadena de receipts");
    session
        .verify_with_signatures()
        .expect("firmas de receipts");
    let receipts: usize = session.rounds().iter().map(|r| r.receipts.len()).sum();

    // 3. raíz Merkle del ledger de tokens
    let root = session.tokens_root().expect("raíz de tokens");

    // 4. storage: no sobrescribir un `selftest.moevlog` existente con saldo previo (`iter-64`).
    std::fs::create_dir_all(&opts.data_dir).expect("data dir");
    let primary_log = opts.data_dir.join("selftest.moevlog");
    let log_path = if primary_log.exists() {
        opts.data_dir.join("selftest-check.moevlog")
    } else {
        primary_log
    };
    let mut log = SessionLog::create(&log_path).expect("ledger");
    for r in session.chain() {
        log.append(KIND_RECEIPT, &r.encode())
            .expect("append receipt");
    }
    // No colisionar con `KIND_QUOTA_CONSUMO = 2` (JSON de gateway): la raíz
    // Merkle se guarda aparte en `selftest.root`.
    std::fs::write(opts.data_dir.join("selftest.root"), hex_root(&root)).expect("escribir raíz");
    let reopened = SessionLog::open(&log_path).expect("reabrir ledger");
    assert_eq!(reopened.records().len(), session.chain().len());

    // 5. smoke FFI (buffer + ABI C)
    let ffi = moev_ffi::buffer_smoke().expect("smoke ffi");

    println!(
        "SELFTEST OK | k={k} rondas={} tokens={} α={:.3} b={:.2} receipts={receipts} recomputo={} storage=ok ffi=ok root={}",
        stats.rounds,
        stats.tokens,
        stats.alpha,
        stats.beta,
        stats.recomputo,
        hex_root(&root),
    );
    eprintln!("INFO  selftest: {ffi} bytes de roundtrip FFI verificados");
}

fn bench(opts: &Opts) {
    let k = opts.k.max(1);
    let committee = build_local_homogeneous_committee(7, k);
    let draft = TinyModel::from_seed(SELFTEST_SEED, ModelConfig::tiny(), Some(6));
    let mut session = SpeculativeSession::new(7, committee, draft, 4, 3);
    let target_tokens = opts.rounds.checked_mul(3).unwrap_or_else(|| {
        eprintln!("ERROR: --rounds produce overflow");
        std::process::exit(2);
    });
    let wall = Instant::now();
    let mut per_token: Vec<f64> = Vec::new();
    let before = session.tokens().len();
    let mut round_samples: Vec<f64> = Vec::new();
    while session.tokens().len() < target_tokens {
        let rt0 = Instant::now();
        let rb = session.tokens().len();
        session.run_round().expect("ronda");
        let rem = session.tokens().len().saturating_sub(rb).max(1);
        #[allow(clippy::cast_precision_loss)]
        round_samples.push(rt0.elapsed().as_secs_f64() * 1000.0 / rem as f64);
    }
    let stats = session.stats();
    let emitted = session.tokens().len() - before;
    let wall_ms = wall.elapsed().as_secs_f64() * 1000.0;
    // Ley Spec v1.0 §10.1: `((K-1) * RTT) / b` ms de red por token.
    let hops = k.saturating_sub(1);
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    let net_ms_per_tok = (hops as f64 * opts.rtt_ms as f64) / f64::from(stats.beta.max(1.0));
    for s in round_samples {
        per_token.push(s + net_ms_per_tok);
    }
    let _ = emitted;
    per_token.sort_by(f64::total_cmp);
    let p50 = per_token.get(per_token.len() / 2).copied().unwrap_or(0.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let p95_idx = ((f64::from(u32::try_from(per_token.len()).unwrap_or(u32::MAX)) * 0.95) as usize)
        .min(per_token.len().saturating_sub(1));
    let p95 = per_token.get(p95_idx).copied().unwrap_or(p50);
    let receipts: usize = session.rounds().iter().map(|r| r.receipts.len()).sum();
    std::fs::create_dir_all(&opts.data_dir).expect("data dir");
    let log_path = opts.data_dir.join("bench-session.moevlog");
    let _ = SessionLog::create(&log_path).expect("ledger del bench");
    println!(
        "BENCH OK | k={k} rtt={}ms rondas={} tokens={} α={:.3} b={:.2} | ms/token p50={p50:.2} p95={p95:.2} | wall={wall_ms:.1} ms | receipts={receipts} | log={}",
        opts.rtt_ms,
        stats.rounds,
        stats.tokens,
        stats.alpha,
        stats.beta,
        log_path.display(),
    );
}

fn hex_root(root: &[u8; 32]) -> String {
    // los primeros 8 bytes como u64 BE: 16 caracteres hex exactos
    let mut be = [0u8; 8];
    be.copy_from_slice(&root[..8]);
    format!("{:016x}", u64::from_be_bytes(be))
}
