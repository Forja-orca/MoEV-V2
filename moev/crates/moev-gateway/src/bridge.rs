//! Puente con la economía de MoEV (F1): contabilidad de crédito REAL del
//! motor + saldo de cuota.
//!
//! - La aritmética es LA DEL MOTOR: `moev_core::credit::cu_consumido_milli`
//!   / `cu_emitido_milli` (§8.1, entera, truncamiento documentado). El
//!   gateway no tiene su propia aritmética de crédito — nada de contadores
//!   inventados.
//! - El saldo vive en un [`QuotaReader`]. En F1 es volátil
//!   ([`VolatileQuota`]); cuando moev-node publique la codificación del
//!   ledger de crédito (iter-37), se implementa el mismo trait sobre
//!   `SessionLog` — el contrato ya está fijado aquí.

use crate::config::ModelClass;
use moev_core::credit;
use std::sync::Mutex;

/// Estado de cuota en mCU (1 CU = 1000 mCU).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuotaSnapshot {
    /// Crédito aportado (receipts verificados), mCU.
    pub aporte_milli: u64,
    /// Crédito consumido, mCU.
    pub consumo_milli: u64,
    /// `aporte - consumo` (saturado a i64 para el guard pre-petición).
    pub saldo_milli: i64,
}

/// Fuente de cuota (lectura + cargo del consumo).
pub trait QuotaReader: Send + Sync {
    /// Lectura atómica del estado.
    fn snapshot(&self) -> QuotaSnapshot;
    /// Descuenta consumo REAL (mCU) y devuelve el estado tras el cargo.
    fn consume(&self, milli: u64) -> QuotaSnapshot;
}

/// Cuota volátil en memoria (F1): `aporte` inicial configurado, `consumo`
/// acumulado por petición servida. El reinicio del gateway restaura el
/// `aporte` configurado — explícito en la UI (F2), no es persistencia.
pub struct VolatileQuota {
    inner: Mutex<Estado>,
}

#[derive(Default)]
struct Estado {
    aporte_milli: u64,
    consumo_milli: u64,
}

impl VolatileQuota {
    /// `initial_milli` = aporte de partida.
    #[must_use]
    pub const fn new(initial_milli: u64) -> Self {
        Self {
            inner: Mutex::new(Estado {
                aporte_milli: initial_milli,
                consumo_milli: 0,
            }),
        }
    }
}

impl QuotaReader for VolatileQuota {
    fn snapshot(&self) -> QuotaSnapshot {
        let e = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        snapshot_of(e.aporte_milli, e.consumo_milli)
    }

    fn consume(&self, milli: u64) -> QuotaSnapshot {
        let mut e = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        e.consumo_milli = e.consumo_milli.saturating_add(milli);
        snapshot_of(e.aporte_milli, e.consumo_milli)
    }
}

fn snapshot_of(aporte: u64, consumo: u64) -> QuotaSnapshot {
    let a = i64::try_from(aporte).unwrap_or(i64::MAX);
    let c = i64::try_from(consumo).unwrap_or(i64::MAX);
    QuotaSnapshot {
        aporte_milli: aporte,
        consumo_milli: consumo,
        saldo_milli: a.saturating_sub(c),
    }
}

/// Contabilidad de consumo del motor: tokens generados → mCU según el peso
/// del modelo (§8.1). MISMA función que usa el comité.
#[must_use]
pub fn cu_consumido_milli_de(tokens_generados: u64, class: ModelClass) -> u64 {
    credit::cu_consumido_milli(tokens_generados, class.weights())
}

/// Contabilidad de aporte del motor: tokens verificados → mCU (rol Decode
/// por defecto en F1; el rol por petición llega con el binding de receipts).
#[must_use]
pub fn cu_aporte_estimado_milli(tokens_verificados: u64, class: ModelClass) -> u64 {
    credit::cu_emitido_milli(tokens_verificados, class.weights(), credit::Rol::Decode)
}