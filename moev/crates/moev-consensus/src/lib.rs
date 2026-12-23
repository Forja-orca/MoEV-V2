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
        if self.n != 3 * self.f + 1 || self.n < 4 {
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
        let mut input = Vec::with_capacity(64);
        input.extend_from_slice(&self.height.to_le_bytes());
        input.extend_from_slice(&self.parent);
        input.extend_from_slice(&self.payload_hash);
        input.extend_from_slice(&self.proposer.0.to_le_bytes());
        blake3::hash(&input).as_bytes().to_owned()
    }
}

/// Voto de una réplica sobre un bloque, firmado con Ed25519 (C1: fallback por
/// plataforma; la agregación BLS umbral sustituye la lista de votos en F2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vote {
    /// Hash del bloque votado.
    pub block: [u8; HASH_LEN],
    /// Altura del bloque votado (protección contra votos reciclados).
    pub height: u64,
    /// Votante.
    pub voter: NodeId,
    /// Firma Ed25519 sobre `(block || height)`.
    pub sig: [u8; 64],
}

impl Vote {
    /// Crea un voto firmado con la clave del votante.
    #[must_use]
    pub fn sign(
        block: &[u8; HASH_LEN],
        height: u64,
        voter: NodeId,
        key: &ed25519_dalek::SigningKey,
    ) -> Self {
        let sig = key.sign(&vote_bytes(block, height));
        Self {
            block: *block,
            height,
            voter,
            sig: sig.to_bytes(),
        }
    }

    /// Verifica la firma del voto con la clave pública del votante.
    ///
    /// # Errors
    /// Devuelve [`ConsensusError::BadSignature`] si no verifica.
    pub fn verify(&self, pk: &ed25519_dalek::VerifyingKey) -> Result<(), ConsensusError> {
        let sig = ed25519_dalek::Signature::from_bytes(&self.sig);
        pk.verify_strict(&vote_bytes(&self.block, self.height), &sig)
            .map_err(|_| ConsensusError::BadSignature)
    }
}

fn vote_bytes(block: &[u8; HASH_LEN], height: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(HASH_LEN + 8);
    out.extend_from_slice(b"MOEV-VOTE-1");
    out.extend_from_slice(block);
    out.extend_from_slice(&height.to_le_bytes());
    out
}

/// Bytes firmados de un view-change (T2/iter-19: incluye al firmante).
///
/// La verificación ata identidad + vista + líder. Public: la capa de
/// transporte/verificación externa (tests, nodos) necesita recomputar los
/// bytes exactos para validar `ViewChange.sig`.
#[must_use]
pub fn view_bytes(new_view: u64, next_leader: NodeId, voter: NodeId) -> Vec<u8> {
    let mut out = Vec::with_capacity(28);
    out.extend_from_slice(b"MOEV-VIEW-1");
    out.extend_from_slice(&new_view.to_le_bytes());
    out.extend_from_slice(&next_leader.0.to_le_bytes());
    out.extend_from_slice(&voter.0.to_le_bytes());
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
    /// Bloque bloqueado (hash, altura) tras el primer QC consecutivo.
    pub locked: Option<([u8; HASH_LEN], u64)>,
    /// Altura del último bloque comprometido (o 0 para génesis).
    pub committed_height: u64,
    /// Alturas comprometidas y su bloque (altura → hash); sin bifurcación.
    pub committed: BTreeMap<u64, [u8; HASH_LEN]>,
    /// Último intervalo de checkpoint ya emitido (`committed_height / L`).
    /// Evita que `checkpoint_due()` sea una tautología imposible (iter-49).
    last_checkpoint_emitted: u64,
    /// Votos pendientes por `(altura, bloque)` para formar QCs.
    ///
    /// Indexar por `(height, block)` evita que un único votante bizantino
    /// contamine el bucket de un bloque honesto con un voto firmado por un
    /// fork a la misma altura (bug de liveness corregido en iter-42).
    pending: BTreeMap<(u64, [u8; HASH_LEN]), Vec<Vote>>,
    /// P1-3 (iter-37): votantes por altura — registro PERSISTENTE que
    /// sobrevive a la formación del QC (el bucket `pending` se vacía y no
    /// veía re-votos). Defensa en profundidad: un honesto nunca vota dos
    /// veces a la misma altura (asunción 1 del ADR-020).
    voted: BTreeMap<u64, BTreeSet<NodeId>>,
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

    /// Procesa una propuesta: valida padre/justificación, la registra y emite
    /// el voto firmado de esta réplica.
    ///
    /// # Errors
    /// Devuelve [`ConsensusError::BadHeight`] si la altura no es la del tip +1,
    /// [`ConsensusError::InvalidProposal`] si el padre no está certificado por
    /// el `high_qc` arrastrado (sin saltar el bloque bloqueado).
    pub fn on_proposal(&mut self, block: &Block) -> Result<Vote, ConsensusError> {
        let tip_height = self.blocks.values().map(|b| b.height).max().unwrap_or(0);
        if block.height != tip_height + 1 || block.height == 0 {
            return Err(ConsensusError::BadHeight);
        }
        if !self.blocks.contains_key(&block.parent) {
            return Err(ConsensusError::InvalidProposal);
        }
        // El bloque debe extender la cadena del high_qc (no bifurcar):
        // P0-1 (iter-37): el padre no puede estar a la ALTURA del bloque
        // certificado (o debajo) sin SER ese bloque — un fork a `qc.height`
        // era aceptado por el check antiguo (`parent.height < qc.height`) y
        // rompía la inmutabilidad del high_qc (un fork a h puede ser ancestro
        // de un bloque a h+1 y obtener QC sin que high_qc lo aprobara).
        // NOTA iter-37: el diff literal de la auditoría usaba `>=`, que
        // también rechaza el AVANCE HONESTO más allá del high_qc (tip sin QC
        // aún — broadcast parcial de ISS-5, paso [5]: R1 con h2 como tip y
        // high_qc=h1 no puede proponer h3). El predicado aplicado es
        // `parent.height <= qc.height && block.parent != qc.block`: rechaza
        // forks a la altura certificada (el ataque del informe) y todo lo
        // que quede DEBAJO (semántica del check antiguo), y admite el avance
        // honesto por encima — la cadena de un bloque a h+1 sólo puede
        // entrar vía on_proposal (fork a h rechazado aquí) o vía
        // insert_block_from_peer (exige QC encadenado; un fork no puede
        // tener QC por la asunción 3 del ADR-020).
        if let Some(qc) = &self.high_qc {
            let mut cur = self
                .blocks
                .get(&block.parent)
                .ok_or(ConsensusError::InvalidProposal)?;
            // P0-1 + iter-42: el padre (o su ancestro en qc.height) debe
            // coincidir con el bloque certificado por high_qc. Si el padre está
            // en <= qc.height y no es qc.block, se rechaza de inmediato; si está
            // por encima (avance honesto sin QC aún, ISS-5 paso [5]), caminamos
            // ancestros hasta qc.height para impedir extender cualquier fork
            // no certificado.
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
        self.blocks.insert(hash, block.clone());
        Ok(Vote::sign(&hash, block.height, self.local, &self.local_key))
    }

    /// Registra un voto; al alcanzar el quórum `2f+1` forma el QC y aplica la
    /// regla de commit configurada (por defecto two-chain HotStuff-2, ADR-021;
    /// one-chain ADR-020 solo bajo opt-in explícito).
    ///
    /// # Errors
    /// Devuelve [`ConsensusError::BadHeight`] si la altura ya está comprometida
    /// (cuando `committed_height > 0`), [`ConsensusError::BadVoter`] si el
    /// votante no está en el comité o ya votó esa altura, y
    /// [`ConsensusError::BadSignature`] si la firma no verifica.
    pub fn on_vote(&mut self, vote: &Vote) -> Result<Option<QC>, ConsensusError> {
        if self.committed_height > 0 && vote.height <= self.committed_height {
            return Err(ConsensusError::BadHeight);
        }
        if !self.committee.contains_key(&vote.voter) {
            return Err(ConsensusError::BadVoter);
        }
        let pk = self.committee[&vote.voter];
        vote.verify(&pk)?;
        // P1-3 (iter-37): registro persistente ANTES del bucket — el voto queda
        // marcado aunque el QC posterior no llegue a formarse. La comprobación
        // del bucket se mantiene como segunda barrera (redundante por diseño).
        if !self
            .voted
            .entry(vote.height)
            .or_default()
            .insert(vote.voter)
        {
            return Err(ConsensusError::BadVoter);
        }
        let key = (vote.height, vote.block);
        let bucket = self.pending.entry(key).or_default();
        if bucket.iter().any(|v| v.voter == vote.voter) {
            return Err(ConsensusError::BadVoter);
        }
        bucket.push(vote.clone());
        if bucket.len() < self.config.quorum() {
            return Ok(None);
        }
        // Quórum alcanzado para (vote.height, vote.block): todos los votos del
        // bucket apuntan al mismo bloque por construcción de la clave.
        let qc = QC {
            block: vote.block,
            height: vote.height,
            votes: bucket.clone(),
        };
        // Descartar cualquier otro bucket residual de esta misma altura.
        self.pending.retain(|&(h, _), _| h != vote.height);
        self.apply_qc_commit(&qc);
        match &self.high_qc {
            Some(current) if current.height >= qc.height => {}
            _ => self.high_qc = Some(qc.clone()),
        }
        Ok(Some(qc))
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
        if parent.height + 1 != block.height {
            return;
        }
        match self.commit_rule {
            CommitRule::OneChain => {
                if parent.height > self.committed_height {
                    self.locked = Some((parent.hash(), parent.height));
                    self.committed.insert(parent.height, parent.hash());
                    self.committed_height = parent.height;
                }
            }
            CommitRule::TwoChain => {
                // HotStuff-2 (Malkhi & Nayak 2023, ePrint 2023/397): lock en parent
                // al ver QC(child); commit en grandparent SOLO si existe QC(parent)
                // consecutivo.
                match self.locked {
                    Some((_, lh)) if lh >= parent.height => {}
                    _ => self.locked = Some((parent.hash(), parent.height)),
                }
                if self.qcs.contains_key(&parent.hash()) {
                    if let Some(grandparent) = self.blocks.get(&parent.parent).cloned() {
                        if grandparent.height + 1 == parent.height
                            && grandparent.height > self.committed_height
                        {
                            self.committed
                                .insert(grandparent.height, grandparent.hash());
                            self.committed_height = grandparent.height;
                        }
                    }
                }
            }
        }
    }

    /// Verifica que un `QC` tenga al menos `2f+1` votos válidos y distintos de
    /// miembros del comité, todos sobre el mismo `(block, height)`.
    fn verify_qc(&self, qc: &QC) -> Result<(), ConsensusError> {
        let mut seen: BTreeSet<NodeId> = BTreeSet::new();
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
        self.verify_qc(qc)?;
        self.apply_qc_commit(qc);
        match &self.high_qc {
            Some(current) if current.height >= qc.height => {}
            _ => self.high_qc = Some(qc.clone()),
        }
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
        // 1. QC con quórum de firmas válidas (misma disciplina que on_qc).
        self.verify_qc(justify)?;
        // 2. encadenado estricto: el bloque EXTENDE el bloque certificado.
        if justify.block != block.parent || justify.height + 1 != block.height {
            return Err(ConsensusError::InvalidProposal);
        }
        // 3. el padre debe existir (génesis o sync anterior del mismo lote).
        if !self.blocks.contains_key(&block.parent) {
            return Err(ConsensusError::InvalidProposal);
        }
        // 4. inserción idempotente.
        let hash = block.hash();
        if self.blocks.contains_key(&hash) {
            return Ok(());
        }
        self.blocks.insert(hash, block.clone());
        // 5. el high_qc avanza si la justificación es más alta.
        self.qcs
            .entry(justify.block)
            .or_insert_with(|| justify.clone());
        match &self.high_qc {
            Some(current) if current.height >= justify.height => {}
            _ => self.high_qc = Some(justify.clone()),
        }
        Ok(())
    }

    /// View-change local por timeout: nueva vista con el `high_qc` arrastrado.
    #[must_use]
    pub fn on_timeout(
        &mut self,
        next_leader: NodeId,
        key: &ed25519_dalek::SigningKey,
    ) -> ViewChange {
        self.view += 1;
        let vc_view = self.view;
        let sig = key
            .sign(&view_bytes(vc_view, next_leader, self.local))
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
    ///
    /// T2/iter-19: el próximo líder ya adoptó la vista aplicando los
    /// `NewView` ajenos — su PROPIO respaldo debe contar para la vista que se
    /// está formando, no para la siguiente (con `on_timeout` el comité rotaba
    /// de líder sin cerrar nunca el quórum: cada `timeout` re-avanzaba la
    /// vista del líder electo antes de que contara su firma).
    #[must_use]
    pub fn sign_new_view(
        &self,
        target_view: u64,
        next_leader: NodeId,
        key: &ed25519_dalek::SigningKey,
    ) -> ViewChange {
        let sig = key
            .sign(&view_bytes(target_view, next_leader, self.local))
            .to_bytes();
        ViewChange {
            new_view: target_view,
            next_leader,
            voter: self.local,
            high_qc: self.high_qc.clone(),
            sig,
        }
    }

    /// Aplica un view-change de otra réplica: VERIFICA la firma contra la
    /// clave pública del firmante declarado (T2/iter-19), monotonicidad de
    /// vistas, quórum y firmas del `high_qc` si viene presente (iter-46), y
    /// adopción del `high_qc` si es más alto.
    ///
    /// # Errors
    /// Devuelve [`ConsensusError::BadVoter`] si el firmante (o algún votante
    /// de `high_qc`) no está en el comité o vota duplicado,
    /// [`ConsensusError::BadSignature`] si una firma no verifica,
    /// [`ConsensusError::StaleView`] si la vista no avanza y
    /// [`ConsensusError::NoQuorum`] si `high_qc` no alcanza el quórum `2f+1`
    /// o mezcla votos de bloques o alturas distintas.
    pub fn apply_view_change(&mut self, vc: &ViewChange) -> Result<(), ConsensusError> {
        let pk = self
            .committee
            .get(&vc.voter)
            .ok_or(ConsensusError::BadVoter)?;
        let sig = ed25519_dalek::Signature::from_bytes(&vc.sig);
        pk.verify_strict(&view_bytes(vc.new_view, vc.next_leader, vc.voter), &sig)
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
        }
        self.view = vc.new_view;
        if let Some(qc) = &vc.high_qc {
            match &self.high_qc {
                Some(current) if current.height >= qc.height => {}
                _ => self.high_qc = Some(qc.clone()),
            }
        }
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
            .retain(|(h, _), _| *h >= anchor.saturating_sub(1));
        before_blocks.saturating_sub(self.blocks.len())
    }
}
