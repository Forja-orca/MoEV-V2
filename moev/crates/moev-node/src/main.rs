//! Nodo de `MoEV` (binario): selftest del núcleo y bench de sesión.

#![forbid(unsafe_code)]

use moev_core::committee::{CommitteeCandidate, LocalCommittee};
use moev_core::credit::HardwareClass;
use moev_core::model::{ModelConfig, TinyModel};
use moev_core::platform::sim::SimClock;
use moev_core::storage::{
    SessionLog, KIND_AUDIT_CERTIFICATE, KIND_AUDIT_EVENT, KIND_CLUSTER_CREDIT, KIND_DRAND_BEACON,
    KIND_QUOTA_APORTE, KIND_QUOTA_CONSUMO, KIND_RECEIPT, KIND_TRANSPARENCY_LEAF,
    KIND_TRANSPARENCY_STH,
};
use moev_core::verify::{reference_greedy_tokens, SpeculativeSession};
use std::io::Write as _;
use std::path::PathBuf;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cmd = args.get(1).map_or("help", String::as_str);
    match cmd {
        "selftest" => selftest(&parse_opts(&args)),
        "bench" => bench(&parse_opts(&args)),
        "profile" => profile(&args),
        "saldo" => saldo(&parse_opts(&args)),
        "placement" => std::process::exit(moev_node::placement_cli::run_cli(&args)),
        #[cfg(feature = "auditor")]
        "auditor" => auditor(&args),
        #[cfg(not(feature = "auditor"))]
        "auditor" => {
            eprintln!("ERROR: este binario se compiló sin la feature `auditor`");
            std::process::exit(2);
        }
        #[cfg(feature = "daemon")]
        "daemon" => moev_node::daemon::run_cli(&args),
        #[cfg(not(feature = "daemon"))]
        "daemon" => {
            eprintln!("ERROR: este binario se compiló sin la feature `daemon`");
            std::process::exit(2);
        }
        _ => {
            eprintln!(
                "uso: moev <selftest|bench|profile|saldo|placement|auditor|daemon> [--data-dir RUTA] [--k N] [--rounds N] [--rtt-ms N] [--config RUTA.toml]"
            );
            std::process::exit(2);
        }
    }
}

/// Roles de donación del nodo (mandato v1.2 C1: prefill-first) y rol auditor
/// puro sin inferencia (`ADR-027`, `iter-76`).
const ROLES: [&str; 4] = ["prefill", "decode", "both", "auditor"];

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
    let audit_events = records
        .iter()
        .filter(|r| r.kind == KIND_AUDIT_EVENT)
        .count();
    let audit_certs = records
        .iter()
        .filter(|r| r.kind == KIND_AUDIT_CERTIFICATE)
        .count();
    let ct_leaves = records
        .iter()
        .filter(|r| r.kind == KIND_TRANSPARENCY_LEAF)
        .count();
    let ct_sths = records
        .iter()
        .filter(|r| r.kind == KIND_TRANSPARENCY_STH)
        .count();
    let drand_beacons = records
        .iter()
        .filter(|r| r.kind == KIND_DRAND_BEACON)
        .count();
    println!(
        "saldo local ({}): receipts(kind=0)={receipts} · aportes(kind=1)={aportes} · consumos(kind=2)={consumos} · cluster_credit(kind=3)={cluster_credits} · audit(kind=4)={audit_events} · ct_leaf(kind=5)={ct_leaves} · ct_sth(kind=6)={ct_sths} · drand(kind=7)={drand_beacons} · audit_cert(kind=8)={audit_certs}",
        path.display()
    );
}

/// Perfil de donación del operador: `moev profile [set prefill|decode|both] [--data-dir RUTA]`.
fn profile(args: &[String]) {
    let mut data_dir = PathBuf::from("/tmp/moev-data");
    let mut positional: Vec<&str> = Vec::new();
    let mut i = 2;
    while i < args.len() {
        if args[i] == "--data-dir" {
            i += 1;
            let Some(v) = args.get(i) else {
                eprintln!("ERROR: falta valor para --data-dir");
                std::process::exit(2);
            };
            data_dir = PathBuf::from(v);
        } else {
            positional.push(args[i].as_str());
        }
        i += 1;
    }
    let path = data_dir.join("profile");
    let current = std::fs::read_to_string(&path)
        .map(|s| s.trim().to_string())
        .ok()
        .filter(|s| ROLES.contains(&s.as_str()))
        .unwrap_or_else(|| "prefill".to_string());
    match positional.as_slice() {
        ["set", role] if ROLES.contains(role) => {
            if let Err(e) = write_profile_atomic(&data_dir, &path, role) {
                eprintln!("ERROR persistir perfil: {e}");
                std::process::exit(1);
            }
            println!("perfil fijado: {role} (persistido en {})", path.display());
        }
        ["set", other] => {
            eprintln!("rol inválido: {other} (roles: prefill|decode|both|auditor)");
            std::process::exit(2);
        }
        ["set"] => {
            eprintln!("uso: moev profile set prefill|decode|both|auditor [--data-dir RUTA]");
            std::process::exit(2);
        }
        [] => {
            println!("perfil actual: {current} (roles: prefill|decode|both|auditor — por defecto prefill)");
        }
        _ => {
            eprintln!("uso: moev profile [set prefill|decode|both|auditor] [--data-dir RUTA]");
            std::process::exit(2);
        }
    }
}

fn write_profile_atomic(
    data_dir: &std::path::Path,
    path: &std::path::Path,
    role: &str,
) -> std::io::Result<()> {
    std::fs::create_dir_all(data_dir)?;
    let tmp = data_dir.join(format!("profile.tmp.{}", std::process::id()));
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(role.as_bytes())?;
    f.sync_all()?;
    drop(f);
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

/// `moev auditor start` — loop desatendido del auditor (`iter-77`, `ADR-027`).
///
/// Pide trabajos al gateway rico (`GET /v1/audit/work`), verifica receipts y
/// pruebas de inclusión, firma `AUDV1` y lo envía a `POST /v1/audit/verdict`.
/// La API key Bearer se lee de `MOEV_AUDITOR_API_KEY` (nunca por argumentos).
/// La clave Ed25519 del auditor es un fichero semilla de 32 B (se crea 0600 si
/// no existe); su clave pública se imprime al arrancar para configurarla en
/// `audit_auditor_pubkeys` del gateway rico.
#[cfg(feature = "auditor")]
#[allow(clippy::too_many_lines)]
fn auditor(args: &[String]) {
    use moev_gateway::auditor::{
        load_or_create_key_file, run_forever, run_once, validate_rich_url, AuditorConfig,
        API_KEY_ENV,
    };
    const USO: &str = "uso: moev auditor start --rich-url URL --node-id N [--key-file RUTA] [--data-dir RUTA] [--interval-secs N] [--once]";
    if args.get(2).map(String::as_str) != Some("start") {
        eprintln!("{USO}");
        eprintln!("  API key Bearer del gateway rico en la variable de entorno {API_KEY_ENV}");
        std::process::exit(2);
    }
    let mut rich_url: Option<String> = None;
    let mut node_id: Option<u64> = None;
    let mut data_dir = PathBuf::from("/tmp/moev-data");
    let mut key_file: Option<PathBuf> = None;
    let mut interval_secs: u64 = 10;
    let mut once = false;
    let mut i = 3;
    while i < args.len() {
        match args[i].as_str() {
            "--rich-url" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("ERROR: falta valor para --rich-url");
                    std::process::exit(2);
                };
                rich_url = Some(v.clone());
            }
            "--node-id" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("ERROR: falta valor para --node-id");
                    std::process::exit(2);
                };
                let parsed: u64 = v.parse().unwrap_or_else(|_| {
                    eprintln!("ERROR: --node-id inválido: {v}");
                    std::process::exit(2);
                });
                if parsed == 0 || parsed == moev_core::audit::SAMPLING_CHALLENGER_ID {
                    eprintln!("ERROR: --node-id debe estar en 1..u64::MAX-1");
                    std::process::exit(2);
                }
                node_id = Some(parsed);
            }
            "--key-file" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("ERROR: falta valor para --key-file");
                    std::process::exit(2);
                };
                key_file = Some(PathBuf::from(v));
            }
            "--data-dir" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("ERROR: falta valor para --data-dir");
                    std::process::exit(2);
                };
                data_dir = PathBuf::from(v);
            }
            "--interval-secs" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("ERROR: falta valor para --interval-secs");
                    std::process::exit(2);
                };
                let parsed: u64 = v.parse().unwrap_or_else(|_| {
                    eprintln!("ERROR: --interval-secs inválido: {v}");
                    std::process::exit(2);
                });
                if parsed == 0 {
                    eprintln!("ERROR: --interval-secs debe ser >= 1");
                    std::process::exit(2);
                }
                interval_secs = parsed;
            }
            "--once" => once = true,
            "-h" | "--help" => {
                println!("{USO}");
                return;
            }
            other => {
                eprintln!("ERROR: argumento desconocido: {other}");
                eprintln!("{USO}");
                std::process::exit(2);
            }
        }
        i += 1;
    }
    let Some(rich_url_raw) = rich_url else {
        eprintln!("ERROR: falta --rich-url");
        std::process::exit(2);
    };
    let Some(node_id) = node_id else {
        eprintln!("ERROR: falta --node-id");
        std::process::exit(2);
    };
    let rich_url = validate_rich_url(&rich_url_raw).unwrap_or_else(|e| {
        eprintln!("ERROR: {e}");
        std::process::exit(2);
    });
    let api_key = std::env::var(API_KEY_ENV)
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            eprintln!("ERROR: falta la API key del gateway rico en {API_KEY_ENV}");
            std::process::exit(2);
        });
    let key_path = key_file.unwrap_or_else(|| data_dir.join("auditor.key"));
    let signing_key = load_or_create_key_file(&key_path).unwrap_or_else(|e| {
        eprintln!("ERROR: {e}");
        std::process::exit(1);
    });
    let cfg = AuditorConfig {
        rich_url,
        api_key,
        node_id,
        signing_key,
        interval_secs,
    };
    eprintln!(
        "moev auditor: node_id={} pubkey={} rich={} intervalo={}s",
        cfg.node_id,
        cfg.pubkey_hex(),
        cfg.rich_url,
        cfg.interval_secs.max(1)
    );
    if once {
        match run_once(&cfg) {
            Ok(r) => println!(
                "AUDITOR PASS OK jobs={} verdicts={} valid={} invalid={} skipped={} errors={} certificates={}",
                r.jobs_seen,
                r.verdicts_sent,
                r.valid,
                r.invalid,
                r.skipped,
                r.errors,
                r.certificates_persisted
            ),
            Err(e) => {
                eprintln!("ERROR auditor: {e}");
                std::process::exit(1);
            }
        }
    } else {
        eprintln!("moev auditor: loop desatendido iniciado (Ctrl-C para salir)");
        run_forever(&cfg);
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
                let parsed: usize = v.parse().unwrap_or_else(|_| {
                    eprintln!("ERROR: --k inválido: {v}");
                    std::process::exit(2);
                });
                if parsed == 0 {
                    eprintln!("ERROR: --k debe ser >= 1");
                    std::process::exit(2);
                }
                o.k = parsed;
            }
            "--rounds" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("ERROR: falta valor para --rounds");
                    std::process::exit(2);
                };
                let parsed: usize = v.parse().unwrap_or_else(|_| {
                    eprintln!("ERROR: --rounds inválido: {v}");
                    std::process::exit(2);
                });
                if parsed == 0 {
                    eprintln!("ERROR: --rounds debe ser >= 1");
                    std::process::exit(2);
                }
                o.rounds = parsed;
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
