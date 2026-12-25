# ADR-038 — `SessionLog` tamper-proof (`MOEVLOG2` + Merkle RFC 6962 + `.sl.hwm`)

- **Estado:** Aceptado (`iter-92`, 2026-12-25).
- **Base:** `main` tras merge de PR-A (`MUT-E7`, `ADR-037`).
- **Relacionados:** `R-28` (`CTLF1`/`CTSH1`/`.hwm`), `ADR-033` (`COLS1`),
  `ADR-035` (recovery `AUDV1`→`COLS1`), `ADR-036` (`SLASH_QUORUM = 2`).

## Contexto

`SessionLog` (`MOEVLOG1`) solo protegía cada registro con CRC-32 (IEEE 802.3).
CRC-32 detecta errores aleatorios de disco, no ataques adversarios: un atacante
con acceso al fichero podía modificar un registro (p. ej. `COLS1`, saldo o
`AUDV1`), recalcular el CRC-32 y engañar al gateway al reiniciar.

## Decisión

1. **Formato `MOEVLOG2` (sin CRC-32):**
   - Cabecera fija de 40 B: `MOEVLOG2` (8 B) + clave pública Ed25519 (32 B).
   - Frame por registro: `[len u32 LE][kind u8][payload][merkle_root 32][sig 64]`.
   - `merkle_root` es la raíz incremental RFC 6962-BLAKE3 (pila de picos
     `O(log n)` amortizado por `append`, idéntica bit a bit a
     `transparency::merkle_tree_hash`).
   - Cada hoja vincula `(index, kind, len(payload), payload)` bajo el dominio
     `MOEV-SL-LEAF-1`; cada firma Ed25519 estricta vincula
     `(index, kind, blake3(payload), merkle_root)` bajo `MOEV-SL-REC-1`.
2. **Anti-rollback externo `<log>.sl.hwm` (`SLHWM1`, 142 B):**
   - Independiente de `<log>.hwm` (que pertenece a `TransparencyLog`).
   - Guarda `SLHWM1 || record_count (u64 LE) || merkle_root (32 B) || pubkey (32 B) || sig_hwm (64 B)`
     firmado bajo `MOEV-SL-HWM-1`.
   - Se actualiza de forma atómica (`tmp` único + `sync_all` + `rename`) en
     `create_signed` y tras cada `append`.
   - Al abrir/verificar, se exige presencia de `.sl.hwm`, firma válida,
     `records >= hwm.record_count` y coincidencia exacta de la raíz del
     prefijo (`merkle_tree_hash(&leaves[..hwm.record_count]) == hwm.merkle_root`).
   - Un fichero `MOEVLOG1` cuando se exige `MOEVLOG2` se rechaza fail-closed
     como rollback/downgrade.
3. **Integración por defecto en `moev-gateway`:**
   - En `AppState::from_config`, `ReceiptSigner` se carga antes de
     `SessionLogQuota`.
   - Cuando `quota_mode = SessionLog` y `receipt_key_path` está configurado,
     se usa `SessionLogQuota::open_signed` con la clave persistente del gateway.
   - `/health` y `/v1/audit/status` exponen `session_log_tamper_proof`.
4. **Compatibilidad:** `MOEVLOG1` se conserva únicamente para dev sin clave
   persistente y tests históricos legados.

## Consecuencias

- `100 / 100` intentos de manipulación (payload, kind, `merkle_root`, firma,
  reordenado, borrado, rollback, clave distinta) se rechazan en los tests de
  `moev-core`, el test E2E de `moev-gateway` y `scripts/sim_iter92_tamper_proof.py`.
- Límite honesto: si un atacante con root local borra simultáneamente el
  fichero `.moevlog` y el `.sl.hwm` (y sustituye ambos por un par vacío nuevo
  tras robar la clave), un log local-only no puede detectarlo sin ancla o
  testigo externo.

## Archivos

- `crates/moev-core/src/storage.rs`: `MOEVLOG2`, `SignedLogState`,
  `SessionLogHwm`, `create_signed*`, `open_signed*`, `verify_signed`,
  5 tests `test_sessionlog_*`.
- `crates/moev-gateway/src/receipts.rs`: `clone_signing_key`.
- `crates/moev-gateway/src/bridge.rs`: `open_signed`, `is_tamper_proof`.
- `crates/moev-gateway/src/routes.rs`: arranque `open_signed` con clave
  persistente, campo `session_log_tamper_proof` en `/health` y
  `/v1/audit/status`.
- `crates/moev-gateway/tests/gateway_tests.rs`: test R-28 actualizado +
  `iter92_sessionlog_tamper_proof_cols1_y_rollback_falla_cerrado`.
- `scripts/sim_iter92_tamper_proof.py`: simulación (`SIM_ITER92_TAMPER_PASS`).
