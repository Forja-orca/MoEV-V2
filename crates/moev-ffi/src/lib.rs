//! FFI de `MoEV`: buffers y ABI C. ÚNICA zona de `unsafe` del workspace.

#![allow(unsafe_code)]

/// Buffers transferidos por FFI (checklist manual en el doc del módulo).
pub mod buffer;
/// ABI C exportada (smoke-test y copia con contrato).
pub mod cabi;

pub use buffer::MoevBuffer;
pub use cabi::buffer_smoke;
