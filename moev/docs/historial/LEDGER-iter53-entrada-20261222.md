# LEDGER — iter-53 (2026-12-22): `CommitRule::TwoChain` por defecto (`ADR-021`, H-01) y matriz CI ampliada (`linux-aarch64` tests, `windows-msvc`, `miri`)

## Qué se ejecutó

1. **`M53-01` (H-01, P0)** — detalle en [`docs/AUDIT_ITER53.md`](../AUDIT_ITER53.md):
   - `CommitRule::TwoChain` (`ADR-021`, HotStuff-2) pasa a ser `#[default]`, el default de `HotStuffState::new(...)` y `new_hotstuff2(...)`.
   - `CommitRule::OneChain` (`ADR-020`) queda solo como opt-in explícito vía `HotStuffState::new_one_chain(...)` con advertencia expresa de que **no es BFT completo bajo partición**.
   - Actualizados `iter49_gc.rs`, `coordinator_role.rs`, `hotstuff_ledger_red.rs`, `iss5_block_sync.rs` (ahora verifica explícitamente que sin `QC(h2)` propio, `QC(h3)` solo no compromete `h2`), `hotstuff2_two_chain.rs` (+1 test del default/opt-in), `ADR-020-commit-rule.md` y `ADR-021-hotstuff2-two-chain.md`.
2. **`M53-02` (H-02, P1) y `M53-04` (H-06, P2)** en `.github/workflows/ci-raiz.yml`:
   - `linux-aarch64`: añade tests release de `moev-core` y `moev-consensus` bajo `qemu-aarch64-static` (`--test-threads=1`, `timeout 900`), conservando `selftest` y `Q5_RECEIPT_FINAL`.
   - Nuevos jobs `windows-msvc` (`windows-latest`, `ci-debug` workspace) y `miri` (`nightly`, `--lib` en `moev-core`, `moev-ffi`, `moev-consensus`). Sin `continue-on-error`.
   - `permissions: contents: read` y los 3 nombres exactos de checks requeridos por branch protection conservados.
3. **Higiene y consolidación documental**: `moev/SECURITY.md` convertido en stub de 4 líneas hacia `../SECURITY.md`; eliminados duplicados `moev/CONTRIBUTING.md` y `moev/CODE_OF_CONDUCT.md` (enlaces actualizados a `../`); entrada completa `iter-53` añadida en `moev/LEDGER.md`, y actualizados `SECURITY.md`, `README.md`, `moev/README.md` y `moev/README.es.md`.
4. **Verificación local en verde** (`evidence/iter53-workspace-gates.log`, `59.280 B`, LF, 0 CR, 0 fugas `sk-moev-`):
   - `FMT_CHK=0`, `CLIPPY=0` (`pedantic`+`nursery`), `TEST_CIDEBUG=0` (**69 suites, 305 passed, 0 failed, 2 ignored**), `TEST_RELEASE_CORE=0` (**45 suites, 247 passed, 0 failed, 0 ignored**), `PHYS=0` (`VERIFY_PHYSICS_PASS`), `SIM=0` (`RPC_NET_SIM_ASSERT_PASS`), `PINS_OK=11/11`.

## Pendiente / límites honestos

- Verificación del run remoto de GitHub Actions (`linux-aarch64` tests, `windows-msvc`, `miri`) tras el push a `main`.
- `M53-03` (`enforce_admins: true` en `main`) se aplica vía API únicamente después de confirmar ese run en verde.
- `android`, `fuzz`, multi-máquina físico LAN/WAN, soak 24 h, TPM2/SEV/TDX, `prima.cpp`, tokenizer real, transparency log RFC 6962, spot-check verifier, `ADR-022` y descarga de `qwen3-235b-a22b` / `Qwen/Qwen4-35B-A3B` siguen abiertos (`iter-54..58`).
