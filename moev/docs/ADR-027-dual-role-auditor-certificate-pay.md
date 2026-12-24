# ADR-027 — Roles duales: auditor explícito, certificado `AUDC1` y pago CU de auditoría

- **Estado:** aceptado (`iter-76`, 2026-12-23); operativo con addendum `iter-77` (2026-12-23).
- **Contexto:** la spec v1.1 y `docs/ONPATH_VS_OFFPATH.md` ya separan dos planos:
  on-path (inferencia: comité de decode/prefill + gateway) y off-path
  (verificación: receipts, Merkle, transparencia, auditoría `AUDV1`). Un nodo
  con cómputo (rico) sirve inferencia; un nodo sin GPU (pobre) verifica
  receipts y pruebas sin recomputar el modelo. La revisión de ojos nuevos
  (`docs/AUDIT_ITER76.md`) confirmó la arquitectura y señaló tres piezas que
  faltaban para que la dualidad fuese operativa y verificable:
  1. rol de auditor explícito en la configuración del nodo;
  2. certificado agregado de `N` auditores («prueba de compliance» del rico);
  3. pago CU por verificación cuantificado y acotado.

## Decisión

### 1. Rol explícito (`moev_core::role::NodeRole`)

- `NodeRole::{Inference, Auditor, Hybrid}` con `as_str`, `parse` estricto
  (`inference | auditor | hybrid`), `can_infer` y `can_audit`.
- `moev-gateway`: clave TOML `role` (default `inference`) y flag
  `--role <rol>` (sobrescribe la config antes de `validate()`).
  - `role = "auditor"` **no admite** `backend_url` (fail-closed en
    `GatewayConfig::validate`).
  - En un gateway `auditor`: `/v1/chat/completions` y `/message` responden
    `403 inference_disabled_for_role`; `/v1/models` devuelve lista vacía;
    `/health` declara `node_role`, `can_infer`, `can_audit`.
  - `/v1/audit/*`, `/v1/receipts/*` y `/v1/transparency/*` siguen disponibles:
    son las herramientas del nodo auditor.
- `moev profile set auditor` se acepta además de `prefill|decode|both`
  (`moev-node`, perfil local del operador).
- Un auditor puro **no necesita** GPU, pesos, `moev-ffi` ni `moev daemon`
  (este es el plano de control BFT del comité): `moev-gateway` depende solo de
  `moev-core` y corre en CPU modesta.

### 2. Certificado agregado `AUDC1` (`kind = 8`)

- `moev_core::audit::AuditCertificate`:
  `receipt_hash`, `accused_node_id`, `challenger_node_id`,
  `created_ts_secs`, `verdicts: Vec<AuditVerdict>`.
- `challenge_id` se **recalcula** con `challenge_id_for()` (misma preimagen que
  `AuditChallenge`): el certificado es autocontenido y no confía en el emisor.
- `verify(keys, threshold)` exige:
  - umbral efectivo `max(threshold, 2)` (`AUDIT_CERT_MIN_AUDITORS = 2`);
  - todos los veredictos `VerdictKind::Valid` (es prueba de cumplimiento, no
    un sumario mixto; cualquier otro veredicto → `CertificateNotClean`);
  - mismo `challenge_id` y mismo acusado que el certificado;
  - un solo veredicto por `auditor_node_id` (`DuplicateAuditor`);
  - clave registrada (`UnknownAuditor`), auditor ≠ acusado (`NotDisjoint`) y
    firma Ed25519 estricta (`BadSignature`).
- Formato binario canónico `AUDC1` (`AUDIT_CERT_MAGIC`):
  `[AUDC1 5][receipt 32][acusado 8][retador 8][ts 8][count u16][veredictos × 122]`.
  `decode_strict` rechaza magia, longitud, `count` fuera de `1..=64`
  (`MAX_CERT_VERDICTS`), bytes sobrantes y `kind` inválido. Tope
  `AUDIT_CERT_MAX_BYTES = 7.871 B`.
- Gateway: `POST /v1/audit/certificate` (auth Bearer) recibe
  `{"certificate_hex": "..."}`, decodifica estricto, verifica contra
  `audit_auditor_pubkeys` (mapa `node_id = "<64 hex>"`) y
  `audit_certificate_threshold` (default `2`, `2..=64`), deduplica por
  `certificate_id = BLAKE3(encode())` (anti-replay, reconstruido al arrancar
  desde el ledger) y persiste en `SessionLog kind = 8`
  (`KIND_AUDIT_CERTIFICATE`) con tope `MAX_AUDIT_EVENTS = 10_000`.
  `GET /v1/audit/status` informa `audit_certificates_persisted`,
  `audit_certificate_threshold`, `audit_auditor_pubkeys_configured`,
  `audit_reward_per_mille` y `fee_audit_mille`.
- El pago por fraude ya existente (`EscrowLedger::apply_verdict`, 20 % de la
  fianza del defraudador al auditor) no cambia.

### 3. Pago CU por verificación (`moev_core::credit`)

- `AUDIT_REWARD_MILLE = 100`: cada auditor con veredicto `Valid` recibe el
  **10 %** del valor CU del trabajo auditado (`cu_auditoria_milli`).
- `recompensa_auditoria_milli(cu_auditado_milli, auditores, fee_disponible_milli)`
  → `AuditPayout { total_milli, per_auditor_milli, capped }` con **tope duro**
  en el fondo de auditoría ya retenido (`FEE_AUDIT_MILLE = 30‰`, 3 % del bruto
  en `distribuir_cluster_cu`). Conservación exacta:
  `total_milli <= fee_disponible_milli` y `total_milli = per_auditor × auditores`
  (el polvo y el exceso quedan en el fondo). No se emite CU nuevo.
- Economía base (`p0 = 20‰`, 2 auditores): pago esperado =
  `20‰ × 2 × 100‰ = 0,4 %` del bruto, `7,5×` por debajo del fondo del 3 %.
  Con bruto `1.000.000 mCU`: fondo `30.000 mCU`, auditado `20.000 mCU`,
  pago total `4.000 mCU` (`2.000` por auditor, 13,3 % del fondo). En crisis
  (`p = 500‰`) el deseo (`100.000 mCU`) excede el fondo → pago limitado a
  `30.000 mCU`.
- Asimetría coherente con la física: el rico cobra por inferencia (95 % del
  bruto tras tasas, repartido entre el clúster); los auditores cobran solo
  sobre la muestra auditada (`ratio 237,5×` en el caso base).

## Justificación

- Verificar es hash + firma + Merkle (microsegundos, 0 FLOPs de modelo); el
  cómputo caro es la inferencia. Un pago por verificación acotado al fondo de
  auditoría evita inflación y evita que un auditor acuñe CU sin trabajo.
- Un certificado `N-de-M` con umbral mínimo 2 y claves fijadas convierte la
  auditoría en una prueba presentable ante terceros (compliance, seguro,
  reputación) sin recomputar el modelo.
- El rol explícito permite desplegar nodos sin VRAM con la misma base de
  código y sin tocar la ruta crítica on-path.

## Addendum `iter-77` — loop desatendido, liquidación y certificado consultable

La revisión posterior de `iter-76` aceptó el diseño (rol + certificado + pago)
pero lo declaró **no operativo**: el auditor no verificaba solo, el pago no se
liquidaba y el certificado no se podía presentar individualmente. `iter-77`
cierra esos huecos en dos PRs.

### Loop del auditor (`moev auditor start`, `iter-77a`)

- **Quién lo ejecuta:** el CLI `moev auditor start` (`moev-node`), un proceso
  trabajador desatendido en el nodo pobre. La lógica vive en
  `moev-gateway::auditor` (sin keychain del SO ni GPU/pesos). El gateway sigue
  siendo API; el CLI es el trabajador.
- **Descubrimiento:** `GET /v1/audit/work` (auth Bearer) devuelve los receipts
  muestreados (`S-15`, `p0 = 20‰`) aún sin `AUDC1` y dentro de la ventana de
  fraude de 24 h, con un desafío determinista por receipt:
  `challenger_node_id = SAMPLING_CHALLENGER_ID = u64::MAX`,
  `created_ts_secs = receipt.ts_secs`; el gateway usa `node_id` (config,
  default `1`) como `accused_node_id`. Cada job incluye el receipt firmado y
  la prueba de inclusión RFC 6962 + checkpoint firmado.
- **Trabajo del auditor:** verifica `challenge_id`, firma Ed25519 y hash de
  hoja (`BLAKE3(0x00 || canonical_bytes)`) del receipt, prueba de inclusión
  contra la raíz del checkpoint (fijando `checkpoint.pubkey_hex ==
  receipt.pubkey_hex`), ventana temporal y disjunción; firma `AUDV1` `Valid`
  si todo cuadra o `MismatchUnattributed` si no, y lo envía a
  `POST /v1/audit/verdict`.
- **Agregación automática:** el gateway acumula los veredictos `Valid` de
  auditores de `audit_auditor_pubkeys`; al alcanzar
  `audit_certificate_threshold` construye `AuditCertificate`, lo verifica con
  las claves fijadas y lo persiste (`kind = 8`) una sola vez. La respuesta de
  `/v1/audit/verdict` incluye `certificate_persisted` y `certificate_id_hex`.
- **Credenciales:** la API key del gateway rico se lee de
  `MOEV_AUDITOR_API_KEY` (nunca por argumentos); la clave Ed25519 del auditor
  es un fichero semilla de 32 B (se crea 0600 si falta) y su clave pública se
  imprime al arrancar. `http://` solo se admite en loopback; para red, `https://`.

### Liquidación del pago y certificado consultable (`iter-77b`)

- **Doble entrada** (`moev_core::credit::AuditFundLedger`): cada `CLCR1`
  (`kind = 3`) acredita `gross = net_pool + mirror_fee + audit_fund` con
  `audit_fund = floor(gross × 30‰)` y `mirror_fee = fee − audit_fund`; cada
  `AUDC1` liquida una sola vez por `certificate_id` y una sola vez por
  `receipt_hash` con `recompensa_auditoria_milli(cu_auditado, auditores,
  fondo_disponible)`. Cuadres: `gross_settled = net_pool_settled +
  mirror_fee + audit_fund_retained`; `audit_fund_retained =
  audit_fund_remaining + paid_total`; `paid_total = Σ auditor_balances`.
  `cu_auditado = receipt.cu_used_milli` (si el receipt no sigue retenido en
  memoria: pago 0, sin registro).
- **Truncamiento sin deuda ni garantía**: si el deseo (`cu_auditoria ×
  auditores`) supera el fondo disponible, el pago se trunca al disponible
  (`capped = true`); el exceso y el polvo quedan en el fondo / se pierden para
  el auditor **sin crear deuda exigible ni garantía** (`audit_pool_no_debt:
  true`). Fondo en 0 → pago 0 marcado `capped`, sin saldo negativo. El
  auditor no tiene garantía de pago: su derecho es `≤ 10 %` del CU auditado y
  `≤` fondo disponible; el fondo disponible se publica antes de trabajar en
  `GET /v1/audit/status` (`audit_pool_remaining_milli`,
  `audit_paid_total_milli`, `auditor_balances_milli`, `audit_pool_conserves`).
- **Registro `AUPA1`** (`SessionLog kind = 9`, `KIND_AUDIT_PAYOUT`):
  `[AUPA1 5][cert 32][receipt 32][cu_auditado 8][per_auditor 8][total 8]
  [capped 1][count u16][auditores × (node_id 8, monto 8)]`; `1..=64`
  auditores, orden estricto; `decode_strict` valida importes, `total = per ×
  count`, `total ≤ deseo` y `capped = (total < deseo)`. El gateway persiste el
  `AUPA1` tras el `AUDC1` (auto-cert en `/v1/audit/verdict` o `POST
  /v1/audit/certificate`) y reconstruye el libro desde `CLCR1` + `AUPA1`.
- **`GET /v1/audit/certificate/{receipt_hash}`** (auth Bearer): devuelve el
  `AUDC1` canónico (`certificate_id_hex`, `challenge_id_hex`, `verdicts`,
  `certificate_hex`, ...), `ETag: "<certificate_id_hex>"` y `Cache-Control:
  public, max-age=31536000, immutable`; `404` si no hay certificado o el hash
  no es hex de 32 B. El middleware de seguridad usa `or_insert("no-store")`:
  el resto de respuestas conserva `no-store`.
- **Persistencia**: `AUDC1` (`kind = 8`) se escribe antes que `AUPA1`
  (`kind = 9`); no es una transacción: un fallo de disco entre ambas deja el
  certificado sin liquidar y no se reintenta automáticamente. El libro solo se
  financia con liquidaciones de clúster (`X-Cluster-Id` o `cluster_id`); sin
  ellas el fondo es 0 y los certificados pagan 0 sin deuda.
- **Límites vigentes tras `iter-77`**: descubrimiento por polling HTTP (sin
  DHT ni push); loop 24 h en máquinas reales sin medir; la auto-certificación
  exige `audit_auditor_pubkeys` y umbral en el gateway rico; sin
  `If-None-Match`/304 (el `ETag` es estable; la caché es del cliente/proxy).

## Addendum `iter-78` — recovery `AUDC1`→`AUPA1`, alcance del certificado y `MCP` beta

La revisión posterior a `iter-77` firmó la dualidad operativa en happy path
pero elevó dos P1: (a) un crash entre `AUDC1` (`kind = 8`) y `AUPA1`
(`kind = 9`) dejaba el certificado sin pago y el re-POST no lo liquidaba;
(b) faltaba documentar que el certificado prueba **integridad**, no
**correctness**. `iter-78` cierra ambos y añade la beta de prefill
multi-llamada (`MCP`).

### 1. Recovery idempotente

- `QuotaReader::receipt_json_snapshot()` expone los receipts persistidos
  (`kind = 0`); `SessionLogQuota` reconstruye los suyos al abrir.
- `settle_after_certificate` busca `cu_used_milli` en los receipts en memoria
  y, si el gateway reinició, en los persistidos **verificando firma Ed25519 y
  `leaf_hash`** contra `receipt_hash`.
- `recover_pending_audit_payouts` corre en `build_router` (arranque): liquida
  con `settlement_lock` y `audit_fund_ledger_strict` (fail-closed: un
  `CLCR1`/`AUPA1` ilegible impide liquidar en vez de ignorarse) los `AUDC1`
  sin `AUPA1`. Idempotente por `certificate_id`/`receipt_hash`.
- On-read: `GET /v1/audit/certificate/{hash}` y el replay de `POST
  /v1/audit/certificate` reintentan la liquidación pendiente antes de servir
  o responder duplicado. `GET /v1/audit/status` publica
  `audit_payouts_recovered`.
- Si no hay receipt en memoria ni en el ledger persistido, no se inventa CU:
  pago 0, sin deuda, con aviso; el certificado sigue consultable.
- `AUDC1` y `AUPA1` siguen siendo dos appends no transaccionales; el recovery
  los reconcilia (el doble pago es imposible por el libro y el conjunto de
  certificados pagados).

### 2. Qué certifica MoEV y qué no

- `docs/ROLES_DUAL.md` y este ADR fijan el alcance: `AUDC1` certifica firma
  Ed25519/no repudio, hash de hoja, inclusión RFC 6962, ventana de 24 h y
  umbral de auditores distintos `Valid`. **No** certifica correctness de
  tokens, `in_root`/`out_root`, `cu_used_milli` (declarado por el rico) ni
  completitud del log.
- Encaje prudente: evidencia técnica de *record-keeping* tamper-evident
  (**EU AI Act Art. 12**); **no** cubre **Art. 14** (supervisión humana) ni
  seguro de correctitud. La beta `MCP` y TEE son la vía para correctness.
- Umbral: `audit_certificate_threshold` default `2` (`2..=64`); para
  producción con 5 auditores se recomienda **3-de-5** (riesgo de quórum malo
  con `f = 0,2`: `26,3 %` en 2-de-5 vs `5,8 %` en 3-de-5; con `f = 0,3`:
  `47,2 %` vs `16,3 %`).

### 3. Beta de prefill multi-llamada (`MCP`, `moev-prefill::multicall`)

- Implementado el núcleo de verificación: `ChunkClaim` (huella `TOPLOC` por
  chunk), `TraceCommitment` (raíz Merkle RFC 6962), `select_chunks`
  determinista por `(root, receipt_hash)`, `ChunkOpening` con prueba de
  inclusión, `verify_claim_activations` tolerante, `tally_pool` con mayoría
  estricta (default `3-de-5`) y `PrefillCostModel` corregido (`H2..H7`).
- Coste honesto (`gpt-oss-20b`, `1 TFLOP/s`): `5 × 131.072` tokens = `78,64
  min` solo lineales; con atención causal = `4,61 h` (71,6 % atención);
  atención completa = `7,91 h` (83,4 %). `H4` (`5 × 4.000`): `144,00 s`
  lineales, `155,06 s` causales. `H6` KV `Q4`: `12.288 B/token` → `1,611 GB`
  (`1,50 GiB`) a 131k.
- Prueba real: Ring-Attention TCP (`run_tcp_ring_prefill`) sobre tensores
  sintéticos con 5 nodos; honesto pasa `TOPLOC`, bloque KV alterado se
  detecta. **Límite:** no cableado aún a receipts/`AUDC1`, sin benchmark con
  pesos reales/GPU; `TOPLOC` no detecta decoding especulativo barato; si
  `≥ threshold` verificadores coluden, el pool no lo ve. TEE real = roadmap
  `iter-79+`.

## Addendum `iter-79` — cableado `MCP`→gateway (`AUCT1`/`AUCV1`/`AUCC1`/`AUPC1`) y umbral default `3`

`iter-79` cierra el P1 de la revisión de `iter-78` (la beta `MCP` no estaba
cableada como servicio) sin fingir verificación con pesos reales ni TEE.

### 1. Tipos y persistencia (`kind = 10..13`)

- `AUCT1` (`kind = 12`, `KIND_AUDIT_TRACE`): traza `MCP` comprometida y
  validada por el gateway (`trace_id`, `receipt_hash`, `receipt_ts_secs`,
  `accused_node_id`, `chunk_tokens`, `calls`, `top_k`, `model_id`,
  `created_ts_secs`, `claims[]`). El gateway **recalcula** `TraceCommitment`
  (`from_claims`), valida geometría/`TOPLOC` y deriva `trace_id`; no acepta
  una raíz opaca. Límites: `1024` chunks, `2 MiB` de blob, `10.000` trazas.
- `AUCV1` (`kind = 11`, `KIND_AUDIT_CORRECTNESS_VERDICT`, 162 B): veredicto
  firmado por verificador (`Valid`/`Mismatch`, `overlap_mille`,
  `chunks_checked == sample_size`, `ts_secs`) atado a `trace_id`,
  `receipt_hash` y acusado; disjunción obligatoria.
- `AUCC1` (`kind = 10`, `KIND_AUDIT_CORRECTNESS_CERTIFICATE`, ≤ `10.545 B`):
  certificado agregado con `≥ umbral` verificadores distintos `Valid` (firmas
  Ed25519 estrictas, misma traza, `chunks_checked` y acusado);
  `certificate_id = BLAKE3(encode())`; `GET
  /v1/audit/correctness/certificate/{trace_id}` (auth, `ETag`, caché
  inmutable).
- `AUPC1` (`kind = 13`, `KIND_AUDIT_CORRECTNESS_PAYOUT`): liquidación de
  correctness con el mismo fondo y tope duro que `AUPA1`, tasa
  `CORRECTNESS_REWARD_MILLE = 100` (`10 %` del CU auditado por verificador),
  dedup separado por `certificate_id` y `receipt_hash` (un receipt puede
  cobrar integridad y correctness).

### 2. Flujo y quórum

- `POST /v1/audit/correctness/commit`: exige `audit_auditor_pubkeys` no vacío
  y umbral con **mayoría estricta** (`threshold × 2 > claves autorizadas`),
  receipt propio en memoria, `model_id` igual al del receipt, ventana de
  fraude de 24 h, `calls` `1..=64`, `top_k` `1..=256`, `chunk_tokens`
  `1..=32768`, claims consecutivos (`start = i·chunk_tokens`, no finales
  llenos). Idempotente por `trace_id`.
- La muestra la sirve el gateway: `GET
  /v1/audit/correctness/sample/{trace_id}` (o `/work` con trazas sin
  certificado dentro de 24 h, máx. 64) devuelve `calls` índices
  `select_chunks(root, receipt_hash, calls, chunk_count)` con apertura RFC
  6962 y `TOPLOC` JSON. El rico no elige la muestra.
- `POST /v1/audit/correctness/verdict`: clave registrada para el
  `auditor_node_id`, firma Ed25519 estricta, ventana de fraude en `ts_secs`,
  `chunks_checked == sample_size`, `Valid ⇒ overlap_mille ≥ 750`
  (`TopLocTolerance`), dedup `(trace_id, auditor_node_id)`; `Mismatch` se
  persiste pero no suma ni paga; traza ya certificada → 400. Al alcanzar el
  umbral, el gateway agrega `AUCC1`, lo persiste y liquida `AUPC1`.
- **Umbral default `3`** (`AUDIT_CERT_DEFAULT_THRESHOLD`), configurable
  `2..=64`; el operador puede fijar `2` si solo tiene dos auditores. Para
  correctness el umbral debe ser mayoría estricta (`3-de-5`, no `5-de-5`: con
  un verificador caído no habría certificado). `2-de-5` puede tener quórums
  disjuntos (`2q − N > f` no se cumple con `N = 5, q = 2, f = 1`).
- Recovery: `recover_pending_correctness_payouts` en `build_router`, on-read
  en `GET …/correctness/certificate/{trace_id}` y replay de `AUCC1`; mismo
  `settlement_lock` y `audit_fund_ledger_strict` (ahora también aplica
  `AUPC1`); `/v1/audit/status` publica umbral, mayoría estricta, contadores
  `audit_traces_persisted`, `audit_correctness_{verdicts,certificates,payouts}_persisted`,
  `audit_correctness_payouts_recovered`, `audit_correctness_paid_total_milli`,
  `auditor_correctness_balances_milli` y `audit_correctness_reward_per_mille`.
- Contabilidad: `audit_fund_retained = remaining + paid_total +
  paid_correctness_milli`; `paid_correctness_milli = Σ
  correctness_balances_milli`; el fondo sigue siendo el `3 %` retenido y no
  se emite CU nuevo.

### 3. Límites de `AUCC1`

`AUCC1` prueba que `≥ umbral` verificadores registrados re-ejecutaron la
muestra determinista y sus huellas `TOPLOC` coincidieron dentro de
tolerancia. **No** prueba decode/sampling, ni chunks no muestreados, ni la
identidad del modelo sin confiar en receipt/pesos, ni Art. 14/seguro; con `≥
umbral` verificadores coludidos no se detecta. TEE real se difiere a
`iter-80` (sin hardware TEE en CI; `ADR-025` prohíbe simular atestación).
Soak 24 h: wrapper `scripts/soak_24h.sh` entregado; la ejecución de 24 h no
se hace en CI (límite 6 h/job).

## Consecuencias y límites honestos (`iter-76`)

- No cambia la ruta on-path ni el consenso (`moev-consensus` intacto).
- El **loop cliente del auditor** (descargar receipt + prueba, recomputar la
  muestra, firmar `AUDV1` y enviarlo) sigue siendo trabajo manual/script:
  esta iteración añade el tipo, la verificación, la persistencia y el pago
  modelado, no un binario `moev auditor` desatendido.
- El pago (`recompensa_auditoria_milli`) está en `credit.rs`, simulado
  (dominio 14) y expuesto en `/v1/audit/status`; **no** se liquida aún de
  forma automática en `distribuir_cluster_cu` (el fondo se retiene, pero el
  reparto a auditores no está cableado al cierre de sesión).
- `moev daemon` no tiene `--role`: es el plano de control de comités; un
  auditor puro no lo necesita.
- El binario `moev` (`moev-node`) enlaza `moev-ffi` por su subcomando `bench`;
  el camino auditor puro es `moev-gateway` (`role = "auditor"`, solo
  `moev-core`) o un cliente HTTP.

> Nota `iter-77`: el addendum de arriba supera los tres primeros límites de
> `iter-76` (loop desatendido, liquidación automática y `GET` individual);
> siguen vigentes los límites del addendum y que `moev daemon` no tiene
> `--role`.

## Addendum `iter-85` — colateral de ganancias, bounty al delator y muestreo estratificado (`MUT-E1`)

`iter-85` (`ADR-032`) añade primitivas de economía de auditoría para
contribuyentes sin recursos y mejora el muestreo:

- **OIM (`arXiv:2611.01865 §5`):** `OimAuditParams` con `γ=1`, `d=0,9`,
  `κ=2`, `W=24 h`; `p_ppm = ceil(1.000·κγ·r/(d·(B+E)))`, arranque en frío
  `p_j = min{1, κγ/(d(j+B/r))}` con `E_j=j·r` y primera tarea auditada,
  fianza mínima `B ≥ max(0,γ/d−1)·r` (112 mCU para `r=1 CU`), carga en régimen
  `2,2222` auditorías/trabajador/día con `W=24 h` (`0,3175` con 7 días) y
  factibilidad `f/d ≤ ε/γ`. `SamplingPolicy::should_audit_ppm` da resolución
  `1e-6` (necesaria a `λ=20.000/d`, donde la tasa es 15,9 ppm).
- **Bounty al delator:** `BountyPolicy::WHISTLEBLOWER` = 10 % auditor /
  10 % delator / 80 % quema (`LEGACY` 20/0/80 se conserva por defecto en
  `apply_verdict`); `apply_verdict_with_bounty` paga el bounty solo con
  `FraudAttributed`, auditor registrado y delator disjunto. No crea fondo ni
  emite CU.
- **Colateral de ganancias:** `EarningsCollateralLedger` retiene cada pago
  `T_FRAUDE_SECS` (24 h) como colateral embargable; `release_matured` lo
  libera y `slash_fraud` slashea lo pendiente con reparto
  auditor/delator/quema y conservación exacta.
- **Muestreo:** `allocate_stratified_samples` garantiza ≥1 muestra por
  estrato no vacío y reparte el resto por `count·coste·riesgo` con resto
  mayor; `risk_factors_for_value(cu_used_milli)` deriva `high_value_mille`
  (`40 CU → 20‰`, `900 CU → 29‰`) y el gateway lo usa en
  `receipt_audit_decision`. `GET /v1/audit/status` publica la política.
- **Límite:** `EarningsCollateralLedger` y el bounty aún no están cableados a
  la persistencia ni a la liquidación de `/v1/audit/verdict`; el gateway solo
  aplica el riesgo por valor y expone la política. Los demás factores `S-15`
  (nodo nuevo, reputación, anomalía, crisis) requieren estado persistido por
  trabajador y no se simulan. Ver `docs/AUDIT_ITER85.md §7`.
