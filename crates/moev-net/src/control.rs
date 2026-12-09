//! Mensajes de control en protobuf (prost derive; sin protoc en el build).

/// Tipos de mensaje del plano de control.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, prost::Enumeration)]
#[repr(i32)]
pub enum MsgType {
    /// Propuesta de plan del planificador.
    PlanPropose = 1,
    /// Aceptación/rechazo del plan por una etapa.
    PlanAck = 2,
    /// Asignación de etapa a nodo.
    StageAssign = 3,
    /// Chunk de stream de activaciones (Int8 + cabecera de 32 B fuera de banda).
    StreamChunk = 4,
    /// Veredicto de auditoría.
    Verdict = 5,
    /// View-change de guardianes.
    ViewChange = 6,
}

/// Cabecera común de todo mensaje de control (8 B + verificación de versión).
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct ControlHeader {
    /// Versión del protocolo (`CONTROL_VERSION`).
    #[prost(uint32, tag = "1")]
    pub version: u32,
    /// Sesión a la que pertenece el mensaje.
    #[prost(uint64, tag = "2")]
    pub session_id: u64,
    /// Tipo de mensaje (discriminante `MsgType`).
    #[prost(enumeration = "MsgType", tag = "3")]
    pub msg_type: i32,
    /// Ronda dentro de la sesión.
    #[prost(uint32, tag = "4")]
    pub round: u32,
}

/// Propuesta de plan del planificador.
///
/// Contiene `K` etapas, slabs (rangos de capas) y tiers por etapa.
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct PlanProposal {
    /// Cabecera común.
    #[prost(message, required, tag = "1")]
    pub header: ControlHeader,
    /// Etapas en orden (índice = etapa).
    #[prost(message, repeated, tag = "2")]
    pub stages: Vec<StageAssignment>,
    /// Borradores por ronda (k de §3.3).
    #[prost(uint32, tag = "3")]
    pub k_drafts: u32,
}

/// Asignación de una etapa: nodo, slab y tier.
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct StageAssignment {
    /// Identificador del nodo (32 B).
    #[prost(bytes = "vec", tag = "1")]
    pub node_id: Vec<u8>,
    /// Primera capa del slab (inclusiva).
    #[prost(uint32, tag = "2")]
    pub from_layer: u32,
    /// Última capa del slab (exclusiva).
    #[prost(uint32, tag = "3")]
    pub to_layer: u32,
    /// Tier de privacidad de la etapa (0 = A, 1 = B, 2 = C).
    #[prost(uint32, tag = "4")]
    pub tier: u32,
}

/// Veredicto de auditoría.
///
/// Se emite sobre una etapa y ronda concretas tras el recomputo del auditor.
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct Verdict {
    /// Cabecera común.
    #[prost(message, required, tag = "1")]
    pub header: ControlHeader,
    /// Etapa auditada.
    #[prost(uint32, tag = "2")]
    pub stage: u32,
    /// Veredicto: 0 = válido, 1 = mismatch atribuible, 2 = no atribuible.
    #[prost(uint32, tag = "3")]
    pub outcome: u32,
    /// Raíz Merkle del re-computo del auditor (BLAKE3-256).
    #[prost(bytes = "vec", tag = "4")]
    pub computed_root: Vec<u8>,
}

/// Enumeración envolvente del plano de control (una variante por mensaje).
#[derive(Clone, PartialEq, Eq, prost::Oneof)]
pub enum ControlMsg {
    /// Propuesta de plan.
    #[prost(message, tag = "1")]
    Plan(PlanProposal),
    /// Veredicto de auditoría.
    #[prost(message, tag = "2")]
    Verdict(Verdict),
}
