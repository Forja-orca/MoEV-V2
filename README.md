**English** · [Español](moev/README.es.md)

# MoEV — distributed MoE inference with cryptographic work verification

[![CI](https://github.com/Forja-orca/MoEV-V2/actions/workflows/ci-raiz.yml/badge.svg)](https://github.com/Forja-orca/MoEV-V2/actions/workflows/ci-raiz.yml)
![Rust pinned](https://img.shields.io/badge/rust-1.100.1-orange.svg)
![moev-core](https://img.shields.io/badge/moev--core-forbid(unsafe__code)-blue.svg)
![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)

![MoEV — turning discarded everyday computers into shared open AI intelligence](moev/docs/moev-hero.png)

> **No child should lack access to open AI intelligence simply because of where they were born.**
> MoEV pools aging, low-resource, or discarded computers (old laptops, mini-PCs, desktops, SBCs, and ESP32 relays) to run **open-license (Apache-2.0) Mixture-of-Experts models** with cryptographic work verification, fair credit accounting, and zero reliance on closed cloud providers.

MoEV is a **Rust workspace of 11 crates** that provides the **trust, consensus, routing, credit, and gateway layer** in front of real inference engines (`llama.cpp` RPC / `llama-server` / `prima.cpp`):

```text
OpenAI-compatible clients / moev-desktop (egui)
                 │
           moev-gateway (auth Bearer, SessionLog CRC32 quota, SSE)
                 │
   receipts (Ed25519 + Merkle/BLAKE3) ── HotStuff BFT (moev-consensus)
                 │
   fractal rotation (WDRR + 2-choices + MBB W=2s + RS Cauchy GF(2⁸))
                 │
   DHT discovery (PoW + ASN cap) ── TCP/protobuf ── ESP32 relay
                 │
   real engine underneath: llama.cpp (FFI / RPC) · prima.cpp PRP
```

## Open-license MoE model catalog (Apache-2.0)

Configured in [`moev/config/models.toml`](moev/config/models.toml) — details in [`moev/docs/OPEN_MOE_MODELS.md`](moev/docs/OPEN_MOE_MODELS.md):

| Gateway ID (alias) | Official repository | License | Total / Active | Approx. GGUF | Nodes (2 GB) | Nodes (8 GB) |
|---|---|---|---:|---:|---:|---:|
| `olmoe-7b` (`tiny`) | `allenai/OLMoE-1B-7B-0125-Instruct` | Apache-2.0 | 7B / 1B | ~4.5 GB (`Q4_K_M`) | 4 | 1 |
| `gpt-oss-20b` (`standard`) | `openai/gpt-oss-20b` | Apache-2.0 | 21B / 3.6B | ~12–14 GB (4-bit) / ~16 GB (MXFP4) | 12 | 3 |
| `qwen3-30b-a3b` (`standard`) | `Qwen/Qwen3-30B-A3B` | Apache-2.0 | 30.5B / 3.3B | ~18–20 GB (`Q4_K_M`) | 16 | 4 |
| `qwen3-235b-a22b` (`high`) | `Qwen/Qwen3-235B-A22B` | Apache-2.0 | 235B / 22B | ~80–130 GB (3–4 bit) | 96 | 24 |

Local CI smoke-test model (pinned and verified on real hardware): `Qwen/Qwen2.5-0.5B-Instruct-GGUF` (`Q2_K`, 395.8 MiB, SHA-256 `9ee36184e616dfc76df4f5dd66f908dbde6979524ae36e6cefb67f532f798cb8`).

First MoE verified end-to-end on local disk (2026-12-21): `olmoe-7b` `Q4_K_M` (`olmoe-1b-7b-0924-q4_k_m.gguf`, 4,213,511,776 B, SHA-256 `f3ae25f6c7e83efb0e3632ef068b321f4d4a644bcfb6c0e01dd8c00e94e53f14` → `moev/pins/OLMOE_MODEL_HASH.txt`), served by `llama-server` behind `moev-gateway` with Bearer auth, session-log quota and SSE streaming (`moev/evidence/iter43-olmoe-gateway-real.log`, proof hash in `moev/pins/OLMOE_GATEWAY_PROOF.sha256`). Single machine only, and the F1 gateway flattens prompts without a chat template, so output is raw completion, not tuned instruct chat.

Plan a safe multi-machine `llama.cpp` RPC cluster (refuses unauthenticated public IPs by default):

```bash
python moev/scripts/cluster_llama_rpc.py \
  --model qwen3-30b-a3b \
  --gguf /models/Qwen3-30B-A3B-Q4_K_M.gguf \
  --workers 192.168.1.50:50052,192.168.1.51:50052,192.168.1.52:50052
```

## Quick start

```bash
git clone https://github.com/Forja-orca/MoEV-V2.git
cd MoEV-V2/moev

cargo test --locked --workspace --release
python scripts/verify_physics.py
```

## Start here

| You want | Go to |
| --- | --- |
| Build, run and test the workspace | [moev/README.md](moev/README.md) |
| The 3+1 Apache-2.0 MoE models & cluster sizing | [moev/docs/OPEN_MOE_MODELS.md](moev/docs/OPEN_MOE_MODELS.md) |
| Frontier papers & research synthesis | [moev/docs/RESEARCH_SYNTHESIS.md](moev/docs/RESEARCH_SYNTHESIS.md) |
| Security audit fixes & adversarial CI tests | [moev/docs/AUDIT_FIXES.md](moev/docs/AUDIT_FIXES.md) · [moev/docs/ADR-020-commit-rule.md](moev/docs/ADR-020-commit-rule.md) |
| Contracts, math & physics | [moev/docs/HANDOFF_CONTRACT.md](moev/docs/HANDOFF_CONTRACT.md) · [moev/docs/ROTACION_FRACTAL.md](moev/docs/ROTACION_FRACTAL.md) · [moev/docs/PREFILL_LIMITS.md](moev/docs/PREFILL_LIMITS.md) |
| Evidence & iteration ledger | [moev/LEDGER.md](moev/LEDGER.md) · [moev/docs/historial/](moev/docs/historial/) · [moev/evidence/](moev/evidence/) |
| Repo provenance & integrity repairs | [PROVENANCIA.md](PROVENANCIA.md) |

## What is verified — and what is not (honesty rule)

*"Without confirming the reality of a fact, it is impossible to verify it."*

**Verified in this repository (logs in `moev/evidence/`):**
- Full 11-crate workspace: `moev-core`, `moev-consensus`, `moev-dht`, `moev-net`, `moev-node`, `moev-prefill`, `moev-agent`, `moev-relay`, `moev-ffi`, `moev-gateway` (B8 `SessionLogQuota` CRC32 + B13 SSE streaming), `moev-desktop` (F2 `egui` ViewModels + one-time key modal + volatile banner).
- Real LLM execution on real silicon (`llama.cpp` `7de1119fa` + `Qwen2.5-0.5B-Instruct Q2_K`, `threads=1`, greedy): bit-for-bit identical receipts (`moev/evidence/B1-modelo-real-comite.log`, `moev/evidence/real-win-s1-20261213.log`).
- **iter-43**: real `llama-server` serving `olmoe-7b` Q4_K_M behind `moev-gateway` on loopback (401 without key / 200 with key, real quota debit, SSE `[DONE]`, 24.6 tok/s CPU eval; `moev/evidence/iter43-olmoe-gateway-real.log`).
- Byzantine consensus fixes (iter-37 + **iter-42**): `pending` keyed by `(height, block)` (1 Byzantine fork vote cannot stall liveness) + full ancestry check above `high_qc.height`.
- Reed–Solomon Cauchy GF(2⁸) fix (**iter-42**): `y = r + j` makes `(x, y)` strictly disjoint for all `k + r ≤ 255`, unlocking `RS(30,10)` (`r > k`).
- Physics & math audit (**iter-42**): fixed the 8× MB/s-vs-Mbps error in `PREFILL_LIMITS.md §1`, reconciled `HANDOFF_CONTRACT.md §8.1`, aligned `ROTACION_FRACTAL.md` and `scaling_model.py`, verified by `python moev/scripts/verify_physics.py`.
- Restored canonical `review/v12/review-v12-MANIFEST.sha256` (56,975 B, 553 entries).
- Safe RPC cluster planner (`moev/scripts/cluster_llama_rpc.py`): fails closed on unauthenticated public IPs.

**Not yet verified (explicitly open):**
- Running `gpt-oss-20b` and `qwen3-30b-a3b` end-to-end (no GGUF downloaded/pinned on this host yet), and running `olmoe-7b` across **two or more physically separate machines** over LAN/WAN (so far only single-machine loopback).
- Chat-template-aware gateway prompts (F3): the F1 backend flattens messages, so OLMoE output is raw completion, not tuned instruct chat.
- Replacing the `moev-prefill` cost simulator with a real distributed Ring-Attention / `prima.cpp` PRP executor.
- Upgrading `moev-consensus` from documented one-chain (`ADR-020`) to two-chain **HotStuff-2** (Malkhi & Nayak, 2023).
- Hardware/ASN attestation against Sybil spoofing (ASNs are currently self-declared).
- 24-hour continuous multi-node soak testing and visual display review of `moev-desktop`.

## Community & License

[LICENSE](LICENSE) (Apache-2.0) · [CONTRIBUTING.md](CONTRIBUTING.md) · [SECURITY.md](SECURITY.md) · [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
