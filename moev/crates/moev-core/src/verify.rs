//! Sesión especulativa y referencia densa (Fase 1, §3.3 v1.1).
//!
//! Motor: el draft (modelo de 6 bits) propone `k_drafts` tokens por ronda;
//! el master (canónico Int8 con escala declarada S-34) los verifica uno a
//! uno en orden optimista — el token aceptado entra al estado ANTES de la
//! siguiente consulta (bug F1-3 corregido). El comité local re-emite
//! receipts firmados por etapa con las raíces de activaciones del recomputo
//! (uno por etapa y ronda; `recomputo` = rondas).
//!
//! La igualdad bit a bit con `reference_greedy_tokens` es el contrato central
//! de la Fase 1 (propiedad `prop_committee_session`).

#![allow(clippy::module_name_repetitions)]

use crate::committee::LocalCommittee;
use crate::error::CoreError;
use crate::int8::stable_argmax;
use crate::merkle::MerkleTree;
use crate::model::{ModelConfig, TinyModel};
use crate::receipt::{Receipt, RECEIPT_BODY_LEN};

/// Ronda de la sesión: receipts emitidos por cada etapa y tokens aceptados.
#[derive(Debug, Clone)]
pub struct Round {
    /// Etapa de la ronda.
    pub round: u32,
    /// Receipts firmados (uno por etapa).
    pub receipts: Vec<Receipt>,
    /// Tokens aceptados en esta ronda.
    pub accepted: usize,
    /// Borradores propuestos por el draft.
    pub proposed: usize,
}

/// Estadísticas de la sesión.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SessionStats {
    /// Tokens emitidos.
    pub tokens: u32,
    /// Rondas ejecutadas.
    pub rounds: u32,
    /// α: tokens aceptados / borradores propuestos.
    pub alpha: f32,
    /// β: longitud media de aceptación por ronda.
    pub beta: f32,
    /// Recomputos del master (uno por ronda).
    pub recomputo: u32,
}

/// Sesión especulativa sobre un comité local.
#[derive(Debug, Clone)]
pub struct SpeculativeSession {
    /// Identificador de sesión.
    pub session_id: u128,
    /// Comité local (propietario de las claves por etapa).
    pub committee: LocalCommittee,
    /// Modelo master (verificación).
    master: TinyModel,
    /// Modelo draft (propuestas).
    draft: TinyModel,
    /// Estado μ del master.
    state: Vec<f32>,
    /// Tokens emitidos (3 bytes por token, LE del índice de vocabulario).
    tokens: Vec<Vec<u8>>,
    /// Rondas.
    rounds: Vec<Round>,
    /// Borradores por ronda.
    k_drafts: usize,
    /// Cadena de receipts completa de la sesión.
    chain: Vec<Receipt>,
}

impl SpeculativeSession {
    /// Crea la sesión: comité, draft y master de la misma semilla.
    #[must_use]
    pub fn new(
        session_id: u128,
        committee: LocalCommittee,
        draft: TinyModel,
        k_drafts: usize,
        _warmup_rounds: usize,
    ) -> Self {
        // El master se reconstruye de la MISMA semilla que generó el draft
        // (None → pesos canónicos Int8 con escala declarada, S-34). El draft
        // es de 6 bits: solo afecta a α, nunca a la corrección.
        let master = TinyModel::from_seed(&draft.seed, ModelConfig::tiny(), None);
        let mut committee = committee;
        committee.assign_slabs(master.config.layers);
        let state = vec![0.5_f32; master.config.d_model];
        Self {
            session_id,
            committee,
            master,
            draft,
            state,
            tokens: Vec::new(),
            rounds: Vec::new(),
            k_drafts,
            chain: Vec::new(),
        }
    }

    /// Ejecuta rondas hasta emitir al menos `n_tokens`.
    ///
    /// # Errors
    /// Devuelve [`CoreError`] si la cadena de receipts interna se rompe.
    pub fn run_until(&mut self, n_tokens: usize) -> Result<SessionStats, CoreError> {
        while self.tokens.len() < n_tokens {
            self.run_round()?;
        }
        Ok(self.stats())
    }

    /// Una ronda: propone con el draft, verifica con el master en orden
    /// optimista, emite tokens y receipts por etapa.
    ///
    /// # Errors
    /// Devuelve [`CoreError`] si el enlace de la cadena falla (invariante
    /// interna: nunca ocurre en F1).
    pub fn run_round(&mut self) -> Result<SessionStats, CoreError> {
        let round_no = u32::try_from(self.rounds.len())
            .map_err(|_| CoreError::Storage("demasiadas rondas".into()))?;
        let mut state_draft = self.state.clone();
        let mut proposals: Vec<usize> = Vec::with_capacity(self.k_drafts);
        for _ in 0..self.k_drafts {
            let logits = self.draft.forward_logits(&state_draft);
            let idx = stable_argmax(&logits);
            proposals.push(idx);
            state_draft = self.draft.apply_token(&state_draft, idx);
        }
        // iter-66: validar `stages <= layers` ANTES de mutar `self.tokens`
        // (evita estado parcial ante `Err(BadStage)`).
        let stages = self.committee.stages.len();
        if stages > self.master.config.layers {
            return Err(crate::error::CoreError::BadStage(
                stages,
                self.master.config.layers,
            ));
        }
        // verificación optimista: el token aceptado entra al estado ANTES de
        // la siguiente consulta del master (bug F1-3 corregido)
        let mut accepted = 0usize;
        let mut state_master = self.state.clone();
        if proposals.is_empty() {
            // Guard: con `k_drafts == 0`, ejecutar un paso greedy del master
            // para garantizar progreso >= 1 token/ronda y evitar bucle infinito.
            let logits = self.master.forward_logits(&state_master);
            let expected = stable_argmax(&logits);
            state_master = self.master.apply_token(&state_master, expected);
            self.tokens.push(token_bytes(expected));
        }
        for idx in &proposals {
            let logits = self.master.forward_logits(&state_master);
            let expected = stable_argmax(&logits);
            if expected != *idx {
                // BUG F1-4 (T1-A, 128 casos): si el draft falla en la PRIMERA
                // propuesta, antes no se emitía token ni avanzaba el estado →
                // la siguiente ronda repetía la misma divergencia y
                // `run_until` giraba infinito. Fix (patrón especulativo
                // estándar): el master EMITE su token de corrección y el
                // estado avanza → ≥1 token por ronda y trayectoria idéntica
                // al greedy del master.
                state_master = self.master.apply_token(&state_master, expected);
                self.tokens.push(token_bytes(expected));
                break;
            }
            state_master = self.master.apply_token(&state_master, *idx);
            self.tokens.push(token_bytes(*idx));
            accepted += 1;
        }
        // recomputo del master por etapa: receipts con raíces de activaciones
        // iter-63 (P0 fix): encadenar `h` REAL entre etapas (antes cada etapa
        // partía de `state_master.clone()` y falseaba `in_root`).
        let mut prev_hash = self.chain.last().map_or([0_u8; 32], |r| {
            blake3::hash(&r.encode()).as_bytes().to_owned()
        });
        let mut round_receipts = Vec::with_capacity(stages);
        let mut h = state_master.clone();
        let mut in_root = blake3::hash(&serialize_int8(&h, self.master.config.scale))
            .as_bytes()
            .to_owned();
        for s in 0..stages {
            let (from, to) = (
                self.committee.stages[s].from_layer,
                self.committee.stages[s].to_layer,
            );
            for l in from..to {
                h = slab_layer_forward(&self.master, l, &h);
            }
            let out_root = blake3::hash(&serialize_int8(&h, self.master.config.scale))
                .as_bytes()
                .to_owned();
            let receipt = self.committee.issue_receipt(
                s,
                round_no,
                prev_hash,
                in_root,
                out_root,
                u8::try_from(accepted).unwrap_or(u8::MAX),
                u8::try_from(self.k_drafts).unwrap_or(u8::MAX),
            );
            prev_hash = blake3::hash(&receipt.encode()).into();
            in_root = out_root;
            round_receipts.push(receipt);
        }
        // el estado del master avanza SOLO con tokens aceptados (el token
        // rechazado NO entra: la referencia densa tampoco lo aplicaría)
        self.state = state_master;
        let round = Round {
            round: round_no,
            receipts: round_receipts.clone(),
            accepted,
            proposed: proposals.len(),
        };
        self.rounds.push(round);
        self.chain.extend(round_receipts);
        Ok(self.stats())
    }

    /// Verifica la cadena completa de receipts de la sesión (estructura).
    ///
    /// # Errors
    /// Devuelve [`CoreError`] si la estructura se rompe.
    pub fn verify_session_chain(&self) -> Result<(), CoreError> {
        crate::receipt::verify_chain(&self.chain)
    }

    /// ISS-1 (iter-10): emite el [`crate::anchor::ChainAnchor`] de la cadena
    /// actual firmado con la clave de sesión (derivada del seed con
    /// [`crate::anchor::session_anchor_key`]). El pipeline lo almacena junto
    /// a la cadena; toda lectura posterior verifica contra él (truncado de
    /// cola → rechazo).
    #[must_use]
    pub fn issue_anchor(&self, key: &ed25519_dalek::SigningKey) -> crate::anchor::ChainAnchor {
        crate::anchor::ChainAnchor::issue(self.session_id, &self.chain, key)
    }

    /// Igual que [`Self::verify_session_chain`] pero verificando también las
    /// firmas con las claves del comité.
    ///
    /// # Errors
    /// Devuelve [`CoreError`] si estructura o firmas fallan.
    pub fn verify_with_signatures(&self) -> Result<(), CoreError> {
        crate::receipt::verify_chain_with_keys(&self.chain, &self.committee.public_keys())
    }

    /// Tokens emitidos.
    #[must_use]
    pub fn tokens(&self) -> &[Vec<u8>] {
        &self.tokens
    }

    /// Rondas ejecutadas.
    #[must_use]
    pub fn rounds(&self) -> &[Round] {
        &self.rounds
    }

    /// Cadena completa de receipts.
    #[must_use]
    pub fn chain(&self) -> &[Receipt] {
        &self.chain
    }

    /// Estadísticas acumuladas.
    #[must_use]
    pub fn stats(&self) -> SessionStats {
        let accepted: usize = self.rounds.iter().map(|r| r.accepted).sum();
        let proposed: usize = self.rounds.iter().map(|r| r.proposed).sum();
        let rounds = u32::try_from(self.rounds.len()).unwrap_or(u32::MAX);
        #[allow(clippy::cast_precision_loss)]
        let alpha = if proposed == 0 {
            1.0
        } else {
            accepted as f32 / proposed as f32
        };
        #[allow(clippy::cast_precision_loss)]
        let beta = if self.rounds.is_empty() {
            0.0
        } else {
            accepted as f32 / self.rounds.len() as f32
        };
        SessionStats {
            tokens: u32::try_from(self.tokens.len()).unwrap_or(u32::MAX),
            rounds,
            alpha,
            beta,
            recomputo: rounds,
        }
    }

    /// Raíz Merkle del ledger de tokens de la sesión.
    ///
    /// # Errors
    /// Devuelve [`CoreError`] si el ledger está vacío.
    pub fn tokens_root(&self) -> Result<[u8; 32], CoreError> {
        let mut data = Vec::with_capacity(self.tokens.len() * 3);
        for t in &self.tokens {
            data.extend_from_slice(t);
        }
        Ok(MerkleTree::try_from_data(&data)?.root())
    }
}

/// Bytes del token (3 B LE del índice — §3.3: tokens de 3 bytes en `TinyMoE`).
fn token_bytes(idx: usize) -> Vec<u8> {
    let le = u32::try_from(idx).unwrap_or(u32::MAX).to_le_bytes();
    le[..3].to_vec()
}

/// Serialización INT8 del estado μ para las raíces de activaciones (§11.3 y
/// S-34; ADR-014). El f32 crudo NO es portable entre ISAs: la contracción
/// mul+add en FMA (aarch64/NEON) y el orden de acumulación vectorial producen
/// bits distintos del mismo cómputo (medido en iter-21 T1: `x86_64` vs aarch64
/// divergen desde el receipt 000 con serialización cruda). Con la escala FIJA
/// declarada del modelo, la cuantización Int8 es aritmética entera → mismos
/// bytes en cualquier ISA; el paso de cuantización es la tolerancia que el
/// spec declara para hardware heterogéneo.
fn serialize_int8(state: &[f32], scale: f32) -> Vec<u8> {
    let mut out = Vec::with_capacity(state.len());
    for v in state {
        // ADR-014 regla 1: el i8 de quantize_one se escribe como u8 por
        // reinterpretación de bits (offset del especificador Int8) — sign
        // loss INTENCIONAL y idéntico en toda ISA.
        #[allow(clippy::cast_sign_loss)]
        out.push(crate::int8::quantize_one(*v, scale) as u8);
    }
    out
}

/// Forward de una capa compartido con el master (misma función — R-15).
fn slab_layer_forward(master: &TinyModel, layer: usize, input: &[f32]) -> Vec<f32> {
    master.layer_forward(layer, input)
}

/// Referencia densa: `n` tokens greedy del master SIN especulación.
///
/// # Errors
/// Devuelve [`CoreError`] si el modelo no puede generar (vocabulario vacío).
pub fn reference_greedy_tokens(
    model: &TinyModel,
    token_len: usize,
    n: usize,
) -> Result<Vec<Vec<u8>>, CoreError> {
    if token_len != 3 {
        return Err(CoreError::BadLength(3, token_len));
    }
    let mut state = vec![0.5_f32; model.config.d_model];
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let logits = model.forward_logits(&state);
        let idx = stable_argmax(&logits);
        out.push(token_bytes(idx));
        state = model.apply_token(&state, idx);
    }
    Ok(out)
}

/// Longitud de cuerpo de receipt re-exportada para el selftest.
pub const RECEIPT_BODY: usize = RECEIPT_BODY_LEN;
