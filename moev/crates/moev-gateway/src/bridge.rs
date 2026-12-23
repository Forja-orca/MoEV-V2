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
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

/// Estado de cuota en mCU (1 CU = 1000 mCU).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuotaSnapshot {
    /// Crédito aportado (receipts verificados), mCU.
    pub aporte_milli: u64,
    /// Crédito consumido, mCU.
    pub consumo_milli: u64,
    /// `aporte - consumo - holds activos` (saturado a i64): el saldo
    /// DISPONIBLE para nuevas peticiones.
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

    /// Reserva ATÓMICA del coste máximo estimado (hold) antes de despachar la
    /// petición: comprueba `saldo disponible >= milli` e inserta el hold en la
    /// misma sección crítica (dos peticiones concurrentes no pueden gastar el
    /// mismo saldo). Default: comprobación sin hold (mocks de test).
    fn reserve(&self, milli: u64) -> Result<QuotaSnapshot, GatewayError> {
        let snap = self.snapshot();
        if snap.saldo_milli < i64::try_from(milli).unwrap_or(i64::MAX) {
            Err(GatewayError::InsufficientQuota {
                saldo_milli: snap.saldo_milli,
                necesario_milli: milli,
            })
        } else {
            Ok(snap)
        }
    }

    /// Liquida un hold: libera `held_milli` y carga el consumo REAL
    /// (`tokens`, `actual_milli`) de forma atómica. Default: `consume_tokens`.
    fn settle(
        &self,
        held_milli: u64,
        tokens: u64,
        actual_milli: u64,
    ) -> Result<QuotaSnapshot, GatewayError> {
        let _ = held_milli;
        self.consume_tokens(tokens, actual_milli)
    }

    /// Libera un hold sin consumo (fallo del backend antes de servir).
    fn release(&self, held_milli: u64) {
        let _ = held_milli;
    }

    /// Busca un receipt persistido en el ledger (`kind = 0`) por su id.
    /// Default: sin persistencia (volátil).
    fn find_receipt_json(&self, id: &str) -> Option<Vec<u8>> {
        let _ = id;
        None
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

    /// Persiste una liquidación de clúster (`kind = 3`, `KIND_CLUSTER_CREDIT`,
    /// formato binario canónico `CLCR1` de `moev_core::cluster`).
    fn record_cluster_credit(&self, payload: &[u8]) -> Result<(), GatewayError> {
        let _ = payload;
        Ok(())
    }

    /// Registros `kind = 3` (`cluster_credit`) persistidos en el ledger (auditoría/tests).
    fn cluster_credit_records(&self) -> Vec<Vec<u8>> {
        Vec::new()
    }

    /// Persiste un evento/veredicto de auditoría (`kind = 4`, `KIND_AUDIT_EVENT`,
    /// formato binario canónico `AUDV1` de `moev_core::audit`).
    fn record_audit_event(&self, payload: &[u8]) -> Result<(), GatewayError> {
        let _ = payload;
        Ok(())
    }

    /// Registros `kind = 4` (`audit_event`) persistidos en el ledger.
    fn audit_event_records(&self) -> Vec<Vec<u8>> {
        Vec::new()
    }

    /// Conteo ligero de registros `kind = 4` sin clonar payloads.
    fn audit_event_count(&self) -> usize {
        self.audit_event_records().len()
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

/// Cuota volátil en memoria (F1).
///
/// Mantiene `aporte` inicial configurado y `consumo` acumulado por petición
/// servida. El reinicio del gateway restaura el `aporte` configurado —
/// explícito en la UI (F2), no es persistencia.
pub struct VolatileQuota {
    inner: Mutex<Estado>,
}

#[derive(Default)]
struct Estado {
    aporte: u64,
    consumo: u64,
    holds: u64,
}

impl VolatileQuota {
    /// `initial_milli` = aporte de partida.
    #[must_use]
    pub const fn new(initial_milli: u64) -> Self {
        Self {
            inner: Mutex::new(Estado {
                aporte: initial_milli,
                consumo: 0,
                holds: 0,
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
        snapshot_of(e.aporte, e.consumo, e.holds)
    }

    fn consume(&self, milli: u64) -> QuotaSnapshot {
        let mut e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.consumo = e.consumo.saturating_add(milli);
        snapshot_of(e.aporte, e.consumo, e.holds)
    }

    fn reserve(&self, milli: u64) -> Result<QuotaSnapshot, GatewayError> {
        let mut e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let snap = snapshot_of(e.aporte, e.consumo, e.holds);
        if snap.saldo_milli < i64::try_from(milli).unwrap_or(i64::MAX) {
            return Err(GatewayError::InsufficientQuota {
                saldo_milli: snap.saldo_milli,
                necesario_milli: milli,
            });
        }
        e.holds = e.holds.saturating_add(milli);
        Ok(snapshot_of(e.aporte, e.consumo, e.holds))
    }

    fn settle(
        &self,
        held_milli: u64,
        tokens: u64,
        actual_milli: u64,
    ) -> Result<QuotaSnapshot, GatewayError> {
        let _ = tokens;
        let mut e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.holds = e.holds.saturating_sub(held_milli);
        e.consumo = e.consumo.saturating_add(actual_milli);
        Ok(snapshot_of(e.aporte, e.consumo, e.holds))
    }

    fn release(&self, held_milli: u64) {
        let mut e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.holds = e.holds.saturating_sub(held_milli);
    }
}

fn snapshot_of(aporte: u64, consumo: u64, holds: u64) -> QuotaSnapshot {
    let a = i64::try_from(aporte).unwrap_or(i64::MAX);
    let c = i64::try_from(consumo).unwrap_or(i64::MAX);
    let h = i64::try_from(holds).unwrap_or(i64::MAX);
    QuotaSnapshot {
        aporte_milli: aporte,
        consumo_milli: consumo,
        saldo_milli: a.saturating_sub(c).saturating_sub(h),
    }
}

/// Contabilidad de consumo del motor: tokens generados → mCU según el peso
/// del modelo (§8.1). MISMA función que usa el comité.
#[must_use]
pub fn cu_consumido_milli_de(tokens_generados: u64, class: ModelClass) -> u64 {
    credit::cu_consumido_milli(tokens_generados, class.weights())
}

/// Contabilidad de aporte del motor (legacy §8.1): tokens verificados → mCU.
#[must_use]
pub fn cu_aporte_estimado_milli(tokens_verificados: u64, class: ModelClass) -> u64 {
    credit::cu_emitido_milli(tokens_verificados, class.weights(), credit::Rol::Decode)
}

/// Contabilidad de aporte `ADR-023` (`resource-hour` derivada de `T / ρ_ref`).
#[must_use]
pub fn cu_emitido_rh_milli_de(
    tokens_verificados: u64,
    rho_ref_tok_h: u64,
    hw: credit::NodeHardware,
    rol: credit::Rol,
) -> u64 {
    credit::cu_emitido_rh_milli(tokens_verificados, rho_ref_tok_h, hw, rol)
}

/// Consumo bruto `ADR-023` por fases prefill/decode sobre `cluster_eff_rh_mille`.
pub fn cu_consumido_rh_milli_de(
    tokens_prefill: u64,
    rho_pp_tok_h: u64,
    tokens_decode: u64,
    rho_tg_tok_h: u64,
    cluster_eff_rh_mille: u64,
) -> Result<u64, String> {
    credit::cu_consumido_rh_milli(
        tokens_prefill,
        rho_pp_tok_h,
        tokens_decode,
        rho_tg_tok_h,
        cluster_eff_rh_mille,
    )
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
    holds_milli: u64,
    /// Receipts persistidos (`kind = 0`) indexados por `receipt_id`.
    receipts: HashMap<String, Vec<u8>>,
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
        // Tolerancia SOLO a una cola de escritura parcial (corte de energía a
        // mitad de `append`): el resto del ledger ya es durable. Un CRC
        // inválido o cabecera mala siguen rechazando el arranque (fail-closed).
        let mut log = if path.exists() {
            let (log, removed) = SessionLog::open_recover(path)?;
            if removed > 0 {
                eprintln!(
                    "AVISO ledger de sesión: cola parcial truncada ({removed} bytes); registros íntegros: {}",
                    log.records().len()
                );
            }
            log
        } else {
            SessionLog::create(path)?
        };
        let mut aporte_milli = 0u64;
        let mut consumo_milli = 0u64;
        let mut hay_aporte = false;
        let mut receipts: HashMap<String, Vec<u8>> = HashMap::new();
        for r in log.records() {
            match r.kind {
                0 => {
                    if let Some(id) = receipt_id_of(&r.payload) {
                        receipts.insert(id, r.payload.clone());
                    }
                }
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
                holds_milli: 0,
                receipts,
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
        snapshot_of(e.aporte_milli, e.consumo_milli, e.holds_milli)
    }

    fn consume(&self, milli: u64) -> QuotaSnapshot {
        let mut e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Persistir `kind=2` en disco para no perder el descuento al reiniciar;
        // si el disco falla, no mutar memoria (consistencia fail-closed).
        match encode_record(0, milli) {
            Ok(payload) => match e.log.append(2, &payload) {
                Ok(()) => {
                    e.consumo_milli = e.consumo_milli.saturating_add(milli);
                }
                Err(err) => {
                    eprintln!("AVISO SessionLogQuota::consume no persistido: {err}");
                }
            },
            Err(err) => {
                eprintln!("AVISO SessionLogQuota::consume payload inválido: {err}");
            }
        }
        snapshot_of(e.aporte_milli, e.consumo_milli, e.holds_milli)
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
        Ok(snapshot_of(e.aporte_milli, e.consumo_milli, e.holds_milli))
    }

    fn reserve(&self, milli: u64) -> Result<QuotaSnapshot, GatewayError> {
        let mut e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let snap = snapshot_of(e.aporte_milli, e.consumo_milli, e.holds_milli);
        if snap.saldo_milli < i64::try_from(milli).unwrap_or(i64::MAX) {
            return Err(GatewayError::InsufficientQuota {
                saldo_milli: snap.saldo_milli,
                necesario_milli: milli,
            });
        }
        e.holds_milli = e.holds_milli.saturating_add(milli);
        Ok(snapshot_of(e.aporte_milli, e.consumo_milli, e.holds_milli))
    }

    fn settle(
        &self,
        held_milli: u64,
        tokens: u64,
        actual_milli: u64,
    ) -> Result<QuotaSnapshot, GatewayError> {
        let mut e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let payload = encode_record(tokens, actual_milli)?;
        if let Err(err) = e.log.append(2, &payload) {
            // No dejar el hold colgado si el disco falla.
            e.holds_milli = e.holds_milli.saturating_sub(held_milli);
            return Err(GatewayError::from(err));
        }
        e.holds_milli = e.holds_milli.saturating_sub(held_milli);
        e.consumo_milli = e.consumo_milli.saturating_add(actual_milli);
        Ok(snapshot_of(e.aporte_milli, e.consumo_milli, e.holds_milli))
    }

    fn release(&self, held_milli: u64) {
        let mut e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.holds_milli = e.holds_milli.saturating_sub(held_milli);
    }

    fn find_receipt_json(&self, id: &str) -> Option<Vec<u8>> {
        let e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.receipts.get(id).cloned()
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
        if let Some(id) = receipt_id_of(payload_json) {
            e.receipts.insert(id, payload_json.to_vec());
        }
        Ok(())
    }

    fn record_cluster_credit(&self, payload: &[u8]) -> Result<(), GatewayError> {
        let mut e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.log
            .append(moev_core::storage::KIND_CLUSTER_CREDIT, payload)?;
        Ok(())
    }

    fn cluster_credit_records(&self) -> Vec<Vec<u8>> {
        let e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.log
            .records()
            .iter()
            .filter(|r| r.kind == moev_core::storage::KIND_CLUSTER_CREDIT)
            .map(|r| r.payload.clone())
            .collect()
    }

    fn record_audit_event(&self, payload: &[u8]) -> Result<(), GatewayError> {
        let mut e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.log
            .append(moev_core::storage::KIND_AUDIT_EVENT, payload)?;
        Ok(())
    }

    fn audit_event_records(&self) -> Vec<Vec<u8>> {
        let e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.log
            .records()
            .iter()
            .filter(|r| r.kind == moev_core::storage::KIND_AUDIT_EVENT)
            .map(|r| r.payload.clone())
            .collect()
    }

    fn audit_event_count(&self) -> usize {
        let e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.log
            .records()
            .iter()
            .filter(|r| r.kind == moev_core::storage::KIND_AUDIT_EVENT)
            .count()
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
        Ok(snapshot_of(e.aporte_milli, e.consumo_milli, e.holds_milli))
    }
}

/// Extrae `receipt_id` de un receipt JSON persistido (`kind = 0`).
fn receipt_id_of(payload: &[u8]) -> Option<String> {
    serde_json::from_slice::<serde_json::Value>(payload)
        .ok()?
        .get("receipt_id")?
        .as_str()
        .map(str::to_owned)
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
