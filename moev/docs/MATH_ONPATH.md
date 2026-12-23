# MATH_ONPATH.md — Leyes matemáticas on-path de MoEV (Spec v1.0)

Reproducido determinísticamente por `python3 scripts/calc_onpath.py` y en Rust entero en `crates/moev-core/src/planner.rs`.

## 1. Ecuación maestra de decode interactivo

$$T_{\text{token}} = \frac{(K - 1) \cdot \text{RTT} + T_{\text{comp\_ronda}} + T_{\text{proto}}}{b}$$

- `b = 1 + k · α` (`S-6`: `k = 4`, `α = 0.7` → **`b = 3.8`**).
- `T_proto = 4 ms` (`S-2`).
- `B = 500 ms/token` (`S-1`).
- `T_comp_ronda = (k + 1) · 2 · P_active / tasa_efectiva` (`S-3`: GPU `2.700 GFLOPS`, CPU 8 h `30 GFLOPS`, CPU 1 h `7 GFLOPS`).

## 2. Cotas de `K` (memoria vs. latencia)

- **Memoria (`Tabla 11`, `S-4`: `V_u = 1.8 GB` / `7.0 GB`):**
  $$K_{\min} = \left\lceil \frac{W}{0.7 \cdot V_u} \right\rceil$$
- **Latencia estricta (`Tabla 2`):**
  $$K_{\max} = \left\lfloor \frac{B \cdot b - T_{\text{proto}}}{\text{RTT}} \right\rfloor + 1$$

| RTT (ms) | `floor((B·b - T_proto)/RTT) + 1` (estricto) | `ceil(B·b/RTT) + 1` (`tablas_presupuesto_v1.1.md`) |
| --- | --- | --- |
| 10 | **190** | 191 |
| 20 | **95** | 96 |
| 50 | **38** | 39 |
| 100 | **19** | 20 |
| 150 | **13** | 14 (impreso 13 en tabla) |

Nota epistémica: `planner.rs` usa la cota **estricta** (`floor((B·b - T_proto)/RTT) + 1`), garantizando `(K - 1) · RTT + T_proto ≤ B · b`.

## 3. Tabla 12 (GPU `2.700 GFLOPS`, `b = 3.8`, objetivo `< 500 ms`)

| Modelo (perfil) | K | `T_comp_ronda` | RTT 20 ms | RTT 100 ms |
| --- | --- | --- | --- | --- |
| MoE-8B (1B act, 2 GB) | 4 | 3.7 ms | 17.8 ms | 81.0 ms |
| MoE-20B (3B act, 2 GB) | 10 | 11.1 ms | 51.3 ms | 240.8 ms |
| MoE-20B (3B act, 8 GB) | 3 | 11.1 ms | 14.5 ms | 56.6 ms |
| MoE-40B (7B act, 2 GB) | 19 | 25.9 ms | 102.6 ms | 481.6 ms |
| MoE-40B (7B act, 8 GB) | 5 | 25.9 ms | 28.9 ms | 113.1 ms |
| Clase 230B (10B act, 2 GB) | 96 | 37.0 ms | 510.8 ms (>500) | 2510.8 ms (>500) |
| Clase 230B (10B act, 8 GB) | 25 | 37.0 ms | 137.1 ms | 642.4 ms (con `k=6`: ≤500 ms) |

## 4. Tabla 14 — Modo degradado `RD4` (`MoE-8B`, `K = 4`, `RTT = 100 ms`, `b = 3.8`)

| Hardware | `T_comp_ronda` | `T_token` | ¿`< 500 ms`? |
| --- | --- | --- | --- |
| GPU 2 GB (`2.700 GF/s`) | 3.7 ms | 81.0 ms | Sí |
| CPU 8 hilos (`30 GF/s`) | 333.3 ms | 167.7 ms | Sí |
| CPU 1 hilo (`7 GF/s`) | 1428.6 ms | 455.9 ms | Sí (marginal) |
| Degradación máxima (1 nodo denso 1.5B) | — | 429 ms | Sí |

## 5. Contraste empírico real (`INFORME-B9.md`, 2026-12-23)

En enlace físico `100BASE-TX` (`PC 192.168.1.128` ↔ `portatil-lab 192.168.1.50`), `OLMoE-1B-7B-Q4_K_M` con `ggml-rpc-server` (sin speculative decoding, `b = 1.0`, `K = 2`):
- Ping ICMP `100×`: `p50 = 1.0 ms`, `p95 = 20.0 ms`, `máx = 25.0 ms`; TCP connect medio en reposo `10.159 ms`.
- Consenso `HotStuff-2` cross-OS (`ADR-022`): RTT medio de voto `11.78 ms`.
- Carga inicial RPC sobre `100BASE-TX`: `173.42 s`.
- Decode estacionario (`REQ_2..5`): `8.65–10.63 tok/s` (`94–115 ms/tok` sin `b = 3.8`).
