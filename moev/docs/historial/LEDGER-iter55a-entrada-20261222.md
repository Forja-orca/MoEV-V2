# LEDGER — iter-55a (2026-12-22): flecos, `moev-node`, `moev-agent`, `soak_cluster.py` y `N1–N4`

- **PR**: rama `iter-55a` → `main` (`enforce_admins: true`, **no mergear sin CI 5/5 + revisión**). Detalle en [`docs/AUDIT_ITER55A.md`](../AUDIT_ITER55A.md).
- **Cambios**:
  1. `ratelimit.rs`: `Retry-After` analítico en **aritmética racional exacta `u128`** (sin redondeo IEEE-754 ni `#[allow]`).
  2. `receipts.rs` + `routes.rs` + `lib.rs`: `log_capped` **fail-closed (`503`, P1)**, `hold_guard` movido dentro del cierre `spawn_blocking(settle)`, `GATEWAY_VERSION = "iter-55a-hardened"`.
  3. `auth.rs` + `config.rs`: `OsKeychainStore::digest_of` fail-closed en digesto corrupto / hex minúsculo; validación `models` y `backend_url`.
  4. `moev-node/src/main.rs`: `saldo` fail-closed (`RC=1` ante `.moevlog` corrupto, `RC=0` si no existe), saldo `i128` con signo, doc de `profile` reubicado.
  5. `moev-agent/src/{plan,lib,rules}.rs`: FSM por acción, backoff exponencial saturante (`30→60→120 s`), `register_accept`, `try_append` en `verify_repair`, filtro `is_finite()`.
  6. `scripts/join-rpc-worker.sh` (autodetect `python3`/`python` sin shim) y `scripts/soak_cluster.py` (`$env:MOEV_PROC_FILTER` + verificación real Ed25519).
  7. Docs `N1–N4`: [`docs/TRANSPARENCY.md`](../TRANSPARENCY.md), `SECURITY.md` (`iter-55a`), READMEs.
- **Evidencia**:
  - `evidence/iter55a-workspace-gates.log` (`CR=0`, `LEAKS=0`): `FMT=0`, `CLIPPY_RERUN=0`, `69` suites / `326` passed `ci-debug`, `45` suites / `267` passed `release`, `SALDO_CORRUPT_RC=1`, `PHYS=0`, `SIM=0`.
  - `evidence/iter55a-olmoe-soak-real.jsonl` (`SHA-256 d5dbefa6…2888`, pin #16 `pins/ITER55A_OLMOE_SOAK_ED25519_PROOF.sha256` cableado en `ci-raiz.yml`): `5/5` OK, `5/5` `sig_check_mode="ed25519"`, `CR=0`, `LEAKS=0`.
