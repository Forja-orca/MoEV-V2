## Iteración 42 — 2026-12-21 (arqueología, reconciliación V2+iter41, fixes BFT/Cauchy/física, catálogo 3+1 MoE Apache-2.0, nueva hero PNG)

### 1. Reconciliación y arqueología recuperada
- Base única SHA-1 en `Forja-orca/MoEV-V2` (CI funcional en `ci-raiz.yml`), fusionando el árbol completo de `moev-iter41-completo-20261220.zip` (11 crates: B8 `SessionLogQuota` + B13 SSE + `moev-desktop` F2 ViewModels/modal/banner) y conservando `PROVENANCIA.md`, `iter35/iter35-paquete-MANIFEST-V2.sha256` y `archive/old-moev-banner.jpeg`.
- Artefactos recuperados de `ultima_recuperacion_del_original/` y `D:\moev-prueba-20261213\`:
  - `docs/HANDOFF_CONTRACT.md`: restaurada **`§8.1`** (ventana MBB W=2 s), con nota de reconciliación iter-33/35 (`T_VERIF_REF_S=0.01`, `H=1.06`, `W_min=1.51`, `μ_B ≥ λ`).
  - `review/v12/review-v12-MANIFEST.sha256`: restaurado manifiesto canónico (56.975 B, 553 líneas).
  - `evidence/real-win-s1-20261213.log`: log real de ejecución en Windows Xeon E5-2680 v4 + `llama.cpp` `7de1119fa` + `Qwen2.5-0.5B-Instruct Q2_K` (`INTEGRATION_OK ... BIT_A_BIT_PASS`).
  - Eliminados 2 sidecars `.sha256` duplicados en raíz y 85 descargas `(N)` byte-idénticas en `ultima_recuperacion_del_original/`.
  - Retirado `moev/docs/moev-banner.png` (JPEG renombrado a PNG) y los ficheros antiguos `screens.rs/state.rs/widgets.rs` de `moev-desktop`.

### 2. Bugs reales corregidos (código + tests adversariales)
1. **`moev-consensus/src/lib.rs` (liveness bizantina + ancestry)**:
   - `pending` pasó de `BTreeMap<u64, Vec<Vote>>` a `BTreeMap<(u64, [u8; HASH_LEN]), Vec<Vote>>`. Un único voto bizantino firmado por un fork ya NO puede paralizar la formación del QC honesto en la altura `h`.
   - `on_proposal` ahora camina ancestros cuando `parent.height > qc.height` para verificar que el bloque certificado `high_qc.block` está en la cadena.
   - Nuevos tests: `byzantine_single_fork_vote_does_not_stall_liveness` y `proposal_descendant_of_fork_above_high_qc_rejected`.
2. **`moev-core/src/rotation/erasure.rs` (Cauchy GF(2⁸))**:
   - Corregido typo `let y = (k + j) as u8;` → `let y = (r + j) as u8;` (disjunto de `x ∈ {0..r-1}` para todo `k + r ≤ 255` sin wrap `u8`).
   - Añadido `assert_ne!(a, 0)` en `gf_inv` y eliminados los límites artificiales `k ≤ 128` / `r ≤ k` que bloqueaban `RS(30,10)`.
   - Nuevos tests: `rs_30_10_sobrevive_20_perdidas` y validación de `RS(30,10)` en `rotation_adversarial::erasure_code_bounds`.
3. **`moev-relay/Cargo.toml`**: movido `serde_json.workspace = true` de `[dependencies]` a `[dev-dependencies]` (usado solo en tests de integración; elimina warning de manifiesto).
4. **Física, matemáticas y docs**:
   - `docs/PREFILL_LIMITS.md §1`: corregido error de **8× (MB/s vs Mbps)** en transferencia single-link (`bytes × 8 / bps`).
   - `docs/PREFILL_BENCHMARKS.md`: separada columna throughput de cómputo (`L/wall`) de throughput efectivo (`L/TTFT`).
   - `docs/ROTACION_FRACTAL.md`: actualizados valores stale iter-32 → iter-33/35/42 (`10.600`, `T_VERIF_REF_S=0.01`, `H=1.06`, `W_min=1.51`, `μ_B ≥ λ`, `RS(30,10)`) y aclarada cota M/M/1 vs M/G/1 Kingman (`CV²=0.75`).
   - `scripts/scaling_model.py`: alineado `H` secuencial a `7·RTT` (= `mbb.rs`).
   - `scripts/verify_physics.py`: verificador determinista nuevo (`VERIFY_PHYSICS_PASS`).

### 3. Catálogo real de modelos MoE Apache-2.0 + orquestador RPC seguro
- `config/models.toml` + `docs/OPEN_MOE_MODELS.md`: 3 modelos MoE principales Apache-2.0 (`olmoe-7b`, `gpt-oss-20b`, `qwen3-30b-a3b`) + tier federado (`qwen3-235b-a22b`) + smoke-test pineado (`qwen2.5-0.5b-q2_k`).
- `moev-gateway/src/config.rs`: `ModelClass::from_name` ahora resuelve tanto alias heredados (`tiny`/`standard`/`high`) como los IDs reales Apache-2.0 (test `catalogo_moe_apache2_resuelve_alias_y_ids_reales`).
- `scripts/cluster_llama_rpc.py`: generador seguro de clústeres `llama.cpp` `GGML_RPC=ON` (fail-closed: rechaza IPs públicas sin `--allow-public-insecure`).
- `docs/RESEARCH_SYNTHESIS.md`: síntesis de literatura frontera (prima.cpp, Petals, Parallax, DistServe, Ring Attention, SplitZip, KIVI, DASD, HotStuff/HotStuff-2, DRR, Power of Two Choices, Cauchy RS, Kademlia).

### 4. Nueva imagen hero
- `moev/docs/moev-hero.png` (PNG real verificado por magic bytes `89504e470d0a1a0a`, 1344×756, 1,46 MB): realismo digital + dibujo técnico + estética fan-art de hardware reciclado conectado en red. Referenciada en `README.md`, `moev/README.md` y `moev/README.es.md`.

### 5. Cierre de verificación (recuperación tras corte del agente anterior, 2026-12-22 local)
- `cargo +1.100.1 fmt --all -- --check` → `FMT_EXIT=0`.
- `cargo +1.100.1 clippy --workspace --all-targets --locked -- -D warnings -W clippy::pedantic -W clippy::nursery` → `CLIPPY_EXIT=0` (`evidence/iter42-clippy-rerun.log`). Se corrigieron los avisos pendientes en `moev-gateway` (`error.rs` brazos idénticos, `routes.rs` `&ChatRequest`) y `moev-desktop` (`const fn`, backticks de doc, clone redundante) más `gateway_tests.rs`.
- `cargo +1.100.1 test --locked --workspace --profile ci-debug --no-fail-fast` → `TEST_CIDEBUG_EXIT=0`, todos los crates en verde (`evidence/iter42-fmt-clippy-cidebug.log`).
- Re-tests dirigidos tras los arreglos de estilo: `moev-gateway` (26) + `moev-desktop` (8) → `TARGETED_EXIT=0` (`evidence/iter42-targeted-tests.log`).
- **Prueba real llama.cpp repetida en silicio** (`MOEV_LLAMA_BUILD=D:/moev-prueba-20261213/win/llama.cpp/build-static`, `MOEV_GGUF=qwen2.5-0.5b-instruct-q2_k.gguf`, `--release --features llama`): `INTEGRATION_OK qwen=real pasos=6 cargas=2 tokenizacion=OK prefill=OK nodo_reproduce=OK decode_greedy=OK cadenas=OK BIT_A_BIT_PASS`, `CROSS_DIGEST receipts=24 bytes=4632 digest=58fbefc047213b3d84f5ab1eb5e33b029cc0d96a169dc0668b1464c6b1455397` — **idéntico al digest del 2026-12-13** (`evidence/real-win-s1-20261213.log`), confirmando determinismo reproducible entre ejecuciones (`evidence/iter42-real-llama-win.log`, `LLAMA_TEST_EXIT=0`).
- README raíz y `moev/README(.es).md` actualizados a 11 crates / iter-42 y referencias de evidencia reales; eliminado duplicado byte-idéntico `MEMORIA_SESIONES.md` de la raíz (canónico en `moev/docs/MEMORIA_SESIONES.md`); `AUDIT_FIXES.md` P0-1 actualizado al walk de ancestros iter-42; `RESEARCH_SYNTHESIS.md` corregido repo de prima.cpp (`Lizonghang/prima.cpp`).

### 6. Honestidad: lo no verificado en este host
- Los 3 modelos MoE principales (`olmoe-7b`, `gpt-oss-20b`, `qwen3-30b-a3b`) no están descargados ni medidos en silicio multi-máquina en este entorno.
- `moev-prefill` sigue siendo un simulador de costes (no un kernel distribuido real de Ring Attention / PRP).
- `moev-consensus` sigue siendo one-chain (`ADR-020`); la migración a two-chain **HotStuff-2** queda documentada como siguiente paso de seguridad estándar.
- Verificación visual con display de `moev-desktop` y soak test de 24 h siguen abiertos.
