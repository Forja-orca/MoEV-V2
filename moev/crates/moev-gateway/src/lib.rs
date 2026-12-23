//! Gateway local de MoEV (iter-41, F0+F1+B8+B13): API HTTP en `127.0.0.1:8787`
//! compatible con OpenAI (`/v1/chat/completions` con streaming SSE,
//! `/v1/models`) y endpoint propio `/message`, con autenticación Bearer y
//! cuota de crédito.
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
//! - El crate es LIBRERÍA: `moev-desktop` (F2) embebe `build_router`;
//!   `moev_gateway::run` es solo el servicio de referencia standalone.
//!
//! Puente con el motor (F1): el consumo se contabiliza con las funciones
//! puras de `moev_core::credit` (`cu_consumido_milli`, misma aritmética
//! entera del §8.1 que usa el comité — nada de contadores inventados).
//!
//! B8 (iter-41): el saldo vive por defecto en `SessionLogQuota`, sobre el
//! ledger de sesión REAL (`moev_core::storage::SessionLog`, append-only
//! CRC32) — el saldo sobrevive reinicios y un ledger corrupto rechaza el
//! arranque. `VolatileQuota` queda para tests (y para la UI con banner
//! explícito de volatilidad, B12).
//!
//! B13 (iter-41): `stream: true` en `/v1/chat/completions` responde SSE
//! OpenAI (`chat.completion.chunk` … `data: [DONE]`), con carga de cuota
//! por chunk (estimación ~4 B/token documentada; los tokens REALES llegan
//! con receipts F3).

#![forbid(unsafe_code)]
// Lints pedantic de estilo relajados A NIVEL DE CRATE con justificación:
// - doc_markdown: nombres de producto y términos técnicos (OpenAI, llama-server,
//   Keychain…) en documentación en español disparan el lint constantemente.
// - missing_errors_doc: los métodos públicos documentan errores en la sección
//   de descripción; el repetido "# Errors" en cada impl del trait es ruido.
#![allow(
    clippy::doc_markdown,
    clippy::missing_errors_doc,
    clippy::significant_drop_tightening
)]

pub mod audit;
pub mod auth;
pub mod backend;
pub mod beacon;
pub mod bridge;
pub mod chat_template;
pub mod config;
pub mod error;
pub mod harmony;
pub mod metrics;
pub mod ratelimit;
pub mod receipts;
pub mod routes;

pub use auth::{AuthService, KeyId, KeyStore, VolatileKeyStore};
pub use backend::{BackendOutput, ChatMessage, ChatRequest, InferenceBackend, StreamChunk};
pub use bridge::{QuotaReader, QuotaSnapshot, QuotaWriter, SessionLogQuota, VolatileQuota};
pub use chat_template::ChatTemplate;
pub use config::{GatewayConfig, QuotaMode};
pub use error::GatewayError;
pub use harmony::ChatOutput;
pub use receipts::{
    ConsistencyProofBundle, ReceiptInclusionBundle, ReceiptSigner, SignedCheckpoint, SignedReceipt,
};
pub use routes::{build_router, AppState};

/// Versión del contrato del gateway (expuesta en `/health`).
pub const GATEWAY_VERSION: &str = "iter-65-hardened";

/// Arranca el servicio HTTP de referencia (bloqueante hasta Ctrl-C).
///
/// Uso standalone: `moev-gateway --config gateway.toml` (binario del crate)
/// o embebido desde código con `tokio::spawn(moev_gateway::run(config))`.
pub async fn run(config: GatewayConfig) -> Result<(), GatewayError> {
    config.validate()?;
    let state = routes::AppState::from_config(&config)?;
    run_with_state(config, state).await
}

/// Arranca el servicio HTTP con un [`routes::AppState`] ya construido.
///
/// El binario standalone genera o muestra la key inicial antes de servir y
/// luego delega aquí (misma validación y aviso de bind no-loopback).
pub async fn run_with_state(
    config: GatewayConfig,
    state: routes::AppState,
) -> Result<(), GatewayError> {
    config.validate()?;
    let addr = std::net::SocketAddr::new(config.bind, config.port);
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

#[cfg(unix)]
async fn shutdown_signal() {
    use tokio::signal::unix::{signal, SignalKind};
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    let mut term = signal(SignalKind::terminate()).ok();
    let terminate = async {
        if let Some(ref mut sig) = term {
            let _ = sig.recv().await;
        } else {
            std::future::pending::<()>().await;
        }
    };
    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
}

#[cfg(not(unix))]
async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
}
