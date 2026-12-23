//! Serialización de red de los tipos de HotStuff (iter-19 T2).
//!
//! Solo conversiones canónicas ↔ JSON: la máquina de estados sigue SIN I/O
//! (contrato del crate); esto es la capa de transporte que T2 conecta a
//! sockets TCP reales en el test `hotstuff_ledger_red`. Los `[u8; 32/64]`
//! viajan como `Vec<u8>` (serde no serializa arrays > 32).

use crate::{Block, ConsensusError, ViewChange, Vote, HASH_LEN, QC};
use serde::{Deserialize, Serialize};

/// Bloque en el cable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireBlock {
    pub height: u64,
    pub parent: Vec<u8>,
    pub payload_hash: Vec<u8>,
    pub proposer: u64,
}

impl From<&Block> for WireBlock {
    fn from(b: &Block) -> Self {
        Self {
            height: b.height,
            parent: b.parent.to_vec(),
            payload_hash: b.payload_hash.to_vec(),
            proposer: b.proposer.0,
        }
    }
}

impl TryFrom<WireBlock> for Block {
    type Error = ConsensusError;

    fn try_from(w: WireBlock) -> Result<Self, Self::Error> {
        Ok(Self {
            height: w.height,
            parent: fixed(&w.parent)?,
            payload_hash: fixed(&w.payload_hash)?,
            proposer: crate::NodeId(w.proposer),
        })
    }
}

/// Voto en el cable (`MOEV-VOTE-2`: liga `view` desde `iter-73`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireVote {
    pub block: Vec<u8>,
    pub height: u64,
    pub view: u64,
    pub voter: u64,
    pub sig: Vec<u8>,
}

impl From<&Vote> for WireVote {
    fn from(v: &Vote) -> Self {
        Self {
            block: v.block.to_vec(),
            height: v.height,
            view: v.view,
            voter: v.voter.0,
            sig: v.sig.to_vec(),
        }
    }
}

impl TryFrom<WireVote> for Vote {
    type Error = ConsensusError;

    fn try_from(w: WireVote) -> Result<Self, Self::Error> {
        Ok(Self {
            block: fixed(&w.block)?,
            height: w.height,
            view: w.view,
            voter: crate::NodeId(w.voter),
            sig: sig64(&w.sig)?,
        })
    }
}

/// QC en el cable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireQC {
    pub block: Vec<u8>,
    pub height: u64,
    pub votes: Vec<WireVote>,
}

impl From<&QC> for WireQC {
    fn from(q: &QC) -> Self {
        Self {
            block: q.block.to_vec(),
            height: q.height,
            votes: q.votes.iter().map(WireVote::from).collect(),
        }
    }
}

/// Cota de votos aceptados en un `WireQC` recibido por red (`ADR-022`, anti-OOM).
pub const MAX_QC_VOTES: usize = 1024;

impl TryFrom<WireQC> for QC {
    type Error = ConsensusError;

    fn try_from(w: WireQC) -> Result<Self, Self::Error> {
        if w.votes.len() > MAX_QC_VOTES {
            return Err(ConsensusError::NoQuorum);
        }
        Ok(Self {
            block: fixed(&w.block)?,
            height: w.height,
            votes: w
                .votes
                .into_iter()
                .map(Vote::try_from)
                .collect::<Result<Vec<_>, _>>()?,
        })
    }
}

/// View-change en el cable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireViewChange {
    pub new_view: u64,
    pub next_leader: u64,
    pub voter: u64,
    pub high_qc: Option<WireQC>,
    pub sig: Vec<u8>,
}

impl From<&ViewChange> for WireViewChange {
    fn from(vc: &ViewChange) -> Self {
        Self {
            new_view: vc.new_view,
            next_leader: vc.next_leader.0,
            voter: vc.voter.0,
            high_qc: vc.high_qc.as_ref().map(WireQC::from),
            sig: vc.sig.to_vec(),
        }
    }
}

impl TryFrom<WireViewChange> for ViewChange {
    type Error = ConsensusError;

    fn try_from(w: WireViewChange) -> Result<Self, Self::Error> {
        Ok(Self {
            new_view: w.new_view,
            next_leader: crate::NodeId(w.next_leader),
            voter: crate::NodeId(w.voter),
            high_qc: w.high_qc.map(QC::try_from).transpose()?,
            sig: sig64(&w.sig)?,
        })
    }
}

/// Solicitud de sincronización de bloques faltantes (`PR-J`, `iter-67`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireBlockSyncReq {
    pub from_height: u64,
}

/// Respuesta de sincronización de bloques con sus QCs de justificación.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireBlockSyncResp {
    pub entries: Vec<(WireBlock, WireQC)>,
}

/// Checkpoint firmado en el cable (`PR-J`, `iter-67`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireSignedCheckpoint {
    pub height: u64,
    pub state_root: Vec<u8>,
    pub voter: u64,
    pub sig: Vec<u8>,
}

impl From<&crate::SignedCheckpoint> for WireSignedCheckpoint {
    fn from(sc: &crate::SignedCheckpoint) -> Self {
        Self {
            height: sc.checkpoint.height,
            state_root: sc.checkpoint.state_root.to_vec(),
            voter: sc.voter.0,
            sig: sc.sig.to_vec(),
        }
    }
}

impl TryFrom<WireSignedCheckpoint> for crate::SignedCheckpoint {
    type Error = ConsensusError;

    fn try_from(w: WireSignedCheckpoint) -> Result<Self, Self::Error> {
        Ok(Self {
            checkpoint: crate::Checkpoint {
                height: w.height,
                state_root: fixed(&w.state_root)?,
            },
            voter: crate::NodeId(w.voter),
            sig: sig64(&w.sig)?,
        })
    }
}

/// Mensaje del plano de consenso (una réplica → otra).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum WireMsg {
    /// Handshake inicial de la conexión (identidad del remitente).
    Hello(u64),
    /// Propuesta del líder de la vista.
    Proposal(WireBlock),
    /// Voto de una réplica sobre la propuesta.
    Vote(WireVote),
    /// QC broadcast por el líder al alcanzar el quórum.
    Quorum(WireQC),
    /// View-change firmado hacia el próximo líder.
    NewView(WireViewChange),
    /// Petición de bloques justificados desde una altura.
    BlockSyncReq(WireBlockSyncReq),
    /// Respuesta de sincronización con bloques y QCs.
    BlockSyncResp(WireBlockSyncResp),
    /// Checkpoint firmado cada `CHECKPOINT_INTERVAL`.
    SignedCheckpoint(WireSignedCheckpoint),
}

/// `Vec<u8>` → `[u8; HASH_LEN]` con rechazo explícito de longitudes malas.
fn fixed(v: &[u8]) -> Result<[u8; HASH_LEN], ConsensusError> {
    <[u8; HASH_LEN]>::try_from(v).map_err(|_| ConsensusError::InvalidProposal)
}

/// `Vec<u8>` → firma de 64 bytes.
fn sig64(v: &[u8]) -> Result<[u8; 64], ConsensusError> {
    <[u8; 64]>::try_from(v).map_err(|_| ConsensusError::BadSignature)
}
