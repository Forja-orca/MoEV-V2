# ADR-039 — Reconciliación `AUDV1`→`COLS1` (`MUT-E8`), cierre `Q4` y Threat Model del Gateway

- **Estado:** Aceptado (`iter-93`, 2026-12-25).
- **Base:** `main` en `52c57e2` (tras merge de `PR #74` y `PR #75`, `iter-92`).
- **Relacionados:** `ADR-033` (`COLS1`), `ADR-035` (recovery al arrancar),
  `ADR-036` (`SLASH_QUORUM = 2`), `ADR-037` (`DELA1`), `ADR-038` (`MOEVLOG2`).

## Contexto

Tras `iter-92` quedaron dos bordes concretos en el ciclo de slashing y un
ajuste documental del modelo de amenaza:

1. **`MUT-E8`:** aunque `recover_pending_collateral_slashes` ya cubría un crash
   seguido de reinicio, si `record_collateral_slash` fallaba en caliente (p. ej.
   `ENOSPC`) tras persistir `AUDV1` #2, el slash no se reintentaba hasta
   reiniciar y la lectura de colateral podía liberar saldo maduro.
2. **Cierre `Q4` (`DELA1`):** dos delatores registrados distintos podían
   competir en `POST /v1/audit/delator`; faltaba ligar el reclamo al
   `challenger_node_id` original del desafío `AUCH1` (y bloquear reclamos en
   desafíos de muestreo protocolario `SAMPLING_CHALLENGER_ID`).
3. **Threat model de `MOEVLOG2` / `.sl.hwm`:** faltaba explicitar que
   `.sl.hwm` comparte directorio con el `.moevlog` por defecto y que el gateway
   es un TCB single-signer.

## Decisión

1. **`MUT-E8` cerrado por composición + reconciliación on-read:**
   - `AuditReplayGuard.pending_slash_challenges` registra todo `challenge_id`
     con quórum `AUDV1` `FraudAttributed` cuyo `COLS1` aún no está persistido.
   - Se marca pendiente **antes** de `record_collateral_slash` y se limpia solo
     tras persistir y aplicar `COLS1` (o si `quote_slash` devuelve
     `InsufficientBond`).
   - `reconcile_pending_collateral_slashes` (camino rápido `O(1)` cuando el
     conjunto está vacío) corre bajo `collateral_write_lock` al leer
     `GET /v1/earnings/collateral/{node_id}` y `GET /v1/audit/status` (y en
     `POST /v1/earnings/withdraw` en `MUT-E9`).
   - Mientras `collateral_pending_reconcile > 0`, `GET /v1/earnings/collateral/{node_id}`
     no libera colateral maduro (`released_milli = 0`).
   - Junto con `MOEVLOG2`, `.lock` exclusivo, recovery al arrancar y
     anti-doble-slash por `challenge_id`, `MUT-E8` queda cerrado sin un fichero
     outbox independiente.
2. **Cierre `Q4` (anti front-running):**
   - `post_audit_delator` y `verified_delator_for_slash` exigen
     `entry.challenger_node_id != SAMPLING_CHALLENGER_ID` y
     `claim.delator_node_id == entry.challenger_node_id`.
3. **Threat model explícito del gateway (`MOEVLOG2`):**
   - **Protege contra:** modificación de payload/kind/`merkle_root`/firma en
     `.moevlog`, reordenado/borrado, rollback/truncado por debajo de `.sl.hwm`
     y downgrade `MOEVLOG2 → MOEVLOG1`.
   - **NO protege contra:** un atacante con control total del filesystem del
     gateway capaz de robar la clave privada persistente y borrar/sustituir
     simultáneamente `.moevlog` y `.sl.hwm` (que por defecto viven en el mismo
     directorio).
   - **Mitigaciones fuera del alcance del nodo único:** multi-sig (2-de-3
     gateways), ruta/permisos separados para `.sl.hwm`, o notarización externa
     (Rekor / TSA / ancla pública de raíces).

## Consecuencias

- Un fallo `ENOSPC` inyectado entre `AUDV1` #2 y `COLS1` deja
  `collateral_pending_reconcile = 1`, bloquea liberaciones maduras y se
  reconcilia en caliente en la primera lectura tras recuperarse el disco, con
  `1` solo `COLS1` y `0` dobles slashes tras reinicio.
- `0 / 100` intentos de front-running Q4 cobran el 10 %.
- `MOEVLOG2` y `.sl.hwm` no cambian de formato en disco.

## Archivos

- `crates/moev-gateway/src/routes.rs`: `pending_slash_challenges`,
  `reconcile_pending_collateral_slashes`, cierre Q4 en `post_audit_delator` y
  `verified_delator_for_slash`, campo `collateral_pending_reconcile`.
- `crates/moev-gateway/tests/gateway_tests.rs`:
  `test_dela_v1_front_running_rechazado`,
  `test_mut_e8_enospc_entre_audv1_y_cols1_reconcilia_on_read_sin_doble_slash`.
- `scripts/sim_iter93_outbox_recovery.py`: simulación (`SIM_ITER93_MUTE8_PASS`).
