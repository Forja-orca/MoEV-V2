//! Comité local de verificación (fixture de Fase 1, §5.2 v1.1).
//!
//! En Fase 1 el comité es LOCAL: `k` etapas con claves Ed25519 derivadas
//! deterministicamente de la semilla de sesión (`"stage-key:" || seed || s`),
//! cada una responsable de un slab de capas del master. En Fase 2 las etapas
//! pasan a nodos remotos con el mismo contrato de receipts.

#![allow(clippy::module_name_repetitions)]

use crate::credit::HardwareClass;
use crate::platform::sim::SimClock;
use ed25519_dalek::SigningKey;
use std::collections::{BTreeMap, BTreeSet};

/// Candidato elegible para formar un comité homogéneo por clase (`iter-58a`, `ADR-024 §5`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommitteeCandidate {
    /// Identificador único del nodo.
    pub node_id: u64,
    /// Clase de hardware/backend del nodo (determina compatibilidad bit a bit).
    pub hw_class: HardwareClass,
    /// Puntuación de selección (`score` entero; mayor es mejor).
    pub score: u32,
}

/// Etapa del comité: clave, `node_id` real (si procede), slab de capas y reloj compartido.
#[derive(Debug, Clone)]
pub struct StageCommittee {
    /// Índice de etapa (0..k).
    pub stage: u16,
    /// Identificador de nodo asignado a la etapa (`iter-59a`).
    pub node_id: u64,
    /// Primera capa del slab (inclusiva).
    pub from_layer: usize,
    /// Última capa del slab (exclusiva).
    pub to_layer: usize,
    /// Clave de firma de la etapa (derivada de la semilla).
    pub key: SigningKey,
}

/// Comité local de `k` etapas homogéneas por [`HardwareClass`].
#[derive(Debug, Clone)]
pub struct LocalCommittee {
    /// Etapas en orden.
    pub stages: Vec<StageCommittee>,
    /// Identificador de sesión.
    pub session_id: u128,
    /// Reloj simulado compartido.
    pub clock: SimClock,
    /// Clase de hardware homogénea asignada al comité (`ADR-024 §5`, `iter-58a`).
    hw_class: HardwareClass,
}

impl LocalCommittee {
    /// Crea el comité con claves derivadas de la semilla (default CPU
    /// [`HardwareClass::Worker8GB`] por compatibilidad con fixtures previos).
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
        Self::new_for_class(
            seed,
            session_id,
            k,
            stage_base,
            clock,
            HardwareClass::Worker8GB,
        )
    }

    /// Crea un comité ligado explícitamente a una única [`HardwareClass`]
    /// (`iter-58a`, `ADR-024 §5`).
    ///
    /// # Errors
    /// Devuelve [`CoreError::BadStage`] si `k == 0`.
    pub fn new_for_class(
        seed: &[u8],
        session_id: u128,
        k: usize,
        stage_base: u32,
        clock: SimClock,
        hw_class: HardwareClass,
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
                    node_id: 0xA11CE,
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
            hw_class,
        })
    }

    /// Clase de hardware homogénea de este comité.
    #[must_use]
    pub const fn hw_class(&self) -> HardwareClass {
        self.hw_class
    }

    /// Valida de forma *fail-closed* que una lista de clases sea no vacía y
    /// 100 % homogénea (impide mezclar `CPU` y `GPU` en verificación bit a bit).
    ///
    /// # Errors
    /// Devuelve [`CoreError::HeterogeneousCommittee`] si la lista está vacía o
    /// contiene más de una [`HardwareClass`].
    pub fn verify_homogeneous_roster(
        classes: &[HardwareClass],
    ) -> Result<HardwareClass, CoreError> {
        let Some(&first) = classes.first() else {
            return Err(CoreError::HeterogeneousCommittee(
                "roster vacío: se requiere al menos 1 nodo".into(),
            ));
        };
        if let Some(&other) = classes.iter().find(|&&c| c != first) {
            return Err(CoreError::HeterogeneousCommittee(format!(
                "mezcla de clases incompatibles: {} y {} (ADR-024 §5)",
                first.as_str(),
                other.as_str()
            )));
        }
        Ok(first)
    }

    /// Opción A (`iter-58a`): forma un comité **estrictamente homogéneo** de
    /// tamaño `k` filtrando candidatos por [`HardwareClass`].
    ///
    /// - Si `requested` es `Some(c)`, solo considera nodos de clase `c`.
    /// - Si `requested` es `None`, elige de forma determinista la clase con
    ///   al menos `k` candidatos que tenga mayor número de nodos (desempate por
    ///   suma de `score` y nombre canónico `as_str()`).
    /// - Dentro de la clase elegida selecciona los `k` mejores `node_id`
    ///   (desempate por `node_id` ascendente).
    /// - **Fail-closed**: si hay `node_id` duplicados o ninguna clase alcanza
    ///   `k` nodos, devuelve error en lugar de mezclar clases distintas.
    ///
    /// # Errors
    /// [`CoreError::BadStage`] si `k == 0`;
    /// [`CoreError::HeterogeneousCommittee`] si existen duplicados o ninguna
    /// clase homogénea cubre `k`.
    pub fn for_class(
        seed: &[u8],
        session_id: u128,
        candidates: &[CommitteeCandidate],
        k: usize,
        stage_base: u32,
        clock: SimClock,
        requested: Option<HardwareClass>,
    ) -> Result<(Self, Vec<u64>), CoreError> {
        if k == 0 {
            return Err(CoreError::BadStage(0, 0));
        }
        let mut seen_ids = BTreeSet::new();
        let mut by_class: BTreeMap<&'static str, (HardwareClass, Vec<CommitteeCandidate>)> =
            BTreeMap::new();
        for &cand in candidates {
            if !seen_ids.insert(cand.node_id) {
                return Err(CoreError::HeterogeneousCommittee(format!(
                    "node_id duplicado en candidatos: {}",
                    cand.node_id
                )));
            }
            if requested.is_none_or(|req| req == cand.hw_class) {
                by_class
                    .entry(cand.hw_class.as_str())
                    .or_insert_with(|| (cand.hw_class, Vec::new()))
                    .1
                    .push(cand);
            }
        }
        let chosen = by_class
            .into_iter()
            .filter(|(_, (_, list))| list.len() >= k)
            .max_by(|(name_a, (_, list_a)), (name_b, (_, list_b))| {
                let sum_a: u64 = list_a.iter().map(|c| u64::from(c.score)).sum();
                let sum_b: u64 = list_b.iter().map(|c| u64::from(c.score)).sum();
                list_a
                    .len()
                    .cmp(&list_b.len())
                    .then_with(|| sum_a.cmp(&sum_b))
                    .then_with(|| name_b.cmp(name_a))
            });
        let Some((_, (hw_class, mut list))) = chosen else {
            let detail = requested.map_or_else(
                || format!("ninguna clase homogénea dispone de {k} nodos"),
                |req| {
                    format!(
                        "clase solicitada '{}' sin {k} nodos disponibles",
                        req.as_str()
                    )
                },
            );
            return Err(CoreError::HeterogeneousCommittee(detail));
        };
        list.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.node_id.cmp(&b.node_id))
        });
        let selected_ids: Vec<u64> = list.into_iter().take(k).map(|c| c.node_id).collect();
        let mut committee = Self::new_for_class(seed, session_id, k, stage_base, clock, hw_class)?;
        for (stage, &nid) in committee.stages.iter_mut().zip(selected_ids.iter()) {
            stage.node_id = nid;
        }
        Ok((committee, selected_ids))
    }

    /// Claves públicas de las etapas (para `verify_chain_with_keys`).
    #[must_use]
    pub fn public_keys(&self) -> Vec<ed25519_dalek::VerifyingKey> {
        self.stages.iter().map(|s| s.key.verifying_key()).collect()
    }

    /// Asigna slabs de capas a las etapas (reparto equilibrado sin etapas
    /// vacías cuando `stages.len() <= total_layers`).
    pub fn assign_slabs(&mut self, total_layers: usize) {
        let k = self.stages.len();
        if k == 0 {
            return;
        }
        let base = total_layers / k;
        let rem = total_layers % k;
        let mut cur = 0usize;
        for (i, stage) in self.stages.iter_mut().enumerate() {
            let take = base + usize::from(i < rem);
            stage.from_layer = cur;
            cur = cur.saturating_add(take).min(total_layers);
            stage.to_layer = cur;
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
            s.node_id,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(node_id: u64, hw_class: HardwareClass, score: u32) -> CommitteeCandidate {
        CommitteeCandidate {
            node_id,
            hw_class,
            score,
        }
    }

    #[test]
    fn committee_for_class_selects_homogeneous_gpu_or_cpu() {
        let pool = [
            cand(1, HardwareClass::Worker8GB, 800),
            cand(2, HardwareClass::Worker8GB, 900),
            cand(10, HardwareClass::GpuT4, 950),
            cand(11, HardwareClass::GpuT4, 960),
        ];
        // Con requested = None, ambos tienen 2 nodos: gana GpuT4 por mayor suma de score.
        let (com_auto, ids_auto) =
            LocalCommittee::for_class(b"s58", 1, &pool, 2, 0, SimClock::new(), None).expect("auto");
        assert_eq!(com_auto.hw_class(), HardwareClass::GpuT4);
        assert_eq!(ids_auto, vec![11, 10]);

        // Solicitando explícitamente Worker8GB, solo entran nodos CPU.
        let (com_cpu, ids_cpu) = LocalCommittee::for_class(
            b"s58",
            2,
            &pool,
            2,
            0,
            SimClock::new(),
            Some(HardwareClass::Worker8GB),
        )
        .expect("cpu");
        assert_eq!(com_cpu.hw_class(), HardwareClass::Worker8GB);
        assert_eq!(ids_cpu, vec![2, 1]);
    }

    #[test]
    fn committee_rejects_mixed_cpu_gpu_roster_58d() {
        let pool = [
            cand(1, HardwareClass::Worker8GB, 900),
            cand(2, HardwareClass::Worker8GB, 850),
            cand(3, HardwareClass::GpuT4, 950),
            cand(4, HardwareClass::GpuT4, 940),
        ];
        // 2 CPU + 2 GPU pidiendo k=4 -> JAMÁS debe mezclar clases.
        let err = LocalCommittee::for_class(b"s58d", 3, &pool, 4, 0, SimClock::new(), None)
            .expect_err("mixto debe rechazarse");
        assert!(matches!(err, CoreError::HeterogeneousCommittee(_)));

        // Validación directa de roster heterogéneo.
        assert!(matches!(
            LocalCommittee::verify_homogeneous_roster(&[
                HardwareClass::Worker8GB,
                HardwareClass::GpuT4
            ]),
            Err(CoreError::HeterogeneousCommittee(_))
        ));
        assert!(matches!(
            LocalCommittee::verify_homogeneous_roster(&[]),
            Err(CoreError::HeterogeneousCommittee(_))
        ));
        assert_eq!(
            LocalCommittee::verify_homogeneous_roster(&[
                HardwareClass::GpuT4,
                HardwareClass::GpuT4
            ]),
            Ok(HardwareClass::GpuT4)
        );
    }

    #[test]
    fn committee_rejects_duplicate_node_ids_and_k_zero() {
        let dup = [
            cand(7, HardwareClass::GpuT4, 900),
            cand(7, HardwareClass::GpuT4, 800),
        ];
        assert!(matches!(
            LocalCommittee::for_class(b"dup", 4, &dup, 1, 0, SimClock::new(), None),
            Err(CoreError::HeterogeneousCommittee(_))
        ));
        assert!(matches!(
            LocalCommittee::for_class(b"k0", 5, &dup[..1], 0, 0, SimClock::new(), None),
            Err(CoreError::BadStage(0, 0))
        ));
    }

    #[test]
    fn single_node_and_default_cpu_backwards_compat() {
        let com_default =
            LocalCommittee::new(b"def", 6, 1, 0, SimClock::new()).expect("default single");
        assert_eq!(com_default.hw_class(), HardwareClass::Worker8GB);
        let (com_single, ids) = LocalCommittee::for_class(
            b"one",
            7,
            &[cand(42, HardwareClass::GpuT4, 1000)],
            1,
            0,
            SimClock::new(),
            Some(HardwareClass::GpuT4),
        )
        .expect("single t4");
        assert_eq!(com_single.hw_class(), HardwareClass::GpuT4);
        assert_eq!(ids, vec![42]);
    }
}
