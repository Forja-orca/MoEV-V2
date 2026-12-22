# LEDGER — iter-54a (2026-12-22): 5 fixes P1 críticos (`receipts`, `merkle`, `consensus`, `M8B`, `storage`)

- **PR**: rama `iter-54a` → `main` (`enforce_admins: true` activo). Detalle completo en [`docs/AUDIT_ITER54A.md`](../AUDIT_ITER54A.md).
- **Cambios**:
  1. `receipts.rs` + `routes.rs`: `getrandom` fail-closed, prefijos de longitud en `canonical_bytes`, `verify_strict`, hex minúsculo estricto, validación `rcpt-<hex>` + `verify()` en fallback de ledger.
  2. `merkle.rs`: separación de dominio RFC 6962 §2.1 (`0x00` hoja / `0x01` nodo interno) + validación `leaves.len() == n_leaves`.
  3. `moev-consensus/src/lib.rs`: `FUTURE_VIEW_WINDOW = 50` (`ConsensusError::FutureView`), `on_vote` rechaza `height <= committed_height` cuando `committed_height > 0`, doc stale actualizado.
  4. `routes.rs`: `billable_milli` (mínimo `1 mCU` por generación `>= 1` token; rechazo `429` con `saldo_milli == 0`).
  5. `storage.rs`: frame único `[len][crc][kind][payload]` + rollback `set_len(old_len)` + `sync_all()` en error.
  6. Limpieza de líneas `"pendiente"` en `docs/AUDIT_ITER53.md` y `LEDGER.md` (run `51158844841` 5/5 `success`, `enforce_admins: true`).
- **Evidencia**:
  - `evidence/iter54a-workspace-gates.log` (`69` suites / `311` passed `ci-debug`, `45` suites / `253` passed `release`, `PHYS=0`, `SIM=0`, `PINS_OK=11/11`; rerun `FMT=0 CLIPPY=0` tras backticks en `` `DoS` ``).
  - `evidence/iter54a-olmoe-gateway-real.log` (`SHA-256 3a5f3c10…8c27`, `pins/ITER54A_OLMOE_GATEWAY_PROOF.sha256` cableado como pin #12 en `ci-raiz.yml`): `SMOKE_OLMOE_GATEWAY_OK`, saldo exacto `999999973`, `0` CR, `0` fugas.
