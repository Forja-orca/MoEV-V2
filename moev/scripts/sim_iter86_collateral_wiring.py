#!/usr/bin/env python3
"""Simulación iter-86 (MUT-E2): colateral de ganancias cableado al gateway
(`COLS1`, kind 14), reparto 10/10/80, replay idempotente, binding auditor
registrado ↔ pubkey, congelación de retirada por desafío abierto y presupuesto
de hashes bajo Miri.

Modelo entero en mCU (sin floats monetarios), determinista y seguro con `-O`
(no usa asserts). Imprime SIM_ITER86_PASS si todo cuadra.
"""

import math

W_DAY = 86_400
T_FRAUDE = W_DAY  # S-18: ventana de desafío y de resolución (24 h)
ETH_EXIT_SECS = 256 * 384  # 256 epochs × 12 s × 32 slots = 98_304 s ≈ 27,31 h
FRAUD_SLASH_MILLE = 1_000
WHIS_AUD = 100
WHIS_WB = 100
LEGACY_AUD = 200


def fail(msg: str) -> None:
    raise SystemExit(f"FALLO: {msg}")


def check(cond: bool, msg: str) -> None:
    if not cond:
        fail(msg)


def split_slash(slashed: int, has_whistleblower: bool, policy: str = "whistleblower"):
    """Reparto exacto; el polvo de redondeo va a quema (conserva 100 %)."""
    if policy == "whistleblower":
        aud_m, wb_m = WHIS_AUD, WHIS_WB
    elif policy == "legacy":
        aud_m, wb_m = LEGACY_AUD, 0
    else:
        fail(f"política desconocida {policy}")
    aud = slashed * aud_m // 1_000
    wb = (slashed * wb_m // 1_000) if has_whistleblower else 0
    burn = slashed - aud - wb
    check(aud + wb + burn == slashed, "reparto no conserva")
    return aud, wb, burn


class Ledger:
    """Réplica entera de EarningsCollateralLedger (mCU, lotes FIFO por ts)."""

    def __init__(self):
        self.lots = {}  # node_id -> list[[ts, amount]]
        self.withdrawable = {}
        self.bounties = {}
        self.accrued = 0
        self.slashed = 0
        self.burned = 0
        self.burns_by_reason = {"quema": 0}

    def accrue(self, node_id: int, amount: int, ts: int):
        if amount == 0:
            return
        self.lots.setdefault(node_id, []).append([ts, amount])
        self.accrued += amount

    def pending(self, node_id: int) -> int:
        return sum(a for _, a in self.lots.get(node_id, []))

    def pending_total(self) -> int:
        return sum(self.pending(n) for n in self.lots)

    def withdrawable_total(self) -> int:
        return sum(self.withdrawable.values())

    def bounties_total(self) -> int:
        return sum(self.bounties.values())

    def release_matured(self, node_id: int, now: int) -> int:
        lots = self.lots.get(node_id, [])
        keep = []
        released = 0
        for ts, amt in lots:
            if ts + T_FRAUDE <= now:
                released += amt
            else:
                keep.append([ts, amt])
        if node_id in self.lots:
            self.lots[node_id] = keep
        self.withdrawable[node_id] = self.withdrawable.get(node_id, 0) + released
        return released

    def quote_slash(self, node_id: int, fraction_mille: int, has_wb: bool,
                    policy: str = "whistleblower"):
        pending = self.pending(node_id)
        if pending == 0:
            return None
        slashed = pending * fraction_mille // 1_000
        if slashed == 0:
            return None
        aud, wb, burn = split_slash(slashed, has_wb, policy)
        return slashed, aud, wb, burn

    def apply_slash(self, node_id: int, slashed: int, auditor: int,
                    challenger, aud: int, wb: int, burn: int):
        if self.pending(node_id) < slashed:
            fail("slash sin pendiente suficiente")
        to_remove = slashed
        for lot in self.lots.get(node_id, []):
            take = min(lot[1], to_remove)
            lot[1] -= take
            to_remove -= take
            if to_remove == 0:
                break
        self.lots[node_id] = [x for x in self.lots.get(node_id, []) if x[1] > 0]
        self.slashed += slashed
        self.burned += burn
        self.burns_by_reason["quema"] = self.burns_by_reason.get("quema", 0) + burn
        self.bounties[auditor] = self.bounties.get(auditor, 0) + aud
        if challenger is not None:
            self.bounties[challenger] = self.bounties.get(challenger, 0) + wb

    def conserves(self) -> bool:
        return self.accrued == (
            self.pending_total() + self.withdrawable_total()
            + self.bounties_total() + self.burned
        )


def replay(clcr1, cols1):
    """Reconstruye el libro desde SessionLog: primero CLCR1, luego COLS1."""
    led = Ledger()
    for nid, amount, ts in clcr1:
        led.accrue(nid, amount, ts)
    seen = set()
    applied = 0
    for rec in cols1:
        cid, accused, auditor, challenger, slashed, aud, wb, burn = rec
        if cid in seen:
            continue
        seen.add(cid)
        led.apply_slash(accused, slashed, auditor, challenger, aud, wb, burn)
        applied += 1
    return led, applied


def norm_cdf(x: float) -> float:
    return 0.5 * (1.0 + math.erf(x / math.sqrt(2.0)))


def p_within_band(trials: int, p: float, rel: float) -> float:
    mean = trials * p
    sd = math.sqrt(trials * p * (1.0 - p))
    margin = mean * rel
    return norm_cdf(margin / sd) - norm_cdf(-margin / sd)


def main() -> None:
    out_lines = []

    def out(s: str):
        out_lines.append(s)

    out("ITER86 SIM — colateral COLS1 cableado, bounty 10/10/80, binding y replay")
    out("Modelo entero mCU; W=24 h (S-18); retirada Ethereum 256 epochs = "
        f"{ETH_EXIT_SECS} s = {ETH_EXIT_SECS / 3600:.2f} h")

    # 1) Acumulación CLCR1, maduración y slash FIFO con reparto exacto.
    t0 = 2_000_000
    clcr1 = [
        (7, 1_200, t0),          # trabajador pobre: lote 1 (pendiente)
        (7, 2_300, t0 + 3_600),  # lote 2
        (7, 1_500, t0 + 7_200),  # lote 3
        (12, 4_000, t0 - T_FRAUDE - 10),  # lote maduro de otro nodo
    ]
    led = Ledger()
    for nid, amt, ts in clcr1:
        led.accrue(nid, amt, ts)
    check(led.conserves(), "conservación tras acumular")
    check(led.pending(7) == 5_000, "pendiente nodo 7")
    check(led.release_matured(12, t0) == 4_000, "liberación de lote maduro")
    check(led.withdrawable.get(12) == 4_000, "retirable nodo 12")
    check(led.conserves(), "conservación tras liberar")
    out(f"Acumulación: nodo 7 pendiente=5000 mCU (3 lotes), nodo 12 retirable=4000 mCU")

    # 2) Slash 100 % del pendiente con delator real (10/10/80) y sin delator (10/0/90).
    q = led.quote_slash(7, FRAUD_SLASH_MILLE, True)
    check(q is not None, "quote con pendiente")
    slashed, aud, wb, burn = q
    check((slashed, aud, wb, burn) == (5_000, 500, 500, 4_000), "reparto 10/10/80")
    led.apply_slash(7, slashed, 2, 9, aud, wb, burn)
    check(led.pending(7) == 0, "pendiente tras slash 100 %")
    check(led.withdrawable.get(12) == 4_000, "slash no toca retirable ajeno")
    check(led.bounties.get(2) == 500 and led.bounties.get(9) == 500, "bounties 10/10")
    check(led.burned == 4_000, "quema 80 %")
    check(led.conserves(), "conservación tras slash")
    out("Slash 100 %: 5000 = auditor 500 + delator 500 + quema 4000; conservación OK")

    # Polvo de redondeo: 1 mCU con 10/10/80 → 0/0/1 (sin perder ni inflar).
    aud0, wb0, burn0 = split_slash(1, True)
    check((aud0, wb0, burn0) == (0, 0, 1), "polvo de redondeo a quema")
    # Sin delator real (p. ej. challenge muestreado SAMPLING_CHALLENGER_ID=None):
    aud1, wb1, burn1 = split_slash(5_000, False)
    check((aud1, wb1, burn1) == (500, 0, 4_500), "reparto sin delator 10/0/90")
    out("Redondeo: 1 mCU -> 0/0/1; sin delator: 5000 -> 500/0/4500 (10/0/90)")

    # 3) Replay idempotente y reinicio: CLCR1+COLS1 reproducen el estado exacto.
    cid = bytes([0xA1]) * 32
    cols1 = [(cid, 7, 2, 9, slashed, aud, wb, burn)]
    led2, applied = replay(clcr1, cols1)
    check(applied == 1, "replay aplica un COLS1")
    check(led2.pending(7) == 0 and led2.bounties == led.bounties, "replay fiel")
    check(led2.slashed == led.slashed and led2.burned == led.burned, "replay contable")
    check(led2.conserves(), "conservación tras replay")
    led3, applied3 = replay(clcr1, cols1 + cols1)
    check(applied3 == 1, "segundo COLS1 con mismo challenge_id no se aplica")
    check(led3.slashed == led2.slashed, "anti doble slash")
    # Registro COLS1 corrupto no debe cuadrar (modelo de validate).
    corrupt = (slashed, aud + 1, wb, burn - 1)
    ok_corrupt = (
        corrupt[0] == sum(corrupt[1:])
        and corrupt[1] == corrupt[0] * WHIS_AUD // 1_000
        and corrupt[2] == corrupt[0] * WHIS_WB // 1_000
    )
    check(not ok_corrupt, "COLS1 alterado se rechaza")
    out("Replay: 1 COLS1 aplicado, duplicado ignorado; estado reiniciado idéntico")

    # 4) Matriz de autenticación: binding node_id↔pubkey y desafío conocido.
    registered = {2: "pk2", 3: "pk3"}

    def gate(verdict_kind: str, claimed_auditor: int, pk: str, challenge_known: bool):
        if registered:
            expected = registered.get(claimed_auditor)
            if expected is None:
                return "rechazo: auditor_node_id no registrado"
            if expected != pk:
                return "rechazo: pubkey no ligada a auditor_node_id"
            if verdict_kind == "FraudAttributed" and not challenge_known:
                return "rechazo: desafío desconocido"
            if verdict_kind == "FraudAttributed":
                return "acepta y slashea una vez"
            return "acepta sin slash"
        return "legado abierto: acepta sin slash"

    cases = [
        ("poison", gate("Valid", 3, "pk_rogue", True), "rechazo"),
        ("unregistered", gate("Valid", 99, "pk_rogue", True), "rechazo"),
        ("unknown_challenge", gate("FraudAttributed", 2, "pk2", False), "rechazo"),
        ("legit_valid", gate("Valid", 3, "pk3", True), "acepta sin slash"),
        ("legit_fraud", gate("FraudAttributed", 2, "pk2", True), "acepta y slashea"),
    ]
    for name, got, prefix in cases:
        check(got.startswith(prefix), f"matriz {name}: {got}")
        out(f"  auth {name:17s} -> {got}")
    # Envenenamiento bloqueado antes de seen_verdicts: el auditor 3 real entra.
    seen_verdicts = set()
    poison_key = (cid, 3)
    if gate("Valid", 3, "pk_rogue", True).startswith("acepta"):
        seen_verdicts.add(poison_key)
    check(poison_key not in seen_verdicts, "poison no bloquea dedup")
    check(gate("Valid", 3, "pk3", True).startswith("acepta"), "auditor real entra")
    seen_verdicts.add(poison_key)
    out("  dedup: poison rechazado antes de insertar; auditor 3 real aceptado")

    # 5) Carrera de retirada: sin congelación vs con congelación por desafío.
    t_rcpt = 0
    t_challenge = 23 * 3600 + 54 * 60  # 23,9 h
    t_withdraw = 24 * 3600 + 3 * 60    # 24,05 h
    t_verdict = 24 * 3600 + 12 * 60    # 24,2 h
    check(t_challenge <= T_FRAUDE and t_verdict >= t_withdraw, "línea de carrera")
    # Sin freeze: el trabajador retira a las 24,05 h; el veredicto llega tarde.
    race = Ledger()
    race.accrue(7, 5_000, t_rcpt)
    rel = race.release_matured(7, t_withdraw)
    q_race = race.quote_slash(7, FRAUD_SLASH_MILLE, True)
    check(rel == 5_000 and q_race is None, "sin freeze el fraude queda impune")
    # Con freeze: hay desafío abierto (seen_at=23,9 h) y release_matured no se llama.
    t_freeze_end = t_challenge + T_FRAUDE
    # Reintentar con libro intacto: el veredicto a las 24,2 h slashea 100 %.
    freeze_led = Ledger()
    freeze_led.accrue(7, 5_000, t_rcpt)
    frozen_w = t_withdraw - t_challenge <= T_FRAUDE
    rel_f = 0 if frozen_w else freeze_led.release_matured(7, t_withdraw)
    q_f = freeze_led.quote_slash(7, FRAUD_SLASH_MILLE, True)
    check(frozen_w and rel_f == 0 and q_f is not None and q_f[0] == 5_000,
          "freeze protege el colateral")
    out("Carrera de retirada (recibo t=0, desafío 23,90 h, veredicto 24,20 h):")
    out(f"  sin freeze: retira 5000 a 24,05 h; quote a 24,20 h = {q_race} (impune)")
    out(f"  con freeze: retirada bloqueada hasta {t_freeze_end / 3600:.2f} h; "
        f"slash 5000 a 24,20 h; conservación={freeze_led.pending(7) == 5_000}")
    out(f"  ventana base 24 h vs retirada Ethereum {ETH_EXIT_SECS / 3600:.2f} h; "
        "el freeze cubre la inclusión del veredicto tras el desafío")

    # 6) Coste de liquidez: honesto sin desafío retira a las 24 h; sólo un
    # desafío abierto (máximo 24 h desde su registro) extiende el bloqueo.
    honest_release = t_rcpt + T_FRAUDE
    worst_lock = T_FRAUDE + T_FRAUDE
    check(honest_release == 86_400 and worst_lock == 172_800, "ventanas de bloqueo")
    out(f"Liquidez: honesto libera a {honest_release / 3600:.0f} h; "
        f"peor caso con desafío abierto {worst_lock / 3600:.0f} h (coste 0 sin disputa)")
    check(ETH_EXIT_SECS > T_FRAUDE, "retirada Ethereum > ventana base MoEV")
    out(f"  margen ventana base vs Ethereum: {(ETH_EXIT_SECS - T_FRAUDE) / 3600:.2f} h menos")
    out(f"  peor caso con freeze vs Ethereum: {(worst_lock - ETH_EXIT_SECS) / 3600:.2f} h más "
        "(sólo si hay desafío abierto)")

    # 7) Presupuesto de hashes del test ppm bajo Miri: 10.000 → 200 (50×).
    n_full, n_miri, p, rel = 10_000, 200, 0.5, 0.15
    reduction = n_full // n_miri
    check(reduction == 50, "reducción de hashes")
    p_full = p_within_band(n_full, p, rel)
    p_miri = p_within_band(n_miri, p, rel)
    check(p_full > 0.999999 and p_miri > 0.95, "banda estadística ±15 %")
    out("PRF ppm bajo Miri (p=0,5, banda ±15 %):")
    out(f"  normal: {n_full} hashes BLAKE3, esperado {int(n_full * p)}, "
        f"P(banda)={p_full:.6f}")
    out(f"  Miri:   {n_miri} hashes BLAKE3, esperado {int(n_miri * p)}, "
        f"P(banda)={p_miri:.4f} (determinista por PRF; sin azar en el test)")
    out(f"  reducción de trabajo PRF: {reduction}× ({n_full} → {n_miri} llamadas)")

    out("SIM_ITER86_PASS")
    print("\n".join(out_lines))


if __name__ == "__main__":
    main()
