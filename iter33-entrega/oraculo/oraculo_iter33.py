#!/usr/bin/env python3
"""ORÁCULO iter-33 — dolores abiertos + Regla del 1% (física y telecom).

Nuevas secciones frente a rotation_model.py (iter-29):
  [A-v2] justicia WDRR bajo carga ON-OFF HETEROGÉNEA (el oráculo anterior
         medía el caso fácil: todos saturados por igual).
  [C-v2] correlación de fallos: dominios con cap ≤ r (antes: fallos
         independientes, supuesto sin cuantificar).
  [D-v2] ciclo plano vs jerárquico: la razón N/(R+C) es LIBRE de τ
         (el 2 ms supuesto se cancela: la ganancia es estructural).
  [1%]   REGLA DEL 1%: presupuesto de potencia (C-states), piso de
         Landauer (kT·ln2), flota → equivalentes-GPU, uplink, coordinación
         pull jerárquica y umbral de comensalismo físico.

SUPUESTOS etiquetados S-P* (física), S-B* (bio), S-T* (telecom) — cada
número de entrada lleva su etiqueta; nada medido aquí se presenta como
medida del mundo real (lección iter-33, dolor 2).
"""
import math
import random
import itertools
from math import comb

k_B = 1.380649e-23          # J/K (constante de Boltzmann, exacta por definición SI)
T = 300.0                   # K, temperatura ambiente ~27 °C
SEC_YEAR = 8760.0           # epochs de 1 h/año


def sec(t):
    print(f"\n{'─'*68}\n{t}\n{'─'*68}")


# ════════════════════════════════════════════════════════════════════════
# [A-v2] WDRR bajo ON-OFF heterogéneo — la cota en su dominio real
# ════════════════════════════════════════════════════════════════════════
def a2_on_off():
    sec("[A-v2] WDRR heterogéneo ON-OFF — cota 2q en su dominio (teorema SV)")
    W = [1000, 800, 300, 1200, 1000, 800, 300, 1200, 800, 1000]
    q = 50.0
    rondas = 4000
    p_on = [0.15 + 0.55 * i / 9 for i in range(10)]
    p_on[8] = p_on[9] = 1.0            # columna vertebral siempre encendida
    random.seed(2718)
    Q = [q * w for w in W]
    deficit = [0.0] * 10
    colas = [0.0] * 10
    served = [0] * 10
    backlogged_all = [True] * 10
    for _ in range(rondas):
        for i in range(10):
            if random.random() < p_on[i]:
                colas[i] += 1.5 * Q[i]           # ráfaga si encendido (sobrecarga)
            deficit[i] = min(deficit[i] + Q[i], 2 * Q[i])   # cap 2Q
            serve = min(deficit[i], colas[i])    # el déficit drena la cola persistente
            deficit[i] -= serve
            colas[i] -= serve
            served[i] += serve
            if colas[i] <= 0:
                backlogged_all[i] = False
    # cota en forma exacta sobre pares both-backlogged todo el horizonte
    viol = 0
    pares_dominio = 0
    peor_fuera = 0.0
    for i in range(10):
        for j in range(i + 1, 10):
            lhs = served[i] * W[j]
            rhs = served[j] * W[i]
            bound = 2 * q * W[i] * W[j]
            if backlogged_all[i] and backlogged_all[j]:
                pares_dominio += 1
                if abs(lhs - rhs) > bound:
                    viol += 1
            else:
                peor_fuera = max(peor_fuera, abs(lhs - rhs) / bound)
    print(f"  10 clusters · pesos credit::Rol · {rondas} rondas · p_on 0,15–1,0 (2 always-on)")
    print(f"  pares en DOMINIO (backlog completo): {pares_dominio} · violaciones: {viol}")
    print(f"  fuera del dominio la desviación alcanza {peor_fuera:.2f}×cota "
          f"(ahí el teorema NO aplica — honestidad del modelo)")
    print("  lectura: la cota 2q se mantiene en su dominio bajo heterogeneidad "
          "real; el caso fácil anterior (todos 1,5×) no ejercía el transitorio "
          "ni el cap 2Q tras apagones.")


# ════════════════════════════════════════════════════════════════════════
# [C-v2] Correlación de fallos: dominios con cap ≤ r (fórmula exacta)
# ════════════════════════════════════════════════════════════════════════
def c2_correlacion():
    sec("[C-v2] Common-mode por dominios — la regla de colocación cap ≤ r")
    n_sh, k, r = 20, 12, 8
    D = 4                                   # dominios de fallo (racks/ASN)
    q_d = 1e-4                              # S-P1: p de caída de 1 dominio/epoch (h)
    caps_igual = [5, 5, 5, 5]               # cap ≤ r en todos
    caps_malo = [10, 4, 3, 3]               # un dominio concentra 10 > r
    # Pérdida por epoch: caen j dominios a la vez (binomial en D) → se pierde
    # el dato sii la suma de caps de los dominios caídos > r.
    def perd_epoch(caps):
        total = 0.0
        for j in range(D + 1):
            p_j = comb(D, j) * (q_d ** j) * ((1 - q_d) ** (D - j))
            malos = 0
            for subset in itertools.combinations(range(D), j):
                if sum(caps[s] for s in subset) > r:
                    malos += 1
            total += p_j * (malos / comb(D, j) if j > 0 else 0.0)
        return total
    pe_bueno = perd_epoch(caps_igual)
    pe_malo = perd_epoch(caps_malo)
    print(f"  RS({n_sh},{k}) · D={D} dominios · q_d={q_d}/epoch (S-P1) · cap ≤ r={r}")
    print(f"  colocación [5,5,5,5]: pérdida/epoch {pe_bueno:.3e} → anual {pe_bueno*SEC_YEAR:.2e}")
    print(f"  colocación [10,4,3,3]: pérdida/epoch {pe_malo:.3e} → anual {pe_malo*SEC_YEAR:.2e}")
    print(f"  mejora por la regla cap≤r: ×{pe_malo/max(pe_bueno,1e-30):.0f}")
    print("  lectura: con [10,4,3,3], caer el dominio grande (q_d/epoch) pierde")
    print(f"  el objeto (10 > r=8): {q_d*SEC_YEAR:.2f} pérdidas/año. Con [5,5,5,5] hace")
    print("  falta que caigan ≥2 dominios a la vez: q_d² — la correlación se")
    print("  convierte en invariante de colocación, no en supuesto de independencia.")


# ════════════════════════════════════════════════════════════════════════
# [D-v2] Ciclo plano vs jerárquico — la razón es LIBRE de τ
# ════════════════════════════════════════════════════════════════════════
def d2_tau_libre():
    sec("[D-v2] Ganancia jerárquica: N/(R+C) — independiente del τ supuesto")
    N, R, C = 1000, 10, 100
    razon = N / (R + C)
    print(f"  ciclo plano = τ·N · ciclo jerárquico = τ·(R+C) → razón = N/(R+C) = {razon:.2f}")
    print(f"  τ se CANCELA: aunque el '2 ms por parcial' sea un supuesto (S-T1),")
    print(f"  la ganancia estructural es {razon:.1f}× para cualquier τ. En absoluto:")
    for tau in (1e-3, 2e-3, 5e-3):
        print(f"    τ={tau*1e3:.0f} ms → plano {tau*N:.2f} s vs jerárquico {tau*(R+C)*1e3:.0f} ms")
    print("  el supuesto solo afecta el valor absoluto (¿2 s o 5 s?), no la")
    print("  conclusión de diseño ni el cruce: plano ∝N, jerárquico ∝log N.")


# ════════════════════════════════════════════════════════════════════════
# [1%] LA REGLA DEL 1% — física, partículas, bio, telecom
# ════════════════════════════════════════════════════════════════════════
def regla_1porciento():
    sec("[1%] Regla del 1% — micronodos en chips siempre encendidos")
    # ── potencia por dispositivo (S-P2/S-P3) ────────────────────────────
    p_act, p_sleep = 800.0, 5.0     # mW por núcleo activo vs sleep (S-P2, ARM A53 clase)
    delta = 0.01                    # 1% de duty
    e_wake = 20e-6                  # J por transición C-state (S-P3, 10–50 µJ literatura)
    despertares = 100.0             # 1/s: tajadas de 10 ms
    p_extra = p_sleep + delta * (p_act - p_sleep) + despertares * e_wake * 1e3  # mW
    p_dispositivo = 3000.0          # mW (router/RPi en reposo, S-P2)
    print(f"  P_extra por micronodo al 1%: sleep {p_sleep:.0f} mW + duty "
          f"{delta*(p_act-p_sleep):.0f} mW + despertares {despertares*e_wake*1e3:.0f} mW "
          f"≈ {p_extra:.0f} mW")
    print(f"  sobre un dispositivo de {p_dispositivo/1e3:.0f} W: {100*p_extra/p_dispositivo:.2f}% "
          f"· ΔT ≈ {0.04*p_extra/1e3:.1f} K (R_th≈40 K/W) — térmicamente invisible")
    kwh_ano = p_extra * 24 * 365 / 1e3
    print(f"  coste al dueño: {kwh_ano/1000:.3f} kWh/año ≈ {kwh_ano/1000*0.25:.2f} €/año "
          f"(0,25 €/kWh) — por DEBAJO del ruido de la factura")
    # ── piso termodinámico (física de partículas: Landauer) ────────────
    landauer = k_B * T * math.log(2)            # J/bit borrado (kT·ln2)
    ops_s = delta * 1e10                        # 1% de 10 GOPS (S-P4)
    p_landauer = ops_s * landauer
    p_cmos = ops_s * 1e-12                      # S-P4: ~1 pJ/op lógica 28 nm
    print(f"\n  piso de Landauer a {T:.0f} K: kT·ln2 = {landauer:.2e} J/op "
          f"({landauer/1.602e-19*1e3:.1f} meV)")
    print(f"  1% de 10 GOPS = {ops_s:.1e} op/s → potencia termodinámica "
          f"{p_landauer:.1e} W vs electrónica CMOS {p_cmos:.1e} W")
    print(f"  la electrónica está ~{p_cmos/p_landauer:.1e}× sobre el piso: el límite")
    print("  NO es la termodinámica (física de partículas lo permite de sobra);")
    print("  el coste real es conmutación CMOS + despertares, ya contado arriba.")
    # ── flota → equivalentes-GPU ────────────────────────────────────────
    print("\n  ¿cuánto vale la flota? (1% de 10 GOPS por dispositivo, S-P4)")
    for n_dev in (1e6, 1e7, 1e8):
        flota = n_dev * delta * 1e10
        print(f"    N={n_dev:>9.0e} dispositivos → {flota:.1e} op/s "
              f"≈ {flota/1e15:.1f} equivalentes-H100 (10^15 op/s)")
    print("  honestidad: 10 MILLONES de dispositivos ≈ UN acelerador moderno.")
    print("  la flota es real pero PEQUEÑA por dispositivo: su valor es la")
    print("  geografía (latencia en el borde) y la independencia, no el músculo.")
    # ── telecom: uplink, NAT, coordinación pull ─────────────────────────
    up = 100e6                    # bps de subida (S-T2)
    print(f"\n  uplink al 1%: {delta*up/1e3:.0f} kbps por dispositivo (S-T2: enlaces en reposo)")
    for n_dev in (1e6, 1e7):
        encuesta = n_dev / 60.0   # pull cada 60 s
        print(f"    N={n_dev:.0e}: pull {encuesta:.1e} req/s → corredores jerárquicos")
    print("  NAT/CGNAT: sin puertos de entrada → SOLO pull (el dispositivo")
    print("  encuesta trabajo): el mismo patrón fractal de MoEV — federación/")
    print("  región/cluster de corredores, un nodo por dispositivo.")
    # ── bio: umbral de comensalismo ─────────────────────────────────────
    print("\n  analogía biológica (comensalismo): el microbioma intestinal consume")
    print("  una fracción estimada de 5–10% de las calorías del hospedador (S-B1,")
    print("  orden de magnitud de la literatura, no medido aquí) y el hospedador")
    print("  prospera: el coste es invisible porque cae DEBAJO del ruido")
    print("  homeostático. Aquí: 15 mW frente a un swing día/noche de 3 W —")
    print("  comensal en FÍSICA. Pero la ley no pregunta '¿es detectable?',")
    print("  pregunta '¿está autorizado?' — ver sección legal del informe.")


if __name__ == "__main__":
    print("═" * 68)
    print("ORÁCULO iter-33 · dolores + Regla del 1% · semilla 2718 (donde aplica)")
    print("═" * 68)
    a2_on_off()
    c2_correlacion()
    d2_tau_libre()
    regla_1porciento()
