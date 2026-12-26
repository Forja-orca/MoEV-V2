**English** · [Español](moev/README.es.md)

# MoEV — open distributed MoE inference with cryptographic verification

[![CI](https://github.com/Forja-orca/MoEV-V2/actions/workflows/ci-raiz.yml/badge.svg)](https://github.com/Forja-orca/MoEV-V2/actions/workflows/ci-raiz.yml)
![Rust pinned](https://img.shields.io/badge/rust-1.100.1-orange.svg)
![moev-core](https://img.shields.io/badge/moev--core-forbid(unsafe__code)-blue.svg)
![Status](https://img.shields.io/badge/status-iter--97-brightgreen.svg)
![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)

> **Canonical repository**: `Forja-orca/MoEV-V2` is the single active, public repository (legacy `Forja-orca/MoEV` is archived and read-only).

![MoEV — distributed MoE inference engine with cryptographic verification](moev/docs/moev-banner-latency.jpg)

> **An open gift for anyone who needs intelligence on the hardware they already have.**
> People everywhere deserve access to open, capable AI tools regardless of budget, geography, or access to a data center. MoEV is released under **Apache-2.0** with **no hidden commercial agenda, no token, and no paywall** — take it, audit it, run it on aging laptops, mini-PCs, spare desktops, SBCs, or home labs, and improve it freely in whatever way helps your life or community.

MoEV is an **11-crate Rust workspace** providing the **trust, consensus, transport, discovery, verification, credit, and gateway layer** in front of real inference engines (`llama.cpp` RPC / `llama-server` / `moev-ffi`, plus an exact Ring-Attention TCP prefill executor):

```text
OpenAI-compatible clients / moev-desktop (egui 0.38.1)
                         │
moev-gateway (iter-97 · Bearer auth · MOEVLOG2 Ed25519+RFC6962+.sl.hwm · DELA1 · COLW1 · configurable slash quorum)
  · Persistent RFC 6962-BLAKE3 transparency log (CTLF1/CTSH1 + external .hwm)
  · drand quicknet BLS12-381 live polling (opt-in, 60 s backoff, DRND1 kind=7)
  · POST /v1/cluster/receipt (ShardReceipt v1, non-zero Merkle, pinned keys, anti-replay) · /v1/audit/* · /v1/earnings/withdraw · /metrics
                         │
moev daemon (QUIC TLS 1.3 mTLS, Ed25519 X.509 v3, PeerTrust::Allowlist)
  · HotStuff-2 two-chain (moev-consensus) · DHT (PoW + ASN cap) · Relay E2E · Agent
                         │
TOPLOC TPLC1 (F_{2^31-1}) · ADR-023/024 resource-hour credit · fractal rotation (ADR-019)
                         │
real engines underneath: llama.cpp (FFI / GGML_RPC) · moev-prefill (chunk, adaptive b, placement, multicall, overlapped pipeline)
```

## Network latency is not a wall: it is amortized

Distributing a model across machines does not mean paying the network RTT on every token. MoEV combines three mechanisms formalized in [`moev/docs/MATH_ONPATH.md`](moev/docs/MATH_ONPATH.md):

```text
T_token = ((K − 1)·RTT + T_comp + T_proto) / b
```

1. **Prefill amortizes the RTT.** On a ~3B-active MoE, a 131k-token prompt plus 500 decoded tokens is ≈ 2·3·10⁹·131,072 ≈ **786 TFLOP** of prefill versus ≈ **3 TFLOP** of decode (**262×**, 99.6 % vs 0.4 %). Splitting into stateless chunks (32 × 4,096) pays the RTT once per chunk (32 × 10 ms ≈ 0.32 s, ~0.16 % of a ~196 s prefill at 4 TFLOP/s). `moev-prefill::multicall` is wired into the gateway (`iter-79`), and `moev-prefill::overlap` (`iter-94`, `MUT-L4`) overlaps compute of chunk `i + 1` with commit/transfer of chunk `i`.
2. **Adaptive speculative decode divides RTT by `b`.** `moev-prefill::adaptive` (`iter-81`, `MUT-L2`) estimates `α` online via dual EMA using the exact Leviathan expectation `E[b] = Σ αʲ` (not the naive `1 + k·α` upper bound).
3. **`K` is derived from memory and latency budgets.** Bounded below by VRAM capacity (`K ≥ ⌈W / (0.7·V_u)⌉`) and above by the latency budget so the committee stays short.

> **Design bounds vs empirical measurements.** Analytical numbers use `α = 0.7` (`S-6`). What is measured over physical hardware today is [`INFORME-B9.md`](moev/docs/INFORME-B9.md) (`b = 1`, `8.65–10.63 tok/s`, `K = 2`, `100BASE-TX`). Multi-host speculative decode and chunked prefill over QUIC TLS 1.3 still await multi-host hardware measurements.

## Open-license MoE model catalog (Apache-2.0)

Configured in [`moev/config/models.toml`](moev/config/models.toml) — details in [`moev/docs/OPEN_MOE_MODELS.md`](moev/docs/OPEN_MOE_MODELS.md):

| Gateway ID (alias) | Official repository | License | Total / Active | Verified GGUF size & status | Nodes (2 GB) | Nodes (8 GB) |
|---|---|---|---:|---|---:|---:|
| `olmoe-7b` (`tiny`) | `allenai/OLMoE-1B-7B-0924-Instruct` | Apache-2.0 | 7B / 1B | **4.21 GB** (`Q4_K_M`, SHA-256 `8c310f14…`) — **verified single-node, RPC 2w, Colab T4 & `iter-69-final` smoke** | 4 | 1 |
| `gpt-oss-20b` (`standard`) | `openai/gpt-oss-20b` | Apache-2.0 | 21B / 3.6B | **12.11 GB** (`MXFP4`, SHA-256 `65d06d31…`) — **verified single-node, Harmony filter & RPC 2w** | 12 | 3 |
| `qwen3-30b-a3b` (`standard`) | `Qwen/Qwen3-30B-A3B` | Apache-2.0 | 30.5B / 3.3B | **18.56 GB** (`Q4_K_M`, SHA-256 `0d003f66…`) — **verified single-node, ChatML & RPC 2w (`2×12 GB` or `3×8 GB`)** | 16 | 4 |
| `qwen3-235b-a22b` (`high`) | `Qwen/Qwen3-235B-A22B` | Apache-2.0 | 235B / 22B | ~80–130 GB (3–4 bit) — **not downloaded / not measured yet** | 96 | 24 |

Deterministic local smoke model (bit-for-bit `CPU↔CPU` committee via `moev-ffi`, not run in CI): `Qwen/Qwen2.5-0.5B-Instruct-GGUF` (`Q2_K`, 395.8 MiB, SHA-256 `9ee36184…`).

## Zero-friction quick start

> **New here or running on a modest laptop / old phone?** Start with the 5-step guide: **[QUICKSTART.md](QUICKSTART.md)** (`linux-x86_64`, `windows-x86_64`, `linux-aarch64` signed releases, Sigstore verification, `MOEVLOG2`, `COLW1`, and 24 h soak).

```bash
git clone https://github.com/Forja-orca/MoEV-V2.git
cd MoEV-V2/moev

# 1. Run the workspace tests and deterministic physics/adversarial models
cargo test --locked --workspace --profile ci-debug
python3 scripts/verify_physics.py
python3 scripts/calc_onpath.py
python3 scripts/simulate_rpc_network.py --assert-physics
python3 scripts/simulate_untrusted_world.py

# 2. Generate a zero-secret starter gateway.toml (API key lives only in OS keychain)
cargo run --locked -p moev-gateway -- --init --config gateway.toml

# 3. Plan a safe multi-machine llama.cpp RPC cluster (refuses public IPs by default)
python3 scripts/cluster_llama_rpc.py \
  --model qwen3-30b-a3b \
  --gguf /models/Qwen3-30B-A3B-Q4_K_M.gguf \
  --workers 192.168.1.50:50052,192.168.1.51:50052,192.168.1.52:50052
```

For the desktop app, `moev-desktop` (migrated to `eframe`/`egui 0.38.1` in `iter-69`) stores its configuration in the OS data directory and honors `MOEV_BACKEND_URL`. For the unified P2P daemon, use `moev daemon --config daemon.toml`.

## Where to go next

| If you want to… | Open |
| --- | --- |
| Build, configure, and run the 11 crates | [moev/README.md](moev/README.md) · [moev/README.es.md](moev/README.es.md) |
| Size a cluster for Apache-2.0 MoE models | [moev/docs/OPEN_MOE_MODELS.md](moev/docs/OPEN_MOE_MODELS.md) · [moev/docs/LAN_WAN_RPC_GUIDE.md](moev/docs/LAN_WAN_RPC_GUIDE.md) |
| Understand the math, physics & simulations | [moev/docs/MATH_ONPATH.md](moev/docs/MATH_ONPATH.md) · [moev/docs/SIMULATION_UNTRUSTED_WORLD.md](moev/docs/SIMULATION_UNTRUSTED_WORLD.md) · [moev/docs/RESEARCH_SYNTHESIS.md](moev/docs/RESEARCH_SYNTHESIS.md) |
| Read the architecture decisions (`ADR-021..042`) | [ADR-021](moev/docs/ADR-021-hotstuff2-two-chain.md) · [ADR-023](moev/docs/ADR-023-fair-cluster-economics.md) · [ADR-024](moev/docs/ADR-024-gpu-hardware-classes.md) · [ADR-026](moev/docs/ADR-026-voluntary-contribution-honest.md) · [ADR-037](moev/docs/ADR-037-delator-verificado-dela1.md) · [ADR-038](moev/docs/ADR-038-sessionlog-tamper-proof-moevlog2.md) · [ADR-039](moev/docs/ADR-039-reconciliacion-cols1-y-threat-model.md) · [ADR-040](moev/docs/ADR-040-retiro-colateral-colw1.md) · [ADR-041](moev/docs/ADR-041-hardening-colw1-y-quorum-slash.md) · [ADR-042](moev/docs/ADR-042-overlapped-prefill-pipeline.md) |
| Verify receipts & transparency proofs | [moev/docs/TRANSPARENCY.md](moev/docs/TRANSPARENCY.md) · [SECURITY.md](SECURITY.md) |
| Inspect physical 2-host LAN proof (`B-9`) | [moev/docs/INFORME-B9.md](moev/docs/INFORME-B9.md) |
| Trace every claim to a raw log & SHA-256 pin | [moev/LEDGER.md](moev/LEDGER.md) · [moev/evidence/](moev/evidence/) · [moev/pins/](moev/pins/) |
| Check project provenance & open risks | [PROVENANCIA.md](PROVENANCIA.md) · [moev/RIESGOS.md](moev/RIESGOS.md) |

## What is verified — and what is not (honesty rule)

*"Without confirming the reality of a fact, it is impossible to verify it."*

### Verified empirically in this repository (`moev/evidence/`, 23 SHA-256 pins in `moev/pins/`)

| Area | Empirical result | Primary evidence / PR |
| --- | --- | --- |
| **3 Apache-2.0 MoE models served end-to-end** | `olmoe-7b`, `gpt-oss-20b` (Harmony filter), and `qwen3-30b-a3b` (ChatML `enable_thinking=false`) served behind `moev-gateway` with Bearer auth, SSE `[DONE]`, exact real-token billing, and Ed25519 Merkle receipts (`loopback CPU`). | `iter44`, `iter45`, `iter50–51`, `iter54b` |
| **Multi-worker `GGML_RPC=ON` split** | Coordinator memory dropped **`10,120.7 → 318.1 MB` (−96.9%)** on `gpt-oss-20b` (`25/25` layers, `3.71 tok/s`) and **`13,969.0 → 271.4 MB` (−98.1%)** on `qwen3-30b-a3b` (`49/49` layers, `5.12 tok/s`, Windows MSVC `/STACK:16777216`), with `6/6` `CLCR1` zero-inflation settlements verified (`loopback TCP`). | [`ITER56_CLUSTER_EVIDENCE.md`](moev/docs/ITER56_CLUSTER_EVIDENCE.md) · `iter56d` |
| **Physical 2-host LAN (`B-9`)** | Windows 11 (`192.168.1.128`) ↔ Ubuntu 26.04 (`192.168.1.50`) over direct `100BASE-TX`: `94.23/94.51 Mbps` symmetric, TCP `moev-handoff` `86.61 ms`, LAN `moev-consensus` tests passing (`11/11`). | [`INFORME-B9.md`](moev/docs/INFORME-B9.md) |
| **Real GPU calibration (`Tesla T4`)** | `OLMoE-1B` on Colab Pro `T4`: `pp512 = 4,089.81 tok/s`, `tg128 = 196.87 tok/s` (`ADR-024`, `HardwareClass::GpuT4 = 8.0 RH/h`, `1:1` prefill/decode parity). **`CPU↔CUDA sm_75` matched `5/8` tokens** (`EXACT_RECEIPT=false`) → bit-for-bit committees strictly enforce hardware-class homogeneity (`LocalCommittee::for_class`). | [`ADR-024`](moev/docs/ADR-024-gpu-hardware-classes.md) · PR [#19](https://github.com/Forja-orca/MoEV-V2/pull/19)–[#23](https://github.com/Forja-orca/MoEV-V2/pull/23) |
| **Consensus & P2P daemon (`PR-J`)** | `HotStuff-2` two-chain default (`ADR-021`/`ADR-022`), `local_voted_height` (`v=0→v=1` fix), `sign_new_view()` (`2f+1` before view bump), `on_proposal_from_leader`, unified `moev daemon` over **QUIC TLS 1.3 mTLS** (pure-Rust Ed25519 X.509 v3 / PKCS#8, `PeerTrust::Allowlist`), signed DHT admission, replay-windowed E2E relay, and 4-node QUIC loopback E2E test. | PR [#29](https://github.com/Forja-orca/MoEV-V2/pull/29), PR [#33](https://github.com/Forja-orca/MoEV-V2/pull/33) (CI `51370971437` 6/6) |
| **View-bound consensus votes & honest contribution (`PR-P`/`iter-74`)** | `MOEV-VOTE-2` binds `view: u64` in `Vote`, `WireVote`, `vote_bytes` and `qc_digest` (`MOEV-QC-2`); `on_vote` rejects double-vote, view regression and equivocation while allowing the same block to be re-voted in a higher view after view-change (no liveness deadlock); `verify_qc` requires a homogeneous view. `ADR-026` retires the arbitrary «1 % rule» and keeps its real principles as **idle-by-default + opt-in 0..=100 % + CU on donated work + instant exit** (`ContributionPolicy`). All gateway smoke scripts now run with `volatile_keys = true` (`iter-75`), so they never write to the operator's keychain. | PR [#40](https://github.com/Forja-orca/MoEV-V2/pull/40) · [`ADR-026`](moev/docs/ADR-026-voluntary-contribution-honest.md) |
| **Dual roles: explicit auditor, `AUDC1` certificate & audit pay (`iter-76`)** | Same architecture, two roles: `NodeRole` (`inference | auditor | hybrid`) in `moev-gateway` (`role` TOML + `--role`; auditor rejects `backend_url`, returns `403 inference_disabled_for_role` and empty `/v1/models`, needs no GPU/weights/`moev-ffi`); `AuditCertificate` `AUDC1` (`kind = 8`, ≥ 2 distinct `Valid` auditors, strict Ed25519, persisted via `POST /v1/audit/certificate`); audit pay `AUDIT_REWARD_MILLE = 100` (10 % of audited CU per auditor) capped at the retained 3 % audit fee pool (`recompensa_auditoria_milli`). 14-domain simulation. | [`ADR-027`](moev/docs/ADR-027-dual-role-auditor-certificate-pay.md) · [`ROLES_DUAL.md`](moev/docs/ROLES_DUAL.md) |
| **Verifiable proofs, randomness & shards (`PR-K`)** | `TOPLOC TPLC1` Lagrange/Horner over Mersenne prime $p = 2^{31}-1$ (tested at `dim = 151,936`), `drand quicknet` BLS12-381 verifier (`drand-verify 0.6`, official Round 1 mainnet vector, `DRND1` `kind=7` hydration), `ShardReceiptV2` (`SHRD2` + explicit `AttestationMode`) in `moev-core` + `moev-rpc-shim` loopback sidecar, and `POST /v1/cluster/receipt` (V1 `ShardReceipt`, pinned keys, anti-replay). | PR [#35](https://github.com/Forja-orca/MoEV-V2/pull/35) (CI `51377457160` 6/6, Miri 0 UB) |
| **Persisted transparency (`R-28`) & releases** | Append-only `RFC-6962-BLAKE3` log persisted in `.moevlog` (`CTLF1` `kind=5`, `CTSH1` `kind=6`, `<log>.lock`) with external monotonic `<log>.hwm` anti-rollback check. Keyless **Sigstore OIDC** + SLSA provenance workflow in [`.github/workflows/release.yml`](.github/workflows/release.yml). | PR [#32](https://github.com/Forja-orca/MoEV-V2/pull/32) · pin #22 |
| **Desktop `egui 0.38.1`, `R-30` closed & `iter-72-final` live `drand` smoke** | `moev-desktop` migrated to `eframe`/`egui 0.38.1` (`glow` backend, `quick-xml 0.30.0` removed, relative `data_dir` paths resolved). `PR-M` closed `TOPLOC` truncation/stuffing P0s, `audit.rs` empty-allowlist fail-closed P0, `consensus` QC dedup/batch tolerance & `prefill` `NaN`/overflow bugs. `PR-N` closed daemon `f=1` view-change deadlock, UTF-8 hex panic DoS, `DaemonRelay` mTLS `peer_id` binding, strict X.509 v3 DER & QUIC caps. Real `OLMoE-1B` smoke (`iter-72-final`) verified **live `drand quicknet` mainnet round `35081333` (`drand-verified`)**, `beacon_scope=drand-verified`, `16.32 tok/s`, `.hwm` (`149 B`), and **offline restart hydration (`drand_relays=[]`)** preserving `tree_size=1`, `log_persisted=true`, and `drand-verified` round `35081333` (`sk-moev-` leaks `= 0`). | `iter69` (pin #22) · `iter72` (pin #23 `93920f03…`) |
| **6-job SHA-pinned CI & 14-domain models** | GitHub Actions (all actions SHA-pinned per OpenSSF Scorecard) runs `consensus-ci-debug`, `gates` (`moev-core --no-default-features`, fmt, strict pedantic+nursery clippy, `ci-debug`, release tests across **all 11/11 crates**, deterministic Python simulations incl. 14-domain `simulate_untrusted_world.py`, 23 SHA-256 pins), `linux-aarch64` (QEMU static-musl selftest, Q5 cross-arch match, `moev-core`/`moev-consensus` tests), `windows-msvc`, `miri` UB check, and `cargo-audit --deny unsound --deny yanked`. | [`.github/workflows/ci-raiz.yml`](.github/workflows/ci-raiz.yml) · [`SIMULATION_UNTRUSTED_WORLD.md`](moev/docs/SIMULATION_UNTRUSTED_WORLD.md) |
| **Tamper-proof ledger, slashing & withdrawals (`iter-85..94`)** | `MOEVLOG2` (`Ed25519` + incremental `RFC 6962-BLAKE3` Merkle + atomic `.sl.hwm` anti-rollback, `ADR-038`), `AUCH1` persisted challenges (`kind=15`), `DELA1` verified whistleblower with anti-front-running (`kind=16`, `Q4`), `COLS1` quorum slashing (`audit_slash_quorum` configurable `2..=64`, `MUT-E10`), `MUT-E8` on-read reconciliation under `collateral_write_lock`, and `COLW1` signed withdrawals (`kind=17`, `POST /v1/earnings/withdraw`, no future skew `E-94a`, cross-registry key consistency `E-94b`). | [`AUDIT_ITER92.md`](moev/docs/AUDIT_ITER92.md) · [`AUDIT_ITER93.md`](moev/docs/AUDIT_ITER93.md) · [`AUDIT_ITER94.md`](moev/docs/AUDIT_ITER94.md) · PR [#74](https://github.com/Forja-orca/MoEV-V2/pull/74)–[#78](https://github.com/Forja-orca/MoEV-V2/pull/78) |
| **Overlapped prefill & adaptive decode (`iter-79..94`)** | `moev-prefill::multicall` wired into gateway (`iter-79`), `PLAN1` placement (`iter-80`), `MUT-L2` Leviathan adaptive `b` (`iter-81`), and `MUT-L4` double-buffered overlapped chunk pipeline (`overlap.rs`, identical `RFC 6962` Merkle root vs sequential, `-24.5 %` modeled at `W=1`, `-22.1 %` at `W=4` for 131k/32 chunks). | [`ADR-042`](moev/docs/ADR-042-overlapped-prefill-pipeline.md) · [`sim_iter94_overlap_prefill.py`](moev/scripts/sim_iter94_overlap_prefill.py) |

### Not yet verified (explicitly open — honest boundaries)

- **Multi-host WAN (>2 physical machines)** and continuous **24-hour wall-clock soak** (`R-27`; only a real 60 s loopback soak ran in `iter-47`, `full_24h_completed = false`).
- **Live `GPU_T4↔GPU_T4` homogeneous committee run (`iter-58c`)** — test harness is ready (`MOEV_GPU_CHECK_MODE=t4-pair`), awaiting an approved GPU runtime run; `GpuL4` / `GpuA100` classes remain reserved and unmeasured.
- **Real hardware TEE attestation** (SEV-SNP / TDX / SGX / NVIDIA CC) — `PrivacyTier::TierA` always fails closed (`tee_attested: false`) until real hardware quotes are integrated.
- **External independent third-party security audit** and **physical HSM release signing** (GitHub Actions Sigstore OIDC keyless is configured; no third-party audit has been performed yet).
- **Upstream `curve25519-dalek` advisory (`R-29`, `RUSTSEC-2026-0620`)** — AVX-512 backend is **not compiled** in this workspace (`default-features = false`), tracked in `moev/.cargo/audit.toml` (review date `2027-03-12`).
- **Local ledger vs external settlement & single-TCB gateway**: `COLW1` records and conserves withdrawals in the gateway's local `MOEVLOG2` ledger (no external on-chain/bank settlement); `.sl.hwm` shares the `.moevlog` directory by default and the gateway is single-signer (`ADR-039`); key registries remain static in config.
- **`Qwen4-35B-A3B` part 2/2 (PLE table)** is not yet downloaded locally (`only 00001-of-00002` + `mmproj` present); real PLE-on-SSD calibration awaits that file.
- **Unmeasured / unlinked items**: persistent consensus state across restarts in `moev daemon`, wiring `ShardReceiptV2` (`SHRD2`) into `POST /v1/cluster/receipt` (endpoint currently accepts V1 `ShardReceipt`), `qwen3-235b-a22b` & `Qwen/Qwen4-35B-A3B`, `ConjFormer` (`arXiv:2606.16461`), distributed multi-host speculative decoding over QUIC, and wiring real GPU/GGUF kernels into `moev-prefill::executor` (`prima.cpp` C++ is not linked).

## Community & License

Take it, test it, break it gently, send a note, or adapt it for anyone you want to help. No strings attached.

[LICENSE](LICENSE) (Apache-2.0) · [CONTRIBUTING.md](CONTRIBUTING.md) · [SECURITY.md](SECURITY.md) · [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
