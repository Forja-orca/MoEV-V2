# AUDIT_ITER79.md — Cableado `MCP`→gateway (`AUCT1`/`AUCV1`/`AUCC1`/`AUPC1`), umbral default `3` y wrapper de soak 24 h

- **Base:** `main` en `069797b` (`iter-78` cerrado, CI `51462786809` 6/6).
- **Entrada:** revisión de `iter-78`: firma recovery + scope + beta `MCP`, **no**
  firmado como correctness certificate operativa. Pide Bloque A (`MCP`
  cableado a `AUDC1`/correctness, `kind = 10`, umbral 3-of-5, test E2E, pago
  liquidado), Bloques B (TEE mock), C (default 3-of-5), D (soak 24 h) como P2,
  y responde Q1–Q4. Exige el workflow: relectura fresca → investigación →
  plan/mutaciones → simulaciones → revisión, tests y entrega.
- **Resultado:** `iter-79`, un PR funcional con código, tests E2E, simulación
  de 17 dominios, wrapper de soak y documentación.

## 1. Relectura fresca (errores y mejoras anotadas)

| # | Hallazgo | Archivo / referencia | Severidad |
| --- | --- | --- | --- |
| 1 | `MCP` (`moev-prefill::multicall`) no estaba cableado al gateway: sin traza del rico, sin muestra determinista servida, sin veredicto de correctness, sin certificado ni pago | `routes.rs`, `bridge.rs` | **P1** |
| 2 | El umbral default de certificados era `2`; con 5 claves, `2-de-5` no es mayoría estricta (`f=0,2`: `26,3 %` vs `5,8 %`) | `config.rs`, `moev-core::audit` | **P1** |
| 3 | No existían tipos binarios de ledger para traza/veredicto/certificado/pago de correctness (`kind = 10..13` libres) | `storage.rs`, `credit.rs` | **P1** |
| 4 | No había probabilidad de detección documentada para muestreo parcial de chunks (el rico no elige la muestra) | `MULTI_CALL_PREFILL.md`, simulación | P2 |
| 5 | `soak_cluster.py` acepta `--duration-hours 24` pero no había wrapper con checkpoint, log y manifest que declare `full_24h` | `scripts/` | P2 |
| 6 | TEE real no es posible en CI (sin SGX/SEV-SNP/CC) y `ADR-025`/`privacy.rs` prohíben simular atestación (`TierA` fail-closed) | `privacy.rs`, `ADR-025` | P2 diferido |
| 7 | `AUDC1` y `AUCC1` comparten fondo de auditoría; el pago de correctness necesita dedup propio por `certificate_id`/`receipt_hash` para coexistir con integridad sobre el mismo receipt | `credit.rs` | P2 |
| 8 | Sin DHT/push, sin `If-None-Match`/304, WAN >2 y soak 24 h sin ejecutar en esta máquina; colusión `≥ threshold` no detectable | `routes.rs`, `auditor.rs` | P2/P3 declarados |

## 2. Investigación (papers, literatura y comunidad)

Fuentes abiertas consultadas en la iteración (datos reportados por sus
autores, no reproducidos aquí):

- **Compromisos y muestreo de inferencia**: `TensorCommitments`
  (`arXiv:2602.12630`), `TopLoc` (`arXiv:2501.16007`), `VeriLLM`
  (`arXiv:2509.24257`), `DiFR` (`arXiv:2511.20621`), `Seal, Then Sample`
  (`arXiv:2609.27367`), `Towards Verifiable AI` (`arXiv:2603.19025`). El
  diseño coincide en: compromiso Merkle commit-before-challenge, apertura de
  subconjunto y comparación tolerante de activaciones; ninguno elimina la
  necesidad de re-ejecutar el modelo en `≥ 1` verificador honesto.
- **Quórum honesto**: `Canonifier` (`arXiv:2612.08359`, Unison BFT, matching
  `f+1`) y `The Honest Quorum Problem` (`arXiv:2607.16109`: `q > f + e_δ`; la
  intersección de dos quórums de tamaño `q` en `N` nodos exige `2q − N > f`).
  Con `N = 5`, `q = 3` es el mínimo con intersección no vacía frente a `f = 1`
  bizantino; `2-de-5` puede ser disjunto (`{1,2}` vs `{3,4}`).
- **TEE y atestación**: `TEE.Fail` (IEEE 2026), `DDRop` (ACM CCS 2026), `AFTUNE`
  (USENIX Security 2026) y «Attested Code, Unattested Behavior» (COLM 2026)
  muestran que la atestación mide código/TEE, no el comportamiento ni los
  pesos; RFC 9334 (RATS) exige frescura (`nonce`) y evidencia ligada a la
  carga. Sin hardware TEE, simular atestación sería teatro inseguro.
- **Regulación**: EU AI Act Art. 12 (logs/trazabilidad), Art. 14 (supervisión
  humana efectiva) y Art. 15 (exactitud/robustez). `AUCC1` es evidencia
  técnica adicional de correctitud **muestral** (chunks re-ejecutados por
  verificadores independientes); no sustituye Art. 14 ni una certificación
  de exactitud global.

**Decisiones derivadas:** (a) el gateway recalcula la raíz Merkle
(`TraceCommitment::from_claims`) y deriva `trace_id`; no acepta raíces
opacas; (b) la muestra es determinista y la sirve el gateway
(`select_chunks(root, receipt_hash, calls, chunk_count)`), no el rico;
(c) el umbral de correctness exige **mayoría estricta**
(`threshold × 2 > claves autorizadas`); (d) pago de correctness con la misma
tasa `10 %` del CU auditado por verificador `Valid`, mismo fondo y tope duro,
con dedup separado `AUPC1`; (e) TEE real se difiere a `iter-80`; (f) soak
24 h se entrega como wrapper ejecutable y smoke de argumentos/manifest.

## 3. Plan y mutaciones ejecutadas

| Bloque | Mutación | Archivos |
| --- | --- | --- |
| A1 | `moev-core`: `correctness.rs` (`CorrectnessVerdict` `AUCV1`, `CorrectnessCertificate` `AUCC1`, `correctness_trace_id`, límites, verificación de firmas/umbral/geometría); `storage.rs` `kind = 10..13`; `AUDIT_CERT_DEFAULT_THRESHOLD = 3` | `crates/moev-core/src/{correctness.rs,storage.rs,audit.rs,lib.rs}` |
| A2 | `moev-core::credit`: `CORRECTNESS_REWARD_MILLE = 100`, `cu_auditoria_correctness_milli`, `recompensa_auditoria_correctness_milli`, libro con `paid_correctness_milli`/`correctness_balances_milli` y dedup propio, `settle_correctness_certificate`, `AUPC1` (`encode_correctness`/`decode_correctness_strict`/`apply_correctness_to`), `conserves()` extendido | `crates/moev-core/src/credit.rs` |
| A3 | `moev-gateway`: dependencia `moev-prefill`; `bridge.rs` persiste/lee `kind = 12/11/10/13`; `correctness.rs` (`AUCT1` estricto, validación de `TraceCommitReq` contra receipt/modelo/ventana, aperturas JSON); `config.rs` default `3`; `routes.rs`: guardia, recovery al arranque, `audit_fund_ledger_strict` con `AUPC1`, endpoints `POST /v1/audit/correctness/commit`, `GET /v1/audit/correctness/sample/{trace_id}`, `GET /v1/audit/correctness/work`, `POST /v1/audit/correctness/verdict`, `GET /v1/audit/correctness/certificate/{trace_id}` y nuevos campos de `/v1/audit/status` | `crates/moev-gateway/{Cargo.toml,src/{bridge.rs,correctness.rs,config.rs,lib.rs,routes.rs}}` |
| A4 | Tests: E2E 3-de-5 (commit → muestra verificable → 2 veredictos sin cert → 3.º con `AUCC1` + `AUPC1` 12.000 → `GET` con `ETag` → negativos), recovery `AUCC1` sin `AUPC1` al reiniciar (idempotente), mayoría estricta (`2-de-5` rechazado; `3-de-5` y `5-de-5` aceptados), unit tests de `AUCC1`/`AUCV1` y de contabilidad `AUPC1` | `crates/moev-core/src/{correctness.rs,credit.rs}`, `crates/moev-gateway/tests/gateway_tests.rs` |
| C | Default de `audit_certificate_threshold` = `3` (el operador puede fijar `2` si solo tiene dos auditores; correctness sigue exigiendo mayoría estricta) | `crates/moev-core/src/audit.rs`, `crates/moev-gateway/src/config.rs` |
| D | Wrapper `scripts/soak_24h.sh` (checkpoint, log, manifest con `exit_code`, `checkpoint_sha256`, `full_24h`; API key solo por variable de entorno) | `scripts/soak_24h.sh` |
| Sim | Dominio 17: pago correctness, coexistencia con integridad, tope duro y probabilidad hipergeométrica de detección por muestreo | `scripts/simulate_untrusted_world.py`, `docs/SIMULATION_UNTRUSTED_WORLD.md §17` |
| Docs | Informe, addendums (`ADR-027`), `ROLES_DUAL.md`, `MULTI_CALL_PREFILL.md §6`, `RECEIPTS_VS_LITERATURE.md §7`, `SUPUESTOS.md` `S-69..S-72`, CHANGELOG, DECISIONES, ONPATH, READMEs badge `iter--79` | `docs/`, `CHANGELOG.md`, `DECISIONES.md`, `SUPUESTOS.md`, `README*.md` |

### Forma del cableado (Q1, implementada)

```
Rico    POST /v1/audit/correctness/commit {receipt_hash_hex, model_id, chunk_tokens, calls, top_k, claims[]}
        → gateway valida receipt propio, ventana 24 h, modelo, geometría y TOPLOC;
          recalcula TraceCommitment::from_claims y trace_id; persiste AUCT1 (kind = 12)
        ← {accepted, trace_id_hex, sample_size, sample_indices, persisted_kind: 12}
Auditor GET /v1/audit/correctness/work | /sample/{trace_id}
        ← traza + {sample: [{index, start, len, dim, entries[], digest_hex, leaf_hash_hex, audit_path[]}]}
Auditor re-ejecuta los chunks muestreados (o compara TOPLOC), firma AUCV1 y:
        POST /v1/audit/correctness/verdict {trace_id_hex, auditor_node_id, kind, overlap_mille, chunks_checked, ts_secs, pubkey_hex, sig_hex}
        → gateway exige clave registrada, firma Ed25519, ventana, chunks_checked == sample_size,
          Valid ⇒ overlap_mille ≥ 750; persiste AUCV1 (kind = 11); al llegar a umbral con
          mayoría estricta agrega AUCC1 (kind = 10), lo persiste y liquida AUPC1 (kind = 13)
        ← {correctness_certificate_persisted, correctness_certificate_id_hex, correctness_paid_total_milli, …}
Cualquiera GET /v1/audit/correctness/certificate/{trace_id}
        ← AUCC1 canónico + verdictos + ETag fuerte + Cache-Control inmutable (auth Bearer)
```

## 4. Simulaciones (resultado observado)

`python scripts/simulate_untrusted_world.py` (17 dominios) y `python -O`
imprimen `SIMULATE_UNTRUSTED_WORLD_PASS`. Dominio 17:

- Fondo `24.000 mCU` (bruto `800.000`, fee `5 %`, auditoría `3 %`); `cu =
  40.000`; 3 chunks, `calls = 2` (muestra 2), umbral 3 de 5 con mayoría
  estricta (`3×2 > 5`). 2 veredictos `Valid` → sin certificado; 3.º `Valid` →
  `AUCC1` + `AUPC1` `3 × 4.000 = 12.000 mCU`; un `AUDC1` de integridad sobre
  el mismo receipt cobra aparte `2 × 4.000 = 8.000`; fondo restante `4.000`;
  `retenido (24.000) = disponible (4.000) + integridad (8.000) + correctness
  (12.000)`.
- Tope duro: deseo `200.000 > fondo 4.000` → pago `4.000`, `capped = True`,
  deuda `0`.
- Detección por muestreo sin reemplazo (`n = 33` chunks): con 1 chunk malo,
  `calls = 1/5/10/33` → `3,0 % / 15,2 % / 30,3 % / 100 %` (exacto `c/33`);
  con 5 chunks malos → `15,2 % / 58,6 % / 85,8 % / 100 %`. El muestreo parcial
  **no** garantiza detección; el rico no elige la muestra.
- `bash -n scripts/soak_24h.sh` → 0; smoke de error sin API key → exit 2 sin
  imprimir valor; smoke contra puerto no servido → exit 1 y manifest JSON
  válido con `full_24h: false`, `checkpoint_sha256: null`.

## 5. Respuesta a las cuatro preguntas abiertas

1. **Q1 — forma del cableado `MCP`→gateway**: implementada la forma
   commit → muestra determinista servida por el gateway → veredicto firmado →
   `AUCC1` + pago. El rico envía **todos** los claims (`index`, `start`,
   `len`, `dim`, `entries[]`, `digest_hex`); el gateway recalcula la raíz
   Merkle RFC 6962, valida geometría (`start = i·chunk_tokens`, chunks no
   finales llenos, último `1..=chunk_tokens`), `TOPLOC` autoconsistente y
   `calls/top_k`; deriva `trace_id` y lo persiste como `AUCT1` (`kind = 12`).
   La muestra (`calls` índices) la calcula el gateway con
   `select_chunks(root, receipt_hash, calls, chunk_count)` y la sirve con
   aperturas RFC 6962 (`GET …/sample/{trace_id}`); no la elige el rico. El
   verificador firma `AUCV1` (`kind = 11`) con `overlap_mille` y
   `chunks_checked == sample_size`; `Valid` exige `overlap_mille ≥ 750`
   (`TopLocTolerance`), ventana de fraude en `ts_secs`, clave registrada para
   el `auditor_node_id` y firma Ed25519 estricta. Al alcanzar el umbral
   —default **3**, mayoría estricta— el gateway agrega `AUCC1` (`kind = 10`),
   lo persiste y liquida `AUPC1` (`kind = 13`). Tipos nuevos: `AUCC1`
   certificado (`kind = 10`), `AUCV1` veredicto (`kind = 11`), `AUCT1` traza
   (`kind = 12`), `AUPC1` pago (`kind = 13`). El umbral de correctness es
   **3-of-5** cuando hay 5 claves; en general exige mayoría estricta
   (`threshold × 2 > authorized_keys`), no 5-of-5: 5-of-5 no toleraría ningún
   verificador caído. Test E2E: `iter79_correctness_e2e_3_de_5_certifica_paga_y_negativos`.
2. **Q2 — default 3-of-5**: cambiado a **3** (`AUDIT_CERT_DEFAULT_THRESHOLD`);
   con 2 veredictos no hay `AUCC1`, con 3 sí (test E2E). El operador puede
   fijar `2` explícitamente si solo tiene dos auditores; `POST …/commit` de
   correctness rechaza umbrales sin mayoría estricta (`2-de-5` → 400,
   `iter79_correctness_exige_mayoria_estricta`). Documentado en `ROLES_DUAL.md`.
3. **Q3 — TEE real**: diferido a **iter-80**. No hay hardware TEE en CI
   (`SGX`/`SEV-SNP`/`NVIDIA CC`); `ADR-025` y `privacy.rs` prohíben simular
   atestación (`TierA` fail-closed); la literatura 2026 (`TEE.Fail`, `DDRop`,
   «Attested Code, Unattested Behavior») confirma que la atestación no prueba
   correctness algorítmica. Un mock daría una falsa garantía de Art. 14.
4. **Q4 — soak 24 h**: entregado `scripts/soak_24h.sh` (checkpoint, log,
   manifest, `--duration-hours 24` por defecto, `--duration-seconds` para
   smoke, API key solo por entorno). **No ejecutado 24 h aquí** (GitHub
   Actions limita cada job a 6 h; no hay runner self-hosted en esta máquina
   con el modelo servido); solo `bash -n` y smoke de error/manifest.

## 6. Límites honestos de `iter-79`

- `AUCC1` prueba que `≥ umbral` verificadores registrados re-ejecutaron la
  muestra determinista y sus huellas `TOPLOC` coincidieron dentro de
  tolerancia. **No** prueba decode/sampling, ni chunks no muestreados, ni la
  identidad del modelo sin confiar en receipt/pesos, ni Art. 14/seguro.
- Colusión `≥ threshold` verificadores no se detecta (limitación estructural
  del quórum; `3-de-5` con `f=0,2`: `5,8 %` de quórum malo).
- El E2E usa activaciones sintéticas y `verify_toploc` (self-consistency);
  **no** se midió verificación de correctness con pesos reales/GPU. El coste
  `MCP` (`4,61 h` causales a 128k para `gpt-oss-20b` a `1 TFLOP/s`) sigue
  siendo el límite físico para contextos largos.
- `AUCT1`/`AUCV1`/`AUCC1`/`AUPC1` son appends separados (no transaccionales);
  se reconcilian con el recovery idempotente al arrancar/on-read.
- `cu_used_milli` es declarado por el rico; el pago de correctness lo usa como
  base y el tope duro del fondo acota el riesgo.
- Sin DHT/push (polling HTTP), sin `If-None-Match`/304, WAN >2 y soak 24 h
  real sin ejecutar, fondo solo por `CLCR1`, TEE real en iter-80.

## 7. Verificación observada

Evidencia: `evidence/iter79-gates.log` — `5.002` bytes, `74` líneas LF,
`0` CR, sha256
`85a71d2fd77add05fa66ceba5c644b24b92c8d3dec340b517cc02dccfdd1f55e`.
Resultados observados en local:

- `FMT_EXIT=0`, `CORE_NODEFAULT_EXIT=0`, `NODE_NODEFAULT_EXIT=0`,
  `CLIPPY_WORKSPACE_EXIT=0`.
- `TESTS_EXIT=0`: `SUITES=27 PASSED=272 FAILED=0` con
  `cargo test --locked -p moev-core -p moev-gateway -p moev-node -p moev-prefill --profile ci-debug`
  (incluye `iter79_correctness_e2e_3_de_5_certifica_paga_y_negativos`,
  `iter79_recovery_aucc1_sin_aupc1_al_reiniciar`,
  `iter79_correctness_exige_mayoria_estricta`,
  `correctness::tests::correctness_aucc1_umbral_firmas_y_codec_estricto`,
  `credit::correctness_tests::liquidacion_correctness_doble_entrada_tope_y_aupc1`).
- Scripts: `VERIFY_PHYSICS_EXIT=0` (`VERIFY_PHYSICS_PASS`),
  `CALC_ONPATH_EXIT=0` (`CALC_ONPATH_PASS`), `SIM_RPC_EXIT=0`, `SIM_EXIT=0`
  y `SIM_O_EXIT=0` (`SIMULATE_UNTRUSTED_WORLD_PASS` en 17 dominios normal y
  `-O`).

CI remoto: PR [#51](https://github.com/Forja-orca/MoEV-V2/pull/51), run
`51475716964` **6/6 `success`** (gates, consensus, Windows MSVC, Miri,
aarch64 QEMU, cargo-audit); merge squash `ecaaf2f` en `main`. El PR de
documentación posterior registra este run y el merge en `LEDGER.md`.

CI remoto del PR de documentación (`iter-79-docs-ledger`): run
`51477995642` **6/6 `success`**; merge squash `main` registrado en
`progress.md` de la raíz del workspace.

No verificado en esta máquina: verificación de correctness con pesos
reales/GPU, loop 24 h, WAN >2 máquinas, TEE real.
