//! Configuración del gateway (TOML, sin secretos por diseño).
//!
//! REGLA FAIL-CLOSED: si el fichero contiene CUALQUIER clave que parezca
//! un secreto (`api_key`, `secret`, `token`, `password`, …), la carga se
//! rechaza con error — la API key nunca viaja por configuración, solo se
//! genera en memoria y se guarda su DIGEST en el keychain.

use crate::chat_template::ChatTemplate;
use crate::error::GatewayError;
use crate::harmony::ChatOutput;
use serde::Deserialize;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

/// Modo de cuota (B8): de dónde sale el saldo.
///
/// Default `session-log` (producción): el saldo vive en el ledger de
/// sesión en disco y sobrevive reinicios. `volatile` queda para tests y
/// modo caja-de-arena: el saldo desaparece al cerrar (la UI F2/B12 muestra
/// banner explícito).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuotaMode {
    /// Saldo persistente sobre `moev_core::storage::SessionLog`.
    #[default]
    SessionLog,
    /// Saldo volátil en memoria (tests / sandbox).
    Volatile,
}

impl QuotaMode {
    /// Nombre TOML/`/health` del modo.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SessionLog => "session-log",
            Self::Volatile => "volatile",
        }
    }

    fn parse(s: &str) -> Result<Self, GatewayError> {
        match s {
            "session-log" => Ok(Self::SessionLog),
            "volatile" => Ok(Self::Volatile),
            _ => Err(GatewayError::Config(format!(
                "quota.mode inválido: {s:?} (valores: \"session-log\" | \"volatile\")"
            ))),
        }
    }
}

/// Clase de modelo del operador → peso §8.1 de `moev-core::credit`.
///
/// El mapping por defecto es una decisión de la app de escritorio
/// (documentada en DESKTOP_APP.md): `tiny` → M8B (w = 0,4),
/// `standard` → M20B (w = 1,0), `high` → M230B (w = 8,0).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelClass {
    Tiny,
    Standard,
    High,
}

impl ModelClass {
    /// Peso del modelo en `moev-core::credit::WeightsModel`.
    #[must_use]
    pub const fn weights(self) -> moev_core::credit::WeightsModel {
        match self {
            Self::Tiny => moev_core::credit::WeightsModel::M8B,
            Self::Standard => moev_core::credit::WeightsModel::M20B,
            Self::High => moev_core::credit::WeightsModel::M230B,
        }
    }

    /// Resuelve el nombre de modelo del operador (alias heredados y catálogo
    /// real Apache-2.0 de `config/models.toml`).
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "tiny"
            | "smoke"
            | "qwen2.5-0.5b-q2_k"
            | "olmoe-7b"
            | "allenai/OLMoE-1B-7B-0924-Instruct"
            | "allenai/OLMoE-1B-7B-0125-Instruct" => Some(Self::Tiny),
            "standard" | "gpt-oss-20b" | "openai/gpt-oss-20b" | "qwen3-30b-a3b"
            | "Qwen/Qwen3-30B-A3B" | "qwen4-35b-a3b" | "Qwen/Qwen4-35B-A3B" => Some(Self::Standard),
            "high" | "qwen3-235b-a22b" | "Qwen/Qwen3-235B-A22B" => Some(Self::High),
            _ => None,
        }
    }
}

/// Nombres de clave prohibidos en el TOML (comparación exacta, minúsculas).
/// Lista ampliada en la revisión del operador (§6.2): `auth`/`bearer`
/// capturan también secciones `[auth]` — el gateway no admite configuración
/// de autenticación por diseño (la key vive en keychain o en memoria).
const CLAVES_PROHIBIDAS: [&str; 10] = [
    "api_key",
    "apikey",
    "secret",
    "token",
    "password",
    "passwd",
    "credential",
    "credentials",
    "auth",
    "bearer",
];

/// Configuración efectiva del gateway.
#[derive(Debug, Clone)]
pub struct GatewayConfig {
    /// Dirección de bind. Default `127.0.0.1` (SOLO loopback).
    pub bind: IpAddr,
    /// Puerto. Default `8787`.
    pub port: u16,
    /// Modelos expuestos en `/v1/models`. Default `["tiny","standard","high"]`.
    pub models: Vec<String>,
    /// Nombre del servicio en el keychain del SO. Default `moev-gateway`.
    pub key_service: String,
    /// SOLO desarrollo: keys volátiles en memoria, sin keychain.
    /// Si es `true`, el gateway lo anuncia en `/health` (transparencia).
    pub volatile_keys: bool,
    /// Un bind no-loopback exige esta bandera explícita (fail-closed).
    pub allow_remote_bind: bool,
    /// Límite de peticiones por minuto POR key. Default `60`.
    pub rate_limit_per_min: u32,
    /// Saldo inicial de cuota volátil, en mCU (1 CU = 1000 mCU). Default 1_000_000.
    pub quota_initial_milli: u64,
    /// Modo de cuota (B8). Default `session-log` (persistente).
    pub quota_mode: QuotaMode,
    /// Ruta del ledger de sesión para `quota_mode = "session-log"`.
    /// Default `moev-session.moevlog` (relativo al cwd; la app de escritorio
    /// lo ubica en su data-dir).
    pub quota_log_path: PathBuf,
    /// URL de llama-server (`http://127.0.0.1:8080`). `None` ⇒
    /// `BackendUnavailable` (503) en las peticiones de chat.
    pub backend_url: Option<String>,
    /// Plantilla de chat (F3) para construir el prompt del backend.
    /// Default `llama-server` (`/apply-template` con la plantilla del GGUF).
    pub chat_template: ChatTemplate,
    /// Filtro de la salida del backend (F3b): `raw` (default) o `harmony`
    /// (devuelve solo el canal `final` de gpt-oss).
    pub chat_output: ChatOutput,
    /// Nivel de esfuerzo de razonamiento que se pasa a `/apply-template`
    /// (kwarg de plantilla; `None` = el default del modelo).
    pub reasoning_effort: Option<String>,
    /// Kwarg de plantilla `enable_thinking` para `/apply-template` (Qwen3:
    /// `false` responde sin bloque de razonamiento).
    pub enable_thinking: Option<bool>,
    /// Tope duro de `max_tokens` por petición. Default `2048`.
    pub max_tokens_cap: u32,
    /// Timeout (segundos) de una generación en el backend (`/completion`).
    /// Default 300 s: un total fijo corto (120 s) aborta generaciones largas
    /// en CPU/RPC aunque el backend siga produciendo tokens (iter-49).
    pub backend_timeout_secs: u64,
    /// Ruta opcional del fichero semilla (32 B) de la clave Ed25519 que firma
    /// receipts. `None` = clave efímera por arranque (los receipts antiguos
    /// dejan de verificar con la pubkey publicada tras reiniciar).
    pub receipt_key_path: Option<PathBuf>,
    /// Clase de hardware reportada en `/health` (`ADR-023`).
    pub hardware_class: moev_core::credit::HardwareClass,
    /// Modificador `TEE_TierA` (`+20 %` en `ADR-023`, `S-10`).
    pub tee_tier_a: bool,
    /// Identificador opcional del clúster al que pertenece este gateway.
    pub cluster_id: Option<String>,
    /// Número de nodos activos del clúster (`1` en modo single-node).
    pub cluster_active_nodes: usize,
    /// Capacidad agregada en `mRH/h` del clúster; `None` = solo este nodo.
    pub cluster_rh_per_hour_mille: Option<u64>,
    /// Lista opcional de claves públicas Ed25519 (64 hex minúsculas) permitidas
    /// para `/v1/audit/{challenge,verdict}`. Vacía = modo demo (se marca
    /// `auditor_pubkey_registered: false` en las respuestas).
    pub audit_allowed_pubkeys: Vec<String>,
    /// Rol operativo del nodo (`ADR-027`, `iter-76`): `inference` (default),
    /// `auditor` o `hybrid`. Un nodo `auditor` no sirve inferencia.
    pub node_role: moev_core::role::NodeRole,
    /// Identificador numérico del nodo (`accused_node_id` de los desafíos de
    /// auditoría, `iter-77`). Default `1`; debe ser `>= 1` y distinto de
    /// `SAMPLING_CHALLENGER_ID`.
    pub node_id: u64,
    /// Claves públicas Ed25519 de auditores autorizados por `node_id`
    /// (`"2" = "<64 hex>"`) para verificar certificados `AUDC1`.
    pub audit_auditor_pubkeys: std::collections::BTreeMap<u64, String>,
    /// Claves públicas Ed25519 de delatores registrados por `node_id`
    /// (`"9" = "<64 hex>"`) para reclamos `DELA1` (`iter-92`, `MUT-E7`).
    pub audit_delator_pubkeys: std::collections::BTreeMap<u64, String>,
    /// Umbral mínimo de auditores distintos para aceptar un `AUDC1` (`≥ 2`, `≤ 64`).
    pub audit_certificate_threshold: usize,
    /// Quórum mínimo de auditores registrados distintos con `FraudAttributed`
    /// antes de emitir `COLS1` (`MUT-E10`, default `2`, `2..=64`).
    pub audit_slash_quorum: usize,
    /// Clave pública Ed25519 pineada del coordinador para `POST /v1/cluster/receipt`.
    pub cluster_coordinator_pubkey: Option<String>,
    /// Claves públicas Ed25519 pineadas por `node_id` (`"1" = "<64 hex>"`) para shards.
    pub cluster_worker_pubkeys: std::collections::BTreeMap<u64, String>,
    /// Relays HTTPS de `drand quicknet` (vacío = solo fallback honesto BLAKE3 local).
    pub drand_relays: Vec<String>,
}

impl Default for GatewayConfig {
    fn default() -> Self {
        Self {
            bind: IpAddr::from([127, 0, 0, 1]),
            port: 8787,
            models: vec!["tiny".into(), "standard".into(), "high".into()],
            key_service: "moev-gateway".into(),
            volatile_keys: false,
            allow_remote_bind: false,
            rate_limit_per_min: 60,
            quota_initial_milli: 1_000_000,
            quota_mode: QuotaMode::SessionLog,
            quota_log_path: PathBuf::from("moev-session.moevlog"),
            backend_url: None,
            chat_template: ChatTemplate::LlamaServer,
            chat_output: ChatOutput::Raw,
            reasoning_effort: None,
            enable_thinking: None,
            max_tokens_cap: 2048,
            backend_timeout_secs: 300,
            receipt_key_path: None,
            hardware_class: moev_core::credit::HardwareClass::Worker8GB,
            tee_tier_a: false,
            cluster_id: None,
            cluster_active_nodes: 1,
            cluster_rh_per_hour_mille: None,
            audit_allowed_pubkeys: Vec::new(),
            node_role: moev_core::role::NodeRole::Inference,
            node_id: 1,
            audit_auditor_pubkeys: std::collections::BTreeMap::new(),
            audit_delator_pubkeys: std::collections::BTreeMap::new(),
            audit_certificate_threshold: moev_core::audit::AUDIT_CERT_DEFAULT_THRESHOLD,
            audit_slash_quorum: DEFAULT_AUDIT_SLASH_QUORUM,
            cluster_coordinator_pubkey: None,
            cluster_worker_pubkeys: std::collections::BTreeMap::new(),
            drand_relays: Vec::new(),
        }
    }
}

impl GatewayConfig {
    /// Validación fail-closed al arrancar.
    ///
    /// # Errors
    /// Bind no-loopback sin `allow_remote_bind`, lista de modelos vacía
    /// o puerto reservado/0.
    #[allow(clippy::too_many_lines)]
    pub fn validate(&self) -> Result<(), GatewayError> {
        if !self.bind.is_loopback() && !self.allow_remote_bind {
            return Err(GatewayError::Config(
                "bind no-loopback exige allow_remote_bind = true (aviso explícito del operador)"
                    .into(),
            ));
        }
        if self.models.is_empty() {
            return Err(GatewayError::Config("models no puede estar vacío".into()));
        }
        if self.models.iter().any(|m| m.trim().is_empty()) {
            return Err(GatewayError::Config(
                "models no admite entradas vacías".into(),
            ));
        }
        for m in &self.models {
            if ModelClass::from_name(m).is_none() {
                return Err(GatewayError::Config(format!(
                    "modelo desconocido en models: '{m}' (no está en el catálogo ModelClass)"
                )));
            }
        }
        if let Some(url) = &self.backend_url {
            let ok_scheme = url.starts_with("http://") || url.starts_with("https://");
            let has_ws = url.chars().any(|c| c.is_whitespace() || c.is_control());
            let has_bad_part = url.contains('@') || url.contains('?') || url.contains('#');
            if !ok_scheme || has_ws || has_bad_part || url.len() <= "http://a".len() {
                return Err(GatewayError::Config(format!(
                    "backend_url inválida (exige http(s):// sin espacios, userinfo, query ni fragmento): {url}"
                )));
            }
            if let Some(host) = extract_url_host(url) {
                if is_blocked_backend_host(&host) {
                    return Err(GatewayError::Config(format!(
                        "backend_url bloqueada por política SSRF/IMDS (fail-closed): {host}"
                    )));
                }
            } else {
                return Err(GatewayError::Config(format!(
                    "backend_url sin host válido: {url}"
                )));
            }
        }
        if self.port == 0 {
            return Err(GatewayError::Config("port debe ser > 0".into()));
        }
        if self.max_tokens_cap == 0 {
            return Err(GatewayError::Config("max_tokens_cap debe ser > 0".into()));
        }
        if self.rate_limit_per_min == 0 {
            return Err(GatewayError::Config(
                "rate_limit_per_min debe ser > 0".into(),
            ));
        }
        if self.backend_timeout_secs == 0 || self.backend_timeout_secs > 3_600 {
            return Err(GatewayError::Config(
                "backend_timeout_secs debe estar en 1..=3600".into(),
            ));
        }
        if self.cluster_active_nodes == 0 {
            return Err(GatewayError::Config(
                "cluster_active_nodes debe ser >= 1".into(),
            ));
        }
        if let Some(cid) = &self.cluster_id {
            if cid.trim().is_empty() || cid.len() > 128 {
                return Err(GatewayError::Config(
                    "cluster_id debe medir 1..=128 caracteres".into(),
                ));
            }
        }
        if let Some(rh) = self.cluster_rh_per_hour_mille {
            if rh == 0 {
                return Err(GatewayError::Config(
                    "cluster_rh_per_hour_mille debe ser > 0".into(),
                ));
            }
        }
        if let Some(pk) = &self.cluster_coordinator_pubkey {
            if crate::receipts::decode_hex::<32>(pk).is_none() {
                return Err(GatewayError::Config(format!(
                    "cluster_coordinator_pubkey inválida (64 hex minúsculas): {pk}"
                )));
            }
        }
        for (nid, pk) in &self.cluster_worker_pubkeys {
            if crate::receipts::decode_hex::<32>(pk).is_none() {
                return Err(GatewayError::Config(format!(
                    "cluster_worker_pubkeys[{nid}] inválida (64 hex minúsculas)"
                )));
            }
        }
        for relay in &self.drand_relays {
            let has_ws = relay.chars().any(|c| c.is_whitespace() || c.is_control());
            let has_bad_part = relay.contains('@') || relay.contains('?') || relay.contains('#');
            if !relay.starts_with("https://")
                || has_ws
                || has_bad_part
                || relay.len() <= "https://a".len()
            {
                return Err(GatewayError::Config(format!(
                    "drand_relays exige https:// sin espacios, userinfo, query ni fragmento: {relay}"
                )));
            }
            if let Some(host) = extract_url_host(relay) {
                if is_blocked_drand_host(&host) {
                    return Err(GatewayError::Config(format!(
                        "drand_relays bloqueado por política SSRF/IMDS: {host}"
                    )));
                }
            } else {
                return Err(GatewayError::Config(format!(
                    "drand_relays sin host válido: {relay}"
                )));
            }
        }
        for pk_hex in &self.audit_allowed_pubkeys {
            let Some(bytes) = crate::receipts::decode_hex::<32>(pk_hex) else {
                return Err(GatewayError::Config(
                    "audit_allowed_pubkeys exige 64 caracteres hex minúsculos".into(),
                ));
            };
            if ed25519_dalek::VerifyingKey::from_bytes(&bytes).is_err() {
                return Err(GatewayError::Config(
                    "audit_allowed_pubkeys contiene una clave Ed25519 inválida".into(),
                ));
            }
        }
        if self.node_id == 0 || self.node_id == moev_core::audit::SAMPLING_CHALLENGER_ID {
            return Err(GatewayError::Config(
                "node_id debe estar en 1..u64::MAX-1 (0 y SAMPLING_CHALLENGER_ID están reservados)"
                    .into(),
            ));
        }
        if self.node_role == moev_core::role::NodeRole::Auditor && self.backend_url.is_some() {
            return Err(GatewayError::Config(
                "role = \"auditor\" no admite backend_url: un nodo auditor no sirve inferencia"
                    .into(),
            ));
        }
        if self.audit_certificate_threshold < moev_core::audit::AUDIT_CERT_MIN_AUDITORS
            || self.audit_certificate_threshold > moev_core::audit::MAX_CERT_VERDICTS
        {
            return Err(GatewayError::Config(format!(
                "audit_certificate_threshold debe estar en {}..={}",
                moev_core::audit::AUDIT_CERT_MIN_AUDITORS,
                moev_core::audit::MAX_CERT_VERDICTS
            )));
        }
        let mut seen_auditor_pks = std::collections::BTreeSet::new();
        for (nid, pk_hex) in &self.audit_auditor_pubkeys {
            let Some(bytes) = crate::receipts::decode_hex::<32>(pk_hex) else {
                return Err(GatewayError::Config(format!(
                    "audit_auditor_pubkeys[{nid}] inválida (64 hex minúsculas)"
                )));
            };
            if ed25519_dalek::VerifyingKey::from_bytes(&bytes).is_err() {
                return Err(GatewayError::Config(format!(
                    "audit_auditor_pubkeys[{nid}] contiene una clave Ed25519 inválida"
                )));
            }
            if !seen_auditor_pks.insert(bytes) {
                return Err(GatewayError::Config(format!(
                    "audit_auditor_pubkeys[{nid}] repite la clave de otro node_id"
                )));
            }
        }
        if !self.audit_auditor_pubkeys.is_empty()
            && self.audit_certificate_threshold > self.audit_auditor_pubkeys.len()
        {
            return Err(GatewayError::Config(
                "audit_certificate_threshold supera el número de audit_auditor_pubkeys".into(),
            ));
        }
        let mut seen_delator_pks = std::collections::BTreeSet::new();
        for (nid, pk_hex) in &self.audit_delator_pubkeys {
            if *nid == 0 || *nid == moev_core::audit::SAMPLING_CHALLENGER_ID {
                return Err(GatewayError::Config(format!(
                    "audit_delator_pubkeys[{nid}] usa un node_id reservado"
                )));
            }
            let Some(bytes) = crate::receipts::decode_hex::<32>(pk_hex) else {
                return Err(GatewayError::Config(format!(
                    "audit_delator_pubkeys[{nid}] inválida (64 hex minúsculas)"
                )));
            };
            if ed25519_dalek::VerifyingKey::from_bytes(&bytes).is_err() {
                return Err(GatewayError::Config(format!(
                    "audit_delator_pubkeys[{nid}] contiene una clave Ed25519 inválida"
                )));
            }
            if !seen_delator_pks.insert(bytes) {
                return Err(GatewayError::Config(format!(
                    "audit_delator_pubkeys[{nid}] repite la clave de otro node_id"
                )));
            }
        }
        if self.audit_slash_quorum < moev_core::audit::AUDIT_CERT_MIN_AUDITORS
            || self.audit_slash_quorum > moev_core::audit::MAX_CERT_VERDICTS
        {
            return Err(GatewayError::Config(format!(
                "audit_slash_quorum debe estar en {}..={}",
                moev_core::audit::AUDIT_CERT_MIN_AUDITORS,
                moev_core::audit::MAX_CERT_VERDICTS
            )));
        }
        if !self.audit_auditor_pubkeys.is_empty()
            && self.audit_slash_quorum > self.audit_auditor_pubkeys.len()
        {
            return Err(GatewayError::Config(
                "audit_slash_quorum supera el número de audit_auditor_pubkeys".into(),
            ));
        }
        // E-94b: si un node_id aparece en varios registros, debe compartir la misma pubkey.
        let mut by_node: std::collections::BTreeMap<u64, ([u8; 32], &'static str)> =
            std::collections::BTreeMap::new();
        for (label, map) in [
            ("audit_auditor_pubkeys", &self.audit_auditor_pubkeys),
            ("audit_delator_pubkeys", &self.audit_delator_pubkeys),
            ("cluster_worker_pubkeys", &self.cluster_worker_pubkeys),
        ] {
            for (&nid, pk_hex) in map {
                let Some(bytes) = crate::receipts::decode_hex::<32>(pk_hex) else {
                    continue;
                };
                if let Some((prev, prev_label)) = by_node.get(&nid) {
                    if prev != &bytes {
                        return Err(GatewayError::Config(format!(
                            "conflicto de clave pública para node_id {nid} entre {prev_label} y {label}"
                        )));
                    }
                } else {
                    by_node.insert(nid, (bytes, label));
                }
            }
        }
        Ok(())
    }

    /// Carga desde fichero TOML.
    ///
    /// # Errors
    /// Lectura/parseo TOML, presencia de claves de secreto (rechazo
    /// fail-closed) o validación fallida.
    pub fn load(path: &Path) -> Result<Self, GatewayError> {
        let raw = std::fs::read_to_string(path).map_err(|e| {
            GatewayError::Config(format!("no se pudo leer {}: {e}", path.display()))
        })?;
        Self::load_from_str(&raw)
    }

    /// Carga desde un TOML en memoria.
    ///
    /// # Errors
    /// Igual que [`GatewayConfig::load`].
    /// Carga con esquema ESTRICTO (`deny_unknown_fields` en la raíz y en
    /// `[quota]`): una clave desconocida o un typo (p. ej.
    /// `quota_initial_milli = …` plano en vez de `[quota] initial_milli`, o
    /// `moed = "volatile"`) rechaza el arranque en vez de ignorarse en
    /// silencio (iter-51).
    #[allow(clippy::too_many_lines)]
    pub fn load_from_str(raw: &str) -> Result<Self, GatewayError> {
        let value: toml::Value = raw
            .parse()
            .map_err(|e| GatewayError::Config(format!("TOML inválido: {e}")))?;
        rechazar_secretos(&value)?;
        let f: ConfigFile = value
            .try_into()
            .map_err(|e| GatewayError::Config(format!("campos de config inválidos: {e}")))?;
        let mut c = Self::default();
        if let Some(b) = f.bind {
            c.bind = b
                .parse()
                .map_err(|_| GatewayError::Config(format!("bind inválido: {b}")))?;
        }
        if let Some(p) = f.port {
            c.port = p;
        }
        if let Some(m) = f.models {
            c.models = m;
        }
        if let Some(k) = f.key_service {
            c.key_service = k;
        }
        if let Some(v) = f.volatile_keys {
            c.volatile_keys = v;
        }
        if let Some(v) = f.allow_remote_bind {
            c.allow_remote_bind = v;
        }
        if let Some(v) = f.rate_limit_per_min {
            c.rate_limit_per_min = v;
        }
        if let Some(q) = f.quota {
            if let Some(v) = q.initial_milli {
                c.quota_initial_milli = v;
            }
            if let Some(m) = q.mode {
                c.quota_mode = QuotaMode::parse(&m)?;
            }
            if let Some(p) = q.path {
                c.quota_log_path = PathBuf::from(p);
            }
        }
        if let Some(b) = f.backend_url {
            c.backend_url = Some(b);
        }
        if let Some(t) = f.chat_template {
            c.chat_template = ChatTemplate::parse(&t)?;
        }
        if let Some(o) = f.chat_output {
            c.chat_output = ChatOutput::parse(&o)?;
        }
        if let Some(e) = f.reasoning_effort {
            let e = e.trim();
            if e.is_empty() || e.len() > 32 {
                return Err(GatewayError::Config(
                    "reasoning_effort debe ser un nivel no vacío (máx. 32 caracteres)".into(),
                ));
            }
            c.reasoning_effort = Some(e.to_string());
        }
        if let Some(b) = f.enable_thinking {
            c.enable_thinking = Some(b);
        }
        if let Some(v) = f.max_tokens_cap {
            c.max_tokens_cap = v;
        }
        if let Some(v) = f.backend_timeout_secs {
            c.backend_timeout_secs = v;
        }
        if let Some(p) = f.receipt_key_path {
            c.receipt_key_path = Some(PathBuf::from(p));
        }
        if let Some(hw) = f.hardware_class {
            c.hardware_class = moev_core::credit::HardwareClass::parse(&hw).ok_or_else(|| {
                GatewayError::Config(format!(
                    "hardware_class inválida: {hw:?} (valores: coordinator | worker-8gb | \
                     worker-8gb-vram4 | worker-16gb-vram8 | gpu-t4)"
                ))
            })?;
        }
        if let Some(tee) = f.tee_tier_a {
            c.tee_tier_a = tee;
        }
        if let Some(cid) = f.cluster_id {
            c.cluster_id = Some(cid);
        }
        if let Some(n) = f.cluster_active_nodes {
            c.cluster_active_nodes = n;
        }
        if let Some(rh) = f.cluster_rh_per_hour_mille {
            c.cluster_rh_per_hour_mille = Some(rh);
        }
        if let Some(pks) = f.audit_allowed_pubkeys {
            c.audit_allowed_pubkeys = pks;
        }
        if let Some(role) = f.role {
            c.node_role = moev_core::role::NodeRole::parse(&role).ok_or_else(|| {
                GatewayError::Config(format!(
                    "role inválido: {role:?} (valores: inference | auditor | hybrid)"
                ))
            })?;
        }
        if let Some(nid) = f.node_id {
            c.node_id = nid;
        }
        if let Some(pks) = f.audit_auditor_pubkeys {
            for (k, v) in pks {
                let nid: u64 = k.parse().map_err(|_| {
                    GatewayError::Config(format!(
                        "clave node_id inválida en audit_auditor_pubkeys: {k}"
                    ))
                })?;
                c.audit_auditor_pubkeys.insert(nid, v);
            }
        }
        if let Some(pks) = f.audit_delator_pubkeys {
            for (k, v) in pks {
                let nid: u64 = k.parse().map_err(|_| {
                    GatewayError::Config(format!(
                        "clave node_id inválida en audit_delator_pubkeys: {k}"
                    ))
                })?;
                c.audit_delator_pubkeys.insert(nid, v);
            }
        }
        if let Some(t) = f.audit_certificate_threshold {
            c.audit_certificate_threshold = t;
        }
        if let Some(q) = f.audit_slash_quorum {
            c.audit_slash_quorum = q;
        }
        if let Some(cpk) = f.cluster_coordinator_pubkey {
            c.cluster_coordinator_pubkey = Some(cpk);
        }
        if let Some(wpks) = f.cluster_worker_pubkeys {
            for (k, v) in wpks {
                let nid: u64 = k.parse().map_err(|_| {
                    GatewayError::Config(format!(
                        "clave node_id inválida en cluster_worker_pubkeys: {k}"
                    ))
                })?;
                c.cluster_worker_pubkeys.insert(nid, v);
            }
        }
        if let Some(relays) = f.drand_relays {
            c.drand_relays = relays;
        }
        c.validate()?;
        Ok(c)
    }
}

/// Escaneo recursivo del TOML: rechaza cualquier clave de secreto.
fn rechazar_secretos(value: &toml::Value) -> Result<(), GatewayError> {
    match value {
        toml::Value::Table(t) => {
            for (k, v) in t {
                let low = k.to_ascii_lowercase();
                let is_forbidden = CLAVES_PROHIBIDAS.contains(&low.as_str())
                    || low.contains("api_key")
                    || low.contains("apikey")
                    || low.contains("secret")
                    || low.contains("password")
                    || low.contains("passwd")
                    || low.contains("credential")
                    || low.contains("bearer")
                    || low.ends_with("_token");
                if is_forbidden {
                    return Err(GatewayError::Config(format!(
                        "la config contiene una clave de secreto ({k:?}) — las API keys nunca \
                         viajan por configuración: se generan en memoria y su digest va al \
                         keychain"
                    )));
                }
                rechazar_secretos(v)?;
            }
            Ok(())
        }
        toml::Value::Array(a) => {
            for v in a {
                rechazar_secretos(v)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Esquema TOML del fichero de configuración (estricto: claves desconocidas
/// rechazan la carga, iter-51).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigFile {
    bind: Option<String>,
    port: Option<u16>,
    models: Option<Vec<String>>,
    key_service: Option<String>,
    volatile_keys: Option<bool>,
    allow_remote_bind: Option<bool>,
    rate_limit_per_min: Option<u32>,
    quota: Option<QuotaSection>,
    backend_url: Option<String>,
    chat_template: Option<String>,
    chat_output: Option<String>,
    reasoning_effort: Option<String>,
    enable_thinking: Option<bool>,
    max_tokens_cap: Option<u32>,
    backend_timeout_secs: Option<u64>,
    receipt_key_path: Option<String>,
    hardware_class: Option<String>,
    tee_tier_a: Option<bool>,
    cluster_id: Option<String>,
    cluster_active_nodes: Option<usize>,
    cluster_rh_per_hour_mille: Option<u64>,
    audit_allowed_pubkeys: Option<Vec<String>>,
    role: Option<String>,
    node_id: Option<u64>,
    audit_auditor_pubkeys: Option<std::collections::BTreeMap<String, String>>,
    audit_delator_pubkeys: Option<std::collections::BTreeMap<String, String>>,
    audit_certificate_threshold: Option<usize>,
    audit_slash_quorum: Option<usize>,
    cluster_coordinator_pubkey: Option<String>,
    cluster_worker_pubkeys: Option<std::collections::BTreeMap<String, String>>,
    drand_relays: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct QuotaSection {
    initial_milli: Option<u64>,
    mode: Option<String>,
    path: Option<String>,
}

/// Extrae el host (sin corchetes IPv6 ni puerto) de una URL `http(s)://...`.
fn extract_url_host(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))?;
    let authority = rest.split(['/', '\\']).next()?;
    if authority.is_empty() {
        return None;
    }
    let host = if let Some(after_open) = authority.strip_prefix('[') {
        let end = after_open.find(']')?;
        let inner = &after_open[..end];
        let trailing = &after_open[end + 1..];
        if !trailing.is_empty() && !trailing.starts_with(':') {
            return None;
        }
        inner
    } else {
        authority.split(':').next()?
    };
    if host.is_empty() {
        None
    } else {
        Some(host.to_string())
    }
}

/// Detecta codificaciones IPv4 no canónicas (decimal, octal, hex o abreviada,
/// p. ej. `2852039166`, `0xa9fea9fe`, `0251.0376.0251.0376`, `169.254.43518`).
fn is_numeric_noncanonical_ipv4(host: &str) -> bool {
    let trimmed = host.trim_end_matches('.');
    if trimmed.is_empty() {
        return true;
    }
    let labels: Vec<&str> = trimmed.split('.').collect();
    let all_numeric = labels.iter().all(|lbl| {
        if lbl.is_empty() {
            return false;
        }
        lbl.strip_prefix("0x")
            .or_else(|| lbl.strip_prefix("0X"))
            .map_or_else(
                || lbl.bytes().all(|b| b.is_ascii_digit()),
                |hex| !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()),
            )
    });
    if !all_numeric {
        return false;
    }
    // Si todo es numérico, solo se acepta forma canónica `a.b.c.d` sin ceros a
    // la izquierda ni trailing dot.
    !(trimmed == host
        && host.parse::<std::net::Ipv4Addr>().is_ok()
        && labels.len() == 4
        && labels.iter().all(|l| l.len() == 1 || !l.starts_with('0')))
}

/// Bloquea IMDS cloud (`169.254.0.0/16`, `100.100.100.200`, `fd00:ec2::254`,
/// formas IPv4-mapped e IPv4-compatible `::169.254.169.254`), link-local IPv6
/// (`fe80::/10`), formas IPv4 numéricas no canónicas, direcciones no
/// especificadas (`0.0.0.0`, `::`) y multicast en `backend_url` (`FE-20`).
fn is_blocked_backend_host(host: &str) -> bool {
    let low = host.trim_end_matches('.').to_ascii_lowercase();
    if matches!(
        low.as_str(),
        "metadata.google.internal"
            | "metadata.goog"
            | "instance-data"
            | "metadata.azure.com"
            | "metadata.tencentyun.com"
    ) {
        return true;
    }
    if is_numeric_noncanonical_ipv4(host) {
        return true;
    }
    let Ok(ip) = host.parse::<IpAddr>() else {
        return false;
    };
    let normalized = match ip {
        IpAddr::V6(v6) => {
            let segs = v6.segments();
            // AWS EC2 IPv6 IMDS (`fd00:ec2::254`)
            if segs == [0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254] {
                return true;
            }
            // link-local IPv6 (`fe80::/10`)
            if (segs[0] & 0xffc0) == 0xfe80 {
                return true;
            }
            v6.to_ipv4_mapped().map_or_else(
                || {
                    if segs[..6] == [0, 0, 0, 0, 0, 0] && !v6.is_unspecified() && !v6.is_loopback()
                    {
                        let oct = v6.octets();
                        IpAddr::V4(std::net::Ipv4Addr::new(oct[12], oct[13], oct[14], oct[15]))
                    } else {
                        IpAddr::V6(v6)
                    }
                },
                IpAddr::V4,
            )
        }
        v4 @ IpAddr::V4(_) => v4,
    };
    if normalized.is_unspecified() || normalized.is_multicast() {
        return true;
    }
    match normalized {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            (o[0] == 169 && o[1] == 254) || o == [100, 100, 100, 200]
        }
        IpAddr::V6(_) => false,
    }
}

/// Bloquea además loopback, `localhost`, RFC 1918, CGNAT `100.64.0.0/10` y ULA
/// `fc00::/7` para `drand_relays` públicos (sin afectar `backend_url` local).
fn is_blocked_drand_host(host: &str) -> bool {
    let low = host.trim_end_matches('.').to_ascii_lowercase();
    if low == "localhost" || is_blocked_backend_host(host) {
        return true;
    }
    let Ok(ip) = host.parse::<IpAddr>() else {
        return false;
    };
    let normalized = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or_else(
            || {
                let segs = v6.segments();
                if segs[..6] == [0, 0, 0, 0, 0, 0] && !v6.is_unspecified() && !v6.is_loopback() {
                    let oct = v6.octets();
                    IpAddr::V4(std::net::Ipv4Addr::new(oct[12], oct[13], oct[14], oct[15]))
                } else {
                    IpAddr::V6(v6)
                }
            },
            IpAddr::V4,
        ),
        v4 @ IpAddr::V4(_) => v4,
    };
    match normalized {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_loopback() || v4.is_private() || (o[0] == 100 && (64..=127).contains(&o[1]))
        }
        IpAddr::V6(v6) => v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00,
    }
}

/// Quórum por defecto de auditores registrados distintos para disparar `COLS1`
/// (`MUT-E6` / `MUT-E10`).
pub const DEFAULT_AUDIT_SLASH_QUORUM: usize = 2;

#[cfg(test)]
mod iter94_config_tests {
    use super::GatewayConfig;

    fn hex_pk(seed: u8) -> String {
        let sk = ed25519_dalek::SigningKey::from_bytes(&[seed; 32]);
        crate::receipts::encode_hex(sk.verifying_key().as_bytes())
    }

    #[test]
    fn audit_slash_quorum_validation_and_toml() {
        let mut cfg = GatewayConfig::default();
        cfg.audit_auditor_pubkeys.insert(2, hex_pk(2));
        cfg.audit_auditor_pubkeys.insert(3, hex_pk(3));
        cfg.audit_auditor_pubkeys.insert(4, hex_pk(4));

        cfg.audit_slash_quorum = 1;
        assert!(cfg.validate().is_err(), "quórum 1 debe rechazarse");

        cfg.audit_slash_quorum = 4;
        assert!(
            cfg.validate().is_err(),
            "quórum > auditores registrados debe rechazarse"
        );

        let toml = format!(
            "audit_slash_quorum = 3\n\
             [audit_auditor_pubkeys]\n\
             \"2\" = \"{}\"\n\
             \"3\" = \"{}\"\n\
             \"4\" = \"{}\"\n",
            hex_pk(2),
            hex_pk(3),
            hex_pk(4),
        );
        let parsed = GatewayConfig::load_from_str(&toml).expect("TOML válido");
        assert_eq!(parsed.audit_slash_quorum, 3);
    }

    #[test]
    fn cross_registry_pubkey_conflict_rejected() {
        let mut cfg = GatewayConfig::default();
        cfg.audit_auditor_pubkeys.insert(7, hex_pk(7));
        cfg.audit_auditor_pubkeys.insert(8, hex_pk(9));
        cfg.audit_auditor_pubkeys.insert(9, hex_pk(10));
        cfg.cluster_worker_pubkeys.insert(7, hex_pk(8));
        let err = cfg
            .validate()
            .expect_err("conflicto entre registros debe rechazarse");
        assert!(
            err.to_string().contains("conflicto"),
            "error inesperado: {err}"
        );
    }

    #[test]
    fn model_class_resuelve_qwen4_35b_a3b() {
        use super::ModelClass;
        assert_eq!(
            ModelClass::from_name("qwen4-35b-a3b"),
            Some(ModelClass::Standard)
        );
        assert_eq!(
            ModelClass::from_name("Qwen/Qwen4-35B-A3B"),
            Some(ModelClass::Standard)
        );
    }

    #[test]
    fn config_rechaza_modelo_desconocido_en_models() {
        let cfg = GatewayConfig {
            models: vec!["modelo-inventado".into()],
            ..GatewayConfig::default()
        };
        let err = cfg
            .validate()
            .expect_err("modelo fuera del catálogo debe fallar cerrado");
        assert!(
            err.to_string().contains("modelo desconocido"),
            "error inesperado: {err}"
        );
    }
}
