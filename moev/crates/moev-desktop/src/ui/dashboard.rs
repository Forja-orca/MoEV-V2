//! Pantalla Dashboard: identidad y estado del nodo.

use crate::viewmodel::DashboardViewModel;

/// Render de la pantalla (tema oscuro lo aplica `main.rs`, no aquí).
pub fn render(ctx: &egui::Context, vm: &DashboardViewModel) {
    egui::CentralPanel::default().show(ctx, |ui| {
        ui.heading("Dashboard");
        ui.separator();
        egui::Grid::new("dashboard-grid")
            .num_columns(2)
            .show(ui, |ui| {
                ui.label("Versión:");
                ui.monospace(&vm.version);
                ui.end_row();
                ui.label("Estado:");
                ui.label(vm.estado_texto());
                ui.end_row();
                ui.label("Bind:");
                ui.monospace(format!("{}:{}", vm.bind, vm.port));
                ui.end_row();
                ui.label("Modelos:");
                ui.label(vm.modelos.join(", "));
                ui.end_row();
            });
        ui.separator();
        ui.label(
            egui::RichText::new(
                "Un solo proceso: la UI y el gateway comparten binario. Al cerrar la app, \
                 el gateway muere con ella (F2; daemon separado es F5/F6).",
            )
            .weak(),
        );
    });
}
