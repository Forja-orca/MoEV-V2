# AUDIT_ITER83.md — perfil Qwen4 calibrado, voto por vista y relectura/investigación profunda

- **Base:** `main` en `c6b3168` (PR #57, docs de `iter-82`; PR #56 `808d171`, CI
  `51512716092` 6/6).
- **Entrada:** instrucción del operador: recalibrar el perfil de coste para Qwen4
  con las mediciones reales de 24 GiB y 12 GiB y añadir tests que reproduzcan el
  TTFT medido sin romper Plan A/Plan B de `iter-81`; después, relectura fresca de
  todo el proyecto, investigación profunda de papers/comunidad, plan de
  mutaciones, simulaciones matemáticas/físicas, evolución de ingeniería, revisión
  total, batería de tests, optimizaciones y entrega lista para producción y mundo
  no confiable para personas sin recursos.
- **Resultado:** `MUT-L3` (perfil `qwen4_iter82_node` + selección por arquitectura
  + tests), `MUT-C1` (voto por vista y rango de QC `(altura, vista)` en HotStuff-2),
  `as_str()` robusto, relectura completa, investigación con fuentes primarias,
  plan de mutaciones, simulación `sim_iter83_cost_profile.py`, documentación de
  hardware/operador/B-6/supuestos actualizada y límites externos declarados.

## 1. Relectura fresca (errores y posibles mejoras)

| # | Hallazgo | Archivo / referencia | Severidad | Estado en `iter-83` |
| --- | --- | --- | --- | --- |
| 1 | `CostProfile::as_str` comparaba solo `gpu_effective_tflops_milli == 4_786`: un perfil con otra RAM se etiquetaba `qwen4_iter82` | `crates/moev-core/src/placement.rs` | P2 | **Corregido**: compara todos los campos; otro perfil es `custom`; test |
| 2 | `docs/HARDWARE_REQUIREMENTS.md` fila `high`: «16-32 GB + 2-4 GB VRAM, 12-15 GB disco, ~24-28 tok/s» no corresponde a lo medido (`Q3_K_XL` + ngram `Q8_0` = 40,53 GB, 19 GB VRAM a 24 GiB, 6–37 tok/s; 12 GiB con 17 capas CPU) | `docs/HARDWARE_REQUIREMENTS.md` | P1 documental | **Corregido** con tabla medida y nota de que IQ2_S sigue PIN_PENDING |
| 3 | `docs/OPERATOR_GUIDE.md` fila `high` y `§7ter` no mencionaban `cost_profile` ni el perfil Qwen4; el «24-28 tok/s» era referencia sin medición | `docs/OPERATOR_GUIDE.md` | P1 documental | **Corregido** |
| 4 | `BLOQUEOS_EXTERNOS.md` B-6 decía «la parte 2 del IQ2_S sigue ausente» sin distinguir que la tabla n-gram es el fichero 2/2 compartido y ya se midió Q3_K_XL+ngram; IQ2_S sigue sin pin | `BLOQUEOS_EXTERNOS.md` | P2 documental | **Actualizado** sin borrar historia |
| 5 | `SUPUESTOS.md` S-77 («Qwen4 sigue sin medición») y S-84 («TTFT no transferible») quedaban obsoletos al añadir el perfil calibrado | `SUPUESTOS.md` | P2 | **Corregido**: S-77 marcado superado; nuevos S-85..S-87 |
| 6 | Consenso: `voted` por altura rechazaba cualquier bloque distinto en vista superior (`vote.block != prev_block`) y el voto local por altura bloqueaba el bloque nuevo del líder tras un view-change sin QC → halt de liveness si >f réplicas votaron la ronda fallida | `crates/moev-consensus/src/lib.rs` | **P0 liveness** | **Corregido** (`MUT-C1`, ADR-030) |
| 7 | `high_qc` se actualizaba solo por altura: un QC de vista mayor a la misma altura no reemplazaba al anterior | `crates/moev-consensus/src/lib.rs` | P1 | **Corregido**: `adopt_high_qc` por rango `(altura, vista)` |
| 8 | `locked` sigue por `(hash, altura)` sin vista del QC que lo fijó; con QCs conflictivos a la misma altura y padres distintos puede rechazar la cadena del QC de vista mayor | `crates/moev-consensus/src/lib.rs` | P2 liveness | **Planeado** `MUT-C2` |
| 9 | El modelo de coste agrupa CPU+RAM en `ram_bandwidth` y usa tráfico ingenuo `tokens·k/E`; en Qwen4 12 GiB eso sobrecuenta 65× los bytes de una pasada y llama «RAM» a lo que la cota física sugiere CPU (~204 GFLOP/s efectivos) | `crates/moev-core/src/placement.rs`, `docs/ADR-029` | P1 de modelo | **Documentado y simulado**; `MUT-L4` planeado (requiere más mediciones) |
| 10 | La tabla PLE en SSD no entra en el TTFT; el pesimista de filas únicas en 2081 tokens con fallo de página es 1 159 ms (39 % del TTFT) con readahead y 4 329 ms sin él: material | `scripts/sim_iter83_cost_profile.py`, literatura llama.cpp | P1 de modelo | **Cuantificado**; pendiente medir caché fría/caliente (`MUT-L4`) |
| 11 | `fits_vram_with_baseline=false` a 12 GiB aunque el servidor cupo (12 310 MiB totales; plan 13 625): el baseline G2 más el plan por bytes es conservador | `crates/moev-core/src/placement.rs`, `evidence/iter82-qwen4-real.log` | P2 | **Documentado** como cota conservadora |
| 12 | El plan cuenta MTP `blk.40` (7,15 MB) aunque `llama-server` lo ignora con 31 avisos; efecto despreciable en presupuesto, pero es deuda de fidelidad | `evidence/iter82-qwen4-real.log` | P3 | **Documentado** |
| 13 | Economía de contribuyentes sin recursos: falta mecanismo explícito de «ganancias como colateral», auditoría de arranque intensiva y recompensa al delator | `moev-core::credit`, `docs/ADR-027` | P2 económica | **Plan `MUT-E1`** (no implementado en este corte) |
| 14 | Límites externos ya declarados: TEE real, soak 24 h multi-host WAN, auditoría externa, HSM físico, pipeline P2P cifrado y hardware multi-máquina | `docs/RESEARCH_SYNTHESIS.md §5`, `RIESGOS.md` | bloqueo externo | **Sin cambio**; honestidad mantenida |

## 2. Investigación en profundidad (papers, literatura y comunidad)

### 2.1 Offload de expertos MoE, coste de CPU/RAM y PLE en SSD

- **KTransformers (SOSP'25)** — expertos en CPU con kernels AMX y *Expert
  Deferral*: 4,62–19,74× prefill y 1,25–4,09× decode frente a sistemas previos
  (DeepSeek-V3/R1 Q4 en 14 GB VRAM + 382 GB DRAM). Confirma que con expertos en
  CPU el prefill satura cómputo CPU y es el contribuyente principal al TTFT
  (OSDI'26 cita ~20 s a 8K, ~40 s a 16K en KTransformers). Fuente:
  <https://dl.acm.org/doi/10.1145/3731569.3764843>,
  <https://www.usenix.org/system/files/osdi26-wang-wenxin.pdf>.
- **MoE-Lightning (ASPLOS'25)** — *Hierarchical Roofline Model* con techos por
  nivel (GPU/CPU/RAM/PCIe) y búsqueda de colocación: 10,3× sobre offload en T4
  16 GB. Aplicable a `MUT-L4`: modelar por separado `cpu_effective_tflops` y
  `ram_bandwidth`, no una tasa única. <https://arxiv.org/abs/2411.11217>.
- **Fiddler (ICLR'25)** — modelo de coste online por experto CPU/GPU; 1,26×
  batch 1 y 1,30× prefill largo. <https://proceedings.iclr.cc/paper_files/paper/2025/file/8cd1ce03ea58b3d7dfd809e4d42f08ea-Paper-Conference.pdf>.
- **Apto (arXiv:2611.01859, nov-2026)** — cautela empírica: el modelo
  predictivo de HybriMoE tiene **71 % de error absoluto relativo** en
  Qwen3-30B-A3B con batch 4; apuesta por *work-claiming* dinámico. Refuerza que
  el perfil Qwen4 es una calibración local de dos puntos, no una ley universal.
  <https://arxiv.org/html/2611.01859v1>.
- **Reutilización de expertos en lote** — `E[D(B)] = E·(1-(1-k/E)^B)`: para
  E=256, k=8, a B=1 se cargan 8; B=32 ~163; B=512 ~256. SGLang *Paged Experts*
  (blog 2026-12-02) y llama.cpp `docs/moe-cache.md` / PR #27861 muestran que la
  concentración real por capa hace que una caché LRU pequeña acierte 81–98 %;
  ignorar la reutilización multiplica el tráfico físico. En Qwen4 2081 tokens,
  el tráfico ingenuo 387,18 GB es 65,03× los 5,95 GB de una pasada.
  <https://www.lmsys.org/blog/2026-12-02-paged-experts>,
  <https://github.com/ggml-org/llama.cpp/blob/master/docs/moe-cache.md>.
- **PLE / lazy-load en llama.cpp** — PR #27794 (`--tensor-read-lazy`/
  `--lazy-mode`), issue #28355 (la tabla de 27 GiB se vuelve disco; prefill cae
  de 2400 a 1000 t/s si otro modelo evacúa la caché de páginas), PR #137
  (microbenchmark: 34,8 µs/gather con readahead, 130 µs con `MADV_RANDOM`,
  working set converge a ~10,7 % de 26,8 GiB), PR #29599 (prefetch `MADVISE`
  recupera pp512 de 6426 a 12158 t/s), `--ple`/`--shard` (README del servidor).
  Conclusión práctica: la PLE es un problema de latencia de páginas a prompts
  cortos y de banda a prompts muy largos; medir caché fría/caliente antes de
  prometer TTFT. <https://github.com/ggml-org/llama.cpp/pull/27794>,
  <https://github.com/ggml-org/llama.cpp/issues/28355>,
  <https://github.com/ggml-org/llama.cpp/pull/137>.
- **Capas híbridas (DeltaNet + atención)** — Qwen3-Next-80B: 36 DeltaNet + 12
  atención (KV 24 KiB/token, 6 GiB a 256K); Qwen4 tiene 41 bloques con KV
  20 480 B/token. El estado recurrente fijo y el reparto de capas cambian el
  presupuesto de VRAM/cómputo; el modelo actual no los separa.
  <https://qwen.ai/blog?id=e34c4305036ce60d55a0791b170337c2b51d>.

### 2.2 Consenso BFT: regla correcta de voto entre vistas

- **HotStuff-2** (Malkhi & Nayak, ePrint 2023/397): el lock se ordena por la
  **vista en que se certificó** el bloque; la regla de voto es «primer
  propuesta válida en la vista v» con `C_v'(B_{k-1})` de rango ≥ lock; el
  pacemaker impulsa **un voto por vista**, no una prohibición por altura.
  <https://eprint.iacr.org/2023/397.pdf>.
- **DiemBFT v4 / AptosBFT**: `SafetyState { preferred_round, last_vote_round }`;
  solo se vota si `round > last_voted_round` y el QC del padre tiene ronda ≥
  `preferred_round`; los votos se agrupan por ronda. Nada de mapas por altura.
  <https://developers.diem.com/papers/diem-consensus-state-machine-replication-in-the-diem-blockchain/2021-08-17.pdf>,
  <https://github.com/aptos-labs/aptos-core/blob/main/consensus/README.md>.
- **Incidencia real de la comunidad** (NOVAI, Rust/HotStuff encadenado): un
  `voted_at_height` por altura provocó 4 872 cambios de vista en una altura y
  halt; la corrección fue borrar el guard por altura y quedarse con el check
  por ronda/vista. <https://dev.to/0xdevc/the-bug-behind-the-bug-anatomy-of-a-three-layer-consensus-halt-32n5>.
- **Aplicación:** `MUT-C1` implementa exactamente esa corrección; `MUT-C2`
  (rango del lock) queda planificado.

### 2.3 Inferencia verificable, contribuyentes sin recursos y mundo no confiable

- **OIM (Open Inference Market, arXiv:2611.01865)** — diseño más directamente
  aplicable a voluntarios sin capital: sobre firmado (digest de pesos, runtime,
  tokenizer, parámetros) → recibo → auditoría post-hoc sorteada tras publicar
  la aleatoriedad → ventana de desafío → liquidación; **«earnings as
  collateral»** (se pierden ganancias pendientes, sin stake inicial), auditoría
  de coste constante por trabajador/día, identidades nuevas con arranque en frío
  y bond mínimo, y el equilibrio depende de la razón falso-positivo/detección
  del juez. <https://arxiv.org/html/2611.01865>.
  Encaja con `AUDC1`/`AUCC1`/fondo del 3 % de MoEV; faltan colateral de
  ganancias, bounty al delator y muestra estratificada por coste/riesgo.
- **Verificación de inferencia:** TopLoc (ICML'25, hash de activaciones;
  <https://arxiv.org/abs/2501.16007>), VeriLLM (~1 % del coste;
  <https://arxiv.org/abs/2509.24257>), zkLLM (CCS'24; <https://arxiv.org/abs/2404.16109>),
  **Seal-Then-Sample** (compromiso antes del desafío; cobertura solo de chunks
  probados, ~1,9 % con chunk malo fijo; <https://arxiv.org/abs/2612.32467>),
  **FlashProve-Next** (muestreo estratificado ponderado por coste y blinding;
  <https://arxiv.org/abs/2611.33741>), **VeriSample** (aleatoriedad de decoding
  con beacon público; <https://arxiv.org/abs/2612.32467>), **Hollow-LLM**
  (pruebas de inferencia correcta no prueban el esfuerzo declarado: pesos
  fantasma; <https://arxiv.org/html/2607.28884>), **TAO/NAO** (verificación
  optimista tolerante a no-determinismo entre hardware; 0,3 % overhead;
  <https://arxiv.org/html/2510.16028v4>), **SamePath** (bit-identical NVIDIA+AMD;
  <https://arxiv.org/pdf/2612.11575>).
- **TEEs:** overhead bajo (<10 % CPU, 1–8 % GPU), pero raíz de confianza del
  fabricante y no protegen bugs del motor (RCE de SGLang en modo confidencial);
  `TierA` fail-closed sin TEE real sigue siendo correcto.
  <https://labs.cloudsecurityalliance.org/research/csa-research-note-confidential-ai-inference-tee-limits-20261>.
- **Sustrato para hardware heterogéneo:** Petals, Parallax (arXiv:2509.26182),
  prima.cpp (ICLR'26; 70B a 674 ms/token en 4 equipos domésticos) mejoran
  throughput pero no añaden verificabilidad; el plan MoEV debe fijar auditoría
  antes de pagos. <https://arxiv.org/html/2509.26182>,
  <https://proceedings.iclr.cc/paper_files/paper/2026/hash/e991e5587c1daa49bbf9a818b3f02f9a-Abstract-Conference.html>.

## 3. Plan de mutaciones

| ID | Mutación | Estado | Archivos / verificación |
| --- | --- | --- | --- |
| MUT-L3 | Perfil `qwen4_iter82_node` + `for_architecture` + `as_str` robusto + tests 24/12 GiB sin romper `iter81_node` | **Hecho** | `moev-core/src/placement.rs`, `moev-prefill/src/placement.rs`, `moev-node/src/placement_cli.rs`; tests core 6 / prefill 27 / node 3 |
| MUT-C1 | Voto por vista en `on_vote`/`on_proposal` + `high_qc` por rango `(altura, vista)`; tests de liveness y equivocación en misma vista | **Hecho** | `moev-consensus/src/lib.rs`, `tests/adversarial_negative.rs`; `ADR-030` |
| MUT-D1 | Hardware/operador/B-6/supuestos/READMEs alineados con medición real y `cost_profile` | **Hecho** | docs citados en §5 |
| MUT-C2 | `locked_rank` explícito por vista del QC y propiedad de convergencia de forks con QCs conflictivos a igual altura | Planeado | `moev-consensus`; tests de caos y propiedades |
| MUT-L4 | Modelo de coste de dos tasas (CPU offload + RAM), reutilización de expertos por lote `E[D(B)]`, término PLE SSD (filas únicas, fallback readahead) y presupuesto de capas híbridas | Planeado | Requiere medir Qwen4 con distintos `n_cpu_moe`, ubatch y caché PLE fría/caliente; añadir campos a `CostProfile` o perfil nuevo |
| MUT-E1 | Colateral de ganancias pendientes, bounty al delator desde slashes, arranque en frío intensivo y muestra estratificada por coste/riesgo | Planeado | `moev-core::credit`/`audit`, `ADR-027`; investigación OIM/FlashProve-Next |
| MUT-V1 | Verificación optimista tolerante a hardware (TAO/NAO/SamePath) y fingerprints de tokens/activaciones para sustituto de modelo | Planeado | `moev-prefill::multicall`, gateway; requiere clúster físico heterogéneo |
| Bloqueos externos | TEE real, soak 24 h WAN, auditoría externa, HSM físico, pipeline P2P cifrado, hardware multi-máquina | Sin cambio | `docs/RESEARCH_SYNTHESIS.md §5`, `RIESGOS.md`, `BLOQUEOS_EXTERNOS.md` |

## 4. Simulación matemática y física (`MUT-L3`)

`scripts/sim_iter83_cost_profile.py` (sin dependencias, determinista, seguro
con `python -O`) reproduce la aritmética entera de `estimate_cost` y verifica:

- 24 GiB: pred 2 944 ms vs 2 943,68 medido (0,0108 %); 12 GiB: pred 28 644 ms
  vs 28 643,39 medido (0,0021 %); perfil `iter81` intacto: 1 394 / 9 602 ms.
- Cobertura esperada de expertos únicos: 8,0 / 57,4 / 163,3 / 251,6 / 256,0 a
  B = 1 / 8 / 32 / 128 / 512; a B = 2081 se tocan los 256. Amplificación del
  tráfico ingenuo: **65,03×** (387,18 GB vs 5,95 GB físicos por pasada). Con
  ubatch 512 (5 pasadas) el tráfico físico sería 29,77 GB → 1,039 GB/s
  efectivos, muy por debajo de DRAM: el cuello real es CPU+RAM agrupados.
- Cota CPU de 17/41 capas: 14,089 TFLOP × 41,46 % / 28,643 s = **203,9 GFLOP/s**
  efectivos (192,1 GFLOP/s si se pondera por bytes enrutados 39,05 %).
- PLE: tabla 21,76 GB; 2081 tokens × 16 filas × 136 B = 4,53 MB lógicos
  (0,208 % de la tabla). Pesimista de filas únicas: 1 158,7 ms con readahead
  (34,8 µs, 39,4 % del TTFT) o 4 328,5 ms sin readahead (130 µs, 147 %): el
  término ausente es material si la página no está caliente.
- Sensibilidad ±1 %: GPU ±30 ms, RAM ±286 ms; VRAM total predicha 19 047 MiB
  (24 GiB) y 13 625 MiB (12 GiB, `fits=false`, conservador).

## 5. Implementación

- `crates/moev-core/src/placement.rs`: `qwen4_iter82_node()`,
  `for_architecture()`, `as_str()` por igualdad completa (`custom` si no),
  helper `qwen4_measured_plan`, tests `coste_qwen4_iter82_24g_y_12g_reproducen_medicion_real`
  y `perfil_por_arquitectura_qwen4_vs_iter81`; `iter81_node()` intacto.
- `crates/moev-prefill/src/placement.rs`: `qwen4_real_summary()` con valores
  reales derivados de las cabeceras (`active_params=3 385 106 304`, 41 capas,
  PLE 21 760 487 424 B, mmap 18 761 698 816 B, KV 20 480 B/token) y test
  `cost_inputs_qwen4_recalibrado_reproduce_ttft_medido`.
- `crates/moev-node/src/placement_cli.rs`: perfil por arquitectura y línea
  `cost_profile=...`.
- `crates/moev-consensus/src/lib.rs` y `tests/adversarial_negative.rs`:
  `MUT-C1` + test de voto distinto en vista superior formando QC.
- `scripts/sim_iter83_cost_profile.py`: simulación de calibración/límites.
- Docs: `ADR-029` addendum, `ADR-030`, `AUDIT_ITER83.md`,
  `HARDWARE_REQUIREMENTS.md`, `OPERATOR_GUIDE.md`, `BLOQUEOS_EXTERNOS.md`,
  `SUPUESTOS.md`, `ONPATH_VS_OFFPATH.md`, `RESEARCH_SYNTHESIS.md`,
  `DECISIONES.md`, `CHANGELOG.md`, `LEDGER.md`, `README.md`, `README.es.md`.

## 6. Verificación local y CI

- `evidence/iter83-qwen4-calibration.log` (`a873ea08…9e743`, 4 628 B, 62 líneas
  LF, 0 CR): CLI release con archivos Qwen4 reales (24 GiB → `ttft_ms=2944`,
  `bottleneck=gpu_compute`, `cost_profile=qwen4_iter82`, `plan_hash=0cb80791…e870b2`;
  12 GiB → `ttft_ms=28644`, `bottleneck=ram_bandwidth`, `n_cpu_moe=17`,
  `cost_profile=qwen4_iter82`, `plan_hash=f776e662…b3b312`) y salida de la
  simulación (normal y `-O`).
- `evidence/iter83-sim-cost.log` (`9ab53891…0907e9`, 2 014 B, 31 líneas LF, 0 CR):
  `SIM_ITER83_COST_PASS`.
- `evidence/iter83-gates.log` (`94ab6bd8…e15b52`, 841 B, 0 CR): `FMT_EXIT=0`,
  `CLIPPY_EXIT=0` (consensus+core+prefill+node, `--all-targets --locked`,
  pedantic+nursery), `CORE_EXIT=0` (6 passed), `PREFILL_EXIT=0` (42 passed:
  27 lib + 15 integración, release), `NODE_EXIT=0` (3 passed), 
  `CONSENSUS_RELEASE_EXIT=0` (38 passed en 11 suites; 14 `adversarial_negative`
  y 5 `properties`), `PYCOMPILE_EXIT=0`, `SIM_EXIT=0`, `SIM_O_EXIT=0`,
  `BUILD_EXIT=0` (release).
- CI de GitHub del PR funcional #58: run `51526322391` sobre `bf9da61`, **6/6
  `success`** (gates 11m26s, Miri 10m27s, Windows MSVC 3m55s, aarch64 QEMU
  11m37s, consensus 1m19s, cargo-audit 19s); merge squash `3a175ab` en `main`
  (2026-12-24T06:37:19Z). El PR de docs de registro y su CI se anotan en
  `LEDGER.md` y en `progress.md` de la raíz.

## 7. Límites declarados y siguiente

- La calibración Qwen4 es de **dos puntos** en una máquina (2× RTX 3060 12 GiB,
  Xeon E5-2680 v4, 224 GiB RAM, `llama-server` LM Studio 2.89.0) y un prompt
  (2081 tokens). No es universal ni modela decode, SSD/PLE, capas híbridas,
  fallback CPU de conv, splits multi-GPU ni contención.
- `ram_bandwidth_mb_s=13_517` es una tasa efectiva combinada CPU+RAM; la
  evidencia física (tráfico por pasada, cota CPU ~204 GFLOP/s, benchmark
  sintético 22,6–27,5 GB/s) indica que el mecanismo real a 12 GiB es CPU-bound.
  No se presenta como ancho de banda DRAM medido.
- La PLE perezosa no está en el TTFT; el rango pesimista 1,16–4,33 s exige medir
  caché fría/caliente y fijar `--lazy-mode off` cuando la tabla quepa en RAM.
- `MUT-C1` corrige liveness; `MUT-C2` (lock por vista) queda pendiente y se
  declara. No se afirma que el consenso sea HotStuff-2 completo certificado.
- La entrega «lista para producción» sigue limitada por los bloqueos externos
  ya declarados (TEE real, soak 24 h WAN, auditoría externa, HSM físico,
  multi-máquina real y pipeline P2P cifrado); este corte no los simula ni los
  declara resueltos.
