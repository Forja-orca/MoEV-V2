// Tests adversariales iter-49: binding node_id↔clave en admisión atestada,
// `closest_to` por distancia XOR al target y frescura de dos lados.
#![forbid(unsafe_code)]
#![allow(clippy::pedantic, clippy::nursery)]

use ed25519_dalek::SigningKey;
use moev_dht::admission::{mine_nonce, AdmissionPolicy};
use moev_dht::attestation::{
    AsnAttestation, AttestationError, Ed25519SoftwareQuoteVerifier, HardwareAttestation,
    HardwareFingerprint, HardwareQuoteVerifier, ATTESTATION_FRESH_MS, MAX_CLOCK_SKEW_MS,
};
use moev_dht::{NodeId, RoutingTable};
use moev_net::profile::NodeProfile;

fn id_of(tag: u8) -> NodeId {
    NodeId::from_public_key(&[tag; 32])
}

#[test]
fn closest_to_usa_distancia_xor_al_target() {
    let local = NodeId::zero();
    let mut rt = RoutingTable::new(local);
    let mut ids = Vec::new();
    for i in 1_u8..=40 {
        let id = id_of(i);
        ids.push(id);
        rt.insert(NodeProfile {
            node_id: id.as_bytes().to_vec(),
            asn: 64_500,
            tiers: vec![2],
            ..NodeProfile::default()
        });
    }
    // Varios targets, incluido uno lejano al nodo local.
    for tag in [200_u8, 255, 77, 1] {
        let target = id_of(tag);
        let mut esperado = ids.clone();
        esperado.sort_by_key(|id| target.xor_distance(id));
        esperado.truncate(7);
        let esperado_raw: Vec<Vec<u8>> = esperado.iter().map(|id| id.as_bytes().to_vec()).collect();
        let got_raw: Vec<Vec<u8>> = rt
            .closest_to(&target, 7)
            .iter()
            .map(|p| p.node_id.clone())
            .collect();
        assert_eq!(
            got_raw, esperado_raw,
            "closest_to debe ordenar por XOR al target"
        );
    }
}

fn peer(
    seed: u8,
    profile_id: NodeId,
    ip: [u8; 4],
    now: u64,
) -> (
    SigningKey,
    NodeProfile,
    AsnAttestation,
    HardwareAttestation,
    u64,
) {
    let key = SigningKey::from_bytes(&[seed; 32]);
    let profile = NodeProfile {
        node_id: profile_id.as_bytes().to_vec(),
        asn: 64_500,
        ..NodeProfile::default()
    };
    let asn_att = AsnAttestation::issue(64_500, ip, now, &key);
    let fp = HardwareFingerprint {
        cpu_brand: "TestCPU".into(),
        logical_cores: 8,
        ram_mib: 16_384,
        arch: "x86_64".into(),
        os: "linux".into(),
    };
    let hw_att = HardwareAttestation::issue(&fp, [0xAA; 16], now, b"sw".to_vec(), &key);
    // El PoW se mina sobre el node_id DEL PERFIL (lo que el atacante controla).
    let pow = mine_nonce(profile_id.as_bytes(), 2, 100_000).expect("pow");
    (key, profile, asn_att, hw_att, pow)
}

#[test]
fn insert_attested_rechaza_perfil_con_node_id_ajeno_a_la_clave() {
    let mut rt = RoutingTable::new(NodeId::zero());
    let policy = AdmissionPolicy {
        pow_bits: 2,
        max_per_asn_per_bucket: 2,
    };
    let now = 10_000_u64;
    let src = |_: [u8; 4]| Some(64_500);

    // Control: node_id = blake3(vk) → admitido.
    let key = SigningKey::from_bytes(&[5_u8; 32]);
    let id_ok = NodeId::from_public_key(key.verifying_key().as_bytes());
    let (_, prof_ok, asn_ok, hw_ok, pow_ok) = peer(5, id_ok, [198, 51, 100, 5], now);
    rt.insert_attested(
        prof_ok,
        pow_ok,
        &policy,
        &key.verifying_key(),
        &asn_ok,
        &hw_ok,
        &Ed25519SoftwareQuoteVerifier,
        [0xAA; 16],
        now,
        src,
        Some(&src),
    )
    .expect("control válido");

    // Ataque: misma clave atestada, perfil con OTRO node_id (PoW válido sobre el ajeno).
    let id_ajeno = id_of(99);
    let (_, prof_bad, asn_bad, hw_bad, pow_bad) = peer(5, id_ajeno, [198, 51, 100, 5], now);
    let err = rt
        .insert_attested(
            prof_bad,
            pow_bad,
            &policy,
            &key.verifying_key(),
            &asn_bad,
            &hw_bad,
            &Ed25519SoftwareQuoteVerifier,
            [0xAA; 16],
            now,
            src,
            Some(&src),
        )
        .expect_err("node_id no atado a la clave debe rechazarse");
    assert!(err.contains("node_id"), "error inesperado: {err}");
    assert_eq!(rt.len(), 1, "el perfil Sybil no entra en la tabla");
}

#[test]
fn attestations_futuras_se_rechazan() {
    let key = SigningKey::from_bytes(&[7_u8; 32]);
    let ip = [198, 51, 100, 7];
    let now = 1_000_000_u64;
    let src = |_: [u8; 4]| Some(64_500);
    let futuro = now + MAX_CLOCK_SKEW_MS + 1;

    let asn_att = AsnAttestation::issue(64_500, ip, futuro, &key);
    let vk = key.verifying_key();
    assert!(matches!(
        asn_att.verify(&vk, now, src),
        Err(AttestationError::FutureDated { .. })
    ));
    assert!(matches!(
        asn_att.verify_dual(&vk, now, src, src),
        Err(AttestationError::FutureDated { .. })
    ));

    // Un poco de adelanto (dentro de la tolerancia) sí se acepta.
    let ok = AsnAttestation::issue(64_500, ip, now + 60_000, &key);
    assert!(ok.verify(&vk, now, src).is_ok());

    let fp = HardwareFingerprint {
        cpu_brand: "TestCPU".into(),
        logical_cores: 8,
        ram_mib: 16_384,
        arch: "x86_64".into(),
        os: "linux".into(),
    };
    let hw = HardwareAttestation::issue(&fp, [0x33; 16], futuro, b"sw".to_vec(), &key);
    assert!(matches!(
        Ed25519SoftwareQuoteVerifier.verify_hw(&hw, &vk, [0x33; 16], now),
        Err(AttestationError::FutureDated { .. })
    ));

    // Sigue rechazando lo viejo.
    let viejo = AsnAttestation::issue(64_500, ip, 0, &key);
    assert!(matches!(
        viejo.verify(&vk, ATTESTATION_FRESH_MS + 1, src),
        Err(AttestationError::Stale { .. })
    ));
}
