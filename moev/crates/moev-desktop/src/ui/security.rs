//! Pantalla Seguridad: estado del almacén de keys.

use crate::viewmodel::SecurityViewModel;

/// Render de la pantalla (transparencia: sin secretos, solo estado).
pub fn render(ctx: &egui::Context, vm: &SecurityViewModel) {
    egui::CentralPanel::default().show(ctx, |ui| {
        ui.heading("Seguridad");
        ui.separator();
        egui::Grid::new("seguridad-grid")
            .num_columns(2)
            .show(ui, |ui| {
                ui.label("Almacén:");
                ui.label(vm.almacen_texto());
                ui.end_row();
                ui.label("Keys registradas:");
                ui.label(vm.keys_registradas.to_string());
                ui.end_row();
                ui.label("Versión del contrato:");
                ui.monospace(&vm.version);
                ui.end_row();
            });
        ui.separator();
        ui.label(
            egui::RichText::new(
                "La key se genera en memoria, se muestra UNA vez y JAMÁS se persiste en \
                 claro (ni en config ni en el keychain). Los errores HTTP nunca incluyen \
                 la key presentada. Bind loopback salvo allow_remote_bind explícito.",
            )
            .weak(),
        );
        ui.add_space(6.0);
        ui.colored_label(
            egui::Color32::LIGHT_YELLOW,
            "Privacidad por defecto: Tier B (sin TEE de hardware; los nodos podrían inferir \
             contenido de activaciones). Tier A falla cerrado sin quote TEE real (ADR-025).",
        );
    });
}
