**English** · [Español](moev/README.es.md)

# MoEV — distributed MoE inference with cryptographic work verification

[![CI](https://github.com/Forja-orca/MoEV-V2/actions/workflows/ci-raiz.yml/badge.svg)](https://github.com/Forja-orca/MoEV-V2/actions/workflows/ci-raiz.yml)
![Rust pinned](https://img.shields.io/badge/rust-1.100.1-orange.svg)
![moev-core tests](https://img.shields.io/badge/moev--core-82%2F82-brightgreen.svg)
![moev-gateway tests](https://img.shields.io/badge/moev--gateway-24%2F24-brightgreen.svg)
![adversarial tests](https://img.shields.io/badge/adversarial-7%2F7-brightgreen.svg)
![unsafe](https://img.shields.io/badge/moev--core-forbid(unsafe_code)-blue.svg)
![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)

![MoEV — distributed MoE inference with cryptographic work verification](moev/docs/moev-hero.png)

MoEV is a Rust workspace for running Mixture-of-Experts inference across
machines that do not trust each other. Every stage of work emits an
Ed25519-signed, Merkle/BLAKE3-linked **receipt**; a local committee validates
receipts under **HotStuff BFT** before settling integer credit (CU); experts
are placed and moved by **fractal rotation** with make-before-break handoff;
nodes discover each other through a **DHT with PoW admission**; and an
**ESP32 relay** bridges constrained hardware into a session.

MoEV is **not** a GPU orchestrator like vLLM or DeepSpeed. It is the
trust–verification–settlement layer in front of whatever engine actually runs
the model (llama.cpp, vLLM, DeepSpeed…). It answers *what work was done, by
whom, and is it provable* — not *how the kernel is scheduled*.

```text
 receipts (Ed25519 + Merkle/BLAKE3)
        │
  committee ── HotStuff BFT ── credit ledger (CU, integers)
        │
  fractal rotation ── make-before-break handoff ── RS(20,12) erasure coding
        │
  DHT discovery (PoW admission) ── transport ── ESP32 relay
        │
  engine underneath: llama.cpp / vLLM / any
```

## Start here

| You want | Go to |
| --- | --- |
| build, run and test the code | [moev/README.md](moev/README.md) |
| design, contracts, math | [moev/docs/](moev/docs/) · [moev/DECISIONES.md](moev/DECISIONES.md) |
| evidence behind every claim | [moev/LEDGER.md](moev/LEDGER.md) + [moev/evidence/](moev/evidence/) |
| why this repo exists and what was repaired | [PROVENANCIA.md](PROVENANCIA.md) |
| report a vulnerability privately | [moev/SECURITY.md](moev/SECURITY.md) |

## Thirty-second tour

```bash
git clone https://github.com/Forja-orca/MoEV-V2.git
cd MoEV-V2/moev

bash bootstrap.sh --dry-run     # full install plan, downloads nothing
cargo test --locked -p moev-core                                   # 82 tests
cargo run --release --locked --bin moev -- selftest --data-dir /tmp/moev --k 4
```

`rust-toolchain.toml` pins **Rust 1.100.1**, so `rustup` picks the right
toolchain by itself. `bootstrap.sh` is idempotent and verifies every artifact
it pins (toolchain, cosign, llama.cpp commit, qemu-xtensa, GGUF model) by
sha256 against [moev/pins/](moev/pins/); if a pin does not match it fails
before downloading anything. `bash gates.sh` runs the project's ten gates into
a single log — no log, no claim.

## Repository layout

```text
moev/               the Rust workspace: 10 crates, ~41,000 lines (start here)
moev/crates/        moev-core, -consensus, -dht, -net, -node, -agent,
                    -prefill, -ffi, -relay, -gateway, -desktop
moev/pins/          pinned toolchain, cosign, llama.cpp, qemu, GGUF model
moev/LEDGER.md      iteration-by-iteration log; every claim cites a log
moev/evidence/      the logs that back those claims
iter35/             frozen delivery package for iter-35 (sealed by manifest)
iter33-entrega/     frozen delivery package for iter-33 (sealed by manifest)
review/v12/         integrity-pointer package for the v12 review round
evidence/           delivery-level evidence (T0–T3) and integrity pointers
PROVENANCIA.md      provenance of this repo + integrity repairs applied
NEXT_STEPS.md       roadmap of the next iteration
```

The `iter35/`, `iter33-entrega/` and `review/` trees are **frozen snapshots**
with sealed manifests and repo-root-relative paths; moving or renaming them
breaks the published verification contract (see [PROVENANCIA.md](PROVENANCIA.md)).

## What is verified, and what is not

This project states its evidence instead of implying it.

**Verified** — moev-core: 82/82 tests green in debug and release; moev-gateway:
24/24 tests green (F0+F1 with B8 session-log quota + B13 SSE streaming);
adversarial security tests: 7/7 green (P0-1..P0-5, P1-1..P1-3); receipt
canonicity between x86_64 and aarch64 (QEMU); strict lints (`clippy`
`pedantic` + `nursery`, `-D warnings`) and `cargo fmt --check` clean; full
workspace suite green (`cargo test --locked --workspace`, 225 tests, 0 failures).

**Not verified** — real multi-machine network behaviour, and 24 h continuous
operation. No number is claimed anywhere in this repository that does not
trace to a log in `moev/evidence/`.

**CI caveat** — the original repository ([Forja-orca/MoEV](https://github.com/Forja-orca/MoEV))
was created in Git's **SHA-256 object format**, which GitHub Actions cannot
check out ([actions/checkout#1843](https://github.com/actions/checkout/issues/1843)),
so no workflow ever ran there. This repo is SHA-1, so the root workflow
([.github/workflows/ci-raiz.yml](.github/workflows/ci-raiz.yml)) runs the gates
above. The 13-job cross-platform matrix in
[moev/.github/workflows/ci.yml](moev/.github/workflows/ci.yml) is still inert:
activating it means retargeting its artifact paths to the `moev/` prefix.
Badges in this file only render for a public repository.

## Integrity anchors

Historically this page opened with raw hashes. They are kept, demoted, and now
actually **check out**:

```bash
sha256sum -c iter35/iter35-paquete-MANIFEST-V2.sha256        # 10/10 OK, from repo root
(cd iter33-entrega && sha256sum -c MANIFEST.sha256)          #  7/7 OK
```

Canonical package anchors (the `.tar.gz` itself is a 25 MB deliverable kept out
of Git on purpose): tar v12
`2d7570216add593ed7d2c66c77c1f0665bee47ebfe97b888f1bc7aab400bc8e1` (25,143,904 B),
package `.md` `6ce432028f02ecb9bc4f822460a6b11aa4b110cff46934baf935abe8ad301549`
(8,007,971 B). Which lists are machine-checkable and which are declared
pointers is tabulated in [PROVENANCIA.md](PROVENANCIA.md).

## A note on the internal numbering

"ITERACIÓN 35", "paquete v12", "ISS-8b", "D1b", "μ_B ≥ λ" are the project's own
iteration and issue identifiers, not versions you can install. The current
state of that numbering is [moev/LEDGER.md](moev/LEDGER.md); the mathematics
behind the load-rotation bounds is
[moev/docs/ROTACION_FRACTAL.md](moev/docs/ROTACION_FRACTAL.md).

## Contributing

[CONTRIBUTING.md](moev/CONTRIBUTING.md) (project rules: no `unsafe` outside
`moev-ffi`, bit-for-bit determinism, every claim backed by an evidence log) ·
[SECURITY.md](moev/SECURITY.md) (private reporting via GitHub Advisories) ·
[CODE_OF_CONDUCT.md](moev/CODE_OF_CONDUCT.md).
## License

Apache License 2.0 — see [LICENSE](LICENSE).
