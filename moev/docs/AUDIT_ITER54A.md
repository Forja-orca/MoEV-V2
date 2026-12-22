# Auditoría y correcciones críticas — iter-54a (2026-12-22): 5 P1 críticos

Rama `iter-54a` (PR contra `main`, protegida con `enforce_admins: true`). Cierra los **5 P1 críticos** de la relectura con ojos nuevos y las líneas `"pendiente"` que quedaron en `AUDIT_ITER53.md` y `LEDGER.md`.

## 1. Los 5 fixes P1 críticos

| # | Archivo(s) | Bug corregido | Fix aplicado | Test adversarial nuevo |
| --- | --- | --- | --- | --- |
| 1 | `crates/moev-gateway/src/receipts.rs`, `routes.rs` | `ReceiptSigner::generate()` ignoraba el error de `getrandom` (`seed = 0`); `canonical_bytes()` concatenaba `prompt_hash_hex` y `completion_merkle_root_hex` sin delimitador; `verify()` usaba `vk.verify` y aceptaba hex en mayúsculas; `get_receipt` escaneaba el ledger con IDs arbitrarios y sin re-verificar firma. | `getrandom(...).expect(...)` fail-closed; prefijos de longitud `u32 LE` en `prompt_hash_hex` y `completion_merkle_root_hex`; `vk.verify_strict(...)` + hex estricto minúsculo de 32/64 B; `is_valid_receipt_id` (`rcpt-<hex>`) + `.filter(SignedReceipt::verify)` en fallback de ledger. | `canonical_bytes_delimita_hashes_y_rechaza_hex_mayusculas`, `m8b_minimo_1_mcu_rechazo_saldo_cero_y_receipt_id_invalido` (`404`). |
| 2 | `crates/moev-core/src/merkle.rs` | Hojas y nodos internos sin separación de dominio (ataque de segunda preimagen: hoja de 64 B `L\|\|R` == nodo interno); `tree_from_leaf_hashes` no validaba `leaves.len() == usize::from(n_leaves)`. | Separación **RFC 6962 §2.1**: `H(0x00 \|\| hoja)` y `H(0x01 \|\| izq \|\| der)`; validación `leaves.len() != usize::from(n_leaves)`. *(El log de transparencia append-only completo `H-04` con pruebas de consistencia y endpoint HTTP entra en `iter-55`.)* | `rfc6962_separacion_dominio_bloquea_segunda_preimagen_y_valida_n_leaves`. |
| 3 | `crates/moev-consensus/src/lib.rs` | `apply_view_change` aceptaba `new_view = u64::MAX` de una sola réplica (DoS de vista permanente); `on_vote` aceptaba votos de alturas `<= committed_height`; doc stale de línea 428 (`one-chain`). | `FUTURE_VIEW_WINDOW = 50` + `ConsensusError::FutureView`; `on_vote` rechaza `height <= committed_height` cuando `committed_height > 0`; doc alineado con `TwoChain` (`ADR-021`). | `apply_view_change_rechaza_salto_futuro_y_on_vote_rechaza_altura_comprometida`. |
| 4 | `crates/moev-gateway/src/routes.rs` | `1–2` tokens en `M8B` (`tiny`/`olmoe-7b`) truncaban a `0 mCU`, permitiendo inferencia con `saldo_milli == 0`. | Helper `billable_milli(tokens, class)`: mantiene intacta la fórmula entera `moev_core::credit::cu_consumido_milli`, aplicando mínimo `1 mCU` cuando `tokens > 0` (`saldo == 0` → `429 insufficient_quota` antes de llamar al backend). | `m8b_minimo_1_mcu_rechazo_saldo_cero_y_receipt_id_invalido` (`1 mCU` y `429`). |
| 5 | `crates/moev-core/src/storage.rs` | `SessionLog::append()` emitía 3 `write_all` separados sin rollback: disco lleno parcial dejaba un registro partido a mitad de archivo. | Frame único `[len u32][crc32 u32][kind u8][payload]` en un buffer, un solo `write_all` + `sync_all`, y rollback (`set_len(old_len)` + `sync_all`) en error. | `append_frame_unico_layout_y_reapertura`. |

## 2. Verificación real

- **Gates locales**:
  - `evidence/iter54a-workspace-gates.log`: `TEST_CIDEBUG=0` (**69 suites, 311 passed, 0 failed, 2 ignored**), `TEST_RELEASE_CORE=0` (**45 suites, 253 passed, 0 failed, 0 ignored**), `BUILD_GW=0`, `PHYS=0` (`VERIFY_PHYSICS_PASS`), `SIM=0` (`RPC_NET_SIM_ASSERT_PASS`), `PINS_OK=11/11`.
  - Tras añadir backticks a `` `DoS` `` en `moev-consensus/src/lib.rs:35`: `cargo +1.100.1 fmt --all --check` → **`FMT=0`**, `cargo +1.100.1 clippy --workspace --all-targets --locked -- -D warnings -W clippy::pedantic -W clippy::nursery` → **`CLIPPY=0`**.
- **Smoke real aislado `OLMoE-1B-7B-0924-Instruct`** (`127.0.0.1:8090/8091`, [`evidence/iter54a-olmoe-gateway-real.log`](../evidence/iter54a-olmoe-gateway-real.log), `SHA-256 3a5f3c104e504d72316db4f5f001674eba25c536be477313be77b5b56fa68c27`, pin `pins/ITER54A_OLMOE_GATEWAY_PROOF.sha256` cableado como pin #12 en `ci-raiz.yml`):
  - `olmo_render_equals_apply_template=1`, `401` sin auth / `200` con auth.
  - No-stream: 36 tok → `14 mCU`; SSE: **32 tok → `12 mCU`**; multi-turno «Four.»: **3 tok → `1 mCU`**; saldo final `999999973` exacto (`1000000000 - 14 - 12 - 1`).
  - `key_leak_check_sk_moev_occurrences=0`, `CR=0`, `SMOKE_OLMOE_GATEWAY_OK`.
  - *(Nota honesta: `GATEWAY_VERSION` permanece `"iter-52-rc-hardened"` en este PR quirúrgico; se incrementa en `iter-54b`.)*

## 3. Pendiente (`iter-54b` e `iter-55`)

- **`iter-54b` (siguiente PR)**: `harmony.rs` (`rfind` último `<|` + frontera `<|end|>`/`<|start|>`/`<|return|>`), `routes.rs`/`backend.rs` (hold guard + `try_acquire_owned` ordering, `authorize` middleware, `spawn_blocking`, `raw_text` fallback + `pending_usage` en disconnect SSE), `scripts/` (`is_unspecified`/`is_multicast`/`is_reserved`, `shlex.quote`, `--rpc` con túnel SSH, `soak_cluster.py`), `moev-desktop` (keygen solo si vacío) y fixes P2 (`auth.rs`, `ratelimit.rs`, `moev-agent`, `moev-node`).
- **`iter-55`**: `H-04` completo (log RFC 6962 con pruebas de inclusión/consistencia + endpoint HTTP), `H-05` (spot-check verifier con beacon) y `ADR-022` (voto por vista con QC/lock + `high_qc` ligado a firma `view_bytes`).
