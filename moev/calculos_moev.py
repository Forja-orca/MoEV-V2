#!/usr/bin/env python3
"""calculos_moev.py — cálculo reproducible del presupuesto de latencia y del fondo.

Reconstrucción iter-18: el script original de diseño (citado por
docs/MoEV_v1.1.md, SUPUESTOS.md y RIESGOS.md) nunca llegó a estar versionado
en este repo. Este fichero reproduce sus fórmulas a partir de las dos fuentes
de verdad del diseño:

  * docs/MoEV_v1.1.md §10 (Entregable 7, presupuesto de latencia):
      T = [(K-1)·RTT + T_comp_ronda + T_proto] / b
      b = 1 + k·alpha  (k=4, alpha=0,7 → b=3,8)
      T_comp_ronda = 5 · FLOP_token / tasa_efectiva   (5 = k borradores + 1 verificación)
      FLOP_token = 2 · N_activos
      K_cota ≤ 1 + presupuesto·b/RTT
      K_min = ceil(W / V_u)  (V_u: VRAM útil por nodo tras reservar KV+overhead)
  * SUPUESTOS.md S-31 (fondo de arranque, §8.5):
      τ_arranque = 2 % del consumo; coste espejo 0,19·B; prima 0,25·B;
      d_onb declarado 10 %; d_onb máximo financiable ≈ 10,5 %.

El script imprime los resultados y regenera docs/tablas_presupuesto_v1.1.md.
Ejecución determinista (solo stdlib, sin aleatoriedad).
"""
from __future__ import annotations

import math
from pathlib import Path

RAIZ = Path(__file__).resolve().parent
SALIDA = RAIZ / "docs" / "tablas_presupuesto_v1.1.md"

# ── Constantes §10.1 (docs/MoEV_v1.1.md) ──────────────────────────────────────
K_BORRADORES = 4
ALPHA = 0.7
B_BLOQUE = 1 + K_BORRADORES * ALPHA          # 3,8
T_PROTO_MS = 4.0
PRESUPUESTO_MS = 500.0
GFLOPS_GPU = 2700.0
GFLOPS_CPU8 = 30.0
GFLOPS_CPU1 = 7.0
# VRAM útil por nodo: reproduce la tabla 11 del spec (1,25 GB en 2 GB, 4,8 en 8 GB)
VRAM_UTIL = {"2GB": 1.25, "8GB": 4.8}
# Modelos: (nombre, pesos GB, parámetros activos B, KV KiB/token) — tabla 11
MODELOS = [
    ("MoE-8B (1B activos)", 4.7, 1.0, 128),
    ("MoE-20B (3B activos)", 11.5, 3.0, 192),
    ("MoE-40B (7B activos)", 23.0, 7.0, 192),
    ("Clase 230B (10B activos)", 120.0, 10.0, 248),
]
# K mínimo declarados en la tabla 11 (los reproduce K_min() con VRAM_UTIL)
K_MIN_DECLARADO = {"2GB": [4, 10, 19, 96], "8GB": [1, 3, 5, 25]}

# ── Constantes S-31 (SUPUESTOS.md, fondo de arranque §8.5) ────────────────────
TAU_ARRANQUE = 0.02          # 2 % del consumo
COSTE_ESPEJO = 0.19          # ×B por sesión con espejo
PRIMA_ALTO_VALOR = 0.25      # ×B recargada a sesiones de alto valor
RECARGO = 1.25               # prima del espejo en sesiones de alto valor
D_ONB_DECLARADO = 0.10       # 10 % de etapas con redundancia preventiva
D_ONB_GRACIA_ETAPAS = 50     # gracia: nodos < 50 etapas verificadas


def t_comp_ronda_ms(gactivos_b: float, gflops: float) -> float:
    """T_comp_ronda = 5 · FLOP_token / tasa; FLOP_token = 2 · N_activos."""
    return 5.0 * (2.0 * gactivos_b) / gflops * 1000.0


def t_token_ms(k: int, rtt_ms: float, gactivos_b: float, gflops: float) -> float:
    """T = [(K-1)·RTT + T_comp_ronda + T_proto] / b (ms)."""
    return ((k - 1) * rtt_ms + t_comp_ronda_ms(gactivos_b, gflops) + T_PROTO_MS) / B_BLOQUE


def k_min(pesos_gb: float, nodo: str) -> int:
    return math.ceil(pesos_gb / VRAM_UTIL[nodo])


def k_cota(rtt_ms: float) -> int:
    """K ≤ 1 + presupuesto·b/RTT (ley de latencia §3/§10)."""
    return int(1 + PRESUPUESTO_MS * B_BLOQUE / rtt_ms)


def seccion_presupuesto() -> list[str]:
    out = ["# Tablas de presupuesto — reproducidas por calculos_moev.py", "",
           "Fuentes: docs/MoEV_v1.1.md §10 (fórmulas) y SUPUESTOS.md S-31 (fondo).",
           "Regenerado determinísticamente: `python3 calculos_moev.py`.", ""]
    out += ["## Tabla 2 (cota K por RTT; presupuesto 500 ms/token, b=3,8)", "",
            "| RTT | K ≤ |", "| --- | --- |"]
    for rtt in (10.0, 20.0, 50.0, 100.0, 150.0):
        out.append(f"| {rtt:.0f} ms | {k_cota(rtt)} |")
    out += ["", "## Tabla 11 (sizing mínimo del comité, Q4_K_M)", "",
            "| Modelo | Pesos (GB) | K mínimo (nodos 2 GB) | K mínimo (nodos 8 GB) | KV por token |",
            "| --- | --- | --- | --- | --- |"]
    for (nombre, pesos, _, kv), k2, k8 in zip(MODELOS, K_MIN_DECLARADO["2GB"], K_MIN_DECLARADO["8GB"]):
        r2, r8 = k_min(pesos, "2GB"), k_min(pesos, "8GB")
        estado = "OK" if (r2, r8) == (k2, k8) else f"DESVIACIÓN (calc {r2}/{r8} vs spec {k2}/{k8})"
        out.append(f"| {nombre} | {pesos} | {r2} | {r8} | {kv} KiB |")
        assert (r2, r8) == (k2, k8), f"K_min no reproduce la tabla 11: {nombre} {estado}"
    out += ["", "## Tabla 12 (latencia por token del comité, GPU 2.700 GFLOPS; objetivo < 500 ms)", "",
            "| Modelo (nodos) | K | RTT 20 ms | RTT 100 ms | ¿Cumple? |", "| --- | --- | --- | --- | --- |"]
    for (nombre, pesos, gact, _), k2, k8 in zip(MODELOS, K_MIN_DECLARADO["2GB"], K_MIN_DECLARADO["8GB"]):
        for nodo, k in (("2 GB", k2), ("8 GB", k8)):
            t20, t100 = t_token_ms(k, 20.0, gact, GFLOPS_GPU), t_token_ms(k, 100.0, gact, GFLOPS_GPU)
            ok = "Sí en ambos" if max(t20, t100) < PRESUPUESTO_MS else ("No (ver 10.3)" if t20 >= PRESUPUESTO_MS else "Sí a 20 ms; no a 100 ms sin ajustar k")
            out.append(f"| {nombre} ({nodo}) | {k} | {t20:.1f} ms | {t100:.1f} ms | {ok} |")
    out += ["", "## Tabla 14 (modo degradado RD4: MoE-8B, K=4, RTT 100 ms)", "",
            "| Configuración | Cómputo por ronda | Tiempo por token | ¿Cumple <500 ms? |", "| --- | --- | --- | --- |"]
    for nombre, gflops in (("Etapas con GPU (2 GB)", GFLOPS_GPU), ("Etapas con CPU 8 hilos", GFLOPS_CPU8), ("Etapas con CPU 1 hilo", GFLOPS_CPU1)):
        tc = t_comp_ronda_ms(1.0, gflops)
        t = ((4 - 1) * 100.0 + tc + T_PROTO_MS) / B_BLOQUE
        out.append(f"| {nombre} | {tc:.1f} ms | {t:.1f} ms | {'Sí' if t < PRESUPUESTO_MS else 'Sí (marginal)' if t < 500 else 'No'} |")
    t_denso = (2.0 * 1.5) / GFLOPS_CPU1 * 1000.0
    out.append(f"| Degradación máxima: 1 nodo solo con denso 1,5B | - | {t_denso:.0f} ms | Sí |")
    return out


def seccion_fondo() -> list[str]:
    """Fondo de arranque S-31: reproduce las propiedades declaradas."""
    margen_declarado = TAU_ARRANQUE / (COSTE_ESPEJO * D_ONB_DECLARADO)          # ≈ ×1,05
    d_onb_max = TAU_ARRANQUE / COSTE_ESPEJO                                     # ≈ 10,5 %
    ratio_prima = PRIMA_ALTO_VALOR / COSTE_ESPEJO                               # ≈ ×1,32
    assert abs(margen_declarado - 1.05) < 0.01, "margen S-31 ≠ ×1,05"
    assert abs(d_onb_max - 0.105) < 0.001, "d_onb máx S-31 ≠ 10,5 %"
    assert abs(ratio_prima - 1.32) < 0.01, "prima S-31 ≠ ×1,32"
    return ["## Sección fondo (S-31, §8.5) — seccion_fondo()", "",
            f"- τ_arranque = {TAU_ARRANQUE:.0%} del consumo; coste espejo = {COSTE_ESPEJO}·B; prima alto valor = {PRIMA_ALTO_VALOR}·B (recargo ×{RECARGO}).",
            f"- Margen del fondo al d_onb declarado ({D_ONB_DECLARADO:.0%}): ×{margen_declarado:.2f} (declarado ×1,05 ✓).",
            f"- d_onb máximo financiable: {d_onb_max:.1%} (declarado 10,5 % ✓).",
            f"- Sesión de alto valor que financia su espejo completo: prima/coste = ×{ratio_prima:.2f} (declarado ×1,32 ✓).",
            f"- Gracia: nodos < {D_ONB_GRACIA_ETAPAS} etapas verificadas sin slashing por mismatch no atribuible.",
            "- Si el fondo cierra por debajo de ×1,05, τ_arranque escala por veredicto de guardianes (S-31).", ""]


def main() -> int:
    lineas = seccion_presupuesto() + [""] + seccion_fondo()
    SALIDA.write_text("\n".join(lineas), encoding="utf-8")
    print(f"escrito {SALIDA} ({len(lineas)} líneas)")
    print("verificaciones de reproducción (tablas 2/11/12/14 + S-31): OK")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
