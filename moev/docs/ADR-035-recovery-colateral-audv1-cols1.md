# ADR-035 — Recovery idempotente `AUDV1`→`COLS1` al arrancar

- **Estado:** Aceptado (`iter-88`, 2026-12-24).
- **Base:** `main` en `3848ab8` (docs de `iter-87`; PR funcional #66 `cd76c71`, CI 6/6; PR docs #67 `3848ab8`, CI 6/6).
- **Relacionados:** `ADR-033` (`COLS1`), `ADR-034` (`AUCH1`, frescura), `arXiv:2608.00501`, `arXiv:2608.17176`, `S-102..S-104`.

## Contexto

`post_audit_verdict` persiste primero `AUDV1` (`kind = 4`) y después, para un
`FraudAttributed` de auditor registrado, cota y persiste `COLS1` (`kind = 14`).
Son dos appends no transaccionales: un crash entre ambos deja el veredicto en
el log sin slash, y el replay de colateral (`CLCR1`+`COLS1`) no lo recalcula.
El pendiente del acusado puede retirarse después y el fraude queda impune.
`arXiv:2608.00501` prueba que la recuperación solo con el estado del origen no
puede cerrar un dual-write sin leer la aceptación del sink o registrar una
intención en el mismo commit.

## Decisión

1. **Recovery al arranque en `build_router`:** `recover_pending_collateral_slashes`
   escanea los `AUDV1` `FraudAttributed` (`kind = 4`) y los `COLS1` ya
   aplicados (`collateral_slashes`, hidratado de `kind = 14`). Para cada
   `challenge_id` sin `COLS1`:
   - exige que `audit_auditor_pubkeys` no esté vacío (modo abierto sin claves
     no slashea, igual que el POST);
   - exige `auditor_node_id` registrado y verifica la firma Ed25519 de
     `AuditVerdict` reconstruido contra la pubkey registrada; un evento
     forjado, de auditor no registrado o con firma inválida se ignora;
   - resuelve el retador desde `AUCH1` (`kind = 15`) por `challenge_id`,
     aunque el desafío ya no esté fresco: usa `challenger_node_id` si el
     acusado coincide y no es muestreador, acusado ni auditor; si no hay
     `AUCH1` (desafío sintético no persistido), usa `None` (reparto 10/0/90,
     sin inventar delator);
   - re-cotiza el slash del 100 % del pendiente actual con
     `BountyPolicy::WHISTLEBLOWER`, persiste `COLS1` con
     `ts_secs = rec.ts_secs`, aplica `apply_recorded_slash` y marca el
     `challenge_id` en `collateral_slashes`.
2. **Idempotencia:** un `COLS1` ya persistido hidrata `collateral_slashes` y se
   salta; múltiples reinicios no duplican slash ni contador. El recovery es
   redo idempotente (ARIES), no una transacción atómica.
3. **Observabilidad:** contador atómico
   `collateral_slashes_recovered` expuesto en `/v1/audit/status` y aviso en
   stderr con el número de `COLS1` creados al arrancar.
4. **Límite de importe:** el recovery re-cotiza contra el colateral hidratado;
   si un `CLCR1` tardío cambia el pendiente entre el crash y el reinicio, el
   importe puede diferir del quote del veredicto. Un outbox con el importe
   fijado (Transactional Outbox) queda como mejora; se declara en
   `AUDIT_ITER88.md §7`.

## Consecuencias

- El hueco de crash `AUDV1`→`COLS1` deja de ser impune para el caso común
  (desafío persistido y auditor registrado): al reiniciar, el slash se crea y
  se aplica una sola vez.
- El recovery no aumenta la superficie de ataque: solo confía en una firma
  Ed25519 de auditor registrado sobre `AUDV1`, y no slashea en modo abierto.
- El arranque hace un escaneo lineal de `AUDV1`+`AUCH1`; no hay I/O adicional
  si no hay huecos, y un append `COLS1` por hueco recuperado.
- El desafío sintético no persistido se recupera sin bounty de delator; los
  límites de `SessionLog` CRC-32, auditor sin quórum, delator autodeclarado y
  ausencia de retiro siguen abiertos.

## Límites declarados

- Re-cotización al reinicio (no importe fijado), desafío sintético sin
  `AUCH1` (10/0/90), `SessionLog` CRC-32 no tamper-proof y sin test de
  inyección de crash/torn-write, recovery síncrono O(n) en `build_router`,
  auditor registrado sin quórum de slash, `challenger_node_id` autodeclarado,
  sin endpoint de retiro de colateral/bounties.
- `MUT-L4` (coste CPU/RAM/PLE SSD Qwen4), `MUT-V1` (tolerancia hardware), B-4
  (portátil 4–6 GB + FFI `BONSAI_FFI_STANDARD_PASS`) y los bloqueos externos
  (TEE real, soak 24 h WAN, auditoría externa, HSM físico, multi-máquina real,
  P2P cifrado) siguen pendientes.
