//! Gateway local de MoEV (iter-36, F0+F1): API HTTP en `127.0.0.1:8787`
//! compatible con OpenAI (`/v1/chat/completions`, `/v1/models`) y endpoint
//! propio `/message`, con autenticación Bearer y cuota de crédito.
//!
//! Contrato de seguridad (revisión del operador, 2026-12-17):
//! - La API key se genera en memoria, se muestra UNA vez y JAMÁS se
//!   persiste en claro: ni en el fichero de configuración (la carga se
//!   RECHAZA si contiene claves de secreto) ni en el keychain del SO
//!   (que guarda solo el DIGEST SHA-256, nunca la key cruda).
//! - La comparación de la key es en tiempo constante (`subtle`, sobre
//!   digestos, sin salida temprana del bucle).
//! - Bind loopback por defecto; un bind no-loopback exige
//!   `allow_remote_bind = true` (decisión explícita del operador).
//! - Los errores HTTP nunca incluyen la key presentada ni secretos.
//! - El crate es LIBRERÍA: `moev-desktop` (F2) embeberá `build_router`;
//!   `moev_gateway::run` es solo el servicio de referencia standalone.
//!
//! Puente con el motor (F1): el consumo se contabiliza con las funciones
//! puras de `moev_core::credit` (`cu_consumido_milli`, misma aritmética
//! entera del §8.1 que usa el comité — nada de contadores inventados).
//! El saldo vive en un `QuotaReader` (volátil en F1); cuando moev-node
//! publique la codificación del ledger de crédito (iter-37) se añadirá
//! `LedgerQuotaReader` sobre `SessionLog` — el trait ya es el contrato.

#![forbid(unsafe_code)]
// Lints pedantic de estilo relajados A NIVEL DE CRATE con justificación:
// - doc_markdown: nombres de producto y términos técnicos (OpenAI, llama-server,
//   Keychain…) en documentación en español disparan el lint constantemente.
// - missing_errors_doc: los métodos públicos documentan errores en la sección
//   de descripción; el repetido "# Errors" en cada impl del trait es ruido.
#![allow(
    clippy::doc_markdown,
    clippy::missing_errors_doc,
    clippy::significant_drop_tightening,
)]

pub mod audit;
pub mod auth;
pub mod backend;
pub mod bridge;
pub mod config;
pub mod error;
pub mod ratelimit;
pub mod routes;

pub use auth::{digest, key_id_of, AuthService, KeyStore, KeyId, VolatileKeyStore, mask, generate_key, KEY_PREFIX};
pub use backend::{BackendOutput, ChatMessage, ChatRequest, InferenceBackend};
pub use bridge::{QuotaReader, QuotaSnapshot, VolatileQuota};
pub use config::GatewayConfig;
pub use error::GatewayError;
pub use routes::{build_router, AppState};

/// Versión del contrato del gateway (expuesta en `/health`).
pub const GATEWAY_VERSION: &str = "iter-36-f0f1";

/// Arranca el servicio HTTP de referencia (bloqueante hasta Ctrl-C).
///
/// Uso standalone: `cargo run -p moev-gateway-example` o embebido desde
/// código con `tokio::spawn(moev_gateway::run(config))`.
pub async fn run(config: GatewayConfig) -> Result<(), GatewayError> {
    config.validate()?;
    let addr = std::net::SocketAddr::new(config.bind, config.port);
    let state = routes::AppState::from_config(&config)?;
    let app = build_router(state);
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(GatewayError::Io)?;
    eprintln!("moev-gateway {GATEWAY_VERSION} escuchando en {addr}");
    if !config.bind.is_loopback() {
        eprintln!(
            "AVISO EXPLÍCITO: bind no-loopback ({addr}) con allow_remote_bind=true — el \
             gateway queda expuesto a la red local. Si eso no es lo que quieres, vuelve a \
             127.0.0.1 o usa TLS/túnel (docs/DESKTOP_APP.md)."
        );
    }
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .map_err(GatewayError::Io)?;
    Ok(())
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
}