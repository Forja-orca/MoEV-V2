//! [D] Dedup idempotente `(epoch, seq)` del handoff make-before-break —
//! pieza del bucle de rotación (ADR-019).
//!
//! Durante la ventana de solape del handoff los clusters A y B sirven A LA
//! VEZ (condición de cero pérdidas: `μ_A + μ_B ≥ λ`, docs/ROTACION_
//! FRACTAL.md §4): el mismo `(epoch, seq)` puede llegar dos veces y los
//! duplicados deben ser inocuos. Este guard decide si un `(epoch, seq)` es
//! NUEVO (aplicar al ledger) o duplicado/replay/out-of-order (ignorar); el
//! replay NO muta el estado (criterio de cierre ISS-8 (c)).
//!
//! Reglas: `seq ≥ 1` (0 reservado a "sin secuencia"); un `(epoch, seq)`
//! visto nunca se acepta dos veces; por epoch la secuencia es monótona
//! (`seq > last`); los huecos los cubre el re-sync por ancla
//! (`HANDOFF_CONTRACT.md` §3/§5), no este plano.

use std::collections::BTreeMap;

/// Guard de dedup `(epoch, seq)` en memoria `O(epochs)` (sin `HashSet` redundante, `FC-21`).
#[derive(Debug, Clone, Default)]
pub struct EpochSeqGuard {
    /// Última secuencia aceptada por epoch.
    last: BTreeMap<u32, u64>,
    /// Total de pares aceptados (O(1)).
    accepted: usize,
}

impl EpochSeqGuard {
    /// Guard vacío.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registra `(epoch, seq)`: `true` = NUEVO (aplicar), `false` =
    /// duplicado, replay u out-of-order (ignorar, el estado no cambia).
    pub fn apply(&mut self, epoch: u32, seq: u64) -> bool {
        if seq == 0 {
            return false;
        }
        let last = self.last.entry(epoch).or_insert(0);
        if seq > *last {
            *last = seq;
            self.accepted = self.accepted.saturating_add(1);
            true
        } else {
            false
        }
    }

    /// ¿Ya fue superada o aceptada esa secuencia en este epoch?
    #[must_use]
    pub fn is_duplicate(&self, epoch: u32, seq: u64) -> bool {
        seq >= 1 && self.last.get(&epoch).is_some_and(|&l| seq <= l)
    }

    /// Última secuencia aceptada del epoch (None si ninguno).
    #[must_use]
    pub fn last_seq(&self, epoch: u32) -> Option<u64> {
        self.last.get(&epoch).copied()
    }

    /// Pares aceptados en total.
    #[must_use]
    pub const fn seen_count(&self) -> usize {
        self.accepted
    }
}

#[cfg(test)]
mod tests {
    use super::EpochSeqGuard;

    #[test]
    fn replay_no_muta_estado() {
        let mut g = EpochSeqGuard::new();
        for seq in 1..=100u64 {
            assert!(g.apply(7, seq), "seq {seq} nueva debe aceptarse");
        }
        assert_eq!(g.seen_count(), 100);
        assert_eq!(g.last_seq(7), Some(100));
        // replay completo: nada se acepta y el estado no cambia
        for seq in 1..=100u64 {
            assert!(!g.apply(7, seq), "replay de seq {seq} debe rechazarse");
        }
        assert_eq!(g.seen_count(), 100);
        assert_eq!(g.last_seq(7), Some(100));
        // replay entrelazado con trabajo nuevo del sucesor
        assert!(g.apply(8, 1), "nuevo epoch continúa desde la ancla");
        assert!(!g.apply(7, 50), "duplicado del epoch viejo, tras el corte");
        assert_eq!(g.seen_count(), 101);
    }

    #[test]
    fn orden_monotono_y_huecos() {
        let mut g = EpochSeqGuard::new();
        assert!(
            g.apply(1, 5),
            "primer seq del epoch (hueco inicial permitido)"
        );
        assert!(!g.apply(1, 3), "out-of-order se rechaza");
        assert!(g.apply(1, 6));
        assert!(!g.apply(1, 5), "duplicado exacto");
        assert!(!g.apply(1, 0), "seq 0 reservada");
        assert_eq!(g.last_seq(1), Some(6));
    }

    #[test]
    fn epochs_independientes() {
        let mut g = EpochSeqGuard::new();
        assert!(g.apply(3, 10));
        assert!(g.apply(4, 1), "otro epoch: secuencia propia");
        assert_eq!(g.last_seq(3), Some(10));
        assert_eq!(g.last_seq(4), Some(1));
    }
}
