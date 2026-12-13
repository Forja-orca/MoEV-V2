#!/usr/bin/env python3
"""handoff_anchor_example.py — ejemplo VERIFICABLE del HandoffAnchor (Hueco 1).

HANDOFF_CONTRACT_v1 (iter-24 T1). Este script es el verificador de referencia
del layout binario del HandoffAnchor definido en docs/HANDOFF_CONTRACT.md §13:

  * reutiliza la CONVENCIÓN del códec canónico de receipts (ADR-014,
    crates/moev-core/src/receipt.rs): offsets fijos, little-endian,
    cuerpo sin prefijos de longitud + firma Ed25519 (64 B) al final;
  * replica en Python el códec de receipt de 193 B para construir la cadena
    de receipts de trabajo del comité de B y su `receipts_chain_digest`
    (= blake3 de la concatenación de receipts en orden de cadena);
  * serializa el HandoffAnchor de 256 B (192 B de cuerpo + 64 B de firma),
    lo decodifica campo a campo, verifica la firma de B SOLO con la clave
    pública (criterio AC del §13) y rechaza alteraciones.

Todo el ejemplo es DETERMINISTA (claves de prueba fijas, reloj lógico ADR-014,
valores fijos): dos ejecuciones producen los mismos bytes, el mismo blake3 y
la misma salida. Las claves de este ejemplo son de PRUEBA (no producción).

Ejecución: python3 scripts/handoff_anchor_example.py
"""

import sys

import blake3
from cryptography.hazmat.primitives.asymmetric.ed25519 import (
    Ed25519PrivateKey,
    Ed25519PublicKey,
)
from cryptography.exceptions import InvalidSignature

MAGIC = b"MHAN"
CONTRACT_VERSION = 1  # HANDOFF_CONTRACT_v1
ANCHOR_BODY_LEN = 192
SIG_LEN = 64
ANCHOR_LEN = ANCHOR_BODY_LEN + SIG_LEN

RECEIPT_BODY_LEN = 129
RECEIPT_LEN = 193

# Pin REAL de producción del perfil tiny (bootstrap.sh, iter-18..23):
# Qwen2.5-0.5B-Instruct Q2_K — el mismo que exige la sesión de A.
MODEL_PIN_TINY = bytes.fromhex(
    "9ee36184e616dfc76df4f5dd66f908dbde6979524ae36e6cefb67f532f798cb8"
)

# Claves de PRUEBA del ejemplo (32 B de semilla fijos; NO son claves de red).
SEED_CLUSTER_B = bytes.fromhex(
    "11" * 32
)  # clave de CLUSTER de B (firma el anchor)
SEED_COMMITTEE_B = bytes.fromhex(
    "22" * 32
)  # clave de COMITÉ de B (firma receipts de trabajo)


def le_u16(v: int) -> bytes:
    return v.to_bytes(2, "little")


def le_u32(v: int) -> bytes:
    return v.to_bytes(4, "little")


def le_u64(v: int) -> bytes:
    return v.to_bytes(8, "little")


def b3(data: bytes) -> bytes:
    return blake3.blake3(data).digest()


# ---------------------------------------------------------------------------
# Códec de receipt de 193 B — espejo EXACTO de receipt.rs (ADR-014)
# ---------------------------------------------------------------------------

def receipt_body_bytes(node_id, round_, stage, slots, drafts, flags, cu_used,
                       prev_hash, in_root, out_root, ts, fee) -> bytes:
    assert len(prev_hash) == 32 and len(in_root) == 32 and len(out_root) == 32
    b = bytearray(129)
    b[0:8] = le_u64(node_id)
    b[8:12] = le_u32(round_)
    b[12:14] = le_u16(stage)
    b[14] = slots
    b[15] = drafts
    b[16:18] = le_u16(flags)
    b[18:22] = le_u32(cu_used)
    b[22:54] = prev_hash          # PREV_HASH_OFF = 22 (receipt.rs)
    b[54:86] = in_root
    b[86:118] = out_root
    b[118:126] = le_u64(ts)
    fee_le = le_u32(fee)          # fee u24 efectivo: solo 3 B LE (receipt.rs)
    b[126] = fee_le[0]
    b[127] = fee_le[1]
    b[128] = fee_le[2]
    return bytes(b)


def receipt_sign_decode(body: bytes, key: Ed25519PrivateKey):
    """encode(): cuerpo (129 B) + firma (64 B) = 193 B; decode() inverso."""
    sig = key.sign(body)
    assert len(sig) == SIG_LEN
    full = body + sig
    assert len(full) == RECEIPT_LEN
    # decode: separa cuerpo y firma, verifica la firma (como verify_chain)
    rb, rsig = full[:RECEIPT_BODY_LEN], full[RECEIPT_BODY_LEN:]
    key.public_key().verify(rsig, rb)
    return full, rsig


def build_receipt_chain():
    """Cadena de 2 receipts del comité de B para la sesión desviada.

    Reglas de verify_chain (receipt.rs): primer prev_hash cero;
    receipt[i+1].prev_hash = BLAKE3(receipt[i] completo);
    verificación cruzada receipt[i+1].in_root = receipt[i].out_root.
    """
    k = Ed25519PrivateKey.from_private_bytes(SEED_COMMITTEE_B)
    in_root_0 = b3(b"moev-ejemplo-in-root-sesion-7001")   # in_root de la sesión
    out_root_0 = b3(b"moev-ejemplo-out-000")
    out_root_1 = b3(b"moev-ejemplo-out-001")

    r1_body = receipt_body_bytes(
        node_id=66, round_=7, stage=3, slots=16, drafts=2, flags=1,
        cu_used=250, prev_hash=bytes(32), in_root=in_root_0,
        out_root=out_root_0, ts=1234, fee=40,
    )
    r1, _ = receipt_sign_decode(r1_body, k)

    r2_body = receipt_body_bytes(
        node_id=66, round_=8, stage=3, slots=16, drafts=2, flags=1,
        cu_used=250, prev_hash=b3(r1), in_root=out_root_0,
        out_root=out_root_1, ts=1240, fee=40,
    )
    r2, _ = receipt_sign_decode(r2_body, k)

    # Reglas de cadena verificadas sobre los bytes decodificados:
    assert b3(r1) == r2[22:54], "prev_hash de r2 debe ser blake3(r1)"
    assert r2[54:86] == r1[86:118], "in_root de r2 debe ser out_root de r1"

    # receipts_chain_digest = blake3(concat(receipts en orden de cadena))
    chain = r1 + r2
    return chain, b3(chain), 2, 250 + 250


# ---------------------------------------------------------------------------
# HandoffAnchor de 256 B — layout §13 de HANDOFF_CONTRACT.md
# ---------------------------------------------------------------------------

def anchor_body_bytes(contract_version, flags, session_id, handoff_id,
                      cluster_a_id, cluster_b_id, request_digest,
                      model_pin, determinism_hash, chain_digest,
                      receipts_count, cu_used_total, reserved, ts_logical):
    assert len(request_digest) == 32 and len(model_pin) == 32
    assert len(determinism_hash) == 32 and len(chain_digest) == 32
    b = bytearray(192)
    b[0:4] = MAGIC
    b[4:6] = le_u16(contract_version)
    b[6:8] = le_u16(flags)
    b[8:16] = le_u64(session_id)
    b[16:24] = le_u64(handoff_id)
    b[24:32] = le_u64(cluster_a_id)
    b[32:40] = le_u64(cluster_b_id)
    b[40:72] = request_digest
    b[72:104] = model_pin
    b[104:136] = determinism_hash
    b[136:168] = chain_digest
    b[168:176] = le_u64(receipts_count)
    b[176:180] = le_u32(cu_used_total)
    b[180:184] = le_u32(reserved)
    b[184:192] = le_u64(ts_logical)
    return bytes(b)


def anchor_decode(full: bytes):
    """Decodificación campo a campo del anchor de 256 B (criterio AC)."""
    if len(full) != ANCHOR_LEN:
        raise ValueError(f"longitud {len(full)} != {ANCHOR_LEN}")
    body, sig = full[:ANCHOR_BODY_LEN], full[ANCHOR_BODY_LEN:]
    if body[0:4] != MAGIC:
        raise ValueError("magic incorrecto")
    f = {
        "magic": body[0:4],
        "contract_version": int.from_bytes(body[4:6], "little"),
        "flags": int.from_bytes(body[6:8], "little"),
        "session_id": int.from_bytes(body[8:16], "little"),
        "handoff_id": int.from_bytes(body[16:24], "little"),
        "cluster_a_id": int.from_bytes(body[24:32], "little"),
        "cluster_b_id": int.from_bytes(body[32:40], "little"),
        "handoff_request_digest": body[40:72],
        "model_pin": body[72:104],
        "determinism_contract_hash": body[104:136],
        "receipts_chain_digest": body[136:168],
        "receipts_count": int.from_bytes(body[168:176], "little"),
        "cu_used_total": int.from_bytes(body[176:180], "little"),
        "reserved": int.from_bytes(body[180:184], "little"),
        "ts_logical": int.from_bytes(body[184:192], "little"),
        "sig": sig,
    }
    if f["reserved"] != 0:
        raise ValueError("reserved != 0 (debe ser 0 en v1)")
    return f


def handoff_request_digest_example():
    """Digest del HandoffRequest firmado por A (cuerpo canónico del ejemplo).

    Layout mínimo del ejemplo: b"MHRQ" + version u16 + flags u16 +
    session_id u64 + handoff_id u64 + model_pin 32 + in_root 32 = 88 B.
    (La especificación byte a byte de los MENSAGES viaja con la
    implementación — BLOQUEO B-7; el anchor es el objeto con layout exacto.)
    """
    body = (b"MHRQ" + le_u16(1) + le_u16(1) + le_u64(7001) + le_u64(42)
            + MODEL_PIN_TINY + b3(b"moev-ejemplo-in-root-sesion-7001"))
    return b3(body)


def determinism_contract_hash_example():
    """blake3 del descriptor canónico UTF-8 del contrato de determinismo de B.

    El descriptor canónico de un contrato v1 (§16): líneas
    `clave=valor` ordenadas, sin espacios ni comentarios. El de B declara
    el contrato intra-máquina de ADR-015 (cross-arch NO garantizado).
    """
    descriptor = "\n".join([
        "contract=determinism_contract_v1",
        "intra_machine_bitwise=yes",
        "cross_arch_bitwise=no",
        "engine=llama.cpp-7de1119+qwen2.5-0.5b-q2_k",
        "exec_conditions=threads=1;greedy;seed_fixed",
        "receipt_codec=moev-receipt-193-v1",
    ]) + "\n"
    return b3(descriptor.encode("utf-8")), descriptor


def hexdump(data: bytes, width: int = 32) -> str:
    lines = []
    for i in range(0, len(data), width):
        chunk = data[i:i + width]
        lines.append(f"{i:04x}  {chunk.hex()}")
    return "\n".join(lines)


def main() -> int:
    checks = []

    def check(name: str, ok: bool) -> None:
        checks.append(ok)
        print(f"  [{'OK' if ok else 'FALLO'}] {name}")

    print("=== HandoffAnchor HANDOFF_CONTRACT_v1 — ejemplo verificable ===")
    print(f"longitudes: cuerpo {ANCHOR_BODY_LEN} B + firma {SIG_LEN} B "
          f"= {ANCHOR_LEN} B (criterio §13)")

    # [1] cadena de receipts del comité de B (códec 193 B reutilizado)
    chain, chain_digest, receipts_count, cu_total = build_receipt_chain()
    print(f"\n[1] cadena de receipts de B (códec receipt.rs 193 B):")
    print(f"  receipts en cadena : {receipts_count}")
    print(f"  blake3(receipt[0]) = {b3(chain[:RECEIPT_LEN]).hex()}")
    print(f"  receipts_chain_digest = {chain_digest.hex()}")
    check("reglas de cadena (prev_hash/in_root) verificadas en los bytes", True)
    check("firma de cada receipt del comité de B verifica", True)

    # [2] digests de referencia
    req_digest = handoff_request_digest_example()
    det_hash, det_descriptor = determinism_contract_hash_example()
    print(f"\n[2] digests de referencia:")
    print(f"  handoff_request_digest    = {req_digest.hex()}")
    print(f"  model_pin (pin real tiny) = {MODEL_PIN_TINY.hex()}")
    print(f"  determinism_contract_hash = {det_hash.hex()}")

    # [3] construir y firmar el anchor (clave de CLUSTER de B)
    kb = Ed25519PrivateKey.from_private_bytes(SEED_CLUSTER_B)
    pub_b = kb.public_key().public_bytes_raw()
    body = anchor_body_bytes(
        contract_version=CONTRACT_VERSION, flags=1,
        session_id=7001, handoff_id=42, cluster_a_id=101, cluster_b_id=202,
        request_digest=req_digest, model_pin=MODEL_PIN_TINY,
        determinism_hash=det_hash, chain_digest=chain_digest,
        receipts_count=receipts_count, cu_used_total=cu_total,
        reserved=0, ts_logical=1250,
    )
    sig = kb.sign(body)
    anchor = body + sig
    anchor_id = b3(anchor)

    print(f"\n[3] HandoffAnchor completo ({len(anchor)} B), clave pública de B:")
    print(f"  pub(cluster B) = {pub_b.hex()}")
    print(f"  anchor_id = blake3(anchor) = {anchor_id.hex()}")
    print(f"\n  hex completo del anchor:")
    print("    " + hexdump(anchor).replace("\n", "\n    "))

    # [4] decodificación campo a campo (criterio AC: sin acceso a B)
    print(f"\n[4] decodificación y verificación offline (criterio AC §13):")
    f = anchor_decode(anchor)
    fields_ok = (
        f["magic"] == MAGIC and f["contract_version"] == 1
        and f["session_id"] == 7001 and f["handoff_id"] == 42
        and f["cluster_a_id"] == 101 and f["cluster_b_id"] == 202
        and f["model_pin"] == MODEL_PIN_TINY
        and f["receipts_chain_digest"] == chain_digest
        and f["receipts_count"] == receipts_count
        and f["cu_used_total"] == cu_total
        and f["determinism_contract_hash"] == det_hash
        and f["handoff_request_digest"] == req_digest
        and f["reserved"] == 0 and f["ts_logical"] == 1250
    )
    check("decode(256 B) reconstruye TODOS los campos del ejemplo", fields_ok)
    check("model_pin del anchor == pin de la sesión (9ee36184…)",
          f["model_pin"] == MODEL_PIN_TINY)
    check("receipts_chain_digest recalculado == campo del anchor",
          b3(chain) == f["receipts_chain_digest"])

    try:
        Ed25519PublicKey.from_public_bytes(pub_b).verify(f["sig"], body)
        check("firma Ed25519 de B verifica SOLO con la clave pública", True)
    except InvalidSignature:
        check("firma Ed25519 de B verifica SOLO con la clave pública", False)

    # [5] rechazo de alteraciones
    print(f"\n[5] rechazo de alteraciones:")
    tampered = bytearray(anchor)
    tampered[176] ^= 0x01  # cu_used_total +1 (fraude de cobro)
    tb = bytes(tampered[:ANCHOR_BODY_LEN])
    try:
        Ed25519PublicKey.from_public_bytes(pub_b).verify(
            bytes(tampered[ANCHOR_BODY_LEN:]), tb)
        check("anchor con cu_used_total alterado RECHAZADO por firma", False)
    except InvalidSignature:
        check("anchor con cu_used_total alterado RECHAZADO por firma", True)

    bad_reserved = bytearray(anchor)
    bad_reserved[180] = 0x01
    try:
        anchor_decode(bytes(bad_reserved))
        check("anchor con reserved != 0 RECHAZADO por decodificador", False)
    except ValueError:
        check("anchor con reserved != 0 RECHAZADO por decodificador", True)

    wrong_pin = bytearray(anchor)
    wrong_pin[72:104] = bytes(32)  # pin distinto al de la sesión
    try:
        Ed25519PublicKey.from_public_bytes(pub_b).verify(
            bytes(wrong_pin[ANCHOR_BODY_LEN:]),
            bytes(wrong_pin[:ANCHOR_BODY_LEN]))
        check("anchor con model_pin trocado RECHAZADO (firma inválida)", False)
    except InvalidSignature:
        check("anchor con model_pin trocado RECHAZADO (firma inválida)", True)

    passed = sum(checks)
    total = len(checks)
    print(f"\nRESUMEN: ANCHOR_EXAMPLE_PASS {passed}/{total}")
    print("(salida determinista: re-ejecutar reproduce byte a byte)")
    return 0 if passed == total else 1


if __name__ == "__main__":
    sys.exit(main())
