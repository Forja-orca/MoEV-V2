# LEDGER — iter-54b (2026-12-22): P1 moderados + P2 (`gateway`, `desktop`, `scripts`)

- **PR**: rama `iter-54b` → `main` (`enforce_admins: true` activo). Detalle completo en [`docs/AUDIT_ITER54B.md`](../AUDIT_ITER54B.md).
- **Cambios**:
  1. `routes.rs`, `error.rs`, `lib.rs`: `auth_mw` antes de `OpenAiJson`, `try_acquire_owned()` antes de `reserve()` (cierra fuga de *hold* en `503`), `HoldGuard` inmediato, `spawn_blocking` para `ureq`/cuota/ledger, `billed_stream_tokens` al desconectar, comentario `429` vs `402`, `GATEWAY_VERSION = "iter-54b-hardened"`.
  2. `harmony.rs`: frontera `at_boundary` contra `<|channel|>final` citado en `analysis` y `rfind("<|")` en `InFinal` contra `<|` anidados.
  3. `backend.rs`: errores JSON bajo HTTP `200`, `data:{...}` sin espacio y fallback `H-03` sobre `raw_text`/`raw_bytes`.
  4. `auth.rs`, `ratelimit.rs`: `mutate_lock` serializando `generate_and_store`/`rotate`; eliminación de rama muerta.
  5. `moev-desktop`: `KeyModal::empty_saved()` cuando ya hay key en keychain, `key_unica.clear()` en `marcar_guardada()`, backdrop bloquea clics detrás del modal.
  6. `scripts/cluster_llama_rpc.py`, `scripts/join-rpc-worker.sh`: allowlist explícita de IPs privadas/VPN/loopback (sin confiar en `ip.is_private`), `math.isfinite` en `--tensor-split`, `shlex.quote()`/`ps_quote()`, `--ssh-tunnel` reescribe Paso 2 a `127.0.0.1:15001,...` y corrige destino OpenSSH IPv6 sin corchetes, validación `[ $# -ge 2 ]` y `THREADS >= 1` en `.sh`.
- **Evidencia**:
  - `evidence/iter54b-workspace-gates.log` (`63480 B`, `CR=0`, `LEAKS=0`): `FMT=0`, `CLIPPY_RERUN=0`, `69` suites / `317` passed `ci-debug`, `45` suites / `259` passed `release`, `moev-desktop` `8/8`, `PHYS=0`, `SIM=0`.
  - `evidence/iter54b-olmoe-gateway-real.log` (`SHA-256 79d479d6…af86`, pin #13 `pins/ITER54B_OLMOE_GATEWAY_PROOF.sha256`): `version=iter-54b-hardened`, `SMOKE_OLMOE_GATEWAY_OK`, saldo exacto `999999973`, `0` CR, `0` fugas.
  - `evidence/iter54b-gptoss-harmony-real.log` (`SHA-256 4b38a6f3…b3e7`, pin #14 `pins/ITER54B_GPTOSS_HARMONY_PROOF.sha256`): `version=iter-54b-hardened`, `gguf_original_unchanged=1`, `sse_check_all=1`, saldo exacto `999999936`, `0` CR, `0` fugas.
