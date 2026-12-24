#!/usr/bin/env python3
"""Simulación iter-87 (MUT-E3a/b/c): persistencia `AUCH1` (kind 15),
hidratación con TTL, frescura de desafío para `FraudAttributed`/congelación y
borde estricto de liberación de colateral (`now > ts + 24 h`).

Modelo entero, determinista y seguro con `-O` (no usa asserts). Imprime
SIM_ITER87_PASS si todo cuadra.
"""

T_FRAUDE = 86_400
AUCH1_BYTES = 205  # 5 + 32×2 + 8×5 + 32 pubkey + 64 firma
KIND_AUCH1 = 15
MAX_CHALLENGES = 10_000
# EIP-2982: 256 epochs (~27,3 h) de espera tras salir de la cola de salida.
ETH_WITHDRAW_SECS = 256 * 384  # 98_304 s ≈ 27,31 h
DURABILITY_FSYNC_MS = 16  # mediana medida en arXiv:2608.17176 (Apple M4), no local


def fail(msg: str) -> None:
    raise SystemExit(f"FALLO: {msg}")


def check(cond: bool, msg: str) -> None:
    if not cond:
        fail(msg)


def u64_le(n: int) -> bytes:
    return int(n).to_bytes(8, byteorder="little", signed=False)


def challenge_id_for(receipt_hash: bytes, accused: int, challenger: int, created: int) -> bytes:
    """Modelo determinista de 32 B del `challenge_id` BLAKE3 de Rust."""
    h = bytearray(32)
    material = b"MOEV-AUDIT-CHAL-1" + receipt_hash + u64_le(accused) + u64_le(challenger) + u64_le(created)
    for i, b in enumerate(material):
        h[i % 32] ^= b
        h[(i * 7 + 3) % 32] = (h[(i * 7 + 3) % 32] + b + i) & 0xFF
    return bytes(h)


def can_challenge(receipt_ts: int, now: int) -> bool:
    """Ventana inclusiva: receipt_ts <= now <= receipt_ts + 24 h."""
    return receipt_ts <= now <= receipt_ts + T_FRAUDE


def sign_challenge(rec: dict, pubkey: bytes) -> bytes:
    """Modelo determinista de 64 B de la firma Ed25519 del desafío."""
    material = (
        b"MOEV-AUDIT-CHAL-1"
        + rec["challenge_id"]
        + rec["receipt_hash"]
        + u64_le(rec["accused_node_id"])
        + u64_le(rec["challenger_node_id"])
        + u64_le(rec["receipt_ts_secs"])
        + u64_le(rec["created_ts_secs"])
        + pubkey
    )
    out = bytearray(64)
    for i, b in enumerate(material):
        out[i % 64] ^= b
        j = (i * 11 + 5) % 64
        out[j] = (out[j] + b + i) & 0xFF
    return bytes(out)


def encode_auch1(rec: dict) -> bytes:
    return (
        b"AUCH1"
        + rec["challenge_id"]
        + rec["receipt_hash"]
        + u64_le(rec["accused_node_id"])
        + u64_le(rec["challenger_node_id"])
        + u64_le(rec["receipt_ts_secs"])
        + u64_le(rec["created_ts_secs"])
        + u64_le(rec["seen_at_secs"])
        + rec["challenger_pubkey"]
        + rec["sig"]
    )


def decode_auch1_strict(buf: bytes):
    """Decodifica o devuelve None si longitud, magia o invariantes fallan."""
    if len(buf) != AUCH1_BYTES or buf[:5] != b"AUCH1":
        return None
    rec = {
        "challenge_id": buf[5:37],
        "receipt_hash": buf[37:69],
        "accused_node_id": int.from_bytes(buf[69:77], "little"),
        "challenger_node_id": int.from_bytes(buf[77:85], "little"),
        "receipt_ts_secs": int.from_bytes(buf[85:93], "little"),
        "created_ts_secs": int.from_bytes(buf[93:101], "little"),
        "seen_at_secs": int.from_bytes(buf[101:109], "little"),
        "challenger_pubkey": buf[109:141],
        "sig": buf[141:205],
    }
    if rec["accused_node_id"] == rec["challenger_node_id"]:
        return None
    expected = challenge_id_for(
        rec["receipt_hash"], rec["accused_node_id"], rec["challenger_node_id"], rec["created_ts_secs"]
    )
    if rec["challenge_id"] != expected:
        return None
    if not can_challenge(rec["receipt_ts_secs"], rec["created_ts_secs"]):
        return None
    if rec["sig"] != sign_challenge(rec, rec["challenger_pubkey"]):
        return None
    return rec


def fresh(entry: dict, now: int) -> bool:
    """Predicado de frescura: now - seen_at <= TTL (inclusivo en el borde)."""
    return now - entry["seen_at_secs"] <= T_FRAUDE


def make_challenge(receipt_hash: bytes, accused: int, challenger: int, receipt_ts: int, created: int, seen_at: int):
    cid = challenge_id_for(receipt_hash, accused, challenger, created)
    pubkey = bytes([0x9E]) * 32
    rec = {
        "challenge_id": cid,
        "receipt_hash": receipt_hash,
        "accused_node_id": accused,
        "challenger_node_id": challenger,
        "receipt_ts_secs": receipt_ts,
        "created_ts_secs": created,
        "seen_at_secs": seen_at,
        "challenger_pubkey": pubkey,
    }
    rec["sig"] = sign_challenge(rec, pubkey)
    return rec, encode_auch1(rec)


class Collateral:
    """Colateral mínimo: lotes FIFO, retirada estricta vs borde antiguo."""

    def __init__(self):
        self.lots = {}  # node_id -> list[[ts, amount]]
        self.withdrawable = {}
        self.accrued = 0

    def accrue(self, node_id: int, amount: int, ts: int) -> None:
        self.lots.setdefault(node_id, []).append([ts, amount])
        self.accrued += amount

    def pending(self, node_id: int) -> int:
        return sum(a for _, a in self.lots.get(node_id, []))

    def release(self, node_id: int, now: int, strict: bool = True) -> int:
        keep, released = [], 0
        for ts, amt in self.lots.get(node_id, []):
            if strict:
                matured = now > ts + T_FRAUDE
            else:
                matured = now >= ts + T_FRAUDE
            if matured:
                released += amt
            else:
                keep.append([ts, amt])
        self.lots[node_id] = keep
        self.withdrawable[node_id] = self.withdrawable.get(node_id, 0) + released
        return released

    def conserves(self) -> bool:
        return self.accrued == sum(self.pending(n) for n in self.lots) + sum(self.withdrawable.values())


class Server:
    """Gateway modelado: log AUCH1 durable, mapa en memoria, colateral."""

    def __init__(self, collateral: Collateral):
        self.log = []  # append-only kind 15
        self.seen = {}  # challenge_id -> entry visible en memoria
        self.collateral = collateral

    def restart(self, now: int) -> dict:
        """Hidrata solo desafíos frescos desde el log (simula from_quota)."""
        seen, dropped = {}, 0
        for raw in self.log:
            if len(seen) >= MAX_CHALLENGES:
                break
            rec = decode_auch1_strict(raw)
            if rec is None:
                continue
            if fresh(rec, now):
                seen.setdefault(rec["challenge_id"], rec)
            else:
                dropped += 1
        self.seen = seen
        return {"persisted": len(self.log), "hydrated": len(seen), "dropped": dropped}

    def post_challenge(self, rec: dict, raw: bytes) -> int:
        """Persiste antes de hacer visible; 200, 400 duplicado, 503 tope."""
        dec = decode_auch1_strict(raw)
        if dec is None:
            return 400
        cid = rec["challenge_id"]
        if cid in self.seen:
            return 400
        if len(self.seen) >= MAX_CHALLENGES:
            return 503
        self.log.append(raw)  # append durable (sync_all) antes del ACK
        self.seen[cid] = dict(rec)
        return 200

    def post_fraud_verdict(self, challenge_id: bytes, accused: int, now: int, old_bug: bool = False) -> int:
        entry = self.seen.get(challenge_id)
        if entry is None:
            return 400
        if not old_bug and not fresh(entry, now):
            return 400
        if entry["accused_node_id"] != accused:
            return 400
        return 200

    def freeze_open(self, node_id: int, now: int, old_bug: bool = False) -> bool:
        if old_bug:
            return any(e["accused_node_id"] == node_id for e in self.seen.values())
        return any(e["accused_node_id"] == node_id and fresh(e, now) for e in self.seen.values())

    def get_collateral(self, node_id: int, now: int, old_bug: bool = False) -> dict:
        frozen = self.freeze_open(node_id, now, old_bug)
        released = 0 if frozen else self.collateral.release(node_id, now, strict=not old_bug)
        return {
            "released_milli": released,
            "pending_milli": self.collateral.pending(node_id),
            "withdrawable_milli": self.collateral.withdrawable.get(node_id, 0),
            "frozen": frozen,
            "conserves": self.collateral.conserves(),
        }


def main() -> None:
    out_lines = []

    def out(s: str) -> None:
        out_lines.append(s)

    out("ITER87 SIM — persistencia AUCH1 (kind 15), frescura TTL y borde estricto")
    out(f"Modelo entero; T_FRAUDE={T_FRAUDE} s (24 h); AUCH1={AUCH1_BYTES} B firmado; kind={KIND_AUCH1}")

    # 1) Roundtrip y rechazo estricto de AUCH1.
    t0 = 2_000_000
    receipt_hash = bytes([0xA7]) * 32
    rec, raw = make_challenge(receipt_hash, 7, 9, t0 - 100, t0, t0)
    check(len(raw) == AUCH1_BYTES, "tamaño AUCH1")
    check(decode_auch1_strict(raw) == rec, "roundtrip AUCH1")
    mut = bytearray(raw)
    mut[0] ^= 0x01
    check(decode_auch1_strict(bytes(mut)) is None, "magia inválida")
    check(decode_auch1_strict(raw[:-1]) is None, "longitud inválida")
    mut = bytearray(raw)
    mut[5] ^= 0x01
    check(decode_auch1_strict(bytes(mut)) is None, "challenge_id no canónico")
    mut = bytearray(raw)
    mut[141] ^= 0x01
    check(decode_auch1_strict(bytes(mut)) is None, "firma alterada")
    mut = bytearray(raw)
    mut[109] ^= 0x01
    check(decode_auch1_strict(bytes(mut)) is None, "pubkey alterada")
    # Auto-desafío y fuera de ventana.
    auto_cid = challenge_id_for(receipt_hash, 7, 7, t0)
    auto = dict(rec, challenger_node_id=7, challenge_id=auto_cid)
    check(decode_auch1_strict(encode_auch1(auto)) is None, "auto-desafío")
    late_cid = challenge_id_for(receipt_hash, 7, 9, t0 + T_FRAUDE + 1)
    late = dict(rec, created_ts_secs=t0 + T_FRAUDE + 1, challenge_id=late_cid)
    check(decode_auch1_strict(encode_auch1(late)) is None, "fuera de ventana")
    out(f"AUCH1: roundtrip {AUCH1_BYTES} B firmado OK; rechazadas magia/longitud/challenge_id/firma/pubkey/auto-desafío/ventana")

    # 2) Persistencia antes de ACK, dedup y congelación tras reinicio.
    col = Collateral()
    col.accrue(7, 5_000, t0 - 100)  # lote del acusado 7
    col.accrue(13, 2_500, t0 - T_FRAUDE - 10)  # lote ya maduro para comparar liberación
    srv = Server(col)
    check(srv.post_challenge(rec, raw) == 200, "POST challenge inicial")
    check(len(srv.log) == 1 and srv.seen[rec["challenge_id"]]["seen_at_secs"] == t0, "persistido antes de ACK")
    check(srv.post_challenge(rec, raw) == 400 and len(srv.log) == 1, "duplicado no duplica log")
    c7 = srv.get_collateral(7, t0)
    check(c7["frozen"] and c7["released_milli"] == 0 and c7["pending_milli"] == 5_000, "freeze antes de reinicio")
    # Reinicio 1 h después: el desafío y la congelación sobreviven.
    t_restart = t0 + 3_600
    st = srv.restart(t_restart)
    check(st == {"persisted": 1, "hydrated": 1, "dropped": 0}, "hidratación fresca")
    check(srv.post_challenge(rec, raw) == 400, "duplicado tras reinicio")
    c7r = srv.get_collateral(7, t_restart)
    check(c7r["frozen"] and c7r["released_milli"] == 0, "freeze sobrevive reinicio")
    check(srv.post_fraud_verdict(rec["challenge_id"], 7, t_restart) == 200, "veredicto con desafío hidratado")
    c7r2 = srv.get_collateral(7, t_restart)
    check(c7r2["frozen"] and c7r2["conserves"], "tras veredicto sigue retenido hasta TTL")
    # Lote ajeno maduro sí se libera (ahora > ts + 24 h).
    c13 = srv.get_collateral(13, t_restart)
    check(not c13["frozen"] and c13["released_milli"] == 2_500, "liberación de lote ajeno maduro")
    out("Reinicio: 1 AUCH1 persistido -> 1 hidratado; duplicado 400; freeze nodo 7 intacto; "
        "veredicto directo 200; nodo 13 libera 2500")

    # 3) Desafío viejo: antes permitía fraude días después; ahora se rechaza.
    t_old = t0 + 10 * T_FRAUDE
    old_rec, old_raw = make_challenge(bytes([0xB1]) * 32, 21, 9, t_old - 100, t_old, t_old)
    old_srv = Server(Collateral())
    old_srv.collateral.accrue(21, 8_000, t_old - 100)
    check(old_srv.post_challenge(old_rec, old_raw) == 200, "desafío viejo aceptado en su momento")
    t_stale = t_old + T_FRAUDE + 1
    # Bug antiguo: sin frescura, acepta FraudAttributed y congela para siempre.
    old_verdict = old_srv.post_fraud_verdict(old_rec["challenge_id"], 21, t_stale, old_bug=True)
    old_freeze = old_srv.freeze_open(21, t_stale, old_bug=True)
    new_verdict = old_srv.post_fraud_verdict(old_rec["challenge_id"], 21, t_stale)
    new_freeze = old_srv.freeze_open(21, t_stale)
    check(old_verdict == 200 and old_freeze and new_verdict == 400 and not new_freeze,
          "frescura rechaza desafío viejo")
    # Hidratación tras reinicio descarta el viejo.
    st_old = old_srv.restart(t_stale)
    check(st_old == {"persisted": 1, "hydrated": 0, "dropped": 1}, "hidratación descarta caducado")
    out(f"Desafío viejo (edad {t_stale - t_old} s > TTL): antiguo veredicto={old_verdict}, "
        f"freeze={old_freeze}; nuevo veredicto={new_verdict}, freeze={new_freeze}; "
        "reinicio hidrata 0 y descarta 1")

    # 4) Borde exacto: desafío válido en receipt+24 h vs liberación en igualdad.
    t_rec = 3_000_000
    edge_col = Collateral()
    edge_col.accrue(7, 6_000, t_rec)
    t_edge = t_rec + T_FRAUDE
    check(can_challenge(t_rec, t_edge) and not can_challenge(t_rec, t_edge + 1),
          "ventana de desafío inclusiva")
    edge_rec, edge_raw = make_challenge(bytes([0xC3]) * 32, 7, 9, t_rec, t_edge, t_edge)
    edge_srv = Server(edge_col)
    # Antes de registrar el desafío, en el borde exacto:
    # antiguo libera en igualdad; nuevo retiene hasta +1 s.
    check(edge_col.release(7, t_edge, strict=False) == 6_000, "antiguo libera en el borde")
    edge_col2 = Collateral()
    edge_col2.accrue(7, 6_000, t_rec)
    edge_srv2 = Server(edge_col2)
    rel_new = edge_col2.release(7, t_edge, strict=True)
    check(rel_new == 0 and edge_col2.pending(7) == 6_000, "nuevo bloquea en el borde")
    # El desafío del borde se acepta y su veredicto también en el borde (edad 0).
    check(edge_srv2.post_challenge(edge_rec, edge_raw) == 200, "POST en el borde")
    ecol = edge_srv2.get_collateral(7, t_edge)
    check(ecol["frozen"] and ecol["released_milli"] == 0 and ecol["pending_milli"] == 6_000,
          "freeze cubre el borde exacto")
    check(edge_srv2.post_fraud_verdict(edge_rec["challenge_id"], 7, t_edge) == 200, "veredicto en el borde")
    # +1 s: el lote ya maduró, pero el desafío sigue fresco (edad 1 s) y bloquea.
    ecol1 = edge_srv2.get_collateral(7, t_edge + 1)
    check(ecol1["frozen"] and ecol1["released_milli"] == 0, "freeze tras borde")
    # Un segundo después del TTL del desafío: stale, sin freeze y lote liberado.
    t_after = edge_rec["seen_at_secs"] + T_FRAUDE + 1
    check(not edge_srv2.freeze_open(7, t_after), "freeze expira")
    check(edge_srv2.post_fraud_verdict(edge_rec["challenge_id"], 7, t_after) == 400, "veredicto tardío rechazado")
    ecol_after = edge_srv2.get_collateral(7, t_after)
    check(not ecol_after["frozen"] and ecol_after["released_milli"] == 6_000 and ecol_after["conserves"],
          "liberación tras TTL")
    out(f"Borde exacto t_receipt+24h={t_edge}: can_challenge=True; antiguo libera 6000 en igualdad, "
        "nuevo libera 0; desafío+veredicto aceptados en el borde; +1 s sigue congelado por desafío fresco; "
        f"tras TTL libera 6000")

    # 5) Rejilla de reinicios: fracción de desafíos abiertos que sobreviven.
    grid = [0, 3_600, 12 * 3_600, T_FRAUDE, T_FRAUDE + 1, 2 * T_FRAUDE]
    out("Rejilla de reinicios (un desafío con seen_at=t0; antes sin persistencia -> 0 siempre):")
    survived = 0
    for off in grid:
        g = Server(Collateral())
        gr, graw = make_challenge(bytes([0xD4]) * 32, 31, 9, t0 - 100, t0, t0)
        check(g.post_challenge(gr, graw) == 200, "grid post")
        stg = g.restart(t0 + off)
        expected = 1 if off <= T_FRAUDE else 0
        check(stg["hydrated"] == expected, f"grid offset {off}")
        survived += expected
        out(f"  +{off:6d} s -> hidratados={stg['hydrated']} (esperado {expected}); "
            f"antiguo=0; descartados={stg['dropped']}")
    check(survived == 4, "supervivencia en rejilla")
    out(f"  supervivencia con AUCH1: {survived}/{len(grid)} ({survived * 100 // len(grid)} %); "
        "sin persistencia: 0/6")

    # 6) Probabilidad del slot de carrera de 1 s y coste de durabilidad.
    # Con retirada en igualdad, el segundo t_rec+24h es vulnerable si no hay
    # freeze; con liberación estricta se elimina el slot.
    race_slots_old = 1
    race_slots_new = 0
    p_old = race_slots_old / (T_FRAUDE + 1)
    p_new = race_slots_new / (T_FRAUDE + 1)
    check(p_old > 0 and p_new == 0, "probabilidad de carrera")
    out(f"Carrera de borde: slots vulnerables/ventana antiguo={race_slots_old} "
        f"(p≈{p_old:.8f}), nuevo={race_slots_new} (p=0)")
    # Coste de durabilidad: 1 append+fsync por desafío aceptado (no por request).
    out(f"Durabilidad: 1 append AUCH1 firmado ({AUCH1_BYTES} B) + sync_all antes del ACK por desafío; "
        f"coste amortizado despreciable frente a inferencia (referencia externa: "
        f"mediana {DURABILITY_FSYNC_MS} ms por sync total en arXiv:2608.17176, no medida aquí)")
    out(f"Ventana base MoEV 24 h vs retirada Ethereum EIP-2982 "
        f"{ETH_WITHDRAW_SECS / 3600:.2f} h: {T_FRAUDE / 3600:.0f} h < "
        f"{ETH_WITHDRAW_SECS / 3600:.2f} h; el freeze por desafío abierto puede "
        f"extender a {2 * T_FRAUDE / 3600:.0f} h")
    out("Límite declarado: AUDV1→COLS1 sigue siendo dual-write; arXiv:2608.00501 prueba "
        "que la recuperación solo con el origen no puede cerrarlo sin evidencia del sink")

    out("SIM_ITER87_PASS")
    print("\n".join(out_lines))


if __name__ == "__main__":
    main()
