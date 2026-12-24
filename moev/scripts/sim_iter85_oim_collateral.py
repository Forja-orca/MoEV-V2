#!/usr/bin/env python3
"""Simulación iter-85 (MUT-E1): OIM «earnings as collateral», bounty al
delator, colateral de ganancias y muestreo estratificado coste/riesgo.

Modelo: arXiv:2611.01865 §5 (Proposiciones 1-2, Corolarios 1-2); estratificación
cost-weighted de FlashProve-Next arXiv:2611.33741. Sin dependencias, determinista
y seguro con `-O` (no usa asserts). Imprime SIM_ITER85_PASS si todo cuadra.
"""

import hashlib
import math

W_DAY = 86_400
GAMMA = 1.0
D = 0.9
KAPPA = 2.0
R_MCU = 1_000  # 1 CU por trabajo
T_FRAUDE = W_DAY  # MoEV S-18: ventana de 24 h
BOND_MCU = 112  # ceil((gamma/d - 1) * r) para r=1000, d=0.9, gamma=1


def ceil_div(a: int, b: int) -> int:
    return (a + b - 1) // b


def p_ppm_oim(reward_mcu: int, bond_mcu: int, pending_mcu: int) -> int:
    """p_ppm = ceil(1.000*kappa*gamma*r / (d*(B+E))) en partes por millón."""
    c = bond_mcu + pending_mcu
    if c == 0:
        return 1_000_000
    num = 2_000 * 1_000 * reward_mcu * 1_000
    den = 900 * c
    return min(1_000_000, ceil_div(num, den))


def p_mille_oim(reward_mcu: int, bond_mcu: int, pending_mcu: int) -> int:
    ppm = p_ppm_oim(reward_mcu, bond_mcu, pending_mcu)
    return min(1_000, ceil_div(ppm, 1_000))


def cold_start_p_ppm(j: int, reward_mcu: int = R_MCU, bond_mcu: int = BOND_MCU) -> int:
    """j-ésimo trabajo (1-based): E_j = j*r; p_j = min(1, κγ/(d(j+B/r)))."""
    j = max(1, j)
    return p_ppm_oim(reward_mcu, bond_mcu, reward_mcu * j)


def cold_start_p_mille(j: int, reward_mcu: int = R_MCU, bond_mcu: int = BOND_MCU) -> int:
    return min(1_000, ceil_div(cold_start_p_ppm(j, reward_mcu, bond_mcu), 1_000))


def expected_replays(lam: int, window_days: float, bond_mcu: int = BOND_MCU) -> float:
    jobs = int(round(lam * window_days))
    return sum(cold_start_p_ppm(j, R_MCU, bond_mcu) / 1_000_000.0 for j in range(1, jobs + 1))


def approx_replays(lam: int, window_days: float) -> float:
    kw = KAPPA * GAMMA
    return (kw / D) * (1.0 + math.log((D * lam * window_days) / kw))


def audit_draw(receipt_id: str, beacon: bytes) -> int:
    h = hashlib.sha256(b"OIM-audit-v1" + receipt_id.encode() + beacon).digest()
    return int.from_bytes(h[:8], "little") % 1_000_000


def alloc_stratified(budget: int, strata):
    """Replica entera de allocate_stratified_samples de moev-core::audit."""
    alloc = [0] * len(strata)
    if budget <= 0 or not strata:
        return alloc
    active = [i for i, s in enumerate(strata) if s["count"] > 0]
    if not active:
        return alloc

    def w(i):
        s = strata[i]
        risk = max(1, min(1_000, s["risk_mille"]))
        return s["count"] * s["cost_milli"] * risk

    remaining = budget
    if remaining < len(active):
        for i in sorted(active, key=lambda i: (-w(i), i))[:remaining]:
            alloc[i] = 1
        return alloc
    for i in active:
        alloc[i] = 1
        remaining -= 1
    while remaining > 0:
        elig = [i for i in active if alloc[i] < strata[i]["count"]]
        if not elig:
            break
        tw = sum(w(i) for i in elig)
        assigned = 0
        rems = []
        for i in elig:
            num = remaining * w(i)
            cap = strata[i]["count"] - alloc[i]
            share = min(num // tw, cap)
            alloc[i] += share
            assigned += share
            rems.append((num % tw, i))
        remaining -= assigned
        if remaining > 0:
            rems.sort(key=lambda t: (-t[0], -w(t[1]), t[1]))
            progressed = False
            for _, i in rems:
                if remaining == 0:
                    break
                if alloc[i] < strata[i]["count"]:
                    alloc[i] += 1
                    remaining -= 1
                    progressed = True
            if not progressed:
                break
    return alloc


def main() -> None:
    lines = []

    def out(s):
        lines.append(s)

    out("ITER85 SIM — OIM earnings-as-collateral, bounty al delator y muestreo estratificado")
    out("Modelo: OIM arXiv:2611.01865 §5 (gamma=1, d=0.9, kappa=2); W=1 d (MoEV) vs W=7 d (ejemplo OIM)")

    # 1) Carga de auditoría en régimen (Corolario 1) y banda de participación (Prop. 2).
    for wd in (1.0, 7.0):
        audits_day = (KAPPA * GAMMA) / (D * wd)
        out(f"W={wd:.0f}d: auditorías por trabajador y día = {audits_day:.4f}")
        for lam in (200, 2_000, 20_000):
            p_low = audits_day / lam
            out(f"  lambda={lam:5d}/d: p_min={p_low:.7f} ({p_low*1_000:.4f}‰)")
        eps = 0.01
        f_min = 0.0005
        f_max = 0.01
        out(f"  f/d <= eps/gamma: f=0.05% -> {f_min/D <= eps/GAMMA}; f=1% -> {f_max/D <= eps/GAMMA}")
        e = 1_000 * R_MCU
        p_hi = eps * R_MCU / (f_min * e)
        p_lo = GAMMA * R_MCU / (D * e)
        out(f"  banda factible a E=1000 CU, f=0.05%: p in [{p_lo:.7f}, {p_hi:.7f}] (factor {p_hi/p_lo:.1f}x)")
        if not (p_lo < p_hi and f_min / D <= eps / GAMMA and not (f_max / D <= eps / GAMMA)):
            raise SystemExit("FALLO: participación OIM")

    # 2) Arranque en frío (Corolario 2): fórmula exacta vs suma entera de p_j.
    out(f"Arranque en frío (B={BOND_MCU} mCU, r=1 CU, primera tarea auditada):")
    for wd in (1.0, 7.0):
        for lam in (200, 2_000, 20_000):
            exact = expected_replays(lam, wd)
            approx = approx_replays(lam, wd)
            out(f"  W={wd:.0f}d lambda={lam:5d}: suma p_j={exact:.2f}, aprox paper={approx:.2f}")
            if not (0.90 * approx <= exact <= 1.10 * approx):
                raise SystemExit("FALLO: arranque en frío")
    out(f"  fianza mínima B/r = max(0, gamma/d - 1) = {max(0.0, GAMMA/D - 1.0):.4f} r ({BOND_MCU} mCU para r=1 CU)")

    # 3) Deterrencia exacta (Prop. 1) y Monte Carlo determinista de 30 días.
    out("Deterrencia (Prop. 1) y simulación Monte Carlo determinista de 30 días:")
    for lam in (200, 2_000):
        window_jobs = lam
        beacon = hashlib.sha256(b"iter85-beacon").digest()
        # Exceso esperado exacto por trabajo en la ventana: g - p*d*(B+E_j).
        expected_excess = 0
        worst = -10**18
        for j in range(1, window_jobs + 1):
            p_ppm = cold_start_p_ppm(j, R_MCU, BOND_MCU)
            e_c = BOND_MCU + R_MCU * j
            # Margen por trabajo en mCU × 1e6: g - p*d*(B+E), con p = p_ppm/1e6.
            margin_num = GAMMA * R_MCU * 1_000_000 - p_ppm * 900 * e_c // 1_000
            if margin_num > 0:
                raise SystemExit(f"FALLO: deterrencia OIM j={j}")
            worst = max(worst, margin_num)
            expected_excess += margin_num
        expected_excess_mcu = expected_excess / 1_000_000.0
        # Monte Carlo determinista: 30 días, atacante que trampea siempre.
        total_excess = 0
        caught = 0
        for trial in range(10):
            for day in range(30):
                for k in range(lam):
                    idx = day * lam + k
                    j = min(lam, idx + 1)
                    p_ppm = cold_start_p_ppm(j, R_MCU, BOND_MCU)
                    e_c = BOND_MCU + R_MCU * j
                    gain = int(GAMMA * R_MCU)
                    if audit_draw(f"rcpt-{trial}-{idx}", beacon) < p_ppm:
                        if audit_draw(f"judge-{trial}-{idx}", beacon) < int(D * 1_000_000):
                            caught += 1
                            total_excess += gain - e_c
                            continue
                    total_excess += gain
        avg = total_excess / 10.0
        out(
            f"  lambda={lam:4d}/d: exceso esperado 1d={expected_excess_mcu:.1f} mCU (30d={30*expected_excess_mcu:.0f}), "
            f"margen peor/trabajo={worst/1_000_000:.2f} mCU (<=0); MC medio 30d={avg:.0f} mCU, capturas={caught}"
        )
        if expected_excess_mcu >= 0:
            raise SystemExit("FALLO: exceso esperado")

    # 4) Libro de colateral: ventana 24 h, slash y conservación exacta.
    out("Libro de colateral de ganancias (ventana 24 h):")
    lots = [(1_000, 100), (2_000, 100), (4_000, 2_000)]  # (mCU, ts)
    accrued = sum(a for a, _ in lots)
    withdrawable = 0
    keep = []
    now = 100 + T_FRAUDE  # vence solo el lote de ts=100; ts=2000 sigue pendiente
    for amount, ts in lots:
        if ts + T_FRAUDE <= now:
            withdrawable += amount
        else:
            keep.append((amount, ts))
    pending = sum(a for a, _ in keep)
    slashed = pending * 500 // 1_000
    aud = slashed * 100 // 1_000
    whis = slashed * 100 // 1_000
    burn = slashed - aud - whis
    pending -= slashed
    bounties = aud + whis
    burned = burn
    out(f"  accrued={accrued} pending={pending} withdrawable={withdrawable} bounties={bounties} burned={burned}")
    if accrued != pending + withdrawable + bounties + burned:
        raise SystemExit("FALLO: conservación de colateral")
    if not (aud == 200 and whis == 200 and burn == 1_600):
        raise SystemExit("FALLO: reparto de bounty")

    # 5) Estratificación coste/riesgo: generación 5 % no se diluye a cero.
    out("Muestreo estratificado coste/riesgo (FlashProve-Next Pi2):")
    strata = [
        {"count": 1_000, "cost_milli": 950_000, "risk_mille": 1_000},  # input 95 %
        {"count": 50, "cost_milli": 50_000, "risk_mille": 1_000},     # generación 5 %
    ]
    for budget in (2, 10, 20, 50):
        a = alloc_stratified(budget, strata)
        single_pool_gen = budget * 50_000 // 1_000_000
        out(f"  budget={budget:2d}: estratificado={a} (generación >=1); pool único generación≈{single_pool_gen}")
        if (a[0] + a[1] != budget) or (budget >= 2 and a[1] < 1) or a[0] > 1_000 or a[1] > 50:
            raise SystemExit("FALLO: asignación estratificada")
    high_risk = [
        {"count": 100, "cost_milli": 10_000, "risk_mille": 1_000},
        {"count": 100, "cost_milli": 10_000, "risk_mille": 100},
    ]
    ar = alloc_stratified(50, high_risk)
    out(f"  riesgo 10x: budget=50 -> {ar} (alto riesgo recibe más)")
    if not (ar[0] > ar[1] and sum(ar) == 50):
        raise SystemExit("FALLO: peso de riesgo")

    out("SIM_ITER85_PASS")
    print("\n".join(lines))


if __name__ == "__main__":
    main()
