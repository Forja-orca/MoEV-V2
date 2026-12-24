# AUDIT_ITER87.md — persistencia `AUCH1` de desafíos, frescura TTL y borde estricto de liberación

- **Base:** `main` en `1b2f4e4` (docs de `iter-86`; PR funcional #64 `a0b7077`, CI `51562380742` 6/6; PR docs #65 CI `51564654938` 6/6).
- **Entrada:** instrucción del operador de seguir el workflow punto a punto: relectura fresca, investigación primaria, plan de mutaciones, simulaciones matemáticas/físicas, revisión total, batería de tests, optimización y entrega lista para producción y para un mundo no confiable donde personas sin recursos puedan aportar y recibir inteligencia útil a diario.
- **Resultado:** `MUT-E3` implementado y cableado al gateway: desafíos persistidos en `AUCH1` (`kind = 15`, 205 B firmados con pubkey + Ed25519), escritura durable antes del ACK, hidratación solo de desafíos frescos, frescura obligatoria para `FraudAttributed`, congelación y auto-certificado, liberación estricta (`now > ts + 24 h`) en colateral y fianza, observabilidad en `/v1/audit/status`, test E2E de reinicio y simulación `SIM_ITER87_PASS`.
- **Entrega:** PR funcional #66 (`ded2b39`), CI `51582307692` **6/6** `success` (Miri 11m39s, gates 9m27s, aarch64 QEMU 11m49s, Windows MSVC 5m42s, consensus 1m13s, audit 23s), squash `cd76c71`; PR de docs/LEDGER #67.

## 1. Relectura fresca (errores y posibles mejoras)

| # | Hallazgo | Archivo / referencia | Severidad | Estado en `iter-87` |
| --- | --- | --- | --- | --- |
| 1 | `seen_challenges` se inicializaba vacío en `from_quota`: un reinicio perdía desafíos abiertos, deduplicación y congelación de retirada; tras cerrar la ventana del recibo ya no se podía reenviar el desafío | `routes.rs`, `bridge.rs` | P1 disponibilidad/economía | **Corregido**: `AUCH1` (`KIND_AUDIT_CHALLENGE = 15`) persistido con `spawn_blocking` y `sync_all` antes de responder y de insertar en memoria; hidratación en `from_quota`; test E2E verifica freeze del nodo 13 tras reinicio sin re-post |
| 2 | `post_audit_verdict` buscaba el desafío sin comprobar frescura: un desafío viejo (no podado) autorizaba `FraudAttributed` días después con timestamp nuevo | `routes.rs` | P1 seguridad | **Corregido**: `lookup_fresh_challenge` exige `now - seen_at <= CHALLENGE_TTL_SECS`; un desafío caducado → 400 y no autoriza fraude |
| 3 | `challenge_freeze_open` y `maybe_build_certificate` Miraban el desafío sin TTL: congelación o certificado sobre desafío viejo aunque el mapa no se hubiera podado | `routes.rs` | P1 economía/integridad | **Corregido**: `const fn challenge_entry_fresh` se aplica a congelación y auto-certificado; `GET /v1/earnings/collateral` deja de congelar al expirar el TTL |
| 4 | Carrera de 1 s en el borde exacto: `FraudWindow::can_challenge` acepta `now == receipt_ts + 24 h`, pero `release_matured` liberaba en `ts + 24 h <= now` | `credit.rs` | P1 economía | **Corregido**: `release_matured` libera solo con `now > ts + 24 h`; `FraudWindow::can_release_bond` también estricto (`EscrowLedger::release_if_unlocked`); tests core del borde |
| 5 | El desafío persistido debía ser evidencia verificable: un registro solo con campos canónicos permitía inyectar un `AUCH1` sin firma en un log corrupto/local | `audit.rs`, `routes.rs` | P2 integridad | **Corregido**: `AUCH1` incluye `challenger_pubkey` (32 B) y `sig` (64 B); `decode_strict` valida `challenge_id` canónico, disjunción, ventana de fraude y firma Ed25519 estricta |
| 6 | Dos `POST /v1/audit/challenge` concurrentes podían duplicar el append antes de que el primero insertara en memoria | `routes.rs` | P2 integridad/DoS | **Corregido**: `challenge_write_lock` serializa check → append durable → alta en memoria; el desafío no se hace visible hasta que está en disco |
| 7 | Estado de desafíos no observable: operador no podía distinguir persistidos de activos ni conocer reglas de frescura/liberación | `routes.rs` | P2 operación | **Corregido**: `/v1/audit/status` publica `audit_challenges_persisted`, `audit_challenges_fresh`, `audit_challenge_kind`, `challenge_ttl_secs`, `challenge_freshness_rule` y `collateral_release_rule`; respuesta de challenge añade `challenge_persisted`, `persisted_kind`, `challenge_seen_at_secs` |
| 8 | Desafíos sintéticos de `GET /v1/audit/work` (`SAMPLING_CHALLENGER_ID`) no se persisten; se regeneran deterministamente al consultar trabajos dentro de la ventana | `routes.rs` | P2 disponibilidad | **Sin cambio**: declarado límite; persistirlos añadiría escrituras en un GET y no está en el plan |
| 9 | Límites heredados: auditor registrado sin quórum de slash, `challenger_node_id` autodeclarado (sybil contable), crash `AUDV1`→`COLS1` sin recovery, sin endpoint de retiro de colateral/bounties | `ADR-033`, `ADR-034` | P1/P2 | **Sin cambio**: declarados; `arXiv:2608.00501` sostiene que el dual-write no se cierra solo con el origen |
| 10 | `optimistic` rollups separan ventana de desafío de retardo de madurez/retirada (Optimism: challenge 24 h, proof maturity 7 d, withdrawal 3.5 d); MoEV ya tiene freeze por desafío y borde estricto | `docs/RESEARCH_SYNTHESIS.md` addendum `iter-87` | P2 diseño | **Aplicado** el principio: no liberar en la frontera de la ventana; el freeze cubre la resolución posterior |
| 11 | `MUT-L4`, `MUT-V1`, B-4 y bloqueos externos (TEE real, soak 24 h WAN, auditoría externa, HSM físico, multi-máquina real, P2P cifrado) siguen pendientes | `AUDIT_ITER83.md`, `AUDIT_ITER84.md` | P1 modelo/hardware | **Sin cambio**; documentado con honestidad |

## 2. Investigación en profundidad (papers, literatura y comunidad)

### 2.1 Retirada, ventana de impugnación y resolución

- **Ethereum EIP-2982** (<https://eips.ethereum.org/EIPS/eip-2982>): tras salir
  de la cola, hay ~27 h antes de poder retirar; el texto dice que el periodo
  «asegura que, si un validador se comportó mal, hay tiempo para detectarlo y
  slashearlo incluso si la cola de salida está casi vacía» y da tiempo a los
  desafíos de proof-of-custody. **Launchpad**
  (<https://launchpad.ethereum.org/en/withdrawals>) precisa 256 epochs
  (~27,3 h). **«Optimizing Exit Queues for PoS»** (arXiv:2406.05124,
  <https://arxiv.org/abs/2406.05124>) formaliza la tensión liquidez/seguridad:
  retirar rápido sin retardo elimina accountability porque los validadores
  maliciosos salen antes de la prueba. MoEV mantiene 24 h (`S-18`) y ahora
  bloquea la liberación en la igualdad: el borde exacto pertenece a la ventana
  de desafío, no a la retirada.
- **Optimism fault proofs reference**
  (<https://github.com/ethereum-optimism/optimism/blob/develop/docs/public-docs/op-stack/fault-proofs/reference.mdx>)
  y **Arbitrum BoLD docs**
  (<https://docs.arbitrum.io/how-arbitrum-works/bold/bold-technical-deep-dive>):
  la comunidad separa `challengePeriodSeconds` (24 h en `PreimageOracle`),
  `proofMaturityDelaySeconds` (7 d) y `withdrawalDelaySeconds` (3.5 d); BoLD
  garantiza resolución en una ventana fija. Lección aplicada: una vez abierto
  un desafío, la resolución necesita su propio TTL (aquí 24 h desde `seen_at`)
  y la retirada no debe ejecutarse en el instante frontera.

### 2.2 Evidencia durable antes de reconocer

- **«The Acknowledgment Point Is the System: Durable Policy-Decision Receipts
  for AI Audit Evidence»** (N. K. S. Beshane, arXiv:2608.17176, v2 2026-10-05,
  <https://arxiv.org/abs/2608.17176>): devolver la decisión antes de una
  escritura durable no garantiza que la evidencia sobreviva a un crash
  inmediato; el recibo debe declarar si la frontera de sincronización se
  completó. Mide el trade-off: en su Apple M4, 4 hilos y prompts de 2048 B,
  evidencia buffered ≈ 27 193 req/s (141,9 µs mediana) frente a full sync
  ≈ 242 req/s (16,0 ms mediana). En MoEV el `append` de `SessionLog` hace
  `sync_all` por registro: `post_audit_challenge` persiste `AUCH1` antes de
  insertarlo en memoria y antes del ACK; el coste aplica solo a desafíos
  (evento raro), no a cada inferencia. No se midió latencia local; la respuesta
  declara `challenge_persisted: true`, `persisted_kind: 15` y
  `challenge_seen_at_secs` como frontera explícita (no es un recibo firmado).
- **«Machine-Checked Dual-Write Recovery from a Commit Log»** (A. Andreakis,
  arXiv:2608.00501, <https://arxiv.org/abs/2608.00501>): demuestra que la
  recuperación solo con el estado del origen no puede decidir si un efecto se
  aplicó en un segundo sistema; dos estados post-crash con el mismo origen y
  distinto sink son indistinguibles, así que se duplica o se pierde. Esto
  explica por qué no se finge recovery de `AUDV1`→`COLS1`: falta leer la
  aceptación del sink (`COLS1`) o un outbox/reconcile transaccional. Para
  `AUCH1` no hay dual-write: si el proceso cae después del append y antes del
  alta en memoria, el reinicio hidrata el desafío desde el log.

### 2.3 Accountability y memoria persistida

- **Accountable Bulletin Boards** (Graf, Küsters, Rausch, Egger, Bechtold,
  Flinspach; ePrint 2023/1869, IEEE CSF 2024,
  <https://eprint.iacr.org/2023/1869>): un bulletin board es un canal de
  broadcast con memoria y la accountability exige evidencia verificable que
  identifique la desviación; su `Fabric* BB` es el primer BB accountable
  probado en UC sin componentes confiables. MoEV sigue siendo un gateway
  centralizado confiable (no es un BB distribuido), pero `AUCH1` firmado +
  `AUDV1` + `COLS1` dan memoria y evidencia reproducible; la firma del desafío
  evita confiar solo en el campo canónico del log.
- **IA-CCF** (Shamis et al., USENIX NSDI 2022, arXiv:2105.13116,
  <https://www.usenix.org/conference/nsdi22/presentation/shamis>): firma y
  registra mensajes de protocolo y gestiona las claves de firma mediante un
  sub-ledger de gobernanza para asignar culpa individual. Refuerza guardar
  `challenger_pubkey` en `AUCH1`; el sub-ledger/rotación de claves sigue
  pendiente.
- **RocksDB crash-recovery** (<https://rocksdb.org/blog/2022/10/05/lost-buffered-write-recovery.html>):
  la comunidad verifica recuperación sin “huecos” simulando escrituras
  buffered perdidas. MoEV usa `sync_all` por append y CRC-32, pero aún no
  tiene test de inyección de crash/torn-write sobre `AUCH1`; queda como
  siguiente prueba de caos (el CRC-32 detecta corrupción accidental, no
  manipulación adversaria).

## 3. Plan de mutaciones

| Mutación | Objetivo | Archivos | Verificación |
| --- | --- | --- | --- |
| `MUT-E3a` | `KIND_AUDIT_CHALLENGE = 15`; `AUCH1` 205 B (magia, challenge_id, receipt_hash, 5×u64, pubkey, sig) con `encode`/`decode_strict`/`validate` firmado; persistir en `post_audit_challenge` con `spawn_blocking` + `challenge_write_lock` antes de ACK y de alta en memoria; hidratar solo frescos en `from_quota`; métodos en `QuotaReader`/`SessionLogQuota`; campos de status | `storage.rs`, `audit.rs`, `bridge.rs`, `routes.rs` | test core `AUCH1`; test E2E `iter86_...` ampliado; status y campos de respuesta |
| `MUT-E3b` | Frescura `now - seen_at <= 24 h` para `FraudAttributed`, freeze y auto-certificado (`lookup_fresh_challenge`, `const fn challenge_entry_fresh`); liberación estricta `now > ts + 24 h` en `EarningsCollateralLedger::release_matured` y `FraudWindow::can_release_bond` | `audit.rs`, `credit.rs`, `routes.rs` | tests core de borde y `lookup_fresh_challenge`; test E2E de freeze tras reinicio; simulación |
| `MUT-E3c` | Simulación, evidencia y documentación | `scripts/sim_iter87_challenge_persistence.py`, `evidence/iter87-*.log`, docs | normal y `-O` → `SIM_ITER87_PASS`; gates locales; CI 6/6 |

## 4. Simulación matemática y física

`scripts/sim_iter87_challenge_persistence.py` (modelo entero, determinista, sin
dependencias, seguro con `-O`; salida normal y `-O`: `SIM_ITER87_PASS`;
evidencia `evidence/iter87-sim-challenge.log`, 19 líneas LF, 0 CR, 1 897 B,
sha256 `06ad6e2a53b43bb77feaaf6e2f9c97e2926e0d4f57ba6230472653937b901dcb`):

- **Codec firmado:** roundtrip de 205 B; rechaza magia, longitud,
  `challenge_id` no canónico, firma alterada, pubkey alterada, auto-desafío y
  fuera de ventana.
- **Persistencia y reinicio:** 1 `AUCH1` persistido → 1 hidratado; duplicado
  400 sin segundo append; freeze del nodo 7 intacto; `FraudAttributed` directo
  con el desafío hidratado → 200; nodo 13 con lote maduro libera 2 500 mCU.
- **Desafío viejo:** a edad 86 401 s, la lógica antigua aceptaba veredicto
  (200) y congelaba (`freeze=True`); la nueva rechaza (400, `freeze=False`); el
  reinicio hidrata 0 y descarta 1.
- **Borde exacto:** en `t_receipt + 24 h`, `can_challenge=True`; el modelo
  antiguo libera 6 000 mCU en igualdad, el nuevo libera 0; desafío y veredicto
  se aceptan en el borde; +1 s sigue congelado por desafío fresco; al expirar
  el TTL del desafío se liberan 6 000 mCU y se conserva el total.
- **Rejilla de reinicios:** a +0 s, +3 600 s, +43 200 s y +86 400 s hidrata 1;
  a +86 401 s y +172 800 s hidrata 0 y descarta 1; supervivencia 4/6 (66 %)
  frente a 0/6 sin persistencia (porque la rejilla incluye offsets > TTL).
- **Carrera de borde:** 1 slot vulnerable por ventana de 86 401 s con la regla
  antigua (`p ≈ 1,157×10⁻⁵`), 0 con la estricta.
- **Durabilidad y comparación:** 1 append `AUCH1` firmado (205 B) + `sync_all`
  antes del ACK por desafío; referencia externa de 16 ms mediana por sync total
  (arXiv:2608.17176, Apple M4) no medida aquí. Ventana MoEV 24 h < retirada
  Ethereum EIP-2982 27,31 h; freeze por desafío abierto puede llegar a 48 h.
- **Límite declarado:** `AUDV1`→`COLS1` sigue siendo dual-write;
  arXiv:2608.00501 prueba que la recuperación solo con el origen no puede
  cerrarlo sin evidencia del sink.

## 5. Implementación

- `crates/moev-core/src/storage.rs`: `KIND_AUDIT_CHALLENGE = 15`.
- `crates/moev-core/src/audit.rs`: `AUDIT_CHALLENGE_MAGIC = b"AUCH1"`,
  `AUDIT_CHALLENGE_BYTES = 205`, `AuditChallengeRecord` (campos + pubkey +
  firma), `validate` con `challenge_id` canónico, disjunción, ventana y
  `verify_signature`; `AuditChallenge::verify_signature` privado reutilizado
  por `verify`; `FraudWindow::can_release_bond` estricto (`>`); test
  `auch1_desafio_persistido_roundtrip_estricto_y_borde`.
- `crates/moev-core/src/credit.rs`: `EarningsCollateralLedger::release_matured`
  libera solo con `now > ts + T_FRAUDE_SECS`; test de colateral actualizado
  (en igualdad 0, a +1 s libera).
- `crates/moev-gateway/src/bridge.rs`: `QuotaReader` añade
  `record_audit_challenge`, `audit_challenge_records`,
  `audit_challenge_count`; `SessionLogQuota` persiste/lee `kind = 15`.
- `crates/moev-gateway/src/routes.rs`:
  - `challenge_entry_fresh` (`const fn`), `lookup_fresh_challenge`;
    `prune_seen_challenges` y `challenge_freeze_open` usan frescura.
  - `AuditReplayGuard` añade `challenge_write_lock`; `from_quota` hidrata
    `seen_challenges` solo con `AUCH1` fresco (`now - seen_at <= 24 h`), tope
    `MAX_AUDIT_EVENTS`.
  - `post_audit_challenge`: valida firma/ventana; bajo `challenge_write_lock`
    comprueba duplicado y tope, persiste `AUCH1` con `spawn_blocking`, y solo
    tras éxito inserta en memoria; respuesta con `challenge_persisted: true`,
    `persisted_kind: 15`, `challenge_seen_at_secs`.
  - `post_audit_verdict`: `FraudAttributed` exige desafío fresco y acusado
    coherente; `maybe_build_certificate` recibe `now` y usa
    `lookup_fresh_challenge`.
  - `get_audit_status`: campos nuevos insertados vía `as_object_mut`.
- `crates/moev-gateway/tests/gateway_tests.rs`: test E2E
  `iter86_colateral_ganancias_slash_bounty_replay_y_poisoning` ampliado;
  además `iter78_recovery_audc1_sin_aupa1_al_reiniciar_y_on_read` y el helper
  `fund_audit_pool_y_mint_receipt` (usado por `iter79_*`) dejan de asumir que
  `jobs[0]` es el receipt de 40 000 mCU: la petición de financiación (800 000
  mCU) también puede salir muestreada (~29‰), como destaparon los CI de
  `iter-87` (iter78 en el PR #66 e iter79 en el PR #67); ahora seleccionan el
  job por cu. El E2E de colateral también dejó de exigir `seen_at == now`
  exacto (el servidor puede cruzar el segundo): exige `seen_at >= now` y que
  coincida con `challenge_seen_at_secs` de la respuesta:
  `challenge_persisted`, `AUCH1` decodificado, `/v1/audit/status` con 3
  desafíos persistidos/frescos, tras reinicio freeze del nodo 13 y del nodo 7
  con su lote tardío no slasheado, re-post duplicado 400, `FraudAttributed`
  directo 200, sin doble slash. Tests unitarios de `challenge_entry_fresh` y
  `lookup_fresh_challenge`.

## 6. Verificación local y CI

Evidencia local `evidence/iter87-gates.log` (30 líneas LF, 0 CR, 2 249 B,
sha256 `c3cce5b4b72db69ccd26383839c54e3c54e5939595827c77802e0d1b78b60ca0`):

- `cargo +1.100.1 fmt --all -- --check` → 0.
- `cargo +1.100.1 clippy --locked -p moev-core -p moev-gateway --all-targets
  -- -D warnings -W clippy::pedantic -W clippy::nursery` → 0.
- `cargo +1.100.1 test --locked -p moev-core --release` → **147 passed,
  0 failed** (104 lib + 43 integración/doctests).
- `cargo +1.100.1 test --locked -p moev-gateway --release` → **111 passed,
  0 failed** (31 lib + 80 `gateway_tests`).
- `python -m py_compile scripts/sim_iter87_challenge_persistence.py` → 0;
  simulación normal y `-O` → `SIM_ITER87_PASS` (19 líneas cada una).
- `cargo +1.100.1 build --locked --release --workspace` → 0 (55,87 s).
- CI de los PR de `iter-87`: se anota en `LEDGER.md` y ficheros raíz al
  mergear; sin 6/6 no se mergea.

## 7. Límites declarados y siguiente

- **Desafíos sintéticos de `/v1/audit/work`:** no se persisten; se regeneran
  deterministamente al pedir trabajos dentro de la ventana del recibo. Un
  `FraudAttributed` sobre un desafío muestreado requiere que el trabajo se haya
  servido antes del reinicio o volver a servirse (dentro de las 24 h).
- **Log local no es tamper-proof:** `SessionLog` usa CRC-32 para corrupción
  accidental; `AUCH1` firmado permite verificar el desafío al hidratar, pero un
  atacante con control del disco puede borrar o truncar el log (no hay
  replicación ni Merkle de `kind = 15`). No hay test de inyección de
  crash/torn-write.
- **Auditor registrado sin quórum de slash** y **`challenger_node_id`
  autodeclarado** (sybil contable) siguen abiertos; requieren gobernanza de
  claves/identidad y umbral de slash.
- **Crash `AUDV1`→`COLS1`:** dos appends no transaccionales; si falla el
  segundo, el veredicto queda sin slash y el replay no lo recalcula
  (`arXiv:2608.00501` explica el límite de recuperación solo-origen). Un
  outbox/reconcile que lea `COLS1` queda pendiente.
- **Sin retiro de colateral ni de bounties:** `GET /v1/earnings/collateral`
  expone saldos; falta endpoint de retiro/transferencia.
- **Respuesta de challenge no es recibo firmado:** declara la frontera de
  durabilidad (`challenge_persisted`, `persisted_kind`, `seen_at`) pero el
  gateway no firma esa respuesta; el operador sigue siendo confianza del
  sistema.
- **`MUT-L4`** (coste CPU/RAM/PLE SSD Qwen4), **`MUT-V1`** (tolerancia
  hardware), **B-4** (portátil 4–6 GB + FFI `BONSAI_FFI_STANDARD_PASS`) y los
  bloqueos externos (TEE real, soak 24 h WAN, auditoría externa, HSM físico,
  multi-máquina real, P2P cifrado) siguen pendientes.
