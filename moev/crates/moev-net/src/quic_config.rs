//! Configuración QUIC mTLS de `moev-net` (`quinn 0.11` + `rustls 0.23`).
//!
//! Identidad de transporte sin CA externa ni dependencias nuevas (`PR-J`, `iter-67`):
//! - Cada nodo genera un par Ed25519 y emite en Rust puro su clave privada
//!   PKCS#8 v1 (RFC 8410 §7) y un certificado X.509 v3 autofirmado (RFC 5280).
//! - Tanto servidor como cliente exigen **mTLS obligatorio** (TLS 1.3 + ALPN
//!   `moev/control/1`), verificando estrictamente la autofirma Ed25519 del
//!   certificado del par y derivando `peer_id = blake3(ed25519_pk)`.
//! - [`PeerTrust::Allowlist`] restringe las conexiones al conjunto de pares
//!   autorizados (comité BFT / malla cerrada); [`PeerTrust::AnyVerifiedEd25519`]
//!   permite descubrimiento DHT abierto exigiendo igualmente identidad
//!   Ed25519 demostrada por TLS 1.3 `CertificateVerify`.

/// Longitud del Connection ID (máx permitido por QUIC v1; mínimo recomendado).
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

/// SNI lógico empleado cuando el verificador autentica por `peer_id` Ed25519.
pub const MOEV_QUIC_SNI: &str = "moev.peer";

/// Verificación de constantes coherentes (gate de lógica sin red).
#[must_use]
pub const fn constants_coherent() -> bool {
    KEEP_ALIVE_MS * 2 < IDLE_TIMEOUT_MS
}

/// Deriva el identificador canónico de transporte (`blake3(ed25519_pk)`).
#[must_use]
pub fn peer_id_from_pk(pk: &[u8; 32]) -> [u8; 32] {
    *blake3::hash(pk).as_bytes()
}

/// Política de confianza mTLS sobre identidades `peer_id = blake3(ed25519_pk)`.
#[cfg(feature = "quic")]
#[derive(Debug, Clone)]
pub enum PeerTrust {
    /// Acepta cualquier par con certificado X.509 v3 Ed25519 válido y prueba
    /// de posesión de la clave privada en TLS 1.3 (`DHT` abierto).
    AnyVerifiedEd25519,
    /// Acepta únicamente los `peer_id` presentes en la lista blanca (`BFT`).
    Allowlist(std::collections::BTreeSet<[u8; 32]>),
}

#[cfg(feature = "quic")]
impl PeerTrust {
    /// Comprueba si un `peer_id` está autorizado por la política.
    #[must_use]
    pub fn allows(&self, peer_id: &[u8; 32]) -> bool {
        match self {
            Self::AnyVerifiedEd25519 => true,
            Self::Allowlist(set) => set.contains(peer_id),
        }
    }
}

/// Errores al construir el endpoint QUIC mTLS o validar certificados Ed25519.
#[cfg(feature = "quic")]
#[derive(Debug)]
pub enum QuicError {
    /// Fallo al obtener entropía del SO para la clave efímera.
    Entropy(String),
    /// Certificado X.509/DER inválido o firma Ed25519 incorrecta.
    BadCertificate(&'static str),
    /// Error de configuración TLS (`rustls`).
    Tls(String),
    /// Error de E/S al vincular el socket UDP del endpoint.
    Io(std::io::Error),
}

#[cfg(feature = "quic")]
impl core::fmt::Display for QuicError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Entropy(e) => write!(f, "entropía OS falló: {e}"),
            Self::BadCertificate(m) => write!(f, "certificado Ed25519 inválido: {m}"),
            Self::Tls(e) => write!(f, "configuración TLS inválida: {e}"),
            Self::Io(e) => write!(f, "error E/S de socket QUIC: {e}"),
        }
    }
}

#[cfg(feature = "quic")]
impl std::error::Error for QuicError {}

#[cfg(feature = "quic")]
impl From<std::io::Error> for QuicError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

/// OID Ed25519 (`1.3.101.112`) como `AlgorithmIdentifier` DER sin parámetros (RFC 8410 §3).
#[cfg(feature = "quic")]
const ED25519_ALG_ID: [u8; 7] = [0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70];

/// Cabecera fija PKCS#8 v1 para una semilla Ed25519 de 32 bytes (RFC 8410 §7).
#[cfg(feature = "quic")]
const ED25519_PKCS8_PREFIX: [u8; 16] = [
    0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20,
];

/// OID `commonName` (`2.5.4.3`).
#[cfg(feature = "quic")]
const OID_CN: [u8; 5] = [0x06, 0x03, 0x55, 0x04, 0x03];

#[cfg(feature = "quic")]
fn der_len(out: &mut Vec<u8>, len: usize) {
    if len < 0x80 {
        #[allow(clippy::cast_possible_truncation)]
        out.push(len as u8);
    } else if len <= 0xff {
        out.push(0x81);
        #[allow(clippy::cast_possible_truncation)]
        out.push(len as u8);
    } else {
        out.push(0x82);
        let hi = (len >> 8) & 0xff;
        let lo = len & 0xff;
        #[allow(clippy::cast_possible_truncation)]
        out.push(hi as u8);
        #[allow(clippy::cast_possible_truncation)]
        out.push(lo as u8);
    }
}

#[cfg(feature = "quic")]
fn der_tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + body.len());
    out.push(tag);
    der_len(&mut out, body.len());
    out.extend_from_slice(body);
    out
}

#[cfg(feature = "quic")]
fn der_name_cn(cn: &str) -> Vec<u8> {
    let mut attr = Vec::with_capacity(OID_CN.len() + 2 + cn.len());
    attr.extend_from_slice(&OID_CN);
    attr.extend_from_slice(&der_tlv(0x0c, cn.as_bytes())); // UTF8String
    let atv = der_tlv(0x30, &attr);
    let rdn = der_tlv(0x31, &atv);
    der_tlv(0x30, &rdn)
}

#[cfg(feature = "quic")]
fn hex8(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use core::fmt::Write as _;
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// Genera el certificado X.509 v3 autofirmado y la clave privada PKCS#8 v1
/// correspondientes a una identidad Ed25519 (RFC 5280 + RFC 8410).
#[cfg(feature = "quic")]
#[must_use]
pub fn identity_to_cert_and_key(
    signing_key: &ed25519_dalek::SigningKey,
) -> (
    rustls_pki_types::CertificateDer<'static>,
    rustls_pki_types::PrivateKeyDer<'static>,
) {
    use ed25519_dalek::Signer as _;
    let pk = signing_key.verifying_key().to_bytes();
    let peer_id = peer_id_from_pk(&pk);

    // PKCS#8 v1 Ed25519: 16 B cabecera fija + 32 B semilla = 48 B.
    let mut pkcs8 = Vec::with_capacity(48);
    pkcs8.extend_from_slice(&ED25519_PKCS8_PREFIX);
    pkcs8.extend_from_slice(&signing_key.to_bytes());
    let key_der =
        rustls_pki_types::PrivateKeyDer::Pkcs8(rustls_pki_types::PrivatePkcs8KeyDer::from(pkcs8));

    // Serial positivo de 8 B derivado del peer_id (bit alto = 0, nunca cero).
    let mut serial = [0_u8; 8];
    serial.copy_from_slice(&peer_id[..8]);
    serial[0] = (serial[0] & 0x7f) | 0x01;

    let cn = format!("moev-{}", hex8(&peer_id[..8]));
    let name = der_name_cn(&cn);
    let mut validity_body = Vec::with_capacity(32);
    validity_body.extend_from_slice(&der_tlv(0x17, b"250101000000Z")); // UTCTime 2025
    validity_body.extend_from_slice(&der_tlv(0x18, b"99991231235959Z")); // GeneralizedTime
    let validity = der_tlv(0x30, &validity_body);

    let mut spki_body = Vec::with_capacity(ED25519_ALG_ID.len() + 35);
    spki_body.extend_from_slice(&ED25519_ALG_ID);
    let mut pk_bit = Vec::with_capacity(33);
    pk_bit.push(0x00); // 0 bits sin usar
    pk_bit.extend_from_slice(&pk);
    spki_body.extend_from_slice(&der_tlv(0x03, &pk_bit));
    let spki = der_tlv(0x30, &spki_body);

    let mut tbs_body = Vec::with_capacity(180);
    tbs_body.extend_from_slice(&[0xa0, 0x03, 0x02, 0x01, 0x02]); // version v3
    tbs_body.extend_from_slice(&der_tlv(0x02, &serial));
    tbs_body.extend_from_slice(&ED25519_ALG_ID);
    tbs_body.extend_from_slice(&name); // issuer
    tbs_body.extend_from_slice(&validity);
    tbs_body.extend_from_slice(&name); // subject
    tbs_body.extend_from_slice(&spki);
    let tbs = der_tlv(0x30, &tbs_body);

    let sig = signing_key.sign(&tbs).to_bytes();
    let mut sig_bit = Vec::with_capacity(65);
    sig_bit.push(0x00);
    sig_bit.extend_from_slice(&sig);

    let mut cert_body = Vec::with_capacity(tbs.len() + ED25519_ALG_ID.len() + 67);
    cert_body.extend_from_slice(&tbs);
    cert_body.extend_from_slice(&ED25519_ALG_ID);
    cert_body.extend_from_slice(&der_tlv(0x03, &sig_bit));
    let cert = der_tlv(0x30, &cert_body);
    (rustls_pki_types::CertificateDer::from(cert), key_der)
}

#[cfg(feature = "quic")]
type DerTlv<'a> = (u8, &'a [u8], &'a [u8], &'a [u8]);

#[cfg(feature = "quic")]
fn read_der_tlv(input: &[u8]) -> Result<DerTlv<'_>, QuicError> {
    let Some(&tag) = input.first() else {
        return Err(QuicError::BadCertificate("DER truncado en tag"));
    };
    let Some(&len0) = input.get(1) else {
        return Err(QuicError::BadCertificate("DER truncado en len"));
    };
    let (header_len, len) = if len0 < 0x80 {
        (2_usize, usize::from(len0))
    } else if len0 == 0x81 {
        let Some(&b) = input.get(2) else {
            return Err(QuicError::BadCertificate("DER truncado en len 0x81"));
        };
        let l = usize::from(b);
        if l < 0x80 {
            return Err(QuicError::BadCertificate("DER len no canónico 0x81"));
        }
        (3_usize, l)
    } else if len0 == 0x82 {
        let (Some(&b1), Some(&b2)) = (input.get(2), input.get(3)) else {
            return Err(QuicError::BadCertificate("DER truncado en len 0x82"));
        };
        let l = (usize::from(b1) << 8) | usize::from(b2);
        if l <= 0xff {
            return Err(QuicError::BadCertificate("DER len no canónico 0x82"));
        }
        (4_usize, l)
    } else {
        return Err(QuicError::BadCertificate("DER len no soportado"));
    };
    let end = header_len
        .checked_add(len)
        .ok_or(QuicError::BadCertificate("DER len overflow"))?;
    if end > input.len() {
        return Err(QuicError::BadCertificate("DER cuerpo truncado"));
    }
    Ok((tag, &input[..end], &input[header_len..end], &input[end..]))
}

/// Parsea estrictamente un certificado X.509 v3 Ed25519 autofirmado y
/// verifica su autofirma con `verify_strict`.
///
/// # Errors
/// [`QuicError::BadCertificate`] si la estructura DER no es canónica, el
/// algoritmo no es Ed25519 o la autofirma falla.
#[cfg(feature = "quic")]
pub fn extract_and_verify_ed25519_pk(cert_der: &[u8]) -> Result<[u8; 32], QuicError> {
    let (tag, _full, cert_body, rem) = read_der_tlv(cert_der)?;
    if tag != 0x30 || !rem.is_empty() {
        return Err(QuicError::BadCertificate("secuencia externa o bytes extra"));
    }
    let (tbs_tag, tbs_full, tbs_body, after_tbs) = read_der_tlv(cert_body)?;
    if tbs_tag != 0x30 {
        return Err(QuicError::BadCertificate("tbsCertificate no es SEQUENCE"));
    }
    let (alg_tag, alg_full, _alg_body, after_alg) = read_der_tlv(after_tbs)?;
    if alg_tag != 0x30 || alg_full != ED25519_ALG_ID {
        return Err(QuicError::BadCertificate(
            "signatureAlgorithm no es Ed25519",
        ));
    }
    let (sig_tag, _sig_full, sig_body, after_sig) = read_der_tlv(after_alg)?;
    if sig_tag != 0x03 || !after_sig.is_empty() || sig_body.len() != 65 || sig_body[0] != 0x00 {
        return Err(QuicError::BadCertificate("signatureValue Ed25519 inválido"));
    }
    let sig_bytes: [u8; 64] = sig_body[1..]
        .try_into()
        .map_err(|_| QuicError::BadCertificate("firma Ed25519 ≠ 64 B"))?;

    // Campos TBSCertificate: [0] version v3 obligatorio, serial, sigAlg, issuer,
    // validity, subject, subjectPublicKeyInfo (sin bytes extra ni extensiones falsas).
    let (t0, _, v_body, r0) = read_der_tlv(tbs_body)?;
    if t0 != 0xa0 || v_body != [0x02, 0x01, 0x02] {
        return Err(QuicError::BadCertificate("versión X.509 distinta de v3"));
    }
    let (serial_tag, _, serial_body, r1) = read_der_tlv(r0)?;
    if serial_tag != 0x02 || serial_body.is_empty() {
        return Err(QuicError::BadCertificate("serial X.509 inválido"));
    }
    let (tbs_alg_tag, tbs_alg_full, _, r2) = read_der_tlv(r1)?;
    if tbs_alg_tag != 0x30 || tbs_alg_full != ED25519_ALG_ID {
        return Err(QuicError::BadCertificate("tbs.signature no es Ed25519"));
    }
    let (issuer_tag, issuer_full, _, r3) = read_der_tlv(r2)?;
    if issuer_tag != 0x30 {
        return Err(QuicError::BadCertificate("issuer no es SEQUENCE"));
    }
    let (validity_tag, _, _, r4) = read_der_tlv(r3)?;
    if validity_tag != 0x30 {
        return Err(QuicError::BadCertificate("validity no es SEQUENCE"));
    }
    let (subject_tag, subject_full, _, r5) = read_der_tlv(r4)?;
    if subject_tag != 0x30 || subject_full != issuer_full {
        return Err(QuicError::BadCertificate(
            "certificado autofirmado exige issuer == subject",
        ));
    }
    let (spki_tag, _, spki_body, spki_rem) = read_der_tlv(r5)?;
    if spki_tag != 0x30 || !spki_rem.is_empty() {
        return Err(QuicError::BadCertificate(
            "SPKI inválido o bytes extra tras SPKI",
        ));
    }
    let (spki_alg_tag, spki_alg_full, _, after_spki_alg) = read_der_tlv(spki_body)?;
    if spki_alg_tag != 0x30 || spki_alg_full != ED25519_ALG_ID {
        return Err(QuicError::BadCertificate("SPKI no es Ed25519"));
    }
    let (pk_tag, _, pk_body, pk_rem) = read_der_tlv(after_spki_alg)?;
    if pk_tag != 0x03 || !pk_rem.is_empty() || pk_body.len() != 33 || pk_body[0] != 0x00 {
        return Err(QuicError::BadCertificate("clave pública Ed25519 inválida"));
    }
    let pk_bytes: [u8; 32] = pk_body[1..]
        .try_into()
        .map_err(|_| QuicError::BadCertificate("clave pública ≠ 32 B"))?;
    let vk = ed25519_dalek::VerifyingKey::from_bytes(&pk_bytes)
        .map_err(|_| QuicError::BadCertificate("punto Ed25519 inválido"))?;
    let sig = ed25519_dalek::Signature::from_bytes(&sig_bytes);
    vk.verify_strict(tbs_full, &sig)
        .map_err(|_| QuicError::BadCertificate("autofirma X.509 Ed25519 inválida"))?;
    Ok(pk_bytes)
}

#[cfg(feature = "quic")]
#[derive(Debug)]
struct MoeVCertVerifier {
    trust: PeerTrust,
    provider: std::sync::Arc<rustls::crypto::CryptoProvider>,
}

#[cfg(feature = "quic")]
impl MoeVCertVerifier {
    fn check_peer(
        &self,
        end_entity: &rustls_pki_types::CertificateDer<'_>,
    ) -> Result<(), rustls::Error> {
        let pk = extract_and_verify_ed25519_pk(end_entity.as_ref()).map_err(|_| {
            rustls::Error::InvalidCertificate(rustls::CertificateError::BadEncoding)
        })?;
        let peer_id = peer_id_from_pk(&pk);
        if !self.trust.allows(&peer_id) {
            return Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::UnknownIssuer,
            ));
        }
        Ok(())
    }
}

#[cfg(feature = "quic")]
impl rustls::client::danger::ServerCertVerifier for MoeVCertVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &rustls_pki_types::CertificateDer<'_>,
        intermediates: &[rustls_pki_types::CertificateDer<'_>],
        _server_name: &rustls_pki_types::ServerName<'_>,
        _ocsp_response: &[u8],
        _now: rustls_pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        if !intermediates.is_empty() {
            return Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::UnknownIssuer,
            ));
        }
        self.check_peer(end_entity)?;
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &rustls_pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General(
            "TLS 1.2 prohibido en QUIC MoEV".to_string(),
        ))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &rustls_pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[cfg(feature = "quic")]
impl rustls::server::danger::ClientCertVerifier for MoeVCertVerifier {
    fn root_hint_subjects(&self) -> &[rustls::DistinguishedName] {
        &[]
    }

    fn offer_client_auth(&self) -> bool {
        true
    }

    fn client_auth_mandatory(&self) -> bool {
        true
    }

    fn verify_client_cert(
        &self,
        end_entity: &rustls_pki_types::CertificateDer<'_>,
        intermediates: &[rustls_pki_types::CertificateDer<'_>],
        _now: rustls_pki_types::UnixTime,
    ) -> Result<rustls::server::danger::ClientCertVerified, rustls::Error> {
        if !intermediates.is_empty() {
            return Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::UnknownIssuer,
            ));
        }
        self.check_peer(end_entity)?;
        Ok(rustls::server::danger::ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &rustls_pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General(
            "TLS 1.2 prohibido en QUIC MoEV".to_string(),
        ))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &rustls_pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[cfg(feature = "quic")]
fn build_transport_config() -> Result<std::sync::Arc<quinn::TransportConfig>, QuicError> {
    let mut transport = quinn::TransportConfig::default();
    let idle = quinn::IdleTimeout::try_from(std::time::Duration::from_millis(IDLE_TIMEOUT_MS))
        .map_err(|e| QuicError::Tls(format!("idle timeout inválido: {e}")))?;
    transport
        .max_idle_timeout(Some(idle))
        .keep_alive_interval(Some(std::time::Duration::from_millis(KEEP_ALIVE_MS)))
        .max_concurrent_bidi_streams(quinn::VarInt::from_u32(MAX_CONTROL_STREAMS))
        .max_concurrent_uni_streams(quinn::VarInt::from_u32(0))
        .receive_window(quinn::VarInt::from_u32(1024 * 1024))
        .stream_receive_window(quinn::VarInt::from_u32(256 * 1024));
    Ok(std::sync::Arc::new(transport))
}

/// Re-export mínimo de `quinn` para consumidores (como `moev-node`) sin añadir
/// una dependencia directa duplicada.
#[cfg(feature = "quic")]
pub use quinn::{Connection, Endpoint, RecvStream, SendStream};

/// Construye un endpoint QUIC mTLS bidireccional vinculado a `bind` usando
/// la identidad Ed25519 del nodo y la política [`PeerTrust`].
///
/// # Errors
/// [`QuicError`] ante fallo de configuración TLS o socket UDP.
#[cfg(feature = "quic")]
pub fn build_endpoint_with_identity(
    bind: std::net::SocketAddr,
    signing_key: &ed25519_dalek::SigningKey,
    trust: PeerTrust,
) -> Result<quinn::Endpoint, QuicError> {
    use std::sync::Arc;
    // `ring` carece de ML-KEM PQ en rustls 0.23; se mantiene deliberadamente
    // frente a `aws-lc-rs` para evitar build C/ensamblador en MinGW y aarch64.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let (cert, key) = identity_to_cert_and_key(signing_key);
    let verifier = Arc::new(MoeVCertVerifier {
        trust,
        provider: Arc::clone(&provider),
    });

    let mut tls_server = rustls::ServerConfig::builder_with_provider(Arc::clone(&provider))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| QuicError::Tls(e.to_string()))?
        .with_client_cert_verifier(
            Arc::clone(&verifier) as Arc<dyn rustls::server::danger::ClientCertVerifier>
        )
        .with_single_cert(vec![cert.clone()], key.clone_key())
        .map_err(|e| QuicError::Tls(e.to_string()))?;
    tls_server.alpn_protocols = vec![ALPN_MOEV_CONTROL.to_vec()];

    let mut tls_client = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| QuicError::Tls(e.to_string()))?
        .dangerous()
        .with_custom_certificate_verifier(
            verifier as Arc<dyn rustls::client::danger::ServerCertVerifier>,
        )
        .with_client_auth_cert(vec![cert], key)
        .map_err(|e| QuicError::Tls(e.to_string()))?;
    tls_client.alpn_protocols = vec![ALPN_MOEV_CONTROL.to_vec()];

    let transport = build_transport_config()?;
    let quic_server = quinn::crypto::rustls::QuicServerConfig::try_from(tls_server)
        .map_err(|e| QuicError::Tls(e.to_string()))?;
    let mut server_cfg = quinn::ServerConfig::with_crypto(Arc::new(quic_server));
    server_cfg.transport_config(Arc::clone(&transport));

    let quic_client = quinn::crypto::rustls::QuicClientConfig::try_from(tls_client)
        .map_err(|e| QuicError::Tls(e.to_string()))?;
    let mut client_cfg = quinn::ClientConfig::new(Arc::new(quic_client));
    client_cfg.transport_config(transport);

    let mut endpoint = quinn::Endpoint::server(server_cfg, bind)?;
    endpoint.set_default_client_config(client_cfg);
    Ok(endpoint)
}

/// Construye un endpoint QUIC mTLS con identidad Ed25519 efímera del SO
/// (`PeerTrust::AnyVerifiedEd25519`).
///
/// # Errors
/// [`QuicError`] ante fallo de entropía, TLS o socket UDP.
#[cfg(feature = "quic")]
pub fn build_endpoint(bind: std::net::SocketAddr) -> Result<quinn::Endpoint, QuicError> {
    let mut seed = [0_u8; 32];
    getrandom::fill(&mut seed).map_err(|e| QuicError::Entropy(e.to_string()))?;
    let key = ed25519_dalek::SigningKey::from_bytes(&seed);
    build_endpoint_with_identity(bind, &key, PeerTrust::AnyVerifiedEd25519)
}

/// Extrae y re-verifica el `peer_id = blake3(ed25519_pk)` de una conexión
/// QUIC mTLS ya establecida.
#[cfg(feature = "quic")]
#[must_use]
pub fn peer_id_of(conn: &quinn::Connection) -> Option<[u8; 32]> {
    let id = conn.peer_identity()?;
    let certs = id
        .downcast::<Vec<rustls_pki_types::CertificateDer<'static>>>()
        .ok()?;
    let end_entity = certs.first()?;
    let pk = extract_and_verify_ed25519_pk(end_entity.as_ref()).ok()?;
    Some(peer_id_from_pk(&pk))
}

#[cfg(test)]
mod tests {
    use super::*;

    const _: () = assert!(KEEP_ALIVE_MS * 2 < IDLE_TIMEOUT_MS);
    const _: () = assert!(CONNECTION_ID_LEN >= 4 && CONNECTION_ID_LEN <= 20);
    const _: () = assert!(MAX_CONTROL_MSG_BYTES >= 193 * 32);
    const _: () = assert!(MAX_CONTROL_STREAMS >= 8);

    #[cfg(feature = "quic")]
    #[test]
    fn cert_ed25519_roundtrip_y_detecta_mutacion() {
        let sk = ed25519_dalek::SigningKey::from_bytes(&[0x42; 32]);
        let expected_pk = sk.verifying_key().to_bytes();
        let (cert, _key) = identity_to_cert_and_key(&sk);
        let parsed = extract_and_verify_ed25519_pk(cert.as_ref()).expect("cert válido");
        assert_eq!(parsed, expected_pk);

        let mut bad = cert.as_ref().to_vec();
        let last = bad.len() - 1;
        bad[last] ^= 0x01;
        assert!(extract_and_verify_ed25519_pk(&bad).is_err());
    }
}
