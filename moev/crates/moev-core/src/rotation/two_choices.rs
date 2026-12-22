//! [B] Asignación de batches por power-of-two-choices (Mitzenmacher, "The
//! Power of Two Choices", 2001; Vöcking, FOCS 2007) — pieza del bucle de
//! rotación (ADR-019).
//!
//! Asignar cada batch al MEJOR de `d` bins elegidos al azar cambia la carga
//! máxima de `n` batches en `n` bins: con `d = 1`, `E[máx] ≈ ln n / ln ln n`
//! (crece con el sistema); con `d ≥ 2`, `E[máx] ≈ ln ln n / ln d + O(1)`
//! (doble-logarítmica: prácticamente plana a cualquier escala). Desempate
//! por índice menor (asimetría de Vöcking).
//!
//! Propiedad fractal: aplicando la MISMA regla en cada nivel de la
//! jerarquía (federación → región → cluster → nodo), los desequilibrios se
//! SUMAN por nivel, no se multiplican por el tamaño. Referencia ejecutable:
//! `scripts/rotation_model.py` [B].

use crate::error::CoreError;

/// PRNG xorshift64\* determinista (sin dependencias; semilla explícita).
#[derive(Debug, Clone)]
pub struct XorShift64 {
    state: u64,
}

impl XorShift64 {
    /// Crea el PRNG; semilla 0 se sustituye por una constante no degenerada.
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 {
                0x9E37_79B9_7F4A_7C15
            } else {
                seed
            },
        }
    }

    /// Siguiente palabra de 64 bits.
    #[must_use]
    pub const fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniforme en `[0, n)` (sesgo de módulo despreciable para n ≥ 10⁶;
    /// documentado: el planificador no es criptográfico).
    #[must_use]
    // El residuo next_u64() % n es < n, que cabe en usize: el cast no trunca.
    #[allow(clippy::cast_possible_truncation)]
    pub const fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            return 0;
        }
        (self.next_u64() % n as u64) as usize
    }
}

/// Balanceador power-of-two-choices sobre `bins` unidades de carga.
#[derive(Debug, Clone)]
pub struct TwoChoices {
    loads: Vec<u32>,
    d: u32,
    rng: XorShift64,
}

impl TwoChoices {
    /// Crea el balanceador: `bins ≥ 1`, `d ≥ 1` (d = 1 permitido para
    /// comparar; la recomendación ADR-019 es d = 2).
    ///
    /// # Errors
    /// [`CoreError::Rotation`] si `bins` es 0 o `d` es 0.
    pub fn new(bins: usize, d: u32, seed: u64) -> Result<Self, CoreError> {
        if bins == 0 {
            return Err(CoreError::Rotation(
                "bins 0: mínimo 1 unidad de carga".into(),
            ));
        }
        if d == 0 {
            return Err(CoreError::Rotation("d 0: al menos 1 elección".into()));
        }
        Ok(Self {
            loads: vec![0; bins],
            d,
            rng: XorShift64::new(seed),
        })
    }

    /// Asigna un batch al mejor de `d` bins al azar (empate → índice menor)
    /// y devuelve el índice elegido.
    pub fn assign(&mut self) -> usize {
        let n = self.loads.len();
        let mut best = self.rng.below(n);
        let mut best_load = self.loads[best];
        for _ in 1..self.d {
            let j = self.rng.below(n);
            if self.loads[j] < best_load {
                best = j;
                best_load = self.loads[j];
            }
        }
        self.loads[best] += 1;
        best
    }

    /// Carga máxima actual.
    #[must_use]
    pub fn max_load(&self) -> u32 {
        self.loads.iter().copied().fold(0, u32::max)
    }

    /// Cargas actuales (una por bin).
    #[must_use]
    pub fn loads(&self) -> &[u32] {
        &self.loads
    }

    /// Número de bins.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.loads.len()
    }

    /// Si no hay bins.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.loads.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::TwoChoices;

    #[test]
    fn d2_maxima_doble_logaritmica_y_contraste_d1() {
        // Bajo Miri (intérprete ~1000× más lento) escalamos n siguiendo el
        // mismo patrón que int8.rs y merkle.rs (16 casos proptest).
        let n = if cfg!(miri) {
            1_024usize
        } else {
            1_000_000usize
        };
        let mut d2 = TwoChoices::new(n, 2, 2718).expect("bins válidos");
        for _ in 0..n {
            d2.assign();
        }
        // criterio ISS-8 (b): máx ≤ ln ln n / ln d + 3 = 3,79 + 3 → ≤ 6
        assert!(d2.max_load() <= 6, "d=2: carga máx {} > 6", d2.max_load());

        let mut d1 = TwoChoices::new(n, 1, 2718).expect("bins válidos");
        for _ in 0..n {
            d1.assign();
        }
        // contraste real (no trivial): d=1 debe ser estrictamente peor
        assert!(
            d1.max_load() > d2.max_load(),
            "d=1 (máx {}) debería ser peor que d=2 (máx {})",
            d1.max_load(),
            d2.max_load()
        );
    }

    #[test]
    fn jerarquico_2_niveles_domina_al_plano() {
        // 10⁴ batches: plano = volcar TODO a 100 clusters (media 100/batch →
        // máx ≈ 100 + ln ln n/ln d); jerárquico = la MISMA regla por nivel
        // (10 regiones → 100 clusters cada una): la hoja queda con ~12-13
        // batches máx. El desequilibrio de nivel superior es MULTIPLICATIVO
        // sobre la media, no aditivo en bins: por eso la comparación honesta
        // es jerárquico contra plano, no "sumar cotas ln ln".
        let batches = 10_000usize;
        let mut regiones = TwoChoices::new(10, 2, 2718).expect("bins válidos");
        let mut clusters: Vec<TwoChoices> = (0..10u64)
            .map(|r| TwoChoices::new(100, 2, 2718 + r).expect("bins válidos"))
            .collect();
        let mut leaf_max = 0u32;
        for _ in 0..batches {
            let r = regiones.assign();
            let c = clusters[r].assign();
            leaf_max = leaf_max.max(clusters[r].loads()[c]);
        }
        assert!(leaf_max <= 15, "hoja jerárquica: máx {leaf_max} > 15");
        assert!(regiones.max_load() <= 2_000, "región: máx desbocado");
        let mut plano = TwoChoices::new(100, 2, 2718).expect("bins válidos");
        for _ in 0..batches {
            plano.assign();
        }
        assert!(
            plano.max_load() >= 5 * leaf_max,
            "el plano (máx {}) debería dominar al jerárquico (hoja máx {leaf_max})",
            plano.max_load()
        );
    }

    #[test]
    fn rechaza_bins_cero_y_d_cero() {
        assert!(TwoChoices::new(0, 2, 1).is_err());
        assert!(TwoChoices::new(10, 0, 1).is_err());
    }
}
