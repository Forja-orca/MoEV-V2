# Log de transparencia RFC 6962 — guía de verificación (`H-04`)

Este documento resume el contrato operativo de `moev-core::transparency` y de los endpoints HTTP de `moev-gateway` (`RFC-6962-BLAKE3`, introducidos en `iter-55b` y endurecidos en `iter-55a`).

## 1. Cómo verificar un receipt (3 pasos independientes — **N2**)

La preimagen de hoja es `BLAKE3(0x00 || receipt.canonical_bytes())`, que **excluye `pubkey_hex` y `sig_hex`**. Por tanto, la prueba de inclusión por sí sola NO cubre la firma Ed25519 del receipt. Un auditor externo DEBE ejecutar los 3 pasos por separado:

1. **Firma del receipt**: fijar la clave pública esperada (`pubkey_hex`) desde una fuente externa confiable (p. ej. `/health` de un nodo confiable o configuración pineada — **N3**), validar que `receipt.pubkey_hex == pinned_pubkey_hex` y verificar la firma Ed25519 estricta (`verify_strict`) sobre `receipt.canonical_bytes()`.
2. **Prueba de inclusión (`GET /v1/receipts/{id}/proof[?tree_size=N]`)**: recomputar `leaf_hash = BLAKE3(0x00 || receipt.canonical_bytes())` y verificar `audit_path` con `InclusionProof::verify_leaf_hash` contra `root_hash_hex` para `(leaf_index, tree_size)`.
3. **Checkpoint firmado (`SignedTreeHead`, `GET /v1/transparency/checkpoint`)**: verificar que `checkpoint.pubkey_hex == pinned_pubkey_hex`, `checkpoint.spec == "RFC-6962-BLAKE3"`, firma Ed25519 estricta sobre `MOEV-CT-STH-1 || tree_size_le || root_hash || ts_secs_le`, y que `checkpoint.tree_size` sea no decreciente respecto al último STH observado. Si se pidió un `tree_size` histórico (`N < checkpoint.tree_size`), enlazar `root_hash_hex` con `checkpoint.root_hash_hex` mediante `GET /v1/transparency/consistency?first=N&second=<checkpoint.tree_size>`.

> **Aviso sobre `pubkey_hex` embebida (N3):** `SignedCheckpoint::verify()` y `SignedReceipt::verify()` comprueban la firma contra el campo `pubkey_hex` incluido dentro del propio JSON. Si el cliente no fija `pubkey_hex` fuera del JSON, un servidor comprometido podría firmar con su propia clave.

## 2. Garantías operativas actuales (`iter-66`–`iter-69`)

- **Tope `MAX_TRANSPARENCY_LEAVES = 65_536` (`2 MiB` de hashes de hoja) — fail-closed (P1):** al alcanzar el tope, `ReceiptSigner::try_issue()` rechaza nuevos receipts y `/v1/chat/completions` + `/message` devuelven `503` antes de reservar cuota (o cierran el stream con error), garantizando que todo receipt emitido está incluido en el log. `checkpoint.log_capped` expone este estado.
- **Consultas históricas `?tree_size=N` (P2):** `GET /v1/receipts/{id}/proof?tree_size=N` acepta cualquier `N` histórico con `leaf_index < N <= tree_size_actual`, permitiendo auditar contra un STH anterior siguiendo el patrón estándar RFC 6962.
- **Persistencia en `.moevlog` + marca alta externa `.hwm` (`R-28`, `iter-66`):** con `quota.mode = "session-log"`, las hojas (`CTLF1`, `kind = 5`) y los checkpoints firmados (`CTSH1`, `kind = 6`) se persisten de forma append-only con lock exclusivo (`<log>.lock`) y se rehidratan al arranque verificando la marca alta monotónica en `<log>.hwm` (`log_persisted: true` en `/checkpoint` y `transparency_log_persisted: true` en `/health`). Sin almacenamiento persistente (p. ej. modo memoria), `log_persisted` informa honestamente `false`.
- **Autenticación `auth_mw` (N4):** los 3 endpoints de transparencia exigen `Authorization: Bearer <key>` para alinearse con el uso local/loopback del operador. Si el gateway se expone en el futuro más allá de loopback, conviene pasarlos a lectura pública con *rate limit* para auditoría abierta.
