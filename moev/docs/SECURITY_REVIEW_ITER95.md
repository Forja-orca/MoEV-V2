# Revisión interna de seguridad pre-beta (`iter-95`)

- **Fecha:** 2026-12-25.
- **Base:** `main` en `43722fc` (tras `PR #74`–`#79`).
- **Alcance:** revisión interna de la capa de seguridad, integridad del ledger, economía de slashing/retiros y readiness de beta. **No sustituye una auditoría externa independiente de terceros.**

## 1. Superficie de seguridad verificada

| Capa | Mecanismo | Garantía / verificación |
| --- | --- | --- |
| Memoria y UB | `#![forbid(unsafe_code)]` en `moev-core`, `moev-prefill`, `moev-gateway`, etc.; `unsafe` confinado a `moev-ffi` | CI `Miri` 0 UB en `moev-core`, `moev-ffi`, `moev-consensus --lib` |
| Cadena de suministro | `Cargo.lock` pineado, `cargo audit --deny unsound --deny yanked`, actions SHA-pinned, Sigstore OIDC keyless + SLSA en `release.yml` | CI `cargo-audit` verde; excepción `RUSTSEC-2026-0620` (`R-29`, backend AVX-512 no compilado) con revisión `2027-03-12` |
| Integridad de ledger | `MOEVLOG2` (`ADR-038`): Ed25519 por frame + Merkle incremental `RFC 6962-BLAKE3` (`O(log n)`) + `<log>.sl.hwm` atómico anti-rollback/anti-downgrade | `100/100` ataques rechazados en `sim_iter92_tamper_proof.py` + E2E |
| Consenso | `HotStuff-2` two-chain (`ADR-021`/`ADR-022`/`ADR-031`), `MOEV-VOTE-2` ligado a vista | CI `moev-consensus` + propiedades `proptest` |
| Verificación de inferencia | `TOPLOC TPLC1` (`F_{2^31-1}`), `drand quicknet` BLS12-381 (`DRND1`), `ShardReceipt` pineado, anti-replay | CI + pins SHA-256 en `moev/pins/` |
| Slashing y retiros | `AUCH1` (`kind=15`), `DELA1` (`kind=16`, anti-front-running `Q4`), `COLS1` (`kind=14`, quórum configurable `audit_slash_quorum` `2..=64`), `MUT-E8` on-read + lock, `COLW1` (`kind=17`, no future skew `E-94a`, no conflicto cruzado `E-94b`) | `0/100` pagos indebidos en `sim_iter92_*`, `sim_iter93_*`, `sim_iter94_quorum_hardening.py` |

## 2. Cierre explícito de `Q1–Q6` (incluyendo `C1`, `C2`, `C3`)

| Punto | Estado | Evidencia exacta en código |
| --- | --- | --- |
| **Q1** (`node_pubkey` ↔ `node_id`) | **CERRADO bajo TCB** | `routes.rs:1484-1525` (`registered_withdrawal_vk`): registro cerrado pineado en `gateway.toml`, fail-closed (`400` si falta o no coincide, `Config` si hay conflicto cruzado). Deuda `self_certifying_node_ids` → `iter-96+`. |
| **Q2** (replay `withdrawal_id`) | **CERRADO** | `routes.rs:1593-1603`: `collateral_withdrawals: Mutex<HashSet<[u8; 32]>>` hidratado desde `COLW1`, bajo `collateral_write_lock` + persist-before-commit. |
| **Q3** (modelo de balance) | **CERRADO** | Agregado por nodo en dos pools separados (`withdrawable` tras `24 h`, `bounties`), event-sourced desde `CLCR1`+`COLS1`+`COLW1`; conservación `credit.rs:1703`. |
| **Q4** (`> balance`) | **CERRADO** | `credit.rs:1446-1474` (`quote_withdrawal`): chequeo independiente por pool → `InsufficientBond` → HTTP `400`. |
| **Q5** (combinado en mismo endpoint) | **CERRADO** | `POST /v1/earnings/withdraw` acepta solo earnings, solo bounty o ambos; freeze solo bloquea `earnings_milli > 0`. |
| **Q6-C1** (escaneo completo de `COLS1`) | **CERRADO** | `routes.rs:490-523`: `AuditReplayGuard::from_quota` ejecuta `quota.collateral_replay_records()` sobre **todo** el log en orden de append y llama `collateral.apply_recorded_slash(&rec)` para cada `COLS1` único (no solo `pending_slash_challenges`). |
| **Q6-C2** (test `COLS1` escrito sin `apply`) | **CERRADO (`iter-95`)** | `test_q6_c2_cols1_persistido_sin_apply_en_memoria_hidrata_al_reiniciar` en `gateway_tests.rs`: persiste `COLS1` directamente en `MOEVLOG2` sin tocar memoria, reinicia el gateway y verifica débito aplicado, bounties exactos, `conserves == true`, `collateral_slashes_persisted == 1`, `collateral_slashes_recovered == 0`. |
| **Q6-C3** (`apply_recorded_slash` fallible) | **CERRADO (documentado)** | `credit.rs:1632-1677`: **NO es infalible**, retorna `Result<CollateralSlash, AuditError>` (`rec.validate()` o `InsufficientBond`). Solo afecta si el registro está corrupto/incoherente o el pendiente cayó por debajo de `slashed_milli`. En el arranque (`routes.rs:505`), un `COLS1` inválido se ignora sin pánico; en vivo (`routes.rs:2288`), devuelve `GatewayError::Storage` manteniendo el bloqueo `pending_slash_challenges`. |

## 3. Modelo de amenaza explícito (`ADR-039`) y bloqueos pre-producción general

- **TCB actual:** gateway single-signer con registros estáticos de claves (`audit_auditor_pubkeys`, `audit_delator_pubkeys`, `cluster_worker_pubkeys`) y `.sl.hwm` en el mismo directorio que `.moevlog`. Un atacante con acceso total de escritura al filesystem y robo de la clave privada del gateway puede re-firmar y truncar ambos.
- **Pendientes antes de producción general (fuera de una beta cerrada):**
  1. Auditoría externa independiente de terceros.
  2. Host real para soak continuo de 24 h WAN (`scripts/soak_24h.sh` listo; GitHub Actions limita jobs a 6 h).
  3. Descarga y calibración real de `Qwen4-35B-A3B` parte 2/2 (tabla PLE).
  4. `self_certifying_node_ids` (`blake3(pubkey)[..8]`) para onboarding abierto por DHT (`iter-96+`).
  5. Atestación TEE real (`PrivacyTier::TierA` falla cerrado hoy) y HSM físico opcional.
  6. Liquidación externa (on-chain/bancaria) más allá del ledger local `COLW1`.
