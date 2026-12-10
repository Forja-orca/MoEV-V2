//! Núcleo portable de `MoEV` (Fase 1): Merkle, receipts Int8, comité local,
//! motor especulativo y ledger de sesión.
//!
//! Reglas de la fase: `forbid(unsafe_code)` (todo `unsafe` vive en
//! `moev-ffi`), escala de cuantización fija declarada en el modelo (S-34),
//! sin `mul_add` fuera de las funciones compartidas entre rutas (R-15) e
//! igualdad bit a bit con la referencia densa como contrato central.

#![forbid(unsafe_code)]

/// Comité local de verificación.
pub mod anchor;
pub mod committee;
/// Crédito de inferencia (CU) y asignación por perfil (Entregable 5, §8).
pub mod credit;
/// Errores del núcleo.
pub mod error;
/// Cuantización Int8 con escala declarada.
pub mod int8;
/// Árbol y pruebas de Merkle.
pub mod merkle;
/// Modelo TinyMoE del fixture.
pub mod model;
/// Receipts firmados y cadenas de verificación.
pub mod receipt;
/// Reloj simulado (§8.1).
pub mod platform {
    /// Simulación de tiempo determinista.
    pub mod sim;
}
/// Ledger de sesión `.moevlog`.
pub mod storage;
/// Sesión especulativa y referencia densa.
pub mod verify;

pub use error::CoreError;
