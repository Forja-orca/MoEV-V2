# AUDIT_ITER84.md — lock por vista (`MUT-C2`), Bonsai medido en CPU y bootstrap frugal

- **Base:** `main` en `79f808c` (docs de `iter-83`, PR #59; PR #58 `3a175ab`,
  CI `51526322391` 6/6).
- **Entrada:** instrucción del operador de seguir el workflow punto a punto:
  relectura fresca, investigación primaria, plan de mutaciones, simulaciones
  físicas/matemáticas, revisión total, batería de tests, optimización y entrega
  lista para producción y para un mundo no confiable donde personas sin
  recursos puedan aportar y recibir inteligencia útil a diario.
- **Resultado:** `MUT-C2` (`ADR-031`) cerrado en consenso; perfil `standard`
  Bonsai Q2_0 descargado, verificado y **medido en CPU real** (B-4 parcial);
  `bootstrap.sh` y `real-hardware.sh` corregidos; simulación
  `sim_iter84_bonsai_lock.py`; documentación de hardware/operador/B-4/§8.1/
  supuestos/síntesis/simulación/READMEs/CHANGELOG alineada; límites externos
  declarados.

## 1. Relectura fresca (errores y posibles mejoras)

| # | Hallazgo | Archivo / referencia | Severidad | Estado en `iter-84` |
| --- | --- | --- | --- | --- |
| 1 | `locked` guardaba `(hash, altura)` sin la vista del QC que lo fijó; con QCs conflictivos a igual altura y padres distintos la poda de `SafeNode` rechazaba la rama del QC de vista mayor → halt de liveness | `crates/moev-consensus/src/lib.rs` | **P0 liveness** | **Corregido** (`MUT-C2`, `ADR-031`): `LockedQC { hash, height, view }`; a igual altura, vista estrictamente mayor reemplaza el lock; tests + propiedad |
| 2 | `on_proposal` comparaba solo `(altura, hash)` del lock; al cambiar el struct había que mantener la regla de extensión exacta | `crates/moev-consensus/src/lib.rs` | P1 seguridad | **Mantenido** con test de propuesta hija válida y de fork rechazado; `SafeNode` por altura y hash |
| 3 | `bootstrap.sh` exigía 4 GB libres para `standard`, pero caché (2,56 GB) + copia en `models/` (2,56 GB) = 5,11 GB → fallo de disco a mitad de boot | `bootstrap.sh` | P1 instalación | **Corregido**: umbrales 6/8/32 GB y comprobación en caché y repo; hardlink caché→models con fallback `cp` |
| 4 | `real-hardware.sh` elegía `ls models/*.gguf | head -1`, que podía medir otro perfil si había varios GGUF | `tests/acceptance/real-hardware.sh` | P1 corrección de prueba | **Corregido**: nombre exacto `GGUF_ESPERADO` por perfil |
| 5 | `real-hardware.sh` ejecutaba `llama-cli` sin `-c`; con `-c 0` Bonsai reserva 262K de contexto y agota RAM | `tests/acceptance/real-hardware.sh` | P1 hardware | **Corregido**: `-c 2048` |
| 6 | La evidencia `T2-iss6-bonsai.log` no tenía modelo real; la tabla de hardware decía «NO ejecutado» y la primera medición CPU faltaba | `evidence/`, `docs/HARDWARE_REQUIREMENTS.md` | P1 evidencia | **Medido** en CPU real (2/4/8 hilos, chat real); `iter84-bonsai-standard.log`; B-4 sigue parcial (4–6 GB y FFI) |
| 7 | Bonsai piensa por defecto: con `max_tokens=64` devolvió `content` vacío y `finish_reason=length` | modelo / plantilla de chat | P1 usabilidad | **Documentado** y verificado: `chat_template_kwargs:{enable_thinking:false}` responde en 31 tokens y 5,42 s |
| 8 | `BLOQUEOS_EXTERNOS.md` mostraba un literal de shell `$(grep MemAvailable ...)` sin ejecutar en la actualización de iter-22 | `BLOQUEOS_EXTERNOS.md` | P2 documental | **Corregido** con las cifras reales declaradas (2,2–2,9 GB) |
| 9 | `ISSUES.md` mantenía como pendiente que `docs/HANDOFF_CONTRACT.md` §8.1 no viajaba; §8.1 existe (líneas 545–575) y describe la política de `MbbPlan::validate` + `EpochSeqGuard` | `ISSUES.md`, `docs/HANDOFF_CONTRACT.md` | P2 documental | **Retirado** el pendiente obsoleto |
| 10 | Cabecera de `real-hardware.sh` decía que el comité `standard` «llega con ISS-6» | `tests/acceptance/real-hardware.sh` | P3 documental | **Actualizada** a B-4 parcial / gate `bonsai-9B` o SKIP |
| 11 | El perfil Qwen4 sigue agrupando CPU+RAM y sin PLE SSD en TTFT (`MUT-L4`); economía de contribuyentes sin recursos (`MUT-E1`) pendiente | `docs/AUDIT_ITER83.md` | P1/P2 modelo | **Sin cambio** en este corte; documentado |
| 12 | Límites externos ya declarados: TEE real, soak 24 h WAN, auditoría externa, HSM físico, multi-máquina real y P2P cifrado | `docs/RESEARCH_SYNTHESIS.md §5`, `RIESGOS.md` | bloqueo externo | **Sin cambio**; honestidad mantenida |

## 2. Investigación en profundidad (papers, literatura y comunidad)

### 2.1 HotStuff-2: regla de lock y rango del QC

- Paper primario: Malkhi & Nayak, «HotStuff-2: Optimal Two-Phase Responsive
  BFT» (ePrint 2023/397, <https://eprint.iacr.org/2023/397>). El pseudocódigo
  de `Vote` exige que el QC de la vista `v` (que justifica el padre) tenga un
  bloque con rango de lock **no menor** que el del bloque bloqueado; `Commit`
  actualiza `locked = (B, C_v(B))`.
- Implementación de referencia `edgedlt/hotstuff2` (`context.go`): reemplaza el
  lock solo si `qc.View() > lockedQC.View()` (o si el bloque desbloquea la
  cadena actual); equivale a guardar la vista del QC que justificó el lock.
- DiemBFT (`SafetyState.preferred_round`) y AptosBFT (`safety_rules.rs`)
  mantienen una `preferred_round` y solo aceptan un QC de padre con ronda
  `>= preferred_round`; la misma idea de rango.
- Conclusión para MoEV: `MUT-C2` usa `LockedQC { hash, height, view }`; el
  lock se mueve si el padre tiene más altura, o a igual altura si la vista del
  QC que lo justifica es estrictamente mayor. No se añade `justifyQC` explícito
  a la propuesta (cambio de formato de red); se usa la vista del QC que dispara
  el lock, que coincide con el caso adversarial de la propiedad.

### 2.2 Ternary-Bonsai 2 9B (PrismML) y llama.cpp en CPU

- Ficha oficial <https://docs.prismml.com/models/bonsai-2-9b>: ~8,95B
  parámetros de lenguaje, 32 bloques, atención híbrida 3:1, contexto 262.144
  tokens, Apache-2.0; pesos ternarios `Q2_0` de 2,56 GB.
- Guía <https://docs.prismml.com/run/llamacpp>: soporte en llama.cpp upstream
  `b11556+`; el PR de soporte Bonsai 2 es ggml-org/llama.cpp#29600
  (fusionado 2026-10-11); el pin de MoEV `7de1119` es del 2026-12-10, posterior.
  La guía advierte que `-c` debe pasarse **siempre**: `-c 0` reserva 262K y
  agota la memoria. Formatos: <https://docs.prismml.com/download/formats>.
- Evidencia propia (`iter-84`): decode 1,94 / ~3,4 / 5,0–5,55 tok/s y prefill
  2,25 / 4,2–4,6 / 8,2–9,2 tok/s con 2 / 4 / 8 hilos; WS 2,68–3,05 GiB;
  carga 4,6–4,7 s; chat corto real correcto con thinking desactivado. El
  prefill CPU es el cuello (`~9 tok/s` a 8 hilos); no es comparable con el
  benchmark comunitario de GPU de 6 GB (54,2 tok/s). Referencia ~6 tok/s solo
  se roza con 8 hilos.

### 2.3 Consenso previo y trabajo relacionado

- `iter-83` (`ADR-030`, `MUT-C1`) ya fijó el voto por vista y `high_qc` por
  rango `(altura, vista)`. `iter-84` cierra el límite residual documentado
  allí (`MUT-C2`); no cambia el formato de mensajes ni la red.
- Trabajo futuro de investigación ya registrado: `MUT-L4` (PLE SSD y calibración
  Qwen4), `MUT-E1` (colateral por ganancias, auditoría de arranque y recompensa
  al delator) y los bloqueos externos.

## 3. Plan de mutaciones

| ID | Cambio | Archivos | Verificación |
| --- | --- | --- | --- |
| `MUT-C2` | `locked: Option<(hash, altura)>` → `Option<LockedQC { hash, height, view }>`; reemplazo por vista a igual altura | `crates/moev-consensus/src/lib.rs`, tests | 16 adversarial + 4 hotstuff2 + 6 properties (256 casos), simulación de forks |
| `MUT-B4a` | Medir Bonsai `standard` en CPU real (2/4/8 hilos + chat) | `evidence/iter84-bonsai-standard.log`, `HARDWARE_REQUIREMENTS.md` | GGUF con sha256 verificado; `llama-server` real; determinismo 2/2 |
| `MUT-B4b` | `bootstrap.sh`: umbrales 6/8/32 GB en caché y repo, hardlink, dry-run | `bootstrap.sh`, `evidence/iter84-bootstrap-dryrun.log` | `bash -n`, dry-run, simulación disco |
| `MUT-B4c` | `real-hardware.sh`: GGUF exacto por perfil y `-c 2048` | `tests/acceptance/real-hardware.sh` | `bash -n`, cabecera actualizada |
| `MUT-D84` | Documentación y evidencias de la iteración | `docs/AUDIT_ITER84.md`, `ADR-031`, `ADR-021/030`, `SUPUESTOS`, `RESEARCH_SYNTHESIS`, `SIMULATION_UNTRUSTED_WORLD §20`, `BLOQUEOS_EXTERNOS`, `ISSUES`, `CHANGELOG`, `DECISIONES`, READMEs | Revisión manual y hashes |

## 4. Simulación matemática y física

`scripts/sim_iter84_bonsai_lock.py` (normal y `-O`, `SIM_ITER84_PASS`,
`evidence/iter84-sim-bonsai-lock.log`):

- Memoria Bonsai: cota 3,63 / 3,88 / 4,38 / 7,38 GiB para `-c` 2048 / 4096 /
  8192 / 32768; WS medido 2 680 / 3 048 / 2 897 MiB.
- Disco: 2 × 2,556 GB = 5,113 GB; el umbral de 4 GB no bastaba; hardlink +
  umbral 8 GB lo cubre.
- Banda efectiva decode 4,95 / 8,74 / 12,86 GB/s (2/4/8 hilos) y prefill
  40,3 / 79,8 / 146,6 GFLOP/s (12 tok) y 165,0 GFLOP/s (209 tok, 8 hilos).
- Lock: 56/56 forks de igual altura con vista mayor convergen (modelo viejo
  0/56); 35/35 vistas no mayores dejan el lock intacto; quórum 3/4 pasa de
  2 votos (halt) a 4 (progreso); invariante de 10 000 QCs.

## 5. Implementación

- `crates/moev-consensus/src/lib.rs`: `pub struct LockedQC { pub hash: [u8;32],
  pub height: u64, pub view: u64 }`; `locked: Option<LockedQC>`; helper
  `qc_view` para extraer la vista del QC; `apply_qc_commit` con rank por
  `(altura, vista)` y actualización del lock; `on_proposal` valida extensión
  por altura y hash; `high_qc` mantiene rango `(altura, vista)` de `ADR-030`.
- Tests: `qc_conflictivo_misma_altura_de_vista_mayor_reemplaza_lock_y_converge`,
  `qc_conflictivo_misma_altura_de_vista_menor_no_reemplaza_lock` (adversarial);
  `prop_convergencia_forks_misma_altura` (proptest 256 casos, semilla fija);
  aserciones de `hotstuff2_two_chain.rs` adaptadas a `LockedQC`.
- `bootstrap.sh`: `disco_gb <dir>`, umbrales `tiny` 6, `standard` 8, `high` 32,
  comprobación de caché y repo, hardlink `ln` con fallback `cp`.
- `tests/acceptance/real-hardware.sh`: `GGUF_ESPERADO` por perfil y `-c 2048`.
- `scripts/sim_iter84_bonsai_lock.py`: simulación nueva.

## 6. Verificación local y CI

Evidencia local `evidence/iter84-gates.log` (11 líneas, 1172 B, 0 CR, sha256 `baaa4426186e0bebe06a565571cd95e38a13b67d9a0a1df5fb99a7143364a7a6`):

- `cargo +1.100.1 fmt --check` → `FMT=0`.
- `cargo +1.100.1 clippy --locked -p moev-consensus --all-targets -- -D warnings -W clippy::pedantic -W clippy::nursery` → `CLIPPY=0` (corrigió `is_none_or` y un doc comment en macro proptest).
- `cargo +1.100.1 test --locked -p moev-consensus --release` → `CONSENSUS=0`, **41 passed, 0 failed** (11 suites de integración + lib + doctests; adversarial 16, hotstuff2 4, properties 6 con 256 casos de forks, más el resto de la suite de consenso).
- `python -m py_compile scripts/sim_iter84_bonsai_lock.py` → 0; simulación normal y `-O` → `SIM_ITER84_PASS`; `bash -n bootstrap.sh tests/acceptance/real-hardware.sh` → 0; `cargo +1.100.1 build --locked --release --workspace` → `BUILD=0`.
- Logs de medición y simulación: `evidence/iter84-bonsai-standard.log` (69 líneas, 4 747 B, 0 CR, sha256 `f6db144a7cfe37b461b686461fe0869b8c39978d6f74033ab16f60c5054be86b`), `evidence/iter84-sim-bonsai-lock.log` (48 líneas, 3 334 B, 0 CR, sha256 `f5a52f0d241a1776003e65770fc80c130400431d676ff206648b026a3e74ca81`) y `evidence/iter84-bootstrap-dryrun.log` (19 líneas, 1 451 B, 0 CR, sha256 `043a9520264b2ca382ae709814ebf0a7a0c5f8b086824f7ba88696116a37bc8e`).
- CI del PR funcional #60: run `51537813572` sobre `b66c1e0`, **6/6 `success`** (gates 7m52s, Miri 11m27s, Windows MSVC 5m10s, aarch64 QEMU 7m17s, consensus 1m26s, cargo-audit 18s); merge squash `cd55667`. El PR de docs de registro y su CI se anotan en los ficheros raíz de seguimiento.

## 7. Límites declarados y siguiente

- **B-4 parcial:** Bonsai `standard` se midió en un host de 224 GiB RAM, no en un
  portátil real de 4–6 GB; el runtime medido fue llama.cpp avx2 2.89.0 de LM
  Studio, no el binario construido por `bootstrap.sh`; falta el gate FFI
  `BONSAI_FFI_STANDARD_PASS` (build-static Linux del pin). No se afirma que
  4 GB de RAM basten.
- **Rendimiento CPU:** la referencia ~6 tok/s solo se aproxima con 8 hilos; el
  prefill (~9 tok/s) limita prompts largos; el thinking por defecto puede
  dejar `content` vacío con `max_tokens` corto.
- **Lock (`MUT-C2`):** no hay `justifyQC` explícito en la propuesta (se usa la
  vista del QC que dispara el lock); no se hizo verificación TLA+ ni prueba en
  red multi-máquina real; la propiedad es determinista con semilla fija.
- **Bootstrap:** no se ejecutó completo en Windows ni se probó el hardlink en un
  filesystem Linux real; `real-hardware.sh` no se corrió contra hardware real
  (solo `bash -n` y revisión).
- **Siguientes:** probar en portátil 4–6 GB + FFI `BONSAI_FFI_STANDARD_PASS`;
  `MUT-L4` (PLE SSD/caché fría y calibración Qwen4); `MUT-E1` (economía de
  contribuyentes sin recursos); bloqueos externos TEE real, soak 24 h WAN,
  auditoría externa, HSM físico, multi-máquina real y P2P cifrado.
