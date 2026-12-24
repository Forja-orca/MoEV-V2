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
/// Auditoría adaptativa por muestreo, disjunción y slashing (`S-15`, `S-18`, `S-28`, `S-29`, `S-31`).
pub mod audit;
/// Clúster como unidad económica (`ADR-023`, `iter-56c`: `ClusterReceipt`, Merkle, `kind=3`).
pub mod cluster;
pub mod committee;
pub mod correctness;
/// Crédito de inferencia (CU) y asignación por perfil (Entregable 5, §8).
pub mod credit;
/// Beacon público `drand quicknet` (BLS12-381 RFC 9380 + codec `DRND1`, `PR-K`).
pub mod drand;
/// Errores del núcleo.
pub mod error;
/// Cuantización Int8 con escala declarada.
pub mod int8;
/// Árbol y pruebas de Merkle.
pub mod merkle;
/// MockQwen4MoE (iter-20 T3): dimensiones de Qwen4-35B-A3B.
///
/// Mide el coste de RED del enrutamiento MoE; sin pesos: tensores vacíos.
pub mod mock_qwen4;
/// Modelo TinyMoE del fixture.
pub mod model;
/// Plan de colocación intra-nodo por medio (`PLAN1`, `iter-80`).
pub mod placement;
/// Planificador determinista on-path (`S-1..S-6`, `RD4`, `Tabla 2/11/12/14`).
pub mod planner;
/// Niveles de privacidad y modelo de amenaza honesto (`ADR-025`, `S-26`).
pub mod privacy;
/// Receipts firmados y cadenas de verificación.
pub mod receipt;
/// Réplica ADAPTIVA de expertos calientes (ISS-7, iter-22 T1).
///
/// Ventana deslizante + umbral 20% + enrutamiento por cola menor: el
/// código del motor, con reglas documentadas en el propio módulo.
pub mod replica;
/// Rol operativo del nodo: inferencia, auditor o híbrido (`ADR-027`, `iter-76`).
pub mod role;
/// Rotación fractal de carga (ADR-019, iter-30).
///
/// Justicia DRR por aporte, asignación 2-elecciones, dedup `(epoch, seq)`
/// del handoff MBB y erasure RS(n,k) Cauchy sobre GF(256). Criterios de
/// cierre ISS-8 en `tests/rotation_cierre_iss8.rs`.
pub mod rotation;
/// Huellas compactas top-k de activaciones (`TOPLOC`, `arXiv:2501.16007`, `iter-63`).
pub mod toploc;
/// Reloj simulado (§8.1): tiempo LÓGICO determinista.
///
/// ADR-014: el `ts` firmado de los receipts es lógico, nunca de pared.
pub mod platform {
    pub mod sim;
}
/// Ledger de sesión `.moevlog`.
pub mod storage;
/// Log de transparencia append-only RFC 6962 (`H-04`, `iter-55b`).
pub mod transparency;
/// Sesión especulativa y referencia densa.
pub mod verify;

pub use error::CoreError;
