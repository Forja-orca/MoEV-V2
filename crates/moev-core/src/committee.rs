//! Comité local de verificación (fixture de Fase 1, §5.2 v1.1).
//!
//! En Fase 1 el comité es LOCAL: `k` etapas con claves Ed25519 derivadas
//! deterministicamente de la semilla de sesión (`"stage-key:" || seed || s`),
//! cada una responsable de un slab de capas del master. En Fase 2 las etapas
//! pasan a nodos remotos con el mismo contrato de receipts.

#![allow(clippy::module_name_repetitions)]

use crate::platform::sim::SimClock;
use ed25519_dalek::SigningKey;

/// Etapa del comité: clave, slab de capas y reloj compartido.
#[derive(Debug, Clone)]
pub struct StageCommittee {
    /// Índice de etapa (0..k).
    pub stage: u16,
    /// Primera capa del slab (inclusiva).
    pub from_layer: usize,
    /// Última capa del slab (exclusiva).
    pub to_layer: usize,
    /// Clave de firma de la etapa (derivada de la semilla).
    pub key: SigningKey,
}

/// Comité local de `k` etapas.
#[derive(Debug, Clone)]
pub struct LocalCommittee {
    /// Etapas en orden.
    pub stages: Vec<StageCommittee>,
    /// Identificador de sesión.
    pub session_id: u128,
    /// Reloj simulado compartido.
    pub clock: SimClock,
}

impl LocalCommittee {
    /// Crea el comité con claves derivadas de la semilla.
    ///
    /// # Errors
    /// Devuelve [`CoreError::BadStage`] si `k == 0`.
    pub fn new(
        seed: &[u8],
        session_id: u128,
        k: usize,
        stage_base: u32,
        clock: SimClock,
    ) -> Result<Self, CoreError> {
        if k == 0 {
            return Err(CoreError::BadStage(0, 0));
        }
        let stages = (0..k)
            .map(|s| {
                let mut input = Vec::with_capacity(seed.len() + 16);
                input.extend_from_slice(b"stage-key:");
                input.extend_from_slice(seed);
                // s < k (k en u8): el cast no pierde rango real (R-16: justificado)
                #[allow(clippy::cast_possible_truncation)]
                input.extend_from_slice(&u64::from(stage_base + s as u32).to_le_bytes());
                let key = SigningKey::from_bytes(blake3::hash(&input).as_bytes());
                StageCommittee {
                    stage: u16::try_from(s).unwrap_or(0),
                    from_layer: 0,
                    to_layer: 0,
                    key,
                }
            })
            .collect();
        Ok(Self {
            stages,
            session_id,
            clock,
        })
    }

    /// Claves públicas de las etapas (para `verify_chain_with_keys`).
    #[must_use]
    pub fn public_keys(&self) -> Vec<ed25519_dalek::VerifyingKey> {
        self.stages.iter().map(|s| s.key.verifying_key()).collect()
    }

    /// Asigna slabs de capas a las etapas (reparto equilibrado).
    pub fn assign_slabs(&mut self, total_layers: usize) {
        let per = total_layers.div_ceil(self.stages.len());
        for (i, stage) in self.stages.iter_mut().enumerate() {
            stage.from_layer = i * per;
            stage.to_layer = ((i + 1) * per).min(total_layers);
        }
    }

    /// Firma y añade el receipt de una etapa a la cadena (enlace prev→siguiente).
    #[must_use]
    // Los 8 parámetros SON los campos del receipt §5.3: la firma no se puede
    // agrupar sin romper la trazabilidad campo a campo (R-16: justificado)
    #[allow(clippy::too_many_arguments)]
    pub fn issue_receipt(
        &self,
        stage: usize,
        round: u32,
        prev_hash: [u8; 32],
        in_root: [u8; 32],
        out_root: [u8; 32],
        slots: u8,
        drafts: u8,
    ) -> crate::receipt::Receipt {
        let s = &self.stages[stage];
        let mut receipt = crate::receipt::Receipt::new(
            0xA11CE,
            round,
            s.stage,
            prev_hash,
            in_root,
            out_root,
            slots,
            drafts,
            self.clock.now_ms(),
        );
        receipt.sign_with(&s.key);
        receipt
    }
}

use crate::error::CoreError;
