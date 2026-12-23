//! Compromisos compactos top-k de activaciones (`TOPLOC`, `arXiv:2501.16007`).
//!
//! Verificación tolerante entre hardware heterogéneo (`CPU↔GPU`, `iter-57e`,
//! endurecido en `PR-K` / `iter-68`):
//! - [`TopLocProof`] (`MOEV-TOPLOC-1`): extracción `O(n + k log k)` vía
//!   `select_nth_unstable_by`, normalización `-0.0 → +0.0`, rechazo de índices
//!   duplicados, tope [`MAX_TOPLOC_K`] y tolerancia real en frontera de
//!   exponente (`exp_delta > 0` ya no hace cortocircuito en `mant_ok`).
//! - [`TopLocPolyProof`] (`TPLC1`): interpolación polinómica de Lagrange exacta
//!   sobre el primo de Mersenne **$p = 2^{31} - 1$** (`2_147_483_647`, que
//!   cubre holgadamente `dim = 151_936` de Qwen2.5 frente al límite `8191`) y
//!   evaluación en tiempo `O(k)` por Horner en aritmética entera pura.

#![forbid(unsafe_code)]

use crate::error::CoreError;
use blake3::Hasher;
use std::collections::BTreeSet;

/// Número de picos top-k por defecto (compromiso compacidad / discriminación).
pub const TOPLOC_DEFAULT_K: usize = 16;
/// Tope estricto de entradas top-k aceptadas por prueba (anti-DoS).
pub const MAX_TOPLOC_K: usize = 256;
/// Primo de Mersenne $p = 2^{31} - 1$ para `TopLocPolyProof` (`PR-K`, `iter-68`).
pub const TOPLOC_PRIME: u64 = 2_147_483_647;
/// Dominio de hash canónico de una huella `TOPLOC`.
pub const TOPLOC_DOMAIN: &[u8] = b"MOEV-TOPLOC-1";
/// Dominio de hash canónico de una prueba polinómica `TPLC1`.
pub const TOPLOC_POLY_DOMAIN: &[u8] = b"MOEV-TOPLOC-POLY-1";
/// Magic binario de [`TopLocPolyProof::encode`].
pub const TOPLOC_POLY_MAGIC: &[u8; 5] = b"TPLC1";

/// Un elemento top-k extraído de un vector de activaciones `f32`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TopLocEntry {
    /// Índice original de la activación.
    pub index: u32,
    /// Signo (1 si negativo, 0 si positivo; `-0.0` se normaliza a `+0.0`).
    pub sign: u8,
    /// Exponente IEEE-754 sesgado (`(bits >> 23) & 0xFF`).
    pub exp: u8,
    /// 8 bits superiores de la mantisa (`(bits >> 15) & 0xFF`).
    pub mantissa_hi: u8,
}

impl TopLocEntry {
    /// Empaqueta `(sign, exp, mantissa_hi)` en 17 bits (`< 2^17 << p`).
    #[must_use]
    pub const fn pack(self) -> u32 {
        ((self.sign as u32 & 1) << 16) | ((self.exp as u32) << 8) | (self.mantissa_hi as u32)
    }

    /// Desempaqueta 17 bits en `(sign, exp, mantissa_hi)`.
    #[must_use]
    pub const fn unpack(packed: u32) -> (u8, u8, u8) {
        let sign = ((packed >> 16) & 1) as u8;
        let exp = ((packed >> 8) & 0xFF) as u8;
        let mant = (packed & 0xFF) as u8;
        (sign, exp, mant)
    }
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

/// Prueba polinómica `TOPLOC` (`TPLC1`) interpolada sobre $\mathbb{F}_{2^{31}-1}$.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopLocPolyProof {
    /// Dimensión del vector original.
    pub dim: u32,
    /// Coeficientes `[c_0, c_1, ..., c_{k-1}]` tales que `P(index_i) ≡ pack_i (mod p)`.
    pub coeffs: Vec<u32>,
    /// Compromiso `BLAKE3` con dominio `MOEV-TOPLOC-POLY-1`.
    pub digest: [u8; 32],
}

/// Política de verificación tolerante para cruces `CPU↔GPU`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TopLocTolerance {
    /// Mínima coincidencia de índices top-k exigida en per-mille (`0..=1_000`).
    pub min_overlap_mille: u32,
    /// Diferencia máxima tolerada en `exp` para índices coincidentes (`0` o `1` en frontera).
    pub max_exp_delta: u8,
    /// Diferencia máxima tolerada en pasos cuantizados `(exp << 8 | mantissa_hi)`.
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
    // Normaliza -0.0 a +0.0 para evitar falsas divergencias de signo.
    let norm = if value == 0.0 { 0.0_f32 } else { value };
    let bits = norm.to_bits();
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

fn compute_poly_digest(dim: u32, coeffs: &[u32]) -> [u8; 32] {
    let mut h = Hasher::new();
    h.update(TOPLOC_POLY_DOMAIN);
    h.update(&dim.to_le_bytes());
    let len = u32::try_from(coeffs.len()).unwrap_or(u32::MAX);
    h.update(&len.to_le_bytes());
    for &c in coeffs {
        h.update(&c.to_le_bytes());
    }
    *h.finalize().as_bytes()
}

const fn entry_within_tolerance(
    e_sign: u8,
    e_exp: u8,
    e_mant: u8,
    c_sign: u8,
    c_exp: u8,
    c_mant: u8,
    tol: TopLocTolerance,
) -> bool {
    if e_sign != c_sign {
        return false;
    }
    let exp_delta = e_exp.abs_diff(c_exp);
    if exp_delta > tol.max_exp_delta {
        return false;
    }
    // PR-K (iter-68): sin cortocircuito en `exp_delta > 0`. Comparamos la
    // posición lineal `(exp << 8) | mantissa_hi` para aceptar cruces legítimos
    // de potencia de dos (1.999 vs 2.001) y rechazar saltos grandes (1.0 vs 4.0).
    let e_pos = ((e_exp as u16) << 8) | (e_mant as u16);
    let c_pos = ((c_exp as u16) << 8) | (c_mant as u16);
    e_pos.abs_diff(c_pos) <= tol.max_mantissa_delta as u16
}

fn has_valid_unique_entries(entries: &[TopLocEntry]) -> bool {
    if entries.is_empty() || entries.len() > MAX_TOPLOC_K {
        return false;
    }
    let mut seen = BTreeSet::new();
    for e in entries {
        if e.sign > 1 || !seen.insert(e.index) {
            return false;
        }
    }
    true
}

/// Extrae una huella `TOPLOC` de los `k` valores finitos de mayor magnitud
/// usando un heap acotado de tamaño `k` (sin clonar ni ordenar todo el vocabulario
/// en memoria; acotada a [`MAX_TOPLOC_K`]).
#[must_use]
pub fn extract_toploc(values: &[f32], k: usize) -> TopLocProof {
    use std::cmp::Ordering;
    use std::collections::BinaryHeap;

    #[derive(Clone, Copy)]
    struct MinRanked {
        idx: u32,
        val: f32,
    }
    impl PartialEq for MinRanked {
        fn eq(&self, other: &Self) -> bool {
            self.idx == other.idx && self.val.to_bits() == other.val.to_bits()
        }
    }
    impl Eq for MinRanked {}
    // Orden inverso para que `BinaryHeap` actúe como min-heap sobre `(abs desc, idx asc)`:
    // el peor de los top-k queda arriba y se expulsa en O(log k).
    impl Ord for MinRanked {
        fn cmp(&self, other: &Self) -> Ordering {
            other
                .val
                .abs()
                .total_cmp(&self.val.abs())
                .then(self.idx.cmp(&other.idx))
        }
    }
    impl PartialOrd for MinRanked {
        fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
            Some(self.cmp(other))
        }
    }

    let take_k = k.min(MAX_TOPLOC_K);
    let mut heap: BinaryHeap<MinRanked> = BinaryHeap::with_capacity(take_k);
    if take_k > 0 {
        for (i, &v) in values.iter().enumerate() {
            if !v.is_finite() {
                continue;
            }
            let Ok(idx) = u32::try_from(i) else {
                break;
            };
            let item = MinRanked { idx, val: v };
            if heap.len() < take_k {
                heap.push(item);
            } else if let Some(worst) = heap.peek() {
                // `item < *worst` significa que `item` es MEJOR (mayor magnitud o menor índice).
                if item < *worst {
                    heap.pop();
                    heap.push(item);
                }
            }
        }
    }
    let mut ranked: Vec<MinRanked> = heap.into_vec();
    ranked.sort_by(|a, b| b.val.abs().total_cmp(&a.val.abs()).then(a.idx.cmp(&b.idx)));
    let entries: Vec<TopLocEntry> = ranked
        .into_iter()
        .map(|r| entry_from(r.idx, r.val))
        .collect();
    let dim = u32::try_from(values.len()).unwrap_or(u32::MAX);
    let digest = compute_digest(dim, &entries);
    TopLocProof {
        dim,
        entries,
        digest,
    }
}

/// Verifica integridad de digest, unicidad de índices, cota [`MAX_TOPLOC_K`] y
/// compatibilidad tolerante entre dos huellas.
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
        || !has_valid_unique_entries(&expected.entries)
        || !has_valid_unique_entries(&candidate.entries)
        || expected.entries.len() != candidate.entries.len()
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
        if entry_within_tolerance(
            e.sign,
            e.exp,
            e.mantissa_hi,
            c.sign,
            c.exp,
            c.mantissa_hi,
            tol,
        ) {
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

#[inline]
const fn mod_add(a: u64, b: u64) -> u64 {
    let s = a + b;
    if s >= TOPLOC_PRIME {
        s - TOPLOC_PRIME
    } else {
        s
    }
}

#[inline]
const fn mod_sub(a: u64, b: u64) -> u64 {
    if a >= b {
        a - b
    } else {
        a + TOPLOC_PRIME - b
    }
}

#[inline]
#[allow(clippy::cast_possible_truncation)]
const fn mod_mul(a: u64, b: u64) -> u64 {
    ((a as u128) * (b as u128) % (TOPLOC_PRIME as u128)) as u64
}

const fn mod_pow(mut base: u64, mut exp: u64) -> u64 {
    let mut acc = 1_u64;
    base %= TOPLOC_PRIME;
    while exp > 0 {
        if exp & 1 == 1 {
            acc = mod_mul(acc, base);
        }
        base = mod_mul(base, base);
        exp >>= 1;
    }
    acc
}

const fn mod_inv(a: u64) -> Option<u64> {
    let x = a % TOPLOC_PRIME;
    if x == 0 {
        return None;
    }
    Some(mod_pow(x, TOPLOC_PRIME - 2))
}

/// Evalúa en `x mod p` un polinomio `[c_0, c_1, ..., c_{k-1}]` mediante Horner.
#[must_use]
pub fn eval_horner(coeffs: &[u32], x: u32) -> u32 {
    let xm = u64::from(x) % TOPLOC_PRIME;
    let mut acc = 0_u64;
    for &c in coeffs.iter().rev() {
        acc = mod_add(mod_mul(acc, xm), u64::from(c) % TOPLOC_PRIME);
    }
    u32::try_from(acc).unwrap_or(0)
}

impl TopLocPolyProof {
    /// Interpola el único polinomio de grado `< k` sobre $\mathbb{F}_{2^{31}-1}$
    /// que pasa por `(entry.index mod p, entry.pack())`.
    ///
    /// # Errors
    /// [`CoreError::BrokenChain`] si `entries` está vacío, supera [`MAX_TOPLOC_K`]
    /// o repite `index mod p`.
    pub fn from_proof(proof: &TopLocProof) -> Result<Self, CoreError> {
        let entries = &proof.entries;
        if !has_valid_unique_entries(entries) {
            return Err(CoreError::BrokenChain(
                "TopLocProof inválido para interpolación polinómica".into(),
            ));
        }
        let k = entries.len();
        let xs: Vec<u64> = entries
            .iter()
            .map(|e| u64::from(e.index) % TOPLOC_PRIME)
            .collect();
        let ys: Vec<u64> = entries
            .iter()
            .map(|e| u64::from(e.pack()) % TOPLOC_PRIME)
            .collect();
        let mut seen_x = BTreeSet::new();
        for &x in &xs {
            if !seen_x.insert(x) {
                return Err(CoreError::BrokenChain(
                    "colisión de índice mod (2^31-1) en TOPLOC".into(),
                ));
            }
        }
        let mut coeffs = vec![0_u64; k];
        for i in 0..k {
            // Construye el polinomio base L_i(X) = prod_{j != i} (X - x_j) / (x_i - x_j).
            let mut basis = vec![0_u64; k];
            basis[0] = 1;
            let mut deg = 0_usize;
            let mut denom = 1_u64;
            for j in 0..k {
                if j == i {
                    continue;
                }
                let neg_xj = mod_sub(0, xs[j]);
                for d in (0..=deg).rev() {
                    let prev = basis[d];
                    basis[d + 1] = mod_add(basis[d + 1], prev);
                    basis[d] = mod_mul(prev, neg_xj);
                }
                deg += 1;
                denom = mod_mul(denom, mod_sub(xs[i], xs[j]));
            }
            let inv_denom =
                mod_inv(denom).ok_or_else(|| CoreError::BrokenChain("denominador 0".into()))?;
            let scale = mod_mul(ys[i], inv_denom);
            for d in 0..k {
                coeffs[d] = mod_add(coeffs[d], mod_mul(basis[d], scale));
            }
        }
        let coeffs_u32: Vec<u32> = coeffs
            .into_iter()
            .map(|c| u32::try_from(c).unwrap_or(0))
            .collect();
        let digest = compute_poly_digest(proof.dim, &coeffs_u32);
        Ok(Self {
            dim: proof.dim,
            coeffs: coeffs_u32,
            digest,
        })
    }

    /// Serializa en formato binario canónico `TPLC1`.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(5 + 4 + 2 + self.coeffs.len() * 4 + 32);
        out.extend_from_slice(TOPLOC_POLY_MAGIC);
        out.extend_from_slice(&self.dim.to_le_bytes());
        let k = u16::try_from(self.coeffs.len()).unwrap_or(u16::MAX);
        out.extend_from_slice(&k.to_le_bytes());
        for &c in &self.coeffs {
            out.extend_from_slice(&c.to_le_bytes());
        }
        out.extend_from_slice(&self.digest);
        out
    }

    /// Decodifica estrictamente una prueba `TPLC1`, verificando rango `< p` y digest.
    ///
    /// # Errors
    /// [`CoreError::BrokenChain`] o [`CoreError::BadLength`] si la cabecera,
    /// longitud, coeficientes o digest fallan.
    pub fn decode_strict(buf: &[u8]) -> Result<Self, CoreError> {
        const HDR: usize = 5 + 4 + 2;
        if buf.len() < HDR + 32 || &buf[..5] != TOPLOC_POLY_MAGIC {
            return Err(CoreError::BrokenChain("cabecera TPLC1 inválida".into()));
        }
        let dim = u32::from_le_bytes(
            buf[5..9]
                .try_into()
                .map_err(|_| CoreError::BrokenChain("dim TPLC1".into()))?,
        );
        let k = usize::from(u16::from_le_bytes(
            buf[9..11]
                .try_into()
                .map_err(|_| CoreError::BrokenChain("k TPLC1".into()))?,
        ));
        if k == 0 || k > MAX_TOPLOC_K {
            return Err(CoreError::BrokenChain("k TPLC1 fuera de cotas".into()));
        }
        let expected_len = HDR + k * 4 + 32;
        if buf.len() != expected_len {
            return Err(CoreError::BadLength(expected_len, buf.len()));
        }
        let mut coeffs = Vec::with_capacity(k);
        for i in 0..k {
            let off = HDR + i * 4;
            let c = u32::from_le_bytes(
                buf[off..off + 4]
                    .try_into()
                    .map_err(|_| CoreError::BrokenChain("coef TPLC1".into()))?,
            );
            if u64::from(c) >= TOPLOC_PRIME {
                return Err(CoreError::BrokenChain("coeficiente >= 2^31-1".into()));
            }
            coeffs.push(c);
        }
        let digest: [u8; 32] = buf[HDR + k * 4..]
            .try_into()
            .map_err(|_| CoreError::BrokenChain("digest TPLC1".into()))?;
        if compute_poly_digest(dim, &coeffs) != digest {
            return Err(CoreError::BrokenChain("digest TPLC1 no coincide".into()));
        }
        Ok(Self {
            dim,
            coeffs,
            digest,
        })
    }

    /// Verifica el polinomio comprometido frente a las entradas top-k de un
    /// candidato evaluando `P(c.index)` en `O(k)` vía Horner.
    #[must_use]
    pub fn verify_candidate(
        &self,
        candidate: &TopLocProof,
        tol: TopLocTolerance,
    ) -> TopLocVerification {
        let bad = TopLocVerification {
            accepted: false,
            matched_indices: 0,
            total_compared: candidate.entries.len(),
            overlap_mille: 0,
        };
        if self.dim != candidate.dim
            || self.coeffs.is_empty()
            || self.coeffs.len() > MAX_TOPLOC_K
            || self.coeffs.iter().any(|&c| u64::from(c) >= TOPLOC_PRIME)
            || candidate.entries.len() != self.coeffs.len()
            || compute_poly_digest(self.dim, &self.coeffs) != self.digest
            || !has_valid_unique_entries(&candidate.entries)
            || compute_digest(candidate.dim, &candidate.entries) != candidate.digest
        {
            return bad;
        }
        let mut matched = 0_usize;
        for c in &candidate.entries {
            let eval = eval_horner(&self.coeffs, c.index);
            if eval >= (1_u32 << 17) {
                continue;
            }
            let (e_sign, e_exp, e_mant) = TopLocEntry::unpack(eval);
            if entry_within_tolerance(e_sign, e_exp, e_mant, c.sign, c.exp, c.mantissa_hi, tol) {
                matched += 1;
            }
        }
        let total = self.coeffs.len();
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
            drifted[idx * 5] = base[idx * 5] * 1.005;
            wrong[(idx * 5 + 2) % 128] = -(fi + 1.0) * 2.0;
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

    #[test]
    fn toploc_rechaza_duplicados_y_salto_4x_con_exp_delta_1_y_normaliza_cero_negativo() {
        let e0 = entry_from(0, -0.0);
        let e1 = entry_from(0, 0.0);
        assert_eq!(e0.sign, 0);
        assert_eq!(e0, e1);

        // Duplicar índice 16 veces no debe dar overlap 1000‰.
        let dup_entry = entry_from(3, 2.0);
        let entries = vec![dup_entry; 4];
        let dup_proof = TopLocProof {
            dim: 16,
            digest: compute_digest(16, &entries),
            entries,
        };
        assert!(!verify_toploc(&dup_proof, &dup_proof, TopLocTolerance::default()).accepted);

        // Salto de 1.0 a 4.0 con max_exp_delta = 2 debe fallar por distancia lineal.
        let a = extract_toploc(&[1.0_f32, 0.1, 0.05], 1);
        let b = extract_toploc(&[4.0_f32, 0.1, 0.05], 1);
        let tol = TopLocTolerance {
            min_overlap_mille: 1_000,
            max_exp_delta: 2,
            max_mantissa_delta: 8,
        };
        assert!(!verify_toploc(&a, &b, tol).accepted);
    }

    #[test]
    fn toploc_poly_tplc1_roundtrip_qwen_dim_y_verificacion_horner() {
        // En Miri usamos dim=64 para evitar reservar ~608 KiB repetidamente bajo intérprete;
        // la interpolación/evaluación F_{2^31-1} y el códec TPLC1 se ejecutan completos.
        #[cfg(miri)]
        let (dim, idx0, idx1, idx2, idx3, bad0, bad1) = (64_usize, 60, 42, 7, 55, 11, 3);
        #[cfg(not(miri))]
        let (dim, idx0, idx1, idx2, idx3, bad0, bad1) =
            (151_936_usize, 150_001, 123_456, 777, 149_999, 42, 7);

        let mut vals = vec![0.0_f32; dim];
        vals[idx0] = 12.5;
        vals[idx1] = -9.25;
        vals[idx2] = 7.75;
        vals[idx3] = 6.125;
        let proof = extract_toploc(&vals, 4);
        let poly = TopLocPolyProof::from_proof(&proof).expect("interpolación F_p");
        let encoded = poly.encode();
        let decoded = TopLocPolyProof::decode_strict(&encoded).expect("decode TPLC1");
        assert_eq!(decoded, poly);

        for e in &proof.entries {
            assert_eq!(eval_horner(&poly.coeffs, e.index), e.pack());
        }
        assert!(
            decoded
                .verify_candidate(&proof, TopLocTolerance::default())
                .accepted
        );

        let mut wrong = vals;
        wrong[idx0] = 0.0;
        wrong[idx1] = 0.0;
        wrong[bad0] = 99.0;
        wrong[bad1] = -88.0;
        let p_wrong = extract_toploc(&wrong, 4);
        assert!(
            !decoded
                .verify_candidate(&p_wrong, TopLocTolerance::default())
                .accepted
        );

        let mut bad_bytes = encoded;
        bad_bytes[11] ^= 0x01;
        assert!(TopLocPolyProof::decode_strict(&bad_bytes).is_err());

        // iter-70 (P0): truncar candidato a 1 entrada coincidente NO debe dar 1000‰.
        let one_entry = vec![proof.entries[0]];
        let truncated_proof = TopLocProof {
            dim: proof.dim,
            digest: compute_digest(proof.dim, &one_entry),
            entries: one_entry,
        };
        assert!(
            !decoded
                .verify_candidate(&truncated_proof, TopLocTolerance::default())
                .accepted
        );

        // iter-70 (P0): stuffing de más entradas en verify_toploc se rechaza.
        let mut big = vec![0.0_f32; 64];
        big[0] = 9.0;
        big[1] = 8.0;
        big[2] = 7.0;
        big[3] = 6.0;
        let p_small = extract_toploc(&big, 2);
        let p_stuffed = extract_toploc(&big, 4);
        assert!(!verify_toploc(&p_small, &p_stuffed, TopLocTolerance::default()).accepted);
    }
}
