//! Log de auditoría (añadido en el cierre de F0+F1, tras revisión P5):
//! una línea JSON por petición a stdout.
//!
//! Campos exactos: `ts` (unix ms), `method`, `path`, `status`, `dur_ms`,
//! `key_id`. REGLAS:
//! - JAMÁS se registra el cuerpo de la petición ni la respuesta.
//! - JAMÁS se registra la cabecera `Authorization` en claro ni la key
//!   cruda: se extrae el token tras `Bearer ` y se reduce a los primeros
//!   16 hex (64 bits) de su SHA-256 (`key_id`), alineado con `auth::KeyId`.
//! - El log es función PURA (`audit_line`) testeable; el middleware solo
//!   cronometra y escribe.

use axum::extract::Request;
use axum::middleware::Next;
use axum::response::Response;
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::time::Instant;

/// Línea de auditoría (función pura, testeable).
///
/// `auth_header` es la cabecera `Authorization` COMPLETA si llegó — solo
/// se usa para derivar el digest corto; jamás se imprime.
#[must_use]
pub fn audit_line(
    method: &str,
    path: &str,
    status: u16,
    dur_ms: u128,
    auth_header: Option<&str>,
) -> String {
    let key_id = auth_header.map_or_else(
        || "-".to_string(),
        |hv| {
            // FE-25: retirar el esquema `Bearer ` para que `key_id` coincida
            // exactamente con `auth::KeyId` (SHA-256 de la key cruda, no de
            // `"Bearer <key>"`).
            let raw = crate::auth::strip_bearer(hv).unwrap_or(hv);
            sha_short(raw)
        },
    );
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    // FE-25: serialización JSON real (escapa comillas/controles, evita log forging).
    serde_json::json!({
        "ts": ts,
        "method": method,
        "path": path,
        "status": status,
        "dur_ms": dur_ms,
        "key_id": key_id,
    })
    .to_string()
}

/// Prefijo hex (16 chars / 64 bits) del SHA-256 de la cabecera Authorization,
/// alineado con `auth::KeyId` (`FE-25`).
fn sha_short(v: &str) -> String {
    let d = Sha256::digest(v.as_bytes());
    let mut s = String::with_capacity(16);
    for b in &d[..8] {
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// Middleware de auditoría: cronometra y escribe UNA línea JSON a stdout.
pub async fn audit_mw(req: Request, next: Next) -> Response {
    let method = req.method().to_string();
    let path = req.uri().path().to_string();
    let auth: Option<String> = req
        .headers()
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .map(String::from);
    let start = Instant::now();
    let resp = next.run(req).await;
    let dur_ms = start.elapsed().as_millis();
    println!(
        "{}",
        audit_line(
            &method,
            &path,
            resp.status().as_u16(),
            dur_ms,
            auth.as_deref()
        )
    );
    resp
}
