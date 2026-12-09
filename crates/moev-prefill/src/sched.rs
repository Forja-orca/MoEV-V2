//! Scheduler del `PPD`: asignación de chunks a nodos por goodput (LPT).
//!
//! Sigue la disciplina de [DistServe] (goodput como métrica de asignación)
//! y [Parallax] (scheduler de dos fases para redes descentralizadas): en
//! esta fase el scheduler asigna cada chunk al nodo de MENOR carga estimada
//! entre los que ya participan, con orden `LPT` (Longest Processing Time
//! primero) sobre el coste del chunk — el chunk tardío tiene más contexto
//! acumulado y por tanto más FLOPs de atención. El resultado es
//! determinista (empates → nodo de menor id) para reproducibilidad del
//! benchmark.
//!
//! [DistServe]: https://arxiv.org/abs/2401.09670
//! [Parallax]: https://arxiv.org/abs/2509.26182

/// Clase de nodo voluntario (hardware heterogéneo, mandato C1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeClass {
    /// GPU potente: ~80 TFLOPS y enlace ~10 Gbps (nodos con buen cómputo).
    GpuHigh,
    /// GPU media / portátil: ~40 TFLOPS y enlace ~1 Gbps.
    GpuMid,
    /// CPU / mini-PC: ~0,8 TFLOPS y enlace ~100 Mbps.
    Cpu,
}

impl NodeClass {
    /// FLOPS de cómputo del nodo (prefill, bf16 realista de clase).
    #[must_use]
    pub const fn flops(self) -> f64 {
        match self {
            Self::GpuHigh => 80.0e12,
            Self::GpuMid => 40.0e12,
            Self::Cpu => 0.8e12,
        }
    }

    /// Ancho de banda del enlace (bytes/s).
    #[must_use]
    pub const fn bandwidth_bps(self) -> f64 {
        match self {
            Self::GpuHigh => 10.0e9,
            Self::GpuMid => 1.0e9,
            Self::Cpu => 100.0e6,
        }
    }

    /// Etiqueta para logs y JSON del benchmark.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::GpuHigh => "gpu-high",
            Self::GpuMid => "gpu-mid",
            Self::Cpu => "cpu",
        }
    }
}

/// Un nodo del pool voluntario.
#[derive(Debug, Clone, Copy)]
pub struct NodeSpec {
    /// Identificador del nodo (estable por semilla).
    pub id: u32,
    /// Clase de hardware (flops/bw derivan de la clase).
    pub class: NodeClass,
}

/// Asignación heterogénea: por cada chunk, el id del nodo asignado.
///
/// Greedy determinista para pools heterogéneos: chunks ordenados por FLOPs
/// descendente; cada chunk va al nodo que minimiza `carga/flops` (equivalente
/// a minimizar el tiempo de finalización estimado para ese chunk). Empates →
/// menor id. Invariante (probado): cada chunk asignado exactamente una vez.
#[must_use]
pub fn assign_het(chunk_flops: &[f64], nodes: &[NodeSpec]) -> Vec<Option<u32>> {
    if nodes.is_empty() {
        return vec![None; chunk_flops.len()];
    }
    let mut order: Vec<usize> = (0..chunk_flops.len()).collect();
    order.sort_by(|a, b| {
        chunk_flops[*b]
            .partial_cmp(&chunk_flops[*a])
            .unwrap_or(std::cmp::Ordering::Equal)
            .then((*a).cmp(b))
    });
    let mut loads = vec![0.0_f64; nodes.len()];
    let mut out = vec![None; chunk_flops.len()];
    for &ci in &order {
        let best = loads
            .iter()
            .enumerate()
            .min_by(|(ia, la), (ib, lb)| {
                let ta = *la / nodes[*ia].class.flops().max(1.0);
                let tb = *lb / nodes[*ib].class.flops().max(1.0);
                ta.partial_cmp(&tb)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    // desempate por VELOCIDAD: con cargas a cero el chunk
                    // más pesado debe ir al nodo MÁS RÁPIDO (bug v1.2-1
                    // detectado por el benchmark: era por id y mandaba
                    // chunks a nodos CPU con GPUs libres)
                    .then(
                        nodes[*ib]
                            .class
                            .flops()
                            .partial_cmp(&nodes[*ia].class.flops())
                            .unwrap_or(std::cmp::Ordering::Equal),
                    )
                    .then(ia.cmp(ib))
            })
            .map_or(0, |(i, _)| i);
        loads[best] += chunk_flops[ci].max(0.0);
        out[ci] = Some(nodes[best].id);
    }
    out
}

/// Asignación LPT homogénea (todos los nodos a la misma velocidad): por cada
/// chunk, el id del nodo asignado.
///
/// Invariante (probado): todo chunk recibe exactamente un nodo y cada nodo
/// solo se asigna si existe en `nodes`.
#[must_use]
pub fn assign_lpt(chunk_costs: &[f64], nodes: &[NodeSpec]) -> Vec<Option<u32>> {
    if nodes.is_empty() {
        return vec![None; chunk_costs.len()];
    }
    // orden LPT: índices de chunks por coste descendente (estable en empates
    // por índice: sort_by con comparación determinista)
    let mut order: Vec<usize> = (0..chunk_costs.len()).collect();
    order.sort_by(|a, b| {
        chunk_costs[*b]
            .partial_cmp(&chunk_costs[*a])
            .unwrap_or(std::cmp::Ordering::Equal)
            .then((*a).cmp(b))
    });
    let mut loads = vec![0.0_f64; nodes.len()];
    let mut out = vec![None; chunk_costs.len()];
    for &ci in &order {
        // nodo de menor carga acumulada (empates → menor índice, y por el
        // orden de construcción, menor id) — determinista
        let best = loads
            .iter()
            .enumerate()
            .min_by(|(ia, la), (ib, lb)| {
                la.partial_cmp(lb)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(ia.cmp(ib))
            })
            .map_or(0, |(i, _)| i);
        loads[best] += chunk_costs[ci].max(0.0);
        out[ci] = Some(nodes[best].id);
    }
    out
}
