# AUDIT_ITER86.md — colateral `COLS1` cableado, binding de auditor y congelación por desafío

- **Base:** `main` en `1731ead` (docs de `iter-85`, PR #63; PR funcional #62
  `cd55667`, CI `51547988046` 6/6; PR #63 CI `51550706074` 6/6).
- **Entrada:** instrucción del operador de seguir el workflow punto a punto:
  relectura fresca, investigación primaria, plan de mutaciones, simulaciones
  físicas/matemáticas, revisión total, batería de tests, optimización y entrega
  lista para producción y para un mundo no confiable donde personas sin
  recursos puedan aportar y recibir inteligencia útil a diario.
- **Resultado:** `MUT-E2` implementado y cableado al gateway: colateral de
  ganancias acumulado desde `CLCR1`, slash `COLS1` (`kind = 14`) persistido y
  reproducido en orden de log, bounty 10/10/80 al auditor y delator, binding
  `auditor_node_id ↔ pubkey` registrada, desafío conocido obligatorio para
  `FraudAttributed`, congelación de retirada mientras hay desafío abierto,
  endpoint `/v1/earnings/collateral/{node_id}`, campos de colateral en
  `/v1/audit/status` y `/v1/audit/verdict`, y test ppm optimizado bajo Miri.
- **Entrega:** PR funcional #64 (`03189d9`), CI `51562380742` **6/6**
  `success`, squash `a0b7077`; PR de docs/LEDGER #65.

## 1. Relectura fresca (errores y posibles mejoras)

| # | Hallazgo | Archivo / referencia | Severidad | Estado en `iter-86` |
| --- | --- | --- | --- | --- |
| 1 | `post_audit_verdict` no ligaba `auditor_node_id` a la clave registrada: con `audit_auditor_pubkeys` configurado, una clave rogue podía insertar primero `(challenge_id, auditor_node_id)` y bloquear al auditor real (duplicado) → DoS de certificado | `crates/moev-gateway/src/routes.rs` | P1 seguridad | **Corregido**: `registered_auditor_matches` exige `node_id` registrado y `pk_bytes == clave registrada` antes de `seen_verdicts.insert`; `auditor_node_id` desconocido o clave no ligada → 400 sin persistir `AUDV1` |
| 2 | En modo sin claves configuradas, cualquier clave podía publicar `FraudAttributed`; al cablear slashing, un atacante podría slashear sin desafío ni auditor registrado | `routes.rs` | P1 seguridad | **Corregido**: `FraudAttributed` exige desafío conocido en `seen_challenges` y mismo `accused_node_id`; solo un auditor registrado (cuando el mapa no está vacío) dispara slash; modo abierto histórico no slashea |
| 3 | `EarningsCollateralLedger` y `BountyPolicy` eran sólo primitivas de motor; el gateway no acumulaba ganancias desde `CLCR1`, no persistía ni liquidaba slashes y no exponía consulta | `credit.rs`, `routes.rs`, `bridge.rs` | P1 economía | **Corregido**: `COLS1` (`KIND_COLLATERAL_SLASH = 14`, 112 B), acumulación en `post_cluster_receipt`, replay al arrancar, `GET /v1/earnings/collateral/{node_id}`, campos en status y veredicto |
| 4 | Replay potencialmente no fiel si un `CLCR1` llegaba tarde con timestamp antiguo: reconstruir “todos los CLCR1 y luego todos los COLS1” podía slashear el lote tardío antes de existir | `routes.rs`, `bridge.rs` | P1 integridad | **Corregido**: `QuotaReader::collateral_replay_records()` devuelve `kind 3/14` en orden de append; test con `CLCR1` tardío apendido tras `COLS1` |
| 5 | Doble slash si dos auditores acusaban el mismo desafío o si se reintentaba | `routes.rs`, `credit.rs` | P1 economía | **Corregido**: `collateral_slashes` por `challenge_id`, hidratado en replay, y `collateral_write_lock` serializa quote→persistencia→aplicación; segundo veredicto devuelve `collateral_already_slashed=true` y no agrega `COLS1` |
| 6 | Carrera de retirada: desafío a las 23,9 h, retirada a las 24,05 h y veredicto a las 24,2 h dejaban el fraude impune porque el lote ya era retirable | `credit.rs`, `routes.rs` | P1 economía | **Corregido**: `GET /v1/earnings/collateral/{node_id}` no libera lotes si hay desafío abierto contra el nodo (`release_frozen_by_challenge=true`); el pendiente sigue embargable |
| 7 | TTL de desafío en memoria de 1 h (`CHALLENGE_TTL_SECS = 3_600`) podía podar un desafío antes de un veredicto válido dentro de la ventana de 24 h | `routes.rs` | P2 disponibilidad | **Corregido**: `CHALLENGE_TTL_SECS = T_FRAUDE_SECS` (24 h), acotado por `MAX_AUDIT_EVENTS`; test de poda actualizado |
| 8 | El test ppm bajo Miri hacía 10.000 hashes BLAKE3 (PR #63 Miri 21m33s, cerca del timeout de 25 min) | `crates/moev-core/src/audit.rs` | P1 CI | **Corregido**: `trials = if cfg!(miri) { 200 } else { 10_000 }` con banda ±15 % (50× menos llamadas PRF); resultado determinista del PRF |
| 9 | Desafíos en memoria no persistidos: un reinicio pierde desafíos abiertos y su congelación; tras la ventana de 24 h del recibo ya no se puede reenviar el desafío para un veredicto nuevo | `routes.rs`, `ADR-033` | P1 disponibilidad | **Sin cambio**: declarado límite; persistir desafíos (`kind` nuevo) queda para siguiente iteración |
| 10 | Delator autodeclarado: un auditor registrado puede abrir el desafío con un alias numérico distinto y cobrar también el 10 % de delator en contabilidad; cualquier auditor registrado puede slashear sin quórum | `routes.rs`, `ADR-033` | P2 incentivos | **Sin cambio**: declarado límite; requiere binding de identidad/anti-sybil y política de quórum de slash |
| 11 | Crash entre `AUDV1` y `COLS1`: son dos appends, no una transacción; si falla el segundo, el veredicto queda sin slash y el replay no lo recalcula | `routes.rs`, `ADR-033` | P2 integridad | **Sin cambio**: declarado límite; idempotencia evita doble slash pero no recupera el slash perdido |
| 12 | `MUT-L4` (coste CPU/RAM/PLE SSD Qwen4), `MUT-V1` (tolerancia hardware), B-4 (portátil 4–6 GB + FFI) y bloqueos externos siguen pendientes | `docs/AUDIT_ITER83.md`, `AUDIT_ITER84.md`, `RESEARCH_SYNTHESIS.md §5` | P1 modelo/hardware | **Sin cambio**; documentado con honestidad |

## 2. Investigación en profundidad (papers, literatura y comunidad)

### 2.1 Retirada y ventana de impugnación (Ethereum y PoS)

- **Ethereum EIP-2982 y Launchpad**
  (<https://eips.ethereum.org/EIPS/eip-2982>,
  <https://launchpad.ethereum.org/en/withdrawals>): el retiro de stake tiene
  un retardo de ~27,3 h (256 epochs) precisamente para que exista tiempo de
  incluir una prueba de slash antes de que el stake salga. No basta con una
  ventana de desafío igual al retardo de retiro: si el desafío llega al final
  de la ventana, el retiro puede ejecutarse antes de que el veredicto se
  incluya.
- **«Optimizing Exit Queues for PoS» (arXiv:2406.05124,
  <https://arxiv.org/abs/2406.05124>):** un retardo fijo de 256 epochs
  mantiene el stake slashable mientras el validador sale; optimizar colas no
  debe eliminar esa ventana. En MoEV la ventana de desafío es 24 h (`S-18`),
  algo menor que 27,31 h de Ethereum, y el riesgo de front-run en el borde se
  cierra con la congelación de retirada mientras hay un desafío abierto
  (`MUT-E2b`); el coste de liquidez honesto sigue en 24 h y sólo un desafío
  abierto añade hasta 24 h de bloqueo (peor caso 48 h).

### 2.2 Optimización de tests bajo Miri

- **Miri y `cfg!(miri)`:** la comunidad (Ralf Jung, 2022; issue
  <https://github.com/rust-lang/miri/issues/1758>) recomienda reducir el
  tamaño de los tests bajo Miri con `let limit = if cfg!(miri) { 10 } else {
  10_000 };` o `#[cfg_attr(miri, ignore)]`, porque Miri interpreta cada hash
  BLAKE3 ~100× más lento. En MoEV el PRF BLAKE3 del test ppm es determinista
  (beacon fijo por índice), así que 200 muestras bajo Miri conservan el
  contraste estadístico con banda ±15 % y reducen 50× las llamadas PRF; no se
  cambia la lógica de producción.

### 2.3 Accountability, binding de identidad y evidencia persistida

- **IA-CCF (USENIX NSDI 2022,
  <https://www.usenix.org/conference/nsdi22/presentation/ramezani>):** para
  accountability individual se firman y registran los mensajes y se gestionan
  las claves de firma por participante; sin ligar `node_id` a su clave
  registrada, un tercero puede apropiarse de la identidad lógica de un auditor.
  Esto respalda `registered_auditor_matches` antes de deduplicar.
- **Accountable Bulletin Boards (ePrint 2023/1869,
  <https://eprint.iacr.org/2023/1869>):** exige evidencia criptográfica
  verificable que identifique al participante culpable; respalda que el
  veredicto `FraudAttributed` sólo se acepte con desafío conocido, firma de
  auditor registrado y que el slash quede como registro binario auditable
  `COLS1` con reparto exacto y conservación.
- **Whistleblower (Proof of Diligence AFT 2024; Polkadot ~10 %; EJLE 2021;
  WTSC26, ya documentados en `iter-85`):** el bounty sale de un slash efectivo
  y no de un fondo nuevo; `iter-86` cablea 10/10/80 y deja el 10 % delator a
  cero cuando no hay delator real (10/0/90). Límite: el `challenger_node_id`
  sigue siendo autodeclarado (sin anti-sybil), y un auditor registrado puede
  slashear sin quórum; documentado en `ADR-033`.

## 3. Plan de mutaciones

| Mutación | Objetivo | Archivos | Verificación |
| --- | --- | --- | --- |
| `MUT-E2a` | Bloquear envenenamiento de dedup y slashing sin auditor registrado; exigir binding `node_id ↔ pubkey`, desafío conocido y acusado coherente; preservar modo abierto sin slash | `crates/moev-gateway/src/routes.rs` | test E2E: poison 400, auditor real 200, no registrado 400, `FraudAttributed` sin desafío 400; tests previos siguen verdes |
| `MUT-E2b` | `COLS1` (`KIND_COLLATERAL_SLASH = 14`, 112 B), `quote_slash`/`apply_recorded_slash`, acumulación `CLCR1`, replay ordenado, dedup por `challenge_id`, write lock, slash 100 % con `BountyPolicy::WHISTLEBLOWER`, endpoint de consulta, status/veredicto, congelación por desafío y TTL 24 h | `storage.rs`, `credit.rs`, `bridge.rs`, `routes.rs` | test core roundtrip/estrictos/replay; test E2E acumulación→slash→replay→anti-doble-slash→freeze→`CLCR1` tardío; test cluster existente con acumulación |
| `MUT-E2c` | Test ppm con `cfg!(miri)` (200 vs 10.000) y banda ±15 % | `crates/moev-core/src/audit.rs` | test core; reducción 50× de llamadas PRF; Miri en CI |
| `MUT-D86` | Simulación, evidencia, docs y PRs | `scripts/sim_iter86_collateral_wiring.py`, `evidence/iter86-*.log`, docs | normal y `-O` → `SIM_ITER86_PASS`; gates locales; CI 6/6 |

## 4. Simulación matemática y física

`scripts/sim_iter86_collateral_wiring.py` (modelo entero en mCU, determinista,
sin dependencias, seguro con `-O`; salida normal y `-O`: `SIM_ITER86_PASS`;
evidencia `evidence/iter86-sim-collateral.log`, 24 líneas LF, 0 CR, 1 662 B,
sha256 `e5df4b8a4a01788fb088905f21d3d66ed7a8a50492a69bb06f28dc2bd51b77bc`):

- **Acumulación y maduración:** nodo 7 con 3 lotes (`1.200 + 2.300 + 1.500 =
  5.000 mCU`); nodo 12 con lote maduro de `4.000 mCU` liberado a retirable;
  conservación exacta tras acumular y liberar.
- **Slash 100 % con delator:** `5.000 = auditor 500 + delator 500 + quema
  4.000`; no toca el retirable ajeno; conservación exacta. Polvo: `1 mCU →
  0/0/1`; sin delator: `5.000 → 500/0/4.500` (10/0/90).
- **Replay idempotente:** un `COLS1` aplicado; segundo registro con el mismo
  `challenge_id` ignorado; estado reiniciado idéntico; registro alterado
  (`auditor+1`, `quema-1`) rechazado.
- **Matriz de autenticación:** `poison` (clave rogue↔auditor 3) rechazado antes
  de dedup; auditor 3 real aceptado; `unregistered` (99) rechazado;
  `unknown_challenge` rechazado; `Valid` acepta sin slash; `FraudAttributed`
  registrado acepta y slashea.
- **Carrera de retirada:** recibo `t=0`, desafío `23,90 h`, retirada `24,05 h`,
  veredicto `24,20 h`. Sin congelación: retira `5.000` y `quote=null` (fraude
  impune). Con congelación: retirada bloqueada hasta `47,90 h`, veredicto
  slashea `5.000`, conservación OK. Ventana base `24 h`; retirada Ethereum
  `256 × 384 s = 98.304 s = 27,31 h`; peor caso con desafío `48 h`.
- **Liquidez:** trabajador honesto sin desafío libera a las 24 h (coste 0);
  sólo un desafío abierto extiende el bloqueo hasta 24 h más.
- **PRF ppm bajo Miri:** `10.000` hashes BLAKE3 (esperado 5.000, banda ±15 %
  con probabilidad ~1) → `200` hashes (esperado 100, P(banda)=0,9661 bajo
  muestreo aleatorio; el PRF real es determinista y el test de Rust fija el
  resultado). Reducción de trabajo PRF: **50×**.

## 5. Implementación

- `crates/moev-core/src/storage.rs`: `KIND_COLLATERAL_SLASH = 14`.
- `crates/moev-core/src/credit.rs`: `COLLATERAL_SLASH_MAGIC = b"COLS1"`,
  `COLLATERAL_SLASH_BYTES = 112`, `COLLATERAL_FRAUD_SLASH_MILLE = 1_000`,
  `CollateralSlashRecord` (`encode`, `decode_strict`, `validate`),
  `EarningsCollateralLedger::quote_slash` y `apply_recorded_slash`;
  `slash_fraud` reutiliza quote+aplicación; test nuevo
  `collateral_slash_record_roundtrip_replay_y_estricto`.
- `crates/moev-core/src/audit.rs`: test ppm con `cfg!(miri)` (200 vs 10.000) y
  banda ±15 %; sin cambios de lógica de producción.
- `crates/moev-gateway/src/bridge.rs`: `QuotaReader` añade
  `record_collateral_slash`, `collateral_slash_records`,
  `collateral_slash_count` y `collateral_replay_records` (orden de append de
  `CLCR1`/`COLS1`); implementación en `SessionLogQuota` y defaults en
  `VolatileQuota`.
- `crates/moev-gateway/src/routes.rs`:
  - `AuditReplayGuard` añade `collateral`, `collateral_slashes` y
    `collateral_write_lock`; `from_quota` reconstruye en orden de log.
  - `post_cluster_receipt` acumula participantes y devuelve
    `collateral_accrued_milli`.
  - `registered_auditor_matches` (binding) y `challenge_freeze_open`;
    `CHALLENGE_TTL_SECS = T_FRAUDE_SECS`.
  - `post_audit_verdict`: binding antes de dedup, desafío conocido y acusado
    coherente para `FraudAttributed`, slash 100 % con `WHISTLEBLOWER`,
    persistencia `COLS1` con `spawn_blocking`, dedup por desafío, respuesta con
    campos de colateral.
  - `GET /v1/earnings/collateral/{node_id}` (auth Bearer) con liberación,
    congelación por desafío y totales; `GET /v1/audit/status` añade totales de
    colateral, `collateral_slashes_persisted`, `collateral_slash_kind`,
    `collateral_fraud_slash_mille`, `collateral_bounty_policy` y
    `collateral_window_secs` (inserción vía `as_object_mut`).
- `crates/moev-gateway/tests/gateway_tests.rs`: test E2E
  `iter86_colateral_ganancias_slash_bounty_replay_y_poisoning` (CLCR1 nuevos y
  maduros, bounties, consulta, congelación, status, reinicio, doble slash y
  `CLCR1` tardío) y aserción de acumulación en
  `post_cluster_receipt_verifica_claves_rechaza_merkle_cero_y_replay`.

## 6. Verificación local y CI

Evidencia local `evidence/iter86-gates.log` (11 líneas LF, 0 CR, 1 353 B,
sha256 `b2e4ce024bf49d39c31e0f2e33468c0c6c8dc0cdef5c522260d15475adfe9a73`):

- `cargo +1.100.1 fmt --all -- --check` → `FMT=0`.
- `cargo +1.100.1 clippy --locked -p moev-core -p moev-gateway --all-targets
  -- -D warnings -W clippy::pedantic -W clippy::nursery` → `CLIPPY=0`.
- `cargo +1.100.1 test --locked -p moev-core --release` → **146 passed,
  0 failed** (103 lib + 43 integración/doctests).
- `cargo +1.100.1 test --locked -p moev-gateway --release` → **109 passed,
  0 failed** (29 lib + 80 `gateway_tests`).
- `python -m py_compile scripts/sim_iter86_collateral_wiring.py` → 0;
  simulación normal y `-O` → `SIM_ITER86_PASS`.
- `cargo +1.100.1 build --locked --release --workspace` → `BUILD=0`.
- CI del PR funcional #64: run `51562380742` sobre `03189d9`, **6/6
  `success`** (Miri 11m22s, gates 11m19s, aarch64 QEMU 11m42s, Windows MSVC
  5m10s, consensus 1m13s, cargo-audit 18s); merge squash `a0b7077`.
- PR de docs/LEDGER #65: CI y merge se anotan en `progress.md`,
  `task_plan.md` y `findings.md` de la raíz al cerrar.

## 7. Límites declarados y siguiente

- Desafíos en memoria (no persistidos): reinicio pierde desafíos abiertos y su
  congelación; ver `ADR-033`.
- Un auditor registrado puede slashear sin quórum; umbral sólo para
  certificado/pago; la configuración de claves es confianza del operador.
- `challenger_node_id` autodeclarado permite sybil de delator en contabilidad
  (sin endpoint de retiro de bounties aún).
- Crash entre `AUDV1` y `COLS1` deja veredicto sin slash; no se recalcula al
  reiniciar.
- Sin endpoint de retiro de colateral/bounties; la exposición es de consulta
  y contabilidad.
- El run de CI del PR #64 midió Miri 11m22s (frente a 15m12s/21m33s de los
  PR de `iter-85`), con 50× menos llamadas PRF en el test ppm; el tiempo
  incluye el resto de la suite Miri y no aísla sólo el test.
- `MUT-L4`, `MUT-V1`, B-4 y los bloqueos externos (TEE real, soak 24 h WAN,
  auditoría externa, HSM físico, multi-máquina real, P2P cifrado) siguen
  pendientes.
