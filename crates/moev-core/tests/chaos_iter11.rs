//! CAOS iter-11 — escenarios 11, 12 y 17 (integridad de receipts/sesiones).
//!
//! Ejecutar: cargo test -p moev-core --test chaos_iter11 -- --nocapture

use ed25519_dalek::Signer;
use moev_core::anchor::{session_anchor_key, ChainAnchor};
use moev_core::committee::LocalCommittee;
use moev_core::model::{Model, ModelConfig};
use moev_core::platform::sim::SimClock;
use moev_core::receipt::{verify_chain, verify_chain_with_keys, Receipt};
use moev_core::verify::SpeculativeSession;

fn seed_para(tag: &str) -> [u8; 32] {
    blake3::hash(tag.as_bytes()).into()
}

fn cadena_sesion(tag: &str) -> (Vec<Receipt>, Vec<ed25519_dalek::VerifyingKey>) {
    let seed = seed_para(tag);
    let h = *blake3::hash(format!("{tag}-sid").as_bytes()).as_bytes();
    let sid = u128::from_le_bytes(h[..16].try_into().expect("16 bytes"));
    let committee = LocalCommittee::new(&seed, sid, 2, 0, SimClock::new()).expect("comité");
    let claves_publicas = committee.public_keys();
    let draft = Model::from_seed(&seed, ModelConfig::tiny(), Some(6));
    let mut session = SpeculativeSession::new(sid, committee, draft, 4, 3);
    session.run_until(8).expect("sesión");
    let chain: Vec<Receipt> = session
        .rounds()
        .iter()
        .flat_map(|r| r.receipts.iter().cloned())
        .collect();
    let key = session_anchor_key(&seed);
    let _key_usada_en_orden = key;
    (chain, claves_publicas)
}

fn clave_de_etapa(seed: &[u8], stage: usize) -> ed25519_dalek::SigningKey {
    let mut input = Vec::with_capacity(seed.len() + 16);
    input.extend_from_slice(b"stage-key:");
    input.extend_from_slice(seed);
    input.extend_from_slice(&(stage as u64).to_le_bytes());
    ed25519_dalek::SigningKey::from_bytes(&blake3::hash(&input).into())
}

/// CAOS 11 — receipt replay CROSS-SESSION: los receipts de la sesión A
/// reenviados como si fueran de la sesión B. El binding es criptográfico:
/// los receipts se firman con claves de etapa derivadas del seed de SU
/// sesión → el verificador de B los rechaza (BadSignature).
#[test]
fn chaos_receipt_replay_cross_session() {
    let (cadena_a, _vks_a) = cadena_sesion("caos11-A");
    let seed_b = seed_para("caos11-B");
    // Verificador de la sesión B: claves de etapa de B para TODAS las etapas.
    let claves_b: Vec<ed25519_dalek::SigningKey> =
        (0..4usize).map(|s| clave_de_etapa(&seed_b, s)).collect();
    let vks_b: Vec<ed25519_dalek::VerifyingKey> = claves_b
        .iter()
        .map(ed25519_dalek::SigningKey::verifying_key)
        .collect();
    let veredicto = verify_chain_with_keys(&cadena_a, &vks_b);
    println!(
        "CHAOS_SCENARIO name=receipt_replay_cross_session inyeccion=cadena_A_como_sesion_B detectado={} accion=rechazo({veredicto:?})",
        veredicto.is_err()
    );
    assert!(
        veredicto.is_err(),
        "los receipts de A no deben verificar con claves de B"
    );
    println!("CHAOS_RESULT 11 receipt_replay_cross_session=DETECTADO");
}

/// CAOS 12 — ChainAnchor mismatch: un ancla cuyo root comprometido NO es el
/// root de la cadena (atacante re-ancla con SU clave).
#[test]
fn chaos_anchor_root_mismatch() {
    let (chain, _vks) = cadena_sesion("caos12");
    let key_atacante = session_anchor_key(&seed_para("caos12-atacante"));
    let h12 = *blake3::hash(b"caos12-sid").as_bytes();
    let sid12 = u128::from_le_bytes(h12[..16].try_into().expect("16 bytes"));
    let mut anchor_falsa = ChainAnchor::issue(sid12, &chain, &key_atacante);
    anchor_falsa.final_root = *blake3::hash(b"root-falso").as_bytes();
    anchor_falsa.sig = key_atacante.sign(&anchor_falsa.to_be_signed()).to_bytes();
    let r = anchor_falsa.verify(&chain, &key_atacante.verifying_key());
    let d = matches!(r, Err(moev_core::anchor::AnchorError::RootMismatch));
    println!(
        "CHAOS_SCENARIO name=chain_anchor_mismatch inyeccion=root_falso_re-firmado detectado={} accion=rechazo({r:?}) nota=la firma del atacante ES válida: solo el root de la cadena real pasa",
        d
    );
    assert!(
        d,
        "un anchor con root ajeno debe rechazarse por RootMismatch"
    );
    println!("CHAOS_RESULT 12 chain_anchor_mismatch=DETECTADO");
}

/// CAOS 17 — receipt signature malleability: se altera UN byte de la firma
/// ed25519 de un receipt intermedio → rechazo estricto (ed25519-dalek).
#[test]
fn chaos_receipt_sig_malleability() {
    let (chain, vks) = cadena_sesion("caos17");
    assert!(verify_chain(&chain).is_ok(), "cadena base sana");
    assert!(
        verify_chain_with_keys(&chain, &vks).is_ok(),
        "firmas base sanas"
    );
    // La cadena cubre las firmas en prev_hash (BLAKE3 del receipt completo
    // codificado): alterar un receipt INTERMEDIO rompe prev_hash del
    // siguiente (BrokenChain — tamper-evident por dos vías). Para ejercitar
    // el rechazo ESTRICTO de ed25519-dalek (el objetivo del escenario) se
    // altera la firma del ÚLTIMO receipt, que ningún prev_hash cubre.
    let mut c = chain.clone();
    let ultimo = c.len() - 1;
    let mut full = [0u8; moev_core::receipt::RECEIPT_LEN];
    full[..moev_core::receipt::RECEIPT_BODY_LEN]
        .copy_from_slice(&c[ultimo].encode()[..moev_core::receipt::RECEIPT_BODY_LEN]);
    let mut sig = c[ultimo].sig.to_bytes();
    sig[31] ^= 0x01; // malleability: s alterado
    full[moev_core::receipt::RECEIPT_BODY_LEN..].copy_from_slice(&sig);
    c[ultimo] = Receipt::decode(&full).expect("layout");
    let r = verify_chain_with_keys(&c, &vks);
    let d = matches!(r, Err(moev_core::error::CoreError::BadSignature));
    println!(
        "CHAOS_SCENARIO name=receipt_sig_malleability inyeccion=s_alterado_1_byte_ultimo_receipt detectado={} accion=rechazo({r:?}) nota=intermedio tambien cae por prev_hash(BrokenChain): la cadena cubre las firmas",
        d
    );
    assert!(
        d,
        "ed25519-dalek debe rechazar la firma alterada estrictamente"
    );
    println!("CHAOS_RESULT 17 receipt_sig_malleability=DETECTADO");
}
