# ADR-041 — Hardening de `COLW1` (`E-94a`/`E-94b`) y quórum de slash configurable (`MUT-E10`)

- **Estado:** Aceptado (`iter-94`, 2026-12-25).
- **Base:** `main` en `65ccb3b` (tras merge de `PR #76` y `PR #77`, `iter-93`).
- **Relacionados:** `ADR-034` (borde estricto de liberación 24 h), `ADR-036`
  (`SLASH_QUORUM = 2`), `ADR-039` (`MUT-E8`), `ADR-040` (`COLW1`).

## Contexto

La auditoría con ojos nuevos sobre `iter-93` detectó dos bordes de seguridad
concretos y un límite operativo abierto desde `MUT-E6`:

1. **`E-94a` (bypass de ventana de 24 h por clock skew en `COLW1`):**
   `post_earnings_withdraw` permitía `req.ts_secs <= now + 300`, pero
   `apply_recorded_withdrawal` madura los lotes usando `rec.ts_secs`. Un
   trabajador podía firmar `ts_secs = now + 200` y retirar hasta 5 minutos antes
   de que cerrara la ventana de fraude de 24 h.
2. **`E-94b` (TOCTOU `MUT-E8`→`MUT-E9` y conflicto cruzado de claves):**
   `pending_slash_challenges` se comprobaba antes de adquirir
   `collateral_write_lock` (abriendo una carrera si otro worker añadía un
   pendiente entre ambos pasos), y `registered_withdrawal_vk` usaba `.or_else()`
   silencioso entre `audit_auditor_pubkeys`, `audit_delator_pubkeys` y
   `cluster_worker_pubkeys`.
3. **`MUT-E10` (`SLASH_QUORUM = 2` fijo):** con fracción bizantina `p = 0,30`,
   la probabilidad binomial de slash falso en un pool de `N = 5` con `q = 2` es
   `47,18 %` frente a `16,31 %` con `q = 3` (`2,70 %` en trío fijo vs `9,00 %`
   en par). El operador no podía subir el quórum sin recompilar.

## Decisión

1. **`E-94a`:** `post_earnings_withdraw` rechaza estrictamente
   `req.ts_secs > now` (sin margen futuro de `+300 s`), garantizando
   `rec.ts_secs <= now` tanto en vivo como en replay determinista.
2. **`E-94b`:**
   - Re-comprobación de `pending_slash_challenges` **dentro** de
     `collateral_write_lock` en `post_earnings_withdraw`.
   - `GatewayConfig::validate` y `registered_withdrawal_vk` exigen que si un
     `node_id` figura en más de uno de los tres registros, todas sus entradas
     coincidan byte a byte; cualquier discrepancia falla cerrado.
3. **`MUT-E10`:** nuevo parámetro `audit_slash_quorum` en `GatewayConfig` y
   TOML (default `DEFAULT_AUDIT_SLASH_QUORUM = 2`, rango
   `2..=MAX_CERT_VERDICTS`, y `<= audit_auditor_pubkeys.len()` cuando no está
   vacío). `AuditReplayGuard::from_quota`, `post_audit_verdict` y
   `recover_pending_collateral_slashes` usan el valor configurado;
   `/v1/audit/status` publica `collateral_slash_quorum` y `/v1/audit/verdict`
   publica `slash_quorum_required`.

## Consecuencias

- `0 / 100` intentos de adelantar la maduración con `ts_secs` futuro tienen
  éxito (`test_colw1_ts_futuro_no_adelanta_maduracion`).
- Los conflictos entre registros se rechazan tanto al validar configuración
  como en defensa en profundidad en `POST /v1/earnings/withdraw`.
- El operador puede endurecer el slashing a `3-de-5` (o mayor) vía TOML, y el
  recovery tras reinicio respeta el mismo umbral.

## Archivos

- `crates/moev-gateway/src/config.rs`
- `crates/moev-gateway/src/routes.rs`
- `crates/moev-gateway/tests/gateway_tests.rs`
- `scripts/sim_iter94_quorum_hardening.py`
