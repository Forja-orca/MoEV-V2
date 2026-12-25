#!/usr/bin/env python3
"""SIM_ITER91 — quórum de slash (MUT-E6).

Modela el cambio de disparo del slash de colateral: antes bastaba un
veredicto `FraudAttributed` de un auditor registrado; tras MUT-E6 se exige
el acuerdo de SLASH_QUORUM = 2 auditores registrados distintos sobre el
mismo `challenge_id` (en linea y en recovery tras reinicio).

La simulación mide:
  * coste del ataque: cuántos auditores corruptos hacen falta para forzar
    un slash falso (1 antes, 2 ahora); con asignación aleatoria y fracción
    corrupta p, probabilidad p^1 vs p^2;
  * detección de fraude real: con N auditores y fracción honesta h,
    probabilidad de >= 2 reportes honestos;
  * latencia esperada (veredictos hasta alcanzar quórum);
  * coste durable (0 COLS1 con quórum 1/2; 1 COLS1 con quórum 2/2;
    recovery idempotente).
"""
import math

SEED = 0xE6
QUORUM = 2

def p_binomial_at_least(n, p, k):
    total = 0.0
    for i in range(k, n + 1):
        total += math.comb(n, i) * (p ** i) * ((1 - p) ** (n - i))
    return total

print("== coste del ataque: probabilidad de forzar slash falso ==")
print("   (asignación aleatoria de auditores; p = fracción corrupta)")
for p in (0.05, 0.10, 0.20, 0.30):
    single = p ** 1
    quorum = p ** QUORUM
    print(f"p={p:.2f}: single={single:.4f} quorum2={quorum:.4f} "
          f"reduction={single / quorum:.1f}x")
    assert quorum < single

print("\n== detección de fraude real: N=5 auditores, fracción honesta h ==")
for h in (0.9, 0.8, 0.7, 0.6, 0.5):
    single = h
    det = p_binomial_at_least(5, h, QUORUM)
    print(f"h={h:.2f}: single={single:.4f} quorum2(5)={det:.4f}")

print("\n== latencia esperada (veredictos hasta quórum) ==")
print(f"veredictos_para_quorum={QUORUM} (slash en el 2.º veredicto distinto)")

print("\n== coste durable: COLS1 según quórum ==")
def slash_events(verdicts):
    """verdicts: lista de auditor_id; devuelve (slashes, slash_auditor)."""
    seen = set()
    slashes = 0
    slash_first = None
    for a in verdicts:
        seen.add(a)
        if len(seen) >= QUORUM and slash_first is None:
            slashes += 1
            slash_first = a
    return slashes, slash_first

print("A (auditor 2 solo):      ", slash_events([2]))
print("B (auditores 2,3):       ", slash_events([2, 3]))
print("C (auditores 2,3,4):     ", slash_events([2, 3, 4]))
print("D (auditor 2,2):         ", slash_events([2, 2]))

assert slash_events([2]) == (0, None)
assert slash_events([2, 3]) == (1, 3)
assert slash_events([2, 3, 4]) == (1, 3)
assert slash_events([2, 2]) == (0, None)

print("\n== recovery tras reinicio: quórum desde AUDV1 ==")
events = [("chA", 2), ("chA", 4), ("chB", 3)]
from collections import defaultdict
distinct = defaultdict(set)
for c, a in events:
    distinct[c].add(a)
quorum_set = {c for c, s in distinct.items() if len(s) >= QUORUM}
print("challenges con quórum:", sorted(quorum_set), "(esperado ['chA'])")
assert quorum_set == {"chA"}

print("\nSIM_ITER91_PASS")
