//! moev-esp32-relay — firmware no_std del NIVEL 1 de la red micro de moev:
//! relay de validación sobre ESP-NOW para ESP32 (xtensa-esp32-none-elf).
//!
//! REGLA DEL NIVEL 1 (crates/moev-relay/src/lib.rs:1-9): el relay NO ejecuta
//! inferencia — solo descubrimiento, relay de chunks íntegros y attestation
//! del tramo. Este firmware implementa EL MISMO protocolo que moev-relay,
//! compartido por diseño (no por binarios): PROTOCOL_VERSION = 1,
//! MAX_CHUNK = 1024 y attestation blake3 byte-a-byte idéntica (misma
//! concatenación, mismo orden, mismo endianness).
//!
//! ESTADO: esqueleto de referencia; NO COMPROBADO hasta desbloqueo.
//! El sandbox que generó este archivo NO tiene toolchain xtensa ni hardware
//! ESP32: NADA de lo que hay aquí fue compilado ni ejecutado. El skeleton es
//! DISEÑO COMPARTIDO del protocolo, NO evidencia de ejecución. Ver README.md.
//!
//! Reglas que respeta este skeleton:
//! - no_std / no_main (se levantan vía cfg_attr para permitir tests de host).
//! - SIN alloc y SIN heap de protocolo: todos los buffers del protocolo son
//!   stack o static heapless. El único heap permitido es el mínimo interno
//!   que exige esp-wifi (ver Cargo.toml, esp-alloc).
//! - NO inferencia: este crate no contiene modelo, pesos ni KV-cache; solo
//!   protocolo Nivel 1.
//!
//! Estructura (archivo único a propósito; al desbloquear puede dividirse en
//! protocol.rs / codec.rs / relay.rs / hal.rs):
//! - `protocol` — constantes y mensajes IGUALES a moev-relay (con
//!   heapless::Vec en lugar de Vec), attestation y verify_chunk idénticos.
//! - `codec` — wire binario compacto de ESP-NOW, documentado byte a byte.
//! - `json` (opcional, feature "json") — formato canónico serde compartido.
//! - `relay` — máquina de estados Init → Discover → Relay ⇄ Report, pura,
//!   sin HAL (entra por el trait Transport).
//! - `hal` (solo xtensa) — STUBS ESP-NOW con TODO marcados: wifi init,
//!   canal, MAC, send/recv, fragmentación.
//! - `tests` (host) — pruebas de protocolo/codec/máquina, NO ejecutadas
//!   todavía en este sandbox (desbloqueo: `cargo test`).

#![cfg_attr(not(test), no_std)]#![cfg_attr(not(test), no_main)]
// Skeleton: varios elementos existen como diseño y solo se usan tras el
// desbloqueo (HAL xtensa) o en pruebas; se silencia dead_code hasta entonces.
#![allow(dead_code)]
// App descriptor para el bootloader ESP-IDF 2nd stage (espflash save-image
// --merge lo exige): versiones, fecha de build y hash del binario.
#[cfg(all(target_arch = "xtensa", not(test)))]
esp_bootloader_esp_idf::esp_app_desc!();


// ============================== protocolo ==============================
// PARIDAD CON crates/moev-relay/src/lib.rs — NO CAMBIAR SIN BUMP DE
// PROTOCOL_VERSION. Las citas "lib.rs:N" apuntan a la revisión del archivo
// leída por el subagente B6 (iteración 9) el 2026-12-09.
pub mod protocol {
    //! Constantes, mensajes y attestation — espejo de
    //! crates/moev-relay/src/lib.rs en no_std (heapless, sin alloc).

    use blake3::Hasher;
    use heapless::Vec as HVec;

    /// IGUAL que moev-relay::PROTOCOL_VERSION (lib.rs:15). Cambio
    /// incompatible del protocolo = bump de versión.
    pub const PROTOCOL_VERSION: u16 = 1;

    /// IGUAL que moev-relay::MAX_CHUNK (lib.rs:18): el relay descarta los
    /// chunks más grandes (nunca los trunca).
    pub const MAX_CHUNK: usize = 1024;

    /// Capacidad heapless del `data` de Chunk: == MAX_CHUNK. Sustituye al
    /// `Vec<u8>` del crate de referencia (sin alloc, tamaño inline).
    pub const CHUNK_DATA_CAP: usize = MAX_CHUNK;

    /// Tipo heapless del payload de Chunk (en moev-relay es Vec<u8>).
    pub type ChunkData = HVec<u8, CHUNK_DATA_CAP>;

    /// caps anunciado en Discovery para un relay Nivel 1 (bit 0: solo
    /// reenvío, SIN inferencia). Resto de bits reservados.
    pub const CAPS_RELAY: u16 = 0x0001;

    /// Vector dorado de compatibilidad byte-a-byte con moev-relay:
    /// attestation(&[1u8; 8], 0, 1, b"hola").
    /// Calculado FUERA del firmware (python-blake3, sandbox, 2026-12-09)
    /// sobre la MISMA concatenación de bytes que lib.rs:40-43:
    ///   blake3( seq_le(0) || total_le(1) || b"hola" || [1u8; 8] ).
    /// NO COMPROBADO en placa: el self-test de Init lo recalcula al boot.
    pub const GOLDEN_ATTESTATION: [u8; 32] = [
        0x66, 0x51, 0xbf, 0x45, 0x48, 0x0a, 0x44, 0xfd, 0x12, 0xf9, 0xd9, 0xe5,
        0x6f, 0x4e, 0x05, 0x11, 0xa4, 0xc2, 0x7c, 0xa7, 0xb4, 0x61, 0x46, 0x99,
        0x0d, 0x17, 0x24, 0xaf, 0x1e, 0xae, 0x31, 0xb3,
    ];

    /// Mensajes del protocolo Nivel 1 — IGUAL que moev-relay::Msg
    /// (lib.rs:23-32) con `heapless::Vec` en lugar de `Vec` (sin alloc).
    /// Con la feature opcional "json" deriva el formato canónico serde
    /// compartido con el crate de referencia (JSON externamente etiquetado).
    #[derive(Debug, Clone, PartialEq, Eq)]
    #[cfg_attr(feature = "json", derive(serde::Serialize, serde::Deserialize))]
    pub enum Msg {
        /// Descubrimiento: nodo anuncia id y capacidad (relay: solo reenvío).
        Discovery { node_id: [u8; 8], caps: u16, proto: u16 },
        /// Chunk de pipeline (prefill/KV): índice, total y bytes.
        Chunk { seq: u32, total: u32, data: ChunkData },
        /// Attestation del tramo: hash de lo reenviado + id del relay.
        Attestation { relay_id: [u8; 8], chunk_hash: [u8; 32] },
        /// Ack de entrega del nodo destino.
        Ack { seq: u32 },
    }

    /// Attestation del tramo — IGUAL que moev-relay::attestation
    /// (lib.rs:38-45): blake3 sobre seq.to_le_bytes() || total.to_le_bytes()
    /// || data || relay_id, EN ESE ORDEN. El nodo destino la recalcula y
    /// compara; si no coincide, el tramo se descarta (integridad end-to-end
    /// sin confiar en el relay; lib.rs:34-36).
    /// ⚠️ BYTE-A-BYTE idéntica a moev-relay: NO reordenar, NO cambiar
    /// endianness, NO añadir campos, NO anteponer/posponer bytes.
    #[must_use]
    pub fn attestation(relay_id: &[u8; 8], seq: u32, total: u32, data: &[u8]) -> [u8; 32] {
        let mut h = Hasher::new();
        h.update(&seq.to_le_bytes());
        h.update(&total.to_le_bytes());
        h.update(data);
        h.update(relay_id);
        *h.finalize().as_bytes()
    }

    /// Self-test de boot: recomputa el vector dorado con el backend blake3
    /// de la placa. Si devuelve false, el firmware NO debe relayar (fallo
    /// ruidoso: el hash local no coincide con moev-relay).
    #[must_use]
    pub fn selftest_attestation() -> bool {
        attestation(&[1u8; 8], 0, 1, b"hola") == GOLDEN_ATTESTATION
    }

    /// Errores del relay — IGUAL que moev-relay::RelayError (lib.rs:49-56),
    /// enum cerrado.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum RelayError {
        /// El chunk excede MAX_CHUNK.
        ChunkTooLarge,
        /// La attestation no coincide con el payload reenviado.
        AttestationMismatch,
        /// Versión de protocolo no soportada.
        BadVersion,
    }

    impl core::fmt::Display for RelayError {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            match self {
                RelayError::ChunkTooLarge => core::write!(f, "chunk excede MAX_CHUNK"),
                RelayError::AttestationMismatch => core::write!(f, "attestation no coincide"),
                RelayError::BadVersion => core::write!(f, "versión de protocolo no soportada"),
            }
        }
    }

    /// Valida un chunk contra la attestation declarada — IGUAL que
    /// moev-relay::verify_chunk (lib.rs:71-86). El relay la aplica ANTES de
    /// reenviar; el destino la reaplica al recibir.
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
}

// ============================ codec binario ============================
pub mod codec {
    //! Wire compacto de ESP-NOW del skeleton. El formato CANÓNICO compartido
    //! con moev-relay es el serde JSON externamente etiquetado (feature
    //! "json", módulo `json`); este binario es el formato in-band de ESP-NOW
    //! y está definido aquí byte a byte. TODO(desbloqueo): validar el wire
    //! con el equipo antes de un despliegue multi-nodo.

    use super::protocol::{ChunkData, Msg, MAX_CHUNK};
    use heapless::Vec as HVec;

    /// Tamaño máximo codificado: 1 (tag) + 10 (cabecera Chunk) + MAX_CHUNK.
    pub const MAX_ENCODED: usize = 1 + 10 + MAX_CHUNK; // 1035

    /// Buffer heapless de un frame codificado (stack o static, sin heap).
    pub type EncodedBuf = HVec<u8, MAX_ENCODED>;

    // Tag de variante (primer byte del frame). Parte del wire: NO reciclar.
    pub const TAG_DISCOVERY: u8 = 0x01;
    pub const TAG_CHUNK: u8 = 0x02;
    pub const TAG_ATTESTATION: u8 = 0x03;
    pub const TAG_ACK: u8 = 0x04;

    /// Errores del codec (locales del firmware; NO alteran RelayError del
    /// crate de referencia).
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum CodecError {
        /// Frame vacío.
        Empty,
        /// Tag de variante desconocido.
        BadTag,
        /// Payload más corto de lo que la variante exige.
        Short,
        /// El `len` declarado del Chunk excede MAX_CHUNK.
        ChunkTooLarge,
        /// El buffer heapless de salida no alcanza.
        Overflow,
    }

    /// Codifica `msg` en `out` (se limpia antes). Layout del frame:
    /// ```text
    /// [tag u8]
    /// Discovery:   node_id[8] | caps u16 LE | proto u16 LE
    /// Chunk:       seq u32 LE | total u32 LE | len u16 LE | data[len]
    /// Attestation: relay_id[8] | chunk_hash[32]
    /// Ack:         seq u32 LE
    /// ```
    pub fn encode(msg: &Msg, out: &mut EncodedBuf) -> Result<(), CodecError> {
        out.clear();
        match msg {
            Msg::Discovery { node_id, caps, proto } => {
                out.push(TAG_DISCOVERY).map_err(|_| CodecError::Overflow)?;
                out.extend_from_slice(node_id).map_err(|_| CodecError::Overflow)?;
                out.extend_from_slice(&caps.to_le_bytes()).map_err(|_| CodecError::Overflow)?;
                out.extend_from_slice(&proto.to_le_bytes()).map_err(|_| CodecError::Overflow)?;
                Ok(())
            }
            Msg::Chunk { seq, total, data } => {
                if data.len() > MAX_CHUNK {
                    return Err(CodecError::ChunkTooLarge);
                }
                out.push(TAG_CHUNK).map_err(|_| CodecError::Overflow)?;
                out.extend_from_slice(&seq.to_le_bytes()).map_err(|_| CodecError::Overflow)?;
                out.extend_from_slice(&total.to_le_bytes()).map_err(|_| CodecError::Overflow)?;
                let len = data.len() as u16;
                out.extend_from_slice(&len.to_le_bytes()).map_err(|_| CodecError::Overflow)?;
                out.extend_from_slice(data).map_err(|_| CodecError::Overflow)?;
                Ok(())
            }
            Msg::Attestation { relay_id, chunk_hash } => {
                out.push(TAG_ATTESTATION).map_err(|_| CodecError::Overflow)?;
                out.extend_from_slice(relay_id).map_err(|_| CodecError::Overflow)?;
                out.extend_from_slice(chunk_hash).map_err(|_| CodecError::Overflow)?;
                Ok(())
            }
            Msg::Ack { seq } => {
                out.push(TAG_ACK).map_err(|_| CodecError::Overflow)?;
                out.extend_from_slice(&seq.to_le_bytes()).map_err(|_| CodecError::Overflow)?;
                Ok(())
            }
        }
    }

    /// Decodifica un frame completo en un Msg (buffers heapless, sin heap).
    pub fn decode(buf: &[u8]) -> Result<Msg, CodecError> {
        let tag = *buf.first().ok_or(CodecError::Empty)?;
        let p = &buf[1..];
        match tag {
            TAG_DISCOVERY => {
                if p.len() < 12 {
                    return Err(CodecError::Short);
                }
                let mut node_id = [0u8; 8];
                node_id.copy_from_slice(&p[0..8]);
                let caps = u16::from_le_bytes([p[8], p[9]]);
                let proto = u16::from_le_bytes([p[10], p[11]]);
                Ok(Msg::Discovery { node_id, caps, proto })
            }
            TAG_CHUNK => {
                if p.len() < 10 {
                    return Err(CodecError::Short);
                }
                let seq = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
                let total = u32::from_le_bytes([p[4], p[5], p[6], p[7]]);
                let len = u16::from_le_bytes([p[8], p[9]]) as usize;
                if len > MAX_CHUNK {
                    return Err(CodecError::ChunkTooLarge);
                }
                if p.len() < 10 + len {
                    return Err(CodecError::Short);
                }
                let mut data: ChunkData = ChunkData::new();
                data.extend_from_slice(&p[10..10 + len]).map_err(|_| CodecError::Overflow)?;
                Ok(Msg::Chunk { seq, total, data })
            }
            TAG_ATTESTATION => {
                if p.len() < 40 {
                    return Err(CodecError::Short);
                }
                let mut relay_id = [0u8; 8];
                relay_id.copy_from_slice(&p[0..8]);
                let mut chunk_hash = [0u8; 32];
                chunk_hash.copy_from_slice(&p[8..40]);
                Ok(Msg::Attestation { relay_id, chunk_hash })
            }
            TAG_ACK => {
                if p.len() < 4 {
                    return Err(CodecError::Short);
                }
                let seq = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
                Ok(Msg::Ack { seq })
            }
            _ => Err(CodecError::BadTag),
        }
    }
}

// ============ formato canónico JSON (opcional, feature "json") ============
#[cfg(feature = "json")]
pub mod json {
    //! Con la feature opcional "json": formato canónico serde compartido con
    //! crates/moev-relay (JSON externamente etiquetado). NO COMPROBADO: se
    //! valida en host al desbloquear (`cargo test --features json`). NO es
    //! el wire de ESP-NOW (ese es el binario de `codec`): el JSON va para
    //! puentes/trazas Linux↔ESP32 y un Chunk máximo NO cabe en un frame
    //! ESP-NOW (250 B).

    use super::protocol::Msg;
    use heapless::Vec as HVec;

    /// Buffer heapless para el JSON de un Msg máximo (con escapes; AJUSTAR
    /// tras validar en host).
    pub const MAX_JSON: usize = 4096;

    /// Codifica al formato canónico. AJUSTAR: firma exacta de
    /// serde-json-core 0.7 (to_vec/to_string con buffers const-generic) al
    /// desbloquear.
    pub fn encode(msg: &Msg) -> Result<HVec<u8, MAX_JSON>, ()> {
        serde_json_core::to_vec(msg).map_err(|_| ())
    }
}

// ========================= máquina de estados =========================
pub mod relay {
    //! Núcleo del relay: máquina de estados pura y determinista (sin HAL,
    //! sin heap, sin std, SIN inferencia). Todo el transporte entra por el
    //! trait `Transport`, así el mismo código corre sobre ESP-NOW (placa) y
    //! sobre colas heapless en memoria (tests de host).

    use super::protocol::{
        self, ChunkData, Msg, RelayError, CAPS_RELAY, MAX_CHUNK, PROTOCOL_VERSION,
    };
    use heapless::Vec as HVec;

    /// MAC de 6 bytes (identidad ESP-NOW).
    pub type MacAddr = [u8; 6];

    /// MAC de broadcast ESP-NOW.
    pub const BROADCAST_MAC: MacAddr = [0xFF; 6];

    /// Periodo del beacon Discovery, en ticks (diseño: 1 tick ≈ 10 ms ⇒
    /// ≈1 s). TODO(desbloqueo): fijar el tick real del timer en hal.
    pub const DISCOVERY_PERIOD_TICKS: u32 = 100;

    /// Ticks en Discover antes de pasar a Relay (≥ 1 periodo de beacon para
    /// que la red micro vea al relay).
    pub const DISCOVERY_WARMUP_TICKS: u32 = DISCOVERY_PERIOD_TICKS;

    /// Capacidad heapless de la tabla de peers descubiertos.
    pub const MAX_PEERS: usize = 8;

    /// Transporte no bloqueante del protocolo. En la placa se implementa
    /// sobre ESP-NOW (módulo `hal`, TODO desbloqueo); en pruebas de host,
    /// sobre colas heapless en memoria (cfg(test)).
    pub trait Transport {
        /// Encola un frame para `dst`. Devuelve true si el frame fue
        /// aceptado en la cola TX (ESP-NOW es fire-and-forget: la entrega
        /// real la confirma el peer con el Ack del protocolo). false = cola
        /// llena / no enviado.
        fn send(&mut self, dst: MacAddr, msg: &Msg) -> bool;

        /// Siguiente frame entrante ya decodificado, sin bloquear.
        fn recv(&mut self) -> Option<(MacAddr, Msg)>;
    }

    /// Peer descubierto vía ESP-NOW (tabla estática, sin heap).
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct PeerEntry {
        pub mac: MacAddr,
        /// id lógico de 8 B anunciado en Discovery.
        pub node_id: [u8; 8],
        pub caps: u16,
        pub proto: u16,
    }

    /// Estados del relay: Init → Discover → Relay ⇄ Report.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum State {
        /// Bring-up (hal): heap wifi, esp-wifi init, canal, MAC.
        Init,
        /// Broadcast ESP-NOW periódico + registro de peers.
        Discover,
        /// Recibe Chunk → valida tamaño ≤ MAX_CHUNK → recalcula attestation
        /// → reenvía → emite Attestation.
        Relay,
        /// Responde el Ack del tramo y vuelve a Relay.
        Report,
    }

    /// Resultado observable de un step (para logs y tests; sin inferencia).
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Action {
        Nada,
        /// Se envió beacon Discovery (broadcast).
        Beacon { peers_conocidos: usize },
        /// Tramo relayado: Chunk reenviado + Attestation emitida.
        TramoRelay { seq: u32 },
        /// Ack del tramo respondido al origen.
        AckTramo { seq: u32 },
        /// Frame rechazado por una regla del protocolo.
        Rechazado(RelayError),
    }

    /// Núcleo del relay (todo static/stack: sin heap, sin alloc).
    pub struct RelayCore {
        pub state: State,
        /// Identidad del relay (8 B). En placa se deriva de la MAC propia
        /// (hal::mac_relay_id, TODO); la attestation la liga al tramo.
        pub relay_id: [u8; 8],
        /// Tick del último beacon enviado (comparación con wrapping).
        tick_beacon_prev: u32,
        /// Tick de entrada al estado actual.
        tick_state: u32,
        /// Tabla de peers descubiertos (heapless, sin heap).
        peers: HVec<PeerEntry, MAX_PEERS>,
        /// Dedup mínima anti-bucle: último seq reenviado.
        /// TODO(desbloqueo): ventana de seq por peer (heapless) en su lugar.
        last_seq_relayed: Option<u32>,
        /// (dst, seq) del Ack pendiente en estado Report.
        pending_ack: Option<(MacAddr, u32)>,
    }

    impl RelayCore {
        pub fn new(relay_id: [u8; 8]) -> Self {
            Self {
                state: State::Init,
                relay_id,
                tick_beacon_prev: 0,
                tick_state: 0,
                peers: HVec::new(),
                last_seq_relayed: None,
                pending_ack: None,
            }
        }

        /// Número de peers descubiertos (para logs/tests).
        pub fn peers_len(&self) -> usize {
            self.peers.len()
        }

        /// Un paso de la máquina de estados. `now_tick` es un contador
        /// monótono que provee el HAL (diseño: 1 tick ≈ 10 ms). NO inferencia.
        pub fn step(&mut self, radio: &mut dyn Transport, now_tick: u32) -> Action {
            match self.state {
                State::Init => {
                    // El bring-up real (wifi init, canal, MAC) lo hace el HAL
                    // ANTES del primer step (TODO en módulo hal). Aquí:
                    // self-test de attestation y paso a Discover.
                    if !protocol::selftest_attestation() {
                        // TODO(log): en placa, abortar ruidosamente (ver
                        // README, invariante 1).
                        return Action::Rechazado(RelayError::AttestationMismatch);
                    }
                    self.tick_beacon_prev = now_tick;
                    self.go(State::Discover, now_tick);
                    Action::Nada
                }
                State::Discover => {
                    let mut act = self.maybe_beacon(radio, now_tick);
                    if let Some((from, msg)) = radio.recv() {
                        act = self.on_msg(radio, now_tick, from, &msg);
                    }
                    if now_tick.saturating_sub(self.tick_state) >= DISCOVERY_WARMUP_TICKS {
                        self.go(State::Relay, now_tick);
                    }
                    act
                }
                State::Relay => {
                    // El beacon periódico continúa en Relay para que nodos
                    // nuevos descubran al relay.
                    let mut act = self.maybe_beacon(radio, now_tick);
                    if let Some((from, msg)) = radio.recv() {
                        act = self.on_msg(radio, now_tick, from, &msg);
                    }
                    act
                }
                State::Report => {
                    if let Some((dst, seq)) = self.pending_ack.take() {
                        let sent = radio.send(dst, &Msg::Ack { seq });
                        self.go(State::Relay, now_tick);
                        if sent {
                            Action::AckTramo { seq }
                        } else {
                            // TODO(desbloqueo): reintento con backoff.
                            Action::Nada
                        }
                    } else {
                        self.go(State::Relay, now_tick);
                        Action::Nada
                    }
                }
            }
        }

        fn go(&mut self, s: State, now_tick: u32) {
            self.state = s;
            self.tick_state = now_tick;
        }

        fn maybe_beacon(&mut self, radio: &mut dyn Transport, now_tick: u32) -> Action {
            if now_tick.wrapping_sub(self.tick_beacon_prev) >= DISCOVERY_PERIOD_TICKS {
                self.tick_beacon_prev = now_tick;
                let beacon = Msg::Discovery {
                    node_id: self.relay_id,
                    caps: CAPS_RELAY,
                    proto: PROTOCOL_VERSION,
                };
                if radio.send(BROADCAST_MAC, &beacon) {
                    return Action::Beacon { peers_conocidos: self.peers.len() };
                }
                // TODO(desbloqueo): reintento en el siguiente tick.
            }
            Action::Nada
        }

        fn on_msg(
            &mut self,
            radio: &mut dyn Transport,
            now_tick: u32,
            from: MacAddr,
            msg: &Msg,
        ) -> Action {
            match msg {
                Msg::Discovery { node_id, caps, proto } => {
                    if *proto != PROTOCOL_VERSION {
                        return Action::Rechazado(RelayError::BadVersion);
                    }
                    self.register_peer(from, *node_id, *caps, *proto);
                    Action::Nada
                }
                Msg::Chunk { seq, total, data } => {
                    self.on_chunk(radio, now_tick, from, *seq, *total, data)
                }
                // Attestation/Ack entrantes: el relay Nivel 1 no los procesa
                // aquí (el nodo destino recalcula end-to-end; lib.rs:34-36).
                // TODO(desbloqueo): decidir si el relay encadena attestations
                // upstream con protocol::verify_chunk.
                Msg::Attestation { .. } | Msg::Ack { .. } => Action::Nada,
            }
        }

        fn on_chunk(
            &mut self,
            radio: &mut dyn Transport,
            now_tick: u32,
            from: MacAddr,
            seq: u32,
            total: u32,
            data: &ChunkData,
        ) -> Action {
            // (1) Tamaño: ChunkData ya impone CHUNK_DATA_CAP == MAX_CHUNK por
            //     construcción, pero se re-verifica contra la constante
            //     canónica (paridad con moev-relay::verify_chunk,
            //     lib.rs:78-80). Se descarta, nunca se trunca.
            if data.len() > MAX_CHUNK {
                return Action::Rechazado(RelayError::ChunkTooLarge);
            }
            // (2) Dedup mínima anti-bucle (un solo seq).
            //     TODO(desbloqueo): ventana de seq por peer en su lugar.
            if self.last_seq_relayed == Some(seq) {
                return Action::Nada;
            }
            // (3) Reenvío íntegro del chunk.
            //     TODO(desbloqueo): selección real del nodo destino (ruteo
            //     por tabla de peers); el skeleton reenvía a broadcast.
            let fwd = radio.send(BROADCAST_MAC, &Msg::Chunk { seq, total, data: data.clone() });
            // (4) Attestation del tramo: blake3(seq_le || total_le || data ||
            //     relay_id) — BYTE-A-BYTE igual que moev-relay::attestation
            //     (lib.rs:38-45).
            let hash = protocol::attestation(&self.relay_id, seq, total, data);
            let att = radio.send(
                BROADCAST_MAC,
                &Msg::Attestation { relay_id: self.relay_id, chunk_hash: hash },
            );
            if !(fwd && att) {
                // TODO(desbloqueo): reintento con backoff. Si solo falló la
                // attestation, el destino descartará el tramo (integridad
                // end-to-end).
                return Action::Nada;
            }
            self.last_seq_relayed = Some(seq);
            self.pending_ack = Some((from, seq));
            self.go(State::Report, now_tick);
            Action::TramoRelay { seq }
        }

        fn register_peer(&mut self, mac: MacAddr, node_id: [u8; 8], caps: u16, proto: u16) -> bool {
            if self.peers.iter().any(|p| p.mac == mac) {
                return true; // ya conocido
            }
            if self.peers.len() >= MAX_PEERS {
                // TODO(desbloqueo): reemplazo LRU; el skeleton ignora peers
                // nuevos cuando la tabla está llena.
                return false;
            }
            self.peers.push(PeerEntry { mac, node_id, caps, proto }).is_ok()
        }
    }
}

// ======================== STUBS ESP-NOW (xtensa) ========================
// TODO(desbloqueo) — NUNCA COMPILADOS NI EJECUTADOS: el sandbox que generó
// este archivo no tiene toolchain xtensa. Este módulo describe la FORMA del
// bring-up y del transporte ESP-NOW; las llamadas concretas de esp-wifi se
// ajustan a la pareja esp-hal/esp-wifi fijada al desbloquear (README §3).
#[cfg(target_arch = "xtensa")]
mod hal {
    use super::codec::{self, EncodedBuf};
    use super::protocol::Msg;
    use super::relay::{MacAddr, Transport};

    /// MTU de payload de un frame ESP-NOW (250 B). Un Msg codificado llega a
    /// MAX_ENCODED = 1035 B ⇒ el transporte DEBE fragmentar/reensamblar.
    /// TODO(esp-now-frag): formato propuesto por fragmento:
    ///   [u16 LE 0xC0DE][u8 frag_idx][u8 frag_cnt][u32 LE seq][payload]
    /// con reensamblado en cola heapless estática. NO implementado aquí.
    /// Sin fragmentación solo pasan Discovery/Attestation/Ack y chunks con
    /// data ≤ 239 B (250 − tag − cabecera Chunk).
    pub const ESP_NOW_MTU: usize = 250;

    /// Radio ESP-NOW (STUB). TODO(esp-now): reemplazar por el tipo real de
    /// esp-wifi (`EspNow`) de la versión emparejada, más una cola RX estática
    /// heapless alimentada por el callback de recepción del HAL.
    pub struct EspNowRadio {
        // TODO(esp-now): handle de esp_wifi::now::EspNow y
        //   static RX_QUEUE: Mutex<RefCell<HVec<(MacAddr, EncodedBuf), 8>>>
        // (critical-section de esp-hal; AJUSTAR a la versión emparejada).
    }

    impl EspNowRadio {
        /// Bring-up del radio — STUB, TODO desbloqueo:
        ///
        /// 1. TODO(wifi-init): heap esp-alloc MÍNIMO para los buffers
        ///    internos de esp-wifi (NINGÚN buffer de protocolo al heap) y
        ///    esp_wifi::initialize(timer + RNG). ESP-NOW exige inicializar
        ///    el stack wifi aunque no se asocie a ningún AP.
        /// 2. TODO(canal): fijar el canal ESP-NOW (1..=13, MISMO canal para
        ///    toda la red micro) vía config del controller — AJUSTAR a la
        ///    versión emparejada.
        /// 3. TODO(mac): leer la MAC propia y derivar el relay_id de 8 B
        ///    (extensión fija, p. ej. [mac0..mac5, 0x00, 0x01]) — definir UNA
        ///    vez y NO cambiar: la attestation liga relay_id al tramo.
        pub fn bringup() -> Self {
            // El skeleton NO compila aún: sustituir este stub por el
            // bring-up real de esp-wifi antes de flashear.
            Self {}
        }
    }

    /// relay_id de 8 B derivado de la MAC propia — STUB.
    /// TODO(mac): leer la MAC real del HAL y documentar la derivación fija.
    pub fn mac_relay_id() -> [u8; 8] {
        // Placeholder sin hardware: NO usar así en producción — leer la MAC.
        [0; 8]
    }

    impl Transport for EspNowRadio {
        fn send(&mut self, _dst: MacAddr, msg: &Msg) -> bool {
            // TODO(esp-now-send): codificar a EncodedBuf (codec::encode) y
            // fragmentar a frames ≤ ESP_NOW_MTU con el formato
            // TODO(esp-now-frag); luego esp_now.send(...) real.
            let mut buf = EncodedBuf::new();
            let _ = codec::encode(msg, &mut buf);
            false // STUB: nunca envía de verdad
        }

        fn recv(&mut self) -> Option<(MacAddr, Msg)> {
            // TODO(esp-now-recv): drenar la cola RX estática, reensamblar
            // fragmentos y decodificar con codec::decode.
            None // STUB: nunca recibe de verdad
        }
    }
}


// ==================== hal_uart (QEMU / UART0, feature "uart-transport") ====
// Transporte REAL del pipeline T4-A en QEMU: el emulador no tiene radio
// WiFi (esp-wifi exige hardware físico), así que el Nivel 1 se ejercita
// sobre UART0 con framing propio. El host (scripts/t4a-qemu-host.py) habla
// EXACTAMENTE el mismo codec binario (mod codec) y el mismo framing — la
// paridad se demuestra EMPÍRICAMENTE: el host verifica las 8 attestations
// recomputando blake3 de forma independiente.
#[cfg(all(target_arch = "xtensa", feature = "uart-transport"))]
mod hal_uart {
    use super::codec::{self, EncodedBuf};
    use super::protocol::Msg;
    use super::relay::{MacAddr, Transport};
    use esp_hal::uart::{Config as UartConfig, Uart};

    /// Byte de inicio/fin de frame UART. El codec binario nunca produce
    /// 0x7E en los tags (01-04) y el framing valida len exacto antes del
    /// END; un 0x7E spúreo provoca desincronización detectable y el parser
    /// se reinicia.
    pub const FRAME_DELIM: u8 = 0x7E;

    /// relay_id fijo del relay-QEMU ("QMOEV" + 0x01 + 0x00 + 0x01). En
    /// hardware real se deriva de la MAC (módulo hal ESP-NOW); en QEMU no
    /// hay MAC física — se fija UNA vez y el host lo usa en su verificación
    /// (la attestation liga relay_id al tramo).
    pub const QEMU_RELAY_ID: [u8; 8] = [0x51, 0x4D, 0x4F, 0x45, 0x56, 0x01, 0x00, 0x01];

    /// MAC "peer" que el host presenta al firmware: todo lo que entra por
    /// UART se trata como tráfico ESP-NOW entrante de ese peer.
    pub const HOST_MAC: MacAddr = [0x24, 0x6f, 0x28, 0x00, 0x00, 0x02];

    /// Radio UART: UART0 en modo Blocking. send escribe con write() en bucle
    /// (write puede enviar parcialmente el FIFO); recv drena lo YA recibido
    /// con read_buffered() (NUNCA bloquea — el bucle del relay sigue). Ambos
    /// son #[instability::unstable] en esp-hal 1.3 → feature "unstable".
    pub struct UartRadio {
        uart: Uart<'static, esp_hal::Blocking>,
        frame: [u8; 8 + codec::MAX_ENCODED],
        frame_len: usize,
        done_dst: MacAddr,
        done_len: usize,
        done_payload: [u8; codec::MAX_ENCODED],
        done: bool,
    }

    impl UartRadio {
        pub fn bringup(uart0: esp_hal::peripherals::UART0<'static>) -> Self {
            let uart = Uart::new(uart0, UartConfig::default())
                .expect("UART0 disponible en ESP32");
            Self {
                uart,
                frame: [0u8; 8 + codec::MAX_ENCODED],
                frame_len: 0,
                done_dst: [0u8; 6],
                done_len: 0,
                done_payload: [0u8; codec::MAX_ENCODED],
                done: false,
            }
        }

        /// Frame UART: [0x7E][dst 6B][len u16 LE][payload][0x7E]
        fn write_frame(&mut self, dst: MacAddr, payload: &[u8]) -> bool {
            let mut buf = [0u8; 2 + 6 + 2 + codec::MAX_ENCODED];
            buf[0] = FRAME_DELIM;
            buf[1..7].copy_from_slice(&dst);
            let len = payload.len() as u16;
            buf[7..9].copy_from_slice(&len.to_le_bytes());
            buf[9..9 + payload.len()].copy_from_slice(payload);
            let n = 9 + payload.len();
            buf[n] = FRAME_DELIM;
            let mut data = &buf[..n + 1];
            while !data.is_empty() {
                match self.uart.write(data) {
                    Ok(0) => return false,
                    Ok(k) => data = &data[k..],
                    Err(_) => return false,
                }
            }
            true
        }

        /// Máquina de estados del parser de frames (sin heap): DELIM → MAC
        /// (6 B) → len (2 B LE) → payload (len B) → DELIM. Un byte fuera de
        /// sitio reinicia la búsqueda de DELIM (autocorrección).
        fn feed_byte(&mut self, b: u8) {
            let n = self.frame_len;
            if n == 0 {
                if b == FRAME_DELIM {
                    self.frame[0] = b;
                    self.frame_len = 1;
                }
                return;
            }
            if n < 9 {
                self.frame[n] = b;
                self.frame_len = n + 1;
                return;
            }
            let len = (self.frame[7] as usize) + ((self.frame[8] as usize) << 8);
            let end_at = 9 + len;
            if end_at > self.frame.len() {
                self.frame_len = 0; // len imposible: reset
                return;
            }
            if n < end_at {
                self.frame[n] = b;
                self.frame_len = n + 1;
                return;
            }
            if b == FRAME_DELIM {
                self.done_dst = [
                    self.frame[1], self.frame[2], self.frame[3],
                    self.frame[4], self.frame[5], self.frame[6],
                ];
                self.done_len = len;
                self.done_payload[..len].copy_from_slice(&self.frame[9..end_at]);
                self.done = true;
            }
            self.frame_len = 0;
        }

        /// Marcador textual de boot (no es frame del protocolo: lo filtra
        /// el parser del host). Sirve para distinguir "el app no arranca"
        /// de "el app arranca y el protocolo no fluye".
        pub fn tx_boot_marker(&mut self, msg: &[u8]) -> bool {
            let mut data = msg;
            while !data.is_empty() {
                match self.uart.write(data) {
                    Ok(0) => return false,
                    Ok(k) => data = &data[k..],
                    Err(_) => return false,
                }
            }
            true
        }

        /// Devuelve el frame completado si hay, tras drenar el FIFO.
        fn take_frame(&mut self) -> Option<(MacAddr, &[u8])> {
            if !self.done {
                let mut tmp = [0u8; 128];
                'outer: loop {
                    // read_ready() es público y garantiza que read() no
                    // bloquea (doc esp-hal 1.3 uart::mod:1444-1448)
                    if !self.uart.read_ready() {
                        break;
                    }
                    let got = match self.uart.read(&mut tmp) {
                        Ok(k) => k,
                        Err(_) => 0,
                    };
                    if got == 0 {
                        break;
                    }
                    for &b in &tmp[..got] {
                        self.feed_byte(b);
                        if self.done {
                            break 'outer;
                        }
                    }
                }
            }
            if self.done {
                self.done = false;
                let len = self.done_len;
                return Some((self.done_dst, &self.done_payload[..len]));
            }
            None
        }
    }

    impl Transport for UartRadio {
        fn send(&mut self, dst: MacAddr, msg: &Msg) -> bool {
            let mut buf = EncodedBuf::new();
            if codec::encode(msg, &mut buf).is_err() {
                return false;
            }
            self.write_frame(dst, &buf)
        }

        fn recv(&mut self) -> Option<(MacAddr, Msg)> {
            let (_dst, payload) = self.take_frame()?;
            match codec::decode(payload) {
                Ok(m) => Some((HOST_MAC, m)),
                Err(_) => None,
            }
        }
    }
}

// ============================== entry point ==============================
// Host (no xtensa): el crate NO provee `fn main` — el uso en host es
// `cargo test` (cfg(test) levanta no_std/no_main y ejecuta los tests SIN
// HAL). El build xtensa usa el entry de esp-hal.
// Panic handler del firmware (esp-hal 1.3 no lo provee por defecto): el
// relay en fallo se detiene en loop — en hardware real se sustituye por
// esp_backtrace con reset. Sin stdout de logs: el fallo silencioso es
// aceptable porque el HOST detecta la ausencia de attestations (timeout).
#[cfg(all(target_arch = "xtensa", not(test)))]
#[panic_handler]
fn moev_panic(_: &core::panic::PanicInfo) -> ! {
    loop {
        core::hint::spin_loop();
    }
}

#[cfg(all(target_arch = "xtensa", feature = "uart-transport", not(feature = "esp-now")))]
#[esp_hal::main]
fn main() -> ! {
    use hal_uart::UartRadio;

    let peripherals = esp_hal::init(esp_hal::Config::default());
    let mut radio = UartRadio::bringup(peripherals.UART0);
    let relay_id = hal_uart::QEMU_RELAY_ID;
    let mut core = relay::RelayCore::new(relay_id);
    // Marcador de boot (una línea, texto): el host lo ignora (no es frame).
    let _ = radio.tx_boot_marker(b"MOEV-RELAY-BOOT");

    // Self-test de boot: si el blake3 local no coincide con el vector dorado
    // de moev-relay, el relay NO entra en servicio (integridad primero).
    assert!(protocol::selftest_attestation(), "selftest attestation FALLA");

    let mut tick: u32 = 0;
    loop {
        let _ = core.step(&mut radio, tick);
        tick = tick.wrapping_add(1);
        core::hint::spin_loop();
    }
}

#[cfg(all(target_arch = "xtensa", feature = "esp-now"))]
#[esp_hal::main]
fn main() -> ! {
    // TODO(desbloqueo) — bring-up real, ver módulo `hal`:
    //   1. heap esp-alloc MÍNIMO (solo buffers internos de esp-wifi);
    //   2. esp_wifi::initialize (TimerGroup + RNG);
    //   3. canal ESP-NOW fijo (MISMO canal para toda la red micro);
    //   4. MAC propia → relay_id (definir UNA vez, NO cambiar).
    let mut radio = hal::EspNowRadio::bringup();
    let relay_id = hal::mac_relay_id();
    let mut core = relay::RelayCore::new(relay_id);

    let mut tick: u32 = 0;
    loop {
        match core.step(&mut radio, tick) {
            relay::Action::AckTramo { seq } => {
                // TODO(log): UART/defmt. La PRIMERA vez que un tramo completo
                // pasa por aquí (Chunk reenviado + Attestation + Ack),
                // imprimir la línea que sustituye al estado "NO COMPROBADO"
                // de README.md:
                //   "PIPELINE OK seq=<n> hash=<hex32>"
                let _ = seq;
            }
            _ => {}
        }
        // TODO(timing): sustituir por timer esp-hal (TIMG) o delay; el
        // diseño asume 1 tick ≈ 10 ms.
        tick = tick.wrapping_add(1);
        core::hint::spin_loop();
    }
}

// ============================ pruebas (host) ============================
// Se ejecutan SIN HAL (cfg(test) levanta no_std/no_main y NO compila el
// módulo xtensa): `cargo test` en host. IMPORTANTE: NO ejecutadas en el
// sandbox que generó este skeleton (regla de la iteración: no compilar el
// firmware). Forman parte del desbloqueo (README §3, paso 3).
#[cfg(test)]
mod tests {
    use super::codec::{self, CodecError};
    use super::protocol::{self, Msg, RelayError, MAX_CHUNK, PROTOCOL_VERSION};
    use super::relay::{Action, MacAddr, RelayCore, State, Transport, BROADCAST_MAC};
    use heapless::Vec as HVec;

    const PEER_MAC: MacAddr = [0x24, 0x6f, 0x28, 0x00, 0x00, 0x01];

    /// Transporte de host: colas heapless en memoria (sin heap, sin HAL).
    struct Loopback {
        tx: HVec<(MacAddr, Msg), 16>,
        rx: HVec<(MacAddr, Msg), 16>,
    }

    impl Loopback {
        fn new() -> Self {
            Self { tx: HVec::new(), rx: HVec::new() }
        }

        fn feed(&mut self, from: MacAddr, m: Msg) {
            self.rx.push((from, m)).ok();
        }

        fn tx_len(&self) -> usize {
            self.tx.len()
        }

        fn last_tx(&self) -> Option<(MacAddr, Msg)> {
            self.tx.last().cloned()
        }

        fn tx_at(&self, i: usize) -> Option<(MacAddr, Msg)> {
            self.tx.get(i).cloned()
        }
    }

    impl Transport for Loopback {
        fn send(&mut self, dst: MacAddr, msg: &Msg) -> bool {
            self.tx.push((dst, msg.clone())).is_ok()
        }

        fn recv(&mut self) -> Option<(MacAddr, Msg)> {
            if self.rx.is_empty() {
                None
            } else {
                Some(self.rx.remove(0))
            }
        }
    }

    fn chunk(seq: u32, total: u32, data: &[u8]) -> Msg {
        let mut d = protocol::ChunkData::new();
        d.extend_from_slice(data).ok();
        Msg::Chunk { seq, total, data: d }
    }

    #[test]
    fn vector_dorado_coincide_con_moev_relay() {
        // attestation(&[1u8;8], 0, 1, b"hola") — el mismo caso del test
        // attestation_detecta_mutacion de crates/moev-relay (lib.rs:94-105).
        assert_eq!(
            protocol::attestation(&[1u8; 8], 0, 1, b"hola"),
            protocol::GOLDEN_ATTESTATION
        );
    }

    #[test]
    fn attestation_detecta_mutacion() {
        let rid = [1u8; 8];
        let a = protocol::attestation(&rid, 0, 1, b"hola");
        assert!(protocol::verify_chunk(&rid, 0, 1, b"hola", &a).is_ok());
        assert_eq!(
            protocol::verify_chunk(&rid, 0, 1, b"holb", &a),
            Err(RelayError::AttestationMismatch)
        );
        assert_eq!(
            protocol::verify_chunk(&rid, 1, 1, b"hola", &a),
            Err(RelayError::AttestationMismatch)
        );
    }

    #[test]
    fn chunk_grande_rechazado() {
        let rid = [2u8; 8];
        let big = [0u8; MAX_CHUNK + 1];
        let a = protocol::attestation(&rid, 0, 1, &big);
        assert_eq!(
            protocol::verify_chunk(&rid, 0, 1, &big, &a),
            Err(RelayError::ChunkTooLarge)
        );
    }

    #[test]
    fn chunk_data_cap_es_max_chunk() {
        let mut d = protocol::ChunkData::new();
        assert!(d.extend_from_slice(&[0u8; MAX_CHUNK]).is_ok());
        assert!(d.extend_from_slice(&[0u8]).is_err());
    }

    #[test]
    fn codec_roundtrip_de_todas_las_variantes() {
        let mut d = protocol::ChunkData::new();
        d.extend_from_slice(b"abc").ok();
        let casos = [
            Msg::Discovery {
                node_id: [9u8; 8],
                caps: protocol::CAPS_RELAY,
                proto: PROTOCOL_VERSION,
            },
            Msg::Chunk { seq: 7, total: 3, data: d },
            Msg::Attestation { relay_id: [1u8; 8], chunk_hash: [0xAB; 32] },
            Msg::Ack { seq: 42 },
        ];
        for m in &casos {
            let mut buf = codec::EncodedBuf::new();
            codec::encode(m, &mut buf).unwrap();
            let back = codec::decode(&buf).unwrap();
            assert_eq!(*m, back);
        }
    }

    #[test]
    fn codec_rechaza_chunk_con_len_mintida() {
        // Cabecera Chunk con len = MAX_CHUNK+1 y 1025 bytes reales.
        let mut buf: HVec<u8, { MAX_CHUNK + 16 }> = HVec::new();
        buf.push(codec::TAG_CHUNK).ok();
        buf.extend_from_slice(&7u32.to_le_bytes()).ok();
        buf.extend_from_slice(&3u32.to_le_bytes()).ok();
        buf.extend_from_slice(&((MAX_CHUNK + 1) as u16).to_le_bytes()).ok();
        buf.extend_from_slice(&[0u8; MAX_CHUNK + 1]).ok();
        assert_eq!(codec::decode(&buf), Err(CodecError::ChunkTooLarge));
    }

    #[test]
    fn codec_rechaza_tag_desconocido_y_vacio() {
        assert_eq!(codec::decode(&[]), Err(CodecError::Empty));
        assert_eq!(codec::decode(&[0x7F, 0x00]), Err(CodecError::BadTag));
    }

    #[test]
    fn maquina_init_a_discover_a_relay() {
        let mut radio = Loopback::new();
        let mut core = RelayCore::new([1u8; 8]);

        // Init: self-test de attestation + pasa a Discover.
        let act = core.step(&mut radio, 0);
        assert_eq!(act, Action::Nada);
        assert_eq!(core.state, State::Discover);

        // Discover con tick < warmup: sin beacon aún; registra el peer.
        radio.feed(
            PEER_MAC,
            Msg::Discovery {
                node_id: [9u8; 8],
                caps: protocol::CAPS_RELAY,
                proto: PROTOCOL_VERSION,
            },
        );
        let act = core.step(&mut radio, 1);
        assert_eq!(act, Action::Nada);
        assert_eq!(core.peers_len(), 1);
        assert_eq!(core.state, State::Discover);

        // Tick >= warmup: beacon de Discovery y pasa a Relay.
        let act = core.step(&mut radio, 100);
        assert_eq!(act, Action::Beacon { peers_conocidos: 1 });
        assert_eq!(core.state, State::Relay);
        assert_eq!(radio.tx_len(), 1);
        assert_eq!(
            radio.last_tx(),
            Some((
                BROADCAST_MAC,
                Msg::Discovery {
                    node_id: [1u8; 8],
                    caps: protocol::CAPS_RELAY,
                    proto: PROTOCOL_VERSION,
                }
            ))
        );
    }

    #[test]
    fn maquina_relay_chunk_y_report_ack() {
        let mut radio = Loopback::new();
        let mut core = RelayCore::new([1u8; 8]);
        core.step(&mut radio, 0); // Init → Discover
        core.step(&mut radio, 100); // Discover → Relay (beacon en tx)

        // Relay: recibe Chunk → valida → reenvía → emite Attestation → Report.
        radio.feed(PEER_MAC, chunk(7, 3, b"abc"));
        let act = core.step(&mut radio, 101);
        assert_eq!(act, Action::TramoRelay { seq: 7 });
        assert_eq!(core.state, State::Report);

        // tx: [beacon, Chunk reenviado, Attestation] — ambos a broadcast.
        let n = radio.tx_len();
        let (dst_fwd, msg_fwd) = radio.tx_at(n - 2).unwrap();
        let (dst_att, msg_att) = radio.tx_at(n - 1).unwrap();
        assert_eq!(dst_fwd, BROADCAST_MAC);
        assert_eq!(msg_fwd, chunk(7, 3, b"abc"));
        assert_eq!(dst_att, BROADCAST_MAC);
        match msg_att {
            Msg::Attestation { relay_id, chunk_hash } => {
                assert_eq!(relay_id, [1u8; 8]);
                // Hash recalculado byte-a-byte igual que moev-relay:
                let expect = protocol::attestation(&[1u8; 8], 7, 3, b"abc");
                assert_eq!(chunk_hash, expect);
                assert_ne!(chunk_hash, protocol::GOLDEN_ATTESTATION);
            }
            _ => panic!("se esperaba Attestation"),
        }

        // Report: responde Ack al origen y vuelve a Relay.
        let act = core.step(&mut radio, 102);
        assert_eq!(act, Action::AckTramo { seq: 7 });
        assert_eq!(core.state, State::Relay);
        let (dst_ack, msg_ack) = radio.last_tx().unwrap();
        assert_eq!(dst_ack, PEER_MAC);
        assert_eq!(msg_ack, Msg::Ack { seq: 7 });

        // Dedup: el mismo seq no se reenvía otra vez.
        radio.feed(PEER_MAC, chunk(7, 3, b"abc"));
        let act = core.step(&mut radio, 103);
        assert_eq!(act, Action::Nada);
        assert_eq!(radio.tx_len(), n + 1); // solo el Ack; nada nuevo
    }

    #[test]
    fn maquina_rechaza_version_desconocida() {
        let mut radio = Loopback::new();
        let mut core = RelayCore::new([1u8; 8]);
        core.step(&mut radio, 0); // Init → Discover
        radio.feed(
            PEER_MAC,
            Msg::Discovery {
                node_id: [9u8; 8],
                caps: protocol::CAPS_RELAY,
                proto: PROTOCOL_VERSION + 1,
            },
        );
        let act = core.step(&mut radio, 1);
        assert_eq!(act, Action::Rechazado(RelayError::BadVersion));
        assert_eq!(core.peers_len(), 0); // no registra peers con proto ajeno
    }
}
