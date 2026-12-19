//! Tests de integración del gateway (F0+F1) — el contrato que revisa el
//! operador antes de meter la UI (F2):
//! - auth: sin key → 401; key inválida → 401; esquema distinto de Bearer → 401.
//! - `/health` sin auth → 200.
//! - `/v1/models` con key → 200 con los modelos del nodo.
//! - rate limit → 429 + `Retry-After`.
//! - cuota: estimación > saldo → 429 `insufficient_quota`; cargo REAL por
//!   tokens generados vía `moev_core::credit`.
//! - backend ausente → 503; streaming → 501; modelo desconocido → 404.
//! - config: secretos en TOML → rechazo fail-closed; bind no-loopback → rechazo.
//! - keys volátiles: nada se persiste en filesystem.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use moev_gateway::auth::{self, AuthService, VolatileKeyStore};
use moev_gateway::backend::{BackendOutput, ChatRequest, InferenceBackend};
use moev_gateway::bridge::VolatileQuota;
use moev_gateway::config::GatewayConfig;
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
        })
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
    let bytes = axum::body::to_bytes(res.into_body(), 1_048_576).await.unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn health_sin_auth_200() {
    let st = state(1_000, 60, Arc::new(moev_gateway::backend::DisabledBackend));
    let res = app(st).oneshot(req_get("/health", None)).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let v = body_json(res).await;
    assert_eq!(v["status"], "ok");
    assert_eq!(v["version"], "iter-36-f0f1");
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
    let st = state(1_000_000, 60, Arc::new(moev_gateway::backend::DisabledBackend));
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
async fn chat_stream_501() {
    let st = state(1_000_000, 60, Arc::new(FakeBackend { tokens: 10 }));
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
    assert_eq!(res.status(), StatusCode::NOT_IMPLEMENTED);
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
    assert!(v["receipt_id"].is_null(), "binding de receipts es F3");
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
    assert!(!l.contains("sk-moev-secreta"), "la key cruda NO sale en el log: {l}");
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