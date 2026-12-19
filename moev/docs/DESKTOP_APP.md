# DESKTOP_APP.md — contrato de la app de escritorio MoEV

Estado: **F0+F1 cerrados tras revisión del operador (2026-12-17)**; F2
pendiente de arranque con luz verde. Este documento es el contrato que la
UI (F2, egui/eframe) implementa y el que el gateway ya cumple.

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
  `stream`, `max_tokens`, `temperature` se procesan; los demás campos
  opcionales de clientes reales (`n`, `top_p`, `stop`, `presence_penalty`,
  `frequency_penalty`) se ACEPTAN y se IGNORAN. `stream: true` → 501
  (implementación en F3).
- `GET /v1/models` — modelos del nodo (tiny/standard/high → M8B/M20B/M230B).
- `POST /message` — `{model, prompt, session_id?}` → `{text, receipt_id,
  cu_used_milli, saldo_milli, model}`. `receipt_id` es `null` en F0+F1.
- `GET /health` — `{status, version, models, volatile_keys, bind, port}`.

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
2. **BANNER OBLIGATORIO en Cuota** (revisión C2): *"Cuota en memoria
   (volátil). El histórico persistente viene en iter-37 con el ledger
   real."* Sin ese banner el operador creería que pierde cuota al
   reiniciar.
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

## 5. Deuda agendada (iter-37)

- `LedgerQuotaReader` sobre `SessionLog` (el trait `QuotaReader` ya es el
  contrato) cuando moev-node publique la codificación del ledger.
- Lints pedantic preexistentes en `moev-core/src/rotation/` (erasure, mbb,
  epoch_seq): el CI del repo (`ci.yml`) lintea el workspace completo sin
  `--no-deps` y fallaría — se corrigen en un commit separado (decisión B
  de la revisión, C3).
- Verificación de receipts por el comité en `/message` y streaming (F3).
