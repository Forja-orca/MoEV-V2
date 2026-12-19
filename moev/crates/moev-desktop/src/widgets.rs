//! Widgets reutilizables para la UI.

use egui::{Color32, RichText, Ui};

/// Fila clave-valor para grids
pub fn row(ui: &mut Ui, label: impl AsRef<str>, value: impl AsRef<str>) {
    ui.label(RichText::new(label.as_ref()).color(Color32::GRAY));
    ui.label(RichText::new(value.as_ref()).monospace());
    ui.end_row();
}

/// Fila clave-valor grande (para números importantes)
pub fn row_big(ui: &mut Ui, label: impl AsRef<str>, value: impl AsRef<str>) {
    let v = value.as_ref();
    ui.label(RichText::new(label.as_ref()).size(16.0).strong());
    let color = if v.contains('-') { Color32::RED } else { Color32::GREEN };
    ui.label(RichText::new(v).size(18.0).monospace().strong().color(color));
    ui.end_row();
}

/// Bloque de código monoespaciado con botón copiar
pub fn code_block(ui: &mut Ui, text: &str) {
    ui.horizontal(|ui| {
        let mut txt = text.to_string();
        let resp = ui.add(egui::TextEdit::multiline(&mut txt)
            .font(egui::TextStyle::Monospace)
            .desired_width(f32::INFINITY)
            .desired_rows(1)
            .interactive(false));
        if ui.button("Copiar").clicked() {
            ui.output_mut(|o| o.copied_text = text.to_string());
        }
        resp
    });
}

/// Panel con borde y fondo suave
pub fn panel_frame(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    egui::Frame::none()
        .fill(Color32::from_rgb(0x1A, 0x1E, 0x24))
        .stroke(egui::Stroke::new(1.0_f32, Color32::from_rgb(0x3A, 0x42, 0x50)))
        .rounding(egui::Rounding::same(6.0))
        .inner_margin(12.0)
        .show(ui, add_contents);
}