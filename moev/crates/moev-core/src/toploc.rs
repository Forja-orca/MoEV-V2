//! Compromisos compactos top-k de activaciones (`TOPLOC`, `arXiv:2501.16007`).
//!
//! Verificación tolerante entre hardware heterogéneo (`CPU↔GPU`, `iter-57e`).
//! Complementa (no sustituye) el determinismo bit a bit intra-clase: captura
//! los `k` índices de mayor magnitud junto a su exponente y mantisa
//! cuantizada (`i8`/`u8`), rechazando modelos o prompts distintos y tolerando
//! deriva menor FP16/MMQ.

#![forbid(unsafe_code)]

use blake3::Hasher;

/// Número de picos top-k por defecto (compromiso compacidad / discriminación).
pub const TOPLOC_DEFAULT_K: usize = 16;
/// Dominio de hash canónico de una huella `TOPLOC`.
pub const TOPLOC_DOMAIN: &[u8] = b"MOEV-TOPLOC-1";

/// Un elemento top-k extraído de un vector de activaciones `f32`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TopLocEntry {
    /// Índice original de la activación.
    pub index: u32,
    /// Signo (1 si negativo, 0 si positivo).
    pub sign: u8,
    /// Exponente IEEE-754 sesgado (`(bits >> 23) & 0xFF`).
    pub exp: u8,
    /// 8 bits superiores de la mantisa (`(bits >> 15) & 0xFF`).
    pub mantissa_hi: u8,
}

/// Huella compacta `TOPLOC` de una activación o paso de verificación.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopLocProof {
    /// Número de elementos originales evaluados.
    pub dim: u32,
    /// Entradas top-k ordenadas por magnitud descendente (empate por índice ASC).
    pub entries: Vec<TopLocEntry>,
    /// Compromiso `BLAKE3` con dominio `MOEV-TOPLOC-1`.
    pub digest: [u8; 32],
}

/// Política de verificación tolerante para cruces `CPU↔GPU`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TopLocTolerance {
    /// Mínima coincidencia de índices top-k exigida en per-mille (`0..=1_000`).
    pub min_overlap_mille: u32,
    /// Diferencia máxima tolerada en `exp` para índices coincidentes.
    pub max_exp_delta: u8,
    /// Diferencia máxima tolerada en `mantissa_hi` si `exp` coincide.
    pub max_mantissa_delta: u8,
}

impl Default for TopLocTolerance {
    fn default() -> Self {
        Self {
            min_overlap_mille: 750,
            max_exp_delta: 0,
            max_mantissa_delta: 8,
        }
    }
}

/// Resultado de comparar una prueba esperada contra la reportada por un worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TopLocVerification {
    pub accepted: bool,
    pub matched_indices: usize,
    pub total_compared: usize,
    pub overlap_mille: u32,
}

fn entry_from(index: u32, value: f32) -> TopLocEntry {
    let bits = value.to_bits();
    TopLocEntry {
        index,
        sign: u8::try_from(bits >> 31).unwrap_or(0),
        exp: u8::try_from((bits >> 23) & 0xFF).unwrap_or(0),
        mantissa_hi: u8::try_from((bits >> 15) & 0xFF).unwrap_or(0),
    }
}

fn compute_digest(dim: u32, entries: &[TopLocEntry]) -> [u8; 32] {
    let mut h = Hasher::new();
    h.update(TOPLOC_DOMAIN);
    h.update(&dim.to_le_bytes());
    let len = u32::try_from(entries.len()).unwrap_or(u32::MAX);
    h.update(&len.to_le_bytes());
    for e in entries {
        h.update(&e.index.to_le_bytes());
        h.update(&[e.sign, e.exp, e.mantissa_hi]);
    }
    *h.finalize().as_bytes()
}

/// Extrae una huella `TOPLOC` de los `k` valores finitos de mayor magnitud.
#[must_use]
pub fn extract_toploc(values: &[f32], k: usize) -> TopLocProof {
    let mut ranked: Vec<(u32, f32)> = values
        .iter()
        .enumerate()
        .filter(|(_, v)| v.is_finite())
        .filter_map(|(i, v)| u32::try_from(i).ok().map(|idx| (idx, *v)))
        .collect();
    ranked.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()).then(a.0.cmp(&b.0)));
    ranked.truncate(k.min(ranked.len()));
    let entries: Vec<TopLocEntry> = ranked.into_iter().map(|(i, v)| entry_from(i, v)).collect();
    let dim = u32::try_from(values.len()).unwrap_or(u32::MAX);
    let digest = compute_digest(dim, &entries);
    TopLocProof {
        dim,
        entries,
        digest,
    }
}

/// Verifica integridad de digest y compatibilidad tolerante entre dos huellas.
#[must_use]
pub fn verify_toploc(
    expected: &TopLocProof,
    candidate: &TopLocProof,
    tol: TopLocTolerance,
) -> TopLocVerification {
    let bad = TopLocVerification {
        accepted: false,
        matched_indices: 0,
        total_compared: expected.entries.len(),
        overlap_mille: 0,
    };
    if expected.dim != candidate.dim
        || expected.entries.is_empty()
        || compute_digest(expected.dim, &expected.entries) != expected.digest
        || compute_digest(candidate.dim, &candidate.entries) != candidate.digest
    {
        return bad;
    }
    let mut matched = 0_usize;
    for e in &expected.entries {
        let Some(c) = candidate.entries.iter().find(|x| x.index == e.index) else {
            continue;
        };
        let exp_delta = e.exp.abs_diff(c.exp);
        let sign_ok = e.sign == c.sign;
        let mant_ok =
            exp_delta > 0 || e.mantissa_hi.abs_diff(c.mantissa_hi) <= tol.max_mantissa_delta;
        if sign_ok && exp_delta <= tol.max_exp_delta && mant_ok {
            matched += 1;
        }
    }
    let total = expected.entries.len();
    let overlap_mille = u32::try_from(
        u128::try_from(matched).unwrap_or(0) * 1_000 / u128::try_from(total).unwrap_or(1),
    )
    .unwrap_or(0);
    TopLocVerification {
        accepted: overlap_mille >= tol.min_overlap_mille,
        matched_indices: matched,
        total_compared: total,
        overlap_mille,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toploc_tolera_deriva_fp_menor_y_rechaza_modelo_distinto() {
        let mut base = vec![0.01_f32; 128];
        let mut drifted = base.clone();
        let mut wrong = base.clone();
        for i in 0..16_u8 {
            let idx = usize::from(i);
            let fi = f32::from(i);
            base[idx * 5] = (fi + 1.0) * 1.5;
            drifted[idx * 5] = base[idx * 5] * 1.005; // deriva FP menor (~0.5 %)
            wrong[(idx * 5 + 2) % 128] = -(fi + 1.0) * 2.0; // otro modelo/prompt
        }
        let p_base = extract_toploc(&base, TOPLOC_DEFAULT_K);
        let p_drift = extract_toploc(&drifted, TOPLOC_DEFAULT_K);
        let p_wrong = extract_toploc(&wrong, TOPLOC_DEFAULT_K);

        let v_ok = verify_toploc(&p_base, &p_drift, TopLocTolerance::default());
        assert!(v_ok.accepted, "deriva menor FP debe aceptarse: {v_ok:?}");

        let v_bad = verify_toploc(&p_base, &p_wrong, TopLocTolerance::default());
        assert!(!v_bad.accepted, "modelo/prompt distinto debe rechazarse");

        let mut tampered = p_drift;
        tampered.entries[0].mantissa_hi ^= 0x01;
        assert!(!verify_toploc(&p_base, &tampered, TopLocTolerance::default()).accepted);
    }
}
