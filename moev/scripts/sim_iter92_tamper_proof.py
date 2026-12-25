#!/usr/bin/env python3
"""Simulación falsable de `SessionLog` tamper-proof (`MOEVLOG2` + `.sl.hwm`, iter-92).

Modela 100 intentos de manipulación sobre un ledger `MOEVLOG2` usando SHA-256
como proxy de BLAKE3/Ed25519 (las pruebas criptográficas reales Ed25519 +
RFC 6962-BLAKE3 viven en `moev-core::storage::tests::test_sessionlog_*` y
`moev-gateway::tests::iter92_sessionlog_tamper_proof_*`):
- modificación de payload,
- modificación de `kind`,
- modificación de `merkle_root`,
- modificación de firma,
- reordenado / borrado de registro intermedio,
- rollback / truncado por debajo de `.sl.hwm`,
- sustitución de clave pública.

Criterio de falsación: 100 / 100 intentos rechazados (100 %).
Imprime `SIM_ITER92_TAMPER_PASS` si pasa.
"""

from __future__ import annotations

import hashlib
import hmac
from dataclasses import dataclass


@dataclass(frozen=True)
class Record:
    index: int
    kind: int
    payload: bytes
    root: bytes
    mac: bytes


def leaf_hash(index: int, kind: int, payload: bytes) -> bytes:
    h = hashlib.sha256()
    h.update(b"\x00MOEV-SL-LEAF-1")
    h.update(index.to_bytes(8, "little"))
    h.update(bytes([kind]))
    h.update(len(payload).to_bytes(4, "little"))
    h.update(payload)
    return h.digest()


def merkle_tree_hash(leaves: list[bytes]) -> bytes:
    if not leaves:
        return hashlib.sha256(b"").digest()
    if len(leaves) == 1:
        return leaves[0]
    k = 1
    while k < len(leaves) - k:
        k <<= 1
    return hashlib.sha256(b"\x01" + merkle_tree_hash(leaves[:k]) + merkle_tree_hash(leaves[k:])).digest()


def sign_mac(secret: bytes, index: int, kind: int, payload: bytes, root: bytes) -> bytes:
    msg = (
        b"MOEV-SL-REC-1"
        + index.to_bytes(8, "little")
        + bytes([kind])
        + hashlib.sha256(payload).digest()
        + root
    )
    return hmac.new(secret, msg, hashlib.sha256).digest()


def build_log(secret: bytes, items: list[tuple[int, bytes]]) -> tuple[list[Record], tuple[int, bytes]]:
    leaves: list[bytes] = []
    recs: list[Record] = []
    root = merkle_tree_hash(leaves)
    for idx, (kind, payload) in enumerate(items):
        leaves.append(leaf_hash(idx, kind, payload))
        root = merkle_tree_hash(leaves)
        recs.append(Record(idx, kind, payload, root, sign_mac(secret, idx, kind, payload, root)))
    return recs, (len(recs), root)


def verify_log(secret: bytes, recs: list[Record], hwm: tuple[int, bytes]) -> bool:
    leaves: list[bytes] = []
    for idx, rec in enumerate(recs):
        if rec.index != idx:
            return False
        leaves.append(leaf_hash(idx, rec.kind, rec.payload))
        expected_root = merkle_tree_hash(leaves)
        if rec.root != expected_root:
            return False
        if not hmac.compare_digest(rec.mac, sign_mac(secret, idx, rec.kind, rec.payload, expected_root)):
            return False
    hwm_count, hwm_root = hwm
    if len(recs) < hwm_count:
        return False
    if merkle_tree_hash(leaves[:hwm_count]) != hwm_root:
        return False
    return True


def main() -> None:
    secret = b"gateway-secret-key-iter92"
    wrong = b"attacker-secret-key-iter92"
    items = [(1, b"aporte-1000"), (3, b"CLCR1-session"), (16, b"DELA1-claim"), (14, b"COLS1-slash")]
    recs, hwm = build_log(secret, items)
    assert verify_log(secret, recs, hwm), "log legítimo rechazado"

    rejected = 0
    for i in range(100):
        cat = i % 7
        if cat == 0:  # modificar payload
            r = list(recs)
            t = r[i % len(r)]
            p = bytearray(t.payload)
            p[0] ^= 1
            r[i % len(r)] = Record(t.index, t.kind, bytes(p), t.root, t.mac)
            ok = verify_log(secret, r, hwm)
        elif cat == 1:  # modificar kind
            r = list(recs)
            t = r[i % len(r)]
            r[i % len(r)] = Record(t.index, (t.kind + 1) & 0xFF, t.payload, t.root, t.mac)
            ok = verify_log(secret, r, hwm)
        elif cat == 2:  # modificar merkle_root
            r = list(recs)
            t = r[i % len(r)]
            rt = bytearray(t.root)
            rt[i % 32] ^= 1
            r[i % len(r)] = Record(t.index, t.kind, t.payload, bytes(rt), t.mac)
            ok = verify_log(secret, r, hwm)
        elif cat == 3:  # modificar firma
            r = list(recs)
            t = r[i % len(r)]
            mc = bytearray(t.mac)
            mc[i % 32] ^= 1
            r[i % len(r)] = Record(t.index, t.kind, t.payload, t.root, bytes(mc))
            ok = verify_log(secret, r, hwm)
        elif cat == 4:  # reordenar / borrar intermedio
            r = [recs[0], recs[2], recs[1], recs[3]] if i % 2 == 0 else [recs[0], recs[2], recs[3]]
            ok = verify_log(secret, r, hwm)
        elif cat == 5:  # rollback / truncado
            r = recs[: len(recs) - 1]
            ok = verify_log(secret, r, hwm)
        else:  # clave distinta
            ok = verify_log(wrong, recs, hwm)
        if not ok:
            rejected += 1

    assert rejected == 100, f"tamper-proof refutado: {rejected}/100 rechazados"
    print(f"attacks=100 rejected={rejected} rejected_pct={rejected:.2f}%")
    print("SIM_ITER92_TAMPER_PASS")


if __name__ == "__main__":
    main()
