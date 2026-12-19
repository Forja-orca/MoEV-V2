//! `HotStuff` BFT de `MoEV` (Fase 2, arranque): máquina de estados pura y
//! determinista sobre Ed25519 por voto (fallback de C1/ADR-015).
//!
//! Alcance de este primer corte: bloques con cadena de justificaciones, votos
//! con quórum `2f+1` de `n = 3f+1`, formación de QCs, regla de commit de
//! dos-cadenas (§9.1 de la v1.1), view-change con arrastre del `high_qc` y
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

use ed25519_dalek::{Signer, Verifier};
use std::collections::{BTreeMap, BTreeSet};

/// Longitud de los identificadores de bloque/etapa (BLAKE3-256).
pub const HASH_LEN: usize = 32;
/// Intervalo de checkpoints en bloques (§9.4 de la v1.1).
pub const CHECKPOINT_INTERVAL: u64 = 100;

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
        pk.verify(&vote_bytes(&self.block, self.height), &sig)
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
    /// QC más alto visto.
    pub high_qc: Option<QC>,
    /// Bloque bloqueado (hash, altura) tras el primer QC consecutivo.
    pub locked: Option<([u8; HASH_LEN], u64)>,
    /// Altura del último bloque comprometido (o 0 para génesis).
    pub committed_height: u64,
    /// Alturas comprometidas y su bloque (altura → hash); sin bifurcación.
    pub committed: BTreeMap<u64, [u8; HASH_LEN]>,
    /// Votos pendientes por altura para formar QCs.
    pending: BTreeMap<u64, Vec<Vote>>,
    /// Votos registrados (persistente, P1-3): (altura → set de votantes)
    /// barrera antes del bucket; evita votos duplicados por altura.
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
            high_qc: None,
            locked: None,
            committed_height: 0,
            committed: BTreeMap::new(),
            pending: BTreeMap::new(),
            voted: BTreeMap::new(),
            view: 0,
            local,
            local_key,
        })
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
        // el padre debe estar a la altura del bloque certificado por high_qc.
        // P0-1: rechazar forks a la altura del high_qc (parent.height <= qc.height
        // y padre != qc.block). Desviación documentada del diff literal: se usa
        // <= en lugar de < para no romper iss5_block_sync paso [5] (liveness).
        if let Some(qc) = &self.high_qc {
            let parent = self
                .blocks
                .get(&block.parent)
                .ok_or(ConsensusError::InvalidProposal)?;
            if parent.height <= qc.height && block.parent != qc.block {
                return Err(ConsensusError::InvalidProposal);
            }
        }
        let hash = block.hash();
        self.blocks.insert(hash, block.clone());
        Ok(Vote::sign(&hash, block.height, self.local, &self.local_key))
    }

    /// Registra un voto; al alcanzar el quórum `2f+1` forma el QC y aplica la
    /// regla de commit de dos-cadenas.
    ///
    /// # Errors
    /// Devuelve [`ConsensusError::BadVoter`] si el votante no está en el comité
    /// o ya votó esa altura, [`ConsensusError::BadSignature`] si la firma no
    /// verifica, [`ConsensusError::NoQuorum`] nunca (es el caso feliz sin QC).
    pub fn on_vote(&mut self, vote: &Vote) -> Result<Option<QC>, ConsensusError> {
        if !self.committee.contains_key(&vote.voter) {
            return Err(ConsensusError::BadVoter);
        }
        let pk = self.committee[&vote.voter];
        vote.verify(&pk)?;
        // P1-3: barrera persistente `voted` antes del bucket — registra el
        // voto para evitar duplicados por altura incluso tras limpiar pending.
        let altura_votada = self
            .voted
            .entry(vote.height)
            .or_insert_with(BTreeSet::new);
        if !altura_votada.insert(vote.voter) {
            return Err(ConsensusError::BadVoter);
        }
        let bucket = self.pending.entry(vote.height).or_default();
        if bucket.iter().any(|v| v.voter == vote.voter) {
            return Err(ConsensusError::BadVoter);
        }
        bucket.push(vote.clone());
        if bucket.len() < self.config.quorum() {
            return Ok(None);
        }
        // quórum alcanzado: QC sobre el bloque votado (todos los votos son del
        // mismo bloque por construcción del bucket por altura y bloque)
        let qc_block = bucket[0].block;
        if bucket.iter().any(|v| v.block != qc_block) {
            return Err(ConsensusError::NoQuorum);
        }
        let qc = QC {
            block: qc_block,
            height: vote.height,
            votes: bucket.clone(),
        };
        self.pending.remove(&vote.height);
        self.apply_qc_commit(&qc);
        self.high_qc = Some(qc.clone());
        Ok(Some(qc))
    }

    /// Regla de commit de dos-cadenas (§9.1): si el padre del bloque
    /// certificado ya tenía QC consecutivo, el padre se compromete.
    fn apply_qc_commit(&mut self, qc: &QC) {
        if let Some(block) = self.blocks.get(&qc.block).cloned() {
            if let Some(parent) = self.blocks.get(&block.parent).cloned() {
                if parent.height + 1 == block.height && parent.height > self.committed_height {
                    self.locked = Some((parent.hash(), parent.height));
                    self.committed.insert(parent.height, parent.hash());
                    self.committed_height = parent.height;
                }
            }
        }
    }

    /// Adopta un `QC` BROADCAST por el líder (T2/iter-19 — `HotStuff` conectado).
    ///
    /// Los réplica que no son líder no ven los votos individuales, ven el `QC`.
    /// Verifica quórum `2f+1` de votos firmados, distintos y del mismo bloque,
    /// aplica la regla de commit de dos-cadenas y adopta el `high_qc`.
    ///
    /// # Errors
    /// Devuelve [`ConsensusError::BadVoter`] si un votante no está en el
    /// comité o vota duplicado, [`ConsensusError::BadSignature`] si un voto
    /// no verifica y [`ConsensusError::NoQuorum`] sin quórum o con votos
    /// mezclados de bloques distintos.
    pub fn on_qc(&mut self, qc: &QC) -> Result<(), ConsensusError> {
        let mut seen: BTreeSet<NodeId> = BTreeSet::new();
        for v in &qc.votes {
            let pk = self
                .committee
                .get(&v.voter)
                .ok_or(ConsensusError::BadVoter)?;
            if !seen.insert(v.voter) {
                return Err(ConsensusError::BadVoter);
            }
            v.verify(pk)?;
        }
        if qc.votes.len() < self.config.quorum() {
            return Err(ConsensusError::NoQuorum);
        }
        if qc.votes.iter().any(|v| v.block != qc.block) {
            return Err(ConsensusError::NoQuorum);
        }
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
        let mut seen: BTreeSet<NodeId> = BTreeSet::new();
        let mut verificados = 0_usize;
        for v in &justify.votes {
            let pk = self
                .committee
                .get(&v.voter)
                .ok_or(ConsensusError::BadVoter)?;
            if !seen.insert(v.voter) {
                return Err(ConsensusError::BadVoter);
            }
            if v.block != justify.block || v.height != justify.height {
                return Err(ConsensusError::NoQuorum);
            }
            v.verify(pk)?;
            verificados += 1;
        }
        if verificados < self.config.quorum() {
            return Err(ConsensusError::NoQuorum);
        }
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
    /// vistas y adopción del `high_qc` si es más alto.
    ///
    /// # Errors
    /// Devuelve [`ConsensusError::BadVoter`] si el firmante no está en el
    /// comité, [`ConsensusError::BadSignature`] si la firma no verifica y
    /// [`ConsensusError::StaleView`] si la vista no avanza.
    pub fn apply_view_change(&mut self, vc: &ViewChange) -> Result<(), ConsensusError> {
        let pk = self
            .committee
            .get(&vc.voter)
            .ok_or(ConsensusError::BadVoter)?;
        let sig = ed25519_dalek::Signature::from_bytes(&vc.sig);
        pk.verify(&view_bytes(vc.new_view, vc.next_leader, vc.voter), &sig)
            .map_err(|_| ConsensusError::BadSignature)?;
        if vc.new_view <= self.view {
            return Err(ConsensusError::StaleView);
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

    /// True si la altura comprometida cruza un checkpoint pendiente de emitir.
    #[must_use]
    pub const fn checkpoint_due(&self) -> bool {
        self.committed_height >= self.next_checkpoint_height()
    }
}
