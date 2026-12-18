//! CAOS iter-11 — escenario 13: spoofing de ASN por `node_id`. Sin reverse-DNS
//! en el sandbox, la detección LOCAL es la coherencia por identidad: el
//! mismo `node_id` que re-anuncia un ASN distinto al visto → rechazo.
//! (Validación externa del ASN = S-54, NO COMPROBADO.)

// D-19 (iter-18): allow JUSTIFICADO — el PRNG del caos trunca u64→u8 a propósito
// (los bytes del IP y de la firma son derivados del estado, no valores reales)
#![allow(clippy::cast_possible_truncation)]

use moev_dht::admission::{mine_nonce, AdmissionError, AdmissionPolicy};
use moev_dht::{NodeId, RoutingTable};
use moev_net::profile::NodeProfile;

#[test]
fn chaos_asn_spoof_por_node_id() {
    let vid: [u8; 32] = blake3::hash(b"caos13-victim").as_bytes().to_owned();
    let victim = NodeId::from_public_key(&vid);
    let mut table = RoutingTable::new(victim);
    let policy = AdmissionPolicy::default();

    let pk: [u8; 32] = blake3::hash(b"caos13-nodo").as_bytes().to_owned();
    let id = NodeId::from_public_key(&pk);
    let mut prof = NodeProfile {
        node_id: id.as_bytes().to_vec(),
        hardware: 0,
        vram_gb: 8,
        rtt_ms: 10,
        tiers: vec![],
        reliability: 50,
        verified_stages: 1,
        asn: 1234,
    };
    let nonce = mine_nonce(&prof.node_id, policy.pow_bits, 64).expect("pow");
    assert!(table
        .insert_admitted(prof.clone(), nonce, &policy)
        .unwrap_or(false));

    // El atacante RE-ANUNCIA el mismo node_id con un ASN falsificado.
    prof.asn = 9999;
    let r = table.insert_admitted(prof, nonce, &policy);
    let d = matches!(
        r,
        Err(AdmissionError::AsnMismatch {
            seen: 1234,
            claimed: 9999
        })
    );
    println!(
        "CHAOS_SCENARIO name=asn_spoof inyeccion=mismo_node_id_con_asn_9999 detectado={d} accion=rechazo({r:?}) nota=validacion_externa_reverse_dns=S-54_NO_COMPROBADO"
    );
    assert!(d, "el spoofing de ASN del mismo node_id debe detectarse");
    println!("CHAOS_RESULT 13 asn_spoof=DETECTADO(reverse_dns=NO_COMPROBADO,S-54)");
}

/// T8 (iter-12) — attestación de ASN: coherencia (fuente externa fake),
/// spoofing, frescura, tampering y `node_id` mismatch.
mod t8_attestation {
    use ed25519_dalek::{Signer, SigningKey};
    use moev_dht::attestation::{AsnAttestation, AttestationError, ATTESTATION_FRESH_MS};

    fn key(b: u8) -> SigningKey {
        SigningKey::from_bytes(&[b; 32])
    }

    const IP_EGRESO: [u8; 4] = [47, 57, 232, 232]; // AS45102 real (ipinfo)
    const ASN_REAL: u32 = 45_102;

    #[test]
    fn t8_attestation_coherente() {
        let a = AsnAttestation::issue(ASN_REAL, IP_EGRESO, 10_000, &key(1));
        let vk = key(1).verifying_key();
        let r = a.verify(&vk, 20_000, |_| Some(ASN_REAL));
        println!("T8_ATTESTATION coherente={r:?}");
        assert!(r.is_ok());
    }

    #[test]
    fn t8_attestation_spoof_detectado() {
        // el nodo FIRMA un ASN distinto al de la fuente externa
        let a = AsnAttestation::issue(64_459, IP_EGRESO, 10_000, &key(1));
        let vk = key(1).verifying_key();
        let r = a.verify(&vk, 20_000, |_| Some(ASN_REAL));
        let d = matches!(
            r,
            Err(AttestationError::AsnSpoof {
                claimed: 64_459,
                actual: ASN_REAL
            })
        );
        println!("T8_ATTESTATION spoof_detectado={d} ({r:?})");
        assert!(d, "la incoherencia firma vs fuente externa debe detectarse");
    }

    #[test]
    fn t8_attestation_stale() {
        let a = AsnAttestation::issue(ASN_REAL, IP_EGRESO, 0, &key(1));
        let vk = key(1).verifying_key();
        let now = ATTESTATION_FRESH_MS + 1;
        let r = a.verify(&vk, now, |_| Some(ASN_REAL));
        assert!(matches!(r, Err(AttestationError::Stale { .. })));
    }

    #[test]
    fn t8_attestation_tampered_y_nodeid() {
        let a = AsnAttestation::issue(ASN_REAL, IP_EGRESO, 10_000, &key(1));
        let mut b = a;
        b.sig[0] ^= 0x80;
        let vk = key(1).verifying_key();
        assert!(matches!(
            b.verify(&vk, 20_000, |_| Some(ASN_REAL)),
            Err(AttestationError::BadSignature)
        ));
        // node_id re-anotado y re-firmado por el ATACANTE con SU clave:
        // la firma es válida, pero el node_id firmado no coincide con la
        // clave verificadora → NodeIdMismatch (el orden sig-first hace que
        // una attestación ajena SIN re-firmar dé BadSignature, más segura).
        let vk2 = key(2).verifying_key();
        let mut c = AsnAttestation::issue(ASN_REAL, IP_EGRESO, 10_000, &key(2));
        c.node_id = blake3::hash(key(1).verifying_key().as_bytes()).into();
        c.sig = key(2).sign(&c.to_be_signed()).to_bytes();
        assert!(matches!(
            c.verify(&vk2, 20_000, |_| Some(ASN_REAL)),
            Err(AttestationError::NodeIdMismatch)
        ));
    }

    /// Fuzz estructural: 100k attestaciones con firma basura (LCG) — verify
    /// devuelve Err o Ok, NUNCA panic. 10⁵ por coste de ed25519 (~10 s
    /// release); el fuzz 10⁶ completo es para el parser `decode_strict`.
    /// Bajo Miri se reduce a 1k (S-35: la seguridad de memoria se valida en
    /// lógica, el volumen en el fuzz release con log).
    #[test]
    fn t8_attestation_fuzz_100k() {
        let casos: u64 = if cfg!(miri) { 1_000 } else { 100_000 };
        let vk = key(1).verifying_key();
        let mut st = 0x5EED_1209_u64;
        for _i in 0..casos {
            st = st
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let a = AsnAttestation {
                asn: (st >> 32) as u32,
                ip: [
                    (st >> 8) as u8,
                    (st >> 16) as u8,
                    (st >> 24) as u8,
                    (st >> 32) as u8,
                ],
                ts_ms: st & 0x1FFF_FFFF,
                node_id: blake3::hash(&st.to_le_bytes()).into(),
                sig: [st as u8; 64],
            };
            let _ = a.verify(&vk, 20_000_000, |_| Some(ASN_REAL));
        }
        println!("T8_ATTESTATION fuzz_100k_sin_panic=true");
    }
}
