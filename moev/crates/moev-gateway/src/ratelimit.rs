//! Rate limit por key: ventana fija de 60 s en memoria.
//!
//! Alcance F0 (revisión del operador): por KEY (no por IP — el gateway es
//! loopback y las keys son el perímetro). El barrido de ventanas caducadas
//! es perezoso (al insertar), sin tareas en segundo plano.

use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Debug, Clone, Copy)]
struct Window {
    start_secs: u64,
    count: u32,
}

/// Tope de subjects concurrentes en el map (fail-closed al saturar).
/// Un subject SOLO entra tras verificar una key VÁLIDA, así que el cap no
/// es alcanzable por un atacante externo; se añade por cinturón y tirantes
/// (revisión P4): si el map llega al tope con subjects activos, se deniega.
const MAX_SUBJECTS: usize = 4096;

/// Limitador fijo por sujeto (KeyId).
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
    /// Volátil en memoria (se pierde al reiniciar), POR KEY (la IP rota tras
    /// NAT; la key es estable), con eviction perezosa de ventanas caducadas
    /// (120 s) y tope duro de subjects (fail-closed al saturar).
    #[must_use]
    pub fn check(&self, subject: &str) -> Option<u64> {
        let now = now_secs();
        let mut map = self
            .windows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.retain(|_, w| now.saturating_sub(w.start_secs) < 120);
        if !map.contains_key(subject) && map.len() >= MAX_SUBJECTS {
            return Some(60);
        }
        let w = map.entry(subject.to_string()).or_insert(Window {
            start_secs: now,
            count: 0,
        });
        if now.saturating_sub(w.start_secs) >= 60 {
            w.start_secs = now;
            w.count = 0;
        }
        if w.count >= self.per_min {
            Some((60 - now.saturating_sub(w.start_secs)).max(1))
        } else {
            w.count += 1;
            None
        }
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
