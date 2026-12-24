# ADR-033 — Colateral de ganancias persistente (`COLS1`), binding de auditor y congelación por desafío

- **Estado:** Aceptado (`iter-86`, 2026-12-24).
- **Base:** `main` en `1731ead` (docs de `iter-85`; PR funcional #62
  `cd55667` y PR docs #63 `1731ead`, CI 6/6).
- **Relacionados:** `ADR-032` (colateral OIM, bounty y estratificación),
  `ADR-027` (roles duales y pago de auditoría), `S-18`, `S-28`, `S-29`,
  `S-91..S-93`, `S-94..S-96`.

## Contexto

`iter-85` dejó en el motor `EarningsCollateralLedger` y `BountyPolicy`, pero
el gateway no los persistía ni los liquidaba: `/v1/audit/verdict` aceptaba
`FraudAttributed` sin comprobar que el `auditor_node_id` estuviera ligado a su
clave registrada, no exigía un desafío conocido (en modo sin claves, cualquier
clave podía slashear), no acumulaba ganancias desde `CLCR1` y no había
`SessionLog` para slashes. Además, la retirada a las 24 h podía adelantarse a
un veredicto presentado tras un desafío tardío, y el TTL en memoria de 1 h de
los desafíos podía podar un desafío antes de que llegara el veredicto dentro
de la ventana de 24 h.

## Decisión

1. **`COLS1` (`kind = 14`, `KIND_COLLATERAL_SLASH`, 112 B fijos):** registro
   canónico con `challenge_id`, acusado, auditor, delator opcional, fracción,
   importe slasheado, reparto auditor/delator/quema, timestamp y política
   (`u16 × 3`). `decode_strict` rechaza longitud, magia, bandera, política o
   reparto que no cuadren; el polvo de redondeo va a quema y conserva el 100 %.
2. **Acumulación y replay ordenado:** `POST /v1/cluster/receipt` acumula las
   participaciones del `CLCR1` en el libro de colateral. Al arrancar,
   `AuditReplayGuard::from_quota` recorre `collateral_replay_records()` —los
   registros `kind = 3` y `kind = 14` en orden de append del `SessionLog`— y
   aplica `accrue` o `apply_recorded_slash`, marcando `challenge_id` ya
   slasheados. El orden de log evita que un `CLCR1` tardío con timestamp
   antiguo sea slasheado en replay aunque en vivo llegó después del slash.
3. **Un solo slash por desafío:** `collateral_slashes` (en memoria, hidratado
   en replay) y `collateral_write_lock` serializan quote→persistencia→aplicación
   entre awaits. El registro se persiste con `spawn_blocking` y después se
   aplica; si el importe pendiente es 0 (`InsufficientBond`), el veredicto se
   acepta sin slash y sin error.
4. **Slash del 100 % y reparto:** fraude confirmado con auditor registrado
   (`audit_auditor_pubkeys` no vacío) y `FraudAttributed` exige desafío conocido
   con el mismo acusado y auditor ligado a su clave registrada; el chequeo de
   binding ocurre antes de insertar en `seen_verdicts` (anti-envenenamiento de
   dedup). Se usa `COLLATERAL_FRAUD_SLASH_MILLE = 1_000` y
   `BountyPolicy::WHISTLEBLOWER` (10 % auditor / 10 % delator / 80 % quema); si
   el retador es el centinela de muestreo, el acusado o el propio auditor, no
   hay delator real y se aplica 10 % auditor / 0 % delator / 90 % quema (con
   polvo a quema). Si `audit_auditor_pubkeys` está vacío se conserva el modo
   abierto histórico: el veredicto se acepta pero **no** se slashea.
5. **Congelación de retirada y TTL de desafío:** `CHALLENGE_TTL_SECS` pasa a
   `T_FRAUDE_SECS` (24 h), igual que la ventana de fraude, para que un
   veredicto dentro de ventana encuentre el desafío. `GET
   /v1/earnings/collateral/{node_id}` no llama a `release_matured` mientras
   exista un desafío abierto contra el nodo (`now - seen_at <= 24 h`) y expone
   `release_frozen_by_challenge`. Así un desafío tardío (p. ej. 23,9 h) impide
   la retirada a las 24,05 h antes de un veredicto a las 24,2 h.
6. **Consulta y estado:** `GET /v1/earnings/collateral/{node_id}` (auth Bearer)
   devuelve pendiente, retirable, bounties, liberado y totales del libro;
   `GET /v1/audit/status` añade totales de colateral, slashes persistidos,
   política y ventana; `POST /v1/audit/verdict` añade campos de resultado
   (`collateral_slashed`, `collateral_slashed_milli`,
   `collateral_already_slashed`, bounties, quema, `auditor_key_registered`).
7. **Miri:** el test ppm usa `200` muestras bajo `cfg!(miri)` en lugar de
   `10_000` (50× menos llamadas BLAKE3) manteniendo la banda ±15 % alrededor
   del 50 % esperado; el PRF determinista hace el test reproducible.

## Consecuencias

- Un trabajador sin recursos sigue participando sin fianza inicial: sus
  ganancias pendientes son el colateral embargable; el slash y los bounties
  quedan persistidos y sobreviven al reinicio.
- El envenenamiento de dedup con una clave no ligada al `auditor_node_id`
  deja de bloquear al auditor real; un `FraudAttributed` sin desafío conocido
  o con acusado distinto se rechaza.
- La retirada honesta sin desafío sigue a las 24 h; sólo un desafío abierto
  extiende el bloqueo (hasta 24 h adicionales desde su registro).
- Un lote tardío con timestamp antiguo no se slashea en replay antes de existir
  en el orden real del log.

## Límites declarados

- **Desafíos en memoria:** el registro de desafíos no se persiste en
  `SessionLog`. Un reinicio pierde desafíos abiertos (y su congelación); el
  desafío puede reenviarse dentro de la ventana de recibo de 24 h, pero un
  reinicio posterior a esa ventana impide un `FraudAttributed` nuevo. Persistir
  desafíos (nuevo `kind` + replay) queda para la siguiente iteración.
- **Confianza del auditor registrado:** cualquier auditor de
  `audit_auditor_pubkeys` puede slashear con un `FraudAttributed` válido sin
  quórum de slash; el umbral `audit_certificate_threshold` sólo gobierna el
  certificado/pago. La configuración de claves es un límite de confianza del
  operador (OIM asume juez racional `d = 0,9`).
- **Delator autodeclarado:** `challenger_node_id` es un id numérico firmado por
  quien abre el desafío; un auditor Registrado puede usar un alias distinto
  para cobrar también el 10 % de delator en la contabilidad (no hay endpoint de
  retiro de bounties todavía). Requiere binding de identidad/anti-sybil.
- **Ventana de crash `AUDV1`→`COLS1`:** si el proceso cae entre el append del
  veredicto y el del `COLS1`, el veredicto queda persistido sin slash y no se
  recalcula al reiniciar (el desafío en memoria se pierde). Son dos appends, no
  una transacción.
- **Sin retiro de bounties ni de colateral:** `GET /v1/earnings/collateral`
  expone saldos; no existe aún endpoint de retiro/transferencia.
- **Miri:** la reducción de 50× en llamadas PRF es una cota de trabajo; el
  run de CI del PR #64 (`51562380742`) midió Miri 11m22s frente a 15m12s y
  21m33s de los PR de `iter-85`, sin aislar sólo el test ppm.
- `MUT-L4` (PLE SSD/Qwen4), `MUT-V1` (tolerancia hardware), B-4 (portátil
  4–6 GB + FFI) y los bloqueos externos (TEE real, soak 24 h WAN, auditoría
  externa, HSM físico, multi-máquina real, P2P cifrado) siguen pendientes.

## Addendum `iter-87` — desafíos persistidos `AUCH1`, frescura y borde estricto

Este addendum actualiza los puntos 5 y 6 y levanta el límite de «desafíos en
memoria»:

- **`AUCH1` (`kind = 15`, 205 B firmados):** los desafíos aceptados se
  persisten con `spawn_blocking` y `sync_all` antes del ACK y de hacerse
  visibles; `from_quota` hidrata solo los frescos (`now - seen_at <= 24 h`). Un
  reinicio conserva deduplicación, congelación y resolución `FraudAttributed`.
  La firma Ed25519 + pubkey del retador permiten verificar el desafío al
  hidratar.
- **Frescura obligatoria:** `post_audit_verdict`, `challenge_freeze_open` y
  `maybe_build_certificate` exigen `challenge_entry_fresh`; un desafío viejo
  ya no autoriza `FraudAttributed`, no congela y no certifica.
- **Liberación estricta:** `release_matured` y `can_release_bond` liberan solo
  con `now > ts + 24 h`; en el borde exacto aún se puede desafiar y no se
  libera. Se elimina la carrera de 1 s.
- **Observabilidad:** `/v1/audit/status` publica desafíos persistidos/frescos,
  `kind = 15`, TTL y reglas; `POST /v1/audit/challenge` declara
  `challenge_persisted`, `persisted_kind` y `seen_at`.
- **Límites que siguen:** desafíos sintéticos de `/v1/audit/work` no
  persistidos, `SessionLog` CRC-32 no tamper-proof, auditor sin quórum de
  slash, delator autodeclarado, crash `AUDV1`→`COLS1` (dual-write;
  `arXiv:2608.00501`), sin retiro de colateral/bounties. Ver `ADR-034` y
  `docs/AUDIT_ITER87.md §7`.

