//! moev-handoff (iter-26 T3) — handoff de sesión entre DOS PROCESOS REALES
//! sobre TCP (mitad 2 de B-7 en localhost): los 7 mensajes del contrato
//! (§3 de HANDOFF_CONTRACT.md) entre un cluster gateway (A) y un cluster
//! ejecutor (B), con un DIRECTORIO ESTÁTICO como tercero.
//!
//! Roles:
//!   moev-handoff keygen --seed-hex <64 hex>            → imprime pubkey hex
//!   moev-handoff directory --port N --peers <fichero>   → registro estático
//!   moev-handoff cluster --id 202 --port P --peers <f> --seed-hex <64>  (B)
//!   moev-handoff cluster --id 101 --port P --peers <f> --seed-hex <64> \
//!       --gateway --dir 127.0.0.1:N --session 8001 --out bundle.mhvb   (A)
//!
//! Fichero de peers (directorio estático, §15, una línea por cluster):
//!   cluster_id|endpoint|pin_hex|pubkey_hex
//!
//! Sobre el cable (frame.rs: longitud + protobuf de control) viajan envoltorios
//! `WireMsg{tag, body, sig}`: el TAG de dominio (4 B) + el CUERPO CANÓNICO
//! del contrato + la firma Ed25519 sobre tag||body — los mismos bytes que
//! verifica `scripts/handoff_verify_offline.py` (T2). El modelo ejecutado es
//! TinyMoE (mock) con la clave de cluster de B como comité de 1 signatario;
//! Qwen real = desbloqueo restante de B-7 (bloqueo externo de hardware).

#![forbid(unsafe_code)]
// R-16 (justificación de los allow de este binario): es un PROTOTIPO de
// protocolo — cada función de rol recorre su fase completa del handoff
// (too_many_lines/too_many_arguments); los clones/passes son deliberados en
// los cuerpos que viajan por el cable; la doc usa nombres sin backtick en
// el encabezado histórico. La limpieza estructural viaja con B-7 hardware.
#![allow(
    clippy::too_many_lines,
    clippy::too_many_arguments,
    clippy::redundant_clone,
    clippy::implicit_clone,
    clippy::assigning_clones,
    clippy::trivially_copy_pass_by_ref,
    clippy::redundant_closure_for_method_calls,
    clippy::suspicious_operation_groupings,
    clippy::items_after_statements,
    clippy::doc_markdown,
    clippy::format_collect
)]

use std::collections::HashMap;
use std::io::{BufReader, BufWriter, Write as _};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use blake3::Hasher;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use moev_core::model::{Model, ModelConfig, TinyModel};
use moev_net::frame::{read_msg, send_msg};

// ---------------------------------------------------------------------------
// dominios de firma (los mismos tags que el test in-process y el verificador)
// ---------------------------------------------------------------------------
const TAG_QUERY: [u8; 4] = *b"MHQY";
const TAG_OFFER: [u8; 4] = *b"MHCO";
const TAG_REQUEST: [u8; 4] = *b"MHRQ";
const TAG_HANDOFF_OFFER: [u8; 4] = *b"MHHD";
const TAG_ACCEPT: [u8; 4] = *b"MHAC";
const TAG_SETTLE: [u8; 4] = *b"MHST";
const ANCHOR_BODY_LEN: usize = 192;
const RECEIPT_LEN: usize = 193;

/// Pin REAL del perfil tiny (bootstrap.sh; el que declara la sesión de A).
const PIN_TINY_HEX: &str = "9ee36184e616dfc76df4f5dd66f908dbde6979524ae36e6cefb67f532f798cb8";
const RONDAS: u32 = 3;
const CU_POR_RECEIPT: u32 = 250;
const TIMEOUT: Duration = Duration::from_secs(10);

// ---------------------------------------------------------------------------
// envoltorio de cable y mensajes del directorio (prost, idiom de pipeline.rs)
// ---------------------------------------------------------------------------

#[derive(Clone, PartialEq, prost::Message)]
struct WireMsg {
    /// tag de dominio (4 B): MHQY/MHCO/MHRQ/MHHD/MHAC/MHST o MHBU (bundle).
    #[prost(bytes = "vec", tag = "1")]
    tag: Vec<u8>,
    /// cuerpo canónico SIN tag ni firma.
    #[prost(bytes = "vec", tag = "2")]
    body: Vec<u8>,
    /// Ed25519 sobre tag||body.
    #[prost(bytes = "vec", tag = "3")]
    sig: Vec<u8>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct BundleMsg {
    /// receipts de 193 B (cuerpo+firmas) en orden de cadena.
    #[prost(bytes = "vec", repeated, tag = "1")]
    receipts: Vec<Vec<u8>>,
    /// HandoffAnchor de 256 B (cuerpo §13 + firma de B).
    #[prost(bytes = "vec", tag = "2")]
    anchor: Vec<u8>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct DirQuery {
    #[prost(bytes = "vec", tag = "1")]
    pin: Vec<u8>,
    #[prost(uint32, tag = "2")]
    cu_needed: u32,
    /// el directorio EXCLUYE al peticionario (no se ofrece a sí mismo).
    #[prost(uint64, tag = "3")]
    requester_id: u64,
}

#[derive(Clone, PartialEq, prost::Message)]
struct DirEntry {
    #[prost(uint64, tag = "1")]
    cluster_id: u64,
    #[prost(string, tag = "2")]
    endpoint: String,
    #[prost(bytes = "vec", tag = "3")]
    pin: Vec<u8>,
    #[prost(bytes = "vec", tag = "4")]
    pubkey: Vec<u8>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct DirAnswer {
    #[prost(bool, tag = "1")]
    ok: bool,
    #[prost(message, optional, tag = "2")]
    entry: Option<DirEntry>,
}

// ---------------------------------------------------------------------------
// utilidades del códec canónico (misma semántica que moev-core tests y T2)
// ---------------------------------------------------------------------------

fn b3(parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Hasher::new();
    for p in parts {
        h.update(p);
    }
    *h.finalize().as_bytes()
}

fn slice_exact<'a>(
    buf: &'a [u8],
    start: usize,
    end: usize,
    label: &str,
) -> Result<&'a [u8], String> {
    buf.get(start..end)
        .ok_or_else(|| format!("{label}: frame truncado ({} < {end})", buf.len()))
}

fn array32(buf: &[u8], start: usize, label: &str) -> Result<[u8; 32], String> {
    let s = slice_exact(buf, start, start + 32, label)?;
    s.try_into().map_err(|_| format!("{label}: no 32 B"))
}

fn u64_le_at(buf: &[u8], start: usize, label: &str) -> Result<u64, String> {
    let s = slice_exact(buf, start, start + 8, label)?;
    Ok(u64::from_le_bytes(s.try_into().expect("8 B exactos")))
}

fn u32_le_at(buf: &[u8], start: usize, label: &str) -> Result<u32, String> {
    let s = slice_exact(buf, start, start + 4, label)?;
    Ok(u32::from_le_bytes(s.try_into().expect("4 B exactos")))
}

fn hex(s: &str) -> Result<Vec<u8>, String> {
    if !s.is_ascii() || !s.len().is_multiple_of(2) {
        return Err("hex debe ser ASCII y de longitud par".to_string());
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    for (i, chunk) in s.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        let pair = std::str::from_utf8(chunk).map_err(|_| format!("UTF-8 inválido en {i}"))?;
        let byte = u8::from_str_radix(pair, 16)
            .map_err(|_| format!("hex inválido en offset {}", 2 * i))?;
        out.push(byte);
    }
    Ok(out)
}

fn hex_of(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn put_u16(v: u16, out: &mut Vec<u8>) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_u32(v: u32, out: &mut Vec<u8>) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_u64(v: u64, out: &mut Vec<u8>) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn anchor_body(
    version: u16,
    flags: u16,
    session: u64,
    handoff: u64,
    a: u64,
    b: u64,
    request_digest: &[u8; 32],
    pin: &[u8; 32],
    det: &[u8; 32],
    chain: &[u8; 32],
    count: u64,
    cu: u32,
    ts: u64,
) -> [u8; ANCHOR_BODY_LEN] {
    let mut x = [0_u8; ANCHOR_BODY_LEN];
    x[0..4].copy_from_slice(b"MHAN");
    x[4..6].copy_from_slice(&version.to_le_bytes());
    x[6..8].copy_from_slice(&flags.to_le_bytes());
    x[8..16].copy_from_slice(&session.to_le_bytes());
    x[16..24].copy_from_slice(&handoff.to_le_bytes());
    x[24..32].copy_from_slice(&a.to_le_bytes());
    x[32..40].copy_from_slice(&b.to_le_bytes());
    x[40..72].copy_from_slice(request_digest);
    x[72..104].copy_from_slice(pin);
    x[104..136].copy_from_slice(det);
    x[136..168].copy_from_slice(chain);
    x[168..176].copy_from_slice(&count.to_le_bytes());
    x[176..180].copy_from_slice(&cu.to_le_bytes());
    x[184..192].copy_from_slice(&ts.to_le_bytes());
    x
}

fn wire_signed(tag: &[u8; 4], body: Vec<u8>, key: &SigningKey) -> WireMsg {
    let mut payload = Vec::with_capacity(4 + body.len());
    payload.extend_from_slice(tag);
    payload.extend_from_slice(&body);
    let sig = key.sign(&payload).to_bytes().to_vec();
    WireMsg {
        tag: tag.to_vec(),
        body,
        sig,
    }
}

/// send_msg + flush: sin flush, BufWriter retiene el frame y el par se
/// queda esperando hasta el timeout (bug encontrado en el primer E2E T3).
fn send_flush<T: prost::Message>(w: &mut BufWriter<TcpStream>, m: &T) -> Result<(), String> {
    send_msg(w, m).map_err(|e| e.to_string())?;
    w.flush().map_err(|e| e.to_string())
}

fn wire_verify(m: &WireMsg, tag: &[u8; 4], pub_key: &VerifyingKey) -> bool {
    if m.tag != tag.to_vec() || m.sig.len() != 64 {
        return false;
    }
    let mut payload = Vec::with_capacity(4 + m.body.len());
    payload.extend_from_slice(&m.tag);
    payload.extend_from_slice(&m.body);
    let Ok(sig_bytes) = <[u8; 64]>::try_from(m.sig.as_slice()) else {
        return false;
    };
    let sig = Signature::from_bytes(&sig_bytes);
    // FC-06: verify_strict rechaza firmas maleables (RFC 8032).
    pub_key.verify_strict(&payload, &sig).is_ok()
}

// ---------------------------------------------------------------------------
// fichero de peers (directorio estático §15)
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct Peer {
    cluster_id: u64,
    endpoint: String,
    pin: Vec<u8>,
    pubkey: Vec<u8>,
}

fn load_peers(path: &str) -> Result<Vec<Peer>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut peers = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = l.split('|').collect();
        if parts.len() != 4 {
            return Err(format!(
                "línea {}: formato cluster_id|endpoint|pin|pubkey",
                i + 1
            ));
        }
        peers.push(Peer {
            cluster_id: parts[0]
                .parse()
                .map_err(|e| format!("línea {}: {e}", i + 1))?,
            endpoint: parts[1].to_string(),
            pin: hex(parts[2]).map_err(|e| format!("línea {} pin: {e}", i + 1))?,
            pubkey: hex(parts[3]).map_err(|e| format!("línea {} pubkey: {e}", i + 1))?,
        });
    }
    if peers.is_empty() {
        return Err("fichero de peers vacío".to_string());
    }
    Ok(peers)
}

// ---------------------------------------------------------------------------
// roles
// ---------------------------------------------------------------------------

fn role_keygen(seed_hex: &str) -> Result<(), String> {
    let seed = hex(seed_hex)?;
    if seed.len() != 32 {
        return Err("--seed-hex exige 64 dígitos hex".to_string());
    }
    let key = SigningKey::from_bytes(seed.as_slice().try_into().expect("32 B"));
    println!("{}", hex_of(&key.verifying_key().to_bytes()));
    Ok(())
}

fn role_directory(port: u16, peers_path: &str) -> Result<(), String> {
    let peers = load_peers(peers_path)?;
    let by_id: HashMap<u64, Peer> = peers.iter().map(|p| (p.cluster_id, p.clone())).collect();
    let listener =
        TcpListener::bind(("127.0.0.1", port)).map_err(|e| format!("bind {port}: {e}"))?;
    eprintln!(
        "DIRECTORIO_ESCUCHANDO 127.0.0.1:{port} ({} clusters)",
        peers.len()
    );
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        stream.set_read_timeout(Some(TIMEOUT)).ok();
        let mut reader = BufReader::new(stream.try_clone().expect("clone"));
        let mut writer = BufWriter::new(stream);
        let Ok(q) = read_msg::<DirQuery>(&mut reader) else {
            continue;
        };
        // directorio ESTÁTICO: responde el primer peer con el pin pedido
        let ans = peers
            .iter()
            .find(|p| p.pin == q.pin && p.cluster_id != q.requester_id)
            .map(|p| DirEntry {
                cluster_id: p.cluster_id,
                endpoint: p.endpoint.clone(),
                pin: p.pin.clone(),
                pubkey: p.pubkey.clone(),
            });
        let a = DirAnswer {
            ok: ans.is_some(),
            entry: ans,
        };
        if send_msg(&mut writer, &a).is_err() {
            continue;
        }
        let _ = by_id; // (el registro completo viaja con B-7 hardware)
    }
    Ok(())
}

/// Lado B (cluster ejecutor): espera MHRQ, ejecuta TinyMoE, emite bundle.
fn role_cluster_b(peers: &[Peer], seed: [u8; 32]) -> Result<(), String> {
    let key_b = SigningKey::from_bytes(&seed);
    let me: &Peer = peers
        .iter()
        .find(|p| p.pubkey == key_b.verifying_key().to_bytes().to_vec())
        .ok_or("el seed no corresponde a ningún peer del fichero")?;
    let peer_a = peers
        .iter()
        .find(|p| p.cluster_id != me.cluster_id)
        .ok_or("falta el peer A en el fichero")?;
    let pub_a_bytes: [u8; 32] = peer_a
        .pubkey
        .as_slice()
        .try_into()
        .map_err(|_| "pubkey A longitud inválida".to_string())?;
    let pub_a = VerifyingKey::from_bytes(&pub_a_bytes).map_err(|e| format!("pubkey A: {e}"))?;
    let _ = &pub_a; // la firma de A se verifica en cada read (pub_a usado abajo)
    let _pub_b = key_b.verifying_key(); // contexto: la clave verificante de B

    let listener =
        TcpListener::bind(&me.endpoint).map_err(|e| format!("bind {}: {e}", me.endpoint))?;
    eprintln!(
        "CLUSTER_B_ESCUCHANDO {} (id {})",
        me.endpoint, me.cluster_id
    );
    let (stream, _) = listener.accept().map_err(|e| e.to_string())?;
    stream.set_read_timeout(Some(TIMEOUT)).ok();
    stream.set_write_timeout(Some(TIMEOUT)).ok();
    let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
    let mut writer = BufWriter::new(stream);

    // [1-2] CapacityQuery de A → B responde CapacityOffer (TCP real)
    let cq = read_msg::<WireMsg>(&mut reader).map_err(|e| e.to_string())?;
    if !wire_verify(&cq, &TAG_QUERY, &pub_a) {
        return Err("MHQY con firma o tag inválido".to_string());
    }
    let mut ob = Vec::new();
    put_u64(9_001, &mut ob);
    put_u64(me.cluster_id, &mut ob);
    put_u32(CU_POR_RECEIPT * RONDAS, &mut ob);
    ob.push(35); // carga actual (%)
    ob.extend_from_slice(&hex(PIN_TINY_HEX)?);
    put_u64(11_000, &mut ob);
    send_flush(&mut writer, &wire_signed(&TAG_OFFER, ob, &key_b))?;
    eprintln!("B: MHQY verificado, MHCO enviado");

    // [3] HandoffRequest → verifica firma y pin
    let req = read_msg::<WireMsg>(&mut reader).map_err(|e| e.to_string())?;
    if !wire_verify(&req, &TAG_REQUEST, &pub_a) {
        return Err("MHRQ con firma o tag inválido".to_string());
    }
    let body = &req.body;
    let handoff_id = u64_le_at(body, 0, "MHRQ.handoff_id")?;
    let session_id = u64_le_at(body, 8, "MHRQ.session_id")?;
    let pin_req = array32(body, 16, "MHRQ.pin")?;
    let in_root_a = array32(body, 48, "MHRQ.in_root")?;
    let pin = hex(PIN_TINY_HEX)?;
    if pin_req.as_slice() != pin.as_slice() {
        return Err("pin del request != pin del cluster B (9ee36184…)".to_string());
    }
    // [4] HandoffOffer (eco del request_digest)
    let request_digest = b3(&[b"MHRQ", &req.body]);
    let mut offer_body = Vec::new();
    put_u64(handoff_id, &mut offer_body);
    put_u32(CU_POR_RECEIPT * RONDAS, &mut offer_body);
    put_u16(1, &mut offer_body);
    put_u64(13_000, &mut offer_body);
    offer_body.extend_from_slice(&request_digest);
    let offer_digest = b3(&[b"MHHD", &offer_body]);
    send_flush(
        &mut writer,
        &wire_signed(&TAG_HANDOFF_OFFER, offer_body, &key_b),
    )
    .map_err(|e| e.to_string())?;
    eprintln!("B: MHRQ verificado (sess {session_id} handoff {handoff_id}), MHHD enviado");

    // [5] HandoffAccept → firma de A verificada y offer_digest enlazado; punto sin retorno
    let acc = read_msg::<WireMsg>(&mut reader).map_err(|e| e.to_string())?;
    if !wire_verify(&acc, &TAG_ACCEPT, &pub_a) {
        return Err("MHAC con firma o tag inválido".to_string());
    }
    let acc_handoff = u64_le_at(&acc.body, 0, "MHAC.handoff_id")?;
    let acc_offer_digest = array32(&acc.body, 8, "MHAC.offer_digest")?;
    if acc_handoff != handoff_id || acc_offer_digest != offer_digest {
        return Err("MHAC: handoff_id o offer_digest no coinciden con MHHD".to_string());
    }
    eprintln!("B: MHAC verificado — ejecutando tramo");

    // [6] ejecución: TinyMoE (mock del modelo con el pin declarado), receipts
    let mut model = TinyModel::from_seed(b"moev-handoff-sesion-A", ModelConfig::tiny(), None);
    let mut receipts: Vec<Vec<u8>> = Vec::new();
    let mut prev_hash = [0_u8; 32];
    let mut in_root = in_root_a;
    let mut ts = 10_u64;
    for r in 0..RONDAS {
        let token = (r as usize * 7 + 3) % model.vocab_len();
        model.step(token);
        let out_root = b3(&[&model.canonical_state()]);
        let mut rb = Vec::with_capacity(RECEIPT_LEN - 64);
        put_u64(0xB0B, &mut rb); // nodo ejecutor de B
        put_u32(r + 1, &mut rb); // round
        put_u16(0, &mut rb); // stage (comité de 1 signatario = cluster B)
        rb.push(16); // slots
        rb.push(2); // drafts
        put_u16(1, &mut rb); // flags
        put_u32(CU_POR_RECEIPT, &mut rb); // cu_used
        rb.extend_from_slice(&prev_hash);
        rb.extend_from_slice(&in_root);
        rb.extend_from_slice(&out_root);
        put_u64(ts, &mut rb);
        put_u32(40, &mut rb); // fee u24 (3 B LE)
        rb.truncate(129); // fee efectivo u24: corta el 4º byte (receipt.rs)
        let sig = key_b.sign(&rb).to_bytes();
        let mut full = rb.clone();
        full.extend_from_slice(&sig);
        prev_hash = b3(&[&full]);
        in_root = out_root;
        ts += 10;
        receipts.push(full);
    }
    let chain_digest = b3(&receipts.iter().map(|r| r.as_slice()).collect::<Vec<_>>());
    let det = b3(&[b"contract=determinism_contract_v1\nintra_machine_bitwise=yes\ncross_arch_bitwise=no\nengine=llama.cpp-7de1119+qwen2.5-0.5b-q2_k\nexec_conditions=threads=1;greedy;seed_fixed\nreceipt_codec=moev-receipt-193-v1\n"]);
    // R-16: receipts_count u64 — el conteo no excede usize en 64 bits.
    #[allow(clippy::cast_possible_truncation)]
    let count = receipts.len() as u64;
    let abody = anchor_body(
        1,
        1,
        session_id,
        handoff_id,
        peer_a.cluster_id,
        me.cluster_id,
        &request_digest,
        &pin_req,
        &det,
        &chain_digest,
        count,
        CU_POR_RECEIPT * RONDAS,
        ts,
    );
    let anchor = {
        let mut v = abody.to_vec();
        v.extend_from_slice(&key_b.sign(&abody).to_bytes());
        v
    };
    send_flush(
        &mut writer,
        &WireMsg {
            tag: b"MHBU".to_vec(),
            body: Vec::new(),
            sig: Vec::new(),
        },
    )?;
    send_flush(
        &mut writer,
        &BundleMsg {
            receipts: receipts.clone(),
            anchor: anchor.clone(),
        },
    )?;
    eprintln!(
        "B: bundle enviado ({} receipts, anchor_id {})",
        receipts.len(),
        &hex_of(&b3(&[&anchor]))[..16]
    );

    // [7] HandoffSettle → firma de A; el anchor queda en el ledger de B
    let st = read_msg::<WireMsg>(&mut reader).map_err(|e| e.to_string())?;
    if !wire_verify(&st, &TAG_SETTLE, &pub_a) {
        return Err("MHST con firma o tag inválido".to_string());
    }
    let anchor_id_settled = slice_exact(&st.body, 8, 40, "MHST.anchor_id")?;
    if anchor_id_settled != b3(&[&anchor]).as_slice() {
        return Err("settle: anchor_id != anchor emitido".to_string());
    }
    eprintln!("B: MHST verificado — tramo liquidado (anchor en ledger de A)");
    eprintln!("CLUSTER_B_OK");
    Ok(())
}

/// Lado A (cluster gateway con policy handoff_if_load_above=0.0).
#[allow(clippy::too_many_arguments)]
fn role_gateway(
    peers: &[Peer],
    seed: [u8; 32],
    me_id: u64,
    session: u64,
    dir: &str,
    out: &str,
    ledger: &str,
) -> Result<(), String> {
    let key_a = SigningKey::from_bytes(&seed);
    let me: &Peer = peers
        .iter()
        .find(|p| p.cluster_id == me_id)
        .ok_or("el --id no está en el fichero de peers")?;
    let pub_a = key_a.verifying_key();
    let _ = pub_a;
    let pin = hex(PIN_TINY_HEX)?;

    // [1] CapacityQuery al directorio (TCP real)
    let dir_stream = TcpStream::connect(dir).map_err(|e| format!("connect {dir}: {e}"))?;
    dir_stream.set_read_timeout(Some(TIMEOUT)).ok();
    let mut dr = BufReader::new(dir_stream.try_clone().expect("clone"));
    let mut dw = BufWriter::new(dir_stream);
    send_flush(
        &mut dw,
        &DirQuery {
            pin: pin.clone(),
            cu_needed: CU_POR_RECEIPT * RONDAS,
            requester_id: me.cluster_id,
        },
    )
    .map_err(|e| e.to_string())?;
    let ans: DirAnswer = read_msg(&mut dr).map_err(|e| e.to_string())?;
    let entry = ans
        .entry
        .filter(|_| ans.ok)
        .ok_or("directorio: sin cluster para el pin")?;
    let pub_b_bytes: [u8; 32] = entry
        .pubkey
        .as_slice()
        .try_into()
        .map_err(|_| "pubkey B del directorio: longitud inválida".to_string())?;
    let pub_b = VerifyingKey::from_bytes(&pub_b_bytes)
        .map_err(|e| format!("pubkey B del directorio: {e}"))?;
    println!(
        "  [1/7] CapacityQuery al directorio {} → cluster {} ({})",
        dir, entry.cluster_id, entry.endpoint
    );

    // [2] CapacityQuery a B por TCP; B responde MHCO
    let b_stream = TcpStream::connect(&entry.endpoint)
        .map_err(|e| format!("connect {}: {e}", entry.endpoint))?;
    b_stream.set_read_timeout(Some(TIMEOUT)).ok();
    b_stream.set_write_timeout(Some(TIMEOUT)).ok();
    let mut br = BufReader::new(b_stream.try_clone().map_err(|e| e.to_string())?);
    let mut bw = BufWriter::new(b_stream);
    let mut qbody = Vec::new();
    put_u64(9_001, &mut qbody);
    qbody.extend_from_slice(&pin);
    put_u32(CU_POR_RECEIPT * RONDAS, &mut qbody);
    put_u64(10_000, &mut qbody);
    send_flush(&mut bw, &wire_signed(&TAG_QUERY, qbody, &key_a)).map_err(|e| e.to_string())?;
    let offer = read_msg::<WireMsg>(&mut br).map_err(|e| e.to_string())?;
    if !wire_verify(&offer, &TAG_OFFER, &pub_b) {
        return Err("MHCO con firma o tag inválido".to_string());
    }
    println!("  [2/7] CapacityOffer de B verificado (firma cluster B)");

    // [3] HandoffRequest firmado por A (request_digest canónico T2)
    let handoff_id = 42_u64;
    let in_root_a = b3(&[b"moev-sesion-", &session.to_le_bytes(), b"-in-root"]);
    let mut rbody = Vec::new();
    put_u64(handoff_id, &mut rbody);
    put_u64(session, &mut rbody);
    rbody.extend_from_slice(&pin);
    rbody.extend_from_slice(&in_root_a);
    put_u32(CU_POR_RECEIPT * RONDAS, &mut rbody);
    put_u64(12_000, &mut rbody);
    let request = wire_signed(&TAG_REQUEST, rbody, &key_a);
    let request_digest = b3(&[b"MHRQ", &request.body]);
    send_flush(&mut bw, &request)?;
    println!(
        "  [3/7] HandoffRequest enviado (request_digest {}…)",
        &hex_of(&request_digest)[..16]
    );

    // [4] HandoffOffer de B (eco del request_digest)
    let hoffer = read_msg::<WireMsg>(&mut br).map_err(|e| e.to_string())?;
    if !wire_verify(&hoffer, &TAG_HANDOFF_OFFER, &pub_b) {
        return Err("MHHD con firma o tag inválido".to_string());
    }
    let eco = slice_exact(&hoffer.body, 22, 54, "MHHD.request_digest")?;
    if eco != request_digest.as_slice() {
        return Err("MHHD: request_digest no coincide con el eco".to_string());
    }
    let offer_digest = b3(&[b"MHHD", &hoffer.body]);
    println!("  [4/7] HandoffOffer de B verificado (eco del request_digest)");

    // [5] HandoffAccept firmado por A
    let mut abody = Vec::new();
    put_u64(handoff_id, &mut abody);
    abody.extend_from_slice(&offer_digest);
    put_u64(12_000, &mut abody);
    send_flush(&mut bw, &wire_signed(&TAG_ACCEPT, abody, &key_a)).map_err(|e| e.to_string())?;
    println!("  [5/7] HandoffAccept firmado y enviado");

    // [6] bundle de B: receipts + anchor; verificación §9 de A
    let hdr = read_msg::<WireMsg>(&mut br).map_err(|e| e.to_string())?;
    if hdr.tag != b"MHBU".to_vec() {
        return Err("esperaba el anuncio MHBU del bundle".to_string());
    }
    let bundle: BundleMsg = read_msg(&mut br).map_err(|e| e.to_string())?;
    if bundle.receipts.is_empty() {
        return Err("bundle sin receipts".to_string());
    }
    for (i, r) in bundle.receipts.iter().enumerate() {
        if r.len() != RECEIPT_LEN {
            return Err(format!("receipt {i}: {} B != 193", r.len()));
        }
        let rb = slice_exact(r, 0, 129, "receipt.body")?;
        let rsig = slice_exact(r, 129, RECEIPT_LEN, "receipt.sig")?;
        let sig = Signature::from_bytes(rsig.try_into().expect("64"));
        pub_b
            .verify_strict(rb, &sig)
            .map_err(|_| "receipt: firma de B inválida")?;
        if i == 0 {
            if r[22..54] != [0_u8; 32] {
                return Err("receipt 0: prev_hash != 0".to_string());
            }
            if r[54..86] != in_root_a {
                return Err(
                    "receipt 0: in_root != in_root de la sesión de A (input commitment)"
                        .to_string(),
                );
            }
        } else {
            let prev = &bundle.receipts[i - 1];
            if r[22..54] != b3(&[prev.as_slice()])[..] {
                return Err(format!("receipt {i}: prev_hash != BLAKE3(anterior)"));
            }
        }
    }
    let chain_digest = b3(&bundle
        .receipts
        .iter()
        .map(|r| r.as_slice())
        .collect::<Vec<_>>());
    let anchor = &bundle.anchor;
    if anchor.len() != 256 || anchor.get(0..4) != Some(b"MHAN".as_slice()) {
        return Err("anchor ilegible (len/magic)".to_string());
    }
    let a_session = u64_le_at(anchor, 8, "anchor.session")?;
    let a_handoff = u64_le_at(anchor, 16, "anchor.handoff")?;
    let a_cluster_a = u64_le_at(anchor, 24, "anchor.cluster_a")?;
    let a_cluster_b = u64_le_at(anchor, 32, "anchor.cluster_b")?;
    let a_req_digest = array32(anchor, 40, "anchor.request_digest")?;
    let a_pin = array32(anchor, 72, "anchor.pin")?;
    let adigest = slice_exact(anchor, 136, 168, "anchor.chain_digest")?;
    let a_count = u64_le_at(anchor, 168, "anchor.count")?;
    if a_session != session
        || a_handoff != handoff_id
        || a_cluster_a != me.cluster_id
        || a_cluster_b != entry.cluster_id
        || a_req_digest != request_digest
        || a_pin.as_slice() != pin.as_slice()
        || a_count != bundle.receipts.len() as u64
    {
        return Err(
            "anchor: metadatos de sesión/handoff/clusters/pin/count no coinciden".to_string(),
        );
    }
    if adigest != chain_digest.as_slice() {
        return Err("anchor: chain_digest != bundle".to_string());
    }
    let acu = u32_le_at(anchor, 176, "anchor.cu_used")?;
    let mut cu_sum: u32 = 0;
    for r in &bundle.receipts {
        cu_sum = cu_sum
            .checked_add(u32_le_at(r, 18, "receipt.cu_used")?)
            .ok_or("overflow sumando cu_used")?;
    }
    if acu != cu_sum {
        return Err("anchor: cu_used_total != Σ receipts".to_string());
    }
    let anchor_sig_bytes = slice_exact(anchor, 192, 256, "anchor.sig")?;
    let anchor_sig = Signature::from_bytes(anchor_sig_bytes.try_into().expect("64"));
    pub_b
        .verify_strict(slice_exact(anchor, 0, 192, "anchor.body")?, &anchor_sig)
        .map_err(|_| "anchor: firma de B inválida")?;
    println!("  [6/7] HandoffReceiptBundle verificado: {} receipts, cu_total={acu}, anchor de B firma OK", bundle.receipts.len());

    // MHVB en disco (el verificador offline T2 lo valida después)
    let det = b3(&[b"contract=determinism_contract_v1\nintra_machine_bitwise=yes\ncross_arch_bitwise=no\nengine=llama.cpp-7de1119+qwen2.5-0.5b-q2_k\nexec_conditions=threads=1;greedy;seed_fixed\nreceipt_codec=moev-receipt-193-v1\n"]);
    let mut mhvb = Vec::new();
    mhvb.extend_from_slice(b"MHVB");
    put_u16(1, &mut mhvb);
    // R-16: el conteo de receipts no excede u32 en la práctica (264K
    // receipts serían ~50 MB — el bundle MHVB lo acota).
    #[allow(clippy::cast_possible_truncation)]
    let n_receipts = bundle.receipts.len() as u32;
    put_u32(n_receipts, &mut mhvb);
    put_u32(0, &mut mhvb);
    put_u64(session, &mut mhvb);
    put_u64(handoff_id, &mut mhvb);
    put_u64(me.cluster_id, &mut mhvb);
    put_u64(entry.cluster_id, &mut mhvb);
    mhvb.extend_from_slice(&pin);
    mhvb.extend_from_slice(&det);
    mhvb.extend_from_slice(&in_root_a); // prev_receipt_root_A
    mhvb.extend_from_slice(&in_root_a); // input_commitment = primer in_root
    mhvb.extend_from_slice(&pub_a.to_bytes());
    mhvb.extend_from_slice(&pub_b.to_bytes());
    put_u32(CU_POR_RECEIPT * RONDAS, &mut mhvb); // cu_estimadas del request
    put_u64(12_000, &mut mhvb); // deadline del request
    for r in &bundle.receipts {
        mhvb.extend_from_slice(r);
    }
    mhvb.extend_from_slice(anchor);
    std::fs::write(out, &mhvb).map_err(|e| format!("write {out}: {e}"))?;

    // [7] HandoffSettle firmado por A; anchor al ledger de A
    let anchor_id = b3(&[anchor]);
    let mut sbody = Vec::new();
    put_u64(handoff_id, &mut sbody);
    sbody.extend_from_slice(&anchor_id);
    put_u32(acu, &mut sbody);
    send_flush(&mut bw, &wire_signed(&TAG_SETTLE, sbody, &key_a)).map_err(|e| e.to_string())?;
    let mut led = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(ledger)
        .map_err(|e| format!("open ledger: {e}"))?;
    writeln!(
        led,
        "{} session={session} handoff={handoff_id} cu={acu} cluster_b={}",
        hex_of(&anchor_id),
        entry.cluster_id
    )
    .map_err(|e| e.to_string())?;
    println!(
        "  [7/7] HandoffSettle firmado; anchor {}… en el ledger de A ({})",
        &hex_of(&anchor_id)[..16],
        ledger
    );
    Ok(())
}

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let mut role = String::new();
    let mut port = 0_u16;
    let mut peers_path = String::new();
    let mut seed_hex = String::new();
    let mut id = 0_u64;
    let mut dir = String::new();
    let mut session = 8_001_u64;
    let mut out = String::from("/tmp/handoff-bundle.mhvb");
    let mut ledger = String::from("/tmp/handoff-ledger-a.log");
    let mut gateway = false;
    let mut i = 1;
    // el rol puede ser posicional (moev-handoff keygen …) o --role keygen
    if i < args.len() && !args[i].starts_with("--") {
        role = args[i].clone();
        i += 1;
    }
    let next_arg = |i: &mut usize, flag: &str| -> Result<String, String> {
        *i += 1;
        args.get(*i)
            .cloned()
            .ok_or_else(|| format!("falta valor para {flag}"))
    };
    while i < args.len() {
        let parsed = match args[i].as_str() {
            "--role" => next_arg(&mut i, "--role").map(|v| role = v),
            "--port" => next_arg(&mut i, "--port").and_then(|v| {
                port = v.parse().map_err(|_| format!("puerto inválido: {v}"))?;
                Ok(())
            }),
            "--peers" => next_arg(&mut i, "--peers").map(|v| peers_path = v),
            "--seed-hex" => next_arg(&mut i, "--seed-hex").map(|v| seed_hex = v),
            "--id" => next_arg(&mut i, "--id").and_then(|v| {
                id = v.parse().map_err(|_| format!("id inválido: {v}"))?;
                Ok(())
            }),
            "--dir" => next_arg(&mut i, "--dir").map(|v| dir = v),
            "--session" => next_arg(&mut i, "--session").and_then(|v| {
                session = v.parse().map_err(|_| format!("session inválida: {v}"))?;
                Ok(())
            }),
            "--out" => next_arg(&mut i, "--out").map(|v| out = v),
            "--ledger" => next_arg(&mut i, "--ledger").map(|v| ledger = v),
            "--gateway" => {
                gateway = true;
                Ok(())
            }
            other => {
                eprintln!("argumento desconocido: {other}");
                return std::process::ExitCode::from(2);
            }
        };
        if let Err(e) = parsed {
            return fail(&e);
        }
        i += 1;
    }
    let res = match role.as_str() {
        "keygen" => role_keygen(&seed_hex),
        "directory" => role_directory(port, &peers_path),
        "cluster" if gateway => {
            let peers = match load_peers(&peers_path) {
                Ok(p) => p,
                Err(e) => return fail(&e),
            };
            let seed = match hex(&seed_hex) {
                Ok(s) => s,
                Err(e) => return fail(&e),
            };
            if seed.len() != 32 {
                return fail("--seed-hex exige 64 hex");
            }
            match role_gateway(
                &peers,
                seed.as_slice().try_into().expect("32"),
                id,
                session,
                &dir,
                &out,
                &ledger,
            ) {
                Ok(()) => {
                    println!("HANDOFF_2CLUSTERS_PASS_TINY (in-process→TCP hecho; modelo TinyMoE, Qwen real = bloqueo de hardware B-7)");
                    Ok(())
                }
                Err(e) => Err(format!("HANDOFF_2CLUSTERS_FAIL: {e}")),
            }
        }
        "cluster" => {
            let peers = match load_peers(&peers_path) {
                Ok(p) => p,
                Err(e) => return fail(&e),
            };
            let seed = match hex(&seed_hex) {
                Ok(s) => s,
                Err(e) => return fail(&e),
            };
            if seed.len() != 32 {
                return fail("--seed-hex exige 64 hex");
            }
            role_cluster_b(&peers, seed.as_slice().try_into().expect("32"))
        }
        "" => Err("sin --role (keygen|directory|cluster)".to_string()),
        other => Err(format!("rol desconocido: {other}")),
    };
    match res {
        Ok(()) => std::process::ExitCode::from(0),
        Err(e) => fail(&e),
    }
}

fn fail(msg: &str) -> std::process::ExitCode {
    eprintln!("ERROR: {msg}");
    std::process::ExitCode::from(1)
}
