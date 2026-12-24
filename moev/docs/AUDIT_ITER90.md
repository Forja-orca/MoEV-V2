# AUDIT_ITER90.md — relectura fresca, investigación y plan de mutaciones (ciclo siguiente)

- **Base:** `main` tras merge de PR #71 (docs final delivery).
- **Objetivo:** continuar el workflow punto a punto: relectura con ojos
  nuevos, investigación profunda, plan de mutaciones, simulaciones,
  revisión total, batería de tests y entrega lista para producción en mundo
  no confiable.

## 1. Relectura fresca (errores y posibles mejoras)

| # | Hallazgo | Archivo | Severidad | Propuesta |
|---|---|---|---|---|
| 1 | `SessionLog` CRC-32 no tamper-proof (diseño aceptado; firmas dan autenticidad) | `core/src/storage.rs` | P2 (diseño) | Mantener; añadir cadena de hashes opcional solo si se requiere bulletin board |
| 2 | Slash de colateral por un solo auditor (sin quórum) | `gateway/src/routes.rs` (`post_audit_verdict`) | P1 seguridad | MUT-E6: acumular `FraudAttributed` de ≥2 auditores antes de slashear |
| 3 | Delator autodeclarado (`challenger_node_id`) sin prueba de origen | `core/src/audit.rs` | P1 incentivos | MUT-E7: firmar el desafío con la clave del delator y verificar origen |
| 4 | `AUDV1`→`COLS1` dual-write sin outbox (crash gap) | `gateway/src/routes.rs` | P1 integridad | MUT-E8: outbox transaccional (intención persistida en el mismo append) |
| 5 | Sin endpoint de retiro de colateral/bounties (solo `withdrawable` acumula) | `gateway/src/routes.rs`, `core/src/credit.rs` | P1 UX/economía | MUT-E9: `POST /v1/earnings/withdraw` con freeze checks y payout persistido |
| 6 | `MUT-L4` coste CPU/RAM/PLE SSD Qwen4, `MUT-V1` tolerancia hardware, `B-4` portátil 4–6 GB | `docs/AUDIT_ITER83-84` | P1 modelo/hardware | Medición real en hardware objetivo |
| 7 | Clave sintética fija para desafíos de `/v1/audit/work` (forjable localmente) | `gateway/src/routes.rs` | P3 (aceptado) | Documentado; aceptable porque son locales al nodo |
| 8 | Sin test de inyección de crash/torn-write a nivel de pipeline | `tests/` | P2 | Añadir harness de crash injection en simulación |

## 2. Investigación en profundidad

- **Quórum de slash:** inspirado en Optimism fault proofs (ventana de
  desafío separada de madurez) y Arbitrum BoLD (resolución multi-parte).
  Requiere acumular veredictos `FraudAttributed` de auditores distintos
  antes de disparar `COLS1`.
- **Outbox transaccional:** Chris Richardson (microservices.io) y AWS
  prescriptive guidance. Escribir la intención de slash en el mismo
  append que `AUDV1`; un relay idempotente aplica `COLS1`. Cierra el
  límite de `arXiv:2608.00501`.
- **Retiro:** patrón de withdraw con freeze checks (EIP-2982 style: ventana
  de desafío < madurez). Requiere persistir payout (`AUPA1`-style).
- **Tamper-evidence:** hash chain por registro (Merkle) opcional; el diseño
  actual delega autenticidad en firmas Ed25519, que es suficiente para un
  log local firmado.

## 3. Plan de mutaciones (orden sugerido)

| Mutación | Objetivo | Archivos | Verificación |
|---|---|---|---|
| MUT-E6 | Quórum ≥2 auditores para slash | `gateway/src/routes.rs`, `core/src/audit.rs` | Test E2E: 1 auditor no slashea, 2 sí |
| MUT-E7 | Delator firmado y verificado | `core/src/audit.rs`, `gateway/src/routes.rs` | Test: desafío con clave inválida → 400 |
| MUT-E8 | Outbox `AUDV1`→`COLS1` | `core/src/storage.rs`, `gateway/src/routes.rs` | Test de crash injection: sin hueco |
| MUT-E9 | Endpoint de retiro | `gateway/src/routes.rs`, `core/src/credit.rs` | Test E2E: retiro respeta freeze y madurez |

## 4. Simulaciones

- Extender `sim_iter86/87/88/89` con escenarios de quórum y outbox.
- Añadir `sim_iter90_quorum_outbox.py` con `SIM_ITER90_PASS`.

## 5. Revisión total y batería de tests

- `cargo fmt --check`, clippy pedantic+nursery, `cargo test` core+gateway,
  Miri, cargo audit, aarch64 QEMU, Windows MSVC (CI 6/6).
- Actualizar `FINAL_DELIVERY.md` al cerrar cada mutación.

## 6. Entrega

- Cada mutación sigue el patrón establecido: rama funcional + PR + CI 6/6
  + rama docs + PR + CI 6/6 + merge + actualización de LEDGER/CHANGELOG/
  README/SUPUESTOS.
- Límites honestos se declaran en `FINAL_DELIVERY.md`.

## 7. Estado actual

- Producción: listo con límites declarados (ver `FINAL_DELIVERY.md`).
- Siguiente acción recomendada: MUT-E6 (quórum de slash) por impacto en
  seguridad en mundo no confiable.
