# LEDGER — iter-52 (2026-12-22): cierre P1–P4 + F-51-07 (`OpenAiJson`, `413` 2 MiB, promoción LRU Kademlia), archivo de `ci.yml` legado y portada científica

## Qué se cerró

1. **Respuestas y cierres P1–P4** — detalle completo en [`docs/AUDIT_ITER52.md`](../AUDIT_ITER52.md):
   - **P1**: `moev/.github/workflows/ci.yml` archivado en `docs/historial/ci-legacy-moev-subdir.yml.txt` (`14.093 B`, LF, 0 CR) y eliminado el workflow duplicado que no corría.
   - **P2**: declarado explícitamente en `ci-raiz.yml` y READMEs que `linux-aarch64` verifica `selftest` musl + canonicidad `Q5_RECEIPT_FINAL` (`ADR-014`), **no** la suite completa en aarch64.
   - **P3**: aclarado que `last_seen`/`touch`/`insert_lru`/`replacements` ya existían desde `iter-50` (`1bc1c13`); nunca se revirtieron.
   - **P4 (`F-51-07`)**: implementado completo en `iter-52`:
     - `OpenAiJson<T>` + `DefaultBodyLimit::max(MAX_HTTP_BODY_BYTES)` (`2 MiB`, RFC 9110 `413` / OWASP API4:2023) en `moev-gateway/src/routes.rs` (ambos endpoints `/v1/chat/completions` y `/message`).
     - `evict_and_promote` + `insert_admitted_lru` en `moev-dht/src/lib.rs` (Kademlia §2.2 / S/Kademlia completo).
     - Limpieza de texto stale F3 en `moev-gateway/src/error.rs` y versión `iter-52-rc-hardened`.
2. **Nueva portada científica/técnica**: `moev/docs/moev-hero.png` (`1344×756` PNG, `1.282.362 B`), render fotográfico de mesa óptica con matriz dispersa de cuarzo borosilicato y módulos hardware modestos reales enlazados por fibra óptica (sin texto, sin estilo dibujo).
3. **Verificación completa en verde** (aislada en `D:/cargo-target/moev-iter48`, demo viva `8080/8087` intacta):
   - `evidence/iter52-workspace-gates.log` (`59.894 B`, LF, 0 CR, 0 fugas): `FMT_EXIT=0`, `FMT_CHECK_EXIT=0`, `CLIPPY_EXIT=0`, `TEST_CIDEBUG_EXIT=0` (**69 suites, 304 passed, 0 failed, 2 ignored**), `TEST_RELEASE_CORE_EXIT=0` (**45 suites, 246 passed, 0 failed, 0 ignored**), `BUILD_GW_RELEASE_EXIT=0`, `PHYSICS_EXIT=0`, `RPC_SIM_EXIT=0`, `PINS_EXIT=0` (`10/10` previos; `11/11` tras añadir `ITER52_GATEWAY_HARDENING_PROOF.sha256` a `ci-raiz.yml`).
   - `evidence/iter52-gateway-hardening-real.log` (`SHA-256 788e4a70…29a`, pin `pins/ITER52_GATEWAY_HARDENING_PROOF.sha256`): `401`, `400` OpenAI JSON, `415` OpenAI JSON, `413` OpenAI JSON (`2 MiB + 64 B`) en vivo en `127.0.0.1:8093`, `SMOKE_ITER52_GATEWAY_HARDENING_OK`.

## Límites honestos

- `linux-aarch64` no ejecuta la suite completa de tests; `windows-msvc`/`android`/`miri`/`fuzz` no corren en `ci-raiz.yml`.
- Siguen abiertos fuera de este host: 2+ máquinas físicas LAN/WAN, soak real 24 h, TPM2/SEV/TDX reales, `prima.cpp`, `qwen3-235b-a22b` / `Qwen/Qwen4-35B-A3B`.
- **Q6** sigue pendiente de decisión explícita del operador (`Forja-orca/MoEV` público no se ha tocado).
