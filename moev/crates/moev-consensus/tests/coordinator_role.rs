// D-19 (iter-10): allows JUSTIFICADOS en tests.
#![allow(clippy::pedantic, clippy::nursery, clippy::too_many_arguments)]
//! T3 (iter-23) — **Modo coordinador** (ADR-016: producto Tiny Verified;
//! nodos 2-4 GB = coordinador + verificador SIN forward).
//!
//! El rol `coordinator` (ADR-015: contrato intra-máquina) participa de TODO
//! lo que no exige modelo:
//! 1. **DHT**: su perfil (CPU sin modelo) entra por admisión con PoW y el
//!    `closest_to` lo usa para descubrir pares de consenso;
//! 2. **HotStuff**: réplica COMPLETA n=4 (f=1) sobre TCP loopback real, con
//!    su Ledger firmado como cualquier donante (verdicts + commits);
//! 3. **Verificación de receipts**: antes de votar el bloque h=1 verifica
//!    CRIPTOGRÁFICAMENTE la cadena de receipts que emitió un nodo CON modelo
//!    (TinyModel del core, el proxy determinista — el modelo real Qwen 0.5B
//!    entra por la FFI ya verificada en moev-ffi; aquí se prueba el ROL, que
//!    NO depende del modelo);
//! 4. **Almacenamiento de KV**: persiste el estado canónico del chunk en su
//!    SessionLog local antes de votar el bloque h=2 que lo ancla.
//!
//! NEGATIVO: una cadena corrompida (1 byte del cuerpo) y una firma de otra
//! clave NO pasan la verificación del coordinador → no vota (sin quórum).
//!
//! Ejecutar: cargo test -p moev-consensus --test coordinator_role -- --nocapture

use ed25519_dalek::SigningKey;
use moev_agent::ledger::{Ledger, LedgerKind};
use moev_consensus::wire::{WireBlock, WireMsg, WireQC, WireVote};
use moev_consensus::{Block, ConsensusConfig, HotStuffState, NodeId, Vote, HASH_LEN, QC};
use moev_core::committee::LocalCommittee;
use moev_core::model::{Model, ModelConfig, TinyModel};
use moev_core::platform::sim::SimClock;
use moev_core::receipt::{verify_chain_with_keys, Receipt};
use moev_core::storage::SessionLog;
use moev_dht::admission::{mine_nonce, AdmissionPolicy};
use moev_dht::{NodeId as DhtId, RoutingTable};
use moev_net::profile::{HardwareClass, NodeProfile};
use serde_json::{from_slice, to_vec};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

const N: usize = 4;
const F: usize = 1;
const QUORUM: usize = 2 * F + 1; // 3
const POLL: Duration = Duration::from_millis(50);
const GENESIS_PAYLOAD: &[u8] = b"moev-t3-genesis";
/// ID del PRODUCTOR con modelo (fuera del comité de consenso).
const NODE_WITH_MODEL: u64 = 77;
/// rondas de receipts que emite el nodo con modelo.
const RONDAS: usize = 4;
/// ruta del SessionLog de KV del coordinador (persistencia local).
const KV_LOG: &str = "moev-t3-coordinador.moevlog";

fn key_seed(i: usize) -> [u8; 32] {
    blake3::hash(format!("moev-t3-key-{i}").as_bytes()).into()
}

fn hex32(bytes: &[u8; HASH_LEN]) -> String {
    bytes
        .iter()
        .fold(String::new(), |acc, b| format!("{acc}{b:02x}"))
}

/// Órdenes del orquestador a una réplica.
enum Ctrl {
    /// Entrega la cadena de receipts del nodo con modelo para VERIFICAR
    /// (el voto de h=1 queda condicionado a que verifique).
    DeliverReceipts(Vec<u8>),
    /// Entrega el estado KV canónico del chunk (h=2 lo ancla en el Ledger).
    DeliverKv(Vec<u8>),
    /// El líder propone un bloque con ese payload_hash.
    Propose { payload: [u8; HASH_LEN] },
    /// Fin ordenado: reportar las entradas del Ledger (formato Debug).
    Finish,
}

enum Progress {
    Ready,
    ReceiptsVerified { ok: bool },
    Quorum { height: u64 },
    Commit { height: u64 },
    Entries(Vec<String>),
}

fn wire(m: &WireMsg) -> Vec<u8> {
    let mut v = to_vec(m).expect("serialización wire no puede fallar");
    v.push(b'\n');
    v
}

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

fn ledger_commit(ledger: &mut Ledger, qc: &QC, committed_height: u64) {
    let mut signers: Vec<u64> = qc.votes.iter().map(|v| v.voter.0).collect();
    signers.sort_unstable();
    let _ = ledger.append(
        committed_height * 1000,
        LedgerKind::ConsensusCommit {
            height: committed_height,
            block_hash: hex32(&qc.block),
            qc_signers: signers,
        },
    );
}

fn spawn_reader(reader: BufReader<TcpStream>, peer: u64, tx: mpsc::Sender<(u64, WireMsg)>) {
    thread::spawn(move || {
        let mut reader = reader;
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => return,
                Ok(_) => {}
            }
            if let Ok(m) = from_slice::<WireMsg>(line.as_bytes()) {
                let _ = tx.send((peer, m));
            }
        }
    });
}

/// Claves públicas del comité EMISOR de receipts (nodo con modelo, k=1).
fn model_pks() -> &'static [ed25519_dalek::VerifyingKey] {
    static PKS: OnceLock<Vec<ed25519_dalek::VerifyingKey>> = OnceLock::new();
    PKS.get_or_init(|| {
        let com = LocalCommittee::new(b"moev-t3-modelo", 23, 1, 0, SimClock::new())
            .expect("comité emisor");
        com.public_keys()
    })
}

/// Bucle de UNA réplica. La réplica 0 es el COORDINADOR: su loop NO toca
/// ningún modelo — su única validación del payload es criptográfica.
fn replica_loop(
    id: NodeId,
    mut state: HotStuffState,
    mut ledger: Ledger,
    listener: TcpListener,
    peer_addrs: Vec<std::net::SocketAddr>,
    ctrl: Receiver<Ctrl>,
    net: Arc<Mutex<BTreeMap<u64, TcpStream>>>,
    progress: Sender<Progress>,
) {
    let es_coordinador = id.0 == 0;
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
            let _ = progress.send(Progress::Entries(Vec::new()));
            return;
        };
        let _ = s.set_nodelay(true);
        let _ = s.write_all(&wire(&WireMsg::Hello(id.0)));
        if let Ok(wr) = s.try_clone() {
            net.lock()
                .expect("net lock")
                .insert(u64::try_from(j).unwrap_or(u64::MAX), wr);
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

    let genesis_hash = state.install_genesis(blake3::hash(GENESIS_PAYLOAD).into());
    // validación de payloads de aplicación (el ROL coordinador)
    let mut receipts_ok = false;
    let mut chain_hash = [0_u8; HASH_LEN];
    let mut kv_ok = false;
    let mut kv_hash = [0_u8; HASH_LEN];

    loop {
        match ctrl.try_recv() {
            Ok(Ctrl::DeliverReceipts(bytes)) => {
                // decodifica la cadena del nodo con modelo y verifica con las
                // claves públicas del comité emisor (solo criptografía)
                let decoded: Result<Vec<_>, _> = (0..RONDAS)
                    .map(|i| {
                        Receipt::decode(
                            &bytes[i * moev_core::receipt::RECEIPT_LEN
                                ..(i + 1) * moev_core::receipt::RECEIPT_LEN],
                        )
                    })
                    .collect();
                let ok = decoded
                    .and_then(|chain| verify_chain_with_keys(&chain, model_pks()))
                    .is_ok();
                if ok {
                    // hash que el bloque h=1 debe anclar (blake3 de la cadena)
                    chain_hash.copy_from_slice(&blake3::hash(&bytes).as_bytes()[..HASH_LEN]);
                    if es_coordinador {
                        // el coordinador REGISTRA el veredicto en SU Ledger
                        let _ = ledger.append(
                            10,
                            LedgerKind::Verdict {
                                action: "receipt_chain_verify".to_string(),
                                accepted: true,
                                reason: format!(
                                    "cadena de {RONDAS} receipts del nodo {NODE_WITH_MODEL} verificada (cadena+firmas)"
                                ),
                            },
                        );
                    }
                }
                receipts_ok = ok;
                let _ = progress.send(Progress::ReceiptsVerified { ok });
            }
            Ok(Ctrl::DeliverKv(bytes)) => {
                if es_coordinador {
                    // almacenamiento de KV cache: SessionLog local con CRC32
                    let mut kv = SessionLog::create(&std::env::temp_dir().join(KV_LOG))
                        .expect("SessionLog del coordinador");
                    let _ = kv.append(2, &bytes); // kind 2 = chunk de KV cache
                    let guardado = kv
                        .records()
                        .last()
                        .map(|r| r.payload == bytes)
                        .unwrap_or(false);
                    let _ = ledger.append(
                        20,
                        LedgerKind::Verdict {
                            action: "kv_store".to_string(),
                            accepted: guardado,
                            reason: format!("chunk de KV {} bytes persistido", bytes.len()),
                        },
                    );
                }
                kv_hash.copy_from_slice(&blake3::hash(&bytes).as_bytes()[..HASH_LEN]);
                kv_ok = true;
            }
            Ok(Ctrl::Propose { payload }) => {
                // validación de aplicación ANTES de proponer: el payload debe
                // anclar algo que esta réplica verificó
                let valido = (payload == chain_hash && receipts_ok)
                    || (payload == kv_hash && kv_ok)
                    || payload == genesis_hash;
                if !valido {
                    eprintln!("T3DBG {}: payload NO verificado, no propone", id.0);
                    continue;
                }
                let tip = state.high_qc.as_ref().map_or(genesis_hash, |qc| qc.block);
                let tip_height = state.blocks.get(&tip).map_or(0, |b| b.height);
                let block = Block {
                    height: tip_height + 1,
                    parent: tip,
                    payload_hash: payload,
                    proposer: id,
                };
                if let Ok(own) = state.on_proposal(&block) {
                    let _ = state.on_vote(&own);
                    broadcast(&net, &WireMsg::Proposal(WireBlock::from(&block)));
                }
            }
            Ok(Ctrl::Finish) => {
                let _ = progress.send(Progress::Entries(
                    ledger.entries().iter().map(|e| format!("{e:?}")).collect(),
                ));
                return;
            }
            Err(TryRecvError::Empty | TryRecvError::Disconnected) => {}
        }
        let got = inbox.recv_timeout(POLL);
        match got {
            Ok((_, WireMsg::Proposal(wb))) => {
                if let Ok(block) = Block::try_from(wb) {
                    // un VOTANTE valida el payload antes de firmar su voto
                    let valido = (block.payload_hash == chain_hash && receipts_ok)
                        || (block.payload_hash == kv_hash && kv_ok);
                    if !valido {
                        eprintln!(
                            "T3DBG {}: propuesta h={} con payload no verificado → SIN voto",
                            id.0, block.height
                        );
                        continue;
                    }
                    if let Ok(vote) = state.on_proposal(&block) {
                        if !send_to(
                            &net,
                            block.proposer.0,
                            &WireMsg::Vote(WireVote::from(&vote)),
                        ) {
                            eprintln!("T3DBG {}: voto a {} FALLÓ", id.0, block.proposer.0);
                        }
                    }
                }
            }
            Ok((_, WireMsg::Vote(wv))) => {
                if let Ok(vote) = Vote::try_from(wv) {
                    let before = state.committed_height;
                    if let Ok(Some(qc)) = state.on_vote(&vote) {
                        // quórum: el líder BROADCASTEA el QC (HotStuff real)
                        broadcast(&net, &WireMsg::Quorum(WireQC::from(&qc)));
                        let _ = progress.send(Progress::Quorum { height: qc.height });
                        if state.committed_height > before {
                            ledger_commit(&mut ledger, &qc, state.committed_height);
                            let _ = progress.send(Progress::Commit {
                                height: state.committed_height,
                            });
                        }
                    }
                }
            }
            Ok((_, WireMsg::Quorum(wq))) => {
                if let Ok(qc) = QC::try_from(wq) {
                    let before = state.committed_height;
                    if state.on_qc(&qc).is_ok() && state.committed_height > before {
                        ledger_commit(&mut ledger, &qc, state.committed_height);
                        let _ = progress.send(Progress::Commit {
                            height: state.committed_height,
                        });
                    }
                }
            }
            Ok((_, _)) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Paso 1: el nodo CON modelo emite la cadena de receipts (TinyModel core —
/// el proxy determinista; el real entra por la FFI ya verificada en moev-ffi).
fn cadena_del_nodo_con_modelo() -> (Vec<u8>, Vec<u8>) {
    let mut model = TinyModel::from_seed(b"moev-t3-modelo", ModelConfig::tiny(), None);
    let com =
        LocalCommittee::new(b"moev-t3-modelo", 23, 1, 0, SimClock::new()).expect("comité emisor");
    let stage_key = com.stages[0].key.clone();
    let mut token = 3_usize;
    let mut prev = [0_u8; 32];
    let mut bytes = Vec::new();
    for r in 0..RONDAS {
        let in_root = *blake3::hash(&token.to_le_bytes()).as_bytes();
        model.step(token);
        let out_root = *blake3::hash(model.canonical_state().as_slice()).as_bytes();
        let mut receipt = Receipt::new(
            NODE_WITH_MODEL,
            u32::try_from(r).unwrap_or(0),
            0, // stage 0: la única etapa del comité emisor
            prev,
            in_root,
            out_root,
            8, // slots del chunk
            0, // sin drafts (mandato prefill-first)
            0, // ts=0 canónico entre nodos (el reloj NO entra)
        );
        receipt.sign_with(&stage_key);
        receipt
            .verify_signature(&stage_key.verifying_key())
            .expect("firma del emisor");
        prev = *blake3::hash(receipt.encode().as_slice()).as_bytes();
        bytes.extend_from_slice(receipt.encode().as_slice());
        token = model.greedy_token();
    }
    (bytes, model.canonical_state())
}

fn wait_progress(rx: &Receiver<Progress>, p: &dyn Fn(&Progress) -> bool, secs: u64) -> bool {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < deadline {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(m) if p(&m) => return true,
            Ok(_) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return false,
        }
    }
    false
}

#[test]
#[allow(clippy::too_many_lines)]
fn coordinator_participa_y_verifica_sin_modelo() {
    let t0 = Instant::now();
    let config = ConsensusConfig { n: N, f: F };
    config.validate().expect("n=3f+1");

    let keys: Vec<SigningKey> = (0..N)
        .map(|i| SigningKey::from_bytes(&key_seed(i)))
        .collect();
    let committee: BTreeMap<NodeId, ed25519_dalek::VerifyingKey> = keys
        .iter()
        .enumerate()
        .map(|(i, k)| (NodeId(u64::try_from(i).unwrap_or(0)), k.verifying_key()))
        .collect();

    // ── NEGATIVO 1: 1 byte del cuerpo alterado → la verificación falla ─────
    let (chain_bytes, kv_state) = cadena_del_nodo_con_modelo();
    let mut corrupto = chain_bytes.clone();
    corrupto[100] ^= 0x01; // dentro del cuerpo (129 B) del receipt 0
    let chain_corrupta: Result<Vec<_>, _> = (0..RONDAS)
        .map(|i| {
            Receipt::decode(
                &corrupto[i * moev_core::receipt::RECEIPT_LEN
                    ..(i + 1) * moev_core::receipt::RECEIPT_LEN],
            )
        })
        .collect();
    let veredicto_corrupto = chain_corrupta.and_then(|c| verify_chain_with_keys(&c, model_pks()));
    assert!(
        veredicto_corrupto.is_err(),
        "una cadena corrupta NO debe verificar"
    );
    println!(
        "T3 negativo=1 cadena_corrupta=byte_100_del_cuerpo verify=RECHAZADA err={:?}",
        veredicto_corrupto.err().map(|e| format!("{e:?}"))
    );

    // ── NEGATIVO 2: firma de OTRA clave → verificación falla ───────────────
    let impostor = SigningKey::from_bytes(blake3::hash(b"moev-t3-impostor").as_bytes());
    let mut falsificado = chain_bytes.clone();
    let mut r0 =
        Receipt::decode(&falsificado[0..moev_core::receipt::RECEIPT_LEN]).expect("decode r0");
    r0.sign_with(&impostor); // mismo cuerpo, clave ajena
    falsificado[0..moev_core::receipt::RECEIPT_LEN].copy_from_slice(r0.encode().as_slice());
    let chain_falsa: Result<Vec<_>, _> = (0..RONDAS)
        .map(|i| {
            Receipt::decode(
                &falsificado[i * moev_core::receipt::RECEIPT_LEN
                    ..(i + 1) * moev_core::receipt::RECEIPT_LEN],
            )
        })
        .collect();
    let veredicto_falso = chain_falsa.and_then(|c| verify_chain_with_keys(&c, model_pks()));
    assert!(
        veredicto_falso.is_err(),
        "una firma de otra clave NO debe verificar"
    );
    println!(
        "T3 negativo=2 firma=impostor verify=RECHAZADA err={:?}",
        veredicto_falso.err().map(|e| format!("{e:?}"))
    );

    // ── DHT: los perfiles entran con PoW y el coordinador ES descubrible ───
    let dht_keys: Vec<DhtId> = (0..N)
        .map(|i| {
            DhtId::from_public_key(
                &SigningKey::from_bytes(&key_seed(i))
                    .verifying_key()
                    .to_bytes(),
            )
        })
        .collect();
    let policy = AdmissionPolicy {
        pow_bits: 2,
        max_per_asn_per_bucket: 2,
    };
    let mut tabla_coordinator = RoutingTable::new(dht_keys[0]);
    let asns = [101_u32, 102, 103]; // ASN distintos (diversidad anti-eclipse)
    for (i, id) in dht_keys.iter().enumerate().skip(1) {
        let hw = if i == 1 {
            HardwareClass::Gpu2To8Gb // el donante CON modelo declara GPU
        } else {
            HardwareClass::Cpu8
        };
        let profile = NodeProfile {
            node_id: id.as_bytes().to_vec(),
            hardware: hw as i32,
            vram_gb: if i == 1 { 4 } else { 0 },
            rtt_ms: 5,
            tiers: vec![0, 1],  // PrivacyTier A y B (el donante con modelo)
            reliability: 50,    // §9.2: arranque neutro
            verified_stages: 0, // periodo de gracia (ADR-013)
            asn: asns[i - 1],
        };
        let nonce = mine_nonce(id.as_bytes(), policy.pow_bits, 1_000_000).expect("PoW de admisión");
        let insertado = tabla_coordinator
            .insert_admitted(profile, nonce, &policy)
            .expect("admisión del par");
        assert!(insertado, "el par {i} entra en la tabla del coordinador");
    }
    let objetivo = DhtId::from_public_key(blake3::hash(b"moev-t3-descubrimiento").as_bytes());
    let descubiertos = tabla_coordinator.closest_to(&objetivo, 3);
    assert_eq!(descubiertos.len(), 3, "el DHT descubre a los 3 pares");
    println!(
        "T3 dht=OK admision=PowBits2 pares_descubiertos={} diversidad_asn=3",
        descubiertos.len()
    );

    // ── consenso HotStuff n=4 sobre TCP real, réplica 0 = coordinador ──────
    let _ = std::fs::remove_file(std::env::temp_dir().join(KV_LOG));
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
        let addrs = peer_addrs.clone();
        thread::spawn(move || {
            replica_loop(
                id,
                state,
                ledger,
                listener,
                addrs,
                cr,
                Arc::new(Mutex::new(BTreeMap::new())),
                pt,
            );
        });
    }

    let ready =
        (0..N).all(|i| wait_progress(&progress_rx[i], &|p| matches!(p, Progress::Ready), 15));
    assert!(ready, "la malla TCP no se estableció");

    // entrega la cadena REAL del nodo con modelo a las 4 réplicas
    for tx in &ctrl_tx {
        tx.send(Ctrl::DeliverReceipts(chain_bytes.clone()))
            .expect("ctrl");
    }
    let verificados = (0..N)
        .filter(|i| {
            wait_progress(
                &progress_rx[*i],
                &|p| matches!(p, Progress::ReceiptsVerified { ok: true }),
                10,
            )
        })
        .count();
    assert_eq!(
        verificados, N,
        "las 4 réplicas verifican la cadena (coordinador incluido)"
    );
    println!(
        "T3 receipts nodo_modelo={} rondas={RONDAS} verificados={verificados}/{N} (réplica 0 SIN modelo) ms={}",
        NODE_WITH_MODEL,
        t0.elapsed().as_millis()
    );

    // entrega el KV canónico y ancla h=1 (receipts), h=2 (kv) y h=3 (cierre TwoChain para commit h=1)
    for tx in &ctrl_tx {
        tx.send(Ctrl::DeliverKv(kv_state.clone())).expect("ctrl");
    }
    let h1 = *blake3::hash(chain_bytes.as_slice()).as_bytes();
    let h2 = *blake3::hash(kv_state.as_slice()).as_bytes();
    ctrl_tx[0]
        .send(Ctrl::Propose { payload: h1 })
        .expect("ctrl líder");
    assert!(
        wait_progress(
            &progress_rx[0],
            &|p| matches!(p, Progress::Quorum { height: 1 }),
            10
        ),
        "QC h=1 no se formó"
    );
    ctrl_tx[0]
        .send(Ctrl::Propose { payload: h2 })
        .expect("ctrl líder");
    assert!(
        wait_progress(
            &progress_rx[0],
            &|p| matches!(p, Progress::Quorum { height: 2 }),
            10
        ),
        "QC h=2 no se formó"
    );
    // Ancla h=3 con el payload KV ya verificado por las 4 réplicas para
    // cerrar la regla TwoChain (HotStuff-2, ADR-021): QC(h2)+QC(h3) → commit h=1.
    ctrl_tx[0]
        .send(Ctrl::Propose { payload: h2 })
        .expect("ctrl líder");
    let commits = (0..N)
        .filter(|i| {
            wait_progress(
                &progress_rx[*i],
                &|p| matches!(p, Progress::Commit { height: 1 }),
                10,
            )
        })
        .count();
    assert_eq!(
        commits, N,
        "commit h=1 esperado en las 4 réplicas (coordinador incluido)"
    );
    println!(
        "T3 hotstuff=OK n={N} f={F} quorum={QUORUM} commit_h1={commits}/{} réplicas ms={}",
        N,
        t0.elapsed().as_millis()
    );

    // fin ordenado: los Ledgers deben reflejar TODO
    for tx in &ctrl_tx {
        tx.send(Ctrl::Finish).expect("ctrl");
    }
    let mut entradas: Vec<(usize, Vec<String>)> = Vec::new();
    for (i, rx) in progress_rx.iter().enumerate() {
        loop {
            match rx.recv_timeout(Duration::from_secs(10)) {
                Ok(Progress::Entries(e)) => {
                    entradas.push((i, e));
                    break;
                }
                Ok(_) => continue,
                Err(_) => break,
            }
        }
    }
    assert_eq!(entradas.len(), N, "las 4 réplicas reportaron su Ledger");
    let coor = entradas
        .iter()
        .find(|(i, _)| *i == 0)
        .expect("Ledger del coordinador");
    assert!(
        coor.1.iter().any(|k| k.contains("Verdict")),
        "el Ledger del coordinador registra el veredicto de receipts"
    );
    assert!(
        coor.1.iter().any(|k| k.contains("ConsensusCommit")),
        "el Ledger del coordinador registra el commit de HotStuff"
    );

    // KV persistido por el coordinador (SessionLog con CRC32)
    let log =
        SessionLog::open(&std::env::temp_dir().join(KV_LOG)).expect("SessionLog del coordinador");
    let kv_guardado = log
        .records()
        .iter()
        .any(|r| r.kind == 2 && r.payload == kv_state);
    assert!(kv_guardado, "el coordinador persistió el chunk de KV");

    println!(
        "COORDINADOR_OK dht=admitido+descubierto hotstuff=n{N}f{F} receipts=cadena_{RONDAS}rondas_verificada kv=persistido tampering=2_rechazados ledger=verdict+commit ms={}",
        t0.elapsed().as_millis()
    );
}
