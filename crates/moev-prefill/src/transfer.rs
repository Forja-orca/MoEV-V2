//! Transferencia paralela de la `KV` comprimida al comité de decode o al
//! cliente (mandato C3).
//!
//! Cada nodo productor de un chunk envía SU bloque de `KV` una sola vez, en
//! PARALELO con los demás: el tiempo es el MÁXIMO de los tiempos
//! individuales + un RTT de confirmación — no la suma en serie. La
//! comparación contra `serial_time_s` está en los benchmarks para mostrar
//! la mejora del diseño (y en `PREFILL_LIMITS.md` para el análisis del
//! cuello de botella: el nodo con el enlace más lento del conjunto manda).

// bytes→f64 para el modelo de tiempo: magnitudes ≪ 2^53 (R-16)
#![allow(clippy::cast_precision_loss)]

/// Plan de transferencia: una entrada por productor `(bytes, bw_bytes/s)`.
#[derive(Debug, Clone, PartialEq)]
pub struct TransferPlan {
    entries: Vec<(u64, f64)>,
    rtt_s: f64,
}

impl TransferPlan {
    /// Plan vacío con el RTT de confirmación.
    #[must_use]
    pub const fn new(rtt_s: f64) -> Self {
        Self {
            entries: Vec::new(),
            rtt_s,
        }
    }

    /// Añade la transferencia de un productor.
    pub fn push(&mut self, bytes: u64, bandwidth_bps: f64) {
        self.entries.push((bytes, bandwidth_bps));
    }

    /// Tiempo PARALELO (el del diseño): `max(bytes_i / bw_i) + RTT`.
    #[must_use]
    pub fn parallel_time_s(&self) -> f64 {
        let slowest = self
            .entries
            .iter()
            .map(|(bytes, bw)| *bytes as f64 / bw.max(1.0))
            .fold(0.0_f64, f64::max);
        slowest + self.rtt_s
    }

    /// Tiempo EN SERIE (contrafactual v1.1): `sum(bytes_i / bw_i) + RTT`.
    #[must_use]
    pub fn serial_time_s(&self) -> f64 {
        let total = self
            .entries
            .iter()
            .map(|(bytes, bw)| *bytes as f64 / bw.max(1.0))
            .sum::<f64>();
        total + self.rtt_s
    }

    /// Bytes totales transferidos.
    #[must_use]
    pub fn total_bytes(&self) -> u64 {
        self.entries.iter().map(|(b, _)| *b).sum::<u64>()
    }

    /// Número de productores participantes.
    #[must_use]
    pub const fn n_producers(&self) -> usize {
        self.entries.len()
    }
}
