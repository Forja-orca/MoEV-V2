# AUDIT_ITER88.md — recovery del dual-write `AUDV1`→`COLS1` al arrancar

- **Base:** `main` en `3848ab8` (docs de `iter-87`; PR funcional #66 `cd76c71`, CI `51582307692` 6/6; PR docs #67 CI `51588586026` 6/6).
- **Entrada:** instrucción del operador de seguir el workflow punto a punto: relectura fresca, investigación primaria, plan de mutaciones, simulaciones matemáticas/físicas, revisión total, batería de tests, optimización y entrega lista para producción y para un mundo no confiable donde personas sin recursos puedan aportar y recibir inteligencia útil a diario.
- **Resultado:** `MUT-E4` implementado: recovery al arranque que escanea `AUDV1` `FraudAttributed` sin `COLS1`, verifica la firma Ed25519 contra la pubkey registrada del auditor, re-cotiza el slash contra el colateral hidratado y persiste `COLS1` una sola vez; idempotente por `challenge_id`, con contador `collateral_slashes_recovered` en `/v1/audit/status`. Cierra el límite de crash entre `AUDV1` y `COLS1` declarado en `iter-86`/`iter-87`.
- **Entrega:** se anota en el PR y `LEDGER.md` al mergear.

## 1. Relectura fresca (errores y posibles mejoras)

| # | Hallazgo | Archivo / referencia | Severidad | Estado en `iter-88` |
| --- | --- | --- | --- | --- |
| 1 | Crash entre `AUDV1` persistido y `COLS1`: el veredicto `FraudAttributed` queda en el log sin slash; el replay de `AUCH1`/`COLS1` no recalcula el slash y el fraude queda impune si el pendiente luego se retira | `routes.rs`, `bridge.rs` | P1 economía/integridad | **Corregido**: `recover_pending_collateral_slashes` al construir el router detecta `AUDV1` `FraudAttributed` sin `COLS1`, re-cotiza y persiste `COLS1`; test `iter88_recovery_audv1_sin_cols1_al_reiniciar` |
| 2 | El recovery no debe confiar en cualquier `AUDV1` del log: un registro forjado o de auditor no registrado no puede disparar slash | `routes.rs` | P1 seguridad | **Corregido**: solo audita eventos cuyo `auditor_node_id` está en `audit_auditor_pubkeys` y cuya firma verifica con esa pubkey; con el mapa vacío (modo abierto) no slashea; el test incluye un evento firmado por auditor no registrado que se ignora |
| 3 | Doble slash al reiniciar varias veces o si `COLS1` ya estaba persistido | `routes.rs` | P1 economía | **Corregido**: `collateral_slashes` se hidrata desde `COLS1`; el recovery salta `challenge_id` ya slasheados; segundo reinicio deja 1 `COLS1` y `collateral_slashes_recovered=0` |
| 4 | El recovery debe resolver el delator para el reparto 10/10/80 sin inventarlo | `routes.rs`, `audit.rs` | P2 incentivos | **Resuelto**: busca el `AUCH1` persistido (aunque ya no esté fresco) y usa su `challenger_node_id` si es coherente y no es muestreador/acusado/auditor; si no hay `AUCH1` (desafío sintético no persistido) usa `None` (10/0/90) |
| 5 | Observabilidad del recovery | `routes.rs` | P2 operación | **Corregido**: `/v1/audit/status` publica `collateral_slashes_recovered` y se registra en stderr el número de `COLS1` creados al arrancar |
| 6 | Importe del recovery vs importe del crash: si llega un `CLCR1` tardío entre el crash y el reinicio, el pendiente cambia y el slash re-cotizado puede ser mayor o menor que el quote original; no hay registro de intención | `routes.rs` | P2 economía | **Limitación declarada**: el recovery slashea el pendiente actual (100 %); no hay `outbox` con importe fijado. Ver `ADR-035` y §7 |
| 7 | Recovery síncrono dentro de `build_router`: con muchos `AUDV1`/`AUCH1` el arranque hace decodes O(n) y escrituras solo para los que faltan | `routes.rs` | P2 rendimiento | **Medido en simulación**: 20 000 decodes lineales (10 000 `AUDV1` + 10 000 `AUCH1`), 0 I/O extra si no hay pendientes; un `record_collateral_slash` por hueco recuperado |
| 8 | Crash tras persistir `COLS1` y antes de `apply_recorded_slash`: el replay de arranque ya aplica el `COLS1` persistido, así que no hay hueco | `routes.rs` | P2 integridad | **Cubierto por diseño**; el recovery ve `challenge_id` en `collateral_slashes` y no duplica |
| 9 | Límites heredados: desafíos sintéticos de `/v1/audit/work` no persistidos, `SessionLog` CRC-32 no tamper-proof, auditor sin quórum de slash, delator autodeclarado, sin retiro de colateral/bounties | `AUDIT_ITER87.md §7`, `ADR-034` | P1/P2 | **Sin cambio**; documentados |
| 10 | `MUT-L4` (coste CPU/RAM/PLE SSD Qwen4), `MUT-V1` (tolerancia hardware), B-4 (portátil 4–6 GB + FFI) y bloqueos externos siguen pendientes | `AUDIT_ITER83.md`, `AUDIT_ITER84.md` | P1 modelo/hardware | **Sin cambio**; documentado con honestidad |

## 2. Investigación en profundidad (papers, literatura y comunidad)

### 2.1 Dual-write, outbox y recuperación

- **«Machine-Checked Dual-Write Recovery from a Commit Log»** (A. Andreakis,
  arXiv:2608.00501, <https://arxiv.org/abs/2608.00501>): con el mismo estado
  durable del origen y distinto estado del sink, cualquier recuperación que
  solo lea el origen duplica o pierde. La solución práctica es leer la
  aceptación del sink (aquí `COLS1` ya persistido) o registrar una intención
  en el mismo commit que el origen. `iter-88` lee el sink (`COLS1`) y, si
  falta, re-ejecuta el efecto desde el origen `AUDV1`; no es una transacción
  atómica, pero el efecto es idempotente y determinista respecto al libro
  actual.
- **Transactional Outbox** (Chris Richardson, microservices.io,
  <https://microservices.io/patterns/data/transactional-outbox.html>): el
  patrón canónico es escribir el evento de negocio y la intención de efecto en
  la misma transacción local, y que un relay idempotente aplique el efecto en
  el sink. En MoEV el `SessionLog` es append-only: un `outbox` sería un nuevo
  registro `kind` con el importe cotizado en el momento del veredicto. Queda
  como mejora para cerrar la limitación #6.
- **ARIES** (C. Mohan, D. Haderle, B. Lindsay, H. Pirahesh, P. Schwarz,
  «ARIES: A Transaction Recovery Method Supporting Fine-Granularity Locking
  and Partial Rollbacks Using Write-Ahead Logging», ACM TODS 17(1), 1992,
  DOI `10.1145/128765.128770`): la recuperación se apoya en WAL con análisis
  (repetir historia), redo (re-aplicar) y undo (deshacer lo no confirmado);
  las operaciones redo deben ser idempotentes. `iter-88` hace un redo
  idempotente de `AUDV1`→`COLS1` al arranque; el `SessionLog` con CRC-32 es el
  sustituto local del WAL.
- **Idempotent Consumer** (microservices.io,
  <https://microservices.io/patterns/messaging/idempotent-consumer.html>):
  deduplicar por `challenge_id` persistido (`COLS1`) permite reintentar el
  recovery sin duplicar. La comunidad de sistemas distribuidos recomienda
  claves de idempotencia estables en el evento de origen; aquí
  `challenge_id` cumple ese papel.
- **RocksDB crash-recovery**
  (<https://rocksdb.org/blog/2022/10/05/lost-buffered-write-recovery.html>):
  verificar recuperación perdiendo escrituras buffered en cada punto del
  pipeline. MoEV aún no tiene test de inyección de crash/torn-write; el E2E
  `iter88` simula el crash omitiendo `COLS1` y reiniciando con el mismo
  `SessionLog`.

### 2.2 Por qué no basta el optimistic rollup

- **Optimism fault proofs reference**
  (<https://github.com/ethereum-optimism/optimism/blob/develop/docs/public-docs/op-stack/fault-proofs/reference.mdx>)
  y **Arbitrum BoLD**
  (<https://docs.arbitrum.io/how-arbitrum-works/bold/bold-technical-deep-dive>):
  la resolución de una disputa separa la ventana de desafío de la madurez y
  el retiro; el coste de liquidez se paga para que la evidencia sobreviva a
  crash, retrasos y colas. En MoEV el colateral se congela por desafío
  (`iter-86`) y el desafío se persiste antes del ACK (`iter-87`); `iter-88`
  cierra el hueco de crash del slash para que la evidencia `AUDV1` se
  convierta en efecto `COLS1` sin intervención manual.

## 3. Plan de mutaciones

| Mutación | Objetivo | Archivos | Verificación |
| --- | --- | --- | --- |
| `MUT-E4a` | Recovery al arranque `AUDV1`→`COLS1`: verificar firma con pubkey registrada, resolver retador desde `AUCH1`, re-cotizar slash 100 % con `BountyPolicy::WHISTLEBLOWER`, persistir `COLS1`, aplicar e insertar en `collateral_slashes`; idempotente; sin claves no hace nada | `routes.rs` (`recover_pending_collateral_slashes`, `build_router`) | test E2E `iter88_recovery_audv1_sin_cols1_al_reiniciar`: 1 `COLS1` recuperado, reparto, no registrado ignorado, segundo reinicio idempotente |
| `MUT-E4b` | Observabilidad: campo `collateral_slashes_recovered` en `/v1/audit/status`, log de arranque, contador atómico | `routes.rs` | asserts de status en el E2E y compilación clippy |
| `MUT-E4c` | Simulación, evidencia y documentación | `scripts/sim_iter88_recovery_slash.py`, `evidence/iter88-*.log`, docs | normal y `-O` → `SIM_ITER88_PASS`; gates locales; CI 6/6 |

## 4. Simulación

`scripts/sim_iter88_recovery_slash.py` (modelo entero en mCU, determinista,
sin dependencias, seguro con `-O`; salida normal y `-O`: `SIM_ITER88_PASS`,
11 líneas, 809 B):

- **Recovery:** 1 `COLS1` (500 auditor + 500 delator + 4 000 quema) desde
  `AUDV1` sin `COLS1`; se ignoran `FraudAttributed` de auditor no registrado,
  firma inválida y `Valid`; conservación exacta.
- **Idempotencia:** segundo arranque con `COLS1` presente → 0 nuevos,
  pendiente 0.
- **Sin recovery (iter-87):** pendiente 5 000 mCU impune; pérdida esperada
  `5000·p_crash` por crash.
- **Sin `AUCH1` (desafío sintético):** reparto 500/0/4 500 (no inventa
  delator).
- **Ventanas de crash:** pre-`AUDV1` 0; entre `AUDV1` y `COLS1` recovery=1;
  post-`COLS1` recovery=0.
- **Coste:** 20 000 decodes lineales (10 000 `AUDV1` + 10 000 `AUCH1`) al
  arrancar, 0 I/O extra si no hay pendientes; un append por hueco.
- **Límite:** un `outbox` con importe fijado en el veredicto eliminaría la
  re-cotización; el `SessionLog` CRC-32 no es tamper-proof.

## 5. Implementación

- `crates/moev-gateway/src/routes.rs`:
  - `AuditReplayGuard.collateral_slashes_recovered: AtomicU64`.
  - `recover_pending_collateral_slashes(quota, guard, cfg)`:
    - devuelve 0 si `audit_auditor_pubkeys` está vacío;
    - decodifica `AUDV1` (`kind = 4`) `FraudAttributed`;
    - salta `challenge_id` ya presente en `collateral_slashes`;
    - exige `auditor_node_id` registrado y firma Ed25519 válida con su pubkey;
    - busca `AUCH1` (`kind = 15`) para obtener `(accused, challenger)`;
      challenger `None` si es muestreador, acusado, auditor, incoherente o no
      hay `AUCH1`;
    - re-cotiza `quote_slash` 100 % con `BountyPolicy::WHISTLEBLOWER`, persiste
      `COLS1` con `ts_secs = rec.ts_secs` y aplica `apply_recorded_slash`;
    - incrementa `collateral_slashes_recovered` y devuelve el número de
      `COLS1` creados; errores de persistencia se registran y cortan el bucle.
  - `build_router` llama al recovery antes de servir y registra el conteo en
    stderr.
  - `get_audit_status` publica `collateral_slashes_recovered`.
- `crates/moev-gateway/tests/gateway_tests.rs`:
  `iter88_recovery_audv1_sin_cols1_al_reiniciar` construye `CLCR1` (nodos 7 y
  8), dos `AUCH1` y dos `AUDV1` sin `COLS1` (auditor 2 registrado para 7;
  auditor 3 no registrado para 8); tras reiniciar comprueba 1 `COLS1`,
  `slashed_milli = share_7`, `challenger = 9`, bounties 10/10 y quema 80 %,
  nodo 8 intacto, `collateral_slashes_recovered=1`; segundo reinicio
  idempotente `0` recuperados y `1` persistido.

## 6. Verificación local y CI

- `fmt` 0, `clippy` pedantic/nursery 0.
- `moev-core`: 147 passed; `moev-gateway`: 112 passed (31 lib + 81
  integración).
- Simulación normal y `-O` → `SIM_ITER88_PASS`.
- `cargo build --locked --release --workspace` 0.
- Evidencia: `evidence/iter88-gates.log`, `evidence/iter88-sim-recovery.log`.
- CI del PR funcional y del PR docs/LEDGER: se anota en `LEDGER.md` al
  mergear; sin 6/6 no se mergea.

## 7. Límites declarados

- **Re-cotización, no importe fijado:** si un `CLCR1` tardío cambia el
  pendiente entre el crash y el reinicio, el slash recuperado usa el pendiente
  actual (100 %), no el quote del momento del veredicto. Un outbox con importe
  fijado (Transactional Outbox) sería el siguiente paso.
- **Desafío sintético no persistido:** el recovery no tiene `AUCH1`; reparte
  10/0/90 en lugar de 10/10/80. No inventa delator.
- **`SessionLog` CRC-32 no tamper-proof:** un atacante con control del disco
  puede borrar `AUDV1` o `COLS1`; no hay test de inyección de crash/torn-write
  (solo la simulación E2E del hueco).
- **Auditor sin quórum de slash:** sigue abierto; el recovery verifica firma
  individual registrada, no quórum.
- **`challenger_node_id` autodeclarado** (sybil contable), sin quórum ni
  binding de identidad; **sin retiro de colateral ni bounties**.
- **Recovery síncrono en `build_router`:** O(n) en `AUDV1`+`AUCH1`; en un log
  patológico con 10 000 eventos puede retrasar el arranque (la simulación
  modela el coste, no lo mide en hardware).
- **`MUT-L4`**, **`MUT-V1`**, **B-4** y los bloqueos externos (TEE real, soak
  24 h WAN, auditoría externa, HSM físico, multi-máquina real, P2P cifrado)
  siguen pendientes.
