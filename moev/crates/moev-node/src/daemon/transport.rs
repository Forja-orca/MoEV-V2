//! Framing protobuf + QUIC mTLS Ed25519 para `moev daemon`.

use moev_net::frame::{read_msg_quic_limited, send_msg_quic};
use moev_net::quic_config::{
    build_endpoint_with_identity, peer_id_of, Endpoint, PeerTrust, RecvStream, SendStream,
    MAX_CONTROL_MSG_BYTES, MOEV_QUIC_SNI,
};
use std::collections::BTreeSet;
use std::net::SocketAddr;

/// Discriminante: mensaje de consenso `moev_consensus::wire::WireMsg` (JSON).
pub const KIND_CONSENSUS: u32 = 1;
/// Discriminante: registro de par firmado DHT `SignedPeerRecord` (JSON).
pub const KIND_DHT_PEER: u32 = 2;
/// Discriminante: chunk de relay E2E firmado Ed25519 (JSON).
pub const KIND_RELAY_CHUNK: u32 = 3;

/// Sobre protobuf del demonio transportado por `moev-net::frame` sobre QUIC.
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct DaemonEnvelope {
    #[prost(uint32, tag = "1")]
    pub kind: u32,
    #[prost(bytes = "vec", tag = "2")]
    pub payload: Vec<u8>,
}

/// Construye un endpoint QUIC mTLS restringido a la lista blanca `allowlist`.
///
/// # Errors
/// Error textual ante fallo de TLS o socket UDP.
pub fn bind_mtls_endpoint(
    bind: SocketAddr,
    signing_key: &ed25519_dalek::SigningKey,
    allowlist: BTreeSet<[u8; 32]>,
) -> Result<Endpoint, String> {
    build_endpoint_with_identity(bind, signing_key, PeerTrust::Allowlist(allowlist))
        .map_err(|e| format!("no se pudo crear endpoint QUIC mTLS en {bind}: {e}"))
}

/// Envía un único sobre [`DaemonEnvelope`] abriendo un stream bidi sobre QUIC mTLS.
///
/// # Errors
/// Error si supera [`MAX_CONTROL_MSG_BYTES`] o falla el enlace QUIC.
pub async fn send_envelope(
    endpoint: &Endpoint,
    addr: SocketAddr,
    kind: u32,
    payload: Vec<u8>,
) -> Result<[u8; 32], String> {
    let conn = endpoint
        .connect(addr, MOEV_QUIC_SNI)
        .map_err(|e| format!("connect QUIC {addr}: {e}"))?
        .await
        .map_err(|e| format!("handshake QUIC mTLS {addr}: {e}"))?;
    let peer_id =
        peer_id_of(&conn).ok_or_else(|| "par sin identidad Ed25519 verificada".to_string())?;
    let (mut send, mut recv) = conn
        .open_bi()
        .await
        .map_err(|e| format!("open_bi QUIC {addr}: {e}"))?;
    let env = DaemonEnvelope { kind, payload };
    send_msg_quic(&mut send, &env, MAX_CONTROL_MSG_BYTES)
        .await
        .map_err(|e| format!("send_msg_quic {addr}: {e}"))?;
    send.finish()
        .map_err(|e| format!("finish QUIC {addr}: {e}"))?;
    // ACK de 1 byte del receptor para garantizar entrega antes de soltar `conn`.
    let mut ack = [0_u8; 1];
    tokio::time::timeout(std::time::Duration::from_secs(5), recv.read_exact(&mut ack))
        .await
        .map_err(|_| format!("timeout esperando ACK QUIC de {addr}"))?
        .map_err(|e| format!("lectura ACK QUIC {addr}: {e}"))?;
    if ack[0] != 0x01 {
        return Err(format!("ACK QUIC inválido de {addr}: {}", ack[0]));
    }
    Ok(peer_id)
}

/// Lee un sobre [`DaemonEnvelope`] desde un stream entrante QUIC mTLS (con
/// timeout anti-slowloris) y emite el ACK de 1 byte confirmando recepción.
///
/// # Errors
/// Error si expira el timeout, excede [`MAX_CONTROL_MSG_BYTES`] o falla E/S.
pub async fn recv_envelope(
    send: &mut SendStream,
    recv: &mut RecvStream,
) -> Result<DaemonEnvelope, String> {
    let env = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        read_msg_quic_limited::<DaemonEnvelope>(recv, MAX_CONTROL_MSG_BYTES),
    )
    .await
    .map_err(|_| "timeout leyendo sobre QUIC".to_string())?
    .map_err(|e| format!("read_msg_quic_limited: {e}"))?;
    send.write_all(&[0x01])
        .await
        .map_err(|e| format!("envío ACK QUIC: {e}"))?;
    let _ = send.finish();
    Ok(env)
}
