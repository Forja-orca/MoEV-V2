//! Rutas del gateway: `/health` (sin auth), `/v1/models`,
//! `/v1/chat/completions` y `/message` (auth Bearer + rate limit + cuota).
//!
//! Toda la lógica de guardia pasa por [`authorize`]: extracción Bearer →
//! verificación en tiempo constante → rate limit por key. Los errores
//! (`GatewayError`) se mapean a errores OpenAI en `error.rs`.

use crate::auth::{self, AuthService, KeyId, KeyStore, VolatileKeyStore};
use crate::backend::{ChatMessage, ChatRequest, InferenceBackend, LlamaServerBackend, StreamChunk};
use crate::bridge::{QuotaReader, SessionLogQuota, VolatileQuota};
use crate::config::{GatewayConfig, ModelClass, QuotaMode};
use crate::correctness::{CorrectnessTrace, TraceCommitReq};
use crate::error::GatewayError;
use crate::ratelimit::RateLimiter;
use crate::receipts::ReceiptSigner;
use crate::GATEWAY_VERSION;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{
    DefaultBodyLimit, Extension, FromRequest, FromRequestParts, Path, Query, Request, State,
};
use axum::http::request::Parts;
use axum::http::{header, header::AUTHORIZATION, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use moev_core::correctness::{CorrectnessCertificate, CorrectnessVerdict, CorrectnessVerdictKind};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Secuencia monotónica para garantizar ids SSE únicos en el mismo segundo.
fn next_stream_seq() -> u64 {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    SEQ.fetch_add(1, Ordering::Relaxed)
}

/// Guarda RAII que libera el hold de cuota si el hilo SSE aborta (p. ej.
/// panic) antes de invocar [`liquidar_stream`].
struct HoldGuard {
    quota: Arc<dyn QuotaReader>,
    held_milli: u64,
    active: bool,
}

impl HoldGuard {
    const fn disarm(&mut self) {
        self.active = false;
    }
}

impl Drop for HoldGuard {
    fn drop(&mut self) {
        if self.active {
            self.quota.release(self.held_milli);
        }
    }
}

/// Tope global del cuerpo HTTP antes de deserializar JSON (2 MiB).
///
/// Basado en RFC 9110 §15.5.14 y OWASP API4:2023: cubre un prompt de 1 MiB con
/// escape JSON y evita DoS por memoria en cualquier endpoint (iter-52, F-51-07).
pub const MAX_HTTP_BODY_BYTES: usize = 2 * 1024 * 1024;

/// Extractor JSON compatible con OpenAI (iter-52, F-51-07): convierte
/// cualquier `JsonRejection` de Axum (cuerpo > 2 MiB → 413, Content-Type
/// ausente → 415, JSON malformado/campos faltantes → 400/422) en un sobre
/// JSON `{"error": {"message", "type", "code"}}` en lugar de texto plano.
struct OpenAiJson<T>(T);

impl<S, T> FromRequest<S> for OpenAiJson<T>
where
    Json<T>: FromRequest<S, Rejection = JsonRejection>,
    S: Send + Sync,
{
    type Rejection = Response;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match Json::<T>::from_request(req, state).await {
            Ok(Json(value)) => Ok(Self(value)),
            Err(rejection) => {
                let status = rejection.status();
                let (code, etype) = match status {
                    StatusCode::PAYLOAD_TOO_LARGE => ("payload_too_large", "invalid_request_error"),
                    StatusCode::UNSUPPORTED_MEDIA_TYPE => {
                        ("unsupported_media_type", "invalid_request_error")
                    }
                    _ => ("invalid_request", "invalid_request_error"),
                };
                let raw_msg = rejection.body_text();
                let msg: String = raw_msg.chars().take(256).collect();
                let body = json!({"error": {"message": msg, "type": etype, "code": code}});
                Err((status, Json(body)).into_response())
            }
        }
    }
}

/// Extractor de query string compatible con OpenAI (`iter-55b`): convierte
/// cualquier `QueryRejection` en JSON `{"error": {"message", "type", "code"}}`
/// con `400 Bad Request` en lugar de texto plano.
struct OpenAiQuery<T>(T);

impl<S, T> FromRequestParts<S> for OpenAiQuery<T>
where
    Query<T>: FromRequestParts<S, Rejection = QueryRejection>,
    S: Send + Sync,
{
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        match Query::<T>::from_request_parts(parts, state).await {
            Ok(Query(value)) => Ok(Self(value)),
            Err(rejection) => {
                let msg: String = rejection.body_text().chars().take(256).collect();
                let body = json!({
                    "error": {
                        "message": msg,
                        "type": "invalid_request_error",
                        "code": "invalid_request"
                    }
                });
                Err((StatusCode::BAD_REQUEST, Json(body)).into_response())
            }
        }
    }
}

/// Tope de streams SSE concurrentes (hilos OS) POR instancia de `AppState`:
/// al saturar se responde 503 `server_overloaded` en vez de agotar hilos
/// (iter-49; aislado por router en `iter-59b`, `FE-15`).
pub const MAX_CONCURRENT_STREAMS: usize = 64;

/// Estado compartido de las rutas (F2 `moev-desktop` lo construye igual).
pub struct AppState {
    pub auth: Arc<AuthService>,
    pub config: Arc<GatewayConfig>,
    pub quota: Arc<dyn QuotaReader>,
    pub backend: Arc<dyn InferenceBackend>,
    pub limiter: Arc<RateLimiter>,
    pub receipts: Arc<ReceiptSigner>,
    pub stream_sem: Arc<tokio::sync::Semaphore>,
    pub metrics: Arc<crate::metrics::GatewayMetrics>,
    pub beacon: Arc<crate::beacon::BeaconState>,
}

impl AppState {
    /// Construye el estado desde la config: keychain del SO por defecto,
    /// volátil SOLO con `volatile_keys = true`; backend llama-server si hay
    /// `backend_url`, si no `DisabledBackend` (503 fail-closed).
    ///
    /// # Errors
    /// Config inválida o fallo del almacén al cargar digestos.
    pub fn from_config(cfg: &GatewayConfig) -> Result<Self, GatewayError> {
        let store: Arc<dyn KeyStore> = if cfg.volatile_keys {
            Arc::new(VolatileKeyStore::default())
        } else {
            #[cfg(feature = "os-keychain")]
            {
                Arc::new(crate::auth::OsKeychainStore::new(&cfg.key_service))
            }
            #[cfg(not(feature = "os-keychain"))]
            {
                return Err(GatewayError::Config(
                    "volatile_keys = false pero la feature os-keychain está desactivada en esta \
                     compilación"
                        .into(),
                ));
            }
        };
        let auth = Arc::new(AuthService::new(store)?);
        // Clave de receipts: persistente si hay ruta configurada (los receipts
        // y el SessionLog MOEVLOG2 siguen verificando tras reiniciar); si no,
        // efímera (dev/tests).
        let mut receipts = match &cfg.receipt_key_path {
            Some(path) => ReceiptSigner::load_or_create_file(path).map_err(GatewayError::Config)?,
            None => ReceiptSigner::generate(),
        };
        // Cuota (B8 + iter-92 ADR-038): con clave persistente, `SessionLog`
        // usa `MOEVLOG2` tamper-proof (firma Ed25519 + Merkle RFC 6962 + `.sl.hwm`);
        // sin clave persistente mantiene `MOEVLOG1`. Un ledger manipulado o con
        // rollback RECHAZA el arranque (fail-closed).
        let quota: Arc<dyn QuotaReader> = match cfg.quota_mode {
            QuotaMode::Volatile => Arc::new(VolatileQuota::new(cfg.quota_initial_milli)),
            QuotaMode::SessionLog => {
                if cfg.receipt_key_path.is_some() {
                    Arc::new(SessionLogQuota::open_signed(
                        &cfg.quota_log_path,
                        cfg.quota_initial_milli,
                        receipts.clone_signing_key(),
                    )?)
                } else {
                    Arc::new(SessionLogQuota::open(
                        &cfg.quota_log_path,
                        cfg.quota_initial_milli,
                    )?)
                }
            }
        };
        let backend: Arc<dyn InferenceBackend> = match &cfg.backend_url {
            Some(url) => Arc::new(
                LlamaServerBackend::new(url, cfg.chat_template)
                    .with_output(cfg.chat_output)
                    .with_reasoning_effort(cfg.reasoning_effort.clone())
                    .with_enable_thinking(cfg.enable_thinking)
                    .with_timeout_secs(cfg.backend_timeout_secs),
            ),
            None => Arc::new(crate::backend::DisabledBackend),
        };
        // R-28 (`iter-66`): si hay clave persistente + `SessionLog`, hidratar y
        // verificar estrictamente `CTLF1` + `CTSH1` + `<log>.hwm` anti-rollback.
        if cfg.receipt_key_path.is_some() && quota.is_transparency_persisted() {
            let pk = receipts.signing_pubkey_bytes();
            if let Some(state) = quota.persisted_transparency_state(&pk)? {
                receipts
                    .hydrate_persisted(state)
                    .map_err(GatewayError::Storage)?;
            }
        }
        // Q6-C3 (`iter-96`): validación fail-closed del replay completo de
        // colateral (`CLCR1` + `COLS1` + `COLW1`) y conservación exacta al arrancar.
        validate_collateral_replay_strict(quota.as_ref())?;
        // PR-K / iter-72: escanear DRND1 desde el final (evita verificar BLS12-381
        // en todos los registros históricos lineales al arrancar).
        let mut initial_beacon: Option<moev_core::drand::DrandBeaconRecord> = None;
        for raw in quota.drand_beacon_records().into_iter().rev() {
            if let Ok(rec) = moev_core::drand::DrandBeaconRecord::decode_strict(&raw) {
                if rec.verify_quicknet().is_ok() {
                    initial_beacon = Some(rec);
                    break;
                }
            }
        }
        Ok(Self {
            auth,
            config: Arc::new(cfg.clone()),
            quota,
            backend,
            limiter: Arc::new(RateLimiter::new(cfg.rate_limit_per_min)),
            receipts: Arc::new(receipts),
            stream_sem: Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_STREAMS)),
            metrics: Arc::new(crate::metrics::GatewayMetrics::default()),
            beacon: Arc::new(crate::beacon::BeaconState::new(initial_beacon)),
        })
    }
}

/// Tope de eventos de auditoría `AUDV1` / desafíos rastreados por instancia.
pub const MAX_AUDIT_EVENTS: usize = 10_000;

/// Ventana máxima de reloj adelantado admitida en desafíos (segundos).
const MAX_CHALLENGE_FUTURE_SKEW_SECS: u64 = 300;

/// TTL de un desafío (segundos): igual a la ventana de fraude (`24 h`) para
/// que un veredicto `FraudAttributed` dentro de ventana encuentre el desafío
/// vigente y para congelar la retirada del acusado mientras se resuelve. Se
/// persiste en `AUCH1` (`kind = 15`) y se hidrata al arrancar solo si sigue
/// fresco (`iter-87`, `MUT-E3a`/`MUT-E3b`). El mapa sigue acotado por
/// `MAX_AUDIT_EVENTS` y `Overloaded` (iter-74, iter-86).
const CHALLENGE_TTL_SECS: u64 = moev_core::audit::T_FRAUDE_SECS;

/// Desafío registrado (metadatos para auto-agregar `AUDC1`, congelación y
/// anti-replay; `iter-77`, persistido desde `iter-87`).
#[derive(Debug, Clone)]
struct ChallengeEntry {
    seen_at: u64,
    receipt_hash: [u8; 32],
    accused_node_id: u64,
    challenger_node_id: u64,
    created_ts_secs: u64,
}

/// `true` si el desafío está dentro de su TTL de 24 h desde `seen_at`.
/// Un desafío viejo no autoriza `FraudAttributed` ni mantiene congelada la
/// retirada (`iter-87`, `MUT-E3b`), aunque el mapa aún no lo haya podado.
const fn challenge_entry_fresh(entry: &ChallengeEntry, now: u64) -> bool {
    now.saturating_sub(entry.seen_at) <= CHALLENGE_TTL_SECS
}

/// Devuelve el desafío solo si existe y está fresco a `now` (`iter-87`).
fn lookup_fresh_challenge(
    guard: &AuditReplayGuard,
    challenge_id: &[u8; 32],
    now: u64,
) -> Option<ChallengeEntry> {
    let chs = guard
        .seen_challenges
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    chs.get(challenge_id)
        .filter(|entry| challenge_entry_fresh(entry, now))
        .cloned()
}

/// Veredictos `Valid` acumulados por desafío: `challenge_id → auditor → verdict`.
type ValidVerdictsByChallenge = std::collections::HashMap<
    [u8; 32],
    std::collections::BTreeMap<u64, moev_core::audit::AuditVerdict>,
>;

/// Poda entradas de `seen_challenges` más antigua que `ttl_secs`.
fn prune_seen_challenges(
    map: &mut std::collections::HashMap<[u8; 32], ChallengeEntry>,
    now: u64,
    ttl_secs: u64,
) {
    map.retain(|_, entry| now.saturating_sub(entry.seen_at) <= ttl_secs);
}

/// Guardia de repetición y tope DoS para `/v1/audit/{challenge,verdict}`,
/// aislado por router (`FE-15`, `iter-65`).
#[derive(Default)]
#[allow(clippy::struct_field_names)]
struct AuditReplayGuard {
    seen_challenges: Mutex<std::collections::HashMap<[u8; 32], ChallengeEntry>>,
    seen_verdicts: Mutex<HashSet<([u8; 32], u64)>>,
    seen_cluster_sessions: Mutex<HashSet<([u8; 32], u128)>>,
    seen_certificates: Mutex<HashSet<[u8; 32]>>,
    /// Veredictos `Valid` recibidos por desafío, para agregar `AUDC1`
    /// automáticamente al alcanzar el umbral (`iter-77`).
    valid_verdicts: Mutex<ValidVerdictsByChallenge>,
    /// Último `AUDC1` canónico persistido por `receipt_hash` (caché inmutable
    /// para `GET /v1/audit/certificate/{receipt_hash}` y para excluir receipts
    /// ya certificados de `/v1/audit/work`, `iter-77`).
    certificates_by_receipt: Mutex<std::collections::HashMap<[u8; 32], Vec<u8>>>,
    /// Serializa la liquidación `AUPA1` (`kind = 9`) para que dos
    /// certificados concurrentes no lean el mismo fondo (`iter-77b`).
    settlement_lock: Mutex<()>,
    /// `certificate_id` ya liquidados (`AUPA1` en ledger o en esta instancia),
    /// para que el recovery on-read no reconstruya el libro en cada `GET`
    /// (`iter-78`).
    paid_certificates: Mutex<HashSet<[u8; 32]>>,
    /// `AUPA1` creados por recovery (arranque, on-read o replay de `AUDC1`).
    recovered_payouts: AtomicU64,
    /// Trazas `MCP` (`AUCT1`, `kind = 12`) por `trace_id` (`iter-79`).
    correctness_traces: Mutex<HashMap<[u8; 32], CorrectnessTrace>>,
    /// `trace_id → AUCC1` canónico persistido (`kind = 10`, inmutable).
    correctness_certificates_by_trace: Mutex<HashMap<[u8; 32], Vec<u8>>>,
    /// `certificate_id` de `AUCC1` vistos (anti-replay).
    seen_correctness_certificates: Mutex<HashSet<[u8; 32]>>,
    /// Veredictos de correctness vistos `(trace_id, auditor_node_id)`.
    seen_correctness_verdicts: Mutex<HashSet<([u8; 32], u64)>>,
    /// Veredictos `Valid` de correctness por `trace_id`.
    valid_correctness_verdicts:
        Mutex<HashMap<[u8; 32], std::collections::BTreeMap<u64, CorrectnessVerdict>>>,
    /// `certificate_id` de correctness ya pagados (`AUPC1`).
    paid_correctness_certificates: Mutex<HashSet<[u8; 32]>>,
    /// `AUPC1` creados por recovery (arranque, on-read o replay).
    recovered_correctness_payouts: AtomicU64,
    /// Libro de ganancias pendientes como colateral (`iter-85`, `MUT-E1`),
    /// hidratado desde `CLCR1` (`kind = 3`) y `COLS1` (`kind = 14`).
    collateral: Mutex<moev_core::credit::EarningsCollateralLedger>,
    /// `challenge_id` ya slasheados en colateral (anti doble slash).
    collateral_slashes: Mutex<HashSet<[u8; 32]>>,
    /// Auditores distintos con veredicto `FraudAttributed` por `challenge_id`
    /// (`MUT-E6`, quórum de slash).
    fraud_verdict_auditors: Mutex<HashMap<[u8; 32], HashSet<u64>>>,
    /// `COLS1` creados por recovery al arranque desde `AUDV1` sin slash
    /// (`iter-88`): cierra el crash entre ambos appends.
    collateral_slashes_recovered: AtomicU64,
    /// Serializa quote→persistencia→aplicación de `COLS1` entre awaits.
    collateral_write_lock: tokio::sync::Mutex<()>,
    /// Serializa check→persistencia `AUCH1`→alta en memoria de desafíos
    /// (`iter-87`): dos POST concurrentes del mismo desafío no duplican append.
    challenge_write_lock: tokio::sync::Mutex<()>,
    /// `challenge_id` de `AUCH1` ya persistidos (hidratados desde
    /// `audit_challenge_records`); permite que el recovery de desafíos
    /// sintéticos de `/v1/audit/work` sea idempotente (`iter-89`, MUT-E5).
    persisted_challenges: Mutex<HashSet<[u8; 32]>>,
    /// Reclamos firmados de delator `DELA1` (`kind = 16`) por `challenge_id`
    /// (`iter-92`, `MUT-E7`). Primero válido gana; sin `DELA1` no hay bounty
    /// de delator.
    delator_claims: Mutex<HashMap<[u8; 32], moev_core::audit::DelatorClaim>>,
    /// `challenge_id` con quórum `AUDV1` `FraudAttributed` cuyo `COLS1` aún
    /// no se persistió (p. ej. `ENOSPC` transitorio entre appends; `MUT-E8`).
    pending_slash_challenges: Mutex<HashSet<[u8; 32]>>,
    /// `withdrawal_id` de retiros `COLW1` (`kind = 17`) ya aplicados (anti doble retiro; `MUT-E9`).
    collateral_withdrawals: Mutex<HashSet<[u8; 32]>>,
    /// Serializa check→persistencia `DELA1`→alta en memoria de reclamos.
    delator_write_lock: tokio::sync::Mutex<()>,
}

impl AuditReplayGuard {
    #[allow(clippy::too_many_lines)]
    fn from_quota(quota: &dyn QuotaReader, slash_quorum: usize) -> Self {
        let now = unix_now();
        let mut seen_challenges = HashMap::new();
        let mut persisted_challenges = HashSet::new();
        for raw in quota.audit_challenge_records() {
            if seen_challenges.len() >= MAX_AUDIT_EVENTS {
                break;
            }
            if let Ok(rec) = moev_core::audit::AuditChallengeRecord::decode_strict(&raw) {
                persisted_challenges.insert(rec.challenge_id);
                let entry = ChallengeEntry {
                    seen_at: rec.seen_at_secs,
                    receipt_hash: rec.receipt_hash,
                    accused_node_id: rec.accused_node_id,
                    challenger_node_id: rec.challenger_node_id,
                    created_ts_secs: rec.created_ts_secs,
                };
                if challenge_entry_fresh(&entry, now) {
                    seen_challenges.entry(rec.challenge_id).or_insert(entry);
                }
            }
        }
        let mut seen_verdicts = HashSet::new();
        let mut valid_verdicts: ValidVerdictsByChallenge = std::collections::HashMap::new();
        for raw in quota.audit_event_records() {
            if let Ok(rec) = moev_core::audit::AuditEventRecord::decode_strict(&raw) {
                seen_verdicts.insert((rec.challenge_id, rec.auditor_node_id));
                if rec.kind == moev_core::audit::VerdictKind::Valid {
                    valid_verdicts
                        .entry(rec.challenge_id)
                        .or_default()
                        .entry(rec.auditor_node_id)
                        .or_insert_with(|| moev_core::audit::AuditVerdict {
                            challenge_id: rec.challenge_id,
                            accused_node_id: rec.accused_node_id,
                            auditor_node_id: rec.auditor_node_id,
                            kind: rec.kind,
                            max_delta: rec.max_delta,
                            ts_secs: rec.ts_secs,
                            sig: rec.sig,
                        });
                }
            }
        }
        let mut seen_cluster_sessions = HashSet::new();
        for raw in quota.cluster_credit_records() {
            if let Ok(rec) = moev_core::cluster::ClusterCreditRecord::decode_strict(&raw) {
                seen_cluster_sessions.insert((rec.cluster_id, rec.session_id));
            }
        }
        let mut seen_certificates = HashSet::new();
        let mut certificates_by_receipt = HashMap::new();
        for raw in quota.audit_certificate_records() {
            if let Ok(cert) = moev_core::audit::AuditCertificate::decode_strict(&raw) {
                seen_certificates.insert(cert.certificate_id());
                certificates_by_receipt.insert(cert.receipt_hash, raw);
            }
        }
        let mut paid_certificates = HashSet::new();
        for raw in quota.audit_payout_records() {
            if let Ok(rec) = moev_core::credit::AuditPayoutRecord::decode_strict(&raw) {
                paid_certificates.insert(rec.certificate_id);
            }
        }
        let mut correctness_traces = HashMap::new();
        for raw in quota.audit_trace_records() {
            if let Ok(trace) = CorrectnessTrace::from_record_strict(&raw) {
                if correctness_traces.len() >= crate::correctness::MAX_CORRECTNESS_TRACES {
                    break;
                }
                correctness_traces.insert(trace.trace_id, trace);
            }
        }
        let mut seen_correctness_verdicts = HashSet::new();
        let mut valid_correctness_verdicts: HashMap<
            [u8; 32],
            std::collections::BTreeMap<u64, CorrectnessVerdict>,
        > = HashMap::new();
        for raw in quota.audit_correctness_verdict_records() {
            if let Ok(rec) = CorrectnessVerdict::decode_record_strict(&raw) {
                seen_correctness_verdicts.insert((rec.trace_id, rec.auditor_node_id));
                if rec.kind == CorrectnessVerdictKind::Valid {
                    valid_correctness_verdicts
                        .entry(rec.trace_id)
                        .or_default()
                        .entry(rec.auditor_node_id)
                        .or_insert(rec);
                }
            }
        }
        let mut seen_correctness_certificates = HashSet::new();
        let mut correctness_certificates_by_trace = HashMap::new();
        for raw in quota.audit_correctness_certificate_records() {
            if let Ok(cert) = CorrectnessCertificate::decode_strict(&raw) {
                seen_correctness_certificates.insert(cert.certificate_id());
                correctness_certificates_by_trace.insert(cert.trace_id(), raw);
            }
        }
        let mut paid_correctness_certificates = HashSet::new();
        for raw in quota.audit_correctness_payout_records() {
            if let Ok(rec) = moev_core::credit::AuditPayoutRecord::decode_correctness_strict(&raw) {
                paid_correctness_certificates.insert(rec.certificate_id);
            }
        }
        let mut collateral = moev_core::credit::EarningsCollateralLedger::default();
        let mut collateral_slashes = HashSet::new();
        let mut collateral_withdrawals = HashSet::new();
        for (kind, raw) in quota.collateral_replay_records() {
            match kind {
                moev_core::storage::KIND_CLUSTER_CREDIT => {
                    if let Ok(rec) = moev_core::cluster::ClusterCreditRecord::decode_strict(&raw) {
                        for (nid, _, _, share) in &rec.participants {
                            collateral.accrue(*nid, *share, rec.ts_secs);
                        }
                    }
                }
                moev_core::storage::KIND_COLLATERAL_SLASH => {
                    if let Ok(rec) = moev_core::credit::CollateralSlashRecord::decode_strict(&raw) {
                        if collateral_slashes.insert(rec.challenge_id) {
                            let _ = collateral.apply_recorded_slash(&rec);
                        }
                    }
                }
                moev_core::storage::KIND_COLLATERAL_WITHDRAWAL => {
                    if let Ok(rec) =
                        moev_core::credit::CollateralWithdrawalRecord::decode_strict(&raw)
                    {
                        if collateral_withdrawals.insert(rec.withdrawal_id) {
                            let _ = collateral.apply_recorded_withdrawal(&rec);
                        }
                    }
                }
                _ => {}
            }
        }
        let mut fraud_verdict_auditors: HashMap<[u8; 32], HashSet<u64>> = HashMap::new();
        for raw in quota.audit_event_records() {
            if let Ok(rec) = moev_core::audit::AuditEventRecord::decode_strict(&raw) {
                if rec.kind == moev_core::audit::VerdictKind::FraudAttributed {
                    fraud_verdict_auditors
                        .entry(rec.challenge_id)
                        .or_default()
                        .insert(rec.auditor_node_id);
                }
            }
        }
        let mut delator_claims: HashMap<[u8; 32], moev_core::audit::DelatorClaim> = HashMap::new();
        for raw in quota.delator_claim_records() {
            if delator_claims.len() >= MAX_AUDIT_EVENTS {
                break;
            }
            if let Ok(claim) = moev_core::audit::DelatorClaim::decode_strict(&raw) {
                delator_claims.entry(claim.challenge_id).or_insert(claim);
            }
        }
        let mut pending_slash_challenges = HashSet::new();
        for (cid, auditors) in &fraud_verdict_auditors {
            if auditors.len() >= slash_quorum && !collateral_slashes.contains(cid) {
                pending_slash_challenges.insert(*cid);
            }
        }
        Self {
            seen_challenges: Mutex::new(seen_challenges),
            seen_verdicts: Mutex::new(seen_verdicts),
            seen_cluster_sessions: Mutex::new(seen_cluster_sessions),
            seen_certificates: Mutex::new(seen_certificates),
            valid_verdicts: Mutex::new(valid_verdicts),
            certificates_by_receipt: Mutex::new(certificates_by_receipt),
            settlement_lock: Mutex::new(()),
            paid_certificates: Mutex::new(paid_certificates),
            recovered_payouts: AtomicU64::new(0),
            correctness_traces: Mutex::new(correctness_traces),
            correctness_certificates_by_trace: Mutex::new(correctness_certificates_by_trace),
            seen_correctness_certificates: Mutex::new(seen_correctness_certificates),
            seen_correctness_verdicts: Mutex::new(seen_correctness_verdicts),
            valid_correctness_verdicts: Mutex::new(valid_correctness_verdicts),
            paid_correctness_certificates: Mutex::new(paid_correctness_certificates),
            recovered_correctness_payouts: AtomicU64::new(0),
            collateral: Mutex::new(collateral),
            collateral_slashes: Mutex::new(collateral_slashes),
            fraud_verdict_auditors: Mutex::new(fraud_verdict_auditors),
            collateral_slashes_recovered: AtomicU64::new(0),
            collateral_write_lock: tokio::sync::Mutex::new(()),
            challenge_write_lock: tokio::sync::Mutex::new(()),
            persisted_challenges: Mutex::new(persisted_challenges),
            delator_claims: Mutex::new(delator_claims),
            pending_slash_challenges: Mutex::new(pending_slash_challenges),
            collateral_withdrawals: Mutex::new(collateral_withdrawals),
            delator_write_lock: tokio::sync::Mutex::new(()),
        }
    }

    fn is_cert_paid(&self, cert_id: &[u8; 32]) -> bool {
        self.paid_certificates
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(cert_id)
    }

    fn mark_cert_paid(&self, cert_id: [u8; 32]) {
        self.paid_certificates
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(cert_id);
    }

    fn note_recovered_payout(&self) {
        self.recovered_payouts.fetch_add(1, Ordering::Relaxed);
    }

    fn recovered_count(&self) -> u64 {
        self.recovered_payouts.load(Ordering::Relaxed)
    }

    fn is_correctness_paid(&self, cert_id: &[u8; 32]) -> bool {
        self.paid_correctness_certificates
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(cert_id)
    }

    fn mark_correctness_paid(&self, cert_id: [u8; 32]) {
        self.paid_correctness_certificates
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(cert_id);
    }

    fn note_recovered_correctness_payout(&self) {
        self.recovered_correctness_payouts
            .fetch_add(1, Ordering::Relaxed);
    }

    fn recovered_correctness_count(&self) -> u64 {
        self.recovered_correctness_payouts.load(Ordering::Relaxed)
    }
}

/// Cabeceras HTTP de endurecimiento básico para todas las respuestas.
async fn security_headers_mw(req: Request, next: Next) -> Response {
    let mut resp = next.run(req).await;
    let headers = resp.headers_mut();
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers
        .entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));
    resp
}

/// Middleware de autenticación aplicado solo a las rutas protegidas
/// (`iter-54b`): se ejecuta ANTES de `OpenAiJson<T>` para rechazar con `401`
/// peticiones sin key antes de almacenar o deserializar cuerpos de hasta 2 MiB.
async fn auth_mw(
    State(st): State<Arc<AppState>>,
    mut req: Request,
    next: Next,
) -> Result<Response, GatewayError> {
    let kid = authorize(&st, req.headers())?;
    req.extensions_mut().insert(kid);
    Ok(next.run(req).await)
}

/// Router completo (sin bind: `run`/`moev-desktop` deciden el transporte).
pub fn build_router(state: AppState) -> Router {
    let audit_guard = Arc::new(AuditReplayGuard::from_quota(
        state.quota.as_ref(),
        state.config.audit_slash_quorum,
    ));
    let recovered = recover_pending_audit_payouts(state.quota.as_ref(), &audit_guard);
    if recovered > 0 {
        eprintln!("recuperación auditoría: {recovered} AUPA1 creados al arrancar");
    }
    let recovered_corr = recover_pending_correctness_payouts(state.quota.as_ref(), &audit_guard);
    if recovered_corr > 0 {
        eprintln!("recuperación correctness: {recovered_corr} AUPC1 creados al arrancar");
    }
    let recovered_slash =
        recover_pending_collateral_slashes(state.quota.as_ref(), &audit_guard, &state.config);
    if recovered_slash > 0 {
        eprintln!("recuperación colateral: {recovered_slash} COLS1 creados al arrancar");
    }
    let shared = Arc::new(state);
    let protected = Router::new()
        .route("/v1/models", get(models))
        .route("/metrics", get(get_metrics))
        .route("/v1/audit/status", get(get_audit_status))
        .route("/v1/audit/challenge", post(post_audit_challenge))
        .route("/v1/audit/delator", post(post_audit_delator))
        .route("/v1/audit/verdict", post(post_audit_verdict))
        .route("/v1/audit/work", get(get_audit_work))
        .route(
            "/v1/earnings/collateral/{node_id}",
            get(get_earnings_collateral),
        )
        .route("/v1/earnings/withdraw", post(post_earnings_withdraw))
        .route("/v1/audit/certificate", post(post_audit_certificate))
        .route(
            "/v1/audit/certificate/{receipt_hash}",
            get(get_audit_certificate),
        )
        .route(
            "/v1/audit/correctness/commit",
            post(post_correctness_commit),
        )
        .route(
            "/v1/audit/correctness/sample/{trace_id}",
            get(get_correctness_sample),
        )
        .route("/v1/audit/correctness/work", get(get_correctness_work))
        .route(
            "/v1/audit/correctness/verdict",
            post(post_correctness_verdict),
        )
        .route(
            "/v1/audit/correctness/certificate/{trace_id}",
            get(get_correctness_certificate),
        )
        .route("/v1/cluster/receipt", post(post_cluster_receipt))
        .route("/v1/receipts/{id}", get(get_receipt))
        .route("/v1/receipts/{id}/proof", get(get_receipt_proof))
        .route(
            "/v1/transparency/checkpoint",
            get(get_transparency_checkpoint),
        )
        .route(
            "/v1/transparency/consistency",
            get(get_transparency_consistency),
        )
        .route("/v1/chat/completions", post(chat_completions))
        .route("/message", post(message))
        .route_layer(axum::middleware::from_fn_with_state(
            Arc::clone(&shared),
            auth_mw,
        ));
    Router::new()
        .route("/health", get(health))
        .merge(protected)
        .layer(Extension(audit_guard))
        .layer(DefaultBodyLimit::max(MAX_HTTP_BODY_BYTES))
        .layer(axum::middleware::from_fn_with_state(
            Arc::clone(&shared),
            crate::metrics::metrics_mw,
        ))
        .layer(axum::middleware::from_fn(crate::audit::audit_mw))
        .layer(axum::middleware::from_fn(security_headers_mw))
        // CORS CERRADO por diseño (revisión P7, 2026-12-17): `CorsLayer::new()`
        // no emite NINGUNA cabecera Access-Control-Allow-Origin → la política
        // de mismo origen de los navegadores bloquea todo acceso cross-origin.
        // Los clientes reales (curl, harnesses, egui) no usan CORS. Si una
        // futura UI web lo necesitara, se abre EXPLÍCITAMENTE aquí — nunca
        // por defecto.
        .layer(tower_http::cors::CorsLayer::new())
        .with_state(shared)
}

/// Guardia común: Bearer → tiempo constante → rate limit por key.
fn authorize(state: &AppState, headers: &HeaderMap) -> Result<KeyId, GatewayError> {
    let hv = headers
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .ok_or(GatewayError::Auth)?;
    let raw = auth::strip_bearer(hv)?;
    let id = state.auth.verify(raw)?;
    if let Some(ra) = state.limiter.check(&id) {
        return Err(GatewayError::RateLimited {
            retry_after_secs: ra,
        });
    }
    Ok(id)
}

/// `GET /health` — SIN auth (transparencia del nodo; sin secretos).
async fn health(State(st): State<Arc<AppState>>) -> Json<Value> {
    // Honestidad estructural (iter-65/66): `tee_tier_a` en TOML no infla +20 %
    // RH/h ni reporta atestación mientras no exista verificador real de quotes TEE.
    let hw = moev_core::credit::NodeHardware::new(st.config.hardware_class, false);
    let (beacon_source, drand_round, drand_rand_hex) = st.beacon.snapshot();
    let cluster_rh_mille = st
        .config
        .cluster_rh_per_hour_mille
        .unwrap_or_else(|| u64::from(hw.rh_per_hour_mille()));
    Json(json!({
        "status": "ok",
        "version": GATEWAY_VERSION,
        "models": st.config.models,
        "volatile_keys": st.config.volatile_keys,
        "quota_mode": st.config.quota_mode.as_str(),
        "chat_template": st.config.chat_template.as_str(),
        "chat_output": st.config.chat_output.as_str(),
        "reasoning_effort": st.config.reasoning_effort,
        "enable_thinking": st.config.enable_thinking,
        "bind": st.config.bind.to_string(),
        "port": st.config.port,
        "receipt_pubkey": st.receipts.pubkey_hex(),
        "receipt_key_persistent": st.config.receipt_key_path.is_some(),
        "max_concurrent_streams": MAX_CONCURRENT_STREAMS,
        "transparency_spec": crate::receipts::TRANSPARENCY_SPEC,
        "transparency_log_persisted": st.receipts.is_log_persisted(),
        "transparency_tree_size": st.receipts.tree_size(),
        "session_log_tamper_proof": st.quota.is_tamper_proof(),
        "economics_spec": "ADR-023",
        "billing_formula": "legacy-8.1-min-1mcu",
        "cluster_settlement_spec": "ADR-023",
        "resource_unit": moev_core::credit::ResourceUnit::ResourceHour.as_str(),
        "base_mcu_per_rh": moev_core::credit::BASE_MCU_PER_RH,
        "fee_total_mille": moev_core::credit::TOTAL_FEE_MILLE,
        "hardware_class": st.config.hardware_class.as_str(),
        "tee_tier_a": st.config.tee_tier_a,
        "cluster_id": st.config.cluster_id,
        "active_nodes": st.config.cluster_active_nodes,
        "cluster_rh_per_hour_mille": cluster_rh_mille,
        "privacy_default_tier": moev_core::privacy::PrivacyTier::TierB.as_str(),
        "privacy_tier_b_disclosure": moev_core::privacy::TIER_B_HONEST_DISCLOSURE,
        // Honestidad estructural (iter-65): ningún verificador de quotes TEE
        // de hardware existe aún en este gateway, por lo que `tee_tier_a` en
        // TOML nunca debe reportar `tee_attested = true` ni habilitar Tier A.
        "tee_attested": false,
        "audit_pubkey_allowlist_configured": !st.config.audit_allowed_pubkeys.is_empty(),
        "node_role": st.config.node_role.as_str(),
        "node_id": st.config.node_id,
        "can_infer": st.config.node_role.can_infer(),
        "can_audit": st.config.node_role.can_audit(),
        "max_audit_events": MAX_AUDIT_EVENTS,
        "beacon_source": beacon_source,
        "drand_latest_round": drand_round,
        "drand_randomness_hex": drand_rand_hex,
    }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ShardReceiptSubmit {
    cluster_id_hex: String,
    session_id: u128,
    node_id: u64,
    hardware_class: String,
    #[serde(default)]
    tee_tier_a: bool,
    rol: String,
    layer_start: u16,
    layer_end: u16,
    cu_earned_milli: u64,
    ts_secs: u64,
    pubkey_hex: String,
    sig_hex: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ClusterReceiptSubmit {
    cluster_id_hex: String,
    session_id: u128,
    coordinator_id: u64,
    model_id: String,
    gross_milli: u64,
    fee_milli: u64,
    net_pool_milli: u64,
    dust_milli: u64,
    coord_bonus_milli: u64,
    shards_merkle_root_hex: String,
    ts_secs: u64,
    coordinator_pubkey_hex: String,
    coordinator_sig_hex: String,
    distribution: Vec<(u64, u64)>,
    shards: Vec<ShardReceiptSubmit>,
}

fn parse_rol(s: &str) -> Option<moev_core::credit::Rol> {
    match s {
        "decode" => Some(moev_core::credit::Rol::Decode),
        "prefill" => Some(moev_core::credit::Rol::Prefill),
        "frio" => Some(moev_core::credit::Rol::Frio),
        "auditoria" => Some(moev_core::credit::Rol::Auditoria),
        "coordinator" => Some(moev_core::credit::Rol::Coordinator),
        _ => None,
    }
}

/// `POST /v1/cluster/receipt` — verifica e ingresa un `ClusterReceipt` con
/// `shards_merkle_root != [0; 32]`, claves pineadas y anti-replay (`PR-K`).
#[allow(clippy::too_many_lines)]
async fn post_cluster_receipt(
    State(st): State<Arc<AppState>>,
    Extension(guard): Extension<Arc<AuditReplayGuard>>,
    OpenAiJson(req): OpenAiJson<ClusterReceiptSubmit>,
) -> Result<Json<Value>, GatewayError> {
    let coord_pk_hex = st
        .config
        .cluster_coordinator_pubkey
        .as_deref()
        .ok_or_else(|| {
            GatewayError::Config(
                "cluster_coordinator_pubkey no configurada (POST /v1/cluster/receipt fail-closed)"
                    .into(),
            )
        })?;
    let coord_pk_bytes = crate::receipts::decode_hex::<32>(coord_pk_hex)
        .ok_or_else(|| GatewayError::Config("cluster_coordinator_pubkey inválida".into()))?;
    let expected_coord_vk =
        ed25519_dalek::VerifyingKey::from_bytes(&coord_pk_bytes).map_err(|_| {
            GatewayError::Config("cluster_coordinator_pubkey no es punto Ed25519".into())
        })?;
    let mut pinned_workers = std::collections::BTreeMap::new();
    for (&nid, pk_hex) in &st.config.cluster_worker_pubkeys {
        let bytes = crate::receipts::decode_hex::<32>(pk_hex)
            .ok_or_else(|| GatewayError::Config("worker pubkey inválida".into()))?;
        let vk = ed25519_dalek::VerifyingKey::from_bytes(&bytes)
            .map_err(|_| GatewayError::Config("worker pubkey no es punto Ed25519".into()))?;
        pinned_workers.insert(nid, vk);
    }

    let cluster_id = crate::receipts::decode_hex::<32>(&req.cluster_id_hex)
        .ok_or_else(|| GatewayError::InvalidRequest("cluster_id_hex inválido".into()))?;
    let shards_merkle_root = crate::receipts::decode_hex::<32>(&req.shards_merkle_root_hex)
        .ok_or_else(|| GatewayError::InvalidRequest("shards_merkle_root_hex inválido".into()))?;
    if shards_merkle_root == [0_u8; 32] {
        return Err(GatewayError::InvalidRequest(
            "shards_merkle_root no puede ser todo ceros".into(),
        ));
    }
    let coordinator_pubkey = crate::receipts::decode_hex::<32>(&req.coordinator_pubkey_hex)
        .ok_or_else(|| GatewayError::InvalidRequest("coordinator_pubkey_hex inválido".into()))?;
    let coordinator_sig = crate::receipts::decode_hex::<64>(&req.coordinator_sig_hex)
        .ok_or_else(|| GatewayError::InvalidRequest("coordinator_sig_hex inválido".into()))?;
    let mut shards = Vec::with_capacity(req.shards.len());
    for s in req.shards {
        let cid = crate::receipts::decode_hex::<32>(&s.cluster_id_hex)
            .ok_or_else(|| GatewayError::InvalidRequest("shard cluster_id_hex inválido".into()))?;
        let hw_cls = moev_core::credit::HardwareClass::parse(&s.hardware_class)
            .ok_or_else(|| GatewayError::InvalidRequest("shard hardware_class inválida".into()))?;
        let rol = parse_rol(&s.rol)
            .ok_or_else(|| GatewayError::InvalidRequest("shard rol inválido".into()))?;
        let pubkey = crate::receipts::decode_hex::<32>(&s.pubkey_hex)
            .ok_or_else(|| GatewayError::InvalidRequest("shard pubkey_hex inválido".into()))?;
        let sig = crate::receipts::decode_hex::<64>(&s.sig_hex)
            .ok_or_else(|| GatewayError::InvalidRequest("shard sig_hex inválido".into()))?;
        // Honestidad estructural: sin verificador de quotes TEE, `tee_tier_a` se rechaza.
        if s.tee_tier_a {
            return Err(GatewayError::InvalidRequest(
                "tee_tier_a=true rechazado sin verificador de quote TEE real".into(),
            ));
        }
        shards.push(moev_core::cluster::ShardReceipt {
            cluster_id: cid,
            session_id: s.session_id,
            node_id: s.node_id,
            hw: moev_core::credit::NodeHardware::new(hw_cls, false),
            rol,
            layer_start: s.layer_start,
            layer_end: s.layer_end,
            cu_earned_milli: s.cu_earned_milli,
            ts_secs: s.ts_secs,
            pubkey,
            sig,
        });
    }
    let rcpt = moev_core::cluster::ClusterReceipt {
        cluster_id,
        session_id: req.session_id,
        coordinator_id: req.coordinator_id,
        model_id: req.model_id,
        gross_milli: req.gross_milli,
        fee_milli: req.fee_milli,
        net_pool_milli: req.net_pool_milli,
        dust_milli: req.dust_milli,
        coord_bonus_milli: req.coord_bonus_milli,
        shards,
        distribution: req.distribution,
        shards_merkle_root,
        ts_secs: req.ts_secs,
        coordinator_pubkey,
        coordinator_sig,
    };
    if pinned_workers.is_empty() {
        rcpt.verify(&expected_coord_vk)
            .map_err(GatewayError::InvalidRequest)?;
    } else {
        rcpt.verify_with_worker_keys(&expected_coord_vk, &pinned_workers)
            .map_err(GatewayError::InvalidRequest)?;
    }
    let cluster_key = (rcpt.cluster_id, rcpt.session_id);
    {
        let mut seen = guard
            .seen_cluster_sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if seen.len() >= MAX_AUDIT_EVENTS && !seen.contains(&cluster_key) {
            return Err(GatewayError::Overloaded);
        }
        if !seen.insert(cluster_key) {
            return Err(GatewayError::InvalidRequest(
                "cluster receipt duplicado (replay de session_id)".into(),
            ));
        }
    }
    let credit_rec = rcpt.to_credit_record();
    let encoded = credit_rec.encode();
    let quota_bg = Arc::clone(&st.quota);
    let write_res = tokio::task::spawn_blocking(move || quota_bg.record_cluster_credit(&encoded))
        .await
        .map_err(|e| GatewayError::Storage(format!("worker cluster credit abortó: {e}")))
        .and_then(|r| r);
    if let Err(e) = write_res {
        // iter-72 (P1): rollback para no envenenar `session_id` ante fallo I/O transitorio.
        guard
            .seen_cluster_sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&cluster_key);
        return Err(e);
    }
    {
        let mut col = guard
            .collateral
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for (nid, _, _, share) in &credit_rec.participants {
            col.accrue(*nid, *share, credit_rec.ts_secs);
        }
    }
    let collateral_accrued = credit_rec
        .participants
        .iter()
        .fold(0_u64, |acc, (_, _, _, s)| acc.saturating_add(*s));
    Ok(Json(json!({
        "accepted": true,
        "cluster_id_hex": req.cluster_id_hex,
        "session_id": rcpt.session_id,
        "shards_merkle_root_hex": req.shards_merkle_root_hex,
        "persisted_kind": moev_core::storage::KIND_CLUSTER_CREDIT,
        "collateral_accrued_milli": collateral_accrued,
    })))
}

/// Cobro mínimo de 1 mCU por generación no vacía (`iter-54a`): evita el abuso
/// de inferencia gratuita en `M8B` (`1–2` tokens * 400 / 1000 == `0 mCU`) con
/// `saldo_milli == 0`, manteniendo intacta la aritmética entera de
/// `moev_core::credit::cu_consumido_milli` para valores >= 1 mCU.
fn billable_milli(tokens: u64, class: ModelClass) -> u64 {
    let raw = crate::bridge::cu_consumido_milli_de(tokens, class);
    if tokens > 0 {
        raw.max(1)
    } else {
        0
    }
}

/// Rechaza IDs que no siguen el formato `rcpt-<hex minúsculo>` antes de
/// escanear el ledger en disco (`iter-54a`).
fn is_valid_receipt_id(id: &str) -> bool {
    let Some(rest) = id.strip_prefix("rcpt-") else {
        return false;
    };
    (8..=59).contains(&rest.len())
        && rest
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// `GET /v1/receipts/{id}` — auth + rate limit; devuelve el receipt firmado.
async fn get_receipt(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, GatewayError> {
    if !is_valid_receipt_id(&id) {
        return Err(GatewayError::NotFound(format!("receipt {id}")));
    }
    let rcpt = match st.receipts.get(&id) {
        Some(r) => r,
        // Receipts de un proceso anterior: caen fuera del índice en memoria
        // (tope 4096) pero siguen en el ledger `kind = 0`.
        None => st
            .quota
            .find_receipt_json(&id)
            .and_then(|bytes| serde_json::from_slice::<crate::receipts::SignedReceipt>(&bytes).ok())
            .filter(crate::receipts::SignedReceipt::verify)
            .ok_or_else(|| GatewayError::NotFound(format!("receipt {id}")))?,
    };
    Ok(Json(serde_json::to_value(rcpt).unwrap_or(Value::Null)))
}

#[derive(Debug, Deserialize)]
struct ProofQuery {
    tree_size: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct ConsistencyQuery {
    first: u64,
    second: Option<u64>,
}

/// `GET /v1/receipts/{id}/proof` — prueba de inclusión RFC 6962 §2.1.1 y
/// checkpoint firmado (`H-04`, `iter-55b`).
async fn get_receipt_proof(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
    OpenAiQuery(q): OpenAiQuery<ProofQuery>,
) -> Result<Json<Value>, GatewayError> {
    if !is_valid_receipt_id(&id) {
        return Err(GatewayError::NotFound(format!("receipt {id}")));
    }
    let receipts = Arc::clone(&st.receipts);
    let ts = unix_now();
    let id_bg = id.clone();
    let bundle =
        tokio::task::spawn_blocking(move || receipts.inclusion_proof(&id_bg, q.tree_size, ts))
            .await
            .map_err(|e| GatewayError::Backend(format!("worker de prueba abortó: {e}")))?
            .map_err(GatewayError::InvalidRequest)?
            .ok_or_else(|| GatewayError::NotFound(format!("receipt {id}")))?;
    Ok(Json(serde_json::to_value(bundle).unwrap_or(Value::Null)))
}

/// `GET /v1/transparency/checkpoint` — `SignedTreeHead` firmado (`H-04`, `iter-55b`).
async fn get_transparency_checkpoint(
    State(st): State<Arc<AppState>>,
) -> Result<Json<Value>, GatewayError> {
    let receipts = Arc::clone(&st.receipts);
    let ts = unix_now();
    let ckpt = tokio::task::spawn_blocking(move || receipts.checkpoint(ts))
        .await
        .map_err(|e| GatewayError::Backend(format!("worker de checkpoint abortó: {e}")))?;
    Ok(Json(serde_json::to_value(ckpt).unwrap_or(Value::Null)))
}

/// `GET /v1/transparency/consistency?first=M&second=N` — prueba de consistencia
/// RFC 6962 §2.1.2 (`H-04`, `iter-55b`).
async fn get_transparency_consistency(
    State(st): State<Arc<AppState>>,
    OpenAiQuery(q): OpenAiQuery<ConsistencyQuery>,
) -> Result<Json<Value>, GatewayError> {
    let receipts = Arc::clone(&st.receipts);
    let ts = unix_now();
    let bundle =
        tokio::task::spawn_blocking(move || receipts.consistency_proof(q.first, q.second, ts))
            .await
            .map_err(|e| GatewayError::Backend(format!("worker de consistencia abortó: {e}")))?
            .map_err(GatewayError::InvalidRequest)?;
    Ok(Json(serde_json::to_value(bundle).unwrap_or(Value::Null)))
}

/// `GET /v1/audit/status` — política `S-15`, eventos `AUDV1` y estado del fondo.
#[allow(clippy::too_many_lines)]
async fn get_audit_status(
    State(st): State<Arc<AppState>>,
    Extension(guard): Extension<Arc<AuditReplayGuard>>,
) -> Json<Value> {
    let _ = reconcile_pending_collateral_slashes(&st, &guard).await;
    let pol = moev_core::audit::SamplingPolicy::default();
    let oim = moev_core::audit::OimAuditParams::default();
    let count = st.quota.audit_event_count();
    let pending_reconcile = guard
        .pending_slash_challenges
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .len();
    let fund = audit_fund_ledger_from_quota(st.quota.as_ref());
    let (
        collateral_pending_milli,
        collateral_withdrawable_milli,
        collateral_bounties_milli,
        collateral_burned_milli,
        collateral_accrued_milli,
        collateral_slashed_milli,
        collateral_conserves,
    ) = {
        let col = guard
            .collateral
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (
            col.pending_total_milli(),
            col.withdrawable_total_milli(),
            col.bounties_total_milli(),
            col.burned_total_milli(),
            col.accrued_total_milli(),
            col.slashed_total_milli(),
            col.conserves(),
        )
    };
    let mut body = json!({
        "spec": "S-15/S-18/S-28/S-29/S-31",
        "p0_mille": pol.p0_mille,
        "p_min_mille": pol.p_min_mille,
        "p_max_mille": pol.p_max_mille,
        "t_fraude_secs": moev_core::audit::T_FRAUDE_SECS,
        "t_lock_secs": moev_core::audit::T_LOCK_SECS,
        "min_bond_standard_mcu": moev_core::audit::MIN_BOND_STANDARD_MCU,
        "grace_verified_stages": moev_core::audit::GRACE_VERIFIED_STAGES,
        "max_unattributed_strikes": moev_core::audit::MAX_UNATTRIBUTED_STRIKES,
        "audit_events_persisted": count,
        "max_audit_events": MAX_AUDIT_EVENTS,
        "audit_pubkey_allowlist_configured": !st.config.audit_allowed_pubkeys.is_empty(),
        "node_id": st.config.node_id,
        "audit_certificates_persisted": st.quota.audit_certificate_count(),
        "audit_certificate_threshold": st.config.audit_certificate_threshold,
        "audit_auditor_pubkeys_configured": !st.config.audit_auditor_pubkeys.is_empty(),
        "audit_reward_per_mille": moev_core::credit::AUDIT_REWARD_MILLE,
        "fee_audit_mille": moev_core::credit::FEE_AUDIT_MILLE,
        "audit_gross_settled_milli": fund.gross_settled_milli,
        "audit_net_pool_settled_milli": fund.net_pool_settled_milli,
        "audit_pool_mirror_fee_milli": fund.mirror_fee_milli,
        "audit_pool_retained_milli": fund.audit_fund_retained_milli,
        "audit_pool_remaining_milli": fund.audit_fund_remaining_milli,
        "audit_paid_total_milli": fund.paid_total_milli,
        "auditor_balances_milli": fund.auditor_balances_milli,
        "audit_payouts_persisted": st.quota.audit_payout_count(),
        "audit_payouts_recovered": guard.recovered_count(),
        "audit_payout_kind": moev_core::storage::KIND_AUDIT_PAYOUT,
        "audit_pool_conserves": fund.conserves(),
        "audit_pool_no_debt": true,
        "beacon_scope": st.beacon.snapshot().0,
    });
    if let Some(obj) = body.as_object_mut() {
        obj.insert("risk_model".into(), json!("value_cu_high_value_v1"));
        obj.insert(
            "high_value_full_cu_milli".into(),
            json!(moev_core::audit::HIGH_VALUE_FULL_CU_MILLI),
        );
        obj.insert("oim_gain_mille".into(), json!(oim.gain_mille));
        obj.insert("oim_detection_mille".into(), json!(oim.detection_mille));
        obj.insert("oim_safety_mille".into(), json!(oim.safety_mille));
        obj.insert("oim_window_secs".into(), json!(oim.window_secs));
        obj.insert(
            "oim_steady_audits_per_day_milli".into(),
            json!(oim.steady_audits_per_day_milli()),
        );
        obj.insert("oim_first_job_always_audited".into(), json!(true));
        obj.insert(
            "bounty_auditor_mille".into(),
            json!(moev_core::audit::BountyPolicy::WHISTLEBLOWER.auditor_mille),
        );
        obj.insert(
            "bounty_whistleblower_mille".into(),
            json!(moev_core::audit::BountyPolicy::WHISTLEBLOWER.whistleblower_mille),
        );
        obj.insert(
            "bounty_burned_mille".into(),
            json!(moev_core::audit::BountyPolicy::WHISTLEBLOWER.burned_mille),
        );
        obj.insert(
            "stratified_sampling".into(),
            json!("cost_risk_largest_remainder_v1"),
        );
        obj.insert(
            "audit_correctness_threshold".into(),
            json!(st.config.audit_certificate_threshold),
        );
        obj.insert(
            "audit_correctness_strict_majority".into(),
            json!(correctness_majority_ok(&st.config)),
        );
        obj.insert(
            "audit_traces_persisted".into(),
            json!(st.quota.audit_trace_count()),
        );
        obj.insert(
            "audit_correctness_verdicts_persisted".into(),
            json!(st.quota.audit_correctness_verdict_count()),
        );
        obj.insert(
            "audit_correctness_certificates_persisted".into(),
            json!(st.quota.audit_correctness_certificate_count()),
        );
        obj.insert(
            "audit_correctness_payouts_persisted".into(),
            json!(st.quota.audit_correctness_payout_count()),
        );
        obj.insert(
            "audit_correctness_payouts_recovered".into(),
            json!(guard.recovered_correctness_count()),
        );
        obj.insert(
            "audit_correctness_paid_total_milli".into(),
            json!(fund.paid_correctness_milli),
        );
        obj.insert(
            "auditor_correctness_balances_milli".into(),
            json!(fund.correctness_balances_milli),
        );
        obj.insert(
            "audit_correctness_reward_per_mille".into(),
            json!(moev_core::credit::CORRECTNESS_REWARD_MILLE),
        );
        obj.insert(
            "audit_correctness_certificate_kind".into(),
            json!(moev_core::storage::KIND_AUDIT_CORRECTNESS_CERTIFICATE),
        );
        obj.insert(
            "collateral_pending_total_milli".into(),
            json!(collateral_pending_milli),
        );
        obj.insert(
            "collateral_withdrawable_total_milli".into(),
            json!(collateral_withdrawable_milli),
        );
        obj.insert(
            "collateral_bounties_total_milli".into(),
            json!(collateral_bounties_milli),
        );
        obj.insert(
            "collateral_burned_total_milli".into(),
            json!(collateral_burned_milli),
        );
        obj.insert(
            "collateral_accrued_total_milli".into(),
            json!(collateral_accrued_milli),
        );
        obj.insert(
            "collateral_slashed_total_milli".into(),
            json!(collateral_slashed_milli),
        );
        obj.insert("collateral_conserves".into(), json!(collateral_conserves));
        obj.insert(
            "collateral_slashes_persisted".into(),
            json!(st.quota.collateral_slash_count()),
        );
        obj.insert(
            "collateral_slashes_recovered".into(),
            json!(guard
                .collateral_slashes_recovered
                .load(std::sync::atomic::Ordering::Relaxed)),
        );
        obj.insert(
            "collateral_pending_reconcile".into(),
            json!(pending_reconcile),
        );
        obj.insert(
            "collateral_withdrawals_persisted".into(),
            json!(st.quota.collateral_withdrawal_count()),
        );
        obj.insert(
            "collateral_withdrawal_kind".into(),
            json!(moev_core::storage::KIND_COLLATERAL_WITHDRAWAL),
        );
        obj.insert(
            "collateral_withdrawn_total_milli".into(),
            json!(guard
                .collateral
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .withdrawn_total_milli()),
        );
        obj.insert(
            "collateral_slash_kind".into(),
            json!(moev_core::storage::KIND_COLLATERAL_SLASH),
        );
        obj.insert(
            "collateral_slash_quorum".into(),
            json!(st.config.audit_slash_quorum),
        );
        obj.insert(
            "collateral_fraud_slash_mille".into(),
            json!(moev_core::credit::COLLATERAL_FRAUD_SLASH_MILLE),
        );
        obj.insert("collateral_bounty_policy".into(), json!("whistleblower"));
        obj.insert(
            "collateral_window_secs".into(),
            json!(moev_core::audit::T_FRAUDE_SECS),
        );
        let now = unix_now();
        let fresh_challenges = {
            let seen = guard
                .seen_challenges
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            seen.values()
                .filter(|entry| challenge_entry_fresh(entry, now))
                .count()
        };
        obj.insert(
            "audit_challenges_persisted".into(),
            json!(st.quota.audit_challenge_count()),
        );
        obj.insert(
            "delator_claims_persisted".into(),
            json!(st.quota.delator_claim_count()),
        );
        obj.insert(
            "delator_persisted_kind".into(),
            json!(moev_core::storage::KIND_DELATOR_CLAIM),
        );
        obj.insert(
            "session_log_tamper_proof".into(),
            json!(st.quota.is_tamper_proof()),
        );
        obj.insert(
            "audit_challenge_kind".into(),
            json!(moev_core::storage::KIND_AUDIT_CHALLENGE),
        );
        obj.insert("audit_challenges_fresh".into(), json!(fresh_challenges));
        obj.insert("challenge_ttl_secs".into(), json!(CHALLENGE_TTL_SECS));
        obj.insert(
            "challenge_freshness_rule".into(),
            json!("now - seen_at <= ttl"),
        );
        obj.insert(
            "collateral_release_rule".into(),
            json!("now > accrued_ts + window_secs"),
        );
    }
    Json(body)
}

/// `true` si el nodo acusado tiene un desafío abierto (visto hace <= 24 h):
/// su colateral madurado no se libera hasta que la ventana de resolución
/// cierra, evitando el front-run de retirada entre desafío y veredicto.
fn challenge_freeze_open(guard: &AuditReplayGuard, node_id: u64, now: u64) -> bool {
    let chs = guard
        .seen_challenges
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    chs.values()
        .any(|e| e.accused_node_id == node_id && challenge_entry_fresh(e, now))
}

/// `GET /v1/earnings/collateral/{node_id}` — estado del colateral de
/// ganancias del trabajador: pendiente embargable, retirable tras 24 h,
/// bounties y totales del libro (`iter-86`). Si hay un desafío abierto contra
/// el nodo, la retirada queda congelada (`release_frozen_by_challenge`).
async fn get_earnings_collateral(
    State(st): State<Arc<AppState>>,
    Extension(guard): Extension<Arc<AuditReplayGuard>>,
    Path(node_id): Path<u64>,
) -> Result<Json<Value>, GatewayError> {
    if node_id == 0 || node_id == moev_core::audit::SAMPLING_CHALLENGER_ID {
        return Err(GatewayError::InvalidRequest(
            "node_id reservado o inválido".into(),
        ));
    }
    let _ = reconcile_pending_collateral_slashes(&st, &guard).await;
    let pending_reconcile = guard
        .pending_slash_challenges
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .len();
    let now = unix_now();
    let frozen = challenge_freeze_open(&guard, node_id, now);
    let mut col = guard
        .collateral
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let released = if frozen || pending_reconcile > 0 {
        0
    } else {
        col.release_matured(node_id, now)
    };
    let pending = col.pending_milli(node_id);
    let withdrawable = col.withdrawable_milli(node_id);
    let bounty = col.bounty_milli(node_id);
    let withdrawn = col.withdrawn_milli(node_id);
    let body = json!({
        "node_id": node_id,
        "pending_milli": pending,
        "withdrawable_milli": withdrawable,
        "withdrawn_milli": withdrawn,
        "released_milli": released,
        "release_frozen_by_challenge": frozen,
        "collateral_pending_reconcile": pending_reconcile,
        "bounty_milli": bounty,
        "window_secs": moev_core::audit::T_FRAUDE_SECS,
        "fraud_slash_mille": moev_core::credit::COLLATERAL_FRAUD_SLASH_MILLE,
        "bounty_policy": "whistleblower",
        "accrued_total_milli": col.accrued_total_milli(),
        "slashed_total_milli": col.slashed_total_milli(),
        "burned_total_milli": col.burned_total_milli(),
        "pending_total_milli": col.pending_total_milli(),
        "withdrawable_total_milli": col.withdrawable_total_milli(),
        "withdrawn_total_milli": col.withdrawn_total_milli(),
        "bounties_total_milli": col.bounties_total_milli(),
        "conserves": col.conserves(),
        "persisted_kind": moev_core::storage::KIND_COLLATERAL_SLASH,
        "withdrawal_kind": moev_core::storage::KIND_COLLATERAL_WITHDRAWAL,
        "gateway_node_id": st.config.node_id,
    });
    drop(col);
    Ok(Json(body))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EarningsWithdrawReq {
    withdrawal_id_hex: String,
    node_id: u64,
    earnings_milli: u64,
    bounty_milli: u64,
    ts_secs: u64,
    pubkey_hex: String,
    sig_hex: String,
}

/// Valida de forma fail-closed el replay completo del colateral
/// (`CLCR1` + `COLS1` + `COLW1`) en el arranque (`Q6-C3`, `iter-96`).
///
/// Aunque `MOEVLOG2` ya impide la manipulación externa del archivo, un error
/// lógico o registro incompatible no se ignora silenciosamente: aborta la
/// apertura de [`AppState::from_config`] con [`GatewayError::Storage`].
fn validate_collateral_replay_strict(quota: &dyn QuotaReader) -> Result<(), GatewayError> {
    let mut collateral = moev_core::credit::EarningsCollateralLedger::default();
    let mut slashes = HashSet::new();
    let mut withdrawals = HashSet::new();
    for (kind, raw) in quota.collateral_replay_records() {
        match kind {
            moev_core::storage::KIND_CLUSTER_CREDIT => {
                let rec =
                    moev_core::cluster::ClusterCreditRecord::decode_strict(&raw).map_err(|e| {
                        GatewayError::Storage(format!("CLCR1 inválido en SessionLog: {e}"))
                    })?;
                for (nid, _, _, share) in &rec.participants {
                    collateral.accrue(*nid, *share, rec.ts_secs);
                }
            }
            moev_core::storage::KIND_COLLATERAL_SLASH => {
                let rec =
                    moev_core::credit::CollateralSlashRecord::decode_strict(&raw).map_err(|e| {
                        GatewayError::Storage(format!("COLS1 inválido en SessionLog: {e}"))
                    })?;
                if slashes.insert(rec.challenge_id) {
                    collateral.apply_recorded_slash(&rec).map_err(|e| {
                        GatewayError::Storage(format!("COLS1 no aplicable en SessionLog: {e}"))
                    })?;
                }
            }
            moev_core::storage::KIND_COLLATERAL_WITHDRAWAL => {
                let rec = moev_core::credit::CollateralWithdrawalRecord::decode_strict(&raw)
                    .map_err(|e| {
                        GatewayError::Storage(format!("COLW1 inválido en SessionLog: {e}"))
                    })?;
                if withdrawals.insert(rec.withdrawal_id) {
                    collateral.apply_recorded_withdrawal(&rec).map_err(|e| {
                        GatewayError::Storage(format!("COLW1 no aplicable en SessionLog: {e}"))
                    })?;
                }
            }
            _ => {}
        }
    }
    if !collateral.conserves() {
        return Err(GatewayError::Storage(
            "descuadre de conservación en SessionLog de colateral".into(),
        ));
    }
    Ok(())
}

/// Comprueba que `(node_id, pk_bytes)` esté registrado como auditor, delator o
/// worker pineado (`MUT-E9`, nunca anónimo) y que no exista conflicto de clave
/// entre registros (`E-94b`).
fn registered_withdrawal_vk(
    cfg: &GatewayConfig,
    node_id: u64,
    pk_bytes: &[u8; 32],
) -> Result<ed25519_dalek::VerifyingKey, GatewayError> {
    if node_id == 0 || node_id == moev_core::audit::SAMPLING_CHALLENGER_ID {
        return Err(GatewayError::InvalidRequest(
            "node_id reservado o inválido".into(),
        ));
    }
    let mut expected_opt: Option<([u8; 32], &'static str)> = None;
    for (label, map) in [
        ("audit_auditor_pubkeys", &cfg.audit_auditor_pubkeys),
        ("audit_delator_pubkeys", &cfg.audit_delator_pubkeys),
        ("cluster_worker_pubkeys", &cfg.cluster_worker_pubkeys),
    ] {
        if let Some(hex) = map.get(&node_id) {
            let decoded = crate::receipts::decode_hex::<32>(hex).ok_or_else(|| {
                GatewayError::Config(format!("clave registrada[{node_id}] inválida en {label}"))
            })?;
            if let Some((prev, prev_label)) = expected_opt {
                if prev != decoded {
                    return Err(GatewayError::Config(format!(
                        "conflicto de clave pública para node_id {node_id} entre {prev_label} y {label}"
                    )));
                }
            } else {
                expected_opt = Some((decoded, label));
            }
        }
    }
    let (expected, _) = expected_opt.ok_or_else(|| {
        GatewayError::InvalidRequest(format!("node_id {node_id} no registrado para retiro"))
    })?;
    if &expected != pk_bytes {
        return Err(GatewayError::InvalidRequest(
            "pubkey_hex no corresponde al node_id registrado".into(),
        ));
    }
    ed25519_dalek::VerifyingKey::from_bytes(pk_bytes)
        .map_err(|_| GatewayError::InvalidRequest("pubkey Ed25519 inválida".into()))
}

/// `POST /v1/earnings/withdraw` — retiro firmado `COLW1` (`kind = 17`,
/// `iter-93`, `MUT-E9`) con persist-before-commit en `MOEVLOG2`, reconciliación
/// `MUT-E8` previa, dedup por `withdrawal_id` y bloqueo ante desafío abierto.
#[allow(clippy::too_many_lines)]
async fn post_earnings_withdraw(
    State(st): State<Arc<AppState>>,
    Extension(guard): Extension<Arc<AuditReplayGuard>>,
    OpenAiJson(req): OpenAiJson<EarningsWithdrawReq>,
) -> Result<Json<Value>, GatewayError> {
    let withdrawal_id = crate::receipts::decode_hex::<32>(&req.withdrawal_id_hex)
        .ok_or_else(|| GatewayError::InvalidRequest("withdrawal_id_hex inválido".into()))?;
    let pk_bytes = crate::receipts::decode_hex::<32>(&req.pubkey_hex)
        .ok_or_else(|| GatewayError::InvalidRequest("pubkey_hex inválido".into()))?;
    let sig = crate::receipts::decode_hex::<64>(&req.sig_hex)
        .ok_or_else(|| GatewayError::InvalidRequest("sig_hex inválido".into()))?;
    let now = unix_now();
    // E-94a: no permitir timestamps futuros en COLW1 para impedir adelantar la
    // maduración de 24 h (apply_recorded_withdrawal usa rec.ts_secs).
    if req.ts_secs > now {
        return Err(GatewayError::InvalidRequest(
            "timestamp del retiro en el futuro no permitido (evita adelantar ventana de 24 h)"
                .into(),
        ));
    }
    if now.saturating_sub(req.ts_secs) > moev_core::audit::T_FRAUDE_SECS {
        return Err(GatewayError::InvalidRequest(
            "timestamp del retiro fuera de la ventana permitida (24 h)".into(),
        ));
    }
    let vk = registered_withdrawal_vk(&st.config, req.node_id, &pk_bytes)?;
    let rec = moev_core::credit::CollateralWithdrawalRecord {
        withdrawal_id,
        node_id: req.node_id,
        earnings_milli: req.earnings_milli,
        bounty_milli: req.bounty_milli,
        ts_secs: req.ts_secs,
        node_pubkey: pk_bytes,
        sig,
    };
    rec.verify_signature(&vk)
        .map_err(|e| GatewayError::InvalidRequest(e.to_string()))?;

    let _ = reconcile_pending_collateral_slashes(&st, &guard).await;
    let pending_reconcile = guard
        .pending_slash_challenges
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .len();
    if pending_reconcile > 0 {
        return Err(GatewayError::Storage(
            "reconciliación de slash pendiente; retiro bloqueado fail-closed".into(),
        ));
    }

    let _write_guard = guard.collateral_write_lock.lock().await;
    // E-94b: re-comprobar dentro del lock para cerrar la ventana TOCTOU entre
    // reconciliación MUT-E8 y un nuevo AUDV1 con quórum.
    if !guard
        .pending_slash_challenges
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_empty()
    {
        return Err(GatewayError::Storage(
            "reconciliación de slash pendiente; retiro bloqueado fail-closed".into(),
        ));
    }
    {
        let seen = guard
            .collateral_withdrawals
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if seen.contains(&withdrawal_id) {
            return Err(GatewayError::InvalidRequest(
                "withdrawal_id duplicado (doble retiro rechazado)".into(),
            ));
        }
        if seen.len() >= MAX_AUDIT_EVENTS
            || st.quota.collateral_withdrawal_count() >= MAX_AUDIT_EVENTS
        {
            return Err(GatewayError::Overloaded);
        }
    }
    if req.earnings_milli > 0 && challenge_freeze_open(&guard, req.node_id, now) {
        return Err(GatewayError::InvalidRequest(
            "retiro de ganancias congelado por desafío abierto".into(),
        ));
    }
    // Persist-before-commit: valida maduración + saldo sobre un clon antes de tocar disco.
    {
        let mut preview = guard
            .collateral
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        preview
            .apply_recorded_withdrawal(&rec)
            .map_err(|e| GatewayError::InvalidRequest(e.to_string()))?;
    }
    let encoded = rec.encode().to_vec();
    let quota_bg = Arc::clone(&st.quota);
    tokio::task::spawn_blocking(move || quota_bg.record_collateral_withdrawal(&encoded))
        .await
        .map_err(|e| GatewayError::Storage(format!("worker de retiro abortó: {e}")))??;
    let (withdrawn_now, remaining_withdrawable, remaining_bounty, withdrawn_node_total, conserves) = {
        let mut col = guard
            .collateral
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let amt = col
            .apply_recorded_withdrawal(&rec)
            .map_err(|e| GatewayError::Storage(format!("COLW1 no aplicable: {e}")))?;
        (
            amt,
            col.withdrawable_milli(req.node_id),
            col.bounty_milli(req.node_id),
            col.withdrawn_milli(req.node_id),
            col.conserves(),
        )
    };
    guard
        .collateral_withdrawals
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(withdrawal_id);
    Ok(Json(json!({
        "accepted": true,
        "persisted_kind": moev_core::storage::KIND_COLLATERAL_WITHDRAWAL,
        "withdrawal_id_hex": req.withdrawal_id_hex,
        "node_id": req.node_id,
        "earnings_withdrawn_milli": req.earnings_milli,
        "bounty_withdrawn_milli": req.bounty_milli,
        "withdrawn_total_now_milli": withdrawn_now,
        "remaining_withdrawable_milli": remaining_withdrawable,
        "remaining_bounty_milli": remaining_bounty,
        "withdrawn_node_total_milli": withdrawn_node_total,
        "conserves": conserves,
    })))
}

#[derive(Debug, Deserialize)]
struct AuditChallengeReq {
    challenge_id_hex: String,
    receipt_hash_hex: String,
    accused_node_id: u64,
    challenger_node_id: u64,
    receipt_ts_secs: u64,
    created_ts_secs: u64,
    pubkey_hex: String,
    sig_hex: String,
}

#[derive(Debug, Deserialize)]
struct AuditVerdictReq {
    challenge_id_hex: String,
    accused_node_id: u64,
    auditor_node_id: u64,
    kind: u8,
    max_delta: u8,
    ts_secs: u64,
    pubkey_hex: String,
    sig_hex: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AuditDelatorReq {
    challenge_id_hex: String,
    delator_node_id: u64,
    pubkey_hex: String,
    #[serde(default)]
    evidence_hex: String,
    ts_secs: u64,
    sig_hex: String,
}

/// Decodifica hex de longitud variable acotado a `max_bytes`.
fn decode_hex_var(s: &str, max_bytes: usize) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || s.len() / 2 > max_bytes || !s.is_ascii() {
        return None;
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
        let hi = hex_nibble(pair[0])?;
        let lo = hex_nibble(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

const fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    }
}

/// Comprueba que `(node_id, pk_bytes)` sea un delator registrado (en
/// `audit_delator_pubkeys` o `cluster_worker_pubkeys`) y que no coluda con
/// ningún auditor registrado (`MUT-E7`).
fn registered_delator_vk(
    cfg: &GatewayConfig,
    node_id: u64,
    pk_bytes: &[u8; 32],
) -> Result<ed25519_dalek::VerifyingKey, GatewayError> {
    if node_id == 0 || node_id == moev_core::audit::SAMPLING_CHALLENGER_ID {
        return Err(GatewayError::InvalidRequest(
            "delator_node_id reservado o inválido".into(),
        ));
    }
    let pk_hex = crate::receipts::encode_hex(pk_bytes);
    if cfg.audit_auditor_pubkeys.contains_key(&node_id)
        || cfg.audit_auditor_pubkeys.values().any(|apk| apk == &pk_hex)
    {
        return Err(GatewayError::InvalidRequest(
            "delator no puede ser un auditor registrado (colusión)".into(),
        ));
    }
    let expected_hex = cfg
        .audit_delator_pubkeys
        .get(&node_id)
        .or_else(|| cfg.cluster_worker_pubkeys.get(&node_id))
        .ok_or_else(|| {
            GatewayError::InvalidRequest(format!(
                "delator_node_id {node_id} no registrado en el ledger"
            ))
        })?;
    let expected = crate::receipts::decode_hex::<32>(expected_hex)
        .ok_or_else(|| GatewayError::Config(format!("clave de delator[{node_id}] inválida")))?;
    if &expected != pk_bytes {
        return Err(GatewayError::InvalidRequest(
            "pubkey_hex no corresponde al delator_node_id registrado".into(),
        ));
    }
    ed25519_dalek::VerifyingKey::from_bytes(pk_bytes)
        .map_err(|_| GatewayError::InvalidRequest("pubkey Ed25519 del delator inválida".into()))
}

/// Resuelve el delator verificable para el pago del 10 % en un slash
/// (`MUT-E7` + cierre `Q4`). Exige un `DELA1` persistido y válido cuyo
/// `delator_node_id` coincida con el `challenger_node_id` original del desafío
/// (anti front-running). Si falta o falla, devuelve `None` y el 10 % se quema.
fn verified_delator_for_slash(
    cfg: &GatewayConfig,
    claim_opt: Option<&moev_core::audit::DelatorClaim>,
    accused_node_id: u64,
    expected_challenger_node_id: Option<u64>,
    fraud_auditors: &std::collections::BTreeSet<u64>,
) -> Option<u64> {
    let claim = claim_opt?;
    let expected_ch = expected_challenger_node_id?;
    if expected_ch == moev_core::audit::SAMPLING_CHALLENGER_ID
        || claim.delator_node_id != expected_ch
    {
        return None;
    }
    let vk = registered_delator_vk(cfg, claim.delator_node_id, &claim.delator_pubkey).ok()?;
    moev_core::audit::verify_delator_eligibility(
        claim,
        &vk,
        accused_node_id,
        fraud_auditors,
        false,
    )
    .ok()?;
    Some(claim.delator_node_id)
}

/// `POST /v1/audit/delator` — registra un reclamo firmado `DELA1` (`kind = 16`,
/// `iter-92`, `MUT-E7`) exigiendo firma Ed25519, registro previo, no
/// auto-reporte, no colusión con auditores y no doble reclamo.
#[allow(clippy::too_many_lines)]
async fn post_audit_delator(
    State(st): State<Arc<AppState>>,
    Extension(guard): Extension<Arc<AuditReplayGuard>>,
    OpenAiJson(req): OpenAiJson<AuditDelatorReq>,
) -> Result<Json<Value>, GatewayError> {
    let challenge_id = crate::receipts::decode_hex::<32>(&req.challenge_id_hex)
        .ok_or_else(|| GatewayError::InvalidRequest("challenge_id_hex inválido".into()))?;
    let pk_bytes = crate::receipts::decode_hex::<32>(&req.pubkey_hex)
        .ok_or_else(|| GatewayError::InvalidRequest("pubkey_hex inválido".into()))?;
    let sig = crate::receipts::decode_hex::<64>(&req.sig_hex)
        .ok_or_else(|| GatewayError::InvalidRequest("sig_hex inválido".into()))?;
    let evidence = decode_hex_var(
        &req.evidence_hex,
        moev_core::audit::MAX_DELATOR_EVIDENCE_BYTES,
    )
    .ok_or_else(|| GatewayError::InvalidRequest("evidence_hex inválido o excede límite".into()))?;
    let now = unix_now();
    if req.ts_secs > now.saturating_add(MAX_CHALLENGE_FUTURE_SKEW_SECS)
        || now.saturating_sub(req.ts_secs) > moev_core::audit::T_FRAUDE_SECS
    {
        return Err(GatewayError::InvalidRequest(
            "timestamp del reclamo fuera de la ventana de fraude (24 h)".into(),
        ));
    }
    let Some(entry) = lookup_fresh_challenge(&guard, &challenge_id, now) else {
        return Err(GatewayError::InvalidRequest(
            "el reclamo DELA1 exige un desafío conocido y vigente (TTL 24 h)".into(),
        ));
    };
    if entry.challenger_node_id == moev_core::audit::SAMPLING_CHALLENGER_ID {
        return Err(GatewayError::InvalidRequest(
            "desafío de muestreo protocolario no admite reclamo DELA1".into(),
        ));
    }
    if req.delator_node_id != entry.challenger_node_id {
        return Err(GatewayError::InvalidRequest(
            "delator_node_id debe coincidir con el challenger_node_id original del desafío (anti front-running)".into(),
        ));
    }
    let vk = registered_delator_vk(&st.config, req.delator_node_id, &pk_bytes)?;
    let mut auditor_ids = std::collections::BTreeSet::new();
    {
        let fva = guard
            .fraud_verdict_auditors
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(set) = fva.get(&challenge_id) {
            auditor_ids.extend(set.iter().copied());
        }
    }
    {
        let seen_v = guard
            .seen_verdicts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for &(cid, aid) in seen_v.iter() {
            if cid == challenge_id {
                auditor_ids.insert(aid);
            }
        }
    }
    let claim = moev_core::audit::DelatorClaim {
        challenge_id,
        delator_node_id: req.delator_node_id,
        delator_pubkey: pk_bytes,
        evidence,
        ts_secs: req.ts_secs,
        sig,
    };
    let _write_guard = guard.delator_write_lock.lock().await;
    let already_claimed = guard
        .delator_claims
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .contains_key(&challenge_id);
    moev_core::audit::verify_delator_eligibility(
        &claim,
        &vk,
        entry.accused_node_id,
        &auditor_ids,
        already_claimed,
    )
    .map_err(|e| GatewayError::InvalidRequest(e.to_string()))?;
    {
        let already_slashed = guard
            .collateral_slashes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(&challenge_id);
        if already_slashed {
            return Err(GatewayError::InvalidRequest(
                "el desafío ya fue slasheado; reclamo DELA1 tardío".into(),
            ));
        }
        let len = guard
            .delator_claims
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len();
        if len >= MAX_AUDIT_EVENTS || st.quota.delator_claim_count() >= MAX_AUDIT_EVENTS {
            return Err(GatewayError::Overloaded);
        }
    }
    let encoded = claim
        .encode()
        .map_err(|e| GatewayError::InvalidRequest(e.to_string()))?;
    let quota_bg = Arc::clone(&st.quota);
    let persist_res = tokio::task::spawn_blocking(move || quota_bg.record_delator_claim(&encoded))
        .await
        .map_err(|e| GatewayError::Storage(format!("worker de delator abortó: {e}")))?;
    persist_res?;
    guard
        .delator_claims
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(challenge_id, claim);
    Ok(Json(json!({
        "accepted": true,
        "persisted_kind": moev_core::storage::KIND_DELATOR_CLAIM,
        "challenge_id_hex": req.challenge_id_hex,
        "delator_node_id": req.delator_node_id,
    })))
}

/// Recomputa el `challenge_id` canónico de `moev_core::audit::AuditChallenge`.
fn expected_challenge_id(
    receipt_hash: &[u8; 32],
    accused_node_id: u64,
    challenger_node_id: u64,
    created_ts_secs: u64,
) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(b"MOEV-AUDIT-CHAL-1");
    h.update(receipt_hash);
    h.update(&accused_node_id.to_le_bytes());
    h.update(&challenger_node_id.to_le_bytes());
    h.update(&created_ts_secs.to_le_bytes());
    *h.finalize().as_bytes()
}

/// Comprueba la allowlist de claves públicas de auditoría si está configurada.
fn check_auditor_pubkey_policy(
    cfg: &GatewayConfig,
    pubkey_hex: &str,
) -> Result<bool, GatewayError> {
    if cfg.audit_allowed_pubkeys.is_empty() {
        return Ok(false);
    }
    if cfg.audit_allowed_pubkeys.iter().any(|k| k == pubkey_hex) {
        Ok(true)
    } else {
        Err(GatewayError::InvalidRequest(
            "pubkey_hex de auditor no está en audit_allowed_pubkeys".into(),
        ))
    }
}

/// `POST /v1/audit/challenge` — verifica firma Ed25519 estricta, disjunción,
/// `challenge_id` canónico, deduplicación y ventana `T_fraude = 24 h`
/// (`S-18`, `S-28`, `S-29`).
#[allow(clippy::too_many_lines)]
async fn post_audit_challenge(
    State(st): State<Arc<AppState>>,
    Extension(guard): Extension<Arc<AuditReplayGuard>>,
    OpenAiJson(req): OpenAiJson<AuditChallengeReq>,
) -> Result<Json<Value>, GatewayError> {
    let challenge_id = crate::receipts::decode_hex::<32>(&req.challenge_id_hex)
        .ok_or_else(|| GatewayError::InvalidRequest("challenge_id_hex inválido".into()))?;
    let receipt_hash = crate::receipts::decode_hex::<32>(&req.receipt_hash_hex)
        .ok_or_else(|| GatewayError::InvalidRequest("receipt_hash_hex inválido".into()))?;
    let pk_bytes = crate::receipts::decode_hex::<32>(&req.pubkey_hex)
        .ok_or_else(|| GatewayError::InvalidRequest("pubkey_hex inválido".into()))?;
    let sig = crate::receipts::decode_hex::<64>(&req.sig_hex)
        .ok_or_else(|| GatewayError::InvalidRequest("sig_hex inválido".into()))?;
    let registered = check_auditor_pubkey_policy(&st.config, &req.pubkey_hex)?;
    let expected_id = expected_challenge_id(
        &receipt_hash,
        req.accused_node_id,
        req.challenger_node_id,
        req.created_ts_secs,
    );
    if challenge_id != expected_id {
        return Err(GatewayError::InvalidRequest(
            "challenge_id_hex no coincide con el hash canónico del desafío".into(),
        ));
    }
    let now = unix_now();
    if req.created_ts_secs > now.saturating_add(MAX_CHALLENGE_FUTURE_SKEW_SECS)
        || !moev_core::audit::FraudWindow::can_challenge(req.receipt_ts_secs, req.created_ts_secs)
    {
        return Err(GatewayError::InvalidRequest(
            "ventana de fraude o marca de tiempo de desafío inválida".into(),
        ));
    }
    let vk = ed25519_dalek::VerifyingKey::from_bytes(&pk_bytes)
        .map_err(|_| GatewayError::InvalidRequest("pubkey Ed25519 inválida".into()))?;
    let challenge = moev_core::audit::AuditChallenge {
        challenge_id,
        receipt_hash,
        accused_node_id: req.accused_node_id,
        challenger_node_id: req.challenger_node_id,
        receipt_ts_secs: req.receipt_ts_secs,
        created_ts_secs: req.created_ts_secs,
        sig,
    };
    challenge
        .verify(&vk, now)
        .map_err(|e| GatewayError::InvalidRequest(e.to_string()))?;
    let entry = ChallengeEntry {
        seen_at: now,
        receipt_hash,
        accused_node_id: req.accused_node_id,
        challenger_node_id: req.challenger_node_id,
        created_ts_secs: req.created_ts_secs,
    };
    // Serializa check+append durable+alta en memoria: el desafío no se hace
    // visible hasta que `AUCH1` está en disco (arXiv:2608.17176), y dos POST
    // concurrentes no duplican el registro (`iter-87`, `MUT-E3a`).
    let _write_guard = guard.challenge_write_lock.lock().await;
    {
        let mut seen = guard
            .seen_challenges
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        prune_seen_challenges(&mut seen, now, CHALLENGE_TTL_SECS);
        if seen.contains_key(&challenge_id) {
            return Err(GatewayError::InvalidRequest(
                "desafío de auditoría duplicado".into(),
            ));
        }
        if seen.len() >= MAX_AUDIT_EVENTS {
            return Err(GatewayError::Overloaded);
        }
    }
    let rec = moev_core::audit::AuditChallengeRecord {
        challenge_id,
        receipt_hash: entry.receipt_hash,
        accused_node_id: entry.accused_node_id,
        challenger_node_id: entry.challenger_node_id,
        receipt_ts_secs: req.receipt_ts_secs,
        created_ts_secs: entry.created_ts_secs,
        seen_at_secs: now,
        challenger_pubkey: pk_bytes,
        sig,
    };
    let encoded = rec.encode();
    let quota_bg = Arc::clone(&st.quota);
    let persist_res = match tokio::task::spawn_blocking(move || {
        quota_bg.record_audit_challenge(&encoded)
    })
    .await
    {
        Ok(Ok(())) => Ok(()),
        Ok(Err(err)) => Err(err),
        Err(e) => Err(GatewayError::Storage(format!(
            "worker de desafío abortó: {e}"
        ))),
    };
    persist_res?;
    {
        let mut seen = guard
            .seen_challenges
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        seen.insert(challenge_id, entry);
    }
    Ok(Json(json!({
        "accepted": true,
        "auditor_pubkey_registered": registered,
        "challenge_persisted": true,
        "persisted_kind": moev_core::storage::KIND_AUDIT_CHALLENGE,
        "challenge_seen_at_secs": now,
        "challenge_id_hex": req.challenge_id_hex,
        "accused_node_id": req.accused_node_id,
        "challenger_node_id": req.challenger_node_id,
    })))
}

/// `POST /v1/audit/verdict` — verifica firma Ed25519 estricta, disjunción,
/// allowlist opcional, deduplicación y tope `MAX_AUDIT_EVENTS`, y persiste
/// `AUDV1` en `SessionLog kind = 4` (`KIND_AUDIT_EVENT`).
#[allow(clippy::too_many_lines)]
async fn post_audit_verdict(
    State(st): State<Arc<AppState>>,
    Extension(guard): Extension<Arc<AuditReplayGuard>>,
    OpenAiJson(req): OpenAiJson<AuditVerdictReq>,
) -> Result<Json<Value>, GatewayError> {
    let challenge_id = crate::receipts::decode_hex::<32>(&req.challenge_id_hex)
        .ok_or_else(|| GatewayError::InvalidRequest("challenge_id_hex inválido".into()))?;
    let pk_bytes = crate::receipts::decode_hex::<32>(&req.pubkey_hex)
        .ok_or_else(|| GatewayError::InvalidRequest("pubkey_hex inválido".into()))?;
    let sig = crate::receipts::decode_hex::<64>(&req.sig_hex)
        .ok_or_else(|| GatewayError::InvalidRequest("sig_hex inválido".into()))?;
    let registered = check_auditor_pubkey_policy(&st.config, &req.pubkey_hex)?;
    let auditor_key_registered =
        registered_auditor_matches(&st.config, req.auditor_node_id, &pk_bytes)?;
    let kind = moev_core::audit::VerdictKind::from_u8(req.kind)
        .ok_or_else(|| GatewayError::InvalidRequest("kind de veredicto inválido (0..=2)".into()))?;
    let vk = ed25519_dalek::VerifyingKey::from_bytes(&pk_bytes)
        .map_err(|_| GatewayError::InvalidRequest("pubkey Ed25519 inválida".into()))?;
    let verdict = moev_core::audit::AuditVerdict {
        challenge_id,
        accused_node_id: req.accused_node_id,
        auditor_node_id: req.auditor_node_id,
        kind,
        max_delta: req.max_delta,
        ts_secs: req.ts_secs,
        sig,
    };
    let now = unix_now();
    if req.ts_secs > now.saturating_add(MAX_CHALLENGE_FUTURE_SKEW_SECS)
        || now.saturating_sub(req.ts_secs) > moev_core::audit::T_FRAUDE_SECS
    {
        return Err(GatewayError::InvalidRequest(
            "timestamp de veredicto fuera de la ventana de fraude (24 h)".into(),
        ));
    }
    verdict
        .verify(&vk)
        .map_err(|e| GatewayError::InvalidRequest(e.to_string()))?;
    let challenge_entry = lookup_fresh_challenge(&guard, &challenge_id, now);
    if kind == moev_core::audit::VerdictKind::FraudAttributed {
        let Some(entry) = challenge_entry.as_ref() else {
            return Err(GatewayError::InvalidRequest(
                "FraudAttributed exige un desafío conocido y vigente (TTL 24 h; POST /v1/audit/challenge o /v1/audit/work)"
                    .into(),
            ));
        };
        if entry.accused_node_id != req.accused_node_id {
            return Err(GatewayError::InvalidRequest(
                "acusado del veredicto no coincide con el desafío".into(),
            ));
        }
    } else if let Some(entry) = challenge_entry.as_ref() {
        if entry.accused_node_id != req.accused_node_id {
            return Err(GatewayError::InvalidRequest(
                "acusado del veredicto no coincide con el desafío".into(),
            ));
        }
    }
    let key = (challenge_id, req.auditor_node_id);
    {
        let mut seen = guard
            .seen_verdicts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if seen.contains(&key) {
            return Err(GatewayError::InvalidRequest(
                "veredicto duplicado para este desafío y auditor".into(),
            ));
        }
        if seen.len() >= MAX_AUDIT_EVENTS || st.quota.audit_event_count() >= MAX_AUDIT_EVENTS {
            return Err(GatewayError::Overloaded);
        }
        seen.insert(key);
    }
    let rec = moev_core::audit::AuditEventRecord {
        challenge_id,
        accused_node_id: req.accused_node_id,
        auditor_node_id: req.auditor_node_id,
        kind,
        max_delta: req.max_delta,
        ts_secs: req.ts_secs,
        sig,
    };
    let encoded = rec.encode();
    let quota_bg = Arc::clone(&st.quota);
    let write_res = tokio::task::spawn_blocking(move || quota_bg.record_audit_event(&encoded))
        .await
        .map_err(|e| GatewayError::Storage(format!("worker de auditoría abortó: {e}")))?;
    if let Err(err) = write_res {
        let mut seen = guard
            .seen_verdicts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        seen.remove(&key);
        return Err(err);
    }
    let slash_quorum_reached =
        if kind == moev_core::audit::VerdictKind::FraudAttributed && auditor_key_registered {
            let count = {
                let mut fva = guard
                    .fraud_verdict_auditors
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let set = fva.entry(challenge_id).or_default();
                set.insert(req.auditor_node_id);
                set.len()
            };
            count >= st.config.audit_slash_quorum
        } else {
            false
        };
    let mut collateral_slashed = false;
    let mut collateral_slashed_milli = 0_u64;
    let mut collateral_already_slashed = false;
    let mut auditor_bounty_milli = 0_u64;
    let mut whistleblower_bounty_milli = 0_u64;
    let mut collateral_burned_milli = 0_u64;
    if kind == moev_core::audit::VerdictKind::FraudAttributed
        && auditor_key_registered
        && slash_quorum_reached
    {
        let _write_guard = guard.collateral_write_lock.lock().await;
        let already = guard
            .collateral_slashes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(&challenge_id);
        if already {
            collateral_already_slashed = true;
        } else if let Some(entry) = challenge_entry.as_ref() {
            let mut fraud_auditors = std::collections::BTreeSet::new();
            {
                let fva = guard
                    .fraud_verdict_auditors
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(set) = fva.get(&challenge_id) {
                    fraud_auditors.extend(set.iter().copied());
                }
            }
            fraud_auditors.insert(req.auditor_node_id);
            let claim_opt = guard
                .delator_claims
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&challenge_id)
                .cloned();
            let challenger = verified_delator_for_slash(
                &st.config,
                claim_opt.as_ref(),
                req.accused_node_id,
                Some(entry.challenger_node_id),
                &fraud_auditors,
            );
            let quote = {
                let col = guard
                    .collateral
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                col.quote_slash(
                    req.accused_node_id,
                    moev_core::credit::COLLATERAL_FRAUD_SLASH_MILLE,
                    req.auditor_node_id,
                    challenger,
                    moev_core::audit::BountyPolicy::WHISTLEBLOWER,
                )
            };
            match quote {
                Ok(q) => {
                    // MUT-E8: marca pendiente antes del append de `COLS1`.
                    // Si el disco falla (`ENOSPC`), el desafío queda en
                    // `pending_slash_challenges` y se reconcilia en caliente
                    // en la siguiente lectura o al reiniciar.
                    guard
                        .pending_slash_challenges
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .insert(challenge_id);
                    let rec = moev_core::credit::CollateralSlashRecord {
                        challenge_id,
                        accused_node_id: req.accused_node_id,
                        auditor_node_id: req.auditor_node_id,
                        challenger_node_id: challenger,
                        fraction_mille: moev_core::credit::COLLATERAL_FRAUD_SLASH_MILLE,
                        slashed_milli: q.slashed_milli,
                        auditor_reward_milli: q.auditor_reward_milli,
                        whistleblower_reward_milli: q.whistleblower_reward_milli,
                        burned_milli: q.burned_milli,
                        ts_secs: req.ts_secs,
                        bounty: moev_core::audit::BountyPolicy::WHISTLEBLOWER,
                    };
                    let raw = rec.encode();
                    let quota_bg = Arc::clone(&st.quota);
                    let write_res =
                        tokio::task::spawn_blocking(move || quota_bg.record_collateral_slash(&raw))
                            .await
                            .map_err(|e| {
                                GatewayError::Storage(format!("worker de colateral abortó: {e}"))
                            })?;
                    write_res?;
                    {
                        let mut col = guard
                            .collateral
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        col.apply_recorded_slash(&rec).map_err(|e| {
                            GatewayError::Storage(format!("COLS1 no aplicable: {e}"))
                        })?;
                    }
                    guard
                        .collateral_slashes
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .insert(challenge_id);
                    guard
                        .pending_slash_challenges
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .remove(&challenge_id);
                    collateral_slashed = true;
                    collateral_slashed_milli = q.slashed_milli;
                    auditor_bounty_milli = q.auditor_reward_milli;
                    whistleblower_bounty_milli = q.whistleblower_reward_milli;
                    collateral_burned_milli = q.burned_milli;
                }
                Err(moev_core::audit::AuditError::InsufficientBond { .. }) => {
                    guard
                        .pending_slash_challenges
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .remove(&challenge_id);
                }
                Err(e) => return Err(GatewayError::InvalidRequest(e.to_string())),
            }
        }
    }
    let mut certificate_persisted = false;
    let mut certificate_id_hex: Option<String> = None;
    let mut audit_paid_total_milli = 0_u64;
    if kind == moev_core::audit::VerdictKind::Valid {
        if let Some(cert) = maybe_build_certificate(&st, &guard, &verdict, now) {
            let cert_id = cert.certificate_id();
            match persist_certificate_if_new(&st, &guard, &cert).await {
                Ok(Some(persisted)) => {
                    certificate_persisted = true;
                    certificate_id_hex = Some(crate::receipts::encode_hex(&cert_id));
                    audit_paid_total_milli =
                        persisted.settlement.map_or(0, |s| s.payout.total_milli);
                    guard
                        .valid_verdicts
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .remove(&challenge_id);
                }
                Ok(None) => {
                    certificate_id_hex = Some(crate::receipts::encode_hex(&cert_id));
                }
                Err(err) => return Err(err),
            }
        }
    }
    Ok(Json(json!({
        "accepted": true,
        "auditor_pubkey_registered": registered,
        "persisted_kind": moev_core::storage::KIND_AUDIT_EVENT,
        "challenge_id_hex": req.challenge_id_hex,
        "auditor_node_id": req.auditor_node_id,
        "kind": req.kind,
        "certificate_persisted": certificate_persisted,
        "certificate_id_hex": certificate_id_hex,
        "audit_paid_total_milli": audit_paid_total_milli,
        "auditor_key_registered": auditor_key_registered,
        "collateral_slashed": collateral_slashed,
        "collateral_slashed_milli": collateral_slashed_milli,
        "collateral_already_slashed": collateral_already_slashed,
        "auditor_bounty_milli": auditor_bounty_milli,
        "whistleblower_bounty_milli": whistleblower_bounty_milli,
        "burned_milli": collateral_burned_milli,
        "collateral_persisted_kind": moev_core::storage::KIND_COLLATERAL_SLASH,
        "collateral_bounty_policy": "whistleblower",
        "slash_quorum_required": st.config.audit_slash_quorum,
    })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AuditCertificateReq {
    certificate_hex: String,
}

/// Construye el mapa `node_id → clave` de auditores autorizados desde la config.
fn configured_auditor_keys(
    cfg: &GatewayConfig,
) -> Result<std::collections::BTreeMap<u64, ed25519_dalek::VerifyingKey>, GatewayError> {
    let mut keys = std::collections::BTreeMap::new();
    for (&nid, pk_hex) in &cfg.audit_auditor_pubkeys {
        let Some(pk_bytes) = crate::receipts::decode_hex::<32>(pk_hex) else {
            return Err(GatewayError::Config(format!(
                "audit_auditor_pubkeys[{nid}] inválida"
            )));
        };
        let vk = ed25519_dalek::VerifyingKey::from_bytes(&pk_bytes).map_err(|_| {
            GatewayError::Config(format!("audit_auditor_pubkeys[{nid}] Ed25519 inválida"))
        })?;
        keys.insert(nid, vk);
    }
    Ok(keys)
}

/// Comprueba que `node_id` esté registrado en `audit_auditor_pubkeys` y que
/// `pk_bytes` sea su clave. Si el mapa está vacío devuelve `Ok(false)` (modo
/// abierto histórico: no se slashea colateral ni se construyen certificados).
fn registered_auditor_matches(
    cfg: &GatewayConfig,
    node_id: u64,
    pk_bytes: &[u8; 32],
) -> Result<bool, GatewayError> {
    if cfg.audit_auditor_pubkeys.is_empty() {
        return Ok(false);
    }
    let Some(expected_hex) = cfg.audit_auditor_pubkeys.get(&node_id) else {
        return Err(GatewayError::InvalidRequest(format!(
            "auditor_node_id {node_id} no registrado en audit_auditor_pubkeys"
        )));
    };
    let expected = crate::receipts::decode_hex::<32>(expected_hex).ok_or_else(|| {
        GatewayError::Config(format!("audit_auditor_pubkeys[{node_id}] inválida"))
    })?;
    if &expected != pk_bytes {
        return Err(GatewayError::InvalidRequest(
            "pubkey_hex no corresponde al auditor_node_id registrado".into(),
        ));
    }
    Ok(true)
}

/// Resultado de persistir un `AUDC1` nuevo y liquidar su recompensa.
struct PersistedCertificate {
    cu_auditado_milli: u64,
    settlement: Option<moev_core::credit::AuditSettlement>,
}

/// Reconstruye el libro de doble entrada del fondo desde el ledger:
/// `CLCR1` (`kind = 3`) acredita y `AUPA1` (`kind = 9`) liquida en orden.
fn audit_fund_ledger_from_quota(quota: &dyn QuotaReader) -> moev_core::credit::AuditFundLedger {
    let mut ledger = moev_core::credit::AuditFundLedger::default();
    for raw in quota.cluster_credit_records() {
        if let Ok(rec) = moev_core::cluster::ClusterCreditRecord::decode_strict(&raw) {
            let _ = ledger.credit_settlement(rec.gross_milli, rec.fee_milli, rec.net_pool_milli);
        }
    }
    for raw in quota.audit_payout_records() {
        if let Ok(rec) = moev_core::credit::AuditPayoutRecord::decode_strict(&raw) {
            let _ = rec.apply_to(&mut ledger);
        }
    }
    for raw in quota.audit_correctness_payout_records() {
        if let Ok(rec) = moev_core::credit::AuditPayoutRecord::decode_correctness_strict(&raw) {
            let _ = rec.apply_correctness_to(&mut ledger);
        }
    }
    ledger
}

/// Libro de doble entrada estricto: un `CLCR1`/`AUPA1` ilegible o incoherente
/// impide liquidar (fail-closed) en vez de ignorarse en silencio (`iter-78`).
fn audit_fund_ledger_strict(
    quota: &dyn QuotaReader,
) -> Result<moev_core::credit::AuditFundLedger, GatewayError> {
    let mut ledger = moev_core::credit::AuditFundLedger::default();
    for raw in quota.cluster_credit_records() {
        let rec = moev_core::cluster::ClusterCreditRecord::decode_strict(&raw)
            .map_err(|e| GatewayError::Storage(format!("CLCR1 ilegible: {e}")))?;
        ledger
            .credit_settlement(rec.gross_milli, rec.fee_milli, rec.net_pool_milli)
            .map_err(|e| GatewayError::Storage(format!("CLCR1 incoherente: {e}")))?;
    }
    for raw in quota.audit_payout_records() {
        let rec = moev_core::credit::AuditPayoutRecord::decode_strict(&raw)
            .map_err(|e| GatewayError::Storage(format!("AUPA1 ilegible: {e}")))?;
        rec.apply_to(&mut ledger)
            .map_err(|e| GatewayError::Storage(format!("AUPA1 incoherente: {e}")))?;
    }
    for raw in quota.audit_correctness_payout_records() {
        let rec = moev_core::credit::AuditPayoutRecord::decode_correctness_strict(&raw)
            .map_err(|e| GatewayError::Storage(format!("AUPC1 ilegible: {e}")))?;
        rec.apply_correctness_to(&mut ledger)
            .map_err(|e| GatewayError::Storage(format!("AUPC1 incoherente: {e}")))?;
    }
    Ok(ledger)
}

/// Índice `receipt_hash → cu_used_milli` de receipts persistidos (`kind = 0`),
/// verificando firma Ed25519 y `leaf_hash` antes de confiar en el CU declarado.
fn persisted_receipt_cu_map(quota: &dyn QuotaReader) -> HashMap<[u8; 32], u64> {
    let mut map = HashMap::new();
    for raw in quota.receipt_json_snapshot() {
        let Ok(receipt) = serde_json::from_slice::<crate::receipts::SignedReceipt>(&raw) else {
            continue;
        };
        if !receipt.verify() {
            continue;
        }
        let hash = moev_core::transparency::leaf_hash(&receipt.canonical_bytes());
        map.insert(hash, receipt.cu_used_milli);
    }
    map
}

/// Liquida y persiste `AUPA1` bajo `settlement_lock` (fail-closed si el libro
/// no se puede reconstruir). Marca el certificado como pagado solo tras
/// persistir el `AUPA1`.
fn settle_certificate_locked(
    quota: &dyn QuotaReader,
    guard: &AuditReplayGuard,
    cert: &moev_core::audit::AuditCertificate,
    cu_auditado_milli: u64,
) -> Result<moev_core::credit::AuditSettlement, GatewayError> {
    let certificate_id = cert.certificate_id();
    let receipt_hash = cert.receipt_hash;
    let auditor_ids: Vec<u64> = cert.verdicts.iter().map(|v| v.auditor_node_id).collect();
    let _lock = guard
        .settlement_lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut ledger = audit_fund_ledger_strict(quota)?;
    let outcome = ledger.settle_certificate(
        certificate_id,
        receipt_hash,
        cu_auditado_milli,
        &auditor_ids,
    );
    if outcome.applied {
        let rec = moev_core::credit::AuditPayoutRecord::from_settlement(
            certificate_id,
            receipt_hash,
            cu_auditado_milli,
            outcome.payout,
            &auditor_ids,
        );
        let encoded = rec
            .encode()
            .map_err(|e| GatewayError::Storage(format!("AUPA1 inválido: {e}")))?;
        quota.record_audit_payout(&encoded)?;
        guard.mark_cert_paid(certificate_id);
    }
    Ok(outcome)
}

/// Liquida la recompensa de un `AUDC1` ya persistido (doble entrada en
/// `AuditFundLedger`, `AUPA1` `kind = 9`). Busca el `cu_used_milli` en los
/// receipts retenidos en memoria y, si el gateway reinició, en los receipts
/// persistidos (`kind = 0`, firma y hoja verificadas). Devuelve `Ok(None)` si
/// el receipt no está en ninguno de los dos (pago 0 sin deuda).
async fn settle_after_certificate(
    st: &Arc<AppState>,
    guard: &Arc<AuditReplayGuard>,
    cert: &moev_core::audit::AuditCertificate,
) -> Result<Option<(u64, moev_core::credit::AuditSettlement)>, GatewayError> {
    let receipt_cu = st
        .receipts
        .find_by_receipt_hash(&cert.receipt_hash)
        .map(|r| r.cu_used_milli);
    let cert_bg = cert.clone();
    let quota_bg = Arc::clone(&st.quota);
    let guard_bg = Arc::clone(guard);
    let result = tokio::task::spawn_blocking(
        move || -> Result<Option<(u64, moev_core::credit::AuditSettlement)>, GatewayError> {
            let cu_auditado_milli = match receipt_cu {
                Some(cu) => Some(cu),
                None => persisted_receipt_cu_map(quota_bg.as_ref())
                    .get(&cert_bg.receipt_hash)
                    .copied(),
            };
            let Some(cu_auditado_milli) = cu_auditado_milli else {
                return Ok(None);
            };
            let outcome = settle_certificate_locked(
                quota_bg.as_ref(),
                guard_bg.as_ref(),
                &cert_bg,
                cu_auditado_milli,
            )?;
            Ok(Some((cu_auditado_milli, outcome)))
        },
    )
    .await
    .map_err(|e| GatewayError::Storage(format!("worker de liquidación abortó: {e}")))??;
    Ok(result)
}

/// Recovery on-read/replay: si un `AUDC1` persistido aún no tiene `AUPA1`,
/// intenta liquidarlo ahora (idempotente; no duplica pagos). Devuelve `true` si
/// creó el `AUPA1` en esta llamada (`iter-78`).
async fn recover_certificate_payout(
    st: &Arc<AppState>,
    guard: &Arc<AuditReplayGuard>,
    cert: &moev_core::audit::AuditCertificate,
) -> Result<bool, GatewayError> {
    let cert_id = cert.certificate_id();
    if guard.is_cert_paid(&cert_id) {
        return Ok(false);
    }
    let Some((_, outcome)) = settle_after_certificate(st, guard, cert).await? else {
        return Ok(false);
    };
    if outcome.applied {
        guard.note_recovered_payout();
        Ok(true)
    } else {
        Ok(false)
    }
}

/// Recovery al arranque: escanea `AUDC1` (`kind = 8`) frente a `AUPA1`
/// (`kind = 9`) y liquida los certificados sin pago (crash entre los dos
/// appends). Idempotente; omite sin deuda los certificados cuyo receipt no se
/// conserva. Devuelve cuántos `AUPA1` se crearon.
fn recover_pending_audit_payouts(quota: &dyn QuotaReader, guard: &AuditReplayGuard) -> usize {
    let certs: Vec<moev_core::audit::AuditCertificate> = quota
        .audit_certificate_records()
        .iter()
        .filter_map(|raw| moev_core::audit::AuditCertificate::decode_strict(raw).ok())
        .collect();
    if certs.is_empty() {
        return 0;
    }
    let receipt_map = persisted_receipt_cu_map(quota);
    let mut ledger = match audit_fund_ledger_strict(quota) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("AVISO recuperación auditoría: libro ilegible: {e}");
            return 0;
        }
    };
    let _lock = guard
        .settlement_lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut recovered = 0_usize;
    for cert in certs {
        let cert_id = cert.certificate_id();
        if guard.is_cert_paid(&cert_id) {
            continue;
        }
        let Some(&cu_auditado_milli) = receipt_map.get(&cert.receipt_hash) else {
            eprintln!(
                "AVISO recuperación auditoría: AUDC1 {} sin receipt retenido; pago omitido (sin deuda)",
                crate::receipts::encode_hex(&cert_id)
            );
            continue;
        };
        let auditor_ids: Vec<u64> = cert.verdicts.iter().map(|v| v.auditor_node_id).collect();
        let outcome =
            ledger.settle_certificate(cert_id, cert.receipt_hash, cu_auditado_milli, &auditor_ids);
        if !outcome.applied {
            continue;
        }
        let rec = moev_core::credit::AuditPayoutRecord::from_settlement(
            cert_id,
            cert.receipt_hash,
            cu_auditado_milli,
            outcome.payout,
            &auditor_ids,
        );
        let Ok(encoded) = rec.encode() else {
            eprintln!("AVISO recuperación auditoría: AUPA1 inválido");
            break;
        };
        match quota.record_audit_payout(&encoded) {
            Ok(()) => {
                guard.mark_cert_paid(cert_id);
                guard.note_recovered_payout();
                recovered += 1;
            }
            Err(e) => {
                eprintln!("AVISO recuperación auditoría: no se pudo persistir AUPA1: {e}");
                break;
            }
        }
    }
    recovered
}

/// Recovery al arranque del dual-write `AUDV1`→`COLS1` (`iter-88`):
/// si un veredicto `FraudAttributed` de auditor registrado quedó persistido
/// sin su `COLS1` (crash entre los dos appends), re-cotiza el slash contra el
/// colateral hidratado y persiste `COLS1` una sola vez. La firma `AUDV1` se
/// verifica contra la pubkey registrada; el retador sale de `AUCH1` si existe
/// (si el desafío era sintético no persistido, se usa `None`: sin bounty de
/// delator). Idempotente por `challenge_id`; sin claves configuradas no hace
/// nada (modo abierto). Devuelve cuántos `COLS1` se crearon.
#[allow(clippy::too_many_lines)]
fn recover_pending_collateral_slashes(
    quota: &dyn QuotaReader,
    guard: &AuditReplayGuard,
    cfg: &GatewayConfig,
) -> usize {
    if cfg.audit_auditor_pubkeys.is_empty() {
        return 0;
    }
    let events: Vec<moev_core::audit::AuditEventRecord> = quota
        .audit_event_records()
        .iter()
        .filter_map(|raw| moev_core::audit::AuditEventRecord::decode_strict(raw).ok())
        .filter(|rec| rec.kind == moev_core::audit::VerdictKind::FraudAttributed)
        .collect();
    if events.is_empty() {
        return 0;
    }
    let mut distinct_by_challenge: HashMap<[u8; 32], HashSet<u64>> = HashMap::new();
    for rec in &events {
        distinct_by_challenge
            .entry(rec.challenge_id)
            .or_default()
            .insert(rec.auditor_node_id);
    }
    let quorum_challenges: HashSet<[u8; 32]> = distinct_by_challenge
        .iter()
        .filter(|(_, auditors)| auditors.len() >= cfg.audit_slash_quorum)
        .map(|(cid, _)| *cid)
        .collect();
    let mut challenges: HashMap<[u8; 32], (u64, u64)> = HashMap::new();
    for raw in quota.audit_challenge_records() {
        if challenges.len() >= MAX_AUDIT_EVENTS {
            break;
        }
        if let Ok(rec) = moev_core::audit::AuditChallengeRecord::decode_strict(&raw) {
            challenges
                .entry(rec.challenge_id)
                .or_insert((rec.accused_node_id, rec.challenger_node_id));
        }
    }
    let mut delator_claims: HashMap<[u8; 32], moev_core::audit::DelatorClaim> = HashMap::new();
    for raw in quota.delator_claim_records() {
        if delator_claims.len() >= MAX_AUDIT_EVENTS {
            break;
        }
        if let Ok(claim) = moev_core::audit::DelatorClaim::decode_strict(&raw) {
            delator_claims.entry(claim.challenge_id).or_insert(claim);
        }
    }
    let mut recovered = 0_usize;
    for rec in events {
        let already = guard
            .collateral_slashes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(&rec.challenge_id);
        if already {
            continue;
        }
        if !quorum_challenges.contains(&rec.challenge_id) {
            continue;
        }
        let Some(expected_hex) = cfg.audit_auditor_pubkeys.get(&rec.auditor_node_id) else {
            continue;
        };
        let Some(pk_bytes) = crate::receipts::decode_hex::<32>(expected_hex) else {
            continue;
        };
        let Ok(vk) = ed25519_dalek::VerifyingKey::from_bytes(&pk_bytes) else {
            continue;
        };
        let verdict = moev_core::audit::AuditVerdict {
            challenge_id: rec.challenge_id,
            accused_node_id: rec.accused_node_id,
            auditor_node_id: rec.auditor_node_id,
            kind: rec.kind,
            max_delta: rec.max_delta,
            ts_secs: rec.ts_secs,
            sig: rec.sig,
        };
        if verdict.verify(&vk).is_err() {
            continue;
        }
        let mut fraud_auditors = std::collections::BTreeSet::new();
        if let Some(set) = distinct_by_challenge.get(&rec.challenge_id) {
            fraud_auditors.extend(set.iter().copied());
        }
        fraud_auditors.insert(rec.auditor_node_id);
        let expected_challenger =
            challenges
                .get(&rec.challenge_id)
                .and_then(|&(accused, ch_id)| {
                    if accused == rec.accused_node_id {
                        Some(ch_id)
                    } else {
                        None
                    }
                });
        let whistleblower = verified_delator_for_slash(
            cfg,
            delator_claims.get(&rec.challenge_id),
            rec.accused_node_id,
            expected_challenger,
            &fraud_auditors,
        );
        let quoted = {
            let col = guard
                .collateral
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            col.quote_slash(
                rec.accused_node_id,
                moev_core::credit::COLLATERAL_FRAUD_SLASH_MILLE,
                rec.auditor_node_id,
                whistleblower,
                moev_core::audit::BountyPolicy::WHISTLEBLOWER,
            )
        };
        let Ok(q) = quoted else {
            if matches!(
                quoted,
                Err(moev_core::audit::AuditError::InsufficientBond { .. })
            ) {
                guard
                    .pending_slash_challenges
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove(&rec.challenge_id);
            }
            continue;
        };
        let cols = moev_core::credit::CollateralSlashRecord {
            challenge_id: rec.challenge_id,
            accused_node_id: rec.accused_node_id,
            auditor_node_id: rec.auditor_node_id,
            challenger_node_id: whistleblower,
            fraction_mille: moev_core::credit::COLLATERAL_FRAUD_SLASH_MILLE,
            slashed_milli: q.slashed_milli,
            auditor_reward_milli: q.auditor_reward_milli,
            whistleblower_reward_milli: q.whistleblower_reward_milli,
            burned_milli: q.burned_milli,
            ts_secs: rec.ts_secs,
            bounty: moev_core::audit::BountyPolicy::WHISTLEBLOWER,
        };
        let raw = cols.encode();
        if let Err(e) = quota.record_collateral_slash(&raw) {
            eprintln!("AVISO recuperación colateral: no se pudo persistir COLS1: {e}");
            break;
        }
        let apply = {
            let mut col = guard
                .collateral
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            col.apply_recorded_slash(&cols)
        };
        if apply.is_err() {
            eprintln!("AVISO recuperación colateral: COLS1 persistido no aplicable en memoria");
            continue;
        }
        guard
            .collateral_slashes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(rec.challenge_id);
        guard
            .pending_slash_challenges
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&rec.challenge_id);
        guard
            .collateral_slashes_recovered
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        recovered += 1;
    }
    recovered
}

/// Reconciliación on-read de slashes `AUDV1`→`COLS1` pendientes (`MUT-E8`).
/// Camino rápido `O(1)` cuando `pending_slash_challenges` está vacío.
async fn reconcile_pending_collateral_slashes(
    st: &Arc<AppState>,
    guard: &Arc<AuditReplayGuard>,
) -> usize {
    let has_pending = !guard
        .pending_slash_challenges
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_empty();
    if !has_pending {
        return 0;
    }
    let _write_guard = guard.collateral_write_lock.lock().await;
    let quota_bg = Arc::clone(&st.quota);
    let guard_bg = Arc::clone(guard);
    let cfg_bg = Arc::clone(&st.config);
    tokio::task::spawn_blocking(move || {
        recover_pending_collateral_slashes(quota_bg.as_ref(), &guard_bg, &cfg_bg)
    })
    .await
    .unwrap_or(0)
}

/// `true` si hay al menos una clave de verificador y el umbral es mayoría
/// estricta (`threshold × 2 > claves autorizadas`, `iter-79`).
fn correctness_majority_ok(cfg: &GatewayConfig) -> bool {
    let n = cfg.audit_auditor_pubkeys.len();
    n > 0 && cfg.audit_certificate_threshold.saturating_mul(2) > n
}

/// Liquida y persiste `AUPC1` (`kind = 13`) bajo `settlement_lock`
/// (`iter-79`). Mismo fondo de auditoría y tope duro que `AUPA1`, con
/// deduplicación separada por `certificate_id`/`receipt_hash`.
fn settle_correctness_certificate_locked(
    quota: &dyn QuotaReader,
    guard: &AuditReplayGuard,
    cert: &CorrectnessCertificate,
    cu_auditado_milli: u64,
) -> Result<moev_core::credit::AuditSettlement, GatewayError> {
    let certificate_id = cert.certificate_id();
    let receipt_hash = cert.receipt_hash;
    let verifier_ids: Vec<u64> = cert.verdicts.iter().map(|v| v.auditor_node_id).collect();
    let _lock = guard
        .settlement_lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut ledger = audit_fund_ledger_strict(quota)?;
    let outcome = ledger.settle_correctness_certificate(
        certificate_id,
        receipt_hash,
        cu_auditado_milli,
        &verifier_ids,
    );
    if outcome.applied {
        let rec = moev_core::credit::AuditPayoutRecord::from_settlement(
            certificate_id,
            receipt_hash,
            cu_auditado_milli,
            outcome.payout,
            &verifier_ids,
        );
        let encoded = rec
            .encode_correctness()
            .map_err(|e| GatewayError::Storage(format!("AUPC1 inválido: {e}")))?;
        quota.record_audit_correctness_payout(&encoded)?;
        guard.mark_correctness_paid(certificate_id);
    }
    Ok(outcome)
}

/// Liquida un `AUCC1` ya persistido (cuenta en el mismo libro de doble
/// entrada que `AUPA1`, con tope duro y sin deuda). `Ok(None)` si el receipt
/// no está en memoria ni persistido.
async fn settle_correctness_after_certificate(
    st: &Arc<AppState>,
    guard: &Arc<AuditReplayGuard>,
    cert: &CorrectnessCertificate,
) -> Result<Option<(u64, moev_core::credit::AuditSettlement)>, GatewayError> {
    let receipt_cu = st
        .receipts
        .find_by_receipt_hash(&cert.receipt_hash)
        .map(|r| r.cu_used_milli);
    let cert_bg = cert.clone();
    let quota_bg = Arc::clone(&st.quota);
    let guard_bg = Arc::clone(guard);
    let result = tokio::task::spawn_blocking(
        move || -> Result<Option<(u64, moev_core::credit::AuditSettlement)>, GatewayError> {
            let cu_auditado_milli = match receipt_cu {
                Some(cu) => Some(cu),
                None => persisted_receipt_cu_map(quota_bg.as_ref())
                    .get(&cert_bg.receipt_hash)
                    .copied(),
            };
            let Some(cu_auditado_milli) = cu_auditado_milli else {
                return Ok(None);
            };
            let outcome = settle_correctness_certificate_locked(
                quota_bg.as_ref(),
                guard_bg.as_ref(),
                &cert_bg,
                cu_auditado_milli,
            )?;
            Ok(Some((cu_auditado_milli, outcome)))
        },
    )
    .await
    .map_err(|e| {
        GatewayError::Storage(format!("worker de liquidación correctness abortó: {e}"))
    })??;
    Ok(result)
}

/// Recovery on-read/replay de `AUCC1` → `AUPC1` (idempotente; `true` si creó
/// el `AUPC1` en esta llamada, `iter-79`).
async fn recover_correctness_payout(
    st: &Arc<AppState>,
    guard: &Arc<AuditReplayGuard>,
    cert: &CorrectnessCertificate,
) -> Result<bool, GatewayError> {
    let cert_id = cert.certificate_id();
    if guard.is_correctness_paid(&cert_id) {
        return Ok(false);
    }
    let Some((_, outcome)) = settle_correctness_after_certificate(st, guard, cert).await? else {
        return Ok(false);
    };
    if outcome.applied {
        guard.note_recovered_correctness_payout();
        Ok(true)
    } else {
        Ok(false)
    }
}

/// Recovery al arranque de `AUCC1` (`kind = 10`) frente a `AUPC1`
/// (`kind = 13`). Idempotente; omite sin deuda los certificados sin receipt.
fn recover_pending_correctness_payouts(quota: &dyn QuotaReader, guard: &AuditReplayGuard) -> usize {
    let certs: Vec<CorrectnessCertificate> = quota
        .audit_correctness_certificate_records()
        .iter()
        .filter_map(|raw| CorrectnessCertificate::decode_strict(raw).ok())
        .collect();
    if certs.is_empty() {
        return 0;
    }
    let receipt_map = persisted_receipt_cu_map(quota);
    let mut ledger = match audit_fund_ledger_strict(quota) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("AVISO recuperación correctness: libro ilegible: {e}");
            return 0;
        }
    };
    let _lock = guard
        .settlement_lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut recovered = 0_usize;
    for cert in certs {
        let cert_id = cert.certificate_id();
        if guard.is_correctness_paid(&cert_id) {
            continue;
        }
        let Some(&cu_auditado_milli) = receipt_map.get(&cert.receipt_hash) else {
            eprintln!(
                "AVISO recuperación correctness: AUCC1 {} sin receipt retenido; pago omitido (sin deuda)",
                crate::receipts::encode_hex(&cert_id)
            );
            continue;
        };
        let verifier_ids: Vec<u64> = cert.verdicts.iter().map(|v| v.auditor_node_id).collect();
        let outcome = ledger.settle_correctness_certificate(
            cert_id,
            cert.receipt_hash,
            cu_auditado_milli,
            &verifier_ids,
        );
        if !outcome.applied {
            continue;
        }
        let rec = moev_core::credit::AuditPayoutRecord::from_settlement(
            cert_id,
            cert.receipt_hash,
            cu_auditado_milli,
            outcome.payout,
            &verifier_ids,
        );
        let Ok(encoded) = rec.encode_correctness() else {
            eprintln!("AVISO recuperación correctness: AUPC1 inválido");
            break;
        };
        match quota.record_audit_correctness_payout(&encoded) {
            Ok(()) => {
                guard.mark_correctness_paid(cert_id);
                guard.note_recovered_correctness_payout();
                recovered += 1;
            }
            Err(e) => {
                eprintln!("AVISO recuperación correctness: no se pudo persistir AUPC1: {e}");
                break;
            }
        }
    }
    recovered
}

/// Persiste un `AUCC1` nuevo (`kind = 10`), lo cachea por `trace_id` y liquida
/// su recompensa (`AUPC1`, `kind = 13`). `Ok(None)` si el `certificate_id`
/// ya existía (replay).
async fn persist_correctness_certificate_if_new(
    st: &Arc<AppState>,
    guard: &Arc<AuditReplayGuard>,
    cert: &CorrectnessCertificate,
) -> Result<Option<(u64, Option<moev_core::credit::AuditSettlement>)>, GatewayError> {
    let cert_id = cert.certificate_id();
    let canonical = cert.encode();
    let already_seen = {
        let mut seen = guard
            .seen_correctness_certificates
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if seen.contains(&cert_id) {
            true
        } else {
            if seen.len() >= MAX_AUDIT_EVENTS
                || st.quota.audit_correctness_certificate_count() >= MAX_AUDIT_EVENTS
            {
                return Err(GatewayError::Overloaded);
            }
            seen.insert(cert_id);
            false
        }
    };
    if already_seen {
        if let Err(err) = recover_correctness_payout(st, guard, cert).await {
            eprintln!("AVISO recuperación AUPC1 en replay de AUCC1: {err}");
        }
        return Ok(None);
    }
    let quota_bg = Arc::clone(&st.quota);
    let canonical_bg = canonical.clone();
    let write_res = tokio::task::spawn_blocking(move || {
        quota_bg.record_audit_correctness_certificate(&canonical_bg)
    })
    .await
    .map_err(|e| GatewayError::Storage(format!("worker de AUCC1 abortó: {e}")))?;
    if let Err(err) = write_res {
        guard
            .seen_correctness_certificates
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&cert_id);
        return Err(err);
    }
    guard
        .correctness_certificates_by_trace
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(cert.trace_id(), canonical);
    let settlement = settle_correctness_after_certificate(st, guard, cert).await?;
    Ok(Some(match settlement {
        Some((cu, s)) => (cu, Some(s)),
        None => (0, None),
    }))
}

/// Persiste un `AUDC1` ya verificado si su `certificate_id` es nuevo, guarda
/// la caché por `receipt_hash` y liquida su recompensa (`AUPA1`, `kind = 9`).
/// Devuelve `Ok(None)` si el certificado ya existía (replay).
async fn persist_certificate_if_new(
    st: &Arc<AppState>,
    guard: &Arc<AuditReplayGuard>,
    cert: &moev_core::audit::AuditCertificate,
) -> Result<Option<PersistedCertificate>, GatewayError> {
    let cert_id = cert.certificate_id();
    let canonical = cert.encode();
    let already_seen = {
        let mut seen = guard
            .seen_certificates
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if seen.contains(&cert_id) {
            true
        } else {
            if seen.len() >= MAX_AUDIT_EVENTS
                || st.quota.audit_certificate_count() >= MAX_AUDIT_EVENTS
            {
                return Err(GatewayError::Overloaded);
            }
            seen.insert(cert_id);
            false
        }
    };
    if already_seen {
        if let Err(err) = recover_certificate_payout(st, guard, cert).await {
            eprintln!("AVISO recuperación AUPA1 en replay de AUDC1: {err}");
        }
        return Ok(None);
    }
    let quota_bg = Arc::clone(&st.quota);
    let canonical_bg = canonical.clone();
    let write_res =
        tokio::task::spawn_blocking(move || quota_bg.record_audit_certificate(&canonical_bg))
            .await
            .map_err(|e| GatewayError::Storage(format!("worker de certificado abortó: {e}")))?;
    if let Err(err) = write_res {
        let mut seen = guard
            .seen_certificates
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        seen.remove(&cert_id);
        return Err(err);
    }
    guard
        .certificates_by_receipt
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(cert.receipt_hash, canonical);
    let settlement = settle_after_certificate(st, guard, cert).await?;
    let cu_auditado_milli = settlement.map_or(0, |(cu, _)| cu);
    let settlement = settlement.map(|(_, s)| s);
    Ok(Some(PersistedCertificate {
        cu_auditado_milli,
        settlement,
    }))
}

/// `GET /v1/audit/certificate/{receipt_hash}` — devuelve el `AUDC1` canónico
/// persistido para ese receipt (auth Bearer), con `ETag` y caché inmutable
/// (`Cache-Control: public, max-age=31536000, immutable`, `iter-77b`).
async fn get_audit_certificate(
    State(st): State<Arc<AppState>>,
    Extension(guard): Extension<Arc<AuditReplayGuard>>,
    Path(receipt_hash_hex): Path<String>,
) -> Result<Response, GatewayError> {
    let Some(receipt_hash) = crate::receipts::decode_hex::<32>(&receipt_hash_hex) else {
        return Err(GatewayError::NotFound(format!(
            "certificado para {receipt_hash_hex}"
        )));
    };
    let Some(raw) = guard
        .certificates_by_receipt
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&receipt_hash)
        .cloned()
    else {
        return Err(GatewayError::NotFound(format!(
            "certificado para {receipt_hash_hex}"
        )));
    };
    let cert = moev_core::audit::AuditCertificate::decode_strict(&raw)
        .map_err(|e| GatewayError::Storage(format!("AUDC1 persistido ilegible: {e}")))?;
    if let Err(err) = recover_certificate_payout(&st, &guard, &cert).await {
        eprintln!("AVISO recuperación AUPA1 en GET de certificado: {err}");
    }
    let cert_id_hex = crate::receipts::encode_hex(&cert.certificate_id());
    let verdicts: Vec<Value> = cert
        .verdicts
        .iter()
        .map(|v| {
            json!({
                "auditor_node_id": v.auditor_node_id,
                "kind": v.kind as u8,
                "max_delta": v.max_delta,
                "ts_secs": v.ts_secs,
                "sig_hex": crate::receipts::encode_hex(&v.sig),
            })
        })
        .collect();
    let body = json!({
        "spec": "AUDC1",
        "receipt_hash_hex": crate::receipts::encode_hex(&receipt_hash),
        "challenge_id_hex": crate::receipts::encode_hex(&cert.challenge_id()),
        "certificate_id_hex": cert_id_hex,
        "accused_node_id": cert.accused_node_id,
        "challenger_node_id": cert.challenger_node_id,
        "created_ts_secs": cert.created_ts_secs,
        "auditors": cert.verdicts.len(),
        "threshold": st.config.audit_certificate_threshold,
        "verdicts": verdicts,
        "certificate_hex": crate::receipts::encode_hex(&raw),
        "persisted_kind": moev_core::storage::KIND_AUDIT_CERTIFICATE,
    });
    let mut resp = Json(body).into_response();
    let headers = resp.headers_mut();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=31536000, immutable"),
    );
    if let Ok(etag) = HeaderValue::from_str(&format!("\"{cert_id_hex}\"")) {
        headers.insert(header::ETAG, etag);
    }
    Ok(resp)
}

/// Construye el `AUDC1` en cuanto hay `threshold` veredictos `Valid` de
/// auditores distintos registrados en `audit_auditor_pubkeys` sobre un desafío
/// conocido (`iter-77`).
fn maybe_build_certificate(
    st: &AppState,
    guard: &AuditReplayGuard,
    verdict: &moev_core::audit::AuditVerdict,
    now: u64,
) -> Option<moev_core::audit::AuditCertificate> {
    if st.config.audit_auditor_pubkeys.is_empty() {
        return None;
    }
    let entry = lookup_fresh_challenge(guard, &verdict.challenge_id, now)?;
    let expected_cid = moev_core::audit::challenge_id_for(
        entry.receipt_hash,
        entry.accused_node_id,
        entry.challenger_node_id,
        entry.created_ts_secs,
    );
    if expected_cid != verdict.challenge_id
        || entry.accused_node_id != verdict.accused_node_id
        || verdict.kind != moev_core::audit::VerdictKind::Valid
    {
        return None;
    }
    let keys = configured_auditor_keys(&st.config).ok()?;
    let threshold = st.config.audit_certificate_threshold;
    let mut valid = guard
        .valid_verdicts
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(vk) = keys.get(&verdict.auditor_node_id) {
        if verdict.verify(vk).is_ok() {
            valid
                .entry(verdict.challenge_id)
                .or_default()
                .entry(verdict.auditor_node_id)
                .or_insert_with(|| verdict.clone());
        }
    }
    let stored = valid.get(&verdict.challenge_id)?;
    let mut chosen = Vec::new();
    for (nid, v) in stored {
        let Some(vk) = keys.get(nid) else {
            continue;
        };
        if v.challenge_id != expected_cid
            || v.accused_node_id != entry.accused_node_id
            || v.kind != moev_core::audit::VerdictKind::Valid
            || v.verify(vk).is_err()
        {
            continue;
        }
        chosen.push(v.clone());
    }
    if chosen.len() < threshold.max(moev_core::audit::AUDIT_CERT_MIN_AUDITORS) {
        return None;
    }
    let cert = moev_core::audit::AuditCertificate {
        receipt_hash: entry.receipt_hash,
        accused_node_id: entry.accused_node_id,
        challenger_node_id: entry.challenger_node_id,
        created_ts_secs: entry.created_ts_secs,
        verdicts: chosen,
    };
    cert.verify(&keys, threshold).ok()?;
    Some(cert)
}

/// Tope de trabajos de auditoría devueltos por `GET /v1/audit/work`.
pub const MAX_WORK_JOBS: usize = 64;

/// Construye los trabajos de auditoría pendientes: receipts muestreados
/// (`p0 = 20‰`, decisión determinista `S-15`) aún sin `AUDC1` y dentro de la
/// ventana de fraude de 24 h. El desafío es determinista por receipt:
/// `challenger_node_id = SAMPLING_CHALLENGER_ID`, `created_ts_secs = receipt.ts_secs`.
fn build_audit_jobs(
    st: &AppState,
    guard: &AuditReplayGuard,
    now: u64,
) -> (Vec<Value>, Vec<([u8; 32], ChallengeEntry)>) {
    let mut jobs = Vec::new();
    let mut new_challenges = Vec::new();
    let certified = guard
        .certificates_by_receipt
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    for receipt in st.receipts.receipts_snapshot() {
        if jobs.len() >= MAX_WORK_JOBS {
            break;
        }
        if !receipt_audit_decision(&receipt).0 {
            continue;
        }
        let receipt_hash = moev_core::transparency::leaf_hash(&receipt.canonical_bytes());
        if certified.contains_key(&receipt_hash) {
            continue;
        }
        if !moev_core::audit::FraudWindow::can_challenge(receipt.ts_secs, now) {
            continue;
        }
        let Ok(Some(bundle)) = st.receipts.inclusion_proof(&receipt.receipt_id, None, now) else {
            continue;
        };
        let accused = st.config.node_id;
        let challenger = moev_core::audit::SAMPLING_CHALLENGER_ID;
        let created = receipt.ts_secs;
        let challenge_id =
            moev_core::audit::challenge_id_for(receipt_hash, accused, challenger, created);
        let entry = ChallengeEntry {
            seen_at: now,
            receipt_hash,
            accused_node_id: accused,
            challenger_node_id: challenger,
            created_ts_secs: created,
        };
        let is_new = {
            let mut seen = guard
                .seen_challenges
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            prune_seen_challenges(&mut seen, now, CHALLENGE_TTL_SECS);
            match seen.entry(challenge_id) {
                std::collections::hash_map::Entry::Vacant(v) => {
                    v.insert(entry.clone());
                    true
                }
                std::collections::hash_map::Entry::Occupied(_) => false,
            }
        };
        if is_new {
            new_challenges.push((challenge_id, entry));
        }
        jobs.push(json!({
            "challenge_id_hex": crate::receipts::encode_hex(&challenge_id),
            "receipt_hash_hex": crate::receipts::encode_hex(&receipt_hash),
            "accused_node_id": accused,
            "challenger_node_id": challenger,
            "receipt_ts_secs": receipt.ts_secs,
            "created_ts_secs": created,
            "receipt": receipt,
            "inclusion": bundle,
        }));
    }
    (jobs, new_challenges)
}

/// `GET /v1/audit/work` — trabajos de auditoría muestreados pendientes para el
/// loop desatendido (`moev auditor start`, `iter-77`). Requiere auth Bearer.
async fn get_audit_work(
    State(st): State<Arc<AppState>>,
    Extension(guard): Extension<Arc<AuditReplayGuard>>,
) -> Json<Value> {
    let now = unix_now();
    let (jobs, new_challenges) = build_audit_jobs(&st, &guard, now);
    // Persiste los desafíos sintéticos recién creados como `AUCH1` para que
    // sobrevivan al reinicio (freeze de retirada, `FraudAttributed`,
    // auto-certificado). Idempotente por `challenge_id` (`iter-89`, MUT-E5).
    if !new_challenges.is_empty() {
        let _lock = guard.challenge_write_lock.lock().await;
        let synth_key = ed25519_dalek::SigningKey::from_bytes(&[0x53; 32]);
        let synth_pk = synth_key.verifying_key().to_bytes();
        for (challenge_id, entry) in &new_challenges {
            {
                let persisted = guard
                    .persisted_challenges
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if persisted.contains(challenge_id) {
                    continue;
                }
            }
            let Ok(challenge) = moev_core::audit::AuditChallenge::sign(
                entry.receipt_hash,
                entry.accused_node_id,
                entry.challenger_node_id,
                entry.created_ts_secs,
                entry.created_ts_secs,
                &synth_key,
            ) else {
                continue;
            };
            let rec = moev_core::audit::AuditChallengeRecord {
                challenge_id: *challenge_id,
                receipt_hash: entry.receipt_hash,
                accused_node_id: entry.accused_node_id,
                challenger_node_id: entry.challenger_node_id,
                receipt_ts_secs: entry.created_ts_secs,
                created_ts_secs: entry.created_ts_secs,
                seen_at_secs: entry.seen_at,
                challenger_pubkey: synth_pk,
                sig: challenge.sig,
            };
            let encoded = rec.encode();
            let quota_bg = Arc::clone(&st.quota);
            let persist_res = match tokio::task::spawn_blocking(move || {
                quota_bg.record_audit_challenge(&encoded)
            })
            .await
            {
                Ok(Ok(())) => Ok(()),
                Ok(Err(err)) => Err(err),
                Err(e) => Err(GatewayError::Storage(format!(
                    "worker de desafío sintético abortó: {e}"
                ))),
            };
            if persist_res.is_ok() {
                let mut persisted = guard
                    .persisted_challenges
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                persisted.insert(*challenge_id);
            }
        }
    }
    Json(json!({
        "node_id": st.config.node_id,
        "count": jobs.len(),
        "max_jobs": MAX_WORK_JOBS,
        "threshold": st.config.audit_certificate_threshold,
        "audit_reward_per_mille": moev_core::credit::AUDIT_REWARD_MILLE,
        "jobs": jobs,
    }))
}

/// `POST /v1/audit/certificate` — verifica un certificado agregado `AUDC1`
/// (`ADR-027`): `≥ threshold` auditores distintos con veredicto `Valid` sobre
/// el mismo receipt, firma Ed25519 estricta, deduplicación por
/// `certificate_id` y persistencia en `SessionLog kind = 8`.
async fn post_audit_certificate(
    State(st): State<Arc<AppState>>,
    Extension(guard): Extension<Arc<AuditReplayGuard>>,
    OpenAiJson(req): OpenAiJson<AuditCertificateReq>,
) -> Result<Json<Value>, GatewayError> {
    if st.config.audit_auditor_pubkeys.is_empty() {
        return Err(GatewayError::InvalidRequest(
            "sin audit_auditor_pubkeys configuradas: el nodo no puede verificar certificados"
                .into(),
        ));
    }
    let raw = crate::receipts::decode_hex_vec(
        &req.certificate_hex,
        moev_core::audit::AUDIT_CERT_MAX_BYTES,
    )
    .ok_or_else(|| {
        GatewayError::InvalidRequest("certificate_hex inválido o excede el tamaño máximo".into())
    })?;
    let cert = moev_core::audit::AuditCertificate::decode_strict(&raw)
        .map_err(|e| GatewayError::InvalidRequest(format!("certificado rechazado: {e}")))?;
    let keys = configured_auditor_keys(&st.config)?;
    let threshold = st.config.audit_certificate_threshold;
    let auditors = cert
        .verify(&keys, threshold)
        .map_err(|e| GatewayError::InvalidRequest(format!("certificado rechazado: {e}")))?;
    let cert_id = cert.certificate_id();
    let Some(persisted) = persist_certificate_if_new(&st, &guard, &cert).await? else {
        return Err(GatewayError::InvalidRequest(
            "certificado de auditoría duplicado".into(),
        ));
    };
    let payout = persisted.settlement.map(|s| s.payout);
    Ok(Json(json!({
        "accepted": true,
        "certificate_id_hex": crate::receipts::encode_hex(&cert_id),
        "receipt_hash_hex": crate::receipts::encode_hex(&cert.receipt_hash),
        "auditors": auditors,
        "threshold": threshold,
        "persisted_kind": moev_core::storage::KIND_AUDIT_CERTIFICATE,
        "cu_auditado_milli": persisted.cu_auditado_milli,
        "audit_paid_total_milli": payout.map_or(0, |p| p.total_milli),
        "audit_paid_per_auditor_milli": payout.map_or(0, |p| p.per_auditor_milli),
        "audit_pool_capped": payout.is_some_and(|p| p.capped),
        "audit_settlement_applied": persisted.settlement.is_some_and(|s| s.applied),
        "audit_payout_kind": moev_core::storage::KIND_AUDIT_PAYOUT,
    })))
}

/// `POST /v1/audit/correctness/commit` — el rico compromete una traza `MCP`
/// (`iter-79`): el gateway recalcula la raíz Merkle de los claims, valida
/// geometría y `TOPLOC`, ata la traza a un receipt propio dentro de la
/// ventana de fraude, exige umbral con **mayoría estricta** de las claves
/// autorizadas y persiste `AUCT1` (`kind = 12`). Idempotente por `trace_id`.
async fn post_correctness_commit(
    State(st): State<Arc<AppState>>,
    Extension(guard): Extension<Arc<AuditReplayGuard>>,
    OpenAiJson(req): OpenAiJson<TraceCommitReq>,
) -> Result<Json<Value>, GatewayError> {
    let keys = configured_auditor_keys(&st.config)?;
    if keys.is_empty() {
        return Err(GatewayError::InvalidRequest(
            "sin audit_auditor_pubkeys configuradas: no se pueden emitir certificados de correctness"
                .into(),
        ));
    }
    let threshold = st.config.audit_certificate_threshold;
    if !correctness_majority_ok(&st.config) {
        return Err(GatewayError::InvalidRequest(format!(
            "umbral {threshold} no es mayoría estricta de {} claves autorizadas: reduzca el umbral o registre más verificadores",
            keys.len()
        )));
    }
    let receipt_hash = crate::receipts::decode_hex::<32>(&req.receipt_hash_hex)
        .ok_or_else(|| GatewayError::InvalidRequest("receipt_hash_hex inválido".into()))?;
    let receipt = st
        .receipts
        .find_by_receipt_hash(&receipt_hash)
        .ok_or_else(|| {
            GatewayError::InvalidRequest(
                "receipt desconocido: no está retenido en este gateway".into(),
            )
        })?;
    let now = unix_now();
    let trace = crate::correctness::trace_from_commit(
        &req,
        receipt_hash,
        &receipt.model,
        receipt.ts_secs,
        st.config.node_id,
        now,
    )
    .map_err(|e| GatewayError::InvalidRequest(format!("traza rechazada: {e}")))?;
    let trace_id = trace.trace_id;
    let canonical = trace.to_record();
    let (idempotent, sample_indices) = {
        let mut traces = guard
            .correctness_traces
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(existing) = traces.get(&trace_id) {
            let indices = existing
                .sample_indices()
                .map_err(|e| GatewayError::Storage(format!("AUCT1 incoherente: {e}")))?;
            (true, indices)
        } else {
            if traces.len() >= crate::correctness::MAX_CORRECTNESS_TRACES
                || st.quota.audit_trace_count() >= crate::correctness::MAX_CORRECTNESS_TRACES
            {
                return Err(GatewayError::Overloaded);
            }
            let indices = trace
                .sample_indices()
                .map_err(|e| GatewayError::InvalidRequest(format!("traza rechazada: {e}")))?;
            traces.insert(trace_id, trace.clone());
            (false, indices)
        }
    };
    if !idempotent {
        let quota_bg = Arc::clone(&st.quota);
        let write_res =
            tokio::task::spawn_blocking(move || quota_bg.record_audit_trace(&canonical))
                .await
                .map_err(|e| GatewayError::Storage(format!("worker de AUCT1 abortó: {e}")))?;
        if let Err(err) = write_res {
            guard
                .correctness_traces
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(&trace_id);
            return Err(err);
        }
    }
    Ok(Json(json!({
        "accepted": true,
        "spec": "AUCT1",
        "idempotent": idempotent,
        "trace_id_hex": crate::receipts::encode_hex(&trace_id),
        "receipt_hash_hex": crate::receipts::encode_hex(&receipt_hash),
        "accused_node_id": trace.accused_node_id,
        "model_id": trace.model_id,
        "chunk_tokens": trace.chunk_tokens,
        "transcript_tokens": trace.commitment.transcript_tokens,
        "chunk_count": trace.commitment.chunk_count,
        "calls": trace.calls,
        "top_k": trace.top_k,
        "sample_size": trace.sample_size(),
        "sample_indices": sample_indices,
        "threshold": threshold,
        "strict_majority": true,
        "receipt_ts_secs": trace.receipt_ts_secs,
        "created_ts_secs": trace.created_ts_secs,
        "persisted_kind": moev_core::storage::KIND_AUDIT_TRACE,
    })))
}

/// `GET /v1/audit/correctness/sample/{trace_id}` — muestra determinista de un
/// verificador: `calls` chunks con apertura RFC 6962 y `TOPLOC` (`iter-79`).
async fn get_correctness_sample(
    State(st): State<Arc<AppState>>,
    Extension(guard): Extension<Arc<AuditReplayGuard>>,
    Path(trace_id_hex): Path<String>,
) -> Result<Json<Value>, GatewayError> {
    let Some(trace_id) = crate::receipts::decode_hex::<32>(&trace_id_hex) else {
        return Err(GatewayError::NotFound(format!(
            "traza de correctness {trace_id_hex}"
        )));
    };
    let trace = guard
        .correctness_traces
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&trace_id)
        .cloned()
        .ok_or_else(|| GatewayError::NotFound(format!("traza de correctness {trace_id_hex}")))?;
    let indices = trace
        .sample_indices()
        .map_err(|e| GatewayError::Storage(format!("AUCT1 incoherente: {e}")))?;
    let openings = trace
        .sample_openings()
        .map_err(|e| GatewayError::Storage(format!("AUCT1 incoherente: {e}")))?;
    let sample: Vec<Value> = openings
        .iter()
        .map(crate::correctness::opening_to_json)
        .collect();
    let cert_raw = guard
        .correctness_certificates_by_trace
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&trace_id)
        .cloned();
    let cert_id_hex = cert_raw.as_deref().and_then(|raw| {
        CorrectnessCertificate::decode_strict(raw)
            .ok()
            .map(|c| crate::receipts::encode_hex(&c.certificate_id()))
    });
    let tol = moev_core::toploc::TopLocTolerance::default();
    Ok(Json(json!({
        "spec": "AUCT1/sample",
        "trace_id_hex": crate::receipts::encode_hex(&trace_id),
        "receipt_hash_hex": crate::receipts::encode_hex(&trace.receipt_hash),
        "accused_node_id": trace.accused_node_id,
        "model_id": trace.model_id,
        "chunk_tokens": trace.chunk_tokens,
        "transcript_tokens": trace.commitment.transcript_tokens,
        "chunk_count": trace.commitment.chunk_count,
        "calls": trace.calls,
        "top_k": trace.top_k,
        "sample_size": trace.sample_size(),
        "trace_root_hex": crate::receipts::encode_hex(&trace.commitment.root),
        "sample_indices": indices,
        "sample": sample,
        "threshold": st.config.audit_certificate_threshold,
        "min_overlap_mille": tol.min_overlap_mille,
        "max_exp_delta": tol.max_exp_delta,
        "max_mantissa_delta": tol.max_mantissa_delta,
        "certified": cert_raw.is_some(),
        "certificate_id_hex": cert_id_hex,
        "created_ts_secs": trace.created_ts_secs,
        "receipt_ts_secs": trace.receipt_ts_secs,
    })))
}

/// `GET /v1/audit/correctness/work` — trazas `AUCT1` sin certificado dentro de
/// la ventana de fraude de 24 h (máx. 64) para el loop desatendido (`iter-79`).
async fn get_correctness_work(
    State(st): State<Arc<AppState>>,
    Extension(guard): Extension<Arc<AuditReplayGuard>>,
) -> Json<Value> {
    let now = unix_now();
    let jobs = {
        let traces = guard
            .correctness_traces
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let certs = guard
            .correctness_certificates_by_trace
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut pending: Vec<&CorrectnessTrace> = traces
            .values()
            .filter(|t| !certs.contains_key(&t.trace_id))
            .filter(|t| moev_core::audit::FraudWindow::can_challenge(t.receipt_ts_secs, now))
            .collect();
        pending.sort_by_key(|t| (t.created_ts_secs, t.trace_id));
        let mut jobs = Vec::new();
        for trace in pending {
            if jobs.len() >= MAX_WORK_JOBS {
                break;
            }
            let Ok(indices) = trace.sample_indices() else {
                continue;
            };
            jobs.push(json!({
                "trace_id_hex": crate::receipts::encode_hex(&trace.trace_id),
                "receipt_hash_hex": crate::receipts::encode_hex(&trace.receipt_hash),
                "accused_node_id": trace.accused_node_id,
                "model_id": trace.model_id,
                "chunk_tokens": trace.chunk_tokens,
                "transcript_tokens": trace.commitment.transcript_tokens,
                "chunk_count": trace.commitment.chunk_count,
                "calls": trace.calls,
                "top_k": trace.top_k,
                "sample_size": trace.sample_size(),
                "sample_indices": indices,
                "created_ts_secs": trace.created_ts_secs,
                "receipt_ts_secs": trace.receipt_ts_secs,
            }));
        }
        jobs
    };
    Json(json!({
        "node_id": st.config.node_id,
        "count": jobs.len(),
        "max_jobs": MAX_WORK_JOBS,
        "threshold": st.config.audit_certificate_threshold,
        "correctness_reward_per_mille": moev_core::credit::CORRECTNESS_REWARD_MILLE,
        "sample_policy": "select_chunks(root, receipt_hash, calls, chunk_count)",
        "jobs": jobs,
    }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CorrectnessVerdictReq {
    trace_id_hex: String,
    auditor_node_id: u64,
    kind: u8,
    overlap_mille: u16,
    chunks_checked: u16,
    ts_secs: u64,
    pubkey_hex: String,
    sig_hex: String,
}

/// `POST /v1/audit/correctness/verdict` — verifica un veredicto `AUCV1`
/// (`kind = 11`) de un verificador registrado, lo deduplica por
/// `(trace_id, auditor_node_id)`, lo persiste y, al alcanzar el umbral
/// (mayoría estricta), agrega `AUCC1` (`kind = 10`) y liquida `AUPC1`
/// (`kind = 13`, `iter-79`).
#[allow(clippy::too_many_lines)]
async fn post_correctness_verdict(
    State(st): State<Arc<AppState>>,
    Extension(guard): Extension<Arc<AuditReplayGuard>>,
    OpenAiJson(req): OpenAiJson<CorrectnessVerdictReq>,
) -> Result<Json<Value>, GatewayError> {
    let keys = configured_auditor_keys(&st.config)?;
    if keys.is_empty() {
        return Err(GatewayError::InvalidRequest(
            "sin audit_auditor_pubkeys configuradas: el nodo no puede agregar veredictos de correctness"
                .into(),
        ));
    }
    let trace_id = crate::receipts::decode_hex::<32>(&req.trace_id_hex)
        .ok_or_else(|| GatewayError::InvalidRequest("trace_id_hex inválido".into()))?;
    let pk_bytes = crate::receipts::decode_hex::<32>(&req.pubkey_hex)
        .ok_or_else(|| GatewayError::InvalidRequest("pubkey_hex inválido".into()))?;
    let sig = crate::receipts::decode_hex::<64>(&req.sig_hex)
        .ok_or_else(|| GatewayError::InvalidRequest("sig_hex inválido".into()))?;
    let Some(vk) = keys.get(&req.auditor_node_id) else {
        return Err(GatewayError::InvalidRequest(
            "auditor_node_id no registrado en audit_auditor_pubkeys".into(),
        ));
    };
    if vk.to_bytes() != pk_bytes {
        return Err(GatewayError::InvalidRequest(
            "pubkey_hex no coincide con la registrada para auditor_node_id".into(),
        ));
    }
    let Some(kind) = CorrectnessVerdictKind::from_u8(req.kind) else {
        return Err(GatewayError::InvalidRequest(
            "kind de correctness inválido (0=Valid, 1=Mismatch)".into(),
        ));
    };
    let trace = guard
        .correctness_traces
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&trace_id)
        .cloned()
        .ok_or_else(|| {
            GatewayError::NotFound(format!("traza de correctness {}", req.trace_id_hex))
        })?;
    if guard
        .correctness_certificates_by_trace
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .contains_key(&trace_id)
    {
        return Err(GatewayError::InvalidRequest(
            "la traza ya tiene certificado AUCC1".into(),
        ));
    }
    let now = unix_now();
    if req.ts_secs > now.saturating_add(MAX_CHALLENGE_FUTURE_SKEW_SECS)
        || !moev_core::audit::FraudWindow::can_challenge(trace.receipt_ts_secs, req.ts_secs)
    {
        return Err(GatewayError::InvalidRequest(
            "ventana de fraude o marca de tiempo del veredicto inválida".into(),
        ));
    }
    if req.chunks_checked != trace.sample_size() {
        return Err(GatewayError::InvalidRequest(format!(
            "chunks_checked {} != sample_size {}",
            req.chunks_checked,
            trace.sample_size()
        )));
    }
    let tol = moev_core::toploc::TopLocTolerance::default();
    if kind == CorrectnessVerdictKind::Valid && u32::from(req.overlap_mille) < tol.min_overlap_mille
    {
        return Err(GatewayError::InvalidRequest(format!(
            "veredicto Valid con overlap_mille {} < {}",
            req.overlap_mille, tol.min_overlap_mille
        )));
    }
    let verdict = CorrectnessVerdict {
        trace_id,
        receipt_hash: trace.receipt_hash,
        accused_node_id: trace.accused_node_id,
        auditor_node_id: req.auditor_node_id,
        kind,
        overlap_mille: req.overlap_mille,
        chunks_checked: req.chunks_checked,
        ts_secs: req.ts_secs,
        sig,
    };
    verdict.verify(vk).map_err(|e| {
        GatewayError::InvalidRequest(format!("veredicto de correctness rechazado: {e}"))
    })?;
    let duplicate = {
        let mut seen = guard
            .seen_correctness_verdicts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if seen.contains(&(trace_id, req.auditor_node_id)) {
            true
        } else {
            if seen.len() >= MAX_AUDIT_EVENTS
                || st.quota.audit_correctness_verdict_count() >= MAX_AUDIT_EVENTS
            {
                return Err(GatewayError::Overloaded);
            }
            seen.insert((trace_id, req.auditor_node_id));
            false
        }
    };
    if duplicate {
        return Err(GatewayError::InvalidRequest(
            "veredicto de correctness duplicado para esta traza y verificador".into(),
        ));
    }
    let canonical = verdict.encode_record();
    let quota_bg = Arc::clone(&st.quota);
    let write_res =
        tokio::task::spawn_blocking(move || quota_bg.record_audit_correctness_verdict(&canonical))
            .await
            .map_err(|e| GatewayError::Storage(format!("worker de AUCV1 abortó: {e}")))?;
    if let Err(err) = write_res {
        guard
            .seen_correctness_verdicts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&(trace_id, req.auditor_node_id));
        return Err(err);
    }
    if kind == CorrectnessVerdictKind::Valid {
        let mut valid = guard
            .valid_correctness_verdicts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        valid
            .entry(trace_id)
            .or_default()
            .entry(req.auditor_node_id)
            .or_insert_with(|| verdict.clone());
    }
    let valid_count = guard
        .valid_correctness_verdicts
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&trace_id)
        .map_or(0, std::collections::BTreeMap::len);
    let threshold = st.config.audit_certificate_threshold;
    let mut cert_payload: Option<(
        CorrectnessCertificate,
        u64,
        Option<moev_core::credit::AuditSettlement>,
    )> = None;
    if kind == CorrectnessVerdictKind::Valid
        && correctness_majority_ok(&st.config)
        && valid_count >= threshold.max(moev_core::audit::AUDIT_CERT_MIN_AUDITORS)
    {
        let chosen: Vec<CorrectnessVerdict> = guard
            .valid_correctness_verdicts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&trace_id)
            .map_or_else(Vec::new, |m| m.values().cloned().collect());
        let cert = CorrectnessCertificate {
            receipt_hash: trace.receipt_hash,
            trace_root: trace.commitment.root,
            transcript_tokens: trace.commitment.transcript_tokens,
            chunk_tokens: trace.chunk_tokens,
            chunk_count: trace.commitment.chunk_count,
            calls: trace.calls,
            top_k: trace.top_k,
            model_id: trace.model_id.clone(),
            accused_node_id: trace.accused_node_id,
            created_ts_secs: now,
            verdicts: chosen,
        };
        if cert.verify(&keys, threshold).is_ok() {
            if let Some((cu, settlement)) =
                persist_correctness_certificate_if_new(&st, &guard, &cert).await?
            {
                cert_payload = Some((cert, cu, settlement));
            }
        }
    }
    let (cert_id_hex, paid_total, paid_per, capped, settlement_applied, cu_auditado) =
        match &cert_payload {
            Some((cert, cu, Some(s))) => (
                Some(crate::receipts::encode_hex(&cert.certificate_id())),
                s.payout.total_milli,
                s.payout.per_auditor_milli,
                s.payout.capped,
                s.applied,
                *cu,
            ),
            Some((cert, cu, None)) => (
                Some(crate::receipts::encode_hex(&cert.certificate_id())),
                0,
                0,
                false,
                false,
                *cu,
            ),
            None => (None, 0, 0, false, false, 0),
        };
    Ok(Json(json!({
        "accepted": true,
        "trace_id_hex": crate::receipts::encode_hex(&trace_id),
        "auditor_node_id": req.auditor_node_id,
        "kind": req.kind,
        "chunks_checked": req.chunks_checked,
        "overlap_mille": req.overlap_mille,
        "persisted_kind": moev_core::storage::KIND_AUDIT_CORRECTNESS_VERDICT,
        "valid_verdicts": valid_count,
        "threshold": threshold,
        "correctness_certificate_persisted": cert_payload.is_some(),
        "correctness_certificate_id_hex": cert_id_hex,
        "correctness_certificate_kind":
            moev_core::storage::KIND_AUDIT_CORRECTNESS_CERTIFICATE,
        "cu_auditado_milli": cu_auditado,
        "correctness_paid_total_milli": paid_total,
        "correctness_paid_per_verifier_milli": paid_per,
        "correctness_pool_capped": capped,
        "correctness_settlement_applied": settlement_applied,
        "correctness_payout_kind": moev_core::storage::KIND_AUDIT_CORRECTNESS_PAYOUT,
    })))
}

/// `GET /v1/audit/correctness/certificate/{trace_id}` — devuelve el `AUCC1`
/// canónico persistido con `ETag` fuerte y caché inmutable; ejecuta recovery
/// on-read de `AUPC1` si faltaba el pago (`iter-79`).
async fn get_correctness_certificate(
    State(st): State<Arc<AppState>>,
    Extension(guard): Extension<Arc<AuditReplayGuard>>,
    Path(trace_id_hex): Path<String>,
) -> Result<Response, GatewayError> {
    let Some(trace_id) = crate::receipts::decode_hex::<32>(&trace_id_hex) else {
        return Err(GatewayError::NotFound(format!(
            "certificado de correctness para {trace_id_hex}"
        )));
    };
    let Some(raw) = guard
        .correctness_certificates_by_trace
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&trace_id)
        .cloned()
    else {
        return Err(GatewayError::NotFound(format!(
            "certificado de correctness para {trace_id_hex}"
        )));
    };
    let cert = CorrectnessCertificate::decode_strict(&raw)
        .map_err(|e| GatewayError::Storage(format!("AUCC1 persistido ilegible: {e}")))?;
    if let Err(err) = recover_correctness_payout(&st, &guard, &cert).await {
        eprintln!("AVISO recuperación AUPC1 en GET de certificado de correctness: {err}");
    }
    let cert_id_hex = crate::receipts::encode_hex(&cert.certificate_id());
    let verdicts: Vec<Value> = cert
        .verdicts
        .iter()
        .map(|v| {
            json!({
                "auditor_node_id": v.auditor_node_id,
                "kind": v.kind as u8,
                "overlap_mille": v.overlap_mille,
                "chunks_checked": v.chunks_checked,
                "ts_secs": v.ts_secs,
                "sig_hex": crate::receipts::encode_hex(&v.sig),
            })
        })
        .collect();
    let body = json!({
        "spec": "AUCC1",
        "trace_id_hex": crate::receipts::encode_hex(&trace_id),
        "receipt_hash_hex": crate::receipts::encode_hex(&cert.receipt_hash),
        "trace_root_hex": crate::receipts::encode_hex(&cert.trace_root),
        "certificate_id_hex": cert_id_hex,
        "model_id": cert.model_id,
        "accused_node_id": cert.accused_node_id,
        "transcript_tokens": cert.transcript_tokens,
        "chunk_tokens": cert.chunk_tokens,
        "chunk_count": cert.chunk_count,
        "calls": cert.calls,
        "top_k": cert.top_k,
        "sample_size": cert.sample_size(),
        "created_ts_secs": cert.created_ts_secs,
        "auditors": cert.verdicts.len(),
        "threshold": st.config.audit_certificate_threshold,
        "verdicts": verdicts,
        "certificate_hex": crate::receipts::encode_hex(&raw),
        "persisted_kind": moev_core::storage::KIND_AUDIT_CORRECTNESS_CERTIFICATE,
    });
    let mut resp = Json(body).into_response();
    let headers = resp.headers_mut();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=31536000, immutable"),
    );
    if let Ok(etag) = HeaderValue::from_str(&format!("\"{cert_id_hex}\"")) {
        headers.insert(header::ETAG, etag);
    }
    Ok(resp)
}

/// Evalúa muestreo determinista `S-15` para un receipt recién emitido.
fn receipt_audit_decision(receipt: &crate::receipts::SignedReceipt) -> (bool, u32) {
    let beacon = *blake3::hash(&receipt.canonical_bytes()).as_bytes();
    // iter-85 (`MUT-E1`): el riesgo de valor (`high_value_mille`) se deriva del
    // `cu_used_milli` del propio recibo, de forma estable y auditable. Los
    // demás factores de S-15 (nodo nuevo, reputación, anomalía, crisis) exigen
    // estado persistido por trabajador y no se simulan aquí.
    let risk = moev_core::audit::risk_factors_for_value(receipt.cu_used_milli);
    moev_core::audit::SamplingPolicy::default().should_audit(
        &beacon,
        receipt.receipt_id.as_bytes(),
        &risk,
    )
}

/// `GET /metrics` — OpenMetrics `0.0.4` / Prometheus (`MatchedPath` sin alta
/// cardinalidad, protegido por `auth_mw`).
async fn get_metrics(State(st): State<Arc<AppState>>) -> Response {
    let body = st
        .metrics
        .render_openmetrics(st.receipts.tree_size(), st.receipts.is_log_capped());
    (
        StatusCode::OK,
        [(
            axum::http::header::CONTENT_TYPE,
            "application/openmetrics-text; version=1.0.0; charset=utf-8",
        )],
        body,
    )
        .into_response()
}

/// `GET /v1/models` — auth + rate limit (vía `auth_mw`).
async fn models(State(st): State<Arc<AppState>>) -> Json<Value> {
    let data: Vec<Value> = if st.config.node_role.can_infer() {
        st.config
            .models
            .iter()
            .map(|m| json!({"id": m, "object": "model", "owned_by": "moev"}))
            .collect()
    } else {
        Vec::new()
    };
    Json(json!({"object": "list", "data": data}))
}

/// Validación de entrada (iter-49): límites explícitos para no pasar
/// valores absurdos al backend ni gastar cuota con peticiones inválidas.
fn validar_peticion(req: &ChatRequest, cap: u32) -> Result<(), GatewayError> {
    if cap == 0 {
        return Err(GatewayError::Config("max_tokens_cap debe ser > 0".into()));
    }
    if req.messages.is_empty() {
        return Err(GatewayError::InvalidRequest(
            "messages no puede estar vacío".into(),
        ));
    }
    let mut total = 0usize;
    for m in &req.messages {
        if m.role.trim().is_empty() {
            return Err(GatewayError::InvalidRequest("rol de mensaje vacío".into()));
        }
        total = total.saturating_add(m.content.len());
    }
    if total > 1_048_576 {
        return Err(GatewayError::InvalidRequest(
            "contenido de messages excede 1 MiB".into(),
        ));
    }
    if req.max_tokens == Some(0) {
        return Err(GatewayError::InvalidRequest(
            "max_tokens debe ser >= 1".into(),
        ));
    }
    if let Some(t) = req.temperature {
        if !t.is_finite() || !(0.0..=2.0).contains(&t) {
            return Err(GatewayError::InvalidRequest(
                "temperature fuera de rango [0, 2]".into(),
            ));
        }
    }
    if let Some(stop) = &req.stop {
        if stop.len() > 4 {
            return Err(GatewayError::InvalidRequest(
                "stop admite como máximo 4 secuencias".into(),
            ));
        }
        if stop.iter().any(|s| s.is_empty() || s.len() > 256) {
            return Err(GatewayError::InvalidRequest(
                "cada secuencia de stop debe medir 1..=256 bytes".into(),
            ));
        }
    }
    Ok(())
}

/// Valida la cabecera opcional `X-Privacy-Tier` (`ADR-025`, fail-closed sin TEE).
fn parse_privacy_tier_header(
    headers: &HeaderMap,
    tee_attested: bool,
) -> Result<moev_core::privacy::PrivacyTier, GatewayError> {
    let tier = match headers.get("x-privacy-tier") {
        None => moev_core::privacy::PrivacyTier::default(),
        Some(hv) => {
            let s = hv.to_str().map_err(|_| {
                GatewayError::InvalidRequest("X-Privacy-Tier no es ASCII válido".into())
            })?;
            moev_core::privacy::PrivacyTier::parse(s).ok_or_else(|| {
                GatewayError::InvalidRequest(
                    "X-Privacy-Tier inválido (valores: tier-a|tier-b|tier-c)".into(),
                )
            })?
        }
    };
    moev_core::privacy::admit_session_tier(tier, tee_attested)
        .map_err(|e| GatewayError::InvalidRequest(e.to_string()))?;
    Ok(tier)
}

/// Valida la cabecera opcional `X-Hardware-Class` (`ADR-024 §5`).
fn parse_hardware_class_header(
    headers: &HeaderMap,
) -> Result<Option<moev_core::credit::HardwareClass>, GatewayError> {
    let Some(hv) = headers.get("x-hardware-class") else {
        return Ok(None);
    };
    let s = hv
        .to_str()
        .map_err(|_| GatewayError::InvalidRequest("X-Hardware-Class no es ASCII válido".into()))?;
    let cls = moev_core::credit::HardwareClass::parse(s.trim()).ok_or_else(|| {
        GatewayError::InvalidRequest(
            "X-Hardware-Class inválido (valores: coordinator|worker-8gb|worker-8gb-vram4|worker-16gb-vram8|gpu-t4)".into(),
        )
    })?;
    Ok(Some(cls))
}

/// Extrae y valida la cabecera opcional `X-Cluster-Id` (`iter-56c`): solo
/// caracteres seguros `[A-Za-z0-9._:-]` y longitud `1..=128`.
fn parse_cluster_id_header(headers: &HeaderMap) -> Result<Option<String>, GatewayError> {
    let Some(hv) = headers.get("x-cluster-id") else {
        return Ok(None);
    };
    let s = hv
        .to_str()
        .map_err(|_| GatewayError::InvalidRequest("X-Cluster-Id no es ASCII válido".into()))?
        .trim();
    let ok = (1..=128).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'));
    if !ok {
        return Err(GatewayError::InvalidRequest(
            "X-Cluster-Id inválido (esperado [A-Za-z0-9._:-], 1..=128)".into(),
        ));
    }
    Ok(Some(s.to_owned()))
}

/// Construye y persiste un registro `SessionLog kind = 3` (`CLCR1`) cuando
/// la petición declara `X-Cluster-Id` o el gateway está en modo clúster.
fn record_cluster_settlement(
    quota: &Arc<dyn QuotaReader>,
    cfg: &GatewayConfig,
    cluster_id_str: &str,
    session_id_seed: &str,
    gross_milli: u64,
    ts_secs: u64,
) {
    let cid_hash =
        *blake3::hash(format!("MOEV-CLUSTER-HDR-1:{cluster_id_str}").as_bytes()).as_bytes();
    let sid_bytes = blake3::hash(session_id_seed.as_bytes());
    let session_id = u128::from_le_bytes(sid_bytes.as_bytes()[..16].try_into().expect("16 B"));
    let n_nodes = cfg.cluster_active_nodes.max(1);
    let members: Vec<moev_core::credit::ClusterMember> = if n_nodes == 1 {
        vec![moev_core::credit::ClusterMember {
            node_id: 0,
            hw: moev_core::credit::NodeHardware::new(cfg.hardware_class, false),
            rol: moev_core::credit::Rol::Decode,
        }]
    } else {
        let mut list = Vec::with_capacity(n_nodes);
        list.push(moev_core::credit::ClusterMember {
            node_id: 0,
            hw: moev_core::credit::NodeHardware::new(
                moev_core::credit::HardwareClass::Coordinator,
                false,
            ),
            rol: moev_core::credit::Rol::Coordinator,
        });
        let worker_hw = moev_core::credit::NodeHardware::new(cfg.hardware_class, false);
        for idx in 1..n_nodes {
            list.push(moev_core::credit::ClusterMember {
                node_id: u64::try_from(idx).unwrap_or(u64::MAX),
                hw: worker_hw,
                rol: moev_core::credit::Rol::Decode,
            });
        }
        list
    };
    let n_workers = n_nodes.saturating_sub(1);
    let bonus = moev_core::credit::scaled_coord_bonus_mille(n_workers);
    let Ok(alloc) = moev_core::credit::distribuir_cluster_cu(gross_milli, &members, bonus) else {
        return;
    };
    let participants = members
        .iter()
        .zip(alloc.shares.iter())
        .map(|(m, (_, share))| (m.node_id, m.hw, m.rol, *share))
        .collect();
    let rec = moev_core::cluster::ClusterCreditRecord {
        session_id,
        cluster_id: cid_hash,
        coordinator_id: 0,
        gross_milli: alloc.gross_milli,
        fee_milli: alloc.fee_milli,
        net_pool_milli: alloc.net_pool_milli,
        dust_milli: alloc.dust_milli,
        coord_bonus_milli: alloc.coord_bonus_milli,
        ts_secs,
        // Honestidad: shards remotos Ed25519 sobre ggml-rpc aún no llegan al gateway.
        shards_merkle_root: [0_u8; 32],
        participants,
    };
    let encoded = rec.encode();
    if let Err(e) = quota.record_cluster_credit(&encoded) {
        eprintln!("AVISO cluster_credit kind=3 no persistido: {e}");
    }
}

async fn persist_receipt_and_cluster(
    st: &AppState,
    receipt: &crate::receipts::SignedReceipt,
    leaf_index: u64,
    leaf_hash: [u8; 32],
    sth: &moev_core::transparency::SignedTreeHead,
    cluster_id: Option<&str>,
    real: u64,
) -> Result<(), GatewayError> {
    let bytes = serde_json::to_vec(receipt)
        .map_err(|e| GatewayError::Storage(format!("serializar receipt: {e}")))?;
    let quota_rec = Arc::clone(&st.quota);
    let persist_ct = st.receipts.is_log_persisted();
    let sth_owned = sth.clone();
    tokio::task::spawn_blocking(move || {
        quota_rec.record_receipt_json(&bytes)?;
        if persist_ct {
            quota_rec.record_transparency_entry(leaf_index, &leaf_hash, &sth_owned)?;
        }
        Ok::<(), GatewayError>(())
    })
    .await
    .map_err(|e| GatewayError::Storage(format!("worker de persistencia abortó: {e}")))??;
    if let Some(cid) = cluster_id {
        let quota_cc = Arc::clone(&st.quota);
        let cfg_cc = Arc::clone(&st.config);
        let cid_bg = cid.to_owned();
        let rid_bg = receipt.receipt_id.clone();
        let ts_cc = receipt.ts_secs;
        let _ = tokio::task::spawn_blocking(move || {
            record_cluster_settlement(&quota_cc, &cfg_cc, &cid_bg, &rid_bg, real, ts_cc);
        })
        .await;
    }
    Ok(())
}

struct ChatHeaders {
    cluster_id: Option<String>,
    privacy_tier: moev_core::privacy::PrivacyTier,
    requested_hw: Option<moev_core::credit::HardwareClass>,
}

fn parse_chat_headers(
    headers: &HeaderMap,
    cfg: &GatewayConfig,
) -> Result<ChatHeaders, GatewayError> {
    Ok(ChatHeaders {
        cluster_id: parse_cluster_id_header(headers)?.or_else(|| cfg.cluster_id.clone()),
        // Honestidad estructural (iter-65): pasar `false` hasta integrar un
        // verificador real de quotes TEE de hardware (TOML no puede forjarlo).
        privacy_tier: parse_privacy_tier_header(headers, false)?,
        requested_hw: parse_hardware_class_header(headers)?,
    })
}

struct CompletionUsage {
    prompt_tokens: u64,
    completion_tokens: u64,
    cu_used_milli: u64,
    saldo_milli: i64,
}

fn build_chat_completion_json(
    model: &str,
    receipt: &crate::receipts::SignedReceipt,
    hdrs: &ChatHeaders,
    text: &str,
    usage: &CompletionUsage,
) -> Value {
    let (audit_sampled, audit_prob_mille) = receipt_audit_decision(receipt);
    let mut resp = json!({
        "id": format!("chatcmpl-{}", receipt.receipt_id),
        "object": "chat.completion",
        "created": unix_now(),
        "model": model,
        "receipt_id": receipt.receipt_id,
        "receipt": receipt,
        "audit_sampled": audit_sampled,
        "audit_prob_mille": audit_prob_mille,
        "privacy_tier": hdrs.privacy_tier.as_str(),
        "privacy_disclosure": hdrs.privacy_tier.honest_disclosure(),
        "requested_hardware_class": hdrs.requested_hw.map(moev_core::credit::HardwareClass::as_str),
        "choices": [{"index": 0, "message": {"role": "assistant", "content": text}, "finish_reason": "stop"}],
        "usage": {
            "prompt_tokens": usage.prompt_tokens,
            "completion_tokens": usage.completion_tokens,
            "total_tokens": usage.prompt_tokens.saturating_add(usage.completion_tokens),
            "cu_used_milli": usage.cu_used_milli,
            "saldo_milli": usage.saldo_milli,
        },
    });
    if let Some(cid) = &hdrs.cluster_id {
        resp["cluster_id"] = json!(cid);
    }
    resp
}

async fn chat_completions(
    State(st): State<Arc<AppState>>,
    Extension(kid): Extension<KeyId>,
    headers: HeaderMap,
    OpenAiJson(req): OpenAiJson<ChatRequest>,
) -> Result<Response, GatewayError> {
    if !st.config.node_role.can_infer() {
        return Err(GatewayError::RoleForbidden);
    }
    let hdrs = parse_chat_headers(&headers, &st.config)?;
    let cap = st.config.max_tokens_cap;
    validar_peticion(&req, cap)?;
    let class = ModelClass::from_name(&req.model)
        .filter(|_| st.config.models.contains(&req.model))
        .ok_or_else(|| GatewayError::ModelNotFound(req.model.clone()))?;
    let slot_guard = st
        .receipts
        .reserve_slot()
        .map_err(|_| GatewayError::Overloaded)?;
    let n_solicitado = req.max_tokens.unwrap_or(256).min(cap);
    let estimado = billable_milli(u64::from(n_solicitado), class);
    // iter-54b / iter-65: adquirir el permiso de concurrencia ANTES de
    // reservar cuota en TODAS las rutas de inferencia (streaming, no-stream y
    // `/message`) para que un 503 Overloaded nunca fugue un hold de cuota.
    // iter-59b (FE-15): semáforo por instancia `AppState`.
    let permit = Arc::clone(&st.stream_sem)
        .try_acquire_owned()
        .map_err(|_| GatewayError::Overloaded)?;
    if req.stream == Some(true) {
        st.quota.reserve(estimado)?;
        let hold_guard = HoldGuard {
            quota: Arc::clone(&st.quota),
            held_milli: estimado,
            active: true,
        };
        return chat_stream_sse(
            st, req, class, cap, estimado, permit, hold_guard, slot_guard, hdrs,
        )
        .await;
    }
    // Guard pre-petición ATÓMICO + HoldGuard RAII inmediato (`iter-54b`).
    st.quota.reserve(estimado)?;
    let _permit = permit;
    let hold_guard = HoldGuard {
        quota: Arc::clone(&st.quota),
        held_milli: estimado,
        active: true,
    };
    let backend = Arc::clone(&st.backend);
    let req_bg = req.clone();
    let out = tokio::task::spawn_blocking(move || backend.complete(&req_bg, cap))
        .await
        .map_err(|e| GatewayError::Backend(format!("worker de inferencia abortó: {e}")))??;
    // Cargo con los tokens REALES del backend (mínimo 1 mCU si generó >= 1).
    // iter-55a/59b: mover `hold_guard` dentro de `spawn_blocking` y desarmarlo
    // tras `settle` (si `append` paniquea antes de restar `holds`, Drop libera;
    // si devuelve `Ok`/`Err`, `settle` ya liberó el hold).
    let real = billable_milli(out.tokens_generated, class);
    let quota_bg = Arc::clone(&st.quota);
    let tokens_gen = out.tokens_generated;
    let after = tokio::task::spawn_blocking(move || {
        let mut guard = hold_guard;
        let res = quota_bg.settle(estimado, tokens_gen, real);
        guard.disarm();
        res
    })
    .await
    .map_err(|e| GatewayError::Storage(format!("worker de cuota abortó: {e}")))??;
    let prompt_tokens: u64 = out.prompt_tokens.unwrap_or_else(|| {
        req.messages
            .iter()
            .map(|m| crate::backend::estimacion_tokens(&m.content))
            .sum()
    });
    let prompt_joined = join_prompt_messages(&req.messages);
    let (receipt, leaf_index, leaf_hash, sth) = st
        .receipts
        .try_issue_with_slot_bundle(
            slot_guard,
            &req.model,
            &prompt_joined,
            std::slice::from_ref(&out.text),
            out.tokens_generated,
            real,
            unix_now(),
        )
        .map_err(|_| GatewayError::Overloaded)?;
    st.metrics.record_receipt(out.tokens_generated);
    persist_receipt_and_cluster(
        &st,
        &receipt,
        leaf_index,
        leaf_hash,
        &sth,
        hdrs.cluster_id.as_deref(),
        real,
    )
    .await?;
    let _ = kid;
    let resp = build_chat_completion_json(
        &req.model,
        &receipt,
        &hdrs,
        &out.text,
        &CompletionUsage {
            prompt_tokens,
            completion_tokens: out.tokens_generated,
            cu_used_milli: real,
            saldo_milli: after.saldo_milli,
        },
    );
    Ok(Json(resp).into_response())
}

/// Streaming SSE (B13 + iter-46): el backend entrega [`StreamChunk`]; aquí
/// se construye el formato de cable OpenAI (`data: {chunk}\n\n` …
/// `data: [DONE]\n\n`). La cuota se carga de forma acumulada (`bytes/4` por
/// progreso visible, evitando sobrecobrar chunks de 1 byte) y al recibir
/// `StreamChunk::Usage { tokens_generated }` se liquida la diferencia exacta
/// `real - ya_cargado` (cerrando el hueco de infra-facturación de Harmony
/// streaming cuando hay razonamiento oculto). Un hilo dedicado bombea el
/// iterador síncrono del backend al canal asíncrono; si el cliente desconecta,
/// el hilo termina al fallar `blocking_send`.
struct StreamFooter {
    id: String,
    model: String,
    prompt_joined: String,
    class: ModelClass,
    include_usage: bool,
    quota: Arc<dyn QuotaReader>,
    config: Arc<GatewayConfig>,
    hdrs: ChatHeaders,
    receipts: Arc<ReceiptSigner>,
    metrics: Arc<crate::metrics::GatewayMetrics>,
}

impl StreamFooter {
    fn emit(
        &self,
        slot_guard: crate::receipts::TransparencySlotGuard,
        tx: &tokio::sync::mpsc::Sender<Result<Event, GatewayError>>,
        emitted_chunks: &[String],
        billed_tokens: u64,
        prompt_tokens: u64,
    ) {
        let billed_milli = billable_milli(billed_tokens, self.class);
        let Ok((receipt, leaf_index, leaf_hash, sth)) = self.receipts.try_issue_with_slot_bundle(
            slot_guard,
            &self.model,
            &self.prompt_joined,
            emitted_chunks,
            billed_tokens,
            billed_milli,
            unix_now(),
        ) else {
            let _ = tx.blocking_send(Err(GatewayError::Overloaded));
            return;
        };
        self.metrics.record_receipt(billed_tokens);
        if let Ok(bytes) = serde_json::to_vec(&receipt) {
            if let Err(e) = self.quota.record_receipt_json(&bytes) {
                let _ = tx.blocking_send(Err(e));
                return;
            }
        }
        if self.receipts.is_log_persisted() {
            if let Err(e) = self
                .quota
                .record_transparency_entry(leaf_index, &leaf_hash, &sth)
            {
                let _ = tx.blocking_send(Err(e));
                return;
            }
        }
        if let Some(cid) = &self.hdrs.cluster_id {
            record_cluster_settlement(
                &self.quota,
                &self.config,
                cid,
                &receipt.receipt_id,
                billed_milli,
                receipt.ts_secs,
            );
        }
        let (audit_sampled, audit_prob_mille) = receipt_audit_decision(&receipt);
        let mut fin = json!({
            "id": self.id,
            "object": "chat.completion.chunk",
            "created": unix_now(),
            "model": self.model,
            "receipt_id": receipt.receipt_id,
            "receipt": receipt,
            "audit_sampled": audit_sampled,
            "audit_prob_mille": audit_prob_mille,
            "privacy_tier": self.hdrs.privacy_tier.as_str(),
            "privacy_disclosure": self.hdrs.privacy_tier.honest_disclosure(),
            "requested_hardware_class":
                self.hdrs.requested_hw.map(moev_core::credit::HardwareClass::as_str),
            "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}],
        });
        if let Some(cid) = &self.hdrs.cluster_id {
            fin["cluster_id"] = json!(cid);
        }
        let s = serde_json::to_string(&fin).unwrap_or_default();
        let _ = tx.blocking_send(Ok(Event::default().data(s)));
        if self.include_usage {
            let saldo_milli = self.quota.snapshot().saldo_milli;
            let uev = json!({
                "id": self.id,
                "object": "chat.completion.chunk",
                "created": unix_now(),
                "model": self.model,
                "choices": [],
                "usage": {
                    "prompt_tokens": prompt_tokens,
                    "completion_tokens": billed_tokens,
                    "total_tokens": prompt_tokens.saturating_add(billed_tokens),
                    "cu_used_milli": billed_milli,
                    "saldo_milli": saldo_milli,
                },
            });
            let us = serde_json::to_string(&uev).unwrap_or_default();
            let _ = tx.blocking_send(Ok(Event::default().data(us)));
        }
        let _ = tx.blocking_send(Ok(Event::default().data("[DONE]")));
    }
}

/// Liquida el hold del stream UNA sola vez (bandera `settled`): el cliente
/// puede desconectarse o el backend fallar en cualquier punto y el hold no
/// debe quedar colgado ni cargarse dos veces.
fn liquidar_stream(
    quota: &Arc<dyn QuotaReader>,
    class: ModelClass,
    held_milli: u64,
    tokens: u64,
    settled: &mut bool,
    hold_guard: &mut HoldGuard,
) -> Result<(), GatewayError> {
    if *settled {
        return Ok(());
    }
    let milli = billable_milli(tokens, class);
    // Ambas implementaciones reales (`VolatileQuota`, `SessionLogQuota`)
    // liberan `held_milli` incluso si `append` falla en disco; desarmar tras
    // `settle` evita fuga ante pánico sin doble-liberación en `Err` (`FE-02`).
    let res = quota.settle(held_milli, tokens, milli);
    hold_guard.disarm();
    res?;
    *settled = true;
    Ok(())
}

/// iter-50: confiar en el conteo REAL positivo del backend (en iter-49
/// `a.max(est_tokens)` sobrecobró +37,5 % en OLMoE real: 44 vs 32 tok).
/// Solo se cae a la estimación 4 B/tok si falta `Usage` o reporta 0.
const fn billed_stream_tokens(actual: Option<u64>, est_tokens: u64) -> u64 {
    match actual {
        Some(a) if a > 0 => a,
        _ => est_tokens,
    }
}

fn pump_stream_events(
    deltas: Box<dyn Iterator<Item = Result<StreamChunk, GatewayError>> + Send>,
    tx: &tokio::sync::mpsc::Sender<Result<Event, GatewayError>>,
    footer: &StreamFooter,
    estimado: u64,
    est_prompt_tokens: u64,
    mut hold_guard: HoldGuard,
    slot_guard: crate::receipts::TransparencySlotGuard,
) {
    let mut visible_bytes = 0usize;
    let mut est_tokens = 0u64;
    let mut actual_usage_tokens: Option<u64> = None;
    let mut actual_prompt_tokens: Option<u64> = None;
    let mut emitted_chunks: Vec<String> = Vec::new();
    let mut settled = false;
    for chunk in deltas {
        match chunk {
            Ok(StreamChunk::Delta(text)) => {
                visible_bytes = visible_bytes.saturating_add(text.len());
                est_tokens = u64::try_from(visible_bytes.div_ceil(4)).unwrap_or(u64::MAX);
                emitted_chunks.push(text.clone());
                let ev = json!({
                    "id": footer.id,
                    "object": "chat.completion.chunk",
                    "created": unix_now(),
                    "model": footer.model,
                    "choices": [{"index": 0, "delta": {"content": text}, "finish_reason": null}],
                });
                let s = serde_json::to_string(&ev).unwrap_or_default();
                if tx.blocking_send(Ok(Event::default().data(s))).is_err() {
                    let billed = billed_stream_tokens(actual_usage_tokens, est_tokens);
                    let _ = liquidar_stream(
                        &footer.quota,
                        footer.class,
                        estimado,
                        billed,
                        &mut settled,
                        &mut hold_guard,
                    );
                    return;
                }
            }
            Ok(StreamChunk::Usage {
                tokens_generated,
                prompt_tokens,
            }) => {
                actual_usage_tokens = Some(tokens_generated);
                if prompt_tokens.is_some() {
                    actual_prompt_tokens = prompt_tokens;
                }
            }
            Err(e) => {
                let _ = liquidar_stream(
                    &footer.quota,
                    footer.class,
                    estimado,
                    billed_stream_tokens(actual_usage_tokens, est_tokens),
                    &mut settled,
                    &mut hold_guard,
                );
                let _ = tx.blocking_send(Err(e));
                return;
            }
        }
    }
    let billed_tokens = billed_stream_tokens(actual_usage_tokens, est_tokens);
    if let Err(e) = liquidar_stream(
        &footer.quota,
        footer.class,
        estimado,
        billed_tokens,
        &mut settled,
        &mut hold_guard,
    ) {
        let _ = tx.blocking_send(Err(e));
        return;
    }
    let prompt_tokens = actual_prompt_tokens.unwrap_or(est_prompt_tokens);
    footer.emit(
        slot_guard,
        tx,
        &emitted_chunks,
        billed_tokens,
        prompt_tokens,
    );
}

struct ActiveStreamGuard(Arc<crate::metrics::GatewayMetrics>);

impl ActiveStreamGuard {
    fn new(metrics: Arc<crate::metrics::GatewayMetrics>) -> Self {
        metrics.inc_active_streams();
        Self(metrics)
    }
}

impl Drop for ActiveStreamGuard {
    fn drop(&mut self) {
        self.0.dec_active_streams();
    }
}

#[allow(clippy::too_many_arguments)]
async fn chat_stream_sse(
    st: Arc<AppState>,
    req: ChatRequest,
    class: ModelClass,
    cap: u32,
    estimado: u64,
    permit: tokio::sync::OwnedSemaphorePermit,
    hold_guard: HoldGuard,
    slot_guard: crate::receipts::TransparencySlotGuard,
    hdrs: ChatHeaders,
) -> Result<Response, GatewayError> {
    let backend = Arc::clone(&st.backend);
    let req_bg = req.clone();
    // iter-54b: `st.backend.stream()` ejecuta `/apply-template` + espera de
    // prefill HTTP síncrono; moverlo a `spawn_blocking` evita congelar Tokio.
    let deltas = tokio::task::spawn_blocking(move || backend.stream(&req_bg, cap))
        .await
        .map_err(|e| GatewayError::Backend(format!("worker de stream abortó: {e}")))??;
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Event, GatewayError>>(64);
    let est_prompt_tokens: u64 = req
        .messages
        .iter()
        .map(|m| crate::backend::estimacion_tokens(&m.content))
        .sum();
    let footer = StreamFooter {
        // Sin embeber `kid` en el id visible de SSE (iter-65).
        id: format!("chatcmpl-moev-{}-{}", unix_now(), next_stream_seq()),
        model: req.model,
        prompt_joined: join_prompt_messages(&req.messages),
        class,
        include_usage: req.stream_options.as_ref().is_some_and(|o| o.include_usage),
        quota: Arc::clone(&st.quota),
        config: Arc::clone(&st.config),
        hdrs,
        receipts: Arc::clone(&st.receipts),
        metrics: Arc::clone(&st.metrics),
    };
    let active_guard = ActiveStreamGuard::new(Arc::clone(&st.metrics));
    std::thread::Builder::new()
        .name("moev-sse".into())
        .spawn(move || {
            let _permit = permit;
            let _active = active_guard;
            pump_stream_events(
                deltas,
                &tx,
                &footer,
                estimado,
                est_prompt_tokens,
                hold_guard,
                slot_guard,
            );
        })
        .map_err(|_| GatewayError::Overloaded)?;
    let stream = tokio_stream::wrappers::ReceiverStream::new(rx);
    Ok(Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response())
}

/// Petición propia `/message` (para harnesses que no hablan OpenAI).
#[derive(Debug, Deserialize)]
struct MessageRequest {
    model: String,
    prompt: String,
    /// Registrado para trazabilidad; el binding con receipts llega en F3.
    #[allow(dead_code)]
    session_id: Option<String>,
    max_tokens: Option<u32>,
}

#[allow(clippy::too_many_lines)]
async fn message(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    OpenAiJson(req): OpenAiJson<MessageRequest>,
) -> Result<Json<Value>, GatewayError> {
    if !st.config.node_role.can_infer() {
        return Err(GatewayError::RoleForbidden);
    }
    let hdrs = parse_chat_headers(&headers, &st.config)?;
    // Mismos límites de entrada que /v1/chat/completions (iter-51/59b): /message
    // exige prompt no vacío, tope 1 MiB y max_tokens >= 1.
    if req.prompt.trim().is_empty() {
        return Err(GatewayError::InvalidRequest(
            "prompt no puede estar vacío".into(),
        ));
    }
    if req.prompt.len() > 1_048_576 {
        return Err(GatewayError::InvalidRequest("prompt excede 1 MiB".into()));
    }
    if req.max_tokens == Some(0) {
        return Err(GatewayError::InvalidRequest(
            "max_tokens debe ser >= 1".into(),
        ));
    }
    let class = ModelClass::from_name(&req.model)
        .filter(|_| st.config.models.contains(&req.model))
        .ok_or_else(|| GatewayError::ModelNotFound(req.model.clone()))?;
    let cap = st.config.max_tokens_cap;
    let slot_guard = st
        .receipts
        .reserve_slot()
        .map_err(|_| GatewayError::Overloaded)?;
    let _permit = Arc::clone(&st.stream_sem)
        .try_acquire_owned()
        .map_err(|_| GatewayError::Overloaded)?;
    let n_solicitado = req.max_tokens.unwrap_or(256).min(cap);
    let estimado = billable_milli(u64::from(n_solicitado), class);
    st.quota.reserve(estimado)?;
    let hold_guard = HoldGuard {
        quota: Arc::clone(&st.quota),
        held_milli: estimado,
        active: true,
    };
    let creq = ChatRequest {
        model: req.model.clone(),
        messages: vec![ChatMessage {
            role: "user".into(),
            content: req.prompt.clone(),
        }],
        stream: Some(false),
        stream_options: None,
        max_tokens: req.max_tokens,
        temperature: None,
        stop: None,
        seed: None,
    };
    let backend = Arc::clone(&st.backend);
    let out = tokio::task::spawn_blocking(move || backend.complete(&creq, cap))
        .await
        .map_err(|e| GatewayError::Backend(format!("worker de inferencia abortó: {e}")))??;
    let real = billable_milli(out.tokens_generated, class);
    let quota_bg = Arc::clone(&st.quota);
    let tokens_gen = out.tokens_generated;
    let after = tokio::task::spawn_blocking(move || {
        let mut guard = hold_guard;
        let res = quota_bg.settle(estimado, tokens_gen, real);
        guard.disarm();
        res
    })
    .await
    .map_err(|e| GatewayError::Storage(format!("worker de cuota abortó: {e}")))??;
    let (receipt, leaf_index, leaf_hash, sth) = st
        .receipts
        .try_issue_with_slot_bundle(
            slot_guard,
            &req.model,
            &req.prompt,
            std::slice::from_ref(&out.text),
            out.tokens_generated,
            real,
            unix_now(),
        )
        .map_err(|_| GatewayError::Overloaded)?;
    st.metrics.record_receipt(out.tokens_generated);
    persist_receipt_and_cluster(
        &st,
        &receipt,
        leaf_index,
        leaf_hash,
        &sth,
        hdrs.cluster_id.as_deref(),
        real,
    )
    .await?;
    let (audit_sampled, audit_prob_mille) = receipt_audit_decision(&receipt);
    let mut resp = json!({
        "text": out.text,
        "receipt_id": receipt.receipt_id,
        "receipt": receipt,
        "audit_sampled": audit_sampled,
        "audit_prob_mille": audit_prob_mille,
        "privacy_tier": hdrs.privacy_tier.as_str(),
        "privacy_disclosure": hdrs.privacy_tier.honest_disclosure(),
        "requested_hardware_class": hdrs.requested_hw.map(moev_core::credit::HardwareClass::as_str),
        "cu_used_milli": real,
        "saldo_milli": after.saldo_milli,
        "model": req.model,
    });
    if let Some(cid) = hdrs.cluster_id {
        resp["cluster_id"] = json!(cid);
    }
    Ok(Json(resp))
}

fn join_prompt_messages(messages: &[ChatMessage]) -> String {
    let mut out = String::new();
    for m in messages {
        out.push_str(&m.role);
        out.push(':');
        out.push_str(&m.content);
        out.push('\n');
    }
    out
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::{AuthService, VolatileKeyStore};
    use crate::backend::DisabledBackend;
    use crate::bridge::VolatileQuota;
    use axum::body::Body;
    use tower::ServiceExt;

    #[tokio::test]
    async fn stream_overloaded_503_no_fuga_hold_de_cuota() {
        let stream_sem = Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_STREAMS));
        let mut permits = Vec::new();
        while let Ok(p) = Arc::clone(&stream_sem).try_acquire_owned() {
            permits.push(p);
        }
        let quota = Arc::new(VolatileQuota::new(1_000));
        let auth = Arc::new(AuthService::new(Arc::new(VolatileKeyStore::default())).expect("auth"));
        let key = auth.generate_and_store().expect("key");
        let cfg = GatewayConfig {
            models: vec!["tiny".into()],
            volatile_keys: true,
            ..GatewayConfig::default()
        };
        let st = AppState {
            auth,
            config: Arc::new(cfg),
            quota: Arc::clone(&quota) as Arc<dyn QuotaReader>,
            backend: Arc::new(DisabledBackend),
            limiter: Arc::new(RateLimiter::new(60)),
            receipts: Arc::new(ReceiptSigner::from_seed([0x77; 32])),
            stream_sem,
            metrics: Arc::new(crate::metrics::GatewayMetrics::default()),
            beacon: Arc::new(crate::beacon::BeaconState::default()),
        };
        let req = Request::builder()
            .method("POST")
            .uri("/v1/chat/completions")
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {key}"))
            .body(Body::from(
                r#"{"model":"tiny","messages":[{"role":"user","content":"hi"}],"stream":true,"max_tokens":10}"#,
            ))
            .expect("req");
        let res = build_router(st).oneshot(req).await.expect("res");
        assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            quota.snapshot().saldo_milli,
            1_000,
            "503 Overloaded no debe fugar ningún hold de cuota"
        );
        drop(permits);
    }

    fn challenge_entry(seen_at: u64) -> ChallengeEntry {
        ChallengeEntry {
            seen_at,
            receipt_hash: [0_u8; 32],
            accused_node_id: 1,
            challenger_node_id: 2,
            created_ts_secs: seen_at,
        }
    }

    #[test]
    fn receipt_audit_decision_pondera_valor_por_cu() {
        let mk = |cu_used_milli: u64| crate::receipts::SignedReceipt {
            receipt_id: "r-iter85".into(),
            model: "tiny".into(),
            prompt_hash_hex: "00".repeat(32),
            completion_merkle_root_hex: "00".repeat(32),
            token_count: 1,
            cu_used_milli,
            ts_secs: 1,
            pubkey_hex: "00".repeat(32),
            sig_hex: "00".repeat(64),
        };
        let (_, prob_low) = receipt_audit_decision(&mk(40_000));
        let (_, prob_high) = receipt_audit_decision(&mk(900_000));
        assert_eq!(prob_low, 20);
        assert_eq!(prob_high, 29);
    }

    #[test]
    fn challenge_entry_fresh_es_inclusivo_en_el_borde_y_estricto_despues() {
        let entry = challenge_entry(1_000);
        assert!(challenge_entry_fresh(&entry, 1_000));
        assert!(challenge_entry_fresh(&entry, 1_000 + CHALLENGE_TTL_SECS));
        assert!(!challenge_entry_fresh(&entry, 1_001 + CHALLENGE_TTL_SECS));
    }

    #[test]
    fn lookup_fresh_challenge_ignora_desafio_caducado_sin_podar() {
        let guard = AuditReplayGuard::default();
        let id = [0x44_u8; 32];
        guard
            .seen_challenges
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(id, challenge_entry(1_000));
        assert!(lookup_fresh_challenge(&guard, &id, 1_000 + CHALLENGE_TTL_SECS).is_some());
        assert!(lookup_fresh_challenge(&guard, &id, 1_001 + CHALLENGE_TTL_SECS).is_none());
    }

    #[test]
    fn seen_challenges_poda_expirados_y_conserva_vigentes() {
        let ttl = CHALLENGE_TTL_SECS;
        assert_eq!(ttl, moev_core::audit::T_FRAUDE_SECS);
        let mut map = std::collections::HashMap::new();
        map.insert([0x11_u8; 32], challenge_entry(100));
        map.insert([0x22_u8; 32], challenge_entry(1_000));
        // now = 101 + ttl: el primero tiene ttl + 1 s (> TTL) y se poda; el
        // segundo tiene ttl - 899 s y se conserva como antirreplay.
        prune_seen_challenges(&mut map, 101 + ttl, ttl);
        assert!(!map.contains_key(&[0x11_u8; 32]));
        assert!(map.contains_key(&[0x22_u8; 32]));
        // Justo en el borde (ttl s) sigue vigente; un segundo más se poda.
        map.insert([0x33_u8; 32], challenge_entry(100));
        prune_seen_challenges(&mut map, 100 + ttl, ttl);
        assert!(map.contains_key(&[0x33_u8; 32]));
        prune_seen_challenges(&mut map, 101 + ttl, ttl);
        assert!(!map.contains_key(&[0x33_u8; 32]));
    }
}
