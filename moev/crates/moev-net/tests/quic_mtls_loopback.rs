//! Test de integración loopback de transporte QUIC mTLS Ed25519 (`PR-J`, `iter-67`).

#![cfg(feature = "quic")]

use ed25519_dalek::SigningKey;
use moev_net::control::{ControlHeader, MsgType};
use moev_net::frame::{read_msg_quic_limited, send_msg_quic};
use moev_net::quic_config::{
    build_endpoint_with_identity, peer_id_from_pk, peer_id_of, PeerTrust, MAX_CONTROL_MSG_BYTES,
    MOEV_QUIC_SNI,
};
use std::collections::BTreeSet;
use std::net::SocketAddr;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quic_mtls_acepta_allowlist_y_rechaza_par_no_autorizado_y_frame_gigante() {
    let sk_a = SigningKey::from_bytes(&[0x11; 32]);
    let sk_b = SigningKey::from_bytes(&[0x22; 32]);
    let sk_rogue = SigningKey::from_bytes(&[0x99; 32]);

    let id_a = peer_id_from_pk(&sk_a.verifying_key().to_bytes());
    let id_b = peer_id_from_pk(&sk_b.verifying_key().to_bytes());

    let allow = BTreeSet::from([id_a, id_b]);
    let bind: SocketAddr = "127.0.0.1:0".parse().expect("addr");
    let ep_a = build_endpoint_with_identity(bind, &sk_a, PeerTrust::Allowlist(allow.clone()))
        .expect("ep_a");
    let ep_b =
        build_endpoint_with_identity(bind, &sk_b, PeerTrust::Allowlist(allow)).expect("ep_b");
    let ep_rogue = build_endpoint_with_identity(bind, &sk_rogue, PeerTrust::AnyVerifiedEd25519)
        .expect("ep_rogue");

    let addr_a = ep_a.local_addr().expect("local_addr a");

    let srv = tokio::spawn(async move {
        // 1. Conexión legítima de B.
        let conn = ep_a.accept().await.expect("inc b").await.expect("tls b");
        assert_eq!(peer_id_of(&conn), Some(id_b));
        let (mut send, mut recv) = conn.accept_bi().await.expect("bi");
        let hdr: ControlHeader = read_msg_quic_limited(&mut recv, MAX_CONTROL_MSG_BYTES)
            .await
            .expect("read");
        assert_eq!(hdr.msg_type, MsgType::PlanPropose as i32);
        assert_eq!(hdr.session_id, 7);
        assert_eq!(hdr.round, 1);
        send.write_all(&[0x01]).await.expect("ack");
        let _ = send.finish();

        // 2. El intento del rogue debe fallar en handshake mTLS (ep_a lo rechaza).
        let rogue_res = tokio::time::timeout(std::time::Duration::from_secs(3), async {
            let inc = ep_a.accept().await.expect("inc rogue");
            inc.await
        })
        .await
        .expect("timeout esperando rechazo rogue");
        assert!(
            rogue_res.is_err(),
            "ep_a debía rechazar el certificado rogue fuera de allowlist"
        );
    });

    // Cliente B legítimo -> A.
    let conn_b = ep_b
        .connect(addr_a, MOEV_QUIC_SNI)
        .expect("connect b")
        .await
        .expect("handshake b");
    assert_eq!(peer_id_of(&conn_b), Some(id_a));
    let (mut send_b, mut recv_b) = conn_b.open_bi().await.expect("open_bi");

    // Frame saliente > max_len debe rechazarse antes de escribir bytes.
    let big_bytes = vec![0_u8; MAX_CONTROL_MSG_BYTES + 16];
    let err = send_msg_quic(&mut send_b, &big_bytes, MAX_CONTROL_MSG_BYTES)
        .await
        .expect_err("frame gigante debe rechazarse");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);

    let hdr = ControlHeader {
        version: 1,
        session_id: 7,
        msg_type: MsgType::PlanPropose as i32,
        round: 1,
    };
    send_msg_quic(&mut send_b, &hdr, MAX_CONTROL_MSG_BYTES)
        .await
        .expect("send hdr");
    send_b.finish().expect("finish");
    let mut ack = [0_u8; 1];
    recv_b.read_exact(&mut ack).await.expect("ack");
    assert_eq!(ack, [0x01]);

    // Rogue -> A debe ser rechazado por el servidor en mTLS TLS 1.3 (directamente
    // o al recibir el alert TLS tras Finished al intentar abrir/usar un stream).
    let rogue_accepted = match ep_rogue
        .connect(addr_a, MOEV_QUIC_SNI)
        .expect("connect rogue")
        .await
    {
        Err(_) => false,
        Ok(c) => tokio::time::timeout(std::time::Duration::from_secs(2), async {
            let (mut s, mut r) = c.open_bi().await?;
            s.write_all(&[0x00])
                .await
                .map_err(|_| quinn::ConnectionError::LocallyClosed)?;
            let mut buf = [0_u8; 1];
            r.read_exact(&mut buf)
                .await
                .map_err(|_| quinn::ConnectionError::LocallyClosed)?;
            Ok::<(), quinn::ConnectionError>(())
        })
        .await
        .is_ok_and(|res| res.is_ok()),
    };
    assert!(
        !rogue_accepted,
        "rogue fuera de allowlist no debe poder enviar datos"
    );

    tokio::time::timeout(std::time::Duration::from_secs(4), srv)
        .await
        .expect("timeout servidor")
        .expect("servidor falló");
    ep_b.close(0_u32.into(), b"done");
    ep_rogue.close(0_u32.into(), b"done");
}
