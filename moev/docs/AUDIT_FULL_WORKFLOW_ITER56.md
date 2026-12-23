# Auditoría integral con ojos nuevos, investigación y plan de mutaciones (`iter-56`)

- **Fecha**: 2026-12-23
- **Alcance**: lectura completa de los 11 crates Rust, scripts (`.py`, `.sh`, `.ps1`), `.github/workflows/ci-raiz.yml` y `.github/dependabot.yml` mediante dos auditores independientes de solo lectura (`FC-01..FC-25` y `FE-01..FE-30`), contrastada con literatura científica y RFCs vigentes.
- **Disciplina de seguridad confirmada**: **cero bloques `unsafe`** fuera de `moev-ffi`. `#![forbid(unsafe_code)]` activo en `moev-core`, `moev-consensus`, `moev-dht`, `moev-net`, `moev-handoff`, `moev-proc`, `moev-gateway`.

---

## 1. Investigación en literatura y estándares

| Dominio | Fuentes consultadas / aplicables | Decisión de ingeniería para MoEV |
|---|---|---|
| **Consenso BFT (2 fases)** | Malkhi & Nayak, *HotStuff-2* (IACR ePrint 2023/397); Gelashvili et al., *Jolteon and Ditto* (ePrint 2021/617) | Ligar `high_qc` y `view` en `view_bytes`/`vote_bytes` (`MOEV-VIEW-2`/`MOEV-VOTE-2`), exigir quórum (`2f+1` TC o `f+1` sync) antes de avanzar vista, aplicar `SafeNode` contra `self.locked`, y acotar `FUTURE_HEIGHT_WINDOW`. |
| **Firmas Ed25519** | Chalkias et al., *Taming the Many EdDSAs* (ePrint 2020/1244); RFC 8032; ZIP-215 | Usar `ed25519_dalek::VerifyingKey::verify_strict` uniformemente en todos los crates (ya usado en `transparency.rs` y `cluster.rs`), eliminando maleabilidad y claves de orden pequeño. |
| **DHT / Sybil / Eclipse** | Baumgart & Mies, *S/Kademlia* (ICPADS 2007); Maymounkov & Mazières, *Kademlia* §2.2 | Exigir `observed_ip` (return-routability) en `AsnAttestation`, ejecutar checks baratos antes de WHOIS, aplicar tope ASN también en `replacements` y en `evict_and_promote`, y arreglar orden de bits en `bucket_of`. |
| **Transparencia / Merkle** | RFC 6962 §2.1 / RFC 9162 §2.1.3.2 | `MerkleProof::verify` debe verificar `leaf_index < n_leaves`, promoción solo en último nodo impar y `is_left == (idx & 1 == 1)`. Separar índice de log (65.536) del caché de receipts (4.096). |
| **Gateway LLM / Cuota / API** | OWASP API4:2023; RFC 9110; RFC 6750; RFC 6479 | Reservar slot de transparencia atómicamente antes de `reserve()`, cancelar/retener hold hasta completar el backend, `.redirects(0)` en `ureq`, acotar líneas SSE y detectar EOF prematuro, fijar `receipt_pubkey` en `soak_cluster.py`. |
| **Seguridad CI / Supply-chain** | OpenSSF Scorecard (`Pinned-Dependencies`); GitHub Actions Security Hardening; migración Node 24 | `persist-credentials: false`, `timeout-minutes`, `concurrency`, `if: always()` en artefactos de diagnóstico, `cooldown` + `groups` en Dependabot, y pin por SHA en una iteración dedicada. |
| **Seguridad `ggml-rpc`** | Documentación/issues oficiales de `llama.cpp` | `ggml-rpc` carece de auth/cifrado nativos; mantener allowlist estricta + túnel WireGuard/Tailscale/SSH + reglas de firewall por **cada** puerto único. |

---

## 2. Matriz consolidada de hallazgos y estado de mutación

### P0 — Críticos (consenso `ADR-022`)

| ID | Ubicación | Problema | Mutación / Iteración |
|---|---|---|---|
| `FC-01` | `moev-consensus/src/lib.rs:154,690` | `view_bytes` no liga `high_qc` (downgrade sin firma) | **`iter-56e` (`ADR-022`)** |
| `FC-02` | `moev-consensus/src/lib.rs:690-717` | `apply_view_change` avanza vista con 1 solo voto (sin quórum) | **`iter-56e` (`ADR-022`)** |

### P1 — Altos (seguridad, contabilidad, FFI, tooling)

| ID | Ubicación | Problema | Mutación / Iteración |
|---|---|---|---|
| `FC-03` | `moev-consensus/src/lib.rs:100-173` | `Vote`/`QC` sin `view` | **`iter-56e` (`ADR-022`)** |
| `FC-04` | `moev-consensus/src/lib.rs:381-430,506` | `self.locked` sin leer; `on_proposal` sin check de líder ni `SafeNode` | **`iter-56e` (`ADR-022`)** |
| `FC-05` | `moev-consensus/src/lib.rs:441-754` | Falta `FUTURE_HEIGHT_WINDOW`, guard en `on_qc`, `justify` en temprano y commit de ancestros | **`iter-56e` (`ADR-022`)** |
| `FC-06` | `consensus`, `core/{receipt,credit,anchor}`, `dht/attestation` | `verify()` en vez de `verify_strict()` | **`iter-56e`** (ya `verify_strict` en `cluster.rs` y `transparency.rs`) |
| `FC-07` | `moev-dht/src/{lib,attestation}.rs` | Sin `observed_ip` + WHOIS antes de checks baratos | **`iter-56e`** |
| `FC-08` | `moev-dht/src/lib.rs:172-469` | Eclipse por `replacements` sin cap ASN + refresh bloqueado + `insert_attested` sin LRU | **`iter-56e`** |
| `FC-09` | `moev-net/src/frame.rs:24-39` | Varint sin tope de 10 B + alloc OOM + truncado `unwrap_or(0)` | **`iter-56e`** |
| `FC-10` | `moev-relay/src/lib.rs:48,151,259` | Attestation sin firma/clave + `seq < total` + límite global en vez de por IP | **`iter-57`** (requiere cambio de protocolo compartido ESP32) |
| `FC-11` | `moev-ffi/src/llama.rs` | Null-check `vocab`/`mem`, `i32::MIN`, token `-1`, `static_assert` ABI | **`iter-56e`** (null/bounds/token) + `iter-57` (ABI bindgen/GPU) |
| `FC-12` | `moev-ffi/src/cabi.rs:18-49` | `extern "C" fn` sin `unsafe` y `copy_nonoverlapping` en `moev_copy` | **`iter-56e`** |
| `FC-13` | `moev-core/src/merkle.rs:123-160` | `MerkleProof::verify` sin validación posicional (`idx < n`, `is_left`) | **`iter-56e`** |
| `FC-14` | `moev-core/src/credit.rs:569-607` | `Ewma::decaer` sin `/ 2` + bucle `O(dt/hl)` DoS | **CERRADO en `iter-56b`** (`0ac7454`) |
| `FC-15` | `moev-core/src/credit.rs` (`iter-56b`) | `node_id` duplicado en bonus + `rho == 0` fail-open | **CERRADO en `iter-56b`** (`0ac7454`); `CreditEntry` v2 `ADR-023` cubierto por `ClusterReceipt`/`CLCR1` en **`iter-56c`** |
| `FE-01` | `moev-gateway/src/routes.rs`, `receipts.rs` | TOCTOU en `is_log_capped()` cobra antes de `try_issue()` | **`iter-56e`** |
| `FE-02` | `moev-gateway/src/routes.rs` | `HoldGuard` reembolsa al desconectar mientras `ureq` sigue activo | **`iter-56e`** (mover `hold_guard` a `spawn_blocking` / cancelar HTTP en `iter-57` con `reqwest`) |
| `FE-03` | `moev/scripts/soak_cluster.py` | No fija `health["receipt_pubkey"]` ni bloquea redirects Bearer | **`iter-56e`** |
| `FE-04` | `moev/scripts/smoke-*.sh` | `gw.out` con key en disco y `-H` en argv de `curl` | **`iter-56e`** |
| `FE-05` | `moev-agent/src/{actions,rules}.rs` | Falta `#[serde(deny_unknown_fields)]` (typos silenciosos) | **`iter-56e`** |
| `FE-06` | `moev/scripts/nftables-moev.sh` | `flush ruleset` global destructivo y vars sin usar | **`iter-56e`** |
| `FE-07` | `.github/workflows/ci-raiz.yml` | Actions sin pin SHA + falta `persist-credentials: false` | **`iter-56e`** (`persist-credentials: false`, timeouts, concurrency, `if: always()`) + SHA-pinning cuando se revise Dependabot #1/#2 |
| `FE-08` | `moev/scripts/moev:77,127` | Doble `shift 2` descarta flags CLI | **`iter-56e`** |

### P2 / P3 seleccionados para cierre inmediato (`iter-56e`) vs backlog (`iter-57+`)

- **En `iter-56e` (fixes seguros, quirúrgicos y de alto impacto)**:
  - `FC-16` (`bucket_of` bits invertidos), `FC-21` (`epoch_seq` sin `HashSet` redundante, `erasure` `checked_add`, `fair` `w > 0`), `FE-11` (`index_by_id` hasta `MAX_TRANSPARENCY_LEAVES`), `FE-13` (`auth.rs` index antes de delete), `FE-14` (`backend.rs` `.redirects(0)`, EOF prematuro, línea acotada), `FE-15` (`stream_sem` en `AppState`), `FE-16` (`backend_url` sin userinfo/query/fragment), `FE-20` (firewall para todos los puertos únicos, `HOST_RE` sin `-`, rechazar `169.254.169.254`, validar rangos), `FE-24` (`timeout-minutes`, `concurrency`, `if: always()`, `dependabot.yml` `cooldown` + `groups`), `FE-25` (`audit_line` con `serde_json` + `key_id_of`), `FE-27` (`strip_bearer` case-insensitive RFC 9110), `FE-30` (quitar `nota_honesta_2` obsoleta y `t4a_clone.log` suelto si no está pineado).
- **En `iter-57+` (cambios mayores o dependientes de hardware/protocolo)**:
  - `ADR-024`: clases `HardwareClass::GPU_T4/L4/A100` calibradas en Colab Pro GPU (`-ngl`), `moev-ffi` ABI con `bindgen`/C `static_assert`, `Qwen3-30B-A3B` RPC GPU.
  - `FC-10` (firma Ed25519 compartida con firmware ESP32), `FE-10` (file lock `.moevlog` + índice en disco), `FE-12` (DACL Windows + `zeroize`), `FE-17` (UI `moev-desktop` errores persistentes + shutdown limpio + config TOML), `FE-18` (`moev-node` per-token p95 real), `FE-19` (`moev-agent` presupuesto/backoff por acción), `FE-21..FE-23` (paridad `.ps1`/`.sh` y trap `release.sh`), `FE-24` (SHA-pinning + `cargo-audit`/`gitleaks`/Node 24).
  - Transparencia persistente (`N1`: replay `kind = 0` + STH monotónico) y spot-check verifier (`H-05`).

---

## 3. Plan de ejecución secuencial y puertas de verificación

1. **`iter-56c` (Fase D, PR #14)**: `SessionLog kind = 3` (`CLCR1`), `ShardReceipt` + `ClusterReceipt` Merkle RFC 6962, Opción A entera `scaled_coord_bonus_mille(N)`, cabecera `X-Cluster-Id`, aclaración `15.552` vs `15.732` en `ADR-023`, 7+ tests adversariales.
2. **`iter-56e` (endurecimiento post-auditoría, PR #15)**: mutaciones P0/P1/P2 listadas arriba + tests negativos dedicados + `fmt`/`clippy`/`ci-debug`/`release`/`miri`/`aarch64`/`windows-msvc` 5/5 verde.
3. **`iter-56d` (Fases E + F, PR #16)**: prueba real `2 workers ggml-rpc-server + llama-server --rpc --split-mode layer + moev-gateway` con `X-Cluster-Id` y `SessionLog kind = 3` (**declarando honestamente loopback TCP en un único host físico**), tabla single-node vs 2-worker cluster, `docs/ITER56_CLUSTER_EVIDENCE.md`, pin **`pins/ITER56_CLUSTER_PROOF.sha256` (#17 en `ci-raiz.yml`)**, actualización de `ROTACION_FRACTAL.md`, `LEDGER.md`, `AUDIT_ITER56.md`, `SECURITY.md` y READMEs, batería completa y entrega final.

## 4. Cierre de seguimiento (`iter-59`–`iter-62`)

- **PR #24 (`iter-59a`, `b82dcf4`)**: cerró `FC-01..FC-05` (`ADR-022`: `SafeNode`, quórum `2f+1` TC, enlace de `high_qc`, `FUTURE_HEIGHT_WINDOW`, caos 30 % bizantino `n=13, f=4`), `cluster.rs` `checked_add` + claves pineadas, `moev-handoff` `verify_strict` (`FC-06`), `moev-node` alineación `KIND_*` + `for_class`.
- **PR #25 (`iter-59b`, `3d22f8d`)**: cerró `FE-01`, `FE-02`, `FE-04`, `FE-15`, `FE-25`, `FE-30`, `/metrics` OpenMetrics `0.0.4`, bloqueo IMDS `169.254.0.0/16` en `config.rs` y `join-rpc-worker.{sh,ps1}`, endurecimiento `moev-core`/`moev-prefill`/`moev-ffi`/`moev-agent`/`moev-desktop` (`zeroize`, `oneshot`).
- **PR #26 (`iter-60`, `1cde376`)**: auditoría adaptativa `moev-core::audit` (`S-15/18/28/29/31`), `SessionLog kind = 4` (`AUDV1`) y endpoints `/v1/audit/{status,challenge,verdict}`.
- **PR #27 (`iter-61`, `8021f16`)**: `ADR-025` (`privacy.rs`, `TierA` fail-closed), planificador on-path + `RD4` (`planner.rs`), beta corregida de prefill multi-llamada (`MULTI_CALL_PREFILL.md`), `MATH_ONPATH.md` y `scripts/calc_onpath.py`.
- **PR #28 (`iter-62`)**: `INFORME-B9.md`, `calc_onpath.py` + `shellcheck` + `cargo audit` en CI, `gpu_en_comite.rs` con `new_for_class`, smoke local `OLMoE-1B` (pin #20) y sincronización documental.
