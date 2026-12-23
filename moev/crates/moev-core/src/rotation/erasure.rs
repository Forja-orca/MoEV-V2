//! [C] Durabilidad: erasure coding Reed–Solomon sistemático sobre GF(256)
//! con matriz de Cauchy — pieza del bucle de rotación (ADR-019).
//!
//! `k` shards de dato + `r` de paridad (`n = k + r`): se pierden datos SOLO
//! si caen más de `r` shards. Con matriz de Cauchy `C[i][j] = 1/(x_i ⊕ y_j)`
//! (x = {0..r-1}, y = {r..r+k-1}, conjuntos disjuntos y distintos) TODO
//! subconjunto cuadrado de la generadora es invertible (MDS garantizado por
//! el teorema de Cauchy, no por suerte): cualquier k de los n shards
//! reconstruye. Objetivo ADR-019: RS(20,12) — 1,67× de overhead, sobrevive
//! 8 caídas (pérdida esperada 1,7e-03/año vs 1,1/año de rep 3, binomial
//! exacta en `scripts/rotation_model.py` [C]).
//!
//! Campo GF(2⁸) con polinomio primitivo 0x11D (RS clásico); tablas
//! exp/log construidas una vez (`OnceLock`), aritmética sin `unsafe`.

use crate::error::CoreError;
use std::sync::OnceLock;

/// Polinomio primitivo del campo: x⁸+x⁴+x³+x²+1 (RS clásico).
const GF_POLY: u16 = 0x11D;

struct GfTables {
    /// Tabla exponencial duplicada (sumas de logs hasta 508 sin módulo).
    exp: [u8; 512],
    /// Logaritmo discreto (log[0] sin sentido, centinela 0).
    log: [u8; 256],
}

// GF(2^8): v e i quedan < 256, el cast a u8 no trunca.
#[allow(clippy::cast_possible_truncation)]
fn tables() -> &'static GfTables {
    static T: OnceLock<GfTables> = OnceLock::new();
    T.get_or_init(|| {
        let mut exp = [0u8; 512];
        let mut log = [0u8; 256];
        let mut v: u16 = 1;
        for i in 0..255u16 {
            exp[i as usize] = v as u8;
            log[v as usize] = i as u8;
            v <<= 1;
            if v & 0x100 != 0 {
                v ^= GF_POLY;
            }
        }
        for i in 0..255usize {
            exp[255 + i] = exp[i];
        }
        GfTables { exp, log }
    })
}

/// Producto en GF(2⁸).
#[must_use]
pub fn gf_mul(a: u8, b: u8) -> u8 {
    if a == 0 || b == 0 {
        return 0;
    }
    let t = tables();
    t.exp[usize::from(t.log[usize::from(a)]) + usize::from(t.log[usize::from(b)])]
}

/// Inverso multiplicativo en GF(2⁸) (`a ≠ 0`).
#[must_use]
fn gf_inv(a: u8) -> u8 {
    assert_ne!(a, 0, "gf_inv(0) indefinido en GF(2⁸)");
    let t = tables();
    t.exp[255 - usize::from(t.log[usize::from(a)])]
}

/// Multiplica un shard entero por un escalar de GF(2⁸).
#[must_use]
fn gf_mul_slice(f: u8, s: &[u8]) -> Vec<u8> {
    if f == 0 {
        return vec![0; s.len()];
    }
    s.iter().map(|b| gf_mul(f, *b)).collect()
}

/// Código RS sistemático: shards 0..k = dato, shards k..k+r = Cauchy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ErasureCode {
    /// Shards de dato.
    k: usize,
    /// Shards de paridad (tolerancia a fallos).
    r: usize,
}

impl ErasureCode {
    /// Crea el código. Exige `k ≥ 1`, `r ≥ 1`, `k + r ≤ 255` (los valores
    /// `x_i ∈ {0..r-1}` e `y_j ∈ {r..r+k-1}` de la matriz de Cauchy son
    /// estrictamente disjuntos y caben sin wrap en `u8` para todo `k + r ≤ 255`).
    ///
    /// # Errors
    /// [`CoreError::Rotation`] fuera de rango.
    pub fn new(k: usize, r: usize) -> Result<Self, CoreError> {
        if k == 0 || r == 0 {
            return Err(CoreError::Rotation("k y r deben ser ≥ 1".into()));
        }
        if k.checked_add(r).is_none_or(|n| n > 255) {
            return Err(CoreError::Rotation("k + r ≤ 255 (GF(2⁸))".into()));
        }
        Ok(Self { k, r })
    }

    /// Shards de dato.
    #[must_use]
    pub const fn k(&self) -> usize {
        self.k
    }

    /// Shards de paridad (tolerancia a fallos).
    #[must_use]
    pub const fn r(&self) -> usize {
        self.r
    }

    /// Fila `idx` de la generadora sistemática `[I | Cauchy]` (k coeficientes).
    #[allow(clippy::cast_possible_truncation)] // x_i, y_j < k + r <= 255 < 256
    fn generator_row(&self, idx: usize) -> Vec<u8> {
        let k = self.k;
        let r = self.r;
        let mut row = vec![0u8; k];
        if idx < k {
            row[idx] = 1;
        } else {
            let x = (idx - k) as u8; // x_i ∈ {0..r-1}
            for (j, c) in row.iter_mut().enumerate() {
                let y = (r + j) as u8; // y_j ∈ {r..r+k-1}, disjunto de x para todo k+r ≤ 255
                *c = gf_inv(x ^ y);
            }
        }
        row
    }

    /// Codifica: devuelve SOLO los `r` shards de paridad (los de dato ya
    /// los tiene el llamador; los shards totales son `data ++ parity`).
    ///
    /// # Errors
    /// [`CoreError::Rotation`] si `data` no tiene `k` shards de igual
    /// longitud no nula.
    pub fn encode(&self, data: &[Vec<u8>]) -> Result<Vec<Vec<u8>>, CoreError> {
        if data.len() != self.k {
            return Err(CoreError::Rotation(format!(
                "encode: {} shards, el código exige k={}",
                data.len(),
                self.k
            )));
        }
        let len = data[0].len();
        if len == 0 || data.iter().any(|d| d.len() != len) {
            return Err(CoreError::Rotation(
                "encode: shards de longitud desigual o vacíos".into(),
            ));
        }
        let mut parity = vec![vec![0u8; len]; self.r];
        for (j, dj) in data.iter().enumerate() {
            for (i, row) in parity.iter_mut().enumerate() {
                let c = self.generator_row(self.k + i)[j];
                if c == 0 {
                    continue;
                }
                for (b, rb) in row.iter_mut().enumerate() {
                    *rb ^= gf_mul(c, dj[b]);
                }
            }
        }
        Ok(parity)
    }

    /// Reconstruye los `k` shards de DATO desde cualquier `k` shards
    /// disponibles `(índice, contenido)`: inversión Gauss–Jordan de la
    /// submatriz de la generadora (Cauchy garantiza que es invertible).
    ///
    /// # Errors
    /// [`CoreError::Rotation`] si no llegan `k` shards, hay índices
    /// repetidos/fuera de rango, longitudes desiguales o la submatriz es
    /// singular (no debe ocurrir con Cauchy: sería un bug del campo).
    pub fn reconstruct(&self, available: &[(usize, Vec<u8>)]) -> Result<Vec<Vec<u8>>, CoreError> {
        if available.len() != self.k {
            return Err(CoreError::Rotation(format!(
                "reconstruct: {} shards, se exigen exactamente k={}",
                available.len(),
                self.k
            )));
        }
        let n = self.k + self.r;
        let mut seen = vec![false; n];
        for (idx, _) in available {
            if *idx >= n {
                return Err(CoreError::Rotation(format!(
                    "reconstruct: índice {idx} ≥ n={n}"
                )));
            }
            if seen[*idx] {
                return Err(CoreError::Rotation(format!(
                    "reconstruct: índice {idx} duplicado"
                )));
            }
            seen[*idx] = true;
        }
        let len = available[0].1.len();
        if len == 0 || available.iter().any(|(_, s)| s.len() != len) {
            return Err(CoreError::Rotation(
                "reconstruct: shards de longitud desigual o vacíos".into(),
            ));
        }
        let mut rows: Vec<(Vec<u8>, Vec<u8>)> = available
            .iter()
            .map(|(idx, s)| (self.generator_row(*idx), s.clone()))
            .collect();
        for col in 0..self.k {
            let pivot = (col..self.k)
                .find(|&p| rows[p].0[col] != 0)
                .ok_or_else(|| {
                    CoreError::Rotation("reconstruct: submatriz singular (bug de campo)".into())
                })?;
            rows.swap(pivot, col);
            let inv_c = gf_inv(rows[col].0[col]);
            for c in &mut rows[col].0 {
                *c = gf_mul(*c, inv_c);
            }
            rows[col].1 = gf_mul_slice(inv_c, &rows[col].1);
            for p in 0..self.k {
                if p != col && rows[p].0[col] != 0 {
                    let f = rows[p].0[col];
                    let col_coeffs = rows[col].0.clone();
                    let col_shard = rows[col].1.clone();
                    for (j, c) in rows[p].0.iter_mut().enumerate() {
                        *c ^= gf_mul(f, col_coeffs[j]);
                    }
                    for (b, sb) in rows[p].1.iter_mut().enumerate() {
                        *sb ^= gf_mul(f, col_shard[b]);
                    }
                }
            }
        }
        Ok(rows.into_iter().map(|(_, s)| s).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::{gf_inv, gf_mul, tables, ErasureCode};

    /// PRNG determinista (xorshift64\*), sin dependencias.
    fn lcg(state: &mut u64) -> u64 {
        *state ^= *state >> 12;
        *state ^= *state << 25;
        *state ^= *state >> 27;
        state.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn datos(k: usize, len: usize, semilla: u64) -> Vec<Vec<u8>> {
        let mut st = semilla | 1;
        (0..k)
            .map(|_| (0..len).map(|_| (lcg(&mut st) & 0xFF) as u8).collect())
            .collect()
    }

    #[test]
    fn campo_gf28_completo() {
        let t = tables();
        // 255 elementos no nulos distintos: es un cuerpo
        let mut vistos = [false; 256];
        for i in 0..255usize {
            assert_ne!(t.exp[i], 0);
            assert!(!vistos[usize::from(t.exp[i])]);
            vistos[usize::from(t.exp[i])] = true;
        }
        // a·1 = a y a·a⁻¹ = 1 para TODO a ≠ 0 (inverso de los 255)
        for a in 1..=255u8 {
            assert_eq!(gf_mul(a, 1), a);
            assert_eq!(gf_mul(a, gf_inv(a)), 1, "inverso de {a} falla");
        }
        // distributiva por muestreo determinista
        let mut st = 99u64;
        for _ in 0..500 {
            let a = (lcg(&mut st) & 0xFF) as u8;
            let b = (lcg(&mut st) & 0xFF) as u8;
            let c = (lcg(&mut st) & 0xFF) as u8;
            assert_eq!(gf_mul(a, gf_mul(b, c)), gf_mul(gf_mul(a, b), c));
            assert_eq!(gf_mul(a, b ^ c), gf_mul(a, b) ^ gf_mul(a, c));
        }
    }

    #[test]
    fn rs_6_4_mds_exhaustivo() {
        // C(6,4) = 15 subsets: TODOS deben reconstruir (prueba MDS real)
        let code = ErasureCode::new(4, 2).expect("código válido");
        let data = datos(4, 97, 0xA11CE);
        let parity = code.encode(&data).expect("encode");
        let shards: Vec<Vec<u8>> = data.iter().chain(parity.iter()).cloned().collect();
        for mask in 0u32..64 {
            let idxs: Vec<usize> = (0..6).filter(|i| mask & (1 << i) != 0).collect();
            if idxs.len() != 4 {
                continue;
            }
            let avail: Vec<(usize, Vec<u8>)> =
                idxs.iter().map(|i| (*i, shards[*i].clone())).collect();
            let rec = code.reconstruct(&avail).expect("reconstruct");
            assert_eq!(rec, data, "subset {idxs:?} falla");
        }
    }

    #[test]
    // El índice del shuffle es < len <= 20; el cast a usize no trunca.
    #[allow(clippy::cast_possible_truncation)]
    fn rs_20_12_sobrevive_8_perdidas() {
        // objetivo ADR-019: RS(20,12) con 8 shards borrados
        let code = ErasureCode::new(12, 8).expect("código válido");
        assert_eq!(code.k(), 12);
        assert_eq!(code.r(), 8);
        let data = datos(12, 256, 0xBEEF);
        let parity = code.encode(&data).expect("encode");
        let shards: Vec<Vec<u8>> = data.iter().chain(parity.iter()).cloned().collect();
        // patrón 1: los 12 de dato intactos
        let avail: Vec<(usize, Vec<u8>)> = (0..12).map(|i| (i, shards[i].clone())).collect();
        assert_eq!(code.reconstruct(&avail).expect("rec"), data);
        // patrón 2 (peor caso): SOLO 4 de dato + los 8 de paridad
        let mut avail: Vec<(usize, Vec<u8>)> = (0..4).map(|i| (i, shards[i].clone())).collect();
        avail.extend((12..20).map(|i| (i, shards[i].clone())));
        assert_eq!(code.reconstruct(&avail).expect("rec"), data);
        // 25 subsets aleatorios de 12 de 20 (semilla fija)
        let mut st = 0xD00D_u64 | 1;
        for _ in 0..25 {
            let mut idxs: Vec<usize> = (0..20).collect();
            for i in (1..idxs.len()).rev() {
                let j = (lcg(&mut st) % (i as u64 + 1)) as usize;
                idxs.swap(i, j);
            }
            idxs.truncate(12);
            let avail: Vec<(usize, Vec<u8>)> =
                idxs.iter().map(|i| (*i, shards[*i].clone())).collect();
            assert_eq!(
                code.reconstruct(&avail).expect("rec"),
                data,
                "subset {idxs:?} falla"
            );
        }
    }

    #[test]
    fn errores_de_uso() {
        let code = ErasureCode::new(4, 2).expect("código válido");
        assert!(ErasureCode::new(0, 2).is_err());
        assert!(ErasureCode::new(4, 0).is_err());
        assert!(ErasureCode::new(200, 100).is_err(), "k+r > 255");
        let data = datos(4, 16, 1);
        assert!(code.encode(&data[..3]).is_err(), "faltan shards");
        let mut corto = data.clone();
        corto[1].truncate(8);
        assert!(code.encode(&corto).is_err(), "longitud desigual");
        let parity = code.encode(&data).expect("encode");
        let mut shards: Vec<Vec<u8>> = data.iter().chain(parity.iter()).cloned().collect();
        shards[2].truncate(8);
        let avail: Vec<(usize, Vec<u8>)> = (0..4).map(|i| (i, shards[i].clone())).collect();
        assert!(
            code.reconstruct(&avail).is_err(),
            "longitud desigual en rec"
        );
        let dup: Vec<(usize, Vec<u8>)> = vec![
            (0, shards[0].clone()),
            (0, shards[0].clone()),
            (1, shards[1].clone()),
            (2, shards[2].clone()),
        ];
        assert!(code.reconstruct(&dup).is_err(), "índice duplicado");
    }

    #[test]
    fn rs_30_10_sobrevive_20_perdidas() {
        // Configuración 3× overhead citada en ROTACION_FRACTAL.md §5 (r=20 > k=10).
        // Con el bug antiguo `y = k + j` esto fallaba porque x e y se solapaban.
        let code = ErasureCode::new(10, 20).expect("RS(30,10) válido con y=r+j");
        let data = datos(10, 128, 0xCAFE);
        let parity = code.encode(&data).expect("encode RS(30,10)");
        let shards: Vec<Vec<u8>> = data.iter().chain(parity.iter()).cloned().collect();
        // Peor caso: los 10 de dato + 10 de paridad perdidos; solo 10 paridades puras.
        let only_parity: Vec<(usize, Vec<u8>)> = (10..20).map(|i| (i, shards[i].clone())).collect();
        assert_eq!(
            code.reconstruct(&only_parity).expect("rec solo paridad"),
            data
        );
        // Las últimas 10 paridades (índices 20..30).
        let last_parity: Vec<(usize, Vec<u8>)> = (20..30).map(|i| (i, shards[i].clone())).collect();
        assert_eq!(
            code.reconstruct(&last_parity)
                .expect("rec paridades finales"),
            data
        );
    }
}
