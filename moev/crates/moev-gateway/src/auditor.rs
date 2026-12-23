//! Loop cliente desatendido del auditor (`moev auditor start`, `iter-77`).
//!
//! El gateway del rico expone trabajos muestreados (`GET /v1/audit/work`) y
//! acepta veredictos (`POST /v1/audit/verdict`). Este módulo implementa el
//! trabajador que corre en el nodo pobre (CPU, sin GPU ni pesos):
//! 1. pide trabajos al gateway rico;
//! 2. verifica el receipt (firma Ed25519 + hash de hoja RFC 6962) y su prueba
//!    de inclusión en el log de transparencia contra el checkpoint firmado;
//! 3. firma `AUDV1` (`Valid` si todo cuadra; `MismatchUnattributed` si no);
//! 4. envía el veredicto al gateway rico, que agrega `AUDC1` al alcanzar el
//!    umbral.
//!
//! Es bloqueante a propósito (`ureq`): el CLI lo ejecuta en un hilo propio y
//! no necesita tocar la GPU, los pesos ni `moev-ffi`.

use crate::receipts::{decode_hex, encode_hex, ReceiptInclusionBundle, SignedReceipt};
use ed25519_dalek::SigningKey;
use moev_core::audit::{challenge_id_for, AuditVerdict, FraudWindow, VerdictKind};
use moev_core::transparency::{leaf_hash, InclusionProof};
use serde::Deserialize;
use std::io::Write as _;
use std::path::Path;
use std::time::Duration;

/// Variable de entorno con la API key Bearer del gateway rico (nunca por CLI).
pub const API_KEY_ENV: &str = "MOEV_AUDITOR_API_KEY";
/// Tope de bytes aceptados en la respuesta de `GET /v1/audit/work`.
pub const MAX_WORK_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
/// Tope de veredictos enviados por pasada.
pub const MAX_JOBS_PER_PASS: usize = 64;

/// Configuración del trabajador auditor.
pub struct AuditorConfig {
    /// URL base del gateway rico (`http://127.0.0.1:8787` o `https://…`).
    pub rich_url: String,
    /// API key Bearer del gateway rico (no se registra en logs).
    pub api_key: String,
    /// `node_id` del auditor (distinto del acusado y de otros auditores).
    pub node_id: u64,
    /// Clave Ed25519 del auditor (firma `AUDV1`).
    pub signing_key: SigningKey,
    /// Intervalo entre pasadas del loop desatendido (segundos).
    pub interval_secs: u64,
}

impl AuditorConfig {
    /// Clave pública Ed25519 del auditor en hex (64 caracteres).
    #[must_use]
    pub fn pubkey_hex(&self) -> String {
        encode_hex(self.signing_key.verifying_key().as_bytes())
    }
}

/// Resumen de una pasada del trabajador.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PassReport {
    /// Trabajos devueltos por el gateway rico.
    pub jobs_seen: usize,
    /// Veredictos aceptados por `POST /v1/audit/verdict`.
    pub verdicts_sent: usize,
    /// Veredictos `Valid` enviados.
    pub valid: usize,
    /// Veredictos `MismatchUnattributed` enviados.
    pub invalid: usize,
    /// Trabajos saltados (malformados, fuera de ventana o duplicados).
    pub skipped: usize,
    /// Errores de red/HTTP al enviar un veredicto.
    pub errors: usize,
    /// Certificados `AUDC1` persistidos como consecuencia de esta pasada.
    pub certificates_persisted: usize,
}

/// Trabajo de auditoría servido por `GET /v1/audit/work`.
#[derive(Debug, Clone, Deserialize)]
pub struct AuditJob {
    /// `challenge_id` canónico del desafío determinista del muestreo.
    pub challenge_id_hex: String,
    /// Hash de hoja RFC 6962 del receipt (`BLAKE3(0x00 || canonical_bytes)`).
    pub receipt_hash_hex: String,
    /// Nodo acusado (dueño del receipt).
    pub accused_node_id: u64,
    /// Retador (`SAMPLING_CHALLENGER_ID` para el muestreo protocolario).
    pub challenger_node_id: u64,
    /// `ts_secs` del receipt (ventana de fraude).
    pub receipt_ts_secs: u64,
    /// `created_ts_secs` del desafío.
    pub created_ts_secs: u64,
    /// Receipt firmado a verificar.
    pub receipt: SignedReceipt,
    /// Prueba de inclusión RFC 6962 + checkpoint firmado de la hoja del receipt.
    pub inclusion: Option<ReceiptInclusionBundle>,
}

#[derive(Debug, Deserialize)]
struct WorkResponse {
    jobs: Vec<AuditJob>,
}

/// Valida y normaliza la URL del gateway rico: `https://` para red y `http://`
/// solo en loopback (la API key viaja en la cabecera Bearer).
///
/// # Errors
/// Devuelve `Err` si la URL está vacía, tiene esquema inválido, userinfo,
/// query, fragmento o un `http://` no loopback.
pub fn validate_rich_url(raw: &str) -> Result<String, String> {
    let url = raw.trim();
    if url.is_empty() || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("rich_url vacía o con espacios".into());
    }
    if url.contains('@') || url.contains('?') || url.contains('#') {
        return Err("rich_url no admite userinfo, query ni fragmento".into());
    }
    let (https, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err("rich_url exige http:// (solo loopback) o https://".into());
    };
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() {
        return Err("rich_url sin host".into());
    }
    let host = if let Some(after) = authority.strip_prefix('[') {
        let Some(end) = after.find(']') else {
            return Err("rich_url IPv6 sin cerrar".into());
        };
        &after[..end]
    } else {
        authority.split(':').next().unwrap_or("")
    };
    if host.is_empty() {
        return Err("rich_url sin host".into());
    }
    if !https && !matches!(host, "127.0.0.1" | "localhost" | "::1") {
        return Err(
            "rich_url con http:// solo se admite en loopback; usar https:// para red".into(),
        );
    }
    Ok(url.trim_end_matches('/').to_string())
}

/// Carga la semilla Ed25519 (32 B) de `path` o la crea con CSPRNG (modo 0600
/// en Unix), igual que la clave de receipts del gateway.
///
/// # Errors
/// I/O, CSPRNG no disponible o fichero existente con longitud distinta de 32 B.
pub fn load_or_create_key_file(path: &Path) -> Result<SigningKey, String> {
    if path.exists() {
        let bytes = std::fs::read(path).map_err(|e| format!("leer clave de auditor: {e}"))?;
        let seed: [u8; 32] = bytes.as_slice().try_into().map_err(|_| {
            format!(
                "clave de auditor inválida en {}: {} B (se esperan 32)",
                path.display(),
                bytes.len()
            )
        })?;
        return Ok(SigningKey::from_bytes(&seed));
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("crear directorio de clave de auditor: {e}"))?;
        }
    }
    let mut seed = [0_u8; 32];
    getrandom::getrandom(&mut seed).map_err(|e| format!("RNG del sistema: {e}"))?;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.mode(0o600);
    }
    let mut f = opts
        .open(path)
        .map_err(|e| format!("crear clave de auditor: {e}"))?;
    if let Err(e) = f.write_all(&seed).and_then(|()| f.sync_all()) {
        drop(f);
        let _ = std::fs::remove_file(path);
        return Err(format!("escribir clave de auditor: {e}"));
    }
    Ok(SigningKey::from_bytes(&seed))
}

enum Decision {
    Skip,
    Verdict(VerdictKind, u8),
}

fn verify_inclusion(
    bundle: &ReceiptInclusionBundle,
    receipt: &SignedReceipt,
    leaf: [u8; 32],
) -> bool {
    if bundle.receipt_id != receipt.receipt_id || bundle.spec != crate::receipts::TRANSPARENCY_SPEC
    {
        return false;
    }
    let Some(leaf_h) = decode_hex::<32>(&bundle.leaf_hash_hex) else {
        return false;
    };
    if leaf_h != leaf {
        return false;
    }
    let Some(root) = decode_hex::<32>(&bundle.root_hash_hex) else {
        return false;
    };
    if !bundle.checkpoint.verify()
        || bundle.checkpoint.pubkey_hex != receipt.pubkey_hex
        || bundle.checkpoint.tree_size != bundle.tree_size
        || bundle.checkpoint.root_hash_hex != bundle.root_hash_hex
    {
        return false;
    }
    let mut audit_path = Vec::with_capacity(bundle.audit_path.len());
    for h in &bundle.audit_path {
        let Some(p) = decode_hex::<32>(h) else {
            return false;
        };
        audit_path.push(p);
    }
    let proof = InclusionProof {
        leaf_index: bundle.leaf_index,
        tree_size: bundle.tree_size,
        audit_path,
    };
    proof.verify_leaf_hash(&leaf, &root).is_ok()
}

fn evaluate_job(job: &AuditJob, node_id: u64, now_ts_secs: u64) -> Decision {
    let Some(challenge_id) = decode_hex::<32>(&job.challenge_id_hex) else {
        return Decision::Skip;
    };
    let Some(receipt_hash) = decode_hex::<32>(&job.receipt_hash_hex) else {
        return Decision::Skip;
    };
    let expected = challenge_id_for(
        receipt_hash,
        job.accused_node_id,
        job.challenger_node_id,
        job.created_ts_secs,
    );
    if expected != challenge_id {
        return Decision::Skip;
    }
    if job.accused_node_id == node_id {
        return Decision::Skip;
    }
    if job.receipt.ts_secs != job.receipt_ts_secs {
        return Decision::Skip;
    }
    if !FraudWindow::can_challenge(job.receipt_ts_secs, job.created_ts_secs)
        || !FraudWindow::can_challenge(job.receipt_ts_secs, now_ts_secs)
    {
        return Decision::Skip;
    }
    // Muestra: firma Ed25519 del receipt + hash de hoja RFC 6962.
    let leaf = leaf_hash(&job.receipt.canonical_bytes());
    if leaf != receipt_hash || !job.receipt.verify() {
        return Decision::Verdict(VerdictKind::MismatchUnattributed, u8::MAX);
    }
    // Prueba de inclusión en el log de transparencia contra el checkpoint firmado.
    let Some(bundle) = &job.inclusion else {
        return Decision::Verdict(VerdictKind::MismatchUnattributed, u8::MAX);
    };
    if !verify_inclusion(bundle, &job.receipt, leaf) {
        return Decision::Verdict(VerdictKind::MismatchUnattributed, u8::MAX);
    }
    Decision::Verdict(VerdictKind::Valid, 0)
}

fn http_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(5))
        .timeout(Duration::from_secs(20))
        .build()
}

fn authorization(cfg: &AuditorConfig) -> String {
    format!("Bearer {}", cfg.api_key)
}

fn fetch_jobs(agent: &ureq::Agent, cfg: &AuditorConfig) -> Result<Vec<AuditJob>, String> {
    let url = format!("{}/v1/audit/work", cfg.rich_url);
    let resp = agent
        .get(&url)
        .set("Authorization", &authorization(cfg))
        .call()
        .map_err(|e| format!("GET /v1/audit/work: {e}"))?;
    let body = resp
        .into_string()
        .map_err(|e| format!("leer respuesta de trabajos: {e}"))?;
    if body.len() > MAX_WORK_RESPONSE_BYTES {
        return Err("respuesta de /v1/audit/work excede el tope de bytes".into());
    }
    let parsed: WorkResponse =
        serde_json::from_str(&body).map_err(|e| format!("respuesta de trabajos inválida: {e}"))?;
    Ok(parsed.jobs)
}

enum SendOutcome {
    Accepted(serde_json::Value),
    Duplicate,
}

fn send_verdict(
    agent: &ureq::Agent,
    cfg: &AuditorConfig,
    verdict: &AuditVerdict,
) -> Result<SendOutcome, String> {
    let body = serde_json::json!({
        "challenge_id_hex": encode_hex(&verdict.challenge_id),
        "accused_node_id": verdict.accused_node_id,
        "auditor_node_id": verdict.auditor_node_id,
        "kind": verdict.kind as u8,
        "max_delta": verdict.max_delta,
        "ts_secs": verdict.ts_secs,
        "pubkey_hex": cfg.pubkey_hex(),
        "sig_hex": encode_hex(&verdict.sig),
    });
    let url = format!("{}/v1/audit/verdict", cfg.rich_url);
    match agent
        .post(&url)
        .set("Authorization", &authorization(cfg))
        .send_json(&body)
    {
        Ok(resp) => resp
            .into_json::<serde_json::Value>()
            .map(SendOutcome::Accepted)
            .map_err(|e| format!("respuesta de veredicto inválida: {e}")),
        Err(ureq::Error::Status(code, resp)) => {
            let text: String = resp
                .into_string()
                .unwrap_or_default()
                .chars()
                .take(200)
                .collect();
            if code == 400 && text.contains("duplicado") {
                Ok(SendOutcome::Duplicate)
            } else {
                Err(format!("POST /v1/audit/verdict: HTTP {code}: {text}"))
            }
        }
        Err(e) => Err(format!("POST /v1/audit/verdict: {e}")),
    }
}

fn run_once_at(cfg: &AuditorConfig, now_ts_secs: u64) -> Result<PassReport, String> {
    let agent = http_agent();
    let jobs = fetch_jobs(&agent, cfg)?;
    let mut report = PassReport {
        jobs_seen: jobs.len(),
        ..PassReport::default()
    };
    for job in jobs.iter().take(MAX_JOBS_PER_PASS) {
        match evaluate_job(job, cfg.node_id, now_ts_secs) {
            Decision::Skip => {
                report.skipped += 1;
            }
            Decision::Verdict(kind, max_delta) => {
                let Some(challenge_id) = decode_hex::<32>(&job.challenge_id_hex) else {
                    report.skipped += 1;
                    continue;
                };
                let verdict = AuditVerdict::sign(
                    challenge_id,
                    job.accused_node_id,
                    cfg.node_id,
                    kind,
                    max_delta,
                    now_ts_secs,
                    &cfg.signing_key,
                )
                .map_err(|e| format!("firmar veredicto: {e}"))?;
                match send_verdict(&agent, cfg, &verdict) {
                    Ok(SendOutcome::Accepted(resp)) => {
                        report.verdicts_sent += 1;
                        if kind == VerdictKind::Valid {
                            report.valid += 1;
                        } else {
                            report.invalid += 1;
                        }
                        if resp
                            .get("certificate_persisted")
                            .and_then(serde_json::Value::as_bool)
                            == Some(true)
                        {
                            report.certificates_persisted += 1;
                        }
                    }
                    Ok(SendOutcome::Duplicate) => {
                        report.skipped += 1;
                    }
                    Err(_) => {
                        report.errors += 1;
                    }
                }
            }
        }
    }
    Ok(report)
}

fn unix_now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Ejecuta una pasada del trabajador: pide trabajos, verifica cada receipt,
/// firma y envía los veredictos.
///
/// # Errors
/// Devuelve `Err` si falla la consulta de trabajos (`GET /v1/audit/work`) o la
/// firma local. Los errores HTTP por veredicto se cuentan en `errors`.
pub fn run_once(cfg: &AuditorConfig) -> Result<PassReport, String> {
    run_once_at(cfg, unix_now_secs())
}

/// Loop desatendido del auditor: repite [`run_once`] cada `interval_secs`.
/// Los errores de red se registran en stderr y se reintenta en la siguiente
/// pasada (nunca aborta el proceso por un fallo transitorio).
pub fn run_forever(cfg: &AuditorConfig) -> ! {
    let interval = cfg.interval_secs.max(1);
    loop {
        match run_once(cfg) {
            Ok(r) => eprintln!(
                "moev auditor node={}: jobs={} verdicts={} valid={} invalid={} skipped={} errors={} certificates={}",
                cfg.node_id,
                r.jobs_seen,
                r.verdicts_sent,
                r.valid,
                r.invalid,
                r.skipped,
                r.errors,
                r.certificates_persisted
            ),
            Err(e) => eprintln!("moev auditor node={}: error: {e}", cfg.node_id),
        }
        std::thread::sleep(Duration::from_secs(interval));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ReceiptSigner;

    fn job_for_valid_receipt(now: u64) -> AuditJob {
        let signer = ReceiptSigner::from_seed([0x31; 32]);
        let rcpt = signer
            .try_issue("tiny", "hola", &["ok".to_string()], 1, 1, now)
            .expect("receipt");
        let receipt_hash = leaf_hash(&rcpt.canonical_bytes());
        let bundle = signer
            .inclusion_proof(&rcpt.receipt_id, None, now)
            .expect("proof")
            .expect("bundle");
        let challenger = moev_core::audit::SAMPLING_CHALLENGER_ID;
        let cid = challenge_id_for(receipt_hash, 1, challenger, rcpt.ts_secs);
        AuditJob {
            challenge_id_hex: encode_hex(&cid),
            receipt_hash_hex: encode_hex(&receipt_hash),
            accused_node_id: 1,
            challenger_node_id: challenger,
            receipt_ts_secs: rcpt.ts_secs,
            created_ts_secs: rcpt.ts_secs,
            receipt: rcpt,
            inclusion: Some(bundle),
        }
    }

    #[test]
    fn evaluate_job_valido_tamper_y_auto_auditoria() {
        let now = 1_700_000_000_u64;
        let job = job_for_valid_receipt(now);
        assert!(matches!(
            evaluate_job(&job, 2, now + 5),
            Decision::Verdict(VerdictKind::Valid, 0)
        ));

        // Auto-auditoría: el acusado no puede firmar veredicto.
        assert!(matches!(evaluate_job(&job, 1, now + 5), Decision::Skip));

        // Receipt manipulado (cu_used_milli cambia): hash/firma no cuadran.
        let mut tampered = job.clone();
        tampered.receipt.cu_used_milli += 1;
        assert!(matches!(
            evaluate_job(&tampered, 2, now + 5),
            Decision::Verdict(VerdictKind::MismatchUnattributed, u8::MAX)
        ));

        // Prueba de inclusión alterada (camino o raíz): no es Valid.
        let mut bad_proof = job.clone();
        if let Some(bundle) = bad_proof.inclusion.as_mut() {
            bundle.audit_path.push(encode_hex(&[0xAA; 32]));
        }
        assert!(matches!(
            evaluate_job(&bad_proof, 2, now + 5),
            Decision::Verdict(VerdictKind::MismatchUnattributed, u8::MAX)
        ));
        let mut no_proof = job.clone();
        no_proof.inclusion = None;
        assert!(matches!(
            evaluate_job(&no_proof, 2, now + 5),
            Decision::Verdict(VerdictKind::MismatchUnattributed, u8::MAX)
        ));

        // challenge_id incoherente: se salta sin firmar.
        let mut bad_cid = job.clone();
        bad_cid.challenge_id_hex = encode_hex(&[0x11; 32]);
        assert!(matches!(evaluate_job(&bad_cid, 2, now + 5), Decision::Skip));

        // Fuera de la ventana de 24 h: se salta.
        assert!(matches!(
            evaluate_job(&job, 2, now + moev_core::audit::T_FRAUDE_SECS + 1),
            Decision::Skip
        ));
    }

    #[test]
    fn validate_rich_url_loopback_https_y_rechazos() {
        assert_eq!(
            validate_rich_url("http://127.0.0.1:8787/").expect("loopback"),
            "http://127.0.0.1:8787"
        );
        assert_eq!(
            validate_rich_url("https://rich.example.org").expect("https"),
            "https://rich.example.org"
        );
        assert_eq!(
            validate_rich_url("http://localhost:8787").expect("localhost"),
            "http://localhost:8787"
        );
        for bad in [
            "",
            "ftp://127.0.0.1",
            "http://example.com:8787",
            "http://10.0.0.5:8787",
            "https://user:pw@rich.example.org",
            "https://rich.example.org?x=1",
            "https://rich.example.org/#frag",
            "http://[::1",
        ] {
            assert!(validate_rich_url(bad).is_err(), "debió rechazar {bad:?}");
        }
    }
}
