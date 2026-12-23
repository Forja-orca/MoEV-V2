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

## 4. Investigación frontera 2025–2026 (`iter-63`–`iter-65`)

| Paper / Sistema | Referencia | Aportación verificada | Estado en MoEV |
|---|---|---|---|
| **TOPLOC** | `arXiv:2501.16007` (2025) | Compromiso polinómico compacto sobre activaciones (258 B vs 262.144 B, `1.016×`). | Implementado en `moev-core::toploc` (`PR #29`) y simulado en `scripts/simulate_untrusted_world.py`. |
| **VeriLLM** | `arXiv:2509.24257` (2025) | Muestreo probabilístico en *batch prefill* (ratio carga pesos `0,20 %` en 512 tok). | Integrado en el modelo de auditoría adaptativa `moev-core::audit` (`PR #26/#29`). |
| **DISCO** | KAIST (oct 2026) | Transmisión índice+escalar para verificación especulativa (32 B vs 1,21 MB en `V=151.936`). | Cuantificado en `scripts/simulate_untrusted_world.py`; transporte especulativo multi-host pendiente. |
| **Hidden No More / ADMI / ConjFormer** | ICML 2025 (`arXiv:2507.16372`), jun 2026 (`arXiv:2606.16461`) | Inversión de activaciones en inferencia dividida; defensa por transformaciones ortogonales/privacidad honesta. | `ADR-025` (`TierA` fail-closed sin TEE; `TierB` honesto con divulgación explícita). `ConjFormer` pendiente. |
| **drand / Threshold Beacons** | League of Entropy / HotStuff-2 | Beacon no sesgable por un solo líder para auditoría aleatoria y view-sync. | Hoy `beacon_scope = "single-gateway-blake3-demo"`; beacon multi-parte `drand` pendiente. |
| **Iroh / libp2p DCUtR** | `quinn` (TLS 1.3), RFC 8445 | Perforación NAT QUIC + fallback relay (`71,7 %` directo / `28,3 %` relay en 2.000 pares simulados). | `rustls 0.23.48` + `quinn 0.11.12` presentes en `Cargo.lock`; transporte P2P completo pendiente (falta `rcgen`). |

## 5. Brecha honesta hacia producción mundial

Lo que **ya existe y pasa tests reales**: núcleo criptográfico y contable
(`TOPLOC`, `SubMcuAccumulator`, `AltruisticQuotaPolicy`, `ADR-023/024/025`),
consenso HotStuff-2 endurecido (`ADR-021/022`, fix P0 `v=0 → v=1`), DHT con
admisión y validación IP en respuesta WHOIS, relay con firma E2E Ed25519
(`MOEV-RELAY-CHUNK-1`), rotación fractal y RS Cauchy corregido, gateway OpenAI
endurecido (`iter-65-hardened`: `nosniff`/`no-store`, allowlist auditoría,
`tee_attested: false` estructural, IMDS extendido, semáforo compartido), desktop
`egui`, `moev-ffi` contra `llama.cpp` real y LAN física `B-9` en 2 máquinas.

Lo que **sigue pendiente de ingeniería de producción en hardware real**:
1. `iter-58c`: verificación viva `GPU_T4↔GPU_T4` y calibración real `GpuL4`/`GpuA100`.
2. Sustituir el simulador `moev-prefill` y `ggml-rpc` sin auth por pipeline
   cifrado P2P (QUIC TLS 1.3 + `rcgen` / mTLS + `ConjFormer` + receipts por shard).
3. Cablear en runtime `consensus`/`dht`/`net`/`relay`/`agent` dentro de `moev-node`.
4. Beacon multi-parte `drand`, hardware TEE real, soak continuo 24 h (`R-27`) y
   migración `egui 0.29 → 0.38` (`R-30`, PR #7).
