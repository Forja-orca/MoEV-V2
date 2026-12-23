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
  `audit_pool_conserves` y `audit_pool_no_debt`.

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

## Límites actuales (honestos)

- El loop `moev auditor start` verifica integridad (firma, hash de hoja,
  inclusión en el log de transparencia): no recomputa tokens del modelo (el
  nodo pobre no tiene pesos). Los receipts sin prueba de inclusión o con
  ventana vencida se marcan `MismatchUnattributed` o se saltan.
- El descubrimiento es polling HTTP al gateway rico (`/v1/audit/work`); aún no
  hay registro en DHT ni empuje por canal.
- La liquidación cubre solo el CU auditado de receipts aún retenidos en
  memoria; un certificado de un receipt ausente paga 0 sin deuda.
- `AUDC1` (`kind = 8`) y `AUPA1` (`kind = 9`) son dos appends: un fallo entre
  ambos deja el certificado sin liquidar (no hay reintento automático).
- `moev daemon` (consenso/DHT/relay) no tiene `--role`: es el plano de control
  del comité; un auditor puro no lo necesita.
