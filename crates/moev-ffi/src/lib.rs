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

/// Wiring de **Ternary-Bonsai-2-9B** en el motor (ISS-6, iter-22 T2): la
/// misma ruta FFI verificada con Qwen, dominio canónico propio y guard de
/// RAM (B-4, SKIP limpio <6 GB). Compila con la feature `bonsai` (que
/// implica `llama`).
#[cfg(feature = "bonsai")]
pub mod bonsai;

pub use buffer::MoevBuffer;
pub use cabi::buffer_smoke;
