//! C1 Monitor — esquema tipado de métricas (serde estricto, sin texto libre).

use serde::{Deserialize, Serialize};

/// Resultado del healthcheck de actualización (C1, tercera métrica enum).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Healthcheck {
    Pass,
    Fail,
    Pending,
}

/// Snapshot de métricas del esquema validado (`config/agent_rules.toml`).
/// `deny_unknown_fields`: cualquier campo extra rechaza el snapshot
/// completo — el Monitor no adivina.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetricSnapshot {
    pub ts_ms: u64,
    pub cpu_usage: f64,
    pub vram_free: u64,
    pub quic_handshake_failures: u32,
    pub receipt_verification_failures: u32,
    pub update_healthcheck_result: Healthcheck,
    pub peer_rtt_p95: f64,
    pub prefill_chunk_latency: f64,
    pub decode_latency_p95: f64,
    pub peer_uptime: f64,
}

/// Error del Monitor: el snapshot viola el esquema o la física de los valores.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MonitorError {
    SchemaViolation(String),
    NonFinite(String),
    OutOfRange(String),
}

impl core::fmt::Display for MonitorError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::SchemaViolation(m) => write!(f, "esquema inválido: {m}"),
            Self::NonFinite(m) => write!(f, "valor no finito: {m}"),
            Self::OutOfRange(m) => write!(f, "fuera de rango: {m}"),
        }
    }
}

impl MetricSnapshot {
    /// Valida tipos, finitud y rangos físicos. Sin esto, un sensor mentiroso
    /// (NaN, porcentajes >100) envenenaría el árbol de fallos.
    ///
    /// # Errors
    /// [`MonitorError::NonFinite`] ante NaN/inf; [`MonitorError::OutOfRange`]
    /// ante cpu fuera de [0,100] o valores negativos.
    pub fn validate(&self) -> Result<(), MonitorError> {
        for (name, v) in [
            ("cpu_usage", self.cpu_usage),
            ("peer_rtt_p95", self.peer_rtt_p95),
            ("prefill_chunk_latency", self.prefill_chunk_latency),
            ("decode_latency_p95", self.decode_latency_p95),
            ("peer_uptime", self.peer_uptime),
        ] {
            if !v.is_finite() {
                return Err(MonitorError::NonFinite(name.to_string()));
            }
        }
        if !(0.0..=100.0).contains(&self.cpu_usage) {
            return Err(MonitorError::OutOfRange("cpu_usage".to_string()));
        }
        if self.peer_rtt_p95 < 0.0
            || self.prefill_chunk_latency < 0.0
            || self.decode_latency_p95 < 0.0
            || self.peer_uptime < 0.0
        {
            return Err(MonitorError::OutOfRange("negativo".to_string()));
        }
        // C4 caos iter-9 (chaos-omission): cota física de vram — un sensor
        // mentiroso con el sentinel u64::MAX (campo omitido) antes envenenaba
        // silenciosamente la regla de recurso.
        if self.vram_free > VRAM_FREE_MAX_MB {
            return Err(MonitorError::OutOfRange(
                "vram_free fuera de cota física".to_string(),
            ));
        }
        Ok(())
    }
}

/// Cota física de `vram_free` en MB (16 TiB): nada real la supera; el
/// sentinel `u64::MAX` de un sensor que omite el campo, sí.
pub const VRAM_FREE_MAX_MB: u64 = 1 << 24;

/// Edad máxima aceptable de un snapshot (ms).
///
/// 5 s según el mandato iter-10 (caos: reloj desviado 5 s debe detectarse y
/// rechazarse; D-20). El reloj del monitor (`now_ms`) debe estar a menos de
/// esto del reloj del sensor (`ts_ms`).
pub const STALENESS_MAX_MS: u64 = 5_000;

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> MetricSnapshot {
        MetricSnapshot {
            ts_ms: 1_000,
            cpu_usage: 40.0,
            vram_free: 8_192,
            quic_handshake_failures: 0,
            receipt_verification_failures: 0,
            update_healthcheck_result: Healthcheck::Pass,
            peer_rtt_p95: 20.0,
            prefill_chunk_latency: 120.0,
            decode_latency_p95: 90.0,
            peer_uptime: 72.0,
        }
    }

    #[test]
    fn valida_snapshot_sano() {
        assert_eq!(base().validate(), Ok(()));
    }

    #[test]
    fn rechaza_nan_y_rango() {
        let mut s = base();
        s.cpu_usage = f64::NAN;
        assert!(matches!(s.validate(), Err(MonitorError::NonFinite(_))));
        let mut s = base();
        s.cpu_usage = 120.0;
        assert!(matches!(s.validate(), Err(MonitorError::OutOfRange(_))));
    }

    #[test]
    fn rechaza_campos_desconocidos() {
        let raw = r#"{"ts_ms":1,"cpu_usage":1.0,"vram_free":1,"quic_handshake_failures":0,
            "receipt_verification_failures":0,"update_healthcheck_result":"PASS",
            "peer_rtt_p95":1.0,"prefill_chunk_latency":1.0,"decode_latency_p95":1.0,
            "peer_uptime":1.0,"campo_intruso":42}"#;
        let r: Result<MetricSnapshot, _> = serde_json::from_str(raw);
        assert!(r.is_err(), "deny_unknown_fields debe rechazar el intruso");
    }

    #[test]
    fn esquema_acepta_json_valido() {
        let raw = r#"{"ts_ms":1,"cpu_usage":50.5,"vram_free":1024,"quic_handshake_failures":3,
            "receipt_verification_failures":0,"update_healthcheck_result":"PASS",
            "peer_rtt_p95":15.0,"prefill_chunk_latency":100.0,"decode_latency_p95":80.0,
            "peer_uptime":10.0}"#;
        let s: MetricSnapshot = serde_json::from_str(raw).expect("json válido");
        assert_eq!(s.validate(), Ok(()));
    }
}
