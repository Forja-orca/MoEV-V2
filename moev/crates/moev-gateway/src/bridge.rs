//! Puente con la economía de MoEV (F1+B8): contabilidad de crédito REAL del
//! motor + saldo de cuota.
//!
//! - La aritmética es LA DEL MOTOR: `moev_core::credit::cu_consumido_milli`
//!   / `cu_emitido_milli` (§8.1, entera, truncamiento documentado). El
//!   gateway no tiene su propia aritmética de crédito — nada de contadores
//!   inventados.
//! - El saldo vive en un [`QuotaReader`]. En F1 era volátil
//!   ([`VolatileQuota`]); desde B8 existe [`SessionLogQuota`], que carga y
//!   reconstruye el saldo sobre el ledger de sesión REAL de
//!   `moev_core::storage::SessionLog` (append-only, CRC32): el saldo
//!   sobrevive reinicios y un registro corrupto RECHAZA el arranque
//!   (fail-closed, `GatewayError::Storage("crc inválido")`).

use crate::config::ModelClass;
use crate::error::GatewayError;
use moev_core::credit;
use moev_core::storage::{LogRecord, SessionLog};
use std::path::Path;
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
    /// Carga consumo REAL con su desglose de tokens (B8): el ledger de
    /// sesión registra ambos (`kind=2`, §8.1) y el cargo ES fallable — un
    /// fallo de disco NO consume en memoria ni en disco (fail-closed). El
    /// volátil ignora el desglose y solo acumula mCU.
    fn consume_tokens(&self, tokens: u64, milli: u64) -> Result<QuotaSnapshot, GatewayError> {
        let _ = tokens;
        Ok(self.consume(milli))
    }
    /// `true` si el saldo sobrevive reinicios (SessionLog en disco).
    /// La UI (F2/B12) usa esto para decidir el banner de cuota volátil.
    fn is_persistent(&self) -> bool {
        false
    }

    /// Descarga al disco lo que quede pendiente (hook de cierre, B8/F2).
    /// Default: no-op honesta (el volátil no tiene disco). El append de
    /// [`SessionLog`] ya hace `sync_all` por registro, así que en la
    /// práctica el ledger nunca queda con bytes sin descargar.
    fn flush_ledger(&self) -> Result<(), GatewayError> {
        Ok(())
    }

    /// Persiste un receipt firmado (`kind = 0`, ignorado por la suma de cuota)
    /// en el ledger de sesión cuando el backend es persistente (iter-47).
    fn record_receipt_json(&self, payload_json: &[u8]) -> Result<(), GatewayError> {
        let _ = payload_json;
        Ok(())
    }
}

/// Escritura de registros de cuota (B8): el lado escribano del ledger
/// (el aporte llega con receipts F3; hasta entonces solo `consume_tokens`).
pub trait QuotaWriter: Send + Sync {
    /// Registra aporte verificado (tokens + mCU, `kind=1`).
    ///
    /// # Errors
    /// [`GatewayError::Storage`] si el append al ledger falla.
    fn record_aporte(&self, tokens: u64, milli: u64) -> Result<QuotaSnapshot, GatewayError>;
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
        let e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        snapshot_of(e.aporte_milli, e.consumo_milli)
    }

    fn consume(&self, milli: u64) -> QuotaSnapshot {
        let mut e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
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

/// Cuota PERSISTENTE (B8) sobre el ledger de sesión real
/// (`moev_core::storage::SessionLog`, append-only con CRC32 por registro).
///
/// Codificación de los registros de cuota:
/// - `kind=1` (tokens/aporte): payload JSON `{"tokens":T,"milli":M}`.
/// - `kind=2` (stats/consumo): payload JSON `{"tokens":T,"milli":M}`.
/// - Otros `kind` (0 = receipts, desconocidos) se IGNORAN en la
///   reconstrucción — el ledger es compartido, la cuota solo suma los suyos.
///
/// Reconstrucción al arrancar: `Σ kind=1 − Σ kind=2`. Un registro con CRC
/// inválido o un payload ilegible RECHAZA el arranque con
/// [`GatewayError::Storage`] (fail-closed: mejor no arrancar que inventar
/// un saldo).
#[derive(Debug)]
pub struct SessionLogQuota {
    inner: Mutex<EstadoLog>,
}

#[derive(Debug)]
struct EstadoLog {
    log: SessionLog,
    aporte_milli: u64,
    consumo_milli: u64,
}

impl SessionLogQuota {
    /// Abre (o crea) el ledger en `path` y reconstruye el saldo.
    ///
    /// Si el ledger es NUEVO (o existe pero aún no tiene ningún registro de
    /// aporte — p. ej. un crash entre `create` y el primer append), escribe
    /// el registro de aporte inicial `initial_milli`; si ya tiene registros,
    /// el saldo sale EXCLUSIVAMENTE de ellos (un reinicio nunca re-aporta).
    ///
    /// # Errors
    /// [`GatewayError::Storage`] si el fichero no puede abrirse/crearse, la
    /// cadena de CRC falla (`"crc inválido"`, registro truncado, cabecera
    /// inválida) o un payload de cuota es ilegible.
    pub fn open(path: &Path, initial_milli: u64) -> Result<Self, GatewayError> {
        let mut log = if path.exists() {
            SessionLog::open(path)?
        } else {
            SessionLog::create(path)?
        };
        let mut aporte_milli = 0u64;
        let mut consumo_milli = 0u64;
        let mut hay_aporte = false;
        for r in log.records() {
            match r.kind {
                1 => {
                    let (t, m) = decode_record(&r.payload)?;
                    let _ = t;
                    aporte_milli = aporte_milli.saturating_add(m);
                    hay_aporte = true;
                }
                2 => {
                    let (_, m) = decode_record(&r.payload)?;
                    consumo_milli = consumo_milli.saturating_add(m);
                }
                _ => {}
            }
        }
        if !hay_aporte {
            let payload = encode_record(0, initial_milli)?;
            log.append(1, &payload)?;
            aporte_milli = initial_milli;
        }
        Ok(Self {
            inner: Mutex::new(EstadoLog {
                log,
                aporte_milli,
                consumo_milli,
            }),
        })
    }

    /// Registros del ledger subyacente (para UI/auditoría; copia barata).
    ///
    /// # Errors
    /// [`GatewayError::Storage`] si el mutex está envenenado.
    pub fn log_records(&self) -> Result<Vec<LogRecord>, GatewayError> {
        let e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(e.log.records().to_vec())
    }
}

impl QuotaReader for SessionLogQuota {
    fn snapshot(&self) -> QuotaSnapshot {
        let e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        snapshot_of(e.aporte_milli, e.consumo_milli)
    }

    fn consume(&self, milli: u64) -> QuotaSnapshot {
        let mut e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.consumo_milli = e.consumo_milli.saturating_add(milli);
        snapshot_of(e.aporte_milli, e.consumo_milli)
    }

    fn consume_tokens(&self, tokens: u64, milli: u64) -> Result<QuotaSnapshot, GatewayError> {
        let mut e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // El registro se escribe ANTES de actualizar el contador: si el
        // append falla, el cargo no acontece (fail-closed, sin saldo
        // fantasma en memoria).
        let payload = encode_record(tokens, milli)?;
        e.log.append(2, &payload)?;
        e.consumo_milli = e.consumo_milli.saturating_add(milli);
        Ok(snapshot_of(e.aporte_milli, e.consumo_milli))
    }

    fn is_persistent(&self) -> bool {
        true
    }

    fn flush_ledger(&self) -> Result<(), GatewayError> {
        Ok(())
    }

    fn record_receipt_json(&self, payload_json: &[u8]) -> Result<(), GatewayError> {
        let mut e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.log.append(0, payload_json)?;
        Ok(())
    }
}

impl QuotaWriter for SessionLogQuota {
    fn record_aporte(&self, tokens: u64, milli: u64) -> Result<QuotaSnapshot, GatewayError> {
        let mut e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.log.append(1, &encode_record(tokens, milli)?)?;
        e.aporte_milli = e.aporte_milli.saturating_add(milli);
        Ok(snapshot_of(e.aporte_milli, e.consumo_milli))
    }
}

/// Payload JSON de un registro de cuota: `{"tokens":T,"milli":M}`.
fn encode_record(tokens: u64, milli: u64) -> Result<Vec<u8>, GatewayError> {
    serde_json::to_vec(&serde_json::json!({"tokens": tokens, "milli": milli}))
        .map_err(|e| GatewayError::Storage(format!("payload de cuota ilegible: {e}")))
}

/// Decodifica `{"tokens":T,"milli":M}`; cualquier cosa distinta es un error
/// de storage (el ledger es binario+CRC: un payload alterado con CRC válido
/// solo puede venir de un productor ajeno).
fn decode_record(payload: &[u8]) -> Result<(u64, u64), GatewayError> {
    let v: serde_json::Value = serde_json::from_slice(payload)
        .map_err(|e| GatewayError::Storage(format!("registro de cuota ilegible: {e}")))?;
    let tokens = v
        .get("tokens")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| GatewayError::Storage("registro de cuota sin tokens".into()))?;
    let milli = v
        .get("milli")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| GatewayError::Storage("registro de cuota sin milli".into()))?;
    Ok((tokens, milli))
}
