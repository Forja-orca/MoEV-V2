# ADR-034 — Desafíos persistidos `AUCH1`, frescura TTL y liberación estricta en el borde

- **Estado:** Aceptado (`iter-87`, 2026-12-24).
- **Base:** `main` en `1b2f4e4` (docs de `iter-86`; PR funcional #64 `a0b7077`, CI 6/6; PR docs #65 `1b2f4e4`, CI 6/6).
- **Relacionados:** `ADR-033` (colateral `COLS1`, binding de auditor y congelación), `ADR-027`, `S-18`, `S-94..S-96`, `S-97..S-101`.

## Contexto

`iter-86` dejó el colateral de ganancias persistido y congelado por desafío,
pero los desafíos seguían solo en memoria (`seen_challenges`) y se hidrataban
vacíos en `AuditReplayGuard::from_quota`. Un reinicio perdía el desafío, su
deduplicación y la congelación de retirada. Además, `post_audit_verdict`,
`challenge_freeze_open` y `maybe_build_certificate` no comprobaban el TTL del
desafío si el mapa no se había podado, y la ventana de desafío inclusiva
(`now == receipt_ts + 24 h`) chocaba con una liberación inclusiva
(`now >= ts + 24 h`) en el borde exacto: 1 s vulnerable por ventana.

## Decisión

1. **`AUCH1` (`kind = 15`, `KIND_AUDIT_CHALLENGE`, 205 B fijos):** registro
   canónico `magic 5 + challenge_id 32 + receipt_hash 32 + accused u64 +
   challenger u64 + receipt_ts u64 + created_ts u64 + seen_at u64 +
   challenger_pubkey 32 + sig 64`. `encode`/`decode_strict` validan longitud,
   magia, `challenge_id == challenge_id_for(...)`, disjunción, ventana de
   fraude del desafío (`FraudWindow::can_challenge(receipt_ts, created_ts)`) y
   firma Ed25519 estricta del retador. `validate` falla cerrado y el replay no
   confía solo en campos canónicos.
2. **Durabilidad antes del ACK y de la visibilidad:** `post_audit_challenge`
   adquiere `challenge_write_lock`, comprueba duplicado y tope, persiste
   `AUCH1` con `spawn_blocking` (`SessionLog::append` hace `sync_all`) y solo
   después inserta en `seen_challenges` y responde. Si la persistencia falla,
   no hay estado parcial en memoria. La respuesta declara
   `challenge_persisted: true`, `persisted_kind: 15` y
   `challenge_seen_at_secs` (arXiv:2608.17176: no reconocer antes de la
   frontera durable).
3. **Hidratación solo fresca:** `from_quota` recorre
   `audit_challenge_records()`, decodifica `AUCH1` estricto y solo inserta
   entradas con `now - seen_at <= CHALLENGE_TTL_SECS` (24 h), con tope
   `MAX_AUDIT_EVENTS`. Un reinicio conserva deduplicación
   (`POST` duplicado → 400), congelación y resolución `FraudAttributed`; un
   registro caducado o inválido se ignora.
4. **Frescura en todas las lecturas:** `lookup_fresh_challenge` exige
   `challenge_entry_fresh` (`now - seen_at <= 24 h`) en `post_audit_verdict` y
   en `maybe_build_certificate`; `challenge_freeze_open` usa el mismo
   predicado (`const fn`). Un desafío viejo no autoriza `FraudAttributed`, no
   congela retirada y no construye certificado aunque siga en el mapa sin
   podar.
5. **Liberación estricta:** `EarningsCollateralLedger::release_matured` libera
   solo si `now > ts + T_FRAUDE_SECS`; `FraudWindow::can_release_bond` hace lo
   propio (`>`), así que `EscrowLedger::release_if_unlocked` tampoco libera en
   la igualdad. En el borde exacto el desafío aún es válido
   (`can_challenge` inclusivo); la retirada espera al menos 1 s más. Esto
   elimina la carrera de frontera de 1 s y sigue el principio de EIP-2982 de
   mantener el stake accountable durante toda la ventana de impugnación.
6. **Observabilidad:** `/v1/audit/status` publica `audit_challenges_persisted`,
   `audit_challenges_fresh`, `audit_challenge_kind`, `challenge_ttl_secs`,
   `challenge_freshness_rule` y `collateral_release_rule`. La congelación
   sobrevive al reinicio sin re-postear el desafío; `GET
   /v1/earnings/collateral/{node_id}` libera al expirar (incluido el lote
   tardío no slasheado, que sigue pendiente mientras el desafío esté fresco).

## Consecuencias

- Un trabajador sin recursos mantiene su colateral embargable y su retirada
  congelada aunque el gateway se reinicie durante una disputa; el auditor
  puede resolver con el desafío hidratado sin depender de reenviarlo dentro de
  la ventana del recibo.
- La evidencia del desafío es verificable tras el reinicio: pubkey + firma
  Ed25519 + `challenge_id` canónico + ventana; el replay no acepta un registro
  firmado por un tercero ni un `challenge_id` arbitrario.
- El borde de 24 h deja de ser una carrera: en `ts + 24 h` se puede desafiar
  pero no liberar; la liberación ocurre en `ts + 24 h + 1 s` si no hay desafío
  fresco que congele.
- Los desafíos aceptados pasan a ser evidencia persistida del mismo orden que
  `AUDV1`/`COLS1`; el ACK de challenge es más lento (un append + fsync), pero
  es un evento raro, no una operación por inferencia.

## Límites declarados

- Los desafíos sintéticos de `GET /v1/audit/work` no se persisten; se
  regeneran al consultar trabajos dentro de la ventana de 24 h del recibo.
- `SessionLog` usa CRC-32 para corrupción accidental, no es un log
  tamper-proof replicado; `AUCH1` firmado permite verificar el desafío, pero no
  impide que un atacante con control del disco borre/trunque entradas. No hay
  test de inyección de crash/torn-write.
- La respuesta de `POST /v1/audit/challenge` no es un recibo firmado; declara
  la frontera de durabilidad, pero el operador sigue siendo confianza del
  sistema (no es un bulletin board distribuido como ePrint 2023/1869).
- Siguen abiertos: auditor registrado sin quórum de slash, `challenger_node_id`
  autodeclarado (sybil contable), crash `AUDV1`→`COLS1` sin recovery
  (`arXiv:2608.00501` muestra que la recuperación solo-origen no puede cerrar
  ese dual-write), y ausencia de endpoint de retiro de colateral/bounties.
- `MUT-L4` (coste CPU/RAM/PLE SSD Qwen4), `MUT-V1` (tolerancia hardware), B-4
  (portátil 4–6 GB + FFI `BONSAI_FFI_STANDARD_PASS`) y los bloqueos externos
  (TEE real, soak 24 h WAN, auditoría externa, HSM físico, multi-máquina real,
  P2P cifrado) siguen pendientes.

## Addendum `iter-88` — recovery `AUDV1`→`COLS1`

`iter-88` levanta el límite de crash entre `AUDV1` y `COLS1` del addendum
anterior: al arrancar, `recover_pending_collateral_slashes` lee `AUDV1`
`FraudAttributed` sin `COLS1`, verifica la firma con la pubkey registrada del
auditor, resuelve el retador desde `AUCH1` (aunque el desafío ya no esté
fresco; `None` si no hay `AUCH1`), re-cotiza el slash del 100 % y persiste
`COLS1` una sola vez. `collateral_slashes_recovered` se publica en
`/v1/audit/status`. Los límites de frescura y liberación estricta de `AUCH1`
se conservan; el importe se re-cotiza (no hay outbox con importe fijado), y
los límites de `SessionLog` CRC-32, auditor sin quórum, delator autodeclarado y
retiro siguen abiertos. Ver `ADR-035` y `docs/AUDIT_ITER88.md §7`.
