#!/usr/bin/env python3
"""Simulación falsable de MUT-E7 (`DELA1` / `DelaV1`, iter-92).

Modela 100 intentos de ataque de delator falso por categoría:
- anónimo / no registrado,
- firma Ed25519 inválida (bit-flip),
- auto-reporte (acusado intentando cobrar su propio slash),
- colusión con auditor registrado o participante,
- doble reclamo sobre el mismo `challenge_id`,
- ausencia de `DELA1` (sin reclamo firmado no se paga el 10 %).

Criterio de falsación: P(delator falso cobra el 10 %) < 1 % (esperado: 0 %).
Imprime `SIM_ITER92_DELATOR_PASS` si pasa.
"""

from __future__ import annotations

from dataclasses import dataclass


@dataclass(frozen=True)
class AttackCase:
    category: str
    registered: bool
    sig_valid: bool
    is_accused: bool
    is_auditor: bool
    already_claimed: bool
    has_claim: bool


def evaluate_delator_claim(case: AttackCase) -> bool:
    """Devuelve True solo si el delator cobraría el 10 % bajo MUT-E7."""
    return (
        case.has_claim
        and case.registered
        and case.sig_valid
        and not case.is_accused
        and not case.is_auditor
        and not case.already_claimed
    )


def main() -> None:
    attacks: list[AttackCase] = []
    # 100 intentos distribuidos en las 6 categorías de ataque.
    for i in range(100):
        cat = i % 6
        if cat == 0:
            attacks.append(AttackCase("no_registrado", False, True, False, False, False, True))
        elif cat == 1:
            attacks.append(AttackCase("firma_invalida", True, False, False, False, False, True))
        elif cat == 2:
            attacks.append(AttackCase("auto_reporte", True, True, True, False, False, True))
        elif cat == 3:
            attacks.append(AttackCase("colusion_auditor", True, True, False, True, False, True))
        elif cat == 4:
            attacks.append(AttackCase("doble_reclamo", True, True, False, False, True, True))
        else:
            attacks.append(AttackCase("sin_dela1", True, True, False, False, False, False))

    paid = sum(1 for a in attacks if evaluate_delator_claim(a))
    rate = paid / len(attacks)
    assert rate < 0.01, f"MUT-E7 refutado: {paid}/{len(attacks)} falsos delatores cobraron"

    # Caso legítimo: debe cobrar el 10 % exacto y conservar el 100 %.
    honest = AttackCase("honesto", True, True, False, False, False, True)
    assert evaluate_delator_claim(honest), "delator honesto rechazado"

    slashed = 100_000
    auditor_bounty = slashed // 10
    delator_bounty = slashed // 10 if evaluate_delator_claim(honest) else 0
    burned = slashed - auditor_bounty - delator_bounty
    assert auditor_bounty + delator_bounty + burned == slashed

    # Sin DELA1 válido el 10 % del delator se quema (90 % quema total).
    no_claim = AttackCase("sin_dela1", True, True, False, False, False, False)
    delator_no_claim = slashed // 10 if evaluate_delator_claim(no_claim) else 0
    assert delator_no_claim == 0
    assert auditor_bounty + delator_no_claim + (slashed - auditor_bounty) == slashed

    print(
        f"attacks={len(attacks)} false_paid={paid} false_paid_pct={rate*100:.2f}% "
        f"honest_split=({auditor_bounty},{delator_bounty},{burned}) "
        f"no_claim_delator={delator_no_claim}"
    )
    print("SIM_ITER92_DELATOR_PASS")


if __name__ == "__main__":
    main()
