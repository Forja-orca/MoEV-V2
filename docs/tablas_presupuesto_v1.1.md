# Tablas de presupuesto — reproducidas por calculos_moev.py

Fuentes: docs/MoEV_v1.1.md §10 (fórmulas) y SUPUESTOS.md S-31 (fondo).
Regenerado determinísticamente: `python3 calculos_moev.py`.

## Tabla 2 (cota K por RTT; presupuesto 500 ms/token, b=3,8)

| RTT | K ≤ |
| --- | --- |
| 10 ms | 191 |
| 20 ms | 96 |
| 50 ms | 39 |
| 100 ms | 20 |
| 150 ms | 13 |

## Tabla 11 (sizing mínimo del comité, Q4_K_M)

| Modelo | Pesos (GB) | K mínimo (nodos 2 GB) | K mínimo (nodos 8 GB) | KV por token |
| --- | --- | --- | --- | --- |
| MoE-8B (1B activos) | 4.7 | 4 | 1 | 128 KiB |
| MoE-20B (3B activos) | 11.5 | 10 | 3 | 192 KiB |
| MoE-40B (7B activos) | 23.0 | 19 | 5 | 192 KiB |
| Clase 230B (10B activos) | 120.0 | 96 | 25 | 248 KiB |

## Tabla 12 (latencia por token del comité, GPU 2.700 GFLOPS; objetivo < 500 ms)

| Modelo (nodos) | K | RTT 20 ms | RTT 100 ms | ¿Cumple? |
| --- | --- | --- | --- | --- |
| MoE-8B (1B activos) (2 GB) | 4 | 17.8 ms | 81.0 ms | Sí en ambos |
| MoE-8B (1B activos) (8 GB) | 1 | 2.0 ms | 2.0 ms | Sí en ambos |
| MoE-20B (3B activos) (2 GB) | 10 | 51.3 ms | 240.8 ms | Sí en ambos |
| MoE-20B (3B activos) (8 GB) | 3 | 14.5 ms | 56.6 ms | Sí en ambos |
| MoE-40B (7B activos) (2 GB) | 19 | 102.6 ms | 481.6 ms | Sí en ambos |
| MoE-40B (7B activos) (8 GB) | 5 | 28.9 ms | 113.1 ms | Sí en ambos |
| Clase 230B (10B activos) (2 GB) | 96 | 510.8 ms | 2510.8 ms | No (ver 10.3) |
| Clase 230B (10B activos) (8 GB) | 25 | 137.1 ms | 642.4 ms | Sí a 20 ms; no a 100 ms sin ajustar k |

## Tabla 14 (modo degradado RD4: MoE-8B, K=4, RTT 100 ms)

| Configuración | Cómputo por ronda | Tiempo por token | ¿Cumple <500 ms? |
| --- | --- | --- | --- |
| Etapas con GPU (2 GB) | 3.7 ms | 81.0 ms | Sí |
| Etapas con CPU 8 hilos | 333.3 ms | 167.7 ms | Sí |
| Etapas con CPU 1 hilo | 1428.6 ms | 455.9 ms | Sí |
| Degradación máxima: 1 nodo solo con denso 1,5B | - | 429 ms | Sí |

## Sección fondo (S-31, §8.5) — seccion_fondo()

- τ_arranque = 2% del consumo; coste espejo = 0.19·B; prima alto valor = 0.25·B (recargo ×1.25).
- Margen del fondo al d_onb declarado (10%): ×1.05 (declarado ×1,05 ✓).
- d_onb máximo financiable: 10.5% (declarado 10,5 % ✓).
- Sesión de alto valor que financia su espejo completo: prima/coste = ×1.32 (declarado ×1,32 ✓).
- Gracia: nodos < 50 etapas verificadas sin slashing por mismatch no atribuible.
- Si el fondo cierra por debajo de ×1,05, τ_arranque escala por veredicto de guardianes (S-31).
