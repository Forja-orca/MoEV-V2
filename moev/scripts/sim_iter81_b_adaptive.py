#!/usr/bin/env python3
"""MUT-L2 (iter-81): bloque especulativo adaptativo `b` con alpha medido online.

Simulación determinista (PRNG splitmix64) de un decoder especulativo
estándar con `k = 4` borradores: cada ronda acepta borradores consecutivos
con probabilidad `alpha` y emite `aceptados + 1` tokens (el bonus del modelo
objetivo). El tracker EMA lleva dos medias: `E[aceptados]` y `E[rechazo]`
(0/1 por ronda) y estima `alpha = E[aceptados] / (E[aceptados] + E[rechazo])`.
El cociente de medias es insesgado (el cociente por ronda `a/(a+1)` está
sesgado a la baja); se probó y se descartó en esta iteración.

Hipótesis falsable (MUT-L2): tras 1000 tokens, el error relativo
`|b_pred - b_medido| / b_medido` es < 10 % para todo `alpha` en
{0.3, 0.5, 0.7, 0.9}.

- Predicción lineal (Spec v1.0): `b = 1 + k * alpha` -> 2.2 / 3.0 / 3.8 / 4.6.
- Predicción exacta (Leviathan): `E[b] = sum_{j=0..k} alpha^j`.

Uso: python scripts/sim_iter81_b_adaptive.py
"""

import sys

K = 4
TARGET_TOKENS = 1000
DECAY_MILLE = 985  # beta = 0.015 -> ventana efectiva ~1/beta ~ 67 rondas
INITIAL_ALPHA_MILLE = 700
ROBUST_SEEDS = 32
ALPHAS_MILLE = [300, 500, 700, 900]
MASK64 = (1 << 64) - 1


def splitmix64(state):
    state = (state + 0x9E3779B97F4A7C15) & MASK64
    z = state
    z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & MASK64
    z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & MASK64
    z = (z ^ (z >> 31)) & MASK64
    return state, z


def b_linear_mille(alpha_mille, k=K):
    return 1000 + k * alpha_mille


def b_leviathan_mille(alpha_mille, k=K):
    a = min(alpha_mille, 1000)
    total = 1000
    term = 1000
    for _ in range(k):
        term = (term * a + 500) // 1000
        total += term
    return total


def ema(prev_mille, sample_mille, decay=DECAY_MILLE):
    # Truncado (sin +500): con redondeo, rej_ema se estanca en 33 y alpha en 0.992.
    return (prev_mille * decay + sample_mille * (1000 - decay)) // 1000


def init_emas(alpha_mille, k=K):
    term = 1000
    acc = 0
    for _ in range(k):
        term = term * alpha_mille // 1000
        acc += term
    return acc, 1000 - term


def simulate(alpha_true_mille, seed, k=K, target_tokens=TARGET_TOKENS, decay=DECAY_MILLE):
    state = seed & MASK64
    acc_ema, rej_ema = init_emas(INITIAL_ALPHA_MILLE, k)  # E[aceptados], E[rechazo] en mili
    rounds = 0
    tokens = 0
    while tokens < target_tokens:
        accepted = 0
        for _ in range(k):
            state, z = splitmix64(state)
            if (z % 1000) < alpha_true_mille:
                accepted += 1
            else:
                break
        rejected = 1 if accepted < k else 0
        tokens += accepted + 1
        acc_ema = ema(acc_ema, accepted * 1000, decay)
        rej_ema = ema(rej_ema, rejected * 1000, decay)
        rounds += 1
    denom = max(1, acc_ema + rej_ema)
    alpha_ema = min(1000, (acc_ema * 1000 + denom // 2) // denom)
    b_meas = (tokens * 1000 + rounds // 2) // rounds
    b_lin = b_linear_mille(alpha_ema, k)
    b_lev = b_leviathan_mille(alpha_ema, k)
    err_lin = abs(b_lin - b_meas) * 1000 // b_meas
    err_lev = abs(b_lev - b_meas) * 1000 // b_meas
    return {
        "alpha": alpha_true_mille,
        "seed": seed,
        "rounds": rounds,
        "tokens": tokens,
        "alpha_ema": alpha_ema,
        "b_meas": b_meas,
        "b_lin": b_lin,
        "b_lev": b_lev,
        "err_lin_permille": err_lin,
        "err_lev_permille": err_lev,
    }


def main():
    print("MUT-L2 b adaptativo (EMA alpha, k=4, 1000 tokens, 1 semilla por alpha)")
    print("alpha_true  seed          rounds tokens alpha_ema b_med b_lin b_levi err_lin% err_levi% verdict_lin verdict_levi")
    seeds = [0x81A000 + i for i in range(len(ALPHAS_MILLE))]
    all_lev_pass = True
    all_lin_pass = True
    rows = []
    decay = int(sys.argv[1]) if len(sys.argv) > 1 else DECAY_MILLE
    print(f"decay_mille={decay} (beta={1 - decay / 1000:.3f})")
    for alpha, seed in zip(ALPHAS_MILLE, seeds):
        r = simulate(alpha, seed, decay=decay)
        lin_pass = r["err_lin_permille"] <= 100
        lev_pass = r["err_lev_permille"] <= 100
        all_lin_pass = all_lin_pass and lin_pass
        all_lev_pass = all_lev_pass and lev_pass
        rows.append(r)
        print(
            f"{alpha/1000:>10.1f}  0x{seed:08x}  {r['rounds']:>6} {r['tokens']:>6} "
            f"{r['alpha_ema']/1000:>9.3f} {r['b_meas']/1000:>5.2f} {r['b_lin']/1000:>5.2f} "
            f"{r['b_lev']/1000:>6.2f} {r['err_lin_permille']/10:>8.1f} {r['err_lev_permille']/10:>9.1f} "
            f"{'PASS' if lin_pass else 'FAIL':>11} {'PASS' if lev_pass else 'FAIL':>12}"
        )
    print()
    print("Resumen por alpha (teórico E[b] Leviathan):")
    for r in rows:
        theo = b_leviathan_mille(r["alpha"], K)
        print(
            f"  alpha={r['alpha']/1000:.1f}: E[b]={theo/1000:.3f} | "
            f"b_med={r['b_meas']/1000:.3f} | b_levi(ema)={r['b_lev']/1000:.3f} | "
            f"b_lin(ema)={r['b_lin']/1000:.3f} | err_levi={r['err_lev_permille']/10:.1f}% | "
            f"err_lin={r['err_lin_permille']/10:.1f}%"
        )
    print()
    print(f"Robustez: {ROBUST_SEEDS} semillas por alpha, error vs E[b] teorico (limite 10%):")
    rob_means_ok = True
    for alpha in ALPHAS_MILLE:
        theo = b_leviathan_mille(alpha, K)
        err_lev = []
        err_lin = []
        for i in range(ROBUST_SEEDS):
            rr = simulate(alpha, 0x81A000 + i * 17 + alpha, decay=decay)
            err_lev.append(abs(rr["b_lev"] - theo) * 1000 // theo)
            err_lin.append(abs(rr["b_lin"] - theo) * 1000 // theo)
        mean_lev = sum(err_lev) // len(err_lev)
        mean_lin = sum(err_lin) // len(err_lin)
        pass_lev = sum(1 for e in err_lev if e <= 100)
        pass_lin = sum(1 for e in err_lin if e <= 100)
        if mean_lev > 100:
            rob_means_ok = False
        print(
            f"  alpha={alpha/1000:.1f}: levi mean={mean_lev/10:.1f}% max={max(err_lev)/10:.1f}% "
            f"({pass_lev}/{ROBUST_SEEDS} <=10%) | lin mean={mean_lin/10:.1f}% min={min(err_lin)/10:.1f}% "
            f"({pass_lin}/{ROBUST_SEEDS} <=10%)"
        )
    print()
    print(f"MUT_L2_LINEAR_ALL_PASS={'yes' if all_lin_pass else 'no'}")
    print(f"MUT_L2_LEVIATHAN_ALL_PASS={'yes' if all_lev_pass else 'no'}")
    print(f"MUT_L2_ROBUST_MEAN_OK={'yes' if rob_means_ok else 'no'}")
    print(f"MUT_L2_VERDICT={'PASS' if all_lev_pass and rob_means_ok else 'FAIL'}")
    return 0 if all_lev_pass and rob_means_ok else 1


if __name__ == "__main__":
    sys.exit(main())
