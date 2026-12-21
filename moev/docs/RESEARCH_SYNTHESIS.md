# Síntesis de investigación frontera — MoEV (iter-42)

Resumen técnico de las fuentes primarias que sustentan la arquitectura de MoEV y
la ruta hacia producción real sobre hardware heterogéneo reciclado.

## 1. Inferencia LLM distribuida en hardware heterogéneo

| Sistema / Paper | Referencia | Qué aporta | Cómo lo usa o difiere MoEV |
|---|---|---|---|
| **prima.cpp** | arXiv:2504.08791 (`Lizonghang/prima.cpp`, 2025; ICLR 2026) | *Pipelined-Ring Parallelism* (PRP) + planificador **Halda** (asignación heterogénea NP-hard de capas CPU/GPU en clusters domésticos Wi-Fi/baja RAM, <10% presión RAM). | Referencia directa para evolucionar el ejecutor de MoEV desde `llama.cpp` RPC puro hacia un pipeline real en hardware reciclado. |
| **llama.cpp RPC** | `ggml-org/llama.cpp` (`tools/rpc/README.md`) | Pooling de memoria (RAM/VRAM) entre máquinas vía `rpc-server` (puerto 50052). | Usado como backend distribuido inmediato (`scripts/cluster_llama_rpc.py`). Advertencia de seguridad: `ggml-rpc` no trae auth nativa → requiere VLAN/WireGuard. |
| **Petals** | Borzunov et al., NeurIPS 2023 (arXiv:2209.01188) | Inferencia colaborativa por bloques + reconstrucción de KV tras fallo de un peer. | Base del esquema de recuperación KV (§6.3 del spec original). |
| **Parallax** | Tong et al. (arXiv:2509.26182) | Selección de pipeline por petición en entornos descentralizados con memoria/BW heterogéneos. | Referencia de colocación de slabs. |
| **DistServe** | Zhong et al., OSDI 2024 (arXiv:2401.09670) | Desagregación *prefill* vs *decode* para optimizar goodput. | Arquitectura base de `moev-prefill` off-path frente al comité de decode. |
| **Ring Attention** | Liu et al. (arXiv:2310.01889) | Atención de contexto largo en anillo; volumen por nodo `(GG−1)×kv_propio`. | Modelado en `moev-prefill/src/ring.rs`; falta aún kernel GPU/RPC real. |
| **SplitZip / KIVI** | arXiv:2605.01708 / arXiv:2402.02750 | Compresión lossless KV y cuantización 2-bit KV (coste de calidad documentado). | `splitzip4` modelado; 2-bit excluido del criterio por honestidad. |
| **DASD** | Patel et al., IEEE 2026 | Decodificación especulativa adaptativa distribuida (2,6–2,8×). | Base teórica del factor `b = 1 + k·α` en `calculos_moev.py`. |

## 2. Consenso bizantino (BFT)

| Paper | Referencia | Hallazgo clave | Impacto en MoEV |
|---|---|---|---|
| **HotStuff** | Yin et al., PODC/CCS 2019 (arXiv:1803.05069) | View-change lineal y pipelining; **3-chain** para seguridad + responsividad optimista. | Arquitectura base de `moev-consensus`. |
| **HotStuff-2** | Malkhi & Nayak, Cryptology ePrint 2023/397 | Demuestra que **two-chain** basta con responsividad optimista mediante fase de *handover* que arrastra `high_qc`. | Ruta de migración recomendada desde el **one-chain** actual (`ADR-020`) hacia seguridad estándar sin sacrificar responsividad. |

*Nota iter-42*: en `moev-consensus/src/lib.rs` se corrigió un bug real de
*liveness* bizantina (`pending` indexado por `(height, block)` en lugar de solo
`height`) y se reforzó `on_proposal` caminando ancestros hasta `qc.height`.

## 3. Balanceo, justicia, continuidad y durabilidad (rotación fractal)

| Teorema | Referencia | Propiedad garantizada | Implementación en MoEV |
|---|---|---|---|
| **Power of Two Choices** | Mitzenmacher (2001); Vöcking (FOCS 2007) | Carga máx `O(ln ln n / ln d)` en vez de `ln n / ln ln n`. | `moev-core/src/rotation/two_choices.rs` |
| **Deficit Round Robin (WDRR)** | Shreedhar & Varghese, SIGCOMM 1995 | `|S_i/w_i − S_j/w_j| ≤ 2q` independiente de `N` (dentro del dominio both-backlogged). | `moev-core/src/rotation/fair.rs` (enteros exactos) |
| **Colas M/M/1 y M/G/1** | Little (1961); Pollaczek–Khinchine; Kingman (1961) | Límite de espera y admisión `ρ_max`. | `scripts/rotation_model.py` (cota conservadora M/M/1) |
| **Reed–Solomon Cauchy** | Cauchy MDS sobre GF(2⁸) (polinomio `0x11D`) | Cualquier `k` de `n = k + r` shards reconstruyen para todo `k + r ≤ 255`. | `moev-core/src/rotation/erasure.rs` (fix iter-42: `y = r + j`, habilita `RS(30,10)`) |
| **Kademlia DHT** | Maymounkov & Mazières (2002) | Enrutamiento XOR `O(log N)` con k-buckets. | `moev-dht` + PoW + cap por ASN |

## 4. Brecha honesta hacia producción mundial

Lo que **ya existe y pasa tests reales**: núcleo criptográfico y contable, consenso
BFT (con fix bizantino iter-42), DHT con admisión, rotación fractal y RS Cauchy
corregido, gateway OpenAI con cuota `SessionLog` CRC32 y SSE, desktop `egui` con
ViewModels, `moev-ffi` contra `llama.cpp` real (Qwen2.5-0.5B bit-a-bit en Windows
y sandbox).

Lo que **sigue pendiente de ingeniería de producción en hardware real**:
1. Ejecutar y pinear los 3 modelos MoE Apache-2.0 (`olmoe-7b`, `gpt-oss-20b`,
   `qwen3-30b-a3b`) sobre 2+ máquinas físicas en LAN/WAN real.
2. Sustituir el simulador `moev-prefill` por un backend de pipeline real
   (`prima.cpp` PRP o `llama.cpp` RPC sobre WireGuard) con receipts por tramo.
3. Migrar `moev-consensus` de one-chain (`ADR-020`) a **two-chain HotStuff-2**.
4. Attestación de identidad/ASN resistente a Sybil (hoy ASN auto-declarado,
   documentado en `SILENCIO.md`).
