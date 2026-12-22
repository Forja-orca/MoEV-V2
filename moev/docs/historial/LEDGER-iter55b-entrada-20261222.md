# LEDGER — iter-55b (2026-12-22): `H-04` log de transparencia RFC 6962 completo

- **PR**: rama `iter-55b` → `main` (`enforce_admins: true`, **no mergear sin CI 5/5 + revisión**). Detalle en [`docs/AUDIT_ITER55B.md`](../AUDIT_ITER55B.md).
- **Cambios**:
  1. `moev-core/src/transparency.rs` + `lib.rs`: `MTH` RFC 6962 §2.1 (`0x00`/`0x01`, `empty_root`, `k < n - k`), frontera binaria `peaks` (`O(1)` amortizado / `O(log n)` `root()`), `InclusionProof`, `ConsistencyProof`, `SignedTreeHead` (`MOEV-CT-STH-1`, `verify_strict`).
  2. `moev-gateway/src/{receipts,routes,lib}.rs`: `MAX_TRANSPARENCY_LEAVES = 65_536`, `log_persisted = false`, `log_capped`, `checkpoint` atómico en `/consistency`, anti-colisión `receipt_id`, `OpenAiQuery<T>`, `spawn_blocking`, endpoints `GET /v1/receipts/{id}/proof`, `GET /v1/transparency/checkpoint` y `GET /v1/transparency/consistency`, `GATEWAY_VERSION = "iter-55b-transparency"`.
  3. Re-auditoría `Core Protocol Auditor` (`3896b9b0-195c-4ce9-bbe4-e0592019158a`) incorporada (0 hallazgos P0).
- **Evidencia**:
  - `evidence/iter55b-workspace-gates.log` (`67303 B`, `CR=0`, `LEAKS=0`): `FMT=0`, `CLIPPY_RERUN=0`, `69` suites / `323` passed `ci-debug`, `45` suites / `265` passed `release`, `PHYS=0`, `SIM=0`.
  - `evidence/iter55b-olmoe-transparency-real.log` (`SHA-256 b4ec1fc5…b8f2`, pin #15 `pins/ITER55B_OLMOE_TRANSPARENCY_PROOF.sha256` cableado en `ci-raiz.yml`): `tree_size = 0 → 3`, `proof[0..2]`, `consistency_1_3`, `401` sin auth, `400` OpenAI JSON en query inválida, `SMOKE_ITER55B_OLMOE_TRANSPARENCY_OK`.
