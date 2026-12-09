//! Reloj simulado determinista para el fixture de Fase 1 (§8.1 v1.1: el motor
//! no usa reloj de pared para decisiones; solo para marcas temporales).

/// Reloj simulado: cuenta milisegundos desde su creación.
#[derive(Debug, Clone)]
pub struct SimClock {
    inicio: std::time::Instant,
}

impl SimClock {
    /// Crea el reloj en t=0.
    #[must_use]
    pub fn new() -> Self {
        Self {
            inicio: std::time::Instant::now(),
        }
    }

    /// Milisegundos simulados transcurridos.
    #[must_use]
    pub fn now_ms(&self) -> u64 {
        u64::try_from(self.inicio.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

impl Default for SimClock {
    fn default() -> Self {
        Self::new()
    }
}
