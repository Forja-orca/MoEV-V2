//! `HotStuff` BFT de `MoEV` (Fase 2, arranque): máquina de estados pura y
//! determinista sobre Ed25519 por voto (fallback de C1/ADR-015).
//!
//! Alcance de este primer corte: bloques con cadena de justificaciones, votos
//! con quórum `2f+1` de `n = 3f+1`, formación de QCs, regla de commit
//! two-chain HotStuff-2 por defecto (ADR-021 —
//! `docs/ADR-021-hotstuff2-two-chain.md`; `one-chain` ADR-020 queda solo como
//! opt-in explícito, no es BFT completo bajo partición), view-change con
//! arrastre del `high_qc` y
//! checkpoints cada `L = 100`. La agregación BLS12-381 umbral (beacon por ronda,
//! §9.3) entra en el siguiente corte de F2 con el crate `moev-net`; mientras,
//! cada voto lleva su firma Ed25519 individual — mismo contrato de seguridad,
//! más bytes en el QC (cota +64·n bytes, documentada en DECISIONES ADR-016).
//!
//! Sin `unsafe`, sin I/O, sin reloj: el tiempo llega por `view` lógico, de modo
//! que la máquina es testeable con propiedades y corrible bajo Miri. El
//! transporte QUIC real vive en `moev-net`.

#![forbid(unsafe_code)]

/// Serialización de red de los mensajes de consenso (iter-19 T2).
///
/// La máquina de estados sigue sin I/O; este módulo es la capa canónica de
/// transporte que el test `hotstuff_ledger_red` conecta a sockets TCP reales.
pub mod wire;

use ed25519_dalek::Signer;
use std::collections::{BTreeMap, BTreeSet};

/// Longitud de los identificadores de bloque/etapa (BLAKE3-256).
pub const HASH_LEN: usize = 32;
/// Intervalo de checkpoints en bloques (§9.4 de la v1.1).
pub const CHECKPOINT_INTERVAL: u64 = 100;
/// Ventana máxima de salto de vista hacia el futuro en `apply_view_change`
/// (`iter-54a`, mitigación `DoS` de vista `u64::MAX` en `HotStuff-2`).
pub const FUTURE_VIEW_WINDOW: u64 = 50;
/// Ventana máxima de altura de bloque/voto por encima de `committed_height`
/// (`ADR-022`, `iter-59a`, mitigación `OOM` por votos/bloques futuros).
pub const FUTURE_HEIGHT_WINDOW: u64 = 50;

/// Identificador de nodo BFT.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(pub u64);

/// Configuración del comité BFT: `n = 3f+1`, quórum `2f+1` (§9.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConsensusConfig {
    /// Réplicas totales (3f+1).
    pub n: usize,
    /// Fallos bizantinos tolerados.
    pub f: usize,
}

impl ConsensusConfig {
    /// Valida la relación n = 3f+1.
    ///
    /// # Errors
    /// Devuelve [`ConsensusError::Config`] si `n ≠ 3f+1` o `n < 4`.
    pub const fn validate(self) -> Result<(), ConsensusError> {
        let Some(triple) = self.f.checked_mul(3) else {
            return Err(ConsensusError::Config);
        };
        let Some(expected) = triple.checked_add(1) else {
            return Err(ConsensusError::Config);
        };
        if self.n != expected || self.n < 4 {
            return Err(ConsensusError::Config);
        }
        Ok(())
    }

    /// Tamaño de quórum de commit (2f+1).
    #[must_use]
    pub const fn quorum(self) -> usize {
        2 * self.f + 1
    }
}

/// Bloque del ledger: altura, padre, hash del payload (el receipt de la ronda
/// vive fuera: el consenso ordena, el ledger guarda) y proponente.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// Altura del bloque (altura 0 = génesis).
    pub height: u64,
    /// Hash del bloque padre.
    pub parent: [u8; HASH_LEN],
    /// Compromiso BLAKE3-256 del payload (receipts de la ronda).
    pub payload_hash: [u8; HASH_LEN],
    /// Proponente (líder de la vista).
    pub proposer: NodeId,
}

impl Block {
    /// Hash del bloque (BLAKE3-256 sobre el layout serializado determinista).
    #[must_use]
    pub fn hash(&self) -> [u8; HASH_LEN] {
        let mut input = [0_u8; 8 + HASH_LEN + HASH_LEN + 8];
        input[..8].copy_from_slice(&self.height.to_le_bytes());
        input[8..8 + HASH_LEN].copy_from_slice(&self.parent);
        input[8 + HASH_LEN..8 + 2 * HASH_LEN].copy_from_slice(&self.payload_hash);
        input[8 + 2 * HASH_LEN..].copy_from_slice(&self.proposer.0.to_le_bytes());
        *blake3::hash(&input).as_bytes()
    }
}

/// Voto de una réplica sobre un bloque, firmado con Ed25519 (C1).
///
/// La agregación BLS umbral sustituye la lista de votos en F2. Desde
/// `iter-73` (`PR-P`), el voto liga criptográficamente `(block || height || view)`
/// bajo el dominio `MOEV-VOTE-2` para impedir replay y mezcla entre vistas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vote {
    /// Hash del bloque votado.
    pub block: [u8; HASH_LEN],
    /// Altura del bloque votado (protección contra votos reciclados).
    pub height: u64,
    /// Vista en la que se emitió el voto (ligada en la firma `MOEV-VOTE-2`).
    pub view: u64,
    /// Votante.
    pub voter: NodeId,
    /// Firma Ed25519 sobre `("MOEV-VOTE-2" || block || height || view)`.
    pub sig: [u8; 64],
}

impl Vote {
    /// Crea un voto firmado en la vista indicada (`MOEV-VOTE-2`).
    #[must_use]
    pub fn sign_in_view(
        block: &[u8; HASH_LEN],
        height: u64,
        view: u64,
        voter: NodeId,
        key: &ed25519_dalek::SigningKey,
    ) -> Self {
        let sig = key.sign(&vote_bytes(block, height, view));
        Self {
            block: *block,
            height,
            view,
            voter,
            sig: sig.to_bytes(),
        }
    }

    /// Crea un voto firmado en `view = 0` (helper de conveniencia; en el
    /// protocolo se emplea [`Self::sign_in_view`] con `self.view`).
    #[must_use]
    pub fn sign(
        block: &[u8; HASH_LEN],
        height: u64,
        voter: NodeId,
        key: &ed25519_dalek::SigningKey,
    ) -> Self {
        Self::sign_in_view(block, height, 0, voter, key)
    }

    /// Verifica la firma del voto con la clave pública del votante.
    ///
    /// # Errors
    /// Devuelve [`ConsensusError::BadSignature`] si no verifica.
    pub fn verify(&self, pk: &ed25519_dalek::VerifyingKey) -> Result<(), ConsensusError> {
        let sig = ed25519_dalek::Signature::from_bytes(&self.sig);
        pk.verify_strict(&vote_bytes(&self.block, self.height, self.view), &sig)
            .map_err(|_| ConsensusError::BadSignature)
    }
}

fn vote_bytes(block: &[u8; HASH_LEN], height: u64, view: u64) -> [u8; 11 + HASH_LEN + 16] {
    let mut out = [0_u8; 11 + HASH_LEN + 16];
    out[..11].copy_from_slice(b"MOEV-VOTE-2");
    out[11..11 + HASH_LEN].copy_from_slice(block);
    out[11 + HASH_LEN..11 + HASH_LEN + 8].copy_from_slice(&height.to_le_bytes());
    out[11 + HASH_LEN + 8..].copy_from_slice(&view.to_le_bytes());
    out
}

/// Digest canónico de un `QC` opcional para vincular `high_qc` al firmar un
/// `ViewChange` (`ADR-022`, `iter-59a`).
#[must_use]
pub fn qc_digest(qc: Option<&QC>) -> [u8; HASH_LEN] {
    let Some(qc) = qc else {
        return [0_u8; HASH_LEN];
    };
    let mut h = blake3::Hasher::new();
    h.update(b"MOEV-QC-2");
    h.update(&qc.block);
    h.update(&qc.height.to_le_bytes());
    h.update(&(u64::try_from(qc.votes.len()).unwrap_or(u64::MAX)).to_le_bytes());
    for v in &qc.votes {
        h.update(&v.block);
        h.update(&v.height.to_le_bytes());
        h.update(&v.view.to_le_bytes());
        h.update(&v.voter.0.to_le_bytes());
        h.update(&v.sig);
    }
    *h.finalize().as_bytes()
}

/// Bytes firmados de un view-change (`ADR-022`, `iter-59a`): ata identidad,
/// vista, líder y digest del `high_qc` arrastrado.
#[must_use]
pub fn view_bytes(
    new_view: u64,
    next_leader: NodeId,
    voter: NodeId,
    high_qc: Option<&QC>,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(11 + 24 + HASH_LEN);
    out.extend_from_slice(b"MOEV-VIEW-1");
    out.extend_from_slice(&new_view.to_le_bytes());
    out.extend_from_slice(&next_leader.0.to_le_bytes());
    out.extend_from_slice(&voter.0.to_le_bytes());
    out.extend_from_slice(&qc_digest(high_qc));
    out
}

/// Certificado de quórum: `2f+1` votos válidos sobre el mismo bloque.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QC {
    /// Bloque certificado.
    pub block: [u8; HASH_LEN],
    /// Altura del bloque certificado.
    pub height: u64,
    /// Votos que forman el QC (≥ 2f+1; en el corte Ed25519).
    pub votes: Vec<Vote>,
}

/// Bloque bloqueado por `SafeNode` y rango del QC que lo fijó (`MUT-C2`).
///
/// HotStuff-2 ordena el lock por la vista del QC: a igual altura, un QC de
/// vista estrictamente mayor reemplaza al anterior (ADR-031).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LockedQC {
    /// Hash del bloque bloqueado.
    pub hash: [u8; HASH_LEN],
    /// Altura del bloque bloqueado.
    pub height: u64,
    /// Vista del QC que fijó este lock.
    pub view: u64,
}

/// Mensaje de view-change: nueva vista con el `high_qc` arrastrado (§9.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewChange {
    /// Nueva vista (vistas monotónicas por réplica).
    pub new_view: u64,
    /// Réplica que entra como líder de la vista.
    pub next_leader: NodeId,
    /// Réplica que EMITE el view-change (T2/iter-19: antes el firmante era
    /// anónimo y la firma nadie la verificaba — hueco cerrado).
    pub voter: NodeId,
    /// QC más alto conocido del réplica que lo emite.
    pub high_qc: Option<QC>,
    /// Firma del réplica sobre la vista (protección contra view-changes falsos).
    pub sig: [u8; 64],
}

/// Mensaje de checkpoint certificado cada L bloques (§9.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkpoint {
    /// Altura del último bloque incluido (múltiplo de L).
    pub height: u64,
    /// Raíz del estado en esa altura.
    pub state_root: [u8; HASH_LEN],
}

/// Bytes canónicos firmables de un checkpoint (`MOEV-CKPT-1`).
#[must_use]
pub fn checkpoint_bytes(
    height: u64,
    state_root: &[u8; HASH_LEN],
    voter: NodeId,
) -> [u8; 11 + 16 + HASH_LEN] {
    let mut out = [0_u8; 11 + 16 + HASH_LEN];
    out[..11].copy_from_slice(b"MOEV-CKPT-1");
    out[11..19].copy_from_slice(&height.to_le_bytes());
    out[19..19 + HASH_LEN].copy_from_slice(state_root);
    out[19 + HASH_LEN..].copy_from_slice(&voter.0.to_le_bytes());
    out
}

/// Checkpoint firmado por una réplica del comité (`PR-J`, `iter-67`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedCheckpoint {
    pub checkpoint: Checkpoint,
    pub voter: NodeId,
    pub sig: [u8; 64],
}

impl SignedCheckpoint {
    /// Firma un checkpoint con la clave local de la réplica.
    #[must_use]
    pub fn sign(checkpoint: Checkpoint, voter: NodeId, key: &ed25519_dalek::SigningKey) -> Self {
        let sig = key
            .sign(&checkpoint_bytes(
                checkpoint.height,
                &checkpoint.state_root,
                voter,
            ))
            .to_bytes();
        Self {
            checkpoint,
            voter,
            sig,
        }
    }

    /// Verifica estrictamente la firma del checkpoint.
    ///
    /// # Errors
    /// [`ConsensusError::BadSignature`] si no verifica.
    pub fn verify(&self, pk: &ed25519_dalek::VerifyingKey) -> Result<(), ConsensusError> {
        let sig = ed25519_dalek::Signature::from_bytes(&self.sig);
        pk.verify_strict(
            &checkpoint_bytes(
                self.checkpoint.height,
                &self.checkpoint.state_root,
                self.voter,
            ),
            &sig,
        )
        .map_err(|_| ConsensusError::BadSignature)
    }
}

/// Errores de la máquina de estados BFT.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ConsensusError {
    /// Configuración inválida (n ≠ 3f+1).
    Config,
    /// Firma Ed25519 inválida.
    BadSignature,
    /// Bloque sin justificación válida (padre no certificado).
    InvalidProposal,
    /// Altura de bloque inesperada.
    BadHeight,
    /// Votante no pertenece al comité o votó dos veces.
    BadVoter,
    /// QC sin quórum.
    NoQuorum,
    /// Vista no monotónica.
    StaleView,
    /// Salto de vista más allá de [`FUTURE_VIEW_WINDOW`] (anti-DoS).
    FutureView,
    /// El líder propuesto en un view-change no pertenece al comité.
    UnknownLeader,
}

/// Regla de commit de `HotStuffState` (ADR-020 / ADR-021).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CommitRule {
    /// Regla one-chain (ADR-020): el padre se compromete al obtener el hijo QC.
    /// Advertencia: NO es BFT completo bajo partición con dos QCs simultáneos.
    OneChain,
    /// Regla two-chain de HotStuff-2 (Malkhi & Nayak, 2023, ePrint 2023/397,
    /// ADR-021): el abuelo se compromete solo tras dos QCs consecutivos
    /// (`QC(parent)` y `QC(child)`). Valor por defecto desde `iter-53`.
    #[default]
    TwoChain,
}

/// Máquina de estados de una réplica `HotStuff`.
#[derive(Debug, Clone)]
pub struct HotStuffState {
    /// Configuración validada.
    pub config: ConsensusConfig,
    /// Claves públicas de las réplicas (por índice de `NodeId`).
    pub committee: BTreeMap<NodeId, ed25519_dalek::VerifyingKey>,
    /// Bloques conocidos por hash.
    pub blocks: BTreeMap<[u8; HASH_LEN], Block>,
    /// QCs verificados indexados por hash del bloque certificado (HotStuff-2, ADR-021).
    pub qcs: BTreeMap<[u8; HASH_LEN], QC>,
    /// Regla de commit activa (default `TwoChain` HotStuff-2, ADR-021, desde iter-53;
    /// `OneChain` ADR-020 queda como opt-in explícito no-BFT-completo bajo partición).
    pub commit_rule: CommitRule,
    /// QC más alto visto.
    pub high_qc: Option<QC>,
    /// Bloque bloqueado (`hash`, `height`, `view` del QC que lo fijó) tras
    /// procesar un QC. A igual altura, un QC de vista mayor reemplaza el lock
    /// (`MUT-C2`, ADR-031).
    pub locked: Option<LockedQC>,
    /// Altura del último bloque comprometido (o 0 para génesis).
    pub committed_height: u64,
    /// Alturas comprometidas y su bloque (altura → hash); sin bifurcación.
    pub committed: BTreeMap<u64, [u8; HASH_LEN]>,
    /// Último intervalo de checkpoint ya emitido (`committed_height / L`).
    /// Evita que `checkpoint_due()` sea una tautología imposible (iter-49).
    last_checkpoint_emitted: u64,
    /// Votos pendientes por `(altura, vista, bloque)` para formar QCs.
    ///
    /// Indexar por `(height, view, block)` evita que un votante bizantino
    /// contamine el bucket de un bloque honesto con un fork o mezcle votos de
    /// vistas distintas en el mismo QC (`iter-42`, `iter-73`).
    pending: BTreeMap<(u64, u64, [u8; HASH_LEN]), Vec<Vote>>,
    /// P1-3 (iter-37) / iter-73 (`MOEV-VOTE-2`) / iter-83 (`MUT-C1`): registro
    /// persistente por altura → votante → `(última_vista, bloque)`.
    ///
    /// La regla de equivocación de HotStuff-2/DiemBFT/Aptos es **por vista**:
    /// se rechaza un segundo voto en la misma vista (o una vista regresiva),
    /// pero se acepta un bloque distinto a la misma altura en una vista
    /// estrictamente mayor si la réplica emisora lo firmó. Prohibir aquí el
    /// bloque distinto entre vistas rompe la liveness tras un view-change sin
    /// QC (una altura quedaría sin poder reunir `2f+1` votos nuevos).
    voted: BTreeMap<u64, BTreeMap<NodeId, (u64, [u8; HASH_LEN])>>,
    /// Respaldos de `ViewChange` verificados por `(new_view, next_leader)`
    /// (`ADR-022`, `iter-59a`): `self.view` solo avanza con quórum `2f+1`.
    pending_vc: BTreeMap<(u64, NodeId), BTreeMap<NodeId, [u8; HASH_LEN]>>,
    /// `high_qc`s arrastrados por `ViewChange` aún sin quórum (`PR-J`, `iter-67`):
    /// no se aplican ni avanzan `self.high_qc` hasta alcanzar `2f+1`.
    pending_vc_qcs: BTreeMap<(u64, NodeId), Vec<QC>>,
    /// Líder acordado mediante quórum de cambio de vista (`PR-J`, `iter-67`).
    pub current_leader: Option<NodeId>,
    /// Primera propuesta aceptada por `(view, height)` (`ADR-022`): bloquea
    /// equivocación del líder en la misma vista y permite proponer una rama
    /// honesta alternativa tras un view-change (`view + 1`).
    proposed_by_view_height: BTreeMap<(u64, u64), [u8; HASH_LEN]>,
    /// Último voto local por altura → `(vista, bloque)` (`iter-63`, corregido
    /// en `iter-83` `MUT-C1`): impide firmar dos veces en la misma vista y
    /// firmar un bloque distinto si ya existe un QC en/por encima de la altura,
    /// pero permite el bloque nuevo del líder tras un view-change sin QC en una
    /// vista estrictamente superior (regla por vista de HotStuff-2).
    local_voted_height: BTreeMap<u64, (u64, [u8; HASH_LEN])>,
    /// Vista actual (se incrementa en view-change).
    pub view: u64,
    /// Identificador local de esta réplica.
    pub local: NodeId,
    /// Clave local de firma (inyectada; la máquina de estados no genera claves).
    local_key: ed25519_dalek::SigningKey,
}

impl HotStuffState {
    /// Crea el estado de una réplica con el comité y SU clave local inyectada.
    ///
    /// Desde `iter-53` (H-01 / ADR-021), el valor por defecto es
    /// [`CommitRule::TwoChain`] (HotStuff-2, Malkhi & Nayak 2023): exige dos
    /// QCs consecutivos para comprometer un bloque abuelo. Para optar
    /// explícitamente a la regla histórica `OneChain` (`ADR-020`, **NO es BFT
    /// completo bajo partición con dos QCs simultáneos**), usa
    /// [`Self::new_one_chain`] o `.with_commit_rule(CommitRule::OneChain)`.
    ///
    /// # Errors
    /// Devuelve [`ConsensusError::Config`] si `n ≠ 3f+1`, el comité no tiene
    /// exactamente n réplicas o la réplica local no está en el comité.
    pub fn new(
        config: ConsensusConfig,
        committee: BTreeMap<NodeId, ed25519_dalek::VerifyingKey>,
        local: NodeId,
        local_key: ed25519_dalek::SigningKey,
    ) -> Result<Self, ConsensusError> {
        config.validate()?;
        if committee.len() != config.n || !committee.contains_key(&local) {
            return Err(ConsensusError::Config);
        }
        Ok(Self {
            config,
            committee,
            blocks: BTreeMap::new(),
            qcs: BTreeMap::new(),
            commit_rule: CommitRule::TwoChain,
            high_qc: None,
            locked: None,
            committed_height: 0,
            committed: BTreeMap::new(),
            last_checkpoint_emitted: 0,
            pending: BTreeMap::new(),
            voted: BTreeMap::new(),
            pending_vc: BTreeMap::new(),
            pending_vc_qcs: BTreeMap::new(),
            current_leader: None,
            proposed_by_view_height: BTreeMap::new(),
            local_voted_height: BTreeMap::new(),
            view: 0,
            local,
            local_key,
        })
    }

    /// Crea una réplica configurada con la regla **two-chain** de HotStuff-2
    /// (Malkhi & Nayak 2023, ADR-021; equivalente al default de [`Self::new`]
    /// desde `iter-53`).
    ///
    /// # Errors
    /// Igual que [`Self::new`].
    pub fn new_hotstuff2(
        config: ConsensusConfig,
        committee: BTreeMap<NodeId, ed25519_dalek::VerifyingKey>,
        local: NodeId,
        local_key: ed25519_dalek::SigningKey,
    ) -> Result<Self, ConsensusError> {
        Self::new(config, committee, local, local_key)
    }

    /// Crea una réplica con la regla histórica **one-chain** (`ADR-020`).
    ///
    /// Advertencia: `one-chain` (-1 RTT) **NO es BFT completo bajo partición**
    /// con dos QCs simultáneos; se conserva solo para opt-in explícito y tests
    /// de compatibilidad histórica.
    ///
    /// # Errors
    /// Igual que [`Self::new`].
    pub fn new_one_chain(
        config: ConsensusConfig,
        committee: BTreeMap<NodeId, ed25519_dalek::VerifyingKey>,
        local: NodeId,
        local_key: ed25519_dalek::SigningKey,
    ) -> Result<Self, ConsensusError> {
        Ok(Self::new(config, committee, local, local_key)?.with_commit_rule(CommitRule::OneChain))
    }

    /// Selecciona explícitamente la regla de commit (`OneChain` / `TwoChain`).
    #[must_use]
    pub const fn with_commit_rule(mut self, rule: CommitRule) -> Self {
        self.commit_rule = rule;
        self
    }

    /// Registra el bloque génesis (altura 0, sin padre).
    pub fn install_genesis(&mut self, payload_hash: [u8; HASH_LEN]) -> [u8; HASH_LEN] {
        let genesis = Block {
            height: 0,
            parent: [0; HASH_LEN],
            payload_hash,
            proposer: NodeId(0),
        };
        let h = genesis.hash();
        self.blocks.insert(h, genesis);
        h
    }

    /// Procesa una propuesta exigiendo explícitamente que `block.proposer`
    /// coincida con `expected_leader` (`PR-J`, `iter-67`, mitigación de `DoS`
    /// de líder en `proposed_by_view_height`).
    ///
    /// # Errors
    /// [`ConsensusError::BadVoter`] si `block.proposer != expected_leader` o
    /// cualquiera de los errores de [`Self::on_proposal`].
    pub fn on_proposal_from_leader(
        &mut self,
        block: &Block,
        expected_leader: NodeId,
    ) -> Result<Vote, ConsensusError> {
        if block.proposer != expected_leader {
            return Err(ConsensusError::BadVoter);
        }
        self.on_proposal(block)
    }

    /// Procesa una propuesta: valida padre/justificación, `SafeNode` (`locked`)
    /// y pertenencia del proponente, la registra y emite el voto firmado local.
    ///
    /// # Errors
    /// Devuelve [`ConsensusError::BadHeight`] si la altura no es `parent.height + 1`,
    /// es `0`, ya está comprometida o excede [`FUTURE_HEIGHT_WINDOW`];
    /// [`ConsensusError::BadVoter`] si el proponente no pertenece al comité o no
    /// coincide con el líder acordado; [`ConsensusError::InvalidProposal`] si el
    /// padre es desconocido o viola `SafeNode` (`locked`) / `high_qc`.
    pub fn on_proposal(&mut self, block: &Block) -> Result<Vote, ConsensusError> {
        if !self.committee.contains_key(&block.proposer) {
            return Err(ConsensusError::BadVoter);
        }
        let parent = self
            .blocks
            .get(&block.parent)
            .ok_or(ConsensusError::InvalidProposal)?;
        // Altura local a la rama (ADR-022): un fork sin certificar a h+1 no
        // bloquea una propuesta honesta alternativa en la misma altura.
        if block.height == 0
            || block.height != parent.height.saturating_add(1)
            || block.height <= self.committed_height
            || block.height > self.committed_height.saturating_add(FUTURE_HEIGHT_WINDOW)
        {
            return Err(ConsensusError::BadHeight);
        }
        // SafeNode (HotStuff-2, ADR-022/ADR-031): el bloque debe extender el
        // bloque bloqueado `self.locked` si existe.
        if let Some(lock) = self.locked {
            let mut cur = parent;
            while cur.height > lock.height {
                cur = self
                    .blocks
                    .get(&cur.parent)
                    .ok_or(ConsensusError::InvalidProposal)?;
            }
            if cur.height != lock.height || cur.hash() != lock.hash {
                return Err(ConsensusError::InvalidProposal);
            }
        }
        // El bloque debe extender la cadena del high_qc (no bifurcar).
        if let Some(qc) = &self.high_qc {
            let mut cur = parent;
            while cur.height > qc.height {
                cur = self
                    .blocks
                    .get(&cur.parent)
                    .ok_or(ConsensusError::InvalidProposal)?;
            }
            if cur.hash() != qc.block {
                return Err(ConsensusError::InvalidProposal);
            }
        }
        let hash = block.hash();
        if let Some(leader) = self.current_leader {
            let same_as_local_vote = self
                .local_voted_height
                .get(&block.height)
                .is_some_and(|&(_, voted_hash)| voted_hash == hash);
            if block.proposer != leader && !same_as_local_vote {
                return Err(ConsensusError::BadVoter);
            }
        }
        // MUT-C1 (iter-83, HotStuff-2/DiemBFT/Aptos): la seguridad entre
        // vistas se apoya en el rango del QC y en un voto por vista, no en
        // prohibir todo bloque distinto a la misma altura. Se permite el bloque
        // nuevo de una vista estrictamente superior solo si no hay QC en/por
        // encima de esa altura (un QC ya certificado fija la cadena).
        if let Some(&(prev_view, prev_hash)) = self.local_voted_height.get(&block.height) {
            let qc_at_or_above = self
                .high_qc
                .as_ref()
                .is_some_and(|q| q.height >= block.height);
            if prev_hash != hash && (self.view <= prev_view || qc_at_or_above) {
                return Err(ConsensusError::BadHeight);
            }
        }
        if let Some(&prev_hash) = self.proposed_by_view_height.get(&(self.view, block.height)) {
            if prev_hash != hash {
                return Err(ConsensusError::BadHeight);
            }
        }
        self.proposed_by_view_height
            .insert((self.view, block.height), hash);
        self.local_voted_height
            .insert(block.height, (self.view, hash));
        self.blocks.insert(hash, block.clone());
        Ok(Vote::sign_in_view(
            &hash,
            block.height,
            self.view,
            self.local,
            &self.local_key,
        ))
    }

    /// Registra un voto; al alcanzar el quórum `2f+1` forma el QC y aplica la
    /// regla de commit configurada (por defecto two-chain HotStuff-2, ADR-021;
    /// one-chain ADR-020 solo bajo opt-in explícito).
    ///
    /// # Errors
    /// Devuelve [`ConsensusError::BadHeight`] si la altura es `0`, ya está
    /// comprometida o excede [`FUTURE_HEIGHT_WINDOW`];
    /// [`ConsensusError::InvalidProposal`] si el bloque es desconocido o su
    /// altura no coincide con `vote.height`;
    /// [`ConsensusError::BadVoter`] si el votante no está en el comité o ya
    /// votó esa altura; y [`ConsensusError::BadSignature`] si la firma no verifica.
    pub fn on_vote(&mut self, vote: &Vote) -> Result<Option<QC>, ConsensusError> {
        if vote.height == 0
            || vote.height <= self.committed_height
            || vote.height > self.committed_height.saturating_add(FUTURE_HEIGHT_WINDOW)
        {
            return Err(ConsensusError::BadHeight);
        }
        if vote.view > self.view.saturating_add(FUTURE_VIEW_WINDOW) {
            return Err(ConsensusError::FutureView);
        }
        let known = self
            .blocks
            .get(&vote.block)
            .ok_or(ConsensusError::InvalidProposal)?;
        if known.height != vote.height {
            return Err(ConsensusError::InvalidProposal);
        }
        if !self.committee.contains_key(&vote.voter) {
            return Err(ConsensusError::BadVoter);
        }
        let pk = self.committee[&vote.voter];
        vote.verify(&pk)?;
        // P1-3 (iter-37) / iter-73 (`MOEV-VOTE-2`) / MUT-C1 (iter-83): registro
        // persistente ANTES del bucket. Un votante solo puede emitir un voto
        // por vista; en una vista estrictamente superior puede votar otro
        // bloque a la misma altura (el QC resultante se ordena por vista).
        let per_height = self.voted.entry(vote.height).or_default();
        if let Some(&(prev_view, prev_block)) = per_height.get(&vote.voter) {
            if vote.view <= prev_view {
                return Err(ConsensusError::BadVoter);
            }
            let old_key = (vote.height, prev_view, prev_block);
            if let Some(old_bucket) = self.pending.get_mut(&old_key) {
                old_bucket.retain(|v| v.voter != vote.voter);
                if old_bucket.is_empty() {
                    self.pending.remove(&old_key);
                }
            }
        }
        per_height.insert(vote.voter, (vote.view, vote.block));
        // PR-J (iter-67): una vez formado el QC de esta altura, no se emite un
        // segundo QC con votos tardíos.
        if self.qcs.values().any(|q| q.height == vote.height) {
            return Ok(None);
        }
        let key = (vote.height, vote.view, vote.block);
        let bucket = self.pending.entry(key).or_default();
        if bucket.iter().any(|v| v.voter == vote.voter) {
            return Err(ConsensusError::BadVoter);
        }
        bucket.push(vote.clone());
        if bucket.len() < self.config.quorum() {
            return Ok(None);
        }
        // Quórum alcanzado para (vote.height, vote.view, vote.block): todos los
        // votos del bucket apuntan al mismo bloque y vista por construcción.
        let qc = QC {
            block: vote.block,
            height: vote.height,
            votes: bucket.clone(),
        };
        // Descartar cualquier otro bucket residual de esta misma altura.
        self.pending.retain(|&(h, _, _), _| h != vote.height);
        self.apply_qc_commit(&qc);
        self.adopt_high_qc(&qc);
        Ok(Some(qc))
    }

    /// Vista del QC (todos sus votos comparten vista tras `verify_qc`).
    fn qc_view(qc: &QC) -> u64 {
        qc.votes.first().map_or(0, |v| v.view)
    }

    /// Rango de un QC: `(altura, vista)` (HotStuff-2 ordena por vista; a igual
    /// altura, un QC de vista mayor es el más reciente y debe reemplazar al
    /// anterior para no quedarse anclado a un fork no comprometido).
    fn qc_rank(qc: &QC) -> (u64, u64) {
        (qc.height, Self::qc_view(qc))
    }

    /// Adopta `qc` como `high_qc` solo si su rango es estrictamente mayor.
    fn adopt_high_qc(&mut self, qc: &QC) {
        let better = self
            .high_qc
            .as_ref()
            .is_none_or(|current| Self::qc_rank(qc) > Self::qc_rank(current));
        if better {
            self.high_qc = Some(qc.clone());
        }
    }

    /// Regla de commit por defecto: **`CommitRule::TwoChain`** (HotStuff-2,
    /// ADR-021, desde `iter-53`), exige dos QCs consecutivos (`QC(parent)` y
    /// `QC(child)`) para comprometer al abuelo. El modo opt-in **one-chain
    /// (ADR-020)** compromete al padre con un solo QC hijo (NO exige QC
    /// consecutivo en el padre; no es BFT completo bajo partición).
    fn apply_qc_commit(&mut self, qc: &QC) {
        self.qcs.entry(qc.block).or_insert_with(|| qc.clone());
        let Some(block) = self.blocks.get(&qc.block).cloned() else {
            return;
        };
        let Some(parent) = self.blocks.get(&block.parent).cloned() else {
            return;
        };
        if parent.height.checked_add(1) != Some(block.height) {
            return;
        }
        let qc_view = Self::qc_view(qc);
        match self.commit_rule {
            CommitRule::OneChain => {
                if parent.height > self.committed_height {
                    self.locked = Some(LockedQC {
                        hash: parent.hash(),
                        height: parent.height,
                        view: qc_view,
                    });
                    self.backfill_committed(parent.hash(), parent.height);
                    self.committed_height = parent.height;
                }
            }
            CommitRule::TwoChain => {
                // HotStuff-2 (Malkhi & Nayak 2023, ePrint 2023/397; MUT-C2): lock
                // en parent al ver QC(child). A igual altura, un QC de vista
                // estrictamente mayor reemplaza el lock para converger al fork
                // certificado más reciente; commit en grandparent SOLO si existe
                // QC(parent) consecutivo.
                let better = self.locked.is_none_or(|lock| {
                    parent.height > lock.height
                        || (parent.height == lock.height && qc_view > lock.view)
                });
                if better {
                    self.locked = Some(LockedQC {
                        hash: parent.hash(),
                        height: parent.height,
                        view: qc_view,
                    });
                }
                if self.qcs.contains_key(&parent.hash()) {
                    if let Some(grandparent) = self.blocks.get(&parent.parent).cloned() {
                        if grandparent.height.checked_add(1) == Some(parent.height)
                            && grandparent.height > self.committed_height
                        {
                            self.backfill_committed(grandparent.hash(), grandparent.height);
                            self.committed_height = grandparent.height;
                        }
                    }
                }
            }
        }
    }

    /// Rellena ancestros comprometidos faltantes (`iter-63`) para evitar que un
    /// hueco en `self.committed` congele `prune_committed` permanentemente.
    fn backfill_committed(&mut self, mut hash: [u8; HASH_LEN], mut height: u64) {
        while height > self.committed_height && !self.committed.contains_key(&height) {
            self.committed.insert(height, hash);
            let Some(b) = self.blocks.get(&hash) else {
                break;
            };
            if b.height == 0 {
                break;
            }
            hash = b.parent;
            height = b.height.saturating_sub(1);
        }
    }

    /// Verifica que un `QC` tenga al menos `2f+1` votos válidos y distintos de
    /// miembros del comité, todos sobre el mismo `(block, height, view)`.
    fn verify_qc(&self, qc: &QC) -> Result<(), ConsensusError> {
        let mut seen: BTreeSet<NodeId> = BTreeSet::new();
        let mut expected_view: Option<u64> = None;
        for v in &qc.votes {
            let pk = self
                .committee
                .get(&v.voter)
                .ok_or(ConsensusError::BadVoter)?;
            if !seen.insert(v.voter) {
                return Err(ConsensusError::BadVoter);
            }
            if v.block != qc.block || v.height != qc.height {
                return Err(ConsensusError::NoQuorum);
            }
            if *expected_view.get_or_insert(v.view) != v.view {
                return Err(ConsensusError::NoQuorum);
            }
            v.verify(pk)?;
        }
        if seen.len() < self.config.quorum() {
            return Err(ConsensusError::NoQuorum);
        }
        Ok(())
    }

    /// Adopta un `QC` BROADCAST por el líder (T2/iter-19 — `HotStuff` conectado).
    ///
    /// Los réplica que no son líder no ven los votos individuales, ven el `QC`.
    /// Verifica quórum `2f+1` de votos firmados, distintos y del mismo bloque y
    /// altura, aplica la regla de commit configurada (por defecto two-chain
    /// HotStuff-2, ADR-021; one-chain ADR-020 solo bajo opt-in explícito) y
    /// adopta el `high_qc`.
    ///
    /// # Errors
    /// Devuelve [`ConsensusError::BadVoter`] si un votante no está en el
    /// comité o vota duplicado, [`ConsensusError::BadSignature`] si un voto
    /// no verifica y [`ConsensusError::NoQuorum`] sin quórum o con votos
    /// mezclados de bloques o alturas distintas.
    pub fn on_qc(&mut self, qc: &QC) -> Result<(), ConsensusError> {
        if qc.height == 0 || qc.height > self.committed_height.saturating_add(FUTURE_HEIGHT_WINDOW)
        {
            return Err(ConsensusError::BadHeight);
        }
        if let Some(block) = self.blocks.get(&qc.block) {
            if block.height != qc.height {
                return Err(ConsensusError::InvalidProposal);
            }
        }
        self.verify_qc(qc)?;
        self.apply_qc_commit(qc);
        self.pending.retain(|&(h, _, _), _| h != qc.height);
        self.adopt_high_qc(qc);
        Ok(())
    }

    /// ISS-5 (iter-26 T5): block-sync tras view-change con broadcast parcial.
    ///
    /// Inserta un bloque recibido de OTRA réplica con su JUSTIFICACIÓN (el QC
    /// que certifica a su padre — el `high_qc` que llevaba la propuesta
    /// original). Valida, en orden: quórum `2f+1` de votos firmados del QC
    /// (votantes del comité, sin duplicados, todos sobre el MISMO bloque),
    /// encadenado estricto (`justify.block == block.parent` y
    /// `justify.height + 1 == block.height`), existencia del padre (génesis
    /// o inserciones previas del mismo sync) e idempotencia (re-insertar el
    /// mismo bloque es `Ok` sin efecto). Al insertar, el `high_qc` avanza si
    /// la justificación es más alta — la réplica queda en condición de votar
    /// propuestas que extienden este bloque.
    ///
    /// # Errors
    /// Devuelve [`ConsensusError::BadSignature`] si un voto del QC no
    /// verifica, [`ConsensusError::BadVoter`] si el votante no está en el
    /// comité, [`ConsensusError::NoQuorum`] si el QC no alcanza el quórum o
    /// mezcla votos de bloques distintos y [`ConsensusError::InvalidProposal`]
    /// si el QC no certifica al padre del bloque o el padre es desconocido.
    pub fn insert_block_from_peer(
        &mut self,
        block: &Block,
        justify: &QC,
    ) -> Result<(), ConsensusError> {
        if !self.committee.contains_key(&block.proposer) {
            return Err(ConsensusError::BadVoter);
        }
        // Idempotencia previa a la poda de `committed_height` (ISS-5).
        let hash = block.hash();
        if self.blocks.contains_key(&hash) {
            return Ok(());
        }
        if block.height == 0
            || block.height <= self.committed_height
            || block.height > self.committed_height.saturating_add(FUTURE_HEIGHT_WINDOW)
        {
            return Err(ConsensusError::BadHeight);
        }
        // 1. QC con quórum de firmas válidas (misma disciplina que on_qc).
        self.verify_qc(justify)?;
        // 2. encadenado estricto: el bloque EXTENDE el bloque certificado.
        if justify.block != block.parent || justify.height.checked_add(1) != Some(block.height) {
            return Err(ConsensusError::InvalidProposal);
        }
        // 3. el padre debe existir (génesis o sync anterior del mismo lote).
        if !self.blocks.contains_key(&block.parent) {
            return Err(ConsensusError::InvalidProposal);
        }
        self.blocks.insert(hash, block.clone());
        // 5. aplicar commit/lock de la justificación y avanzar high_qc (ADR-022).
        self.apply_qc_commit(justify);
        // PR-J (iter-67): si un QC para este mismo bloque llegó antes fuera de
        // orden, reintentar ahora la regla de commit con el bloque ya presente.
        if let Some(existing_qc) = self.qcs.get(&hash).cloned() {
            self.apply_qc_commit(&existing_qc);
        }
        self.adopt_high_qc(justify);
        Ok(())
    }

    /// View-change local por timeout: firma una solicitud para `view + 1`
    /// arrastrando el `high_qc`, **sin** avanzar `self.view` antes de quórum
    /// `2f+1` (`PR-J`, `iter-67`: evita `StaleView` cruzado entre honestos).
    #[must_use]
    pub fn on_timeout(
        &mut self,
        next_leader: NodeId,
        key: &ed25519_dalek::SigningKey,
    ) -> ViewChange {
        let vc_view = self.view.saturating_add(1);
        let sig = key
            .sign(&view_bytes(
                vc_view,
                next_leader,
                self.local,
                self.high_qc.as_ref(),
            ))
            .to_bytes();
        ViewChange {
            new_view: vc_view,
            next_leader,
            voter: self.local,
            high_qc: self.high_qc.clone(),
            sig,
        }
    }

    /// Firma un `NewView` para `target_view` SIN avanzar la vista local.
    #[must_use]
    pub fn sign_new_view(
        &self,
        target_view: u64,
        next_leader: NodeId,
        key: &ed25519_dalek::SigningKey,
    ) -> ViewChange {
        let sig = key
            .sign(&view_bytes(
                target_view,
                next_leader,
                self.local,
                self.high_qc.as_ref(),
            ))
            .to_bytes();
        ViewChange {
            new_view: target_view,
            next_leader,
            voter: self.local,
            high_qc: self.high_qc.clone(),
            sig,
        }
    }

    /// Aplica un view-change verificando firma (con `high_qc` ligado),
    /// monotonicidad, ventana [`FUTURE_VIEW_WINDOW`], líder del comité y QC.
    ///
    /// **ADR-022 (`iter-59a`):** un único `ViewChange` **no** avanza `self.view`.
    /// Se almacena en `pending_vc[(new_view, next_leader)]` y `self.view` avanza
    /// únicamente cuando se alcanza quórum **`2f+1` votantes distintos** del
    /// comité para esa tupla `(new_view, next_leader)`.
    ///
    /// # Errors
    /// Devuelve errores de firma, vista obsoleta/futura, líder desconocido o
    /// `high_qc` sin quórum.
    pub fn apply_view_change(&mut self, vc: &ViewChange) -> Result<(), ConsensusError> {
        let pk = self
            .committee
            .get(&vc.voter)
            .ok_or(ConsensusError::BadVoter)?;
        let sig = ed25519_dalek::Signature::from_bytes(&vc.sig);
        pk.verify_strict(
            &view_bytes(vc.new_view, vc.next_leader, vc.voter, vc.high_qc.as_ref()),
            &sig,
        )
        .map_err(|_| ConsensusError::BadSignature)?;
        if vc.new_view <= self.view {
            return Err(ConsensusError::StaleView);
        }
        if vc.new_view > self.view.saturating_add(FUTURE_VIEW_WINDOW) {
            return Err(ConsensusError::FutureView);
        }
        if !self.committee.contains_key(&vc.next_leader) {
            return Err(ConsensusError::UnknownLeader);
        }
        if let Some(qc) = &vc.high_qc {
            self.verify_qc(qc)?;
            if qc.height == 0
                || qc.height > self.committed_height.saturating_add(FUTURE_HEIGHT_WINDOW)
            {
                return Err(ConsensusError::BadHeight);
            }
        }
        let digest = qc_digest(vc.high_qc.as_ref());
        let bucket = self
            .pending_vc
            .entry((vc.new_view, vc.next_leader))
            .or_default();
        if let Some(prev) = bucket.get(&vc.voter) {
            if *prev != digest {
                return Err(ConsensusError::BadVoter);
            }
        } else {
            bucket.insert(vc.voter, digest);
            if let Some(qc) = &vc.high_qc {
                let entry = self
                    .pending_vc_qcs
                    .entry((vc.new_view, vc.next_leader))
                    .or_default();
                let q_hash = qc_digest(Some(qc));
                if !entry
                    .iter()
                    .any(|existing| qc_digest(Some(existing)) == q_hash)
                {
                    entry.push(qc.clone());
                }
            }
        }
        let reached_quorum = bucket.len() >= self.config.quorum();
        if reached_quorum {
            // PR-J (iter-67): aplicar los high_qc arrastrados y el nuevo líder
            // ÚNICAMENTE al alcanzar el quórum 2f+1.
            if let Some(qcs) = self.pending_vc_qcs.remove(&(vc.new_view, vc.next_leader)) {
                for qc in &qcs {
                    self.apply_qc_commit(qc);
                    self.adopt_high_qc(qc);
                }
            }
            self.view = vc.new_view;
            self.current_leader = Some(vc.next_leader);
            self.pending_vc.retain(|&(v, _), _| v > self.view);
            self.pending_vc_qcs.retain(|&(v, _), _| v > self.view);
        }
        Ok(())
    }

    /// Aplica un certificado de cambio de vista (`TimeoutCertificate` implícito
    /// de `>= 2f+1` `ViewChange`s concordantes).
    ///
    /// **PR-J (`iter-67`)**: un `ViewChange` bizantino aislado dentro del lote
    /// se descarta sin abortar al quórum honesto si quedan `>= 2f+1` respaldos
    /// válidos distintos para `(target_view, target_leader)`.
    ///
    /// # Errors
    /// Devuelve [`ConsensusError::NoQuorum`] si no se alcanza `2f+1` tras validar
    /// cada respaldo, o el primer error si la vista/líder es inválida.
    pub fn apply_view_change_quorum(&mut self, vcs: &[ViewChange]) -> Result<(), ConsensusError> {
        let Some(first) = vcs.first() else {
            return Err(ConsensusError::NoQuorum);
        };
        let target_view = first.new_view;
        let target_leader = first.next_leader;
        if target_view <= self.view {
            return Err(ConsensusError::StaleView);
        }
        if target_view > self.view.saturating_add(FUTURE_VIEW_WINDOW) {
            return Err(ConsensusError::FutureView);
        }
        if !self.committee.contains_key(&target_leader) {
            return Err(ConsensusError::UnknownLeader);
        }
        let mut voters = BTreeSet::new();
        let mut validated: Vec<Option<QC>> = Vec::with_capacity(vcs.len());
        let mut first_err: Option<ConsensusError> = None;
        for vc in vcs {
            if vc.new_view != target_view || vc.next_leader != target_leader {
                first_err.get_or_insert(ConsensusError::NoQuorum);
                continue;
            }
            let Some(pk) = self.committee.get(&vc.voter) else {
                first_err.get_or_insert(ConsensusError::BadVoter);
                continue;
            };
            let sig = ed25519_dalek::Signature::from_bytes(&vc.sig);
            if pk
                .verify_strict(
                    &view_bytes(vc.new_view, vc.next_leader, vc.voter, vc.high_qc.as_ref()),
                    &sig,
                )
                .is_err()
            {
                first_err.get_or_insert(ConsensusError::BadSignature);
                continue;
            }
            if let Some(qc) = &vc.high_qc {
                if qc.height == 0
                    || qc.height > self.committed_height.saturating_add(FUTURE_HEIGHT_WINDOW)
                {
                    first_err.get_or_insert(ConsensusError::BadHeight);
                    continue;
                }
                if let Err(e) = self.verify_qc(qc) {
                    first_err.get_or_insert(e);
                    continue;
                }
            }
            if !voters.insert(vc.voter) {
                first_err.get_or_insert(ConsensusError::BadVoter);
                continue;
            }
            validated.push(vc.high_qc.clone());
        }
        if voters.len() < self.config.quorum() {
            return Err(first_err.unwrap_or(ConsensusError::NoQuorum));
        }
        for qc in validated.iter().flatten() {
            self.apply_qc_commit(qc);
            self.adopt_high_qc(qc);
        }
        self.view = target_view;
        self.current_leader = Some(target_leader);
        self.pending_vc.retain(|&(v, _), _| v > self.view);
        self.pending_vc_qcs.retain(|&(v, _), _| v > self.view);
        Ok(())
    }

    /// Altura del próximo checkpoint (múltiplo de [`CHECKPOINT_INTERVAL`]).
    #[must_use]
    pub const fn next_checkpoint_height(&self) -> u64 {
        (self.committed_height / CHECKPOINT_INTERVAL + 1) * CHECKPOINT_INTERVAL
    }

    /// True si la altura comprometida alcanzó un intervalo de checkpoint que
    /// aún no se ha marcado como emitido (p. ej. committed=100 → true;
    /// tras [`Self::mark_checkpoint_emitted`] → false hasta 200).
    #[must_use]
    pub const fn checkpoint_due(&self) -> bool {
        self.committed_height >= CHECKPOINT_INTERVAL
            && self.committed_height / CHECKPOINT_INTERVAL > self.last_checkpoint_emitted
    }

    /// Marca el intervalo actual como emitido (idempotente; lo llama quien
    /// construye el [`Checkpoint`] certificado).
    pub const fn mark_checkpoint_emitted(&mut self) {
        self.last_checkpoint_emitted = self.committed_height / CHECKPOINT_INTERVAL;
    }

    /// Poda de estado ya comprometido (GC estilo DiemBFT/AptosBFT): conserva
    /// los bloques con `height >= committed_height - keep_depth` (el ancla debe
    /// quedar en `committed`), y descarta bloques, QCs, votos pendientes,
    /// registro `voted` y entradas `committed` por debajo del ancla.
    /// Devuelve cuántos bloques se eliminaron.
    pub fn prune_committed(&mut self, keep_depth: u64) -> usize {
        let anchor = self.committed_height.saturating_sub(keep_depth);
        if anchor == 0 || !self.committed.contains_key(&anchor) {
            return 0;
        }
        let before_blocks = self.blocks.len();
        self.blocks.retain(|_, b| b.height >= anchor);
        let live: BTreeSet<[u8; HASH_LEN]> = self.blocks.keys().copied().collect();
        self.qcs.retain(|h, _| live.contains(h));
        self.committed.retain(|h, _| *h >= anchor);
        self.voted.retain(|h, _| *h >= anchor.saturating_sub(1));
        self.pending
            .retain(|(h, _, _), _| *h >= anchor.saturating_sub(1));
        self.proposed_by_view_height
            .retain(|&(_, h), _| h >= anchor.saturating_sub(1));
        self.local_voted_height
            .retain(|&h, _| h >= anchor.saturating_sub(1));
        before_blocks.saturating_sub(self.blocks.len())
    }
}
