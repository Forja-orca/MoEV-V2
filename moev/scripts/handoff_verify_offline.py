#!/usr/bin/env python3
"""handoff_verify_offline.py (iter-26 T2) — verificador OFFLINE del handoff.

Extiende handoff_anchor_example.py: no solo construye el ejemplo — VERIFICA
un HandoffReceiptBundle completo en 3 pasos (§9 del contrato, ADR-014):

  paso 1 — cadena de B: primer prev_hash cero, receipt[i].prev_hash =
           BLAKE3(receipt[i-1]), firma Ed25519 de CADA receipt (con la clave
           de cluster de B — en el prototipo el comité de B es su propia
           clave de cluster, 1 signatario), y cruce in_root=out_root del
           anterior DENTRO de la misma ronda (regla §5.3 v1.1).
  paso 2 — anchor: receipts_chain_digest = BLAKE3(concat(receipts)),
           receipts_count y cu_used_total coinciden, request_digest =
           BLAKE3(cuerpo canónico del HandoffRequest que incluye
           prev_receipt_root_A), firma del anchor válida con pubkey_B.
           El verificador REPORTA tramo_out_root (último out_root de la
           cadena — queda ligado por el chain_digest que lo cubre).
  paso 3 — input_commitment == primer in_root de la cadena de B.

Alcance v1: pubkey_A va en la cabecera como CONTEXTO (la firma de A sobre
el HandoffRequest se verifica DENTRO del protocolo, no offline — el bundle
no lleva la request firmada); todo lo que B firma (receipts y anchor) sí
se verifica offline bit a bit.

Formato del bundle (MHVB v1 — LO MISMO que escribe el lado Rust en T3):
  "MHVB" | u16 ver=1 | u32 n_receipts | u32 reserved=0
  u64 session | u64 handoff | u64 cluster_a | u64 cluster_b
  32B model_pin | 32B determinism_hash | 32B prev_receipt_root_A
  32B input_commitment | 32B pubkey_A | 32B pubkey_B
  u32 cu_estimadas | u64 deadline (los del HandoffRequest canónico)
  n × 193B receipts (receipt.rs) | 256B anchor (§13)

Salida: OFFLINE_VERIFY_PASS (3 pasos) u OFFLINE_VERIFY_FAIL_STEP_N con
causa; exit 0 solo con PASS. Uso:
  python3 scripts/handoff_verify_offline.py BUNDLE.mhvb
  python3 scripts/handoff_verify_offline.py --selftest
"""

import sys

# Dependencia DECLARADA (iter-27 T3): sin blake3 NO se degrada el hash (el
# anchor_id tiene que ser reproducible bit a bit — un fallback a blake2b
# cambiaría TODOS los digests y rompería la verificación cruzada con el
# códec Rust): se exige la instalación exacta con el comando para el
# usuario y exit 2. docs/PYTHON_DEPS.md documenta la dependencia.
try:
    import blake3
except ImportError:
    print("ERROR: falta la dependencia 'blake3' (módulo pip, NO es hashlib).")
    print("El verificador NO usa fallback: el anchor_id debe ser reproducible")
    print("bit a bit con el códec Rust — un hash alternativo cambiaría todos")
    print("los digests. Instálala con:")
    print("    pip install blake3")
    sys.exit(2)
from cryptography.hazmat.primitives.asymmetric.ed25519 import (
    Ed25519PrivateKey,
    Ed25519PublicKey,
)

from handoff_anchor_example import (
    ANCHOR_LEN,
    MODEL_PIN_TINY,
    RECEIPT_BODY_LEN,
    RECEIPT_LEN,
    SEED_CLUSTER_B,
    SEED_COMMITTEE_B,
    anchor_body_bytes,
    anchor_decode,
    b3,
    determinism_contract_hash_example,
    le_u16,
    le_u32,
    le_u64,
    receipt_body_bytes,
)

MAGIC_BUNDLE = b"MHVB"
BUNDLE_VERSION = 1
HEADER_LEN = 4 + 2 + 4 + 4 + 32 + 32 * 4  # magic+ver+n+reserved+4×u64+4×32B… ver abajo


def _fail(step: int, cause: str) -> int:
    print(f"OFFLINE_VERIFY_FAIL_STEP_{step}: {cause}")
    return 1


def verify_bundle(data: bytes, expected_pubkey_b: bytes | None = None) -> tuple[int, dict]:
    """Verifica el bundle en 3 pasos. Devuelve (exit_code, resumen)."""
    # ---- parseo del contenedor ------------------------------------------
    if data[0:4] != MAGIC_BUNDLE:
        return _fail(0, "magic del bundle != MHVB"), {}
    ver = int.from_bytes(data[4:6], "little")
    if ver != BUNDLE_VERSION:
        return _fail(0, f"versión de bundle {ver} != 1"), {}
    n = int.from_bytes(data[6:10], "little")
    if int.from_bytes(data[10:14], "little") != 0:
        return _fail(0, "reserved != 0"), {}
    o = 14
    session = int.from_bytes(data[o:o + 8], "little"); o += 8
    handoff = int.from_bytes(data[o:o + 8], "little"); o += 8
    cluster_a = int.from_bytes(data[o:o + 8], "little"); o += 8
    cluster_b = int.from_bytes(data[o:o + 8], "little"); o += 8
    model_pin = data[o:o + 32]; o += 32
    det_hash = data[o:o + 32]; o += 32
    prev_receipt_root_a = data[o:o + 32]; o += 32
    input_commitment = data[o:o + 32]; o += 32
    pubkey_a = data[o:o + 32]; o += 32
    pubkey_b = data[o:o + 32]; o += 32
    cu_estimadas = int.from_bytes(data[o:o + 4], "little"); o += 4
    deadline = int.from_bytes(data[o:o + 8], "little"); o += 8
    esperado = o + n * RECEIPT_LEN + ANCHOR_LEN
    if len(data) != esperado:
        return _fail(0, f"longitud {len(data)} != esperado {esperado}"), {}
    receipts = [
        data[o + i * RECEIPT_LEN:o + (i + 1) * RECEIPT_LEN]
        for i in range(n)
    ]
    anchor_full = data[o + n * RECEIPT_LEN:]

    # ---- paso 1: cadena de B (prev_hash + firmas + cruce ADR-014) --------
    if not receipts:
        return _fail(1, "cadena vacía"), {}
    if expected_pubkey_b is not None and pubkey_b != expected_pubkey_b:
        return _fail(1, "pubkey_B del bundle no coincide con --expected-pubkey-b"), {}
    pub_b = Ed25519PublicKey.from_public_bytes(pubkey_b)
    prev_out = None
    for i, r in enumerate(receipts):
        rb, rsig = r[:RECEIPT_BODY_LEN], r[RECEIPT_BODY_LEN:]
        try:
            pub_b.verify(rsig, rb)  # firma del emisor (clave de cluster B)
        except Exception as exc:  # noqa: BLE001 — informe exacto al operador
            return _fail(1, f"receipt {i}: firma inválida ({exc})"), {}
        prev_hash = r[22:54]
        in_root = r[54:86]
        out_root = r[86:118]
        round_ = int.from_bytes(r[8:12], "little")
        if i == 0:
            if prev_hash != bytes(32):
                return _fail(1, "receipt 0: prev_hash != 0"), {}
        else:
            if prev_hash != b3(receipts[i - 1]):
                return _fail(1, f"receipt {i}: prev_hash != BLAKE3(anterior)"), {}
            prev_round = int.from_bytes(receipts[i - 1][8:12], "little")
            if round_ == prev_round and in_root != prev_out:
                return _fail(
                    1,
                    f"receipt {i}: misma ronda e in_root != out_root anterior (ADR-014)",
                )
        prev_out = out_root
    print(f"  [paso 1 OK] cadena de {n} receipt(s): prev_hash encadenado, "
          f"firmas con pubkey_B, cruce in_root/out_root por ronda")

    # ---- paso 2: anchor (digests + request + firma de B) ------------------
    try:
        a = anchor_decode(anchor_full)
    except ValueError as exc:
        return _fail(2, f"anchor ilegible ({exc})"), {}
    chain_digest = b3(b"".join(receipts))
    if a["receipts_chain_digest"] != chain_digest:
        return _fail(2, "receipts_chain_digest != BLAKE3(concat receipts)"), {}
    cu_sum = sum(
        int.from_bytes(r[18:22], "little") for r in receipts
    )
    if a["receipts_count"] != n or a["cu_used_total"] != cu_sum:
        return _fail(2, f"anchor count/cu != cadena ({a['receipts_count']}/{a['cu_used_total']} vs {n}/{cu_sum})"), {}
    if a["model_pin"] != model_pin:
        return _fail(2, "model_pin del anchor != model_pin del bundle"), {}
    if a["determinism_contract_hash"] != det_hash:
        return _fail(2, "determinism_hash del anchor != del bundle"), {}
    if a["session_id"] != session or a["handoff_id"] != handoff or a["cluster_a_id"] != cluster_a or a["cluster_b_id"] != cluster_b:
        return _fail(2, "ids del anchor != cabecera del bundle"), {}
    # request_digest: cuerpo canónico de PRODUCCIÓN (el que A firmó y B
    # verificó en el cable): handoff u64 + session u64 + pin 32 +
    # prev_receipt_root_A 32 + cu_estimadas u32 + deadline u64
    request_body = (b"MHRQ" + le_u64(handoff) + le_u64(session) + model_pin
                    + prev_receipt_root_a + le_u32(cu_estimadas)
                    + le_u64(deadline))
    if a["handoff_request_digest"] != b3(request_body):
        return _fail(2, "request_digest != BLAKE3(request de producción con prev_receipt_root_A)"), {}
    try:
        pub_b.verify(a["sig"], anchor_full[:192])
    except Exception as exc:  # noqa: BLE001
        return _fail(2, f"firma del anchor inválida ({exc})"), {}
    tramo_out_root = receipts[-1][86:118]
    anchor_id = b3(anchor_full)
    print(f"  [paso 2 OK] anchor: chain_digest/cu/pin/ids/request(prev_receipt_root_A) "
          f"y firma de B verifican · tramo_out_root={tramo_out_root.hex()[:16]}… "
          f"(ligado por chain_digest) · anchor_id={anchor_id.hex()[:16]}…")

    # ---- paso 3: input_commitment ----------------------------------------
    if input_commitment != receipts[0][54:86]:
        return _fail(3, "input_commitment != primer in_root de la cadena de B"), {}
    print(f"  [paso 3 OK] input_commitment == primer in_root de B")

    return 0, {
        "anchor_id": anchor_id.hex(),
        "tramo_out_root": tramo_out_root.hex(),
        "receipts": n,
        "cu_used_total": cu_sum,
        "session": session,
        "handoff": handoff,
    }


# ---------------------------------------------------------------------------
# constructor del bundle de selftest (el mismo que usará T3 desde Rust)
# ---------------------------------------------------------------------------

def build_bundle(session=8_001, handoff=42, cluster_a=101, cluster_b=202,
                 n_rounds=3, receipt_seed: bytes | None = None) -> bytes:
    """Construye un bundle MHVB válido con la cadena de B (clave de cluster)."""
    k_b = Ed25519PrivateKey.from_private_bytes(SEED_CLUSTER_B)
    pub_b = k_b.public_key().public_bytes_raw()
    # Prototipo: el comité de B es su PROPIA clave de cluster (1 signatario)
    # — el verificador offline solo recibe pubkeys A y B (T2). Multi-etapa
    # real con claves de comité registradas → mitad 2 de B-7 (hardware).
    det_hash, _ = determinism_contract_hash_example()
    prev_receipt_root_a = b3(b"moev-sesion-8001-in-root")
    input_commitment = prev_receipt_root_a  # el tramo arranca del estado de A

    receipts = []
    prev_hash = bytes(32)
    in_root = input_commitment
    seed = receipt_seed if receipt_seed is not None else b"moev-tramo-B-tinymoe"
    for r in range(n_rounds):
        out_root = b3(seed + f"out-{r:03d}".encode())
        body = receipt_body_bytes(
            node_id=0xB0B, round_=r + 1, stage=0, slots=16, drafts=2,
            flags=1, cu_used=250, prev_hash=prev_hash, in_root=in_root,
            out_root=out_root, ts=(r + 1) * 10, fee=40,
        )
        full = body + k_b.sign(body)
        receipts.append(full)
        prev_hash = b3(full)
        in_root = out_root
    chain_digest = b3(b"".join(receipts))
    request_body = (b"MHRQ" + le_u64(handoff) + le_u64(session)
                    + MODEL_PIN_TINY + prev_receipt_root_a
                    + le_u32(750) + le_u64(12_000))
    request_digest = b3(request_body)
    body = anchor_body_bytes(
        contract_version=1, flags=1, session_id=session, handoff_id=handoff,
        cluster_a_id=cluster_a, cluster_b_id=cluster_b,
        request_digest=request_digest, model_pin=MODEL_PIN_TINY,
        determinism_hash=det_hash, chain_digest=chain_digest,
        receipts_count=len(receipts),
        cu_used_total=250 * len(receipts), reserved=0,
        ts_logical=n_rounds * 10 + 1,
    )
    anchor = body + k_b.sign(body)
    out = bytearray()
    out += MAGIC_BUNDLE + le_u16(BUNDLE_VERSION) + le_u32(len(receipts)) + le_u32(0)
    out += le_u64(session) + le_u64(handoff) + le_u64(cluster_a) + le_u64(cluster_b)
    out += MODEL_PIN_TINY + det_hash + prev_receipt_root_a + input_commitment
    out += b3(b"clave-A-prototipo") + pub_b
    out += le_u32(750) + le_u64(12_000)  # cu_estimadas y deadline del request
    out += b"".join(receipts) + anchor
    return bytes(out)


def selftest() -> int:
    """PASS en el bundle válido y FAIL_STEP_N en cada fraude (§9)."""
    ok = verify_bundle(build_bundle())[0]
    print(f"  bundle válido → exit {ok}" + (" (OFFLINE_VERIFY_PASS)" if ok == 0 else ""))
    d = bytearray(build_bundle())
    # cabecera MHVB = 14+32+192+12 = 250 B; cu_used de receipt 0 = 250+18
    d[250 + 18] ^= 0x01  # cu_used del receipt 0 → firma del receipt inválida
    r1 = verify_bundle(bytes(d))[0]
    d2 = bytearray(build_bundle())
    d2[len(d2) - ANCHOR_LEN + 176] ^= 0x01  # cu_used_total del anchor
    r2 = verify_bundle(bytes(d2))[0]
    d3 = bytearray(build_bundle())
    d3[14 + 32 + 96] ^= 0x01  # input_commitment (offset 142: 14+32+96)
    r3 = verify_bundle(bytes(d3))[0]
    fraudes = [("cu_used del receipt alterado", r1),
               ("cu_used_total del anchor alterado", r2),
               ("input_commitment alterado", r3)]
    for nombre, rc in fraudes:
        print(f"  fraude ({nombre}) → exit {rc} (rechazado)" if rc != 0
              else f"  fraude ({nombre}) → NO DETECTADO")
    if ok == 0 and all(rc != 0 for _, rc in fraudes):
        print("OFFLINE_VERIFY_PASS (selftest: válido PASS + 3 fraudes rechazados)")
        return 0
    return 1


def main(argv: list[str]) -> int:
    if len(argv) == 2 and argv[1] == "--selftest":
        return selftest()
    expected_pk: bytes | None = None
    args = argv[1:]
    if len(args) == 3 and args[1] == "--expected-pubkey-b":
        try:
            expected_pk = bytes.fromhex(args[2])
        except ValueError:
            print("ERROR: --expected-pubkey-b debe ser hex de 32 bytes (64 chars)", file=sys.stderr)
            return 2
        if len(expected_pk) != 32:
            print("ERROR: --expected-pubkey-b debe medir 32 bytes exactos", file=sys.stderr)
            return 2
        bundle_path = args[0]
    elif len(args) == 1:
        bundle_path = args[0]
    else:
        print(__doc__)
        return 2
    with open(bundle_path, "rb") as fh:
        data = fh.read()
    rc, res = verify_bundle(data, expected_pubkey_b=expected_pk)
    if rc == 0:
        print("OFFLINE_VERIFY_PASS " + " ".join(f"{k}={v}" for k, v in res.items()))
    return rc


if __name__ == "__main__":
    sys.exit(main(sys.argv))
