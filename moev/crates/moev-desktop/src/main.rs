//! moev-desktop (F2/PR-L): UN solo binario, UN solo proceso (`egui 0.38`).
//!
//! - El gateway (`build_router` + `axum::serve`) corre en un task del
//!   runtime tokio dedicado; la UI egui se queda el hilo principal.
//! - Data-dir estándar del SO (`%LOCALAPPDATA%\MoEV` en Windows,
//!   `$XDG_DATA_HOME/moev` o `$HOME/.local/share/moev` en Unix) con carga
//!   opcional de `<data_dir>/gateway.toml` y override `MOEV_BACKEND_URL` para
//!   probar la beta sin fricción ni recompilar.
//! - La API key se genera UNA vez cuando el almacén está vacío (`getrandom`
//!   vía `AuthService::generate_and_store`) y su digest va al keychain del SO;
//!   la key en claro solo existe en el modal de una sola vez (B11).
//! - Al cerrar la app, `on_exit` señala apagado ordenado, espera brevemente
//!   a que drene el servidor HTTP (`gateway_join`) y descarga el ledger.

use anyhow::Context as _;
use moev_gateway::bridge::QuotaReader;
use moev_gateway::config::{GatewayConfig, QuotaMode};
use moev_gateway::routes::{build_router, AppState};
use moev_gateway::{AuthService, GATEWAY_VERSION};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

mod key_modal;
mod ui;
mod viewmodel;

use key_modal::KeyModal;
use viewmodel::{
    ConnectionsViewModel, DashboardViewModel, GatewayStateView, QuotaViewModel, SecurityViewModel,
};

/// Pantalla activa del menú lateral.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pantalla {
    Dashboard,
    Cuota,
    Conexiones,
    Seguridad,
}

/// Directorio de datos estándar de la plataforma con fallback relativo seguro.
fn default_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            if !local.is_empty() {
                return PathBuf::from(local).join("MoEV");
            }
        }
    }
    #[cfg(not(windows))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
            let p = PathBuf::from(xdg);
            if p.is_absolute() {
                return p.join("moev");
            }
        }
        if let Some(home) = std::env::var_os("HOME") {
            if !home.is_empty() {
                return PathBuf::from(home).join(".local/share/moev");
            }
        }
    }
    PathBuf::from("moev-desktop-data")
}

fn load_desktop_config(data_dir: &std::path::Path) -> anyhow::Result<GatewayConfig> {
    let cfg_path = data_dir.join("gateway.toml");
    let mut cfg = if cfg_path.is_file() {
        let mut loaded = GatewayConfig::load(&cfg_path)
            .with_context(|| format!("cargar config de escritorio {}", cfg_path.display()))?;
        // iter-72 (P1): resolver rutas relativas de `<data_dir>/gateway.toml` respecto a `data_dir`
        // (evita crear ledger/clave/`.hwm` en el CWD de un acceso directo).
        if loaded.quota_log_path.is_relative() {
            loaded.quota_log_path = data_dir.join(&loaded.quota_log_path);
        }
        if let Some(ref kp) = loaded.receipt_key_path {
            if kp.is_relative() {
                loaded.receipt_key_path = Some(data_dir.join(kp));
            }
        }
        loaded
    } else {
        GatewayConfig {
            key_service: "moev-desktop".into(),
            quota_mode: QuotaMode::SessionLog,
            quota_log_path: data_dir.join("moev-session.moevlog"),
            receipt_key_path: Some(data_dir.join("receipt.key")),
            ..GatewayConfig::default()
        }
    };
    if let Ok(url) = std::env::var("MOEV_BACKEND_URL") {
        let trimmed = url.trim();
        if !trimmed.is_empty() {
            cfg.backend_url = Some(trimmed.to_string());
        }
    }
    cfg.validate().context("config del gateway inválida")?;
    Ok(cfg)
}

fn main() -> anyhow::Result<()> {
    let data_dir = default_data_dir();
    std::fs::create_dir_all(&data_dir).context("crear data-dir del escritorio")?;
    let cfg = load_desktop_config(&data_dir)?;

    let escuchando = Arc::new(AtomicBool::new(false));
    let bind_error: Arc<std::sync::Mutex<Option<String>>> = Arc::new(std::sync::Mutex::new(None));
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("runtime tokio")?;
    let state = AppState::from_config(&cfg).map_err(|e| {
        anyhow::anyhow!(
            "no se pudo iniciar el estado del gateway ({e}); comprueba el keychain del SO o \
             genera un gateway.toml inicial con `moev-gateway --init`"
        )
    })?;
    let modal = if state.auth.ids().is_empty() {
        let key = state.auth.generate_and_store().context("generar API key")?;
        KeyModal::new(key)
    } else {
        KeyModal::empty_saved()
    };
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let auth = Arc::clone(&state.auth);
    let config = Arc::clone(&state.config);
    let quota = Arc::clone(&state.quota);
    let esc_task = Arc::clone(&escuchando);
    let err_task = Arc::clone(&bind_error);
    let cfg_task = cfg;
    let gateway_join = rt.spawn(async move {
        match gateway_task(cfg_task, state, esc_task, shutdown_rx).await {
            Ok(()) => eprintln!("moev-desktop: gateway terminado"),
            Err(e) => {
                let msg = format!("{e:#}");
                eprintln!("moev-desktop: gateway falló: {msg}");
                *err_task
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(msg);
            }
        }
    });

    let app = MoevApp {
        auth,
        config,
        quota,
        escuchando,
        bind_error,
        pantalla: Pantalla::Dashboard,
        modal,
        guardada_check: false,
        rotation_error: None,
        confirm_rotate: false,
        copied_until: None,
        shutdown_tx: Some(shutdown_tx),
        rt: Some(rt),
        gateway_join: Some(gateway_join),
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("MoEV")
            .with_inner_size([1024.0, 720.0]),
        ..eframe::NativeOptions::default()
    };
    eframe::run_native(
        "MoEV",
        options,
        Box::new(move |cc| {
            let mut visuals = egui::Visuals::dark();
            visuals.panel_fill = egui::Color32::from_rgb(20, 22, 26);
            visuals.window_fill = egui::Color32::from_rgb(26, 29, 35);
            visuals.selection.bg_fill = egui::Color32::from_rgb(33, 118, 174);
            cc.egui_ctx.set_visuals(visuals);
            Ok(Box::new(app) as Box<dyn eframe::App>)
        }),
    )
    .map_err(|e| anyhow::anyhow!("UI egui: {e}"))
}

/// Sirve el gateway embebido hasta recibir señal de cierre desde la UI.
async fn gateway_task(
    cfg: GatewayConfig,
    state: AppState,
    escuchando: Arc<AtomicBool>,
    shutdown_rx: tokio::sync::oneshot::Receiver<()>,
) -> anyhow::Result<()> {
    let addr = std::net::SocketAddr::new(cfg.bind, cfg.port);
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("bind del gateway en {addr}"))?;
    escuchando.store(true, Ordering::Relaxed);
    eprintln!("moev-desktop: gateway embebido en {addr} ({GATEWAY_VERSION})");
    axum::serve(listener, build_router(state))
        .with_graceful_shutdown(async move {
            let _ = shutdown_rx.await;
        })
        .await?;
    Ok(())
}

/// La app egui: renderiza `ViewModels`, nunca decide.
struct MoevApp {
    auth: Arc<AuthService>,
    config: Arc<GatewayConfig>,
    quota: Arc<dyn QuotaReader>,
    escuchando: Arc<AtomicBool>,
    bind_error: Arc<std::sync::Mutex<Option<String>>>,
    pantalla: Pantalla,
    modal: KeyModal,
    /// Checkbox "He guardado la key" del modal (obligatorio para cerrar).
    guardada_check: bool,
    /// Último error persistente de rotación (visible entre frames).
    rotation_error: Option<String>,
    /// Confirmación explícita en 2 pasos antes de rotar la key.
    confirm_rotate: bool,
    /// Feedback breve "Copiado" tras pulsar Copiar en el modal.
    copied_until: Option<std::time::Instant>,
    /// Canal de apagado ordenado del servidor HTTP embebido.
    shutdown_tx: Option<tokio::sync::oneshot::Sender<()>>,
    /// Runtime Tokio para esperar brevemente el drenado del gateway en `on_exit`.
    rt: Option<tokio::runtime::Runtime>,
    gateway_join: Option<tokio::task::JoinHandle<()>>,
}

impl MoevApp {
    fn render_key_modal(&mut self, ctx: &egui::Context) {
        egui::Area::new(egui::Id::unique("modal-backdrop"))
            .fixed_pos(egui::pos2(0.0, 0.0))
            .order(egui::Order::Middle)
            .interactable(true)
            .show(ctx, |ui| {
                let rect = ctx.content_rect();
                ui.allocate_rect(rect, egui::Sense::click());
                ui.painter().rect_filled(
                    rect,
                    egui::CornerRadius::ZERO,
                    egui::Color32::from_black_alpha(150),
                );
            });

        egui::Window::new("API key — guárdala AHORA, no se puede recuperar")
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .fixed_size([560.0, 0.0])
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.add_space(4.0);
                ui.label(
                    "Esta key NO se volverá a mostrar una vez guardada: el keychain \
                     solo conserva su digest SHA-256. Si la pierdes, hay que rotar.",
                );
                ui.add_space(8.0);
                egui::Frame::group(ui.style())
                    .inner_margin(egui::Margin::same(10))
                    .fill(egui::Color32::from_rgb(15, 17, 20))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.monospace(egui::RichText::new(self.modal.key()).size(14.5).strong());
                    });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Copiar").clicked() {
                        ctx.copy_text(self.modal.key().to_owned());
                        self.copied_until =
                            Some(std::time::Instant::now() + Duration::from_secs(2));
                        ctx.request_repaint_after(Duration::from_millis(200));
                    }
                    if let Some(until) = self.copied_until {
                        if std::time::Instant::now() < until {
                            ui.colored_label(egui::Color32::LIGHT_GREEN, "Copiado");
                            ctx.request_repaint_after(Duration::from_millis(200));
                        } else {
                            self.copied_until = None;
                        }
                    }
                    ui.add_space(12.0);
                    ui.checkbox(&mut self.guardada_check, "He guardado la key");
                });
                if self.modal.aperturas_sin_guardar() > 0 {
                    ui.add_space(4.0);
                    ui.colored_label(
                        egui::Color32::YELLOW,
                        format!(
                            "cierres sin guardar: {} de 3 (al tercero rota)",
                            self.modal.aperturas_sin_guardar()
                        ),
                    );
                }
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(self.guardada_check, |ui| {
                        if ui.button("Cerrar").clicked() {
                            self.modal.marcar_guardada();
                            self.guardada_check = false;
                        }
                    });
                    ui.add_space(8.0);
                    if ui.button("Cerrar sin guardar").clicked() {
                        match self.modal.cerrar(&self.auth) {
                            Ok(true) => {
                                self.guardada_check = false;
                                self.rotation_error = None;
                            }
                            Ok(false) => {}
                            Err(e) => {
                                self.rotation_error = Some(format!("rotación falló: {e}"));
                            }
                        }
                    }
                });
                if let Some(err) = &self.rotation_error {
                    ui.colored_label(egui::Color32::RED, err);
                }
            });
    }
}

impl eframe::App for MoevApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let bind_error = self
            .bind_error
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let estado = GatewayStateView {
            version: GATEWAY_VERSION.to_string(),
            modelos: self.config.models.clone(),
            bind: self.config.bind.to_string(),
            port: self.config.port,
            escuchando: self.escuchando.load(Ordering::Relaxed),
            backend_configurado: self.config.backend_url.is_some(),
            bind_error,
        };
        let dashboard_vm = DashboardViewModel::from_gateway_state(&estado);
        let quota_vm =
            QuotaViewModel::from_ledger(self.quota.snapshot(), self.quota.is_persistent());
        let key_visible = if self.modal.debe_mostrarse() {
            Some("(visible en el modal de una sola vez)".to_string())
        } else {
            None
        };
        let conexiones_vm = ConnectionsViewModel::from_config(
            &self.config.bind.to_string(),
            self.config.port,
            key_visible,
            self.modal.aperturas_sin_guardar(),
        );
        let seguridad_vm = SecurityViewModel::from_keychain_status(
            !self.config.volatile_keys,
            self.auth.ids().len(),
            GATEWAY_VERSION,
        );

        egui::Panel::left("nav")
            .default_size(180.0)
            .resizable(false)
            .show(ui, |ui| {
                ui.add_space(8.0);
                ui.heading(egui::RichText::new("MoEV").strong());
                ui.label(
                    egui::RichText::new("Inferencia MoE verificada")
                        .weak()
                        .small(),
                );
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(4.0);
                for (p, nombre) in [
                    (Pantalla::Dashboard, "Dashboard"),
                    (Pantalla::Cuota, "Cuota"),
                    (Pantalla::Conexiones, "Conexiones"),
                    (Pantalla::Seguridad, "Seguridad"),
                ] {
                    let selected = self.pantalla == p;
                    let btn = ui.add_sized(
                        [ui.available_width(), 28.0],
                        egui::Button::selectable(selected, nombre),
                    );
                    if btn.clicked() {
                        self.pantalla = p;
                    }
                }
            });

        match self.pantalla {
            Pantalla::Dashboard => ui::dashboard::render(ui, &dashboard_vm),
            Pantalla::Cuota => ui::quota::render(ui, &quota_vm),
            Pantalla::Conexiones => {
                ui::connections::render(
                    ui,
                    &conexiones_vm,
                    &mut self.modal,
                    &self.auth,
                    &mut self.rotation_error,
                    &mut self.confirm_rotate,
                );
            }
            Pantalla::Seguridad => ui::security::render(ui, &seguridad_vm),
        }

        if self.modal.debe_mostrarse() {
            self.render_key_modal(&ctx);
        }
    }

    /// Hook de cierre: apagar el gateway ordenadamente, esperar su drenado y
    /// descargar el ledger.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let (Some(rt), Some(handle)) = (self.rt.take(), self.gateway_join.take()) {
            rt.block_on(async move {
                let _ = tokio::time::timeout(Duration::from_secs(2), handle).await;
            });
            rt.shutdown_timeout(Duration::from_millis(500));
        }
        if let Err(e) = self.quota.flush_ledger() {
            eprintln!("moev-desktop: flush del ledger al cerrar falló: {e}");
        }
    }
}
