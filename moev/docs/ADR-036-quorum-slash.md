# ADR-036 — Quórum de slash (`MUT-E6`, `SLASH_QUORUM = 2`)

- **Estado:** Aceptado (`iter-91`, 2026-12-24).
- **Base:** `main` tras merge de PR #72 (`docs/audit-iter90-plan`).
- **Relacionados:** `ADR-033` (`COLS1`), `ADR-035` (recovery `AUDV1`→`COLS1`),
  `docs/AUDIT_ITER90.md` (hallazgo #2), Optimism fault proofs, Arbitrum BoLD.

## Contexto

`post_audit_verdict` slasheaba el colateral con el primer veredicto
`FraudAttributed` firmado por un auditor registrado. Un solo auditor
corrupto podía forzar un slash falso sobre un nodo honesto. En un mundo no
confiable el coste del ataque debe ser al menos dos identidades registradas
distintas.

## Decisión

1. **Quórum `SLASH_QUORUM = 2`:** el slash exige que dos auditores
   registrados distintos emitan `FraudAttributed` para el mismo
   `challenge_id`.
2. **En línea:** `AuditReplayGuard.fraud_verdict_auditors` es un mapa
   `challenge_id → {auditor_node_id}`. En `post_audit_verdict` cada
   `FraudAttributed` de auditor registrado se registra en el conjunto; el
   bloque de slash solo corre cuando el tamaño del conjunto es `>= 2`.
   El primer veredicto se persiste (`AUDV1`) y se acepta, pero no crea
   `COLS1`; el segundo auditor registrado distinto dispara el slash con
   reparto 10 % auditor / 10 % delator / 80 % quema.
3. **Recovery:** al arrancar, `from_quota` hidrata `fraud_verdict_auditors`
   desde los `AUDV1` `FraudAttributed`. `recover_pending_collateral_slashes`
   agrupa los eventos por `challenge_id` y solo slashea los que tienen
   `>= 2` auditores distintos con firma válida. Sigue siendo redo idempotente
   (un `COLS1` existente se salta).
4. **Anti-doble-slash:** sin cambios; `collateral_slashes` y la comprobación
   `already` siguen evitando un segundo `COLS1` aunque lleguen más auditores.
5. **Observabilidad:** sin contadores nuevos; el comportamiento se observa en
   `collateral_slashed`, `collateral_already_slashed` y
   `collateral_slashes_persisted`.

## Consecuencias

- El coste de un slash falso sube de 1 a 2 identidades registradas; con
  fracción corrupta `p` la probabilidad de asignación adversaria baja de
  `p` a `p²` (sim: `SIM_ITER91_PASS`, 20x menos a p=0.05, 3.3x menos a p=0.30).
- La detección de fraude real sigue siendo alta con 5 auditores: `0.9995`
  con 90 % honestos, `0.913` con 60 % honestos.
- Latencia: el slash ocurre en el 2.º veredicto distinto; el primer
  `FraudAttributed` ya persiste `AUDV1`, así que no se pierde evidencia.
- Límite: `SLASH_QUORUM` está fijo en código (2), no configurable en runtime.
- Límites previos siguen: `SessionLog` CRC-32 no tamper-proof, delator
  autodeclarado, sin endpoint de retiro, dual-write `AUDV1`→`COLS1`.

## Archivos

- `crates/moev-gateway/src/routes.rs`: campo `fraud_verdict_auditors`,
  hidratación en `from_quota`, quórum en `post_audit_verdict` y en
  `recover_pending_collateral_slashes`.
- `crates/moev-gateway/tests/gateway_tests.rs`: `iter86` y `iter88`
  actualizados para 2 auditores registrados.
- `scripts/sim_iter91_quorum_slash.py`: simulación (`SIM_ITER91_PASS`).
