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

    /// Copia de los receipts JSON persistidos (`kind = 0`) para recuperar el
    /// `cu_used_milli` de un `AUDC1` sin liquidar (`iter-78`). Default: vacío
    /// (cuota volátil sin ledger).
    fn receipt_json_snapshot(&self) -> Vec<Vec<u8>> {
        Vec::new()
    }
    /// `true` si el saldo sobrevive reinicios (SessionLog en disco).
    /// La UI (F2/B12) usa esto para decidir el banner de cuota volátil.
    fn is_persistent(&self) -> bool {
        false
    }

    /// `true` si el ledger subyacente usa `MOEVLOG2` tamper-proof
    /// (firma Ed25519 + Merkle RFC 6962 + `.sl.hwm`, `iter-92`, `ADR-038`).
    fn is_tamper_proof(&self) -> bool {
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

    /// Persiste una ronda verificada `DRND1` (`kind = 7`, `KIND_DRAND_BEACON`).
    fn record_drand_beacon(&self, payload: &[u8]) -> Result<(), GatewayError> {
        let _ = payload;
        Ok(())
    }

    /// Registros `kind = 7` (`DRND1`) persistidos en el ledger.
    fn drand_beacon_records(&self) -> Vec<Vec<u8>> {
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

    /// Persiste un desafío de auditoría aceptado (`kind = 15`,
    /// `KIND_AUDIT_CHALLENGE`, formato binario canónico `AUCH1`, `iter-87`).
    fn record_audit_challenge(&self, payload: &[u8]) -> Result<(), GatewayError> {
        let _ = payload;
        Ok(())
    }

    /// Registros `kind = 15` (`AUCH1`) persistidos en el ledger.
    fn audit_challenge_records(&self) -> Vec<Vec<u8>> {
        Vec::new()
    }

    /// Conteo ligero de desafíos `kind = 15` sin clonar payloads.
    fn audit_challenge_count(&self) -> usize {
        self.audit_challenge_records().len()
    }

    /// Persiste un reclamo firmado de delator (`kind = 16`,
    /// `KIND_DELATOR_CLAIM`, formato binario canónico `DELA1`, `iter-92`).
    fn record_delator_claim(&self, payload: &[u8]) -> Result<(), GatewayError> {
        let _ = payload;
        Ok(())
    }

    /// Registros `kind = 16` (`DELA1`) persistidos en el ledger.
    fn delator_claim_records(&self) -> Vec<Vec<u8>> {
        Vec::new()
    }

    /// Conteo ligero de reclamos `kind = 16` sin clonar payloads.
    fn delator_claim_count(&self) -> usize {
        self.delator_claim_records().len()
    }

    /// Persiste un certificado de auditoría (`kind = 8`, `AUDC1`). Default: no-op.
    fn record_audit_certificate(&self, payload: &[u8]) -> Result<(), GatewayError> {
        let _ = payload;
        Ok(())
    }

    /// Registros `kind = 8` (`AUDC1`) persistidos en el ledger.
    fn audit_certificate_records(&self) -> Vec<Vec<u8>> {
        Vec::new()
    }

    /// Conteo ligero de certificados `kind = 8` sin clonar payloads.
    fn audit_certificate_count(&self) -> usize {
        self.audit_certificate_records().len()
    }

    /// Persiste una liquidación de auditoría (`kind = 9`, `KIND_AUDIT_PAYOUT`,
    /// formato binario canónico `AUPA1` de `moev_core::credit`). Default: no-op.
    fn record_audit_payout(&self, payload: &[u8]) -> Result<(), GatewayError> {
        let _ = payload;
        Ok(())
    }

    /// Registros `kind = 9` (`AUPA1`) persistidos en el ledger.
    fn audit_payout_records(&self) -> Vec<Vec<u8>> {
        Vec::new()
    }

    /// Conteo ligero de liquidaciones `kind = 9` sin clonar payloads.
    fn audit_payout_count(&self) -> usize {
        self.audit_payout_records().len()
    }

    /// Persiste un slash de colateral de ganancias (`kind = 14`, `COLS1`,
    /// `iter-86`). Default: no-op.
    fn record_collateral_slash(&self, payload: &[u8]) -> Result<(), GatewayError> {
        let _ = payload;
        Ok(())
    }

    /// Registros `kind = 14` (`COLS1`) persistidos en el ledger.
    fn collateral_slash_records(&self) -> Vec<Vec<u8>> {
        Vec::new()
    }

    /// Conteo ligero de slashes de colateral `kind = 14`.
    fn collateral_slash_count(&self) -> usize {
        self.collateral_slash_records().len()
    }

    /// Persiste un retiro firmado de colateral/bounties (`kind = 17`, `COLW1`,
    /// `iter-93`, `MUT-E9`). Default: no-op.
    fn record_collateral_withdrawal(&self, payload: &[u8]) -> Result<(), GatewayError> {
        let _ = payload;
        Ok(())
    }

    /// Registros `kind = 17` (`COLW1`) persistidos en el ledger.
    fn collateral_withdrawal_records(&self) -> Vec<Vec<u8>> {
        Vec::new()
    }

    /// Conteo ligero de retiros de colateral `kind = 17`.
    fn collateral_withdrawal_count(&self) -> usize {
        self.collateral_withdrawal_records().len()
    }

    /// Registros `CLCR1` (`kind = 3`) y `COLS1` (`kind = 14`) en orden de
    /// append del `SessionLog`, para que el replay reproduzca exactamente el
    /// libro de colateral aunque un recibo llegue tarde. Default: vacío.
    fn collateral_replay_records(&self) -> Vec<(u8, Vec<u8>)> {
        Vec::new()
    }

    /// Persiste una traza `MCP` comprometida (`kind = 12`, `AUCT1`, `iter-79`).
    fn record_audit_trace(&self, payload: &[u8]) -> Result<(), GatewayError> {
        let _ = payload;
        Ok(())
    }

    /// Registros `kind = 12` (`AUCT1`) persistidos en el ledger.
    fn audit_trace_records(&self) -> Vec<Vec<u8>> {
        Vec::new()
    }

    /// Conteo ligero de trazas `kind = 12`.
    fn audit_trace_count(&self) -> usize {
        self.audit_trace_records().len()
    }

    /// Persiste un veredicto de correctness (`kind = 11`, `AUCV1`).
    fn record_audit_correctness_verdict(&self, payload: &[u8]) -> Result<(), GatewayError> {
        let _ = payload;
        Ok(())
    }

    /// Registros `kind = 11` (`AUCV1`).
    fn audit_correctness_verdict_records(&self) -> Vec<Vec<u8>> {
        Vec::new()
    }

    /// Conteo ligero de veredictos `kind = 11`.
    fn audit_correctness_verdict_count(&self) -> usize {
        self.audit_correctness_verdict_records().len()
    }

    /// Persiste un certificado de correctness (`kind = 10`, `AUCC1`).
    fn record_audit_correctness_certificate(&self, payload: &[u8]) -> Result<(), GatewayError> {
        let _ = payload;
        Ok(())
    }

    /// Registros `kind = 10` (`AUCC1`).
    fn audit_correctness_certificate_records(&self) -> Vec<Vec<u8>> {
        Vec::new()
    }

    /// Conteo ligero de certificados `kind = 10`.
    fn audit_correctness_certificate_count(&self) -> usize {
        self.audit_correctness_certificate_records().len()
    }

    /// Persiste una liquidación de correctness (`kind = 13`, `AUPC1`).
    fn record_audit_correctness_payout(&self, payload: &[u8]) -> Result<(), GatewayError> {
        let _ = payload;
        Ok(())
    }

    /// Registros `kind = 13` (`AUPC1`).
    fn audit_correctness_payout_records(&self) -> Vec<Vec<u8>> {
        Vec::new()
    }

    /// Conteo ligero de liquidaciones `kind = 13`.
    fn audit_correctness_payout_count(&self) -> usize {
        self.audit_correctness_payout_records().len()
    }

    /// `true` si el log de transparencia `RFC-6962-BLAKE3` (`R-28`) persiste
    /// en disco con marca alta monotónica anti-rollback (`.hwm`).
    fn is_transparency_persisted(&self) -> bool {
        false
    }

    /// Reconstruye y verifica estrictamente (`CTLF1`, `CTSH1` y `<log>.hwm`) el
    /// estado persistido del log de transparencia para `expected_pk`.
    fn persisted_transparency_state(
        &self,
        expected_pk: &[u8; 32],
    ) -> Result<Option<PersistedTransparencyState>, GatewayError> {
        let _ = expected_pk;
        Ok(None)
    }

    /// Persiste de forma durable una hoja `CTLF1` (`kind = 5`), su `CTSH1`
    /// (`kind = 6`) y, tras `sync_all`, actualiza `<log>.hwm` (anti-rollback).
    fn record_transparency_entry(
        &self,
        leaf_index: u64,
        leaf_hash: &[u8; 32],
        sth: &moev_core::transparency::SignedTreeHead,
    ) -> Result<(), GatewayError> {
        let _ = (leaf_index, leaf_hash, sth);
        Ok(())
    }
}

/// Estado reconstruido y verificado del log de transparencia (`R-28`).
#[derive(Debug, Clone, Default)]
pub struct PersistedTransparencyState {
    pub leaves: Vec<[u8; 32]>,
    pub index_by_id: std::collections::BTreeMap<String, u64>,
    pub latest_sth: Option<moev_core::transparency::SignedTreeHead>,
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
    fn records_of(&self, kind: u8) -> Vec<Vec<u8>> {
        let e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.log
            .records()
            .iter()
            .filter(|r| r.kind == kind)
            .map(|r| r.payload.clone())
            .collect()
    }

    fn count_of(&self, kind: u8) -> usize {
        let e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.log.records().iter().filter(|r| r.kind == kind).count()
    }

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
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    GatewayError::Storage(format!(
                        "crear directorio ledger {}: {e}",
                        parent.display()
                    ))
                })?;
            }
        }
        // Tolerancia SOLO a una cola de escritura parcial (corte de energía a
        // mitad de `append`) bajo lock asesor exclusivo (`<path>.lock`, `iter-66`).
        let log = if path.exists() {
            let (log, removed) = SessionLog::open_recover_exclusive(path)?;
            if removed > 0 {
                eprintln!(
                    "AVISO ledger de sesión: cola parcial truncada ({removed} bytes); registros íntegros: {}",
                    log.records().len()
                );
            }
            log
        } else {
            SessionLog::create_exclusive(path)?
        };
        Self::from_opened_log(log, initial_milli)
    }

    /// Abre un `SessionLogQuota` en modo `MOEVLOG2` tamper-proof (firma Ed25519
    /// + Merkle incremental RFC 6962 + `.sl.hwm`, `iter-92`, `ADR-038`).
    ///
    /// # Errors
    /// [`GatewayError::Storage`] ante manipulación, clave distinta, downgrade
    /// desde `MOEVLOG1`, rollback o fallo de I/O.
    pub fn open_signed(
        path: &Path,
        initial_milli: u64,
        signing_key: ed25519_dalek::SigningKey,
    ) -> Result<Self, GatewayError> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    GatewayError::Storage(format!(
                        "crear directorio ledger {}: {e}",
                        parent.display()
                    ))
                })?;
            }
        }
        let log = if path.exists() {
            let (log, removed) = SessionLog::open_signed_recover_exclusive(path, signing_key)?;
            if removed > 0 {
                eprintln!(
                    "AVISO ledger MOEVLOG2: cola parcial truncada ({removed} bytes); registros íntegros: {}",
                    log.records().len()
                );
            }
            log
        } else {
            SessionLog::create_signed_exclusive(path, signing_key)?
        };
        Self::from_opened_log(log, initial_milli)
    }

    fn from_opened_log(mut log: SessionLog, initial_milli: u64) -> Result<Self, GatewayError> {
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

    fn receipt_json_snapshot(&self) -> Vec<Vec<u8>> {
        let e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut out: Vec<Vec<u8>> = e.receipts.values().cloned().collect();
        out.sort();
        out
    }

    fn is_persistent(&self) -> bool {
        true
    }

    fn is_tamper_proof(&self) -> bool {
        let e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.log.is_tamper_proof()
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

    fn record_drand_beacon(&self, payload: &[u8]) -> Result<(), GatewayError> {
        let mut e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.log
            .append(moev_core::storage::KIND_DRAND_BEACON, payload)?;
        Ok(())
    }

    fn drand_beacon_records(&self) -> Vec<Vec<u8>> {
        let e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.log
            .records()
            .iter()
            .filter(|r| r.kind == moev_core::storage::KIND_DRAND_BEACON)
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

    fn record_audit_challenge(&self, payload: &[u8]) -> Result<(), GatewayError> {
        let mut e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.log
            .append(moev_core::storage::KIND_AUDIT_CHALLENGE, payload)?;
        Ok(())
    }

    fn audit_challenge_records(&self) -> Vec<Vec<u8>> {
        self.records_of(moev_core::storage::KIND_AUDIT_CHALLENGE)
    }

    fn audit_challenge_count(&self) -> usize {
        self.count_of(moev_core::storage::KIND_AUDIT_CHALLENGE)
    }

    fn record_delator_claim(&self, payload: &[u8]) -> Result<(), GatewayError> {
        let mut e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.log
            .append(moev_core::storage::KIND_DELATOR_CLAIM, payload)?;
        Ok(())
    }

    fn delator_claim_records(&self) -> Vec<Vec<u8>> {
        self.records_of(moev_core::storage::KIND_DELATOR_CLAIM)
    }

    fn delator_claim_count(&self) -> usize {
        self.count_of(moev_core::storage::KIND_DELATOR_CLAIM)
    }

    fn record_audit_certificate(&self, payload: &[u8]) -> Result<(), GatewayError> {
        let mut e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.log
            .append(moev_core::storage::KIND_AUDIT_CERTIFICATE, payload)?;
        Ok(())
    }

    fn audit_certificate_records(&self) -> Vec<Vec<u8>> {
        let e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.log
            .records()
            .iter()
            .filter(|r| r.kind == moev_core::storage::KIND_AUDIT_CERTIFICATE)
            .map(|r| r.payload.clone())
            .collect()
    }

    fn audit_certificate_count(&self) -> usize {
        let e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.log
            .records()
            .iter()
            .filter(|r| r.kind == moev_core::storage::KIND_AUDIT_CERTIFICATE)
            .count()
    }

    fn record_audit_payout(&self, payload: &[u8]) -> Result<(), GatewayError> {
        let mut e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.log
            .append(moev_core::storage::KIND_AUDIT_PAYOUT, payload)?;
        Ok(())
    }

    fn audit_payout_records(&self) -> Vec<Vec<u8>> {
        let e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.log
            .records()
            .iter()
            .filter(|r| r.kind == moev_core::storage::KIND_AUDIT_PAYOUT)
            .map(|r| r.payload.clone())
            .collect()
    }

    fn audit_payout_count(&self) -> usize {
        let e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.log
            .records()
            .iter()
            .filter(|r| r.kind == moev_core::storage::KIND_AUDIT_PAYOUT)
            .count()
    }

    fn record_collateral_slash(&self, payload: &[u8]) -> Result<(), GatewayError> {
        let mut e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.log
            .append(moev_core::storage::KIND_COLLATERAL_SLASH, payload)?;
        Ok(())
    }

    fn collateral_slash_records(&self) -> Vec<Vec<u8>> {
        self.records_of(moev_core::storage::KIND_COLLATERAL_SLASH)
    }

    fn collateral_slash_count(&self) -> usize {
        self.count_of(moev_core::storage::KIND_COLLATERAL_SLASH)
    }

    fn record_collateral_withdrawal(&self, payload: &[u8]) -> Result<(), GatewayError> {
        let mut e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.log
            .append(moev_core::storage::KIND_COLLATERAL_WITHDRAWAL, payload)?;
        Ok(())
    }

    fn collateral_withdrawal_records(&self) -> Vec<Vec<u8>> {
        self.records_of(moev_core::storage::KIND_COLLATERAL_WITHDRAWAL)
    }

    fn collateral_withdrawal_count(&self) -> usize {
        self.count_of(moev_core::storage::KIND_COLLATERAL_WITHDRAWAL)
    }

    fn collateral_replay_records(&self) -> Vec<(u8, Vec<u8>)> {
        let e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.log
            .records()
            .iter()
            .filter(|r| {
                r.kind == moev_core::storage::KIND_CLUSTER_CREDIT
                    || r.kind == moev_core::storage::KIND_COLLATERAL_SLASH
                    || r.kind == moev_core::storage::KIND_COLLATERAL_WITHDRAWAL
            })
            .map(|r| (r.kind, r.payload.clone()))
            .collect()
    }

    fn record_audit_trace(&self, payload: &[u8]) -> Result<(), GatewayError> {
        let mut e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.log
            .append(moev_core::storage::KIND_AUDIT_TRACE, payload)?;
        Ok(())
    }

    fn audit_trace_records(&self) -> Vec<Vec<u8>> {
        self.records_of(moev_core::storage::KIND_AUDIT_TRACE)
    }

    fn audit_trace_count(&self) -> usize {
        self.count_of(moev_core::storage::KIND_AUDIT_TRACE)
    }

    fn record_audit_correctness_verdict(&self, payload: &[u8]) -> Result<(), GatewayError> {
        let mut e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.log
            .append(moev_core::storage::KIND_AUDIT_CORRECTNESS_VERDICT, payload)?;
        Ok(())
    }

    fn audit_correctness_verdict_records(&self) -> Vec<Vec<u8>> {
        self.records_of(moev_core::storage::KIND_AUDIT_CORRECTNESS_VERDICT)
    }

    fn audit_correctness_verdict_count(&self) -> usize {
        self.count_of(moev_core::storage::KIND_AUDIT_CORRECTNESS_VERDICT)
    }

    fn record_audit_correctness_certificate(&self, payload: &[u8]) -> Result<(), GatewayError> {
        let mut e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.log.append(
            moev_core::storage::KIND_AUDIT_CORRECTNESS_CERTIFICATE,
            payload,
        )?;
        Ok(())
    }

    fn audit_correctness_certificate_records(&self) -> Vec<Vec<u8>> {
        self.records_of(moev_core::storage::KIND_AUDIT_CORRECTNESS_CERTIFICATE)
    }

    fn audit_correctness_certificate_count(&self) -> usize {
        self.count_of(moev_core::storage::KIND_AUDIT_CORRECTNESS_CERTIFICATE)
    }

    fn record_audit_correctness_payout(&self, payload: &[u8]) -> Result<(), GatewayError> {
        let mut e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        e.log
            .append(moev_core::storage::KIND_AUDIT_CORRECTNESS_PAYOUT, payload)?;
        Ok(())
    }

    fn audit_correctness_payout_records(&self) -> Vec<Vec<u8>> {
        self.records_of(moev_core::storage::KIND_AUDIT_CORRECTNESS_PAYOUT)
    }

    fn audit_correctness_payout_count(&self) -> usize {
        self.count_of(moev_core::storage::KIND_AUDIT_CORRECTNESS_PAYOUT)
    }

    fn is_transparency_persisted(&self) -> bool {
        true
    }

    fn persisted_transparency_state(
        &self,
        expected_pk: &[u8; 32],
    ) -> Result<Option<PersistedTransparencyState>, GatewayError> {
        use moev_core::storage::{KIND_TRANSPARENCY_LEAF, KIND_TRANSPARENCY_STH};
        use moev_core::transparency::{
            decode_leaf_record_strict, leaf_hash, read_hwm_strict, SignedTreeHead, TransparencyLog,
        };
        let e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut id_by_leaf: HashMap<[u8; 32], String> = HashMap::new();
        for (id, raw) in &e.receipts {
            if let Ok(sr) = serde_json::from_slice::<crate::receipts::SignedReceipt>(raw) {
                id_by_leaf.insert(leaf_hash(&sr.canonical_bytes()), id.clone());
            }
        }
        let mut log = TransparencyLog::new();
        let mut leaves: Vec<[u8; 32]> = Vec::new();
        let mut index_by_id: std::collections::BTreeMap<String, u64> =
            std::collections::BTreeMap::new();
        let mut latest_sth: Option<SignedTreeHead> = None;
        for rec in e.log.records() {
            match rec.kind {
                KIND_TRANSPARENCY_LEAF => {
                    let (idx, lh) = decode_leaf_record_strict(&rec.payload)
                        .map_err(|err| GatewayError::Storage(err.to_string()))?;
                    if idx != log.len() {
                        return Err(GatewayError::Storage(format!(
                            "índice CTLF1 discontinuo: {idx} != {}",
                            log.len()
                        )));
                    }
                    log.append_leaf_hash(lh);
                    if let Some(id) = id_by_leaf.get(&lh) {
                        index_by_id.insert(id.clone(), idx);
                    }
                    leaves.push(lh);
                }
                KIND_TRANSPARENCY_STH => {
                    let sth = SignedTreeHead::decode_strict(&rec.payload)
                        .map_err(|err| GatewayError::Storage(err.to_string()))?;
                    if let Some(prev) = &latest_sth {
                        if !sth.verify_extension(prev, expected_pk, &log) {
                            return Err(GatewayError::Storage(
                                "CTSH1 no es extensión monotónica válida (posible fork/rollback)"
                                    .into(),
                            ));
                        }
                    } else if !sth.verify_with_key(expected_pk)
                        || sth.tree_size > log.len()
                        || (sth.tree_size > 0
                            && log.root_at(sth.tree_size).ok() != Some(sth.root_hash))
                    {
                        return Err(GatewayError::Storage(
                            "CTSH1 inicial inválido o truncado post-checkpoint".into(),
                        ));
                    }
                    latest_sth = Some(sth);
                }
                _ => {}
            }
        }
        let hwm_path = hwm_path_for(e.log.path());
        if hwm_path.exists() {
            let hwm = read_hwm_strict(&hwm_path, expected_pk).map_err(GatewayError::Storage)?;
            if log.len() < hwm.tree_size {
                return Err(GatewayError::Storage(format!(
                    "rollback detectado: log.len()={} < hwm.tree_size={}",
                    log.len(),
                    hwm.tree_size
                )));
            }
            if hwm.tree_size > 0 && log.root_at(hwm.tree_size).ok() != Some(hwm.root_hash) {
                return Err(GatewayError::Storage(
                    "fork detectado: raíz del log difiere de hwm".into(),
                ));
            }
            if latest_sth
                .as_ref()
                .is_none_or(|s| hwm.tree_size > s.tree_size)
            {
                latest_sth = Some(hwm);
            }
        }
        Ok(Some(PersistedTransparencyState {
            leaves,
            index_by_id,
            latest_sth,
        }))
    }

    fn record_transparency_entry(
        &self,
        leaf_index: u64,
        leaf_hash: &[u8; 32],
        sth: &moev_core::transparency::SignedTreeHead,
    ) -> Result<(), GatewayError> {
        use moev_core::storage::{KIND_TRANSPARENCY_LEAF, KIND_TRANSPARENCY_STH};
        use moev_core::transparency::{encode_leaf_record, write_hwm_atomic};
        let mut e = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let leaf_rec = encode_leaf_record(leaf_index, leaf_hash);
        let sth_rec = sth.encode();
        // Orden estricto anti-rollback: CTLF1 -> CTSH1 -> .hwm externo.
        e.log.append(KIND_TRANSPARENCY_LEAF, &leaf_rec)?;
        e.log.append(KIND_TRANSPARENCY_STH, &sth_rec)?;
        let hwm_path = hwm_path_for(e.log.path());
        write_hwm_atomic(&hwm_path, sth).map_err(GatewayError::Storage)?;
        Ok(())
    }
}

fn hwm_path_for(log_path: &Path) -> std::path::PathBuf {
    std::path::PathBuf::from(format!("{}.hwm", log_path.display()))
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
