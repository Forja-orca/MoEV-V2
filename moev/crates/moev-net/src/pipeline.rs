//! Mensajes del plano de DATOS del pipeline multi-proceso (iter-19 T3).
//!
//! T3 levanta cliente, prefill, comité y relay como PROCESOS SEPARADOS que
//! se hablan por TCP con framing por longitud + protobuf (`prost`, sin
//! protoc en el build — mismo criterio de `control.rs`). El plano de CONTROL
//! (§5.2) vive en `control.rs`; esto es el plano de datos del diagrama.

/// Descubrimiento: el primer mensaje de cada proceso al relay (identidad).
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct PipeDiscovery {
    /// Código de rol: 1=client, 2=prefill, 3=committee.
    #[prost(uint64, tag = "1")]
    pub node_id: u64,
    /// Versión del protocolo de datos aceptada.
    #[prost(uint32, tag = "2")]
    pub proto: u32,
}

/// Chunk de prefill (payload canónico: tokens LE).
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct PipeChunk {
    #[prost(uint32, tag = "1")]
    pub seq: u32,
    #[prost(uint32, tag = "2")]
    pub total: u32,
    #[prost(bytes = "vec", tag = "3")]
    pub data: Vec<u8>,
}

/// Attestation del relay sobre un chunk (extremo a extremo, como en P1).
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct PipeAttestation {
    #[prost(uint64, tag = "1")]
    pub relay_id: u64,
    #[prost(uint32, tag = "2")]
    pub seq: u32,
    #[prost(bytes = "vec", tag = "3")]
    pub chunk_hash: Vec<u8>,
    /// Firma Ed25519 opcional extremo a extremo sobre `MOEV-RELAY-CHUNK-1`
    /// (`PR-J`, `iter-67`; vacía solo en el modo legado T3).
    #[prost(bytes = "vec", tag = "4")]
    pub sender_sig: Vec<u8>,
}

/// Ack de procesamiento (prefill → client vía relay).
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct PipeAck {
    #[prost(uint32, tag = "1")]
    pub seq: u32,
}

/// Receipt firmado (prefill → committee vía relay): bytes canónicos.
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct PipeReceipt {
    #[prost(uint32, tag = "1")]
    pub seq: u32,
    #[prost(bytes = "vec", tag = "2")]
    pub bytes: Vec<u8>,
}

/// Veredicto del comité (committee → client vía relay).
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct PipeVerdict {
    #[prost(uint32, tag = "1")]
    pub seq: u32,
    #[prost(bool, tag = "2")]
    pub ok: bool,
    #[prost(string, tag = "3")]
    pub detail: String,
}

/// Sobre único de todos los mensajes del plano de datos (oneof prost).
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct PipeMsg {
    #[prost(oneof = "pipe_msg::Msg", tags = "1, 2, 3, 4, 5, 6")]
    pub msg: Option<pipe_msg::Msg>,
}

/// Variantes del sobre.
pub mod pipe_msg {
    /// Discriminante del sobre de datos.
    #[derive(Clone, PartialEq, Eq, prost::Oneof)]
    pub enum Msg {
        /// Descubrimiento inicial (rol del proceso).
        #[prost(message, tag = "1")]
        Discovery(super::PipeDiscovery),
        /// Chunk de prefill del cliente.
        #[prost(message, tag = "2")]
        Chunk(super::PipeChunk),
        /// Attestation del relay sobre un chunk.
        #[prost(message, tag = "3")]
        Attestation(super::PipeAttestation),
        /// Ack del prefill.
        #[prost(message, tag = "4")]
        Ack(super::PipeAck),
        /// Receipt firmado del prefill.
        #[prost(message, tag = "5")]
        Receipt(super::PipeReceipt),
        /// Veredicto del comité.
        #[prost(message, tag = "6")]
        Verdict(super::PipeVerdict),
    }
}

/// Versión del protocolo de datos de T3.
pub const PIPE_PROTO: u32 = 1;

/// Códigos de rol en `PipeDiscovery.node_id`.
pub const ROLE_CLIENT: u64 = 1;
/// Rol prefill.
pub const ROLE_PREFILL: u64 = 2;
/// Rol committee.
pub const ROLE_COMMITTEE: u64 = 3;

impl PipeMsg {
    /// Constructor de conveniencia desde una variante.
    #[must_use]
    pub const fn of(msg: pipe_msg::Msg) -> Self {
        Self { msg: Some(msg) }
    }
}
