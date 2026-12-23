# AUDIT_ITER77.md — Dualidad operativa: loop `moev auditor start`, liquidación `AUPA1` y `GET` de certificado

- **Base:** `main` tras PR #46 (merge `755f976`, `iter-77a`), sobre `eb3f79a` (`iter-76`).
- **Entrada:** revisión de `iter-76`: firma rol + certificado + pago como
  *diseño*, no como *dualidad operativa*; eleva a P0 los huecos A (loop
  desatendido del auditor), B (liquidación del pago al crear `AUDC1` con doble
  entrada), C (`GET /v1/audit/certificate/{receipt_hash}` con auth y caché) y D
  (decidir quién ejecuta el loop; recomienda `moev auditor start`). Pide dos
  PRs atómicos y aclarar en docs que el pago se trunca sin deuda.
- **Resultado:** PR-A (loop, PR #46) y PR-B (liquidación + `GET`, este PR).

## 1. Cierre de los huecos A–D

| Hueco | Decisión / cierre | Dónde | Prueba |
| --- | --- | --- | --- |
| A — loop desatendido | `moev auditor start` consulta `GET /v1/audit/work`, verifica y firma `AUDV1`, lo envía; el gateway agrega `AUDC1` al umbral | `moev-gateway::auditor`, `moev-node` (`auditor`), `routes.rs` | `auditor::tests::*`, E2E `iter77_loop_auditor_2_auditores_auto_certifica_y_work_vacio` |
| B — liquidación | `AuditFundLedger` de doble entrada; al persistir `AUDC1` se liquida y persiste `AUPA1` (`kind = 9`); una vez por certificado y por receipt; tope con truncamiento sin deuda | `moev-core::credit`, `storage.rs`, `bridge.rs`, `routes.rs` | `credit::tests::liquidacion_auditoria_*`, E2E `iter77b_liquidacion_doble_entrada_get_certificado_y_etag` |
| C — certificado consultable | `GET /v1/audit/certificate/{receipt_hash}` (auth Bearer), `200` con `AUDC1` completo, `404` si no hay, `ETag` y `Cache-Control: public, max-age=31536000, immutable` | `routes.rs` | E2E `iter77b_*` (401/404/200/ETag/caché); `/health` conserva `no-store` |
| D — quién ejecuta | Opción 1: **CLI trabajador + gateway API** (`moev auditor start`); el gateway no inicia conexiones salientes; `moev daemon` no tiene `--role` | `docs/ROLES_DUAL.md`, `ADR-027` | CLI real en `evidence/iter77a-gates.log` |

## 2. Respuesta a §4 de la revisión (incertidumbre y tope)

- **Aceptado y cableado el tope duro**: el pago es
  `min(10 % × cu_auditado × auditores, fondo disponible)`. Si el deseo supera el
  fondo, se paga el fondo (`capped = true`); el exceso y el polvo **no se
  emiten ni crean deuda exigible ni garantía**. Fondo en 0 → pago 0 (`capped`,
  sin saldo negativo). El derecho del auditor es `≤ 10 %` del CU auditado y
  `≤` fondo publicado. Queda escrito en `ADR-027` (addendum), `SUPUESTOS.md`
  `S-65` y `docs/ROLES_DUAL.md`, y expuesto en `/v1/audit/status`
  (`audit_pool_no_debt: true`, `audit_pool_remaining_milli`,
  `audit_paid_total_milli`, `auditor_balances_milli`,
  `audit_pool_conserves`).
- **Ejemplo del revisor con 2 auditores**: bruto `1.000.000 mCU` → fondo
  `30.000 mCU`; 100 sesiones × 20 CU (`2.000.000 mCU` auditados) → deseo
  `2 × 10 % × 2.000.000 = 400.000 mCU` ≫ `30.000` → se pagan `30.000 mCU`
  (`15.000` por auditor) y `370.000 mCU` **no se deben**. (Con 1 auditor el
  deseo sería `200.000 mCU`; el tope aplica igual.)
- **Incertidumbre económica**: es deliberada. El auditor consulta el fondo
  disponible antes de trabajar (`/v1/audit/status`); su pago es variable y no
  garantizado.
- **Doble entrada** (`AuditFundLedger::conserves`):
  `gross_settled = net_pool_settled + mirror_fee + audit_fund_retained`
  (el fondo **no es emisión nueva**: `audit_fund = floor(gross × 30‰)` sale del
  fee ya retenido); `audit_fund_retained = audit_fund_remaining + paid_total`;
  `paid_total = Σ auditor_balances`. `cu_auditado = receipt.cu_used_milli`.

## 3. Cambios

### PR-A — loop desatendido (PR #46, merge `755f976`, CI `51445410654` 6/6)

- `moev-core::audit`: `SAMPLING_CHALLENGER_ID = u64::MAX` (retador reservado
  del muestreo protocolario).
- `moev-gateway`: `node_id` en config (default `1`, `1..u64::MAX-1`);
  `GET /v1/audit/work` (auth, receipts muestreados `p0 = 20‰` sin `AUDC1`,
  ventana 24 h, desafío determinista `challenger = SAMPLING_CHALLENGER_ID`,
  `created_ts_secs = receipt.ts_secs`, receipt + prueba de inclusión RFC 6962 +
  checkpoint); `POST /v1/audit/verdict` acumula `Valid` de
  `audit_auditor_pubkeys` y auto-agrega/persiste `AUDC1` al umbral (respuesta
  con `certificate_persisted`, `certificate_id_hex`); caché
  `certificates_by_receipt`; `moev-gateway` compila sin `os-keychain`.
- `moev-gateway::auditor`: worker bloqueante (`ureq`) que valida
  `challenge_id`, firma Ed25519 y `leaf_hash` del receipt, inclusión contra la
  raíz del checkpoint firmado (misma pubkey que el receipt), ventana y
  disjunción; firma `AUDV1` (`Valid` / `MismatchUnattributed`) y lo envía;
  `http://` solo loopback; `https://` para red.
- `moev-node`: subcomando `moev auditor start --rich-url URL --node-id N
  [--key-file|--data-dir|--interval-secs|--once]` (feature `auditor`, default);
  API key solo por `MOEV_AUDITOR_API_KEY`; semilla de 32 B creada 0600.
- Docs: addendum `ADR-027`, `ROLES_DUAL.md`, `ONPATH_VS_OFFPATH.md`.

### PR-B — liquidación `AUPA1` y `GET` de certificado (este PR)

- `moev-core::credit`: `fee_auditoria_milli`, `AuditFundLedger`
  (`credit_settlement`, `settle_certificate`, `auditor_balance`, `conserves`),
  `AuditSettlement`, `AuditPayoutRecord` `AUPA1` (`encode`, `decode_strict`,
  `apply_to`; `1..=64` auditores, `MAX_PAYOUT_AUDITORS = 64`).
- `moev-core::storage`: `KIND_AUDIT_PAYOUT = 9`.
- `moev-gateway::bridge`: `record_audit_payout`, `audit_payout_records`,
  `audit_payout_count` en `QuotaReader` / `SessionLogQuota` (default no-op en
  `VolatileQuota`).
- `moev-gateway::receipts`: `ReceiptSigner::find_by_receipt_hash`.
- `moev-gateway::routes`:
  - `persist_certificate_if_new` → persiste `AUDC1`, guarda caché y llama a
    `settle_after_certificate` (bajo `settlement_lock`):
    reconstruye `AuditFundLedger` desde `CLCR1` + `AUPA1`, liquida y persiste
    `AUPA1` si `applied`.
  - `POST /v1/audit/certificate` y respuesta de auto-cert en
    `/v1/audit/verdict`: `audit_paid_total_milli` (y `cu_auditado_milli`,
    `audit_paid_per_auditor_milli`, `audit_pool_capped`,
    `audit_settlement_applied`, `audit_payout_kind` en el `POST`).
  - `GET /v1/audit/certificate/{receipt_hash}` (auth): `200` con `AUDC1`
    canónico, `ETag: "<certificate_id_hex>"` y `Cache-Control: public,
    max-age=31536000, immutable`; `404` si no hay o hex inválido.
  - Middleware: `Cache-Control: no-store` pasa a `or_insert` (el resto de
    respuestas lo conserva).
  - `/v1/audit/status`: `audit_gross_settled_milli`,
    `audit_net_pool_settled_milli`, `audit_pool_mirror_fee_milli`,
    `audit_pool_retained_milli`, `audit_pool_remaining_milli`,
    `audit_paid_total_milli`, `auditor_balances_milli`,
    `audit_payouts_persisted`, `audit_payout_kind`, `audit_pool_conserves`,
    `audit_pool_no_debt`.
- Simulación: dominio 15 `sim_audit_fund_settlement` (15 dominios) y §15 en
  `SIMULATION_UNTRUSTED_WORLD.md`.
- Docs: `ADR-027` addendum completo, `ROLES_DUAL.md`, `ONPATH_VS_OFFPATH.md`,
  `SUPUESTOS.md` `S-65`, `DECISIONES.md`, `CHANGELOG.md`, `LEDGER.md`,
  `README.md`/`README.es.md` (badge `iter--77`, nota `moev daemon` sin
  `--role`), este informe.

## 4. Verificación observada

- **`evidence/iter77a-gates.log`** (`4 374 B`, 68 líneas LF, 0 CR, sha256
  `03a57563f5934211759c009099756a45cc76bbd647d5cd0a73e96918a66e921e`):
  fmt `0`, `moev-core --no-default-features` `0`, `moev-node
  --no-default-features` `0`, clippy workspace estricto `0`, tests
  `moev-core`+`moev-gateway`+`moev-node` ci-debug **23 suites / 238 passed /
  0 failed** (`iter77_loop_*`, `auditor::tests::*`), scripts Python y sim 14
  dominios (normal y `-O`) OK; CLI real `moev auditor`: usage `2`, sin key
  `2`, `http://` remoto `2`, `--node-id 0` `2`, loopback inalcanzable `1` con
  semilla de 32 B creada y pubkey estable entre ejecuciones.
- **`evidence/iter77b-gates.log`** (`4 029 B`, 61 líneas LF, 0 CR, sha256
  `fd3c064e218c62a175b5b6255f6b516d20ca12a1e44f662394ba2b17015d1a31`):
  fmt `0`, `moev-core --no-default-features` `0`, `moev-node
  --no-default-features` `0`, clippy workspace estricto `0`, tests
  `moev-core`+`moev-gateway`+`moev-node` ci-debug **23 suites / 240 passed /
  0 failed** (`liquidacion_auditoria_doble_entrada_tope_sin_deuda_y_replay_aupa1`,
  `iter77b_liquidacion_doble_entrada_get_certificado_y_etag`), scripts Python
  y sim 15 dominios (normal y `-O`) OK. Dominio 15: bruto `800.000` → fondo
  `24.000`, base `8.000` (`4.000`/auditor), crisis con tope `16.000`
  (`8.000`/auditor), fondo `0` paga `0` sin deuda; `retenido = disponible +
  pagado`, saldos `12.000` por auditor.
- E2E `iter77b_*`: gateway real en loopback con `SessionLogQuota`; chat
  `high` con `X-Cluster-Id` (`800.000 mCU`, `CLCR1`), receipts `tiny` hasta
  muestreo, dos workers reales (`node_id` 2 y 3), `AUDC1` + `AUPA1` por job,
  `/v1/audit/status` con doble entrada (`remaining + paid == retained`,
  `net + mirror + retained == gross`), `GET` 401/404/200 con `ETag` y caché
  inmutable, re-POST del certificado `400` sin doble pago, `/health`
  `no-store`, `/v1/audit/work` vacío.
- CI real: PR-A #46, run `51445410654` (`6/6 success`: gates, consensus,
  windows-msvc, Miri, aarch64 QEMU, cargo-audit); PR-B #47 (merge `eaf1975`),
  run `51449337090` (`6/6 success`).

## 5. Límites honestos

- **Descubrimiento**: polling HTTP al gateway rico con la API key Bearer
  compartida; sin DHT ni push; el operador pasa `--rich-url` (no hay
  descubrimiento automático del rico).
- **Trabajo del auditor**: verifica integridad (firma, `leaf_hash`, inclusión
  RFC 6962, ventana, disjunción); no recomputa tokens del modelo (el nodo pobre
  no tiene pesos).
- **Escala**: sin loop 24 h en máquinas reales ni WAN >2 máquinas; sin TEE
  real; sin `If-None-Match`/304 (el `ETag` es estable; la caché es de
  cliente/proxy).
- **Financiación del fondo**: solo se acredita con liquidaciones de clúster
  (`X-Cluster-Id` o `cluster_id`) en el gateway rico; sin clúster el fondo es 0
  y los certificados pagan 0 sin deuda. El gateway no financia el fondo con
  chats sueltos.
- **Atomicidad**: `AUDC1` (`kind = 8`) y `AUPA1` (`kind = 9`) son dos appends;
  un fallo de disco entre ambos deja el certificado sin liquidar y no hay
  reintento automático. Un certificado de un receipt ausente de memoria paga 0
  sin registro (`settlement: None`).
- **Auto-certificación**: exige `audit_auditor_pubkeys` y umbral en el gateway
  rico; sin claves configuradas no hay `AUDC1` automático (el `POST` manual
  también las exige).
- **Rol**: `moev daemon` no tiene `--role` (plano de control del comité); el
  auditor puro vive en `moev-gateway --role auditor` + `moev auditor start`.
- **Backlog previo vigente**: `CTLF1` persist-before-commit, rotación
  `seen_cluster_sessions`, timeout SSE `blocking_send`, gate `cargo test` +
  SBOM en `release.yml`, slider desktop, Dependabot #3–#6/#34 sin revisar.
  Beta multi-call prefill sin implementar.
- **No verificado**: WAN >2 máquinas, soak 24 h, TEE real,
  `qwen3-235b-a22b`/Qwen4.

## 6. Veredicto

Los huecos A–D quedan cerrados: el auditor ejecuta un loop desatendido
(`moev auditor start`), el pago se liquida al crear `AUDC1` con doble entrada y
truncamiento sin deuda, y el certificado se descarga individualmente con auth,
`ETag` y caché inmutable. La dualidad es operativa en loopback y con tests
reales de gateway + worker; los límites de red, escala y atomicidad quedan
declarados arriba.
