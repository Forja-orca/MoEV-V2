//! CAOS iter-11 — escenario 13: spoofing de ASN por node_id. Sin reverse-DNS
//! en el sandbox, la detección LOCAL es la coherencia por identidad: el
//! mismo node_id que re-anuncia un ASN distinto al visto → rechazo.
//! (Validación externa del ASN = S-54, NO COMPROBADO.)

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
    assert!(table.insert_admitted(prof.clone(), nonce, &policy).unwrap_or(false));

    // El atacante RE-ANUNCIA el mismo node_id con un ASN falsificado.
    prof.asn = 9999;
    let r = table.insert_admitted(prof, nonce, &policy);
    let d = matches!(r, Err(AdmissionError::AsnMismatch { seen: 1234, claimed: 9999 }));
    println!(
        "CHAOS_SCENARIO name=asn_spoof inyeccion=mismo_node_id_con_asn_9999 detectado={} accion=rechazo({r:?}) nota=validacion_externa_reverse_dns=S-54_NO_COMPROBADO",
        d
    );
    assert!(d, "el spoofing de ASN del mismo node_id debe detectarse");
    println!("CHAOS_RESULT 13 asn_spoof=DETECTADO(reverse_dns=NO_COMPROBADO,S-54)");
}
