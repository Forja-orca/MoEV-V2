//! Demonio unificado `moev daemon` (`PR-J`, `iter-67`).
//!
//! Integra en un único proceso asíncrono Tokio sobre transporte **QUIC mTLS**
//! (`quinn 0.11` + `rustls 0.23` con certificados Ed25519 autofirmados y
//! `PeerTrust::Allowlist`):
//! - `moev-consensus`: `HotStuff-2` (`CommitRule::TwoChain`, `on_proposal_from_leader`,
//!   `sign_new_view` sin adelantar `view` antes de quórum `2f+1`).
//! - `moev-dht`: admisión firmada (`node_id == blake3(vk)` + `PoW` + diversidad ASN)
//!   y lookups BGP/ASN opcionales fuera del hilo Tokio (`spawn_blocking`).
//! - `moev-relay`: verificación E2E Ed25519 + ventana anti-replay `u64`.
//! - `moev-agent`: bucle MAPE-K (`stage = 1` observe-only por defecto) +
//!   persistencia atómica del ledger firmado (`agent-ledger.json`).

pub mod agent_task;
pub mod config;
pub mod dht_task;
pub mod identity;
pub mod relay_task;
pub mod transport;

use agent_task::DaemonAgent;
use config::{decode_hex_32, encode_hex, DaemonConfig};
use dht_task::DaemonDht;
use ed25519_dalek::{SigningKey, VerifyingKey};
use identity::{build_signed_peer_record, load_or_create_signing_key, SignedPeerRecord};
use moev_consensus::wire::{WireBlock, WireMsg, WireQC, WireViewChange, WireVote};
use moev_consensus::{
    Block, CommitRule, ConsensusConfig, HotStuffState, NodeId, ViewChange, Vote, HASH_LEN, QC,
};
use moev_dht::admission::AdmissionPolicy;
use moev_net::quic_config::{peer_id_from_pk, Endpoint};
use relay_task::{DaemonRelay, SignedRelayChunk};
use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use transport::{
    bind_mtls_endpoint, recv_envelope, send_envelope, KIND_CONSENSUS, KIND_DHT_PEER,
    KIND_RELAY_CHUNK,
};

/// Instantánea observable del estado del demonio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaemonSnapshot {
    pub local_addr: SocketAddr,
    pub peer_id: [u8; 32],
    pub view: u64,
    pub committed_height: u64,
    pub dht_len: usize,
    pub relay_accepted: u64,
    pub relay_rejected: u64,
    pub ledger_entries: usize,
}

/// Manejador de un demonio arrancado en Tokio (usado por CLI y tests loopback).
pub struct DaemonHandle {
    pub local_addr: SocketAddr,
    pub peer_id: [u8; 32],
    state: Arc<Mutex<SharedState>>,
    shutdown_tx: watch::Sender<bool>,
    task: JoinHandle<Result<DaemonSnapshot, String>>,
    endpoint: Endpoint,
}

struct SharedState {
    committed_height: u64,
    view: u64,
    dht_len: usize,
    relay_accepted: u64,
    relay_rejected: u64,
    ledger_entries: usize,
}

impl DaemonHandle {
    /// Instantánea actual del estado.
    #[must_use]
    pub fn snapshot(&self) -> DaemonSnapshot {
        let s = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        DaemonSnapshot {
            local_addr: self.local_addr,
            peer_id: self.peer_id,
            view: s.view,
            committed_height: s.committed_height,
            dht_len: s.dht_len,
            relay_accepted: s.relay_accepted,
            relay_rejected: s.relay_rejected,
            ledger_entries: s.ledger_entries,
        }
    }

    /// Solicita apagado ordenado.
    pub fn request_shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
        self.endpoint.close(0_u32.into(), b"shutdown");
    }

    /// Espera al cierre limpio de todas las tareas internas.
    ///
    /// # Errors
    /// Error textual si el bucle del demonio falló o hizo pánico.
    pub async fn join(self) -> Result<DaemonSnapshot, String> {
        self.task
            .await
            .map_err(|e| format!("tarea daemon interrumpida: {e}"))?
    }
}

fn now_ms() -> u64 {
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO);
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

fn leader_of(hs: &HotStuffState) -> NodeId {
    hs.current_leader
        .unwrap_or_else(|| NodeId(hs.view % u64::try_from(hs.config.n).unwrap_or(1)))
}

fn genesis_payload() -> [u8; HASH_LEN] {
    *blake3::hash(b"moev-daemon-genesis-v1").as_bytes()
}

/// Arranca una instancia completa de `moev daemon` sobre QUIC mTLS.
///
/// # Errors
/// Error textual si la configuración, el comité, la `PoW` o el bind fallan.
#[allow(clippy::too_many_lines)]
pub fn spawn_daemon(cfg: &DaemonConfig, signing_key: SigningKey) -> Result<DaemonHandle, String> {
    cfg.validate()?;
    let n = cfg.committee_f * 3 + 1;
    let local_pk = signing_key.verifying_key().to_bytes();
    let local_peer_id = peer_id_from_pk(&local_pk);

    let mut committee: BTreeMap<NodeId, VerifyingKey> = BTreeMap::new();
    let mut allowlist: BTreeSet<[u8; 32]> = BTreeSet::new();
    let mut peer_addrs: BTreeMap<NodeId, SocketAddr> = BTreeMap::new();

    committee.insert(NodeId(cfg.node_id), signing_key.verifying_key());
    allowlist.insert(local_peer_id);

    for p in &cfg.peers {
        let pk_bytes = decode_hex_32(&p.pubkey_hex)?;
        let vk = VerifyingKey::from_bytes(&pk_bytes)
            .map_err(|_| format!("pubkey Ed25519 inválida para peer {}", p.node_id))?;
        let pid = peer_id_from_pk(&pk_bytes);
        committee.insert(NodeId(p.node_id), vk);
        allowlist.insert(pid);
        if p.node_id != cfg.node_id {
            peer_addrs.insert(NodeId(p.node_id), p.addr);
        }
    }
    if committee.len() != n {
        return Err(format!(
            "comité incompleto: {} nodos frente a n={} (f={})",
            committee.len(),
            n,
            cfg.committee_f
        ));
    }

    let consensus_cfg = ConsensusConfig {
        n,
        f: cfg.committee_f,
    };
    let mut hs = HotStuffState::new(
        consensus_cfg,
        committee,
        NodeId(cfg.node_id),
        signing_key.clone(),
    )
    .map_err(|e| format!("HotStuffState::new falló: {e:?}"))?;
    hs.commit_rule = CommitRule::TwoChain;
    let mut tip_hash = hs.install_genesis(genesis_payload());
    let mut tip_height = 0_u64;

    let policy = AdmissionPolicy {
        pow_bits: cfg.pow_bits,
        max_per_asn_per_bucket: cfg.max_per_asn_per_bucket,
    };
    let mut dht = DaemonDht::new(&local_pk, policy, cfg.enable_public_asn_lookup);
    let my_record = build_signed_peer_record(&signing_key, cfg.asn, cfg.pow_bits)?;
    let mut relay = DaemonRelay::default();
    let mut agent = DaemonAgent::open(&cfg.data_dir, signing_key.to_bytes(), cfg.agent_stage)?;

    let endpoint = bind_mtls_endpoint(cfg.bind, &signing_key, allowlist)?;
    let local_addr = endpoint
        .local_addr()
        .map_err(|e| format!("local_addr QUIC: {e}"))?;

    let shared = Arc::new(Mutex::new(SharedState {
        committed_height: 0,
        view: 0,
        dht_len: 0,
        relay_accepted: 0,
        relay_rejected: 0,
        ledger_entries: agent.agent.ledger.entries().len(),
    }));
    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
    let (in_tx, mut in_rx) = mpsc::channel::<([u8; 32], u32, Vec<u8>)>(256);

    // Tarea receptora QUIC mTLS (tope 64 conexiones simultáneas + peer_id autenticado).
    let accept_ep = endpoint.clone();
    let mut accept_shutdown = shutdown_rx.clone();
    let conn_sem = Arc::new(tokio::sync::Semaphore::new(64));
    let accept_task = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = accept_shutdown.changed() => {
                    if *accept_shutdown.borrow() {
                        break;
                    }
                }
                incoming = accept_ep.accept() => {
                    let Some(inc) = incoming else {
                        break;
                    };
                    let Ok(permit) = Arc::clone(&conn_sem).try_acquire_owned() else {
                        continue;
                    };
                    let tx = in_tx.clone();
                    tokio::spawn(async move {
                        let _permit = permit;
                        let Ok(conn) = inc.await else {
                            return;
                        };
                        let Some(peer_id) = moev_net::quic_config::peer_id_of(&conn) else {
                            return;
                        };
                        while let Ok((mut send, mut recv)) = conn.accept_bi().await {
                            if let Ok(env) = recv_envelope(&mut send, &mut recv).await {
                                let _ = tx.send((peer_id, env.kind, env.payload)).await;
                            }
                        }
                    });
                }
            }
        }
    });

    let ep_send = endpoint.clone();
    let peer_map = peer_addrs;
    let peer_id_to_addr: BTreeMap<[u8; 32], SocketAddr> = cfg
        .peers
        .iter()
        .filter_map(|p| {
            let pk = decode_hex_32(&p.pubkey_hex).ok()?;
            Some((peer_id_from_pk(&pk), p.addr))
        })
        .collect();
    let shared_loop = Arc::clone(&shared);
    let my_id = NodeId(cfg.node_id);
    let view_timeout = Duration::from_millis(cfg.view_timeout_ms);
    let target_commits = cfg.target_commits;
    let my_key = signing_key;

    let task = tokio::spawn(async move {
        let mut last_recorded_commit = hs.committed_height;
        let mut last_recorded_view = hs.view;
        let mut pending_qc: Option<QC> = None;
        let mut tick = tokio::time::interval(Duration::from_millis(80));
        let mut last_announce = tokio::time::Instant::now()
            .checked_sub(Duration::from_secs(10))
            .unwrap_or_else(tokio::time::Instant::now);
        let mut last_progress = tokio::time::Instant::now();
        let mut announced_dht = false;

        let broadcast =
            |ep: &Endpoint, peers: &BTreeMap<NodeId, SocketAddr>, kind: u32, payload: Vec<u8>| {
                for &addr in peers.values() {
                    let ep_c = ep.clone();
                    let payload_c = payload.clone();
                    tokio::spawn(async move {
                        let _ = send_envelope(&ep_c, addr, kind, payload_c).await;
                    });
                }
            };

        loop {
            tokio::select! {
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                }
                maybe_msg = in_rx.recv() => {
                    let Some((from_peer_id, kind, payload)) = maybe_msg else {
                        break;
                    };
                    match kind {
                        KIND_DHT_PEER => {
                            if let Ok(rec) = serde_json::from_slice::<SignedPeerRecord>(&payload) {
                                let _ = dht.admit_signed(&rec);
                            }
                        }
                        KIND_RELAY_CHUNK => {
                            if let Ok(chunk) = serde_json::from_slice::<SignedRelayChunk>(&payload) {
                                let _ = relay.verify_and_admit_from_peer(Some(from_peer_id), &chunk);
                            }
                        }
                        KIND_CONSENSUS => {
                            if let Ok(msg) = serde_json::from_slice::<WireMsg>(&payload) {
                                let reply_addr = peer_id_to_addr.get(&from_peer_id).copied();
                                handle_consensus_msg(
                                    &mut hs,
                                    msg,
                                    reply_addr,
                                    &ep_send,
                                    &peer_map,
                                    &mut tip_hash,
                                    &mut tip_height,
                                    &mut pending_qc,
                                    &mut last_progress,
                                    &broadcast,
                                );
                            }
                        }
                        _ => {}
                    }
                }
                _ = tick.tick() => {
                    if !announced_dht || last_announce.elapsed() > Duration::from_secs(2) {
                        if let Ok(bytes) = serde_json::to_vec(&my_record) {
                            broadcast(&ep_send, &peer_map, KIND_DHT_PEER, bytes);
                        }
                        announced_dht = true;
                        last_announce = tokio::time::Instant::now();
                    }
                    let leader = leader_of(&hs);
                    if leader == my_id {
                        // Emitir propuesta cuando la altura previa ya tiene QC (o génesis).
                        let can_propose = tip_height == 0 || hs.high_qc.as_ref().is_some_and(|q| q.height >= tip_height);
                        if can_propose {
                            let next_h = tip_height.saturating_add(1);
                            if next_h <= hs.committed_height.saturating_add(4) {
                                let mut payload_in = Vec::with_capacity(48);
                                payload_in.extend_from_slice(&hs.view.to_le_bytes());
                                payload_in.extend_from_slice(&next_h.to_le_bytes());
                                payload_in.extend_from_slice(&tip_hash);
                                let block = Block {
                                    height: next_h,
                                    parent: tip_hash,
                                    payload_hash: *blake3::hash(&payload_in).as_bytes(),
                                    proposer: my_id,
                                };
                                if let Ok(vote) = hs.on_proposal_from_leader(&block, my_id) {
                                    tip_hash = block.hash();
                                    tip_height = block.height;
                                    if let Ok(b_bytes) = serde_json::to_vec(&WireMsg::Proposal(WireBlock::from(&block))) {
                                        broadcast(&ep_send, &peer_map, KIND_CONSENSUS, b_bytes);
                                    }
                                    if let Ok(Some(qc)) = hs.on_vote(&vote) {
                                        pending_qc = Some(qc.clone());
                                        if let Ok(q_bytes) = serde_json::to_vec(&WireMsg::Quorum(WireQC::from(&qc))) {
                                            broadcast(&ep_send, &peer_map, KIND_CONSENSUS, q_bytes);
                                        }
                                    }
                                    last_progress = tokio::time::Instant::now();
                                }
                            }
                        }
                    }
                    if last_progress.elapsed() >= view_timeout {
                        let next_v = hs.view.saturating_add(1);
                        let next_l = NodeId(next_v % u64::try_from(hs.config.n).unwrap_or(1));
                        let vc = hs.sign_new_view(next_v, next_l, &my_key);
                        // iter-71 (P0 liveness): aplicar nuestro propio NewView localmente
                        // para alcanzar quórum 2f+1 con f=1 caída (2 remotos + 1 propio = 3).
                        let _ = hs.apply_view_change(&vc);
                        if let Ok(bytes) = serde_json::to_vec(&WireMsg::NewView(WireViewChange::from(&vc))) {
                            broadcast(&ep_send, &peer_map, KIND_CONSENSUS, bytes);
                        }
                        last_progress = tokio::time::Instant::now();
                    }
                    if hs.committed_height > 64 {
                        // `prune_committed` recibe `keep_depth`, no la altura de corte.
                        hs.prune_committed(32);
                    }
                    let _ = &pending_qc;
                }
            }

            if hs.view > last_recorded_view {
                last_recorded_view = hs.view;
                let leader = leader_of(&hs).0;
                agent.record_view_change(now_ms(), hs.view, leader, vec![my_id.0]);
            }
            while last_recorded_commit < hs.committed_height {
                last_recorded_commit = last_recorded_commit.saturating_add(1);
                if let Some(h) = hs.committed.get(&last_recorded_commit) {
                    let signers = hs
                        .qcs
                        .get(h)
                        .map_or_default(|q| q.votes.iter().map(|v| v.voter.0).collect());
                    agent.record_commit(now_ms(), last_recorded_commit, encode_hex(h), signers);
                }
            }
            {
                let mut s = shared_loop
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                s.committed_height = hs.committed_height;
                s.view = hs.view;
                s.dht_len = dht.table.len();
                s.relay_accepted = relay.accepted;
                s.relay_rejected = relay.rejected;
                s.ledger_entries = agent.agent.ledger.entries().len();
            }
            if target_commits > 0 && hs.committed_height >= target_commits {
                break;
            }
        }

        accept_task.abort();
        agent.persist()?;
        let s = shared_loop
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(DaemonSnapshot {
            local_addr,
            peer_id: local_peer_id,
            view: s.view,
            committed_height: s.committed_height,
            dht_len: s.dht_len,
            relay_accepted: s.relay_accepted,
            relay_rejected: s.relay_rejected,
            ledger_entries: s.ledger_entries,
        })
    });

    Ok(DaemonHandle {
        local_addr,
        peer_id: local_peer_id,
        state: shared,
        shutdown_tx,
        task,
        endpoint,
    })
}

#[allow(clippy::too_many_arguments)]
fn handle_consensus_msg(
    hs: &mut HotStuffState,
    msg: WireMsg,
    reply_addr: Option<SocketAddr>,
    ep_send: &Endpoint,
    peer_map: &BTreeMap<NodeId, SocketAddr>,
    tip_hash: &mut [u8; HASH_LEN],
    tip_height: &mut u64,
    pending_qc: &mut Option<QC>,
    last_progress: &mut tokio::time::Instant,
    broadcast: &impl Fn(&Endpoint, &BTreeMap<NodeId, SocketAddr>, u32, Vec<u8>),
) {
    let my_id = hs.local;
    match msg {
        WireMsg::Proposal(wb) => {
            let Ok(block) = Block::try_from(wb) else {
                return;
            };
            let expected_leader = leader_of(hs);
            if let Ok(vote) = hs.on_proposal_from_leader(&block, expected_leader) {
                if block.height > *tip_height {
                    *tip_height = block.height;
                    *tip_hash = block.hash();
                }
                if let Ok(v_bytes) = serde_json::to_vec(&WireMsg::Vote(WireVote::from(&vote))) {
                    broadcast(ep_send, peer_map, KIND_CONSENSUS, v_bytes);
                }
                let _ = hs.on_vote(&vote);
                *last_progress = tokio::time::Instant::now();
            }
        }
        WireMsg::Vote(wv) => {
            let Ok(vote) = Vote::try_from(wv) else {
                return;
            };
            if let Ok(Some(qc)) = hs.on_vote(&vote) {
                *pending_qc = Some(qc.clone());
                if leader_of(hs) == my_id {
                    if let Ok(q_bytes) = serde_json::to_vec(&WireMsg::Quorum(WireQC::from(&qc))) {
                        broadcast(ep_send, peer_map, KIND_CONSENSUS, q_bytes);
                    }
                }
                *last_progress = tokio::time::Instant::now();
            }
        }
        WireMsg::Quorum(wq) => {
            let Ok(qc) = QC::try_from(wq) else {
                return;
            };
            if hs.on_qc(&qc).is_ok() {
                if qc.height >= *tip_height {
                    *tip_height = qc.height;
                    *tip_hash = qc.block;
                }
                *last_progress = tokio::time::Instant::now();
            }
        }
        WireMsg::NewView(wvc) => {
            let Ok(vc) = ViewChange::try_from(wvc) else {
                return;
            };
            let _ = hs.apply_view_change(&vc);
        }
        WireMsg::BlockSyncReq(req) => {
            // iter-71 (P0): respuesta unicast, ordenada por height y acotada a 16 bloques.
            let Some(dst) = reply_addr else {
                return;
            };
            let mut blocks: Vec<&Block> = hs
                .blocks
                .values()
                .filter(|b| b.height >= req.from_height)
                .collect();
            blocks.sort_by_key(|b| b.height);
            let mut entries = Vec::new();
            for b in blocks.into_iter().take(16) {
                if let Some(qc) = hs.qcs.get(&b.parent) {
                    entries.push((WireBlock::from(b), WireQC::from(qc)));
                }
            }
            if !entries.is_empty() {
                if let Ok(bytes) = serde_json::to_vec(&WireMsg::BlockSyncResp(
                    moev_consensus::wire::WireBlockSyncResp { entries },
                )) {
                    let ep_c = ep_send.clone();
                    tokio::spawn(async move {
                        let _ = send_envelope(&ep_c, dst, KIND_CONSENSUS, bytes).await;
                    });
                }
            }
        }
        WireMsg::BlockSyncResp(resp) => {
            for (wb, wq) in resp.entries {
                if let (Ok(b), Ok(q)) = (Block::try_from(wb), QC::try_from(wq)) {
                    if hs.insert_block_from_peer(&b, &q).is_ok() && b.height > *tip_height {
                        *tip_height = b.height;
                        *tip_hash = b.hash();
                    }
                }
            }
        }
        WireMsg::Hello(_) | WireMsg::SignedCheckpoint(_) => {}
    }
}

async fn wait_shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = term.recv() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

/// Punto de entrada CLI: `moev daemon --config <RUTA>`.
pub fn run_cli(args: &[String]) {
    let mut cfg_path: Option<std::path::PathBuf> = None;
    let mut i = 2;
    while i < args.len() {
        if args[i] == "--config" {
            i += 1;
            let Some(v) = args.get(i) else {
                eprintln!("ERROR: falta ruta tras --config");
                std::process::exit(2);
            };
            cfg_path = Some(std::path::PathBuf::from(v));
        } else {
            eprintln!("ERROR: argumento desconocido en daemon: {}", args[i]);
            std::process::exit(2);
        }
        i += 1;
    }
    let Some(path) = cfg_path else {
        eprintln!("uso: moev daemon --config RUTA.toml");
        std::process::exit(2);
    };
    let cfg = match DaemonConfig::from_toml_file(&path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("ERROR config daemon: {e}");
            std::process::exit(2);
        }
    };
    let sk = match load_or_create_signing_key(&cfg.data_dir) {
        Ok(k) => k,
        Err(e) => {
            eprintln!("ERROR identidad daemon: {e}");
            std::process::exit(1);
        }
    };
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            eprintln!("ERROR runtime tokio: {e}");
            std::process::exit(1);
        }
    };
    let res = rt.block_on(async move {
        let handle = spawn_daemon(&cfg, sk)?;
        println!(
            "DAEMON OK | addr={} peer_id={}",
            handle.local_addr,
            encode_hex(&handle.peer_id)
        );
        wait_shutdown_signal().await;
        handle.request_shutdown();
        handle.join().await
    });
    if let Err(e) = res {
        eprintln!("ERROR daemon: {e}");
        std::process::exit(1);
    }
}
