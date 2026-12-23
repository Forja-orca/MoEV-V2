#!/usr/bin/env python3
"""t4a-qemu-host.py — puente HOST del pipeline T4-A (iter-22): nodo Linux
que habla el EXACTO framing UART + codec binario del firmware moev-esp32-relay
(firmware/esp32-relay/src/main.rs, módulos `codec` y `hal_uart`) y verifica
las attestations recomputando blake3 de forma independiente (la paridad se
demuestra EMPÍRICAMENTE, no por diseño).

Modos:
  --selftest  paridad HOST sin firmware (no es evidencia del ESP32): ejercita
              framing + codec + attestation contra el vector dorado y una
              coreografía relay espejo del RelayCore del firmware.
  --qemu CMD  corre el firmware bajo qemu-system-xtensa (bootstrap P6, pin
              esp-develop-9.2.2) con -serial stdio y ejecuta la sesión:
              boot marker → Discovery → Chunk → Attestation → Ack.

REQUISITO PARA --qemu (BLOQUEO T4A, exacto): toolchain Xtensa presente
(espup; el sandbox de iter-22 NO la tiene — ver evidence/T4-esp32-uart.log):
  1) cargo espup run          (instala esp toolchain xtensa-esp32-none-elf)
  2) cd firmware/esp32-relay && cargo build --release --target xtensa-esp32-none-elf
     (features por defecto: uart-transport)
  3) espflash save-image --merge esp32 flash-img.bin target/.../moev-esp32-relay
     + python3 scripts/patch_flash_rev.py (rev_min→0 solo para emulación)
  4) python3 scripts/t4a-qemu-host.py --qemu "$QEMU_BIN -M esp32 -drive \\
       file=flash-img.bin,if=mtd,format=raw -nographic"
"""
import argparse
import struct
import sys

import blake3 as _b3  # pip install blake3 (misma lib que el vector dorado)

FRAME_DELIM = 0x7E
TAG_DISCOVERY, TAG_CHUNK, TAG_ATTESTATION, TAG_ACK = 0x01, 0x02, 0x03, 0x04
MAX_CHUNK = 1024
PROTOCOL_VERSION = 1
CAPS_RELAY = 0x0001
HOST_MAC = bytes([0x24, 0x6F, 0x28, 0x00, 0x00, 0x02])
BOOT_MARKER = b"MOEV-RELAY-BOOT"

# Vector dorado — attestation(&[1u8;8], 0, 1, b"hola") del firmware
# (protocol::GOLDEN_ATTESTATION, calculado con python-blake3 2026-12-09).
GOLDEN = bytes.fromhex(
    "6651bf45480a44fd12f9d9e56f4e0511a4c27ca7b4614699" "0d1724af1eae31b3"
)


def attestation(relay_id: bytes, seq: int, total: int, data: bytes) -> bytes:
    """IGUAL que moev-relay::attestation (lib.rs:38-45):
    blake3(seq_le || total_le || data || relay_id) — EN ESE ORDEN."""
    h = _b3.blake3()
    h.update(struct.pack("<I", seq))
    h.update(struct.pack("<I", total))
    h.update(data)
    h.update(relay_id)
    return h.digest()


def encode_msg(tag: int, body: bytes) -> bytes:
    return bytes([tag]) + body


def encode_chunk(seq: int, total: int, data: bytes) -> bytes:
    return encode_msg(TAG_CHUNK, struct.pack("<IIH", seq, total, len(data)) + data)


def encode_attestation(relay_id: bytes, chunk_hash: bytes) -> bytes:
    return encode_msg(TAG_ATTESTATION, relay_id + chunk_hash)


def encode_ack(seq: int) -> bytes:
    return encode_msg(TAG_ACK, struct.pack("<I", seq))


def decode_msg(frame: bytes):
    """Espejo de codec::decode del firmware (tags 01-04)."""
    if not frame:
        raise ValueError("Empty")
    tag, p = frame[0], frame[1:]
    if tag == TAG_DISCOVERY:
        if len(p) < 12:
            raise ValueError("Short")
        return ("Discovery", p[:8], struct.unpack("<HH", p[8:12]))
    if tag == TAG_CHUNK:
        if len(p) < 10:
            raise ValueError("Short")
        seq, total, ln = struct.unpack("<IIH", p[:10])
        if ln > MAX_CHUNK:
            raise ValueError("ChunkTooLarge")
        if len(p) < 10 + ln:
            raise ValueError("Short")
        return ("Chunk", seq, total, p[10 : 10 + ln])
    if tag == TAG_ATTESTATION:
        if len(p) < 40:
            raise ValueError("Short")
        return ("Attestation", p[:8], p[8:40])
    if tag == TAG_ACK:
        if len(p) < 4:
            raise ValueError("Short")
        return ("Ack", struct.unpack("<I", p[:4])[0])
    raise ValueError("BadTag")


def uart_frame(dst: bytes, payload: bytes) -> bytes:
    """Frame UART del firmware hal_uart::write_frame:
    [0x7E][dst 6B][len u16 LE][payload][0x7E]"""
    return bytes([FRAME_DELIM]) + dst + struct.pack("<H", len(payload)) + payload + bytes(
        [FRAME_DELIM]
    )


def feed_frames(stream: bytes):
    """Parser espejo de feed_byte del firmware: DELIM → MAC 6B → len 2B →
    payload → DELIM; autocorrección ante 0x7E espúreo."""
    frames, i = [], 0
    while i < len(stream):
        if stream[i] != FRAME_DELIM:
            i += 1
            continue
        if i + 9 > len(stream):
            break
        (ln,) = struct.unpack("<H", stream[i + 7 : i + 9])
        end = i + 9 + ln
        if end < len(stream) and stream[end] == FRAME_DELIM:
            frames.append((stream[i + 1 : i + 7], stream[i + 9 : end]))
            i = end + 1
        else:
            i += 1  # DELIM espúreo: reinicia búsqueda
    return frames


class MirrorRelay:
    """Espejo HOST del RelayCore del firmware (solo para --selftest; el
    ESP32_8_8 real exige el firmware xtensa bajo QEMU — T4A_BLOCKED)."""

    def __init__(self, relay_id: bytes):
        self.relay_id = relay_id
        self.state = "Init"
        self.tx = []  # (dst, tag_msg_bytes)
        self.last_seq = None

    def step(self, now: int, inbox: list):
        out = []
        if self.state == "Init":
            if attestation(b"\x01" * 8, 0, 1, b"hola") != GOLDEN:
                raise AssertionError("selftest attestation FALLA")
            self.state = "Discover"
        elif self.state in ("Discover", "Relay"):
            if now % 100 == 0:
                self.tx.append((b"\xFF" * 6, encode_msg(TAG_DISCOVERY, self.relay_id + struct.pack("<HH", CAPS_RELAY, PROTOCOL_VERSION))))
            for src, frame in inbox:
                msg = decode_msg(frame)
                if msg[0] == "Chunk":
                    seq, total, data = msg[1], msg[2], msg[3]
                    if seq == self.last_seq:
                        continue
                    self.tx.append((b"\xFF" * 6, encode_chunk(seq, total, data)))
                    self.tx.append((b"\xFF" * 6, encode_attestation(self.relay_id, attestation(self.relay_id, seq, total, data))))
                    self.last_seq = seq
                    self.tx.append((src, encode_ack(seq)))
        return out


def selftest():
    """Paridad HOST completa: dorado + framing + codec + coreografía de
    tramo (Chunk → reenvío + Attestation + Ack) contra el espejo."""
    ok = []
    # (1) vector dorado byte-a-byte
    assert attestation(b"\x01" * 8, 0, 1, b"hola") == GOLDEN, "dorado difiere"
    ok.append("dorado_blake3=OK")

    # (2) framing round-trip: encode → feed_frames → payload idéntico
    chunk = encode_chunk(7, 3, b"abc")
    frames = feed_frames(uart_frame(HOST_MAC, chunk))
    assert len(frames) == 1 and frames[0] == (HOST_MAC, chunk), "framing roto"
    ok.append("framing_uart=OK")

    # (3) codec round-trip espejo del firmware (chunk → decode → campos)
    kind, seq, total, data = decode_msg(frames[0][1])
    assert (kind, seq, total, data) == ("Chunk", 7, 3, b"abc"), "codec roto"
    ok.append("codec_binario=OK")

    # (4) coreografía del tramo contra el espejo del RelayCore:
    #     Chunk entra → sale Chunk reenviado + Attestation verificada + Ack.
    relay = MirrorRelay(bytes([0x51, 0x4D, 0x4F, 0x45, 0x56, 0x01, 0x00, 0x01]))
    relay.step(0, [])
    relay.step(100, [(HOST_MAC, chunk)])
    tx_kinds = [decode_msg(f)[0] for (_d, f) in relay.tx if decode_msg(f)[0] != "Discovery"]
    assert tx_kinds == ["Chunk", "Attestation", "Ack"], f"coreografía: {tx_kinds}"
    att_msg = decode_msg(relay.tx[-2][1])
    expect = attestation(relay.relay_id, 7, 3, b"abc")
    assert att_msg[2] == expect, "attestation espejo difiere de blake3 host"
    ok.append("coreografia_tramo=OK attestation_verificada=OK")

    # (5) mutación detectada (integridad end-to-end, lib.rs:34-36)
    assert attestation(relay.relay_id, 7, 3, b"abd") != expect, "mutación NO detectada"
    ok.append("mutacion_detectada=OK")

    print("T4A_HOST_PARITY " + " ".join(ok))
    print("NOTA: esto es la MITAD HOST (framing+codec+attestation+coreografía espejo).")
    print("NO es ESP32_8_8_PASS: el gate completo exige el firmware xtensa bajo QEMU (T4A_BLOCKED).")
    return 0


def run_qemu(cmd: str):
    """Modo --qemu: lanza el firmware bajo qemu-system-xtensa y ejecuta la
    sesión Discovery→Chunk→Attestation→Ack sobre stdio (requiere el binario
    xtensa compilado — ver docstring; sin él NO se afirma nada)."""
    import shlex
    import subprocess

    argv = shlex.split(cmd, posix=True)
    if not argv:
        raise ValueError("comando --qemu vacío")
    proc = subprocess.Popen(
        argv, shell=False, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT
    )
    boot = proc.stdout.readline()
    if BOOT_MARKER not in boot:
        print(f"T4A_QEMU_FAIL boot_marker ausente (salida: {boot[:120]!r})")
        proc.kill()
        return 1
    print("T4A_QEMU boot=OK marker=MOEV-RELAY-BOOT")
    relay_id = bytes([0x51, 0x4D, 0x4F, 0x45, 0x56, 0x01, 0x00, 0x01])
    chunk = encode_chunk(1, 1, b"moev-qemu-t4a")
    proc.stdin.write(uart_frame(HOST_MAC, chunk))
    proc.stdin.flush()
    import time

    time.sleep(2)
    # drenar salida no bloqueante
    import fcntl, os, select

    fcntl.fcntl(proc.stdout, fcntl.F_SETFL, os.O_NONBLOCK)
    stream = b""
    for _ in range(50):
        r, _, _ = select.select([proc.stdout], [], [], 0.2)
        if r:
            try:
                stream += proc.stdout.read(65536) or b""
            except (IOError, ValueError):
                break
    found = {"Chunk": None, "Attestation": None, "Ack": None}
    for _dst, payload in feed_frames(stream):
        try:
            msg = decode_msg(payload)
        except ValueError:
            continue
        if msg[0] in found and found[msg[0]] is None:
            found[msg[0]] = msg
    if found["Attestation"]:
        tag, rid, h = found["Attestation"]
        expect = attestation(rid, 1, 1, b"moev-qemu-t4a")
        if h == expect:
            print("T4A_QEMU attestation_verificada=OK (blake3 recomputado host)")
            if found["Ack"] and found["Ack"][1] == 1:
                print("T4A_QEMU_SESSION_OK chunk=relayado attestation=OK ack=OK")
                proc.kill()
                return 0
    print(f"T4A_QEMU_FAIL sesión incompleta: { {k: bool(v) for k, v in found.items()} }")
    proc.kill()
    return 1


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--selftest", action="store_true")
    ap.add_argument("--qemu", type=str, default=None, metavar="CMD")
    args = ap.parse_args()
    if args.qemu:
        sys.exit(run_qemu(args.qemu))
    sys.exit(selftest())
