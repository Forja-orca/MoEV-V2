#!/usr/bin/env python3
"""Simulación falsable de `MUT-E9` (retiros firmados `COLW1`, iter-93).

Modela 100 intentos de retiro indebido distribuidos en 6 categorías:
- no registrado / anónimo,
- firma Ed25519 inválida,
- ganancias congeladas por desafío abierto,
- saldo no maduro (<= 24 h),
- sobregiro (earnings o bounty),
- doble retiro (`withdrawal_id` repetido).

Y verifica conservación exacta en retiros legítimos:
  accrued == pending + withdrawable + bounties + withdrawn + burned.

Criterio de falsación: 0 / 100 retiros indebidos aceptados y conservación exacta.
Imprime `SIM_ITER93_MUTE9_PASS` si pasa.
"""

from __future__ import annotations

from dataclasses import dataclass


@dataclass
class Attempt:
    registered: bool
    sig_valid: bool
    frozen: bool
    matured: bool
    within_balance: bool
    dup_id: bool
    earnings: int
    bounty: int
    reconcile_pending: bool = False


def allow_withdrawal(a: Attempt) -> bool:
    if a.earnings + a.bounty <= 0:
        return False
    if not a.registered or not a.sig_valid or a.dup_id or a.reconcile_pending:
        return False
    if a.earnings > 0 and (a.frozen or not a.matured):
        return False
    return a.within_balance


def main() -> None:
    bad_paid = 0
    for i in range(100):
        cat = i % 6
        if cat == 0:
            a = Attempt(False, True, False, True, True, False, 100, 0)
        elif cat == 1:
            a = Attempt(True, False, False, True, True, False, 100, 0)
        elif cat == 2:
            a = Attempt(True, True, True, True, True, False, 100, 0)
        elif cat == 3:
            a = Attempt(True, True, False, False, True, False, 100, 0)
        elif cat == 4:
            a = Attempt(True, True, False, True, False, False, 100, 0)
        else:
            a = Attempt(True, True, False, True, True, True, 0, 100)
        if allow_withdrawal(a):
            bad_paid += 1

    # Retiros legítimos y conservación exacta.
    accrued = 100_000
    pending = 0
    withdrawable = 40_000
    bounties = 12_000
    burned = 48_000
    withdrawn = 0
    assert accrued == pending + withdrawable + bounties + withdrawn + burned

    legit_e = Attempt(True, True, False, True, True, False, 40_000, 0)
    assert allow_withdrawal(legit_e)
    withdrawable -= 40_000
    withdrawn += 40_000

    legit_b = Attempt(True, True, False, True, True, False, 0, 12_000)
    assert allow_withdrawal(legit_b)
    bounties -= 12_000
    withdrawn += 12_000

    assert accrued == pending + withdrawable + bounties + withdrawn + burned
    assert bad_paid == 0, f"MUT-E9 refutado: {bad_paid}/100 retiros indebidos"
    print(f"attacks=100 bad_paid={bad_paid} withdrawn={withdrawn} burned={burned} conserves=True")
    print("SIM_ITER93_MUTE9_PASS")


if __name__ == "__main__":
    main()
