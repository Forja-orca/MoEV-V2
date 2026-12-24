# AUDIT_ITER89.md — persistencia de desafíos sintéticos `AUCH1` (MUT-E5)

- **Base:** `main` tras merge de PR #70 (squash `e9e3d29`).
- **Resultado:** `MUT-E5` implementado: los desafíos sintéticos generados por
  `GET /v1/audit/work` se persisten como `AUCH1` (`kind = 15`) firmados con
  una clave de retador sintético, hidratados al arrancar. Freeze de retirada,
  `FraudAttributed` y auto-certificado sobreviven al reinicio para receipts
  muestreados. Idempotente por `challenge_id` (memoria + disco).
- **Entrega:** PR funcional #70 (CI 6/6); docs en este archivo.

## 1. Relectura fresca

| # | Hallazgo | Severidad | Estado |
|---|---|---|---|
| 1 | Desafíos sintéticos de `/v1/audit/work` solo en memoria → se perdían al reiniciar, perdiendo freeze, `FraudAttributed` y auto-cert | P1 durabilidad | **Corregido** (MUT-E5) |
| 2 | Duplicación al re-ejecutar `GET /v1/audit/work` tras persistencia | P2 | **Corregido**: `persisted_challenges` set + `challenge_write_lock` |
| 3 | Límites heredados siguen abiertos | P1/P2 | Documentados en §7 |

## 2. Mutación

- `AuditReplayGuard` añade `persisted_challenges: Mutex<HashSet<[u8;32]>>`
  hidratado desde `audit_challenge_records`.
- `build_audit_jobs` devuelve `(jobs, new_challenges)` y marca inserción
  nueva en `seen_challenges` (sin duplicar).
- `get_audit_work` persiste cada desafío nuevo como `AUCH1` bajo
  `challenge_write_lock`, con firma Ed25519 de clave sintética fija,
  idempotente por `challenge_id`.
- Simulación `scripts/sim_iter89_synth_challenges.py` → `SIM_ITER89_PASS`
  (50 desafíos, supervivencia 50/50 vs 0/50 sin persistencia).

## 3. Límites restantes (honestos)

1. `SessionLog` CRC-32 no tamper-proof (sin cadena de hashes).
2. Auditor puede slashear sin quórum (sin multi-auditor para slash).
3. Delator autodeclarado (sin prueba de origen).
4. Sin endpoint de retiro de colateral/bounties.
5. `AUDV1`→`COLS1` sigue siendo dual-write (outbox pendiente).
6. `MUT-L4` (coste CPU/RAM/PLE SSD Qwen4), `MUT-V1` (tolerancia hardware),
   `B-4` (portátil 4–6 GB + FFI) pendientes.
7. Clave sintética fija (forjable localmente; aceptable porque los
   desafíos sintéticos son locales al nodo y no se intercambian).
