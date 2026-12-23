//! [A] Justicia del desvío: DRR ponderado (Shreedhar & Varghese, SIGCOMM
//! 1995) — pieza del bucle de rotación (ADR-019).
//!
//! Cada cluster `i` tiene un peso `w_i` en per-mille tomado del sistema de
//! crédito REAL (`credit::Rol::per_mille`: decode 1000, prefill 800, frío
//! 300, auditoría 1200 — el mismo peso que liquida CU, §8.1). En cada ronda
//! recibe déficit `Q_i = q·w_i`; sirve mientras tenga déficit y cola. El
//! déficit se acapara en `2·Q_i` para que un cluster ocioso no acumule
//! ráfagas ilimitadas al reactivarse.
//!
//! Garantía (teorema de Shreedhar–Varghese): para dos clusters backlogged
//! durante una misma ventana, `|S_i/w_i − S_j/w_j| ≤ Q_i/w_i + Q_j/w_j = 2q`
//! — INDEPENDIENTE de N y de los w: un cluster pequeño en una federación de
//! 10.000 tiene exactamente la misma garantía que en una de 10 (justicia
//! fractal). Referencia ejecutable: `scripts/rotation_model.py` [A].

use crate::error::CoreError;

/// Planificador DRR ponderado por aporte.
#[derive(Debug, Clone)]
pub struct Wdrr {
    /// Pesos per-mille (uno por cluster).
    weights: Vec<u32>,
    /// Quantum base `q`: unidades de servicio por unidad de peso.
    quantum: u32,
    /// Déficit pendiente por cluster (unidades de servicio).
    deficits: Vec<u64>,
}

impl Wdrr {
    /// Crea el planificador. `weights` no vacío y `quantum ≥ 1`.
    ///
    /// # Errors
    /// [`CoreError::Rotation`] si `weights` está vacío o `quantum` es 0.
    pub fn new(weights: Vec<u32>, quantum: u32) -> Result<Self, CoreError> {
        if weights.is_empty() {
            return Err(CoreError::Rotation(
                "weights vacío: mínimo 1 cluster".into(),
            ));
        }
        if quantum == 0 {
            return Err(CoreError::Rotation(
                "quantum 0: la cota 2q exige q ≥ 1".into(),
            ));
        }
        if weights.contains(&0) {
            return Err(CoreError::Rotation(
                "weight 0 prohibido: provoca inanición y rompe S_i/w_i".into(),
            ));
        }
        Ok(Self {
            deficits: vec![0; weights.len()],
            weights,
            quantum,
        })
    }

    /// Inicia una ronda: añade `Q_i = q·w_i` de déficit con cap `2·Q_i`.
    pub fn begin_round(&mut self) {
        let q = u128::from(self.quantum);
        for (i, w) in self.weights.iter().enumerate() {
            let grant = q.saturating_mul(u128::from(*w));
            let next = u128::from(self.deficits[i])
                .saturating_add(grant)
                .min(grant.saturating_mul(2));
            self.deficits[i] = u64::try_from(next).unwrap_or(u64::MAX);
        }
    }

    /// Déficit disponible del cluster `i` (unidades que puede servir).
    #[must_use]
    pub fn grant(&self, i: usize) -> u64 {
        self.deficits[i]
    }

    /// Consume `n` unidades servidas del cluster `i` (saturante).
    pub fn consume(&mut self, i: usize, n: u64) {
        self.deficits[i] = self.deficits[i].saturating_sub(n);
    }

    /// Quantum base `q`.
    #[must_use]
    pub const fn quantum(&self) -> u32 {
        self.quantum
    }

    /// Pesos per-mille.
    #[must_use]
    pub fn weights(&self) -> &[u32] {
        &self.weights
    }
}

#[cfg(test)]
mod tests {
    use super::Wdrr;
    use crate::credit::Rol;

    /// Pesos REALES del sistema de crédito (§8.1) para 10 clusters.
    fn pesos_rol() -> Vec<u32> {
        [
            Rol::Decode,
            Rol::Prefill,
            Rol::Frio,
            Rol::Auditoria,
            Rol::Decode,
            Rol::Prefill,
            Rol::Frio,
            Rol::Auditoria,
            Rol::Prefill,
            Rol::Decode,
        ]
        .iter()
        .map(|r| r.per_mille())
        .collect()
    }

    #[test]
    fn saturacion_reparto_exacto_y_cota_2q() {
        let pesos = pesos_rol();
        let q: u64 = 50;
        let mut w = Wdrr::new(pesos.clone(), 50).expect("pesos válidos");
        let n = pesos.len();
        let mut queues: Vec<u64> = pesos.iter().map(|w| (3 * q * u64::from(*w)) / 2).collect();
        let mut served = vec![0u64; n];
        for _ in 0..300 {
            w.begin_round();
            for i in 0..n {
                let take = w.grant(i).min(queues[i]);
                w.consume(i, take);
                queues[i] -= take;
                served[i] += take;
                queues[i] += (3 * q * u64::from(pesos[i])) / 2;
            }
        }
        let total_w: u64 = pesos.iter().map(|w| u64::from(*w)).sum();
        // cota en su FORMA EXACTA sin divisiones:
        // |S_i/w_i − S_j/w_j| ≤ 2q ⟺ |S_i·w_j − S_j·w_i| ≤ 2q·w_i·w_j
        for i in 0..n {
            for j in 0..n {
                let lhs = served[i] * u64::from(pesos[j]);
                let rhs = served[j] * u64::from(pesos[i]);
                let bound = 2 * q * u64::from(pesos[i]) * u64::from(pesos[j]);
                assert!(
                    lhs.abs_diff(rhs) <= bound,
                    "cota 2q violada ({i},{j}): {lhs} vs {rhs}, cota {bound}"
                );
            }
        }
        // caso de igualdad en saturación: cada ronda consume EXACTAMENTE
        // Q_i (cola 2·Q_i ≥ grant) → S_i·w_j = S_j·w_i para todo par
        for i in 0..n {
            for j in 0..n {
                assert_eq!(
                    served[i] * u64::from(pesos[j]),
                    served[j] * u64::from(pesos[i]),
                    "reparto exacto esperado en saturación ({i},{j})"
                );
            }
        }
        let _ = total_w;
    }

    #[test]
    fn cap_y_transitorio_desde_activacion() {
        let pesos = pesos_rol();
        let q: u64 = 50;
        let mut w = Wdrr::new(pesos.clone(), 50).expect("pesos válidos");
        let n = pesos.len();
        let inflow = |i: usize| (3 * q * u64::from(pesos[i])) / 2;
        let mut queues: Vec<u64> = vec![0; n];
        let mut served = vec![0u64; n];
        for ronda in 0..20u64 {
            w.begin_round();
            if ronda == 2 {
                // el cluster 0 estuvo OCIOSO 2 rondas: el cap debe limitar su
                // déficit a 2·Q_0 (sin ráfaga ilimitada)
                assert!(w.grant(0) <= 2 * q * u64::from(pesos[0]), "cap 2·Q violado");
            }
            for i in 0..n {
                if i == 0 && ronda < 2 {
                    continue; // ocioso
                }
                let take = w.grant(i).min(queues[i]);
                w.consume(i, take);
                queues[i] -= take;
                served[i] += take;
                queues[i] += inflow(i);
            }
        }
        // cota 2q en su forma exacta (sin divisiones), midiendo TODO el
        // servicio: el cap de déficit es lo que mantiene la desviación
        // acotada pese a las 2 rondas ociosas del cluster 0
        for i in 0..n {
            for j in 0..n {
                let lhs = served[i] * u64::from(pesos[j]);
                let rhs = served[j] * u64::from(pesos[i]);
                let bound = 2 * q * u64::from(pesos[i]) * u64::from(pesos[j]);
                assert!(
                    lhs.abs_diff(rhs) <= bound,
                    "cota 2q violada en transitorio ({i},{j}): {lhs} vs {rhs}, cota {bound}"
                );
            }
        }
    }

    #[test]
    fn rechaza_pesos_vacios_y_quantum_cero() {
        assert!(Wdrr::new(Vec::new(), 50).is_err());
        assert!(Wdrr::new(vec![1000], 0).is_err());
        assert!(Wdrr::new(vec![1000, 0], 50).is_err());
        let mut big = Wdrr::new(vec![u32::MAX], u32::MAX).expect("big");
        big.begin_round();
        assert_eq!(big.grant(0), u64::from(u32::MAX) * u64::from(u32::MAX));
        big.begin_round();
        assert_eq!(big.grant(0), u64::MAX);
    }
}
