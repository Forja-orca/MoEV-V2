// Tests de admisión atestada (PoW + ASN S-57 + HardwareAttestation, iter-47).
#![forbid(unsafe_code)]
#![allow(clippy::pedantic, clippy::nursery)]

use ed25519_dalek::SigningKey;
use moev_dht::admission::{mine_nonce, AdmissionPolicy};
use moev_dht::attestation::{
    AsnAttestation, AttestationTier, Ed25519SoftwareQuoteVerifier, HardwareAttestation,
    HardwareFingerprint,
};
use moev_dht::{NodeId, RoutingTable};
use moev_net::profile::NodeProfile;

fn make_peer(
    seed: u8,
    asn: u32,
    ip: [u8; 4],
    nonce_ch: [u8; 16],
    now: u64,
) -> (
    SigningKey,
    NodeProfile,
    AsnAttestation,
    HardwareAttestation,
    u64,
) {
    let key = SigningKey::from_bytes(&[seed; 32]);
    let vk = key.verifying_key();
    let id = NodeId::from_public_key(vk.as_bytes());
    let profile = NodeProfile {
        node_id: id.as_bytes().to_vec(),
        asn,
        ..NodeProfile::default()
    };
    let asn_att = AsnAttestation::issue(asn, ip, now, &key);
    let fp = HardwareFingerprint {
        cpu_brand: "TestCPU".into(),
        logical_cores: 8,
        ram_mib: 16_384,
        arch: "x86_64".into(),
        os: "linux".into(),
    };
    let hw_att = HardwareAttestation::issue(&fp, nonce_ch, now, b"sw".to_vec(), &key);
    let pow = mine_nonce(id.as_bytes(), 2, 10_000).expect("pow");
    (key, profile, asn_att, hw_att, pow)
}

#[test]
fn insert_attested_exige_consenso_asn_y_challenge_hw() {
    let local = NodeId::zero();
    let mut rt = RoutingTable::new(local);
    let policy = AdmissionPolicy {
        pow_bits: 2,
        max_per_asn_per_bucket: 2,
    };
    let ch = [0xAA_u8; 16];
    let now = 10_000_u64;
    let verifier = Ed25519SoftwareQuoteVerifier;

    let (key, prof, asn_att, hw_att, pow) = make_peer(1, 64_500, [198, 51, 100, 1], ch, now);
    let src_ok = |_: [u8; 4]| Some(64_500);
    let src_bad = |_: [u8; 4]| Some(64_999);

    // Dual consenso OK.
    let tier = rt
        .insert_attested(
            prof.clone(),
            pow,
            &policy,
            &key.verifying_key(),
            &asn_att,
            &hw_att,
            &verifier,
            ch,
            now,
            src_ok,
            Some(&src_ok),
        )
        .expect("consenso dual válido");
    assert_eq!(tier, AttestationTier::DualConsensusAsn);
    assert_eq!(rt.len(), 1);

    // Spoofing ASN rechazado.
    let (key2, prof2, asn2, hw2, pow2) = make_peer(2, 64_500, [198, 51, 100, 2], ch, now);
    assert!(rt
        .insert_attested(
            prof2,
            pow2,
            &policy,
            &key2.verifying_key(),
            &asn2,
            &hw2,
            &verifier,
            ch,
            now,
            src_bad,
            Some(&src_bad),
        )
        .is_err());

    // Discrepancia entre fuentes S-57 rechazada.
    let (key3, prof3, asn3, hw3, pow3) = make_peer(3, 64_500, [198, 51, 100, 3], ch, now);
    assert!(rt
        .insert_attested(
            prof3,
            pow3,
            &policy,
            &key3.verifying_key(),
            &asn3,
            &hw3,
            &verifier,
            ch,
            now,
            src_ok,
            Some(&src_bad),
        )
        .is_err());

    // Challenge hardware distinto (replay) rechazado.
    let (key4, prof4, asn4, hw4, pow4) = make_peer(4, 64_500, [198, 51, 100, 4], ch, now);
    assert!(rt
        .insert_attested(
            prof4,
            pow4,
            &policy,
            &key4.verifying_key(),
            &asn4,
            &hw4,
            &verifier,
            [0xBB_u8; 16],
            now,
            src_ok,
            None,
        )
        .is_err());

    assert_eq!(rt.len(), 1, "ningún peer inválido debe entrar a la tabla");
}
