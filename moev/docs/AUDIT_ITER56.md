# Acta de auditoría — `iter-56` (Unificación motor + economía `ADR-023`, endurecimiento post-auditoría y evidencia RPC `2w`)

- **Fecha**: 2026-12-23
- **Ramas / PRs**:
  - `iter-56a` (PR [#12](https://github.com/Forja-orca/MoEV-V2/pull/12), mergeado `8a0bb95`, CI `51196734434` 5/5 `success`): diagnóstico epistémico + `ADR-023` + `S-60..S-63`.
  - `iter-56b` (PR [#13](https://github.com/Forja-orca/MoEV-V2/pull/13), mergeado `0ac7454`, CI `51199284671` 5/5 `success`): `credit.rs` (`RH`, `HardwareClass`, `Rol::Coordinator`, `FC-14`/`FC-15`), hooks `/health` y validación en gateway.
  - `iter-56c` (PR [#14](https://github.com/Forja-orca/MoEV-V2/pull/14), mergeado `100397f`, CI `51209155472` 5/5 `success`): `SessionLog kind = 3` (`CLCR1`), `ShardReceipt` + `ClusterReceipt` Merkle RFC 6962, Opción A entera `scaled_coord_bonus_mille(N)`, cabecera `X-Cluster-Id`, aclaración `15.552` vs `15.732`, optimización `#[cfg(not(miri))]` para loops 8–24 nodos.
  - `iter-56e` (PR [#15](https://github.com/Forja-orca/MoEV-V2/pull/15), mergeado `6487036`, CI `51212643046` 5/5 `success`, Miri `12m26s` 0 UB): endurecimiento integral derivado de [`AUDIT_FULL_WORKFLOW_ITER56.md`](AUDIT_FULL_WORKFLOW_ITER56.md) (`FC-06..21`, `FE-03..27`, `GATEWAY_VERSION = "iter-56e-hardened"`, `miri` `timeout-minutes: 25`).
  - `iter-56d` (PR #16): evidencia real *single-node* vs 2 workers RPC loopback en `gpt-oss-20b` y `qwen3-30b-a3b`, pin #17 (`ITER56_CLUSTER_PROOF.sha256`), hallazgo PE MSVC `/STACK:16777216`, y sincronización documental (`ROTACION_FRACTAL.md`, `LAN_WAN_RPC_GUIDE.md`, `LEDGER.md`, `SECURITY.md`, READMEs).

## 1. Cambios clave verificados

| Componente | Resultado | Evidencia |
| --- | --- | --- |
| Diagnóstico + `ADR-023` | Sesgo `133,95×` Prefill/Decode → paridad `1:1` bruto (`0,95 h/h` neto), `BASE_MCU_PER_RH = 14.400`, `τ_total = 5 %`, cero inflación | [`ITER56_DIAGNOSTICO.md`](ITER56_DIAGNOSTICO.md), [`ADR-023-fair-cluster-economics.md`](ADR-023-fair-cluster-economics.md) |
| Bonus coordinador Opción A | Entero `isqrt`: `N=2→75‰`, `N=4→106‰`, `N=8→150‰` (`15.552 mCU`), `N=16→212‰` (`16.440 mCU`), cap `250‰` | `crates/moev-core/src/{credit,cluster}.rs`, PR #14 CI `51209155472` |
| Endurecimiento post-auditoría (`iter-56e`) | `verify_strict` en `core`/`consensus`/`dht`; `MerkleProof` posicional; `frame.rs` 16 MiB + LEB128 ≤ 10 B; `cabi.rs` `unsafe` + `ptr::copy`; `dht` `bucket_of` + cap ASN; `agent` `deny_unknown_fields`; `gateway` `audit.rs` JSON, `auth.rs` order + Bearer CI, `receipts.rs` `index_by_id`, `backend.rs` `.redirects(0)` + SSE 1 MiB, `config.rs` URL; scripts `nftables`/`moev`/`cluster_llama_rpc`/`soak_cluster`; `ci-raiz.yml`/`dependabot.yml` | PR #15, `task-2345` (`80` suites / `442` passed / `0` failed), `task-2383` (`86/86` gateway release) |
| Clúster real 2w RPC loopback | `gpt-oss-20b`: `PM` coord `10.120,7 → 318,1 MB` (`−96,9 %`), `eval 3,71 tok/s`; `qwen3-30b-a3b`: `PM` coord `13.969,0 → 271,4 MB` (`−98,1 %`), `eval 5,12 tok/s`, `6/6` `CLCR1` con conservación exacta | [`ITER56_CLUSTER_EVIDENCE.md`](ITER56_CLUSTER_EVIDENCE.md), `pins/ITER56_CLUSTER_PROOF.sha256` (#17) |
| Bug MSVC Windows descubierto | `qwen3-rpc-2w` (`48` capas, `3033` nodos) causa `0xC00000FD` en `SizeOfStackReserve = 1 MiB`; resuelto con `16 MiB` en copia temporal (`/STACK:16777216`) | [`ITER56_CLUSTER_EVIDENCE.md`](ITER56_CLUSTER_EVIDENCE.md) §2, [`LAN_WAN_RPC_GUIDE.md`](LAN_WAN_RPC_GUIDE.md) |

## 2. Límites honestos declarados y hoja de ruta abierta

- **Multi-máquina físico real LAN/WAN** (B-9): no verificado aún en 2+ PCs físicos; pruebas locales sobre TCP loopback en 1 host Windows.
- **Shards remotos firmados**: `ClusterCreditRecord.shards_merkle_root` es `[0; 32]` en el gateway hasta integrar firma Ed25519 por worker sobre el transporte RPC.
- **Persistencia del log de transparencia (`N1`)**: sigue volátil en memoria (`log_persisted = false`); previsto para `iter-57`.
- **Consenso `ADR-022` (`FC-01..FC-05`)**: cambio de formato de cable (`view_bytes`/`vote_bytes` con `high_qc`/`view`, quórum TC `2f+1`, `SafeNode` sobre `self.locked`, `FUTURE_HEIGHT_WINDOW`) reservado para `iter-55d`/`iter-57`.
- **Clases GPU (`ADR-024`)**: Google Colab Pro está conectado en CPU-only (`2 vCPU Xeon`, `12 GiB RAM`); al cambiar a runtime GPU (`T4`/`L4`/`A100`) se calibrará `ρ_ref` GPU y `-ngl` en `moev-ffi`.
- **Otros pendientes**: `FC-10` (firma Ed25519 compartida con ESP32), `FC-11` (`bindgen`/ABI `static_assert`), `FE-04` (pipes fd en smokes), `FE-10`/`FE-12`/`FE-17..23`, SHA-pinning Actions y revisión Dependabot #1–#7, soak 24 h, TPM2/SEV/TDX hardware, spot-check verifier (`H-05`), `qwen3-235b-a22b` y `Qwen/Qwen4-35B-A3B`.
