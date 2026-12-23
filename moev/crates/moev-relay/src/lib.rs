//! moev-relay — Nivel 1 de la red micro de validación: protocolo de
//! descubrimiento, relay y attestation.
//!
//! REGLA DEL NIVEL 1: el relay NO ejecuta inferencia — solo reenvía chunks
//! íntegros y adjunta la attestation del tramo (hash `blake3` del payload).
//! El firmware ESP32 (firmware/esp32-relay) implementa ESTE MISMO protocolo
//! sobre ESP-NOW; la lógica es compartida por diseño (no_std-compatible:
//! sin std, sin allocations globales, serde con heapless es tarea del
//! firmware — aquí la referencia con serde define el formato canónico).

use blake3::Hasher;
use serde::{Deserialize, Serialize};

/// Versión del protocolo de relay (cambio incompatible = bump).
pub const PROTOCOL_VERSION: u16 = 1;

/// Tamaño máximo de chunk reenviable (el relay descarta más grandes).
pub const MAX_CHUNK: usize = 1024;

/// Mensajes del protocolo Nivel 1 (formato canónico compartido con el
/// firmware ESP32).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Msg {
    /// Descubrimiento: nodo anuncia id y capacidad (relay: solo reenvío).
    Discovery {
        node_id: [u8; 8],
        caps: u16,
        proto: u16,
    },
    /// Chunk de pipeline (prefill/KV): índice, total y bytes.
    Chunk { seq: u32, total: u32, data: Vec<u8> },
    /// Attestation del tramo: hash de lo reenviado + id del relay.
    Attestation {
        relay_id: [u8; 8],
        chunk_hash: [u8; 32],
    },
    /// Ack de entrega del nodo destino.
    Ack { seq: u32 },
}

/// Attestation **legada sin clave** (`blake3(seq || total || data || relay_id)`).
///
/// **AVISO (`iter-64`, P0)**: no aporta autenticidad frente a un relay o MITM
/// malicioso porque no usa clave ni firma. Se mantiene solo por compatibilidad
/// con el vector histórico ESP-NOW v1; para mundo no confiable usa
/// [`sign_chunk_e2e`] y [`verify_chunk_e2e`] (`Ed25519` con dominio y sesión).
#[must_use]
// D-19: clippy::missing_const_for_fn (nursery) — blake3::Hasher::new/update
// no ofrecen garantía const estable entre versiones; se mantiene no-const.
#[allow(clippy::missing_const_for_fn)]
pub fn attestation(relay_id: &[u8; 8], seq: u32, total: u32, data: &[u8]) -> [u8; 32] {
    let mut h = Hasher::new();
    h.update(&seq.to_le_bytes());
    h.update(&total.to_le_bytes());
    h.update(data);
    h.update(relay_id);
    *h.finalize().as_bytes()
}

/// Bytes canónicos autenticables de un chunk E2E (`iter-64`, `MOEV-RELAY-CHUNK-1`).
#[must_use]
pub fn chunk_e2e_digest(
    session_id: u128,
    sender_id: &[u8; 8],
    seq: u64,
    total: u64,
    data: &[u8],
) -> [u8; 32] {
    let mut h = Hasher::new();
    h.update(b"MOEV-RELAY-CHUNK-1");
    h.update(&session_id.to_le_bytes());
    h.update(sender_id);
    h.update(&seq.to_le_bytes());
    h.update(&total.to_le_bytes());
    h.update(&(u64::try_from(data.len()).unwrap_or(u64::MAX)).to_le_bytes());
    h.update(data);
    *h.finalize().as_bytes()
}

/// Firma Ed25519 de extremo a extremo sobre un chunk (el relay no puede forjar).
#[must_use]
pub fn sign_chunk_e2e(
    signing_key: &ed25519_dalek::SigningKey,
    session_id: u128,
    sender_id: &[u8; 8],
    seq: u64,
    total: u64,
    data: &[u8],
) -> [u8; 64] {
    use ed25519_dalek::Signer as _;
    let digest = chunk_e2e_digest(session_id, sender_id, seq, total, data);
    signing_key.sign(&digest).to_bytes()
}

/// Verifica estrictamente (`verify_strict`) la firma Ed25519 E2E de un chunk
/// aplicando cotas de tamaño e índice (`data.len() <= MAX_CHUNK && total > 0 && seq < total`).
#[must_use]
pub fn verify_chunk_e2e(
    verifying_key: &ed25519_dalek::VerifyingKey,
    session_id: u128,
    sender_id: &[u8; 8],
    seq: u64,
    total: u64,
    data: &[u8],
    sig: &[u8; 64],
) -> bool {
    if data.len() > MAX_CHUNK || total == 0 || seq >= total {
        return false;
    }
    let digest = chunk_e2e_digest(session_id, sender_id, seq, total, data);
    let signature = ed25519_dalek::Signature::from_bytes(sig);
    verifying_key.verify_strict(&digest, &signature).is_ok()
}

/// Ventana deslizante anti-replay `u64` alineada con [`sign_chunk_e2e`] /
/// [`verify_chunk_e2e`] (`PR-J`, `iter-67`).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SlidingReplayWindowU64 {
    last_seq: Option<u64>,
    bitmap: u64,
}

impl SlidingReplayWindowU64 {
    /// Crea una ventana vacía.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            last_seq: None,
            bitmap: 0,
        }
    }

    /// Registra `seq` solo si es nueva o está dentro de `[max_seq - 63, max_seq]`.
    ///
    /// # Errors
    /// [`RelayError::ReplayDetected`] si es duplicada o antigua.
    pub fn admit(&mut self, seq: u64) -> Result<(), RelayError> {
        let Some(last) = self.last_seq else {
            self.last_seq = Some(seq);
            self.bitmap = 1;
            return Ok(());
        };
        if seq > last {
            let diff = seq - last;
            if diff >= 64 {
                self.bitmap = 1;
            } else {
                self.bitmap = (self.bitmap << diff) | 1;
            }
            self.last_seq = Some(seq);
            return Ok(());
        }
        let diff = last - seq;
        if diff >= 64 {
            return Err(RelayError::ReplayDetected {
                seq: u32::try_from(seq).unwrap_or(u32::MAX),
                last: u32::try_from(last).unwrap_or(u32::MAX),
            });
        }
        let mask = 1_u64 << diff;
        if self.bitmap & mask != 0 {
            return Err(RelayError::ReplayDetected {
                seq: u32::try_from(seq).unwrap_or(u32::MAX),
                last: u32::try_from(last).unwrap_or(u32::MAX),
            });
        }
        self.bitmap |= mask;
        Ok(())
    }
}

/// Verifica tamaño/índice/firma Ed25519 E2E y admite en la ventana anti-replay solo
/// cuando la firma es válida (RFC 6479 §3).
///
/// # Errors
/// [`RelayError`] si el chunk es demasiado grande, la firma/índice es inválida
/// o se detecta un replay.
#[allow(clippy::too_many_arguments)]
pub fn verify_and_admit_e2e(
    window: &mut SlidingReplayWindowU64,
    verifying_key: &ed25519_dalek::VerifyingKey,
    session_id: u128,
    sender_id: &[u8; 8],
    seq: u64,
    total: u64,
    data: &[u8],
    sig: &[u8; 64],
) -> Result<(), RelayError> {
    if data.len() > MAX_CHUNK {
        return Err(RelayError::ChunkTooLarge);
    }
    if !verify_chunk_e2e(verifying_key, session_id, sender_id, seq, total, data, sig) {
        return Err(RelayError::AttestationMismatch);
    }
    window.admit(seq)
}

/// Guard de replay (B4, iter-10): los chunks de un mismo emisor llegan con
/// `seq` estrictamente creciente; reenviar un chunk válido capturado (seq ≤
/// último visto) se rechaza como replay.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ReplayGuard {
    last_seq: Option<u32>,
}

impl ReplayGuard {
    /// Nuevo guard por emisor (sin historial).
    #[must_use]
    pub const fn new() -> Self {
        Self { last_seq: None }
    }

    /// Admite el siguiente chunk si `seq` es estrictamente mayor que el
    /// último visto. Un replay (seq repetida o vieja) → `Err`.
    ///
    /// # Errors
    /// [`RelayError::ReplayDetected`] si `seq` no avanza.
    pub const fn admit(&mut self, seq: u32) -> Result<(), RelayError> {
        if let Some(last) = self.last_seq {
            if seq <= last {
                return Err(RelayError::ReplayDetected { seq, last });
            }
        }
        self.last_seq = Some(seq);
        Ok(())
    }
}

/// Ventana deslizante anti-replay de 64 posiciones sin desplazamiento de
/// bitmap (inspirada en RFC 6479 / `WireGuard`, iter-48).
///
/// Adecuada para enlaces con reordenamiento benigno (UDP / ESP-NOW): admite
/// paquetes fuera de orden dentro de `[max_seq - 63, max_seq]` exactamente una
/// vez, descarta duplicados y paquetes demasiado antiguos (`diff >= 64`).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SlidingReplayWindow {
    last_seq: Option<u32>,
    bitmap: u64,
}

impl SlidingReplayWindow {
    /// Crea una ventana vacía.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            last_seq: None,
            bitmap: 0,
        }
    }

    /// Comprueba y registra `seq` (solo debe invocarse tras validar la
    /// integridad/attestation del chunk, conforme a RFC 6479 §3).
    ///
    /// # Errors
    /// [`RelayError::ReplayDetected`] si `seq` es duplicada o quedó fuera de la ventana.
    pub const fn admit(&mut self, seq: u32) -> Result<(), RelayError> {
        let Some(last) = self.last_seq else {
            self.last_seq = Some(seq);
            self.bitmap = 1;
            return Ok(());
        };
        if seq > last {
            let diff = seq - last;
            if diff >= 64 {
                self.bitmap = 1;
            } else {
                self.bitmap = (self.bitmap << diff) | 1;
            }
            self.last_seq = Some(seq);
            return Ok(());
        }
        let diff = last - seq;
        if diff >= 64 {
            return Err(RelayError::ReplayDetected { seq, last });
        }
        let mask = 1_u64 << diff;
        if self.bitmap & mask != 0 {
            return Err(RelayError::ReplayDetected { seq, last });
        }
        self.bitmap |= mask;
        Ok(())
    }
}

/// Límite de conexiones por peer (B4, iter-10): resource exhaustion — un
/// peer que abre conexiones sin fin se corta tras `max_conns`; el excedente
/// se rechaza (se cuenta y se cierra de inmediato).
///
/// # Errors
/// Devuelve [`std::io::Error`] del accept subyacente (distinto del límite
/// alcanzado).
pub fn accept_with_limit(
    listener: &std::net::TcpListener,
    max_conns: usize,
    total_budget: usize,
) -> std::io::Result<(usize, usize)> {
    let (mut accepted, mut rejected) = (0_usize, 0_usize);
    while accepted + rejected < total_budget {
        let (stream, _addr) = listener.accept()?;
        if accepted < max_conns {
            accepted += 1;
        } else {
            rejected += 1; // rechazo: cierre inmediato
        }
        drop(stream);
    }
    Ok((accepted, rejected))
}

/// Variante de [`accept_with_limit`] acotada en el tiempo (tests y sondas).
///
/// Acepta en modo no bloqueante y termina cuando alcanza `total_budget` o
/// cuando pasa `idle_timeout` sin ninguna conexión nueva. Evita que un cliente
/// que no logra completar `total_budget` conexiones (p. ej. puertos efímeros
/// agotados en `TIME_WAIT` en Windows) deje el hilo bloqueado en `accept()`.
///
/// # Errors
/// Errores de E/S del `accept` distintos de `WouldBlock`.
pub fn accept_with_limit_idle(
    listener: &std::net::TcpListener,
    max_conns: usize,
    total_budget: usize,
    idle_timeout: std::time::Duration,
) -> std::io::Result<(usize, usize)> {
    listener.set_nonblocking(true)?;
    let (mut accepted, mut rejected) = (0_usize, 0_usize);
    let mut idle_since = std::time::Instant::now();
    let mut empty_polls = 0_u32;
    let result = loop {
        if accepted + rejected >= total_budget {
            break Ok((accepted, rejected));
        }
        match listener.accept() {
            Ok((stream, _addr)) => {
                if accepted < max_conns {
                    accepted += 1;
                } else {
                    rejected += 1;
                }
                drop(stream);
                idle_since = std::time::Instant::now();
                empty_polls = 0;
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if idle_since.elapsed() >= idle_timeout {
                    break Ok((accepted, rejected));
                }
                empty_polls = empty_polls.saturating_add(1);
                if empty_polls < 64 {
                    std::thread::yield_now();
                } else {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            }
            Err(e) => break Err(e),
        }
    };
    let _ = listener.set_nonblocking(false);
    result
}

/// Error del relay (enum cerrado).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayError {
    /// El chunk excede `MAX_CHUNK`.
    ChunkTooLarge,
    /// Replay: chunk con seq repetida o vieja de un mismo emisor (iter-10).
    ReplayDetected {
        /// Seq rechazada.
        seq: u32,
        /// Última seq admitida del emisor.
        last: u32,
    },
    /// La attestation no coincide con el payload reenviado.
    AttestationMismatch,
    /// Versión de protocolo no soportada.
    BadVersion,
}

impl core::fmt::Display for RelayError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::ChunkTooLarge => write!(f, "chunk excede MAX_CHUNK"),
            Self::ReplayDetected { seq, last } => {
                write!(f, "replay detectado: seq {seq} ≤ última {last}")
            }
            Self::AttestationMismatch => write!(f, "attestation no coincide"),
            Self::BadVersion => write!(f, "versión de protocolo no soportada"),
        }
    }
}

/// Valida un chunk contra la attestation declarada (lógica compartida
/// Linux/`ESP32`). El relay la aplica ANTES de reenviar; el destino la
/// reaplica al recibir.
///
/// # Errors
/// Devuelve [`RelayError::ChunkTooLarge`] si excede `MAX_CHUNK` y
/// [`RelayError::AttestationMismatch`] si el hash no coincide.
pub fn verify_chunk(
    relay_id: &[u8; 8],
    seq: u32,
    total: u32,
    data: &[u8],
    claimed: &[u8; 32],
) -> Result<(), RelayError> {
    if data.len() > MAX_CHUNK {
        return Err(RelayError::ChunkTooLarge);
    }
    let expect = attestation(relay_id, seq, total, data);
    if expect != *claimed {
        return Err(RelayError::AttestationMismatch);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attestation_detecta_mutacion() {
        let rid = [1u8; 8];
        let a = attestation(&rid, 0, 1, b"hola");
        assert!(verify_chunk(&rid, 0, 1, b"hola", &a).is_ok());
        assert_eq!(
            verify_chunk(&rid, 0, 1, b"holb", &a),
            Err(RelayError::AttestationMismatch)
        );
        assert_eq!(
            verify_chunk(&rid, 1, 1, b"hola", &a),
            Err(RelayError::AttestationMismatch)
        );
    }

    #[test]
    fn chunk_grande_rechazado() {
        let rid = [2u8; 8];
        let big = vec![0u8; MAX_CHUNK + 1];
        let a = attestation(&rid, 0, 1, &big);
        assert_eq!(
            verify_chunk(&rid, 0, 1, &big, &a),
            Err(RelayError::ChunkTooLarge)
        );
    }

    #[test]
    fn sliding_window_rfc6479_admite_reorden_y_bloquea_replay() {
        let mut w = SlidingReplayWindow::new();
        assert!(w.admit(10).is_ok());
        assert!(w.admit(8).is_ok(), "reorden dentro de ventana permitido");
        assert!(w.admit(8).is_err(), "duplicado dentro de ventana rechazado");
        assert!(
            w.admit(10).is_err(),
            "duplicado en borde superior rechazado"
        );
        assert!(w.admit(100).is_ok(), "salto >= 64 limpia ventana");
        assert!(w.admit(36).is_err(), "paquete antiguo diff=64 rechazado");
        assert!(w.admit(37).is_ok(), "paquete en borde diff=63 permitido");
    }

    /// Cliente de prueba con cierre PASIVO: espera el FIN del servidor antes
    /// de soltar el socket (así el cliente no entra en `TIME_WAIT`).
    fn connect_and_wait_fin(addr: std::net::SocketAddr) -> bool {
        use std::io::Read as _;
        let Ok(mut s) = std::net::TcpStream::connect(addr) else {
            return false;
        };
        let mut b = [0_u8; 1];
        let _ = s.read(&mut b);
        true
    }

    #[test]
    fn accept_with_limit_bloqueante_cuenta_aceptadas_y_rechazadas() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let l2 = listener.try_clone().unwrap();
        let h = std::thread::spawn(move || accept_with_limit(&l2, 2, 5).unwrap());
        for _ in 0..5 {
            assert!(connect_and_wait_fin(addr));
        }
        assert_eq!(h.join().unwrap(), (2, 3));
    }

    #[test]
    fn accept_with_limit_idle_no_bloquea_sin_cliente_y_corta_en_limite() {
        use std::time::{Duration, Instant};
        let solo = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let t0 = Instant::now();
        let (a, r) = accept_with_limit_idle(&solo, 2, 10, Duration::from_millis(30)).unwrap();
        assert_eq!((a, r), (0, 0));
        assert!(t0.elapsed() < Duration::from_secs(5));

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let l2 = listener.try_clone().unwrap();
        let h = std::thread::spawn(move || {
            accept_with_limit_idle(&l2, 2, 100, Duration::from_millis(50)).unwrap()
        });
        for _ in 0..5 {
            assert!(connect_and_wait_fin(addr));
        }
        assert_eq!(h.join().unwrap(), (2, 3));
    }
}

/// CAOS iter-11 (escenario 19): watch de transferencia de chunk — si el
/// chunk no llega dentro de [`CHUNK_TIMEOUT_MS`], la transferencia se
/// reasigna a otro relay (el emisor re-solicita).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkWatch {
    /// Seq del chunk pendiente.
    pub seq: u32,
    /// Total de chunks de la transferencia.
    pub total: u32,
    /// Marca temporal (ms) de la primera solicitud.
    pub first_seen_ms: u64,
}

/// Timeout de chunk antes de reasignar (mandato caos: 30 s).
pub const CHUNK_TIMEOUT_MS: u64 = 30_000;

impl ChunkWatch {
    /// ¿Venció el timeout y toca reasignar la transferencia?
    #[must_use]
    pub const fn reassign_due(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.first_seen_ms) > CHUNK_TIMEOUT_MS
    }
}
