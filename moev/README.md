**English** · [Español](README.es.md)

# MoEV — distributed MoE inference engine with cryptographic verification

![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg) ![Rust](https://img.shields.io/badge/rust-1.100.1-orange.svg) ![Tests](https://img.shields.io/badge/tests-225%2F225-brightgreen.svg) ![Status](https://img.shields.io/badge/status-iter--39-lightgrey.svg)

![MoEV — distributed MoE inference engine with cryptographic verification](docs/moev-hero.png)

MoEV is a distributed inference engine for Mixture-of-Experts (MoE) models
with cryptographic verification of work: every inference stage produces
Ed25519-signed receipts with Merkle/BLAKE3 links that a local committee
verifies before settling credit (CU, integer units). The core is portable
Rust with bit-for-bit determinism: `#![forbid(unsafe_code)]` in moev-core,
all `unsafe` confined to moev-ffi, declared-scale Int8 quantization, and
receipt canonicity verified between x86_64 and aarch64.

## What it is and what it is NOT

**It is**: an MoE inference engine where each node's work is verified with
signed receipts (Ed25519 + Merkle/BLAKE3), a local committee validates them
before settling integer credit (CU), coordination between nodes uses HotStuff
BFT consensus with checkpoints and view-change, load is distributed through
fractal rotation (ADR-019), and node discovery uses a DHT with admission.

**It is NOT**: a GPU orchestrator like DeepSpeed or vLLM. MoEV operates in
the trust, verification, and incentives layer; the real computation inside
each node can be llama.cpp, vLLM, DeepSpeed, or any other engine. MoEV
verifies what work was done and by whom, not how it is implemented
internally.

## Architecture: 10 crates

| Crate | Role |
| --- | --- |
| `moev-core` | Portable core: Merkle, Int8 receipts, committee, credit (CU), `.moevlog` ledger, make-before-break load rotation |
| `moev-prefill` | Prefill budget and measurement |
| `moev-ffi` | Pinned llama.cpp binding (feature `llama`; without it it compiles and degrades honestly) |
| `moev-node` | Executor node (`moev` binary with `selftest`) |
| `moev-net` | Transport and handoff between clusters (`moev-handoff`) |
| `moev-consensus` | HotStuff consensus with checkpoints and view-change |
| `moev-dht` | Discovery DHT with admission |
| `moev-agent` | Agent actions and receipt canonicity |
| `moev-relay` | Session relay |
| `moev-gateway` | OpenAI-compatible HTTP API on loopback (F0+F1: Bearer auth, rate limit, quota, audit, CORS closed) |
| `moev-desktop` | F2: egui desktop app with embedded gateway (Dashboard/Cuota/Conexiones/Seguridad) |

Fractal load rotation (ADR-019) lives in `crates/moev-core/src/rotation/`:
DRR fairness per contribution (bound `|S_i/w_i − S_j/w_j| ≤ 2q`, independent
of N), power-of-two-choices assignment (max load ∝ ln ln n / ln d + O(1)),
idempotent `(epoch, seq)` dedup for make-before-break handoff, and Cauchy
Reed–Solomon erasure coding over GF(2⁸) (RS(20,12) survives 8 losses). Since
iter-35 the D1b barrier applies: `MbbPlan::validate()` additionally requires
post-closure sustainment μ_B ≥ λ, with dedicated error
`MbbError::SostenimientoInsuficiente`.

## Gateway F0+F1 (iter-37 V2)

The `moev-gateway` crate provides an OpenAI-compatible HTTP API on `127.0.0.1:8787`:

- **Auth**: Bearer key generation, constant-time verification over SHA-256 digests, fail-closed key storage (digest-only, never raw key)
- **Rate limit**: Per-key fixed window (60 s), fail-closed at 4096 subjects
- **Quota**: Volatile or session-log persistent (`SessionLog` with CRC32, fail-closed on corruption)
- **Audit**: JSON line per request (method, path, status, dur_ms, key_id hash — never the raw key)
- **CORS**: Closed by design (no `Access-Control-Allow-Origin` header)
- **Endpoints**: `/health` (no auth), `/v1/models`, `/v1/chat/completions`, `/message`

Security fixes applied (iter-39, P0/P1):

| Fix | Description | Adversarial test |
|-----|-------------|------------------|
| P0-1 | `on_proposal` rejects forks at `high_qc` height | ✅ 7/7 green |
| P0-2 | One-chain documented (ADR-020) | ✅ |
| P0-3 | `ErasureCode::new` bounds `k ≤ 128`, `r ≤ k` | ✅ |
| P0-4 | `μ_B ≥ λ` sustainment barrier (iter-35) | ✅ |
| P0-5 | `debug_assert!` → `assert!` in release | ✅ |
| P1-1 | Sybil DHT tests with real `node_id` | ✅ |
| P1-3 | Persistent `voted` map in `on_vote` | ✅ |

## Quick start

```bash
# full plan without downloading anything (checks profile RAM/disk)
bash bootstrap.sh --dry-run

# pinned toolchain + model (tiny profile)
bash bootstrap.sh --model tiny

# node selftest
cargo run --release --locked --bin moev -- selftest --data-dir /tmp/moev --k 4

# gateway tests (24/24 tras B8+B13)
cargo test --locked -p moev-gateway

# full workspace (225 tests, 0 failures)
cargo test --locked --workspace --release
```

`bootstrap.sh` is idempotent and deterministic: it verifies every artifact
by sha256/commit against `pins/` (Rust 1.100.1, cosign 2.4.1, llama.cpp,
qemu-xtensa, GGUF model) and fails without downloading anything if a pin does
not match.

## Honest verification status

This project states explicitly what is verified and what is not.

**Verified (iter-39)**:

- moev-core: 82 tests green in both debug and release (verified locally this
  cycle).
- moev-gateway: 24/24 tests green (F0+F1 with B8 session-log quota + B13 SSE streaming).
- moev-consensus: adversarial tests 7/7 green; 5/5 "revert fix → test fails" demonstrated.
- Receipt canonicity between x86_64 and aarch64 (Q5), verified locally under
  QEMU — **not** by CI.
- Gates: `cargo fmt --all --check`, strict `clippy` (`pedantic` + `nursery`, `-D warnings`) on all targets,
  `cargo test --locked` and `cargo test --release --locked` for the whole
  workspace — all exit 0, 0 failures (67 suites, 225 tests).

**CI is defined but has never run.** `.github/workflows/ci.yml` here describes
jobs for x86_64, aarch64, Windows MSVC and MinGW, Android arm64/armv7, Miri,
fuzzing, 2 GB RSS, supply chain. GitHub Actions cannot check out the
SHA-256 object format repository (actions/checkout#1843). Treat those jobs as
a plan, not as evidence, until a run is public. `cargo audit` has not been
run either (the tool is not installed).

The full workspace suite and its details are documented in
[LEDGER.md](LEDGER.md) and [evidence/](evidence/): every claim traces to a
log with its real context (model, hardware, mock/real).

**NOT verified (stated explicitly)**:

- Real multi-machine network.
- 24 h continuous operation.
- Render of the 4 egui desktop screens (requires X11/Wayland display at runtime).
- B14 real receipts in `/message` (pospuesto a F3: requiere `LocalCommittee` con modelo real).
- SSE against real llama-server (verified against mock backend; E2E pending operator hardware).

The project is honest about what is not measured; no number is claimed that
does not trace to a log in `evidence/`.

**Without a real model**: moev-ffi compiles without linking llama.cpp and the
real-model tests are skipped with a clear message. Without a model NOTHING is
claimed.

## Repository layout

```text
crates/              the 10 crates (see table above)
pins/                pinned artifacts: Rust 1.100.1, cosign 2.4.1,
                     llama.cpp commit, qemu-xtensa, GGUF model
bootstrap.sh         deterministic reconstruction with pin verification
gates.sh             sandbox gates: build, test, clippy, fmt, miri, fuzz
LEDGER.md            per-iteration log with evidence in evidence/
evidence/            logs backing every claim (with context)
docs/                contracts and design: HANDOFF_CONTRACT,
                     HANDOFF_SECURITY, ROTACION_FRACTAL, ITER33_INFORME,
                     ADR-020, AUDIT_FIXES, DESKTOP_APP, API
.github/workflows/   CI (ci.yml)
review/              security diffs (iter39-safety-fixes.diff.gz.b64)
```

## Documentation

- [LEDGER.md](LEDGER.md) — per-iteration log; every claim with a real log and
  context in `evidence/`.
- [DECISIONES.md](DECISIONES.md) — ADRs (019: fractal rotation;
  016/017/018: roles, handoff, federation).
- [docs/ADR-020-commit-rule.md](docs/ADR-020-commit-rule.md) — one-chain commit rule, 3 assumptions.
- [docs/AUDIT_FIXES.md](docs/AUDIT_FIXES.md) — P0-1..P1-3 security fixes table with fix+test+evidence.
- [docs/ROTACION_FRACTAL.md](docs/ROTACION_FRACTAL.md) — mathematical
  derivations of the rotation loop, with an executable oracle
  (`scripts/rotation_model.py`).
- [docs/HANDOFF_CONTRACT.md](docs/HANDOFF_CONTRACT.md) and
  [docs/HANDOFF_SECURITY.md](docs/HANDOFF_SECURITY.md) — handoff contract and
  its security analysis.
- [docs/DESKTOP_APP.md](docs/DESKTOP_APP.md) — desktop app (F2) specification.
- [docs/ITER33_INFORME.md](docs/ITER33_INFORME.md) — iter-33 report (5 dolores, Regla del 1%).
- [docs/ITER35_INFORME.md](docs/ITER35_INFORME.md) — iter-35 report.
- [RIESGOS.md](RIESGOS.md), [SUPUESTOS.md](SUPUESTOS.md),
  [ISSUES.md](ISSUES.md),
  [BLOQUEOS_EXTERNOS.md](BLOQUEOS_EXTERNOS.md) — honest state of risks,
  assumptions, and external blockers.
- [RECOVERY.md](RECOVERY.md) — recovery from the canonical package.
  [PARALELISMO.md](PARALELISMO.md) — parallelism model.

## Contributing and security

- [CONTRIBUTING.md](CONTRIBUTING.md) — workflow, project rules (no `unsafe`
  outside moev-ffi, bit-for-bit determinism, honest ledger) and how to send a
  PR.
- [SECURITY.md](SECURITY.md) — private vulnerability reporting via GitHub
  Security Advisories.
- [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) — Contributor Covenant 2.1.

## License

Apache License 2.0 — see [LICENSE](LICENSE).