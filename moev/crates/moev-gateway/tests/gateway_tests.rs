//! Tests de integración del gateway (F0+F1+B8+B13) — el contrato que revisa
//! el operador antes de meter la UI (F2):
//! - auth: sin key → 401; key inválida → 401; esquema distinto de Bearer → 401.
//! - `/health` sin auth → 200 (anuncia `quota_mode`).
//! - `/v1/models` con key → 200 con los modelos del nodo.
//! - rate limit → 429 + `Retry-After`.
//! - cuota: estimación > saldo → 429 `insufficient_quota`; cargo REAL por
//!   tokens generados vía `moev_core::credit`; B8: el saldo PERSISTE tras
//!   reinicio vía `SessionLog` y un ledger corrupto RECHAZA el arranque.
//! - backend ausente → 503; B13 streaming → SSE válido que cierra con
//!   `[DONE]`; sin backend en streaming → 503; modelo desconocido → 404.
//! - config: secretos en TOML → rechazo fail-closed; bind no-loopback → rechazo.
//! - keys volátiles: nada se persiste en filesystem.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use moev_gateway::auth::{self, AuthService, VolatileKeyStore};
use moev_gateway::backend::{BackendOutput, ChatRequest, InferenceBackend, StreamChunk};
use moev_gateway::bridge::{QuotaReader, SessionLogQuota, VolatileQuota};
use moev_gateway::config::{GatewayConfig, QuotaMode};
use moev_gateway::ratelimit::RateLimiter;
use moev_gateway::routes::AppState;
use moev_gateway::{build_router, GatewayError};
use std::sync::Arc;
use tower::ServiceExt;

/// Backend falso para tests: responde 100 tokens siempre.
struct FakeBackend {
    tokens: u64,
}
impl InferenceBackend for FakeBackend {
    fn complete(&self, _req: &ChatRequest, _cap: u32) -> Result<BackendOutput, GatewayError> {
        Ok(BackendOutput {
            text: "ok motor".into(),
            tokens_generated: self.tokens,
            prompt_tokens: None,
        })
    }
    // No es una condición de operación: ningún test de este fichero streamea
    // con FakeBackend (el doble de streaming es FakeStreamBackend).
    fn stream(
        &self,
        _req: &ChatRequest,
        _cap: u32,
    ) -> Result<Box<dyn Iterator<Item = Result<StreamChunk, GatewayError>> + Send>, GatewayError>
    {
        Err(GatewayError::StreamingNoSoportado)
    }
}

/// Backend falso de streaming (B13 + iter-46): entrega los chunks indicados y
/// opcionalmente el conteo real total (`StreamChunk::Usage`) al final.
struct FakeStreamBackend {
    chunks: Vec<&'static str>,
    tokens: u64,
}
impl InferenceBackend for FakeStreamBackend {
    fn complete(&self, _req: &ChatRequest, _cap: u32) -> Result<BackendOutput, GatewayError> {
        Ok(BackendOutput {
            text: self.chunks.concat(),
            tokens_generated: self.tokens,
            prompt_tokens: None,
        })
    }
    fn stream(
        &self,
        _req: &ChatRequest,
        _cap: u32,
    ) -> Result<Box<dyn Iterator<Item = Result<StreamChunk, GatewayError>> + Send>, GatewayError>
    {
        let deltas = self
            .chunks
            .clone()
            .into_iter()
            .map(|c| Ok(StreamChunk::Delta(c.to_string())));
        let usage = (self.tokens > 0).then_some(Ok(StreamChunk::Usage {
            tokens_generated: self.tokens,
            prompt_tokens: None,
        }));
        Ok(Box::new(deltas.chain(usage)))
    }
}

fn state(initial_milli: u64, per_min: u32, backend: Arc<dyn InferenceBackend>) -> AppState {
    let cfg = GatewayConfig {
        models: vec!["tiny".into(), "standard".into()],
        rate_limit_per_min: per_min,
        quota_initial_milli: initial_milli,
        volatile_keys: true,
        ..GatewayConfig::default()
    };
    AppState {
        auth: Arc::new(AuthService::new(Arc::new(VolatileKeyStore::default())).unwrap()),
        config: Arc::new(cfg),
        quota: Arc::new(VolatileQuota::new(initial_milli)),
        backend,
        limiter: Arc::new(RateLimiter::new(per_min)),
        receipts: Arc::new(moev_gateway::ReceiptSigner::from_seed([0x11; 32])),
        stream_sem: Arc::new(tokio::sync::Semaphore::new(
            moev_gateway::routes::MAX_CONCURRENT_STREAMS,
        )),
        metrics: Arc::new(moev_gateway::metrics::GatewayMetrics::default()),
        beacon: Arc::new(moev_gateway::beacon::BeaconState::default()),
    }
}

fn app(st: AppState) -> Router {
    build_router(st)
}

fn generar_key(st: &AppState) -> String {
    st.auth.generate_and_store().unwrap()
}

fn req_get(uri: &str, key: Option<&str>) -> Request<Body> {
    let mut b = Request::builder().uri(uri);
    if let Some(k) = key {
        b = b.header("authorization", format!("Bearer {k}"));
    }
    b.body(Body::empty()).unwrap()
}

fn req_post(uri: &str, key: &str, body: &serde_json::Value) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(uri)
        .header("authorization", format!("Bearer {key}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn body_json(res: axum::response::Response) -> serde_json::Value {
    let bytes = axum::body::to_bytes(res.into_body(), 1_048_576)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

/// Extrae los payloads `data:` de un cuerpo SSE (eventos separados por
/// `\n\n`), en orden.
async fn sse_body(res: axum::response::Response) -> Vec<String> {
    let bytes = axum::body::to_bytes(res.into_body(), 1_048_576)
        .await
        .unwrap();
    String::from_utf8(bytes.to_vec())
        .unwrap()
        .split("\n\n")
        .filter(|s| !s.trim().is_empty())
        .filter_map(|s| s.strip_prefix("data: ").map(String::from))
        .collect()
}

#[tokio::test]
async fn health_sin_auth_200() {
    let st = state(1_000, 60, Arc::new(moev_gateway::backend::DisabledBackend));
    let res = app(st).oneshot(req_get("/health", None)).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let v = body_json(res).await;
    assert_eq!(v["status"], "ok");
    assert_eq!(v["version"], "iter-97");
    assert_eq!(v["receipt_pubkey"].as_str().map(str::len), Some(64));
    assert_eq!(v["quota_mode"], "session-log");
    assert_eq!(v["chat_template"], "llama-server");
    assert_eq!(v["chat_output"], "raw");
    assert_eq!(v["reasoning_effort"], serde_json::Value::Null);
    assert_eq!(v["enable_thinking"], serde_json::Value::Null);
    assert_eq!(v["economics_spec"], "ADR-023");
    assert_eq!(v["resource_unit"], "resource-hour");
    assert_eq!(v["base_mcu_per_rh"], 14_400);
    assert_eq!(v["fee_total_mille"], 50);
    assert_eq!(v["hardware_class"], "worker-8gb");
    assert_eq!(v["tee_tier_a"], false);
    assert_eq!(v["active_nodes"], 1);
    assert_eq!(v["cluster_rh_per_hour_mille"], 1_500);
}

#[test]
fn config_adr023_cluster_fields_y_validacion_fail_closed() {
    let ok = moev_gateway::GatewayConfig::load_from_str(
        r#"
hardware_class = "worker-16gb-vram8"
tee_tier_a = true
cluster_id = "cluster-alpha-01"
cluster_active_nodes = 9
cluster_rh_per_hour_mille = 13000
"#,
    )
    .expect("config válida");
    assert_eq!(
        ok.hardware_class,
        moev_core::credit::HardwareClass::Worker16GBVram8
    );
    assert!(ok.tee_tier_a);
    assert_eq!(ok.cluster_active_nodes, 9);
    assert_eq!(ok.cluster_rh_per_hour_mille, Some(13_000));

    assert!(moev_gateway::GatewayConfig::load_from_str(r#"hardware_class = "gpu-h100""#).is_err());
    assert!(moev_gateway::GatewayConfig::load_from_str("cluster_active_nodes = 0").is_err());
    assert!(moev_gateway::GatewayConfig::load_from_str(r#"cluster_id = "   ""#).is_err());
    assert!(moev_gateway::GatewayConfig::load_from_str("cluster_rh_per_hour_mille = 0").is_err());
}

#[tokio::test]
async fn cluster_header_x_cluster_id_y_kind3_en_gateway() {
    let dir = std::env::temp_dir().join(format!("moev-gw-clcr-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let log_path = dir.join("cluster-gw.moevlog");
    let _ = std::fs::remove_file(&log_path);

    let cfg = moev_gateway::GatewayConfig {
        models: vec!["gpt-oss-20b".into(), "standard".into()],
        volatile_keys: true,
        quota_mode: moev_gateway::QuotaMode::SessionLog,
        quota_log_path: log_path.clone(),
        quota_initial_milli: 100_000,
        cluster_active_nodes: 3, // 1 coord + 2 workers
        hardware_class: moev_core::credit::HardwareClass::Worker8GB,
        ..moev_gateway::GatewayConfig::default()
    };
    let quota = Arc::new(
        moev_gateway::SessionLogQuota::open(&log_path, cfg.quota_initial_milli).expect("quota"),
    );
    let auth = Arc::new(
        moev_gateway::AuthService::new(Arc::new(moev_gateway::VolatileKeyStore::default()))
            .unwrap(),
    );
    let key = auth.generate_and_store().unwrap();
    let st = moev_gateway::AppState {
        auth,
        config: Arc::new(cfg),
        quota: Arc::clone(&quota) as Arc<dyn moev_gateway::QuotaReader>,
        backend: Arc::new(FakeBackend { tokens: 100 }),
        limiter: Arc::new(moev_gateway::ratelimit::RateLimiter::new(60)),
        receipts: Arc::new(moev_gateway::ReceiptSigner::from_seed([0x56; 32])),
        stream_sem: Arc::new(tokio::sync::Semaphore::new(
            moev_gateway::routes::MAX_CONCURRENT_STREAMS,
        )),
        metrics: Arc::new(moev_gateway::metrics::GatewayMetrics::default()),
        beacon: Arc::new(moev_gateway::beacon::BeaconState::default()),
    };
    let router = app(st);

    // Header X-Cluster-Id inválido → 400 JSON OpenAI.
    let bad = axum::http::Request::builder()
        .method("POST")
        .uri("/v1/chat/completions")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {key}"))
        .header("x-cluster-id", "bad id/with spaces!")
        .body(axum::body::Body::from(
            r#"{"model":"gpt-oss-20b","messages":[{"role":"user","content":"hi"}],"max_tokens":16}"#,
        ))
        .unwrap();
    let bad_res = router.clone().oneshot(bad).await.unwrap();
    assert_eq!(bad_res.status(), StatusCode::BAD_REQUEST);

    // Header válido → 200 con cluster_id y registro kind=3 CLCR1 válido en SessionLog.
    let good = axum::http::Request::builder()
        .method("POST")
        .uri("/v1/chat/completions")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {key}"))
        .header("x-cluster-id", "cluster-rpc-2w")
        .body(axum::body::Body::from(
            r#"{"model":"gpt-oss-20b","messages":[{"role":"user","content":"hi"}],"max_tokens":128}"#,
        ))
        .unwrap();
    let good_res = router.clone().oneshot(good).await.unwrap();
    assert_eq!(good_res.status(), StatusCode::OK);
    let body = body_json(good_res).await;
    assert_eq!(body["cluster_id"], "cluster-rpc-2w");
    assert_eq!(body["usage"]["cu_used_milli"], 100);

    let recs = quota.cluster_credit_records();
    assert_eq!(recs.len(), 1);
    let decoded = moev_core::cluster::ClusterCreditRecord::decode_strict(&recs[0]).expect("CLCR1");
    assert_eq!(decoded.gross_milli, 100);
    assert_eq!(decoded.participants.len(), 3);
    assert_eq!(
        decoded.fee_milli
            + decoded.dust_milli
            + decoded.participants.iter().map(|p| p.3).sum::<u64>(),
        100
    );
    // Sin header → compatibilidad single-node intacta (no escribe kind=3 adicional).
    let single = axum::http::Request::builder()
        .method("POST")
        .uri("/v1/chat/completions")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {key}"))
        .body(axum::body::Body::from(
            r#"{"model":"gpt-oss-20b","messages":[{"role":"user","content":"hi"}],"max_tokens":128}"#,
        ))
        .unwrap();
    let single_res = router.oneshot(single).await.unwrap();
    assert_eq!(single_res.status(), StatusCode::OK);
    let single_body = body_json(single_res).await;
    assert!(single_body.get("cluster_id").is_none());
    assert_eq!(quota.cluster_credit_records().len(), 1);
    // Reabrir SessionLog: saldo exacto (kind=3 no altera suma de aporte/consumo).
    drop(quota);
    let reopened = moev_gateway::SessionLogQuota::open(&log_path, 100_000).expect("reopen");
    assert_eq!(reopened.snapshot().saldo_milli, 99_800);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn models_sin_auth_401() {
    let st = state(1_000, 60, Arc::new(moev_gateway::backend::DisabledBackend));
    let res = app(st).oneshot(req_get("/v1/models", None)).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let v = body_json(res).await;
    assert_eq!(v["error"]["code"], "invalid_api_key");
}

#[tokio::test]
async fn auth_key_invalida_401() {
    let st = state(1_000, 60, Arc::new(moev_gateway::backend::DisabledBackend));
    let res = app(st)
        .oneshot(req_get("/v1/models", Some("sk-moev-invalida")))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn auth_esquema_no_bearer_401() {
    let st = state(1_000, 60, Arc::new(moev_gateway::backend::DisabledBackend));
    let mut r = req_get("/v1/models", None);
    r.headers_mut()
        .insert("authorization", "Basic c2VjcmV0".parse().unwrap());
    let res = app(st).oneshot(r).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn models_con_auth_200_y_formato_key() {
    let st = state(1_000, 60, Arc::new(moev_gateway::backend::DisabledBackend));
    let key = generar_key(&st);
    assert!(key.starts_with("sk-moev-"));
    assert_eq!(key.len(), 8 + 43, "32 B → 43 chars base64url sin padding");
    let res = app(st)
        .oneshot(req_get("/v1/models", Some(&key)))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let v = body_json(res).await;
    assert_eq!(v["object"], "list");
    let ids: Vec<&str> = v["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["tiny", "standard"]);
}

#[tokio::test]
async fn rate_limit_429_y_retry_after() {
    let st = state(1_000, 1, Arc::new(moev_gateway::backend::DisabledBackend));
    let key = generar_key(&st);
    let router = app(st);
    let primera = router
        .clone()
        .oneshot(req_get("/v1/models", Some(&key)))
        .await
        .unwrap();
    assert_eq!(primera.status(), StatusCode::OK);
    let segunda = router
        .oneshot(req_get("/v1/models", Some(&key)))
        .await
        .unwrap();
    assert_eq!(segunda.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(segunda.headers().get("retry-after").is_some());
    let v = body_json(segunda).await;
    assert_eq!(v["error"]["code"], "rate_limit_exceeded");
}

#[tokio::test]
async fn chat_backend_no_configurado_503() {
    let st = state(
        1_000_000,
        60,
        Arc::new(moev_gateway::backend::DisabledBackend),
    );
    let key = generar_key(&st);
    let body = serde_json::json!({
        "model": "tiny",
        "messages": [{"role": "user", "content": "hola"}],
    });
    let res = app(st)
        .oneshot(req_post("/v1/chat/completions", &key, &body))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    let v = body_json(res).await;
    assert_eq!(v["error"]["code"], "backend_unavailable");
}

#[tokio::test]
async fn chat_stream_devuelve_sse_valido() {
    let st = state(
        1_000_000,
        60,
        Arc::new(FakeStreamBackend {
            chunks: vec!["Hola", " mundo"],
            tokens: 9,
        }),
    );
    let key = generar_key(&st);
    let body = serde_json::json!({
        "model": "tiny",
        "messages": [{"role": "user", "content": "hola"}],
        "stream": true,
    });
    let res = app(st)
        .oneshot(req_post("/v1/chat/completions", &key, &body))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let ct = res
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap()
        .to_string();
    assert!(ct.starts_with("text/event-stream"), "content-type: {ct}");
    let events = sse_body(res).await;
    assert_eq!(
        events.last().expect("cierre"),
        "[DONE]",
        "el stream cierra con data: [DONE]"
    );
    assert!(events.len() >= 2, "deltas + cierre: {events:?}");
    let mut text = String::new();
    for ev in &events[..events.len() - 1] {
        let v: serde_json::Value = serde_json::from_str(ev).expect("evento JSON válido");
        assert_eq!(v["object"], "chat.completion.chunk");
        assert_eq!(v["model"], "tiny");
        if let Some(c) = v["choices"][0]["delta"]["content"].as_str() {
            text.push_str(c);
        }
    }
    assert_eq!(text, "Hola mundo");
}

#[tokio::test]
async fn chat_stream_cierra_con_done() {
    let st = state(
        1_000_000,
        60,
        Arc::new(FakeStreamBackend {
            chunks: vec!["a", "b", "c"],
            tokens: 3,
        }),
    );
    let key = generar_key(&st);
    let body = serde_json::json!({
        "model": "tiny",
        "messages": [{"role": "user", "content": "hola"}],
        "stream": true,
    });
    let res = app(st)
        .oneshot(req_post("/v1/chat/completions", &key, &body))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let events = sse_body(res).await;
    assert_eq!(
        events.last().expect("último evento"),
        "[DONE]",
        "el stream cierra con data: [DONE]"
    );
    // El penúltimo es el chunk final con finish_reason=stop.
    let fin: serde_json::Value = serde_json::from_str(&events[events.len() - 2]).unwrap();
    assert_eq!(fin["choices"][0]["finish_reason"], "stop");
    assert!(fin["choices"][0]["delta"]["content"].is_null());
}

#[tokio::test]
async fn chat_stream_sin_backend_devuelve_503() {
    let st = state(
        1_000_000,
        60,
        Arc::new(moev_gateway::backend::DisabledBackend),
    );
    let key = generar_key(&st);
    let body = serde_json::json!({
        "model": "tiny",
        "messages": [{"role": "user", "content": "hola"}],
        "stream": true,
    });
    let res = app(st)
        .oneshot(req_post("/v1/chat/completions", &key, &body))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    let v = body_json(res).await;
    assert_eq!(v["error"]["code"], "backend_unavailable");
}

// ─── B8: cuota persistente sobre el ledger de sesión ────────────────────

#[tokio::test]
async fn gateway_quota_persiste_tras_reinicio() {
    let dir = std::env::temp_dir().join(format!("moev-gw-b8-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("tmp dir");
    let log_path = dir.join("session.moevlog");
    let _ = std::fs::remove_file(&log_path);

    let st = AppState {
        auth: Arc::new(AuthService::new(Arc::new(VolatileKeyStore::default())).unwrap()),
        config: Arc::new(GatewayConfig {
            models: vec!["tiny".into()],
            volatile_keys: true,
            quota_mode: QuotaMode::SessionLog,
            quota_log_path: log_path.clone(),
            ..GatewayConfig::default()
        }),
        quota: Arc::new(SessionLogQuota::open(&log_path, 1_000_000).unwrap()),
        backend: Arc::new(FakeBackend { tokens: 100 }),
        limiter: Arc::new(RateLimiter::new(60)),
        receipts: Arc::new(moev_gateway::ReceiptSigner::from_seed([0x12; 32])),
        stream_sem: Arc::new(tokio::sync::Semaphore::new(
            moev_gateway::routes::MAX_CONCURRENT_STREAMS,
        )),
        metrics: Arc::new(moev_gateway::metrics::GatewayMetrics::default()),
        beacon: Arc::new(moev_gateway::beacon::BeaconState::default()),
    };
    let key = generar_key(&st);
    let body = serde_json::json!({
        "model": "tiny",
        "messages": [{"role": "user", "content": "hola"}],
    });
    let router = build_router(st);
    for _ in 0..3 {
        let res = router
            .clone()
            .oneshot(req_post("/v1/chat/completions", &key, &body))
            .await
            .unwrap();
        assert_eq!(
            res.status(),
            StatusCode::OK,
            "cuerpo del error: {:?}",
            body_json(res).await
        );
    }
    // «Cierra»: el router y su estado se sueltan; el ledger queda en disco.
    drop(router);

    // «Arranca de nuevo»: el saldo se reconstruye EXCLUSIVAMENTE desde los
    // registros del ledger.
    let st2 = SessionLogQuota::open(&log_path, 1_000_000).unwrap();
    let snap = st2.snapshot();
    // 3 peticiones × 100 tokens × tiny (M8B, w=0,4) = 3 × 40 = 120 mCU.
    assert_eq!(
        snap.consumo_milli, 120,
        "Σ cu_consumido = 3 * (tokens * w / 1000)"
    );
    // Un reinicio NUNCA re-aporta: el aporte sale de los registros (uno solo).
    assert_eq!(snap.aporte_milli, 1_000_000);
    assert_eq!(snap.saldo_milli, 999_880);
    assert!(st2.is_persistent(), "session-log es persistente");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn gateway_quota_session_log_corrupto_se_rechaza() {
    // Directorio PROPIO (los tests corren en paralelo: no compartir tmp con
    // `gateway_quota_persiste_tras_reinicio`, que elimina su dir al final).
    let dir = std::env::temp_dir().join(format!("moev-gw-b8-corrupto-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("tmp dir");
    let log_path = dir.join("corrupto.moevlog");
    let _ = std::fs::remove_file(&log_path);
    {
        let q = SessionLogQuota::open(&log_path, 500_000).expect("ledger sano");
        let _ = q.consume_tokens(10, 4);
    } // drop → los registros están en disco (append+sync por registro)

    // Corromper UN byte del primer registro (dentro del payload, tras la
    // cabecera [len u32][crc u32] de 8 B): el CRC deja de cuadrar.
    let mut bytes = std::fs::read(&log_path).expect("leer ledger");
    assert!(bytes.len() > 16, "cabecera + al menos un registro");
    bytes[16] ^= 0xFF;
    std::fs::write(&log_path, &bytes).expect("escribir ledger corrupto");

    let err = SessionLogQuota::open(&log_path, 500_000)
        .expect_err("un ledger corrupto NO arranca (fail-closed)");
    assert!(
        matches!(err, GatewayError::Storage(ref w) if w.contains("crc inválido")),
        "error esperado Storage(\"crc inválido\"), obtenido: {err}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn chat_model_desconocido_404() {
    let st = state(1_000_000, 60, Arc::new(FakeBackend { tokens: 10 }));
    let key = generar_key(&st);
    let body = serde_json::json!({
        "model": "supermodelo",
        "messages": [{"role": "user", "content": "hola"}],
    });
    let res = app(st)
        .oneshot(req_post("/v1/chat/completions", &key, &body))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let v = body_json(res).await;
    assert_eq!(v["error"]["code"], "model_not_found");
}

#[tokio::test]
async fn chat_fluye_y_descuenta_cu_real() {
    // FakeBackend devuelve 100 tokens → tiny = M8B (w=0,4) → 100*400/1000 = 40 mCU.
    let st = state(1_000_000, 60, Arc::new(FakeBackend { tokens: 100 }));
    let key = generar_key(&st);
    let body = serde_json::json!({
        "model": "tiny",
        "messages": [{"role": "user", "content": "hola"}],
        "max_tokens": 256,
    });
    let res = app(st)
        .oneshot(req_post("/v1/chat/completions", &key, &body))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let v = body_json(res).await;
    assert_eq!(v["choices"][0]["message"]["content"], "ok motor");
    assert_eq!(v["usage"]["cu_used_milli"], 40);
    assert_eq!(v["usage"]["saldo_milli"], 999_960);
    assert_eq!(v["usage"]["completion_tokens"], 100);
}

#[tokio::test]
async fn cuota_agotada_429_insufficient_quota() {
    // initial 10 mCU; estimación de 256 tokens tiny = 102 mCU > saldo.
    let st = state(10, 60, Arc::new(FakeBackend { tokens: 100 }));
    let key = generar_key(&st);
    let body = serde_json::json!({
        "model": "tiny",
        "messages": [{"role": "user", "content": "hola"}],
    });
    let res = app(st)
        .oneshot(req_post("/v1/chat/completions", &key, &body))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
    let v = body_json(res).await;
    assert_eq!(v["error"]["code"], "insufficient_quota");
}

#[tokio::test]
async fn message_fluye_y_reporta_saldo() {
    let st = state(500_000, 60, Arc::new(FakeBackend { tokens: 50 }));
    let key = generar_key(&st);
    let body = serde_json::json!({
        "model": "standard",
        "prompt": "hola",
        "session_id": "sesion-prueba",
    });
    let res = app(st)
        .oneshot(req_post("/message", &key, &body))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let v = body_json(res).await;
    assert_eq!(v["text"], "ok motor");
    assert!(v["receipt_id"]
        .as_str()
        .is_some_and(|s| s.starts_with("rcpt-")));
    let rcpt: moev_gateway::SignedReceipt = serde_json::from_value(v["receipt"].clone()).unwrap();
    assert!(rcpt.verify());
    // standard = M20B (w=1,0) → 50*1000/1000 = 50 mCU.
    assert_eq!(v["cu_used_milli"], 50);
    assert_eq!(v["saldo_milli"], 499_950);
}

#[test]
fn config_rechaza_secretos_en_toml() {
    let raw = r#"
        port = 8787
        api_key = "sk-moev-nunca"
    "#;
    let err = GatewayConfig::load_from_str(raw).unwrap_err();
    assert!(format!("{err}").contains("clave de secreto"));
}

#[test]
fn config_rechaza_bind_no_loopback_sin_flag() {
    let raw = "bind = \"0.0.0.0\"\n";
    let err = GatewayConfig::load_from_str(raw).unwrap_err();
    assert!(format!("{err}").contains("allow_remote_bind"));
    // Con la bandera explícita pasa la validación.
    let raw_ok = "bind = \"0.0.0.0\"\nallow_remote_bind = true\n";
    assert!(GatewayConfig::load_from_str(raw_ok).is_ok());
}

#[test]
fn config_default_es_loopback_8787() {
    let c = GatewayConfig::default();
    assert!(c.bind.is_loopback());
    assert_eq!(c.port, 8787);
    assert!(!c.volatile_keys);
    assert!(c.backend_url.is_none());
    // B8: el default de producción es cuota PERSISTENTE sobre session-log.
    assert_eq!(c.quota_mode, QuotaMode::SessionLog);
    assert!(!c.quota_log_path.as_os_str().is_empty());
}

#[test]
fn volatile_store_no_persiste() {
    // Un almacén NUEVO (proceso limpio) no ve keys generadas antes: nada
    // cruzó el filesystem (el keychain sí lo haría).
    let st_a = AuthService::new(Arc::new(VolatileKeyStore::default())).unwrap();
    let key = st_a.generate_and_store().unwrap();
    assert!(st_a.verify(&key).is_ok());

    let st_b = AuthService::new(Arc::new(VolatileKeyStore::default())).unwrap();
    assert!(
        st_b.ids().is_empty(),
        "el almacén volátil no debe persistir nada entre instancias"
    );
    assert!(matches!(
        auth::strip_bearer("Basic x"),
        Err(GatewayError::Auth)
    ));
}

#[test]
fn rotate_invalida_la_anterior() {
    let st = AuthService::new(Arc::new(VolatileKeyStore::default())).unwrap();
    let k1 = st.generate_and_store().unwrap();
    assert!(st.verify(&k1).is_ok());
    let k2 = st.rotate().unwrap();
    assert!(st.verify(&k2).is_ok());
    assert!(
        matches!(st.verify(&k1), Err(GatewayError::Auth)),
        "la anterior quedó invalidada"
    );
    assert_eq!(st.ids().len(), 1);
}

#[tokio::test]
async fn chat_campos_openai_desconocidos_ignorados() {
    // P6 (revisión): los clientes OpenAI reales (Continue, Cursor, Cline,
    // Aider) envían n/top_p/stop/penalties — se ACEPTAN y se IGNORAN
    // (serde ignora campos desconocidos por defecto). Solo `stream: true`
    // se rechaza con 501 explícito.
    let st = state(1_000_000, 60, Arc::new(FakeBackend { tokens: 10 }));
    let key = generar_key(&st);
    let body = serde_json::json!({
        "model": "tiny",
        "messages": [{"role": "user", "content": "hola"}],
        "n": 1,
        "top_p": 0.9,
        "stop": ["\n"],
        "presence_penalty": 0.1,
        "frequency_penalty": 0.1,
        "max_tokens": 64,
    });
    let res = app(st)
        .oneshot(req_post("/v1/chat/completions", &key, &body))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let v = body_json(res).await;
    assert_eq!(v["choices"][0]["message"]["content"], "ok motor");
}

#[test]
fn audit_line_sin_secretos() {
    // P5 (revisión): la línea de auditoría nunca contiene la key cruda ni
    // la cabecera Authorization en claro; key_id es un digest corto.
    let l = moev_gateway::audit::audit_line(
        "POST",
        "/v1/chat/completions",
        200,
        42,
        Some("Bearer sk-moev-secreta-supersecreta"),
    );
    assert!(
        !l.contains("sk-moev-secreta"),
        "la key cruda NO sale en el log: {l}"
    );
    assert!(!l.contains("Bearer"), "el esquema NO sale en el log: {l}");
    for campo in [
        "\"method\":\"POST\"",
        "\"path\":\"/v1/chat/completions\"",
        "\"status\":200",
        "\"dur_ms\":42",
        "\"key_id\":\"",
    ] {
        assert!(l.contains(campo), "falta {campo} en {l}");
    }
    let sin_auth = moev_gateway::audit::audit_line("GET", "/health", 200, 1, None);
    assert!(sin_auth.contains("\"key_id\":\"-\""));
    // FE-25: key_id debe coincidir con auth::KeyId (SHA-256 de la key cruda sin "Bearer ").
    let parsed: serde_json::Value = serde_json::from_str(&l).unwrap();
    let expected_kid =
        moev_gateway::auth::key_id_of(&moev_gateway::auth::digest("sk-moev-secreta-supersecreta"));
    assert_eq!(parsed["key_id"].as_str(), Some(expected_kid.as_str()));
}

#[test]
fn config_rechaza_imds_y_unspecified_backend_url() {
    for bad_url in [
        "http://169.254.169.254/latest/meta-data",
        "http://169.254.0.1:8080",
        "http://[::ffff:169.254.169.254]:8080",
        "http://0.0.0.0:8080",
        "http://[::]:8080",
    ] {
        let raw = format!("backend_url = \"{bad_url}\"\n");
        assert!(
            GatewayConfig::load_from_str(&raw).is_err(),
            "debe bloquear backend_url={bad_url}"
        );
    }
    let ok = GatewayConfig::load_from_str("backend_url = \"http://127.0.0.1:8080\"\n");
    assert!(ok.is_ok());
}

#[tokio::test]
async fn metrics_openmetrics_normaliza_rutas_y_message_rechaza_vacio() {
    let st = state(1_000_000, 60, Arc::new(FakeBackend { tokens: 5 }));
    let key = generar_key(&st);
    let router = app(st);
    let _ = router
        .clone()
        .oneshot(req_get("/health", None))
        .await
        .unwrap();
    let _ = router
        .clone()
        .oneshot(req_get("/ruta-arbitraria-abc-123", Some(&key)))
        .await
        .unwrap();
    let bad_msg = req_post(
        "/message",
        &key,
        &serde_json::json!({"model": "tiny", "prompt": "   "}),
    );
    assert_eq!(
        router.clone().oneshot(bad_msg).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );
    let mres = router
        .oneshot(req_get("/metrics", Some(&key)))
        .await
        .unwrap();
    assert_eq!(mres.status(), StatusCode::OK);
    let ctype = mres
        .headers()
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(ctype.contains("application/openmetrics-text"));
    let body = String::from_utf8(
        axum::body::to_bytes(mres.into_body(), 1_048_576)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(body.contains("path=\"/health\""));
    assert!(body.contains("path=\"<unmatched>\""));
    assert!(!body.contains("abc-123"));
    assert!(body.ends_with("# EOF\n"));
}

#[test]
fn receipt_signer_reserve_slot_bloquea_toctou_fe01() {
    let signer = Arc::new(moev_gateway::ReceiptSigner::from_seed_with_cap(
        [0x33; 32], 1,
    ));
    let slot = signer.reserve_slot().expect("primer slot");
    assert!(signer.is_log_capped());
    assert!(signer.reserve_slot().is_err());
    drop(slot);
    assert!(!signer.is_log_capped());
    let slot2 = signer.reserve_slot().expect("slot liberado tras drop");
    let rcpt = signer
        .try_issue_with_slot(slot2, "tiny", "p", &["ok".into()], 1, 1, 1_700_000_000)
        .expect("emisión con slot");
    assert!(rcpt.verify());
    assert!(signer.is_log_capped());
    assert!(signer.reserve_slot().is_err());
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn audit_endpoints_challenge_verdict_kind4_y_negativos() {
    use ed25519_dalek::SigningKey;
    use moev_core::audit::{
        AuditChallenge, AuditEventRecord, AuditVerdict, VerdictKind, T_FRAUDE_SECS,
    };
    use moev_gateway::receipts::encode_hex;

    let dir = std::env::temp_dir().join(format!("moev-gw-audit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("tmp dir");
    let log_path = dir.join("session.moevlog");
    let quota = Arc::new(SessionLogQuota::open(&log_path, 1_000_000).expect("quota"));
    let cfg = GatewayConfig {
        models: vec!["tiny".into()],
        volatile_keys: true,
        quota_mode: QuotaMode::SessionLog,
        quota_log_path: log_path,
        ..GatewayConfig::default()
    };
    let auth = Arc::new(AuthService::new(Arc::new(VolatileKeyStore::default())).unwrap());
    let key = auth.generate_and_store().unwrap();
    let st = AppState {
        auth,
        config: Arc::new(cfg),
        quota: Arc::clone(&quota) as Arc<dyn moev_gateway::QuotaReader>,
        backend: Arc::new(FakeBackend { tokens: 5 }),
        limiter: Arc::new(RateLimiter::new(60)),
        receipts: Arc::new(moev_gateway::ReceiptSigner::from_seed([0x60; 32])),
        stream_sem: Arc::new(tokio::sync::Semaphore::new(
            moev_gateway::routes::MAX_CONCURRENT_STREAMS,
        )),
        metrics: Arc::new(moev_gateway::metrics::GatewayMetrics::default()),
        beacon: Arc::new(moev_gateway::beacon::BeaconState::default()),
    };
    let router = app(st);

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let aud_key = SigningKey::from_bytes(&[0x44; 32]);
    let pk_hex = encode_hex(aud_key.verifying_key().as_bytes());

    // Status inicial.
    let sres = router
        .clone()
        .oneshot(req_get("/v1/audit/status", Some(&key)))
        .await
        .unwrap();
    assert_eq!(sres.status(), StatusCode::OK);
    let sv = body_json(sres).await;
    assert_eq!(sv["p0_mille"], 20);
    assert_eq!(sv["t_fraude_secs"], T_FRAUDE_SECS);
    assert_eq!(sv["audit_events_persisted"], 0);

    // Challenge válido dentro de 24 h.
    let ch = AuditChallenge::sign([0xAB; 32], 1, 2, now - 10, now, &aud_key).unwrap();
    let ch_body = serde_json::json!({
        "challenge_id_hex": encode_hex(&ch.challenge_id),
        "receipt_hash_hex": encode_hex(&ch.receipt_hash),
        "accused_node_id": ch.accused_node_id,
        "challenger_node_id": ch.challenger_node_id,
        "receipt_ts_secs": ch.receipt_ts_secs,
        "created_ts_secs": ch.created_ts_secs,
        "pubkey_hex": pk_hex,
        "sig_hex": encode_hex(&ch.sig),
    });
    assert_eq!(
        router
            .clone()
            .oneshot(req_post("/v1/audit/challenge", &key, &ch_body))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );

    // Challenge expirado (> 24 h) rechazado.
    let old = now - T_FRAUDE_SECS - 10;
    let ch_old = AuditChallenge::sign([0xAB; 32], 1, 2, old, old + 1, &aud_key).unwrap();
    let old_body = serde_json::json!({
        "challenge_id_hex": encode_hex(&ch_old.challenge_id),
        "receipt_hash_hex": encode_hex(&ch_old.receipt_hash),
        "accused_node_id": ch_old.accused_node_id,
        "challenger_node_id": ch_old.challenger_node_id,
        "receipt_ts_secs": ch_old.receipt_ts_secs,
        "created_ts_secs": ch_old.created_ts_secs,
        "pubkey_hex": pk_hex,
        "sig_hex": encode_hex(&ch_old.sig),
    });
    assert_eq!(
        router
            .clone()
            .oneshot(req_post("/v1/audit/challenge", &key, &old_body))
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );

    // Verdict válido → persistido como KIND_AUDIT_EVENT=4 (AUDV1).
    let verd = AuditVerdict::sign(
        ch.challenge_id,
        1,
        2,
        VerdictKind::FraudAttributed,
        12,
        now,
        &aud_key,
    )
    .unwrap();
    let v_body = serde_json::json!({
        "challenge_id_hex": encode_hex(&verd.challenge_id),
        "accused_node_id": verd.accused_node_id,
        "auditor_node_id": verd.auditor_node_id,
        "kind": verd.kind as u8,
        "max_delta": verd.max_delta,
        "ts_secs": verd.ts_secs,
        "pubkey_hex": pk_hex,
        "sig_hex": encode_hex(&verd.sig),
    });
    assert_eq!(
        router
            .clone()
            .oneshot(req_post("/v1/audit/verdict", &key, &v_body))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let recs = quota.audit_event_records();
    assert_eq!(recs.len(), 1);
    let decoded = AuditEventRecord::decode_strict(&recs[0]).expect("AUDV1 válido");
    assert_eq!(decoded.auditor_node_id, 2);

    // Verdict con firma alterada o auto-auditor rechazados.
    let mut bad_sig = v_body;
    bad_sig["sig_hex"] = serde_json::json!(encode_hex(&[0xFF; 64]));
    assert_eq!(
        router
            .clone()
            .oneshot(req_post("/v1/audit/verdict", &key, &bad_sig))
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    let mut self_aud = serde_json::json!({
        "challenge_id_hex": encode_hex(&verd.challenge_id),
        "accused_node_id": 1,
        "auditor_node_id": 1,
        "kind": 0,
        "max_delta": 0,
        "ts_secs": now,
        "pubkey_hex": pk_hex,
        "sig_hex": encode_hex(&verd.sig),
    });
    self_aud["accused_node_id"] = serde_json::json!(1);
    assert_eq!(
        router
            .oneshot(req_post("/v1/audit/verdict", &key, &self_aud))
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn iter76_rol_auditor_y_config_de_certificados_fail_closed() {
    use ed25519_dalek::SigningKey;
    use moev_core::role::NodeRole;
    use moev_gateway::receipts::encode_hex;

    // Rol auditor sin backend: válido y sin inferencia.
    let cfg = GatewayConfig::load_from_str("role = \"auditor\"\nvolatile_keys = true\n")
        .expect("config auditor");
    assert_eq!(cfg.node_role, NodeRole::Auditor);
    assert!(!cfg.node_role.can_infer());
    assert!(cfg.node_role.can_audit());
    assert_eq!(
        cfg.audit_certificate_threshold,
        moev_core::audit::AUDIT_CERT_DEFAULT_THRESHOLD
    );
    assert_eq!(cfg.audit_certificate_threshold, 3);

    // Rol auditor con backend_url: rechazado fail-closed.
    let err = GatewayConfig::load_from_str(
        "role = \"auditor\"\nbackend_url = \"http://127.0.0.1:8080\"\n",
    )
    .expect_err("auditor con backend");
    assert!(err.to_string().contains("auditor"));

    // Rol desconocido rechazado (sin alias ambiguos).
    assert!(GatewayConfig::load_from_str("role = \"both\"\n").is_err());

    // Claves de auditores por node_id y umbral.
    let k2 = SigningKey::from_bytes(&[0x52; 32]);
    let k3 = SigningKey::from_bytes(&[0x53; 32]);
    let pk2 = encode_hex(k2.verifying_key().as_bytes());
    let pk3 = encode_hex(k3.verifying_key().as_bytes());
    let toml_ok = format!(
        "role = \"hybrid\"\naudit_certificate_threshold = 2\n[audit_auditor_pubkeys]\n2 = \"{pk2}\"\n3 = \"{pk3}\"\n"
    );
    let cfg = GatewayConfig::load_from_str(&toml_ok).expect("config con auditores");
    assert_eq!(cfg.node_role, NodeRole::Hybrid);
    assert_eq!(cfg.audit_auditor_pubkeys.len(), 2);

    // Umbral mayor que auditores configurados, umbral < 2, clave repetida o inválida.
    let too_high = toml_ok.replace(
        "audit_certificate_threshold = 2",
        "audit_certificate_threshold = 3",
    );
    assert!(GatewayConfig::load_from_str(&too_high).is_err());
    let low = toml_ok.replace(
        "audit_certificate_threshold = 2",
        "audit_certificate_threshold = 1",
    );
    assert!(GatewayConfig::load_from_str(&low).is_err());
    let dup = format!("[audit_auditor_pubkeys]\n2 = \"{pk2}\"\n3 = \"{pk2}\"\n");
    assert!(GatewayConfig::load_from_str(&dup).is_err());
    let bad = toml_ok.replace(&pk3, &"zz".repeat(32));
    assert!(GatewayConfig::load_from_str(&bad).is_err());
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn iter76_certificado_audc1_2_de_3_persistencia_y_negativos() {
    use ed25519_dalek::SigningKey;
    use moev_core::audit::{challenge_id_for, AuditCertificate, AuditVerdict, VerdictKind};
    use moev_gateway::receipts::encode_hex;

    let dir = std::env::temp_dir().join(format!("moev-gw-audcert-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("tmp dir");
    let log_path = dir.join("session.moevlog");
    let quota = Arc::new(SessionLogQuota::open(&log_path, 1_000_000).expect("quota"));
    let k2 = SigningKey::from_bytes(&[0x62; 32]);
    let k3 = SigningKey::from_bytes(&[0x63; 32]);
    let k4 = SigningKey::from_bytes(&[0x64; 32]);
    let pk2 = encode_hex(k2.verifying_key().as_bytes());
    let pk3 = encode_hex(k3.verifying_key().as_bytes());
    let pk4 = encode_hex(k4.verifying_key().as_bytes());
    let mut cfg = GatewayConfig {
        models: vec!["tiny".into()],
        volatile_keys: true,
        quota_mode: QuotaMode::SessionLog,
        quota_log_path: log_path,
        audit_certificate_threshold: 2,
        ..GatewayConfig::default()
    };
    cfg.audit_auditor_pubkeys.insert(2, pk2);
    cfg.audit_auditor_pubkeys.insert(3, pk3);
    cfg.audit_auditor_pubkeys.insert(4, pk4);
    cfg.validate().expect("config válida");
    let auth = Arc::new(AuthService::new(Arc::new(VolatileKeyStore::default())).unwrap());
    let key = auth.generate_and_store().unwrap();
    let st = AppState {
        auth,
        config: Arc::new(cfg),
        quota: Arc::clone(&quota) as Arc<dyn moev_gateway::QuotaReader>,
        backend: Arc::new(FakeBackend { tokens: 5 }),
        limiter: Arc::new(RateLimiter::new(60)),
        receipts: Arc::new(moev_gateway::ReceiptSigner::from_seed([0x66; 32])),
        stream_sem: Arc::new(tokio::sync::Semaphore::new(
            moev_gateway::routes::MAX_CONCURRENT_STREAMS,
        )),
        metrics: Arc::new(moev_gateway::metrics::GatewayMetrics::default()),
        beacon: Arc::new(moev_gateway::beacon::BeaconState::default()),
    };
    let router = app(st);

    // /health declara el rol y sus capacidades.
    let hres = router
        .clone()
        .oneshot(req_get("/health", None))
        .await
        .unwrap();
    assert_eq!(hres.status(), StatusCode::OK);
    let hv = body_json(hres).await;
    assert_eq!(hv["node_role"], "inference");
    assert_eq!(hv["can_infer"], true);
    assert_eq!(hv["can_audit"], false);

    // /v1/audit/status declara umbral, recompensa y 0 certificados.
    let sres = router
        .clone()
        .oneshot(req_get("/v1/audit/status", Some(&key)))
        .await
        .unwrap();
    assert_eq!(sres.status(), StatusCode::OK);
    let sv = body_json(sres).await;
    assert_eq!(sv["audit_certificates_persisted"], 0);
    assert_eq!(sv["audit_certificate_threshold"], 2);
    assert_eq!(sv["audit_auditor_pubkeys_configured"], true);
    assert_eq!(sv["audit_reward_per_mille"], 100);
    assert_eq!(sv["fee_audit_mille"], 30);

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let receipt_hash = [0xAB; 32];
    let cid = challenge_id_for(receipt_hash, 1, 8, now - 5);
    let verd2 = AuditVerdict::sign(cid, 1, 2, VerdictKind::Valid, 0, now, &k2).unwrap();
    let verd3 = AuditVerdict::sign(cid, 1, 3, VerdictKind::Valid, 0, now, &k3).unwrap();
    let cert = AuditCertificate {
        receipt_hash,
        accused_node_id: 1,
        challenger_node_id: 8,
        created_ts_secs: now - 5,
        verdicts: vec![verd2.clone(), verd3.clone()],
    };
    let bytes = cert.encode();
    let body = serde_json::json!({"certificate_hex": encode_hex(&bytes)});
    let res = router
        .clone()
        .oneshot(req_post("/v1/audit/certificate", &key, &body))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let rv = body_json(res).await;
    assert_eq!(rv["accepted"], true);
    assert_eq!(rv["auditors"], 2);
    assert_eq!(rv["threshold"], 2);
    assert_eq!(rv["persisted_kind"], 8);
    assert_eq!(rv["certificate_id_hex"], encode_hex(&cert.certificate_id()));
    let stored = quota.audit_certificate_records();
    assert_eq!(stored.len(), 1);
    let decoded = AuditCertificate::decode_strict(&stored[0]).expect("AUDC1 persistido");
    assert_eq!(decoded, cert);

    // Replay del mismo certificado rechazado (400).
    let replay = router
        .clone()
        .oneshot(req_post("/v1/audit/certificate", &key, &body))
        .await
        .unwrap();
    assert_eq!(replay.status(), StatusCode::BAD_REQUEST);

    // Firma alterada y hex inválido rechazados (400).
    let mut tampered = bytes.clone();
    tampered[63 + 122 + 58] ^= 0x01;
    let bad_body = serde_json::json!({"certificate_hex": encode_hex(&tampered)});
    let bad = router
        .clone()
        .oneshot(req_post("/v1/audit/certificate", &key, &bad_body))
        .await
        .unwrap();
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);
    let odd = serde_json::json!({"certificate_hex": "abc"});
    let odd_res = router
        .clone()
        .oneshot(req_post("/v1/audit/certificate", &key, &odd))
        .await
        .unwrap();
    assert_eq!(odd_res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(quota.audit_certificate_count(), 1);

    // Certificado con 3 auditores (2-de-3 válido): se acepta con 3 firmas.
    let verd4 = AuditVerdict::sign(cid, 1, 4, VerdictKind::Valid, 0, now, &k4).unwrap();
    let cert3 = AuditCertificate {
        verdicts: vec![verd2, verd3, verd4],
        ..cert.clone()
    };
    let body3 = serde_json::json!({"certificate_hex": encode_hex(&cert3.encode())});
    let res3 = router
        .clone()
        .oneshot(req_post("/v1/audit/certificate", &key, &body3))
        .await
        .unwrap();
    assert_eq!(res3.status(), StatusCode::OK);
    let rv3 = body_json(res3).await;
    assert_eq!(rv3["auditors"], 3);
    assert_eq!(quota.audit_certificate_count(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn iter76_rol_auditor_no_sirve_inferencia_y_lista_modelos_vacia() {
    use moev_core::role::NodeRole;

    let cfg = GatewayConfig {
        models: vec!["tiny".into()],
        volatile_keys: true,
        node_role: NodeRole::Auditor,
        ..GatewayConfig::default()
    };
    cfg.validate().expect("auditor sin backend es válido");
    let quota = Arc::new(VolatileQuota::new(1_000_000));
    let auth = Arc::new(AuthService::new(Arc::new(VolatileKeyStore::default())).unwrap());
    let key = auth.generate_and_store().unwrap();
    let st = AppState {
        auth,
        config: Arc::new(cfg),
        quota: Arc::clone(&quota) as Arc<dyn moev_gateway::QuotaReader>,
        backend: Arc::new(FakeBackend { tokens: 5 }),
        limiter: Arc::new(RateLimiter::new(60)),
        receipts: Arc::new(moev_gateway::ReceiptSigner::from_seed([0x67; 32])),
        stream_sem: Arc::new(tokio::sync::Semaphore::new(
            moev_gateway::routes::MAX_CONCURRENT_STREAMS,
        )),
        metrics: Arc::new(moev_gateway::metrics::GatewayMetrics::default()),
        beacon: Arc::new(moev_gateway::beacon::BeaconState::default()),
    };
    let router = app(st);

    let hres = router
        .clone()
        .oneshot(req_get("/health", None))
        .await
        .unwrap();
    let hv = body_json(hres).await;
    assert_eq!(hv["node_role"], "auditor");
    assert_eq!(hv["can_infer"], false);
    assert_eq!(hv["can_audit"], true);

    // /v1/models no anuncia modelos: el nodo no sirve inferencia.
    let mres = router
        .clone()
        .oneshot(req_get("/v1/models", Some(&key)))
        .await
        .unwrap();
    assert_eq!(mres.status(), StatusCode::OK);
    let mv = body_json(mres).await;
    assert_eq!(mv["data"].as_array().map(Vec::len), Some(0));

    // /v1/chat/completions y /message rechazan con 403 y no tocan la cuota.
    let body = serde_json::json!({
        "model": "tiny",
        "messages": [{"role": "user", "content": "hola"}],
        "max_tokens": 8,
    });
    let chat = router
        .clone()
        .oneshot(req_post("/v1/chat/completions", &key, &body))
        .await
        .unwrap();
    assert_eq!(chat.status(), StatusCode::FORBIDDEN);
    let cv = body_json(chat).await;
    assert_eq!(cv["error"]["code"], "inference_disabled_for_role");
    let msg_body = serde_json::json!({"model": "tiny", "prompt": "hola", "max_tokens": 4});
    let msg = router
        .oneshot(req_post("/message", &key, &msg_body))
        .await
        .unwrap();
    assert_eq!(msg.status(), StatusCode::FORBIDDEN);
    assert_eq!(quota.snapshot().saldo_milli, 1_000_000);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn iter77_loop_auditor_2_auditores_auto_certifica_y_work_vacio() {
    use ed25519_dalek::SigningKey;
    use moev_core::audit::{AuditCertificate, SAMPLING_CHALLENGER_ID};
    use moev_core::transparency::leaf_hash;
    use moev_gateway::auditor::{run_once, AuditorConfig};
    use moev_gateway::receipts::encode_hex;

    let dir = std::env::temp_dir().join(format!("moev-gw-audloop-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("tmp dir");
    let log_path = dir.join("session.moevlog");
    let quota = Arc::new(SessionLogQuota::open(&log_path, 1_000_000).expect("quota"));
    let k2 = SigningKey::from_bytes(&[0x72; 32]);
    let k3 = SigningKey::from_bytes(&[0x73; 32]);
    let pk2 = encode_hex(k2.verifying_key().as_bytes());
    let pk3 = encode_hex(k3.verifying_key().as_bytes());
    let mut cfg = GatewayConfig {
        models: vec!["tiny".into()],
        volatile_keys: true,
        quota_mode: QuotaMode::SessionLog,
        quota_log_path: log_path,
        rate_limit_per_min: 10_000,
        audit_certificate_threshold: 2,
        ..GatewayConfig::default()
    };
    assert_eq!(cfg.node_id, 1);
    cfg.audit_auditor_pubkeys.insert(2, pk2);
    cfg.audit_auditor_pubkeys.insert(3, pk3);
    cfg.validate().expect("config válida");
    let auth = Arc::new(AuthService::new(Arc::new(VolatileKeyStore::default())).unwrap());
    let key = auth.generate_and_store().unwrap();
    let st = AppState {
        auth,
        config: Arc::new(cfg),
        quota: Arc::clone(&quota) as Arc<dyn moev_gateway::QuotaReader>,
        backend: Arc::new(FakeBackend { tokens: 7 }),
        limiter: Arc::new(RateLimiter::new(10_000)),
        receipts: Arc::new(moev_gateway::ReceiptSigner::from_seed([0x70; 32])),
        stream_sem: Arc::new(tokio::sync::Semaphore::new(
            moev_gateway::routes::MAX_CONCURRENT_STREAMS,
        )),
        metrics: Arc::new(moev_gateway::metrics::GatewayMetrics::default()),
        beacon: Arc::new(moev_gateway::beacon::BeaconState::default()),
    };
    let router = app(st);

    // `/v1/audit/work` exige auth y arranca vacío.
    let noauth = router
        .clone()
        .oneshot(req_get("/v1/audit/work", None))
        .await
        .unwrap();
    assert_eq!(noauth.status(), StatusCode::UNAUTHORIZED);
    let empty = router
        .clone()
        .oneshot(req_get("/v1/audit/work", Some(&key)))
        .await
        .unwrap();
    assert_eq!(empty.status(), StatusCode::OK);
    assert_eq!(
        body_json(empty).await["jobs"].as_array().map(Vec::len),
        Some(0)
    );

    // Emite receipts hasta que el muestreo determinista (p0 = 20‰) marque uno.
    let mut sampled: Option<[u8; 32]> = None;
    for i in 0..600 {
        let body = serde_json::json!({
            "model": "tiny",
            "messages": [{"role": "user", "content": format!("iter77-muestra-{i}")}],
            "max_tokens": 8,
        });
        let res = router
            .clone()
            .oneshot(req_post("/v1/chat/completions", &key, &body))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let v = body_json(res).await;
        if v["audit_sampled"] == true {
            let rcpt: moev_gateway::SignedReceipt =
                serde_json::from_value(v["receipt"].clone()).expect("receipt");
            sampled = Some(leaf_hash(&rcpt.canonical_bytes()));
            break;
        }
    }
    let receipt_hash = sampled.expect("debe salir un receipt muestreado en 600 intentos");
    let work = router
        .clone()
        .oneshot(req_get("/v1/audit/work", Some(&key)))
        .await
        .unwrap();
    let wv = body_json(work).await;
    let jobs = wv["jobs"].as_array().expect("jobs");
    assert_eq!(jobs.len(), 1);
    let job = &jobs[0];
    assert_eq!(job["receipt_hash_hex"], encode_hex(&receipt_hash));
    assert_eq!(job["accused_node_id"], 1);
    assert_eq!(job["challenger_node_id"], SAMPLING_CHALLENGER_ID);
    assert!(job["inclusion"]["checkpoint"]["sig_hex"].is_string());

    // Gateway real en loopback: el worker usa un cliente HTTP bloqueante.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    let srv_router = router.clone();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, srv_router).await;
    });
    let rich_url = format!("http://{addr}");
    let cfg2 = AuditorConfig {
        rich_url: rich_url.clone(),
        api_key: key.clone(),
        node_id: 2,
        signing_key: k2,
        interval_secs: 1,
    };
    let cfg3 = AuditorConfig {
        rich_url,
        api_key: key.clone(),
        node_id: 3,
        signing_key: k3,
        interval_secs: 1,
    };
    let rep2 = tokio::task::spawn_blocking(move || run_once(&cfg2))
        .await
        .expect("join")
        .expect("pass 2");
    assert_eq!(rep2.jobs_seen, 1);
    assert_eq!(rep2.valid, 1);
    assert_eq!(rep2.verdicts_sent, 1);
    assert_eq!(rep2.certificates_persisted, 0, "falta el segundo auditor");
    let sv = body_json(
        router
            .clone()
            .oneshot(req_get("/v1/audit/status", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(sv["audit_events_persisted"], 1);
    assert_eq!(sv["audit_certificates_persisted"], 0);

    let rep3 = tokio::task::spawn_blocking(move || run_once(&cfg3))
        .await
        .expect("join")
        .expect("pass 3");
    assert_eq!(rep3.jobs_seen, 1);
    assert_eq!(rep3.valid, 1);
    assert_eq!(rep3.certificates_persisted, 1, "umbral 2: AUDC1 agregado");
    let certs = quota.audit_certificate_records();
    assert_eq!(certs.len(), 1);
    let cert = AuditCertificate::decode_strict(&certs[0]).expect("AUDC1");
    assert_eq!(cert.receipt_hash, receipt_hash);
    assert_eq!(cert.accused_node_id, 1);
    assert_eq!(cert.challenger_node_id, SAMPLING_CHALLENGER_ID);
    let auditors: Vec<u64> = cert.verdicts.iter().map(|v| v.auditor_node_id).collect();
    assert_eq!(auditors, vec![2, 3]);

    // El receipt ya certificado sale de `/v1/audit/work`.
    let work2 = body_json(
        router
            .clone()
            .oneshot(req_get("/v1/audit/work", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(work2["jobs"].as_array().map(Vec::len), Some(0));
    let sv2 = body_json(
        router
            .clone()
            .oneshot(req_get("/v1/audit/status", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(sv2["audit_certificates_persisted"], 1);
    assert_eq!(sv2["audit_events_persisted"], 2);
    assert_eq!(sv2["node_id"], 1);
    server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn iter77b_liquidacion_doble_entrada_get_certificado_y_etag() {
    use ed25519_dalek::SigningKey;
    use moev_core::audit::AuditCertificate;
    use moev_core::credit::{AuditFundLedger, AuditPayoutRecord};
    use moev_gateway::auditor::{run_once, AuditorConfig};
    use moev_gateway::receipts::{decode_hex, encode_hex};

    let dir = std::env::temp_dir().join(format!("moev-gw-audsettle-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("tmp dir");
    let log_path = dir.join("session.moevlog");
    let quota = Arc::new(SessionLogQuota::open(&log_path, 50_000_000).expect("quota"));
    let k2 = SigningKey::from_bytes(&[0x82; 32]);
    let k3 = SigningKey::from_bytes(&[0x83; 32]);
    let pk2 = encode_hex(k2.verifying_key().as_bytes());
    let pk3 = encode_hex(k3.verifying_key().as_bytes());
    let mut cfg = GatewayConfig {
        models: vec!["tiny".into(), "high".into()],
        volatile_keys: true,
        quota_mode: QuotaMode::SessionLog,
        quota_log_path: log_path,
        quota_initial_milli: 50_000_000,
        rate_limit_per_min: 10_000,
        audit_certificate_threshold: 2,
        ..GatewayConfig::default()
    };
    cfg.audit_auditor_pubkeys.insert(2, pk2);
    cfg.audit_auditor_pubkeys.insert(3, pk3);
    cfg.validate().expect("config válida");
    let auth = Arc::new(AuthService::new(Arc::new(VolatileKeyStore::default())).unwrap());
    let key = auth.generate_and_store().unwrap();
    let st = AppState {
        auth,
        config: Arc::new(cfg),
        quota: Arc::clone(&quota) as Arc<dyn moev_gateway::QuotaReader>,
        backend: Arc::new(FakeBackend { tokens: 100_000 }),
        limiter: Arc::new(RateLimiter::new(10_000)),
        receipts: Arc::new(moev_gateway::ReceiptSigner::from_seed([0x80; 32])),
        stream_sem: Arc::new(tokio::sync::Semaphore::new(
            moev_gateway::routes::MAX_CONCURRENT_STREAMS,
        )),
        metrics: Arc::new(moev_gateway::metrics::GatewayMetrics::default()),
        beacon: Arc::new(moev_gateway::beacon::BeaconState::default()),
    };
    let router = app(st);

    // 1) Petición «high» (M230B ×8) con X-Cluster-Id: 100.000 tokens → 800.000 mCU.
    //    CLCR1: fee 40.000 (auditoría 24.000, espejo 16.000), neto 760.000.
    let funding = serde_json::json!({
        "model": "high",
        "messages": [{"role": "user", "content": "iter77b-fondo"}],
        "max_tokens": 8,
    });
    let fres = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/chat/completions")
                .header("authorization", format!("Bearer {key}"))
                .header("content-type", "application/json")
                .header("x-cluster-id", "cluster-iter77b")
                .body(Body::from(funding.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(fres.status(), StatusCode::OK);
    let fv = body_json(fres).await;
    assert_eq!(fv["usage"]["cu_used_milli"], 800_000);
    let clcr_records = quota.cluster_credit_records();
    assert_eq!(clcr_records.len(), 1);
    let clcr =
        moev_core::cluster::ClusterCreditRecord::decode_strict(&clcr_records[0]).expect("CLCR1");
    assert_eq!(clcr.gross_milli, 800_000);
    assert_eq!(clcr.fee_milli, 40_000);
    assert_eq!(clcr.net_pool_milli, 760_000);

    let st0 = body_json(
        router
            .clone()
            .oneshot(req_get("/v1/audit/status", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(st0["audit_pool_retained_milli"], 24_000);
    assert_eq!(st0["audit_pool_remaining_milli"], 24_000);
    assert_eq!(st0["audit_paid_total_milli"], 0);
    assert_eq!(st0["audit_pool_no_debt"], true);

    // 2) Receipts «tiny» (M8B ×0,4: 100.000 tokens → 40.000 mCU) hasta que el
    //    muestreo determinista (p0 = 20‰) marque al menos uno.
    let mut sampled_any = false;
    for i in 0..600 {
        let body = serde_json::json!({
            "model": "tiny",
            "messages": [{"role": "user", "content": format!("iter77b-muestra-{i}")}],
            "max_tokens": 8,
        });
        let res = router
            .clone()
            .oneshot(req_post("/v1/chat/completions", &key, &body))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let v = body_json(res).await;
        if v["audit_sampled"] == true {
            sampled_any = true;
            break;
        }
    }
    assert!(
        sampled_any,
        "debe salir un receipt muestreado en 600 intentos"
    );
    assert_eq!(
        quota.cluster_credit_records().len(),
        1,
        "solo la petición con X-Cluster-Id financia el fondo"
    );

    // 3) Trabajos pendientes y libro esperado (misma aritmética que el gateway).
    let work = body_json(
        router
            .clone()
            .oneshot(req_get("/v1/audit/work", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    let jobs = work["jobs"].as_array().expect("jobs").clone();
    assert_ne!(jobs.len(), 0);
    let mut expected = AuditFundLedger::default();
    expected
        .credit_settlement(800_000, 40_000, 760_000)
        .expect("fondo");
    let mut job_info: Vec<([u8; 32], u64)> = Vec::new();
    for job in &jobs {
        let rh = decode_hex::<32>(job["receipt_hash_hex"].as_str().expect("rh")).expect("hex rh");
        let cu = job["receipt"]["cu_used_milli"].as_u64().expect("cu");
        let ch = decode_hex::<32>(job["challenge_id_hex"].as_str().expect("ch")).expect("hex ch");
        let _ = expected.settle_certificate(ch, rh, cu, &[2, 3]);
        job_info.push((rh, cu));
    }
    assert!(expected.paid_total_milli > 0);
    assert!(expected.conserves());
    assert!(job_info[0].1 >= 40_000);

    // 4) Dos workers reales en loopback: 2 → AUDV1 sin cert; 3 → cert + liquidación.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    let srv_router = router.clone();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, srv_router).await;
    });
    let rich_url = format!("http://{addr}");
    let cfg2 = AuditorConfig {
        rich_url: rich_url.clone(),
        api_key: key.clone(),
        node_id: 2,
        signing_key: k2,
        interval_secs: 1,
    };
    let cfg3 = AuditorConfig {
        rich_url,
        api_key: key.clone(),
        node_id: 3,
        signing_key: k3,
        interval_secs: 1,
    };
    let rep2 = tokio::task::spawn_blocking(move || run_once(&cfg2))
        .await
        .expect("join")
        .expect("pass 2");
    assert_eq!(rep2.jobs_seen, jobs.len());
    assert_eq!(rep2.valid, jobs.len());
    assert_eq!(rep2.certificates_persisted, 0);
    let rep3 = tokio::task::spawn_blocking(move || run_once(&cfg3))
        .await
        .expect("join")
        .expect("pass 3");
    assert_eq!(rep3.jobs_seen, jobs.len());
    assert_eq!(rep3.valid, jobs.len());
    assert_eq!(rep3.certificates_persisted, jobs.len());
    server.abort();

    // 5) Persistencia: AUDC1 (kind 8) y AUPA1 (kind 9) por cada certificado.
    let certs = quota.audit_certificate_records();
    let payouts = quota.audit_payout_records();
    assert_eq!(certs.len(), jobs.len());
    assert_eq!(payouts.len(), jobs.len());
    let mut paid_sum = 0_u64;
    for raw in &payouts {
        let rec = AuditPayoutRecord::decode_strict(raw).expect("AUPA1 estricto");
        assert_eq!(rec.entries.len(), 2);
        assert_eq!(rec.entries[0].0, 2);
        assert_eq!(rec.entries[1].0, 3);
        assert_eq!(rec.entries[0].1, rec.per_auditor_milli);
        assert_eq!(rec.entries[1].1, rec.per_auditor_milli);
        paid_sum = paid_sum.saturating_add(rec.total_milli);
    }
    assert_eq!(paid_sum, expected.paid_total_milli);

    // 6) Estado publicado: doble entrada y saldos por auditor.
    let sv = body_json(
        router
            .clone()
            .oneshot(req_get("/v1/audit/status", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(sv["audit_gross_settled_milli"], 800_000);
    assert_eq!(sv["audit_net_pool_settled_milli"], 760_000);
    assert_eq!(sv["audit_pool_mirror_fee_milli"], 16_000);
    assert_eq!(sv["audit_pool_retained_milli"], 24_000);
    assert_eq!(
        sv["audit_pool_remaining_milli"],
        expected.audit_fund_remaining_milli
    );
    assert_eq!(sv["audit_paid_total_milli"], expected.paid_total_milli);
    assert_eq!(
        sv["auditor_balances_milli"]["2"],
        expected.auditor_balance(2)
    );
    assert_eq!(
        sv["auditor_balances_milli"]["3"],
        expected.auditor_balance(3)
    );
    assert_eq!(sv["audit_payouts_persisted"], jobs.len());
    assert_eq!(sv["audit_certificates_persisted"], jobs.len());
    assert_eq!(sv["audit_pool_conserves"], true);
    assert_eq!(sv["audit_pool_no_debt"], true);
    let remaining = sv["audit_pool_remaining_milli"].as_u64().unwrap();
    let paid = sv["audit_paid_total_milli"].as_u64().unwrap();
    let retained = sv["audit_pool_retained_milli"].as_u64().unwrap();
    assert_eq!(remaining + paid, retained, "fondo = disponible + pagado");
    let emitido = sv["audit_net_pool_settled_milli"].as_u64().unwrap()
        + sv["audit_pool_mirror_fee_milli"].as_u64().unwrap()
        + retained;
    assert_eq!(emitido, 800_000, "bruto = neto + espejo + auditoría");

    // 7) GET /v1/audit/certificate/{receipt_hash}: auth, 404, ETag, caché inmutable.
    let (first_hash, _) = job_info[0];
    let first_hex = encode_hex(&first_hash);
    let noauth = router
        .clone()
        .oneshot(req_get(&format!("/v1/audit/certificate/{first_hex}"), None))
        .await
        .unwrap();
    assert_eq!(noauth.status(), StatusCode::UNAUTHORIZED);
    let unknown_hex = encode_hex(&[0xEE; 32]);
    let notfound = router
        .clone()
        .oneshot(req_get(
            &format!("/v1/audit/certificate/{unknown_hex}"),
            Some(&key),
        ))
        .await
        .unwrap();
    assert_eq!(notfound.status(), StatusCode::NOT_FOUND);
    let badhex = router
        .clone()
        .oneshot(req_get("/v1/audit/certificate/zz", Some(&key)))
        .await
        .unwrap();
    assert_eq!(badhex.status(), StatusCode::NOT_FOUND);
    let cres = router
        .clone()
        .oneshot(req_get(
            &format!("/v1/audit/certificate/{first_hex}"),
            Some(&key),
        ))
        .await
        .unwrap();
    assert_eq!(cres.status(), StatusCode::OK);
    let cache = cres
        .headers()
        .get("cache-control")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    assert_eq!(cache, "public, max-age=31536000, immutable");
    let etag = cres
        .headers()
        .get("etag")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let cv = body_json(cres).await;
    assert_eq!(cv["spec"], "AUDC1");
    assert_eq!(cv["receipt_hash_hex"], first_hex);
    assert_eq!(cv["auditors"], 2);
    assert_eq!(cv["threshold"], 2);
    assert_eq!(cv["verdicts"].as_array().map(Vec::len), Some(2));
    assert_eq!(cv["verdicts"][0]["auditor_node_id"], 2);
    assert_eq!(cv["verdicts"][1]["auditor_node_id"], 3);
    let cert_id_hex = cv["certificate_id_hex"]
        .as_str()
        .expect("cert id")
        .to_string();
    assert_eq!(etag, format!("\"{cert_id_hex}\""));
    let cert_hex = cv["certificate_hex"].as_str().expect("cert hex");
    let cert_raw =
        moev_gateway::receipts::decode_hex_vec(cert_hex, moev_core::audit::AUDIT_CERT_MAX_BYTES)
            .expect("hex cert");
    let cert = AuditCertificate::decode_strict(&cert_raw).expect("AUDC1");
    assert_eq!(cert.receipt_hash, first_hash);
    assert_eq!(encode_hex(&cert.certificate_id()), cert_id_hex);

    // 8) Re-POST del mismo certificado: duplicado y sin doble pago.
    let dup = router
        .clone()
        .oneshot(req_post(
            "/v1/audit/certificate",
            &key,
            &serde_json::json!({"certificate_hex": cert_hex}),
        ))
        .await
        .unwrap();
    assert_eq!(dup.status(), StatusCode::BAD_REQUEST);
    let sv_after = body_json(
        router
            .clone()
            .oneshot(req_get("/v1/audit/status", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(
        sv_after["audit_paid_total_milli"],
        sv["audit_paid_total_milli"]
    );
    assert_eq!(
        sv_after["audit_pool_remaining_milli"],
        sv["audit_pool_remaining_milli"]
    );
    assert_eq!(sv_after["audit_payouts_persisted"], jobs.len());

    // 9) /health conserva `no-store`; `/v1/audit/work` queda vacío.
    let hres = router
        .clone()
        .oneshot(req_get("/health", None))
        .await
        .unwrap();
    assert_eq!(
        hres.headers()
            .get("cache-control")
            .and_then(|v| v.to_str().ok()),
        Some("no-store")
    );
    let work2 = body_json(
        router
            .clone()
            .oneshot(req_get("/v1/audit/work", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(work2["jobs"].as_array().map(Vec::len), Some(0));

    let _ = std::fs::remove_dir_all(&dir);
}

fn session_state(cfg: GatewayConfig, quota: &Arc<SessionLogQuota>, seed: u8) -> (AppState, String) {
    let auth = Arc::new(AuthService::new(Arc::new(VolatileKeyStore::default())).unwrap());
    let key = auth.generate_and_store().unwrap();
    let st = AppState {
        auth,
        config: Arc::new(cfg),
        quota: Arc::clone(quota) as Arc<dyn QuotaReader>,
        backend: Arc::new(FakeBackend { tokens: 100_000 }),
        limiter: Arc::new(RateLimiter::new(10_000)),
        receipts: Arc::new(moev_gateway::ReceiptSigner::from_seed([seed; 32])),
        stream_sem: Arc::new(tokio::sync::Semaphore::new(
            moev_gateway::routes::MAX_CONCURRENT_STREAMS,
        )),
        metrics: Arc::new(moev_gateway::metrics::GatewayMetrics::default()),
        beacon: Arc::new(moev_gateway::beacon::BeaconState::default()),
    };
    (st, key)
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn iter78_recovery_audc1_sin_aupa1_al_reiniciar_y_on_read() {
    use ed25519_dalek::SigningKey;
    use moev_core::audit::{
        challenge_id_for, AuditCertificate, AuditVerdict, VerdictKind, SAMPLING_CHALLENGER_ID,
    };
    use moev_core::credit::AuditPayoutRecord;
    use moev_core::transparency::leaf_hash;
    use moev_gateway::receipts::{decode_hex, encode_hex};

    let dir = std::env::temp_dir().join(format!("moev-gw-audrecover-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("tmp dir");
    let log_path = dir.join("session.moevlog");
    let k2 = SigningKey::from_bytes(&[0xA2; 32]);
    let k3 = SigningKey::from_bytes(&[0xA3; 32]);
    let pk2 = encode_hex(k2.verifying_key().as_bytes());
    let pk3 = encode_hex(k3.verifying_key().as_bytes());
    let cfg = || {
        let mut c = GatewayConfig {
            models: vec!["tiny".into(), "high".into()],
            volatile_keys: true,
            quota_mode: QuotaMode::SessionLog,
            quota_log_path: log_path.clone(),
            quota_initial_milli: 50_000_000,
            rate_limit_per_min: 10_000,
            audit_certificate_threshold: 2,
            ..GatewayConfig::default()
        };
        c.audit_auditor_pubkeys.insert(2, pk2.clone());
        c.audit_auditor_pubkeys.insert(3, pk3.clone());
        c.validate().expect("config válida");
        c
    };
    let make_cert = |receipt_hash: [u8; 32], ts: u64| {
        let challenge_id = challenge_id_for(receipt_hash, 1, SAMPLING_CHALLENGER_ID, ts);
        let v2 =
            AuditVerdict::sign(challenge_id, 1, 2, VerdictKind::Valid, 0, ts, &k2).expect("v2");
        let v3 =
            AuditVerdict::sign(challenge_id, 1, 3, VerdictKind::Valid, 0, ts, &k3).expect("v3");
        AuditCertificate {
            receipt_hash,
            accused_node_id: 1,
            challenger_node_id: SAMPLING_CHALLENGER_ID,
            created_ts_secs: ts,
            verdicts: vec![v2, v3],
        }
    };

    // 1) Gateway original: financia el fondo, emite un receipt muestreado y
    //    simula el crash justo tras persistir `AUDC1` (sin `AUPA1`).
    let quota1 = Arc::new(SessionLogQuota::open(&log_path, 50_000_000).expect("quota1"));
    let (st1, key1) = session_state(cfg(), &quota1, 0xA0);
    let router1 = app(st1);
    let funding = serde_json::json!({
        "model": "high",
        "messages": [{"role": "user", "content": "iter78-fondo"}],
        "max_tokens": 8,
    });
    let fres = router1
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/chat/completions")
                .header("authorization", format!("Bearer {key1}"))
                .header("content-type", "application/json")
                .header("x-cluster-id", "cluster-iter78")
                .body(Body::from(funding.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(fres.status(), StatusCode::OK);
    let mut sampled = false;
    for i in 0..600 {
        let body = serde_json::json!({
            "model": "tiny",
            "messages": [{"role": "user", "content": format!("iter78-muestra-{i}")}],
            "max_tokens": 8,
        });
        let res = router1
            .clone()
            .oneshot(req_post("/v1/chat/completions", &key1, &body))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        if body_json(res).await["audit_sampled"] == true {
            sampled = true;
            break;
        }
    }
    assert!(sampled, "debe salir un receipt muestreado en 600 intentos");
    let work = body_json(
        router1
            .clone()
            .oneshot(req_get("/v1/audit/work", Some(&key1)))
            .await
            .unwrap(),
    )
    .await;
    // La petición de financiación también puede salir muestreada (su cu es
    // 800_000 mCU): el test necesita el receipt de 40_000 mCU, no el primero.
    let job = work["jobs"]
        .as_array()
        .expect("jobs")
        .iter()
        .find(|j| j["receipt"]["cu_used_milli"] == 40_000)
        .expect("job muestreado de 40_000 mCU");
    let receipt_hash =
        decode_hex::<32>(job["receipt_hash_hex"].as_str().expect("rh")).expect("hex rh");
    let receipt_ts = job["receipt_ts_secs"].as_u64().expect("ts");
    let cu = job["receipt"]["cu_used_milli"].as_u64().expect("cu");
    assert_eq!(cu, 40_000);
    let cert1 = make_cert(receipt_hash, receipt_ts);
    quota1
        .record_audit_certificate(&cert1.encode())
        .expect("crash: AUDC1 persistido sin AUPA1");
    assert_eq!(quota1.audit_payout_records().len(), 0);
    drop(router1);
    drop(quota1);

    // 2) Reinicio con ReceiptSigner nuevo (sin receipts en memoria): el
    //    recovery al arranque liquida usando el receipt persistido (kind=0).
    let quota2 = Arc::new(SessionLogQuota::open(&log_path, 50_000_000).expect("quota2"));
    let (st2, key2) = session_state(cfg(), &quota2, 0xA1);
    let router2 = app(st2);
    let payouts = quota2.audit_payout_records();
    assert_eq!(payouts.len(), 1, "recovery al arranque crea AUPA1");
    let rec = AuditPayoutRecord::decode_strict(&payouts[0]).expect("AUPA1 estricto");
    assert_eq!(rec.certificate_id, cert1.certificate_id());
    assert_eq!(rec.receipt_hash, receipt_hash);
    assert_eq!(rec.cu_auditado_milli, 40_000);
    assert_eq!(rec.per_auditor_milli, 4_000);
    assert_eq!(rec.total_milli, 8_000);
    assert!(!rec.capped);
    let sv2 = body_json(
        router2
            .clone()
            .oneshot(req_get("/v1/audit/status", Some(&key2)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(sv2["audit_payouts_persisted"], 1);
    assert_eq!(sv2["audit_payouts_recovered"], 1);
    assert_eq!(sv2["audit_paid_total_milli"], 8_000);
    assert_eq!(sv2["audit_pool_remaining_milli"], 16_000);
    assert_eq!(sv2["auditor_balances_milli"]["2"], 4_000);
    assert_eq!(sv2["auditor_balances_milli"]["3"], 4_000);
    assert_eq!(sv2["audit_pool_conserves"], true);
    assert_eq!(sv2["audit_pool_no_debt"], true);
    drop(router2);
    drop(quota2);

    // 3) Segundo reinicio: idempotente, sin doble pago ni contador inflado.
    let quota3 = Arc::new(SessionLogQuota::open(&log_path, 50_000_000).expect("quota3"));
    let (st3, key3) = session_state(cfg(), &quota3, 0xA2);
    let router3 = app(st3);
    assert_eq!(quota3.audit_payout_records().len(), 1);
    let sv3 = body_json(
        router3
            .clone()
            .oneshot(req_get("/v1/audit/status", Some(&key3)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(sv3["audit_payouts_persisted"], 1);
    assert_eq!(sv3["audit_payouts_recovered"], 0);
    assert_eq!(sv3["audit_paid_total_milli"], 8_000);
    assert_eq!(sv3["audit_pool_remaining_milli"], 16_000);

    // 4) Recovery on-read: un AUDC1 sin receipt retenido se omite sin deuda al
    //    arrancar; cuando el receipt llega al ledger, el GET lo liquida una vez.
    let signer_extra = moev_gateway::ReceiptSigner::from_seed([0xAF; 32]);
    let rcpt2 = signer_extra
        .try_issue(
            "tiny",
            "iter78-onread",
            &["tok".to_string()],
            100_000,
            40_000,
            1_800_000_000,
        )
        .expect("receipt on-read");
    let hash2 = leaf_hash(&rcpt2.canonical_bytes());
    let cert2 = make_cert(hash2, 1_800_000_000);
    quota3
        .record_audit_certificate(&cert2.encode())
        .expect("AUDC1 on-read");
    drop(router3);
    drop(quota3);
    let quota4 = Arc::new(SessionLogQuota::open(&log_path, 50_000_000).expect("quota4"));
    let (st4, key4) = session_state(cfg(), &quota4, 0xA3);
    let router4 = app(st4);
    assert_eq!(
        quota4.audit_payout_records().len(),
        1,
        "sin receipt retenido no se inventa pago"
    );
    let sv4 = body_json(
        router4
            .clone()
            .oneshot(req_get("/v1/audit/status", Some(&key4)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(sv4["audit_payouts_recovered"], 0);
    assert_eq!(sv4["audit_paid_total_milli"], 8_000);
    // El receipt llega al ledger persistido (p. ej. restaurado de backup).
    quota4
        .record_receipt_json(&serde_json::to_vec(&rcpt2).expect("json"))
        .expect("persistir receipt");
    let hash2_hex = encode_hex(&hash2);
    let cres = router4
        .clone()
        .oneshot(req_get(
            &format!("/v1/audit/certificate/{hash2_hex}"),
            Some(&key4),
        ))
        .await
        .unwrap();
    assert_eq!(cres.status(), StatusCode::OK);
    assert_eq!(quota4.audit_payout_records().len(), 2, "GET liquida AUPA1");
    let rec2 =
        AuditPayoutRecord::decode_strict(&quota4.audit_payout_records()[1]).expect("AUPA1 on-read");
    assert_eq!(rec2.certificate_id, cert2.certificate_id());
    assert_eq!(rec2.total_milli, 8_000);
    let sv5 = body_json(
        router4
            .clone()
            .oneshot(req_get("/v1/audit/status", Some(&key4)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(sv5["audit_payouts_persisted"], 2);
    assert_eq!(sv5["audit_payouts_recovered"], 1);
    assert_eq!(sv5["audit_paid_total_milli"], 16_000);
    assert_eq!(sv5["audit_pool_remaining_milli"], 8_000);
    assert_eq!(sv5["auditor_balances_milli"]["2"], 8_000);
    assert_eq!(sv5["auditor_balances_milli"]["3"], 8_000);
    assert_eq!(sv5["audit_pool_conserves"], true);
    // Repetir GET: idempotente, sin tercer AUPA1 ni contador extra.
    let cres2 = router4
        .clone()
        .oneshot(req_get(
            &format!("/v1/audit/certificate/{hash2_hex}"),
            Some(&key4),
        ))
        .await
        .unwrap();
    assert_eq!(cres2.status(), StatusCode::OK);
    assert_eq!(quota4.audit_payout_records().len(), 2);
    let sv6 = body_json(
        router4
            .clone()
            .oneshot(req_get("/v1/audit/status", Some(&key4)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(sv6["audit_payouts_recovered"], 1);
    assert_eq!(sv6["audit_paid_total_milli"], 16_000);
    drop(router4);
    drop(quota4);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn privacy_tier_y_hardware_class_headers_fail_closed() {
    let st = state(1_000_000, 60, Arc::new(FakeBackend { tokens: 5 }));
    let key = generar_key(&st);
    let router = app(st);
    let body = serde_json::json!({
        "model": "tiny",
        "messages": [{"role": "user", "content": "hola"}],
        "max_tokens": 8,
    });

    // Tier A sin quote TEE real -> rechazado fail-closed (400).
    let req_a = Request::builder()
        .method("POST")
        .uri("/v1/chat/completions")
        .header("authorization", format!("Bearer {key}"))
        .header("content-type", "application/json")
        .header("x-privacy-tier", "tier-a")
        .body(Body::from(body.to_string()))
        .unwrap();
    assert_eq!(
        router.clone().oneshot(req_a).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );

    // X-Hardware-Class inválido -> 400.
    let req_hw = Request::builder()
        .method("POST")
        .uri("/v1/chat/completions")
        .header("authorization", format!("Bearer {key}"))
        .header("content-type", "application/json")
        .header("x-hardware-class", "quantum-chip")
        .body(Body::from(body.to_string()))
        .unwrap();
    assert_eq!(
        router.clone().oneshot(req_hw).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );

    // Tier B + gpu-t4 -> 200 con declaración honesta de límites.
    let req_ok = Request::builder()
        .method("POST")
        .uri("/v1/chat/completions")
        .header("authorization", format!("Bearer {key}"))
        .header("content-type", "application/json")
        .header("x-privacy-tier", "tier-b")
        .header("x-hardware-class", "gpu-t4")
        .body(Body::from(body.to_string()))
        .unwrap();
    let res = router.oneshot(req_ok).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let v = body_json(res).await;
    assert_eq!(v["privacy_tier"], "tier-b");
    assert_eq!(v["requested_hardware_class"], "gpu-t4");
    assert!(v["privacy_disclosure"]
        .as_str()
        .is_some_and(|s| s.contains("2507.16372")));
}

#[allow(clippy::too_many_lines)]
#[tokio::test]
async fn iter65_hardening_tee_message_headers_imds_y_auditoria() {
    use ed25519_dalek::SigningKey;
    use moev_core::audit::{AuditChallenge, AuditVerdict, VerdictKind};
    use moev_gateway::receipts::encode_hex;

    // 1. `tee_tier_a = true` en TOML NUNCA falsifica `/health.tee_attested` ni
    //    permite `TierA` en `/v1/chat/completions` ni en `/message`.
    let mut cfg = GatewayConfig {
        volatile_keys: true,
        tee_tier_a: true,
        ..GatewayConfig::default()
    };
    let aud_key = SigningKey::from_bytes(&[0x51; 32]);
    let pk_hex = encode_hex(aud_key.verifying_key().as_bytes());
    cfg.audit_allowed_pubkeys = vec![pk_hex.clone()];
    let st = AppState {
        auth: Arc::new(AuthService::new(Arc::new(VolatileKeyStore::default())).unwrap()),
        config: Arc::new(cfg),
        quota: Arc::new(VolatileQuota::new(100_000)),
        backend: Arc::new(FakeBackend { tokens: 4 }),
        limiter: Arc::new(RateLimiter::new(60)),
        receipts: Arc::new(moev_gateway::ReceiptSigner::from_seed([0x65; 32])),
        stream_sem: Arc::new(tokio::sync::Semaphore::new(
            moev_gateway::routes::MAX_CONCURRENT_STREAMS,
        )),
        metrics: Arc::new(moev_gateway::metrics::GatewayMetrics::default()),
        beacon: Arc::new(moev_gateway::beacon::BeaconState::default()),
    };
    let key = generar_key(&st);
    let router = app(st);

    let hres = router
        .clone()
        .oneshot(req_get("/health", None))
        .await
        .unwrap();
    assert_eq!(hres.status(), StatusCode::OK);
    assert_eq!(
        hres.headers()
            .get("x-content-type-options")
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
    assert_eq!(
        hres.headers()
            .get("cache-control")
            .and_then(|v| v.to_str().ok()),
        Some("no-store")
    );
    let hv = body_json(hres).await;
    assert_eq!(hv["tee_attested"], false);
    assert_eq!(hv["audit_pubkey_allowlist_configured"], true);

    let msg_a = Request::builder()
        .method("POST")
        .uri("/message")
        .header("authorization", format!("Bearer {key}"))
        .header("content-type", "application/json")
        .header("x-privacy-tier", "tier-a")
        .body(Body::from(
            r#"{"model":"tiny","prompt":"hola","max_tokens":4}"#,
        ))
        .unwrap();
    assert_eq!(
        router.clone().oneshot(msg_a).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );

    let msg_b = Request::builder()
        .method("POST")
        .uri("/message")
        .header("authorization", format!("Bearer {key}"))
        .header("content-type", "application/json")
        .header("x-privacy-tier", "tier-b")
        .body(Body::from(
            r#"{"model":"tiny","prompt":"hola","max_tokens":4}"#,
        ))
        .unwrap();
    let msg_res = router.clone().oneshot(msg_b).await.unwrap();
    assert_eq!(msg_res.status(), StatusCode::OK);
    let mv = body_json(msg_res).await;
    assert_eq!(mv["privacy_tier"], "tier-b");
    assert!(mv["privacy_disclosure"].as_str().is_some());

    // 2. Allowlist de auditores rechaza clave ajena; desafío duplicado rechazado.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let rogue = SigningKey::from_bytes(&[0x99; 32]);
    let ch_rogue = AuditChallenge::sign([0xCD; 32], 1, 2, now - 5, now, &rogue).unwrap();
    let ch_rogue_body = serde_json::json!({
        "challenge_id_hex": encode_hex(&ch_rogue.challenge_id),
        "receipt_hash_hex": encode_hex(&ch_rogue.receipt_hash),
        "accused_node_id": 1,
        "challenger_node_id": 2,
        "receipt_ts_secs": now - 5,
        "created_ts_secs": now,
        "pubkey_hex": encode_hex(rogue.verifying_key().as_bytes()),
        "sig_hex": encode_hex(&ch_rogue.sig),
    });
    assert_eq!(
        router
            .clone()
            .oneshot(req_post("/v1/audit/challenge", &key, &ch_rogue_body))
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    let ch_ok = AuditChallenge::sign([0xEF; 32], 1, 2, now - 5, now, &aud_key).unwrap();
    let ch_ok_body = serde_json::json!({
        "challenge_id_hex": encode_hex(&ch_ok.challenge_id),
        "receipt_hash_hex": encode_hex(&ch_ok.receipt_hash),
        "accused_node_id": 1,
        "challenger_node_id": 2,
        "receipt_ts_secs": now - 5,
        "created_ts_secs": now,
        "pubkey_hex": pk_hex,
        "sig_hex": encode_hex(&ch_ok.sig),
    });
    assert_eq!(
        router
            .clone()
            .oneshot(req_post("/v1/audit/challenge", &key, &ch_ok_body))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        router
            .clone()
            .oneshot(req_post("/v1/audit/challenge", &key, &ch_ok_body))
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    let verd = AuditVerdict::sign(
        ch_ok.challenge_id,
        1,
        2,
        VerdictKind::Valid,
        0,
        now,
        &aud_key,
    )
    .unwrap();
    let v_body = serde_json::json!({
        "challenge_id_hex": encode_hex(&verd.challenge_id),
        "accused_node_id": 1,
        "auditor_node_id": 2,
        "kind": 0,
        "max_delta": 0,
        "ts_secs": now,
        "pubkey_hex": pk_hex,
        "sig_hex": encode_hex(&verd.sig),
    });
    assert_eq!(
        router
            .clone()
            .oneshot(req_post("/v1/audit/verdict", &key, &v_body))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    // Replay del mismo veredicto rechazado (400).
    assert_eq!(
        router
            .oneshot(req_post("/v1/audit/verdict", &key, &v_body))
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );

    // 3. IMDS extendido / IPv4 no canónico rechazados y alias `smoke` aceptado.
    assert!(moev_gateway::config::ModelClass::from_name("smoke").is_some());
    assert!(moev_gateway::config::ModelClass::from_name("qwen2.5-0.5b-q2_k").is_some());
    for bad_url in [
        "http://100.100.100.200/latest",
        "http://[fd00:ec2::254]/latest",
        "http://[fe80::1]:8080",
        "http://[::169.254.169.254]:8080",
        "http://2852039166/latest",
        "http://0xa9fea9fe/latest",
        "http://0251.0376.0251.0376/latest",
    ] {
        assert!(
            GatewayConfig::load_from_str(&format!("backend_url = \"{bad_url}\"")).is_err(),
            "debió bloquear {bad_url}"
        );
    }
}

#[test]
fn rate_limit_map_acotado() {
    // P4 (revisión): el map de subjects tiene tope duro (fail-closed al
    // saturar) con eviction perezosa — no crece sin control.
    let limiter = RateLimiter::new(1_000);
    let mut denegados = 0u32;
    for i in 0..5_000u32 {
        if limiter.check(&format!("key-{i}")).is_some() {
            denegados += 1;
        }
    }
    assert!(
        denegados >= 5000 - 4096,
        "por encima del cap debe denegar (denegados={denegados})"
    );
}

#[test]
fn config_rechaza_seccion_auth() {
    // §6.2 (revisión): `auth` y `bearer` también están prohibidos —
    // capturan secciones [auth]; el gateway no admite auth por config.
    let raw = "[auth]\nmode = \"basic\"\n";
    assert!(GatewayConfig::load_from_str(raw).is_err());
    let raw2 = "bearer = \"xyz\"\n";
    assert!(GatewayConfig::load_from_str(raw2).is_err());
}

#[test]
fn catalogo_moe_apache2_resuelve_alias_y_ids_reales() {
    use moev_gateway::config::ModelClass;
    // 3 modelos MoE principales Apache-2.0 + tier federado + alias heredados.
    assert_eq!(ModelClass::from_name("olmoe-7b"), Some(ModelClass::Tiny));
    assert_eq!(
        ModelClass::from_name("allenai/OLMoE-1B-7B-0125-Instruct"),
        Some(ModelClass::Tiny)
    );
    assert_eq!(
        ModelClass::from_name("gpt-oss-20b"),
        Some(ModelClass::Standard)
    );
    assert_eq!(
        ModelClass::from_name("openai/gpt-oss-20b"),
        Some(ModelClass::Standard)
    );
    assert_eq!(
        ModelClass::from_name("qwen3-30b-a3b"),
        Some(ModelClass::Standard)
    );
    assert_eq!(
        ModelClass::from_name("Qwen/Qwen3-30B-A3B"),
        Some(ModelClass::Standard)
    );
    assert_eq!(
        ModelClass::from_name("qwen3-235b-a22b"),
        Some(ModelClass::High)
    );
    assert_eq!(
        ModelClass::from_name("Qwen/Qwen3-235B-A22B"),
        Some(ModelClass::High)
    );
    assert_eq!(ModelClass::from_name("tiny"), Some(ModelClass::Tiny));
    assert_eq!(
        ModelClass::from_name("standard"),
        Some(ModelClass::Standard)
    );
    assert_eq!(ModelClass::from_name("high"), Some(ModelClass::High));
    assert_eq!(ModelClass::from_name("modelo-inexistente"), None);
}

// ─── F3: chat template en el backend llama-server ────────────────────────

#[test]
fn config_parsea_chat_template() {
    let c = GatewayConfig::load_from_str("chat_template = \"olmo\"\n").unwrap();
    assert_eq!(c.chat_template, moev_gateway::ChatTemplate::Olmo);
    let d = GatewayConfig::load_from_str("port = 8087\n").unwrap();
    assert_eq!(d.chat_template, moev_gateway::ChatTemplate::LlamaServer);
    let err = GatewayConfig::load_from_str("chat_template = \"chatml\"\n").unwrap_err();
    assert!(format!("{err}").contains("chat_template inválido"));
}

/// Servidor HTTP mínimo: atiende `respuestas.len()` peticiones en orden,
/// captura el cuerpo de cada una y responde 200 con la respuesta indicada.
/// Devuelve (url, cuerpos capturados).
fn mock_http(respuestas: &[&'static str]) -> (String, Arc<std::sync::Mutex<Vec<String>>>) {
    use std::io::{Read as _, Write as _};
    use std::sync::Mutex;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let captured = Arc::new(Mutex::new(Vec::new()));
    let cap = Arc::clone(&captured);
    let respuestas: Vec<&'static str> = respuestas.to_vec();
    std::thread::spawn(move || {
        for respuesta in respuestas {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            // Lee cabeceras + cuerpo (Content-Length) hasta completar el cuerpo.
            let body = loop {
                let n = stream.read(&mut tmp).unwrap_or(0);
                if n == 0 {
                    break String::new();
                }
                buf.extend_from_slice(&tmp[..n]);
                let s = String::from_utf8_lossy(&buf).to_string();
                if let Some(pos) = s.find("\r\n\r\n") {
                    let len = s[..pos]
                        .lines()
                        .find_map(|l| {
                            let l = l.to_ascii_lowercase();
                            l.strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                        })
                        .unwrap_or(0);
                    if s.len() >= pos + 4 + len {
                        break s[pos + 4..pos + 4 + len].to_string();
                    }
                }
            };
            cap.lock().unwrap().push(body);
            let out = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                respuesta.len(),
                respuesta
            );
            let _ = stream.write_all(out.as_bytes());
        }
    });
    (format!("http://{addr}"), captured)
}

#[tokio::test]
async fn chat_backend_olmo_envia_prompt_con_plantilla() {
    use moev_gateway::backend::LlamaServerBackend;
    use moev_gateway::ChatTemplate;
    let (url, captured) = mock_http(&["{\"content\":\"ok\",\"tokens_predicted\":3}"]);
    let st = AppState {
        auth: Arc::new(AuthService::new(Arc::new(VolatileKeyStore::default())).unwrap()),
        config: Arc::new(GatewayConfig {
            models: vec!["olmoe-7b".into()],
            volatile_keys: true,
            backend_url: Some(url.clone()),
            chat_template: ChatTemplate::Olmo,
            ..GatewayConfig::default()
        }),
        quota: Arc::new(VolatileQuota::new(1_000_000)),
        backend: Arc::new(LlamaServerBackend::new(&url, ChatTemplate::Olmo)),
        limiter: Arc::new(RateLimiter::new(60)),
        receipts: Arc::new(moev_gateway::ReceiptSigner::from_seed([0x13; 32])),
        stream_sem: Arc::new(tokio::sync::Semaphore::new(
            moev_gateway::routes::MAX_CONCURRENT_STREAMS,
        )),
        metrics: Arc::new(moev_gateway::metrics::GatewayMetrics::default()),
        beacon: Arc::new(moev_gateway::beacon::BeaconState::default()),
    };
    let key = generar_key(&st);
    let body = serde_json::json!({
        "model": "olmoe-7b",
        "messages": [{"role": "user", "content": "Hola"}],
        "max_tokens": 8,
    });
    let res = app(st)
        .oneshot(req_post("/v1/chat/completions", &key, &body))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let v = body_json(res).await;
    assert_eq!(v["choices"][0]["message"]["content"], "ok");
    let sent: serde_json::Value =
        serde_json::from_str(&captured.lock().unwrap()[0]).expect("cuerpo JSON enviado");
    assert_eq!(
        sent["prompt"],
        "<|endoftext|><|user|>\nHola\n<|assistant|>\n"
    );
    assert_eq!(sent["n_predict"], 8);
}

#[tokio::test]
async fn chat_backend_modo_llama_server_usa_apply_template() {
    use moev_gateway::backend::LlamaServerBackend;
    use moev_gateway::ChatTemplate;
    // 1.ª respuesta = forma de /apply-template; 2.ª = forma de /completion.
    let (url, captured) = mock_http(&[
        "{\"prompt\":\"RENDERIZADO\"}",
        "{\"content\":\"ok\",\"tokens_predicted\":3}",
    ]);
    let backend = LlamaServerBackend::new(&url, ChatTemplate::LlamaServer);
    let req = ChatRequest {
        model: "olmoe-7b".into(),
        messages: vec![moev_gateway::ChatMessage {
            role: "user".into(),
            content: "Hola".into(),
        }],
        stream: Some(false),
        max_tokens: Some(4),
        temperature: None,
        stream_options: None,
        stop: None,
        seed: None,
    };
    let out = backend.complete(&req, 64).unwrap();
    assert_eq!(out.text, "ok");
    assert_eq!(out.tokens_generated, 3);
    let (tpl, comp): (serde_json::Value, serde_json::Value) = {
        let bodies = captured.lock().unwrap();
        (
            serde_json::from_str(&bodies[0]).expect("cuerpo /apply-template JSON"),
            serde_json::from_str(&bodies[1]).expect("cuerpo /completion JSON"),
        )
    };
    assert_eq!(tpl["messages"][0]["content"], "Hola");
    assert_eq!(tpl["add_generation_prompt"], true);
    assert_eq!(comp["prompt"], "RENDERIZADO");
}

#[tokio::test]
async fn chat_backend_olmo_rol_invalido_400() {
    use moev_gateway::backend::LlamaServerBackend;
    use moev_gateway::ChatTemplate;
    let backend = LlamaServerBackend::new("http://127.0.0.1:1", ChatTemplate::Olmo);
    let req = ChatRequest {
        model: "olmoe-7b".into(),
        messages: vec![moev_gateway::ChatMessage {
            role: "tool".into(),
            content: "x".into(),
        }],
        stream: Some(false),
        max_tokens: Some(4),
        temperature: None,
        stream_options: None,
        stop: None,
        seed: None,
    };
    assert!(matches!(
        backend.complete(&req, 64),
        Err(GatewayError::InvalidRequest(_))
    ));
}

// ─── F3b: salida Harmony de gpt-oss y reasoning_effort ───────────────────

#[test]
fn config_parsea_chat_output_y_reasoning_effort() {
    use moev_gateway::ChatOutput;
    let c = GatewayConfig::load_from_str("chat_output = \"harmony\"\nreasoning_effort = \"low\"\n")
        .unwrap();
    assert_eq!(c.chat_output, ChatOutput::Harmony);
    assert_eq!(c.reasoning_effort.as_deref(), Some("low"));
    let d = GatewayConfig::load_from_str("port = 8087\n").unwrap();
    assert_eq!(d.chat_output, ChatOutput::Raw);
    assert_eq!(d.reasoning_effort, None);
    assert_eq!(d.enable_thinking, None);
    let e = GatewayConfig::load_from_str("enable_thinking = false\n").unwrap();
    assert_eq!(e.enable_thinking, Some(false));
    let err = GatewayConfig::load_from_str("chat_output = \"xml\"\n").unwrap_err();
    assert!(format!("{err}").contains("chat_output inválido"));
    assert!(GatewayConfig::load_from_str("reasoning_effort = \"  \"\n").is_err());
}

#[tokio::test]
async fn chat_backend_harmony_filtra_solo_canal_final() {
    use moev_gateway::backend::LlamaServerBackend;
    use moev_gateway::{ChatOutput, ChatTemplate};
    let (url, captured) = mock_http(&[
        "{\"prompt\":\"HARMONY\"}",
        "{\"content\":\"<|channel|>analysis<|message|>pienso<|end|><|start|>assistant<|channel|>final<|message|>four\",\"tokens_predicted\":44}",
    ]);
    let backend = LlamaServerBackend::new(&url, ChatTemplate::LlamaServer)
        .with_output(ChatOutput::Harmony)
        .with_reasoning_effort(Some("low".into()))
        .with_enable_thinking(Some(false));
    let req = ChatRequest {
        model: "gpt-oss-20b".into(),
        messages: vec![moev_gateway::ChatMessage {
            role: "user".into(),
            content: "What is 2+2?".into(),
        }],
        stream: Some(false),
        max_tokens: Some(64),
        temperature: None,
        stream_options: None,
        stop: None,
        seed: None,
    };
    let out = backend.complete(&req, 256).unwrap();
    assert_eq!(out.text, "four");
    // Los tokens contabilizados son los REALES (incluye el razonamiento oculto).
    assert_eq!(out.tokens_generated, 44);
    let tpl: serde_json::Value = {
        let bodies = captured.lock().unwrap();
        serde_json::from_str(&bodies[0]).expect("cuerpo /apply-template JSON")
    };
    assert_eq!(tpl["chat_template_kwargs"]["reasoning_effort"], "low");
    assert_eq!(tpl["chat_template_kwargs"]["enable_thinking"], false);
    assert!(tpl.get("reasoning_effort").is_none());
}

#[tokio::test]
async fn chat_backend_harmony_stream_filtra_analysis() {
    use moev_gateway::backend::LlamaServerBackend;
    use moev_gateway::{ChatOutput, ChatTemplate};
    let sse = concat!(
        "data: {\"content\":\"<|channel|>\"}\n\n",
        "data: {\"content\":\"analysis\"}\n\n",
        "data: {\"content\":\"<|message|>\"}\n\n",
        "data: {\"content\":\"pienso\"}\n\n",
        "data: {\"content\":\"<|end|>\"}\n\n",
        "data: {\"content\":\"<|start|>\"}\n\n",
        "data: {\"content\":\"assistant\"}\n\n",
        "data: {\"content\":\"<|channel|>\"}\n\n",
        "data: {\"content\":\"final\"}\n\n",
        "data: {\"content\":\"<|message|>\"}\n\n",
        "data: {\"content\":\"four\"}\n\n",
        "data: {\"content\":\"\",\"stop\":true,\"tokens_predicted\":54}\n\n"
    );
    let (url, _captured) = mock_http(&["{\"prompt\":\"HARMONY\"}", sse]);
    let backend =
        LlamaServerBackend::new(&url, ChatTemplate::LlamaServer).with_output(ChatOutput::Harmony);
    let req = ChatRequest {
        model: "gpt-oss-20b".into(),
        messages: vec![moev_gateway::ChatMessage {
            role: "user".into(),
            content: "What is 2+2?".into(),
        }],
        stream: Some(true),
        max_tokens: Some(64),
        temperature: None,
        stream_options: None,
        stop: None,
        seed: None,
    };
    let mut text = String::new();
    let mut reported_usage = None;
    for chunk in backend.stream(&req, 256).unwrap() {
        match chunk.unwrap() {
            StreamChunk::Delta(d) => text.push_str(&d),
            StreamChunk::Usage {
                tokens_generated, ..
            } => reported_usage = Some(tokens_generated),
        }
    }
    assert_eq!(text, "four");
    assert_eq!(reported_usage, Some(54));
}

#[tokio::test]
async fn chat_stream_harmony_reconcilia_tokens_ocultos() {
    // iter-46: el cliente ve solo "four" (4 B → 1 tok estimado), pero el
    // backend reporta 54 tokens reales (50 de razonamiento oculto + 4 visibles).
    // La cuota debe descontar los 54 tokens reales (M20B = 1000‰ → 54 mCU).
    let st = state(
        1_000_000,
        60,
        Arc::new(FakeStreamBackend {
            chunks: vec!["four"],
            tokens: 54,
        }),
    );
    let key = generar_key(&st);
    let quota = Arc::clone(&st.quota);
    let body = serde_json::json!({
        "model": "standard",
        "messages": [{"role": "user", "content": "2+2"}],
        "stream": true,
        "max_tokens": 64,
    });
    let res = app(st)
        .oneshot(req_post("/v1/chat/completions", &key, &body))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    let raw = String::from_utf8(bytes.to_vec()).unwrap();
    assert!(raw.contains("four"));
    assert!(raw.contains("data: [DONE]"));
    let after = quota.snapshot();
    assert_eq!(after.consumo_milli, 54);
    assert_eq!(after.saldo_milli, 1_000_000 - 54);
}

#[tokio::test]
async fn chat_stream_raw_un_byte_no_sobrecobra() {
    // iter-46: 4 chunks de 1 byte ("a","b","c","d") son 4 bytes acumulados = 1
    // token estimado (no 4 tokens por chunking fino).
    let st = state(
        1_000_000,
        60,
        Arc::new(FakeStreamBackend {
            chunks: vec!["a", "b", "c", "d"],
            tokens: 0, // sin reporte Usage → usa estimación acumulada
        }),
    );
    let key = generar_key(&st);
    let quota = Arc::clone(&st.quota);
    let body = serde_json::json!({
        "model": "standard",
        "messages": [{"role": "user", "content": "hi"}],
        "stream": true,
        "max_tokens": 16,
    });
    let res = app(st)
        .oneshot(req_post("/v1/chat/completions", &key, &body))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let _ = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    assert_eq!(quota.snapshot().consumo_milli, 1);
}

#[tokio::test]
async fn chat_y_sse_y_message_emiten_receipt_firmado_verificable() {
    use moev_gateway::SignedReceipt;

    let st = state(
        1_000_000,
        60,
        Arc::new(FakeStreamBackend {
            chunks: vec!["Red", ", ", "blue"],
            tokens: 3,
        }),
    );
    let key = generar_key(&st);
    let pubkey = st.receipts.pubkey_hex().to_string();
    let router = app(st);

    // 1. /v1/chat/completions no-stream
    let body = serde_json::json!({
        "model": "standard",
        "messages": [{"role": "user", "content": "colors"}],
        "max_tokens": 16,
    });
    let res = router
        .clone()
        .oneshot(req_post("/v1/chat/completions", &key, &body))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let v = body_json(res).await;
    let rid = v["receipt_id"].as_str().expect("receipt_id");
    let rcpt: SignedReceipt = serde_json::from_value(v["receipt"].clone()).expect("receipt");
    assert_eq!(rcpt.pubkey_hex, pubkey);
    assert_eq!(rcpt.token_count, 3);
    assert!(rcpt.verify());

    // 2. GET /v1/receipts/{id} -> 200 y desconocido -> 404
    let res = router
        .clone()
        .oneshot(req_get(&format!("/v1/receipts/{rid}"), Some(&key)))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let fetched: SignedReceipt = serde_json::from_value(body_json(res).await).unwrap();
    assert_eq!(fetched, rcpt);

    let res404 = router
        .clone()
        .oneshot(req_get("/v1/receipts/rcpt-0000000000000000", Some(&key)))
        .await
        .unwrap();
    assert_eq!(res404.status(), StatusCode::NOT_FOUND);

    // 3. /v1/chat/completions SSE incluye receipt firmado en el chunk final
    let sbody = serde_json::json!({
        "model": "standard",
        "messages": [{"role": "user", "content": "colors"}],
        "stream": true,
        "max_tokens": 16,
    });
    let sres = router
        .clone()
        .oneshot(req_post("/v1/chat/completions", &key, &sbody))
        .await
        .unwrap();
    assert_eq!(sres.status(), StatusCode::OK);
    let evs = sse_body(sres).await;
    assert_eq!(evs.last().map(String::as_str), Some("[DONE]"));
    let fin: serde_json::Value = serde_json::from_str(&evs[evs.len() - 2]).unwrap();
    let sse_rcpt: SignedReceipt = serde_json::from_value(fin["receipt"].clone()).unwrap();
    assert!(sse_rcpt.verify());
    assert_eq!(sse_rcpt.token_count, 3);

    // 4. /message también emite receipt firmado
    let mbody = serde_json::json!({
        "model": "standard",
        "prompt": "colors",
        "max_tokens": 16,
    });
    let mres = router
        .oneshot(req_post("/message", &key, &mbody))
        .await
        .unwrap();
    assert_eq!(mres.status(), StatusCode::OK);
    let mv = body_json(mres).await;
    let mrcpt: SignedReceipt = serde_json::from_value(mv["receipt"].clone()).unwrap();
    assert!(mrcpt.verify());
}

// ─── iter-48: atomic rotate, backend forwarding, include_usage, Harmony tail ─

struct FailingUpsertStore {
    inner: VolatileKeyStore,
    fail_upsert: std::sync::atomic::AtomicBool,
}

impl auth::KeyStore for FailingUpsertStore {
    fn upsert_digest(&self, id: &auth::KeyId, d: [u8; 32]) -> Result<(), GatewayError> {
        if self.fail_upsert.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(GatewayError::KeyStore("fallo simulado al guardar".into()));
        }
        self.inner.upsert_digest(id, d)
    }

    fn remove(&self, id: &auth::KeyId) -> Result<(), GatewayError> {
        self.inner.remove(id)
    }

    fn list_ids(&self) -> Result<Vec<auth::KeyId>, GatewayError> {
        self.inner.list_ids()
    }

    fn digest_of(&self, id: &auth::KeyId) -> Result<Option<[u8; 32]>, GatewayError> {
        self.inner.digest_of(id)
    }
}

#[test]
fn rotate_falla_en_store_conserva_key_anterior() {
    let store = Arc::new(FailingUpsertStore {
        inner: VolatileKeyStore::default(),
        fail_upsert: std::sync::atomic::AtomicBool::new(false),
    });
    let svc = AuthService::new(Arc::clone(&store) as Arc<dyn auth::KeyStore>).unwrap();
    let old_key = svc.generate_and_store().unwrap();
    let old_id = svc.verify(&old_key).unwrap();

    // Si upsert falla durante rotate(), la key previa debe seguir válida.
    store
        .fail_upsert
        .store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(svc.rotate().is_err());
    assert_eq!(svc.verify(&old_key).unwrap(), old_id);
    assert_eq!(svc.ids(), vec![old_id.clone()]);

    // Al recuperarse el almacén, la rotación reemplaza y revoca la anterior.
    store
        .fail_upsert
        .store(false, std::sync::atomic::Ordering::SeqCst);
    let new_key = svc.rotate().unwrap();
    assert!(svc.verify(&old_key).is_err());
    let new_id = svc.verify(&new_key).unwrap();
    assert_ne!(new_id, old_id);
    assert_eq!(svc.ids(), vec![new_id]);
}

#[tokio::test]
async fn chat_backend_envia_stop_seed_y_usa_tokens_evaluated() {
    use moev_gateway::backend::LlamaServerBackend;
    use moev_gateway::ChatTemplate;
    let (url, captured) = mock_http(&[
        "{\"prompt\":\"PROMPT\"}",
        "{\"content\":\"cuatro\",\"tokens_predicted\":2,\"tokens_evaluated\":17}",
    ]);
    let backend = LlamaServerBackend::new(&url, ChatTemplate::LlamaServer);
    let req = ChatRequest {
        model: "olmoe-7b".into(),
        messages: vec![moev_gateway::ChatMessage {
            role: "user".into(),
            content: "2+2".into(),
        }],
        stream: Some(false),
        stream_options: None,
        max_tokens: Some(16),
        temperature: Some(0.0),
        stop: Some(vec!["END".into()]),
        seed: Some(42),
    };
    let out = backend.complete(&req, 64).unwrap();
    assert_eq!(out.text, "cuatro");
    assert_eq!(out.tokens_generated, 2);
    assert_eq!(out.prompt_tokens, Some(17));
    let comp: serde_json::Value = {
        let bodies = captured.lock().unwrap();
        serde_json::from_str(&bodies[1]).expect("cuerpo /completion JSON")
    };
    assert_eq!(comp["cache_prompt"], false);
    assert_eq!(comp["stop"], serde_json::json!(["END"]));
    assert_eq!(comp["seed"], 42);
}

#[tokio::test]
async fn chat_stream_include_usage_emite_chunk_final() {
    struct PromptUsageBackend;
    impl InferenceBackend for PromptUsageBackend {
        fn complete(&self, _req: &ChatRequest, _cap: u32) -> Result<BackendOutput, GatewayError> {
            Ok(BackendOutput {
                text: "hola".into(),
                tokens_generated: 3,
                prompt_tokens: Some(11),
            })
        }
        fn stream(
            &self,
            _req: &ChatRequest,
            _cap: u32,
        ) -> Result<Box<dyn Iterator<Item = Result<StreamChunk, GatewayError>> + Send>, GatewayError>
        {
            Ok(Box::new(
                vec![
                    Ok(StreamChunk::Delta("ho".into())),
                    Ok(StreamChunk::Delta("la".into())),
                    Ok(StreamChunk::Usage {
                        tokens_generated: 3,
                        prompt_tokens: Some(11),
                    }),
                ]
                .into_iter(),
            ))
        }
    }

    let st = state(1_000_000, 60, Arc::new(PromptUsageBackend));
    let key = generar_key(&st);
    let body = serde_json::json!({
        "model": "standard",
        "messages": [{"role": "user", "content": "hi"}],
        "stream": true,
        "stream_options": {"include_usage": true},
        "max_tokens": 16,
    });
    let res = app(st)
        .oneshot(req_post("/v1/chat/completions", &key, &body))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let evs = sse_body(res).await;
    assert_eq!(evs.last().map(String::as_str), Some("[DONE]"));
    let uev: serde_json::Value = serde_json::from_str(&evs[evs.len() - 2]).unwrap();
    assert_eq!(uev["choices"], serde_json::json!([]));
    assert_eq!(uev["usage"]["prompt_tokens"], 11);
    assert_eq!(uev["usage"]["completion_tokens"], 3);
    assert_eq!(uev["usage"]["total_tokens"], 14);
    assert_eq!(uev["usage"]["cu_used_milli"], 3);
    assert_eq!(uev["usage"]["saldo_milli"], 999_997);
    let fin: serde_json::Value = serde_json::from_str(&evs[evs.len() - 3]).unwrap();
    let rcpt: moev_gateway::SignedReceipt = serde_json::from_value(fin["receipt"].clone()).unwrap();
    assert!(rcpt.verify());
}

#[tokio::test]
async fn chat_backend_harmony_stop_con_texto_drena_cola() {
    use moev_gateway::backend::LlamaServerBackend;
    use moev_gateway::{ChatOutput, ChatTemplate};
    // El chunk final trae stop:true Y texto visible terminado en '<', que
    // HarmonyStream::push() retiene; finish() debe drenar ese '<'.
    let sse = "data: {\"content\":\"<|channel|>final<|message|>hola<\",\"stop\":true,\"tokens_predicted\":12,\"tokens_evaluated\":9}\n\n";
    let (url, _captured) = mock_http(&["{\"prompt\":\"HARMONY\"}", sse]);
    let backend =
        LlamaServerBackend::new(&url, ChatTemplate::LlamaServer).with_output(ChatOutput::Harmony);
    let req = ChatRequest {
        model: "gpt-oss-20b".into(),
        messages: vec![moev_gateway::ChatMessage {
            role: "user".into(),
            content: "hi".into(),
        }],
        stream: Some(true),
        stream_options: None,
        max_tokens: Some(64),
        temperature: None,
        stop: None,
        seed: None,
    };
    let mut text = String::new();
    let mut usage = None;
    for chunk in backend.stream(&req, 256).unwrap() {
        match chunk.unwrap() {
            StreamChunk::Delta(d) => text.push_str(&d),
            StreamChunk::Usage {
                tokens_generated,
                prompt_tokens,
            } => usage = Some((tokens_generated, prompt_tokens)),
        }
    }
    assert_eq!(text, "hola<");
    assert_eq!(usage, Some((12, Some(9))));
}

#[test]
fn catalogo_olmoe_0924_instruct_resuelve() {
    use moev_gateway::config::ModelClass;
    assert_eq!(
        ModelClass::from_name("allenai/OLMoE-1B-7B-0924-Instruct"),
        Some(ModelClass::Tiny)
    );
    assert_eq!(
        ModelClass::from_name("allenai/OLMoE-1B-7B-0125-Instruct"),
        Some(ModelClass::Tiny)
    );
}

#[test]
fn cuota_reserva_atomica_impide_sobrepasar_saldo() {
    let q = VolatileQuota::new(100);
    q.reserve(60).expect("primer hold cabe");
    let err = q.reserve(60).expect_err("segundo hold concurrente no cabe");
    assert!(
        matches!(
            err,
            GatewayError::InsufficientQuota {
                saldo_milli: 40,
                necesario_milli: 60
            }
        ),
        "saldo disponible debe descontar holds: {err}"
    );
    assert_eq!(q.snapshot().saldo_milli, 40);
    q.release(60);
    assert_eq!(q.snapshot().saldo_milli, 100);
    q.reserve(60).expect("tras liberar cabe");
    let after = q.settle(60, 10, 25).expect("liquidar");
    assert_eq!(after.consumo_milli, 25);
    assert_eq!(after.saldo_milli, 75);
}

#[test]
fn clave_receipts_persistente_y_receipt_en_ledger() {
    let dir = std::env::temp_dir().join(format!("moev-gw-i49-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("tmp dir");
    let key_path = dir.join("receipts.key");
    let log_path = dir.join("sesion.moevlog");
    let _ = std::fs::remove_file(&key_path);
    let _ = std::fs::remove_file(&log_path);

    let s1 = moev_gateway::ReceiptSigner::load_or_create_file(&key_path).expect("crear clave");
    let s2 = moev_gateway::ReceiptSigner::load_or_create_file(&key_path).expect("recargar clave");
    assert_eq!(
        s1.pubkey_hex(),
        s2.pubkey_hex(),
        "la clave persiste entre reinicios"
    );
    assert_eq!(std::fs::read(&key_path).expect("leer").len(), 32);

    // Receipt persistido (kind 0) recuperable por id tras reabrir el ledger.
    let q1 = SessionLogQuota::open(&log_path, 100_000).expect("ledger");
    let rcpt = s1.issue("tiny", "hola", &["ok".to_string()], 1, 1, 1_700_000_000);
    let bytes = serde_json::to_vec(&rcpt).expect("json");
    q1.record_receipt_json(&bytes).expect("persistir receipt");
    drop(q1);
    let q2 = SessionLogQuota::open(&log_path, 100_000).expect("reabrir");
    let found = q2
        .find_receipt_json(&rcpt.receipt_id)
        .expect("receipt en ledger");
    let parsed: moev_gateway::SignedReceipt = serde_json::from_slice(&found).expect("parse");
    assert_eq!(parsed, rcpt);
    assert!(parsed.verify());
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn validacion_rechaza_parametros_fuera_de_contrato() {
    let st = state(1_000_000, 60, Arc::new(FakeBackend { tokens: 1 }));
    let key = generar_key(&st);
    let router = app(st);
    let casos = [
        serde_json::json!({"model":"tiny","messages":[],"max_tokens":8}),
        serde_json::json!({"model":"tiny","messages":[{"role":"user","content":"x"}],"temperature":3.0}),
        serde_json::json!({"model":"tiny","messages":[{"role":"user","content":"x"}],"stop":["a","b","c","d","e"]}),
        serde_json::json!({"model":"tiny","messages":[{"role":"","content":"x"}]}),
        serde_json::json!({"model":"tiny","messages":[{"role":"user","content":"x"}],"max_tokens":0}),
    ];
    for body in casos {
        let res = router
            .clone()
            .oneshot(req_post("/v1/chat/completions", &key, &body))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST, "body: {body}");
        let v = body_json(res).await;
        assert_eq!(v["error"]["code"], "invalid_request");
    }
}

#[test]
fn config_rechaza_claves_desconocidas_flat_y_en_quota() {
    // La cuota vive en [quota] initial_milli: la clave plana antigua/errónea
    // NO puede ignorarse en silencio (iter-51, denegado_unknown_fields).
    let err = GatewayConfig::load_from_str("quota_initial_milli = 5000\n").unwrap_err();
    assert!(
        format!("{err}").contains("campos de config inválidos"),
        "{err}"
    );
    // Typo dentro de [quota] (`moed` por `mode`) -> rechazo, no default silencioso.
    let err = GatewayConfig::load_from_str("[quota]\nmoed = \"volatile\"\n").unwrap_err();
    assert!(
        format!("{err}").contains("campos de config inválidos"),
        "{err}"
    );
    // Config correcta: sigue cargando.
    let c = GatewayConfig::load_from_str("[quota]\nmode = \"volatile\"\ninitial_milli = 5000\n")
        .unwrap();
    assert_eq!(c.quota_mode, QuotaMode::Volatile);
    assert_eq!(c.quota_initial_milli, 5000);
}

#[test]
fn configs_de_referencia_cargan_con_esquema_estricto() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config");
    let mut n = 0;
    for entry in std::fs::read_dir(&dir).expect("dir config") {
        let p = entry.expect("entry").path();
        let name = p.file_name().and_then(|f| f.to_str()).unwrap_or("");
        if name.starts_with("gateway.")
            && std::path::Path::new(name)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
        {
            GatewayConfig::load(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
            n += 1;
        }
    }
    assert!(n >= 5, "configs gateway.*.toml encontradas: {n}");
}

#[tokio::test]
async fn message_rechaza_prompt_gigante_y_max_tokens_cero() {
    let st = state(1_000_000, 60, Arc::new(FakeBackend { tokens: 1 }));
    let key = generar_key(&st);
    let router = app(st);
    let grande = "x".repeat(1_048_577);
    let casos = [
        serde_json::json!({"model":"tiny","prompt":"hola","max_tokens":0}),
        serde_json::json!({"model":"tiny","prompt":grande}),
    ];
    for body in casos {
        let res = router
            .clone()
            .oneshot(req_post("/message", &key, &body))
            .await
            .unwrap();
        assert_eq!(
            res.status(),
            StatusCode::BAD_REQUEST,
            "body_len={}",
            body.to_string().len()
        );
        let v = body_json(res).await;
        assert_eq!(v["error"]["code"], "invalid_request");
    }
}

#[tokio::test]
async fn receipt_se_consulta_desde_ledger_si_no_esta_en_memoria() {
    let dir = std::env::temp_dir().join(format!("moev-gw-i49b-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("tmp dir");
    let log_path = dir.join("s.moevlog");
    let _ = std::fs::remove_file(&log_path);
    let cfg = GatewayConfig {
        models: vec!["tiny".into()],
        volatile_keys: true,
        quota_mode: QuotaMode::SessionLog,
        quota_log_path: log_path,
        ..GatewayConfig::default()
    };
    let auth = Arc::new(AuthService::new(Arc::new(VolatileKeyStore::default())).unwrap());
    let st = AppState {
        auth: Arc::clone(&auth),
        config: Arc::new(cfg.clone()),
        quota: Arc::new(SessionLogQuota::open(&cfg.quota_log_path, 1_000_000).unwrap()),
        backend: Arc::new(FakeBackend { tokens: 10 }),
        limiter: Arc::new(RateLimiter::new(60)),
        receipts: Arc::new(moev_gateway::ReceiptSigner::from_seed([0x55; 32])),
        stream_sem: Arc::new(tokio::sync::Semaphore::new(
            moev_gateway::routes::MAX_CONCURRENT_STREAMS,
        )),
        metrics: Arc::new(moev_gateway::metrics::GatewayMetrics::default()),
        beacon: Arc::new(moev_gateway::beacon::BeaconState::default()),
    };
    let key = generar_key(&st);
    let router = app(st);
    let body = serde_json::json!({
        "model": "tiny",
        "messages": [{"role": "user", "content": "hola"}],
        "max_tokens": 8,
    });
    let res = router
        .oneshot(req_post("/v1/chat/completions", &key, &body))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let v = body_json(res).await;
    let rid = v["receipt_id"].as_str().expect("receipt_id").to_string();
    // «Reinicio»: router nuevo con signer de store en memoria VACÍO y el ledger
    // reabierto desde disco; el receipt solo puede salir del ledger.
    let quota2 = Arc::new(SessionLogQuota::open(&cfg.quota_log_path, 1_000_000).unwrap());
    let router2 = app(AppState {
        auth,
        config: Arc::new(cfg),
        quota: quota2,
        backend: Arc::new(FakeBackend { tokens: 10 }),
        limiter: Arc::new(RateLimiter::new(60)),
        receipts: Arc::new(moev_gateway::ReceiptSigner::from_seed([0x66; 32])),
        stream_sem: Arc::new(tokio::sync::Semaphore::new(
            moev_gateway::routes::MAX_CONCURRENT_STREAMS,
        )),
        metrics: Arc::new(moev_gateway::metrics::GatewayMetrics::default()),
        beacon: Arc::new(moev_gateway::beacon::BeaconState::default()),
    });
    let res = router2
        .oneshot(req_get(&format!("/v1/receipts/{rid}"), Some(&key)))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let rc: moev_gateway::SignedReceipt = serde_json::from_value(body_json(res).await).unwrap();
    assert_eq!(rc.receipt_id, rid);
    assert!(rc.verify());
    let _ = std::fs::remove_dir_all(&dir);
}

// ─── iter-50: SSE exact real billing, zero fallback, RAII hold guard ─────

#[tokio::test]
async fn chat_stream_usa_tokens_reales_menores_que_estimacion() {
    // Reproducción del caso real medido en iter-49 (OLMoE-1B task 37):
    // 174 B visibles (estimación 44 tok), pero llama-server reportó 32 tok reales.
    // Debe facturar 32 (32 mCU en standard), NO 44 (44 mCU).
    let text_174 = "The three primary colors are red, blue, and yellow. These colors are considered fundamental because they cannot be created by mixing other colors together and are used as the";
    assert_eq!(text_174.len(), 174);
    let st = state(
        1_000_000,
        60,
        Arc::new(FakeStreamBackend {
            chunks: vec![text_174],
            tokens: 32,
        }),
    );
    let key = generar_key(&st);
    let quota = Arc::clone(&st.quota);
    let body = serde_json::json!({
        "model": "standard",
        "messages": [{"role": "user", "content": "colors"}],
        "stream": true,
        "stream_options": {"include_usage": true},
        "max_tokens": 64,
    });
    let res = app(st)
        .oneshot(req_post("/v1/chat/completions", &key, &body))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let evs = sse_body(res).await;
    let uev: serde_json::Value = serde_json::from_str(&evs[evs.len() - 2]).unwrap();
    assert_eq!(uev["usage"]["completion_tokens"], 32);
    assert_eq!(uev["usage"]["cu_used_milli"], 32);
    assert_eq!(quota.snapshot().consumo_milli, 32);
    assert_eq!(quota.snapshot().saldo_milli, 1_000_000 - 32);
}

#[tokio::test]
async fn chat_stream_usage_cero_cae_a_estimacion() {
    struct ZeroUsageBackend;
    impl InferenceBackend for ZeroUsageBackend {
        fn complete(&self, _req: &ChatRequest, _cap: u32) -> Result<BackendOutput, GatewayError> {
            Ok(BackendOutput {
                text: "0123456789abcdef".into(),
                tokens_generated: 0,
                prompt_tokens: None,
            })
        }
        fn stream(
            &self,
            _req: &ChatRequest,
            _cap: u32,
        ) -> Result<Box<dyn Iterator<Item = Result<StreamChunk, GatewayError>> + Send>, GatewayError>
        {
            Ok(Box::new(
                vec![
                    Ok(StreamChunk::Delta("0123456789abcdef".into())),
                    Ok(StreamChunk::Usage {
                        tokens_generated: 0,
                        prompt_tokens: None,
                    }),
                ]
                .into_iter(),
            ))
        }
    }

    let st = state(1_000_000, 60, Arc::new(ZeroUsageBackend));
    let key = generar_key(&st);
    let quota = Arc::clone(&st.quota);
    let body = serde_json::json!({
        "model": "standard",
        "messages": [{"role": "user", "content": "hi"}],
        "stream": true,
        "max_tokens": 16,
    });
    let res = app(st)
        .oneshot(req_post("/v1/chat/completions", &key, &body))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let _ = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    assert_eq!(quota.snapshot().consumo_milli, 4);
}

#[tokio::test]
async fn chat_stream_panico_en_iterador_libera_hold() {
    struct PanicIter;
    impl Iterator for PanicIter {
        type Item = Result<StreamChunk, GatewayError>;
        fn next(&mut self) -> Option<Self::Item> {
            panic!("fallo inesperado en hilo SSE");
        }
    }
    struct PanicBackend;
    impl InferenceBackend for PanicBackend {
        fn complete(&self, _req: &ChatRequest, _cap: u32) -> Result<BackendOutput, GatewayError> {
            Err(GatewayError::BackendUnavailable)
        }
        fn stream(
            &self,
            _req: &ChatRequest,
            _cap: u32,
        ) -> Result<Box<dyn Iterator<Item = Result<StreamChunk, GatewayError>> + Send>, GatewayError>
        {
            Ok(Box::new(PanicIter))
        }
    }

    let st = state(1_000, 60, Arc::new(PanicBackend));
    let key = generar_key(&st);
    let quota = Arc::clone(&st.quota);
    let body = serde_json::json!({
        "model": "standard",
        "messages": [{"role": "user", "content": "boom"}],
        "stream": true,
        "max_tokens": 100,
    });
    let res = app(st)
        .oneshot(req_post("/v1/chat/completions", &key, &body))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    // Al consumir el cuerpo, el hilo SSE termina (por panic) y HoldGuard::drop
    // debe liberar el hold de 100 mCU.
    let _ = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    assert_eq!(quota.snapshot().saldo_milli, 1_000);
    assert_eq!(quota.snapshot().consumo_milli, 0);
}

// ─── iter-52 (F-51-07): OpenAI JSON rejection + global 2 MiB body cap ────

#[tokio::test]
async fn json_malformado_devuelve_sobre_openai() {
    let st = state(1_000_000, 60, Arc::new(FakeBackend { tokens: 1 }));
    let key = generar_key(&st);
    let router = app(st);
    for uri in ["/v1/chat/completions", "/message"] {
        let req = Request::builder()
            .method("POST")
            .uri(uri)
            .header("authorization", format!("Bearer {key}"))
            .header("content-type", "application/json")
            .body(Body::from("{invalid json"))
            .unwrap();
        let res = router.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST, "uri={uri}");
        assert_eq!(
            res.headers()
                .get("content-type")
                .and_then(|h| h.to_str().ok()),
            Some("application/json")
        );
        let v = body_json(res).await;
        assert_eq!(v["error"]["type"], "invalid_request_error");
        assert_eq!(v["error"]["code"], "invalid_request");
        assert!(v["error"]["message"]
            .as_str()
            .is_some_and(|m| !m.is_empty()));
    }
}

#[tokio::test]
async fn content_type_ausente_devuelve_415_openai() {
    let st = state(1_000_000, 60, Arc::new(FakeBackend { tokens: 1 }));
    let key = generar_key(&st);
    let req = Request::builder()
        .method("POST")
        .uri("/v1/chat/completions")
        .header("authorization", format!("Bearer {key}"))
        .body(Body::from(
            r#"{"model":"tiny","messages":[{"role":"user","content":"hi"}]}"#,
        ))
        .unwrap();
    let res = app(st).oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
    let v = body_json(res).await;
    assert_eq!(v["error"]["code"], "unsupported_media_type");
    assert_eq!(v["error"]["type"], "invalid_request_error");
}

#[tokio::test]
async fn cuerpo_mayor_a_2mib_devuelve_413_openai() {
    let st = state(1_000_000, 60, Arc::new(FakeBackend { tokens: 1 }));
    let key = generar_key(&st);
    let router = app(st);
    let oversized = vec![b'a'; moev_gateway::routes::MAX_HTTP_BODY_BYTES + 64];
    for uri in ["/v1/chat/completions", "/message"] {
        let req = Request::builder()
            .method("POST")
            .uri(uri)
            .header("authorization", format!("Bearer {key}"))
            .header("content-type", "application/json")
            .body(Body::from(oversized.clone()))
            .unwrap();
        let res = router.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE, "uri={uri}");
        let v = body_json(res).await;
        assert_eq!(v["error"]["code"], "payload_too_large");
        assert_eq!(v["error"]["type"], "invalid_request_error");
    }
}

#[tokio::test]
async fn m8b_minimo_1_mcu_rechazo_saldo_cero_y_receipt_id_invalido() {
    // 1. 1 token en M8B (tiny) truncaba a 0 mCU; ahora factura mínimo 1 mCU.
    let st = state(10, 60, Arc::new(FakeBackend { tokens: 1 }));
    let key = generar_key(&st);
    let quota = Arc::clone(&st.quota);
    let router = app(st);
    let body = serde_json::json!({
        "model": "tiny",
        "messages": [{"role": "user", "content": "hi"}],
        "max_tokens": 2,
    });
    let res = router
        .clone()
        .oneshot(req_post("/v1/chat/completions", &key, &body))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let v = body_json(res).await;
    assert_eq!(v["usage"]["cu_used_milli"], 1);
    assert_eq!(quota.snapshot().saldo_milli, 9);

    // 2. ID de receipt inválido se rechaza antes de consultar el ledger.
    let res_bad = router
        .oneshot(req_get("/v1/receipts/no-es-receipt", Some(&key)))
        .await
        .unwrap();
    assert_eq!(res_bad.status(), StatusCode::NOT_FOUND);

    // 3. Con saldo 0, max_tokens=2 en tiny se rechaza (hold mínimo = 1 mCU).
    let st_zero = state(0, 60, Arc::new(FakeBackend { tokens: 2 }));
    let key_zero = generar_key(&st_zero);
    let res_zero = app(st_zero)
        .oneshot(req_post("/v1/chat/completions", &key_zero, &body))
        .await
        .unwrap();
    assert_eq!(res_zero.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn peticion_sin_auth_con_cuerpo_gigante_devuelve_401_antes_de_buffer() {
    let st = state(1_000_000, 60, Arc::new(FakeBackend { tokens: 1 }));
    let oversized = vec![b'a'; moev_gateway::routes::MAX_HTTP_BODY_BYTES + 64];
    let req = Request::builder()
        .method("POST")
        .uri("/v1/chat/completions")
        .header("content-type", "application/json")
        .body(Body::from(oversized))
        .unwrap();
    let res = app(st).oneshot(req).await.unwrap();
    // auth_mw corre antes de OpenAiJson / buffering → 401, no 413 ni 400.
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

async fn issue_three_receipts(
    router: &axum::Router,
    key: &str,
) -> Vec<moev_gateway::receipts::SignedReceipt> {
    let mut receipts = Vec::new();
    for i in 0..3 {
        let req = Request::builder()
            .method("POST")
            .uri("/v1/chat/completions")
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {key}"))
            .body(Body::from(format!(
                r#"{{"model":"tiny","messages":[{{"role":"user","content":"msg-{i}"}}],"max_tokens":4}}"#
            )))
            .unwrap();
        let res = router.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let v = body_json(res).await;
        let rcpt: moev_gateway::receipts::SignedReceipt =
            serde_json::from_value(v["receipt"].clone()).unwrap();
        assert!(rcpt.verify());
        receipts.push(rcpt);
    }
    receipts
}

#[tokio::test]
async fn transparency_rfc6962_checkpoint_e_inclusion() {
    use moev_core::transparency::InclusionProof;
    use moev_gateway::receipts::{decode_hex, ReceiptInclusionBundle, SignedCheckpoint};

    let st = state(1_000_000, 60, Arc::new(FakeBackend { tokens: 2 }));
    let key = st.auth.generate_and_store().unwrap();
    let router = app(st);
    for path in [
        "/v1/transparency/checkpoint",
        "/v1/transparency/consistency?first=1",
        "/v1/receipts/rcpt-0000000000000000/proof",
    ] {
        assert_eq!(
            router
                .clone()
                .oneshot(req_get(path, None))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
    }
    let res_empty = router
        .clone()
        .oneshot(req_get("/v1/transparency/checkpoint", Some(&key)))
        .await
        .unwrap();
    let empty_ckpt: SignedCheckpoint = serde_json::from_value(body_json(res_empty).await).unwrap();
    assert_eq!(empty_ckpt.tree_size, 0);
    assert!(!empty_ckpt.log_persisted && !empty_ckpt.log_capped && empty_ckpt.verify());
    assert_eq!(
        decode_hex::<32>(&empty_ckpt.root_hash_hex).unwrap(),
        moev_core::transparency::empty_root()
    );
    let receipts = issue_three_receipts(&router, &key).await;
    let res_ckpt = router
        .clone()
        .oneshot(req_get("/v1/transparency/checkpoint", Some(&key)))
        .await
        .unwrap();
    let ckpt: SignedCheckpoint = serde_json::from_value(body_json(res_ckpt).await).unwrap();
    assert_eq!(ckpt.tree_size, 3);
    assert!(ckpt.verify() && ckpt.pubkey_hex == receipts[0].pubkey_hex);
    let root3 = decode_hex::<32>(&ckpt.root_hash_hex).unwrap();
    for (idx, rcpt) in receipts.iter().enumerate() {
        let uri = format!("/v1/receipts/{}/proof", rcpt.receipt_id);
        let res = router
            .clone()
            .oneshot(req_get(&uri, Some(&key)))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let b: ReceiptInclusionBundle = serde_json::from_value(body_json(res).await).unwrap();
        assert_eq!(b.leaf_index, idx as u64);
        assert_eq!(b.tree_size, 3);
        assert!(b.root_hash_hex == ckpt.root_hash_hex && b.checkpoint.verify());
        let proof = InclusionProof {
            leaf_index: b.leaf_index,
            tree_size: b.tree_size,
            audit_path: b
                .audit_path
                .iter()
                .map(|h| decode_hex::<32>(h).unwrap())
                .collect(),
        };
        assert!(proof.verify(&rcpt.canonical_bytes(), &root3).is_ok());
        assert!(proof.verify(b"forged-receipt", &root3).is_err());
    }
    let mut bad_spec = ckpt.clone();
    bad_spec.spec = "LEGACY".into();
    let mut bad_hex = ckpt;
    bad_hex.root_hash_hex = bad_hex.root_hash_hex.to_ascii_uppercase();
    assert!(!bad_spec.verify() && !bad_hex.verify());
}

#[tokio::test]
async fn transparency_rfc6962_consistencia_y_negativos_http() {
    use moev_core::transparency::ConsistencyProof;
    use moev_gateway::receipts::{decode_hex, ConsistencyProofBundle, ReceiptInclusionBundle};

    let st = state(1_000_000, 60, Arc::new(FakeBackend { tokens: 2 }));
    let key = st.auth.generate_and_store().unwrap();
    let router = app(st);
    let receipts = issue_three_receipts(&router, &key).await;
    let p1_uri = format!("/v1/receipts/{}/proof?tree_size=1", receipts[0].receipt_id);
    let b1: ReceiptInclusionBundle = serde_json::from_value(
        body_json(
            router
                .clone()
                .oneshot(req_get(&p1_uri, Some(&key)))
                .await
                .unwrap(),
        )
        .await,
    )
    .unwrap();
    let root1 = decode_hex::<32>(&b1.root_hash_hex).unwrap();
    let cbundle: ConsistencyProofBundle = serde_json::from_value(
        body_json(
            router
                .clone()
                .oneshot(req_get(
                    "/v1/transparency/consistency?first=1&second=3",
                    Some(&key),
                ))
                .await
                .unwrap(),
        )
        .await,
    )
    .unwrap();
    assert_eq!(cbundle.first_root_hex, b1.root_hash_hex);
    assert!(cbundle.checkpoint.verify() && cbundle.checkpoint.tree_size == 3);
    assert_eq!(cbundle.second_root_hex, cbundle.checkpoint.root_hash_hex);
    let root3 = decode_hex::<32>(&cbundle.second_root_hex).unwrap();
    let cproof = ConsistencyProof {
        first_size: cbundle.first_size,
        second_size: cbundle.second_size,
        proof: cbundle
            .proof
            .iter()
            .map(|h| decode_hex::<32>(h).unwrap())
            .collect(),
    };
    assert!(cproof.verify(&root1, &root3).is_ok());
    let same_b: ConsistencyProofBundle = serde_json::from_value(
        body_json(
            router
                .clone()
                .oneshot(req_get(
                    "/v1/transparency/consistency?first=3&second=3",
                    Some(&key),
                ))
                .await
                .unwrap(),
        )
        .await,
    )
    .unwrap();
    assert_eq!(same_b.proof, Vec::<String>::new());
    let bad_q = router
        .clone()
        .oneshot(req_get(
            "/v1/transparency/consistency?first=abc",
            Some(&key),
        ))
        .await
        .unwrap();
    assert_eq!(bad_q.status(), StatusCode::BAD_REQUEST);
    assert_eq!(body_json(bad_q).await["error"]["code"], "invalid_request");
    for bad_uri in [
        format!("/v1/receipts/{}/proof?tree_size=0", receipts[0].receipt_id),
        "/v1/transparency/consistency?first=0".to_string(),
        "/v1/transparency/consistency?first=4&second=3".to_string(),
        format!("/v1/receipts/{}/proof?tree_size=99", receipts[0].receipt_id),
    ] {
        let res = router
            .clone()
            .oneshot(req_get(&bad_uri, Some(&key)))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{bad_uri}");
    }
    for miss_uri in [
        "/v1/receipts/invalid-id/proof",
        "/v1/receipts/rcpt-0000000000000000/proof",
    ] {
        let res = router
            .clone()
            .oneshot(req_get(miss_uri, Some(&key)))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{miss_uri}");
    }
}

#[tokio::test]
async fn log_capped_rechaza_fail_closed_503() {
    let mut st = state(1_000_000, 60, Arc::new(FakeBackend { tokens: 2 }));
    st.receipts = Arc::new(moev_gateway::receipts::ReceiptSigner::from_seed_with_cap(
        [0x88; 32], 1,
    ));
    let key = st.auth.generate_and_store().unwrap();
    let router = app(st);
    let body = r#"{"model":"tiny","messages":[{"role":"user","content":"one"}],"max_tokens":4}"#;
    let r1 = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/chat/completions")
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {key}"))
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r1.status(), StatusCode::OK);
    let saldo_after_1 = body_json(r1).await["usage"]["saldo_milli"]
        .as_i64()
        .unwrap();

    let r2 = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/chat/completions")
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {key}"))
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r2.status(), StatusCode::SERVICE_UNAVAILABLE);

    let ckpt = body_json(
        router
            .oneshot(req_get("/v1/transparency/checkpoint", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(ckpt["tree_size"], 1);
    assert_eq!(ckpt["log_capped"], true);
    assert!(saldo_after_1 < 1_000_000);
}

#[allow(clippy::too_many_lines)]
#[tokio::test]
async fn r28_transparencia_persistente_y_hwm_anti_rollback() {
    let dir = std::env::temp_dir().join(format!(
        "moev-r28-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let log_path = dir.join("session.moevlog");
    let key_path = dir.join("receipt-key.bin");
    let cfg = GatewayConfig {
        volatile_keys: true,
        tee_tier_a: true,
        quota_mode: moev_gateway::QuotaMode::SessionLog,
        quota_log_path: log_path.clone(),
        receipt_key_path: Some(key_path.clone()),
        ..GatewayConfig::default()
    };

    let rid = {
        let st = AppState::from_config(&cfg).expect("arranque 1");
        let key = generar_key(&st);
        let router = app(st);
        // Verificar que `tee_tier_a = true` NO infla +20 % `cluster_rh_per_hour_mille`.
        let h = body_json(
            router
                .clone()
                .oneshot(req_get("/health", None))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(h["transparency_log_persisted"], true);
        assert_eq!(h["tee_attested"], false);
        assert_eq!(h["cluster_rh_per_hour_mille"], 1_500);
        // Mientras `router` sigue vivo reteniendo `<log>.lock`, un segundo
        // handle exclusivo DEBE fallar.
        let st2_res = AppState::from_config(&cfg);
        assert!(
            st2_res.is_err(),
            "segundo proceso simultáneo debe fallar por .lock"
        );
        let _ = (key, router);
        String::new()
    };
    let _ = rid;

    // Ahora con backend mock real sobre SessionLog persistente (MOEVLOG2).
    let rcpt_id = {
        let mut receipts = moev_gateway::ReceiptSigner::load_or_create_file(&key_path).unwrap();
        let quota = Arc::new(
            SessionLogQuota::open_signed(&log_path, 1_000_000, receipts.clone_signing_key())
                .unwrap(),
        );
        let pk = receipts.signing_pubkey_bytes();
        let state_ct = quota.persisted_transparency_state(&pk).unwrap().unwrap();
        receipts.hydrate_persisted(state_ct).unwrap();
        let st = AppState {
            auth: Arc::new(AuthService::new(Arc::new(VolatileKeyStore::default())).unwrap()),
            config: Arc::new(cfg.clone()),
            quota,
            backend: Arc::new(FakeBackend { tokens: 5 }),
            limiter: Arc::new(RateLimiter::new(60)),
            receipts: Arc::new(receipts),
            stream_sem: Arc::new(tokio::sync::Semaphore::new(
                moev_gateway::routes::MAX_CONCURRENT_STREAMS,
            )),
            metrics: Arc::new(moev_gateway::metrics::GatewayMetrics::default()),
            beacon: Arc::new(moev_gateway::beacon::BeaconState::default()),
        };
        let key = generar_key(&st);
        let router = app(st);
        let res = router
            .oneshot(req_post(
                "/v1/chat/completions",
                &key,
                &serde_json::json!({
                    "model": "tiny",
                    "messages": [{"role": "user", "content": "hola r28"}],
                    "max_tokens": 8
                }),
            ))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_json(res).await;
        body["receipt_id"].as_str().unwrap().to_string()
    };

    // Reinicio: `tree_size == 1`, `log_persisted == true` y `/proof` sirve la hoja tras reiniciar.
    {
        let st = AppState::from_config(&cfg).expect("reinicio con CTLF1/CTSH1/.hwm válidos");
        let key = generar_key(&st);
        let router = app(st);
        let h = body_json(
            router
                .clone()
                .oneshot(req_get("/health", None))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(h["transparency_log_persisted"], true);
        assert_eq!(h["transparency_tree_size"], 1);
        let pres = router
            .oneshot(req_get(
                &format!("/v1/receipts/{rcpt_id}/proof"),
                Some(&key),
            ))
            .await
            .unwrap();
        assert_eq!(pres.status(), StatusCode::OK);
        let pv = body_json(pres).await;
        assert_eq!(pv["checkpoint"]["log_persisted"], true);
        assert_eq!(pv["checkpoint"]["tree_size"], 1);
    }

    // Rollback: recrear `.moevlog` vacío manteniendo `.hwm` (tree_size=1) → fail-closed.
    {
        let mut fresh = moev_core::storage::SessionLog::create(&log_path).unwrap();
        fresh.append(1, br#"{"tokens":0,"milli":1000000}"#).unwrap();
        drop(fresh);
        let err = AppState::from_config(&cfg)
            .err()
            .expect("rollback debe abortar arranque");
        assert!(
            err.to_string().contains("rollback"),
            "error inesperado: {err}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn config_rechaza_claves_compuestas_y_metadata_dns() {
    assert!(GatewayConfig::load_from_str(r#"openai_api_key = "x""#).is_err());
    assert!(GatewayConfig::load_from_str(r#"my_secret = "x""#).is_err());
    assert!(GatewayConfig::load_from_str(r#"auth_token = "x""#).is_err());
    assert!(
        GatewayConfig::load_from_str(r#"backend_url = "http://metadata.google.internal""#).is_err()
    );
}

#[allow(clippy::too_many_lines)]
#[tokio::test]
async fn post_cluster_receipt_verifica_claves_rechaza_merkle_cero_y_replay() {
    use ed25519_dalek::SigningKey;
    use moev_core::cluster::{compute_cluster_id, ClusterReceipt, ShardReceipt};
    use moev_core::credit::{
        distribuir_cluster_cu, scaled_coord_bonus_mille, ClusterMember, HardwareClass,
        NodeHardware, Rol,
    };
    use moev_gateway::receipts::encode_hex;

    let dir = std::env::temp_dir().join(format!("moev-prk-cluster-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let log_path = dir.join("cluster.moevlog");
    let key_path = dir.join("receipt.key");

    let coord_key = SigningKey::from_bytes(&[0x41; 32]);
    let w1_key = SigningKey::from_bytes(&[0x42; 32]);
    let w2_key = SigningKey::from_bytes(&[0x43; 32]);
    let mut worker_pks = std::collections::BTreeMap::new();
    worker_pks.insert(0, encode_hex(coord_key.verifying_key().as_bytes()));
    worker_pks.insert(1, encode_hex(w1_key.verifying_key().as_bytes()));
    worker_pks.insert(2, encode_hex(w2_key.verifying_key().as_bytes()));

    let cfg = GatewayConfig {
        models: vec!["tiny".into()],
        volatile_keys: true,
        quota_mode: QuotaMode::SessionLog,
        quota_log_path: log_path,
        receipt_key_path: Some(key_path),
        cluster_coordinator_pubkey: Some(encode_hex(coord_key.verifying_key().as_bytes())),
        cluster_worker_pubkeys: worker_pks,
        ..GatewayConfig::default()
    };
    let st = AppState::from_config(&cfg).expect("state");
    let api_key = st.auth.generate_and_store().expect("api key");
    let router = app(st);

    // 1. `/health` reporta honestamente el fallback de beacon sin relays configurados.
    let h_res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/health")
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("health");
    let h_bytes = axum::body::to_bytes(h_res.into_body(), 65_536)
        .await
        .expect("body");
    let h_json: serde_json::Value = serde_json::from_slice(&h_bytes).expect("json");
    assert_eq!(h_json["beacon_source"], "single-gateway-blake3-fallback");

    // 2. Construir un `ClusterReceipt` válido con `shards_merkle_root != 0`.
    let cid = compute_cluster_id(0, &[1, 2], "gpt-oss-20b").expect("cid");
    let c_hw = NodeHardware::new(HardwareClass::Coordinator, false);
    let w_hw = NodeHardware::new(HardwareClass::Worker8GB, false);
    let members = vec![
        ClusterMember {
            node_id: 0,
            hw: c_hw,
            rol: Rol::Coordinator,
        },
        ClusterMember {
            node_id: 1,
            hw: w_hw,
            rol: Rol::Decode,
        },
        ClusterMember {
            node_id: 2,
            hw: w_hw,
            rol: Rol::Decode,
        },
    ];
    let alloc =
        distribuir_cluster_cu(57_600, &members, scaled_coord_bonus_mille(2)).expect("alloc");
    let s0 = ShardReceipt::sign(
        cid,
        77,
        0,
        c_hw,
        Rol::Coordinator,
        0,
        0,
        alloc.shares[0].1,
        1_797_980_000,
        &coord_key,
    );
    let s1 = ShardReceipt::sign(
        cid,
        77,
        1,
        w_hw,
        Rol::Decode,
        0,
        12,
        alloc.shares[1].1,
        1_797_980_000,
        &w1_key,
    );
    let s2 = ShardReceipt::sign(
        cid,
        77,
        2,
        w_hw,
        Rol::Decode,
        12,
        24,
        alloc.shares[2].1,
        1_797_980_000,
        &w2_key,
    );
    let rcpt = ClusterReceipt::build_and_sign(
        cid,
        77,
        0,
        "gpt-oss-20b",
        57_600,
        vec![s0, s1, s2],
        1_797_980_000,
        &coord_key,
    )
    .expect("rcpt");
    assert_ne!(rcpt.shards_merkle_root, [0_u8; 32]);

    let to_body = |r: &ClusterReceipt, root_hex: String| {
        serde_json::json!({
            "cluster_id_hex": encode_hex(&r.cluster_id),
            "session_id": r.session_id,
            "coordinator_id": r.coordinator_id,
            "model_id": r.model_id,
            "gross_milli": r.gross_milli,
            "fee_milli": r.fee_milli,
            "net_pool_milli": r.net_pool_milli,
            "dust_milli": r.dust_milli,
            "coord_bonus_milli": r.coord_bonus_milli,
            "shards_merkle_root_hex": root_hex,
            "ts_secs": r.ts_secs,
            "coordinator_pubkey_hex": encode_hex(&r.coordinator_pubkey),
            "coordinator_sig_hex": encode_hex(&r.coordinator_sig),
            "distribution": r.distribution,
            "shards": r.shards.iter().map(|s| serde_json::json!({
                "cluster_id_hex": encode_hex(&s.cluster_id),
                "session_id": s.session_id,
                "node_id": s.node_id,
                "hardware_class": s.hw.class.as_str(),
                "tee_tier_a": false,
                "rol": match s.rol {
                    Rol::Decode => "decode",
                    Rol::Prefill => "prefill",
                    Rol::Frio => "frio",
                    Rol::Auditoria => "auditoria",
                    Rol::Coordinator => "coordinator",
                },
                "layer_start": s.layer_start,
                "layer_end": s.layer_end,
                "cu_earned_milli": s.cu_earned_milli,
                "ts_secs": s.ts_secs,
                "pubkey_hex": encode_hex(&s.pubkey),
                "sig_hex": encode_hex(&s.sig),
            })).collect::<Vec<_>>(),
        })
        .to_string()
    };

    // Raíz Merkle todo ceros → 400.
    let zero_res = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/cluster/receipt")
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {api_key}"))
                .body(Body::from(to_body(&rcpt, "0".repeat(64))))
                .expect("req"),
        )
        .await
        .expect("res");
    assert_eq!(zero_res.status(), StatusCode::BAD_REQUEST);

    // Recibo válido → 200.
    let good_body = to_body(&rcpt, encode_hex(&rcpt.shards_merkle_root));
    let ok_res = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/cluster/receipt")
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {api_key}"))
                .body(Body::from(good_body.clone()))
                .expect("req"),
        )
        .await
        .expect("res");
    assert_eq!(ok_res.status(), StatusCode::OK);
    let ok_json = body_json(ok_res).await;
    assert!(
        ok_json["collateral_accrued_milli"].as_u64().unwrap_or(0) > 0,
        "el recibo CLCR1 debe acumular colateral en memoria"
    );
    let col_res = router
        .clone()
        .oneshot(req_get("/v1/earnings/collateral/1", Some(&api_key)))
        .await
        .expect("colateral");
    assert_eq!(col_res.status(), StatusCode::OK);
    let col_json = body_json(col_res).await;
    let col_pending = col_json["pending_milli"].as_u64().unwrap_or(0);
    let col_withdrawable = col_json["withdrawable_milli"].as_u64().unwrap_or(0);
    assert_eq!(col_pending + col_withdrawable, alloc.shares[1].1);

    // Replay del mismo `(cluster_id, session_id)` → 400.
    let replay_res = router
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/cluster/receipt")
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {api_key}"))
                .body(Body::from(good_body))
                .expect("req"),
        )
        .await
        .expect("res");
    assert_eq!(replay_res.status(), StatusCode::BAD_REQUEST);

    let _ = std::fs::remove_dir_all(&dir);
}

fn cfg_correctness(
    log_path: &std::path::Path,
    threshold: Option<usize>,
    keys: &[(u64, &ed25519_dalek::SigningKey)],
) -> GatewayConfig {
    let mut c = GatewayConfig {
        models: vec!["tiny".into(), "high".into()],
        volatile_keys: true,
        quota_mode: QuotaMode::SessionLog,
        quota_log_path: log_path.to_path_buf(),
        quota_initial_milli: 50_000_000,
        rate_limit_per_min: 10_000,
        ..GatewayConfig::default()
    };
    if let Some(t) = threshold {
        c.audit_certificate_threshold = t;
    }
    for (nid, k) in keys {
        c.audit_auditor_pubkeys.insert(
            *nid,
            moev_gateway::receipts::encode_hex(k.verifying_key().as_bytes()),
        );
    }
    c.validate().expect("config correctness válida");
    c
}

/// Financia el fondo de auditoría (`CLCR1` vía `high` + `X-Cluster-Id`) y emite
/// receipts `tiny` hasta que uno salga muestreado; devuelve `(receipt_hash_hex,
/// receipt_ts_secs, cu_used_milli)` del primer trabajo de `/v1/audit/work`.
async fn fund_audit_pool_y_mint_receipt(
    router: &Router,
    key: &str,
    tag: &str,
) -> (String, u64, u64) {
    let funding = serde_json::json!({
        "model": "high",
        "messages": [{"role": "user", "content": format!("{tag}-fondo")}],
        "max_tokens": 8,
    });
    let fres = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/chat/completions")
                .header("authorization", format!("Bearer {key}"))
                .header("content-type", "application/json")
                .header("x-cluster-id", format!("cluster-{tag}"))
                .body(Body::from(funding.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(fres.status(), StatusCode::OK);
    let mut sampled = false;
    for i in 0..600 {
        let body = serde_json::json!({
            "model": "tiny",
            "messages": [{"role": "user", "content": format!("{tag}-muestra-{i}")}],
            "max_tokens": 8,
        });
        let res = router
            .clone()
            .oneshot(req_post("/v1/chat/completions", key, &body))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        if body_json(res).await["audit_sampled"] == true {
            sampled = true;
            break;
        }
    }
    assert!(sampled, "debe salir un receipt muestreado en 600 intentos");
    let work = body_json(
        router
            .clone()
            .oneshot(req_get("/v1/audit/work", Some(key)))
            .await
            .unwrap(),
    )
    .await;
    // La petición de financiación también puede salir muestreada (800_000
    // mCU): hay que localizar el receipt de 40_000 mCU, no asumir jobs[0].
    let job = work["jobs"]
        .as_array()
        .expect("jobs")
        .iter()
        .find(|j| j["receipt"]["cu_used_milli"] == 40_000)
        .expect("job muestreado de 40_000 mCU");
    (
        job["receipt_hash_hex"].as_str().expect("rh").to_string(),
        job["receipt_ts_secs"].as_u64().expect("ts"),
        job["receipt"]["cu_used_milli"].as_u64().expect("cu"),
    )
}

fn correctness_claims_json(
    claims: &[moev_prefill::multicall::ChunkClaim],
) -> Vec<serde_json::Value> {
    claims
        .iter()
        .map(|c| {
            let entries: Vec<serde_json::Value> = c
                .proof
                .entries
                .iter()
                .map(|e| {
                    serde_json::json!({
                        "index": e.index,
                        "sign": e.sign,
                        "exp": e.exp,
                        "mantissa_hi": e.mantissa_hi,
                    })
                })
                .collect();
            serde_json::json!({
                "index": c.index,
                "start": c.start,
                "len": c.len,
                "dim": c.proof.dim,
                "entries": entries,
                "digest_hex": moev_gateway::receipts::encode_hex(&c.proof.digest),
            })
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn correctness_verdict_json(
    trace_id: [u8; 32],
    receipt_hash: [u8; 32],
    auditor_node_id: u64,
    kind: moev_core::correctness::CorrectnessVerdictKind,
    overlap_mille: u16,
    chunks_checked: u16,
    ts_secs: u64,
    key: &ed25519_dalek::SigningKey,
) -> serde_json::Value {
    let v = moev_core::correctness::CorrectnessVerdict::sign(
        trace_id,
        receipt_hash,
        1,
        auditor_node_id,
        kind,
        overlap_mille,
        chunks_checked,
        ts_secs,
        key,
    )
    .expect("firmar veredicto");
    serde_json::json!({
        "trace_id_hex": moev_gateway::receipts::encode_hex(&v.trace_id),
        "auditor_node_id": v.auditor_node_id,
        "kind": v.kind as u8,
        "overlap_mille": v.overlap_mille,
        "chunks_checked": v.chunks_checked,
        "ts_secs": v.ts_secs,
        "pubkey_hex": moev_gateway::receipts::encode_hex(key.verifying_key().as_bytes()),
        "sig_hex": moev_gateway::receipts::encode_hex(&v.sig),
    })
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn iter79_correctness_e2e_3_de_5_certifica_paga_y_negativos() {
    use ed25519_dalek::{SigningKey, VerifyingKey};
    use moev_core::correctness::{CorrectnessCertificate, CorrectnessVerdictKind};
    use moev_core::toploc::{TopLocEntry, TopLocProof};
    use moev_gateway::receipts::{decode_hex, decode_hex_vec, encode_hex};
    use moev_prefill::multicall::{ChunkClaim, ChunkOpening, TraceCommitment};
    use std::collections::BTreeMap;

    let dir = std::env::temp_dir().join(format!("moev-gw-corr79-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("tmp dir");
    let log_path = dir.join("session.moevlog");
    let k2 = SigningKey::from_bytes(&[0xB2; 32]);
    let k3 = SigningKey::from_bytes(&[0xB3; 32]);
    let k4 = SigningKey::from_bytes(&[0xB4; 32]);
    let k5 = SigningKey::from_bytes(&[0xB5; 32]);
    let k6 = SigningKey::from_bytes(&[0xB6; 32]);
    let k9 = SigningKey::from_bytes(&[0xB9; 32]);
    let cfg = cfg_correctness(
        &log_path,
        None,
        &[(2, &k2), (3, &k3), (4, &k4), (5, &k5), (6, &k6)],
    );
    assert_eq!(cfg.audit_certificate_threshold, 3, "default iter-79 = 3");
    let quota = Arc::new(SessionLogQuota::open(&log_path, 50_000_000).expect("quota"));
    let (st, key) = session_state(cfg, &quota, 0xB0);
    let router = app(st);

    // Estado inicial: umbral 3, mayoría estricta, contadores a cero.
    let sv = body_json(
        router
            .clone()
            .oneshot(req_get("/v1/audit/status", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(sv["audit_correctness_threshold"], 3);
    assert_eq!(sv["audit_correctness_strict_majority"], true);
    assert_eq!(sv["audit_traces_persisted"], 0);
    assert_eq!(sv["audit_correctness_certificates_persisted"], 0);
    assert_eq!(sv["audit_correctness_reward_per_mille"], 100);
    assert_eq!(sv["audit_correctness_certificate_kind"], 10);

    let (receipt_hash_hex, receipt_ts, cu) =
        fund_audit_pool_y_mint_receipt(&router, &key, "iter79").await;
    assert_eq!(cu, 40_000);
    let receipt_hash = decode_hex::<32>(&receipt_hash_hex).expect("rh");

    let claims: Vec<ChunkClaim> = (0..3_u32)
        .map(|i| {
            let fi = f32::from(u8::try_from(i).expect("u8"));
            let mut act = [0.1_f32; 8];
            act[0] = 0.5 + fi;
            act[7] = -1.0 - fi;
            ChunkClaim::new(i, u64::from(i) * 8, 8, &act, 8)
        })
        .collect();
    let commit = serde_json::json!({
        "receipt_hash_hex": receipt_hash_hex,
        "model_id": "tiny",
        "chunk_tokens": 8,
        "calls": 2,
        "top_k": 8,
        "claims": correctness_claims_json(&claims),
    });
    let cres = router
        .clone()
        .oneshot(req_post("/v1/audit/correctness/commit", &key, &commit))
        .await
        .unwrap();
    assert_eq!(cres.status(), StatusCode::OK);
    let cv = body_json(cres).await;
    assert_eq!(cv["accepted"], true);
    assert_eq!(cv["spec"], "AUCT1");
    assert_eq!(cv["idempotent"], false);
    assert_eq!(cv["sample_size"], 2);
    assert_eq!(cv["persisted_kind"], 12);
    assert_eq!(cv["threshold"], 3);
    assert_eq!(cv["chunk_count"], 3);
    assert_eq!(cv["transcript_tokens"], 24);
    let trace_id_hex = cv["trace_id_hex"].as_str().expect("tid").to_string();
    let trace_id = decode_hex::<32>(&trace_id_hex).expect("tid hex");
    let sample_indices = cv["sample_indices"].as_array().expect("idx").clone();
    assert_eq!(sample_indices.len(), 2);
    assert!(sample_indices
        .iter()
        .all(|v| v.as_u64().is_some_and(|i| i < 3)));

    // Idempotente por `trace_id`.
    let cres2 = router
        .clone()
        .oneshot(req_post("/v1/audit/correctness/commit", &key, &commit))
        .await
        .unwrap();
    assert_eq!(cres2.status(), StatusCode::OK);
    let cv2 = body_json(cres2).await;
    assert_eq!(cv2["idempotent"], true);
    assert_eq!(cv2["trace_id_hex"], trace_id_hex);
    assert_eq!(quota.audit_trace_count(), 1);

    // Negativos de commit.
    let mut layout = commit.clone();
    layout["claims"][1]["start"] = serde_json::json!(9);
    let mut digest = commit.clone();
    digest["claims"][0]["digest_hex"] = serde_json::json!("0".repeat(64));
    let mut unknown = commit.clone();
    unknown["receipt_hash_hex"] = serde_json::json!("ab".repeat(32));
    let mut model = commit.clone();
    model["model_id"] = serde_json::json!("high");
    let mut calls0 = commit.clone();
    calls0["calls"] = serde_json::json!(0);
    let mut topk = commit.clone();
    topk["top_k"] = serde_json::json!(257);
    for (name, b) in [
        ("layout", layout),
        ("digest", digest),
        ("receipt", unknown),
        ("model", model),
        ("calls", calls0),
        ("top_k", topk),
    ] {
        let r = router
            .clone()
            .oneshot(req_post("/v1/audit/correctness/commit", &key, &b))
            .await
            .unwrap();
        assert_eq!(
            r.status(),
            StatusCode::BAD_REQUEST,
            "commit negativo {name}"
        );
    }

    // Muestra determinista y aperturas verificables localmente.
    let sres = router
        .clone()
        .oneshot(req_get(
            &format!("/v1/audit/correctness/sample/{trace_id_hex}"),
            Some(&key),
        ))
        .await
        .unwrap();
    assert_eq!(sres.status(), StatusCode::OK);
    let sv = body_json(sres).await;
    assert_eq!(sv["sample_size"], 2);
    assert_eq!(
        sv["sample_indices"],
        serde_json::Value::Array(sample_indices.clone())
    );
    assert_eq!(sv["chunk_count"], 3);
    assert_eq!(sv["transcript_tokens"], 24);
    assert_eq!(sv["certified"], false);
    let commitment = TraceCommitment::from_claims(&claims, 8).expect("compromiso");
    assert_eq!(
        encode_hex(&commitment.root),
        sv["trace_root_hex"].as_str().expect("root")
    );
    let sample = sv["sample"].as_array().expect("sample").clone();
    assert_eq!(sample.len(), 2);
    for (opening_json, idx) in sample.iter().zip(sample_indices.iter()) {
        assert_eq!(opening_json["index"], *idx);
        let entries: Vec<TopLocEntry> = opening_json["entries"]
            .as_array()
            .expect("entries")
            .iter()
            .map(|e| TopLocEntry {
                index: u32::try_from(e["index"].as_u64().expect("i")).expect("u32"),
                sign: u8::try_from(e["sign"].as_u64().expect("s")).expect("u8"),
                exp: u8::try_from(e["exp"].as_u64().expect("e")).expect("u8"),
                mantissa_hi: u8::try_from(e["mantissa_hi"].as_u64().expect("m")).expect("u8"),
            })
            .collect();
        let audit_path: Vec<[u8; 32]> = opening_json["audit_path"]
            .as_array()
            .expect("path")
            .iter()
            .map(|h| decode_hex::<32>(h.as_str().expect("h")).expect("hex"))
            .collect();
        let claim = ChunkClaim {
            index: u32::try_from(opening_json["index"].as_u64().expect("idx")).expect("u32"),
            start: opening_json["start"].as_u64().expect("start"),
            len: opening_json["len"].as_u64().expect("len"),
            proof: TopLocProof {
                dim: u32::try_from(opening_json["dim"].as_u64().expect("dim")).expect("u32"),
                entries,
                digest: decode_hex::<32>(opening_json["digest_hex"].as_str().expect("d"))
                    .expect("hex"),
            },
        };
        assert_eq!(
            encode_hex(&claim.leaf_hash()),
            opening_json["leaf_hash_hex"].as_str().expect("lh")
        );
        assert!(
            ChunkOpening { claim, audit_path }.verify(&commitment),
            "apertura {idx} verificable"
        );
    }
    let work = body_json(
        router
            .clone()
            .oneshot(req_get("/v1/audit/correctness/work", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(work["count"], 1);
    assert_eq!(work["jobs"][0]["trace_id_hex"], trace_id_hex);
    assert_eq!(work["threshold"], 3);

    // 1.º y 2.º Valid (< umbral 3): aún sin certificado ni pago.
    let v2 = correctness_verdict_json(
        trace_id,
        receipt_hash,
        2,
        CorrectnessVerdictKind::Valid,
        1_000,
        2,
        receipt_ts,
        &k2,
    );
    let vv = body_json(
        router
            .clone()
            .oneshot(req_post("/v1/audit/correctness/verdict", &key, &v2))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(vv["correctness_certificate_persisted"], false);
    assert_eq!(vv["valid_verdicts"], 1);
    assert_eq!(vv["correctness_paid_total_milli"], 0);
    let v3 = correctness_verdict_json(
        trace_id,
        receipt_hash,
        3,
        CorrectnessVerdictKind::Valid,
        1_000,
        2,
        receipt_ts,
        &k3,
    );
    let vv = body_json(
        router
            .clone()
            .oneshot(req_post("/v1/audit/correctness/verdict", &key, &v3))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(vv["valid_verdicts"], 2);
    assert_eq!(vv["correctness_certificate_persisted"], false);
    assert_eq!(quota.audit_correctness_certificate_count(), 0);
    assert_eq!(quota.audit_correctness_payout_count(), 0);

    // Negativos de veredicto.
    let r = router
        .clone()
        .oneshot(req_post("/v1/audit/correctness/verdict", &key, &v2))
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::BAD_REQUEST, "duplicado");
    let v9 = correctness_verdict_json(
        trace_id,
        receipt_hash,
        9,
        CorrectnessVerdictKind::Valid,
        1_000,
        2,
        receipt_ts,
        &k9,
    );
    let r = router
        .clone()
        .oneshot(req_post("/v1/audit/correctness/verdict", &key, &v9))
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::BAD_REQUEST, "no registrado");
    let mut wrong_pk = correctness_verdict_json(
        trace_id,
        receipt_hash,
        5,
        CorrectnessVerdictKind::Valid,
        1_000,
        2,
        receipt_ts,
        &k5,
    );
    wrong_pk["pubkey_hex"] = serde_json::json!(encode_hex(k6.verifying_key().as_bytes()));
    let r = router
        .clone()
        .oneshot(req_post("/v1/audit/correctness/verdict", &key, &wrong_pk))
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::BAD_REQUEST, "pubkey ajena");
    let mut bad_sig = correctness_verdict_json(
        trace_id,
        receipt_hash,
        5,
        CorrectnessVerdictKind::Valid,
        1_000,
        2,
        receipt_ts,
        &k5,
    );
    let mut sig_hex = bad_sig["sig_hex"].as_str().expect("sig").to_string();
    let flip = if sig_hex.starts_with('0') { "1" } else { "0" };
    sig_hex.replace_range(0..1, flip);
    bad_sig["sig_hex"] = serde_json::json!(sig_hex);
    let r = router
        .clone()
        .oneshot(req_post("/v1/audit/correctness/verdict", &key, &bad_sig))
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::BAD_REQUEST, "firma alterada");
    let v5_chunks = correctness_verdict_json(
        trace_id,
        receipt_hash,
        5,
        CorrectnessVerdictKind::Valid,
        1_000,
        1,
        receipt_ts,
        &k5,
    );
    let r = router
        .clone()
        .oneshot(req_post("/v1/audit/correctness/verdict", &key, &v5_chunks))
        .await
        .unwrap();
    assert_eq!(
        r.status(),
        StatusCode::BAD_REQUEST,
        "chunks_checked incoherente"
    );
    let v5_overlap = correctness_verdict_json(
        trace_id,
        receipt_hash,
        5,
        CorrectnessVerdictKind::Valid,
        749,
        2,
        receipt_ts,
        &k5,
    );
    let r = router
        .clone()
        .oneshot(req_post("/v1/audit/correctness/verdict", &key, &v5_overlap))
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::BAD_REQUEST, "overlap < 750");
    let v5_old = correctness_verdict_json(
        trace_id,
        receipt_hash,
        5,
        CorrectnessVerdictKind::Valid,
        1_000,
        2,
        receipt_ts + 86_401,
        &k5,
    );
    let r = router
        .clone()
        .oneshot(req_post("/v1/audit/correctness/verdict", &key, &v5_old))
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::BAD_REQUEST, "fuera de ventana");

    // Mismatch del nodo 4: se persiste pero no suma ni certifica.
    let v4_m = correctness_verdict_json(
        trace_id,
        receipt_hash,
        4,
        CorrectnessVerdictKind::Mismatch,
        0,
        2,
        receipt_ts,
        &k4,
    );
    let r = router
        .clone()
        .oneshot(req_post("/v1/audit/correctness/verdict", &key, &v4_m))
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let vv = body_json(r).await;
    assert_eq!(vv["valid_verdicts"], 2);
    assert_eq!(vv["correctness_certificate_persisted"], false);

    // 3.º Valid (nodo 5): AUCC1 + AUPC1 3 × 4.000 = 12.000.
    let v5 = correctness_verdict_json(
        trace_id,
        receipt_hash,
        5,
        CorrectnessVerdictKind::Valid,
        1_000,
        2,
        receipt_ts,
        &k5,
    );
    let r = router
        .clone()
        .oneshot(req_post("/v1/audit/correctness/verdict", &key, &v5))
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let vv = body_json(r).await;
    assert_eq!(vv["valid_verdicts"], 3);
    assert_eq!(vv["correctness_certificate_persisted"], true);
    assert_eq!(vv["correctness_certificate_kind"], 10);
    assert_eq!(vv["cu_auditado_milli"], 40_000);
    assert_eq!(vv["correctness_paid_total_milli"], 12_000);
    assert_eq!(vv["correctness_paid_per_verifier_milli"], 4_000);
    assert_eq!(vv["correctness_pool_capped"], false);
    assert_eq!(vv["correctness_settlement_applied"], true);
    assert_eq!(vv["correctness_payout_kind"], 13);
    let cert_id_hex = vv["correctness_certificate_id_hex"]
        .as_str()
        .expect("cert id")
        .to_string();
    // Traza ya certificada: veredictos posteriores se rechazan.
    let v4 = correctness_verdict_json(
        trace_id,
        receipt_hash,
        4,
        CorrectnessVerdictKind::Valid,
        1_000,
        2,
        receipt_ts,
        &k4,
    );
    let r = router
        .clone()
        .oneshot(req_post("/v1/audit/correctness/verdict", &key, &v4))
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::BAD_REQUEST, "traza ya certificada");

    // GET certificado: ETag fuerte, caché inmutable, AUCC1 verificable 3-de-5.
    let gres = router
        .clone()
        .oneshot(req_get(
            &format!("/v1/audit/correctness/certificate/{trace_id_hex}"),
            Some(&key),
        ))
        .await
        .unwrap();
    assert_eq!(gres.status(), StatusCode::OK);
    let etag = gres
        .headers()
        .get("etag")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let cache = gres
        .headers()
        .get("cache-control")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    assert_eq!(etag, Some(format!("\"{cert_id_hex}\"")));
    assert!(cache.unwrap_or_default().contains("immutable"));
    let cert_body = body_json(gres).await;
    assert_eq!(cert_body["spec"], "AUCC1");
    assert_eq!(cert_body["auditors"], 3);
    assert_eq!(cert_body["threshold"], 3);
    assert_eq!(cert_body["persisted_kind"], 10);
    assert_eq!(cert_body["sample_size"], 2);
    assert_eq!(cert_body["verdicts"].as_array().map(Vec::len), Some(3));
    let raw = decode_hex_vec(cert_body["certificate_hex"].as_str().expect("hex"), 20_000)
        .expect("hex cert");
    let cert = CorrectnessCertificate::decode_strict(&raw).expect("AUCC1 estricto");
    assert_eq!(encode_hex(&cert.certificate_id()), cert_id_hex);
    assert_eq!(cert.trace_id(), trace_id);
    let mut keys: BTreeMap<u64, VerifyingKey> = BTreeMap::new();
    for (nid, k) in [(2_u64, &k2), (3, &k3), (4, &k4), (5, &k5), (6, &k6)] {
        keys.insert(nid, k.verifying_key());
    }
    assert_eq!(cert.verify(&keys, 3).expect("3-de-5"), 3);
    assert_eq!(quota.audit_correctness_payout_records().len(), 1);
    let pay = moev_core::credit::AuditPayoutRecord::decode_correctness_strict(
        &quota.audit_correctness_payout_records()[0],
    )
    .expect("AUPC1 estricto");
    assert_eq!(pay.certificate_id, cert.certificate_id());
    assert_eq!(pay.receipt_hash, receipt_hash);
    assert_eq!(pay.cu_auditado_milli, 40_000);
    assert_eq!(pay.per_auditor_milli, 4_000);
    assert_eq!(pay.total_milli, 12_000);
    assert_eq!(pay.entries, vec![(2, 4_000), (3, 4_000), (5, 4_000)]);

    // Work vacío tras certificar; 404 para trazas desconocidas.
    let work2 = body_json(
        router
            .clone()
            .oneshot(req_get("/v1/audit/correctness/work", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(work2["jobs"].as_array().map(Vec::len), Some(0));
    let missing = "00".repeat(32);
    assert_eq!(
        router
            .clone()
            .oneshot(req_get(
                &format!("/v1/audit/correctness/sample/{missing}"),
                Some(&key)
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        router
            .clone()
            .oneshot(req_get(
                &format!("/v1/audit/correctness/certificate/{missing}"),
                Some(&key)
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );

    // Estado final: doble entrada conservada (fondo 24.000 − 12.000 = 12.000).
    let sv = body_json(
        router
            .clone()
            .oneshot(req_get("/v1/audit/status", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(sv["audit_traces_persisted"], 1);
    assert_eq!(sv["audit_correctness_verdicts_persisted"], 4);
    assert_eq!(sv["audit_correctness_certificates_persisted"], 1);
    assert_eq!(sv["audit_correctness_payouts_persisted"], 1);
    assert_eq!(sv["audit_correctness_paid_total_milli"], 12_000);
    assert_eq!(sv["auditor_correctness_balances_milli"]["2"], 4_000);
    assert_eq!(sv["auditor_correctness_balances_milli"]["3"], 4_000);
    assert_eq!(sv["auditor_correctness_balances_milli"]["5"], 4_000);
    assert_eq!(
        sv["auditor_correctness_balances_milli"]["4"],
        serde_json::Value::Null
    );
    assert_eq!(sv["audit_pool_remaining_milli"], 12_000);
    assert_eq!(sv["audit_paid_total_milli"], 0);
    assert_eq!(sv["audit_pool_retained_milli"], 24_000);
    assert_eq!(sv["audit_pool_conserves"], true);
    assert_eq!(sv["audit_pool_no_debt"], true);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn iter79_recovery_aucc1_sin_aupc1_al_reiniciar() {
    use ed25519_dalek::SigningKey;
    use moev_core::correctness::{
        correctness_trace_id, CorrectnessCertificate, CorrectnessVerdict, CorrectnessVerdictKind,
    };
    use moev_core::credit::AuditPayoutRecord;
    use moev_gateway::correctness::CorrectnessTrace;
    use moev_gateway::receipts::{decode_hex, encode_hex};
    use moev_prefill::multicall::{ChunkClaim, TraceCommitment};

    let dir = std::env::temp_dir().join(format!("moev-gw-corrrec79-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("tmp dir");
    let log_path = dir.join("session.moevlog");
    let k2 = SigningKey::from_bytes(&[0xC2; 32]);
    let k3 = SigningKey::from_bytes(&[0xC3; 32]);
    let k4 = SigningKey::from_bytes(&[0xC4; 32]);
    let cfg = || cfg_correctness(&log_path, None, &[(2, &k2), (3, &k3), (4, &k4)]);

    let quota1 = Arc::new(SessionLogQuota::open(&log_path, 50_000_000).expect("quota1"));
    let (st1, key1) = session_state(cfg(), &quota1, 0xC0);
    let router1 = app(st1);
    let (receipt_hash_hex, receipt_ts, cu) =
        fund_audit_pool_y_mint_receipt(&router1, &key1, "iter79rec").await;
    assert_eq!(cu, 40_000);
    let receipt_hash = decode_hex::<32>(&receipt_hash_hex).expect("rh");
    let claims: Vec<ChunkClaim> = (0..3_u32)
        .map(|i| {
            let fi = f32::from(u8::try_from(i).expect("u8"));
            let mut act = [0.2_f32; 8];
            act[0] = 1.0 + fi;
            ChunkClaim::new(i, u64::from(i) * 8, 8, &act, 8)
        })
        .collect();
    let commitment = TraceCommitment::from_claims(&claims, 8).expect("compromiso");
    let trace_id = correctness_trace_id(&receipt_hash, &commitment.root, 24, 8, 3, 2, 8, "tiny");
    let trace = CorrectnessTrace {
        trace_id,
        receipt_hash,
        receipt_ts_secs: receipt_ts,
        accused_node_id: 1,
        chunk_tokens: 8,
        calls: 2,
        top_k: 8,
        model_id: "tiny".into(),
        created_ts_secs: receipt_ts,
        commitment,
        claims,
    };
    quota1
        .record_audit_trace(&trace.to_record())
        .expect("AUCT1");
    let cert = CorrectnessCertificate {
        receipt_hash,
        trace_root: trace.commitment.root,
        transcript_tokens: 24,
        chunk_tokens: 8,
        chunk_count: 3,
        calls: 2,
        top_k: 8,
        model_id: "tiny".into(),
        accused_node_id: 1,
        created_ts_secs: receipt_ts,
        verdicts: vec![
            CorrectnessVerdict::sign(
                trace_id,
                receipt_hash,
                1,
                2,
                CorrectnessVerdictKind::Valid,
                1_000,
                2,
                receipt_ts,
                &k2,
            )
            .expect("v2"),
            CorrectnessVerdict::sign(
                trace_id,
                receipt_hash,
                1,
                3,
                CorrectnessVerdictKind::Valid,
                1_000,
                2,
                receipt_ts,
                &k3,
            )
            .expect("v3"),
            CorrectnessVerdict::sign(
                trace_id,
                receipt_hash,
                1,
                4,
                CorrectnessVerdictKind::Valid,
                1_000,
                2,
                receipt_ts,
                &k4,
            )
            .expect("v4"),
        ],
    };
    // Crash: AUCC1 persistido sin AUPC1.
    quota1
        .record_audit_correctness_certificate(&cert.encode())
        .expect("crash: AUCC1 sin AUPC1");
    assert_eq!(quota1.audit_correctness_payout_records().len(), 0);
    drop(router1);
    drop(quota1);

    // Reinicio: recovery al arranque liquida AUPC1 desde el receipt persistido.
    let quota2 = Arc::new(SessionLogQuota::open(&log_path, 50_000_000).expect("quota2"));
    let (st2, key2) = session_state(cfg(), &quota2, 0xC1);
    let router2 = app(st2);
    assert_eq!(quota2.audit_correctness_payout_records().len(), 1);
    let rec =
        AuditPayoutRecord::decode_correctness_strict(&quota2.audit_correctness_payout_records()[0])
            .expect("AUPC1 estricto");
    assert_eq!(rec.certificate_id, cert.certificate_id());
    assert_eq!(rec.receipt_hash, receipt_hash);
    assert_eq!(rec.cu_auditado_milli, 40_000);
    assert_eq!(rec.per_auditor_milli, 4_000);
    assert_eq!(rec.total_milli, 12_000);
    let sv2 = body_json(
        router2
            .clone()
            .oneshot(req_get("/v1/audit/status", Some(&key2)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(sv2["audit_correctness_payouts_persisted"], 1);
    assert_eq!(sv2["audit_correctness_payouts_recovered"], 1);
    assert_eq!(sv2["audit_correctness_paid_total_milli"], 12_000);
    assert_eq!(sv2["audit_pool_remaining_milli"], 12_000);
    assert_eq!(sv2["audit_pool_conserves"], true);
    assert_eq!(sv2["audit_traces_persisted"], 1);
    assert_eq!(sv2["audit_correctness_certificates_persisted"], 1);
    // GET del certificado tras reinicio: sin doble pago; ETag estable.
    let gres = router2
        .clone()
        .oneshot(req_get(
            &format!(
                "/v1/audit/correctness/certificate/{}",
                encode_hex(&trace_id)
            ),
            Some(&key2),
        ))
        .await
        .unwrap();
    assert_eq!(gres.status(), StatusCode::OK);
    assert_eq!(quota2.audit_correctness_payout_records().len(), 1);
    drop(router2);
    drop(quota2);

    // Segundo reinicio: idempotente, sin doble pago ni contador inflado.
    let quota3 = Arc::new(SessionLogQuota::open(&log_path, 50_000_000).expect("quota3"));
    let (st3, key3) = session_state(cfg(), &quota3, 0xC2);
    let router3 = app(st3);
    assert_eq!(quota3.audit_correctness_payout_records().len(), 1);
    let sv3 = body_json(
        router3
            .clone()
            .oneshot(req_get("/v1/audit/status", Some(&key3)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(sv3["audit_correctness_payouts_persisted"], 1);
    assert_eq!(sv3["audit_correctness_payouts_recovered"], 0);
    assert_eq!(sv3["audit_correctness_paid_total_milli"], 12_000);
    assert_eq!(sv3["audit_pool_remaining_milli"], 12_000);
    assert_eq!(sv3["audit_pool_conserves"], true);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn iter79_correctness_exige_mayoria_estricta() {
    use ed25519_dalek::SigningKey;
    use moev_gateway::receipts::encode_hex;

    let ks: Vec<SigningKey> = (0..5_u8)
        .map(|i| SigningKey::from_bytes(&[0xD2 + i; 32]))
        .collect();
    let make = |threshold: usize| {
        let mut c = GatewayConfig {
            models: vec!["tiny".into()],
            volatile_keys: true,
            audit_certificate_threshold: threshold,
            ..GatewayConfig::default()
        };
        for (i, k) in ks.iter().enumerate() {
            c.audit_auditor_pubkeys.insert(
                2 + u64::try_from(i).expect("u64"),
                encode_hex(k.verifying_key().as_bytes()),
            );
        }
        c.validate().expect("config válida");
        c
    };
    let build = |cfg: GatewayConfig| {
        let auth = Arc::new(AuthService::new(Arc::new(VolatileKeyStore::default())).unwrap());
        let key = auth.generate_and_store().unwrap();
        let st = AppState {
            auth,
            config: Arc::new(cfg),
            quota: Arc::new(VolatileQuota::new(1_000_000)),
            backend: Arc::new(FakeBackend { tokens: 5 }),
            limiter: Arc::new(RateLimiter::new(60)),
            receipts: Arc::new(moev_gateway::ReceiptSigner::from_seed([0xD0; 32])),
            stream_sem: Arc::new(tokio::sync::Semaphore::new(
                moev_gateway::routes::MAX_CONCURRENT_STREAMS,
            )),
            metrics: Arc::new(moev_gateway::metrics::GatewayMetrics::default()),
            beacon: Arc::new(moev_gateway::beacon::BeaconState::default()),
        };
        (st, key)
    };
    // 2-de-5 no es mayoría estricta: el estado lo declara y el commit → 400.
    let (st, key) = build(make(2));
    let router = app(st);
    let sv = body_json(
        router
            .clone()
            .oneshot(req_get("/v1/audit/status", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(sv["audit_correctness_threshold"], 2);
    assert_eq!(sv["audit_correctness_strict_majority"], false);
    let body = serde_json::json!({
        "receipt_hash_hex": "11".repeat(32),
        "model_id": "tiny",
        "chunk_tokens": 8,
        "calls": 1,
        "top_k": 1,
        "claims": [],
    });
    let r = router
        .clone()
        .oneshot(req_post("/v1/audit/correctness/commit", &key, &body))
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::BAD_REQUEST);
    let msg = body_json(r).await["error"]["message"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert!(msg.contains("mayoría estricta"), "mensaje: {msg}");
    // 3-de-5 y 5-de-5 sí son mayoría estricta.
    for t in [3_usize, 5] {
        let (st, key) = build(make(t));
        let router = app(st);
        let sv = body_json(
            router
                .clone()
                .oneshot(req_get("/v1/audit/status", Some(&key)))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(sv["audit_correctness_strict_majority"], true, "umbral {t}");
    }
}

#[tokio::test]
#[allow(clippy::too_many_lines, clippy::similar_names)]
async fn iter86_colateral_ganancias_slash_bounty_replay_y_poisoning() {
    use ed25519_dalek::SigningKey;
    use moev_core::audit::{AuditChallenge, AuditVerdict, VerdictKind, T_FRAUDE_SECS};
    use moev_core::cluster::ClusterCreditRecord;
    use moev_core::credit::{
        distribuir_cluster_cu, scaled_coord_bonus_mille, ClusterMember, CollateralSlashRecord,
        HardwareClass, NodeHardware, Rol,
    };
    use moev_core::storage::KIND_COLLATERAL_SLASH;
    use moev_gateway::receipts::encode_hex;
    const JSON_KIND_COLS: u64 = KIND_COLLATERAL_SLASH as u64;

    let dir = std::env::temp_dir().join(format!("moev-gw-iter86-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("tmp dir");
    let log_path = dir.join("colateral.moevlog");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("reloj")
        .as_secs();

    let quota = Arc::new(SessionLogQuota::open(&log_path, 1_000_000).expect("quota"));
    // CLCR1 #1: coordinador 10, workers 7 (acusado) y 8, reciente (pendiente).
    let c_hw = NodeHardware::new(HardwareClass::Coordinator, false);
    let w_hw = NodeHardware::new(HardwareClass::Worker8GB, false);
    let make_clcr = |coord: u64, workers: &[u64], gross: u64, ts: u64| {
        let mut members = vec![ClusterMember {
            node_id: coord,
            hw: c_hw,
            rol: Rol::Coordinator,
        }];
        for w in workers {
            members.push(ClusterMember {
                node_id: *w,
                hw: w_hw,
                rol: Rol::Decode,
            });
        }
        let bonus = scaled_coord_bonus_mille(workers.len());
        let alloc = distribuir_cluster_cu(gross, &members, bonus).expect("alloc");
        let participants = members
            .iter()
            .zip(alloc.shares.iter())
            .map(|(m, &(nid, share))| {
                assert_eq!(m.node_id, nid);
                (nid, m.hw, m.rol, share)
            })
            .collect::<Vec<_>>();
        ClusterCreditRecord {
            session_id: u128::from(ts),
            cluster_id: [0x21; 32],
            coordinator_id: coord,
            gross_milli: alloc.gross_milli,
            fee_milli: alloc.fee_milli,
            net_pool_milli: alloc.net_pool_milli,
            dust_milli: alloc.dust_milli,
            coord_bonus_milli: alloc.coord_bonus_milli,
            ts_secs: ts,
            shards_merkle_root: [0x22; 32],
            participants,
        }
    };
    let rec_new = make_clcr(10, &[7, 8], 1_000_000, now - 50);
    let bytes_new = rec_new.encode();
    assert_eq!(
        ClusterCreditRecord::decode_strict(&bytes_new).expect("CLCR1 nuevo"),
        rec_new
    );
    let share_7 = rec_new
        .participants
        .iter()
        .find(|p| p.0 == 7)
        .expect("nodo 7")
        .3;
    assert!(share_7 > 0);
    quota
        .record_cluster_credit(&bytes_new)
        .expect("persiste CLCR1");
    // CLCR1 #2: maduro (> 24 h) para nodo 12 → retirable.
    let rec_old = make_clcr(11, &[12, 13], 300_000, now - T_FRAUDE_SECS - 10);
    let bytes_old = rec_old.encode();
    assert!(ClusterCreditRecord::decode_strict(&bytes_old).is_ok());
    let share_12 = rec_old
        .participants
        .iter()
        .find(|p| p.0 == 12)
        .expect("nodo 12")
        .3;
    quota
        .record_cluster_credit(&bytes_old)
        .expect("persiste CLCR1 viejo");

    let k2 = SigningKey::from_bytes(&[0x52; 32]);
    let k3 = SigningKey::from_bytes(&[0x53; 32]);
    let k4 = SigningKey::from_bytes(&[0x54; 32]);
    let challenger_key = SigningKey::from_bytes(&[0x59; 32]);
    let rogue_key = SigningKey::from_bytes(&[0x5F; 32]);
    let k2_hex = encode_hex(k2.verifying_key().as_bytes());
    let k3_hex = encode_hex(k3.verifying_key().as_bytes());
    let k4_hex = encode_hex(k4.verifying_key().as_bytes());
    let challenger_hex = encode_hex(challenger_key.verifying_key().as_bytes());
    let rogue_hex = encode_hex(rogue_key.verifying_key().as_bytes());
    let mut auditor_pks = std::collections::BTreeMap::new();
    auditor_pks.insert(2_u64, k2_hex.clone());
    auditor_pks.insert(3_u64, k3_hex.clone());
    auditor_pks.insert(4_u64, k4_hex.clone());
    let mut delator_pks = std::collections::BTreeMap::new();
    delator_pks.insert(9_u64, challenger_hex.clone());
    let cfg = GatewayConfig {
        models: vec!["tiny".into()],
        volatile_keys: true,
        quota_mode: QuotaMode::SessionLog,
        quota_log_path: log_path.clone(),
        audit_auditor_pubkeys: auditor_pks,
        audit_delator_pubkeys: delator_pks,
        audit_certificate_threshold: 2,
        ..GatewayConfig::default()
    };
    let (st, key) = session_state(cfg.clone(), &quota, 0x61);
    let router = app(st);

    let challenge_body = |ch: &AuditChallenge, pk_hex: &str| {
        serde_json::json!({
            "challenge_id_hex": encode_hex(&ch.challenge_id),
            "receipt_hash_hex": encode_hex(&ch.receipt_hash),
            "accused_node_id": ch.accused_node_id,
            "challenger_node_id": ch.challenger_node_id,
            "receipt_ts_secs": ch.receipt_ts_secs,
            "created_ts_secs": ch.created_ts_secs,
            "pubkey_hex": pk_hex,
            "sig_hex": encode_hex(&ch.sig),
        })
    };
    let verdict_body = |v: &AuditVerdict, pk_hex: &str| {
        serde_json::json!({
            "challenge_id_hex": encode_hex(&v.challenge_id),
            "accused_node_id": v.accused_node_id,
            "auditor_node_id": v.auditor_node_id,
            "kind": v.kind as u8,
            "max_delta": v.max_delta,
            "ts_secs": v.ts_secs,
            "pubkey_hex": pk_hex,
            "sig_hex": encode_hex(&v.sig),
        })
    };

    // 1. FraudAttributed sin desafío conocido → 400 y sin slash.
    let unknown = AuditVerdict::sign(
        [0x99; 32],
        7,
        2,
        VerdictKind::FraudAttributed,
        100,
        now,
        &k2,
    )
    .expect("verdict unknown");
    assert_eq!(
        router
            .clone()
            .oneshot(req_post(
                "/v1/audit/verdict",
                &key,
                &verdict_body(&unknown, &k2_hex)
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );

    // 2. Desafío de fraude (acusado 7, delator 9) y desafío válido (acusado 8).
    let ch_fraud = AuditChallenge::sign([0xAA; 32], 7, 9, now - 100, now, &challenger_key)
        .expect("challenge fraude");
    let ch_valid = AuditChallenge::sign([0xBB; 32], 8, 9, now - 100, now, &challenger_key)
        .expect("challenge válido");
    for ch in [&ch_fraud, &ch_valid] {
        assert_eq!(
            router
                .clone()
                .oneshot(req_post(
                    "/v1/audit/challenge",
                    &key,
                    &challenge_body(ch, &challenger_hex)
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
    }

    // 3. Envenenamiento de dedup: clave rogue diciendo ser auditor 3 → 400;
    // luego el auditor 3 real con su clave sí entra (no quedó bloqueado).
    let poison = AuditVerdict::sign(
        ch_valid.challenge_id,
        8,
        3,
        VerdictKind::Valid,
        0,
        now,
        &rogue_key,
    )
    .expect("verdict poison");
    assert_eq!(
        router
            .clone()
            .oneshot(req_post(
                "/v1/audit/verdict",
                &key,
                &verdict_body(&poison, &rogue_hex)
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    let unregistered = AuditVerdict::sign(
        ch_valid.challenge_id,
        8,
        99,
        VerdictKind::Valid,
        0,
        now,
        &rogue_key,
    )
    .expect("verdict unregistered");
    assert_eq!(
        router
            .clone()
            .oneshot(req_post(
                "/v1/audit/verdict",
                &key,
                &verdict_body(&unregistered, &rogue_hex)
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(quota.audit_event_count(), 0, "rechazos no persisten AUDV1");
    let valid3 = AuditVerdict::sign(ch_valid.challenge_id, 8, 3, VerdictKind::Valid, 0, now, &k3)
        .expect("verdict valid");
    let valid_res = router
        .clone()
        .oneshot(req_post(
            "/v1/audit/verdict",
            &key,
            &verdict_body(&valid3, &k3_hex),
        ))
        .await
        .unwrap();
    assert_eq!(valid_res.status(), StatusCode::OK);
    let valid_json = body_json(valid_res).await;
    assert_eq!(valid_json["collateral_slashed"], false, "Valid no slashea");
    assert_eq!(valid_json["auditor_key_registered"], true);

    // 4. MUT-E6 (quórum de slash): el primer FraudAttributed de un auditor
    //    registrado NO slashea; el slash ocurre cuando un segundo auditor
    //    registrado distinto confirma el fraude. Reparto 10 % auditor /
    //    10 % delator / 80 % quema y COLS1 persistido.
    let fraud2 = AuditVerdict::sign(
        ch_fraud.challenge_id,
        7,
        2,
        VerdictKind::FraudAttributed,
        100,
        now,
        &k2,
    )
    .expect("verdict fraud 2");
    let fraud2_res = router
        .clone()
        .oneshot(req_post(
            "/v1/audit/verdict",
            &key,
            &verdict_body(&fraud2, &k2_hex),
        ))
        .await
        .unwrap();
    assert_eq!(fraud2_res.status(), StatusCode::OK);
    let f2j = body_json(fraud2_res).await;
    assert_eq!(
        f2j["collateral_slashed"], false,
        "quórum 1/2 aún no slashea"
    );
    assert_eq!(
        quota.collateral_slash_count(),
        0,
        "sin COLS1 con quórum 1/2"
    );

    let fraud_q = AuditVerdict::sign(
        ch_fraud.challenge_id,
        7,
        3,
        VerdictKind::FraudAttributed,
        100,
        now,
        &k3,
    )
    .expect("verdict fraud quorum");
    // MUT-E7: reclamo firmado DELA1 del delator registrado 9 antes del slash.
    let claim9 = moev_core::audit::DelatorClaim::sign(
        ch_fraud.challenge_id,
        9,
        b"proof-iter86".to_vec(),
        now,
        &challenger_key,
    )
    .expect("dela9");
    let claim_body = serde_json::json!({
        "challenge_id_hex": encode_hex(&claim9.challenge_id),
        "delator_node_id": claim9.delator_node_id,
        "pubkey_hex": challenger_hex,
        "evidence_hex": encode_hex(&claim9.evidence),
        "ts_secs": claim9.ts_secs,
        "sig_hex": encode_hex(&claim9.sig),
    });
    assert_eq!(
        router
            .clone()
            .oneshot(req_post("/v1/audit/delator", &key, &claim_body))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let fraud_res = router
        .clone()
        .oneshot(req_post(
            "/v1/audit/verdict",
            &key,
            &verdict_body(&fraud_q, &k3_hex),
        ))
        .await
        .unwrap();
    assert_eq!(fraud_res.status(), StatusCode::OK);
    let fj = body_json(fraud_res).await;
    let expected_bounty = share_7 / 10;
    assert_eq!(fj["collateral_slashed"], true);
    assert_eq!(fj["collateral_slashed_milli"], share_7);
    assert_eq!(fj["auditor_bounty_milli"], expected_bounty);
    assert_eq!(fj["whistleblower_bounty_milli"], expected_bounty);
    assert_eq!(
        fj["burned_milli"],
        share_7 - 2 * expected_bounty,
        "conserve 100 % con polvo de redondeo a quema"
    );
    assert_eq!(fj["collateral_already_slashed"], false);
    assert_eq!(fj["collateral_persisted_kind"], JSON_KIND_COLS);
    assert_eq!(quota.collateral_slash_count(), 1);
    let cols_raw = quota.collateral_slash_records();
    let cols = CollateralSlashRecord::decode_strict(&cols_raw[0]).expect("COLS1");
    assert_eq!(cols.accused_node_id, 7);
    assert_eq!(cols.auditor_node_id, 3);
    assert_eq!(cols.challenger_node_id, Some(9));
    assert_eq!(cols.slashed_milli, share_7);
    assert_eq!(cols.challenge_id, ch_fraud.challenge_id);

    // 5. Consultas de colateral: acusado 7 a cero; bounties pagados;
    // nodo 12 maduro retirable; nodo 10 aún pendiente; conservación global.
    let col7 = body_json(
        router
            .clone()
            .oneshot(req_get("/v1/earnings/collateral/7", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    let accrued_expected = rec_new
        .participants
        .iter()
        .chain(rec_old.participants.iter())
        .fold(0_u64, |acc, p| acc.saturating_add(p.3));
    assert_eq!(col7["pending_milli"], 0);
    assert_eq!(col7["slashed_total_milli"], share_7);
    assert_eq!(col7["accrued_total_milli"], accrued_expected);
    assert_eq!(col7["conserves"], true);
    let col2 = body_json(
        router
            .clone()
            .oneshot(req_get("/v1/earnings/collateral/2", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(col2["bounty_milli"], 0, "auditor 2 no slasheó (quórum 1/2)");
    let col3 = body_json(
        router
            .clone()
            .oneshot(req_get("/v1/earnings/collateral/3", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(
        col3["bounty_milli"], expected_bounty,
        "auditor 3 completa el quórum"
    );
    let col9 = body_json(
        router
            .clone()
            .oneshot(req_get("/v1/earnings/collateral/9", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(col9["bounty_milli"], expected_bounty);
    let col12 = body_json(
        router
            .clone()
            .oneshot(req_get("/v1/earnings/collateral/12", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(col12["released_milli"], share_12);
    assert_eq!(col12["withdrawable_milli"], share_12);
    assert_eq!(col12["pending_milli"], 0);
    // Congelación de retirada: desafío abierto contra nodo 13 (lote maduro)
    // impide liberar hasta resolver; el pendiente sigue embargable.
    let ch_frozen = AuditChallenge::sign([0xDD; 32], 13, 9, now - 100, now, &challenger_key)
        .expect("challenge congelado");
    let ch_frozen_res = router
        .clone()
        .oneshot(req_post(
            "/v1/audit/challenge",
            &key,
            &challenge_body(&ch_frozen, &challenger_hex),
        ))
        .await
        .unwrap();
    assert_eq!(ch_frozen_res.status(), StatusCode::OK);
    let ch_frozen_json = body_json(ch_frozen_res).await;
    assert_eq!(ch_frozen_json["challenge_persisted"], true);
    assert_eq!(ch_frozen_json["persisted_kind"], 15);
    assert_eq!(quota.audit_challenge_count(), 3, "AUCH1 de los 3 desafíos");
    let auch_raw = quota.audit_challenge_records();
    let auch_last =
        moev_core::audit::AuditChallengeRecord::decode_strict(auch_raw.last().expect("AUCH1"))
            .expect("decode AUCH1");
    assert_eq!(auch_last.challenge_id, ch_frozen.challenge_id);
    assert_eq!(auch_last.accused_node_id, 13);
    // El servidor toma `now` al atender la petición: puede cruzar el segundo
    // respecto al `now` capturado por el test; la respuesta y el registro
    // deben coincidir exactamente.
    assert!(
        auch_last.seen_at_secs >= now,
        "seen_at no puede ser anterior a now"
    );
    assert_eq!(
        ch_frozen_json["challenge_seen_at_secs"].as_u64(),
        Some(auch_last.seen_at_secs)
    );
    let col13 = body_json(
        router
            .clone()
            .oneshot(req_get("/v1/earnings/collateral/13", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(col13["release_frozen_by_challenge"], true);
    assert_eq!(col13["released_milli"], 0);
    assert_eq!(col13["withdrawable_milli"], 0);
    let share_13 = rec_old
        .participants
        .iter()
        .find(|p| p.0 == 13)
        .expect("nodo 13")
        .3;
    assert_eq!(col13["pending_milli"], share_13);
    let col10 = body_json(
        router
            .clone()
            .oneshot(req_get("/v1/earnings/collateral/10", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    assert!(col10["pending_milli"].as_u64().unwrap_or(0) > 0);
    assert_eq!(col10["withdrawable_milli"], 0);
    let status = body_json(
        router
            .clone()
            .oneshot(req_get("/v1/audit/status", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status["collateral_conserves"], true);
    assert_eq!(status["collateral_slashes_persisted"], 1);
    assert_eq!(status["collateral_slash_kind"], JSON_KIND_COLS);
    assert_eq!(status["collateral_slashed_total_milli"], share_7);
    assert_eq!(status["collateral_fraud_slash_mille"], 1_000);
    assert_eq!(status["audit_challenges_persisted"], 3);
    assert_eq!(status["audit_challenges_fresh"], 3);
    assert_eq!(status["audit_challenge_kind"], 15);
    assert_eq!(status["challenge_ttl_secs"], T_FRAUDE_SECS);
    assert_eq!(status["challenge_freshness_rule"], "now - seen_at <= ttl");
    assert_eq!(
        status["collateral_release_rule"],
        "now > accrued_ts + window_secs"
    );
    let invalid = router
        .clone()
        .oneshot(req_get("/v1/earnings/collateral/0", Some(&key)))
        .await
        .unwrap();
    assert_eq!(invalid.status(), StatusCode::BAD_REQUEST);
    drop(router);

    // CLCR1 tardío para el nodo 7 (ts antiguo) se apende DESPUÉS del COLS1:
    // el replay debe respetar el orden del log (no slashear el lote tardío).
    let late_rec = make_clcr(20, &[7, 21], 700_000, now - T_FRAUDE_SECS - 100);
    let share_7_late = late_rec
        .participants
        .iter()
        .find(|p| p.0 == 7)
        .expect("nodo 7 tardío")
        .3;
    let late_total = late_rec
        .participants
        .iter()
        .fold(0_u64, |acc, p| acc.saturating_add(p.3));
    assert!(share_7_late > 0);
    let late_bytes = late_rec.encode();
    assert!(ClusterCreditRecord::decode_strict(&late_bytes).is_ok());
    quota
        .record_cluster_credit(&late_bytes)
        .expect("persiste CLCR1 tardío");

    // 6. Reinicio con el mismo SessionLog: replay de CLCR1+COLS1 y
    // anti-doble-slash por challenge_id aunque otro auditor acuse de nuevo.
    drop(quota);
    let quota2 = Arc::new(SessionLogQuota::open(&log_path, 1_000_000).expect("reopen"));
    assert_eq!(quota2.collateral_slash_count(), 1);
    let (st2, key2) = session_state(cfg, &quota2, 0x62);
    let router2 = app(st2);
    let col7r = body_json(
        router2
            .clone()
            .oneshot(req_get("/v1/earnings/collateral/7", Some(&key2)))
            .await
            .unwrap(),
    )
    .await;
    // El CLCR1 tardío no fue slasheado (llegó después del COLS1), pero el
    // desafío persistido contra el nodo 7 sigue fresco y congela su retirada
    // hasta que expire el TTL; el lote queda pendiente y embargable.
    assert_eq!(col7r["pending_milli"], share_7_late);
    assert_eq!(col7r["withdrawable_milli"], 0);
    assert_eq!(col7r["release_frozen_by_challenge"], true);
    assert_eq!(col7r["slashed_total_milli"], share_7);
    assert_eq!(col7r["accrued_total_milli"], accrued_expected + late_total);
    assert_eq!(col7r["conserves"], true);
    let status2 = body_json(
        router2
            .clone()
            .oneshot(req_get("/v1/audit/status", Some(&key2)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status2["collateral_slashes_persisted"], 1);
    assert_eq!(status2["audit_challenges_persisted"], 3);
    assert_eq!(status2["audit_challenges_fresh"], 3);
    assert_eq!(status2["audit_challenge_kind"], 15);
    // El desafío y la congelación del nodo 13 sobreviven al reinicio: el
    // colateral maduro sigue retenido sin re-postear el desafío.
    let col13r = body_json(
        router2
            .clone()
            .oneshot(req_get("/v1/earnings/collateral/13", Some(&key2)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(col13r["release_frozen_by_challenge"], true);
    assert_eq!(col13r["released_milli"], 0);
    assert_eq!(col13r["withdrawable_milli"], 0);
    assert_eq!(col13r["pending_milli"], share_13);
    // Re-postear el desafío persistido debe rechazarse como duplicado (dedup
    // hidratada desde AUCH1), no recrearse en memoria.
    let dup2 = router2
        .clone()
        .oneshot(req_post(
            "/v1/audit/challenge",
            &key2,
            &challenge_body(&ch_fraud, &challenger_hex),
        ))
        .await
        .unwrap();
    assert_eq!(dup2.status(), StatusCode::BAD_REQUEST);
    assert_eq!(quota2.audit_challenge_count(), 3, "sin AUCH1 duplicado");
    // FraudAttributed de un auditor registrado nuevo (4) usando el desafío
    // hidratado (sin re-post): el quórum ya se cumplió y ya slasheó, así que
    // no hay doble slash.
    let fraud4 = AuditVerdict::sign(
        ch_fraud.challenge_id,
        7,
        4,
        VerdictKind::FraudAttributed,
        100,
        now,
        &k4,
    )
    .expect("verdict fraud 4");
    let fraud3_res = router2
        .clone()
        .oneshot(req_post(
            "/v1/audit/verdict",
            &key2,
            &verdict_body(&fraud4, &k4_hex),
        ))
        .await
        .unwrap();
    assert_eq!(fraud3_res.status(), StatusCode::OK);
    let f3 = body_json(fraud3_res).await;
    assert_eq!(f3["collateral_slashed"], false);
    assert_eq!(f3["collateral_already_slashed"], true);
    assert_eq!(quota2.collateral_slash_count(), 1, "sin doble slash");
    let col7r2 = body_json(
        router2
            .clone()
            .oneshot(req_get("/v1/earnings/collateral/7", Some(&key2)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(col7r2["pending_milli"], share_7_late);
    assert_eq!(col7r2["withdrawable_milli"], 0);
    assert_eq!(col7r2["release_frozen_by_challenge"], true);
    assert_eq!(col7r2["slashed_total_milli"], share_7);
    assert_eq!(col7r2["conserves"], true);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
#[allow(clippy::too_many_lines, clippy::similar_names)]
async fn iter88_recovery_audv1_sin_cols1_al_reiniciar() {
    use ed25519_dalek::SigningKey;
    use moev_core::audit::{
        AuditChallenge, AuditChallengeRecord, AuditEventRecord, AuditVerdict, VerdictKind,
    };
    use moev_core::cluster::ClusterCreditRecord;
    use moev_core::credit::{
        distribuir_cluster_cu, scaled_coord_bonus_mille, ClusterMember, CollateralSlashRecord,
        HardwareClass, NodeHardware, Rol,
    };
    use moev_gateway::receipts::encode_hex;

    let dir = std::env::temp_dir().join(format!("moev-gw-iter88-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("tmp dir");
    let log_path = dir.join("recovery.moevlog");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("reloj")
        .as_secs();
    let k2 = SigningKey::from_bytes(&[0xE2; 32]);
    let k3 = SigningKey::from_bytes(&[0xE3; 32]);
    let k4 = SigningKey::from_bytes(&[0xE4; 32]);
    let k9 = SigningKey::from_bytes(&[0xE9; 32]);
    let pk2 = encode_hex(k2.verifying_key().as_bytes());
    let pk4 = encode_hex(k4.verifying_key().as_bytes());
    let pk9 = encode_hex(k9.verifying_key().as_bytes());
    let cfg = || {
        let mut c = GatewayConfig {
            models: vec!["tiny".into(), "high".into()],
            volatile_keys: true,
            quota_mode: QuotaMode::SessionLog,
            quota_log_path: log_path.clone(),
            quota_initial_milli: 50_000_000,
            rate_limit_per_min: 10_000,
            audit_certificate_threshold: 2,
            ..GatewayConfig::default()
        };
        c.audit_auditor_pubkeys.insert(2, pk2.clone());
        c.audit_auditor_pubkeys.insert(4, pk4.clone());
        c.audit_delator_pubkeys.insert(9, pk9.clone());
        c.validate().expect("config válida");
        c
    };

    // 1) Estado previo al crash: CLCR1 + dos AUCH1 + dos AUDV1 FraudAttributed,
    //    sin ningún COLS1. El de nodo 7 lo firma el auditor registrado 2; el de
    //    nodo 8 lo firma el auditor no registrado 3 (no debe recuperarse).
    let quota1 = Arc::new(SessionLogQuota::open(&log_path, 50_000_000).expect("quota1"));
    let c_hw = NodeHardware::new(HardwareClass::Coordinator, false);
    let w_hw = NodeHardware::new(HardwareClass::Worker8GB, false);
    let members = vec![
        ClusterMember {
            node_id: 10,
            hw: c_hw,
            rol: Rol::Coordinator,
        },
        ClusterMember {
            node_id: 7,
            hw: w_hw,
            rol: Rol::Decode,
        },
        ClusterMember {
            node_id: 8,
            hw: w_hw,
            rol: Rol::Decode,
        },
    ];
    let alloc =
        distribuir_cluster_cu(1_000_000, &members, scaled_coord_bonus_mille(2)).expect("alloc");
    let participants = members
        .iter()
        .zip(alloc.shares.iter())
        .map(|(m, &(nid, share))| (nid, m.hw, m.rol, share))
        .collect::<Vec<_>>();
    let share_7 = participants.iter().find(|p| p.0 == 7).expect("nodo 7").3;
    let share_8 = participants.iter().find(|p| p.0 == 8).expect("nodo 8").3;
    let clcr = ClusterCreditRecord {
        session_id: u128::from(now),
        cluster_id: [0x31; 32],
        coordinator_id: 10,
        gross_milli: alloc.gross_milli,
        fee_milli: alloc.fee_milli,
        net_pool_milli: alloc.net_pool_milli,
        dust_milli: alloc.dust_milli,
        coord_bonus_milli: alloc.coord_bonus_milli,
        ts_secs: now - 50,
        shards_merkle_root: [0x32; 32],
        participants,
    };
    quota1.record_cluster_credit(&clcr.encode()).expect("CLCR1");
    let persist_challenge = |quota: &SessionLogQuota, accused: u64, seed: u8| {
        let ch =
            AuditChallenge::sign([seed; 32], accused, 9, now - 50, now, &k9).expect("challenge");
        let rec = AuditChallengeRecord {
            challenge_id: ch.challenge_id,
            receipt_hash: ch.receipt_hash,
            accused_node_id: accused,
            challenger_node_id: 9,
            receipt_ts_secs: ch.receipt_ts_secs,
            created_ts_secs: ch.created_ts_secs,
            seen_at_secs: now,
            challenger_pubkey: k9.verifying_key().to_bytes(),
            sig: ch.sig,
        };
        quota.record_audit_challenge(&rec.encode()).expect("AUCH1");
        ch
    };
    let ch7 = persist_challenge(&quota1, 7, 0x71);
    let ch8 = persist_challenge(&quota1, 8, 0x81);
    let persist_verdict = |quota: &SessionLogQuota,
                           ch: &AuditChallenge,
                           accused: u64,
                           auditor: u64,
                           key: &SigningKey| {
        let v = AuditVerdict::sign(
            ch.challenge_id,
            accused,
            auditor,
            VerdictKind::FraudAttributed,
            100,
            now,
            key,
        )
        .expect("verdict");
        let rec = AuditEventRecord {
            challenge_id: v.challenge_id,
            accused_node_id: accused,
            auditor_node_id: auditor,
            kind: VerdictKind::FraudAttributed,
            max_delta: v.max_delta,
            ts_secs: v.ts_secs,
            sig: v.sig,
        };
        quota.record_audit_event(&rec.encode()).expect("AUDV1");
    };
    persist_verdict(&quota1, &ch7, 7, 2, &k2);
    // MUT-E6: segundo auditor registrado (4) para alcanzar el quórum de slash.
    persist_verdict(&quota1, &ch7, 7, 4, &k4);
    persist_verdict(&quota1, &ch8, 8, 3, &k3);
    // MUT-E7: reclamo DELA1 firmado por el delator registrado 9 antes del crash.
    let dela9 = moev_core::audit::DelatorClaim::sign(
        ch7.challenge_id,
        9,
        b"proof-iter88".to_vec(),
        now,
        &k9,
    )
    .expect("dela9");
    quota1
        .record_delator_claim(&dela9.encode().expect("encode DELA1"))
        .expect("DELA1");
    assert_eq!(quota1.collateral_slash_count(), 0, "crash antes de COLS1");
    drop(quota1);

    // 2) Reinicio: el recovery crea COLS1 solo para el veredicto válido de
    //    auditor registrado; el nodo 8 no se toca.
    let quota2 = Arc::new(SessionLogQuota::open(&log_path, 50_000_000).expect("quota2"));
    let (st2, key2) = session_state(cfg(), &quota2, 0xB0);
    let router2 = app(st2);
    assert_eq!(quota2.collateral_slash_count(), 1, "un COLS1 recuperado");
    let cols_raw = quota2.collateral_slash_records();
    let cols = CollateralSlashRecord::decode_strict(cols_raw.last().expect("COLS1"))
        .expect("decode COLS1");
    assert_eq!(cols.challenge_id, ch7.challenge_id);
    assert_eq!(cols.accused_node_id, 7);
    assert_eq!(cols.auditor_node_id, 2);
    assert_eq!(cols.challenger_node_id, Some(9));
    assert_eq!(cols.slashed_milli, share_7);
    let status2 = body_json(
        router2
            .clone()
            .oneshot(req_get("/v1/audit/status", Some(&key2)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status2["collateral_slashes_recovered"], 1);
    assert_eq!(status2["collateral_slashes_persisted"], 1);
    assert_eq!(status2["collateral_slashed_total_milli"], share_7);
    assert_eq!(status2["collateral_conserves"], true);
    let col7 = body_json(
        router2
            .clone()
            .oneshot(req_get("/v1/earnings/collateral/7", Some(&key2)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(col7["pending_milli"], 0);
    assert_eq!(col7["slashed_total_milli"], share_7);
    let col8 = body_json(
        router2
            .clone()
            .oneshot(req_get("/v1/earnings/collateral/8", Some(&key2)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(col8["pending_milli"], share_8);
    assert_eq!(col8["withdrawable_milli"], 0);
    let bounty_10 = share_7 * 100 / 1_000;
    assert_eq!(status2["collateral_bounties_total_milli"], bounty_10 * 2);
    assert_eq!(
        status2["collateral_burned_total_milli"],
        share_7 - bounty_10 * 2
    );
    drop(router2);
    drop(quota2);

    // 3) Segundo reinicio: idempotente, no crea otro COLS1 ni vuelve a contar.
    let quota3 = Arc::new(SessionLogQuota::open(&log_path, 50_000_000).expect("quota3"));
    let (st3, key3) = session_state(cfg(), &quota3, 0xB1);
    let router3 = app(st3);
    assert_eq!(quota3.collateral_slash_count(), 1, "sin doble slash");
    let status3 = body_json(
        router3
            .clone()
            .oneshot(req_get("/v1/audit/status", Some(&key3)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status3["collateral_slashes_recovered"], 0);
    assert_eq!(status3["collateral_slashes_persisted"], 1);

    let _ = std::fs::remove_dir_all(&dir);
}

#[allow(clippy::too_many_lines)]
async fn setup_dela_v1_harness(
    tag: &str,
) -> (
    axum::Router,
    String,
    Arc<SessionLogQuota>,
    std::path::PathBuf,
    u64,
    u64,
    moev_core::audit::AuditChallenge,
    ed25519_dalek::SigningKey,
    ed25519_dalek::SigningKey,
    ed25519_dalek::SigningKey,
    ed25519_dalek::SigningKey,
) {
    use ed25519_dalek::SigningKey;
    use moev_core::audit::AuditChallenge;
    use moev_core::cluster::ClusterCreditRecord;
    use moev_core::credit::{
        distribuir_cluster_cu, scaled_coord_bonus_mille, ClusterMember, HardwareClass,
        NodeHardware, Rol,
    };
    use moev_gateway::receipts::encode_hex;

    let dir = std::env::temp_dir().join(format!("moev-gw-dela-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("tmp dir");
    let log_path = dir.join("dela.moevlog");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("reloj")
        .as_secs();
    let quota = Arc::new(SessionLogQuota::open(&log_path, 50_000_000).expect("quota"));
    let c_hw = NodeHardware::new(HardwareClass::Coordinator, false);
    let w_hw = NodeHardware::new(HardwareClass::Worker8GB, false);
    let members = vec![
        ClusterMember {
            node_id: 10,
            hw: c_hw,
            rol: Rol::Coordinator,
        },
        ClusterMember {
            node_id: 7,
            hw: w_hw,
            rol: Rol::Decode,
        },
        ClusterMember {
            node_id: 8,
            hw: w_hw,
            rol: Rol::Decode,
        },
    ];
    let alloc =
        distribuir_cluster_cu(1_000_000, &members, scaled_coord_bonus_mille(2)).expect("alloc");
    let participants = members
        .iter()
        .zip(alloc.shares.iter())
        .map(|(m, &(nid, share))| (nid, m.hw, m.rol, share))
        .collect::<Vec<_>>();
    let share_7 = participants.iter().find(|p| p.0 == 7).expect("nodo 7").3;
    let clcr = ClusterCreditRecord {
        session_id: u128::from(now),
        cluster_id: [0x41; 32],
        coordinator_id: 10,
        gross_milli: alloc.gross_milli,
        fee_milli: alloc.fee_milli,
        net_pool_milli: alloc.net_pool_milli,
        dust_milli: alloc.dust_milli,
        coord_bonus_milli: alloc.coord_bonus_milli,
        ts_secs: now - 50,
        shards_merkle_root: [0x42; 32],
        participants,
    };
    quota.record_cluster_credit(&clcr.encode()).expect("CLCR1");
    let k2 = SigningKey::from_bytes(&[0xD2; 32]);
    let k3 = SigningKey::from_bytes(&[0xD3; 32]);
    let k7 = SigningKey::from_bytes(&[0xD7; 32]);
    let k9 = SigningKey::from_bytes(&[0xD9; 32]);
    let mut cfg = GatewayConfig {
        models: vec!["tiny".into()],
        volatile_keys: true,
        quota_mode: QuotaMode::SessionLog,
        quota_log_path: log_path,
        rate_limit_per_min: 10_000,
        audit_certificate_threshold: 2,
        ..GatewayConfig::default()
    };
    cfg.audit_auditor_pubkeys
        .insert(2, encode_hex(k2.verifying_key().as_bytes()));
    cfg.audit_auditor_pubkeys
        .insert(3, encode_hex(k3.verifying_key().as_bytes()));
    cfg.audit_delator_pubkeys
        .insert(7, encode_hex(k7.verifying_key().as_bytes()));
    cfg.audit_delator_pubkeys
        .insert(9, encode_hex(k9.verifying_key().as_bytes()));
    let (st, key) = session_state(cfg, &quota, 0xD0);
    let router = app(st);
    let ch = AuditChallenge::sign([0x44; 32], 7, 9, now - 50, now, &k9).expect("challenge");
    let ch_body = serde_json::json!({
        "challenge_id_hex": encode_hex(&ch.challenge_id),
        "receipt_hash_hex": encode_hex(&ch.receipt_hash),
        "accused_node_id": ch.accused_node_id,
        "challenger_node_id": ch.challenger_node_id,
        "receipt_ts_secs": ch.receipt_ts_secs,
        "created_ts_secs": ch.created_ts_secs,
        "pubkey_hex": encode_hex(k9.verifying_key().as_bytes()),
        "sig_hex": encode_hex(&ch.sig),
    });
    assert_eq!(
        router
            .clone()
            .oneshot(req_post("/v1/audit/challenge", &key, &ch_body))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    (router, key, quota, dir, now, share_7, ch, k2, k3, k7, k9)
}

fn dela_json(claim: &moev_core::audit::DelatorClaim, pk_hex: &str) -> serde_json::Value {
    use moev_gateway::receipts::encode_hex;
    serde_json::json!({
        "challenge_id_hex": encode_hex(&claim.challenge_id),
        "delator_node_id": claim.delator_node_id,
        "pubkey_hex": pk_hex,
        "evidence_hex": encode_hex(&claim.evidence),
        "ts_secs": claim.ts_secs,
        "sig_hex": encode_hex(&claim.sig),
    })
}

fn verdict_json_dela(v: &moev_core::audit::AuditVerdict, pk_hex: &str) -> serde_json::Value {
    use moev_gateway::receipts::encode_hex;
    serde_json::json!({
        "challenge_id_hex": encode_hex(&v.challenge_id),
        "accused_node_id": v.accused_node_id,
        "auditor_node_id": v.auditor_node_id,
        "kind": v.kind as u8,
        "max_delta": v.max_delta,
        "ts_secs": v.ts_secs,
        "pubkey_hex": pk_hex,
        "sig_hex": encode_hex(&v.sig),
    })
}

#[tokio::test]
async fn test_dela_v1_firma_valida_paga_10pct() {
    use moev_core::audit::{AuditVerdict, DelatorClaim, VerdictKind};
    use moev_gateway::receipts::encode_hex;
    let (router, key, quota, dir, now, share_7, ch, k2, k3, _k7, k9) =
        setup_dela_v1_harness("ok").await;
    let claim = DelatorClaim::sign(ch.challenge_id, 9, b"ev".to_vec(), now, &k9).expect("claim");
    let res = router
        .clone()
        .oneshot(req_post(
            "/v1/audit/delator",
            &key,
            &dela_json(&claim, &encode_hex(k9.verifying_key().as_bytes())),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(quota.delator_claim_count(), 1);
    let v2 = AuditVerdict::sign(
        ch.challenge_id,
        7,
        2,
        VerdictKind::FraudAttributed,
        10,
        now,
        &k2,
    )
    .expect("v2");
    let v3 = AuditVerdict::sign(
        ch.challenge_id,
        7,
        3,
        VerdictKind::FraudAttributed,
        10,
        now,
        &k3,
    )
    .expect("v3");
    let _ = router
        .clone()
        .oneshot(req_post(
            "/v1/audit/verdict",
            &key,
            &verdict_json_dela(&v2, &encode_hex(k2.verifying_key().as_bytes())),
        ))
        .await
        .unwrap();
    let r3 = router
        .clone()
        .oneshot(req_post(
            "/v1/audit/verdict",
            &key,
            &verdict_json_dela(&v3, &encode_hex(k3.verifying_key().as_bytes())),
        ))
        .await
        .unwrap();
    assert_eq!(r3.status(), StatusCode::OK);
    let j = body_json(r3).await;
    assert_eq!(j["collateral_slashed"], true);
    assert_eq!(j["whistleblower_bounty_milli"], share_7 / 10);
    assert_eq!(j["auditor_bounty_milli"], share_7 / 10);
    assert_eq!(j["burned_milli"], share_7 - 2 * (share_7 / 10));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_dela_v1_auto_report_rechazado() {
    use moev_core::audit::DelatorClaim;
    use moev_gateway::receipts::encode_hex;
    let (router, key, quota, dir, now, _share_7, ch, _k2, _k3, k7, _k9) =
        setup_dela_v1_harness("autoreport").await;
    let self_claim = DelatorClaim::sign(ch.challenge_id, 7, vec![], now, &k7).expect("self");
    let res = router
        .oneshot(req_post(
            "/v1/audit/delator",
            &key,
            &dela_json(&self_claim, &encode_hex(k7.verifying_key().as_bytes())),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(quota.delator_claim_count(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_dela_v1_colusion_rechazada() {
    use moev_core::audit::DelatorClaim;
    use moev_gateway::receipts::encode_hex;
    let (router, key, quota, dir, now, _share_7, ch, k2, _k3, _k7, _k9) =
        setup_dela_v1_harness("colusion").await;
    let auditor_claim = DelatorClaim::sign(ch.challenge_id, 2, vec![], now, &k2).expect("aud");
    let res = router
        .oneshot(req_post(
            "/v1/audit/delator",
            &key,
            &dela_json(&auditor_claim, &encode_hex(k2.verifying_key().as_bytes())),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(quota.delator_claim_count(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_dela_v1_doble_reclamo_rechazado() {
    use moev_core::audit::DelatorClaim;
    use moev_gateway::receipts::encode_hex;
    let (router, key, quota, dir, now, _share_7, ch, _k2, _k3, _k7, k9) =
        setup_dela_v1_harness("dup").await;
    let c1 = DelatorClaim::sign(ch.challenge_id, 9, b"first".to_vec(), now, &k9).expect("c1");
    let c2 = DelatorClaim::sign(ch.challenge_id, 9, b"second".to_vec(), now, &k9).expect("c2");
    let pk9 = encode_hex(k9.verifying_key().as_bytes());
    assert_eq!(
        router
            .clone()
            .oneshot(req_post("/v1/audit/delator", &key, &dela_json(&c1, &pk9)))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        router
            .oneshot(req_post("/v1/audit/delator", &key, &dela_json(&c2, &pk9)))
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(quota.delator_claim_count(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_dela_v1_no_registrado_rechazado() {
    use ed25519_dalek::SigningKey;
    use moev_core::audit::DelatorClaim;
    use moev_gateway::receipts::encode_hex;
    let (router, key, quota, dir, now, _share_7, ch, _k2, _k3, _k7, _k9) =
        setup_dela_v1_harness("unreg").await;
    let anon_key = SigningKey::from_bytes(&[0xFA; 32]);
    let anon = DelatorClaim::sign(ch.challenge_id, 99, vec![], now, &anon_key).expect("anon");
    let res = router
        .oneshot(req_post(
            "/v1/audit/delator",
            &key,
            &dela_json(&anon, &encode_hex(anon_key.verifying_key().as_bytes())),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(quota.delator_claim_count(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_dela_v1_firma_invalida_rechazado() {
    use moev_core::audit::DelatorClaim;
    use moev_gateway::receipts::encode_hex;
    let (router, key, quota, dir, now, _share_7, ch, _k2, _k3, _k7, k9) =
        setup_dela_v1_harness("badsig").await;
    let mut bad = DelatorClaim::sign(ch.challenge_id, 9, b"ok".to_vec(), now, &k9).expect("bad");
    bad.sig[0] ^= 0xFF;
    let res = router
        .oneshot(req_post(
            "/v1/audit/delator",
            &key,
            &dela_json(&bad, &encode_hex(k9.verifying_key().as_bytes())),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(quota.delator_claim_count(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_quorum_slash_con_delator_verificado_paga_todo() {
    use ed25519_dalek::SigningKey;
    use moev_core::audit::{AuditVerdict, DelatorClaim, VerdictKind};
    use moev_gateway::receipts::encode_hex;
    // Primero verificamos que SIN DELA1 el 10 % del delator es 0 y se quema (90 %).
    let (
        router_no,
        key_no,
        quota_no,
        dir_no,
        now_no,
        share_no,
        ch_no,
        k2_no,
        k3_no,
        _k7_no,
        _k9_no,
    ) = setup_dela_v1_harness("sin-dela").await;
    let mut false_paid = 0_usize;
    for i in 0_u8..100 {
        let mut seed = [0x60; 32];
        seed[0] = i;
        let fake_key = SigningKey::from_bytes(&seed);
        let fake_id = 1_000 + u64::from(i);
        let fake = DelatorClaim::sign(ch_no.challenge_id, fake_id, vec![i], now_no, &fake_key)
            .expect("fake");
        let r = router_no
            .clone()
            .oneshot(req_post(
                "/v1/audit/delator",
                &key_no,
                &dela_json(&fake, &encode_hex(fake_key.verifying_key().as_bytes())),
            ))
            .await
            .unwrap();
        if r.status() == StatusCode::OK {
            false_paid += 1;
        }
    }
    assert_eq!(false_paid, 0, "0/100 falsos delatores cobran");
    assert_eq!(quota_no.delator_claim_count(), 0);
    let v2 = AuditVerdict::sign(
        ch_no.challenge_id,
        7,
        2,
        VerdictKind::FraudAttributed,
        10,
        now_no,
        &k2_no,
    )
    .expect("v2");
    let v3 = AuditVerdict::sign(
        ch_no.challenge_id,
        7,
        3,
        VerdictKind::FraudAttributed,
        10,
        now_no,
        &k3_no,
    )
    .expect("v3");
    let _ = router_no
        .clone()
        .oneshot(req_post(
            "/v1/audit/verdict",
            &key_no,
            &verdict_json_dela(&v2, &encode_hex(k2_no.verifying_key().as_bytes())),
        ))
        .await
        .unwrap();
    let j_no = body_json(
        router_no
            .oneshot(req_post(
                "/v1/audit/verdict",
                &key_no,
                &verdict_json_dela(&v3, &encode_hex(k3_no.verifying_key().as_bytes())),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(j_no["collateral_slashed"], true);
    assert_eq!(j_no["whistleblower_bounty_milli"], 0);
    assert_eq!(j_no["auditor_bounty_milli"], share_no / 10);
    assert_eq!(j_no["burned_milli"], share_no - share_no / 10);
    let _ = std::fs::remove_dir_all(&dir_no);

    // Ahora con quórum 2/2 + DELA1 válido se paga 10 % auditor + 10 % delator + 80 % quema.
    let (router, key, _quota, dir, now, share_7, ch, k2, k3, _k7, k9) =
        setup_dela_v1_harness("todo").await;
    let claim = DelatorClaim::sign(ch.challenge_id, 9, b"proof".to_vec(), now, &k9).expect("claim");
    assert_eq!(
        router
            .clone()
            .oneshot(req_post(
                "/v1/audit/delator",
                &key,
                &dela_json(&claim, &encode_hex(k9.verifying_key().as_bytes())),
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let v2 = AuditVerdict::sign(
        ch.challenge_id,
        7,
        2,
        VerdictKind::FraudAttributed,
        10,
        now,
        &k2,
    )
    .expect("v2");
    let v3 = AuditVerdict::sign(
        ch.challenge_id,
        7,
        3,
        VerdictKind::FraudAttributed,
        10,
        now,
        &k3,
    )
    .expect("v3");
    let j1 = body_json(
        router
            .clone()
            .oneshot(req_post(
                "/v1/audit/verdict",
                &key,
                &verdict_json_dela(&v2, &encode_hex(k2.verifying_key().as_bytes())),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(j1["collateral_slashed"], false);
    let j2 = body_json(
        router
            .clone()
            .oneshot(req_post(
                "/v1/audit/verdict",
                &key,
                &verdict_json_dela(&v3, &encode_hex(k3.verifying_key().as_bytes())),
            ))
            .await
            .unwrap(),
    )
    .await;
    let b10 = share_7 / 10;
    assert_eq!(j2["collateral_slashed"], true);
    assert_eq!(j2["auditor_bounty_milli"], b10);
    assert_eq!(j2["whistleblower_bounty_milli"], b10);
    assert_eq!(j2["burned_milli"], share_7 - 2 * b10);
    let col9 = body_json(
        router
            .clone()
            .oneshot(req_get("/v1/earnings/collateral/9", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(col9["bounty_milli"], b10);
    assert_eq!(col9["conserves"], true);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn iter92_sessionlog_tamper_proof_cols1_y_rollback_falla_cerrado() {
    use ed25519_dalek::SigningKey;
    use moev_core::audit::{AuditChallenge, AuditVerdict, DelatorClaim, VerdictKind};
    use moev_core::cluster::ClusterCreditRecord;
    use moev_core::credit::{
        distribuir_cluster_cu, scaled_coord_bonus_mille, ClusterMember, HardwareClass,
        NodeHardware, Rol,
    };
    use moev_gateway::receipts::encode_hex;

    let dir = std::env::temp_dir().join(format!("moev-gw-sl-tp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("tmp dir");
    let log_path = dir.join("tp.moevlog");
    let key_path = dir.join("gw.key");
    let k2 = SigningKey::from_bytes(&[0xC2; 32]);
    let k3 = SigningKey::from_bytes(&[0xC3; 32]);
    let k9 = SigningKey::from_bytes(&[0xC9; 32]);
    let mut cfg = GatewayConfig {
        models: vec!["tiny".into()],
        volatile_keys: true,
        quota_mode: QuotaMode::SessionLog,
        quota_log_path: log_path.clone(),
        receipt_key_path: Some(key_path),
        rate_limit_per_min: 10_000,
        audit_certificate_threshold: 2,
        ..GatewayConfig::default()
    };
    cfg.audit_auditor_pubkeys
        .insert(2, encode_hex(k2.verifying_key().as_bytes()));
    cfg.audit_auditor_pubkeys
        .insert(3, encode_hex(k3.verifying_key().as_bytes()));
    cfg.audit_delator_pubkeys
        .insert(9, encode_hex(k9.verifying_key().as_bytes()));

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("reloj")
        .as_secs();

    let (snap_pre_slash, hwm_after_slash);
    {
        let st = AppState::from_config(&cfg).expect("arranque 1 MOEVLOG2");
        let api_key = generar_key(&st);
        let members = vec![
            ClusterMember {
                node_id: 10,
                hw: NodeHardware::new(HardwareClass::Coordinator, false),
                rol: Rol::Coordinator,
            },
            ClusterMember {
                node_id: 7,
                hw: NodeHardware::new(HardwareClass::Worker8GB, false),
                rol: Rol::Decode,
            },
        ];
        let alloc =
            distribuir_cluster_cu(500_000, &members, scaled_coord_bonus_mille(1)).expect("alloc");
        let participants = members
            .iter()
            .zip(alloc.shares.iter())
            .map(|(m, &(nid, share))| (nid, m.hw, m.rol, share))
            .collect::<Vec<_>>();
        let clcr = ClusterCreditRecord {
            session_id: u128::from(now),
            cluster_id: [0x77; 32],
            coordinator_id: 10,
            gross_milli: alloc.gross_milli,
            fee_milli: alloc.fee_milli,
            net_pool_milli: alloc.net_pool_milli,
            dust_milli: alloc.dust_milli,
            coord_bonus_milli: alloc.coord_bonus_milli,
            ts_secs: now - 30,
            shards_merkle_root: [0x78; 32],
            participants,
        };
        st.quota
            .record_cluster_credit(&clcr.encode())
            .expect("CLCR1");
        snap_pre_slash = std::fs::read(&log_path).expect("snap pre-slash");
        let router = app(st);
        let h = body_json(
            router
                .clone()
                .oneshot(req_get("/health", None))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(h["session_log_tamper_proof"], true);
        let s = body_json(
            router
                .clone()
                .oneshot(req_get("/v1/audit/status", Some(&api_key)))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(s["session_log_tamper_proof"], true);

        let ch = AuditChallenge::sign([0x79; 32], 7, 9, now - 30, now, &k9).expect("ch");
        let ch_body = serde_json::json!({
            "challenge_id_hex": encode_hex(&ch.challenge_id),
            "receipt_hash_hex": encode_hex(&ch.receipt_hash),
            "accused_node_id": ch.accused_node_id,
            "challenger_node_id": ch.challenger_node_id,
            "receipt_ts_secs": ch.receipt_ts_secs,
            "created_ts_secs": ch.created_ts_secs,
            "pubkey_hex": encode_hex(k9.verifying_key().as_bytes()),
            "sig_hex": encode_hex(&ch.sig),
        });
        assert_eq!(
            router
                .clone()
                .oneshot(req_post("/v1/audit/challenge", &api_key, &ch_body))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        let claim = DelatorClaim::sign(ch.challenge_id, 9, b"tp".to_vec(), now, &k9).expect("dela");
        assert_eq!(
            router
                .clone()
                .oneshot(req_post(
                    "/v1/audit/delator",
                    &api_key,
                    &dela_json(&claim, &encode_hex(k9.verifying_key().as_bytes())),
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        let v2 = AuditVerdict::sign(
            ch.challenge_id,
            7,
            2,
            VerdictKind::FraudAttributed,
            10,
            now,
            &k2,
        )
        .expect("v2");
        let v3 = AuditVerdict::sign(
            ch.challenge_id,
            7,
            3,
            VerdictKind::FraudAttributed,
            10,
            now,
            &k3,
        )
        .expect("v3");
        let _ = router
            .clone()
            .oneshot(req_post(
                "/v1/audit/verdict",
                &api_key,
                &verdict_json_dela(&v2, &encode_hex(k2.verifying_key().as_bytes())),
            ))
            .await
            .unwrap();
        let j = body_json(
            router
                .oneshot(req_post(
                    "/v1/audit/verdict",
                    &api_key,
                    &verdict_json_dela(&v3, &encode_hex(k3.verifying_key().as_bytes())),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(j["collateral_slashed"], true);
        hwm_after_slash =
            std::fs::read(moev_core::storage::session_log_hwm_path(&log_path)).expect("hwm");
    }

    // 1) Reinicio limpio OK.
    {
        let st = AppState::from_config(&cfg).expect("reinicio limpio MOEVLOG2");
        assert!(st.quota.is_tamper_proof());
        assert_eq!(st.quota.collateral_slash_count(), 1);
    }

    // 2) Manipulación de 1 byte en disco → falla cerrado.
    let orig = std::fs::read(&log_path).expect("orig");
    let mut tampered = orig.clone();
    let mid = tampered.len() / 2;
    tampered[mid] ^= 0x40;
    std::fs::write(&log_path, &tampered).expect("tamper");
    assert!(AppState::from_config(&cfg).is_err());

    // 3) Rollback al snapshot pre-slash manteniendo .sl.hwm → falla cerrado.
    std::fs::write(&log_path, &snap_pre_slash).expect("rollback");
    std::fs::write(
        moev_core::storage::session_log_hwm_path(&log_path),
        &hwm_after_slash,
    )
    .expect("hwm keep");
    let err = AppState::from_config(&cfg)
        .err()
        .expect("rollback debe fallar cerrado");
    assert!(err.to_string().contains("rollback"), "error: {err}");

    // 4) Restaurar log intacto vuelve a arrancar.
    std::fs::write(&log_path, &orig).expect("restore");
    assert!(AppState::from_config(&cfg).is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_dela_v1_front_running_rechazado() {
    use ed25519_dalek::SigningKey;
    use moev_core::audit::{AuditChallenge, AuditVerdict, DelatorClaim, VerdictKind};
    use moev_core::cluster::ClusterCreditRecord;
    use moev_core::credit::{
        distribuir_cluster_cu, scaled_coord_bonus_mille, ClusterMember, HardwareClass,
        NodeHardware, Rol,
    };
    use moev_gateway::receipts::encode_hex;

    let dir = std::env::temp_dir().join(format!("moev-gw-q4-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("tmp dir");
    let log_path = dir.join("q4.moevlog");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("reloj")
        .as_secs();
    let quota = Arc::new(SessionLogQuota::open(&log_path, 50_000_000).expect("quota"));
    let c_hw = NodeHardware::new(HardwareClass::Coordinator, false);
    let w_hw = NodeHardware::new(HardwareClass::Worker8GB, false);
    let members = vec![
        ClusterMember {
            node_id: 10,
            hw: c_hw,
            rol: Rol::Coordinator,
        },
        ClusterMember {
            node_id: 7,
            hw: w_hw,
            rol: Rol::Decode,
        },
    ];
    let alloc =
        distribuir_cluster_cu(600_000, &members, scaled_coord_bonus_mille(1)).expect("alloc");
    let participants = members
        .iter()
        .zip(alloc.shares.iter())
        .map(|(m, &(nid, share))| (nid, m.hw, m.rol, share))
        .collect::<Vec<_>>();
    let share_7 = participants.iter().find(|p| p.0 == 7).expect("nodo 7").3;
    let clcr = ClusterCreditRecord {
        session_id: u128::from(now),
        cluster_id: [0x55; 32],
        coordinator_id: 10,
        gross_milli: alloc.gross_milli,
        fee_milli: alloc.fee_milli,
        net_pool_milli: alloc.net_pool_milli,
        dust_milli: alloc.dust_milli,
        coord_bonus_milli: alloc.coord_bonus_milli,
        ts_secs: now - 40,
        shards_merkle_root: [0x56; 32],
        participants,
    };
    quota.record_cluster_credit(&clcr.encode()).expect("CLCR1");
    let k2 = SigningKey::from_bytes(&[0xB2; 32]);
    let k3 = SigningKey::from_bytes(&[0xB3; 32]);
    let k9 = SigningKey::from_bytes(&[0xB9; 32]);
    let k11 = SigningKey::from_bytes(&[0xBB; 32]);
    let mut cfg = GatewayConfig {
        models: vec!["tiny".into()],
        volatile_keys: true,
        quota_mode: QuotaMode::SessionLog,
        quota_log_path: log_path,
        rate_limit_per_min: 10_000,
        audit_certificate_threshold: 2,
        ..GatewayConfig::default()
    };
    cfg.audit_auditor_pubkeys
        .insert(2, encode_hex(k2.verifying_key().as_bytes()));
    cfg.audit_auditor_pubkeys
        .insert(3, encode_hex(k3.verifying_key().as_bytes()));
    cfg.audit_delator_pubkeys
        .insert(9, encode_hex(k9.verifying_key().as_bytes()));
    cfg.audit_delator_pubkeys
        .insert(11, encode_hex(k11.verifying_key().as_bytes()));
    let (st, key) = session_state(cfg, &quota, 0xB8);
    let router = app(st);

    // Nodo 9 abre el desafío.
    let ch = AuditChallenge::sign([0x57; 32], 7, 9, now - 40, now, &k9).expect("ch");
    let ch_body = serde_json::json!({
        "challenge_id_hex": encode_hex(&ch.challenge_id),
        "receipt_hash_hex": encode_hex(&ch.receipt_hash),
        "accused_node_id": ch.accused_node_id,
        "challenger_node_id": ch.challenger_node_id,
        "receipt_ts_secs": ch.receipt_ts_secs,
        "created_ts_secs": ch.created_ts_secs,
        "pubkey_hex": encode_hex(k9.verifying_key().as_bytes()),
        "sig_hex": encode_hex(&ch.sig),
    });
    assert_eq!(
        router
            .clone()
            .oneshot(req_post("/v1/audit/challenge", &key, &ch_body))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );

    // Front-runner registrado (11) distinto de challenger (9) → 400.
    let fr = DelatorClaim::sign(ch.challenge_id, 11, b"front-run".to_vec(), now, &k11).expect("fr");
    assert_eq!(
        router
            .clone()
            .oneshot(req_post(
                "/v1/audit/delator",
                &key,
                &dela_json(&fr, &encode_hex(k11.verifying_key().as_bytes())),
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(quota.delator_claim_count(), 0);

    // Retador original (9) sí puede reclamar y cobrar el 10 %.
    let legit = DelatorClaim::sign(ch.challenge_id, 9, b"orig".to_vec(), now, &k9).expect("legit");
    assert_eq!(
        router
            .clone()
            .oneshot(req_post(
                "/v1/audit/delator",
                &key,
                &dela_json(&legit, &encode_hex(k9.verifying_key().as_bytes())),
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let v2 = AuditVerdict::sign(
        ch.challenge_id,
        7,
        2,
        VerdictKind::FraudAttributed,
        10,
        now,
        &k2,
    )
    .expect("v2");
    let v3 = AuditVerdict::sign(
        ch.challenge_id,
        7,
        3,
        VerdictKind::FraudAttributed,
        10,
        now,
        &k3,
    )
    .expect("v3");
    let _ = router
        .clone()
        .oneshot(req_post(
            "/v1/audit/verdict",
            &key,
            &verdict_json_dela(&v2, &encode_hex(k2.verifying_key().as_bytes())),
        ))
        .await
        .unwrap();
    let j = body_json(
        router
            .oneshot(req_post(
                "/v1/audit/verdict",
                &key,
                &verdict_json_dela(&v3, &encode_hex(k3.verifying_key().as_bytes())),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(j["collateral_slashed"], true);
    assert_eq!(j["whistleblower_bounty_milli"], share_7 / 10);
    let _ = std::fs::remove_dir_all(&dir);
}

struct FaultInjectingQuota {
    inner: Arc<SessionLogQuota>,
    fail_slash: Arc<std::sync::atomic::AtomicBool>,
}

impl moev_gateway::bridge::QuotaReader for FaultInjectingQuota {
    fn snapshot(&self) -> moev_gateway::bridge::QuotaSnapshot {
        self.inner.snapshot()
    }
    fn consume(&self, milli: u64) -> moev_gateway::bridge::QuotaSnapshot {
        self.inner.consume(milli)
    }
    fn is_persistent(&self) -> bool {
        self.inner.is_persistent()
    }
    fn is_tamper_proof(&self) -> bool {
        self.inner.is_tamper_proof()
    }
    fn record_cluster_credit(&self, payload: &[u8]) -> Result<(), moev_gateway::GatewayError> {
        self.inner.record_cluster_credit(payload)
    }
    fn cluster_credit_records(&self) -> Vec<Vec<u8>> {
        self.inner.cluster_credit_records()
    }
    fn record_audit_event(&self, payload: &[u8]) -> Result<(), moev_gateway::GatewayError> {
        self.inner.record_audit_event(payload)
    }
    fn audit_event_records(&self) -> Vec<Vec<u8>> {
        self.inner.audit_event_records()
    }
    fn audit_event_count(&self) -> usize {
        self.inner.audit_event_count()
    }
    fn record_audit_challenge(&self, payload: &[u8]) -> Result<(), moev_gateway::GatewayError> {
        self.inner.record_audit_challenge(payload)
    }
    fn audit_challenge_records(&self) -> Vec<Vec<u8>> {
        self.inner.audit_challenge_records()
    }
    fn audit_challenge_count(&self) -> usize {
        self.inner.audit_challenge_count()
    }
    fn record_delator_claim(&self, payload: &[u8]) -> Result<(), moev_gateway::GatewayError> {
        self.inner.record_delator_claim(payload)
    }
    fn delator_claim_records(&self) -> Vec<Vec<u8>> {
        self.inner.delator_claim_records()
    }
    fn delator_claim_count(&self) -> usize {
        self.inner.delator_claim_count()
    }
    fn record_collateral_slash(&self, payload: &[u8]) -> Result<(), moev_gateway::GatewayError> {
        if self.fail_slash.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(moev_gateway::GatewayError::Storage(
                "ENOSPC inyectado".into(),
            ));
        }
        self.inner.record_collateral_slash(payload)
    }
    fn collateral_slash_records(&self) -> Vec<Vec<u8>> {
        self.inner.collateral_slash_records()
    }
    fn collateral_slash_count(&self) -> usize {
        self.inner.collateral_slash_count()
    }
    fn collateral_replay_records(&self) -> Vec<(u8, Vec<u8>)> {
        self.inner.collateral_replay_records()
    }
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_mut_e8_enospc_entre_audv1_y_cols1_reconcilia_on_read_sin_doble_slash() {
    use ed25519_dalek::SigningKey;
    use moev_core::audit::{AuditChallenge, AuditVerdict, DelatorClaim, VerdictKind};
    use moev_core::cluster::ClusterCreditRecord;
    use moev_core::credit::{
        distribuir_cluster_cu, scaled_coord_bonus_mille, ClusterMember, HardwareClass,
        NodeHardware, Rol,
    };
    use moev_gateway::receipts::encode_hex;
    use std::sync::atomic::{AtomicBool, Ordering};

    let dir = std::env::temp_dir().join(format!("moev-gw-mute8-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("tmp dir");
    let log_path = dir.join("mute8.moevlog");
    let gw_key = SigningKey::from_bytes(&[0xE1; 32]);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("reloj")
        .as_secs();
    let real_quota = Arc::new(
        SessionLogQuota::open_signed(&log_path, 50_000_000, gw_key.clone()).expect("open_signed"),
    );
    let fail_slash = Arc::new(AtomicBool::new(true));
    let faulty: Arc<dyn moev_gateway::bridge::QuotaReader> = Arc::new(FaultInjectingQuota {
        inner: Arc::clone(&real_quota),
        fail_slash: Arc::clone(&fail_slash),
    });

    let members = vec![
        ClusterMember {
            node_id: 10,
            hw: NodeHardware::new(HardwareClass::Coordinator, false),
            rol: Rol::Coordinator,
        },
        ClusterMember {
            node_id: 7,
            hw: NodeHardware::new(HardwareClass::Worker8GB, false),
            rol: Rol::Decode,
        },
    ];
    let alloc =
        distribuir_cluster_cu(500_000, &members, scaled_coord_bonus_mille(1)).expect("alloc");
    let participants = members
        .iter()
        .zip(alloc.shares.iter())
        .map(|(m, &(nid, share))| (nid, m.hw, m.rol, share))
        .collect::<Vec<_>>();
    let share_7 = participants.iter().find(|p| p.0 == 7).expect("nodo 7").3;
    let clcr = ClusterCreditRecord {
        session_id: u128::from(now),
        cluster_id: [0x88; 32],
        coordinator_id: 10,
        gross_milli: alloc.gross_milli,
        fee_milli: alloc.fee_milli,
        net_pool_milli: alloc.net_pool_milli,
        dust_milli: alloc.dust_milli,
        coord_bonus_milli: alloc.coord_bonus_milli,
        ts_secs: now - 30,
        shards_merkle_root: [0x89; 32],
        participants,
    };
    real_quota
        .record_cluster_credit(&clcr.encode())
        .expect("CLCR1");

    let k2 = SigningKey::from_bytes(&[0xC2; 32]);
    let k3 = SigningKey::from_bytes(&[0xC3; 32]);
    let k9 = SigningKey::from_bytes(&[0xC9; 32]);
    let mut cfg = GatewayConfig {
        models: vec!["tiny".into()],
        volatile_keys: true,
        quota_mode: QuotaMode::SessionLog,
        quota_log_path: log_path.clone(),
        rate_limit_per_min: 10_000,
        audit_certificate_threshold: 2,
        ..GatewayConfig::default()
    };
    cfg.audit_auditor_pubkeys
        .insert(2, encode_hex(k2.verifying_key().as_bytes()));
    cfg.audit_auditor_pubkeys
        .insert(3, encode_hex(k3.verifying_key().as_bytes()));
    cfg.audit_delator_pubkeys
        .insert(9, encode_hex(k9.verifying_key().as_bytes()));
    let st = AppState {
        auth: Arc::new(AuthService::new(Arc::new(VolatileKeyStore::default())).unwrap()),
        config: Arc::new(cfg.clone()),
        quota: faulty,
        backend: Arc::new(FakeBackend { tokens: 5 }),
        limiter: Arc::new(RateLimiter::new(10_000)),
        receipts: Arc::new(moev_gateway::ReceiptSigner::from_seed([0xE1; 32])),
        stream_sem: Arc::new(tokio::sync::Semaphore::new(
            moev_gateway::routes::MAX_CONCURRENT_STREAMS,
        )),
        metrics: Arc::new(moev_gateway::metrics::GatewayMetrics::default()),
        beacon: Arc::new(moev_gateway::beacon::BeaconState::default()),
    };
    let key = generar_key(&st);
    let router = app(st);

    let ch = AuditChallenge::sign([0x8A; 32], 7, 9, now - 30, now, &k9).expect("ch");
    let ch_body = serde_json::json!({
        "challenge_id_hex": encode_hex(&ch.challenge_id),
        "receipt_hash_hex": encode_hex(&ch.receipt_hash),
        "accused_node_id": ch.accused_node_id,
        "challenger_node_id": ch.challenger_node_id,
        "receipt_ts_secs": ch.receipt_ts_secs,
        "created_ts_secs": ch.created_ts_secs,
        "pubkey_hex": encode_hex(k9.verifying_key().as_bytes()),
        "sig_hex": encode_hex(&ch.sig),
    });
    assert_eq!(
        router
            .clone()
            .oneshot(req_post("/v1/audit/challenge", &key, &ch_body))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let claim = DelatorClaim::sign(ch.challenge_id, 9, b"e8".to_vec(), now, &k9).expect("dela");
    assert_eq!(
        router
            .clone()
            .oneshot(req_post(
                "/v1/audit/delator",
                &key,
                &dela_json(&claim, &encode_hex(k9.verifying_key().as_bytes())),
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let v2 = AuditVerdict::sign(
        ch.challenge_id,
        7,
        2,
        VerdictKind::FraudAttributed,
        10,
        now,
        &k2,
    )
    .expect("v2");
    let v3 = AuditVerdict::sign(
        ch.challenge_id,
        7,
        3,
        VerdictKind::FraudAttributed,
        10,
        now,
        &k3,
    )
    .expect("v3");
    assert_eq!(
        router
            .clone()
            .oneshot(req_post(
                "/v1/audit/verdict",
                &key,
                &verdict_json_dela(&v2, &encode_hex(k2.verifying_key().as_bytes())),
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );

    // 1) Fallo ENOSPC inyectado entre AUDV1 #2 y COLS1 → 500, AUDV1 persistido, COLS1=0.
    let r3 = router
        .clone()
        .oneshot(req_post(
            "/v1/audit/verdict",
            &key,
            &verdict_json_dela(&v3, &encode_hex(k3.verifying_key().as_bytes())),
        ))
        .await
        .unwrap();
    assert_eq!(r3.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(real_quota.audit_event_count(), 2);
    assert_eq!(real_quota.collateral_slash_count(), 0);

    // 2) Mientras persiste ENOSPC: no libera y reporta pendiente = 1.
    let col_err = body_json(
        router
            .clone()
            .oneshot(req_get("/v1/earnings/collateral/7", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(col_err["collateral_pending_reconcile"], 1);
    assert_eq!(col_err["released_milli"], 0);
    assert_eq!(real_quota.collateral_slash_count(), 0);

    // 3) Se recupera el disco: la siguiente lectura reconcilia on-read sin reiniciar.
    fail_slash.store(false, Ordering::SeqCst);
    let col_ok = body_json(
        router
            .clone()
            .oneshot(req_get("/v1/earnings/collateral/7", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(col_ok["collateral_pending_reconcile"], 0);
    assert_eq!(col_ok["pending_milli"], 0);
    assert_eq!(col_ok["slashed_total_milli"], share_7);
    assert_eq!(col_ok["conserves"], true);
    assert_eq!(real_quota.collateral_slash_count(), 1);
    let col9 = body_json(
        router
            .clone()
            .oneshot(req_get("/v1/earnings/collateral/9", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(col9["bounty_milli"], share_7 / 10);
    drop(router);
    drop(real_quota);

    // 4) Reinicio desde disco: idempotente, sin doble slash.
    let q2 = Arc::new(SessionLogQuota::open_signed(&log_path, 50_000_000, gw_key).expect("reopen"));
    let (st2, key2) = session_state(cfg, &q2, 0xE2);
    let r2 = app(st2);
    assert_eq!(q2.collateral_slash_count(), 1);
    let s2 = body_json(
        r2.oneshot(req_get("/v1/audit/status", Some(&key2)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(s2["collateral_slashes_recovered"], 0);
    assert_eq!(s2["collateral_pending_reconcile"], 0);
    assert_eq!(s2["collateral_slashes_persisted"], 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[allow(clippy::too_many_lines)]
async fn setup_colw1_harness(
    tag: &str,
) -> (
    axum::Router,
    String,
    std::path::PathBuf,
    std::path::PathBuf,
    GatewayConfig,
    u64,
    u64,
    u64,
    ed25519_dalek::SigningKey,
    ed25519_dalek::SigningKey,
    ed25519_dalek::SigningKey,
    ed25519_dalek::SigningKey,
    ed25519_dalek::SigningKey,
) {
    use ed25519_dalek::SigningKey;
    use moev_core::audit::{
        AuditChallenge, AuditVerdict, DelatorClaim, VerdictKind, T_FRAUDE_SECS,
    };
    use moev_core::cluster::ClusterCreditRecord;
    use moev_core::credit::{
        distribuir_cluster_cu, scaled_coord_bonus_mille, ClusterMember, HardwareClass,
        NodeHardware, Rol,
    };
    use moev_gateway::receipts::encode_hex;

    let dir = std::env::temp_dir().join(format!("moev-gw-colw1-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("tmp dir");
    let log_path = dir.join("colw1.moevlog");
    let key_path = dir.join("gw.key");
    let k2 = SigningKey::from_bytes(&[0xA2; 32]);
    let k3 = SigningKey::from_bytes(&[0xA3; 32]);
    let k7 = SigningKey::from_bytes(&[0xA7; 32]);
    let k9 = SigningKey::from_bytes(&[0xA9; 32]);
    let k12 = SigningKey::from_bytes(&[0xAC; 32]);
    let mut cfg = GatewayConfig {
        models: vec!["tiny".into()],
        volatile_keys: true,
        quota_mode: QuotaMode::SessionLog,
        quota_log_path: log_path.clone(),
        receipt_key_path: Some(key_path),
        rate_limit_per_min: 10_000,
        audit_certificate_threshold: 2,
        ..GatewayConfig::default()
    };
    cfg.audit_auditor_pubkeys
        .insert(2, encode_hex(k2.verifying_key().as_bytes()));
    cfg.audit_auditor_pubkeys
        .insert(3, encode_hex(k3.verifying_key().as_bytes()));
    cfg.audit_delator_pubkeys
        .insert(9, encode_hex(k9.verifying_key().as_bytes()));
    cfg.cluster_worker_pubkeys
        .insert(7, encode_hex(k7.verifying_key().as_bytes()));
    cfg.cluster_worker_pubkeys
        .insert(12, encode_hex(k12.verifying_key().as_bytes()));

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("reloj")
        .as_secs();
    let st = AppState::from_config(&cfg).expect("open MOEVLOG2");
    let api_key = generar_key(&st);
    let make_clcr = |workers: &[u64], ts: u64, sid: u128| {
        let mut members = vec![ClusterMember {
            node_id: 10,
            hw: NodeHardware::new(HardwareClass::Coordinator, false),
            rol: Rol::Coordinator,
        }];
        for w in workers {
            members.push(ClusterMember {
                node_id: *w,
                hw: NodeHardware::new(HardwareClass::Worker8GB, false),
                rol: Rol::Decode,
            });
        }
        let alloc =
            distribuir_cluster_cu(400_000, &members, scaled_coord_bonus_mille(workers.len()))
                .expect("alloc");
        let participants = members
            .iter()
            .zip(alloc.shares.iter())
            .map(|(m, &(nid, share))| (nid, m.hw, m.rol, share))
            .collect::<Vec<_>>();
        ClusterCreditRecord {
            session_id: sid,
            cluster_id: [0x66; 32],
            coordinator_id: 10,
            gross_milli: alloc.gross_milli,
            fee_milli: alloc.fee_milli,
            net_pool_milli: alloc.net_pool_milli,
            dust_milli: alloc.dust_milli,
            coord_bonus_milli: alloc.coord_bonus_milli,
            ts_secs: ts,
            shards_merkle_root: [0x67; 32],
            participants,
        }
    };
    let clcr_fresh = make_clcr(&[7], now - 30, u128::from(now));
    let share_7 = clcr_fresh
        .participants
        .iter()
        .find(|p| p.0 == 7)
        .expect("7")
        .3;
    let clcr_matured = make_clcr(&[12], now - T_FRAUDE_SECS - 60, u128::from(now) + 1);
    let share_12 = clcr_matured
        .participants
        .iter()
        .find(|p| p.0 == 12)
        .expect("12")
        .3;
    st.quota
        .record_cluster_credit(&clcr_fresh.encode())
        .expect("CLCR fresh");
    st.quota
        .record_cluster_credit(&clcr_matured.encode())
        .expect("CLCR matured");
    let router = app(st);

    let ch = AuditChallenge::sign([0x68; 32], 7, 9, now - 30, now, &k9).expect("ch");
    let ch_body = serde_json::json!({
        "challenge_id_hex": encode_hex(&ch.challenge_id),
        "receipt_hash_hex": encode_hex(&ch.receipt_hash),
        "accused_node_id": ch.accused_node_id,
        "challenger_node_id": ch.challenger_node_id,
        "receipt_ts_secs": ch.receipt_ts_secs,
        "created_ts_secs": ch.created_ts_secs,
        "pubkey_hex": encode_hex(k9.verifying_key().as_bytes()),
        "sig_hex": encode_hex(&ch.sig),
    });
    assert_eq!(
        router
            .clone()
            .oneshot(req_post("/v1/audit/challenge", &api_key, &ch_body))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let claim = DelatorClaim::sign(ch.challenge_id, 9, b"w".to_vec(), now, &k9).expect("dela");
    assert_eq!(
        router
            .clone()
            .oneshot(req_post(
                "/v1/audit/delator",
                &api_key,
                &dela_json(&claim, &encode_hex(k9.verifying_key().as_bytes())),
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let v2 = AuditVerdict::sign(
        ch.challenge_id,
        7,
        2,
        VerdictKind::FraudAttributed,
        10,
        now,
        &k2,
    )
    .expect("v2");
    let v3 = AuditVerdict::sign(
        ch.challenge_id,
        7,
        3,
        VerdictKind::FraudAttributed,
        10,
        now,
        &k3,
    )
    .expect("v3");
    let _ = router
        .clone()
        .oneshot(req_post(
            "/v1/audit/verdict",
            &api_key,
            &verdict_json_dela(&v2, &encode_hex(k2.verifying_key().as_bytes())),
        ))
        .await
        .unwrap();
    let _ = router
        .clone()
        .oneshot(req_post(
            "/v1/audit/verdict",
            &api_key,
            &verdict_json_dela(&v3, &encode_hex(k3.verifying_key().as_bytes())),
        ))
        .await
        .unwrap();
    (
        router, api_key, dir, log_path, cfg, now, share_7, share_12, k2, k3, k7, k9, k12,
    )
}

fn colw_json(rec: &moev_core::credit::CollateralWithdrawalRecord) -> serde_json::Value {
    use moev_gateway::receipts::encode_hex;
    serde_json::json!({
        "withdrawal_id_hex": encode_hex(&rec.withdrawal_id),
        "node_id": rec.node_id,
        "earnings_milli": rec.earnings_milli,
        "bounty_milli": rec.bounty_milli,
        "ts_secs": rec.ts_secs,
        "pubkey_hex": encode_hex(&rec.node_pubkey),
        "sig_hex": encode_hex(&rec.sig),
    })
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_colw1_retiro_ganancias_maduras_y_bounty_ok() {
    use moev_core::credit::CollateralWithdrawalRecord;
    let (router, key, dir, _log_path, cfg, now, share_7, share_12, _k2, k3, _k7, k9, k12) =
        setup_colw1_harness("ok").await;
    let b10 = share_7 / 10;

    let w12 =
        CollateralWithdrawalRecord::sign([0x21; 32], 12, share_12, 0, now, &k12).expect("w12");
    let j12 = body_json(
        router
            .clone()
            .oneshot(req_post("/v1/earnings/withdraw", &key, &colw_json(&w12)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(j12["accepted"], true);
    assert_eq!(j12["persisted_kind"], 17);
    assert_eq!(j12["withdrawn_total_now_milli"], share_12);
    assert_eq!(j12["remaining_withdrawable_milli"], 0);
    assert_eq!(j12["conserves"], true);

    let w9 = CollateralWithdrawalRecord::sign([0x22; 32], 9, 0, b10, now, &k9).expect("w9");
    let j9 = body_json(
        router
            .clone()
            .oneshot(req_post("/v1/earnings/withdraw", &key, &colw_json(&w9)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(j9["accepted"], true);
    assert_eq!(j9["remaining_bounty_milli"], 0);
    assert_eq!(j9["conserves"], true);

    let w3 = CollateralWithdrawalRecord::sign([0x23; 32], 3, 0, b10, now, &k3).expect("w3");
    let j3 = body_json(
        router
            .clone()
            .oneshot(req_post("/v1/earnings/withdraw", &key, &colw_json(&w3)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(j3["accepted"], true);
    assert_eq!(j3["conserves"], true);
    drop(router);

    // Reinicio desde MOEVLOG2: replay exacto de CLCR1 + COLS1 + COLW1.
    let st2 = AppState::from_config(&cfg).expect("reopen MOEVLOG2");
    let key2 = generar_key(&st2);
    let r2 = app(st2);
    let s2 = body_json(
        r2.clone()
            .oneshot(req_get("/v1/audit/status", Some(&key2)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(s2["collateral_withdrawals_persisted"], 3);
    assert_eq!(s2["collateral_withdrawn_total_milli"], share_12 + 2 * b10);
    assert_eq!(s2["collateral_conserves"], true);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_colw1_retiro_congelado_por_desafio_rechazado() {
    use moev_core::audit::AuditChallenge;
    use moev_core::credit::CollateralWithdrawalRecord;
    use moev_gateway::receipts::encode_hex;
    let (router, key, dir, _log_path, _cfg, now, _share_7, share_12, _k2, _k3, _k7, k9, k12) =
        setup_colw1_harness("frozen").await;
    // Abrir desafío fresco contra nodo 12 (aunque su lote ya venció hace 60 s).
    let ch = AuditChallenge::sign([0x69; 32], 12, 9, now - 60, now, &k9).expect("ch12");
    let ch_body = serde_json::json!({
        "challenge_id_hex": encode_hex(&ch.challenge_id),
        "receipt_hash_hex": encode_hex(&ch.receipt_hash),
        "accused_node_id": ch.accused_node_id,
        "challenger_node_id": ch.challenger_node_id,
        "receipt_ts_secs": ch.receipt_ts_secs,
        "created_ts_secs": ch.created_ts_secs,
        "pubkey_hex": encode_hex(k9.verifying_key().as_bytes()),
        "sig_hex": encode_hex(&ch.sig),
    });
    assert_eq!(
        router
            .clone()
            .oneshot(req_post("/v1/audit/challenge", &key, &ch_body))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let w12 =
        CollateralWithdrawalRecord::sign([0x24; 32], 12, share_12, 0, now, &k12).expect("w12");
    assert_eq!(
        router
            .oneshot(req_post("/v1/earnings/withdraw", &key, &colw_json(&w12)))
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_colw1_retiro_sobre_saldo_o_no_maduro_rechazado() {
    use moev_core::credit::CollateralWithdrawalRecord;
    let (router, key, dir, _log_path, _cfg, now, share_7, share_12, _k2, _k3, k7, k9, k12) =
        setup_colw1_harness("over").await;
    let over_e =
        CollateralWithdrawalRecord::sign([0x25; 32], 12, share_12 + 1, 0, now, &k12).expect("over");
    assert_eq!(
        router
            .clone()
            .oneshot(req_post("/v1/earnings/withdraw", &key, &colw_json(&over_e)))
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    let over_b = CollateralWithdrawalRecord::sign([0x26; 32], 9, 0, share_7, now, &k9).expect("ob");
    assert_eq!(
        router
            .clone()
            .oneshot(req_post("/v1/earnings/withdraw", &key, &colw_json(&over_b)))
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    // Nodo 7 no tiene ganancias retirables (slasheadas y además no maduras).
    let imm = CollateralWithdrawalRecord::sign([0x27; 32], 7, 1, 0, now, &k7).expect("imm");
    assert_eq!(
        router
            .oneshot(req_post("/v1/earnings/withdraw", &key, &colw_json(&imm)))
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_colw1_doble_retiro_y_firma_invalida_rechazados() {
    use moev_core::credit::CollateralWithdrawalRecord;
    let (router, key, dir, _log_path, _cfg, now, share_7, _share_12, _k2, _k3, _k7, k9, _k12) =
        setup_colw1_harness("dup").await;
    let b10 = share_7 / 10;
    let w9 = CollateralWithdrawalRecord::sign([0x28; 32], 9, 0, b10 / 2, now, &k9).expect("w9");
    let mut bad = w9;
    bad.sig[0] ^= 0xFF;
    assert_eq!(
        router
            .clone()
            .oneshot(req_post("/v1/earnings/withdraw", &key, &colw_json(&bad)))
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        router
            .clone()
            .oneshot(req_post("/v1/earnings/withdraw", &key, &colw_json(&w9)))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    // Mismo withdrawal_id → 400.
    assert_eq!(
        router
            .oneshot(req_post("/v1/earnings/withdraw", &key, &colw_json(&w9)))
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_colw1_no_registrado_rechazado() {
    use ed25519_dalek::SigningKey;
    use moev_core::credit::CollateralWithdrawalRecord;
    let (router, key, dir, _log_path, _cfg, now, _share_7, _share_12, _k2, _k3, _k7, _k9, _k12) =
        setup_colw1_harness("unreg").await;
    let anon = SigningKey::from_bytes(&[0xFE; 32]);
    let w = CollateralWithdrawalRecord::sign([0x29; 32], 999, 100, 0, now, &anon).expect("w");
    assert_eq!(
        router
            .oneshot(req_post("/v1/earnings/withdraw", &key, &colw_json(&w)))
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_colw1_ts_futuro_no_adelanta_maduracion() {
    use ed25519_dalek::SigningKey;
    use moev_core::cluster::ClusterCreditRecord;
    use moev_core::credit::{
        distribuir_cluster_cu, scaled_coord_bonus_mille, ClusterMember, CollateralWithdrawalRecord,
        HardwareClass, NodeHardware, Rol,
    };
    use moev_gateway::receipts::encode_hex;
    let dir = std::env::temp_dir().join(format!(
        "moev-colw1-future-skew-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let log_path = dir.join("moev.moevlog");
    let key_path = dir.join("gw.key");
    let k15 = SigningKey::from_bytes(&[0x15; 32]);
    let mut cfg = GatewayConfig {
        volatile_keys: true,
        quota_mode: QuotaMode::SessionLog,
        quota_log_path: log_path,
        receipt_key_path: Some(key_path),
        ..GatewayConfig::default()
    };
    cfg.cluster_worker_pubkeys
        .insert(15, encode_hex(k15.verifying_key().as_bytes()));
    let st = AppState::from_config(&cfg).expect("open MOEVLOG2");
    let key = generar_key(&st);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("reloj")
        .as_secs();
    // Faltan 120 s para que venza la ventana de 24 h.
    let members = vec![
        ClusterMember {
            node_id: 10,
            hw: NodeHardware::new(HardwareClass::Coordinator, false),
            rol: Rol::Coordinator,
        },
        ClusterMember {
            node_id: 15,
            hw: NodeHardware::new(HardwareClass::Worker8GB, false),
            rol: Rol::Decode,
        },
    ];
    let alloc =
        distribuir_cluster_cu(400_000, &members, scaled_coord_bonus_mille(1)).expect("alloc");
    let participants = members
        .iter()
        .zip(alloc.shares.iter())
        .map(|(m, &(nid, share))| (nid, m.hw, m.rol, share))
        .collect::<Vec<_>>();
    let share_15 = participants.iter().find(|p| p.0 == 15).expect("15").3;
    let clcr = ClusterCreditRecord {
        session_id: u128::from(now),
        cluster_id: [0x31; 32],
        coordinator_id: 10,
        gross_milli: alloc.gross_milli,
        fee_milli: alloc.fee_milli,
        net_pool_milli: alloc.net_pool_milli,
        dust_milli: alloc.dust_milli,
        coord_bonus_milli: alloc.coord_bonus_milli,
        ts_secs: now - moev_core::audit::T_FRAUDE_SECS + 120,
        shards_merkle_root: [0x33; 32],
        participants,
    };
    st.quota
        .record_cluster_credit(&clcr.encode())
        .expect("persist CLCR");
    let router = app(st);
    // ts_secs = now + 200 adelantaría artificialmente la maduración (+80 s sobre T_FRAUDE_SECS).
    let w =
        CollateralWithdrawalRecord::sign([0x32; 32], 15, share_15, 0, now + 200, &k15).expect("w");
    assert_eq!(
        router
            .clone()
            .oneshot(req_post("/v1/earnings/withdraw", &key, &colw_json(&w)))
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    let info = body_json(
        router
            .oneshot(req_get("/v1/earnings/collateral/15", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(info["withdrawn_milli"], 0);
    assert_eq!(info["pending_milli"], share_15);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_colw1_conflicto_pubkey_entre_registros_rechazado() {
    use ed25519_dalek::SigningKey;
    use moev_core::credit::CollateralWithdrawalRecord;
    use moev_gateway::receipts::encode_hex;
    let dir = std::env::temp_dir().join(format!(
        "moev-colw1-conflict-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let k_a = SigningKey::from_bytes(&[0x41; 32]);
    let k_b = SigningKey::from_bytes(&[0x42; 32]);
    let k_c = SigningKey::from_bytes(&[0x44; 32]);
    let k_d = SigningKey::from_bytes(&[0x45; 32]);
    let mut cfg = GatewayConfig {
        volatile_keys: true,
        quota_mode: QuotaMode::SessionLog,
        quota_log_path: dir.join("moev.moevlog"),
        receipt_key_path: Some(dir.join("gw.key")),
        ..GatewayConfig::default()
    };
    cfg.audit_auditor_pubkeys
        .insert(20, encode_hex(k_a.verifying_key().as_bytes()));
    cfg.audit_auditor_pubkeys
        .insert(21, encode_hex(k_c.verifying_key().as_bytes()));
    cfg.audit_auditor_pubkeys
        .insert(22, encode_hex(k_d.verifying_key().as_bytes()));
    cfg.cluster_worker_pubkeys
        .insert(20, encode_hex(k_b.verifying_key().as_bytes()));
    let err = cfg
        .validate()
        .expect_err("GatewayConfig::validate debe rechazar claves en conflicto");
    assert!(
        err.to_string().contains("conflicto"),
        "error inesperado: {err}"
    );
    // Defensa en profundidad: aunque se construya AppState en memoria sin validate(),
    // POST /v1/earnings/withdraw también debe fallar cerrado.
    let st = AppState::from_config(&cfg).expect("open MOEVLOG2");
    let key = generar_key(&st);
    let router = app(st);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("reloj")
        .as_secs();
    let w = CollateralWithdrawalRecord::sign([0x43; 32], 20, 100, 0, now, &k_a).expect("w");
    let resp = router
        .oneshot(req_post("/v1/earnings/withdraw", &key, &colw_json(&w)))
        .await
        .unwrap();
    assert!(
        resp.status().is_server_error() || resp.status().is_client_error(),
        "conflicto entre registros debe rechazarse, obtenido {}",
        resp.status()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_mut_e10_slash_quorum_configurable_3_de_5() {
    use ed25519_dalek::SigningKey;
    use moev_core::audit::{AuditChallenge, AuditVerdict, VerdictKind};
    use moev_core::cluster::ClusterCreditRecord;
    use moev_core::credit::{
        distribuir_cluster_cu, scaled_coord_bonus_mille, ClusterMember, HardwareClass,
        NodeHardware, Rol,
    };
    use moev_gateway::receipts::encode_hex;
    let dir = std::env::temp_dir().join(format!(
        "moev-mut-e10-q3-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let log_path = dir.join("moev.moevlog");
    let key_path = dir.join("gw.key");
    let auditors: Vec<(u64, SigningKey)> = (2_u64..=6_u64)
        .map(|id| {
            let id_b = u8::try_from(id).expect("id byte");
            (id, SigningKey::from_bytes(&[0x50 + id_b; 32]))
        })
        .collect();
    let k_del = SigningKey::from_bytes(&[0x59; 32]);
    let mut cfg = GatewayConfig {
        volatile_keys: true,
        quota_mode: QuotaMode::SessionLog,
        quota_log_path: log_path,
        receipt_key_path: Some(key_path),
        audit_slash_quorum: 3,
        ..GatewayConfig::default()
    };
    for (nid, sk) in &auditors {
        cfg.audit_auditor_pubkeys
            .insert(*nid, encode_hex(sk.verifying_key().as_bytes()));
    }
    cfg.audit_delator_pubkeys
        .insert(9, encode_hex(k_del.verifying_key().as_bytes()));
    cfg.validate().expect("config 3-de-5 válida");
    let st = AppState::from_config(&cfg).expect("open MOEVLOG2");
    let key = generar_key(&st);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("reloj")
        .as_secs();
    let members = vec![
        ClusterMember {
            node_id: 10,
            hw: NodeHardware::new(HardwareClass::Coordinator, false),
            rol: Rol::Coordinator,
        },
        ClusterMember {
            node_id: 7,
            hw: NodeHardware::new(HardwareClass::Worker8GB, false),
            rol: Rol::Decode,
        },
    ];
    let alloc =
        distribuir_cluster_cu(400_000, &members, scaled_coord_bonus_mille(1)).expect("alloc");
    let participants = members
        .iter()
        .zip(alloc.shares.iter())
        .map(|(m, &(nid, share))| (nid, m.hw, m.rol, share))
        .collect::<Vec<_>>();
    let clcr = ClusterCreditRecord {
        session_id: u128::from(now),
        cluster_id: [0x61; 32],
        coordinator_id: 10,
        gross_milli: alloc.gross_milli,
        fee_milli: alloc.fee_milli,
        net_pool_milli: alloc.net_pool_milli,
        dust_milli: alloc.dust_milli,
        coord_bonus_milli: alloc.coord_bonus_milli,
        ts_secs: now - 60,
        shards_merkle_root: [0x63; 32],
        participants,
    };
    st.quota
        .record_cluster_credit(&clcr.encode())
        .expect("persist CLCR");
    let router = app(st);

    let status0 = body_json(
        router
            .clone()
            .oneshot(req_get("/v1/audit/status", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status0["collateral_slash_quorum"], 3);

    let ch = AuditChallenge::sign([0x62; 32], 7, 9, now - 30, now, &k_del).expect("ch");
    let ch_body = serde_json::json!({
        "challenge_id_hex": encode_hex(&ch.challenge_id),
        "receipt_hash_hex": encode_hex(&ch.receipt_hash),
        "accused_node_id": ch.accused_node_id,
        "challenger_node_id": ch.challenger_node_id,
        "receipt_ts_secs": ch.receipt_ts_secs,
        "created_ts_secs": ch.created_ts_secs,
        "pubkey_hex": encode_hex(k_del.verifying_key().as_bytes()),
        "sig_hex": encode_hex(&ch.sig),
    });
    assert_eq!(
        router
            .clone()
            .oneshot(req_post("/v1/audit/challenge", &key, &ch_body))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );

    // 1.º y 2.º veredicto FraudAttributed NO slashean con audit_slash_quorum = 3.
    for (nid, sk) in auditors.iter().take(2) {
        let v = AuditVerdict::sign(
            ch.challenge_id,
            7,
            *nid,
            VerdictKind::FraudAttributed,
            10,
            now,
            sk,
        )
        .expect("v");
        let j = body_json(
            router
                .clone()
                .oneshot(req_post(
                    "/v1/audit/verdict",
                    &key,
                    &verdict_json_dela(&v, &encode_hex(sk.verifying_key().as_bytes())),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(j["collateral_slashed"], false);
        assert_eq!(j["slash_quorum_required"], 3);
    }
    let s_mid = body_json(
        router
            .clone()
            .oneshot(req_get("/v1/audit/status", Some(&key)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(s_mid["collateral_slashes_persisted"], 0);
    drop(router);

    // Reinicio con solo 2 veredictos: recovery respeta audit_slash_quorum = 3.
    let st2 = AppState::from_config(&cfg).expect("reopen");
    let key2 = generar_key(&st2);
    let r2 = app(st2);
    let s_reopen = body_json(
        r2.clone()
            .oneshot(req_get("/v1/audit/status", Some(&key2)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(s_reopen["collateral_slashes_persisted"], 0);

    // 3.º auditor distinto sí dispara COLS1.
    let (nid3, sk3) = &auditors[2];
    let v3 = AuditVerdict::sign(
        ch.challenge_id,
        7,
        *nid3,
        VerdictKind::FraudAttributed,
        10,
        now,
        sk3,
    )
    .expect("v3");
    let j3 = body_json(
        r2.oneshot(req_post(
            "/v1/audit/verdict",
            &key2,
            &verdict_json_dela(&v3, &encode_hex(sk3.verifying_key().as_bytes())),
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(j3["collateral_slashed"], true);
    assert_eq!(j3["slash_quorum_required"], 3);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_q6_c2_cols1_persistido_sin_apply_en_memoria_hidrata_al_reiniciar() {
    use ed25519_dalek::SigningKey;
    use moev_core::audit::{
        AuditChallenge, AuditChallengeRecord, AuditEventRecord, AuditVerdict, BountyPolicy,
        DelatorClaim, VerdictKind,
    };
    use moev_core::cluster::ClusterCreditRecord;
    use moev_core::credit::{
        distribuir_cluster_cu, scaled_coord_bonus_mille, ClusterMember, CollateralSlashRecord,
        HardwareClass, NodeHardware, Rol, COLLATERAL_FRAUD_SLASH_MILLE,
    };
    use moev_gateway::receipts::encode_hex;
    let dir = std::env::temp_dir().join(format!(
        "moev-q6-c2-crash-after-cols1-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let log_path = dir.join("moev.moevlog");
    let key_path = dir.join("gw.key");
    let k2 = SigningKey::from_bytes(&[0x72; 32]);
    let k3 = SigningKey::from_bytes(&[0x73; 32]);
    let k9 = SigningKey::from_bytes(&[0x79; 32]);
    let mut cfg = GatewayConfig {
        volatile_keys: true,
        quota_mode: QuotaMode::SessionLog,
        quota_log_path: log_path,
        receipt_key_path: Some(key_path),
        ..GatewayConfig::default()
    };
    cfg.audit_auditor_pubkeys
        .insert(2, encode_hex(k2.verifying_key().as_bytes()));
    cfg.audit_auditor_pubkeys
        .insert(3, encode_hex(k3.verifying_key().as_bytes()));
    cfg.audit_delator_pubkeys
        .insert(9, encode_hex(k9.verifying_key().as_bytes()));
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("reloj")
        .as_secs();

    let st1 = AppState::from_config(&cfg).expect("open MOEVLOG2");
    let members = vec![
        ClusterMember {
            node_id: 10,
            hw: NodeHardware::new(HardwareClass::Coordinator, false),
            rol: Rol::Coordinator,
        },
        ClusterMember {
            node_id: 7,
            hw: NodeHardware::new(HardwareClass::Worker8GB, false),
            rol: Rol::Decode,
        },
    ];
    let alloc =
        distribuir_cluster_cu(400_000, &members, scaled_coord_bonus_mille(1)).expect("alloc");
    let participants = members
        .iter()
        .zip(alloc.shares.iter())
        .map(|(m, &(nid, share))| (nid, m.hw, m.rol, share))
        .collect::<Vec<_>>();
    let share_7 = participants.iter().find(|p| p.0 == 7).expect("7").3;
    let clcr = ClusterCreditRecord {
        session_id: u128::from(now),
        cluster_id: [0x70; 32],
        coordinator_id: 10,
        gross_milli: alloc.gross_milli,
        fee_milli: alloc.fee_milli,
        net_pool_milli: alloc.net_pool_milli,
        dust_milli: alloc.dust_milli,
        coord_bonus_milli: alloc.coord_bonus_milli,
        ts_secs: now - 60,
        shards_merkle_root: [0x71; 32],
        participants,
    };
    st1.quota
        .record_cluster_credit(&clcr.encode())
        .expect("CLCR1");

    let ch = AuditChallenge::sign([0x74; 32], 7, 9, now - 50, now, &k9).expect("ch");
    let auch = AuditChallengeRecord {
        challenge_id: ch.challenge_id,
        receipt_hash: ch.receipt_hash,
        accused_node_id: 7,
        challenger_node_id: 9,
        receipt_ts_secs: ch.receipt_ts_secs,
        created_ts_secs: ch.created_ts_secs,
        seen_at_secs: now,
        challenger_pubkey: k9.verifying_key().to_bytes(),
        sig: ch.sig,
    };
    st1.quota
        .record_audit_challenge(&auch.encode())
        .expect("AUCH1");
    let dela = DelatorClaim::sign(ch.challenge_id, 9, b"w".to_vec(), now, &k9).expect("dela");
    st1.quota
        .record_delator_claim(&dela.encode().expect("enc dela"))
        .expect("DELA1");
    for (nid, sk) in [(2_u64, &k2), (3_u64, &k3)] {
        let v = AuditVerdict::sign(
            ch.challenge_id,
            7,
            nid,
            VerdictKind::FraudAttributed,
            10,
            now,
            sk,
        )
        .expect("v");
        let rec = AuditEventRecord {
            challenge_id: v.challenge_id,
            accused_node_id: 7,
            auditor_node_id: nid,
            kind: VerdictKind::FraudAttributed,
            max_delta: v.max_delta,
            ts_secs: v.ts_secs,
            sig: v.sig,
        };
        st1.quota.record_audit_event(&rec.encode()).expect("AUDV1");
    }
    // Simula crash exacto entre paso 2 (record_collateral_slash) y paso 3
    // (apply_recorded_slash): COLS1 queda durable en MOEVLOG2 pero nunca se
    // aplica al ledger en memoria del proceso caído.
    let b10 = share_7 / 10;
    let burned = share_7 - 2 * b10;
    let cols = CollateralSlashRecord {
        challenge_id: ch.challenge_id,
        accused_node_id: 7,
        auditor_node_id: 3,
        challenger_node_id: Some(9),
        fraction_mille: COLLATERAL_FRAUD_SLASH_MILLE,
        slashed_milli: share_7,
        auditor_reward_milli: b10,
        whistleblower_reward_milli: b10,
        burned_milli: burned,
        ts_secs: now,
        bounty: BountyPolicy::WHISTLEBLOWER,
    };
    st1.quota
        .record_collateral_slash(&cols.encode())
        .expect("COLS1 durable sin apply en memoria");
    drop(st1);

    // Reinicio: AuditReplayGuard::from_quota escanea TODO collateral_replay_records(),
    // aplica el COLS1 existente y NO vuelve a ejecutar recovery ni doble slash.
    let st2 = AppState::from_config(&cfg).expect("reopen");
    let key2 = generar_key(&st2);
    let r2 = app(st2);
    let c7 = body_json(
        r2.clone()
            .oneshot(req_get("/v1/earnings/collateral/7", Some(&key2)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(c7["pending_milli"], 0);
    assert_eq!(c7["burned_total_milli"], burned);
    assert_eq!(c7["conserves"], true);

    let c3 = body_json(
        r2.clone()
            .oneshot(req_get("/v1/earnings/collateral/3", Some(&key2)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(c3["bounty_milli"], b10);

    let c9 = body_json(
        r2.clone()
            .oneshot(req_get("/v1/earnings/collateral/9", Some(&key2)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(c9["bounty_milli"], b10);

    let status = body_json(
        r2.oneshot(req_get("/v1/audit/status", Some(&key2)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status["collateral_slashes_persisted"], 1);
    assert_eq!(status["collateral_slashes_recovered"], 0);
    assert_eq!(status["collateral_pending_reconcile"], 0);
    assert_eq!(status["collateral_conserves"], true);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_q6_c3_cols1_corrupto_en_log_rechaza_arranque_fail_closed() {
    use moev_core::audit::BountyPolicy;
    use moev_core::cluster::ClusterCreditRecord;
    use moev_core::credit::{
        distribuir_cluster_cu, scaled_coord_bonus_mille, ClusterMember, CollateralSlashRecord,
        HardwareClass, NodeHardware, Rol, COLLATERAL_FRAUD_SLASH_MILLE,
    };
    let dir = std::env::temp_dir().join(format!(
        "moev-q6-c3-fail-closed-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let cfg = GatewayConfig {
        volatile_keys: true,
        quota_mode: QuotaMode::SessionLog,
        quota_log_path: dir.join("moev.moevlog"),
        receipt_key_path: Some(dir.join("gw.key")),
        ..GatewayConfig::default()
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("reloj")
        .as_secs();
    let st1 = AppState::from_config(&cfg).expect("open MOEVLOG2");
    let members = vec![
        ClusterMember {
            node_id: 10,
            hw: NodeHardware::new(HardwareClass::Coordinator, false),
            rol: Rol::Coordinator,
        },
        ClusterMember {
            node_id: 7,
            hw: NodeHardware::new(HardwareClass::Worker8GB, false),
            rol: Rol::Decode,
        },
    ];
    let alloc =
        distribuir_cluster_cu(400_000, &members, scaled_coord_bonus_mille(1)).expect("alloc");
    let participants = members
        .iter()
        .zip(alloc.shares.iter())
        .map(|(m, &(nid, share))| (nid, m.hw, m.rol, share))
        .collect::<Vec<_>>();
    let share_7 = participants.iter().find(|p| p.0 == 7).expect("7").3;
    let clcr = ClusterCreditRecord {
        session_id: u128::from(now),
        cluster_id: [0x80; 32],
        coordinator_id: 10,
        gross_milli: alloc.gross_milli,
        fee_milli: alloc.fee_milli,
        net_pool_milli: alloc.net_pool_milli,
        dust_milli: alloc.dust_milli,
        coord_bonus_milli: alloc.coord_bonus_milli,
        ts_secs: now - 60,
        shards_merkle_root: [0x81; 32],
        participants,
    };
    st1.quota
        .record_cluster_credit(&clcr.encode())
        .expect("CLCR1");
    // COLS1 firmado válidamente en MOEVLOG2 pero lógicamente inválido
    // (`slashed_milli > pending_milli` -> `InsufficientBond`).
    let bad_slash = share_7 + 1_000;
    let b10 = bad_slash / 10;
    let cols_bad = CollateralSlashRecord {
        challenge_id: [0x82; 32],
        accused_node_id: 7,
        auditor_node_id: 3,
        challenger_node_id: Some(9),
        fraction_mille: COLLATERAL_FRAUD_SLASH_MILLE,
        slashed_milli: bad_slash,
        auditor_reward_milli: b10,
        whistleblower_reward_milli: b10,
        burned_milli: bad_slash - 2 * b10,
        ts_secs: now,
        bounty: BountyPolicy::WHISTLEBLOWER,
    };
    st1.quota
        .record_collateral_slash(&cols_bad.encode())
        .expect("persist COLS1 incoherente");
    drop(st1);

    let Err(err) = AppState::from_config(&cfg) else {
        panic!("arranque debe fallar cerrado ante COLS1 no aplicable");
    };
    assert!(err.to_string().contains("COLS1"), "error inesperado: {err}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_iter97_qwen4_35b_a3b_sirve_chat_completions_con_recibo() {
    use moev_gateway::backend::LlamaServerBackend;
    use moev_gateway::ChatTemplate;
    let (url, _captured) = mock_http(&[
        "{\"prompt\":\"RENDERIZADO\"}",
        "{\"content\":\"4\",\"tokens_predicted\":1}",
    ]);
    let cfg = GatewayConfig {
        models: vec!["qwen4-35b-a3b".into()],
        volatile_keys: true,
        backend_url: Some(url.clone()),
        chat_template: ChatTemplate::LlamaServer,
        ..GatewayConfig::default()
    };
    cfg.validate()
        .expect("qwen4-35b-a3b debe ser válido en el catálogo");
    let st = AppState {
        auth: Arc::new(AuthService::new(Arc::new(VolatileKeyStore::default())).unwrap()),
        config: Arc::new(cfg),
        quota: Arc::new(VolatileQuota::new(1_000_000)),
        backend: Arc::new(LlamaServerBackend::new(&url, ChatTemplate::LlamaServer)),
        limiter: Arc::new(RateLimiter::new(60)),
        receipts: Arc::new(moev_gateway::ReceiptSigner::from_seed([0x97; 32])),
        stream_sem: Arc::new(tokio::sync::Semaphore::new(
            moev_gateway::routes::MAX_CONCURRENT_STREAMS,
        )),
        metrics: Arc::new(moev_gateway::metrics::GatewayMetrics::default()),
        beacon: Arc::new(moev_gateway::beacon::BeaconState::default()),
    };
    let key = generar_key(&st);
    let body = serde_json::json!({
        "model": "qwen4-35b-a3b",
        "messages": [{"role": "user", "content": "What is 2+2?"}],
        "max_tokens": 8,
    });
    let res = app(st)
        .oneshot(req_post("/v1/chat/completions", &key, &body))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let v = body_json(res).await;
    assert_eq!(v["choices"][0]["message"]["content"], "4");
    assert!(
        v["receipt_id"]
            .as_str()
            .is_some_and(|s| !s.trim().is_empty()),
        "debe emitir receipt_id válido: {v}"
    );
}
