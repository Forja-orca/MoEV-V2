//! Rate limit por key: **Sliding Window Counter** (algoritmo Cloudflare,
//! memoria $O(1)$ por sujeto) con reloj monotónico [`std::time::Instant`].
//!
//! Iter-48: sustituye la ventana fija basada en `SystemTime` (vulnerable a
//! ráfagas 2× en la frontera del minuto y saltos NTP hacia atrás). Conserva
//! dos contadores (`prev_count`, `curr_count`) y estima la tasa móvil:
//! `est = prev_count * (1 - elapsed / 60s) + curr_count`.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const WINDOW: Duration = Duration::from_secs(60);
const EVICT_AFTER: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Copy)]
struct Window {
    start: Instant,
    prev_count: u32,
    curr_count: u32,
}

/// Tope de subjects concurrentes en el map (fail-closed al saturar).
const MAX_SUBJECTS: usize = 4096;

/// Limitador de ventana deslizante ponderada por sujeto (`KeyId`).
pub struct RateLimiter {
    per_min: u32,
    windows: Mutex<HashMap<String, Window>>,
}

impl RateLimiter {
    /// `per_min` = máximo de peticiones por minuto POR sujeto.
    #[must_use]
    pub fn new(per_min: u32) -> Self {
        Self {
            per_min,
            windows: Mutex::new(HashMap::new()),
        }
    }

    /// `None` = permitido; `Some(retry_after_secs)` = 429 con `Retry-After`.
    #[must_use]
    pub fn check(&self, subject: &str) -> Option<u64> {
        self.check_at(subject, Instant::now())
    }

    /// Igual que [`Self::check`] pero con instante inyectable (tests deterministas).
    #[must_use]
    pub fn check_at(&self, subject: &str, now: Instant) -> Option<u64> {
        let mut map = self
            .windows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.retain(|_, w| now.saturating_duration_since(w.start) < EVICT_AFTER);
        if !map.contains_key(subject) && map.len() >= MAX_SUBJECTS {
            return Some(60);
        }
        let w = map.entry(subject.to_string()).or_insert(Window {
            start: now,
            prev_count: 0,
            curr_count: 0,
        });
        let elapsed = now.saturating_duration_since(w.start);
        if elapsed >= WINDOW {
            w.start += WINDOW;
            w.prev_count = w.curr_count;
            w.curr_count = 0;
        }
        let in_curr = now.saturating_duration_since(w.start).min(WINDOW);
        let weight_prev = WINDOW.saturating_sub(in_curr).as_secs_f64() / WINDOW.as_secs_f64();
        let estimated = f64::from(w.prev_count).mul_add(weight_prev, f64::from(w.curr_count));
        if estimated >= f64::from(self.per_min) {
            Some(retry_after_secs(
                w.prev_count,
                w.curr_count,
                self.per_min,
                in_curr,
            ))
        } else {
            w.curr_count = w.curr_count.saturating_add(1);
            None
        }
    }
}

/// Calcula el `Retry-After` analítico mínimo en segundos con aritmética
/// racional entera exacta (`u128`, sin redondeo IEEE-754) para que la tasa
/// estimada Cloudflare (`prev * (W - t) / W + curr`) baje estrictamente por
/// debajo de `per_min`. Si `curr >= per_min` o `prev == 0`, obliga a esperar
/// hasta el cierre de la ventana actual.
fn retry_after_secs(prev_count: u32, curr_count: u32, per_min: u32, in_curr: Duration) -> u64 {
    let rem = WINDOW.saturating_sub(in_curr).as_secs().max(1);
    if prev_count == 0 || curr_count >= per_min {
        return rem;
    }
    let w_s = u128::from(WINDOW.as_secs());
    let allowed_prev = u128::from(per_min - curr_count);
    let prev = u128::from(prev_count);
    // `prev * (W - t) < allowed_prev * W` ⟺ `(W - t) <= (allowed_prev * W - 1) / prev`.
    let max_rem_s = (allowed_prev * w_s).saturating_sub(1) / prev;
    let min_t_s = w_s.saturating_sub(max_rem_s);
    let wait_s = u64::try_from(min_t_s.saturating_sub(u128::from(in_curr.as_secs()))).unwrap_or(60);
    wait_s.max(1).min(rem)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sliding_window_bloquea_rafaga_2x_en_frontera() {
        let rl = RateLimiter::new(10);
        let t0 = Instant::now();
        // Ancla la ventana en t0 (1 req) y agota las otras 9 al final (t = 59s).
        assert_eq!(rl.check_at("k1", t0), None);
        let t_end = t0 + Duration::from_secs(59);
        for _ in 0..9 {
            assert_eq!(rl.check_at("k1", t_end), None);
        }
        // En la frontera (t = 60s): prev=10, curr=0, per_min=10 → Retry-After
        // analítico exacto = 1 s (en t=61s ya baja de 10.0 y se admite 1 req).
        assert_eq!(rl.check_at("k1", t0 + Duration::from_secs(60)), Some(1));
        // A t = 61s (solape 59/60 * 10 = 9.83): admite 1 petición y bloquea la 2ª.
        let t_edge = t0 + Duration::from_secs(61);
        assert_eq!(rl.check_at("k1", t_edge), None);
        assert!(rl.check_at("k1", t_edge).is_some());
        // A mitad de la nueva ventana (t = 90s): solape 5.0 + 1 en curso = 6.0,
        // permite 4 más (6,7,8,9) y bloquea la 5ª (10.0) con Retry-After = 1 s.
        let t_mid = t0 + Duration::from_secs(90);
        for _ in 0..4 {
            assert_eq!(rl.check_at("k1", t_mid), None);
        }
        assert_eq!(rl.check_at("k1", t_mid), Some(1));
    }

    #[test]
    fn retry_after_analitico_coincide_con_primer_segundo_permitido() {
        let rl = RateLimiter::new(10);
        let t0 = Instant::now();
        for _ in 0..10 {
            assert_eq!(rl.check_at("k2", t0), None);
        }
        // Nueva ventana (t=60): prev=10, curr=0. En t=70 (in_curr=10, peso 50/60=0.833):
        // solo caben 2 req (8.33 < 10, 9.33 < 10); la 3ª (10.33 >= 10) se bloquea.
        // target_elapsed = 60*(1 - 8/10) = 12 s → delta = 2 s → Retry-After = 3 s.
        let t70 = t0 + Duration::from_secs(70);
        for _ in 0..2 {
            assert_eq!(rl.check_at("k2", t70), None);
        }
        assert_eq!(rl.check_at("k2", t70), Some(3));
        // t=70+2=72s sigue bloqueado (10*48/60 + 2 = 10.0); t=73s permitido (9.83 < 10).
        assert!(rl.check_at("k2", t70 + Duration::from_secs(2)).is_some());
        assert_eq!(rl.check_at("k2", t70 + Duration::from_secs(3)), None);
        // En t=110 (in_curr=50, peso 10/60=0.167, curr=3): caben 6 más (curr=3..8).
        let t110 = t0 + Duration::from_secs(110);
        for _ in 0..6 {
            assert_eq!(rl.check_at("k2", t110), None);
        }
        // curr=9: target=60*(1-1/10)=54 s → delta=4 s → Retry-After=5 s.
        assert_eq!(rl.check_at("k2", t110), Some(5));
        // En t=115 cabe la 10ª (curr=10); la siguiente agota curr>=per_min → rem=5 s.
        let t115 = t0 + Duration::from_secs(115);
        assert_eq!(rl.check_at("k2", t115), None);
        assert_eq!(rl.check_at("k2", t115), Some(5));
    }
}
