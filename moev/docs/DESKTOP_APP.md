# DESKTOP_APP.md — contrato de la app de escritorio MoEV

Estado: **F0+F1+F2 cerrados** (`moev-desktop` funcional con gateway embebido,
streaming SSE, receipts Ed25519 + log de transparencia RFC 6962 y cuota
persistente `SessionLogQuota` por defecto desde `B8`/`iter-41`). Este
documento refleja el contrato vigente hasta `iter-56b`.

## 1. Contrato de seguridad (implementado en `moev-gateway`)

1. **Keys**: se generan en memoria con `getrandom::getrandom` (CSPRNG del
   SO), formato `sk-moev-` + 43 chars base64url. Se muestran UNA vez y
   JAMÁS se persisten en claro: el almacén (`KeyStore`) guarda SOLO
   digestos SHA-256 — ni el keychain del OS ve la key cruda.
2. **Recuperación de key: NO existe, es intencional.** Si el operador
   pierde la key (o reinstala el SO y el keychain se vacía), las keys
   quedan huérfanas y la única vía es **rotar** (botón "rotar key" de la
   UI), que invalida las anteriores en caliente. Esta es la respuesta
   acordada a la pregunta P2 de la revisión: trade-off de seguridad
   deliberado, no bug.
3. **Comparación en tiempo constante**: `subtle::ConstantTimeEq` sobre
   digestos, bucle sin salida temprana, selección del id por máscara
   constante; la única decisión de flujo sobre el resultado es construir
   el `Result` final tras el agregado (auth.rs `verify`).
4. **Config fail-closed**: el TOML de configuración rechaza claves
   `api_key`, `apikey`, `secret`, `token`, `password`, `passwd`,
   `credential`, `credentials`, `auth`, `bearer` (incluye secciones
   `[auth]`). La key nunca viaja por config, env ni disco.
5. **Bind**: `127.0.0.1:8787` por defecto. Un bind no-loopback exige
   `allow_remote_bind = true` y emite AVISO EXPLÍCITO al arrancar.
6. **CORS cerrado por diseño**: no se emite ninguna cabecera
   `Access-Control-Allow-*`; los navegadores quedan bloqueados por la
   política de mismo origen. Los clientes reales (curl, harnesses, la
   propia UI egui) no usan CORS.
7. **Rate limit**: por key (la IP rota tras NAT; la key es estable),
   ventana fija 60 s, 429 con `Retry-After`, eviction perezosa (120 s) y
   tope duro de 4096 subjects con denegación fail-closed al saturar.
   Volátil en memoria (se reinicia con el proceso).
8. **Auditoría**: una línea JSON por petición a stdout con campos `ts`,
   `method`, `path`, `status`, `dur_ms`, `key_id` (prefijo hex del
   SHA-256 de la cabecera Authorization — un hash, no es secreto).
   JAMÁS cuerpos de petición/respuesta ni la cabecera en claro.
9. **Backend fail-closed**: sin `backend_url` configurado, toda petición
   de chat responde 503 `backend_unavailable` — nunca una respuesta
   inventada.

## 2. Protocolo de salida

Puerto `127.0.0.1:8787` (configurable). `Authorization: Bearer <api_key>`
en todo excepto `/health`.

- `POST /v1/chat/completions` — formato OpenAI: `model`, `messages`,
  `stream` (SSE real con `chat.completion.chunk` y `[DONE]`), `max_tokens`,
  `temperature`, `stop` se procesan; receipts Merkle/BLAKE3/Ed25519 emitidos
  al completar y en el chunk final SSE.
- `GET /v1/models` — modelos del nodo (`tiny`/`standard`/`high` + alias
  reales Apache-2.0 de `config/models.toml`).
- `POST /message` — `{model, prompt, session_id?, max_tokens?}` → `{text,
  receipt_id, receipt, cu_used_milli, saldo_milli, model}`.
- `GET /v1/receipts/{id}`, `GET /v1/receipts/{id}/proof`,
  `GET /v1/transparency/checkpoint`, `GET /v1/transparency/consistency` —
  verificación y log append-only RFC 6962 (`H-04`, `iter-55b`; log aún
  volátil entre reinicios).
- `GET /health` — sin auth: `{status, version, models, volatile_keys,
  quota_mode, bind, port, receipt_pubkey, economics_spec, resource_unit,
  base_mcu_per_rh, fee_total_mille, hardware_class, tee_tier_a, cluster_id,
  active_nodes, cluster_rh_per_hour_mille, ...}`.

```bash
curl http://127.0.0.1:8787/v1/chat/completions \
  -H "Authorization: Bearer $MOEV_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{"model":"tiny","messages":[{"role":"user","content":"Hola"}]}'
```

## 3. Requisitos obligatorios de la UI (F2)

1. **4 pantallas**: Dashboard (modelo activo, puerto, uptime, contadores
   volátiles de 24 h, estado del nodo), Cuota (aporte/consumo/saldo en
   mCU con banner), Conexiones (puerto, endpoints, key enmascarada
   `sk-moev-••••<id>`, rotar, copiar snippet), Seguridad (servicio de
   keychain con nombre exacto, última rotación, bind, clientes, log de
   auditoría).
2. **Cuota persistente (`SessionLogQuota`)**: desde `B8`/`iter-41`, el modo
   por defecto es `session-log` sobre `moev_core::storage::SessionLog`
   (append-only con CRC-32). El antiguo banner de "cuota volátil" **solo**
   aplica cuando se configura explícitamente `quota.mode = "volatile"`
   (tests / sandbox).
3. **UX de la key** (revisión F2-2): modal de generación que muestra la
   key completa UNA vez con warning *"Esta key no se puede recuperar. Si
   la pierdes, hay que rotar."*; botón "He guardado la key" que persiste
   el digest; si se cierra sin guardar, se muestra una vez más; a la
   tercera se rota automáticamente. La key nunca va a logs, config ni
   variables de entorno.
4. **Arquitectura**: la UI EMBIBE el gateway (un solo binario: `eframe` +
   `axum` en threads separados) y JAMÁS escribe en `moev-core` — el
   gateway es el único que habla con el motor.
5. **Tono**: tema oscuro, sin emojis, sin animaciones, español.

## 4. Lo que NO va en F2

Login, cuentas, nube, telemetría, auto-update (F6), firma de código
(F6), Rune (F5), streaming (F3), receipts reales en `/message` (F3),
multi-nodo (B-9).

## 5. Economía de clúster (`ADR-023`, `iter-56b`)

- La unidad de contabilidad sigue llamándose **`CU`** (`1 CU = 1.000 mCU`),
  ahora calibrada por **`resource-hour` (`RH`)** derivada de tokens
  verificados ÷ `ρ_ref(modelo, rol, hardware_class)` (nunca por reloj de
  pared auto-reportado).
- `BASE_MCU_PER_RH = 14_400 mCU/RH` (`14,4 CU/RH`); tasa de seguridad
  `τ_total = 5 %` (`3 %` `τ_audit` + `2 %` `τ_arranque`).
- Clases CPU vigentes (`ADR-023`): `coordinator` (`1,0 RH/h`), `worker-8gb`
  (`1,5`), `worker-8gb-vram4` (`2,0`), `worker-16gb-vram8` (`3,0`), con
  modificador `tee_tier_a` (`× 1,2`). Las clases GPU calibradas en Colab
  Pro / hardware real se reservan para **`ADR-024` (`iter-57`)**.
- Roles bajo `ADR-023`: `Prefill = 1,0`, `Decode = 1,0` (paridad **`1:1`**,
  `0,95 h/h` netos frente al `133,95×` heredado de `iter-27 T6`),
  `Coordinator = 1,0` (`+15 %` si `N ≥ 2` workers, doble techo `25 %`),
  `Frio = 0,6`, `Auditoria = 1,2`.
- `/health` expone `economics_spec = "ADR-023"`, `hardware_class`,
  `cluster_id`, `active_nodes` y `cluster_rh_per_hour_mille`. La liquidación
  multi-worker con `SessionLog kind = 3`, `ClusterReceipt` Merkle y cabecera
  `X-Cluster-Id` se implementa en **`iter-56c` (Fase D)**.
