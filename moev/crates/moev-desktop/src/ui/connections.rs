//! Pantalla Conexiones: endpoint para clientes `OpenAI` + gestión del modal
//! de key (B11).

use crate::key_modal::KeyModal;
use crate::viewmodel::ConnectionsViewModel;
use moev_gateway::AuthService;

/// Render de la pantalla. El botón "Rotar key" pide confirmación explícita
/// antes de invalidar la anterior (`AuthService::rotate`).
pub fn render(
    ctx: &egui::Context,
    vm: &ConnectionsViewModel,
    modal: &mut KeyModal,
    auth: &AuthService,
    rotation_error: &mut Option<String>,
    confirm_rotate: &mut bool,
) {
    egui::CentralPanel::default().show(ctx, |ui| {
        ui.heading("Conexiones");
        ui.separator();
        egui::Grid::new("conexiones-grid")
            .num_columns(2)
            .show(ui, |ui| {
                ui.label("Endpoint OpenAI:");
                ui.monospace(vm.endpoint_texto());
                ui.end_row();
                ui.label("Bind:");
                ui.monospace(format!("{}:{}", vm.bind, vm.port));
                ui.end_row();
                ui.label("Key:");
                if let Some(k) = &vm.key_visible {
                    ui.monospace(k);
                } else {
                    ui.label("(guardada en el keychain: solo su digest)");
                }
                ui.end_row();
                ui.label("Cierres del modal sin guardar:");
                ui.label(vm.aperturas_sin_guardar.to_string());
                ui.end_row();
            });
        ui.separator();
        ui.label(
            egui::RichText::new(
                "La rotación invalida la key anterior INMEDIATAMENTE (los clientes con la \
                 vieja reciben 401 hasta que actualicen).",
            )
            .weak(),
        );
        if *confirm_rotate {
            ui.horizontal(|ui| {
                if ui.button("Confirmar rotación").clicked() {
                    *confirm_rotate = false;
                    match auth.rotate() {
                        Ok(nueva) => {
                            // La nueva key vuelve al modal de una sola vez (B11).
                            *modal = KeyModal::new(nueva);
                            *rotation_error = None;
                        }
                        Err(e) => {
                            *rotation_error = Some(format!("rotación falló: {e}"));
                        }
                    }
                }
                if ui.button("Cancelar").clicked() {
                    *confirm_rotate = false;
                }
            });
        } else if ui.button("Rotar key").clicked() {
            *confirm_rotate = true;
        }
        if let Some(err) = rotation_error.as_deref() {
            ui.colored_label(egui::Color32::RED, err);
        }
    });
}
