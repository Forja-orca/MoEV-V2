# AUDIT_ITER76.md — Roles duales operativos: auditor explícito, `AUDC1` y pago CU

- **Base:** `main` tras PR #43 (`5541737`, `iter-75`).
- **Entrada:** revisión de ojos nuevos del operador sobre `ONPATH_VS_OFFPATH.md`,
  `MULTI_CALL_PREFILL.md`, README y `credit.rs`: MoEV ya sirve inferencia
  (rico) y verificación (pobre) con la misma arquitectura; faltaban rol
  explícito, certificado agregado de auditores y pago CU de verificación.
- **Resultado:** `ADR-027`, `docs/ROLES_DUAL.md`, código en `moev-core`,
  `moev-gateway`, `moev-node`, simulación de 14 dominios y tests.

## 1. Contraste con el código (qué se confirmó y qué se corrigió)

| Afirmación de la revisión | Verificación en `main @ 5541737` |
|---|---|
| On-path (inferencia) / off-path (verificación) ya separados | Confirmado: `docs/ONPATH_VS_OFFPATH.md`, `MULTI_CALL_PREFILL.md`. |
| Off-path verifica con hash + firma + Merkle, sin FLOPs de modelo | Confirmado: receipts Ed25519 (`receipts.rs`, `receipt.rs`), `CTLF1`/`CTSH1` (`transparency.rs`), `AUDV1` (`audit.rs`) y `/v1/audit/{status,challenge,verdict}`. |
| Existe pago a auditores vía `Rol::Auditoria` (1,2×) | Parcialmente confirmado: `Rol::Auditoria.adr023_per_mille() = 1.200` y `cu_emitido_rh_milli` lo aplican sobre RH; **no había** función de pago por verificación muestreada ni tope contra el fondo. |
| El crédito por auditoría no estaba cuantificado con la precisión del prefill | Confirmado: `EscrowLedger::apply_verdict` ya reparte 20 % de la fianza *slashada* al auditor (por fraude probado), pero no existía recompensa por verificación `Valid`. |
| `moev daemon` y `moev-gateway` no tienen rol | Confirmado para `moev-gateway` (`role` no existía). `moev profile` ya existía con `prefill|decode|both`; se añadió `auditor`. `moev daemon` es el plano de control del comité: no se le añade rol (un auditor puro no lo necesita). |
| El certificado de N auditorías no estaba modelado | Confirmado: no existía tipo agregado, ni endpoint, ni `kind` de ledger. |
| «El pobre necesita solo CPU y tiempo» | Confirmado en código: `moev-gateway` depende solo de `moev-core`; el camino auditor no usa `moev-ffi` (el binario `moev` sí lo enlaza por `bench`). |

## 2. Cambios aplicados

- **`moev-core::role`**: `NodeRole::{Inference, Auditor, Hybrid}`, `parse`
  estricto, `as_str`, `can_infer`, `can_audit` + test.
- **`moev-core::audit`**:
  - `AuditCertificate` (`AUDC1`), `challenge_id_for`, `certificate_id`,
    `verify` (umbral ≥ 2, distintos, `Valid`, firmas estrictas, claves
    registradas, disjunción), `encode`, `decode_strict` (cota `MAX_CERT_VERDICTS = 64`).
  - Errores nuevos: `CertificateThreshold`, `DuplicateAuditor`,
    `UnknownAuditor`, `CertificateNotClean`.
  - Test `certificado_audc1_agrega_validos_y_rechaza_ataques`.
- **`moev-core::storage`**: `KIND_AUDIT_CERTIFICATE = 8`.
- **`moev-core::credit`**: `AUDIT_REWARD_MILLE = 100`, `cu_auditoria_milli`,
  `recompensa_auditoria_milli` con `AuditPayout` y tope duro en el fondo;
  test `pago_auditoria_fraccion_del_cu_auditado_y_tope_en_fondo`.
- **`moev-gateway`**:
  - Config: `role` (default `inference`), `audit_auditor_pubkeys`,
    `audit_certificate_threshold`; validación fail-closed (auditor sin
    `backend_url`, umbral `2..=64`, claves Ed25519 únicas, umbral ≤ claves).
  - CLI: `--role inference|auditor|hybrid`.
  - `GatewayError::RoleForbidden` (`403 inference_disabled_for_role`);
    `/message` y `/v1/chat/completions` rechazan en rol auditor sin tocar
    cuota; `/v1/models` vacío; `/health` con `node_role`, `can_infer`,
    `can_audit`; `/v1/audit/status` con conteo de certificados y constantes
    de pago.
  - `POST /v1/audit/certificate`: decodifica, verifica, deduplica
    (`seen_certificates`, reconstruido desde el ledger) y persiste `AUDC1`
    como `kind = 8` en `SessionLogQuota` (métodos nuevos en `QuotaReader`).
  - `decode_hex_vec` con tope de bytes.
  - Tests: config fail-closed, certificado 2-de-3/3-de-3 + persistencia +
    replay + firma alterada + hex inválido, y rol auditor sin inferencia.
- **`moev-node`**: `moev profile set auditor`; `saldo` cuenta `kind = 8`.
- **Simulación**: dominio 14 (`sim_dual_role_audit_economics`) en
  `scripts/simulate_untrusted_world.py` y §14 en
  `docs/SIMULATION_UNTRUSTED_WORLD.md`.
- **Docs**: `ADR-027`, `ROLES_DUAL.md`, `ONPATH_VS_OFFPATH.md` (sección de
  roles), `DECISIONES.md`, `SUPUESTOS.md` `S-64`, `CHANGELOG.md`, `LEDGER.md`,
  READMEs (badge `iter--76`).

## 3. Verificación (evidencia observada)

Log único: `evidence/iter76-gates.log` (`4 837 B`, 90 líneas LF, 0 CR, sha256
`07acd1857fdf0a7cf51f3abcc6248f9fd2e5145de2f82a66dd7e53c08a129388`).

- `cargo fmt --all --check`: `FMT_EXIT=0`.
- `cargo check --locked -p moev-core --no-default-features`: `CORE_NODEFAULT_EXIT=0`.
- `cargo clippy --all-targets --locked -- -D warnings -W clippy::pedantic
  -W clippy::nursery`: `CLIPPY_WORKSPACE_EXIT=0` (0 errores).
- `cargo test --locked -p moev-core -p moev-gateway -p moev-node --profile
  ci-debug`: **23 suites / 235 passed / 0 failed** (`TESTS_EXIT=0`),
  incluidos `role::tests`, `credit::tests::pago_auditoria_*`,
  `audit::tests::certificado_audc1_*`, los 3 tests `iter76_*` de gateway y el
  E2E QUIC de `moev-node` (`4 passed`, `18,14 s`).
- `python scripts/verify_physics.py` (`VERIFY_PHYSICS_EXIT=0`),
  `calc_onpath.py` (`CALC_ONPATH_EXIT=0`),
  `simulate_rpc_network.py --assert-physics` (`SIM_RPC_EXIT=0`),
  `simulate_untrusted_world.py` (`SIM_EXIT=0`) y `python -O` (`SIM_O_EXIT=0`):
  `SIMULATE_UNTRUSTED_WORLD_PASS` (14 dominios). Dominio 14: base
  `20.000 mCU` auditados → `2.000 mCU` por auditor (`4.000` total, `13,3 %`
  del fondo de `30.000`), ratio inferencia/auditores `237,5×`, crisis
  `p = 500‰` con tope `True` y pago `30.000 mCU`.
- CLI real: `moev profile set auditor` persiste `auditor` y `moev profile` lo
  muestra (`PROFILE_SET_EXIT=0`, `PROFILE_GET_EXIT=0`);
  `moev-gateway --role bogus` sale con `2` y mensaje de roles válidos.
- CI real: PR [#44](https://github.com/Forja-orca/MoEV-V2/pull/44) (merge `27fe616`), CI `51423429891` (`6/6 success`: consensus, gates, aarch64 QEMU, windows-msvc, Miri, cargo-audit).

## 4. Límites honestos y backlog

- **No implementado:** loop cliente desatendido del auditor (descargar
  receipt, recomputar muestra, firmar y enviar); liquidación automática del
  pago de auditoría al cierre de sesión (la función y el tope existen; el
  fondo ya se retiene); endpoint de lectura individual de certificados por
  `receipt_hash` (hoy: conteo en `/v1/audit/status` + registros en el ledger).
- **No cambiado:** ruta on-path, consenso HotStuff-2, daemon, economía de
  inferencia (`distribuir_cluster_cu`).
- **Beta multi-call prefill** sigue documentada y sin implementar
  (`docs/MULTI_CALL_PREFILL.md`).
- Backlog anterior vigente: `CTLF1` persist-before-commit, rotación de
  `seen_cluster_sessions`, timeout SSE `blocking_send`, gate `cargo test` +
  SBOM por artefacto en `release.yml`, slider de contribución y ociosidad en
  `moev-desktop`, Dependabot sin revisar.
- No verificado: WAN >2 máquinas, soak 24 h, TEE real, `qwen3-235b-a22b`/Qwen4.
