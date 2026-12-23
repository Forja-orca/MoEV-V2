**English** · [Español](moev/README.es.md)

# MoEV — distributed MoE inference with cryptographic work verification

[![CI](https://github.com/Forja-orca/MoEV-V2/actions/workflows/ci-raiz.yml/badge.svg)](https://github.com/Forja-orca/MoEV-V2/actions/workflows/ci-raiz.yml)
![Rust pinned](https://img.shields.io/badge/rust-1.100.1-orange.svg)
![moev-core](https://img.shields.io/badge/moev--core-forbid(unsafe__code)-blue.svg)
![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)

> **Canonical repository**: `Forja-orca/MoEV-V2` is the single active, public repository (legacy `Forja-orca/MoEV` is archived and read-only).

![MoEV — turning discarded everyday computers into shared open AI intelligence](moev/docs/moev-hero.png)

> **No child should lack access to open AI intelligence simply because of where they were born.**
> MoEV pools aging, low-resource, or discarded computers (old laptops, mini-PCs, desktops, SBCs, and ESP32 relays) to run **open-license (Apache-2.0) Mixture-of-Experts models** with cryptographic work verification, fair credit accounting, and zero reliance on closed cloud providers.

MoEV is a **Rust workspace of 11 crates** that provides the **trust, consensus, routing, credit, and gateway layer** in front of real inference engines (`llama.cpp` RPC / `llama-server` / `prima.cpp`):

```text
OpenAI-compatible clients / moev-desktop (egui)
                 │
           moev-gateway (auth Bearer, SessionLog CRC32 quota, SSE + real usage)
                 │
   receipts (Ed25519 + Merkle/BLAKE3) ── HotStuff BFT (moev-consensus)
                 │
   fractal rotation (WDRR + 2-choices + MBB W=2s + RS Cauchy GF(2⁸))
                 │
   DHT discovery (PoW + ASN cap) ── TCP/protobuf ── ESP32 relay
                 │
   real engine underneath: llama.cpp (FFI / GGML_RPC) · prima.cpp PRP
```

## Open-license MoE model catalog (Apache-2.0)

Configured in [`moev/config/models.toml`](moev/config/models.toml) — details in [`moev/docs/OPEN_MOE_MODELS.md`](moev/docs/OPEN_MOE_MODELS.md):

| Gateway ID (alias) | Official repository | License | Total / Active | Verified GGUF size & status | Nodes (2 GB) | Nodes (8 GB) |
|---|---|---|---:|---|---:|---:|
| `olmoe-7b` (`tiny`) | `allenai/OLMoE-1B-7B-0924-Instruct` | Apache-2.0 | 7B / 1B | **4.21 GB** (`Q4_K_M`, SHA-256 `8c310f14…`) — **verified local + OLMo template + RPC split** | 4 | 1 |
| `gpt-oss-20b` (`standard`) | `openai/gpt-oss-20b` | Apache-2.0 | 21B / 3.6B | **12.11 GB** (`MXFP4`, SHA-256 `65d06d31…`) — **verified local + Harmony output filter** | 12 | 3 |
| `qwen3-30b-a3b` (`standard`) | `Qwen/Qwen3-30B-A3B` | Apache-2.0 | 30.5B / 3.3B | **18.56 GB** (`Q4_K_M`, SHA-256 `0d003f66…`) — **verified local + ChatML (`enable_thinking=false`)** | 16 | 4 |
| `qwen3-235b-a22b` (`high`) | `Qwen/Qwen3-235B-A22B` | Apache-2.0 | 235B / 22B | ~80–130 GB (3–4 bit) — **not downloaded / not measured yet** | 96 | 24 |

Local CI committee smoke-test model (pinned and verified bit-for-bit via `moev-ffi`): `Qwen/Qwen2.5-0.5B-Instruct-GGUF` (`Q2_K`, 395.8 MiB, SHA-256 `9ee36184e616dfc76df4f5dd66f908dbde6979524ae36e6cefb67f532f798cb8`).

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

cargo test --locked --workspace --profile ci-debug
python scripts/verify_physics.py
```

## Start here

| You want | Go to |
| --- | --- |
| Build, run and test the workspace | [moev/README.md](moev/README.md) |
| The 3+1 Apache-2.0 MoE models & cluster sizing | [moev/docs/OPEN_MOE_MODELS.md](moev/docs/OPEN_MOE_MODELS.md) |
| Frontier papers & research synthesis | [moev/docs/RESEARCH_SYNTHESIS.md](moev/docs/RESEARCH_SYNTHESIS.md) |
| Security audit fixes & adversarial CI tests | [moev/docs/AUDIT_FIXES.md](moev/docs/AUDIT_FIXES.md) · [moev/docs/ADR-021-hotstuff2-two-chain.md](moev/docs/ADR-021-hotstuff2-two-chain.md) · [moev/docs/ADR-020-commit-rule.md](moev/docs/ADR-020-commit-rule.md) |
| Contracts, math & physics | [moev/docs/HANDOFF_CONTRACT.md](moev/docs/HANDOFF_CONTRACT.md) · [moev/docs/ROTACION_FRACTAL.md](moev/docs/ROTACION_FRACTAL.md) · [moev/docs/PREFILL_LIMITS.md](moev/docs/PREFILL_LIMITS.md) |
| Evidence & iteration ledger | [moev/LEDGER.md](moev/LEDGER.md) · [moev/docs/historial/](moev/docs/historial/) · [moev/evidence/](moev/evidence/) |
| Repo provenance & integrity repairs | [PROVENANCIA.md](PROVENANCIA.md) |

## What is verified — and what is not (honesty rule)

*"Without confirming the reality of a fact, it is impossible to verify it."*

**Verified in this repository (logs in `moev/evidence/`, hashes in `moev/pins/`):**
- Full 11-crate workspace: `moev-core`, `moev-consensus`, `moev-dht`, `moev-net`, `moev-node`, `moev-prefill`, `moev-agent`, `moev-relay`, `moev-ffi`, `moev-gateway` (B8 `SessionLogQuota` CRC32, B13 SSE with real `Usage` reconciliation, F3/F3b chat templates + Harmony filter), `moev-desktop` (F2 `egui` ViewModels + one-time key modal + volatile banner).
- **All 3 primary Apache-2.0 MoE models served end-to-end on real silicon (loopback, CPU)** via `llama-server` (`7de1119fa`) behind `moev-gateway`:
  - `olmoe-7b` Instruct (`iter-44`): `moev/evidence/iter44-olmoe-instruct-chat-template-real.log`.
  - `gpt-oss-20b` MXFP4 with Harmony channel filter (`iter-45`): `moev/evidence/iter45-gptoss-20b-real.log`.
  - `qwen3-30b-a3b` Q4_K_M with ChatML + `chat_template_kwargs.enable_thinking=false` (`iter-45`): `moev/evidence/iter45-qwen3-30b-a3b-real.log`.
- **Real `llama.cpp` `GGML_RPC=ON` multi-worker split (`iter-46` & `iter-47`)**:
  - `olmoe-7b` Instruct (4.21 GB, `iter-46`): 2 `ggml-rpc-server` workers + `llama-server --rpc --split-mode layer`, **17/17 layers** offloaded (`moev/evidence/iter46-olmoe-rpc-distributed-real.log`).
  - `gpt-oss-20b` MXFP4 (**12.11 GB**, read-only, `iter-47`): 2 `ggml-rpc-server` workers + Harmony filter, **25/25 layers** offloaded (5,613.03 MiB + 5,336.32 MiB, eval 5.83–6.62 tok/s, `moev/evidence/iter47-gptoss-20b-rpc-distributed-real.log`).
- **Turnkey LAN/WAN RPC tooling & physics simulator (`iter-47`)**: `scripts/cluster_llama_rpc.py` (`lan`/`wireguard`/`tailscale`, MTU/BBR, `--kv-type`, `--cache-dir`, `--tensor-split`, `--ssh-tunnel`), `scripts/join-rpc-worker.{sh,ps1}` (fail-closed), `scripts/simulate_rpc_network.py`, and `docs/LAN_WAN_RPC_GUIDE.md`.
- **Signed per-token Merkle receipts (`iter-47`)**: `/v1/chat/completions`, final SSE event, and `/message` emit Ed25519-signed receipts over BLAKE3 Merkle roots (`moev_core::merkle::root_from_leaf_hashes`), exposed at `GET /v1/receipts/{id}` and persisted in `.moevlog` (`kind = 0`).
- **Real Ring-Attention TCP executor (`iter-47`)**: `moev-prefill::executor` runs exact online-softmax attention over loopback TCP rings (with optional `Int8` KV compression) + `PrimaSchedulePlan` PRP layer scheduler, verified against monolithic exact attention (`max_err < 1e-5` f32).
- **HotStuff BFT (`ADR-021` / `ADR-020`, `iter-47` → `iter-53`)**: **default since `iter-53` (H-01) is HotStuff-2 two-chain (`CommitRule::TwoChain`, `moev/docs/ADR-021-hotstuff2-two-chain.md`)** in `CommitRule::default()`, `HotStuffState::new`, and `HotStuffState::new_hotstuff2`; legacy `CommitRule::OneChain` (`ADR-020`) remains only as an explicit opt-in via `HotStuffState::new_one_chain` (warning: **not full BFT under partition**).
- **Hardware + BGP/ASN attestation (`iter-47`)**: `HardwareFingerprint`, `HardwareAttestation`, `HardwareQuoteVerifier`, `whois.cymru.com:43` lookup parser/client, and `RoutingTable::insert_attested` (PoW + S-57 dual ASN + challenge nonce).
- **Short real soak & desktop visual review (`iter-47`)**: `scripts/soak_cluster.py` ran a real 60 s loopback RPC + receipts soak (`15/15` OK, `15/15` receipts verified, flat RSS/PM, `moev-gateway` 4.2 MB PM — `moev/evidence/iter47-soak-short-real.jsonl`). `moev-desktop` was launched, screenshotted, and refined (centered modal with backdrop dimming, key card frame, wider sidebar, Grid spacing).
- **New candidate model research (`iter-47`)**: verified `Qwen/Qwen4-35B-A3B` (`apache-2.0`, 40 layers, GDN+QSA+PLE) vs non-Apache licenses (`Qwen/Qwen3.8-Flash-Next`, `NemoChonk-Nano/Flash`) in `moev/docs/OPEN_MOE_MODELS.md` (none downloaded).
- **Fresh-eyes audit & production hardening (`iter-48`, `moev/docs/AUDIT_ITER48.md`)**: fixed Harmony `is_stop` tail drain & FSM reset, atomic upsert-before-revoke key rotation, `Ewma::decaer(hl=0)` hang, `.moevlog` trailing truncation check + Sarwate (1988) CRC-32 table, Cloudflare Sliding Window Counter rate limiter (`Instant`), RFC 6479 `SlidingReplayWindow`, `ureq::Agent` keep-alive + `cache_prompt`/`stop`/`seed`/`tokens_evaluated`/`stream_options.include_usage`, receipt ID collision sequence, `moev bench` 1000× RTT unit bug, `moev-desktop` keychain namespace isolation, and CI caching/physics/pin gates (`67` suites, `278` passed, `0` failed, `PINS_OK=6/6` in `moev/evidence/iter48-workspace-gates.log`).
- **DHT/consensus/gateway hardening (`iter-49`, `6293c40`)**: `insert_attested` binds `node_id == blake3(vk)`, `closest_to` uses target XOR, two-sided attestation freshness (`MAX_CLOCK_SKEW_MS`), real `checkpoint_due` + `prune_committed`, foreign leader rejection, atomic quota `reserve`/`settle`/`release`, persistent `receipt_key_path` + ledger receipt lookup, 64-bit `KeyId`, `SessionLog::open_recover`, and isolated OLMoE-1B proof (`moev/pins/ITER49_OLMOE_GATEWAY_PROOF.sha256`).
- **Exact SSE billing & second hardening pass (`iter-50`, `moev/docs/AUDIT_ITER50.md`)**: fixed real-measured **+37.5% SSE overbilling** (`44` est vs `32` real OLMoE-1B tokens → `12 mCU`, verified in `moev/evidence/iter50-olmoe-gateway-real.log`, `moev/pins/ITER50_OLMOE_EXACT_BILLING_PROOF.sha256`), added RAII `HoldGuard` + unique SSE IDs, `ureq` `timeout_read` idle timeout on `stream()`, checked overflow & `try_accumulate` in `moev-prefill::executor`, 64 KiB WHOIS cap + `AsnLookupCache` + Kademlia LRS `insert_lru` replacement cache in `moev-dht`, single-pass typed `ParseFailKind` recovery in `moev-core::storage`, **8/8 pins** in `ci-raiz.yml` (`ubuntu-24.04`), and verbatim **Q1–Q6** review answers (`69` suites, `295` passed, `0` failed, `2` ignored in `moev/evidence/iter50-workspace-gates.log`; release core `41` suites, `229` passed, `0` failed).
- **CI aarch64 canonicality, relay test robustness & strict config (`iter-51`, `moev/docs/AUDIT_ITER51.md`)**: closed the Q2 CI gap — `linux-aarch64` (QEMU static-musl `moev` selftest + `Q5_RECEIPT_FINAL` x86_64 == aarch64 comparison; **note: does not run the full test suite on aarch64**) now runs from root `.github/workflows/ci-raiz.yml`; `pentest_relay` no longer exhausts Windows ephemeral ports (`accept_with_limit_idle` + passive client close; 4 back-to-back ci-debug/release runs with `conectadas=10000 fallos=0 aceptadas=64 rechazadas=9936`); `#[serde(deny_unknown_fields)]` config (flat `quota_initial_milli` / `moed` typo fail startup); global timeout restored in `complete()`; `max_tokens=0` and `/message` prompts > 1 MiB rejected; SSE receipt now logged by the smoke. Evidence: `moev/evidence/iter51-olmoe-gateway-real.log` (`moev/pins/ITER51_OLMOE_GATEWAY_PROOF.sha256`, `sse_receipt_token_count: 32`, `sse_receipt_cu_used_milli: 12`), `moev/evidence/iter51-gateway-hardening-real.log`, `moev/evidence/iter51-pentest-relay-timewait.log`, `moev/evidence/iter51-workspace-gates.log` (`69` suites / `300` passed ci-debug, `45` suites / `242` passed release core, `10/10` pins) and `moev/evidence/iter51-ci-aarch64-run.log` (`moev/pins/ITER51_CI_AARCH64_PROOF.sha256`: real GitHub CI run `51129064331` green — `gates` 114 suites / 542 passed / 0 failed, `linux-aarch64` `SELFTEST OK` and `Q5_RECEIPT_FINAL=e0c7131d…0c86` identical x86_64 vs aarch64).
- **F-51-07 closure, P1–P4 answers & scientific cover (`iter-52`, `moev/docs/AUDIT_ITER52.md`)**: archived and removed duplicate `moev/.github/workflows/ci.yml` (`moev/docs/historial/ci-legacy-moev-subdir.yml.txt`); clarified `linux-aarch64` scope (selftest + Q5 only, not full suite); implemented `OpenAiJson<T>` (OpenAI-formatted JSON errors on `400`/`413`/`415`/`422`) + explicit `DefaultBodyLimit::max(2 MiB)` (RFC 9110 `413` / OWASP API4:2023) in `moev-gateway`; added `RoutingTable::evict_and_promote` + `insert_admitted_lru` in `moev-dht` (Kademlia §2.2 replacement-cache promotion); replaced `moev/docs/moev-hero.png` with a photorealistic scientific/optical cover (`1344×756`, zero text). Evidence: `moev/evidence/iter52-workspace-gates.log` (`69` suites / `304` passed ci-debug, `45` suites / `246` passed release core, **11/11 pins** wired in `ci-raiz.yml`), `moev/evidence/iter52-gateway-hardening-real.log` (`moev/pins/ITER52_GATEWAY_HARDENING_PROOF.sha256`), and green GitHub CI run [`51137882164`](https://github.com/Forja-orca/MoEV-V2/actions/runs/51137882164) (all 3 jobs `success`).
- **TwoChain default & expanded CI matrix (`iter-53`, `moev/docs/AUDIT_ITER53.md`)**: promoted **`CommitRule::TwoChain` (`ADR-021`, HotStuff-2)** to `CommitRule::default()` and `HotStuffState::new` (keeping `OneChain` `ADR-020` only as explicit opt-in via `HotStuffState::new_one_chain`, warned as **not full BFT under partition**); updated `iter49_gc`, `coordinator_role`, `hotstuff_ledger_red`, and `iss5_block_sync` (now explicitly asserts `QC(h3)` without `QC(h2)` does not commit `h2`), consolidated duplicate `moev/{SECURITY,CONTRIBUTING,CODE_OF_CONDUCT}.md` into the repo root (`moev/SECURITY.md` kept as a 4-line pointer stub), enabled `enforce_admins: true`, and wired `moev-core`/`moev-consensus` aarch64 QEMU tests, `windows-msvc`, and `miri` jobs into `.github/workflows/ci-raiz.yml` (CI run [`51158844841`](https://github.com/Forja-orca/MoEV-V2/actions/runs/51158844841): **5/5 `success`**). Local gates: `moev/evidence/iter53-workspace-gates.log` (`69` suites / `305` passed / `0` failed / `2` ignored ci-debug, `45` suites / `247` passed / `0` failed release core, physics, RPC sim, **11/11 pins**).
- **Critical P1 security fixes (`iter-54a`, PR [#8](https://github.com/Forja-orca/MoEV-V2/pull/8) `830ec6c`, `moev/docs/AUDIT_ITER54A.md`)**: fail-closed `getrandom`, length-prefixed `canonical_bytes`, `verify_strict`, strict lowercase hex, and `rcpt-<hex>` + ledger re-verification in `receipts.rs`; RFC 6962 §2.1 `0x00`/`0x01` domain separation and `n_leaves` validation in `merkle.rs`; `FUTURE_VIEW_WINDOW = 50` and committed-height `on_vote` rejection in `moev-consensus`; `billable_milli` `1 mCU` floor and `429 insufficient_quota` on zero balance; atomic single-buffer `[len][crc][kind][payload]` append with rollback in `storage.rs`. CI run [`51166302276`](https://github.com/Forja-orca/MoEV-V2/actions/runs/51166302276): **5/5 `success`**, **12/12 pins** (`moev/pins/ITER54A_OLMOE_GATEWAY_PROOF.sha256`).
- **Gateway/desktop/script hardening (`iter-54b`, PR [#9](https://github.com/Forja-orca/MoEV-V2/pull/9) `e8fb836`, `moev/docs/AUDIT_ITER54B.md`)**: `GATEWAY_VERSION = "iter-54b-hardened"`, `auth_mw` before `OpenAiJson` (`401` before `2 MiB` buffering), stream semaphore acquired before `reserve()` (closes `503` hold leak), immediate `HoldGuard`, `spawn_blocking` for `ureq`/quota/ledger, explicit `429` vs `402` comment, Harmony FSM `at_boundary` + nested `<|` `rfind` fixes, HTTP `200` JSON `"error"` surfacing + `data:` without space + `H-03` raw fallback billing, `AuthService::mutate_lock`, `moev-desktop` single-time keygen + heap clear + blocking modal backdrop, explicit private-IP allowlist + `shlex.quote`/`ps_quote` + `--ssh-tunnel` rewrite (bracket-free IPv6 OpenSSH destination) in `cluster_llama_rpc.py`/`join-rpc-worker.sh`. CI run [`51173631495`](https://github.com/Forja-orca/MoEV-V2/actions/runs/51173631495): **5/5 `success`**, **14/14 pins**; live smokes `moev/evidence/iter54b-olmoe-gateway-real.log` (`999999973`) and `moev/evidence/iter54b-gptoss-harmony-real.log` (`999999936`, `gguf_original_unchanged=1`).
- **RFC 6962 transparency log (`iter-55b`, PR [#10](https://github.com/Forja-orca/MoEV-V2/pull/10) `7cfe2f2`, `H-04`, `moev/docs/AUDIT_ITER55B.md`, guide [`moev/docs/TRANSPARENCY.md`](moev/docs/TRANSPARENCY.md))**: added `#![forbid(unsafe_code)]` `moev-core::transparency` (`MTH` with `k < n - k`, `O(log n)` binary peaks frontier, `InclusionProof`, `ConsistencyProof`, Ed25519 `SignedTreeHead`) and wired `GET /v1/receipts/{id}/proof` (accepts historical `?tree_size=N`), `GET /v1/transparency/checkpoint`, and `GET /v1/transparency/consistency` (behind `auth_mw`, `spawn_blocking`, `OpenAiQuery<T>`, `MAX_TRANSPARENCY_LEAVES = 65_536`). **Note (`N1–N3`)**: the log is currently volatile in memory (`log_persisted = false`, persistence + monotonic STH high-water mark planned for `iter-56`); verifiers must pin `pubkey_hex` outside the JSON and verify receipt Ed25519 signature, inclusion proof, and STH separately. CI run [`51180862836`](https://github.com/Forja-orca/MoEV-V2/actions/runs/51180862836): **5/5 `success`**, **15/15 pins**.
- **Follow-up hardening (`iter-55a`, PR [#11](https://github.com/Forja-orca/MoEV-V2/pull/11) `295182b`, `moev/docs/AUDIT_ITER55A.md`)**: exact `u128` rational `Retry-After` in `ratelimit.rs`, fail-closed `log_capped` (`503` via `try_issue()`), `hold_guard` moved inside `spawn_blocking(settle)`, fail-closed keychain digest & config URL/model validation, fail-closed `moev saldo` (`RC=1` on corrupt `.moevlog`, signed `i128` deficit), per-action FSM + exponential backoff (`30→60→120 s`) + `try_append` + `is_finite()` in `moev-agent`, `python3`/`python` autodetect in `join-rpc-worker.sh`, and PowerShell env-var quoting + real Ed25519 verification in `soak_cluster.py`. CI run [`51190085816`](https://github.com/Forja-orca/MoEV-V2/actions/runs/51190085816): **5/5 `success`**, **16/16 pins**.
- **Cluster economics, audit hardening & 2-worker RPC proof (`iter-56`, `moev/docs/AUDIT_ITER56.md`, [`moev/docs/ITER56_CLUSTER_EVIDENCE.md`](moev/docs/ITER56_CLUSTER_EVIDENCE.md))**: unified the distributed engine with `ADR-023` fair `resource-hour` economics (`Prefill = Decode = 1.0`, `BASE_MCU_PER_RH = 14_400`, `τ_total = 5%`, zero inflation, Option A integer `scaled_coord_bonus_mille(N)`, `SessionLog kind = 3` `CLCR1`, `ClusterReceipt` Merkle RFC 6962, `X-Cluster-Id` header) across PR [#12](https://github.com/Forja-orca/MoEV-V2/pull/12) (`8a0bb95`), PR [#13](https://github.com/Forja-orca/MoEV-V2/pull/13) (`0ac7454`), and PR [#14](https://github.com/Forja-orca/MoEV-V2/pull/14) (`100397f`, CI [`51209155472`](https://github.com/Forja-orca/MoEV-V2/actions/runs/51209155472) 5/5 `success`, Miri `13m40s` 0 UB). Post-audit hardening `iter-56e` (`GATEWAY_VERSION = "iter-56e-hardened"`, PR [#15](https://github.com/Forja-orca/MoEV-V2/pull/15) `6487036`, CI [`51212643046`](https://github.com/Forja-orca/MoEV-V2/actions/runs/51212643046) 5/5 `success`, Miri `12m26s` 0 UB) closed `FC-06..21` and `FE-03..27` (`verify_strict`, positional `MerkleProof`, 16 MiB canonical LEB128 `frame.rs`, `cabi.rs` `unsafe` + `ptr::copy`, DHT `bucket_of`/ASN cap, `moev-agent` `deny_unknown_fields`, gateway JSON audit / `index_by_id` / `.redirects(0)` / SSE 1 MiB / `backend_url`, `nftables-moev.sh`, `scripts/moev`, `cluster_llama_rpc.py`, `soak_cluster.py`, CI & Dependabot). Real single-node vs **2-worker loopback TCP RPC** measurement (`-t 16`, `moev/evidence/iter56d-rpc-cluster-real.log`, **17/17 pins**, `moev/pins/ITER56_CLUSTER_PROOF.sha256`):
  - `gpt-oss-20b` (12.11 GB, read-only): coordinator `PM_MB` **`10,120.7 → 318.1 MB` (−96.9%)**, `25/25` offloaded (`5,613.03 + 5,336.32 MiB`), `eval_avg` `7.21 → 3.71 tok/s`, `3/3` `CLCR1` verified.
  - `qwen3-30b-a3b` (18.56 GB, **first real 2-worker RPC log**): coordinator `PM_MB` **`13,969.0 → 271.4 MB` (−98.1%)**, `49/49` offloaded (`8,975.63 + 8,548.79 MiB`), `eval_avg` `9.32 → 5.12 tok/s`, `3/3` `CLCR1` verified (resolved Windows MSVC default `1 MiB` stack overflow `0xC00000FD` via `16 MiB` stack reserve `/STACK:16777216`).
- **GPU calibration (`Tesla T4`) & `moev-ffi -ngl` (`iter-57`, PR [#19](https://github.com/Forja-orca/MoEV-V2/pull/19) `53daa67`, PR [#20](https://github.com/Forja-orca/MoEV-V2/pull/20) `575435a`, [`moev/docs/ADR-024-gpu-hardware-classes.md`](moev/docs/ADR-024-gpu-hardware-classes.md))**: measured `OLMoE-1B-7B-0924-Instruct-Q4_K_M` on real Google Colab Pro `NVIDIA Tesla T4` (`15,360 MiB`, `sm_75`, `7de1119fa`): **`pp512 = 4,089.81 tok/s`**, **`tg128 = 196.87 tok/s`** (`VRAM = 4,421 MiB`; `7.17×` prefill / `19.77×` decode vs 2-vCPU Xeon; `7.993×` decode vs local 16T Xeon `24.63 tok/s`). Added **`HardwareClass::GpuT4` (`8.0 RH/h` → `115.20 CU/h` gross / `109.44` net, `1:1` parity)** (`gpu-l4`/`gpu-a100` reserved unmeasured), `QwenModel::load_with_gpu_layers`, NCCL auto-detect in `build.rs`, and **19/19 pins** (`ITER57B_COLAB_T4_PROOF.sha256`, `ITER57E_COLAB_T4_FFI_PROOF.sha256`). **Critical empirical finding (`iter-57e`)**: `moev-ffi -ngl 99` offloaded `17/17` layers (`3,961.35 MiB`, `5.54 s`), but `CPU` vs `CUDA sm_75` matched `5/8` tokens (**`EXACT_TOKENS=false`, `EXACT_STATE_ROOT=false`, `EXACT_RECEIPT=false`**) due to FP16/MMQ reduction order. Bit-for-bit model receipt verification applies **only within homogeneous hardware/backend classes** (`CPU↔CPU` or `GPU_T4↔GPU_T4`; `ADR-014` amended).
- **Homogeneous committees & GPU chain (`iter-58a/58d/58b`, PRs [#22](https://github.com/Forja-orca/MoEV-V2/pull/22), [#23](https://github.com/Forja-orca/MoEV-V2/pull/23))**: `LocalCommittee::for_class` / `new_for_class` enforce `HardwareClass` homogeneity (`HeterogeneousCommittee`), and `gpu_en_comite.rs` verifies a full 8-receipt chain with `verify_chain_with_keys`.
- **Spec v1.0 recovery & hardening (`iter-59a`–`iter-62`, PRs [#24](https://github.com/Forja-orca/MoEV-V2/pull/24)–[#27](https://github.com/Forja-orca/MoEV-V2/pull/27))**:
  - `ADR-022` HotStuff-2 `SafeNode` + `2f+1` TC quorum + `high_qc` binding + `chaos_30pct_byzantine` (`n=13, f=4`), `cluster.rs` `checked_add` + pinned keys, `moev-handoff` `verify_strict`, `moev-node` `KIND_*` + `for_class`.
  - Gateway `FE-01`/`FE-02`/`FE-15`/`FE-25`, IMDS `169.254.0.0/16` blocking in `config.rs` & `join-rpc-worker.{sh,ps1}`, zero-dep OpenMetrics `0.0.4` `/metrics`, `moev-core`/`moev-prefill`/`moev-ffi`/`moev-agent`/`moev-desktop` (`zeroize`, graceful `oneshot` shutdown).
  - Adaptive audit `moev-core::audit` (`S-15/18/28/29/31`), `SessionLog kind = 4` (`AUDV1`), `/v1/audit/{status,challenge,verdict}`.
  - Honest privacy tiers [`ADR-025`](moev/docs/ADR-025-privacy-tiers-honest-threat-model.md) (`TierA` fail-closed without real TEE quote; `TierB` default with `S-26` 50-round rotation and `arXiv:2507.16372`/`2606.16461` disclosure), on-path planner + `RD4` (`moev-core::planner`, [`MATH_ONPATH.md`](moev/docs/MATH_ONPATH.md), `scripts/calc_onpath.py`), and corrected multi-call prefill beta ([`MULTI_CALL_PREFILL.md`](moev/docs/MULTI_CALL_PREFILL.md)).
  - Physical 2-host LAN proof **`B-9`** (`192.168.1.128` Windows 11 ↔ `192.168.1.50` Ubuntu 26.04, `100BASE-TX` `94.23/94.51 Mbps`, TCP `moev-handoff` `86.61 ms`, LAN consensus & RPC `2w`): [`moev/docs/INFORME-B9.md`](moev/docs/INFORME-B9.md).
  - Real `iter-62` full `OLMoE-1B` smoke (`iter-61-privacy-planner`, `/health`, `401`, `tier-a` `400`, `tier-b` `200`, `30.23 tok/s`, `/proof`, `/checkpoint`, `/v1/audit/status`, `/metrics`, `sk-moev-` leaks = `0`): `moev/evidence/iter62-olmoe-full-smoke-real.log`, **20/20 pins** (`ITER62_OLMOE_FULL_SMOKE_PROOF.sha256`).
- Bit-for-bit committee receipts via `moev-ffi` + `Qwen2.5-0.5B-Instruct Q2_K` (`threads=1`, greedy, **same hardware/backend class** `CPU↔CPU`; note `CPU↔CUDA sm_75` diverges per `iter-57e` / `ADR-024 §5`): `moev/evidence/B1-modelo-real-comite.log`, `moev/evidence/real-win-s1-20261213.log`.
- Byzantine consensus hardening (`iter-37`, `iter-42`, **`iter-46`**): `pending` keyed by `(height, block)`, ancestry walk above `high_qc.height`, and cryptographic `verify_qc` enforced on `on_qc`, `insert_block_from_peer`, **and** `apply_view_change`.
- Reed–Solomon Cauchy GF(2⁸) fix (`iter-42`): `y = r + j` makes `(x, y)` strictly disjoint for all `k + r ≤ 255`, unlocking `RS(30,10)`.
- Streaming quota & Harmony hardening (**`iter-46`**): cumulative-byte eager charge + exact `tokens_predicted` reconciliation closes Harmony hidden-reasoning under-billing; bounded header length & literal `<|` handling in `harmony.rs`.
- Physics & math audit (`iter-42`): fixed 8× MB/s-vs-Mbps error in `PREFILL_LIMITS.md §1`, reconciled `HANDOFF_CONTRACT.md §8.1`, verified by `python moev/scripts/verify_physics.py`.

**Not yet verified (explicitly open):**
- Multi-machine execution across **WAN / >2 physical hosts** (2-host direct `100BASE-TX` LAN verified in [`moev/docs/INFORME-B9.md`](moev/docs/INFORME-B9.md)).
- Live `GPU_T4↔GPU_T4` homogeneous committee proof (`iter-58c`), `GpuL4` / `GpuA100` hardware calibration, and federated tier `qwen3-235b-a22b` / `Qwen/Qwen4-35B-A3B`.
- Full **24-hour wall-clock** continuous multi-node soak (only a real 60 s loopback soak ran in `iter-47`; `full_24h_completed = false`).
- Real hardware TEE attestation (SEV-SNP / TDX / SGX / NVIDIA CC — `TierA` fails closed without it), `ConjFormer` (`arXiv:2606.16461`), distributed multi-host speculative decoding over QUIC TLS 1.3, and multi-party epoch beacon.
- Wiring real GPU/GGUF kernels into `moev-prefill::executor` (`prima.cpp` C++ engine itself is not linked).

## Community & License

[LICENSE](LICENSE) (Apache-2.0) · [CONTRIBUTING.md](CONTRIBUTING.md) · [SECURITY.md](SECURITY.md) · [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
