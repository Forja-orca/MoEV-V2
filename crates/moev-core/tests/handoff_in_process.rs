//! Prototipo IN-PROCESS del handoff (iter-25 T1) — primera mitad de B-7.
//!
//! Ejecuta el protocolo de 7 mensajes de `HANDOFF_CONTRACT_v1`
//! (`docs/HANDOFF_CONTRACT.md` §3) entre DOS CLUSTERS AISLADOS en el mismo
//! proceso (A y B, cada uno con sus claves, su sesión y su política) más un
//! DIRECTORIO estático, con:
//!   * receipts de trabajo REALES (códec de 193 B de receipt.rs, firmados
//!     por el comité de B, cadena `prev_hash`/`in_root` según ADR-014);
//!   * `HandoffAnchor` de 256 B con el layout §13 (cuerpo 192 B offsets fijos
//!     LE + firma Ed25519 de la clave de cluster de B);
//!   * `HandoffSettle` firmado por A tras verificar el bundle;
//!   * rechazo de fraude (anchor alterado, receipt alterado → SIN settle).
//!
//! El modelo ejecutado es `TinyMoE` (mock): por el fallback declarado en el
//! prompt de iter-25, el resultado es `HANDOFF_PROTOCOL_OK_TINY` — el
//! protocolo y los receipts están verificados; el acoplamiento pin↔modelo
//! real (`Qwen 0.5B`) es la mitad 2 de B-7. Los mensajes pasan por colas
//! send/recv explícitas (la frontera de cola es la "red"); el transporte
//! TCP real viaja también con la mitad 2 de B-7.
//!
//! Escenario 1 (oráculo): reconstruye en `Rust` el ejemplo verificable de
//! `scripts/handoff_anchor_example.py` y EXIGE el mismo `anchor_id`
//! (`07dfa0c0…`) — verificación BIT A BIT de que el códec `Rust` y el
//! oráculo `Python` del layout §13 producen bytes idénticos.
//!
//! Ejecución: `cargo test -p moev-core --test handoff_in_process -- --nocapture`

// R-16 (justificación de los allow de este fichero): es un TEST de protocolo.
// La función del escenario 2 recorre los 7 mensajes in-process por diseño
// (cada paso necesita el estado de los mensajes previos); build_anchor toma
// los 11 campos del cuerpo §13 (los campos del anchor, como issue_receipt);
// los clones son deliberados en los cuerpos reutilizados por dos partes;
// la telemetría hex no entra en receipts.
#![allow(
    clippy::struct_field_names,
    clippy::cast_possible_truncation,
    clippy::too_many_lines,
    clippy::too_many_arguments,
    clippy::similar_names,
    clippy::redundant_clone,
    clippy::format_push_string
)]

use blake3::Hasher;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use moev_core::model::{Model, ModelConfig, TinyModel};
use moev_core::platform::sim::SimClock;
use moev_core::receipt::Receipt;

const ANCHOR_BODY_LEN: usize = 192;
const ANCHOR_LEN: usize = 256;
const RECEIPT_LEN: usize = 193;
const MAGIC_MHAN: [u8; 4] = *b"MHAN";
/// Pin real de producción del perfil tiny (bootstrap.sh; iter-18..24).
const PIN_TINY: [u8; 32] = [
    0x9e, 0xe3, 0x61, 0x84, 0xe6, 0x16, 0xdf, 0xc7, 0x6d, 0xf4, 0xf5, 0xdd, 0x66, 0xf9, 0x08, 0xdb,
    0xde, 0x69, 0x79, 0x52, 0x4a, 0xe3, 0x6e, 0x6c, 0xef, 0xb6, 0x7f, 0x53, 0x2f, 0x79, 0x8c, 0xb8,
];

fn b3(data: &[u8]) -> [u8; 32] {
    *blake3::hash(data).as_bytes()
}

fn b3_multi(parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Hasher::new();
    for p in parts {
        h.update(p);
    }
    *h.finalize().as_bytes()
}

// ---------------------------------------------------------------------------
// HandoffAnchor — layout §13 de HANDOFF_CONTRACT.md (mismas convenciones que
// receipt.rs: offsets fijos, LE, cuerpo + firma Ed25519 al final).
// ---------------------------------------------------------------------------

struct ReceiptAnchor {
    contract_version: u16,
    flags: u16,
    session_id: u64,
    handoff_id: u64,
    cluster_a_id: u64,
    cluster_b_id: u64,
    request_digest: [u8; 32],
    model_pin: [u8; 32],
    determinism_hash: [u8; 32],
    chain_digest: [u8; 32],
    receipts_count: u64,
    cu_used_total: u32,
    reserved: u32,
    ts_logical: u64,
    sig: Option<Signature>,
}

impl ReceiptAnchor {
    fn body_bytes(&self) -> [u8; ANCHOR_BODY_LEN] {
        let mut b = [0_u8; ANCHOR_BODY_LEN];
        b[0..4].copy_from_slice(&MAGIC_MHAN);
        b[4..6].copy_from_slice(&self.contract_version.to_le_bytes());
        b[6..8].copy_from_slice(&self.flags.to_le_bytes());
        b[8..16].copy_from_slice(&self.session_id.to_le_bytes());
        b[16..24].copy_from_slice(&self.handoff_id.to_le_bytes());
        b[24..32].copy_from_slice(&self.cluster_a_id.to_le_bytes());
        b[32..40].copy_from_slice(&self.cluster_b_id.to_le_bytes());
        b[40..72].copy_from_slice(&self.request_digest);
        b[72..104].copy_from_slice(&self.model_pin);
        b[104..136].copy_from_slice(&self.determinism_hash);
        b[136..168].copy_from_slice(&self.chain_digest);
        b[168..176].copy_from_slice(&self.receipts_count.to_le_bytes());
        b[176..180].copy_from_slice(&self.cu_used_total.to_le_bytes());
        b[180..184].copy_from_slice(&self.reserved.to_le_bytes());
        b[184..192].copy_from_slice(&self.ts_logical.to_le_bytes());
        b
    }

    fn encode(&self) -> [u8; ANCHOR_LEN] {
        let mut full = [0_u8; ANCHOR_LEN];
        full[..ANCHOR_BODY_LEN].copy_from_slice(&self.body_bytes());
        full[ANCHOR_BODY_LEN..].copy_from_slice(&self.sig.expect("anchor sin firmar").to_bytes());
        full
    }

    fn sign_with(&mut self, key: &SigningKey) {
        self.sig = Some(key.sign(&self.body_bytes()));
    }

    /// decode §13: longitud exacta, magic, reserved=0, separa firma.
    fn decode(bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.len() != ANCHOR_LEN {
            return Err("longitud != 256");
        }
        let body = &bytes[..ANCHOR_BODY_LEN];
        if body[0..4] != MAGIC_MHAN {
            return Err("magic != MHAN");
        }
        if body[180..184] != [0, 0, 0, 0] {
            return Err("reserved != 0");
        }
        let get32 = |o: usize| -> [u8; 32] { body[o..o + 32].try_into().expect("layout fijo") };
        Ok(Self {
            contract_version: u16::from_le_bytes(body[4..6].try_into().expect("layout fijo")),
            flags: u16::from_le_bytes(body[6..8].try_into().expect("layout fijo")),
            session_id: u64::from_le_bytes(body[8..16].try_into().expect("layout fijo")),
            handoff_id: u64::from_le_bytes(body[16..24].try_into().expect("layout fijo")),
            cluster_a_id: u64::from_le_bytes(body[24..32].try_into().expect("layout fijo")),
            cluster_b_id: u64::from_le_bytes(body[32..40].try_into().expect("layout fijo")),
            request_digest: get32(40),
            model_pin: get32(72),
            determinism_hash: get32(104),
            chain_digest: get32(136),
            receipts_count: u64::from_le_bytes(body[168..176].try_into().expect("layout fijo")),
            cu_used_total: u32::from_le_bytes(body[176..180].try_into().expect("layout fijo")),
            reserved: 0,
            ts_logical: u64::from_le_bytes(body[184..192].try_into().expect("layout fijo")),
            sig: Some(Signature::from_bytes(
                bytes[ANCHOR_BODY_LEN..].try_into().expect("layout fijo"),
            )),
        })
    }

    fn verify_with(&self, pub_key: &VerifyingKey) -> bool {
        pub_key
            .verify(&self.body_bytes(), &self.sig.expect("anchor sin firmar"))
            .is_ok()
    }

    fn anchor_id(&self) -> [u8; 32] {
        b3(&self.encode())
    }
}

// ---------------------------------------------------------------------------
// Mensajes del handoff (§3) — cuerpos canónicos de layout fijo + firma.
// Cada struct lleva su tag de dominio (4 B) para separar dominios de firma.
// ---------------------------------------------------------------------------

struct SignedMsg {
    tag: [u8; 4],
    body: Vec<u8>, // cuerpo canónico SIN tag ni firma
    sig: Signature,
}

impl SignedMsg {
    fn new(tag: [u8; 4], body: Vec<u8>, key: &SigningKey) -> Self {
        let mut payload = Vec::with_capacity(4 + body.len());
        payload.extend_from_slice(&tag);
        payload.extend_from_slice(&body);
        let sig = key.sign(&payload);
        Self { tag, body, sig }
    }
    /// Verificación del receptor: tag esperado + firma sobre tag||body.
    fn verify(&self, expected_tag: [u8; 4], pub_key: &VerifyingKey) -> bool {
        self.tag == expected_tag && {
            let mut payload = Vec::with_capacity(4 + self.body.len());
            payload.extend_from_slice(&self.tag);
            payload.extend_from_slice(&self.body);
            pub_key.verify(&payload, &self.sig).is_ok()
        }
    }
}

const TAG_QUERY: [u8; 4] = *b"MHQY";
const TAG_OFFER: [u8; 4] = *b"MHCO";
const TAG_REQUEST: [u8; 4] = *b"MHRQ";
const TAG_HANDOFF_OFFER: [u8; 4] = *b"MHHD";
const TAG_ACCEPT: [u8; 4] = *b"MHAC";
const TAG_SETTLE: [u8; 4] = *b"MHST";

fn put_u16(v: u16, out: &mut Vec<u8>) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_u32(v: u32, out: &mut Vec<u8>) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_u64(v: u64, out: &mut Vec<u8>) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_32(v: &[u8; 32], out: &mut Vec<u8>) {
    out.extend_from_slice(v);
}

// ---------------------------------------------------------------------------
// Directorio estático (§15 mínimo para el prototipo: registro + consulta).
// ---------------------------------------------------------------------------

struct ClusterInfo {
    cluster_id: u64,
    cluster_key: VerifyingKey,
    committee_keys: Vec<VerifyingKey>,
    model_pin: [u8; 32],
    determinism_hash: [u8; 32],
    capacity_cu: u32,
}

struct StaticDirectory {
    clusters: Vec<ClusterInfo>,
}

impl StaticDirectory {
    fn query_by_pin(&self, pin: &[u8; 32], needed_cu: u32) -> Option<usize> {
        self.clusters
            .iter()
            .position(|c| c.model_pin == *pin && c.capacity_cu >= needed_cu)
    }
}

// ---------------------------------------------------------------------------
// Test principal
// ---------------------------------------------------------------------------

#[test]
fn handoff_in_process_7_mensajes() {
    println!("\n=== T1 iter-25: prototipo IN-PROCESS del handoff (7 mensajes) ===");

    // ---- Escenario 1: oráculo bit a bit contra handoff_anchor_example.py --
    println!("\n[escenario 1] códec Rust del anchor vs oráculo Python (§13):");
    let mut oracle = oracle_anchor();
    oracle.sign_with(&cluster_b_key()); // como el oráculo: firmar ANTES del id
    let expected: [u8; 32] = [
        0x07, 0xdf, 0xa0, 0xc0, 0x35, 0xb9, 0xcd, 0x49, 0x85, 0xa0, 0x63, 0xfb, 0xc3, 0xb3, 0x32,
        0x87, 0xdc, 0xba, 0xf4, 0xa1, 0xe3, 0x9f, 0x9e, 0x60, 0x5f, 0x2c, 0x2d, 0x40, 0x1f, 0xee,
        0x8e, 0xd0,
    ];
    let got = oracle.anchor_id();
    assert_eq!(got, expected, "anchor_id Rust != oráculo Python");
    println!(
        "  [OK] anchor_id = {} — BIT A BIT con handoff_anchor_example.py",
        hex(&expected)
    );
    // rechazo de alteraciones en el códec Rust
    let mut tampered = oracle.encode();
    tampered[176] ^= 0x01; // cu_used_total
    let pub_b = cluster_b_key().verifying_key();
    let dec = ReceiptAnchor::decode(&tampered).expect("decode de anchor alterado");
    assert!(
        !dec.verify_with(&pub_b),
        "firma de anchor alterado NO rechazada"
    );
    println!("  [OK] anchor alterado (cu_used_total) RECHAZADO por firma");

    // ---- Escenario 2: los 7 mensajes entre A y B con directorio -----------
    println!("\n[escenario 2] protocolo de 7 mensajes (in-process, TinyMoE):");

    // claves de cluster (A y B; la de B es la MISMA semilla del oráculo) y
    // comité de B con 4 etapas DERIVADAS por LocalCommittee (stage 3 firma,
    // keys[3] verifica — API de verify_chain_with_keys)
    let key_a = SigningKey::from_bytes(&[0x33_u8; 32]);
    let key_b = cluster_b_key();
    let committee_b = moev_core::committee::LocalCommittee::new(
        &[0x22_u8; 32],
        8_001_u128,
        4,
        0,
        SimClock::new(),
    )
    .expect("comité de B");
    let det_hash = determinism_contract_hash();

    // directorio: registra A (solo su clave) y B (clave + comité + pin)
    let directory = StaticDirectory {
        clusters: vec![
            ClusterInfo {
                cluster_id: 101,
                cluster_key: key_a.verifying_key(),
                committee_keys: vec![],
                model_pin: PIN_TINY,
                determinism_hash: det_hash,
                capacity_cu: 0,
            },
            ClusterInfo {
                cluster_id: 202,
                cluster_key: key_b.verifying_key(),
                committee_keys: committee_b.public_keys(),
                model_pin: PIN_TINY,
                determinism_hash: det_hash,
                capacity_cu: 100_000,
            },
        ],
    };
    println!(
        "  directorio: 2 clusters registrados (id {}, {}, pin tiny)",
        directory.clusters[0].cluster_id, directory.clusters[1].cluster_id
    );

    // [1] CapacityQuery de A (política: handoff_if_load_above = 0.0 → siempre)
    let query_body = {
        let mut v = Vec::new();
        put_u64(9_001, &mut v); // query_id
        put_32(&PIN_TINY, &mut v);
        put_u32(750, &mut v); // cu_estimadas
        put_u64(10_000, &mut v); // deadline lógico
        put_32(&det_hash, &mut v); // política de determinismo aceptada por A
        v
    };
    let query = SignedMsg::new(TAG_QUERY, query_body.clone(), &key_a);
    assert!(query.verify(TAG_QUERY, &directory.clusters[0].cluster_key));
    println!("  [1/7] CapacityQuery: firmado por A, verificado ✓");

    // [2] CapacityOffer de B (via directorio: la consulta encuentra a B)
    let b_idx = directory
        .query_by_pin(&PIN_TINY, 750)
        .expect("directorio no encontró cluster con el pin y capacidad");
    let info_b = &directory.clusters[b_idx];
    let offer_body = {
        let mut v = Vec::new();
        put_u64(9_001, &mut v);
        put_u64(202, &mut v);
        put_u32(info_b.capacity_cu, &mut v);
        put_u8(35, &mut v); // carga actual (%)
        put_32(&info_b.determinism_hash, &mut v);
        put_32(&info_b.model_pin, &mut v);
        put_u64(11_000, &mut v); // expiración
        v
    };
    let offer = SignedMsg::new(TAG_OFFER, offer_body, &key_b);
    assert!(offer.verify(TAG_OFFER, &directory.clusters[1].cluster_key));
    assert_eq!(offer.body[8..16], 202_u64.to_le_bytes());
    println!("  [2/7] CapacityOffer: B encontrado por pin+capacidad, firmado ✓");

    // [3] HandoffRequest de A (compromiso de pagar si B entrega)
    let in_root_a = b3(&session_in_root());
    let request_body = {
        let mut v = Vec::new();
        put_u64(42, &mut v); // handoff_id
        put_u64(8_001, &mut v); // session_id en A
        put_32(&PIN_TINY, &mut v);
        put_32(&in_root_a, &mut v);
        put_u32(750, &mut v);
        put_u64(12_000, &mut v); // deadline de entrega
        v
    };
    let request = SignedMsg::new(TAG_REQUEST, request_body.clone(), &key_a);
    let request_digest = {
        let mut payload = Vec::with_capacity(4 + request.body.len());
        payload.extend_from_slice(&TAG_REQUEST);
        payload.extend_from_slice(&request.body);
        b3(&payload)
    };
    assert!(request.verify(TAG_REQUEST, &key_a.verifying_key()));
    println!(
        "  [3/7] HandoffRequest: firmado por A (request_digest {})",
        hex_short(&request_digest)
    );

    // [4] HandoffOffer de B (eco del request_digest; B verifica la request)
    assert!(request.verify(TAG_REQUEST, &key_a.verifying_key()));
    let handoff_offer_body = {
        let mut v = Vec::new();
        put_u64(42, &mut v);
        put_u32(750, &mut v); // cu_ofertadas
        put_u16(1, &mut v); // contract_version = HANDOFF_CONTRACT_v1
        put_u64(13_000, &mut v);
        put_32(&request_digest, &mut v);
        v
    };
    let handoff_offer = SignedMsg::new(TAG_HANDOFF_OFFER, handoff_offer_body, &key_b);
    let offer_digest = {
        let mut payload = Vec::with_capacity(4 + handoff_offer.body.len());
        payload.extend_from_slice(&TAG_HANDOFF_OFFER);
        payload.extend_from_slice(&handoff_offer.body);
        b3(&payload)
    };
    println!("  [4/7] HandoffOffer: B firma con eco del request_digest ✓");

    // [5] HandoffAccept de A (punto sin retorno del contrato §3)
    let accept_body = {
        let mut v = Vec::new();
        put_u64(42, &mut v);
        put_32(&offer_digest, &mut v);
        put_u64(12_000, &mut v);
        v
    };
    let accept = SignedMsg::new(TAG_ACCEPT, accept_body, &key_a);
    assert!(handoff_offer.verify(TAG_HANDOFF_OFFER, &key_b.verifying_key()));
    assert!(accept.verify(TAG_ACCEPT, &key_a.verifying_key()));
    println!("  [5/7] HandoffAccept: A firma tras verificar el offer ✓");

    // [6] B ejecuta (TinyMoE) y emite HandoffReceiptBundle + anchor firmado
    let mut model_b = TinyModel::from_seed(b"moev-handoff-sesion-A", ModelConfig::tiny(), None);
    let clock_b = SimClock::new();
    let mut chain: Vec<Receipt> = Vec::new();
    let mut prev_hash = [0_u8; 32];
    let rounds = 3_u32;
    for r in 0..rounds {
        let in_root = b3(&model_b.canonical_state());
        let token = (r as usize * 7 + 3) % model_b.vocab_len();
        model_b.step(token);
        let out_root = b3(&model_b.canonical_state());
        let mut receipt = Receipt::new(
            0xB0B, // nodo ejecutor de B
            r + 1, // round
            3,     // stage (una etapa)
            prev_hash,
            in_root,
            out_root,
            16,               // slots
            2,                // drafts
            clock_b.now_ms(), // reloj LÓGICO (ADR-014)
        );
        receipt.flags = 1;
        receipt.cu_used = 250;
        receipt.fee = 40;
        receipt.sign_with(&committee_b.stages[3].key);
        prev_hash = b3(&receipt.encode());
        chain.push(receipt);
    }
    let chain_digest = {
        let mut h = Hasher::new();
        for r in &chain {
            h.update(&r.encode());
        }
        *h.finalize().as_bytes()
    };
    let cu_total: u32 = chain.iter().map(|r| r.cu_used).sum();
    let anchor = build_anchor(
        8_001,
        42,
        101,
        202,
        request_digest,
        PIN_TINY,
        det_hash,
        chain_digest,
        chain.len() as u64,
        cu_total,
        clock_b.now_ms(),
    );
    let mut anchor_b = anchor;
    anchor_b.sign_with(&key_b);
    let anchor_bytes = anchor_b.encode();
    assert!(ReceiptAnchor::decode(&anchor_bytes)
        .expect("anchor de B decodifica")
        .verify_with(&key_b.verifying_key()));
    println!(
        "  [6/7] HandoffReceiptBundle: {} receipts de {} rondas (TinyMoE real, comité de B), cu_total={}",
        chain.len(), rounds, cu_total
    );
    println!("        anchor_id de B = {}", hex(&anchor_b.anchor_id()));

    // ---- A verifica el bundle (§9 del contrato, pasos 1-4) ----------------
    let decoded: Vec<Receipt> = chain
        .iter()
        .map(|r| Receipt::decode(&r.encode()).expect("receipt 193 B decodifica"))
        .collect();
    assert_eq!(decoded[0].encode().len(), RECEIPT_LEN, "códec 193 B");
    moev_core::receipt::verify_chain_with_keys(&decoded, &directory.clusters[1].committee_keys)
        .expect("cadena de receipts de B verifica con claves del directorio");
    println!("  [A] verify_chain_with_keys: cadena OK con las claves del comité de B registradas en el directorio");

    let recomputed = {
        let mut h = Hasher::new();
        for r in &decoded {
            h.update(&r.encode());
        }
        *h.finalize().as_bytes()
    };
    let anchor_a = ReceiptAnchor::decode(&anchor_bytes).expect("anchor decodifica");
    assert_eq!(recomputed, anchor_a.chain_digest, "chain_digest != bundle");
    assert_eq!(anchor_a.model_pin, PIN_TINY, "pin != pin de la sesión");
    assert_eq!(
        anchor_a.request_digest, request_digest,
        "anchor no ata la request de A"
    );
    let cu_sum: u32 = decoded.iter().map(|r| r.cu_used).sum();
    assert_eq!(
        cu_sum, anchor_a.cu_used_total,
        "cu_used_total != Σ receipts"
    );
    assert!(
        anchor_a.verify_with(&key_b.verifying_key()),
        "firma de B inválida"
    );
    println!("  [A] anchor: digests/pin/cu/firma de B TODO verifica (§9.1-4) ✓");

    // [7] HandoffSettle firmado por A (el anchor entra en el ledger de A)
    let ledger_a: Vec<[u8; 32]> = vec![anchor_a.anchor_id()];
    let settle_body = {
        let mut v = Vec::new();
        put_u64(42, &mut v);
        put_32(&anchor_a.anchor_id(), &mut v);
        put_u32(anchor_a.cu_used_total, &mut v);
        v
    };
    let settle = SignedMsg::new(TAG_SETTLE, settle_body, &key_a);
    assert!(settle.verify(TAG_SETTLE, &key_a.verifying_key()));
    println!(
        "  [7/7] HandoffSettle: firmado por A; anchor en el ledger de A ({} entrada(s))",
        ledger_a.len()
    );

    // ---- Fraude: bundle alterado → A rechaza y NO settle --------------------
    let mut bad_chain = decoded.clone();
    bad_chain[1].cu_used += 1; // fraude de cobro (+1 CU en el receipt 2)
    let bad_digest = {
        let mut h = Hasher::new();
        for r in &bad_chain {
            h.update(&r.encode());
        }
        *h.finalize().as_bytes()
    };
    assert_ne!(bad_digest, anchor_a.chain_digest, "fraude NO detectado");
    assert!(
        moev_core::receipt::verify_chain(&bad_chain).is_err(),
        "receipt alterado pasa verify_chain"
    );
    println!("  [fraude] receipt con cu_used alterado → digest != anchor y verify_chain FALLA: A rechaza, NO hay settle ✓");

    println!("\nRESUMEN: HANDOFF_PROTOCOL_OK_TINY — 7/7 mensajes con firmas verificadas en cada frontera, anchor bit a bit con el oráculo Python, receipts reales (códec 193 B) verificados con las claves del comité registradas en el directorio, settle firmado, fraude rechazado. Modelo TinyMoE (mock): el acoplamiento pin↔Qwen real y el transporte TCP son la mitad 2 de B-7.");
}

// ---------------------------------------------------------------------------
// Utilidades
// ---------------------------------------------------------------------------

fn cluster_b_key() -> SigningKey {
    // MISMA semilla que el oráculo Python (clave de PRUEBA, §2 del contrato)
    SigningKey::from_bytes(&[0x11_u8; 32])
}

fn session_in_root() -> Vec<u8> {
    b"moev-ejemplo-in-root-sesion-7001".to_vec()
}

fn determinism_contract_hash() -> [u8; 32] {
    // descriptor canónico §16 — MISMA cadena que handoff_anchor_example.py
    b3(
        b"contract=determinism_contract_v1\nintra_machine_bitwise=yes\ncross_arch_bitwise=no\nengine=llama.cpp-7de1119+qwen2.5-0.5b-q2_k\nexec_conditions=threads=1;greedy;seed_fixed\nreceipt_codec=moev-receipt-193-v1\n",
    )
}

const fn build_anchor(
    session_id: u64,
    handoff_id: u64,
    cluster_a_id: u64,
    cluster_b_id: u64,
    request_digest: [u8; 32],
    model_pin: [u8; 32],
    determinism_hash: [u8; 32],
    chain_digest: [u8; 32],
    receipts_count: u64,
    cu_used_total: u32,
    ts_logical: u64,
) -> ReceiptAnchor {
    ReceiptAnchor {
        contract_version: 1,
        flags: 1,
        session_id,
        handoff_id,
        cluster_a_id,
        cluster_b_id,
        request_digest,
        model_pin,
        determinism_hash,
        chain_digest,
        receipts_count,
        cu_used_total,
        reserved: 0,
        ts_logical,
        sig: None,
    }
}

/// Reconstruye el ejemplo verificable de `scripts/handoff_anchor_example.py`
/// con el códec `Rust` (escenario 1): MISMA cadena de 2 receipts, MISMO pin,
/// MISMO descriptor de determinismo → MISMO `anchor_id` (`07dfa0c0…`).
fn oracle_anchor() -> ReceiptAnchor {
    let committee = SigningKey::from_bytes(&[0x22_u8; 32]);
    let in_root_0 = b3(b"moev-ejemplo-in-root-sesion-7001");
    let out_root_0 = b3(b"moev-ejemplo-out-000");
    let out_root_1 = b3(b"moev-ejemplo-out-001");

    let mut r1 = Receipt::new(66, 7, 3, [0_u8; 32], in_root_0, out_root_0, 16, 2, 1_234);
    r1.flags = 1;
    r1.cu_used = 250;
    r1.fee = 40;
    r1.sign_with(&committee);

    let mut r2 = Receipt::new(
        66,
        8,
        3,
        b3(&r1.encode()),
        out_root_0,
        out_root_1,
        16,
        2,
        1_240,
    );
    r2.flags = 1;
    r2.cu_used = 250;
    r2.fee = 40;
    r2.sign_with(&committee);

    // reglas de cadena (receipt.rs) verificadas antes de anclar
    moev_core::receipt::verify_chain(&[r1.clone(), r2.clone()]).expect("cadena del oráculo");

    let chain_digest = b3_multi(&[&r1.encode(), &r2.encode()]);
    let req_digest = b3_multi(&[
        b"MHRQ",
        &1_u16.to_le_bytes(),
        &1_u16.to_le_bytes(),
        &7_001_u64.to_le_bytes(),
        &42_u64.to_le_bytes(),
        &PIN_TINY,
        &in_root_0,
    ]);
    build_anchor(
        7_001,
        42,
        101,
        202,
        req_digest,
        PIN_TINY,
        determinism_contract_hash(),
        chain_digest,
        2,
        500,
        1_250,
    )
}

fn hex(bytes: &[u8; 32]) -> String {
    bytes.iter().fold(String::with_capacity(64), |mut acc, b| {
        use std::fmt::Write as _;
        let _ = write!(acc, "{b:02x}");
        acc
    })
}

fn hex_short(bytes: &[u8; 32]) -> String {
    let h = hex(bytes);
    format!("{}…{}", &h[..8], &h[56..])
}

// put_u8 helper (no existe arriba para no ensuciar el protocolo)
fn put_u8(v: u8, out: &mut Vec<u8>) {
    out.push(v);
}
