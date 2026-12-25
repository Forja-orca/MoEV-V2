# ADR-037 — Delator firmado y verificado (`MUT-E7`, `DELA1` / `DelaV1`)

- **Estado:** Aceptado (`iter-92`, 2026-12-25).
- **Base:** `main` en `64991b0` (tras merge de PR #73, `MUT-E6`).
- **Relacionados:** `ADR-033` (`COLS1`), `ADR-035` (recovery `AUDV1`→`COLS1`),
  `ADR-036` (`SLASH_QUORUM = 2`).

## Contexto

Con `MUT-E6` el 10 % de bounty del auditor exige quórum de 2 auditores
registrados distintos. Sin embargo, el 10 % del delator se asignaba
directamente a `entry.challenger_node_id` sin reclamo firmado independiente,
sin registro explícito de clave de delator y sin garantizar ausencia de
colusión con los auditores ni deduplicación por `challenge_id`. Un atacante
podía reclamar la recompensa de delator sin verificación estricta.

## Decisión

1. **Registro canónico `DELA1` (`DelatorClaim` / `DelaV1`, `SessionLog kind = 16`):**
   incluye `challenge_id`, `delator_node_id`, `delator_pubkey`, `ts_secs`,
   `evidence` (opcional, acotada a `256 B`) y firma Ed25519 estricta con
   separación de dominio `MOEV-DELA-V1`.
2. **Registro explícito (`audit_delator_pubkeys`):**
   `GatewayConfig` añade `audit_delator_pubkeys` (validado en TOML y sin
   claves duplicadas). Un delator debe estar registrado en
   `audit_delator_pubkeys` o `cluster_worker_pubkeys`; nunca se aceptan
   delatores anónimos.
3. **Verificación obligatoria (`POST /v1/audit/delator`):**
   antes de persistir `DELA1` se verifica:
   - firma Ed25519 estricta y coincidencia con la clave registrada,
   - desafío conocido y vigente (TTL 24 h) y timestamp en ventana de fraude,
   - `delator_node_id != accused_node_id` (no auto-reporte),
   - `delator_node_id` y su clave no figuran en `audit_auditor_pubkeys` ni en
     los auditores que emitieron veredicto para ese desafío (no colusión),
   - ausencia de reclamo previo y de slash ya ejecutado para `challenge_id`
     (no doble reclamo; serializado con `delator_write_lock`).
4. **No opcional para el pago:**
   tanto en `post_audit_verdict` como en `recover_pending_collateral_slashes`,
   `verified_delator_for_slash` exige un `DELA1` persistido y válido. Si falta
   o falla cualquier comprobación, el slash procede igualmente con
   `whistleblower_reward_milli = 0` y el 10 % se quema (conservación 100 %).

## Consecuencias

- En la simulación (`scripts/sim_iter92_delator.py`) y en el test de
  falsación de gateway, `0 / 100` intentos de delator falso cobran el 10 %
  (`P = 0 % < 1 %`).
- Sin `DELA1` válido el reparto es 10 % auditor / 0 % delator / 90 % quema;
  con `DELA1` válido + quórum 2/2 el reparto es 10 % / 10 % / 80 %.
- La hidratación al arrancar reconstruye `delator_claims` desde `kind = 16`
  de forma idempotente (primero válido gana).
- Límite honesto: el registro de delatores es configuración estática pineada;
  la admisión dinámica de identidades en el ledger queda para iteraciones
  posteriores.

## Archivos

- `crates/moev-core/src/storage.rs`: `KIND_DELATOR_CLAIM = 16`.
- `crates/moev-core/src/audit.rs`: `DelatorClaim` (`DelaV1`), `encode`,
  `decode_strict`, `verify_delator_eligibility` y test de falsación.
- `crates/moev-gateway/src/config.rs`: `audit_delator_pubkeys`.
- `crates/moev-gateway/src/bridge.rs`: `record_delator_claim`,
  `delator_claim_records`, `delator_claim_count`.
- `crates/moev-gateway/src/routes.rs`: `POST /v1/audit/delator`,
  `registered_delator_vk`, `verified_delator_for_slash`, integración en
  `post_audit_verdict`, `recover_pending_collateral_slashes` y
  `/v1/audit/status`.
- `crates/moev-gateway/tests/gateway_tests.rs`: tests `test_dela_v1_*`,
  `test_quorum_slash_con_delator_verificado_paga_todo`, actualización de
  `iter86`/`iter88`.
- `scripts/sim_iter92_delator.py`: simulación (`SIM_ITER92_DELATOR_PASS`).
