//! Pantalla Cuota: saldo del ledger de sesión + banner de volatilidad (B12).

use crate::viewmodel::QuotaViewModel;

/// Render de la pantalla. El banner (B12) se decide en
/// [`QuotaViewModel::banner`] — aquí solo se dibuja si existe.
pub fn render(ctx: &egui::Context, vm: &QuotaViewModel) {
    egui::CentralPanel::default().show(ctx, |ui| {
        ui.heading("Cuota");
        ui.separator();
        if let Some(banner) = vm.banner() {
            ui.colored_label(egui::Color32::YELLOW, banner);
            ui.separator();
        }
        egui::Grid::new("quota-grid").num_columns(2).show(ui, |ui| {
            ui.label("Aporte:");
            ui.monospace(format_milli(vm.aporte_milli));
            ui.end_row();
            ui.label("Consumo:");
            ui.monospace(format_milli(vm.consumo_milli));
            ui.end_row();
            ui.label("Saldo:");
            ui.monospace(vm.saldo_texto());
            ui.end_row();
            ui.label("Persistencia:");
            ui.label(if vm.persistente {
                "session-log: el saldo sobrevive reinicios (B8)"
            } else {
                "volatile: el saldo vive solo en memoria"
            });
            ui.end_row();
        });
        ui.separator();
        ui.label(
            egui::RichText::new(
                "La aritmética es la del motor (moev-core §8.1, entera en mCU). El saldo \
                 LOCAL no es cuota global: la liquidación entre nodos es el ledger de \
                 crédito de moev-consensus (F3+).",
            )
            .weak(),
        );
    });
}

/// Formateo compartido (mismo estilo que `QuotaViewModel::saldo_texto`).
/// Aporte y consumo son magnitudes no-negativas en mCU (§8.1).
fn format_milli(v: u64) -> String {
    let s = v.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    format!("{out} mCU")
}
