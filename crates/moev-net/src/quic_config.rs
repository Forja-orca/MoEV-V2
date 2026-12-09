//! Configuración QUIC de `moev-net` (scaffold F2, CONGELADO).
//!
//! Estado: CONSTANTES + helper de construcción del endpoint. El requisito
//! real (P2 del backlog F2) es un endpoint que transporte un mensaje de
//! control entre DOS PROCESOS con test de integración verde en Linux — sin
//! eso `moev-net` sigue siendo esqueleto (ESTADO-FASE2.md).

/// Longitud del Connection ID (máx permitido por QUIC v1; usamos el mínimo
/// recomendado para reducir overhead de cabecera).
pub const CONNECTION_ID_LEN: usize = 8;

/// Tiempo de vida máximo de una conexión ociosa antes de re-negociar (ms).
pub const IDLE_TIMEOUT_MS: u64 = 30_000;

/// Intervalo de keep-alive para atravesar NAT (ms; < IDLE/2).
pub const KEEP_ALIVE_MS: u64 = 10_000;

/// Máximo de streams bidi concurrentes por conexión de control.
pub const MAX_CONTROL_STREAMS: u32 = 32;

/// Tamaño máximo de mensaje de control (`protobuf`; receipts 193 B × lote).
pub const MAX_CONTROL_MSG_BYTES: usize = 64 * 1024;

/// Nombre del ALPN para el plano de control de `MoEV`.
pub const ALPN_MOEV_CONTROL: &[u8] = b"moev/control/1";

/// Helper de configuración TLS para el endpoint (certificado autofirmado del
/// nodo; en F2 real se sustituye por la identidad Ed25519 del nodo).
#[cfg(feature = "quic")]
pub fn build_endpoint(
    bind: std::net::SocketAddr,
) -> Result<quinn::Endpoint, quinn::ConnectionError> {
    use std::sync::Arc;
    let (cert, key) = generate_self_signed()?;
    let mut server_cfg = quinn::ServerConfig::with_single_cert(vec![cert], key)
        .map_err(|_| quinn::ConnectionError::VersionNegotiation)?;
    let mut transport = quinn::TransportConfig::default();
    transport
        .max_idle_timeout(Some(quinn::IdleTimeout::from_fixed_timeout(
            std::time::Duration::from_millis(IDLE_TIMEOUT_MS),
        )))
        .keep_alive_interval(Some(std::time::Duration::from_millis(KEEP_ALIVE_MS)));
    server_cfg.transport = Arc::new(transport);
    let mut client_cfg = quinn::ClientConfig::new(Arc::new(
        quinn::crypto::rustls::QuicClientConfig::try_new_from_server(server_cfg.clone())
            .map_err(|_| quinn::ConnectionError::VersionNegotiation)?,
    ));
    let mut transport = quinn::TransportConfig::default();
    transport
        .max_idle_timeout(Some(quinn::IdleTimeout::from_fixed_timeout(
            std::time::Duration::from_millis(IDLE_TIMEOUT_MS),
        )))
        .keep_alive_interval(Some(std::time::Duration::from_millis(KEEP_ALIVE_MS)));
    client_cfg.transport_config = Arc::new(transport);
    let mut endpoint = quinn::Endpoint::server(server_cfg, bind)
        .map_err(quinn::ConnectError::into_connection_error)?;
    endpoint.set_default_client_config(client_cfg);
    Ok(endpoint)
}

/// Certificado autofirmado determinista (solo scaffold: F2 sustituye por la
/// identidad del nodo).
#[cfg(feature = "quic")]
fn generate_self_signed() -> Result<
    (
        rustls::pki_types::CertificateDer<'static>,
        rustls::pki_types::PrivateKeyDer<'static>,
    ),
    quinn::ConnectionError,
> {
    // rcgen no está en dependencias: el scaffold DECLARA el contrato y el P2
    // de F2 lo implementa con identidad Ed25519. Bloqueado con causa
    // documentada hasta la reanudación de F2.
    Err(quinn::ConnectionError::VersionNegotiation)
}

/// Verificación de constantes coherentes (gate de lógica sin red).
#[must_use]
pub const fn constants_coherent() -> bool {
    // keep-alive debe ser < mitad del idle timeout para NAT traversal
    KEEP_ALIVE_MS * 2 < IDLE_TIMEOUT_MS
}

#[cfg(test)]
mod tests {
    use super::*;

    // constantes: verificación en TIEMPO DE COMPILACIÓN (assert_on_const)
    const _: () = assert!(KEEP_ALIVE_MS * 2 < IDLE_TIMEOUT_MS);
    const _: () = assert!(CONNECTION_ID_LEN >= 4 && CONNECTION_ID_LEN <= 20);
    const _: () = assert!(MAX_CONTROL_MSG_BYTES >= 193 * 32);
    const _: () = assert!(MAX_CONTROL_STREAMS >= 8);
}
