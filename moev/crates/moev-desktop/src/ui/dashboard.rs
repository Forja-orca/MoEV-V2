//! Pantalla Dashboard: identidad y estado del nodo.

use crate::viewmodel::DashboardViewModel;

/// Render de la pantalla (tema oscuro lo aplica `main.rs`, no aquí).
pub fn render(ctx: &egui::Context, vm: &DashboardViewModel) {
    egui::CentralPanel::default().show(ctx, |ui| {
        ui.add_space(8.0);
        ui.heading("Dashboard");
        ui.add_space(4.0);
        ui.separator();
        ui.add_space(8.0);
        egui::Grid::new("dashboard-grid")
            .num_columns(2)
            .spacing([20.0, 10.0])
            .show(ui, |ui| {
                ui.label(egui::RichText::new("Versión:").strong());
                ui.monospace(&vm.version);
                ui.end_row();
                ui.label(egui::RichText::new("Estado:").strong());
                ui.label(vm.estado_texto());
                ui.end_row();
                ui.label(egui::RichText::new("Bind:").strong());
                ui.monospace(format!("{}:{}", vm.bind, vm.port));
                ui.end_row();
                ui.label(egui::RichText::new("Modelos:").strong());
                ui.label(vm.modelos.join(", "));
                ui.end_row();
            });
        if let Some(err) = vm.bind_error.as_deref() {
            ui.add_space(6.0);
            ui.colored_label(egui::Color32::RED, format!("Error de bind: {err}"));
        }
        ui.add_space(12.0);
        ui.separator();
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(
                "Un solo proceso: la UI y el gateway comparten binario. Al cerrar la app, \
                 el gateway muere con ella (F2; daemon separado es F5/F6).",
            )
            .weak(),
        );
    });
}
