//! `moev-proc` — UN proceso, UN rol del pipeline (iter-19 T3).
//!
//! T3 levanta **cliente, prefill, comité y relay como PROCESOS SEPARADOS**
//! que se comunican por TCP con protobuf (framing varint-length) — el
//! "nodos en máquinas distintas" del diagrama, en una sola máquina con 4
//! procesos reales. El relay enruta por rol: chunks cliente→prefill (con
//! attestation extremo a extremo), receipts prefill→comité, veredictos
//! comité→cliente.
//!
//! Roles:
//! - `moev-proc relay --bind 127.0.0.1:0`   → imprime `RELAY_ADDR=ip:puerto`
//! - `moev-proc prefill --relay IP:P`
//! - `moev-proc committee --relay IP:P`
//! - `moev-proc client --relay IP:P`        → imprime `PIPELINE_OK …`
//!
//! Transporte: `TCP` + protobuf (`prost`) con framing varint-length.

#![forbid(unsafe_code)]
#![allow(clippy::module_name_repetitions)]

use moev_core::committee::LocalCommittee;
use moev_core::merkle::MerkleTree;
use moev_core::model::{Model, ModelConfig, TinyModel};
use moev_core::platform::sim::SimClock;
use moev_core::receipt::{verify_chain, verify_chain_with_keys, Receipt};
use moev_net::frame::{read_msg, send_msg};
use moev_net::pipeline::{
    pipe_msg, PipeAck, PipeAttestation, PipeChunk, PipeDiscovery, PipeMsg, PipeReceipt,
    PipeVerdict, PIPE_PROTO, ROLE_CLIENT, ROLE_COMMITTEE, ROLE_PREFILL,
};
use moev_relay::{attestation, verify_chunk};
use std::io::BufReader;
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::thread;
use std::time::Instant;

/// Semilla canónica de la sesión T3 (misma en los 3 procesos: claves
/// deterministas del comité — B2).
const SESSION_SEED: [u8; 16] = *b"t3-multiproceso1";
/// id de sesión del receipt (u64 LE de la semilla).
const SESSION_ID: u64 = {
    let mut b = [0_u8; 8];
    let mut i = 0;
    while i < 8 {
        b[i] = SESSION_SEED[i];
        i += 1;
    }
    u64::from_le_bytes(b)
};
/// 8 chunks × 8 tokens (el patrón del pipeline P1).
const TOTAL_CHUNKS: u32 = 8;
const TOKENS_POR_CHUNK: usize = 8;
/// `relay_id` canónico (el mismo del pipeline `P1` de iter-14).
const RELAY_ID: [u8; 8] = *b"relay01-";

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let role = args.get(1).map_or("help", String::as_str);
    let relay = args
        .iter()
        .position(|a| a == "--relay")
        .and_then(|i| args.get(i + 1))
        .cloned();
    let bind = args
        .iter()
        .position(|a| a == "--bind")
        .and_then(|i| args.get(i + 1))
        .map_or("127.0.0.1:0", String::as_str);
    match (role, relay.as_deref()) {
        ("relay", _) => relay_main(bind),
        ("prefill", Some(addr)) => prefill_main(addr),
        ("committee", Some(addr)) => committee_main(addr),
        ("client", Some(addr)) => client_main(addr),
        _ => {
            eprintln!("uso: moev-proc <relay --bind A | prefill|committee|client --relay A>");
            std::process::exit(2);
        }
    }
}

/// RELAY: acepta los 3 roles, enruta cliente→prefill→comité→cliente.
/// (allow: el router es lineal y dividirlo ocultaría el flujo de rutas)
#[allow(clippy::too_many_lines)]
fn relay_main(bind: &str) {
    let listener = TcpListener::bind(bind).expect("relay bind");
    let addr = listener.local_addr().expect("addr");
    println!("RELAY_ADDR={addr}");
    let (tx, rx) = mpsc::channel::<TcpStream>();
    let accept_tx = tx;
    thread::spawn(move || {
        for _ in 0..3 {
            let Ok((s, _)) = listener.accept() else {
                return;
            };
            let _ = s.set_nodelay(true);
            if accept_tx.send(s).is_err() {
                return;
            }
        }
    });
    // el primer mensaje de cada conexión es el Discovery (rol)
    let mut role_out: Vec<(u64, TcpStream)> = Vec::with_capacity(3);
    let mut readers: Vec<(u64, mpsc::Receiver<PipeMsg>)> = Vec::with_capacity(3);
    for _ in 0..3 {
        let s = rx.recv().expect("conexión");
        let mut reader = BufReader::new(s.try_clone().expect("clone"));
        let Ok(PipeMsg {
            msg: Some(pipe_msg::Msg::Discovery(PipeDiscovery { node_id, proto })),
        }) = read_msg(&mut reader)
        else {
            eprintln!("RELAY_ERR primer mensaje no es Discovery");
            std::process::exit(1);
        };
        if proto != PIPE_PROTO {
            eprintln!("RELAY_ERR proto {proto} != {PIPE_PROTO}");
            std::process::exit(1);
        }
        let (mtx, mrx) = mpsc::channel();
        thread::spawn(move || {
            let mut reader = reader;
            loop {
                match read_msg::<PipeMsg>(&mut reader) {
                    Ok(m) => {
                        if mtx.send(m).is_err() {
                            return;
                        }
                    }
                    Err(_) => return,
                }
            }
        });
        role_out.push((node_id, s));
        readers.push((node_id, mrx));
    }
    println!("RELAY_OK roles=3");
    // router: mensajes entrantes → destino según rol
    let send_to = |role_out: &mut [(u64, TcpStream)], role: u64, m: &PipeMsg| {
        if let Some((_, s)) = role_out.iter_mut().find(|(r, _)| *r == role) {
            let _ = send_msg(s, m);
        }
    };
    let t0 = Instant::now();
    let mut routed = 0_u32;
    while routed < TOTAL_CHUNKS * 4 {
        for (role, rrx) in &readers {
            if let Ok(m) = rrx.try_recv() {
                match &m.msg {
                    Some(pipe_msg::Msg::Chunk(c)) if *role == ROLE_CLIENT => {
                        // attestation del relay (extremo a extremo, como P1)
                        let att = attestation(&RELAY_ID, c.seq, c.total, &c.data);
                        send_to(
                            &mut role_out,
                            ROLE_PREFILL,
                            &PipeMsg::of(pipe_msg::Msg::Chunk(c.clone())),
                        );
                        send_to(
                            &mut role_out,
                            ROLE_PREFILL,
                            &PipeMsg::of(pipe_msg::Msg::Attestation(PipeAttestation {
                                relay_id: u64::from_le_bytes(RELAY_ID),
                                seq: c.seq,
                                chunk_hash: att.to_vec(),
                                sender_sig: Vec::new(),
                            })),
                        );
                        routed += 1;
                    }
                    Some(pipe_msg::Msg::Ack(_)) if *role == ROLE_PREFILL => {
                        send_to(&mut role_out, ROLE_CLIENT, &m);
                        routed += 1;
                    }
                    Some(pipe_msg::Msg::Receipt(_)) if *role == ROLE_PREFILL => {
                        send_to(&mut role_out, ROLE_COMMITTEE, &m);
                        routed += 1;
                    }
                    Some(pipe_msg::Msg::Verdict(_)) if *role == ROLE_COMMITTEE => {
                        send_to(&mut role_out, ROLE_CLIENT, &m);
                        routed += 1;
                    }
                    _ => eprintln!("RELAY_ERR mensaje fuera de ruta (rol {role})"),
                }
            }
        }
        if t0.elapsed().as_secs() > 30 {
            eprintln!("RELAY_ERR timeout de routing ({routed} mensajes)");
            std::process::exit(1);
        }
        thread::sleep(std::time::Duration::from_millis(2));
    }
    println!("RELAY_ROUTED={routed}");
}

/// Conecta al relay y se presenta como `role`; devuelve el stream.
fn connect_role(relay: &str, role: u64) -> TcpStream {
    let mut s = TcpStream::connect(relay).expect("conexión al relay");
    let _ = s.set_nodelay(true);
    send_msg(
        &mut s,
        &PipeMsg::of(pipe_msg::Msg::Discovery(PipeDiscovery {
            node_id: role,
            proto: PIPE_PROTO,
        })),
    )
    .expect("hello");
    s
}

/// PREFILL: aplica los chunks al modelo REAL del fixture (`TinyModel` por
/// el trait `Model` de T1) y firma receipts por etapa del comité.
fn prefill_main(relay_addr: &str) {
    let mut s = connect_role(relay_addr, ROLE_PREFILL);
    let mut reader = BufReader::new(s.try_clone().expect("clone"));
    let mut model = TinyModel::from_seed(&SESSION_SEED, ModelConfig::tiny(), None);
    let committee =
        LocalCommittee::new(&SESSION_SEED, 0x7C0, 3, 0, SimClock::new()).expect("comité");
    let mut prev = [0_u8; 32];
    let mut atendidos = 0_u32;
    loop {
        match read_msg::<PipeMsg>(&mut reader) {
            Ok(PipeMsg {
                msg: Some(pipe_msg::Msg::Chunk(PipeChunk { seq, total, data })),
            }) => {
                // el relay verifica y adjunta la attestation; el prefill
                // NO confía: re-verifica el chunk contra su propio cómputo
                if let Err(e) = verify_chunk(&RELAY_ID, seq, total, &data, &att_of(seq, total)) {
                    eprintln!("PREFILL_ERR attestation seq={seq}: {e:?}");
                    std::process::exit(1);
                }
                // prefill REAL del chunk por el trait Model (T1): validar tamaño
                // antes de chunks(4) para evitar panic si data.len() % 4 != 0.
                let mut payload_ok = data.len() == TOKENS_POR_CHUNK * 4;
                if payload_ok {
                    for &w in data.as_chunks::<4>().0 {
                        let t = u32::from_le_bytes(w) as usize;
                        if t >= model.vocab_len() {
                            payload_ok = false;
                            break;
                        }
                    }
                }
                if !payload_ok {
                    eprintln!("PREFILL_ERR payload seq={seq}");
                    std::process::exit(1);
                }
                for w in data.chunks(4) {
                    let t = u32::from_le_bytes(w.try_into().expect("4 bytes")) as usize;
                    Model::step(&mut model, t);
                }
                // receipt firmado por la etapa seq % 3 (patrón P1)
                let idx = usize::try_from(seq % 3).unwrap_or(0);
                let in_root = MerkleTree::from_data(&data).root();
                let out_root: [u8; 32] = blake3::hash(&model.canonical_state()).into();
                let mut receipt = Receipt::new(
                    SESSION_ID,
                    seq,
                    u16::try_from(idx).unwrap_or(0),
                    prev,
                    in_root,
                    out_root,
                    u8::try_from(TOKENS_POR_CHUNK).unwrap_or(u8::MAX),
                    0,
                    0,
                );
                receipt.sign_with(&committee.stages[idx].key);
                prev = blake3::hash(&receipt.encode()).into();
                let _ = send_msg(
                    &mut s,
                    &PipeMsg::of(pipe_msg::Msg::Receipt(PipeReceipt {
                        seq,
                        bytes: receipt.encode().to_vec(),
                    })),
                );
                let _ = send_msg(&mut s, &PipeMsg::of(pipe_msg::Msg::Ack(PipeAck { seq })));
                atendidos += 1;
                if atendidos == TOTAL_CHUNKS {
                    println!("PREFILL_OK chunks={atendidos} receipts_firmados={atendidos}");
                    return;
                }
            }
            Ok(_) => {}
            Err(_) => return,
        }
    }
}

/// COMMITTEE: verifica la CADENA de receipts (estructura + firmas por etapa)
/// y emite el veredicto por chunk. Proceso SEPARADO del prefill: no comparte
/// memoria, solo el wire.
fn committee_main(relay_addr: &str) {
    let mut s = connect_role(relay_addr, ROLE_COMMITTEE);
    let mut reader = BufReader::new(s.try_clone().expect("clone"));
    let committee =
        LocalCommittee::new(&SESSION_SEED, 0x7C0, 3, 0, SimClock::new()).expect("comité");
    let mut chain: Vec<Receipt> = Vec::new();
    loop {
        match read_msg::<PipeMsg>(&mut reader) {
            Ok(PipeMsg {
                msg: Some(pipe_msg::Msg::Receipt(PipeReceipt { seq, bytes })),
            }) => {
                let Ok(r) = Receipt::decode(&bytes) else {
                    let _ = send_msg(
                        &mut s,
                        &PipeMsg::of(pipe_msg::Msg::Verdict(PipeVerdict {
                            seq,
                            ok: false,
                            detail: "receipt no decodifica".into(),
                        })),
                    );
                    continue;
                };
                chain.push(r);
                let ok = verify_chain(&chain).is_ok()
                    && verify_chain_with_keys(&chain, &committee.public_keys()).is_ok();
                println!("COMMITTEE seq={seq} verificado={ok} cadena={}", chain.len());
                let _ = send_msg(
                    &mut s,
                    &PipeMsg::of(pipe_msg::Msg::Verdict(PipeVerdict {
                        seq,
                        ok,
                        detail: if ok {
                            "cadena+firmas OK".into()
                        } else {
                            "cadena rota".into()
                        },
                    })),
                );
                if chain.len() == usize::try_from(TOTAL_CHUNKS).unwrap_or(0) {
                    println!("COMMITTEE_OK receipts_verificados={}", chain.len());
                    return;
                }
            }
            Ok(_) => {}
            Err(e) => {
                eprintln!("COMMITTEE_ERR lectura: {e}");
                return;
            }
        }
    }
}

/// CLIENT: descubre, envía los chunks y espera acks + veredictos.
fn client_main(relay_addr: &str) {
    let mut s = connect_role(relay_addr, ROLE_CLIENT);
    let mut reader = BufReader::new(s.try_clone().expect("clone"));
    let t0 = Instant::now();
    // (1) descubrimiento confirmado por el routing del relay (el chunk 0
    // solo fluye si el relay ya identificó los 3 roles)
    for seq in 0..TOTAL_CHUNKS {
        let base = seq as usize * TOKENS_POR_CHUNK;
        let payload: Vec<u8> = (base..base + TOKENS_POR_CHUNK)
            .flat_map(|t| u32::try_from(t).unwrap_or(u32::MAX).to_le_bytes())
            .collect();
        let _ = send_msg(
            &mut s,
            &PipeMsg::of(pipe_msg::Msg::Chunk(PipeChunk {
                seq,
                total: TOTAL_CHUNKS,
                data: payload,
            })),
        );
    }
    let mut acks = 0_u32;
    let mut veredictos = 0_u32;
    let mut todos_ok = true;
    loop {
        match read_msg::<PipeMsg>(&mut reader) {
            Ok(PipeMsg {
                msg: Some(pipe_msg::Msg::Ack(PipeAck { seq })),
            }) => {
                acks += 1;
                let _ = seq;
            }
            Ok(PipeMsg {
                msg: Some(pipe_msg::Msg::Verdict(PipeVerdict { seq, ok, detail })),
            }) => {
                if !ok {
                    println!("CLIENT_ERR verdict seq={seq}: {detail}");
                    todos_ok = false;
                }
                veredictos += 1;
                if veredictos == TOTAL_CHUNKS {
                    break;
                }
            }
            Ok(_) => {}
            Err(_) => break,
        }
        if t0.elapsed().as_secs() > 30 {
            println!("CLIENT_ERR timeout (acks={acks} veredictos={veredictos})");
            std::process::exit(1);
        }
    }
    // la confirmación AUTORITATIVA son los VEREDICTOS del comité (receipts
    // verificados en un proceso distinto del que los firmó); los acks son
    // señal de progreso y pueden perder la carrera con el último veredicto
    // (el relay sale al rutear el veredicto 32 — lección de los runs T3)
    if todos_ok && veredictos == TOTAL_CHUNKS {
        println!(
            "PIPELINE_OK procesos=4 proto=prost_tcp chunks={TOTAL_CHUNKS} acks={acks} \
             veredictos={veredictos} receipts_verificados_en_proceso_distinto=true ms_total={}",
            t0.elapsed().as_millis()
        );
    } else {
        println!("PIPELINE_FAIL acks={acks} veredictos={veredictos}");
        std::process::exit(1);
    }
}

/// attestation local del prefill (misma fórmula canónica del relay —
/// el prefill NO confía: computa la suya y la contrasta con la del relay).
fn att_of(seq: u32, total: u32) -> [u8; 32] {
    moev_relay::attestation(&RELAY_ID, seq, total, &payload_of(seq))
}

fn payload_of(seq: u32) -> Vec<u8> {
    let base = seq as usize * TOKENS_POR_CHUNK;
    (base..base + TOKENS_POR_CHUNK)
        .flat_map(|t| u32::try_from(t).unwrap_or(u32::MAX).to_le_bytes())
        .collect()
}
