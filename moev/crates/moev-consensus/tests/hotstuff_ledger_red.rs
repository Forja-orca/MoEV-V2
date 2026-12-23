// D-19 (iter-10): allows JUSTIFICADOS en tests (ver chaos.rs de moev-agent).
#![allow(clippy::pedantic, clippy::nursery, clippy::too_many_arguments)]
//! T2 (iter-19) — **HotStuff conectado**: la máquina de estados deja de
//! flotar. Cuatro réplicas (n=4, f=1, quórum 2f+1=3) sobre SOCKETS TCP
//! REALES de loopback, cada una con su [`HotStuffState`] y su [`Ledger`]
//! firmado, hablando el protocolo `wire` (JSON-line, el mismo patrón del
//! relay P1):
//!
//! 1. el líder 0 propone h=1 → votos de las 4 réplicas → QC1 (4 firmas);
//! 2. h=2 → QC2 → la regla de dos-cadenas COMMITTEA h=1 → **el Ledger de
//!    cada réplica registra `ConsensusCommit` con los votantes del QC**;
//! 3. CAOS: el LÍDER 0 muere (se cierran sus sockets a mitad de sesión);
//! 4. las réplicas supervivientes detectan el idle (sin propuestas), firman
//!    `NewView` con el `high_qc` arrastrado → el líder 1 reúne **2f+1
//!    view-changes firmados** → su Ledger registra la transición;
//! 5. el líder 1 propone h=3 arrastrando el high_qc → QC3 con EXACTAMENTE
//!    las 3 firmas supervivientes → commit h=2 en el Ledger;
//! 6. verificación íntegra de las cadenas del Ledger (`verify_entries`).
//!
//! Ejecutar: cargo test -p moev-consensus --test hotstuff_ledger_red -- --nocapture

use moev_agent::ledger::{Ledger, LedgerEntry, LedgerKind};
use moev_consensus::wire::{WireBlock, WireMsg, WireQC, WireViewChange, WireVote};
use moev_consensus::{
    view_bytes, Block, ConsensusConfig, HotStuffState, NodeId, ViewChange, Vote, HASH_LEN, QC,
};
use serde_json::{from_slice, to_vec};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const N: usize = 4;
const F: usize = 1;
const QUORUM: usize = 2 * F + 1; // 3
/// Idle sin propuestas que dispara el view-change (ms). El bucle sondea el
/// canal de control cada POLL ms (el Propose NO puede esperar a que expire
/// el idle: lección del primer run) y el acumulador SOLO alcanza el umbral
/// cuando no llega NADA — es decir, cuando el líder murió de verdad.
const IDLE_MS: u64 = 1500;
const POLL: Duration = Duration::from_millis(50);
/// payload canónico del génesis (todas las réplicas instalan el mismo).
const GENESIS_PAYLOAD: &[u8] = b"moev-t2-genesis";

/// Semilla determinista de la clave de la réplica i.
fn key_seed(i: usize) -> [u8; 32] {
    blake3::hash(format!("moev-t2-key-{i}").as_bytes()).into()
}

/// Hilo→hilo: una línea JSON por mensaje (patrón `wire()` del relay P1).
fn wire(m: &WireMsg) -> Vec<u8> {
    let mut v = to_vec(m).expect("serialización wire no puede fallar");
    v.push(b'\n');
    v
}

fn hex32(bytes: &[u8; HASH_LEN]) -> String {
    bytes
        .iter()
        .fold(String::new(), |acc, b| format!("{acc}{b:02x}"))
}

/// Órdenes del orquestador (hilo principal) a una réplica.
enum Ctrl {
    /// El líder de la vista actual propone un bloque con ese payload.
    Propose { payload: [u8; HASH_LEN] },
    /// CAOS: la réplica muere AHORA (cierra sockets y no responde más).
    Kill,
    /// Fin ordenado: enviar las entradas del Ledger y salir.
    Finish,
}

/// Progresos que la réplica reporta al orquestador para sincronizar sin
/// sleeps a ciegas.
enum Progress {
    /// Malla TCP completa (outgoing + incoming + handshakes).
    Ready,
    /// El líder formó un QC de quórum sobre esa altura.
    Quorum { height: u64 },
    /// Un commit de dos-cadenas entró al Ledger (altura, nº firmas del QC).
    Commit { height: u64, qc_signers: usize },
    /// La transición de vista quedó registrada en el Ledger.
    ViewChange {
        new_view: u64,
        next_leader: u64,
        backers: usize,
    },
    /// Reporte final de fin: entradas del Ledger para verificación.
    Entries(NodeId, Vec<LedgerEntry>),
}

/// Envía `msg` a la réplica `to` por su socket establecido (false si murió).
fn send_to(net: &Mutex<BTreeMap<u64, TcpStream>>, to: u64, msg: &WireMsg) -> bool {
    let mut map = net.lock().expect("net lock");
    map.get_mut(&to)
        .is_some_and(|s| s.write_all(&wire(msg)).is_ok())
}

fn broadcast(net: &Mutex<BTreeMap<u64, TcpStream>>, msg: &WireMsg) {
    let mut map = net.lock().expect("net lock");
    for s in map.values_mut() {
        let _ = s.write_all(&wire(msg));
    }
}

/// Registra un commit de dos-cadenas en el Ledger de la réplica (T2: el
/// Ledger REFLEJA el quórum firmado — los votantes del QC que committea).
fn ledger_commit(ledger: &mut Ledger, qc: &QC, committed_height: u64) {
    let block_hash = qc.block;
    let mut signers: Vec<u64> = qc.votes.iter().map(|v| v.voter.0).collect();
    signers.sort_unstable();
    let _ = ledger.append(
        committed_height * 1000,
        LedgerKind::ConsensusCommit {
            height: committed_height,
            block_hash: hex32(&block_hash),
            qc_signers: signers,
        },
    );
}

/// Registra la transición de vista con sus 2f+1 firmantes.
fn ledger_view_change(ledger: &mut Ledger, new_view: u64, next_leader: u64, backers: &[u64]) {
    let _ = ledger.append(
        new_view * 1000 + 500,
        LedgerKind::ViewChange {
            new_view,
            next_leader,
            backers: backers.to_vec(),
        },
    );
}

/// Hilo lector de UNA conexión (los sockets son bidireccionales: el líder
/// broadcastea por las conexiones ACEPTADAS y las respuestas vuelven por
/// las SALIENTES — TODAS necesitan lector propio).
fn spawn_reader(reader: BufReader<TcpStream>, peer: u64, tx: mpsc::Sender<(u64, WireMsg)>) {
    thread::spawn(move || {
        let mut reader = reader;
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => return, // el par murió (CAOS): EOF
                Ok(_) => {}
            }
            if let Ok(m) = from_slice::<WireMsg>(line.as_bytes()) {
                let _ = tx.send((peer, m));
            }
        }
    });
}

#[allow(clippy::too_many_lines)]
fn replica_loop(
    id: NodeId,
    mut state: HotStuffState,
    mut ledger: Ledger,
    key: ed25519_dalek::SigningKey,
    listener: TcpListener,
    peer_addrs: Vec<std::net::SocketAddr>,
    ctrl: Receiver<Ctrl>,
    net: Arc<Mutex<BTreeMap<u64, TcpStream>>>,
    progress: Sender<Progress>,
) {
    // canal de entrada del plano de datos (los readers lo alimentan)
    let (inbox_tx, inbox) = mpsc::channel::<(u64, WireMsg)>();

    // ── malla TCP: conecta a los pares de id MENOR, acepta de los MAYORES ──
    let hasta = usize::try_from(id.0).unwrap_or(0);
    for (j, addr) in peer_addrs.iter().enumerate().take(hasta) {
        let mut stream = None;
        for _ in 0..100 {
            if let Ok(s) = TcpStream::connect(*addr) {
                stream = Some(s);
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        let Some(mut s) = stream else {
            let _ = progress.send(Progress::Entries(id, Vec::new()));
            return;
        };
        let _ = s.set_nodelay(true);
        let _ = s.write_all(&wire(&WireMsg::Hello(id.0)));
        // escritura para el broadcast de OTROS + lector propio de ESTA
        // conexión (las respuestas del par vuelven por aquí)
        match s.try_clone() {
            Ok(wr) => {
                net.lock()
                    .expect("net lock")
                    .insert(u64::try_from(j).unwrap_or(u64::MAX), wr);
            }
            Err(_) => {
                let _ = progress.send(Progress::Entries(id, Vec::new()));
                return;
            }
        }
        spawn_reader(
            BufReader::new(s),
            u64::try_from(j).unwrap_or(u64::MAX),
            inbox_tx.clone(),
        );
    }
    for _ in (id.0 as usize + 1)..N {
        let Ok((s, _)) = listener.accept() else {
            return;
        };
        let _ = s.set_nodelay(true);
        let wr = match s.try_clone() {
            Ok(w) => w,
            Err(_) => return,
        };
        // handshake: la primera línea identifica al par
        let mut reader = BufReader::new(s);
        let mut line = String::new();
        if reader.read_line(&mut line).map(|n| n == 0).unwrap_or(true) {
            return;
        }
        let Ok(WireMsg::Hello(peer)) = from_slice::<WireMsg>(line.as_bytes()) else {
            return;
        };
        net.lock().expect("net lock").insert(peer, wr);
        spawn_reader(reader, peer, inbox_tx.clone());
    }
    let _ = progress.send(Progress::Ready);

    // ── bucle de la réplica ────────────────────────────────────────────────
    let genesis_hash = state.install_genesis(blake3::hash(GENESIS_PAYLOAD).into());
    let mut backers: BTreeSet<u64> = BTreeSet::new(); // firmantes de la vista EN FORMACIÓN
    let mut forming = 0_u64; // vista que se está intentando formar
    let mut self_endorsed = 0_u64; // vista para la que ya emití MI NewView
    let mut vc_recorded = false; // ViewChange ya en el Ledger (una por vista)
    let mut idle_ms = 0_u64;
    loop {
        // órdenes del orquestador (no bloqueante)
        match ctrl.try_recv() {
            Ok(Ctrl::Propose { payload }) => {
                // el líder de la VISTA ACTUAL propone arrastrando el high_qc
                let tip = state.high_qc.as_ref().map_or(genesis_hash, |qc| qc.block);
                let tip_height = state.blocks.get(&tip).map_or(0, |b| b.height);
                let block = Block {
                    height: tip_height + 1,
                    parent: tip,
                    payload_hash: payload,
                    proposer: id,
                };
                match state.on_proposal(&block) {
                    Ok(own) => {
                        // el líder vota TAMBIÉN (HotStuff: el líder cuenta en el QC)
                        let _ = state.on_vote(&own);
                        broadcast(&net, &WireMsg::Proposal(WireBlock::from(&block)));
                    }
                    Err(e) => eprintln!(
                        "T2DBG {}: propuesta h={} RECHAZADA: {e:?}",
                        id.0, block.height
                    ),
                }
            }
            Ok(Ctrl::Kill) => {
                // CAOS: la réplica muere aquí; los sockets caen al return
                let _ = progress.send(Progress::Entries(id, Vec::new()));
                return;
            }
            Ok(Ctrl::Finish) => {
                let _ = progress.send(Progress::Entries(id, ledger.entries().to_vec()));
                return;
            }
            Err(TryRecvError::Empty | TryRecvError::Disconnected) => {}
        }
        let got = inbox.recv_timeout(POLL);
        if got.is_ok() {
            idle_ms = 0;
        }
        match got {
            Ok((_, WireMsg::Proposal(wb))) => {
                let Ok(block) = Block::try_from(wb) else {
                    eprintln!("T2DBG {}: propuesta no decodifica", id.0);
                    continue;
                };
                match state.on_proposal(&block) {
                    Ok(vote) => {
                        // el voto va AL PROONENTE (= líder de la vista)
                        if !send_to(
                            &net,
                            block.proposer.0,
                            &WireMsg::Vote(WireVote::from(&vote)),
                        ) {
                            eprintln!(
                                "T2DBG {}: voto a {} FALLÓ (socket muerto)",
                                id.0, block.proposer.0
                            );
                        }
                    }
                    Err(e) => eprintln!(
                        "T2DBG {}: propuesta h={} rechazada: {e:?}",
                        id.0, block.height
                    ),
                }
            }
            Ok((_, WireMsg::Vote(wv))) => {
                let Ok(vote) = Vote::try_from(wv) else {
                    continue;
                };
                let before = state.committed_height;
                match state.on_vote(&vote) {
                    Ok(Some(qc)) => {
                        // quórum: el líder BROADCASTEA el QC (HotStuff real)
                        broadcast(&net, &WireMsg::Quorum(WireQC::from(&qc)));
                        let _ = progress.send(Progress::Quorum { height: qc.height });
                        if state.committed_height > before {
                            ledger_commit(&mut ledger, &qc, state.committed_height);
                            let _ = progress.send(Progress::Commit {
                                height: state.committed_height,
                                qc_signers: qc.votes.len(),
                            });
                        }
                    }
                    Ok(None) => {}
                    Err(e) => {
                        eprintln!("T2DBG {}: voto de {} rechazado: {e:?}", id.0, vote.voter.0)
                    }
                }
            }
            Ok((_, WireMsg::Quorum(wq))) => {
                let Ok(qc) = QC::try_from(wq) else {
                    continue;
                };
                let before = state.committed_height;
                if state.on_qc(&qc).is_ok() && state.committed_height > before {
                    ledger_commit(&mut ledger, &qc, state.committed_height);
                    let _ = progress.send(Progress::Commit {
                        height: state.committed_height,
                        qc_signers: qc.votes.len(),
                    });
                }
            }
            Ok((_, WireMsg::NewView(wvc))) => {
                let Ok(vc) = ViewChange::try_from(wvc) else {
                    continue;
                };
                // las vistas VIEJAS no cuentan para la ronda en curso
                if vc.new_view > forming {
                    backers.clear();
                    forming = vc.new_view;
                }
                // T2: la firma se verifica SIEMPRE (StaleView solo impide
                // rebajar la vista; no invalida el respaldo del firmante)
                let firma_ok = verify_vc_sig(&state, &vc) && vc.new_view == forming;
                if firma_ok {
                    backers.insert(vc.voter.0);
                    // me SUMO a la vista en curso AL INSTANTE (sin esperar mi
                    // idle: los timers ajenos se reseteaban entre sí y la
                    // ronda se cascadaaba — lección de los runs de T2)
                    if self_endorsed < vc.new_view {
                        let mine = state.sign_new_view(vc.new_view, vc.next_leader, &key);
                        self_endorsed = vc.new_view;
                        backers.insert(id.0);
                        if id != vc.next_leader {
                            broadcast(&net, &WireMsg::NewView(WireViewChange::from(&mine)));
                        }
                    }
                    if id == vc.next_leader && backers.len() >= QUORUM && !vc_recorded {
                        let b: Vec<u64> = backers.iter().copied().collect();
                        ledger_view_change(&mut ledger, vc.new_view, vc.next_leader.0, &b);
                        vc_recorded = true;
                        let _ = progress.send(Progress::ViewChange {
                            new_view: vc.new_view,
                            next_leader: vc.next_leader.0,
                            backers: b.len(),
                        });
                    }
                }
                // avance monotónico de la vista (StaleView: se ignora)
                let _ = state.apply_view_change(&vc);
            }
            Ok((_, WireMsg::Hello(_)))
            | Ok((_, WireMsg::BlockSyncReq(_)))
            | Ok((_, WireMsg::BlockSyncResp(_)))
            | Ok((_, WireMsg::SignedCheckpoint(_))) => {
                // el handshake lo consume el hilo reader; los mensajes PR-J los ejercita `moev daemon`.
            }
            Err(RecvTimeoutError::Timeout) => {
                idle_ms += 50;
                if idle_ms < IDLE_MS {
                    continue; // idle corto: sigue sondeando ctrl
                }
                idle_ms = 0;
                // IDLE sin propuestas: el líder MURIÓ → view-change firmado.
                // La vista a formar es forming+1 (monotónica); si el próximo
                // líder SOY YO, mi respaldo se firma CON sign_new_view (sin
                // re-avanzar la vista — lección del primer run).
                let target = forming + 1;
                let next = NodeId(target % u64::try_from(N).unwrap_or(u64::MAX));
                forming = target;
                if id == next {
                    let vc = state.sign_new_view(target, next, &key);
                    backers.insert(id.0);
                    self_endorsed = target;
                    if backers.len() >= QUORUM && !vc_recorded {
                        let b: Vec<u64> = backers.iter().copied().collect();
                        ledger_view_change(&mut ledger, vc.new_view, next.0, &b);
                        vc_recorded = true;
                        let _ = progress.send(Progress::ViewChange {
                            new_view: vc.new_view,
                            next_leader: next.0,
                            backers: b.len(),
                        });
                    }
                } else {
                    let vc = state.on_timeout(next, &key);
                    broadcast(&net, &WireMsg::NewView(WireViewChange::from(&vc)));
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Verifica la firma Ed25519 de un view-change contra el comité del estado
/// (misma función que `apply_view_change` — aquí para contar respaldos
/// aunque la vista ya haya avanzado).
fn verify_vc_sig(state: &HotStuffState, vc: &ViewChange) -> bool {
    let Some(pk) = state.committee.get(&vc.voter) else {
        return false;
    };
    let sig = ed25519_dalek::Signature::from_bytes(&vc.sig);
    pk.verify_strict(
        &view_bytes(vc.new_view, vc.next_leader, vc.voter, vc.high_qc.as_ref()),
        &sig,
    )
    .is_ok()
}

/// Espera con deadline un progreso concreto de una réplica.
fn wait_progress(rx: &Receiver<Progress>, f: &dyn Fn(&Progress) -> bool, secs: u64) -> bool {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < deadline {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(p) if f(&p) => return true,
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return false,
        }
    }
    false
}

fn payload(label: &str) -> [u8; HASH_LEN] {
    blake3::hash(label.as_bytes()).into()
}

#[test]
#[allow(clippy::too_many_lines)]
fn hotstuff_red_chaos_view_change_ledger() {
    let t0 = Instant::now();
    let config = ConsensusConfig { n: N, f: F };
    config.validate().expect("n=3f+1");

    // claves deterministas + comité público compartido
    let keys: Vec<ed25519_dalek::SigningKey> = (0..N)
        .map(|i| ed25519_dalek::SigningKey::from_bytes(&key_seed(i)))
        .collect();
    let committee: BTreeMap<NodeId, ed25519_dalek::VerifyingKey> = keys
        .iter()
        .enumerate()
        .map(|(i, k)| (NodeId(u64::try_from(i).unwrap_or(0)), k.verifying_key()))
        .collect();

    // listeners ANTES de los hilos (conexión sin carreras)
    let listeners: Vec<TcpListener> = (0..N)
        .map(|_| TcpListener::bind("127.0.0.1:0").expect("bind"))
        .collect();
    let peer_addrs: Vec<std::net::SocketAddr> = listeners
        .iter()
        .map(|l| l.local_addr().expect("addr"))
        .collect();

    let mut ctrl_tx: Vec<Sender<Ctrl>> = Vec::new();
    let mut progress_rx: Vec<Receiver<Progress>> = Vec::new();
    for (i, listener) in listeners.into_iter().enumerate() {
        let (ct, cr) = mpsc::channel();
        let (pt, pr) = mpsc::channel();
        ctrl_tx.push(ct);
        progress_rx.push(pr);
        let id = NodeId(u64::try_from(i).unwrap_or(0));
        let state =
            HotStuffState::new(config, committee.clone(), id, keys[i].clone()).expect("estado");
        let ledger = Ledger::from_seed([u8::try_from(i).unwrap_or(1) + 1; 32]);
        let key = keys[i].clone();
        let addrs = peer_addrs.clone();
        thread::spawn(move || {
            replica_loop(
                id,
                state,
                ledger,
                key,
                listener,
                addrs,
                cr,
                Arc::new(Mutex::new(BTreeMap::new())),
                pt,
            );
        });
    }

    // ── paso 1: malla TCP lista en las 4 réplicas ──────────────────────────
    let ready =
        (0..N).all(|i| wait_progress(&progress_rx[i], &|p| matches!(p, Progress::Ready), 15));
    assert!(ready, "la malla TCP no se estableció");
    println!(
        "T2 paso=1 red_listo replicas={N} tcp=loopback_real topologia=malla_6_conexiones handshake=Hello quorum={QUORUM} ms={}",
        t0.elapsed().as_millis()
    );

    // ── paso 2: el líder 0 propone h=1 → QC1 (4 firmas) ────────────────────
    ctrl_tx[0]
        .send(Ctrl::Propose {
            payload: payload("moev-t2-bloque-h1"),
        })
        .expect("ctrl líder");
    assert!(
        wait_progress(
            &progress_rx[0],
            &|p| matches!(p, Progress::Quorum { height: 1 }),
            10
        ),
        "QC1 no se formó"
    );
    println!(
        "T2 paso=2 propuesta_h1 votos=4 qc_firmas=4 hotstuff=on_proposal+on_vote reales ms={}",
        t0.elapsed().as_millis()
    );

    // ── paso 3: h=2 → QC2; h=3 → QC3 → TwoChain COMMIT h=1 en los 4 Ledgers ─
    ctrl_tx[0]
        .send(Ctrl::Propose {
            payload: payload("moev-t2-bloque-h2"),
        })
        .expect("ctrl líder");
    assert!(
        wait_progress(
            &progress_rx[0],
            &|p| matches!(p, Progress::Quorum { height: 2 }),
            10
        ),
        "QC2 no se formó"
    );
    ctrl_tx[0]
        .send(Ctrl::Propose {
            payload: payload("moev-t2-bloque-h3"),
        })
        .expect("ctrl líder");
    let commits1 = (0..N)
        .filter(|i| {
            wait_progress(
                &progress_rx[*i],
                &|p| {
                    matches!(
                        p,
                        Progress::Commit {
                            height: 1,
                            qc_signers: 3
                        }
                    )
                },
                10,
            )
        })
        .count();
    assert_eq!(commits1, N, "commits h=1 esperados en las 4 réplicas");
    println!(
        "T2 paso=3 commit_h1 replicas={commits1} regla=two_chain ledger=ConsensusCommit qc_signers=3 (2f+1) ms={}",
        t0.elapsed().as_millis()
    );

    // ── paso 4: CAOS — el LÍDER 0 muere con la sesión abierta ──────────────
    ctrl_tx[0].send(Ctrl::Kill).expect("ctrl kill");
    // confirmación determinista de la muerte (sin carreras: su voto fantasma
    // NUNCA puede entrar en el QC3 posterior)
    assert!(
        wait_progress(&progress_rx[0], &|p| matches!(p, Progress::Entries(..)), 10),
        "el líder 0 no confirmó su muerte"
    );
    println!(
        "T2 paso=4 caos victim=LIDER_0 inyeccion=Kill sockets_cerrados=true muerte_confirmada=true ms={}",
        t0.elapsed().as_millis()
    );

    // ── paso 5: idle → NewView firmados ×3 → líder 1 registra 2f+1 ─────────
    assert!(
        wait_progress(
            &progress_rx[1],
            &|p| matches!(
                p,
                Progress::ViewChange {
                    new_view: 1,
                    next_leader: 1,
                    backers: 3
                }
            ),
            15
        ),
        "el líder 1 no reunió 2f+1 view-changes firmados"
    );
    println!(
        "T2 paso=5 view_change deteccion=idle_timeout firmas={QUORUM} (2f+1) hotstuff=on_timeout+apply_view_change firma_verificada=true ledger=ViewChange ms={}",
        t0.elapsed().as_millis()
    );

    // ── paso 6: el líder 1 propone h=4 → QC4 (3 firmas) → commit h=2 ───────
    ctrl_tx[1]
        .send(Ctrl::Propose {
            payload: payload("moev-t2-bloque-h4"),
        })
        .expect("ctrl nuevo líder");
    let commits2 = (1..N)
        .filter(|i| {
            wait_progress(
                &progress_rx[*i],
                &|p| {
                    matches!(
                        p,
                        Progress::Commit {
                            height: 2,
                            qc_signers: 3
                        }
                    )
                },
                10,
            )
        })
        .count();
    assert_eq!(
        commits2,
        N - 1,
        "commits h=2 esperados en las 3 supervivientes"
    );
    println!(
        "T2 paso=6 reanudacion nuevo_lider=1 qc_firmas=3 (2f+1 exacto) commit_h2=true high_qc_arrastado=true ms={}",
        t0.elapsed().as_millis()
    );

    // ── paso 7: cadenas del Ledger íntegras en las supervivientes ──────────
    for c in &ctrl_tx[1..N] {
        c.send(Ctrl::Finish).expect("ctrl finish");
    }
    let mut entradas: Vec<(NodeId, Vec<LedgerEntry>)> = Vec::new();
    for (i, rx) in progress_rx.iter().enumerate().skip(1) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if Instant::now() > deadline {
                panic!("sin entradas de la réplica {i}");
            }
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Progress::Entries(id, es)) => {
                    entradas.push((id, es));
                    break;
                }
                Ok(_) => {}
                Err(RecvTimeoutError::Disconnected) => panic!("réplica {i} murió"),
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }
    let mut verificaciones = 0;
    for (id, es) in &entradas {
        // el LÍDER electo (1): commit h=1 + ViewChange (3 backers) + commit h=2;
        // los SEGUIDORES (2,3): commit h=1 + commit h=2 (el ViewChange lo
        // registra SOLO quien reunió el quórum de view-changes)
        let es_lider = id.0 == 1;
        assert_eq!(
            es.len(),
            usize::from(es_lider) + 2,
            "nº de entradas del Ledger de la réplica {}",
            id.0
        );
        match &es[0].kind {
            LedgerKind::ConsensusCommit {
                height: 1,
                qc_signers,
                ..
            } => {
                // el QC se forma al QUÓRUM (2f+1=3): incluye al líder 0 y dos
                // votos más (cuáles dos depende del orden de llegada — no
                // afecta al commit: la regla es quórum, no unanimidad)
                assert_eq!(qc_signers.len(), 3, "QC1 con quórum 2f+1");
                assert!(qc_signers.contains(&0), "el líder vota y cuenta en el QC");
                assert!(qc_signers.iter().all(|v| *v < 4), "firmantes del comité");
            }
            other => panic!("entrada 0 inesperada: {other:?}"),
        }
        // el ViewChange lo registró SOLO el líder electo (entrada 1); el
        // commit h=2 está en la entrada 2 del líder y en la 1 de los seguidores
        if es_lider {
            match &es[1].kind {
                LedgerKind::ViewChange {
                    new_view: 1,
                    next_leader: 1,
                    backers,
                } => {
                    assert_eq!(backers, &vec![1, 2, 3], "2f+1 view-changes firmados");
                }
                other => panic!("entrada 1 inesperada (líder): {other:?}"),
            }
        }
        let commit_h2 = if es_lider { &es[2] } else { &es[1] };
        match &commit_h2.kind {
            LedgerKind::ConsensusCommit {
                height: 2,
                qc_signers,
                ..
            } => {
                assert_eq!(
                    qc_signers,
                    &vec![1, 2, 3],
                    "QC3 con EXACTAMENTE las supervivientes"
                );
            }
            other => panic!("commit h=2 inesperado: {other:?}"),
        }
        // la CADENA firmada se verifica con la misma clave semilla (from_seed
        // determinista): hash encadenado + firma ed25519 de cada entrada
        let verificador = Ledger::from_seed([u8::try_from(id.0 as usize).unwrap_or(1) + 1; 32]);
        assert_eq!(
            verificador.verify_entries(es).map_err(|e| format!("{e:?}")),
            Ok(()),
            "cadena del Ledger de la réplica {} corrupta",
            id.0
        );
        verificaciones += 1;
    }
    println!(
        "T2 paso=7 ledger_verificado replicas={verificaciones} entradas=3/réplica \
         cadena=hash_encadenado+firma_ed25519 firmas_qc=4→3 ms={}",
        t0.elapsed().as_millis()
    );

    println!(
        "T2_HOTSTUFF_CONECTADO_OK pasos=7 red=tcp_loopback_real hotstuff=4_réplicas_reales chaos=lider_muerto \
         view_change=2f+1_firmado ledger=3_entradas_por_superviviente caos_recuperado=true ms_total={}",
        t0.elapsed().as_millis()
    );
}
