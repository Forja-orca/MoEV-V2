//! Pantallas (tabs) de la app desktop.

use moev_gateway::{AppState as GatewayAppState, GATEWAY_VERSION, QuotaSnapshot};
use egui::{Color32, RichText, Ui};
use std::sync::{Arc, Mutex};

use crate::{Toast, ToastKind};

/// Dashboard: modelo activo, puerto, uptime, contadores 24h, estado nodo
pub fn dashboard_tab(
    ui: &mut Ui,
    state: &Arc<GatewayAppState>,
    pending_key: &mut Option<String>,
    toasts: &mut Vec<Toast>,
) {
    ui.heading("Dashboard");
    ui.separator();

    egui::Grid::new("dashboard_grid").num_columns(2).spacing([40.0, 12.0]).show(ui, |ui| {
        row(ui, "Versión gateway", GATEWAY_VERSION);
        row(ui, "Bind", format!("{} : {}", state.config.bind, state.config.port));
        row(ui, "Modelos", state.config.models.join(", "));
        row(ui, "Rate limit", format!("{} req/min por key", state.config.rate_limit_per_min));
        row(ui, "Keychain", &state.config.key_service);
        row(ui, "Keys volátiles", if state.config.volatile_keys { "SÍ (solo memoria)" } else { "NO (keychain OS)" });
        row(ui, "Backend", state.config.backend_url.as_deref().unwrap_or("Ninguno (503 fail-closed)"));
        row(ui, "Máx. tokens/petición", state.config.max_tokens_cap.to_string());
        ui.end_row();
    });

    ui.add_space(16.0);
    ui.separator();
    ui.heading("Estado del nodo");

    // Uptime y contadores (simulados por ahora; en F3 vendrán de audit log real)
    egui::Grid::new("node_state").num_columns(2).spacing([40.0, 12.0]).show(ui, |ui| {
        row(ui, "Uptime", "00:00:00"); // TODO: real uptime
        row(ui, "Peticiones 24h", "0");
        row(ui, "Errores 24h", "0");
        row(ui, "Cuota consumida 24h", "0 mCU");
        row(ui, "Keys activas", state.auth.ids().len().to_string());
        ui.end_row();
    });

    ui.add_space(16.0);
    if let Some(key) = pending_key.take() {
        ui.group(|ui| {
            ui.label(RichText::new("⚠️ NUEVA API KEY GENERADA — GUÁRDALA AHORA").color(Color32::YELLOW).strong());
            ui.add_space(4.0);
            ui.label(RichText::new(&key).monospace().background_color(Color32::from_rgb(0x2D, 0x37, 0x48)));
            ui.label("Esta key NO se volverá a mostrar. Si la pierdes, usa 'Rotar key' en Conexiones.");
            if ui.button("He guardado la key").clicked() {
                toasts.push(Toast { msg: "Key marcada como guardada".into(), kind: ToastKind::Info, created: std::time::Instant::now() });
            }
        });
    }
}

/// Cuota: aporte/consumo/saldo + BANNER OBLIGATORIO volátil
pub fn cuota_tab(
    ui: &mut Ui,
    quota_snapshot: &Arc<Mutex<QuotaSnapshot>>,
    _toasts: &mut Vec<Toast>,
) {
    ui.heading("Cuota de crédito");
    ui.separator();

    // BANNER OBLIGATORIO (revisión C2)
    ui.group(|ui| {
        ui.horizontal(|ui| {
            ui.colored_label(Color32::from_rgb(0xD2, 0x8A, 0x3F), "⚠");
            ui.label(RichText::new("Cuota en memoria (volátil). El histórico persistente viene en iter-37 con el ledger real.")
                .color(Color32::from_rgb(0xD2, 0x8A, 0x3F)).strong());
        });
    });

    ui.add_space(8.0);
    let snap = quota_snapshot.lock().unwrap();

    egui::Grid::new("cuota_grid").num_columns(2).spacing([40.0, 16.0]).show(ui, |ui| {
        row_big(ui, "Aporte (recibido)", format!("{} mCU", snap.aporte_milli));
        row_big(ui, "Consumo (gastado)", format!("{} mCU", snap.consumo_milli));
        row_big(ui, "Saldo disponible", format!("{} mCU", snap.saldo_milli));
        ui.end_row();
    });

    ui.add_space(16.0);
    ui.separator();

    // Barra de progreso visual
    let pct = if snap.aporte_milli > 0 {
        (snap.consumo_milli as f32 / snap.aporte_milli as f32).min(1.0)
    } else { 0.0 };
    ui.add(egui::ProgressBar::new(pct).desired_width(f32::INFINITY));
}

/// Conexiones: puerto, endpoints, key enmascarada, rotar, copiar snippet
pub fn conexiones_tab(
    ui: &mut Ui,
    state: &Arc<GatewayAppState>,
    pending_key: &mut Option<String>,
    toasts: &mut Vec<Toast>,
) {
    ui.heading("Conexiones");
    ui.separator();

    // Generar nueva key
    if ui.button("✨ Generar nueva API key").clicked() {
        match state.auth.generate_and_store() {
            Ok(key) => {
                // The key was generated and stored - now compute the KeyId from the digest
                let d = moev_gateway::digest(&key);
                let id = moev_gateway::key_id_of(&d);
                toasts.push(Toast { 
                    msg: format!("Key generada: {}", moev_gateway::mask(&id)), 
                    kind: ToastKind::Info, 
                    created: std::time::Instant::now() 
                });
                *pending_key = Some(key);
            }
            Err(e) => {
                toasts.push(Toast { 
                    msg: format!("Error generando key: {e}"), 
                    kind: ToastKind::Error, 
                    created: std::time::Instant::now() 
                });
            }
        }
    }

    ui.add_space(12.0);
    ui.separator();
    ui.heading("Keys activas");

    egui::Grid::new("keys_grid").num_columns(1).spacing([20.0, 8.0]).show(ui, |ui| {
        if state.auth.ids().is_empty() {
            ui.label("(ninguna)");
        } else {
            for id in state.auth.ids() {
                let masked = moev_gateway::mask(&id);
                ui.label(&masked);
                if ui.button("📋").clicked() {
                    ui.output_mut(|o| o.copied_text = masked.clone());
                }
                if ui.button("🔄").clicked() {
                    // Rotar key: generar nueva e invalidar todas las anteriores
                    match state.auth.rotate() {
                        Ok(new_key) => {
                            let d = moev_gateway::digest(&new_key);
                            let new_id = moev_gateway::key_id_of(&d);
                            toasts.push(Toast { 
                                msg: format!("Key rotada: {}", moev_gateway::mask(&new_id)), 
                                kind: ToastKind::Info, 
                                created: std::time::Instant::now() 
                            });
                            // No mostramos la nueva key para seguridad (solo se muestra una vez)
                        }
                        Err(e) => {
                            toasts.push(Toast { 
                                msg: format!("Error rotando key: {e}"), 
                                kind: ToastKind::Error, 
                                created: std::time::Instant::now() 
                            });
                        }
                    }
                }
                ui.end_row();
            }
        }
    });
}

/// Seguridad: keychain, última rotación, bind, clientes, log auditoría
pub fn seguridad_tab(
    ui: &mut Ui,
    state: &Arc<GatewayAppState>,
    audit_log: &Arc<std::sync::Mutex<Vec<String>>>,
    _toasts: &mut Vec<Toast>,
) {
    ui.heading("Seguridad del gateway");
    ui.separator();

    egui::Grid::new("security_grid").num_columns(2).spacing([40.0, 12.0]).show(ui, |ui| {
        row_str(ui, "Bind (IP)", &state.config.bind.to_string());
        row_str(ui, "Puerto", &state.config.port.to_string());
        row_bool(ui, "Keys volátiles", state.config.volatile_keys);
        row_str(ui, "Key service", &state.config.key_service);
        row_str(ui, "Modelos permitidos", &state.config.models.join(", "));
        row_str(ui, "Rate limit", &format!("{} req/min", state.config.rate_limit_per_min));
        ui.end_row();
    });

    ui.add_space(16.0);
    ui.separator();
    ui.heading("Log de auditoría (últimas 100 líneas)");

    let log = audit_log.lock().unwrap();
    if log.is_empty() {
        ui.label("(vacío — el gateway escribe a stdout)");
    } else {
        egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
            for line in log.iter().rev().take(100) {
                ui.label(RichText::new(line).monospace().size(11.0).color(Color32::GRAY));
            }
        });
    }

    ui.add_space(8.0);
    if ui.button("Limpiar log (solo UI)").clicked() {
        audit_log.lock().unwrap().clear();
    }
}

fn row(ui: &mut Ui, label: &str, value: impl std::fmt::Display) {
    ui.label(RichText::new(label).color(Color32::GRAY));
    ui.label(RichText::new(value.to_string()).monospace());
    ui.end_row();
}

fn row_str(ui: &mut Ui, label: &str, value: &str) {
    ui.label(RichText::new(label).color(Color32::GRAY));
    ui.label(RichText::new(value).monospace());
    ui.end_row();
}

fn row_bool(ui: &mut Ui, label: &str, value: bool) {
    ui.label(RichText::new(label).color(Color32::GRAY));
    ui.label(RichText::new(if value { "SÍ" } else { "NO" }).monospace().color(if value { Color32::GREEN } else { Color32::RED }));
    ui.end_row();
}

fn row_big(ui: &mut Ui, label: &str, value: impl std::fmt::Display) {
    let text = value.to_string();
    let color = if text.contains('-') { Color32::RED } else { Color32::GREEN };
    ui.label(RichText::new(label).size(16.0).strong());
    ui.label(RichText::new(text).size(18.0).monospace().strong().color(color));
    ui.end_row();
}