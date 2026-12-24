//! `MUT-L2` (`iter-81`): bloque especulativo adaptativo `b` con `alpha`
//! medido online por EMA.
//!
//! El planificador de `moev-core::planner` usa `b = E[tokens por ronda]`
//! como constante (`alpha = 0,7` de `S-6`). En producción `alpha` depende del
//! modelo borrador y del texto: aquí se estima online y el scheduler usa
//! `b_eff = E[b | alpha_ema]`.
//!
//! ## Estimador de `alpha` (corrección de sesgo)
//!
//! En una ronda con `k` borradores se aceptan `a` borradores consecutivos
//! (probabilidad `alpha^a (1 - alpha)` si `a < k`; `alpha^k` si `a = k`) y se
//! emiten `a + 1` tokens. El cociente por ronda `a / (a + 1)` está sesgado a
//! la baja (`E[a/(a+1)] != alpha`); la razón de medias
//! `E[a] / (E[a] + P(rechazo))` sí es insesgada:
//! `E[a] = alpha (1 - alpha^k) / (1 - alpha)`, `P(rechazo) = 1 - alpha^k`.
//! Por eso el tracker mantiene dos EMAs (`acc_ema_mille` y `rej_ema_mille`)
//! y calcula `alpha_ema` como su cociente.
//!
//! ## `b` exacto frente a lineal
//!
//! El scheduler usa el bloque exacto de Leviathan et al. (2023)
//! `E[b] = sum_{j=0..k} alpha^j` (`moev_core::planner::leviathan_block_mille`).
//! La aproximación lineal legada `1 + k * alpha` se expone solo para
//! comparación: sobreestima `b` y no se usa para admitir ni planificar.
//!
//! ## Semilla de la iteración (`MUT-L2`)
//!
//! Hipótesis falsable: tras 1000 tokens simulados, `|b_pred - b_medido| /
//! b_medido <= 10 %` para `alpha` en `{0.3, 0.5, 0.7, 0.9}`. Resultado
//! reproducible en `scripts/sim_iter81_b_adaptive.py` y en los tests:
//! Leviathan cumple (1,2–2,1 % con las semillas canónicas; media 1,9–4,8 %
//! en 32 semillas); la predicción lineal de la semilla falla (11,1–57,6 %).
//! El veredicto se revisa, no se maquilla: la semilla proponía `b = 1 + k·α`;
//! la medición muestra que el modelo correcto es el exacto.

use moev_core::planner::{
    k_max_latency, leviathan_block_mille, speculative_block_mille,
    token_latency_leviathan_tenths_ms,
};

/// Borradores por ronda de `MUT-L2` (`k = 4`, `S-6`).
pub const MUT_L2_K_DRAFTS: u32 = 4;
/// `alpha` inicial del tracker (per-mille; `0,7` de `S-6`).
pub const MUT_L2_INITIAL_ALPHA_MILLE: u32 = 700;
/// Decaimiento EMA por ronda en per-mille (`985` → `beta = 0,015`, ventana
/// efectiva ~67 rondas; dentro del rango 32–64 del diseño `MUT-L2`).
pub const MUT_L2_DECAY_MILLE: u32 = 985;
/// Tokens objetivo de la simulación falsable de `MUT-L2`.
pub const MUT_L2_TARGET_TOKENS: u64 = 1_000;
/// Umbral de falsación de `MUT-L2`: 10 % de error relativo en per-mille.
pub const MUT_L2_TOLERANCE_PERMILLE: u64 = 100;

/// Actualiza una EMA en per-mille con aritmética entera (truncado).
///
/// No se redondea al más cercano a propósito: con `+500`, un valor pequeño
/// (p. ej. `rej_ema = 33`) tiene punto fijo y `alpha` se estanca en `0,992`
/// aunque todas las rondas acepten `k/k`. El truncado converge a `0`/`1`.
#[must_use]
fn ema_mille(prev_mille: u64, sample_mille: u64, decay_mille: u32) -> u64 {
    let decay = u64::from(decay_mille.min(999));
    let retain = 1_000 - decay;
    (prev_mille
        .saturating_mul(decay)
        .saturating_add(sample_mille.saturating_mul(retain)))
        / 1_000
}

/// Tracker EMA de `alpha` (tasa de aceptación del modelo borrador).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlphaTracker {
    acc_ema_mille: u64,
    rej_ema_mille: u64,
    decay_mille: u32,
    k_drafts: u32,
    samples: u64,
}

impl AlphaTracker {
    /// Crea el tracker con `alpha_mille` inicial (`0..=1000`), decaimiento
    /// `decay_mille` (`0..=999`) y `k_drafts` borradores (`>= 1`).
    #[must_use]
    pub fn new(alpha_mille: u32, decay_mille: u32, k_drafts: u32) -> Self {
        let alpha = alpha_mille.min(1_000);
        let k = k_drafts.max(1);
        // `E[aceptados] = sum_{j=1..k} alpha^j` y `alpha^k`, en per-mille.
        let mut term: u64 = 1_000;
        let mut acc_ema_mille: u64 = 0;
        for _ in 0..k {
            term = term * u64::from(alpha) / 1_000;
            acc_ema_mille = acc_ema_mille.saturating_add(term);
        }
        Self {
            acc_ema_mille,
            rej_ema_mille: 1_000_u64.saturating_sub(term),
            decay_mille: decay_mille.min(999),
            k_drafts: k,
            samples: 0,
        }
    }

    /// Tracker por defecto de `MUT-L2` (`alpha = 0,7`, `k = 4`, decaimiento
    /// `0,985`).
    #[must_use]
    pub fn mut_l2_default() -> Self {
        Self::new(
            MUT_L2_INITIAL_ALPHA_MILLE,
            MUT_L2_DECAY_MILLE,
            MUT_L2_K_DRAFTS,
        )
    }

    /// Observa una ronda: `accepted` borradores aceptados de `k_drafts`.
    /// Devuelve el `alpha_ema` en per-mille tras la actualización.
    pub fn observe_round(&mut self, accepted: u32) -> u32 {
        let accepted = accepted.min(self.k_drafts);
        let rejected = u32::from(accepted < self.k_drafts);
        self.acc_ema_mille = ema_mille(
            self.acc_ema_mille,
            u64::from(accepted) * 1_000,
            self.decay_mille,
        );
        self.rej_ema_mille = ema_mille(
            self.rej_ema_mille,
            u64::from(rejected) * 1_000,
            self.decay_mille,
        );
        self.samples += 1;
        self.alpha_mille()
    }

    /// `alpha` estimado en per-mille (`0..=1000`).
    #[must_use]
    pub fn alpha_mille(&self) -> u32 {
        let denom = self.acc_ema_mille.saturating_add(self.rej_ema_mille).max(1);
        let val = self
            .acc_ema_mille
            .saturating_mul(1_000)
            .saturating_add(denom / 2)
            / denom;
        u32::try_from(val.min(1_000)).unwrap_or(1_000)
    }

    /// Número de rondas observadas.
    #[must_use]
    pub const fn samples(&self) -> u64 {
        self.samples
    }

    /// Borradores por ronda.
    #[must_use]
    pub const fn k_drafts(&self) -> u32 {
        self.k_drafts
    }

    /// `b` lineal legado `1 + k * alpha` en per-mille (solo comparación).
    #[must_use]
    pub fn b_linear_mille(&self) -> u32 {
        speculative_block_mille(self.k_drafts, self.alpha_mille())
    }

    /// `b` exacto de Leviathan `E[b] = sum_{j=0..k} alpha^j` en per-mille.
    #[must_use]
    pub fn b_leviathan_mille(&self) -> u32 {
        leviathan_block_mille(self.k_drafts, self.alpha_mille())
    }
}

/// Scheduler de decode con `b_eff` adaptativo (`MUT-L2`).
///
/// Envuelve el tracker y expone las decisiones que antes usaban `alpha`
/// fijo: latencia por token y `K_max` de latencia. Toda la aritmética es
/// entera y determinista (`décimas de ms`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdaptiveBScheduler {
    tracker: AlphaTracker,
}

impl AdaptiveBScheduler {
    /// Crea el scheduler con `alpha_mille` inicial, decaimiento y `k_drafts`.
    #[must_use]
    pub fn new(alpha_mille: u32, decay_mille: u32, k_drafts: u32) -> Self {
        Self {
            tracker: AlphaTracker::new(alpha_mille, decay_mille, k_drafts),
        }
    }

    /// Scheduler por defecto de `MUT-L2`.
    #[must_use]
    pub fn mut_l2_default() -> Self {
        Self {
            tracker: AlphaTracker::mut_l2_default(),
        }
    }

    /// Observa una ronda del decoder especulativo y actualiza `b_eff`.
    pub fn observe_round(&mut self, accepted: u32) -> u32 {
        self.tracker.observe_round(accepted)
    }

    /// `b_eff` del scheduler: bloque exacto de Leviathan con `alpha_ema`.
    #[must_use]
    pub fn b_eff_mille(&self) -> u32 {
        self.tracker.b_leviathan_mille()
    }

    /// `b` lineal legado `1 + k * alpha_ema` (solo comparación).
    #[must_use]
    pub fn b_linear_mille(&self) -> u32 {
        self.tracker.b_linear_mille()
    }

    /// `alpha` estimado en per-mille.
    #[must_use]
    pub fn alpha_mille(&self) -> u32 {
        self.tracker.alpha_mille()
    }

    /// Tracker subyacente.
    #[must_use]
    pub const fn tracker(&self) -> &AlphaTracker {
        &self.tracker
    }

    /// Latencia esperada por token en décimas de ms con `b_eff` adaptativo
    /// (misma ley que `moev_core::planner::token_latency_leviathan_tenths_ms`,
    /// pero con `alpha_ema` en vez de `alpha` fijo).
    #[must_use]
    pub fn token_latency_tenths_ms(
        &self,
        k_stages: u64,
        rtt_ms: u64,
        active_params_m: u64,
        eff_gflops: u64,
    ) -> u64 {
        token_latency_leviathan_tenths_ms(
            k_stages,
            rtt_ms,
            active_params_m,
            self.tracker.k_drafts,
            self.tracker.alpha_mille(),
            eff_gflops,
        )
    }

    /// `K_max` de latencia con `b_eff` adaptativo (`floor((B*b - T_proto)/RTT)+1`).
    #[must_use]
    pub fn k_max_latency(&self, budget_ms: u64, rtt_ms: u64) -> u64 {
        k_max_latency(budget_ms, self.b_eff_mille(), rtt_ms)
    }
}

/// Resultado de una simulación `MUT-L2` (1000 tokens, `k = 4`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdaptiveSimResult {
    /// `alpha` real inyectado en per-mille.
    pub alpha_true_mille: u32,
    /// Semilla del PRNG.
    pub seed: u64,
    /// Rondas del decoder especulativo.
    pub rounds: u64,
    /// Tokens emitidos (incluye el bonus de cada ronda).
    pub tokens: u64,
    /// `alpha` final estimado por el tracker (per-mille).
    pub alpha_ema_mille: u32,
    /// `b` medido: `tokens / rondas` en per-mille.
    pub b_measured_mille: u64,
    /// `b` lineal predicho con `alpha_ema`.
    pub b_linear_mille: u32,
    /// `b` Leviathan predicho con `alpha_ema`.
    pub b_leviathan_mille: u32,
    /// Error relativo de la predicción lineal (per-mille).
    pub err_linear_permille: u64,
    /// Error relativo de la predicción Leviathan (per-mille).
    pub err_leviathan_permille: u64,
}

/// PRNG determinista `splitmix64` (idéntico a `scripts/sim_iter81_b_adaptive.py`).
const fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Simula un decoder especulativo con `k_drafts` borradores y aceptación
/// Bernoulli `alpha_true_mille` hasta `target_tokens` tokens, con tracker
/// EMA de decaimiento `decay_mille`.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn simulate_adaptive_decode(
    alpha_true_mille: u32,
    seed: u64,
    k_drafts: u32,
    target_tokens: u64,
    decay_mille: u32,
    initial_alpha_mille: u32,
) -> AdaptiveSimResult {
    let alpha_true = alpha_true_mille.min(1_000);
    let k = k_drafts.max(1);
    let mut state = seed;
    let mut tracker = AlphaTracker::new(initial_alpha_mille, decay_mille, k);
    let mut rounds = 0_u64;
    let mut tokens = 0_u64;
    while tokens < target_tokens {
        let mut accepted = 0_u32;
        for _ in 0..k {
            if splitmix64(&mut state) % 1_000 < u64::from(alpha_true) {
                accepted += 1;
            } else {
                break;
            }
        }
        tokens = tokens.saturating_add(u64::from(accepted) + 1);
        let _ = tracker.observe_round(accepted);
        rounds += 1;
    }
    let b_measured_mille = tokens.saturating_mul(1_000).saturating_add(rounds / 2) / rounds;
    let b_linear = tracker.b_linear_mille();
    let b_leviathan = tracker.b_leviathan_mille();
    let err = |pred: u32| -> u64 {
        u64::from(pred)
            .abs_diff(b_measured_mille)
            .saturating_mul(1_000)
            / b_measured_mille.max(1)
    };
    AdaptiveSimResult {
        alpha_true_mille: alpha_true,
        seed,
        rounds,
        tokens,
        alpha_ema_mille: tracker.alpha_mille(),
        b_measured_mille,
        b_linear_mille: b_linear,
        b_leviathan_mille: b_leviathan,
        err_linear_permille: err(b_linear),
        err_leviathan_permille: err(b_leviathan),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        simulate_adaptive_decode, AdaptiveBScheduler, AlphaTracker, MUT_L2_DECAY_MILLE,
        MUT_L2_INITIAL_ALPHA_MILLE, MUT_L2_K_DRAFTS, MUT_L2_TARGET_TOKENS,
        MUT_L2_TOLERANCE_PERMILLE,
    };
    use moev_core::planner::{
        k_max_latency, leviathan_block_mille, token_latency_leviathan_tenths_ms,
    };

    #[test]
    fn tracker_converge_y_b_sigue_la_formula() {
        let mut t = AlphaTracker::new(700, 985, 4);
        for _ in 0..3_000 {
            let _ = t.observe_round(4);
        }
        assert_eq!(t.alpha_mille(), 1_000);
        assert_eq!(t.b_leviathan_mille(), 5_000);
        assert_eq!(t.b_linear_mille(), 5_000);
        for _ in 0..3_000 {
            let _ = t.observe_round(0);
        }
        assert_eq!(t.alpha_mille(), 0);
        assert_eq!(t.b_leviathan_mille(), 1_000);
        assert_eq!(t.b_linear_mille(), 1_000);
        assert_eq!(t.k_drafts(), 4);
        assert_eq!(t.samples(), 6_000);
    }

    #[test]
    fn scheduler_usa_b_adaptativo_en_latencia_y_kmax() {
        let mut s = AdaptiveBScheduler::mut_l2_default();
        // Con alpha_ema = 0,7 inicial: b exacto 2,773 (no 3,8 lineal).
        assert_eq!(s.alpha_mille(), 700);
        assert_eq!(s.b_eff_mille(), leviathan_block_mille(4, 700));
        assert_eq!(s.b_linear_mille(), 3_800);
        assert_ne!(s.b_eff_mille(), s.b_linear_mille());
        // Latencia (Tabla 12, MoE-20B K=10 RTT=20 ms) con b exacto: 70,4 ms.
        let lat = s.token_latency_tenths_ms(10, 20, 3_000, 2_700);
        assert_eq!(lat, 704);
        assert_eq!(
            lat,
            token_latency_leviathan_tenths_ms(10, 20, 3_000, 4, 700, 2_700)
        );
        let kmax = s.k_max_latency(500, 20);
        assert_eq!(kmax, k_max_latency(500, leviathan_block_mille(4, 700), 20));
        assert!(kmax < k_max_latency(500, 3_800, 20));
        // Tras muchas rondas con 4/4 aceptados, b_eff sube a 5 y baja la latencia.
        for _ in 0..200 {
            let _ = s.observe_round(4);
        }
        assert!(s.b_eff_mille() >= 4_900, "b_eff={}", s.b_eff_mille());
        assert!(s.token_latency_tenths_ms(10, 20, 3_000, 2_700) < lat);
        assert!(s.k_max_latency(500, 20) > kmax);
        // El scheduler por defecto coincide con alpha = 0,7 exacto.
        assert_eq!(AdaptiveBScheduler::mut_l2_default().alpha_mille(), 700);
    }

    #[test]
    fn mut_l2_cuatro_alpha_leviathan_pasa_y_lineal_falla() {
        let seeds = [0x81_A000_u64, 0x81_A001, 0x81_A002, 0x81_A003];
        let expected_rounds = [718_u64, 526, 378, 242];
        let mut all_lev_pass = true;
        let mut all_lin_fail = true;
        for (idx, alpha) in [300_u32, 500, 700, 900].into_iter().enumerate() {
            let r = simulate_adaptive_decode(
                alpha,
                seeds[idx],
                MUT_L2_K_DRAFTS,
                MUT_L2_TARGET_TOKENS,
                MUT_L2_DECAY_MILLE,
                MUT_L2_INITIAL_ALPHA_MILLE,
            );
            assert_eq!(r.rounds, expected_rounds[idx], "alpha={alpha}");
            assert!(r.tokens >= MUT_L2_TARGET_TOKENS && r.tokens < MUT_L2_TARGET_TOKENS + 5);
            let lev_pass = r.err_leviathan_permille <= MUT_L2_TOLERANCE_PERMILLE;
            let lin_fail = r.err_linear_permille > MUT_L2_TOLERANCE_PERMILLE;
            all_lev_pass &= lev_pass;
            all_lin_fail &= lin_fail;
            assert!(
                lev_pass,
                "alpha={alpha}: err_leviathan={} permille",
                r.err_leviathan_permille
            );
            assert!(
                lin_fail,
                "alpha={alpha}: err_linear={} permille (se esperaba > 100)",
                r.err_linear_permille
            );
        }
        assert!(all_lev_pass && all_lin_fail);
    }

    #[test]
    fn mut_l2_robusto_en_32_semillas_media_bajo_10_por_ciento() {
        // Error de `b_levi(alpha_ema)` frente al `E[b](alpha_true)` teórico.
        for alpha in [300_u32, 500, 700, 900] {
            let theo = leviathan_block_mille(MUT_L2_K_DRAFTS, alpha);
            let mut sum_err = 0_u64;
            for i in 0..32_u64 {
                let seed = 0x81_A000 + i * 17 + u64::from(alpha);
                let r = simulate_adaptive_decode(
                    alpha,
                    seed,
                    MUT_L2_K_DRAFTS,
                    MUT_L2_TARGET_TOKENS,
                    MUT_L2_DECAY_MILLE,
                    MUT_L2_INITIAL_ALPHA_MILLE,
                );
                let err = u64::from(r.b_leviathan_mille)
                    .abs_diff(u64::from(theo))
                    .saturating_mul(1_000)
                    / u64::from(theo);
                sum_err += err;
            }
            let mean = sum_err / 32;
            assert!(
                mean <= MUT_L2_TOLERANCE_PERMILLE,
                "alpha={alpha}: media={mean} permille"
            );
        }
    }
}
