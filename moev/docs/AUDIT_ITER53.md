# Auditoría y hardening — iter-53 (2026-12-22): `TwoChain` por defecto (H-01) y matriz CI ampliada (H-02 / H-06)

Partiendo de `iter-52` (`296e6df`, RC firmado, repo público con controles activos y CI `51143716240` en verde), esta iteración ejecuta **`M53-01`**, **`M53-02`** y **`M53-04`** del plan de maduración `iter-52 → iter-53+`. **`M53-03` (`enforce_admins: true`)** se aplica por API únicamente **después** de confirmar en verde el run de GitHub Actions de este commit.

## 1. Mutaciones aplicadas en `iter-53`

| ID | Hallazgo | Archivos | Cambio | Base técnica |
| --- | --- | --- | --- | --- |
| **M53-01** | **H-01 (P0)** | `crates/moev-consensus/src/lib.rs`, `tests/{iter49_gc,iss5_block_sync,coordinator_role,hotstuff_ledger_red,hotstuff2_two_chain}.rs`, `docs/ADR-020-commit-rule.md`, `docs/ADR-021-hotstuff2-two-chain.md` | `CommitRule::TwoChain` pasa a ser **`#[default]`**, el default de **`HotStuffState::new(...)`** y de `new_hotstuff2(...)`. La regla histórica `CommitRule::OneChain` (`ADR-020`) queda solo como opt-in explícito vía **`HotStuffState::new_one_chain(...)`** con advertencia expresa de que **no es BFT completo bajo partición**. | Malkhi & Nayak (2023), *HotStuff-2: Optimal Two-Phase Responsive BFT*, IACR ePrint 2023/397 (`ADR-021`). |
| **M53-02** | **H-02 (P1)** | `.github/workflows/ci-raiz.yml` | El job `linux-aarch64` añade `cargo test --locked --release --target aarch64-unknown-linux-musl -p moev-core -p moev-consensus -- --test-threads=1` bajo `qemu-aarch64-static` (con `timeout 900`), además del `selftest` estático y la comparación `Q5_RECEIPT_FINAL` x86_64 == aarch64. | Verificación real de tests `core`+`consensus` en aarch64 (no solo canonicidad de receipt). |
| **M53-04** | **H-06 (P2)** | `.github/workflows/ci-raiz.yml` | Se añaden los jobs **`windows-msvc`** (`runs-on: windows-latest`, `cargo test --locked --workspace --profile ci-debug --no-fail-fast`) y **`miri`** (`nightly`, `cargo +nightly miri test --locked -p moev-core --lib`, `moev-ffi --lib`, `moev-consensus --lib`, alineado con `gates.sh` gate 5). **Sin `continue-on-error`**. | Cobertura multi-plataforma y UB real en CI raíz (`permissions: contents: read` conservado). |
| Doc hygiene | — | `SECURITY.md`, `moev/SECURITY.md` (stub), `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `README.md`, `moev/README.md`, `moev/README.es.md`, `moev/LEDGER.md` | `moev/SECURITY.md` convertido en stub de 4 líneas hacia `../SECURITY.md`; eliminados `moev/CONTRIBUTING.md` y `moev/CODE_OF_CONDUCT.md` (copias idénticas byte a byte); actualizados enlaces a `../`, añadida entrada completa `iter-53` en `moev/LEDGER.md` y reflejado `TwoChain` (`ADR-021`) como regla por defecto. | Disciplina epistémica y cero deuda duplicada. |

### Cambios de tests por transición `OneChain` → `TwoChain`

- `iter49_gc.rs`: el bucle extiende hasta `h=5` para que `QC(B4)+QC(B5)` comprometan `B3` (mismo `committed_height = 3`, misma poda de `B0`/`B1`).
- `coordinator_role.rs`: ancla `h=3` (reutilizando el payload KV ya verificado por las 4 réplicas) para que `QC(h2)+QC(h3)` comprometan `h=1`.
- `hotstuff_ledger_red.rs`: ancla `h=3` para comprometer `h=1`; tras matar al líder 0 y completar el view-change, el líder 1 propone `h=4` para comprometer `h=2`.
- `iss5_block_sync.rs`: verifica explícitamente la seguridad HotStuff-2 — como `h2` no tuvo QC propio, `QC(h3)` solo **no** compromete `h2` (`committed_height == 0`); recién al formar `QC(h4)` consecutivo se compromete `h2` (`committed_height == 2`).
- `hotstuff2_two_chain.rs`: nuevo test `default_commit_rule_es_two_chain_y_one_chain_es_opt_in`.
- `adversarial_negative.rs`: los **9/9** tests pasan (`commit_rule_one_chain_asunciones_documentadas` renombrado y reescrito a **`commit_rule_default_two_chain_documentada`**, más **`one_chain_sigue_siendo_opt_in_explicito`**, verificando `CommitRule::default() == TwoChain`, `HotStuffState::new(...).commit_rule == TwoChain`, `ADR-021` como default, `ADR-020` marcado superado con advertencia y sus 3 asunciones legacy, y aviso en `new_one_chain`).
- `properties.rs`: **`prop_safety_contiguous_commits`** (1000 casos con `n=7, f=2`) y el resto de propiedades pasan bajo `TwoChain`.

## 2. Verificación local ejecutada

Log completo en [`evidence/iter53-workspace-gates.log`](../evidence/iter53-workspace-gates.log) (`59.280 B`, LF, 0 CR, 0 fugas `sk-moev-`):

- `FMT_CHK=0` (`cargo +1.100.1 fmt --all --check`).
- `CLIPPY=0` (`--workspace --all-targets --locked -- -D warnings -W clippy::pedantic -W clippy::nursery`).
- `TEST_CIDEBUG=0`: **69 suites, 305 passed, 0 failed, 2 ignored** (+1 respecto a `iter-52`).
- `TEST_RELEASE_CORE=0`: **45 suites, 247 passed, 0 failed, 0 ignored** (+1 respecto a `iter-52`).
- `PHYS=0` (`VERIFY_PHYSICS_PASS`).
- `SIM=0` (`RPC_NET_SIM_ASSERT_PASS`).
- `PINS_OK=11/11`.

## 3. Pendiente de verificación remota inmediata y backlog

- **CI remoto GitHub Actions** (`consensus-ci-debug`, `gates`, `linux-aarch64` ampliado, `windows-msvc`, `miri`): se verifica inmediatamente tras hacer push a `main`.
- **`M53-03` (`enforce_admins: true`)**: se activa vía API tras confirmar el run de `iter-53` en verde.
- **No ejecutado localmente**: `miri` (no hay toolchain `nightly` en este host Windows; se verifica en el job `miri` de GitHub Actions).
- **Backlog `iter-54..58`**: tokenizer real, transparency log RFC 6962, spot-check verifier, multi-máquina físico LAN/WAN, soak 24 h de reloj de pared, TPM2/SEV/TDX hardware, `ADR-022` (voto por vista con QC/lock), migración de Dependabot PRs (`#1..#7`), descarga/medición de `qwen3-235b-a22b` y `Qwen/Qwen4-35B-A3B`, enlace C++ de `prima.cpp`, evaluación ML-DSA-65 (AFiR) y tag `v1.0.0`.
