//! Binario `moev-gateway` (iter-43): servicio HTTP standalone compatible con
//! `OpenAI` delante de `llama-server`.
//!
//! Uso:
//! ```text
//! moev-gateway --config gateway.toml [--new-key]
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
    eprintln!("uso: moev-gateway [--config <gateway.toml>] [--new-key]");
    std::process::exit(2);
}

#[tokio::main]
async fn main() -> Result<(), moev_gateway::GatewayError> {
    let mut config_path: Option<PathBuf> =
        std::env::var_os("MOEV_GATEWAY_CONFIG").map(PathBuf::from);
    let mut new_key = false;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--config" => {
                config_path = Some(PathBuf::from(args.next().unwrap_or_else(|| usage())));
            }
            "--new-key" => new_key = true,
            "-h" | "--help" => usage(),
            other => {
                eprintln!("argumento desconocido: {other}");
                usage();
            }
        }
    }
    let path = config_path.unwrap_or_else(|| PathBuf::from("gateway.toml"));
    let cfg = GatewayConfig::load(&path)?;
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
        "moev-gateway {GATEWAY_VERSION}: config={} backend={:?} chat_template={} chat_output={} \
         reasoning_effort={:?} enable_thinking={:?} models={:?} quota_mode={}",
        path.display(),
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
