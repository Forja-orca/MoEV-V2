//! FFI de `MoEV`: buffers y ABI C. ÚNICA zona de `unsafe` del workspace.

#![allow(unsafe_code)]

/// Buffers transferidos por FFI (checklist manual en el doc del módulo).
pub mod buffer;
/// ABI C exportada (smoke-test y copia con contrato).
pub mod cabi;

/// Bindings a llama.cpp **PINADO** (iter-19 T1): solo compila con la feature
/// `llama` y enlaza solo si el build del pin está en disco (ver build.rs).
#[cfg(feature = "llama")]
pub mod llama;

pub use buffer::MoevBuffer;
pub use cabi::buffer_smoke;
