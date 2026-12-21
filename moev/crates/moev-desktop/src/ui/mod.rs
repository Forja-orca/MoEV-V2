//! Render egui (B10): una función por pantalla. Las funciones SOLO
//! dibujan sobre `ViewModels` ya construidos — ninguna decisión de negocio
//! vive aquí (todo es testable en `viewmodel.rs` y `key_modal.rs` sin
//! display).

pub mod connections;
pub mod dashboard;
pub mod quota;
pub mod security;
