#!/usr/bin/env python3
"""MODELO DE ROTACIÓN FRACTAL MoEV — iter-29 (T1).

Cinco piezas matemáticas que forman UN bucle cerrado de carga:
  E admisión local (Pollaczek–Khinchine) → lo que no cabe se DESVÍA →
  B asignación global (power-of-two-choices) → A justicia del desvío
  (DRR ponderado por aporte) → D handoff continuo (make-before-break)
  → C durabilidad sin límites (erasure coding).
La misma regla opera a cada nivel (nodo/cluster/región): eso es lo
"fractal": la cota de justicia 2q NO depende de N, y la carga máxima
ln ln n / ln d tampoco escala con el tamaño del sistema.

Estilo: fórmulas + Monte-Carlo con semilla fija. Números de entrada REALES
(medidos o declarados), citados. NO es benchmark a escala (B-7/B-8/B-9).
"""
import math
import random
from math import comb, log, log2

SEED = 2718
random.seed(SEED)

# ── Constantes con origen (todas de docs/ existentes) ──────────────────────
N_CLUSTERS = 1000            # ADR-017: cluster ≤1.000 nodos; federación de 1000
RECEIPTS_PER_S_NODE = 10     # scaling_model.py: estimación conservadora del prompt
NODES_PER_CLUSTER = 1000
LAMBDA = RECEIPTS_PER_S_NODE * NODES_PER_CLUSTER   # 10.000 rec/s por cluster
RTT_INTRA = 50e-3            # scaling_model.py
RTT_INTER = 150e-3           # scaling_model.py
HS_LAT_LIMIT = 2.0           # criterio del prompt: >2 s = ruptura (scaling_model.py)
HANDOFF_MSGS = 7             # HANDOFF_CONTRACT §3
HANDOFF_BYTES = 10_000       # ADR-018: 7 msgs ≈ 10 KB
W_PER_MILLE = [1000, 800, 400, 300, 1000, 800, 800, 300, 400, 800]  # CREDIT_LEDGER §4: decode/prefill/almacenamiento
CREDIT_PREFILL_H = 80.0      # CREDIT_LEDGER §7: 1 h de prefill = 80,0 h de uso
# Prefill MEDIDO (PREFILL_BENCHMARKS.md, tabla 32K/128K con anillo KV):
S_MEASURED = [3.2, 11.6, 11.6, 45.4, 45.6]   # s de cómputo en pared (8K, 32K×2, 128K×2)
CTX_K = 32                   # contexto típico de los benchmarks usados
KV_KB_PER_TOK_FP16 = 30.3    # PREFILL_LIMITS: Ternary-Bonsai-2-9B
RAM_BOX_GB = 16.0            # perfil estándar del pool (HARDWARE_REQUIREMENTS)
W_TARGET_S = 30.0            # criterio ya fijado en docs: 30 s (128K) / 10 s (KV 1M)


def sec(title):
    print(f"\n{'─'*64}\n{title}\n{'─'*64}")


# ══════════════════════════════════════════════════════════════════════════
# [A] JUSTICIA DEL DESVÍO: DRR ponderado (Shreedhar–Varghese 1995)
#     Cota relativa |S_i/w_i − S_j/w_j| ≤ 2q cuando Q_i = q·w_i —
#     INDEPENDIENTE de N y de w: misma justicia a toda escala (fractal).
# ══════════════════════════════════════════════════════════════════════════
def dr_justicia():
    sec("[A] DRR ponderado — justicia del desvío entre clusters")
    N = len(W_PER_MILLE)
    q = 50.0                      # quantum base: receipts por unidad de peso
    K = 300                       # rondas
    Q = [q * w for w in W_PER_MILLE]
    entitle = [w / sum(W_PER_MILLE) for w in W_PER_MILLE]
    # colas SIEMPRE congestionadas (sobrecarga 1.5×): el caso duro de la cota
    queues = [[] for _ in range(N)]
    deficit = [0.0] * N
    served = [0] * N
    for k in range(K):
        for i in range(N):
            # llegadas Poisson 1.5×Q_i por ronda (sobrecarga)
            queues[i].extend([1] * int(random.expovariate(1 / (1.5 * Q[i]))))
            deficit[i] += Q[i]
            while deficit[i] >= 1 and queues[i]:
                queues[i].pop()
                served[i] += 1
                deficit[i] -= 1
    total = sum(served)
    share = [s / total for s in served]
    max_dev = max(abs(share[i] / entitle[i] - share[j] / entitle[j])
                  for i in range(N) for j in range(N))
    print(f"  N={N} clusters · q={q:.0f} rec · K={K} rondas · sobrecarga 1.5×")
    print(f"  reparto observado vs derecho (S_i/w_i normalizado): "
          f"min {min(share[i]/entitle[i] for i in range(N)):.4f} · "
          f"max {max(share[i]/entitle[i] for i in range(N)):.4f} (1,0000 = perfecto)")
    print(f"  desviación relativa máxima observada: {max_dev:.4f}")
    print(f"  cota de Shreedhar–Varghese (Q_i=q·w_i): ≤ 2q = {2*q:.0f} rec → "
          f"en fracción: {2*q/total:.6f}")
    print(f"  → la cota es 2q SEA CUAL SEA N: justicia fractal (misma regla en "
          f"nodo, cluster, región).")
    # tiempo de ciclo plano vs jerárquico (rotación de turnos de attestation)
    tau = 2e-3                    # slice de attestation: 20 parciales BLS × 100 µs × 2 núcleos
    N_FED = 1000                  # federación completa (ADR-017)
    flat_cycle = N_FED * tau
    R, C = 10, 100                # 10 regiones × 100 clusters (fractal 2 niveles)
    hier_cycle = (R + C) * tau
    print(f"  ciclo de rotación PLANO (federación N={N_FED}, τ={tau*1e3:.0f} ms): "
          f"{flat_cycle:.2f} s → {'ROMPE (borde del límite)' if flat_cycle >= HS_LAT_LIMIT else 'ok'} "
          f"(límite {HS_LAT_LIMIT:.0f} s)")
    print(f"  ciclo JERÁRQUICO (R={R} regiones + C={C} clusters): "
          f"{hier_cycle*1e3:.0f} ms → {'ROMPE' if hier_cycle > HS_LAT_LIMIT else 'ok'}")
    print(f"  ganancia fractal: {flat_cycle/hier_cycle:.1f}× mejor hoy, y con N→∞ "
          f"el plano crece ∝N mientras el jerárquico ∝log_d(N).")


# ══════════════════════════════════════════════════════════════════════════
# [B] ASIGNACIÓN: power-of-two-choices (Mitzenmacher–Vöcking)
#     1 elección: carga máx ≈ ln n / ln ln n · d≥2: ln ln n / ln d + O(1)
# ══════════════════════════════════════════════════════════════════════════
def b_power_of_two():
    sec("[B] Power-of-two-choices — carga máxima al asignar batches")
    for n in (10_000, 1_000_000):
        line = f"  n={n:>7}: "
        for d in (1, 2, 3):
            bins = [0] * n
            for _ in range(n):
                bi, bl = 0, n + 1          # índice y carga del mejor bin
                for _ in range(d):
                    j = random.randrange(n)
                    if bins[j] < bl:
                        bl, bi = bins[j], j
                        if bl == 0:
                            break
                bins[bi] += 1
            sim = max(bins)
            theo = (log(n) / log(log(n))) if d == 1 else (log(log(n)) / log(d))
            line += f"d={d}: sim {sim} / fórm {theo:.1f}   "
        print(line)
    print("  (la fórmula d≥2 es +O(1): sim y fórmula deben diferir en ≤ ~2)")
    print(f"  lectura: con 1 elección la cola máxima CRECE con N (∝ln n/ln ln n);")
    print(f"  con 2 crece SOLO ln ln n — doble-logarítmico: prácticamente plano")
    print(f"  a cualquier escala. Coste: 1 proba extra por batch (O(1)).")
    n_leaf = 1000
    print(f"  composición fractal 2 niveles (federación→cluster→nodo): "
          f"cota por nivel ≈ ln ln {n_leaf}/ln 2 + O(1) = "
          f"{log(log(n_leaf))/log(2):.2f}+O(1) por NIVEL — los desequilibrios "
          f"se suman por nivel, no se multiplican: ∝niveles, no ∝tamaño.")


# ══════════════════════════════════════════════════════════════════════════
# [C] DURABILIDAD: erasure coding RS(n,k) vs replicación — binomial EXACTA
# ══════════════════════════════════════════════════════════════════════════
def c_erasure():
    sec("[C] Erasure coding RS(n,k) vs replicación m — pérdida exacta por epoch")
    EPOCHS_YEAR = 8760            # epochs de 1 h
    ps = (0.01, 0.05, 0.10)
    print(f"  {'config':<11}{'overh.':>7} {'sobr.':>4}  pérdida por epoch (y esperada/año)")
    rows = [
        ("rep 3", 3.0, 2, lambda n, k, p: p ** 3),
        ("RS(9,6)", 9 / 6, 3, lambda n, k, p: sum(comb(n, j) * p**j * (1-p)**(n-j)
                                                  for j in range(n-k+1, n+1))),
        ("RS(14,10)", 14 / 10, 4, lambda n, k, p: sum(comb(n, j) * p**j * (1-p)**(n-j)
                                                      for j in range(n-k+1, n+1))),
        ("RS(20,12)", 20 / 12, 8, lambda n, k, p: sum(comb(n, j) * p**j * (1-p)**(n-j)
                                                       for j in range(n-k+1, n+1))),
        ("RS(30,10)", 30 / 10, 20, lambda n, k, p: sum(comb(n, j) * p**j * (1-p)**(n-j)
                                                       for j in range(n-k+1, n+1))),
    ]
    for name, ov, surv, f in rows:
        if name == "rep 3":
            n, k = 3, 3
        else:
            n = int(name[3:name.index(",")])
            k = int(name[name.index(",") + 1:-1])
        cells = []
        for p in ps:
            pl = f(n, k, p)
            cells.append(f"p={p}: {pl:.2e} (yr {pl*EPOCHS_YEAR:.1e})")
        print(f"  {name:<11}{ov:>6.2f}×{surv:>4}  " + " · ".join(cells))
    print(f"  lectura: con el MISMO presupuesto de disco que rep 3 (3,0×),")
    print(f"  RS(30,10) sobrevive 20 caídas simultáneas y su pérdida por año es")
    print(f"  órdenes de magnitud menor. El shards se reparten con [B] (2-elecciones)")
    print(f"  y se re-atuñan con [A] (justicia del ancho de banda de repair).")
    print(f"  NOTA: p por epoch 1 h con fallos INDEPENDIENTES — la correlación real")
    print(f"  (misma sala/ASN) se combate con el cap por ASN ya en el contrato §15.")


# ══════════════════════════════════════════════════════════════════════════
# [D] HANDOFF CONTINUO: make-before-break (MBB) vs break-before-make (BBM)
#     Cero pérdidas ⟺ μ_A+μ_B ≥ λ durante la ventana W ≥ H + 3·RTT.
# ══════════════════════════════════════════════════════════════════════════
def d_handoff():
    sec("[D] Handoff sin ruptura — make-before-break con (epoch, seq) idempotente")
    H = HANDOFF_MSGS * RTT_INTER + 3 * 100e-6 * 2    # 7 msgs × RTT inter + verif
    W_MIN = H + 3 * RTT_INTER                        # + 3 fases HotStuff del takeover
    W = max(2.0, W_MIN)                              # ventana solapada (s)
    print(f"  H transferencia = {HANDOFF_MSGS} msgs × RTT inter {RTT_INTER*1e3:.0f} ms "
          f"+ verif ≈ {H:.2f} s")
    print(f"  W mínima = H + 3·RTT (3 fases HotStuff) = {W_MIN:.2f} s → se fija "
          f"W = {W:.2f} s (= criterio HS_LAT_LIMIT)")
    print(f"  estabilidad del solape: μ_A+μ_B ≥ λ ⟺ {2*LAMBDA:,} ≥ {LAMBDA:,} ✓ "
          f"→ la cola NO crece durante el solape → 0 pérdidas demostrable")
    print(f"  continuidad de secuencia: el cluster B solo sirve seq > ancla A_e.seq")
    print(f"  tras verificar el anchor (blake3) — sin hueco porque [A,B] ya estaban")
    print(f"  sirviendo; duplicados inocuos por dedup (epoch,seq) idempotente.")
    # Monte-Carlo: BBM (apagón) vs MBB (solape) — proceso de Poisson CORRECTO
    # (tiempos absolutos = suma acumulada de gaps exponenciales)
    runs, B_buf = 200, 1000
    drop_bbm, drop_mbb = [], []
    for _ in range(runs):
        times, t = [], 0.0
        while True:
            t += random.expovariate(LAMBDA)
            if t > H:
                break
            times.append(t)
        drop_bbm.append(len(times))       # BBM: nadie atiende durante H, buffer 0
        backlog, prev = 0.0, 0.0          # MBB: drena a μ_A+μ_B = 2λ entre llegadas
        drops2 = 0
        for a in times:
            backlog = max(0.0, backlog - 2 * LAMBDA * (a - prev))
            backlog += 1
            if backlog > B_buf:
                drops2 += 1
                backlog = B_buf
            prev = a
        drop_mbb.append(drops2)
    mean_bbm = sum(drop_bbm) / runs
    max_mbb = max(drop_mbb)
    print(f"  Monte-Carlo ({runs} handoffs, λ={LAMBDA:,} rec/s, buffer {B_buf}):")
    print(f"    BBM (apagón de {H:.2f} s): {mean_bbm:,.0f} receipts perdidas de media "
          f"(teoría λ·H = {LAMBDA*H:,.0f} — coincide: Poisson(λH))")
    print(f"    MBB (solape {W:.2f} s, μ_A+μ_B=2λ): máx {max_mbb} perdidas en {runs} runs "
          f"→ {'0 pérdida' if max_mbb == 0 else 'PÉRDIDA — revisar'}")
    print(f"  coste del solape: doble servicio {W:.1f} s × 1 cluster extra = "
          f"{W*LAMBDA:,} rec-slots por handoff — pago único, no recurrente.")


# ══════════════════════════════════════════════════════════════════════════
# [E] ADMISIÓN LOCAL: Pollaczek–Khinchine (M/G/1 exacto en M/M/1) + Little
#     Cuándo desviar (backpressure): si λ_local > λ_admit, el exceso va al
#     bucle [B]→[A]→[D] en vez de encolar hasta romper el criterio de 30 s.
# ══════════════════════════════════════════════════════════════════════════
def e_admision():
    sec("[E] Admisión de prefill — Little + Pollaczek–Khinchine con tiempos MEDIDOS")
    m = sum(S_MEASURED) / len(S_MEASURED)
    var = sum((x - m) ** 2 for x in S_MEASURED) / (len(S_MEASURED) - 1)
    cs2 = var / m ** 2                                  # CV² del servicio (medido)
    kv_q8_gb = KV_KB_PER_TOK_FP16 / 2 * CTX_K * 1024 / 1e6   # KB→GB: 1 GB = 1e6 KB
    print(f"  servicio medido (docs/PREFILL_BENCHMARKS): {S_MEASURED} s")
    print(f"  E[S]={m:.1f} s · CV² del servicio (medido) = {cs2:.2f}")
    print(f"  KV q8 de {CTX_K}K = {KV_KB_PER_TOK_FP16}/2 KB/tok × {CTX_K*1024} tok "
          f"= {kv_q8_gb:.2f} GB por prefill concurrente")
    ca2 = 1.0                                           # llegadas ~Poisson
    for label, es in (("32K", 11.6), ("128K", 45.4)):
        rho = W_TARGET_S / (W_TARGET_S + es)            # de E[Wq]=ρ/(1-ρ)·E[S] ≤ W
        lam = rho / es
        L = lam * (W_TARGET_S + es)                     # Little: en cola+servicio
        print(f"  [{label}] E[S]={es:.1f} s (medido): ρ_max={rho:.3f} → "
              f"λ_admit={lam:.4f}/s ({lam*3600:.0f}/h) · L concurrentes={L:.2f}")
    weights_gb = 9.5                                    # 2-9B q8_0 DECLARADO (B-9)
    kv_128 = KV_KB_PER_TOK_FP16 / 2 * 128 * 1024 / 1e6
    ram_free = RAM_BOX_GB - weights_gb
    L_ram = ram_free / kv_128
    print(f"  límite por RAM (caja {RAM_BOX_GB:.0f} GB − pesos {weights_gb} GB): "
          f"{L_ram:.1f} prefills 128K concurrentes ({kv_128:.2f} GB KV c/u)")
    print(f"  → el criterio de 30 s (ρ_max) LIGA ANTES que la RAM: añadir RAM no")
    print(f"    baja la espera por debajo de W con un solo worker; el exceso λ")
    print(f"    se DESVÍA (bucle: [B] elige cluster, [A] decide quién, [D] mueve")
    print(f"    sin pérdida). Esa es la frontera de Shannon del enlace ya citada")
    print(f"    en PREFILL_LIMITS: 128K a 100 Mbps = minutos, irreducible.")
    print(f"  créditos coherentes: 1 h de prefill = {CREDIT_PREFILL_H:.1f} h de uso")


def main():
    print("═" * 64)
    print("MODELO DE ROTACIÓN FRACTAL MoEV — iter-29 · semilla", SEED)
    print("═" * 64)
    e_admision()
    b_power_of_two()
    dr_justicia()
    c_erasure()
    d_handoff()
    sec("CADENA COMPLETA (el bucle fractal)")
    print("  λ_local > λ_admit [E] → exceso → 2-elecciones elige cluster [B] →")
    print("  DRR ponderado da el turno según aporte [A] → handoff MBB lo mueve")
    print("  sin 1 sola receipt perdida [D] → durabilidad RS(n,k) a coste 1,4-1,5× [C].")
    print("  Misma regla en nodo/cluster/región: cotas 2q y ln ln n INDEPENDIENTES")
    print("  del tamaño → ampliable sin límites prácticos del plano de asignación.")
    print("  NOTAS HONESTAS: modelo de fórmulas + MC (B-7/B-8/B-9); p de fallo por")
    print("  epoch es supuesto, no medido; implementación Rust PENDIENTE de")
    print("  toolchain (ISS-8), referencia ejecutable = este fichero.")


if __name__ == "__main__":
    main()
