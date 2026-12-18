//! Transporte de `MoEV` (Fase 2, arranque).
//!
//! Mensajes de control con protobuf (prost), perfiles de nodo para la DHT y
//! configuración QUIC.
//!
//! Este primer corte define el PROTOCOLO: tipos serializables con `prost`
//! (roundtrip probado con propiedades y fuzzeable), el perfil que cada nodo
//! publica en la DHT (§6.2 de la v1.1) y los parámetros QUIC de §5.1 (streams
//! por etapa, timeouts, keep-alive, migración de conexión permitida). El
//! endpoint real con `quinn` está detrás de la feature `quic` (CI de F2); la
//! lógica de deadlines/reconexión vive en el siguiente corte sobre ese endpoint.

// El lint no señala fichero cuando el doc afectado es generado o del manifest;
// los párrafos de este crate están ya divididos, así que el allow es cosmético.
#![allow(clippy::too_long_first_doc_paragraph)]
#![forbid(unsafe_code)]

/// Mensajes del plano de control (§5.2 de la v1.1).
///
/// Plan, asignación de etapas, chunks de stream y veredictos.
pub mod control;

/// Perfil de nodo publicado en la DHT (§6.2 de la v1.1).
pub mod profile;

/// Configuración QUIC (§5.1 de la v1.1).
///
/// Streams por etapa, timeouts y keep-alive. Con la feature `quic`, helper
/// para construir el endpoint `quinn`.
pub mod quic_config;

/// Framing por longitud del plano de datos (iter-19 T3).
pub mod frame;

/// Mensajes del plano de DATOS del pipeline multi-proceso (iter-19 T3).
pub mod pipeline;

pub use control::{ControlHeader, ControlMsg, MsgType, PlanProposal, StageAssignment, Verdict};
pub use profile::{HardwareClass, NodeProfile, PrivacyTier};

/// Versión del protocolo de control aceptada por este binario.
pub const CONTROL_VERSION: u32 = 1;
