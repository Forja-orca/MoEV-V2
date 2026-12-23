//! Binario `moev-gateway` (iter-43): servicio HTTP standalone compatible con
//! `OpenAI` delante de `llama-server`.
//!
//! Uso:
//! ```text
//! moev-gateway --config gateway.toml [--role inference|auditor|hybrid] [--new-key] [--init]
//! ```
//! `MOEV_GATEWAY_CONFIG` fija la ruta si no se pasa `--config`.
//!
//! Contrato de la API key (heredado del crate): si el almacén está vacío se
//! genera una key inicial y se muestra UNA vez por stdout
//! (`MOEV_GATEWAY_KEY=sk-moev-…`); con `--new-key` se rota y se invalidan las
//! anteriores. La key cruda nunca se escribe a fichero ni a log: solo su
//! digest va al keychain del SO (o a memoria con `volatile_keys = true`).

use moev_gateway::{AppState, GatewayConfig, GATEWAY_VERSION};
use std::io::Write as _;
use std::path::PathBuf;

fn usage() -> ! {
    eprintln!("uso: moev-gateway [--config <gateway.toml>] [--role inference|auditor|hybrid] [--new-key] [--init]");
    std::process::exit(2);
}

const STARTER_CONFIG_TOML: &str = r#"# Configuración inicial de MoEV Gateway (sin secretos — la API key se guarda
# como digest SHA-256 en el keychain del SO y se muestra una sola vez).
bind = "127.0.0.1"
port = 8787
models = ["olmoe-7b", "gpt-oss-20b", "qwen3-30b-a3b"]
backend_url = "http://127.0.0.1:8080"
chat_template = "llama-server"
chat_output = "raw"
receipt_key_path = "receipt.key"
drand_relays = [
  "https://api.drand.sh",
  "https://api2.drand.sh",
  "https://drand.cloudflare.com",
]

[quota]
mode = "session-log"
path = "moev-session.moevlog"
initial_milli = 1000000
"#;

#[tokio::main]
async fn main() -> Result<(), moev_gateway::GatewayError> {
    let mut config_path: Option<PathBuf> =
        std::env::var_os("MOEV_GATEWAY_CONFIG").map(PathBuf::from);
    let mut new_key = false;
    let mut init_cfg = false;
    let mut role_override: Option<moev_core::role::NodeRole> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--config" => {
                config_path = Some(PathBuf::from(args.next().unwrap_or_else(|| usage())));
            }
            "--role" => {
                let role_txt = args.next().unwrap_or_else(|| usage());
                role_override = Some(moev_core::role::NodeRole::parse(&role_txt).unwrap_or_else(
                    || {
                        eprintln!(
                            "rol inválido: {role_txt} (valores: inference | auditor | hybrid)"
                        );
                        std::process::exit(2);
                    },
                ));
            }
            "--new-key" => new_key = true,
            "--init" => init_cfg = true,
            "-h" | "--help" => usage(),
            other => {
                eprintln!("argumento desconocido: {other}");
                usage();
            }
        }
    }
    let path = config_path.unwrap_or_else(|| PathBuf::from("gateway.toml"));
    if init_cfg {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        let mut f = match opts.open(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                eprintln!("ERROR: {} ya existe; no se sobrescribe", path.display());
                std::process::exit(1);
            }
            Err(e) => return Err(moev_gateway::GatewayError::Io(e)),
        };
        f.write_all(STARTER_CONFIG_TOML.as_bytes())
            .and_then(|()| f.sync_all())
            .map_err(moev_gateway::GatewayError::Io)?;
        println!("config inicial escrita en {}", path.display());
        return Ok(());
    }
    let mut cfg = GatewayConfig::load(&path)?;
    if let Some(role) = role_override {
        cfg.node_role = role;
    }
    cfg.validate()?;
    let state = AppState::from_config(&cfg)?;

    if new_key {
        let key = state.auth.rotate()?;
        println!("MOEV_GATEWAY_KEY={key}");
        let _ = std::io::stdout().flush();
        eprintln!(
            "AVISO: key rotada (--new-key); las anteriores quedan invalidadas al instante. \
             Se muestra UNA vez."
        );
    } else if state.auth.ids().is_empty() {
        let key = state.auth.generate_and_store()?;
        println!("MOEV_GATEWAY_KEY={key}");
        let _ = std::io::stdout().flush();
        eprintln!(
            "AVISO: key inicial generada; se muestra UNA vez y no se persiste en claro. \
             Guárdala ahora (si se pierde, solo se puede rotar)."
        );
    } else {
        eprintln!(
            "moev-gateway: {} key(s) activa(s) en el almacén (no se muestra ninguna; \
             usa --new-key para rotar)",
            state.auth.ids().len()
        );
    }

    eprintln!(
        "moev-gateway {GATEWAY_VERSION}: config={} role={} backend={:?} chat_template={} chat_output={} \
         reasoning_effort={:?} enable_thinking={:?} models={:?} quota_mode={}",
        path.display(),
        cfg.node_role.as_str(),
        cfg.backend_url,
        cfg.chat_template.as_str(),
        cfg.chat_output.as_str(),
        cfg.reasoning_effort,
        cfg.enable_thinking,
        cfg.models,
        cfg.quota_mode.as_str()
    );
    moev_gateway::run_with_state(cfg, state).await
}
