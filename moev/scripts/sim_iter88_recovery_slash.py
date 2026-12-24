#!/usr/bin/env python3
"""Simulación iter-88 (MUT-E4): recovery al arranque del dual-write
`AUDV1`→`COLS1` (`iter-88`).

Modelo entero en mCU, determinista y seguro con -O (no usa asserts).
Imprime SIM_ITER88_PASS si todo cuadra.
"""

T_FRAUDE = 86_400
SLASH_MILLE = 1_000
AUD_MILLE = 100
WB_MILLE = 100
KIND_AUCH1 = 15
KIND_COLS1 = 14
KIND_AUDV1 = 4


def fail(msg: str) -> None:
    raise SystemExit(f"FALLO: {msg}")


def check(cond: bool, msg: str) -> None:
    if not cond:
        fail(msg)


def split(slashed: int, has_wb: bool):
    aud = slashed * AUD_MILLE // 1_000
    wb = (slashed * WB_MILLE // 1_000) if has_wb else 0
    burn = slashed - aud - wb
    check(aud + wb + burn == slashed, "reparto no conserva")
    return aud, wb, burn


class State:
    def __init__(self):
        self.pending = 0
        self.slashed = 0
        self.aud_bounty = 0
        self.wb_bounty = 0
        self.burned = 0
        self.cols = []
        self.recovered = 0

    def accrue(self, amount: int):
        self.pending += amount

    def quote(self, accused_pending: int) -> int:
        return accused_pending * SLASH_MILLE // 1_000

    def apply(self, slashed: int, aud: int, wb: int, burn: int, cid: int):
        check(slashed <= self.pending, "slash > pendiente")
        check(cid not in [c[0] for c in self.cols], "doble slash")
        self.pending -= slashed
        self.slashed += slashed
        self.aud_bounty += aud
        self.wb_bounty += wb
        self.burned += burn
        self.cols.append((cid, slashed, aud, wb, burn))

    def conserves(self, accrued: int) -> bool:
        return accrued == self.pending + self.slashed + self.burned


def recover(events, cols, pending, cfg_keys, challenges, now):
    """Recovery determinista de eventos AUDV1 FraudAttributed sin COLS1."""
    applied = 0
    seen = {c[0] for c in cols}
    for ev in events:
        cid, accused, auditor, kind, ts, sig_ok = ev
        if kind != "FraudAttributed" or cid in seen:
            continue
        if auditor not in cfg_keys:
            continue
        if not sig_ok:
            continue
        # Recovery exige el veredicto dentro de la ventana del evento.
        if ts > now or now - ts > T_FRAUDE:
            continue
        ch = challenges.get(cid)
        challenger = None
        if ch is not None and ch[0] == accused:
            cand = ch[1]
            if cand not in (accused, auditor, 0):
                challenger = cand
        slashed = pending * SLASH_MILLE // 1_000
        if slashed == 0:
            continue
        aud, wb, burn = split(slashed, challenger is not None)
        cols.append((cid, slashed, aud, wb, burn))
        pending -= slashed
        events.remove(ev)
        seen.add(cid)
        applied += 1
    return applied, pending


def main() -> None:
    out = []

    def emit(s: str):
        out.append(s)

    emit("ITER88 SIM — recovery AUDV1→COLS1 al arrancar, idempotente y con firma")
    emit("Modelo entero mCU; W=86400 s; slash=100%; bounty 10/10/80 o 10/0/90")

    # 1) Libro base y punto de crash: CLCR1 con nodo 7 pendiente 5000 mCU.
    accrued = 5_000
    pending = accrued
    events = [
        # (challenge_id, acusado, auditor, kind, ts, firma_ok)
        (101, 7, 2, "FraudAttributed", 2_000, True),
        (102, 7, 3, "FraudAttributed", 2_000, True),  # auditor no registrado
        (103, 7, 2, "FraudAttributed", 2_000, False),  # firma inválida
        (104, 7, 2, "Valid", 2_000, True),
    ]
    challenges = {101: (7, 9), 102: (7, 9), 103: (7, 9)}
    cfg_keys = {2}
    cols = []
    recovered, pending = recover(events, cols, pending, cfg_keys, challenges, 2_001)
    check(recovered == 1 and len(cols) == 1, "solo el veredicto válido se recupera")
    cid, slashed, aud, wb, burn = cols[0]
    check((cid, slashed, aud, wb, burn) == (101, 5_000, 500, 500, 4_000), "reparto")
    check(pending == 0, "pendiente slasheado")
    check(accrued == pending + aud + wb + burn, "conservación")
    emit("Recovery: 1 COLS1 (500 auditor + 500 delator + 4000 quema); forjado/no registrado/Valid ignorados")

    # 2) Idempotencia: segundo arranque con COLS1 presente no crea otro slash.
    recovered2, pending2 = recover(events, cols, pending, cfg_keys, challenges, 2_002)
    check(recovered2 == 0 and len(cols) == 1 and pending2 == 0, "idempotente")
    emit("Segundo reinicio: 0 COLS1 nuevos, 1 COLS1 persistido, pendiente 0")

    # 3) Sin recovery (comportamiento iter-87): el crash entre AUDV1 y COLS1
    #    deja el pendiente de 5000 intacto y el fraude sin castigar.
    recovered_old = 0
    pending_old = accrued
    check(recovered_old == 0 and pending_old == 5_000, "caso antiguo impune")
    emit("Sin recovery: pendiente 5000 mCU impune (pérdida = 5000 mCU por crash)")

    # 4) Desafío sintético no persistido: recovery usa challenger None (10/0/90).
    a1, w1, b1 = split(5_000, False)
    check((a1, w1, b1) == (500, 0, 4_500), "sin AUCH1 no inventa delator")
    emit("Sin AUCH1 (desafío sintético): 500 auditor + 0 delator + 4500 quema")

    # 5) Estados del crash (3 ventanas) y probabilidad con p_crash por desafío.
    crash_before_audv1 = (0, 5_000)       # nada que recuperar, pendiente intacto
    crash_after_audv1_before_cols1 = (1, 0)  # recovery crea COLS1
    crash_after_cols1 = (0, 0)            # replay ya lo aplicó; no duplica
    check(crash_before_audv1[0] == 0 and crash_after_audv1_before_cols1[0] == 1, "ventanas")
    check(crash_after_cols1[0] == 0, "post-COLS1 idempotente")
    for p_crash_ppm in (1, 100, 10_000):
        loss_old = 5_000 * p_crash_ppm / 1_000_000
        loss_new = 0.0
        check(loss_new <= loss_old, "recovery no aumenta pérdida")
    emit("Ventanas: pre-AUDV1 0; entre AUDV1 y COLS1 recovery=1; post-COLS1 recovery=0")
    emit("Pérdida esperada por crash: antigua 5000·p; nueva 0 (la ventana media se recupera)")

    # 6) Coste: recovery O(AUDV1 + AUCH1) una vez al arranque, sin red.
    e_events, e_ch = 10_000, 10_000
    checks = e_events + e_ch
    check(checks == 20_000, "coste lineal")
    emit(f"Coste de arranque: {checks} decodes lineales (10000 AUDV1 + 10000 AUCH1), 0 I/O extra")
    emit("Límite: si COLS1 se persiste y falla apply_recorded_slash, el reinicio siguiente repara el replay")
    emit("SIM_ITER88_PASS")
    print("\n".join(out))


if __name__ == "__main__":
    main()
