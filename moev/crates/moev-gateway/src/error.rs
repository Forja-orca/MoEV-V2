//! Errores del gateway con forma de error OpenAI.
//!
//! REGLA: ningún mensaje de error incluye la API key presentada, cabeceras
//! de autorización ni cuerpos de petición (auditoría §seguridad).

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::json;

/// Errores del gateway.
#[derive(Debug)]
pub enum GatewayError {
    /// Configuración inválida o con secretos incrustados (fail-closed).
    Config(String),
    /// API key ausente, con esquema incorrecto o no reconocida.
    Auth,
    /// Límite de peticiones por minuto alcanzado (por key).
    RateLimited { retry_after_secs: u64 },
    /// Demasiados streams SSE concurrentes (límite del gateway).
    Overloaded,
    /// Saldo de crédito insuficiente para la estimación de la petición.
    InsufficientQuota {
        saldo_milli: i64,
        necesario_milli: u64,
    },
    /// Modelo solicitado no disponible en este nodo.
    ModelNotFound(String),
    /// Recurso no encontrado (p. ej. `GET /v1/receipts/{id}`).
    NotFound(String),
    /// Petición inválida para la plantilla/contrato del gateway
    /// (p. ej. `messages` vacío o rol no soportado).
    InvalidRequest(String),
    /// Variante heredada (streaming SSE activo desde iter-41).
    StreamingNoSoportado,
    /// No hay backend de inferencia configurado (`backend_url` vacío).
    BackendUnavailable,
    /// El nodo tiene un rol que no sirve inferencia (p. ej. `auditor`).
    RoleForbidden,
    /// El backend respondió con error.
    Backend(String),
    /// El almacén de digestos (keychain) falló.
    KeyStore(String),
    /// El ledger de sesión (cuota B8) falló: I/O, CRC corrupto o payload
    /// ilegible. Fail-closed: el gateway prefiere no servir antes que
    /// inventar un saldo.
    Storage(String),
    /// Error de E/S del servidor.
    Io(std::io::Error),
}

impl std::fmt::Display for GatewayError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Config(w) => write!(f, "config: {w}"),
            Self::Auth => write!(f, "auth: API key ausente o inválida"),
            Self::RateLimited { retry_after_secs } => {
                write!(f, "rate limit: reintentar en {retry_after_secs} s")
            }
            Self::Overloaded => write!(f, "demasiados streams concurrentes"),
            Self::InsufficientQuota {
                saldo_milli,
                necesario_milli,
            } => write!(
                f,
                "cuota: saldo {saldo_milli} mCU < necesario {necesario_milli} mCU"
            ),
            Self::ModelNotFound(m) => write!(f, "modelo no disponible: {m}"),
            Self::NotFound(r) => write!(f, "recurso no encontrado: {r}"),
            Self::InvalidRequest(w) => write!(f, "petición inválida: {w}"),
            Self::StreamingNoSoportado => write!(f, "streaming no soportado por el backend"),
            Self::BackendUnavailable => write!(f, "backend no configurado"),
            Self::RoleForbidden => write!(f, "rol de nodo sin inferencia (auditor)"),
            Self::Backend(w) => write!(f, "backend: {w}"),
            Self::KeyStore(w) => write!(f, "keystore: {w}"),
            Self::Storage(w) => write!(f, "storage: {w}"),
            Self::Io(e) => write!(f, "io: {e}"),
        }
    }
}

impl std::error::Error for GatewayError {}

/// Mapeo fiel de errores del motor: `CoreError::Storage` conserva su mensaje
/// original ("crc inválido", "registro truncado", …); el resto se engloba
/// como storage (el gateway solo toca el motor por el ledger de sesión).
impl From<moev_core::error::CoreError> for GatewayError {
    fn from(e: moev_core::error::CoreError) -> Self {
        match e {
            moev_core::error::CoreError::Storage(w) => Self::Storage(w),
            other => Self::Storage(other.to_string()),
        }
    }
}

impl From<std::io::Error> for GatewayError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

impl IntoResponse for GatewayError {
    // Tabla exhaustiva error → (status, type, code, mensaje, retry): un solo
    // match es más legible y auditable que repartirlo en helpers.
    #[allow(clippy::too_many_lines)]
    fn into_response(self) -> Response {
        let (status, etype, code, message, retry) = match &self {
            Self::Config(_) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "config_error",
                "invalid_configuration",
                "configuración inválida: revisar el arranque del gateway".to_string(),
                None,
            ),
            Self::Auth => (
                StatusCode::UNAUTHORIZED,
                "authentication_error",
                "invalid_api_key",
                "API key ausente, malformada o no reconocida".to_string(),
                None,
            ),
            Self::RateLimited { retry_after_secs } => (
                StatusCode::TOO_MANY_REQUESTS,
                "rate_limit_error",
                "rate_limit_exceeded",
                "límite de peticiones por minuto alcanzado".to_string(),
                Some(*retry_after_secs),
            ),
            Self::Overloaded => (
                StatusCode::SERVICE_UNAVAILABLE,
                "service_unavailable",
                "server_overloaded",
                "demasiados streams SSE concurrentes; reintentar en unos segundos".to_string(),
                Some(1),
            ),
            Self::InsufficientQuota {
                saldo_milli,
                necesario_milli,
            } => (
                // 429 TOO_MANY_REQUESTS con code="insufficient_quota" (no 402)
                // por compatibilidad con clientes OpenAI (Continue, Cursor,
                // Cline). 402 Payment Required sería semánticamente válido
                // (RFC 7231), pero esos clientes no lo manejan como cuota
                // agotada.
                StatusCode::TOO_MANY_REQUESTS,
                "insufficient_quota",
                "insufficient_quota",
                format!("saldo {saldo_milli} mCU insuficiente (estimado {necesario_milli} mCU)"),
                None,
            ),
            Self::ModelNotFound(m) => (
                StatusCode::NOT_FOUND,
                "invalid_request_error",
                "model_not_found",
                format!("el modelo {m:?} no está disponible en este nodo"),
                None,
            ),
            Self::NotFound(r) => (
                StatusCode::NOT_FOUND,
                "invalid_request_error",
                "not_found",
                format!("{r} no encontrado"),
                None,
            ),
            Self::InvalidRequest(w) => (
                StatusCode::BAD_REQUEST,
                "invalid_request_error",
                "invalid_request",
                format!("petición inválida: {w}"),
                None,
            ),
            Self::StreamingNoSoportado => (
                StatusCode::NOT_IMPLEMENTED,
                "invalid_request_error",
                "streaming_not_supported",
                "streaming no soportado por el backend".to_string(),
                None,
            ),
            Self::BackendUnavailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                "service_unavailable",
                "backend_unavailable",
                "ningún backend de inferencia configurado (backend_url)".to_string(),
                None,
            ),
            Self::RoleForbidden => (
                StatusCode::FORBIDDEN,
                "permission_error",
                "inference_disabled_for_role",
                "nodo con rol auditor: la inferencia está deshabilitada; usar /v1/audit/*, \
                 /v1/receipts/* o /v1/transparency/*"
                    .to_string(),
                None,
            ),
            Self::Backend(w) => (
                StatusCode::BAD_GATEWAY,
                "service_unavailable",
                "backend_error",
                format!("el backend de inferencia falló: {w}"),
                None,
            ),
            Self::KeyStore(_) | Self::Io(_) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_error",
                "internal_error",
                "error interno del gateway (sin detalles)".to_string(),
                None,
            ),
            Self::Storage(w) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_error",
                "storage_error",
                format!("ledger de sesión: {w}"),
                None,
            ),
        };
        let body = json!({"error": {"message": message, "type": etype, "code": code}});
        let mut resp = (status, axum::Json(body)).into_response();
        if let Some(secs) = retry {
            if let Ok(v) = HeaderValue::from_str(&secs.to_string()) {
                resp.headers_mut().insert(header::RETRY_AFTER, v);
            }
        }
        resp
    }
}
