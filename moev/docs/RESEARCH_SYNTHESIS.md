# Síntesis de investigación frontera — MoEV (`iter-42` → `iter-72`)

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
| **drand / Threshold Beacons** | League of Entropy / HotStuff-2 | Beacon no sesgable por un solo líder para auditoría aleatoria y view-sync. | Verificador BLS12-381 RFC 9380 (`drand-verify 0.6`), `DRND1` `kind=7`, pre-filtro `SHA-256` (`iter-70`) y polling opt-in en segundo plano (`iter-72`, 60 s con backoff offline; fallback honesto `single-gateway-blake3-fallback` si `drand_relays` está vacío). |
| **Iroh / libp2p DCUtR** | `quinn` (TLS 1.3), RFC 8445 | Perforación NAT QUIC + fallback relay (`71,7 %` directo / `28,3 %` relay en 2.000 pares simulados). | `moev daemon` sobre `quinn 0.11.12` + `rustls 0.23.48` mTLS Ed25519 X.509 v3 en Rust puro (`PR-J`, endurecido en `PR-N`). Perforación NAT UDP WAN completa pendiente. |

## 5. Brecha honesta hacia producción mundial (`iter-72`)

Lo que **ya existe y pasa tests reales**: núcleo criptográfico y contable
(`TOPLOC TPLC1` con cotas exactas P0, `SubMcuAccumulator`, `AltruisticQuotaPolicy`,
`ADR-023/024/025`, `audit.rs` fail-closed), consenso HotStuff-2 endurecido
(`ADR-021/022`, fixes `v=0 → v=1`, dedup QC, `apply_view_change` local bajo `f=1`),
`moev daemon` unificado sobre QUIC TLS 1.3 mTLS con `DaemonRelay` vinculado a
`peer_id`, DHT con admisión y filtro no-global WHOIS, rotación fractal y RS Cauchy
corregido, gateway OpenAI (`iter-72-final`: persistencia `R-28` + `.hwm`, `drand`
polling opt-in, SSRF `drand_relays`, cap SSE frames vacíos, `--init`), desktop
`egui 0.38.1` (`glow`, **`R-30` cerrado**), `moev-ffi` contra `llama.cpp` real y
LAN física `B-9` en 2 máquinas.

Lo que **sigue pendiente de ingeniería de producción en hardware real**:
1. `iter-58c`: verificación viva `GPU_T4↔GPU_T4` y calibración real `GpuL4`/`GpuA100`.
2. Sustituir el simulador `moev-prefill` y `ggml-rpc` sin auth por pipeline
   cifrado P2P con `ConjFormer`, `ShardReceiptV2`/`SHRD2` en `POST /v1/cluster/receipt`
   y persistencia de consenso en `moev daemon`.
3. Hardware TEE real, soak continuo 24 h multi-host WAN (`R-27`), auditoría
   externa independiente, HSM físico (hoy Sigstore OIDC keyless en `release.yml`)
   y `R-29` (`curve25519-dalek` AVX-512 no compilado).

## Addendum `iter-83` — offload MoE/PLE, voto por vista y economía de verificadores

- **Offload y coste:** KTransformers (SOSP'25) confirma que con expertos en CPU el
  prefill satura cómputo CPU (TTFT ~20 s a 8K en su configuración); MoE-Lightning
  (ASPLOS'25) propone un *Hierarchical Roofline* con techos separados GPU/CPU/RAM/PCIe;
  Apto (arXiv:2611.01859) mide **71 % de error** en el modelo predictivo de HybriMoE
  y recomienda planificación dinámica. Para MoEV: el perfil Qwen4 de dos puntos es
  local; `MUT-L4` debe separar `cpu_effective_tflops` y `ram_bandwidth` y modelar
  reutilización `E[D(B)] = E·(1-(1-k/E)^B)` (en Qwen4 12 GiB el tráfico ingenuo
  387 GB es 65× los 5,95 GB de una pasada). La PLE `--lazy-mode` (llama.cpp PR #27794,
  #137, issue #28355) tiene coste de página material (34,8 µs/gather con readahead,
  130 µs sin él; working set ~10,7 % de la tabla).
- **Consenso:** HotStuff-2 (ePrint 2023/397), DiemBFT v4 y AptosBFT usan **un voto
  por vista/ronda** y locks ordenados por la vista del QC; el guard por altura
  provocó un halt real en NOVAI (4 872 view-changes). `MUT-C1` implementa la regla
  correcta (`ADR-030`); `MUT-C2` (rango del lock) queda pendiente.
- **Verificación y bajos recursos:** OIM (arXiv:2611.01865) propone «earnings as
  collateral» sin stake inicial, auditoría post-hoc con aleatoriedad pública tras el
  recibo, arranque en frío con auditoría intensiva y coste de auditoría constante por
  trabajador/día; FlashProve-Next (arXiv:2611.33741) y Seal-Then-Sample
  (arXiv:2609.27367) estratifican por coste/riesgo pero solo cubren chunks probados;
  Hollow-LLM (arXiv:2607.28884) demuestra que una prueba de inferencia correcta no
  prueba el esfuerzo declarado; VeriSample (arXiv:2612.32467) exige beacon externo
  para la aleatoriedad. TAO/NAO (arXiv:2510.16028) y SamePath (arXiv:2612.11575)
  atacan el no-determinismo entre hardware. Encaje en MoEV: el fondo del 3 %, `AUDC1`
  y `AUCC1` ya existen; `MUT-E1` añade colateral de ganancias, bounty al delator y
  muestreo estratificado; `MUT-V1` cubre tolerancia entre hardware. TEE real, soak
  24 h WAN, auditoría externa y HSM siguen bloqueados fuera de este entorno.

## Addendum `iter-84` — rango del lock, Bonsai en CPU y bootstrap frugal

- **HotStuff-2 y lock:** el pseudocódigo del paper (ePrint 2023/397, «Vote and
  commit») exige que el QC justificante `C_v'(B_{k-1})` esté rankeado **no por
  debajo** del bloque bloqueado y actualiza el lock a `B_{k-1}` con ese QC. La
  implementación de referencia `edgedlt/hotstuff2` (`context.go`) aplica
  `lockedQC == nil || justifyQC.View > lockedQC.View || block.extends(lockedQC.Block)`
  y solo reemplaza el lock si `qc.View() > lockedQC.View()`. DiemBFT
  (`SafetyState.preferred_round`) y AptosBFT (`safety_rules.rs`) imponen que
  la ronda del QC del padre sea `>= preferred_round`. MoEV implementa `MUT-C2`
  con `LockedQC { hash, height, view }` (`ADR-031`); sin `justifyQC` explícito
  en la propuesta, usa la vista del QC que dispara el lock.
- **Ternary-Bonsai 2 9B (PrismML):** ficha oficial
  <https://docs.prismml.com/models/bonsai-2-9b> (~8,95B parámetros de lenguaje,
  32 bloques, atención híbrida 3:1, contexto 262.144 tok, Apache-2.0) y guía
  <https://docs.prismml.com/run/llamacpp>: `Q2_0` (2,56 GB) corre en llama.cpp
  upstream `b11556+`; el soporte Bonsai 2 se fusionó en ggml-org/llama.cpp#29600
  (2026-10-11) y el pin `7de1119` de MoEV es del 2026-12-10. La guía advierte
  que **siempre** hay que pasar `-c` explícito: `-c 0` reserva 262K tokens y
  agota la RAM. Formatos y tamaños: <https://docs.prismml.com/download/formats>.
- **Medición CPU propia (`iter-84`):** con el GGUF de 2.556.640.128 B y sha256
  verificado, llama.cpp avx2 2.89.0 (`-ngl 0`, `-c 2048/4096`) dio 1,94 / ~3,4 /
  5,0–5,55 tok/s decode y 2,25 / 4,2–4,6 / 8,2–9,2 tok/s prefill con 2/4/8
  hilos; working set 2 680–3 048 MiB; carga 4,6–4,7 s. El chat con
  `enable_thinking=false` respondió correcto en 31 tokens y 5,42 s (TTFT 2,82 s
  con 8 hilos); con thinking por defecto y `max_tokens=64` el `content` quedó
  vacío (`finish_reason=length`). La referencia ~6 tok/s solo se aproxima con 8
  hilos; el prefill CPU es el cuello real para contexto largo. Un benchmark
  comunitario con GPU de 6 GB (54,2 tok/s) no es comparable con CPU.
- **Bootstrap frugal:** dos copias del modelo (caché + `models/`) suman
  5,113 GB y no caben en el umbral anterior de 4 GB; `iter-84` usa hardlink,
  exige ≥8 GB libres en caché y repo para `standard` y ≥6 GB para `tiny`, y
  `real-hardware.sh` selecciona el GGUF exacto del perfil con `-c 2048`.
  `B-4` queda **parcial**: falta probar en un portátil real de 4–6 GB y correr
  el gate FFI `BONSAI_FFI_STANDARD_PASS` con el build-static Linux.

## Addendum `iter-85` — OIM, bounty al delator y muestreo estratificado (`MUT-E1`)

- **OIM, earnings as collateral (arXiv:2611.01865 §5,
  <https://arxiv.org/html/2611.01865>):** condición de no rentabilidad
  `p·d·(B+E) ≥ γ·r`; probabilidad mínima `p = ceil(κγ·r/(d(B+E)))`; arranque
  en frío `p_j = min{1, κγ/(d(j+B/r))}` con `E_j = j·r`, primera tarea
  auditada y fianza mínima `B ≥ max(0,γ/d−1)·r`; carga en régimen
  `κγ·86.400/(d·W)` mili-auditorías/día. MoEV fija `γ=1, d=0,9, κ=2,
  W=24 h` (`S-18`) y compara con los 7 días del ejemplo del paper: 2,2222 vs
  0,3175 auditorías/trabajador/día; el arranque exacto con `B=112 mCU` da
  11,63/16,75/21,87 (`W=1 d`) y 15,95/21,08/26,26 (`W=7 d`) para
  `λ=200/2.000/20.000`, frente a la aproximación 12,22/17,34/22,46 y
  16,55/21,66/26,78. Participación (Prop. 2): existe tasa factible si
  `f/d ≤ ε/γ`; con `f=1 %` no hay banda, con `f=0,05 %` hay factor 18× a
  `E=1.000 CU`. Moraleja: el juez debe tener <1 % de falsos positivos.
- **Resolución ppm:** con `λ=20.000/d` y `W=7 d`, `p = 15,9 ppm`; un PRF
  per-mille la redondea a 1‰ (20 auditorías/día vs 0,3175, 63× de
  sobre-auditoría). `iter-85` añade `should_audit_ppm` (`BLAKE3`, sorteo
  `% 1.000.000`) y mantiene `should_audit` per-mille.
- **FlashProve-Next (arXiv:2611.33741, <https://arxiv.org/html/2611.33741v1>)
  y Seal-Then-Sample (arXiv:2609.27367):** la generación es ~5 % del coste y
  un pool plano la diluye a 0 con presupuestos pequeños; la estratificación
  coste/riesgo con mínimo 1 muestra por estrato no vacío evita esa dilución.
  Seal-Then-Sample recuerda que la muestra debe elegirse después del
  compromiso (beacon post-ronda + PRF), como ya hace MoEV.
- **Whistleblower (Proof of Diligence, AFT 2024; Polkadot ~10 %;
  «Whistleblower rewards, false reports, and corporate fraud», EJLE 2021;
  «(Im)possibility of Incentive Design for Challenge-based Blockchain
  Protocols», WTSC26):** pagar por acusar sin riesgo atrae reportes falsos;
  el bounty debe salir de un slash efectivo (`FraudAttributed`), con
  disjunción acusado/auditor/delator y auditor registrado. MoEV usa
  10 % auditor / 10 % delator / 80 % quema (`WHISTLEBLOWER`) sin fondo nuevo;
  `EarningsCollateralLedger` da colateral a quien empieza con 0 CU.
- **Encaje y límites:** `OimAuditParams`, `BountyPolicy`,
  `EarningsCollateralLedger`, `allocate_stratified_samples` y
  `risk_factors_for_value` están en el motor con tests y simulación
  (`SIM_ITER85_PASS`); el gateway solo cablea el riesgo por valor en
  `receipt_audit_decision` y publica la política en `GET /v1/audit/status`.
  Persistencia/liquidación de colateral y bounty, `MUT-L4`, `MUT-V1`, B-4 y
  los bloqueos externos siguen pendientes (`docs/AUDIT_ITER85.md §7`).

## Addendum `iter-86` — colateral `COLS1`, binding de auditor y congelación por desafío (`MUT-E2`)

- **Retirada y ventana de impugnación:** Ethereum EIP-2982
  (<https://eips.ethereum.org/EIPS/eip-2982>) y Launchpad
  (<https://launchpad.ethereum.org/en/withdrawals>) fijan un retardo de retiro
  de ~27,3 h (256 epochs) para que una prueba de slash pueda incluirse antes de
  que el stake salga. «Optimizing Exit Queues for PoS» (arXiv:2406.05124,
  <https://arxiv.org/abs/2406.05124>) muestra que un retardo fijo de 256 epochs
  mantiene el stake slashable al optimizar colas. MoEV mantiene la ventana de
  desafío de 24 h (`S-18`) y cierra el front-run del borde congelando la
  retirada mientras hay un desafío abierto (hasta 24 h adicionales, peor caso
  48 h; el honesto sin disputa libera a las 24 h).
- **Miri y `cfg!(miri)`:** Ralf Jung (2022) y rust-lang/miri#1758
  (<https://github.com/rust-lang/miri/issues/1758>) recomiendan reducir los
  bucles de test bajo Miri, porque interpreta BLAKE3 ~100× más lento. MoEV usa
  `trials = if cfg!(miri) { 200 } else { 10_000 }` (50× menos PRF) con banda
  ±15 % sobre el 50 % esperado; el PRF es determinista y no cambia la lógica de
  producción.
- **Accountability y binding de identidad:** IA-CCF (USENIX NSDI 2022,
  <https://www.usenix.org/conference/nsdi22/presentation/ramezani>) firma y
  registra mensajes y gestiona claves por participante; sin ligar
  `auditor_node_id` a su clave registrada, un tercero puede bloquear el dedup
  del auditor real. Accountable Bulletin Boards (ePrint 2023/1869,
  <https://eprint.iacr.org/2023/1869>) exige evidencia criptográfica
  verificable que identifique al culpable: respalda exigir desafío conocido,
  firma de auditor registrado y persistir `COLS1` (112 B) con reparto exacto.
- **Encaje y límites:** `iter-86` implementa `registered_auditor_matches` antes
  de `seen_verdicts`, `FraudAttributed` con desafío conocido, slash 100 %
  10/10/80 (10/0/90 sin delator real), replay ordenado `CLCR1`/`COLS1`, dedup
  por `challenge_id`, congelación por desafío y TTL de 24 h; simulación
  `scripts/sim_iter86_collateral_wiring.py` (`SIM_ITER86_PASS`). Límites:
  desafíos en memoria, auditor registrado sin quórum de slash, delator
  autodeclarado, crash `AUDV1`→`COLS1` y ausencia de retiro de bounties
  (`docs/AUDIT_ITER86.md §7`, `ADR-033`). `MUT-L4`, `MUT-V1`, B-4 y bloqueos
  externos siguen pendientes.

## Addendum `iter-87` — persistencia `AUCH1`, evidencia durable y borde estricto

- **Retirada y ventana de impugnación:** EIP-2982
  (<https://eips.ethereum.org/EIPS/eip-2982>) justifica las ~27 h de espera
  tras la cola de salida para que «si un validador se comportó mal haya tiempo
  de detectarlo y slashearlo incluso si la cola está casi vacía», además de
  dar tiempo a desafíos de proof-of-custody; Launchpad
  (<https://launchpad.ethereum.org/en/withdrawals>) concreta 256 epochs
  (~27,3 h) y arXiv:2406.05124 formaliza que retirar rápido sin retardo rompe
  la accountability. En Optimism fault proofs
  (<https://github.com/ethereum-optimism/optimism/blob/develop/docs/public-docs/op-stack/fault-proofs/reference.mdx>)
  el `challengePeriodSeconds` (24 h en `PreimageOracle`) está separado de
  `proofMaturityDelaySeconds` (7 d) y `withdrawalDelaySeconds` (3.5 d); BoLD
  (<https://docs.arbitrum.io/how-arbitrum-works/bold/bold-technical-deep-dive>)
  garantiza resolución en ventana fija. Lección para MoEV: la ventana de
  desafío es inclusiva en su borde (`FraudWindow::can_challenge`), así que la
  liberación debe ser estricta (`now > ts + 24 h`) tanto en colateral como en
  fianza; en el borde aún se puede desafiar y no se libera.
- **Acknowledgment point y durabilidad:** «The Acknowledgment Point Is the
  System» (arXiv:2608.17176, <https://arxiv.org/abs/2608.17176>, v2
  2026-10-05) muestra que reconocer una decisión antes de una escritura durable
  no garantiza que la evidencia sobreviva a un crash; su recibo declara si la
  frontera de sincronización se completó. Mide 27 193 req/s buffered (141,9 µs)
  frente a ~242 req/s con full sync (16,0 ms) en Apple M4, 4 hilos y prompts
  de 2 KiB: es un trade-off real, no gratis. MoEV persiste `AUCH1` (205 B
  firmados) con `SessionLog::append` (`sync_all`) antes del ACK y de insertar
  en memoria; el coste aplica solo a desafíos, evento raro, y la respuesta
  declara `challenge_persisted`, `persisted_kind = 15` y `seen_at`. No se midió
  latencia local ni el recibo está firmado por el gateway.
- **Dual-write:** «Machine-Checked Dual-Write Recovery from a Commit Log»
  (arXiv:2608.00501, <https://arxiv.org/abs/2608.00501>) prueba la cota de
  información: con el mismo estado durable del origen y distinto registro de
  aceptación del sink, cualquier recuperación solo-origen duplica o pierde. Por
  eso el crash `AUDV1`→`COLS1` sigue declarado como límite: falta leer
  `COLS1` o usar outbox/reconcile. Para `AUCH1` no hay dual-write si el proceso
  cae tras el append y antes del alta en memoria: el reinicio lo hidrata.
- **Accountability y memoria persistida:** Accountable Bulletin Boards (Graf,
  Küsters, Rausch et al., ePrint 2023/1869, IEEE CSF 2024,
  <https://eprint.iacr.org/2023/1869>) define el bulletin board como canal de
  broadcast con memoria y exige evidencia verificable; `Fabric* BB` es el
  primer BB accountable probado en UC sin componentes confiables. IA-CCF
  (USENIX NSDI 2022, arXiv:2105.13116,
  <https://www.usenix.org/conference/nsdi22/presentation/shamis>) firma y
  registra mensajes y gestiona claves por participante con un sub-ledger de
  gobernanza. En MoEV el gateway sigue siendo operador confiable (no es un BB
  distribuido), pero `AUCH1` guarda pubkey + firma Ed25519 del retador para que
  el replay sea verificable; el sub-ledger/rotación de claves queda pendiente.
  RocksDB (<https://rocksdb.org/blog/2022/10/05/lost-buffered-write-recovery.html>)
  recuerda verificar recuperación sin huecos perdiendo escrituras buffered; el
  test de inyección de crash/torn-write de `AUCH1` queda como siguiente paso.
- **Encaje y límites:** `iter-87` implementa `AUCH1` (`kind = 15`), hidratación
  fresca, frescura en veredicto/freeze/certificado, liberación estricta en
  colateral y fianza, observabilidad y simulación `SIM_ITER87_PASS`. Siguen
  abiertos: desafíos sintéticos de `/v1/audit/work` no persistidos, `SessionLog`
  CRC-32 no tamper-proof, auditor sin quórum de slash, delator autodeclarado,
  crash `AUDV1`→`COLS1`, sin retiro de colateral/bounties, `MUT-L4`, `MUT-V1`,
  B-4 y bloqueos externos (`docs/AUDIT_ITER87.md §7`, `ADR-034`).

## Addendum `iter-88` — recovery del dual-write `AUDV1`→`COLS1`

- **Dual-write y límite de recuperación:** arXiv:2608.00501 (Andreakis, 2026,
  <https://arxiv.org/abs/2608.00501>) muestra que con el mismo estado durable
  del origen y distinto sink la recuperación solo-origen no decide si el
  efecto se aplicó; lee el sink o registra una intención en el mismo commit.
  `iter-88` lee `COLS1` como evidencia del sink y, si falta, re-ejecuta el
  efecto desde `AUDV1` de forma idempotente (redo).
- **Transactional Outbox** (C. Richardson, microservices.io,
  <https://microservices.io/patterns/data/transactional-outbox.html>):
  escribir la intención del efecto en la misma transacción local que el
  evento de negocio y aplicar el efecto con un relay idempotente. En MoEV un
  `kind` de outbox con el importe cotizado en el veredicto eliminaría la
  re-cotización del recovery (limitación declarada en `AUDIT_ITER88.md §7`).
- **Idempotent Consumer** (microservices.io,
  <https://microservices.io/patterns/messaging/idempotent-consumer.html>):
  deduplicar por `challenge_id` persistido evita doble slash al reintentar el
  recovery; el segundo reinicio del E2E lo verifica.
- **ARIES** (Mohan, Haderle, Lindsay, Pirahesh, Schwarz, ACM TODS 17(1),
  1992, DOI `10.1145/128765.128770`): análisis, redo y undo sobre WAL con
  operaciones redo idempotentes. El recovery de `iter-88` es un redo
  idempotente al arranque; `SessionLog` con CRC-32 es el WAL local.
- **RocksDB crash-recovery**
  (<https://rocksdb.org/blog/2022/10/05/lost-buffered-write-recovery.html>):
  probar la recuperación perdiendo escrituras buffered en cada punto del
  pipeline. MoEV aún no hace inyección de crash/torn-write; el E2E simula el
  crash omitiendo `COLS1` y reiniciando con el mismo log.
- **Optimism/Arbitrum:** la resolución de disputas separa ventana de desafío,
  madurez y retiro; el coste de liquidez protege la evidencia frente a
  crashes y colas. `iter-88` cierra el hueco de crash del slash; el freeze
  por desafío y la frescura TTL de `iter-87` se conservan.
- **Límites:** re-cotización al reinicio (sin outbox), desafío sintético sin
  `AUCH1` (10/0/90), `SessionLog` CRC-32 no tamper-proof, auditor sin quórum
  de slash, delator autodeclarado, sin retiro de colateral/bounties, `MUT-L4`,
  `MUT-V1`, B-4 y bloqueos externos (`docs/AUDIT_ITER88.md §7`, `ADR-035`).
