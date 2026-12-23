//! Métricas OpenMetrics `0.0.4` / Prometheus del gateway (cero dependencias
//! externas, baja cardinalidad garantizada).
//!
//! Todas las rutas registradas usan [`axum::extract::MatchedPath`] y las rutas
//! no emparejadas (404/probes arbitrarios) se agrupan bajo `"<unmatched>"` para
//! evitar explosión de cardinalidad en la tabla de contadores.

use axum::extract::{MatchedPath, Request, State};
use axum::middleware::Next;
use axum::response::Response;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Límite duro de series `(method, route, status)` para impedir OOM.
const MAX_METRIC_SERIES: usize = 256;

/// Contadores y gauges atómicos del gateway.
#[derive(Debug, Default)]
pub struct GatewayMetrics {
    requests_by_route: Mutex<BTreeMap<(String, String, u16), u64>>,
    overflow_requests: AtomicU64,
    tokens_billed_total: AtomicU64,
    receipts_issued_total: AtomicU64,
    streams_active: AtomicU64,
}

impl GatewayMetrics {
    /// Registra una petición HTTP con ruta normalizada (`MatchedPath`).
    pub fn record_request(&self, method: &str, matched_route: &str, status: u16) {
        let mut map = self
            .requests_by_route
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let key = (method.to_string(), matched_route.to_string(), status);
        if let Some(count) = map.get_mut(&key) {
            *count = count.saturating_add(1);
            return;
        }
        if map.len() >= MAX_METRIC_SERIES {
            self.overflow_requests.fetch_add(1, Ordering::Relaxed);
            return;
        }
        map.insert(key, 1);
    }

    /// Incrementa tokens facturados y receipts emitidos.
    pub fn record_receipt(&self, billed_tokens: u64) {
        self.tokens_billed_total
            .fetch_add(billed_tokens, Ordering::Relaxed);
        self.receipts_issued_total.fetch_add(1, Ordering::Relaxed);
    }

    /// Marca inicio/fin de un stream SSE activo.
    pub fn inc_active_streams(&self) {
        self.streams_active.fetch_add(1, Ordering::Relaxed);
    }

    /// Decrementa streams SSE activos (saturante, compatible Rust 1.97..=1.100+).
    pub fn dec_active_streams(&self) {
        let mut cur = self.streams_active.load(Ordering::Relaxed);
        while cur > 0 {
            match self.streams_active.compare_exchange_weak(
                cur,
                cur - 1,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(next) => cur = next,
            }
        }
    }

    /// Renderiza texto OpenMetrics `0.0.4` / Prometheus (`# EOF` al cierre).
    #[must_use]
    pub fn render_openmetrics(&self, tree_size: u64, log_capped: bool) -> String {
        let mut out = String::with_capacity(1024);
        out.push_str(
            "# HELP moev_gateway_requests_total Total HTTP requests by normalized route.\n",
        );
        out.push_str("# TYPE moev_gateway_requests_total counter\n");
        {
            let map = self
                .requests_by_route
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for ((method, route, status), count) in map.iter() {
                let _ = writeln!(
                    out,
                    "moev_gateway_requests_total{{method=\"{}\",path=\"{}\",status=\"{status}\"}} {count}",
                    escape_label(method),
                    escape_label(route),
                );
            }
        }
        let overflow = self.overflow_requests.load(Ordering::Relaxed);
        if overflow > 0 {
            let _ = writeln!(
                out,
                "moev_gateway_requests_total{{method=\"OTHER\",path=\"<overflow>\",status=\"0\"}} {overflow}"
            );
        }
        out.push_str("# HELP moev_gateway_tokens_billed_total Total completion tokens billed.\n");
        out.push_str("# TYPE moev_gateway_tokens_billed_total counter\n");
        let _ = writeln!(
            out,
            "moev_gateway_tokens_billed_total {}",
            self.tokens_billed_total.load(Ordering::Relaxed)
        );
        out.push_str("# HELP moev_gateway_receipts_issued_total Total signed receipts issued.\n");
        out.push_str("# TYPE moev_gateway_receipts_issued_total counter\n");
        let _ = writeln!(
            out,
            "moev_gateway_receipts_issued_total {}",
            self.receipts_issued_total.load(Ordering::Relaxed)
        );
        out.push_str("# HELP moev_gateway_streams_active Active SSE streams.\n");
        out.push_str("# TYPE moev_gateway_streams_active gauge\n");
        let _ = writeln!(
            out,
            "moev_gateway_streams_active {}",
            self.streams_active.load(Ordering::Relaxed)
        );
        out.push_str(
            "# HELP moev_gateway_transparency_tree_size Leaves in RFC 6962 transparency log.\n",
        );
        out.push_str("# TYPE moev_gateway_transparency_tree_size gauge\n");
        let _ = writeln!(out, "moev_gateway_transparency_tree_size {tree_size}");
        out.push_str(
            "# HELP moev_gateway_transparency_log_capped 1 if transparency log is full.\n",
        );
        out.push_str("# TYPE moev_gateway_transparency_log_capped gauge\n");
        let _ = writeln!(
            out,
            "moev_gateway_transparency_log_capped {}",
            u8::from(log_capped)
        );
        out.push_str("# EOF\n");
        out
    }
}

fn escape_label(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Middleware que contabiliza peticiones por [`MatchedPath`] (baja cardinalidad).
pub async fn metrics_mw(
    State(st): State<Arc<crate::routes::AppState>>,
    req: Request,
    next: Next,
) -> Response {
    let method = req.method().to_string();
    let matched = req
        .extensions()
        .get::<MatchedPath>()
        .map_or("<unmatched>", MatchedPath::as_str)
        .to_string();
    let resp = next.run(req).await;
    st.metrics
        .record_request(&method, &matched, resp.status().as_u16());
    resp
}
