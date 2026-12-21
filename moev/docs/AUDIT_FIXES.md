# AUDIT_FIXES.md — cierre de la auditoría externa (iter-37)

Estado: **iter-37, 2026-12-19**. Cada fila: el hallazgo de la auditoría
externa, el fix aplicado y el test adversarial que lo verifica (la puerta:
si alguien revierte el fix, el test falla — demostrado para los 5 críticos
en `evidence/iter37-b7-adversarial.log`).

| ID | Hallazgo (auditoría externa) | Fix aplicado (iter-37) | Test que lo verifica | Evidencia |
|---|---|---|---|---|
| P0-1 | `on_proposal` acepta forks a la altura del `high_qc` (check antiguo `parent.height < qc.height` dejaba pasar `parent.height == qc.height` con `parent != qc.block`) | `on_proposal` camina ancestros desde el padre hasta `qc.height` y exige que el ancestro sea `qc.block` (iter-42). Rechaza el fork a la altura certificada y cualquier descendiente de un fork por encima; admite el avance honesto sobre la cadena certificada (liveness ISS-5) | `adversarial_negative::proposal_extiende_fork_a_high_qc_height_rechazada` + `proposal_descendant_of_fork_above_high_qc_rejected` | `evidence/iter37-b7-adversarial.log` + suite iter-42 |
| P0-2 | `apply_qc_commit` es one-chain pero el comentario decía "dos-cadenas"; sin ADR | Comentario corregido (4 puntos del crate) + `docs/ADR-020-commit-rule.md` (Aceptado, 3 asunciones explícitas, two-chain como trabajo futuro) | `adversarial_negative::commit_rule_one_chain_asunciones_documentadas` (comprueba ADR + comentario; falla si se reintroduce "dos-cadenas") | `evidence/iter37-b2-p0.2-adr020.log` |
| P0-3 | `ErasureCode::new` sin bounds y bug `y = k + j` en `generator_row` (cuando `r > k`, `x ⊕ y = 0` y `gf_inv(0)=1` rompía MDS) | Fix raíz en iter-42: `y = (r + j) as u8` (disjunto de `x ∈ {0..r-1}` para **todo** `k + r ≤ 255`) + `assert_ne!(a, 0)` en `gf_inv`, desbloqueando `RS(30,10)` | `rotation_adversarial::erasure_code_bounds` + `erasure::tests::rs_30_10_sobrevive_20_perdidas` | iter-37 + iter-42 |
| P0-4 | `MbbPlan::validate` aceptaba planes con `μ_B < λ` (sin sostenimiento post-solape) — ley D1b: pico `ε·λ·(W−H)` desborda el buffer | Cerrado en iter-35 (`SostenimientoInsuficiente`, frontera inclusiva `μ_B = λ`); aquí queda la puerta adversarial | `rotation_adversarial::plan_referencia_rechaza_mu_b_insuficiente_post_ventana` | iter-35 + `evidence/iter37-b7-adversarial.log` (revert→FAIL ✓) |
| P0-5 | `MbbHandoff::new` usa `debug_assert!` — bypass del guard en release (el perfil en que corre el motor) | `assert!` en `new()` — panic fail-closed también en release | `rotation_adversarial::mbb_handoff_new_panics_con_plan_invalido` (catch_unwind: plan inválido → panic; válido → no) | `evidence/iter37-b7-adversarial.log` (revert→FAIL ✓ en release) |
| P1-1 | Tests Sybil de la DHT cuentan en el bucket EQUIVOCADO (doble hash: el perfil insertado lleva `id = hash(pk)` y el invariante recalculaba `pk`) | `properties.rs::prop_sybil_capped_by_asn` y `pentest_sybil.rs::pentest_dht_sybil_admision` verifican el cap sobre el `node_id` REAL insertado | Las propias suites corregidas (`properties` ×1000 casos + `pentest_sybil`) — el cap se verifica sobre el bucket real | suites moev-dht EXIT 0 |
| P1-2 | Semántica de `verify.rs` (fixture de sesión especulativa) no estaba declarada como limitación | Documentado en LEDGER iter-37 §"Lo no verificado": los receipts de `verify.rs` son del path especulativo local (TinyModel/comité local), NO el path de consenso distribuido; F3 usa `moev_core::committee` | — (documental, sin test aplicable) | LEDGER.md iter-37 |
| P1-3 | `on_vote` permite re-voto tras QC (el bucket `pending` se vacía al formar QC y el duplicado no se ve) | `voted: BTreeMap<u64, BTreeSet<NodeId>>` persistente: registro ANTES del bucket, sobrevive a la formación del QC; el check del bucket queda como segunda barrera | `adversarial_negative::no_doble_voto_misma_altura_tras_qc` (R1 re-vota el fork A' con firma válida → `BadVoter`) | `evidence/iter37-b7-adversarial.log` (revert→FAIL ✓) |

## Integraciones de iter-37 fuera de la tabla P0/P1

| Ítem | Qué | Test |
|---|---|---|
| B8 | `SessionLogQuota` — cuota persistente con rechazo fail-closed de ledger corrupto | `gateway_quota_persiste_tras_reinicio`, `gateway_quota_session_log_corrupto_se_rechaza` |
| B9-B12 | `moev-desktop` (egui, gateway embebido, 4 pantallas, modal key, banner volátil) | 6 tests de ViewModel en `moev-desktop/tests/viewmodels.rs` |
| FASE 2 | 7+2 tests adversariales como gate de CI | `cargo test -p moev-consensus --test adversarial_negative` + `cargo test -p moev-core --test rotation_adversarial` (paso `adversarial-tests` en CI) |
| iter-42 | `moev-consensus::on_vote` indexaba `pending` solo por `height` (no `(height, block)`): 1 voto bizantino de fork paralizaba la altura `h`; `on_proposal` no caminaba ancestros sobre `high_qc.height` | `pending: BTreeMap<(u64, [u8; 32]), Vec<Vote>>` + walk de ancestros hasta `qc.height` | `adversarial_negative::byzantine_single_fork_vote_does_not_stall_liveness` + `proposal_descendant_of_fork_above_high_qc_rejected` | suite iter-42 |

## Nota sobre P0-1 (desviación documentada del diff literal)

El diff literal de la auditoría (`parent.height >= qc.height && parent !=
qc.block`) también rechaza el avance honesto más allá del `high_qc` (tip
sin QC aún) — rompe liveness en `iss5_block_sync` (paso [5]: R1 con tip h2
y `high_qc` h1 no puede proponer h3). El predicado aplicado en iter-42
(caminar ancestros hasta `qc.height` y exigir `ancestro == qc.block`)
rechaza el mismo ataque del informe y además cualquier descendiente de un
fork por encima del `high_qc`, sin romper liveness (iss5 PASA).
Justificación de seguridad en el comentario de `on_proposal` y en la
entrada iter-42 del LEDGER.
