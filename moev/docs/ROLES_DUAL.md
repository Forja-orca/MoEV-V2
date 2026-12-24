# ROLES_DUAL.md — Guía operativa de los dos roles (`ADR-027`)

MoEV no necesita una arquitectura nueva para tener inferencia y verificación a
la vez: el plano **on-path** sirve tokens y el plano **off-path** verifica sin
añadir RTT por token (`docs/ONPATH_VS_OFFPATH.md`). Esta guía muestra cómo
configurar cada nodo.

## Nodo rico (inferencia)

- Computa: comité de decode/prefill (`llama.cpp` RPC / GPU) y `moev-gateway`.
- Gateway: `role = "inference"` (default) o `"hybrid"`; `backend_url` apunta
  al motor. Sirve `/v1/chat/completions`, `/message`, `/v1/receipts/*`,
  `/v1/transparency/*` y aloja `/v1/audit/*` para que otros lo auditen.
- Pago: `CU` por `resource-hour` (`ADR-023`) sobre tokens verificados.

```toml
# gateway del rico
bind = "127.0.0.1"
port = 8087
role = "inference"
backend_url = "http://127.0.0.1:8080"
receipt_key_path = "receipt.key"
```

## Nodo pobre (auditor)

- Hardware: cualquier CPU; **sin GPU, sin pesos, sin `moev-ffi`**.
- Gateway en rol auditor: `role = "auditor"`, sin `backend_url` (la validación
  rechaza la combinación). Responde `403 inference_disabled_for_role` en
  `/v1/chat/completions` y `/message`, y `[]` en `/v1/models`; conserva
  `/health`, `/v1/audit/*`, `/v1/receipts/*`, `/v1/transparency/*`.

```toml
# gateway del pobre (solo verificación)
bind = "127.0.0.1"
port = 8790
role = "auditor"
volatile_keys = true          # solo si no quieres keychain; en producción usa keychain
audit_certificate_threshold = 2
[audit_auditor_pubkeys]
2 = "<64 hex de la clave pública Ed25519 del auditor 2>"
3 = "<64 hex de la clave pública Ed25519 del auditor 3>"
[quota]
mode = "session-log"
path = "auditor-session.moevlog"
```

También se puede sobrescribir el rol en la línea de comandos:

```bash
moev-gateway --config gateway.toml --role auditor
moev profile set auditor --data-dir <dir>   # perfil local del operador
```

## Flujo de verificación y certificado

1. El rico emite un receipt Ed25519 (`GET /v1/receipts/{id}` y
   `/v1/receipts/{id}/proof`) y lo publica en el log de transparencia
   (`/v1/transparency/checkpoint`, `/consistency`).
2. Un retador abre un desafío (`POST /v1/audit/challenge`), o el propio
   gateway crea un desafío determinista de muestreo (`GET /v1/audit/work`,
   `challenger_node_id = SAMPLING_CHALLENGER_ID = u64::MAX`,
   `created_ts_secs = receipt.ts_secs`).
3. `N` auditores distintos (≥ 2) verifican el receipt y firman
   `AuditVerdict::Valid` (`POST /v1/audit/verdict`, persistido como `AUDV1`,
   `kind = 4`).
4. El gateway del rico acumula los veredictos `Valid` de auditores de
   `audit_auditor_pubkeys` y, al alcanzar `audit_certificate_threshold`,
   construye y verifica `AuditCertificate` (`AUDC1`), lo persiste (`kind = 8`)
   y responde en `/v1/audit/verdict` con `certificate_persisted` y
   `certificate_id_hex`. Un agregador externo también puede presentarlo con
   `POST /v1/audit/certificate`.

Verificar un certificado es hash + firma Ed25519 + Merkle: no recomputa el
modelo. El registro persistido y el conteo se consultan en `GET /v1/audit/status`.

## Loop desatendido del auditor (`moev auditor start`, `iter-77`)

El nodo pobre ejecuta el trabajador como proceso aparte; el gateway sigue
siendo API y el CLI hace el loop. No necesita GPU, pesos, `moev-ffi` ni
`moev daemon` (`moev daemon` es el plano de control del comité y **no** tiene
`--role`: el auditor vive en `moev-gateway --role auditor` + `moev auditor`).

```bash
export MOEV_AUDITOR_API_KEY='<API key Bearer del gateway rico>'
# primera vez: crea <data-dir>/auditor.key (32 B, 0600) e imprime la pubkey
moev auditor start --rich-url http://127.0.0.1:8787 --node-id 2 --data-dir ~/.moev
# una sola pasada (smoke / cron): añade --once
moev auditor start --rich-url https://rico.example.org --node-id 2 --once
```

- `--node-id` debe estar en `1..u64::MAX-1` y ser distinto por auditor.
- La clave pública que imprime el arranque se pega en `audit_auditor_pubkeys`
  del gateway rico (`2 = "<64 hex>"`).
- `--key-file RUTA` sobrescribe la ruta de la semilla; `--interval-secs N` fija
  la cadencia del loop (default 10 s).
- `http://` solo se acepta en loopback (`127.0.0.1`, `localhost`, `[::1]`);
  para red, `https://`.
- Cada pasada: `GET /v1/audit/work` → verifica `challenge_id`, firma y hash de
  hoja del receipt, prueba de inclusión RFC 6962 contra el checkpoint firmado
  (misma pubkey que el receipt) y ventana de 24 h → firma `AUDV1` (`Valid` o
  `MismatchUnattributed`) → `POST /v1/audit/verdict`. Un duplicado (400) se
  cuenta como saltado.

## Pago de auditoría (`moev_core::credit`)

- `AUDIT_REWARD_MILLE = 100`: el 10 % del CU auditado por auditor `Valid`.
- `recompensa_auditoria_milli(cu_auditado, auditores, fee_disponible)` aplica
  un tope duro al fondo de auditoría (`FEE_AUDIT_MILLE = 30‰` del bruto); el
  exceso y el polvo quedan en el fondo. No se emite CU nuevo.
- Caso base (`p0 = 20‰`, 2 auditores): 0,4 % del bruto, `7,5×` por debajo del
  fondo del 3 %. Simulación: `docs/SIMULATION_UNTRUSTED_WORLD.md §14`.
- El pago por fraude probado (`EscrowLedger`: 20 % de la fianza al auditor)
  ya existía y no cambia.

## Liquidación del pago (`AUPA1`, `kind = 9`, `iter-77`)

Al persistir un `AUDC1` nuevo (auto-certificación en `/v1/audit/verdict` o
`POST /v1/audit/certificate`), el gateway reconstruye `AuditFundLedger` desde
`CLCR1` (`kind = 3`) + `AUPA1` (`kind = 9`), liquida y persiste un `AUPA1`.

- **Doble entrada**: `gross = net_pool + mirror_fee + audit_fund` (auditoría =
  `floor(gross × 30‰)`), `audit_fund_retained = remaining + paid` y
  `paid = Σ auditor_balances`. Cada `CLCR1` (`X-Cluster-Id` o `cluster_id`)
  acredita el fondo; sin `CLCR1` el fondo es 0.
- **Pago**: `recompensa_auditoria_milli(receipt.cu_used_milli, auditores,
  fondo_disponible)`; una recompensa por `certificate_id` y una por
  `receipt_hash`.
- **Truncamiento sin deuda**: si el deseo supera el fondo, se paga el fondo
  disponible (`capped = true`); el exceso y el polvo no se emiten ni crean
  deuda exigible ni garantía. Fondo 0 → pago 0 (`capped`, sin saldo negativo).
- **Publicación**: `GET /v1/audit/status` añade
  `audit_gross_settled_milli`, `audit_net_pool_settled_milli`,
  `audit_pool_mirror_fee_milli`, `audit_pool_retained_milli`,
  `audit_pool_remaining_milli`, `audit_paid_total_milli`,
  `auditor_balances_milli`, `audit_payouts_persisted`,
  `audit_payouts_recovered`, `audit_pool_conserves` y `audit_pool_no_debt`.
- **Recovery (`iter-78`)**: si un `AUDC1` quedó sin `AUPA1` (crash entre los
  dos appends), se liquida al arrancar, en `GET /v1/audit/certificate/{hash}`
  o en replay de `POST /v1/audit/certificate`; el `cu_used_milli` se recupera
  del receipt persistido (`kind = 0`) si ya no está en memoria.

## Certificado consultable (`GET /v1/audit/certificate/{receipt_hash}`, `iter-77`)

- Auth Bearer; `200` con el `AUDC1` canónico (`spec`, `receipt_hash_hex`,
  `challenge_id_hex`, `certificate_id_hex`, `accused_node_id`,
  `challenger_node_id`, `created_ts_secs`, `auditors`, `threshold`,
  `verdicts[]`, `certificate_hex`).
- `404` si no hay certificado para ese `receipt_hash` o el hex no es de 32 B.
- `ETag: "<certificate_id_hex>"` y `Cache-Control: public, max-age=31536000,
  immutable` (el certificado es inmutable); el resto de respuestas mantiene
  `Cache-Control: no-store`.
- Sin `If-None-Match`/304: la caché es del cliente o proxy.

## Qué certifica MoEV y qué no (`iter-78`)

**MoEV certifica integridad y no repudio del receipt; no certifica
correctness de la inferencia.** El certificado `AUDC1` dice: «N auditores
registrados confirmaron que este receipt está firmado por el rico, su hoja
`BLAKE3(0x00 || canonical_bytes)` es la declarada, está incluido en el log de
transparencia RFC 6962 y está dentro de la ventana de fraude». No dice: «los
tokens son los que el modelo debía producir».

| Afirmación | ¿La certifica `AUDC1`? | Nota |
| --- | --- | --- |
| Firma Ed25519 y no repudio del receipt | Sí | Verificación estricta en el auditor y en `AuditCertificate::verify`. |
| Integridad de la hoja e inclusión RFC 6962 | Sí | Contra el checkpoint firmado con la misma pubkey. |
| Ventana de fraude de 24 h y disjunción | Sí | `FraudWindow` y `auditor_node_id != accused_node_id`. |
| Correctness de tokens/salidas (`in_root`/`out_root` reales) | **No** | El auditor no re-ejecuta el modelo; ver abajo `MCP` beta. |
| `cu_used_milli` correcto | **No** (declarado) | Es el CU que declara el rico en el receipt; sin re-ejecución no se valida. Inflarlo le cuesta más CU y el tope del fondo lo trunca; no es ganancia neta. |
| Completitud del log | **No** | Un receipt omitido no rompe la cadena de los presentes. |
| Verdad de la entrada/salida, disponibilidad | **No** | Fuera del alcance del receipt. |

**Lectura regulatoria prudente:** como evidencia técnica de *record-keeping*
tamper-evident encaja con el **EU AI Act Art. 12** (logs automáticos,
trazabilidad). **No** cubre el **Art. 14** (supervisión humana efectiva:
capacidad de entender, anular o detener) ni una póliza de seguro de
correctitud. Para Art. 14/seguro el rico necesita re-ejecución verificable
(pool `MCP` o TEE) u otro control; `AUDC1` no debe venderse como «prueba de
que el output es correcto».

**Umbral de auditores (`iter-79`):** `audit_certificate_threshold` es
configurable (`2..=64`), **default `3`** (`AUDIT_CERT_DEFAULT_THRESHOLD`).
Para producción con 5 auditores es **3-de-5** (mayoría estricta): con
fracción maliciosa `f = 0,2`, la probabilidad de quórum malo baja de
`26,3 %` (2-de-5) a `5,8 %` (3-de-5); con `f = 0,3`, de `47,2 %` a `16,3 %`.
Si el operador solo tiene 2 auditores activos, puede fijar `2`
explícitamente (`2-de-2` es mayoría estricta y sigue siendo válido para
`AUDC1`); para **correctness** el umbral debe ser mayoría estricta de las
claves autorizadas (`threshold × 2 > claves`), de modo que `2-de-5` se
rechaza en `POST /v1/audit/correctness/commit`.

## Recovery `AUDC1` → `AUPA1` (`iter-78`)

`AUDC1` (`kind = 8`) y `AUPA1` (`kind = 9`) siguen siendo dos appends no
transaccionales. Si el proceso cae entre ambos (o el append del pago falla),
el pago no se pierde: es **reconciliable e idempotente**.

- **Al arrancar (`build_router`)**: se escanean los `AUDC1` sin `AUPA1` y se
  liquidan con `settlement_lock` y `AuditFundLedger` estricto (fail-closed:
  un `CLCR1`/`AUPA1` ilegible no se ignora). El `cu_used_milli` sale del
  receipt en memoria o, tras reinicio, del receipt persistido (`kind = 0`),
  verificando su firma Ed25519 y su `leaf_hash` contra el certificado.
- **On-read**: `GET /v1/audit/certificate/{receipt_hash}` liquida el `AUPA1`
  si el certificado aún no estaba pagado (p. ej. el receipt llegó después).
- **Replay**: un `POST /v1/audit/certificate` duplicado también reintenta la
  liquidación pendiente antes de responder duplicado.
- **Idempotencia**: el libro se reconstruye desde `CLCR1` + `AUPA1`; una vez
  pagado un `certificate_id` o un `receipt_hash`, no se repite. El contador
  `audit_payouts_recovered` en `/v1/audit/status` informa de los `AUPA1`
  creados por recovery en esta instancia.
- **Sin receipt en ningún sitio**: no se inventa CU; el pago queda en 0 sin
  deuda (se registra aviso y el certificado sigue siendo consultable).

## Correctness certificada `AUCC1` (`iter-79`)

La beta `MCP` ya está cableada al gateway. Un rico con receipt propio
compromete una traza (`POST /v1/audit/correctness/commit`: el gateway
recalcula la raíz Merkle de los `ChunkClaim` y deriva `trace_id`; persiste
`AUCT1`, `kind = 12`). Los verificadores pobres piden trabajo o muestra
(`GET /v1/audit/correctness/work` | `/sample/{trace_id}`): reciben `calls`
chunks deterministas (`select_chunks(root, receipt_hash, calls, n)`) con su
apertura RFC 6962 y `TOPLOC`, re-ejecutan esos chunks de prefill con sus
shards de pesos y firman `AUCV1` (`kind = 11`, `kind`: `0 = Valid`, `1 =
Mismatch`, `overlap_mille ≥ 750` para `Valid`, `chunks_checked ==
sample_size`). El gateway exige clave registrada, firma Ed25519 estricta,
ventana de fraude de 24 h y dedup `(trace_id, auditor_node_id)`. Al alcanzar
el umbral **con mayoría estricta** (`3-de-5` por defecto) agrega `AUCC1`
(`kind = 10`), lo persiste, lo expone en `GET
/v1/audit/correctness/certificate/{trace_id}` (auth, `ETag`, caché inmutable)
y liquida `AUPC1` (`kind = 13`, `10 %` del CU auditado por verificador
`Valid`, mismo fondo del `3 %` con tope duro y sin deuda, dedup propio por
`certificate_id`/`receipt_hash`). `Mismatch` se persiste pero no suma ni
paga; una traza ya certificada rechaza veredictos nuevos.

**Qué añade `AUCC1` sobre `AUDC1`:** evidencia técnica de que `≥ umbral`
verificadores independientes re-ejecutaron la muestra determinista del
transcript y sus huellas de activaciones coincidieron dentro de tolerancia.
**Qué no prueba:** decode/sampling, chunks no muestreados, identidad del
modelo sin confiar en receipt/pesos, Art. 14/seguro ni exactitud global;
con `≥ umbral` verificadores coludidos no lo detecta. El muestreo parcial
tampoco garantiza detección: con 33 chunks y 5 malos, `calls = 5` detecta
`58,6 %` y `calls = 10` detecta `85,8 %` (hipergeométrica, el rico no elige
la muestra). TEE real sigue en `iter-80`.

## Límites actuales (honestos)

- El loop `moev auditor start` verifica integridad (firma, hash de hoja,
  inclusión en el log de transparencia): no recomputa tokens del modelo (el
  nodo pobre no tiene pesos). Los receipts sin prueba de inclusión o con
  ventana vencida se marcan `MismatchUnattributed` o se saltan.
- **Correctness**: el E2E de `AUCC1` usa activaciones sintéticas y
  autoverificación `TOPLOC`; **no** se midió re-ejecución con pesos
  reales/GPU. A 128k, 5 llamadas cuestan `4,61 h` causales a `1 TFLOP/s`
  (71,6 % atención) y el pool necesita shards de pesos (≈ `2,42 GB/nodo`
  para `gpt-oss-20b` MXFP4 en 5 nodos). `TOPLOC` no ve decoding especulativo
  barato ni colusión `≥ threshold`. TEE real en `iter-80`.
- **Soak 24 h**: `scripts/soak_24h.sh` está listo (checkpoint, log, manifest
  con `full_24h`), pero no se ejecutó un loop de 24 h en esta máquina.
  `AUCT1`/`AUCV1`/`AUCC1`/`AUPC1` son appends no transaccionales;
  reconciliados por recovery idempotente al arrancar/on-read.
- El descubrimiento es polling HTTP al gateway rico (`/v1/audit/work`); aún no
  hay registro en DHT ni empuje por canal.
- `AUDC1` y `AUPA1` son dos appends (no una transacción); el recovery los
  reconcilia al arrancar, on-read o en replay. Un certificado sin receipt
  retenido en memoria ni en el ledger persistido paga 0 sin deuda.
- `cu_used_milli` es declarado por el rico; el auditor no lo valida contra el
  modelo sin re-ejecución (`MCP`/TEE).
- `moev daemon` (consenso/DHT/relay) no tiene `--role`: es el plano de control
  del comité; un auditor puro no lo necesita.
