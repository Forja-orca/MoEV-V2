# moev-esp32-relay — Nivel 1: relay de validación (ESP32, no_std)

Firmware `no_std` para ESP32 (`xtensa-esp32-none-elf`) del **Nivel 1** de la red micro de validación de moev: un **relay sin inferencia** sobre ESP-NOW, con paridad de protocolo respecto a `crates/moev-relay/src/lib.rs`.

## 1. Qué es (Nivel 1: relay sin inferencia)

Este firmware implementa el **rol de relay del Nivel 1** definido en `crates/moev-relay/src/lib.rs` (líneas 1-9): el relay **NO ejecuta inferencia** — no contiene modelo, pesos ni KV-cache — y hace exactamente tres cosas:

1. **Descubrimiento** (estado `Discover`): broadcast ESP-NOW periódico de `Msg::Discovery{node_id, caps, proto}` con `caps = CAPS_RELAY` (bit 0: solo reenvío) y `proto = PROTOCOL_VERSION`; registra a los peers que anuncian la misma versión de protocolo.
2. **Relay** (estado `Relay`): al recibir `Msg::Chunk{seq, total, data}`, valida que `data.len() <= MAX_CHUNK` (se descarta, nunca se trunca), **recalcula la attestation del tramo** con su propio `relay_id`, **reenvía el chunk íntegro** y **emite `Msg::Attestation{relay_id, chunk_hash}`**.
3. **Reporte** (estado `Report`): responde `Msg::Ack{seq}` al origen del tramo y vuelve a `Relay`.

Máquina de estados: `Init → Discover (broadcast ESP-NOW periódico) → Relay (recibe Chunk → valida tamaño → recalcula attestation → reenvía → emite Attestation) → Report (responde Ack) → Relay …`.

El protocolo es **el mismo por diseño compartido** (no por binarios) que el crate de referencia: mismas constantes, mismos mensajes y attestation byte-a-byte idéntica. La integridad end-to-end la verifica el **nodo destino** recalculando la attestation (lib.rs:34-36); el relay es digno de confianza solo como reenviador, no como autoridad.

Lo que NO es y NO debe prometerse: no es un nodo de inferencia, no mantiene SRAM de modelo, y **no ejecuta (ni intenta ejecutar) un modelo 0.5B en el ESP32**. El ESP32 es solo relay/validación en la red micro.

## 2. Estado: NO COMPILADO / NO COMPROBADO

**Esqueleto de referencia; NO COMPROBADO hasta desbloqueo.**

Causas concretas:

- El sandbox que generó estos archivos **no tiene toolchain Xtensa** (esp-rs / espup no instalados; la iteración prohíbe explícitamente instalarla). Nada de este paquete fue resuelto ni construido por cargo.
- **No hay hardware ESP32** accesible para flashear, ni para medir ESP-NOW real (alcance, canal, MTU efectivo, tasa).
- Las llamadas a esp-hal/esp-wifi están escritas como **stubs con TODO** (`src/main.rs`, módulo `hal`): describen la forma del bring-up, no la API confirmada de una versión concreta.
- Las versiones de `Cargo.toml` son **PLACEHOLDER genéricos** consultados de crates.io el 2026-12-09; el pinning exacto se fija al desbloquear.

Por tanto: **nada de este directorio es evidencia de ejecución**. El skeleton es **diseño compartido del protocolo**, no una demostración de que compile ni de que corra. Ni este README ni los comentarios del código afirman que funcione, compile o esté validado; el único artefacto que sustituye este estado es el log de `PIPELINE OK` observado en hardware real (§3).

## 3. Comando de desbloqueo exacto

En un host Linux con red y Rust estable:

```bash
# 1) Instalar esp-rs (toolchain 'esp' con target xtensa-esp32-none-elf)
cargo install espup --locked
espup install

# 2) Config canónica de esp-rs para el paquete (crear al desbloquear):
mkdir -p .cargo
cat > .cargo/config.toml <<'EOF'
[target.xtensa-esp32-none-elf]
runner = "espflash flash --monitor"
rustflags = [
  "-C", "link-arg=-Tlinkall.x",
  "-C", "link-arg=-Trom_functions.x",
]
EOF

# 3) Primer hito: tests de protocolo en HOST (sin HAL, sin xtensa).
#    cfg(test) levanta no_std/no_main y NO compila el módulo xtensa.
cargo test
cargo test --features json        # formato canónico serde (opcional)

# 4) Comando de desbloqueo del firmware:
cargo +esp build --release --target xtensa-esp32-none-elf

# 5) Flashear en una placa ESP32 real:
espflash flash --monitor target/xtensa-esp32-none-elf/release/moev-esp32-relay
```

Al flashear en hardware real y ver por el monitor el primer tramo completo (Chunk reenviado + Attestation + Ack), el firmware debe imprimir:

```
PIPELINE OK seq=<n> hash=<hex32>
```

**Solo ese log, observado en una placa real, sustituye el estado "NO COMPROBADO" de este README.** Antes del build xtensa hay además que:

- Fijar el **pinning exacto** esp-hal/esp-wifi/esp-alloc emparejados. Consulta de crates.io (2026-12-09): `esp-hal 1.3.0` (2026-12-08, feature `esp32`), `esp-wifi 0.15.1` (2025-10-14, features `esp32` y `esp-now`; su metadata declara `esp-hal ^1.0.0-rc.0` y `esp-alloc ^0.8`). Las versiones actuales del `Cargo.toml` son coherentes con esa metadata, pero la pareja definitiva se valida al desbloquear.
- Resolver los TODO marcados en `src/main.rs` módulo `hal`: `TODO(wifi-init)` (heap esp-alloc mínimo + `esp_wifi::initialize` con TimerGroup y RNG), `TODO(canal)` (canal ESP-NOW fijo 1..=13, el MISMO para toda la red micro), `TODO(mac)` (leer la MAC propia y derivar el `relay_id` de 8 B una única vez), `TODO(esp-now-send|recv|frag)`.
- Nota de hardware: la página de esp-hal en crates.io indica, a fecha de consulta, que las revisiones de chip por debajo de v3.0 no están soportadas; verificar la revisión de silicio de la placa (el ESP32 clásico rev. 3 o superior).

Fuentes de las versiones (páginas/API consultadas el 2026-12-09): https://crates.io/crates/esp-hal , https://crates.io/crates/esp-wifi , https://crates.io/crates/esp-alloc , https://crates.io/crates/heapless , https://crates.io/crates/blake3 , https://crates.io/crates/serde-json-core

## 4. Invariantes que NO deben romperse al implementar

1. **Attestation byte-a-byte idéntica a moev-relay.** La concatenación es EXACTAMENTE `blake3(seq.to_le_bytes() || total.to_le_bytes() || data || relay_id)` (lib.rs:38-45): orden fijo, little-endian fijo, sin saltar campos, sin prefijos ni sufijos. El vector dorado (§5) y el self-test de boot (`protocol::selftest_attestation`) deben pasar ANTES de relayar; si difieren, el backend blake3 de la placa está mal y el firmware debe fallar de forma ruidosa, no relayar bytes distintos a los del nodo Linux.
2. **Nada de inferencia en SRAM.** El firmware no contiene modelo, pesos, KV-cache ni código de inferencia; cualquier PR que los añada rompe la regla del Nivel 1 (lib.rs:1-9) y este relay deja de ser Nivel 1. Los buffers de protocolo son static/stack heapless; el heap esp-alloc es exclusivo de los buffers internos de esp-wifi.
3. **No prometer 0.5B en ESP32.** El ESP32 no ejecuta el modelo (ni una capa). Cualquier mención de 0.5B parámetros en la red micro se refiere al modelo completo en los nodos fuertes; el rol del ESP32 es relay/validación. README, UI y documentos no deben sugerir lo contrario.
4. **`MAX_CHUNK = 1024` se descarta, nunca trunca** (lib.rs:17-18 y 78-80): un chunk mayor se rechaza con `ChunkTooLarge`.
5. **`PROTOCOL_VERSION = 1`; cambio incompatible = bump.** Modificar campos de `Msg`, el orden de la attestation o el wire binario exige bump de versión (y coordinación con moev-relay).
6. **ESP-NOW: MTU 250 B por frame.** Un Msg llega a `MAX_ENCODED = 1035 B`, así que la fragmentación (`TODO(esp-now-frag)`) es OBLIGATORIA antes de relayar chunks reales; sin ella solo pasan Discovery/Attestation/Ack y chunks con `data <= 239 B`.
7. **Sin heap para el protocolo.** Todo buffer de protocolo es stack o `static heapless`; nada de `alloc`, `Vec` ni `String` en el camino de datos.
8. **`relay_id` se fija UNA vez** (derivación de MAC documentada) y no cambia: la attestation lo liga al tramo; cambiarlo invalida attestations previas.

## 5. Protocolo compartido (valores leídos de crates/moev-relay/src/lib.rs)

Revisión de `lib.rs` leída por el subagente B6 (iteración 9) el 2026-12-09:

| Elemento | Crate de referencia (lib.rs) | Firmware |
| --- | --- | --- |
| `PROTOCOL_VERSION` | `u16 = 1` (línea 15) | `protocol::PROTOCOL_VERSION = 1` |
| `MAX_CHUNK` | `usize = 1024` (línea 18) | `protocol::MAX_CHUNK = 1024 = CHUNK_DATA_CAP` |
| `Msg` | `Discovery{node_id:[u8;8], caps:u16, proto:u16}`, `Chunk{seq:u32, total:u32, data:Vec<u8>}`, `Attestation{relay_id:[u8;8], chunk_hash:[u8;32]}`, `Ack{seq:u32}` (líneas 23-32) | mismos campos; `data: heapless::Vec<u8, 1024>` |
| `attestation` | `blake3(seq_le \|\| total_le \|\| data \|\| relay_id)` (líneas 38-45) | `protocol::attestation`, idéntica |
| `RelayError` | `ChunkTooLarge / AttestationMismatch / BadVersion` (líneas 49-56) | idéntico (enum cerrado) |
| `verify_chunk` | tamaño + hash (líneas 71-86) | idéntico |

**Vector dorado de compatibilidad** (calculado con python-blake3 el 2026-12-09 sobre la misma concatenación de bytes; NO COMPROBADO en placa — el self-test de boot lo recalcula):

```
attestation(relay_id = [1u8; 8], seq = 0, total = 1, data = b"hola")
  = 6651bf45480a44fd12f9d9e56f4e0511a4c27ca7b46146990d1724af1eae31b3
```

El test `attestation_detecta_mutacion` de moev-relay (lib.rs:94-105) usa exactamente este caso; el firmware lo replica en `cargo test` (`vector_dorado_coincide_con_moev_relay`).

## 6. Wire binario ESP-NOW (skeleton) y JSON opcional

Frame binario = 1 byte de tag + payload (todos los enteros little-endian):

| Tag | Variante | Payload |
| --- | --- | --- |
| `0x01` | `Discovery` | `node_id[8]` \| `caps u16 LE` \| `proto u16 LE` |
| `0x02` | `Chunk` | `seq u32 LE` \| `total u32 LE` \| `len u16 LE` \| `data[len]` |
| `0x03` | `Attestation` | `relay_id[8]` \| `chunk_hash[32]` |
| `0x04` | `Ack` | `seq u32 LE` |

Tamaño máximo codificado: `MAX_ENCODED = 1035` B. El formato **canónico compartido** con moev-relay es el serde JSON externamente etiquetado (feature opcional `json`, NO COMPROBADO): para puentes y trazas Linux↔ESP32, no para el wire ESP-NOW (un Chunk máximo no cabe en un frame de 250 B).

## 7. Mapa del código (`src/main.rs`, archivo único)

- `protocol` — REAL, sin HAL: constantes + `Msg` heapless + `attestation` + `verify_chunk` + vector dorado + self-test de boot.
- `codec` — REAL, sin HAL: `encode`/`decode` del wire binario documentado.
- `relay` — REAL, sin HAL: `RelayCore`, máquina de estados `Init → Discover → Relay ⇄ Report`, trait `Transport`, tabla de peers heapless.
- `hal` — **STUB, solo xtensa, TODO desbloqueo**: `EspNowRadio::bringup` (wifi-init, canal, MAC), impl `Transport` (send/recv como no-ops con TODO), `mac_relay_id` (placeholder).
- `tests` — pruebas de host (NO ejecutadas todavía): vector dorado, mutación, chunk grande, capacidad heapless, roundtrip de codec, len mentirosa, tag/vacío, y tres pruebas de la máquina de estados.

## 8. Qué NO se verificó (silencio propio)

- **No se compiló nada**: ni host (`cargo test`) ni xtensa (`cargo +esp build`). El código Rust puede contener errores de compilación sin descubrir; los tests incluidos son diseño, no resultados.
- **No se ejecutó en hardware ESP32**: ESP-NOW real (alcance, canal, MTU efectivo, throughput, pérdida de paquetes) no está medido.
- **No se verificó la API exacta** de esp-hal 1.3.0 / esp-wifi 0.15.1 (macro de entry, `esp_wifi::initialize`, `EspNow::initialize`, callback RX): los stubs describen la forma, no la API confirmada.
- La **feature `json`** (serde-json-core 0.7) no se probó; la firma exacta de `to_vec`/`to_string` puede diferir (marcada `AJUSTAR`).
- La **fragmentación ESP-NOW** no está implementada; solo hay una propuesta de cabecera de fragmento.
- El **vector dorado** proviene de python-blake3 en el sandbox, no del crate blake3 compilado para xtensa.
