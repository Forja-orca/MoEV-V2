# LEDGER — iter-47 (2026-12-22): 12 GB RPC real (`gpt-oss-20b`), kit LAN/WAN, receipts Merkle/Ed25519, Ring-Attention TCP, HotStuff-2, attestación hardware/ASN, soak corto y revisión visual `moev-desktop`

## Qué se cerró

1. **Prueba real de 12,11 GB (`gpt-oss-20b-MXFP4.gguf`) en 2 workers `GGML_RPC=ON`**:
   - Original de `D:/Models/lmstudio-community/gpt-oss-20b-GGUF/gpt-oss-20b-MXFP4.gguf` abierto en **solo lectura** (`mtime 1756766331` y tamaño `12.109.565.632 B` idénticos antes y después, `gguf_original_unchanged=1`).
   - `scripts/smoke-rpc-gptoss.sh`, `config/gateway.gptoss-rpc.toml`: **`25/25` capas** descargadas (`RPC0[127.0.0.1:50052]`: `5.613,03 MiB` modelo / `38 MiB` KV / `164,28 MiB` compute, PM `5.855,1 MB`, CPU `106,09 s`; `RPC0[127.0.0.1:50053]`: `5.336,32 MiB` modelo / `34 MiB` KV / `113,64 MiB` compute, PM `5.520,5 MB`, CPU `96,44 s`; coordinador `llama-server`: PM `317,2 MB`, CPU `21,42 s`; `graph: nodes = 1353, splits = 3`).
   - `/apply-template` con `chat_template_kwargs.reasoning_effort="low"` → `gptoss_reasoning_effort_low_applied: 1`.
   - Auth 401/200, no-stream `'4'` (`16` tokens, `16 mCU`, eval `5,83 tok/s`), multi-turno `'4'` (`16` tokens, `16 mCU`, eval `6,62 tok/s`), SSE `'Red, blue, and yellow.'` (`1.578 B`, `[DONE]`, eval `6,40 tok/s`), cero fugas `<|channel|>`, `sk_moev_occurrences=0`, `SMOKE_RPC_GPTOSS_OK`.
   - Log: `evidence/iter47-gptoss-20b-rpc-distributed-real.log` (`6.677 B`, 0 CR, SHA-256 `ad01b3fc6de7918e6099f4ec2d8529fc1afac74b52f29624e5555b7ca23d2325`), pin `pins/GPTOSS_RPC_PROOF.sha256`.
2. **Kit LAN/WAN seguro y simulador físico `GGML_RPC=ON`**:
   - `scripts/cluster_llama_rpc.py`: perfiles `loopback`/`lan`/`wireguard`/`tailscale` (CGNAT `100.64.0.0/10`), `--kv-type {f16,q8_0,q4_0}`, `--cache-dir`, `--tensor-split`, `--ssh-tunnel`, firewall `ufw`/`New-NetFirewallRule`, MTU `1280/1360` y TCP BBR.
   - `scripts/join-rpc-worker.sh` y `scripts/join-rpc-worker.ps1`: *fail-closed* (rechazan `0.0.0.0` e IPs públicas).
   - `scripts/simulate_rpc_network.py`: calibrado con `olmoe-7b` real loopback (`16,71 tok/s`) y coincidente con `gpt-oss-20b` (`pred 5,71 tok/s` vs medido `5,83–6,62 tok/s`); `RPC_NET_SIM_ASSERT_PASS`.
   - Guía: `docs/LAN_WAN_RPC_GUIDE.md`.
3. **Receipts firmados por token (raíz Merkle BLAKE3 + Ed25519) en `moev-gateway`**:
   - `moev-core/src/merkle.rs`: añadido `root_from_leaf_hashes` (`usize` sin límite `u8`).
   - `moev-gateway/src/receipts.rs`: `SignedReceipt`, `ReceiptSigner`, `GET /v1/receipts/{id}` (auth Bearer, 404 `not_found`), `receipt_pubkey` en `/health`, emisión en `/v1/chat/completions`, chunk final SSE y `/message`, persistencia en `.moevlog` (`kind = 0`, ignorado en suma de cuota).
   - `moev-gateway/Cargo.toml` + `Cargo.lock`: +2 líneas (`blake3`, `ed25519-dalek` ya fijados en el workspace).
   - `GATEWAY_VERSION = "iter-47-receipts-rpc-lan"`.
4. **Ejecutor real Ring-Attention TCP en `moev-prefill`**:
   - `crates/moev-prefill/src/executor.rs`: softmax en línea exacto `(m, l, O)` sobre anillos TCP loopback reales (`i -> (i+1) % G`) + compresión opcional `Int8` + planificador PRP `PrimaSchedulePlan`.
   - Tests: coincidencia con atención monolítica causal/no-causal (`max_err < 1e-5` en `f32`, `G = 1, 2, 3, 4`), cota de error `Int8` con reducción real de bytes, y suma exacta de capas en `PrimaSchedulePlan`.
5. **Upgrade a HotStuff-2 two-chain en `moev-consensus`**:
   - `docs/ADR-021-hotstuff2-two-chain.md`, `CommitRule::{OneChain, TwoChain}`, `qcs` map, `HotStuffState::new_hotstuff2`.
   - Preserva `OneChain` (`ADR-020`) por defecto; tests dedicados en `tests/hotstuff2_two_chain.rs` (3/3 OK).
6. **Attestación hardware y BGP/ASN en `moev-dht`**:
   - `HardwareFingerprint`, `HardwareAttestation`, `HardwareQuoteVerifier`, `Ed25519SoftwareQuoteVerifier` (honesto: software-bound; hook para TPM2/SEV/TDX), `parse_cymru_whois_response`, `cymru_whois_lookup` (`whois.cymru.com:43`), `AttestationTier` y `RoutingTable::insert_attested`.
   - Tests: `hw_tests` + `tests/attested_admission.rs` OK.
7. **Harness de soak y soak real corto (60 s)**:
   - `scripts/soak_cluster.py`: `evidence/iter47-soak-short-real.jsonl` (`60,51 s`, `15/15` OK, `errors: 0`, `15/15` receipts verificados vía `GET /v1/receipts/{id}`, cuota monotónica `999999994 → 999999903`, `ledger_bytes` `604 → 8388` (+556 B/petición), PM plano: `ggml-rpc-server` `2.383,4 MB` y `1.959,7 MB`, `llama-server` `133,7 MB`, `moev-gateway` `4,2 MB`). **`full_24h_completed: false`**.
8. **Revisión visual real de `moev-desktop`**:
   - Captura real antes/después en Windows: se detectó modal API key solapado sobre la esquina del Dashboard y botones apilados. Corregido en `crates/moev-desktop/src/main.rs` (`render_key_modal`, centrado con backdrop atenuado, tarjeta monospace con padding, botones lado a lado, barra lateral 180 px) y `ui/dashboard.rs` (espaciado y pesos tipográficos).
   - Evidencia saneada (sin taskbar ni key visible): `evidence/iter47-moev-desktop-redacted.png`. Las capturas en crudo con keys efímeras se eliminaron.
9. **Investigación verificada en Hugging Face API (2026-12-22, sin descargas)**:
   - `Qwen/Qwen4-35B-A3B`: `apache-2.0`, 40 capas, 256 expertos (`8` activos), `56,8B` safetensors (`PLE` descargable a RAM), Gated DeltaNet + QSA; `llama.cpp` `7de1119fa` incluye `LLM_ARCH_QWEN4EXP` (`qwen4exp`).
   - `Qwen/Qwen3.8-Flash-Next`: `Qwen Community License 1.0` (no Apache-2.0).
   - `mistralai/NemoChonk-Nano-95B-A7B-Preview` y `NemoChonk-Flash-422B-A24B-Preview`: `mistral-5-ecosystem-open-weight-license` (no Apache-2.0).

## Límites honestos (abierto hacia producción)

- Ejecución multi-proceso sobre **loopback TCP** en una sola estación física (NO 2+ máquinas físicas distintas en LAN/WAN).
- Soak real ejecutado durante **60,51 s** (NO 24 h de reloj de pared; usar `scripts/soak_cluster.py --duration-hours 24`).
- `HardwareQuoteVerifier` entrega implementación software Ed25519; la validación criptográfica de quotes TPM2/SEV/TDX reales requiere hardware y crate/SDK específico.
- `moev-prefill::executor` ejecuta atención real en `f32` puro + `Int8` sobre TCP, pero no sustituye los kernels GPU/GGUF de `llama.cpp` ni enlaza `prima.cpp` C++.
- `qwen3-235b-a22b` y `Qwen/Qwen4-35B-A3B` no están descargados ni medidos (por indicación expresa del operador: no descargar más modelos).
