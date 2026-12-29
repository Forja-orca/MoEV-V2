> **Not maintained (2026-12-29), alpha.** What really works and what was measured is in the [root README](../README.md); the rest of this page is history.

**English** · [Español](README.es.md)

# MoEV — distributed MoE inference engine with cryptographic verification

![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg) ![Rust](https://img.shields.io/badge/rust-1.100.1-orange.svg) ![Tests](https://img.shields.io/badge/tests-workspace%20green-brightgreen.svg) ![Status](https://img.shields.io/badge/status-iter--95-brightgreen.svg)

![MoEV — distributed MoE inference engine with cryptographic verification](docs/moev-banner-latency.jpg)

MoEV is a distributed inference engine for Mixture-of-Experts (MoE) models
with cryptographic verification of work: every inference stage produces
Ed25519-signed receipts with Merkle/BLAKE3 links that a local committee
verifies before settling credit (CU, integer units). The core is portable
Rust with bit-for-bit determinism within the same hardware/backend class
(`CPU↔CPU` or `GPU↔GPU`; `x86_64` vs `aarch64` verified for the integer/Int8
core; `CPU↔CUDA sm_75` diverges per `iter-57e` / `ADR-024 §5`): `#![forbid(unsafe_code)]` in moev-core,
all `unsafe` confined to moev-ffi, and declared-scale Int8 quantization.

## Network latency is not a wall: it is amortized

Distributing a model across machines does not mean paying the network RTT on
every token. MoEV combines three mechanisms, formalized in
[docs/MATH_ONPATH.md](docs/MATH_ONPATH.md):

```text
T_token = ((K − 1)·RTT + T_comp + T_proto) / b
```

1. **Prefill amortizes the RTT.** For a 131k-token prompt plus 500 decoded
   tokens on a ~3B-active MoE, prefill is ≈ 2·3·10⁹·131,072 ≈ **786 TFLOP**
   versus ≈ **3 TFLOP** for decode: ~262× more compute (99.6 % vs 0.4 %). It
   is compute-bound (≈ 196 s at an aggregate 4 TFLOP/s) and split into
   stateless chunks (32 × 4,096), so the RTT is paid per chunk: 32 × 10 ms ≈
   0.32 s, ~0.16 % of that TTFT. `moev-prefill::multicall` is wired into the
   gateway since iter-79.
2. **Speculative decode divides the RTT by `b`.** With `b = 1 + k·α`
   (k = 4, α = 0.7 → b = 3.8) the committee verifies several tokens per round.
3. **`K` is derived, not arbitrary.** Bounded below by memory
   (`K ≥ ⌈W / (0.7·V_u)⌉`) and above by the latency budget; the committee is
   kept short.

| Scenario (design bound) | Per-token latency |
| --- | --- |
| MoE-20B, K = 10, RTT = 20 ms, b = 3.8 | 51.3 ms |
| MoE-20B, K = 10, RTT = 100 ms, b = 3.8 | 240.8 ms |
| MoE-8B, K = 4, RTT = 100 ms (degraded) | 81.0 ms GPU / 455.9 ms CPU 1 thread |
| Dense pipeline, 64 stages, RTT = 20 ms, b = 1 | 1,260 ms |

Physical limits remain: RTT > 0, `K ≥ 1` by memory, and `b ≤ 1 + k·α`. A dense
pipeline of hundreds of stages is still unviable; MoEV avoids it by design.

> **Design bounds, not measurements.** The table uses α = 0.7 (S-6). What is
> measured today is `INFORME-B9` with `b = 1`: 8.65–10.63 tok/s, K = 2,
> 100BASE-TX. Multi-host speculative decode (`b = 3.8`) and chunked prefill
> over QUIC TLS 1.3 have library and design but still lack real measurements.
> Prefill TTFT on long contexts is minutes, not milliseconds: the win is that
> the network does not add to it, not that it becomes interactive.

## What it is and what it is NOT

**It is**: an MoE inference engine where each node's work is verified with
signed receipts (Ed25519 + Merkle/BLAKE3), a local committee validates them
before settling integer credit (CU), coordination between nodes uses HotStuff
BFT consensus (**default since `iter-53`: HotStuff-2 two-chain per `ADR-021`**;
legacy **one-chain per `ADR-020`** only via explicit opt-in
`HotStuffState::new_one_chain` — **not full BFT under partition**) with checkpoints
and view-change, load is distributed through
fractal rotation (ADR-019), and node discovery uses a DHT with admission.

**It is NOT**: a GPU orchestrator like DeepSpeed or vLLM. MoEV operates in
the trust, verification, and incentives layer; the real computation inside
each node can be llama.cpp, vLLM, DeepSpeed, or any other engine. MoEV
verifies what work was done and by whom, not how it is implemented
internally.

## Architecture: 11 crates

| Crate | Role |
| --- | --- |
| `moev-core` | Portable core: Merkle, Int8 receipts, committee, credit (CU), `.moevlog` ledger, make-before-break load rotation |
| `moev-prefill` | Prefill engine & models: `chunk`, `adaptive` (`MUT-L2`), `placement` (`PLAN1`), `multicall` (`MCP`), `overlap` (`MUT-L4`), Ring-Attention TCP executor |
| `moev-ffi` | Pinned llama.cpp binding (feature `llama`; without it it compiles and degrades honestly) |
| `moev-node` | Executor node (`moev` binary with `selftest`) |
| `moev-net` | Transport and handoff between clusters (`moev-handoff`) |
| `moev-consensus` | HotStuff consensus with checkpoints and view-change |
| `moev-dht` | Discovery DHT with admission |
| `moev-agent` | Agent actions and receipt canonicity |
| `moev-relay` | Session relay |
| `moev-gateway` | OpenAI-compatible gateway: Bearer auth, `MOEVLOG2` Ed25519+Merkle+`.sl.hwm`, `DELA1`/`COLW1`, configurable slash quorum (`MUT-E10`), SSE streaming, llama-server proxy |
| `moev-desktop` | egui desktop app: dashboard, quota/security/connections view-models, one-time key modal |

Fractal load rotation (ADR-019) lives in `crates/moev-core/src/rotation/`:
DRR fairness per contribution (bound `|S_i/w_i − S_j/w_j| ≤ 2q`, independent
of N), power-of-two-choices assignment (max load ∝ ln ln n / ln d + O(1)),
idempotent `(epoch, seq)` dedup for make-before-break handoff, and Cauchy
Reed–Solomon erasure coding over GF(2⁸) (RS(20,12) survives 8 losses;
RS(30,10) survives 20 losses since iter-42). Since
iter-35 the D1b barrier applies: `MbbPlan::validate()` additionally requires
post-closure sustainment μ_B ≥ λ, with dedicated error
`MbbError::SostenimientoInsuficiente`.

## Quick start

```bash
# full plan without downloading anything (checks profile RAM/disk)
bash bootstrap.sh --dry-run

# pinned toolchain + model (tiny profile)
bash bootstrap.sh --model tiny

# node selftest
cargo run --release --locked --bin moev -- selftest --data-dir /tmp/moev --k 4

# core tests
cargo test --locked -p moev-core
```

`bootstrap.sh` is idempotent and deterministic: it verifies every artifact
by sha256/commit against `pins/` (Rust 1.100.1, cosign 2.4.1, llama.cpp,
qemu-xtensa, GGUF model) and fails without downloading anything if a pin does
not match.

## Honest verification status

This project states explicitly what is verified and what is not.

**Verified (iter-42)**:

- Full 11-crate workspace test suite green in the `ci-debug` profile on
  Windows MSVC with Rust 1.100.1 (`evidence/iter42-fmt-clippy-cidebug.log`),
  including new consensus liveness/ancestry tests and RS(30,10) erasure
  tests.
- `cargo fmt --check` clean; `cargo clippy --workspace --all-targets` clean
  with `-D warnings -W clippy::pedantic -W clippy::nursery`
  (`evidence/iter42-clippy-rerun.log`).
- Real llama.cpp FFI test (pinned commit `7de1119fa`, Qwen2.5-0.5B-Instruct
  Q2_K, Windows MSVC, threads=1): two independent loads reproduce receipts
  and greedy decode bit-for-bit (`evidence/iter42-real-llama-win.log`).
- Receipt canonicity between x86_64 and aarch64 (Q5, under qemu in CI).
- CI (`.github/workflows/ci-raiz.yml`): formatting, clippy, workspace tests
  and supply chain (`cargo audit`).
- **iter-43**: `olmoe-7b` Q4_K_M pinned by SHA-256 (`pins/OLMOE_MODEL_HASH.txt`)
  and served for real by `llama-server` (pin `7de1119fa`) behind the standalone
  `moev-gateway` binary on loopback: 401 without key / 200 with key, real
  `session-log` quota debit (19 mCU), SSE ending in `[DONE]`, 24.63 tok/s CPU
  eval (`evidence/iter43-olmoe-gateway-real.log`, hash in
  `pins/OLMOE_GATEWAY_PROOF.sha256`; script `scripts/smoke-olmoe-gateway.sh`).
  Single machine only; the F1 backend flattens prompts (no chat template yet).
- **iter-44**: chat template (F3) implemented in `moev-gateway`
  (`chat_template = "olmo"`: OLMo Instruct template rendered natively, byte-for-byte
  equal to llama-server `/apply-template`; plus `llama-server` and diagnostic
  `flatten` modes). The GGUF used in iter-43 turned out to be the BASE model; the
  official Instruct GGUF `olmoe-1b-7b-0924-instruct-q4_k_m.gguf` is now pinned
  (`pins/OLMOE_INSTRUCT_MODEL_HASH.txt`, SHA-256 `8c310f14…c32f3f`) and served for
  real behind the gateway on loopback: instruct answers (34 tokens, 2.17 s,
  13 mCU debited), SSE ending in `[DONE]`, multi-turn answer «4»
  (`evidence/iter44-olmoe-instruct-chat-template-real.log`, hash in
  `pins/OLMOE_INSTRUCT_GATEWAY_PROOF.sha256`). Single machine only.
- **iter-45**: the other two main MoE models are now served for real behind
  `moev-gateway` with `chat_template = "llama-server"` (two different GGUF
  templates, `/apply-template`):
  - `gpt-oss-20b` MXFP4 (12,109,565,632 B, SHA-256 `65d06d31…cde53ab`, pinned in
    `pins/GPTOSS_MODEL_HASH.txt`; original in `D:/Models` read-only,
    `gguf_original_unchanged=1`). Harmony template plus `chat_output = "harmony"`
    (F3b): the gateway hides the `analysis` channel and returns only `final`;
    `reasoning_effort = "low"` is sent in `chat_template_kwargs`. Non-stream
    answer «Four» (16 real completion tokens, reasoning included, 6,48 s, 16 mCU
    debited, eval 4,77–6,01 tok/s CPU), SSE `Red, blue, and yellow.` ending in
    `[DONE]`, multi-turn «Four.» (`evidence/iter45-gptoss-20b-real.log`, hash in
    `pins/GPTOSS_GATEWAY_PROOF.sha256`).
  - `qwen3-30b-a3b` Q4_K_M (18,556,685,824 B, SHA-256 `0d003f66…1aa8f5` = HF LFS
    oid, pinned in `pins/QWEN3_30B_A3B_MODEL_HASH.txt`; downloaded to
    `D:/moev-prueba-20261213/models/` because `D:/Models` had no complete
    Qwen3-30B-A3B GGUF). ChatML template plus
    `chat_template_kwargs.enable_thinking = false`. Non-stream answer «Four»
    (2 tokens, 2,46 s, 2 mCU debited), SSE `Red, Blue, Yellow.` ending in
    `[DONE]`, multi-turn «4» (`evidence/iter45-qwen3-30b-a3b-real.log`, hash in
    `pins/QWEN3_GATEWAY_PROOF.sha256`).
  Both with 401 without key / 200 with key, persistent `session-log` ledger,
  `key_leak_check=0`. Single machine only (loopback); streaming quota was
  estimated (~4 B/token per chunk) in iter-45 and reconciled to real
  `tokens_predicted` in iter-46 below.
- **iter-46**:
  - **Real 2-worker `llama.cpp` `GGML_RPC=ON` split proof** (`olmoe-7b`
    Instruct Q4_K_M, `scripts/smoke-rpc-cluster.sh`,
    `config/gateway.olmoe-rpc.toml`): 2 independent `ggml-rpc-server` processes
    over loopback TCP + `llama-server --rpc --split-mode layer -ngl 99 -lv 4` +
    `moev-gateway` (`iter-46-rpc-stream-usage`). Offloaded **17/17 layers**
    (`RPC0[127.0.0.1:50052]`: 2,165.91 MiB model / 72 MiB KV / 116.12 MiB
    compute, PM 2,382.5 MB, CPU 20.06 s; `RPC0[127.0.0.1:50053]`: 1,795.45 MiB
    model / 56 MiB KV / 80.10 MiB compute, PM 1,958.7 MB, CPU 17.16 s;
    coordinator PM 134.9 MB, CPU 7.62 s; `graph: nodes = 937, splits = 3`).
    Auth 401/200, non-stream instruct (48 tokens, 19 mCU, 16.71 tok/s eval),
    multi-turn «4», SSE ending in `[DONE]` (2,538 B), ledger 391 B,
    `sk_moev_occurrences=0` (`evidence/iter46-olmoe-rpc-distributed-real.log`,
    `pins/OLMOE_RPC_PROOF.sha256`).
  - **Streaming quota & Harmony hardening** (`moev-gateway`): cumulative visible
    bytes eager billing (fixes 4× overcharge on 1-byte chunks) + exact
    `StreamChunk::Usage` reconciliation from llama-server `tokens_predicted`
    (closes Harmony hidden-reasoning under-billing); bounded header length
    (`MAX_CHANNEL_NAME_LEN = 128`) and literal `<|` passthrough
    (`MAX_MARKER_LEN = 32`) in `harmony.rs`.
  - **Consensus security fix** (`moev-consensus`): extracted `verify_qc` and
    enforced it on `on_qc`, `insert_block_from_peer`, **and**
    `apply_view_change` (rejects forged `ViewChange.high_qc` before mutating
    `self.view`; checks `v.height == qc.height` in `on_qc`). Added 2 adversarial
    tests (`apply_view_change_rechaza_high_qc_fabricado`,
    `on_qc_rechaza_voto_de_otra_altura`).
  - **Script & doc fixes**: `smoke-moe-gateway.sh` now sends
    `chat_template_kwargs` in `/apply-template` probe (syntax-checked only);
    `cluster_llama_rpc.py` updated `rpc-server` → `ggml-rpc-server`;
    `docs/OPEN_MOE_MODELS.md` reconciled.
- **iter-47**:
  - **12.11 GB `gpt-oss-20b` 2-worker `GGML_RPC=ON` proof** (read-only original,
    `gguf_original_unchanged=1`): **25/25 layers** offloaded (`5,613.03 MiB` +
    `5,336.32 MiB`), `reasoning_effort=low` verified via `/apply-template`,
    Harmony zero `<|channel|>` leak, 5.83–6.62 tok/s eval, SSE `[DONE]`
    (`evidence/iter47-gptoss-20b-rpc-distributed-real.log`,
    `pins/GPTOSS_RPC_PROOF.sha256`).
  - **LAN/WAN RPC kit & simulator**: upgraded `scripts/cluster_llama_rpc.py`,
    added fail-closed `scripts/join-rpc-worker.{sh,ps1}`,
    `scripts/simulate_rpc_network.py` (`RPC_NET_SIM_ASSERT_PASS`), and
    `docs/LAN_WAN_RPC_GUIDE.md`.
  - **Signed Merkle per-token receipts** (`moev-gateway`): Ed25519 over BLAKE3
    Merkle root (`moev_core::merkle::root_from_leaf_hashes`), emitted on
    `/v1/chat/completions`, SSE final chunk, and `/message`, exposed at
    `GET /v1/receipts/{id}`, persisted in `.moevlog` (`kind = 0`).
  - **Real Ring-Attention TCP executor** (`moev-prefill::executor`): exact
    online-softmax attention across loopback TCP rings + optional `Int8` KV +
    `PrimaSchedulePlan` PRP scheduler.
  - **HotStuff-2 two-chain** (`moev-consensus`): `CommitRule::TwoChain` /
    `HotStuffState::new_hotstuff2` (`docs/ADR-021-hotstuff2-two-chain.md`).
  - **Hardware & BGP/ASN attestation** (`moev-dht`): `HardwareFingerprint`,
    `HardwareAttestation`, `HardwareQuoteVerifier`, `whois.cymru.com:43` parser
    & lookup, and `RoutingTable::insert_attested`.
  - **Soak harness & short real soak**: `scripts/soak_cluster.py` (60 s loopback
    RPC + receipts run: `15/15` OK, `15/15` receipts verified, `moev-gateway`
    4.2 MB PM, `full_24h_completed: false` in
    `evidence/iter47-soak-short-real.jsonl`).
  - **`moev-desktop` visual review & fixes**: real screenshot inspected;
    centered API-key modal with backdrop dimming, key card frame, wider
    sidebar, and improved Grid spacing.
  - **HF model research**: verified licenses/architectures of
    `Qwen/Qwen4-35B-A3B` (`apache-2.0`), `Qwen/Qwen3.8-Flash-Next`, and
    `mistralai/NemoChonk-{Nano,Flash}` in `docs/OPEN_MOE_MODELS.md`.
- **iter-48** ([`docs/AUDIT_ITER48.md`](docs/AUDIT_ITER48.md), `evidence/iter48-workspace-gates.log`):
  - **Production hardening (M1–M10)**: Harmony `is_stop` tail drain & FSM reset;
    atomic upsert-before-revoke `AuthService::rotate()`; `Ewma::decaer(hl=0)`
    loop guard; `.moevlog` truncation check + Sarwate (1988) CRC-32 table +
    honest doc vs Ed25519/BLAKE3; `ureq::Agent` keep-alive, `cache_prompt`,
    `stop`/`seed`, exact `tokens_evaluated`, `stream_options.include_usage`
    (`StreamFooter`), monotonic `next_seq` in `ReceiptSigner`, and
    `OLMoE-1B-7B-0924-Instruct` alias; Cloudflare Sliding Window Counter
    (`Instant`); RFC 6479 `SlidingReplayWindow` in `moev-relay`; `moev bench`
    1000× RTT unit fix (`p50=50.64 ms` at `rtt=50 ms`); `moev-desktop` isolated
    keychain namespace; `ci-raiz.yml` `rust-cache@v2`, `ci-debug`, physics, RPC
    sim, and 6-pin SHA-256 checks (`67` suites, `278` passed, `0` failed, `2`
    ignored; release core `43` suites, `220` passed, `0` failed; `PINS_OK=6/6`).
- **iter-49** (`6293c40`, `docs/historial/LEDGER-iter49-entrada-20261222.md`):
  DHT `node_id == blake3(vk)` binding, target XOR `closest_to`, two-sided
  attestation freshness, real `checkpoint_due` + `prune_committed`, foreign
  leader rejection, atomic quota `reserve`/`settle`/`release`, persistent
  `receipt_key_path` + ledger receipt lookup, 64-bit `KeyId`,
  `SessionLog::open_recover`, and isolated OLMoE-1B proof
  (`pins/ITER49_OLMOE_GATEWAY_PROOF.sha256`).
- **iter-50** ([`docs/AUDIT_ITER50.md`](docs/AUDIT_ITER50.md), `evidence/iter50-workspace-gates.log`):
  fixed real-measured **+37.5% SSE overbilling** (`44` est vs `32` real
  OLMoE-1B tokens → `12 mCU`, `evidence/iter50-olmoe-gateway-real.log`,
  `pins/ITER50_OLMOE_EXACT_BILLING_PROOF.sha256`), added RAII `HoldGuard` +
  unique SSE IDs, `ureq` `timeout_read` idle timeout on `stream()`, checked
  overflow & `try_accumulate` in `moev-prefill::executor`, 64 KiB WHOIS cap +
  `AsnLookupCache` + Kademlia LRS `insert_lru` replacement cache in `moev-dht`,
  typed single-pass `ParseFailKind` in `moev-core::storage`, **8/8 pins** in
  `ci-raiz.yml` (`ubuntu-24.04`), and exact **Q1–Q6** answers (`69` suites,
  `295` passed, `0` failed, `2` ignored; release core `41` suites, `229` passed,
  `0` failed).
- **iter-51** ([`docs/AUDIT_ITER51.md`](docs/AUDIT_ITER51.md), `evidence/iter51-workspace-gates.log`):
  closed the **Q2 CI gap** — the `linux-aarch64` job (static-musl `moev` selftest
  under `qemu-aarch64-static` + `Q5_RECEIPT_FINAL` canonicality comparison
  x86_64 vs aarch64; **does not run the full test suite on aarch64**) now lives
  in the root `.github/workflows/ci-raiz.yml`;
  fixed the Windows `TIME_WAIT` flakiness of `pentest_relay`
  (`accept_with_limit_idle` + passive client close; 4 back-to-back
  ci-debug/release runs with `conectadas=10000 fallos=0 aceptadas=64
  rechazadas=9936`); strict config parsing (`#[serde(deny_unknown_fields)]`:
  flat `quota_initial_milli` or a `[quota]` typo now fail startup); restored
  the global timeout in `complete()` (stream keeps per-read `timeout_read`);
  rejected `max_tokens = 0` and `/message` prompts > 1 MiB; smoke now logs the
  SSE receipt. Evidence: `evidence/iter51-olmoe-gateway-real.log`
  (`pins/ITER51_OLMOE_GATEWAY_PROOF.sha256`, `sse_receipt_token_count: 32`,
  `sse_receipt_cu_used_milli: 12`),
  `evidence/iter51-gateway-hardening-real.log`,
  `evidence/iter51-pentest-relay-timewait.log`; **69 suites, 300 passed,
  0 failed, 2 ignored** ci-debug and **45 suites, 242 passed, 0 failed**
  release core, **10/10 pins**; real CI run
  [`51129064331`](https://github.com/Forja-orca/MoEV-V2/actions/runs/51129064331) green
  (`linux-aarch64` Q5 `e0c7131d…0c86` identical x86_64 vs aarch64, `SELFTEST OK`).
- **iter-52** ([`docs/AUDIT_ITER52.md`](docs/AUDIT_ITER52.md), `evidence/iter52-workspace-gates.log`):
  closed **P1–P4 & `F-51-07`** — archived & removed duplicate
  `moev/.github/workflows/ci.yml` (`docs/historial/ci-legacy-moev-subdir.yml.txt`);
  clarified `linux-aarch64` scope (selftest + Q5 only); implemented
  `OpenAiJson<T>` (OpenAI JSON errors on `400`/`413`/`415`/`422`) + explicit
  `DefaultBodyLimit::max(2 MiB)` (RFC 9110 `413` / OWASP API4:2023); added
  `RoutingTable::evict_and_promote` + `insert_admitted_lru` in `moev-dht`;
  replaced `docs/moev-banner-latency.jpg` with a photorealistic scientific optical-bench
  cover (`1344×756`, zero text). **69 suites, 304 passed, 0 failed, 2 ignored**
  ci-debug; **45 suites, 246 passed, 0 failed** release core; **11/11 pins**
  wired in `ci-raiz.yml`; live HTTP smoke
  `evidence/iter52-gateway-hardening-real.log`
  (`pins/ITER52_GATEWAY_HARDENING_PROOF.sha256`).
- **iter-53** ([`docs/AUDIT_ITER53.md`](docs/AUDIT_ITER53.md), `evidence/iter53-workspace-gates.log`):
  **H-01** (`CommitRule::TwoChain`, HotStuff-2 `ADR-021`, promoted to default in
  `CommitRule::default()` and `HotStuffState::new`; `OneChain` `ADR-020` kept as
  explicit opt-in `new_one_chain`, warned as not full BFT under partition),
  **H-02** (`moev-core`/`moev-consensus` release tests under `qemu-aarch64-static`
  added to `linux-aarch64`), **H-06** (`windows-msvc` and `miri` jobs added to
  `.github/workflows/ci-raiz.yml`), `enforce_admins: true`, and
  `moev/SECURITY.md` replaced with a pointer stub to `../SECURITY.md`; duplicate
  `moev/{CONTRIBUTING,CODE_OF_CONDUCT}.md` removed. CI run
  [`51158844841`](https://github.com/Forja-orca/MoEV-V2/actions/runs/51158844841)
  **5/5 `success`**; local gates: **69 suites, 305 passed, 0 failed, 2 ignored**
  ci-debug; **45 suites, 247 passed, 0 failed** release core; **11/11 pins**.
- **iter-54a** ([`docs/AUDIT_ITER54A.md`](docs/AUDIT_ITER54A.md), PR [#8](https://github.com/Forja-orca/MoEV-V2/pull/8) `830ec6c`):
  5 critical P1 fixes (`receipts.rs` fail-closed `getrandom`, length-prefixed
  `canonical_bytes`, `verify_strict`, `rcpt-<hex>`; `merkle.rs` RFC 6962 §2.1
  `0x00`/`0x01` + `n_leaves`; `moev-consensus` `FUTURE_VIEW_WINDOW = 50` +
  `on_vote` height guard; `routes.rs` `billable_milli` `1 mCU` floor + `429`;
  `storage.rs` single-buffer atomic append + rollback). CI run
  [`51166302276`](https://github.com/Forja-orca/MoEV-V2/actions/runs/51166302276)
  **5/5 `success`**; **12/12 pins** (`pins/ITER54A_OLMOE_GATEWAY_PROOF.sha256`).
- **iter-54b** ([`docs/AUDIT_ITER54B.md`](docs/AUDIT_ITER54B.md), PR [#9](https://github.com/Forja-orca/MoEV-V2/pull/9) `e8fb836`):
  `GATEWAY_VERSION = "iter-54b-hardened"`, `auth_mw` before `OpenAiJson`, stream
  semaphore before `reserve()` (fixes `503` hold leak), immediate `HoldGuard`,
  `spawn_blocking`, Harmony `at_boundary` + nested `<|` `rfind`, HTTP `200` JSON
  `"error"` + `data:` without space + `H-03` raw fallback, `AuthService::mutate_lock`,
  `moev-desktop` single-time keygen + heap clear + blocking backdrop, and
  explicit private-IP allowlist / `shlex.quote` / `--ssh-tunnel` rewrite in RPC
  scripts. CI run [`51173631495`](https://github.com/Forja-orca/MoEV-V2/actions/runs/51173631495)
  **5/5 `success`**, **14/14 pins**.
- **iter-55b (`H-04`)** ([`docs/AUDIT_ITER55B.md`](docs/AUDIT_ITER55B.md), [`docs/TRANSPARENCY.md`](docs/TRANSPARENCY.md), PR [#10](https://github.com/Forja-orca/MoEV-V2/pull/10) `7cfe2f2`):
  RFC 6962 §2.1 append-only transparency log (`moev-core::transparency`) +
  endpoints `GET /v1/receipts/{id}/proof` (accepts historical `?tree_size=N`),
  `GET /v1/transparency/checkpoint`, and `GET /v1/transparency/consistency`
  (`auth_mw`, `spawn_blocking`, `OpenAiQuery<T>`). **Volatile in memory**
  (`log_persisted = false`; persistence in `iter-56`); clients must pin
  `pubkey_hex` outside JSON and verify signature, inclusion, and STH separately.
  CI run [`51180862836`](https://github.com/Forja-orca/MoEV-V2/actions/runs/51180862836)
  **5/5 `success`**, **15/15 pins**.
- **iter-55a** ([`docs/AUDIT_ITER55A.md`](docs/AUDIT_ITER55A.md), PR [#11](https://github.com/Forja-orca/MoEV-V2/pull/11) `295182b`):
  exact `u128` rational `Retry-After`, fail-closed `log_capped` (`503` via
  `try_issue()`), `hold_guard` inside `spawn_blocking(settle)`, fail-closed
  keychain digest & config URL/model validation, fail-closed `moev saldo`
  (`RC=1` on corrupt `.moevlog`), per-action FSM + exponential backoff +
  `try_append` + `is_finite()` in `moev-agent`, `python3`/`python` autodetect in
  `join-rpc-worker.sh`, and PS env-var filter + real Ed25519 verification in
  `soak_cluster.py`. CI run [`51190085816`](https://github.com/Forja-orca/MoEV-V2/actions/runs/51190085816)
  **5/5 `success`**, **16/16 pins**.
- **iter-56 (`ADR-023`, `iter-56e`, `iter-56d`)** ([`docs/AUDIT_ITER56.md`](docs/AUDIT_ITER56.md), [`docs/ITER56_CLUSTER_EVIDENCE.md`](docs/ITER56_CLUSTER_EVIDENCE.md)):
  `iter-56a` (PR [#12](https://github.com/Forja-orca/MoEV-V2/pull/12) `8a0bb95`),
  `iter-56b` (PR [#13](https://github.com/Forja-orca/MoEV-V2/pull/13) `0ac7454`),
  `iter-56c` (PR [#14](https://github.com/Forja-orca/MoEV-V2/pull/14) `100397f`, CI `51209155472` **5/5 `success`**),
  `iter-56e` (`GATEWAY_VERSION = "iter-56e-hardened"`, PR [#15](https://github.com/Forja-orca/MoEV-V2/pull/15) `6487036`, CI `51212643046` **5/5 `success`**, `FC-06..21` & `FE-03..27`),
  and `iter-56d` real single-node vs **2-worker loopback TCP RPC** proof
  (`evidence/iter56d-rpc-cluster-real.log`, **17/17 pins**,
  `pins/ITER56_CLUSTER_PROOF.sha256`): `gpt-oss-20b` coordinator `PM_MB`
  `10,120.7→318.1 MB` (`−96.9%`, `eval 3.71 tok/s`), `qwen3-30b-a3b`
  `13,969.0→271.4 MB` (`−98.1%`, `eval 5.12 tok/s`, Windows MSVC `1→16 MiB`
  stack fix `/STACK:16777216`), `6/6` `CLCR1` (`kind=3`) conservation verified.
- **iter-57 (`ADR-024`, `GpuT4` & `moev-ffi -ngl`)** ([`docs/ADR-024-gpu-hardware-classes.md`](docs/ADR-024-gpu-hardware-classes.md), PR [#19](https://github.com/Forja-orca/MoEV-V2/pull/19) `53daa67`, PR [#20](https://github.com/Forja-orca/MoEV-V2/pull/20) `575435a`, **19/19 pins**):
  real Colab Pro `NVIDIA Tesla T4` calibration (`OLMoE-1B Q4_K_M`, `7de1119fa`):
  `pp512 = 4,089.81 tok/s`, `tg128 = 196.87 tok/s`, `VRAM = 4,421 MiB`;
  added `HardwareClass::GpuT4` (`8.0 RH/h`, `115.20 CU/h` gross / `109.44` net,
  `1:1` parity; `gpu-l4`/`gpu-a100` reserved unmeasured). `moev-ffi -ngl 99`
  offloaded `17/17` layers (`3,961.35 MiB`), showing **`EXACT_TOKENS=false` /
  `EXACT_RECEIPT=false` between `CPU` and `CUDA sm_75`** (`5/8` identical
  tokens) — bit-for-bit model receipt verification requires **homogeneous
  hardware/backend classes** (`ADR-014` amended).

- **iter-58–65** (`PR #22–#31`): homogeneous hardware committees (`LocalCommittee::for_class`), 8-receipt GPU chain (`gpu_en_comite.rs`), `ADR-022` HotStuff-2 `SafeNode`+TC, IMDS blocking & OpenMetrics `/metrics`, adaptive audit (`SessionLog kind = 4`, `AUDV1`), honest privacy tiers (`ADR-025`, `TierA` fail-closed), physical 2-host LAN proof `B-9` (`docs/INFORME-B9.md`, `94.23/94.51 Mbps`, `moev-handoff` `86.61 ms`), `TOPLOC` + `µCU` + altruistic quota, `moev-relay`/`moev-agent` `#![forbid(unsafe_code)]`, `iter-65-hardened` smoke (`pin #21`), and `scripts/simulate_untrusted_world.py`.
- **iter-66–69 (`PR-I..PR-L`, current)**:
  - **`PR-I` (`#32`, `280351f`)**: `R-28` persisted RFC 6962-BLAKE3 transparency log (`CTLF1` `kind=5`, `CTSH1` `kind=6`, `<log>.lock`, external monotonic `<log>.hwm`), `moev-core` P0 fixes, and keyless Sigstore OIDC + SLSA provenance workflow (`../.github/workflows/release.yml`).
  - **`PR-J` (`#33`, `cf0cd1e`, CI `51370971437` 6/6)**: unified `moev daemon` over **QUIC TLS 1.3 mTLS** (`quinn 0.11` + `rustls 0.23`, pure-Rust Ed25519 X.509 v3 / PKCS#8, `PeerTrust::Allowlist`), `HotStuff-2` `sign_new_view()` (`2f+1` before advancing `view`) + `on_proposal_from_leader`, signed DHT admission, replay-windowed E2E relay, and 4-node QUIC loopback E2E test.
  - **`PR-K` (`#35`, `6229f92`, CI `51377457160` 6/6, Miri 0 UB)**: `TopLocPolyProof` (`TPLC1`) over Mersenne prime $p = 2^{31}-1$ (`dim = 151,936`), `drand quicknet` BLS12-381 verifier (`drand-verify 0.6`, `DRND1` `kind=7` hydration; live relay polling not yet wired in `moev-gateway`), `ShardReceiptV2` (`SHRD2`, explicit `AttestationMode`) in `moev-core` + `moev-rpc-shim`, and `POST /v1/cluster/receipt` (V1 `ShardReceipt`).
  - **`PR-L` (`#36`, `897fc1b`, CI `51387072216` 6/6, pin #22)**: `moev-desktop` migrated to **`eframe`/`egui 0.38.1`** (`glow` OpenGL backend, eliminating `quick-xml 0.30.0` → **`R-30` closed**), `moev-gateway --init`, bright hero artwork, README refresh, and `iter-69-final` smoke.
  - **`PR-M..PR-O` (`iter-70`–`iter-72`, pin #23)**: closed `TOPLOC` truncation/stuffing P0s, `audit.rs` fail-closed P0, `consensus` QC dedup/batch tolerance, `prefill` `NaN`/overflow, daemon `f=1` view-change deadlock & UTF-8 hex panic DoS, `DaemonRelay` mTLS `peer_id` binding, strict X.509 v3 DER & QUIC caps, `drand_relays` SSRF guard + **live `drand quicknet` polling** (verified mainnet round **`35081333`**, offline `DRND1` hydration), `LlamaStreamIter` empty-frame cap, `desktop` relative `data_dir`, `soak_cluster.py --resume`, SHA-pinned 6-job CI (11/11 crates release + `moev-core --no-default-features`), 12-domain sims, and **pin #23** (`evidence/iter72-olmoe-drand-final-smoke-real.log`, `pins/ITER72_OLMOE_DRAND_FINAL_SMOKE_PROOF.sha256`).
  - **`iter-73` / `PR-P`** (PR [#40](https://github.com/Forja-orca/MoEV-V2/pull/40)): **view binding** in `moev-consensus` — `view: u64` in `Vote`, `WireVote`, `vote_bytes` (`MOEV-VOTE-2`) and `qc_digest` (`MOEV-QC-2`); `on_vote` buckets by `(height, view, block)` with a persistent `voted: height → voter → (last_view, block)` map that rejects double-vote, view regression and equivocation while allowing re-voting the same block in a higher view after view-change (no liveness deadlock); `verify_qc` requires a homogeneous view; `ATK5` (`consensus_replayed_view`, exact `BadSignature`) plus `vote_view_binding_impide_replay_y_mezcla_en_qc` and `repropuesta_mismo_bloque_tras_view_change_alcanza_quorum_sin_deadlock`.
  - **`iter-74` / `ADR-026`**: retired the «1 % rule» (arbitrary number + Landauer theatre) as an operative concept; kept consent, credit and exit principles in **idle-by-default + opt-in 0..=100 % + CU on donated work + instant exit** (`moev_core::credit::ContributionPolicy`), `DEPRECATED` banner in `docs/ITER33_INFORME.md` (history intact), `SCALING_SECURITY.md` clarification, `SUPUESTOS.md` `S-44`, `seen_challenges` TTL pruning (`3_600 s`), and 13-domain adversarial/economic simulation.
  - **`iter-75`**: all four gateway smoke scripts now run a per-run effective config `$WORK_DIR/gateway-effective.toml` with `volatile_keys = true`, so smoke runs never write to the operator's keychain; verified with the real OLMoE smoke on loopback `8092/8093` from an input config without `volatile_keys` (`SMOKE_OLMOE_GATEWAY_OK`, `sse_receipt_token_count: 32`, `key_leak_check_sk_moev_occurrences=0`, `evidence/iter75-smoke-keychain-isolation.log`).
  - **`iter-76` / `ADR-027`**: dual roles made explicit: `NodeRole` (`inference | auditor | hybrid`) in `moev-gateway` (`role` TOML + `--role`; an auditor node has no `backend_url`, answers `403 inference_disabled_for_role`, lists no models and runs on CPU without `moev-ffi`); aggregated `AuditCertificate` `AUDC1` (`kind = 8`, ≥ 2 distinct `Valid` auditors, recomputed `challenge_id`, strict Ed25519) persisted by `POST /v1/audit/certificate`; audit pay `AUDIT_REWARD_MILLE = 100` (10 % of audited CU per auditor) with a hard cap at the retained 3 % audit fee pool (`recompensa_auditoria_milli`); 14-domain simulation (domain 14) and `docs/ROLES_DUAL.md`. Limits: no unattended auditor client loop yet and payout is not auto-settled at session close.
  - **`iter-77` / dual role operative**: unattended auditor loop `moev auditor start --rich-url URL --node-id N` (feature `auditor` of `moev-node`; API key only via `MOEV_AUDITOR_API_KEY`; `http://` loopback-only) polls `GET /v1/audit/work` (sampled receipts `p0 = 20‰` without `AUDC1`, deterministic challenge `challenger_node_id = SAMPLING_CHALLENGER_ID = u64::MAX`, RFC 6962 inclusion bundle), verifies `challenge_id`, Ed25519 signature, leaf hash and inclusion against the signed checkpoint, signs `AUDV1` and posts it; the rich gateway aggregates and persists `AUDC1` at `audit_certificate_threshold` from `audit_auditor_pubkeys`. Pay of each `AUDC1` is settled once per certificate and per receipt with double-entry `AuditFundLedger` (`gross = net + mirror + audit`; `retained = remaining + paid`; `paid = Σ balances`), `AUPA1` ledger record (`kind = 9`), hard-capped at the retained 3 % audit pool with truncation and **no payable debt or guarantee**; `/v1/audit/status` publishes pool, paid total and per-auditor balances. `GET /v1/audit/certificate/{receipt_hash}` (Bearer auth) returns the `AUDC1` with `ETag` and `Cache-Control: public, max-age=31536000, immutable`. 15-domain simulation (domain 15). `moev daemon` has no `--role` (committee control plane); the pure auditor lives in `moev-gateway --role auditor` + `moev auditor start`. Limits: discovery is HTTP polling to the rich gateway (no DHT/push); 24 h loop on real machines and WAN >2 machines not verified; `AUDC1` then `AUPA1` are two appends (not a transaction).
  - **`iter-78` / recovery, scope and `MCP` beta**: idempotent `AUDC1`→`AUPA1` recovery (crash between the two appends) on startup (`build_router`), on `GET /v1/audit/certificate/{hash}` and on duplicate `POST /v1/audit/certificate`; `cu_used_milli` comes from in-memory receipts or verified persisted receipts (`kind = 0`, Ed25519 + `leaf_hash`); strict fail-closed ledger; `/v1/audit/status` adds `audit_payouts_recovered`; no receipt → pay 0 without debt. **Certificate scope made explicit** (`docs/ROLES_DUAL.md`, `ADR-027` iter-78 addendum, `docs/RECEIPTS_VS_LITERATURE.md §6`): `AUDC1` certifies receipt integrity/non-repudiation (technical evidence for EU AI Act Art. 12), **not** token correctness, `cu_used_milli` (declared by the rich) or Art. 14/insurance; threshold default 2 (`2..=64`), recommended **3-of-5** in production (bad-quorum risk `f=0.2`: 26.3 % vs 5.8 %). **Multi-call prefill beta** `moev-prefill::multicall`: `TOPLOC` chunk claims, RFC 6962 `TraceCommitment`, deterministic chunk selection, inclusion openings, tolerant comparison, strict-majority pool tally, cost model with causal/full attention (`5×131,072` at 1 TFLOP/s: 78.64 min linear, 4.61 h causal, 7.91 h full); tested with real TCP Ring-Attention on synthetic tensors; not yet wired to `AUDC1` or benchmarked on real weights. 16-domain simulation (domain 16).
  - **`iter-79` / correctness certificate wired (`AUCT1`/`AUCV1`/`AUCC1`/`AUPC1`)**: the `MCP` beta is now a gateway service. `moev-core::correctness` adds `AUCV1` correctness verdicts (`kind = 11`, 162 B) and `AUCC1` correctness certificates (`kind = 10`, ≤ 10,545 B); `moev-gateway` depends on `moev-prefill` and adds `AUCT1` traces (`kind = 12`, strict codec, geometry/`TOPLOC` validation, root recomputed by the gateway) and `AUPC1` payouts (`kind = 13`). Endpoints: `POST /v1/audit/correctness/commit` (idempotent per `trace_id`, receipt/model/24 h window checks), `GET /v1/audit/correctness/sample/{trace_id}` and `/work` (gateway-served deterministic `select_chunks` sample with RFC 6962 openings; the rich node does not choose it), `POST /v1/audit/correctness/verdict` (registered key, strict Ed25519, `overlap_mille ≥ 750` for `Valid`, `chunks_checked == sample_size`, dedup, `Mismatch` does not count) and `GET /v1/audit/correctness/certificate/{trace_id}` (`ETag`, immutable cache). Threshold default is now **3** (`AUDIT_CERT_DEFAULT_THRESHOLD`, configurable 2..=64); correctness requires a **strict majority** (`threshold × 2 > authorized keys`, so 3-of-5, not 5-of-5). Correctness payout: 10 % of audited CU per `Valid` verifier (`CORRECTNESS_REWARD_MILLE = 100`), same 3 % pool with hard cap and no debt, separate dedup per certificate and receipt, extended double-entry bookkeeping, idempotent recovery on startup/on-read/replay, new `/v1/audit/status` counters/balances. Tests: `iter79_correctness_e2e_3_de_5_certifica_paga_y_negativos`, `iter79_recovery_aucc1_sin_aupc1_al_reiniciar`, `iter79_correctness_exige_mayoria_estricta` plus core unit tests; 17-domain simulation (domain 17). `scripts/soak_24h.sh` wraps `soak_cluster.py` with checkpoint, log and manifest (`full_24h`, `checkpoint_sha256`; API key only via env). Real TEE deferred to `iter-80` (no TEE hardware in CI; `ADR-025` forbids simulating attestation). Limits: `AUCC1` is **sample-based** evidence (no decode/sampling, no unsampled chunks, no Art. 14/15), E2E uses synthetic activations (no real weights/GPU benchmark), collusion `≥ threshold` undetected, the 24 h soak was not run here.
  - **`iter-80` / intra-node placement (`PLAN1`)**: `moev-core::placement` (strict binary plan, BLAKE3 `plan_hash`, optional Ed25519 signature), `moev-prefill::gguf` (GGUF header reader without loading weights) and `moev-prefill::placement` (`plan_intranode`, `llama_server_args`); CLI `moev placement`. Fail-closed on incomplete split, `Qwen4` without PLE table, dense model or unknown KV. README latency section fixed to **786 TFLOP** for 131k prefill (not GFLOP; ~262× decode).
  - **`iter-81` / `MUT-L2` adaptive `b` + real placement measurement**: `moev-prefill::adaptive` estimates draft acceptance `alpha` online (EMA, unbiased ratio-of-means) and the scheduler uses the exact Leviathan block `E[b] = Σ α^j`. Verdict: the seed's linear `1+k·α` **fails** the 10 % criterion (11.7–54.7 % error); Leviathan **passes** (0.2–2.7 %; 122/128 cases ≤ 10 % over 32 seeds). Real run with CUDA `llama-server` 2.89.0 and Qwen3-30B-A3B Q4_K_M on 2× RTX 3060 12 GiB: 12 GiB plan (`-ncmoe 20`) gave 5.05 tok/s decode, 88 tok/s prefill (23.6 s TTFT, FAIL vs 2× design bound) with process VRAM within plan (−16 %); 24 GiB plan (`n_cpu_moe=0`) gave 63.2 tok/s decode, 1662 tok/s prefill (1.25 s TTFT, PASS) with VRAM delta 18 880 ≤ 19 072 MiB. Host RAM (12.8–19.9 GiB private) is underestimated by the plan (7.4 GiB / 410 MiB): FAIL. Qwen4-35B (PLE on SSD) still lacked shard 2/2 at that iteration (measured in iter-82).  - **`iter-82` / planner cost model (G1–G5) and Qwen4 PLE download**: `moev-core::placement::estimate_cost` uses the `iter81_node` profile (GPU 10.11 TFLOP/s, effective RAM experts 40.323 GB/s, CUDA context 1.5 GiB, GPU baseline 1354 MiB) and `moev-prefill::cost_inputs`: `TTFT = max(2·active_params·tokens/GPU, tokens·active_experts·offloaded_bytes/expert_count/BW)`; VRAM+b aseline (G2), RAM+CUDA+mmap (G1+G3) and linear KV (G5, already in `PLAN1`). CLI `moev placement --prompt-tokens N` reads the `--ple` header and prints TTFT, bottleneck and budgets. It reproduces `iter-81`: Plan A 23 591 ms (measured 23 590.9), Plan B 1 252 ms (measured 1 252.3); B VRAM+baseline 20 426 vs 20 209 MiB (+1.1 % PASS), B RAM 19 637 vs 19 901 MiB (−1.3 % PASS); A is conservative (+16.8 % VRAM, +108 % RAM). Qwen4-35B-A3B was measured real with the n-gram PLE table (`--ple`, `--lazy-mode on`, 2× RTX 3060, 2081 tokens): 24 GiB gave TTFT 2 943.7 ms vs 1 394 predicted (×2.11), VRAM total 19 060 vs 19 047 MiB (+0.1 %), RAM private 19 565 vs 20 811 MiB (−6.0 %), decode 6.35–36.97 tok/s; 12 GiB (`n_cpu_moe=17`) gave TTFT 28 643.4 ms vs 9 602 (×2.98), VRAM 12 310 vs 13 625 MiB, RAM WS 16 413 vs 26 489 MiB. Bottleneck class and memory budgets hold; TTFT is not transferable from Qwen3 (hybrid layers, CPU conv fallback, splits, lazy PLE and decode are not modelled). Synthetic RAM read: 17.11 GB/s (`sum`, 28 threads), 22.62–27.45 GB/s (`dot`): the 40.323 GB/s effective rate assumes no batch reuse (`S-79`). Fixed signed GGUF metadata (`i32` `split.tensors.count`): Qwen4 part 1/2 now fails with `IncompleteSplit` (911/912), not `MissingPleTable`. Limits: profile calibrated on this machine; no SSD/PLE bandwidth model; `PLAN1` decision unchanged.
  - **`iter-82` / planner cost model (G1–G5) and Qwen4 PLE download**: `moev-core::placement::estimate_cost` uses the `iter81_node` profile (GPU 10.11 TFLOP/s, effective RAM experts 40.323 GB/s, CUDA context 1.5 GiB, GPU baseline 1,354 MiB) and `moev-prefill::cost_inputs`: `TTFT = max(2·active_params·tokens/GPU, tokens·active_experts·offloaded_bytes/expert_count/BW)`; VRAM+baseline (G2), RAM+CUDA context+mmap (G1+G3) and linear KV (G5). Reproduces Plan A 23,591 ms / Plan B 1,252 ms. Real Qwen4-35B-A3B `Q3_K_XL` + `ngram-Q8_0` (`--ple`, `--lazy-mode on`, 2× RTX 3060, 2081 tokens): 24 GiB TTFT 2,943.7 ms vs 1,394 predicted (×2.11), VRAM total 19,060 vs 19,047 MiB; 12 GiB (`n_cpu_moe=17`) 28,643.4 ms vs 9,602 (×2.98), VRAM 12,310 vs 13,625 MiB. Signed GGUF metadata fix (`split.tensors.count` i32) and secondary PLE shard header support. Limits: local profile; no SSD/PLE bandwidth, hybrid layers or decode model.
  - **`iter-83` / calibrated Qwen4 cost profile + per-view consensus votes**: `CostProfile::qwen4_iter82_node()` (GPU 4,786 milli-TFLOP/s, effective RAM 13,517 MB/s) selected by `for_architecture("qwen4*")`; CLI prints `cost_profile=...`; `as_str()` returns `custom` if no profile matches every field. Reproduces the measured Qwen4 prompt: 24 GiB 2,944 ms vs 2,943.68 measured (+0.011 %); 12 GiB `n_cpu_moe=17` 28,644 ms vs 28,643.39 (+0.002 %); `iter81_node` stays intact (Plan A 23,591 ms / Plan B 1,252 ms). `moev-consensus` `MUT-C1` makes votes per view and ranks `high_qc` by `(height, view)`, so a failed round can certify a new block in a higher view (HotStuff-2/DiemBFT/Aptos; ADR-030), fixing a height-scoped liveness halt. Limits: two-point local calibration, CPU+RAM lumped in the effective rate (naive traffic overcounts 65× physical bytes; ~204 GFLOP/s CPU bound), PLE SSD term 1.16–4.33 s worst-case cold not modeled; `MUT-C2` lock-by-view planned. Simulation `scripts/sim_iter83_cost_profile.py`; docs `AUDIT_ITER83.md`, `ADR-029` addendum, `ADR-030`, S-85..S-87.
  - **`iter-84` / lock by view (`MUT-C2`), Bonsai measured on CPU, frugal bootstrap**: `moev-consensus` `LockedQC { hash, height, view }` replaces the `(hash, height)` lock; at equal height a strictly higher-view QC replaces it, so a conflicting fork converges after a view change (HotStuff-2 ePrint 2023/397; ADR-031). Tests `qc_conflictivo_misma_altura_de_vista_mayor_reemplaza_lock_y_converge`, `..._de_vista_menor_no_reemplaza_lock`, and 256-case property `prop_convergencia_forks_misma_altura`. Ternary-Bonsai-2-9B Q2_0 (sha256 `1f884aa5…` verified) was loaded on CPU (llama.cpp avx2 2.89.0, `-ngl 0`): decode 1.94 / ~3.4 / 5.0–5.55 tok/s and prefill 2.25 / 4.2–4.6 / 8.2–9.2 tok/s with 2 / 4 / 8 threads; working set 2,680–3,048 MiB; short chat TTFT 2.82 s and 31 tokens in 5.42 s with `enable_thinking=false`. Limits: host with 224 GiB RAM, not yet tested on a real 4–6 GB laptop nor the FFI `BONSAI_FFI_STANDARD_PASS` gate (B-4 partial); default thinking gives empty final content with short `max_tokens`; slow CPU prefill. `bootstrap.sh` now requires 6/8/32 GB free for tiny/standard/high in cache and repo and hardlinks the model instead of copying it; `real-hardware.sh` selects the exact profile GGUF and uses `-c 2048`. Simulation `scripts/sim_iter84_bonsai_lock.py` (`SIM_ITER84_PASS`); docs `AUDIT_ITER84.md`, `ADR-031`, S-88..S-90.
  - **`iter-85` / OIM earnings-as-collateral, whistleblower bounty and stratified sampling (`MUT-E1`)**: `moev-core::audit` adds `OimAuditParams` (`p = ceil(κγr/(d(B+E)))`, cold start `p_j` with first job audited, minimum bond 112 mCU for 1 CU, 2.2222 audits/worker/day with W=24 h, feasibility `f/d ≤ ε/γ`, ppm PRF `should_audit_ppm`), `BountyPolicy` (10/10/80 whistleblower vs legacy 20/0/80) via `apply_verdict_with_bounty`, `allocate_stratified_samples` (≥1 sample per non-empty cost/risk stratum) and `risk_factors_for_value`; `moev-core::credit` adds `EarningsCollateralLedger` (24 h pending window, slash, exact conservation `accrued = pending + withdrawable + bounties + burned`). The gateway samples with value risk (`40 CU → 20‰`, `900 CU → 29‰`) and publishes OIM/bounty/stratified policy in `GET /v1/audit/status`. Simulation `scripts/sim_iter85_oim_collateral.py` (`SIM_ITER85_PASS`): cold-start replays 11.63–26.26, deterrence margin ≤0, collateral split 200+200+1600, strata `[1,1]`/`[9,1]`/`[19,1]`/`[49,1]`. Limits: collateral/bounty are engine primitives not yet persisted or settled in `/v1/audit/verdict`; other S-15 factors need per-worker state; docs `AUDIT_ITER85.md`, `ADR-032`, S-91..S-93.
  - **`iter-86` / persistent earnings collateral (`COLS1`), auditor binding and challenge freeze (`MUT-E2`)**: `moev-core::storage` adds `KIND_COLLATERAL_SLASH = 14`; `moev-core::credit` adds `COLS1` (112 B strict binary record with magic, challenge, accused, auditor, optional whistleblower, fraction, exact split and policy; dust to burn, 100% conservation) plus `quote_slash`/`apply_recorded_slash` (replayed slash uses the recorded amount; `slash_fraud` reuses both). The gateway now accumulates participants from `CLCR1` in `POST /v1/cluster/receipt`, hydrates the earnings ledger at startup in `SessionLog` append order (`collateral_replay_records`, so a late old `CLCR1` is not slashed in replay), and exposes `GET /v1/earnings/collateral/{node_id}` (pending, withdrawable, released, bounties, totals, conservation; auth Bearer), plus collateral totals/policy in `GET /v1/audit/status` and collateral fields in `POST /v1/audit/verdict`. `POST /v1/audit/verdict` checks registered `auditor_node_id ↔ pubkey` binding before deduplicating (`seen_verdicts` poisoning blocked), requires a known matching challenge for `FraudAttributed`, slashes once per `challenge_id` (100%, `BountyPolicy::WHISTLEBLOWER` 10/10/80; 10/0/90 with no real whistleblower) under a write lock and `spawn_blocking` persistence, and keeps the legacy open mode without keys as accept-but-no-slash. `GET /v1/earnings/collateral` freezes release while an open challenge exists (`release_frozen_by_challenge`); `CHALLENGE_TTL_SECS` becomes 24 h (`T_FRAUDE_SECS`). The ppm test uses 200 trials under `cfg!(miri)` instead of 10,000 (50× fewer BLAKE3 PRF calls, ±15% band). Tests: core 146 passed, gateway 109 passed (`collateral_slash_record_roundtrip_replay_y_estricto`, E2E `iter86_colateral_ganancias_slash_bounty_replay_y_poisoning`); simulation `scripts/sim_iter86_collateral_wiring.py` (`SIM_ITER86_PASS`, normal and `-O`). Limits: challenges stay in memory (restart loses open freeze), a registered auditor can slash without quorum, whistleblower id is self-declared (accounting sybil), `AUDV1`→`COLS1` are two appends, and there is no bounty/withdrawal endpoint; docs `AUDIT_ITER86.md`, `ADR-033`, S-94..S-96.
  - **`iter-87` / persisted audit challenges (`AUCH1`), TTL freshness and strict release boundary (`MUT-E3`)**: `moev-core::storage` adds `KIND_AUDIT_CHALLENGE = 15`; `moev-core::audit` adds signed `AUCH1` (205 B: magic, challenge_id, receipt_hash, five u64 fields, challenger pubkey, Ed25519 signature) with strict `encode`/`decode_strict`/`validate` (canonical `challenge_id`, disjointness, fraud window and strict signature check); `FraudWindow::can_release_bond` becomes strict (`>`), and `EarningsCollateralLedger::release_matured` releases only when `now > ts + 24 h`, closing the 1 s equality race with the inclusive challenge window. The gateway adds `record_audit_challenge`/`audit_challenge_records`/`audit_challenge_count` (`kind = 15`), hydrates only fresh challenges (`now - seen_at <= 24 h`) at startup, serializes check→durable append (`spawn_blocking`, `sync_all`)→visibility with `challenge_write_lock` before acknowledging a challenge, and applies `challenge_entry_fresh`/`lookup_fresh_challenge` to `FraudAttributed`, release freeze and automatic certificate building; stale challenges are rejected (400) and no longer freeze or certify. A restart keeps deduplication (duplicate POST → 400), freeze and direct `FraudAttributed` resolution. `/v1/audit/status` exposes persisted/fresh challenge counts, kind, TTL and rules; `POST /v1/audit/challenge` returns `challenge_persisted`, `persisted_kind` and `challenge_seen_at_secs`. Tests: core 147 passed, gateway 111 passed (new `AUCH1` codec/boundary tests, freshness unit tests and extended E2E restart test); simulation `scripts/sim_iter87_challenge_persistence.py` (`SIM_ITER87_PASS`, normal and `-O`). Limits: synthetic `/v1/audit/work` challenges are not persisted, `SessionLog` CRC-32 is not tamper-proof, a registered auditor can still slash without quorum, whistleblower id is self-declared, `AUDV1`→`COLS1` remains a dual-write, and there is no withdrawal endpoint; docs `AUDIT_ITER87.md`, `ADR-034`, S-97..S-101.
  - **`iter-88` / startup recovery of `AUDV1`→`COLS1` (`MUT-E4`)**: `recover_pending_collateral_slashes` in `build_router` scans persisted `AUDV1` `FraudAttributed` verdicts with no `COLS1`, requires a registered `auditor_node_id` with a valid Ed25519 signature, resolves the whistleblower from persisted `AUCH1` (even if no longer fresh; `None` for unpersisted synthetic challenges), re-quotes the 100% slash against hydrated collateral with `BountyPolicy::WHISTLEBLOWER`, persists `COLS1` once (`ts_secs` from the verdict) and applies it; idempotent by `challenge_id`, no-op without registered keys. `/v1/audit/status` exposes `collateral_slashes_recovered`. E2E `iter88_recovery_audv1_sin_cols1_al_reiniciar` covers 1 recovered `COLS1` (500/500/4,000), ignoring an unregistered-auditor verdict, accused slashed / other node intact, and idempotent second restart; simulation `scripts/sim_iter88_recovery_slash.py` (`SIM_ITER88_PASS`, normal and `-O`). Tests: core 147 passed, gateway 112 passed. Limits: recovery re-quotes current pending (no outbox-fixed amount), synthetic challenge recovers 10/0/90, `SessionLog` CRC-32 is not tamper-proof, recovery is synchronous O(`AUDV1`+`AUCH1`) at startup, and prior limits (no slash quorum, self-declared whistleblower, no withdrawal endpoint) remain; docs `AUDIT_ITER88.md`, `ADR-035`, S-102..S-104.

The full workspace suite and its details are documented in
[LEDGER.md](LEDGER.md) and [evidence/](evidence/): every claim traces to a
log with its real context (model, hardware, mock/real).

**NOT verified (stated explicitly)**:

- Multi-host WAN (>2 physical hosts; 2-host direct `100BASE-TX` LAN is verified in `docs/INFORME-B9.md`).
- Live `GPU_T4↔GPU_T4` homogeneous committee proof (`iter-58c`, harness ready), `GpuL4`/`GpuA100` calibration, and unmeasured base models (`qwen3-235b-a22b`, safetensors `Qwen/Qwen4-35B-A3B`; the `Q3_K_XL` + `ngram-Q8_0` GGUF was measured in `iter-82`/`iter-83`).
- 24 h continuous operation (`R-27`; only a 60 s loopback soak ran in `iter-47`).
- Real hardware TEE quotes (`TierA` fails closed without them), external third-party security audit, and physical HSM signing (keyless Sigstore OIDC is configured).

The project is honest about what is not measured; no number is claimed that
does not trace to a log in `evidence/`.

**Without a real model**: moev-ffi compiles without linking llama.cpp and the
real-model tests are skipped with a clear message. Without a model NOTHING is
claimed.

## Cluster economics (`ADR-023`, `iter-56`)

MoEV aligns the economic layer (`crates/moev-core/src/credit.rs`) with the
distributed inference engine (`ggml-rpc-server --split-mode layer`) under the
principle *"nobody loads the model alone"*:

- **Unit**: `CU` (`1 CU = 1,000 mCU`), now calibrated by **resource-hour
  (`RH`)** derived from verified tokens divided by calibrated reference
  throughput `ρ_ref(model, role, hardware_class)` (never self-reported
  wall-clock time). All arithmetic is pure integer (`u128`, truncating down).
- **Rate & fees**: `BASE_MCU_PER_RH = 14,400 mCU/RH` (`14.4 CU/RH`, calibrated
  to `iter-27 T6`); protocol security fees `τ_total = 5 %` (`3 %` `τ_audit` +
  `2 %` `τ_arranque` → `95 %` net pool).
- **Hardware classes (CPU baseline)**: `coordinator` (`1.0 RH/h`),
  `worker-8gb` (`1.5`), `worker-8gb-vram4` (`2.0`), `worker-16gb-vram8` (`3.0`),
  `tee_tier_a` (`× 1.2`). GPU classes calibrated on real hardware (`GpuT4 = 8.0 RH/h`) live in **`ADR-024` (`iter-57`)**; `gpu-l4` and `gpu-a100` remain reserved and unmeasured.
- **Role parity**: `Prefill = 1.0`, `Decode = 1.0` (**1:1 gross / `0.95 h/h`
  net**, fixing the legacy `133.95×` skew from `iter-27 T6`),
  `Coordinator = 1.0` (`+15 %` only when `N ≥ 2` workers, double hard cap at
  `25 %`), `Frio = 0.6`, `Auditoria = 1.2`.
- **Zero inflation**: `Σ shares + dust + fee == gross` (`dust ≤ N mCU` sent to
  `τ_arranque`). An `8×8 GB + Coord` cluster (`13.0 RH`) serves `M20B`
  (`177.84 CU/h` net); `16×8 GB + Coord` (`25.0 RH`) serves `M230B`
  (`342.00 CU/h` net).
- **Gateway `/health` & settlement (`iter-56c`/`56d`)**: `/health` exposes
  `economics_spec`, `resource_unit`, `base_mcu_per_rh`, `fee_total_mille`,
  `hardware_class`, `tee_tier_a`, `cluster_id`, `active_nodes`, and
  `cluster_rh_per_hour_mille`. Optional `X-Cluster-Id` triggers `SessionLog
  kind = 3` (`CLCR1`) with Option A integer `scaled_coord_bonus_mille(N)`
  (`N=2→75‰`, `N=8→150‰`, `N=16→212‰`, cap `250‰`). Since `iter-68` (`PR-K`),
  `POST /v1/cluster/receipt` enforces `shards_merkle_root != [0; 32]`, pinned
  coordinator/worker keys, and anti-replay `(cluster_id, session_id)` (the
  loopback sidecar `moev-rpc-shim` declares `AttestationMode::RpcSidecar`).
  Verified on real 2-worker loopback TCP (`gpt-oss-20b` & `qwen3-30b-a3b`,
  [`docs/ITER56_CLUSTER_EVIDENCE.md`](docs/ITER56_CLUSTER_EVIDENCE.md)).

## Repository layout

```text
crates/              the 11 crates (see table above)
pins/                pinned artifacts: Rust 1.100.1, cosign 2.4.1,
                     llama.cpp commit, qemu-xtensa, GGUF model
bootstrap.sh         deterministic reconstruction with pin verification
gates.sh             sandbox gates: build, test, clippy, fmt, miri, fuzz
LEDGER.md            per-iteration log with evidence in evidence/
evidence/            logs backing every claim (with context)
docs/                contracts and design: HANDOFF_CONTRACT,
                     HANDOFF_SECURITY, ROTACION_FRACTAL, ITER33_INFORME, API
.github/workflows/   CI (ci-raiz.yml)
```

## Documentation

- [LEDGER.md](LEDGER.md) — per-iteration log; every claim with a real log and
  context in `evidence/`.
- [DECISIONES.md](DECISIONES.md) — ADRs (019: fractal rotation;
  016/017/018: roles, handoff, federation).
- [docs/ROTACION_FRACTAL.md](docs/ROTACION_FRACTAL.md) — mathematical
  derivations of the rotation loop, with an executable oracle
  (`scripts/rotation_model.py`).
- [docs/HANDOFF_CONTRACT.md](docs/HANDOFF_CONTRACT.md) and
  [docs/HANDOFF_SECURITY.md](docs/HANDOFF_SECURITY.md) — handoff contract and
  its security analysis.
- [docs/ITER33_INFORME.md](docs/ITER33_INFORME.md) — iter-33 report.
- [docs/INFORME-B9.md](docs/INFORME-B9.md) — physical 2-host LAN proof (`192.168.1.128` ↔ `192.168.1.50`).
- [docs/ADR-022-hotstuff-safenode-tc.md](docs/ADR-022-hotstuff-safenode-tc.md),
  [docs/ADR-023-fair-cluster-economics.md](docs/ADR-023-fair-cluster-economics.md),
  [docs/ADR-024-gpu-hardware-classes.md](docs/ADR-024-gpu-hardware-classes.md),
  [docs/ADR-025-privacy-tiers-honest-threat-model.md](docs/ADR-025-privacy-tiers-honest-threat-model.md),
  [docs/ADR-026-voluntary-contribution-honest.md](docs/ADR-026-voluntary-contribution-honest.md) — latest ADRs.
- [docs/MATH_ONPATH.md](docs/MATH_ONPATH.md),
  [docs/ONPATH_VS_OFFPATH.md](docs/ONPATH_VS_OFFPATH.md),
  [docs/MULTI_CALL_PREFILL.md](docs/MULTI_CALL_PREFILL.md) — on-path laws, `RD4`, and corrected multi-call prefill beta.
- [RIESGOS.md](RIESGOS.md), [SUPUESTOS.md](SUPUESTOS.md),
  [ISSUES.md](ISSUES.md),
  [BLOQUEOS_EXTERNOS.md](BLOQUEOS_EXTERNOS.md) — honest state of risks,
  assumptions, and external blockers.
- [RECOVERY.md](RECOVERY.md) — recovery from the canonical package.
  [PARALELISMO.md](PARALELISMO.md) — parallelism model.

## Contributing and security

- [CONTRIBUTING.md](../CONTRIBUTING.md) — workflow, project rules (no `unsafe`
  outside moev-ffi, bit-for-bit determinism, honest ledger) and how to send a
  PR.
- [SECURITY.md](../SECURITY.md) — private vulnerability reporting via GitHub
  Security Advisories.
- [CODE_OF_CONDUCT.md](../CODE_OF_CONDUCT.md) — Contributor Covenant 2.1.

## License

Apache License 2.0 — see [LICENSE](LICENSE).