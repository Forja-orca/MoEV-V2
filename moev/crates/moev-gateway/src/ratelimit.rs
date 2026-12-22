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
        if elapsed >= EVICT_AFTER {
            w.start = now;
            w.prev_count = 0;
            w.curr_count = 0;
        } else if elapsed >= WINDOW {
            w.start += WINDOW;
            w.prev_count = w.curr_count;
            w.curr_count = 0;
        }
        let in_curr = now.saturating_duration_since(w.start).min(WINDOW);
        let weight_prev = WINDOW.saturating_sub(in_curr).as_secs_f64() / WINDOW.as_secs_f64();
        let estimated = f64::from(w.prev_count).mul_add(weight_prev, f64::from(w.curr_count));
        if estimated >= f64::from(self.per_min) {
            let rem = WINDOW.saturating_sub(in_curr).as_secs();
            Some(rem.max(1))
        } else {
            w.curr_count = w.curr_count.saturating_add(1);
            None
        }
    }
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
        // En la frontera (t = 60s) entra en la nueva ventana: sin sliding window
        // dejaría pasar 10 más; con Cloudflare sliding window el solape (100%)
        // bloquea de inmediato.
        assert_eq!(rl.check_at("k1", t0 + Duration::from_secs(60)), Some(60));
        // A t = 61s (solape 59/60 * 10 = 9.83): admite 1 petición y bloquea la 2ª.
        let t_edge = t0 + Duration::from_secs(61);
        assert_eq!(rl.check_at("k1", t_edge), None);
        assert!(rl.check_at("k1", t_edge).is_some());
        // A mitad de la nueva ventana (t = 90s): solape 5.0 + 1 en curso = 6.0,
        // permite 4 más (6,7,8,9) y bloquea la 5ª (10.0).
        let t_mid = t0 + Duration::from_secs(90);
        for _ in 0..4 {
            assert_eq!(rl.check_at("k1", t_mid), None);
        }
        assert_eq!(rl.check_at("k1", t_mid), Some(30));
    }
}
