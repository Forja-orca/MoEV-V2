//! moev-desktop (F2, B9): UN solo binario, UN solo proceso.
//!
//! - El gateway (`build_router` + `axum::serve`) corre en un task del
//!   runtime tokio dedicado; la UI egui se queda el hilo principal.
//! - La API key se genera UNA vez en el arranque (`getrandom` vía
//!   `AuthService::generate_and_store`) y su digest va al keychain del SO
//!   (o a memoria volátil en desarrollo); la key en claro solo existe en
//!   el modal de una sola vez (B11).
//! - Cuota persistente por defecto: `session-log` sobre el ledger de
//!   sesión en `moev-desktop-data/moev-session.moevlog` (B8). Al cerrar la
//!   app, el hook `on_exit` descarga el ledger (`flush_ledger`) y el
//!   proceso muere con su gateway — sin daemon separado en F2 (eso es
//!   F5/F6).
//!
//! La UI exige display X11/Wayland EN RUNTIME (la compilación es headless);
//! la lógica de presentación (`ViewModels`, modal, banner) está testeada sin
//! display en `viewmodel.rs` y `key_modal.rs`.

use anyhow::Context as _;
use moev_gateway::bridge::QuotaReader;
use moev_gateway::config::{GatewayConfig, QuotaMode};
use moev_gateway::routes::{build_router, AppState};
use moev_gateway::{AuthService, GATEWAY_VERSION};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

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

fn main() -> anyhow::Result<()> {
    // Data-dir del esqueleto F2: relativo al cwd. El instalador (F5/F6)
    // lo ubicará en el data-dir de plataforma; se documenta como decisión
    // del esqueleto, no como layout final.
    let data_dir = PathBuf::from("moev-desktop-data");
    std::fs::create_dir_all(&data_dir).context("crear data-dir del escritorio")?;
    let cfg = GatewayConfig {
        key_service: "moev-desktop".into(),
        quota_mode: QuotaMode::SessionLog,
        quota_log_path: data_dir.join("moev-session.moevlog"),
        ..GatewayConfig::default()
    };
    cfg.validate().context("config del gateway inválida")?;

    let escuchando = Arc::new(AtomicBool::new(false));
    let bind_error: Arc<std::sync::Mutex<Option<String>>> = Arc::new(std::sync::Mutex::new(None));
    // Runtime tokio DEDICADO en segundo plano: eframe se queda el hilo
    // principal (su event loop no es tokio).
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("runtime tokio")?;
    let state = AppState::from_config(&cfg).context("estado del gateway")?;
    // Solo genera una key nueva si el keychain aún no tiene ninguna (`iter-54b`):
    // antes se añadía una key permanente en cada arranque.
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
    rt.spawn(async move {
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
            // Tema oscuro configurado UNA vez al iniciar (no en cada frame).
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
}

impl MoevApp {
    fn render_key_modal(&mut self, ctx: &egui::Context) {
        // Modal de key de una sola vez (B11): centrado con fondo atenuado
        // (iter-47: antes se superponía sobre la esquina del Dashboard).
        egui::Area::new(egui::Id::new("modal-backdrop"))
            .fixed_pos(egui::pos2(0.0, 0.0))
            .order(egui::Order::Middle)
            .interactable(true)
            .show(ctx, |ui| {
                let rect = ctx.screen_rect();
                ui.allocate_rect(rect, egui::Sense::click());
                ui.painter()
                    .rect_filled(rect, 0.0, egui::Color32::from_black_alpha(150));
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
                    .inner_margin(egui::Margin::same(10.0))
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
                            Some(std::time::Instant::now() + std::time::Duration::from_secs(2));
                    }
                    if self
                        .copied_until
                        .is_some_and(|t| std::time::Instant::now() < t)
                    {
                        ui.colored_label(egui::Color32::LIGHT_GREEN, "Copiado");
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
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // ViewModels puros, reconstruidos cada frame desde datos vivos
        // (constructores idempotentes — el estado NO vive en la UI).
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
        // No clonar la key cruda en el ViewModel cada frame (preserva Zeroize).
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

        egui::SidePanel::left("nav")
            .default_width(180.0)
            .resizable(false)
            .show(ctx, |ui| {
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
                        egui::SelectableLabel::new(selected, nombre),
                    );
                    if btn.clicked() {
                        self.pantalla = p;
                    }
                }
            });

        match self.pantalla {
            Pantalla::Dashboard => ui::dashboard::render(ctx, &dashboard_vm),
            Pantalla::Cuota => ui::quota::render(ctx, &quota_vm),
            Pantalla::Conexiones => {
                ui::connections::render(
                    ctx,
                    &conexiones_vm,
                    &mut self.modal,
                    &self.auth,
                    &mut self.rotation_error,
                    &mut self.confirm_rotate,
                );
            }
            Pantalla::Seguridad => ui::security::render(ctx, &seguridad_vm),
        }

        if self.modal.debe_mostrarse() {
            self.render_key_modal(ctx);
        }
    }

    /// Hook de cierre (B8): apagar el gateway ordenadamente y descargar el ledger.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Err(e) = self.quota.flush_ledger() {
            eprintln!("moev-desktop: flush del ledger al cerrar falló: {e}");
        }
    }
}
