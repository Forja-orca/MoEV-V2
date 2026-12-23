# AUDIT_ITER78.md — Recovery `AUDC1`→`AUPA1`, alcance del certificado y beta `MCP`

- **Base:** `main` en `e6f8b52` (`iter-77` cerrado, CI `51451852194` 6/6).
- **Entrada:** revisión de `iter-77`: firma la dualidad operativa en happy path,
  no «completa»; eleva dos P1 (recovery entre `AUDC1` y `AUPA1`;
  posicionamiento «integridad, no correctness»: Art. 12 sí, Art. 14/seguro
  no), dos P2 (DHT, soak 24 h) y cuatro preguntas (recovery, posicionamiento,
  `cu_used_milli`, umbral `2-de-5` vs `3-de-5`). Recomienda **Bloque A**
  (P1 recovery + docs) + **Bloque B opción 2** (multi-call prefill) y pide el
  workflow: relectura fresca → investigación en papers/literatura/comunidad →
  plan de mutaciones → simulaciones → revisión, tests y entrega.
- **Resultado:** `iter-78`, un PR con código, tests E2E, simulación de 16
  dominios y documentación.

## 1. Relectura fresca (errores y mejoras anotadas)

| # | Hallazgo | Archivo / referencia | Severidad |
| --- | --- | --- | --- |
| 1 | Crash entre `AUDC1` y `AUPA1`: el certificado quedaba sin pago; `/v1/audit/work` lo excluía y el re-POST devolvía 400 sin liquidar | `routes.rs` `persist_certificate_if_new` (~L1193), `settle_after_certificate` (~L1142), `get_audit_certificate` | **P1** |
| 2 | `settle_after_certificate` solo miraba receipts en memoria: tras reinicio devolvía `Ok(None)` (pago 0) aunque el receipt estuviera en el ledger (`kind = 0`) | `routes.rs`, `bridge.rs` (`find_receipt_json` no exponía snapshot) | **P1** |
| 3 | El alcance «integridad ≠ correctness» no estaba escrito en README/ROLES_DUAL/ADR-027; `cu_used_milli` declarado no estaba marcado como no validado | `ROLES_DUAL.md`, `ADR-027` | **P1** |
| 4 | `audit_fund_ledger_from_quota` ignoraba en silencio errores de `decode_strict`/`apply_to` (`let _ =`) | `routes.rs` (~L1120) | P2 |
| 5 | No había coste de atención en el modelo `MCP` de la beta: `H4`/`H5`/`H7` solo lineales; a 128k la atención causal es `71,6 %` y la completa `83,4 %` | `MULTI_CALL_PREFILL.md`, `calc_onpath.py` | P2 |
| 6 | `MULTI_CALL_PREFILL.md` documentaba hipótesis `H1..H7` sin código de verificación en `moev-prefill` | `crates/moev-prefill`, `docs/MULTI_CALL_PREFILL.md` | P2 (Bloque B) |
| 7 | Umbral default `2` sin recomendación operativa para 5 auditores | `config.rs`, `ADR-027` | P2 |
| 8 | `If-None-Match`/304 ausente; DHT/push ausente; soak 24 h sin medir; TEE real ausente | `routes.rs`, `auditor.rs` | P3/P2 declarados |

Nota: la relectura confirmó que el happy path de `iter-77` es correcto
(idempotencia por `certificate_id`/`receipt_hash`, doble entrada y tope sin
deuda); los huecos reales eran de **reconciliación ante fallo**, **alcance** y
**verificación de correctness**.

## 2. Investigación (papers, literatura y comunidad)

Fuentes abiertas consultadas en la iteración (ids/URLs reales; datos
reportados por sus autores, no reproducidos aquí):

- **Verificación de inferencia para verificadores débiles**:
  - **PoSP / spML** (`arXiv:2405.00295`): muestreo con equilibrio de Nash y
    arbitraje; prueba cumplimiento racional, no correctness frente a actores
    irracionales/coludidos.
  - **TopLoc** (`arXiv:2501.16007`, ICML 2025): huella top-k tolerante de
    activaciones; barata, pero su §6 admite que **no detecta decoding
    especulativo barato** y requiere pesos/GPU en el verificador.
  - **VeriLLM** (`arXiv:2509.24257`): re-ejecución de prefill por segmento,
    compromisos Merkle y apertura commit-before-challenge; ataque *prefill
    forgery* y defensa por continuidad de transcript.
  - **Verde / RepOps** (`arXiv:2502.19405`): delegación con árbitro por
    operación; asume reproducibilidad de operaciones.
  - **DiFR** (`arXiv:2511.20621`): semilla de muestreo compartida y
    proyecciones de activación; detección estadística, no prueba determinista.
  - **Seal, Then Sample** (`arXiv:2609.27367`) y **FlashProve-Next**
    (`arXiv:2611.33741`): commit-before-challenge de fronteras/chunks;
    preprints, coste alto, sin cubrir ring context parallelism.
  - **zkLLM** (`arXiv:2404.16109`): `13B`/2k tokens ≈ `986 s` commit +
    `803 s` prove; zkML sigue lejos de servir LLMs.
  - **TEE attestation**: p. ej. Confidential Prompting (`arXiv:2409.19134`);
    ataques físicos recientes (`TEE.Fail`, `DDRop`, 2026) muestran que la
    atestación no elimina la confianza en fabricante ni prueba correctness
    algorítmica.
- **«Multi-call prefill»**: no existe como término acuñado en la literatura
  indexada. Lo más cercano es **prefill teacher-forced sobre el transcript**
  + **commit-before-challenge** (VeriLLM, Seal-Then-Sample, FlashProve-Next,
  LMCV) y el ataque **prefill forgery** (Gonka/VeriLLM/TopLoc): un modelo
  barato genera tokens y un único prefill del modelo grande sobre
  `prompt||output` produce estados coherentes. La defensa de MoEV `MCP`
  combina compromiso Merkle + apertura por reto + `TOPLOC` tolerante +
  re-ejecución distribuida; no pretende resolver el prefill forgery sin
  re-ejecutar realmente el modelo.
- **EU AI Act Art. 12 vs Art. 14** (Reglamento (UE) 2024/1689): Art. 12 pide
  logs automáticos/trazabilidad; Art. 14 pide supervisión humana efectiva
  (entender, anular, detener). La literatura 2026 (*Record-keeping as a design
  problem*, ScienceDirect; *From Record to Finding*, arXiv:2607.00941;
  *Claim Limits in AI Audit Records*, SSRN 7543419) coincide: un log
  tamper-evident prueba ocurrencia/integridad/origen, no corrección del
  output, completitud ni calidad de la supervisión. Art. 12 ni siquiera exige
  tamper-evidence por sí mismo.
- **Crash recovery entre dos escrituras append-only**: dual-write/outbox
  (Microsoft, Confluent, Debezium); imposibilidad de recovery solo-fuente
  (`arXiv:2608.00501`: dos estados con igual estado durable de origen y
  distinto registro de aceptación del destino obligan a duplicar o perder si
  no hay registro del destino); idempotencia con clave única y deduplicación
  persistente; reconciliación al arranque/lectura.

**Decisión de diseño derivada:** no hay transacción entre `AUDC1` y `AUPA1`;
se adopta un **recovery reconciliador idempotente** (registro de aceptación
del destino = `AUPA1` en el ledger) con lectura del receipt persistido para
recuperar `cu_used_milli`, más el posicionamiento honesto de producto.

## 3. Plan y mutaciones ejecutadas

| Bloque | Mutación | Archivos |
| --- | --- | --- |
| A1 | `QuotaReader::receipt_json_snapshot()` + `SessionLogQuota` reconstruido | `crates/moev-gateway/src/bridge.rs` |
| A1 | `audit_fund_ledger_strict` fail-closed; índice `receipt_hash → cu` verificando firma + hoja; `settle_after_certificate` con fallback persistido; `recover_pending_audit_payouts` en `build_router`; recovery on-read en `GET` y en replay de `POST`; conjunto `paid_certificates`; contador `audit_payouts_recovered` en `/v1/audit/status` | `crates/moev-gateway/src/routes.rs` |
| A2 | «Qué certifica MoEV y qué no», `cu_used_milli` declarado, umbral recomendado `3-de-5`, límites actualizados | `docs/ROLES_DUAL.md`, `docs/ADR-027-dual-role-auditor-certificate-pay.md`, `docs/RECEIPTS_VS_LITERATURE.md §6`, `README.md`, `README.es.md`, `SUPUESTOS.md` (`S-66..S-68`) |
| B | `moev-prefill::multicall`: `ChunkClaim`, `TraceCommitment`, `select_chunks`, `ChunkOpening`, `verify_claim_activations`, `tally_pool`, `PrefillCostModel`, tests (incluye Ring-Attention TCP real) | `crates/moev-prefill/src/multicall.rs`, `src/lib.rs`, `Cargo.toml`, `docs/MULTI_CALL_PREFILL.md §5` |
| Tests | E2E recovery: crash tras `AUDC1`, reinicio con `ReceiptSigner` nuevo, segundo reinicio idempotente, on-read cuando llega el receipt, sin receipt → pago 0 sin deuda, sin doble pago | `crates/moev-gateway/tests/gateway_tests.rs` |
| Sim | Dominio 16: recovery + coste `MCP` + riesgo de quórum `2-de-5` vs `3-de-5` | `scripts/simulate_untrusted_world.py`, `docs/SIMULATION_UNTRUSTED_WORLD.md §16` |
| Docs | Informe, changelog, decisiones, ONPATH, READMEs badge `iter--78` | `docs/AUDIT_ITER78.md`, `CHANGELOG.md`, `DECISIONES.md`, `docs/ONPATH_VS_OFFPATH.md` |

## 4. Simulaciones (resultado observado)

`python scripts/simulate_untrusted_world.py` (16 dominios) y `python -O`
imprimen `SIMULATE_UNTRUSTED_WORLD_PASS`. Dominio 16:

- Recovery: clúster `800.000 mCU` → fondo `24.000`, `AUDC1` `cu=40.000` con
  crash antes de `AUPA1` → al arrancar se crea 1 `AUPA1` (`4.000/auditor`,
  `8.000` total; fondo `16.000`); segundo arranque idempotente; on-read cuando
  llega el receipt: `8.000` más; fondo `8.000`, pagado `16.000`,
  `retenido = disponible + pagado`, `pagado = Σ saldos`.
- `MCP` (`gpt-oss-20b`, `1 TFLOP/s`): `5×131.072` = `4.718,6 TFLOP` lineales
  (`4.718,6 s = 78,64 min`); causal = `16.593,3 s` (`4,61 h`, `71,6 %`
  atención); completa = `28.468,0 s` (`7,91 h`, `83,4 %`). `H4` (`5×4.000`) =
  `144,00 s` lineales / `155,06 s` causales; `H5` (`5×2.000`) = `72 s`;
  `4.000` en 1 llamada = `28,8 TFLOP` (`28,8 s` a `1 TFLOP/s`, `4,8 s` a
  `6 TFLOP/s`); `H6` KV `Q4` = `12.288 B/token` → `1,611 GB` (`1,50 GiB`) a
  131k.
- Umbral del pool (5 verificadores): con `f = 0,2`, `P(quórum malo)` =
  `26,3 %` (`2-de-5`) vs `5,8 %` (`3-de-5`); con `f = 0,3`, `47,2 %` vs
  `16,3 %`.

## 5. Respuesta a las cuatro preguntas abiertas

1. **Recovery `AUDC1`/`AUPA1`**: antes **no** existía. Ahora sí: arranque
   (`build_router`), on-read (`GET /v1/audit/certificate/{hash}`) y replay de
   `POST /v1/audit/certificate`, idempotente, con receipt persistido
   verificado y libro estricto; `audit_payouts_recovered` en
   `/v1/audit/status`. Siguen siendo dos appends no transaccionales, pero ya
   no hay certificado sin liquidar tras un crash. P1 cerrado con E2E
   `iter78_recovery_audc1_sin_aupa1_al_reiniciar_y_on_read`.
2. **Posicionamiento «integridad, no correctness»**: ahora documentado en
   `ROLES_DUAL.md` (§«Qué certifica MoEV y qué no»), addendum `iter-78` de
   `ADR-027`, `RECEIPTS_VS_LITERATURE.md §6` y READMEs. `AUDC1` cubre
   firma/no repudio, hoja, inclusión RFC 6962, ventana y umbral (evidencia
   técnica Art. 12); **no** correctness de tokens ni Art. 14/seguro ni
   completitud. P1 cerrado.
3. **`cu_used_milli`**: es **declarado por el rico** y el auditor no lo valida
   contra el modelo sin re-ejecución; P3 documentado en `ROLES_DUAL`/`S-65`.
   Inflarlo encarece el CU del rico y el tope del fondo trunca el pago; no es
   ganancia neta. La beta `MCP` es la vía para verificarlo con re-ejecución.
4. **Umbral de auditores**: `audit_certificate_threshold` es configurable
   (`2..=64`), default `2`. **Recomendación: `3-de-5` en producción** (riesgo
   de quórum malo `f=0,2`: `26,3 %` vs `5,8 %`; `f=0,3`: `47,2 %` vs
   `16,3 %`). `MCP` exige mayoría estricta (`threshold*2 > verifiers`) con
   `3-de-5` por defecto. El default `2` se mantiene por compatibilidad.

## 6. Beta `MCP`: qué se implementó y qué no

Implementado y probado: `ChunkClaim` (`TOPLOC` por chunk), `TraceCommitment`
(Merkle RFC 6962), `select_chunks` determinista, `open_chunks`/`ChunkOpening`
con verificación de inclusión, `verify_claim_activations` tolerante,
`tally_pool` (`Accepted`/`Mismatch`/`Inconclusive`), `PrefillCostModel`
(lineal + atención causal/completa), 6 tests (coste `H2..H7`, política y
votos, selección, Merkle/apertura/manipulación, `TOPLOC`, Ring-Attention TCP
de 5 nodos con bloque KV alterado).

No implementado (honesto): integración con receipts/`AUDC1`/gateway, formato
binario de red para `ChunkClaim`/aperturas, benchmark con pesos reales/GPU,
detección de decoding especulativo barato o colusión `≥ threshold`, y TEE real
(roadmap `iter-79+`). El coste físico a 128k (`4,61 h` causales a `1 TFLOP/s`
y ≈ `2,42 GB/nodo` de pesos en 5 nodos para `gpt-oss-20b` MXFP4) muestra que
la verificación de correctness por re-ejecución es cara y no apta para el
«niño con móvil viejo» en contextos largos; sirve para modelos pequeños,
prompts cortos o muestreo de chunks.

## 7. Verificación observada

Evidencia: `evidence/iter78-gates.log` — `4.745` bytes, `70` líneas LF,
`0` CR, sha256
`1933afef5caddeef7b7f40a15f2d12a60ebdaf515a8242f46c58c20a2d8f9aef`.
Resultados observados en local:

- `FMT_EXIT=0`, `CORE_NODEFAULT_EXIT=0`, `NODE_NODEFAULT_EXIT=0`,
  `CLIPPY_WORKSPACE_EXIT=0`.
- `TESTS_EXIT=0`: `SUITES=27 PASSED=267 FAILED=0` con
  `cargo test --locked -p moev-core -p moev-gateway -p moev-node -p moev-prefill --profile ci-debug`
  (incluye `iter78_recovery_audc1_sin_aupa1_al_reiniciar_y_on_read` y los
  6 tests `multicall::tests::*`).
- Scripts: `VERIFY_PHYSICS_EXIT=0` (`VERIFY_PHYSICS_PASS`),
  `CALC_ONPATH_EXIT=0` (`CALC_ONPATH_PASS`), `SIM_RPC_EXIT=0`,
  `SIM_EXIT=0` y `SIM_O_EXIT=0` (`SIMULATE_UNTRUSTED_WORLD_PASS` en 16
  dominios normal y `-O`).

CI remoto: PR [#49](https://github.com/Forja-orca/MoEV-V2/pull/49), run
`51460734909`, **6/6 `success`** (gates duros, consensus, Windows MSVC,
Miri, aarch64 QEMU, cargo-audit); merge squash `df0655a`.

No verificado en esta máquina: benchmark `MCP` con pesos reales/GPU, loop
24 h, WAN >2 máquinas, TEE real.

## 8. Límites vigentes

- `AUDC1` certifica integridad, no correctness (Art. 12 sí; Art. 14/seguro no).
- `cu_used_milli` declarado; sin validación contra el modelo.
- `AUDC1` y `AUPA1` no son transaccionales; el recovery los reconcilia. Si no
  hay receipt ni en memoria ni en el ledger, pago 0 sin deuda.
- Descubrimiento por polling HTTP (sin DHT/push); loop 24 h sin medir; WAN >2
  sin medir; sin `If-None-Match`/304; fondo solo con `CLCR1`.
- `MCP` beta: núcleo probado con tensores sintéticos; no cableado a `AUDC1`,
  sin benchmark real, `TOPLOC` no ve decoding especulativo barato ni colusión
  `≥ threshold`; TEE real en roadmap.
