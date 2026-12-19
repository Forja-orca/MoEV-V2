//! moev-desktop — App de escritorio MoEV (F2).
//!
//! Arquitectura: un solo binario que EMBEBE el gateway (axum en thread tokio
//! separado) y la UI egui/eframe en el thread principal. La UI **no toca
//! moev-core**; solo usa la API del gateway (docs/DESKTOP_APP.md).
//!
//! 4 pantallas (pestañas):
//! 1. Dashboard  — modelo activo, puerto, uptime, contadores 24 h, estado nodo
//! 2. Cuota      — aporte/consumo/saldo mCU + BANNER OBLIGATORIO volátil
//! 3. Conexiones — puerto, endpoints, key enmascarada, rotar, copiar snippet
//! 4. Seguridad  — keychain, última rotación, bind, clientes, log auditoría

#![allow(dead_code)] // Campos y funciones reservados para F3 (receipts reales,
                     // binding de comité, streaming SSE visual). Se mantienen
                     // intencionados para no romper la API cuando se activen
                     // en la siguiente iteración.

use moev_gateway::{run as run_gateway, GatewayConfig, AppState as GatewayAppState};
use std::sync::Arc;
use std::sync::Mutex as StdMutex;
use anyhow::Result;
use tracing_subscriber::{EnvFilter, fmt};
use std::time::Instant;

mod screens;
mod state;
mod widgets;

use screens::*;
use state::{Toast, ToastKind};

fn main() -> Result<()> {
    // logging
    fmt()
        .with_env_filter(EnvFilter::from_default_env()
            .add_directive("moev_desktop=info".parse()?)
            .add_directive("moev_gateway=info".parse()?))
        .init();

    // Config por defecto (puede sobreescribirse con moev-desktop.toml)
    let config = GatewayConfig::default();

    // Estado compartido del gateway
    let state = Arc::new(GatewayAppState::from_config(&config)?);

    // Arrancar gateway en background (tokio runtime dedicado)
    let _gateway_state = state.clone();
    let gateway_config = config.clone();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        rt.block_on(async move {
            if let Err(e) = run_gateway(gateway_config).await {
                tracing::error!("gateway error: {e}");
            }
        });
    });

    // Esperar un momento a que el gateway levante el puerto
    std::thread::sleep(std::time::Duration::from_millis(500));

    // App eframe/egui
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1100.0, 780.0])
            .with_min_inner_size([900.0, 600.0])
            .with_title("MoEV Desktop — iter-36 F2"),
        centered: true,
        persist_window: true,
        ..Default::default()
    };

    eframe::run_native(
        "MoEV Desktop",
        options,
        Box::new(|cc| {
            // Tema oscuro, sin animaciones, español
            configure_egui(cc);
            Ok(Box::new(MoevApp::new(state)))
        }),
    ).map_err(|e| anyhow::anyhow!("eframe error: {e}"))
}

fn configure_egui(cc: &eframe::CreationContext<'_>) {
    // Tema oscuro
    cc.egui_ctx.set_theme(egui::Theme::Dark);

    let mut style = (*cc.egui_ctx.style()).clone();
    // Sin animaciones
    style.animation_time = 0.0;
    // Tipografía mono para código/snippets
    style.text_styles.get_mut(&egui::TextStyle::Monospace).unwrap().size = 13.0;
    cc.egui_ctx.set_style(style);

    // Cargar fuentes si hay personalizadas
    let mut fonts = egui::FontDefinitions::default();
    // Usar fuente del sistema (Segoe UI / Noto Sans)
    fonts.families.insert(
        egui::FontFamily::Proportional,
        vec!["Segoe UI".to_owned(), "Noto Sans".to_owned()],
    );
    fonts.families.insert(
        egui::FontFamily::Monospace,
        vec!["Cascadia Mono".to_owned(), "JetBrains Mono".to_owned(), "Consolas".to_owned()],
    );
    cc.egui_ctx.set_fonts(fonts);
}

/// Estado de la app desktop (UI)
struct MoevApp {
    state: Arc<GatewayAppState>,
    // UI state
    active_tab: Tab,
    // Cuota: para refrescar periódicamente
    quota_snapshot: Arc<StdMutex<moev_gateway::QuotaSnapshot>>,
    // Log auditoría (últimas 100 líneas)
    audit_log: Arc<StdMutex<Vec<String>>>,
    // Key actual mostrada (si hay generación pendiente)
    pending_key: Option<String>,
    // Notificaciones toast
    toasts: Vec<Toast>,
    // Timer para refresco de cuota
    last_quota_refresh: Instant,
    // Saldo actual (cache)
    saldo_milli: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Dashboard,
    Cuota,
    Conexiones,
    Seguridad,
}

impl Default for Tab {
    fn default() -> Self { Tab::Dashboard }
}

impl MoevApp {
    fn new(state: Arc<GatewayAppState>) -> Self {
        let quota = state.quota.snapshot();
        let saldo_milli = quota.saldo_milli;
        Self {
            state,
            active_tab: Tab::default(),
            quota_snapshot: Arc::new(StdMutex::new(quota)),
            audit_log: Arc::new(StdMutex::new(Vec::new())),
            pending_key: None,
            toasts: Vec::new(),
            last_quota_refresh: Instant::now(),
            saldo_milli,
        }
    }

    fn show_toast(&mut self, msg: impl Into<String>, kind: ToastKind) {
        self.toasts.push(Toast { msg: msg.into(), kind, created: Instant::now() });
    }

    fn refresh_quota(&mut self) {
        let snap = self.state.quota.snapshot();
        *self.quota_snapshot.lock().unwrap() = snap;
        self.saldo_milli = snap.saldo_milli;
        self.last_quota_refresh = Instant::now();
    }
}

impl eframe::App for MoevApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Refrescar cuota cada 2s
        if self.last_quota_refresh.elapsed().as_secs() >= 2 {
            self.refresh_quota();
        }

        // Top bar con tabs
        egui::TopBottomPanel::top("top_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("MoEV Desktop").size(20.0).strong().color(egui::Color32::from_rgb(0xD2, 0x8A, 0x3F)));
                ui.separator();
                for tab in [Tab::Dashboard, Tab::Cuota, Tab::Conexiones, Tab::Seguridad] {
                    let selected = self.active_tab == tab;
                    let label = match tab {
                        Tab::Dashboard => "📊 Dashboard",
                        Tab::Cuota => "💰 Cuota",
                        Tab::Conexiones => "🔗 Conexiones",
                        Tab::Seguridad => "🔒 Seguridad",
                    };
                    if ui.selectable_label(selected, label).clicked() {
                        self.active_tab = tab;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let snap = self.quota_snapshot.lock().unwrap();
                    ui.label(egui::RichText::new(format!("Saldo: {} mCU", snap.saldo_milli))
                        .monospace().color(if snap.saldo_milli >= 0 { egui::Color32::GREEN } else { egui::Color32::RED }));
                });
            });
        });

        // Toast notifications
        if !self.toasts.is_empty() {
            egui::TopBottomPanel::bottom("toasts").show(ctx, |ui| {
                let mut to_keep = Vec::new();
                for toast in self.toasts.drain(..) {
                    let age = toast.created.elapsed().as_secs_f32();
                    if age < 5.0 {
                        let color = match toast.kind {
                            ToastKind::Info => egui::Color32::from_rgb(0x3A, 0x7C, 0xBD),
                            ToastKind::Warning => egui::Color32::from_rgb(0xD2, 0x8A, 0x3F),
                            ToastKind::Error => egui::Color32::from_rgb(0xBD, 0x3A, 0x3A),
                        };
                        ui.horizontal(|ui| {
                            ui.colored_label(color, &toast.msg);
                        });
                        to_keep.push(toast);
                    }
                }
                self.toasts = to_keep;
            });
        }

        // Contenido de la pestaña activa
        egui::CentralPanel::default().show(ctx, |ui| {
            match self.active_tab {
                Tab::Dashboard => dashboard_tab(ui, &self.state, &mut self.pending_key, &mut self.toasts),
                Tab::Cuota => cuota_tab(ui, &self.quota_snapshot, &mut self.toasts),
                Tab::Conexiones => conexiones_tab(ui, &self.state, &mut self.pending_key, &mut self.toasts),
                Tab::Seguridad => seguridad_tab(ui, &self.state, &self.audit_log, &mut self.toasts),
            }
        });

        // Repaint cada 2s para cuota
        ctx.request_repaint_after(std::time::Duration::from_secs(2));
    }
}