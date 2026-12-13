//! Reloj LÓGICO determinista para el fixture de Fase 1 (§8.1 v1.1).
//!
//! El motor no usa reloj de pared para NADA dentro del cuerpo firmado de
//! un receipt: las marcas temporales deben ser reproducibles en cualquier
//! máquina (ADR-014).

use std::cell::Cell;

/// Tick lógico del reloj simulado: ms que avanza en cada lectura.
const TICK_MS: u64 = 10;

/// Reloj simulado: cada lectura devuelve el instante lógico actual y avanza
/// un tick fijo. La secuencia depende SOLO del orden de lecturas, nunca del
/// hardware ni de la carga.
///
/// Historia (iter-21 T1, ADR-014): la versión anterior medía
/// `Instant::now().elapsed()` — tiempo de PARED — y con ello el `ts` entraba
/// en el cuerpo FIRMADO del receipt: dos ejecuciones honestas del mismo
/// cómputo producían receipts distintos (medido: `ts=0` en `x86_64` nativo
/// vs `ts=10` en `aarch64` bajo QEMU, todo lo demás idéntico) y la verificación
/// cross-hardware era imposible por construcción.
#[derive(Debug, Clone)]
pub struct SimClock {
    ms: Cell<u64>,
}

impl SimClock {
    /// Crea el reloj en t=0.
    #[must_use]
    pub const fn new() -> Self {
        Self { ms: Cell::new(0) }
    }

    /// Milisegundos lógicos: devuelve el instante actual y avanza un tick.
    pub fn now_ms(&self) -> u64 {
        let now = self.ms.get();
        self.ms.set(now.saturating_add(TICK_MS));
        now
    }
}

impl Default for SimClock {
    fn default() -> Self {
        Self::new()
    }
}
