# CHANGELOG.md — MoEV

Formato: Keep a Changelog. El proyecto se rige por versiones de especificación (v1.0, v1.1)
y de motor (v1.0.0-rc en F6). Desde `iter-18` el registro detallado de cada
iteración, evidencia y run de CI vive en [`LEDGER.md`](LEDGER.md) y
[`evidence/`](evidence/); este `CHANGELOG.md` resume los hitos verificados.

## [iter-88] — recovery idempotente `AUDV1`→`COLS1` al arrancar — 2026-12-24

- `moev-gateway` (`MUT-E4`, `ADR-035`): `recover_pending_collateral_slashes(quota, guard, cfg)` en `build_router` escanea `AUDV1` (`kind = 4`) `FraudAttributed` sin `COLS1`, exige auditor registrado y firma Ed25519 válida, resuelve retador desde `AUCH1` (`None` si no hay o es incoherente/muestreador/acusado/auditor), re-cotiza slash 100 % con `BountyPolicy::WHISTLEBLOWER`, persiste `COLS1` (`kind = 14`) con `ts_secs` del veredicto y aplica `apply_recorded_slash`; idempotente por `challenge_id`; sin claves no slashea.
- Observabilidad: `collateral_slashes_recovered: AtomicU64` publicado en `/v1/audit/status` y aviso en stderr con los `COLS1` recuperados al arrancar.
- Test E2E `iter88_recovery_audv1_sin_cols1_al_reiniciar`: 1 `COLS1` recuperado (500 auditor + 500 delator + 4.000 quema), auditor no registrado ignorado, nodo acusado slasheado y otro nodo intacto, segundo reinicio idempotente (0 recuperados, 1 persistido).
- Simulación `scripts/sim_iter88_recovery_slash.py` normal y `-O` → `SIM_ITER88_PASS` (`evidence/iter88-sim-recovery.log`, 11 líneas LF, 0 CR): recovery, idempotencia, pérdida antigua 5000·p, sin `AUCH1` 10/0/90, ventanas pre/entre/post, coste 20 000 decodes lineales.
- Docs/evidencia: `AUDIT_ITER88.md`, `ADR-035`, addendum `ADR-034`, S-102..S-104, `RESEARCH_SYNTHESIS` addendum, `SIMULATION_UNTRUSTED_WORLD §24`, READMEs `iter--88`, `evidence/iter88-gates.log` (30 líneas LF, 0 CR; fmt/clippy 0, core 147 passed, gateway 112 passed, sim normal/`-O` PASS, build 0). Límites: re-cotización al reinicio (sin outbox con importe fijado), desafío sintético sin `AUCH1` 10/0/90, `SessionLog` CRC-32 no tamper-proof, recovery síncrono O(n), auditor sin quórum de slash, delator autodeclarado y sin retiro de colateral/bounties.

## [iter-87] — desafíos persistidos `AUCH1`, frescura TTL y borde estricto de liberación — 2026-12-24

- `moev-core` (`MUT-E3a/b`, ADR-034): `KIND_AUDIT_CHALLENGE = 15`; `AUCH1` (`AUDIT_CHALLENGE_BYTES = 205`: magia 5 + `challenge_id` 32 + `receipt_hash` 32 + acusado/retador/receipt_ts/created_ts/seen_at `5×8` + pubkey 32 + firma 64) con `encode`/`decode_strict`/`validate` (canónico, disjunción, ventana y firma Ed25519 estricta); `FraudWindow::can_release_bond` estricto (`>`); `EarningsCollateralLedger::release_matured` libera solo con `now > ts + 24 h`; tests `auch1_desafio_persistido_roundtrip_estricto_y_borde` y bordes de colateral/fianza.
- `moev-gateway` (`MUT-E3a/b`): `QuotaReader` añade `record_audit_challenge`/`audit_challenge_records`/`audit_challenge_count` (`kind = 15`); `AuditReplayGuard::from_quota` hidrata solo desafíos frescos (`now - seen_at <= 24 h`); `challenge_write_lock` serializa check→append durable `AUCH1` (`spawn_blocking`, `sync_all`)→alta en memoria antes del ACK; `lookup_fresh_challenge` y `const fn challenge_entry_fresh` se aplican a `FraudAttributed`, `challenge_freeze_open` y `maybe_build_certificate`; `/v1/audit/status` publica `audit_challenges_persisted`, `audit_challenges_fresh`, `audit_challenge_kind`, `challenge_ttl_secs`, `challenge_freshness_rule` y `collateral_release_rule`; `POST /v1/audit/challenge` devuelve `challenge_persisted`, `persisted_kind` y `challenge_seen_at_secs`.
- Estabilización de tests: `iter78_recovery_audc1_sin_aupa1_al_reiniciar_y_on_read` y el helper `fund_audit_pool_y_mint_receipt` (usado por `iter79_*`) seleccionan el job muestreado de 40 000 mCU en vez de asumir `jobs[0]` (la petición de financiación de 800 000 mCU también puede muestrearse, ~29‰; fallos destapados en los CI de `iter-87`, PR #66 e #67); el E2E de colateral compara `seen_at` del `AUCH1` con `challenge_seen_at_secs` de la respuesta y exige `>= now` (puede cruzar el segundo), en vez de igualdad exacta con el `now` del test.
- Test E2E `iter86_colateral_ganancias_slash_bounty_replay_y_poisoning` ampliado: 3 desafíos persistidos/frescos, freeze del nodo 13 y del lote tardío del nodo 7 tras reinicio sin re-post, duplicado 400, `FraudAttributed` directo con desafío hidratado 200 y sin doble slash. Tests unitarios `challenge_entry_fresh_es_inclusivo_en_el_borde_y_estricto_despues` y `lookup_fresh_challenge_ignora_desafio_caducado_sin_podar`.
- Simulación `scripts/sim_iter87_challenge_persistence.py` normal y `-O` → `SIM_ITER87_PASS` (`evidence/iter87-sim-challenge.log`, 19 líneas LF, 0 CR): codec firmado 205 B, reinicio con freeze/veredicto directo, desafío viejo rechazado (antes 200/freeze), borde exacto (antiguo libera 6.000 en igualdad; nuevo 0), rejilla de reinicios 4/6 vs 0/6 sin persistencia, 1 slot de carrera (`p≈1,157×10⁻⁵`) → 0, durabilidad y EIP-2982 27,31 h.
- Docs/evidencia: `AUDIT_ITER87.md`, `ADR-034`, addendum `ADR-033`, S-97..S-101, `RESEARCH_SYNTHESIS` addendum, `SIMULATION_UNTRUSTED_WORLD §23`, READMEs `iter--87`, `evidence/iter87-gates.log` (30 líneas LF, 0 CR; fmt/clippy 0, core 147 passed, gateway 111 passed, sim normal/`-O` PASS, build 0). Límites: desafíos sintéticos de `/v1/audit/work` no persistidos, `SessionLog` CRC-32 no tamper-proof, auditor sin quórum de slash, delator autodeclarado, crash `AUDV1`→`COLS1` (dual-write; arXiv:2608.00501) y sin retiro de colateral/bounties.

## [iter-86] — colateral `COLS1` persistente, binding de auditor y congelación por desafío — 2026-12-24

- `moev-core::credit` / `storage` (`MUT-E2b`, ADR-033): `KIND_COLLATERAL_SLASH = 14`, `COLLATERAL_SLASH_MAGIC = b"COLS1"` (112 B fijos), `COLLATERAL_FRAUD_SLASH_MILLE = 1_000`, `CollateralSlashRecord` con `encode`/`decode_strict`/`validate` (rechazo estricto de longitud, magia, bandera, política y reparto; polvo a quema), `EarningsCollateralLedger::quote_slash` y `apply_recorded_slash`; `slash_fraud` reutiliza quote+aplicación; test `collateral_slash_record_roundtrip_replay_y_estricto`.
- `moev-gateway` (`MUT-E2a`/`MUT-E2b`): `QuotaReader` añade persistencia/lectura de `kind = 14` y `collateral_replay_records` (orden de append `CLCR1`/`COLS1`); `AuditReplayGuard` hidrata el colateral en orden de log con dedup por `challenge_id` y `collateral_write_lock`; `POST /v1/cluster/receipt` acumula participantes y devuelve `collateral_accrued_milli`; `POST /v1/audit/verdict` liga `auditor_node_id ↔ pubkey` registrada antes de deduplicar, exige desafío conocido y acusado coherente para `FraudAttributed`, slashea una sola vez el 100 % con `BountyPolicy::WHISTLEBLOWER` (10/10/80; 10/0/90 sin delator real) y devuelve campos de colateral; `GET /v1/earnings/collateral/{node_id}` expone pendiente/retirable/bounties/totales y congela la retirada mientras hay desafío abierto (`release_frozen_by_challenge`); `CHALLENGE_TTL_SECS = T_FRAUDE_SECS` (24 h); `GET /v1/audit/status` publica totales y política de colateral.
- `moev-core::audit` (`MUT-E2c`): test ppm con `let trials = if cfg!(miri) { 200 } else { 10_000 };` y banda ±15 % (50× menos llamadas PRF bajo Miri).
- Simulación `scripts/sim_iter86_collateral_wiring.py` normal y `-O` → `SIM_ITER86_PASS` (`evidence/iter86-sim-collateral.log`): acumulación 5.000 mCU, slash 500+500+4.000, 10/0/90 sin delator, replay idempotente, matriz de binding, carrera de retirada sin/con congelación (Ethereum 27,31 h vs MoEV 24 h/48 h) y 10.000→200 hashes (50×).
- Docs/evidencia: `AUDIT_ITER86.md`, `ADR-033`, addendum `ADR-032`, S-94..S-96, `RESEARCH_SYNTHESIS` addendum, `SIMULATION_UNTRUSTED_WORLD §22`, READMEs `iter--86`, `evidence/iter86-gates.log` (`FMT=0`, `CLIPPY=0`, core 146 passed, gateway 109 passed, `BUILD=0`). Límites: desafíos en memoria, auditor registrado sin quórum de slash, delator autodeclarado, crash `AUDV1`→`COLS1` y sin retiro de bounties.

## [iter-85] — colateral de ganancias (OIM), bounty al delator y muestreo estratificado — 2026-12-24

- `moev-core::audit` (`MUT-E1`, ADR-032): `OimAuditParams` con `γ=1`, `d=0,9`, `κ=2`, `W=24 h` (`p_ppm`/`p_mille`, arranque en frío `p_j=min{1,κγ/(d(j+B/r))}` con `E_j=j·r` y primera tarea auditada, fianza mínima 112 mCU para `r=1 CU`, carga 2,2222/día, factibilidad `f/d≤ε/γ`); `SamplingPolicy::should_audit_ppm` (PRF `BLAKE3` `%1.000.000`) añade resolución ppm; `BountyPolicy::{LEGACY, WHISTLEBLOWER}` (20/0/80 y 10/10/80) con `EscrowLedger::apply_verdict_with_bounty`; `AuditStratum`/`allocate_stratified_samples` (mínimo 1 por estrato no vacío, resto por `count·coste·riesgo`); `risk_factors_for_value` deriva `high_value_mille` del `cu_used_milli`.
- `moev-core::credit`: `EarningsCollateralLedger` (`accrue`, `release_matured` a los 24 h, `slash_fraud` con reparto auditor/delator/quema y conservación `accrued = pending + withdrawable + bounties + burned`).
- `moev-gateway`: `receipt_audit_decision` muestrea con riesgo por valor (40 CU → 20‰, 900 CU → 29‰); `GET /v1/audit/status` publica parámetros OIM, bounty y estratificación.
- Simulación `scripts/sim_iter85_oim_collateral.py` normal y `-O` → `SIM_ITER85_PASS` (`evidence/iter85-sim-oim.log`): carga W=1 d vs 7 d, arranque 11,63–26,26 repeticiones, margen de deterrencia ≤0, colateral 7.000→200+200+1.600, estratificación `[1,1]`/`[9,1]`/`[19,1]`/`[49,1]`.
- Docs/evidencia: `AUDIT_ITER85.md`, `ADR-032`, addendum `ADR-027`, S-91..S-93, `RESEARCH_SYNTHESIS` addendum, `SIMULATION_UNTRUSTED_WORLD §21`, READMEs `iter--85`, `evidence/iter85-gates.log` (`FMT=0`, `CLIPPY=0`, core 145 passed, gateway 108 passed, `BUILD=0`). Límite: colateral/bounty aún no persistidos ni liquidados en `/v1/audit/verdict`; el gateway solo aplica riesgo por valor y expone política.

## [iter-84] — lock por vista (`MUT-C2`), Bonsai medido en CPU y bootstrap frugal — 2026-12-24

- `moev-consensus` (`MUT-C2`, ADR-031): `LockedQC { hash, height, view }` sustituye el lock `(hash, altura)`; `apply_qc_commit` reemplaza el lock si el padre tiene más altura o, a igual altura, vista de QC estrictamente mayor. Corrige el halt de liveness con QCs conflictivos a igual altura (HotStuff-2 ePrint 2023/397; `SafeToVote` de referencia); tests `qc_conflictivo_misma_altura_de_vista_mayor_reemplaza_lock_y_converge`, `..._de_vista_menor_no_reemplaza_lock` y propiedad `prop_convergencia_forks_misma_altura` (256 casos).
- Perfil `standard` medido en CPU real (`iter-84`, B-4 parcial): Ternary-Bonsai-2-9B Q2_0 (sha256 `1f884aa5…` verificado, 2.556.640.128 B) en llama.cpp avx2 2.89.0 `-ngl 0`: decode 1,94 / ~3,4 / 5,0–5,55 tok/s y prefill 2,25 / 4,2–4,6 / 8,2–9,2 tok/s con 2 / 4 / 8 hilos; WS 2 680–3 048 MiB; TTFT de chat corto 2,82 s y 31 tokens en 5,42 s con `enable_thinking=false`. Con thinking por defecto y `max_tokens=64` el `content` queda vacío; prefill lento y 6–8 GB recomendables. Falta probar en 4–6 GB real y el gate FFI `BONSAI_FFI_STANDARD_PASS`.
- `bootstrap.sh`: `tiny` exige ≥6 GB, `standard` ≥8 GB y `high` ≥32 GB de disco libre, comprobado en caché y repo; el modelo se enlaza por hardlink desde la caché a `models/` (con dos copias 5,113 GB > 4 GB). `tests/acceptance/real-hardware.sh`: selecciona el GGUF exacto del perfil (antes el primero de `models/*.gguf`) y pasa `-c 2048` a `llama-cli`.
- Docs/evidencia: `AUDIT_ITER84.md`, `ADR-031`, S-88..S-90, `HARDWARE_REQUIREMENTS.md`, `OPERATOR_GUIDE.md` (perfil standard CPU, `-c`, thinking), `BLOQUEOS_EXTERNOS.md` B-4 parcial, `ISSUES.md` §8.1 resuelto, `RESEARCH_SYNTHESIS.md` addendum, `SIMULATION_UNTRUSTED_WORLD.md §20`, READMEs `iter--84`; `scripts/sim_iter84_bonsai_lock.py` normal y `-O` → `SIM_ITER84_PASS`; logs `evidence/iter84-bonsai-standard.log`, `iter84-sim-bonsai-lock.log`, `iter84-bootstrap-dryrun.log`.

## [iter-80] — `PLAN1` intra-nodo y CLI `moev placement` — 2026-12-24

- `moev-core::placement` (`PLAN1` binario estricto, `plan_hash` BLAKE3, firma Ed25519 opcional), `moev-prefill::gguf` (cabecera GGUF sin cargar pesos) y `moev-prefill::placement` (`summarize_model`, `plan_intranode`, `verify_plan`, `llama_server_args`); CLI `moev placement` (`inspect`/`plan`/`verify` en `moev-node::placement_cli`); falla cerrado ante split incompleto, `Qwen4` sin tabla `PLE` (`MissingPleTable`), modelo denso o `KV` desconocida.
- README EN/ES: sección «la latencia de red no es un muro» y corrección **786 TFLOP** (no GFLOP) del prefill de 131k tokens (~262× el decode; ~196 s a 4 TFLOP/s agregados).
- Evidencia: planes sobre GGUF reales (OLMoE-1B-7B, gpt-oss-20b, Qwen3-30B-A3B, MiniCPM5-15B-A2.5B) con 6 y 12 GiB; Qwen4-35B parte 1/2 rechazado (`evidence/iter80-placement-real.log`). PR #53 (`a381de6`), CI `51496477775` 6/6.

## [iter-83] — perfil Qwen4 calibrado, voto por vista y relectura/investigación — 2026-12-24

- `moev-core::placement`: `CostProfile::qwen4_iter82_node()` (GPU 4 786 mili-TFLOP/s, RAM efectiva 13 517 MB/s), `CostProfile::for_architecture()` (`qwen4*` → perfil Qwen4; resto → `iter81`), `as_str()` por igualdad completa (`custom` si no) y tests `coste_qwen4_iter82_24g_y_12g_reproducen_medicion_real`, `perfil_por_arquitectura_qwen4_vs_iter81`; `iter81_node` intacto (Plan A 23 591 ms / Plan B 1 252 ms).
- Calibración Qwen4 (2081 tok, `Q3_K_XL` + `ngram-Q8_0`): 24 GiB pred 2 944 ms vs 2 943,68 medidos (+0,011 %); 12 GiB `n_cpu_moe=17` pred 28 644 ms vs 28 643,39 (+0,002 %). `moev-prefill::placement` añade `qwen4_real_summary()` y test `cost_inputs_qwen4_recalibrado_reproduce_ttft_medido`; la CLI imprime `cost_profile=...`.
- `moev-consensus` (`MUT-C1`, ADR-030): `on_vote`/`on_proposal` pasan de prohibir cualquier bloque distinto a la misma altura a **un voto por vista** (bloque nuevo permitido en vista estrictamente superior sin QC a esa altura; equivocación en la misma vista rechazada); `high_qc` se adopta por rango `(altura, vista)`. Corrige halt de liveness tras view-change sin QC (HotStuff-2/DiemBFT/Aptos); test `on_vote_acepta_bloque_distinto_en_vista_superior_y_forma_qc`. `locked` por vista (`MUT-C2`) queda planeado.
- Relectura/investigación: `AUDIT_ITER83.md` (14 hallazgos, fuentes primarias y plan MUT-L3/C1/C2/L4/E1/V1), `ADR-030`, addendum `iter-83` de `ADR-029`, `SUPUESTOS.md` S-85..S-87, `HARDWARE_REQUIREMENTS.md`/`OPERATOR_GUIDE.md`/`BLOQUEOS_EXTERNOS.md` (B-6: IQ2_S sigue PIN_PENDING; tabla n-gram = 2/2 compartido) y `ONPATH_VS_OFFPATH.md`. Simulación `scripts/sim_iter83_cost_profile.py` (cobertura de expertos 65× tráfico ingenuo, cota CPU ~204 GFLOP/s, PLE SSD 1,16–4,33 s, sensibilidad ±1 %).
- Límites: calibración de dos puntos y un prompt; `ram_bandwidth` agrupa CPU+RAM; PLE SSD no modelada; TEE real, soak 24 h WAN, auditoría externa y HSM siguen siendo bloqueos externos.

## [iter-82] — modelo de coste del planner G1–G5, GGUF con signo, descarga y medición real Qwen4 PLE — 2026-12-24

- `moev-core::placement`: `CostProfile` (`iter81_node`), `CostInputs`, `CostEstimate`, `CostBottleneck` y `estimate_cost`: `TTFT = max(GPU, RAM)` (G4), VRAM con baseline (G2), RAM con contexto CUDA (G1) y pesos `mmap` (G3), KV lineal expuesta (G5). `PLAN1` no cambia de formato ni de decisión.
- `moev-prefill::placement`: `ModelSummary.active_params`, `mmap_weights_bytes()`, `cost_inputs()`; la CLI `moev placement` añade `--prompt-tokens` (default 512), lee la cabecera de `--ple` y emite TTFT, cuello, VRAM/RAM con sobrecoste y KV.
- `moev-prefill::gguf`: lee metadatos enteros con signo (i8/i16/i32/i64); `split.tensors.count` i32 de Qwen4 ya no se pierde → Qwen4 parte 1/2 falla con `IncompleteSplit` (911/912) y no con `MissingPleTable`.
- Resultado contra `iter-81`: TTFT A 23 591 ms (medido 23 590,9), B 1 252 ms (medido 1 252,3); B VRAM+baseline 20 426 vs 20 209 MiB (+1,1 % PASS), RAM+sobrecoste 19 637 vs 19 901 MiB (−1,3 % PASS); A conservador (+16,8 % VRAM, +108 % RAM). Benchmark de RAM (`scripts/bench_ram_bw.py`): 17,11 GB/s (`sum` 28 hilos), 22,62–27,45 GB/s (`dot`); tasa efectiva del modelo 40,323 GB/s (`S-79`).
- Shard PLE secundario: `read_gguf_header` admite `split.no > 0` sin `general.architecture` ni `block_count` (cabecera real de `ngram-Q8_0`: 1 tensor `per_layer_token_embd.weight` `[128,160003584]`); test sintético y plan Qwen4 con la cabecera real (`ttft_ms=1394`, `kv_total_mib=160` a 8192).
- Qwen4-35B-A3B real (parte 1 Q3_K_XL + ngram-Q8_0 con `--ple`/`--lazy-mode on`, 2× RTX 3060, 2081 tokens): 24 GiB TTFT 2 943,7 ms vs 1 394 predicho (×2,11), VRAM total 19 060 vs 19 047 MiB (+0,1 %), RAM privada 19 565 vs 20 811 MiB (−6,0 %), decode 6,35–36,97 tok/s; 12 GiB (`n_cpu_moe=17`) TTFT 28 643,4 ms vs 9 602 (×2,98), VRAM 12 310 vs 13 625 MiB, RAM WS 16 413 vs 26 489 MiB. Cuello y memoria aciertan; TTFT no transferible desde Qwen3 (capas híbridas, fallback CPU de conv, splits, PLE perezosa y decode no modelados).
- Evidencia: `evidence/iter82-cost-model.log`, `evidence/iter82-ram-bw.log`, `evidence/iter82-qwen4-real.log`, `evidence/iter82-gates.log`; docs `ADR-029`, `AUDIT_ITER82.md`, `S-78..S-84`, `OPERATOR_GUIDE §7ter`.

## [iter-81] — `MUT-L2` (b adaptativo con alpha EMA) y medición real de `PLAN1` con CUDA — 2026-12-24

- **`moev-prefill::adaptive` (`MUT-L2`)**: `AlphaTracker` (dos EMAs, razón de medias `E[aceptados]/(E[aceptados]+E[rechazo])`, decaimiento 985 per-mille, truncado entero), `AdaptiveBScheduler` con `b_eff = leviathan_block_mille(k, alpha_ema)` (latencia y `K_max`), simulación determinista `simulate_adaptive_decode`.
- **Resultado MUT-L2**: la fórmula lineal `1+k·alpha` de la semilla **FALLA** (11,7–54,7 % de error > 10 %); Leviathan exacto **PASA** (0,2–2,7 % con semillas canónicas; 122/128 casos ≤ 10 % en 32 semillas; media 2,3–5,1 %). Script `scripts/sim_iter81_b_adaptive.py`; tests Rust (4).
- **Medición real** (`scripts/measure_placement_llamaserver.py`, Qwen3-30B-A3B Q4_K_M, `llama-server` LM Studio 2.89.0 CUDA 13, 2× RTX 3060 12 GiB): plan A (12 GiB, `-ncmoe 20`, caché 128 MiB) → VRAM delta 10 267 MiB ≤ plan 12 225 PASS; decode 5,04–5,09 tok/s; prefill 88,2 tok/s (TTFT 23,59 s, FAIL vs 2×5,09 s). Plan B (24 GiB, `n_cpu_moe=0`) → VRAM delta 18 880 ≤ plan 19 072 PASS; decode 62,35–64,33 tok/s; prefill 1661,7 tok/s (TTFT 1,25 s, PASS; 10,97 TFLOP/s efectivos). RAM privada 12 790 / 19 901 MiB >> plan 7 385 / 410 MiB (FAIL): faltan buffers de host en el plan.
- **Simulación**: dominio 18 (`sim_mut_l2_adaptive_b`), 18 dominios normal y `-O` → `SIMULATE_UNTRUSTED_WORLD_PASS`.
- **Docs**: `AUDIT_ITER81.md`, `ADR-028`, `SUPUESTOS.md` S-73..S-77, `HARDWARE_REQUIREMENTS.md`, `OPERATOR_GUIDE.md §7bis`, `ONPATH_VS_OFFPATH.md`, `SIMULATION_UNTRUSTED_WORLD.md §18`, `LEDGER.md`, READMEs badge `iter--81`.
- **Límites**: MUT-L2 simula `alpha` Bernoulli constante (no mide `alpha` real de un draft); el plan no modela CPU ni RAM de host; Qwen4-35B (PLE/SSD) sigue sin parte 2/2; la medición es de un `llama-server` lanzado a mano, no del gateway.

## [iter-79] — Cableado `MCP`→gateway (`AUCT1`/`AUCV1`/`AUCC1`/`AUPC1`), umbral default `3` y soak 24 h — 2026-12-24

- **Bloque A (`P1`) — correctness operativa**: `moev-core::correctness` (`CorrectnessVerdict` `AUCV1` `kind = 11` 162 B, `CorrectnessCertificate` `AUCC1` `kind = 10` ≤ 10.545 B, `correctness_trace_id`, límites, verificación de firmas/umbral/geometría); `AUCT1` (`kind = 12`) en `moev-gateway::correctness` (codec estricto, validación de `TraceCommitReq` contra receipt/modelo/ventana, geometría y `TOPLOC`, raíz Merkle recalculada por el gateway); `moev-gateway` depende de `moev-prefill`. Endpoints: `POST /v1/audit/correctness/commit`, `GET /v1/audit/correctness/sample/{trace_id}`, `GET /v1/audit/correctness/work`, `POST /v1/audit/correctness/verdict`, `GET /v1/audit/correctness/certificate/{trace_id}` (`ETag`, caché inmutable). Muestra determinista `select_chunks(root, receipt_hash, calls, n)` servida por el gateway con aperturas RFC 6962; `Valid` exige `overlap_mille ≥ 750`, `chunks_checked == sample_size`, clave registrada, ventana de fraude y dedup; al llegar al umbral se agrega `AUCC1` y se liquida `AUPC1` (`kind = 13`).
- **Pago de correctness**: `CORRECTNESS_REWARD_MILLE = 100` (`10 %` del CU auditado por verificador), mismo fondo del `3 %`, tope duro sin deuda, dedup propio por `certificate_id`/`receipt_hash`; libro extendido (`retenido = disponible + paid_total + paid_correctness_milli`); recovery al arrancar, on-read y replay; `/v1/audit/status` con `audit_correctness_threshold`, `audit_correctness_strict_majority`, contadores `audit_traces_persisted`, `audit_correctness_{verdicts,certificates,payouts}_persisted`, `audit_correctness_payouts_recovered`, `audit_correctness_paid_total_milli`, `auditor_correctness_balances_milli`, `audit_correctness_reward_per_mille`.
- **Bloque C — umbral default `3`**: `AUDIT_CERT_DEFAULT_THRESHOLD = 3` (`2..=64`; bajar a `2` explícito si solo hay dos auditores). Correctness exige **mayoría estricta** (`threshold × 2 > claves autorizadas`; con 5 claves `3-de-5`, no `5-de-5`); `2-de-5` → 400 en commit.
- **Bloque D — soak 24 h**: `scripts/soak_24h.sh` (checkpoint JSONL, log, manifest con `exit_code`, `checkpoint_sha256`, `full_24h`; API key solo por variable de entorno). No ejecutado 24 h aquí; `bash -n` y smoke de error/manifest.
- **Tests**: E2E `iter79_correctness_e2e_3_de_5_certifica_paga_y_negativos` (commit, idempotencia, muestra verificable localmente, 2 `Valid` sin cert, `Mismatch` no suma, 3.º `Valid` → `AUCC1` + `AUPC1` 12.000, `ETag`, negativos, estado final conservado), `iter79_recovery_aucc1_sin_aupc1_al_reiniciar`, `iter79_correctness_exige_mayoria_estricta`, unit tests `AUCC1`/`AUCV1` y `liquidacion_correctness_doble_entrada_tope_y_aupc1`.
- **Simulación y docs**: dominio 17 (pago correctness, tope duro, detección hipergeométrica por muestreo) en 17 dominios normal y `-O`; `docs/AUDIT_ITER79.md`, addendum `iter-79` en `ADR-027`, `ROLES_DUAL.md`, `MULTI_CALL_PREFILL.md §6`, `RECEIPTS_VS_LITERATURE.md §7`, `SUPUESTOS.md` `S-69..S-72`, READMEs badge `iter--79`. TEE real diferido a `iter-80`.

## [iter-78] — Recovery `AUDC1`→`AUPA1`, alcance del certificado y beta `MCP` — 2026-12-23

- **Recovery idempotente (`P1`)**: `QuotaReader::receipt_json_snapshot()` expone los receipts persistidos (`kind = 0`); `settle_after_certificate` recupera `cu_used_milli` de memoria o del ledger verificando Ed25519 + `leaf_hash`; `audit_fund_ledger_strict` falla cerrado ante `CLCR1`/`AUPA1` ilegible; `recover_pending_audit_payouts` corre en `build_router` (arranque), `GET /v1/audit/certificate/{hash}` (on-read) y replay de `POST /v1/audit/certificate`; `/v1/audit/status` añade `audit_payouts_recovered`; sin receipt no se inventa CU (pago 0, sin deuda). E2E: `iter78_recovery_audc1_sin_aupa1_al_reiniciar_y_on_read` (crash simulado, 2 reinicios idempotentes, on-read, sin doble pago; `audit_pool_conserves`).
- **Posicionamiento (`P1`)**: sección «Qué certifica MoEV y qué no» en `ROLES_DUAL.md`, `ADR-027` addendum `iter-78`, `docs/RECEIPTS_VS_LITERATURE.md §6` y READMEs: `AUDC1` certifica integridad/no repudio del receipt (Art. 12 como evidencia técnica), **no** correctness de tokens ni Art. 14/seguro; `cu_used_milli` es declarado; umbral default `2` (`2..=64`) con recomendación `3-de-5` en producción (riesgo de quórum malo `f=0,2`: `26,3 %` vs `5,8 %`). `S-66`/`S-67`.
- **Beta `MCP` (`moev-prefill::multicall`)**: `ChunkClaim` `TOPLOC`, `TraceCommitment` Merkle RFC 6962, `select_chunks` determinista, `ChunkOpening`, `verify_claim_activations`, `tally_pool` con mayoría estricta (`3-de-5`), `PrefillCostModel` con atención causal/completa; 6 tests nuevos (coste `H2..H7`, selección, Merkle/apertura/manipulación, `TOPLOC`, Ring-Attention TCP con bloque KV alterado, votos). Sin cablear a `AUDC1` ni benchmark con pesos reales (declarado). `S-68`.
- **Simulación**: dominio 16 en `simulate_untrusted_world.py` (16 dominios, normal y `-O`) y §16 en `SIMULATION_UNTRUSTED_WORLD.md`.
- **Docs**: `docs/AUDIT_ITER78.md`, `MULTI_CALL_PREFILL.md §5`, `ONPATH_VS_OFFPATH.md`, `SUPUESTOS.md` `S-66..S-68`, READMEs badge `iter--78`.

## [iter-77] — Dualidad operativa: loop `moev auditor start`, liquidación `AUPA1` y `GET` de certificado — 2026-12-23

- **PR-A / loop desatendido (PR #46, merge `755f976`, CI `51445410654` 6/6)**: `moev auditor start --rich-url URL --node-id N [--key-file|--data-dir|--interval-secs|--once]` (feature `auditor` de `moev-node`, sin keychain del SO ni GPU/pesos; API key solo por `MOEV_AUDITOR_API_KEY`; `http://` solo loopback). `GET /v1/audit/work` (auth) sirve receipts muestreados (`p0 = 20‰`) sin `AUDC1` dentro de 24 h con desafío determinista (`challenger_node_id = SAMPLING_CHALLENGER_ID = u64::MAX`, `accused_node_id = node_id`) y prueba de inclusión RFC 6962 + checkpoint; el worker `moev_gateway::auditor` verifica `challenge_id`, firma, hash de hoja e inclusión, firma `AUDV1` (`Valid`/`MismatchUnattributed`) y lo envía a `POST /v1/audit/verdict`; el gateway acumula `Valid` de `audit_auditor_pubkeys` y agrega/persiste `AUDC1` al alcanzar `audit_certificate_threshold`. `node_id` nuevo en config (default 1; `0` y `u64::MAX` reservados). Tests: 2 unit del worker + E2E con 2 auditores reales y `work` vacío tras certificar.
- **PR-B / liquidación y certificado consultable (PR #47, merge `eaf1975`, CI `51449337090` 6/6)**: `AuditFundLedger` de doble entrada en `moev-core::credit` (`credit_settlement`, `settle_certificate`, `conserves`) con tope duro y truncamiento **sin deuda exigible ni garantía**; registro `AUPA1` (`kind = 9`, `KIND_AUDIT_PAYOUT`, `decode_strict`/`apply_to`); liquidación automática al persistir `AUDC1` (auto-cert o `POST /v1/audit/certificate`) con una recompensa por certificado y por receipt; `/v1/audit/status` publica fondo retenido/disponible, pagado, saldos por auditor y `audit_pool_conserves`/`audit_pool_no_debt`; `GET /v1/audit/certificate/{receipt_hash}` (auth, 404 si no hay, `ETag`, `Cache-Control: immutable`; middleware con `or_insert("no-store")`). Test unit de doble entrada/tope/replay y E2E de liquidación + `GET` + `ETag` + duplicado sin doble pago. Dominio 15 de simulación.
- **Docs**: `docs/AUDIT_ITER77.md`, addendum en `ADR-027`, `ROLES_DUAL.md`, `ONPATH_VS_OFFPATH.md`, `SUPUESTOS.md` `S-65`, READMEs (badge `iter--77`; `moev daemon` no tiene `--role`: el auditor vive en `moev-gateway --role auditor` + `moev auditor start`).

## [iter-76] — Roles duales: auditor explícito, certificado `AUDC1` y pago de auditoría — 2026-12-23

- **Rol de nodo (`ADR-027`)**: `moev_core::role::NodeRole` (`inference | auditor | hybrid`). `moev-gateway` acepta `role` en TOML y `--role` en CLI; un gateway `auditor` rechaza `backend_url` (fail-closed), responde `403 inference_disabled_for_role` en `/v1/chat/completions` y `/message`, devuelve `[]` en `/v1/models` y declara `node_role`/`can_infer`/`can_audit` en `/health`. `moev profile set auditor` añade el perfil local. Sin GPU, sin pesos y sin `moev-ffi` en el camino auditor.
- **Certificado `AUDC1`**: `moev_core::audit::AuditCertificate` agrega `≥ 2` veredictos `Valid` de auditores distintos con `challenge_id` recalculado, firmas Ed25519 estrictas y claves fijadas; binario canónico `[AUDC1]...` (≤ 64 veredictos), persistido como `SessionLog kind = 8` (`KIND_AUDIT_CERTIFICATE`). `POST /v1/audit/certificate` valida contra `audit_auditor_pubkeys` + `audit_certificate_threshold` y deduplica por `certificate_id`.
- **Pago CU de auditoría**: `AUDIT_REWARD_MILLE = 100` (10 % del CU auditado por auditor `Valid`); `recompensa_auditoria_milli` aplica tope duro al fondo de auditoría ya retenido (`FEE_AUDIT_MILLE = 30‰`), sin emisión nueva. Base: `20.000 mCU` auditados → `4.000 mCU` totales (`13,3 %` del fondo); crisis `p = 500‰` → tope en `30.000 mCU`. Dominio 14 de `simulate_untrusted_world.py`.
- **Límites**: falta el loop cliente desatendido del auditor y cablear el pago a la liquidación automática de sesión; `moev daemon` no tiene `--role` (un auditor puro no lo necesita).

## [iter-75] — Aislamiento del keychain en los smokes de gateway — 2026-12-23

- **Scripts**: `smoke-olmoe-gateway.sh`, `smoke-moe-gateway.sh`, `smoke-rpc-cluster.sh` y `smoke-rpc-gptoss.sh` generan `$WORK_DIR/gateway-effective.toml` con `volatile_keys = true` (copia si ya lo trae; si no, lo antepone y elimina el previo) y lanzan el gateway con esa config efectiva. El keychain del operador (`moev-gateway`) no se toca en los smokes; la clave vive solo en memoria y se imprime una vez en `gw.out`.
- **Evidencia**: smoke real OLMoE en loopback `8092/8093` con config de entrada sin `volatile_keys`: `SMOKE_OLMOE_GATEWAY_OK`, `sse_receipt_token_count: 32`, `sse_receipt_cu_used_milli: 12`, `key_leak_check_sk_moev_occurrences=0` (`evidence/iter75-smoke-keychain-isolation.log`, sha256 `200bfa5f…4e5c`).

## [iter-74] — Contribución voluntaria honesta (`ADR-026`), TTL de desafíos y estado al día — 2026-12-23

- **Retirada de la «Regla del 1%» (`ADR-026`)**: se retiran el número 1 % y su justificación física (Landauer, «comensalismo») como concepto operativo; se conservan los principios (consentimiento explícito y revocable, crédito por lo aportado, salida sin pérdida del CU, SBOM + TUF). Formulación vigente: **ocioso por defecto + opt-in 0..=100 % + CU sobre lo donado + salida instantánea**. `docs/ITER33_INFORME.md` queda marcado `DEPRECATED` (histórico intacto), nota aclaratoria en `docs/SCALING_SECURITY.md` y `SUPUESTOS.md` `S-44`.
- **`moev-core::credit`**: nuevo `ContributionMode` (`IdleOnly` / `OptInActive { max_percent }`) y `ContributionPolicy` (`default` sin consentimiento, `consented_idle_only`, `opt_in_active(0..=100)`, `active_cap_percent`, `may_contribute(idle)`, `revoke`, `credit_for_donated_work` = `cu_emitido_rh_milli`), con test `contribution_policy_ocioso_por_defecto_opt_in_y_salida`.
- **`moev-gateway`**: `seen_challenges` gana TTL (`CHALLENGE_TTL_SECS = 3_600`) con poda al insertar (`prune_seen_challenges`) y test unitario `seen_challenges_poda_expirados_y_conserva_vigentes`.
- **Simulación**: dominio 13 en `scripts/simulate_untrusted_world.py` (13 dominios) y §13 en `docs/SIMULATION_UNTRUSTED_WORLD.md`: `IdleOnly` dona `14 h/d` frente a `0,24 h/d` de la regla fija del 1 %, opt-in monótono `0/5/25/100 %`, CU lineal sobre lo donado y Landauer como suelo (`3,5×10⁸×` por debajo de CMOS real), no como techo.
- **READMEs**: badge `iter--74`, bullets de `iter-73` (`MOEV-VOTE-2`) e `iter-74` y enlace a `ADR-026`.

## [iter-73] — `PR-P`: `Vote.view` (`MOEV-VOTE-2`) y puesta al día de `CHANGELOG.md` — 2026-12-23

- **`moev-consensus` (`MOEV-VOTE-2` / `MOEV-QC-2`)**: añade `view: u64` a `Vote`, `WireVote` (sin `#[serde(default)]`), `vote_bytes` (`"MOEV-VOTE-2" || block || height || view`) y `qc_digest` (`MOEV-QC-2`). `HotStuffState::on_proposal` firma con `self.view` (`Vote::sign_in_view`); `on_vote` acota `vote.view` con `FUTURE_VIEW_WINDOW`, separa buckets en `(height, view, block)` y permite re-votar el **mismo** bloque en una vista estrictamente mayor (`voted: height → voter → (last_view, block)`, evitando deadlock tras view-change sin QC); `verify_qc` exige vista homogénea en todos los votos del `QC`.
- **Tests adversariales**: `ATK5` (`consensus_replayed_view` con `NodeId(3)` fresco y aserción exacta `BadSignature`) en `pentest_consensus.rs`, `vote_view_binding_impide_replay_y_mezcla_en_qc` y `repropuesta_mismo_bloque_tras_view_change_alcanza_quorum_sin_deadlock` en `adversarial_negative.rs`, conservando `local_voted_height` (`no_doble_propuesta_conflictiva_entre_vistas_sin_qc`).
- **Documentación**: añadido el resumen histórico `iter-18` → `iter-73` en este `CHANGELOG.md` (antes detenido en `0.3.5` / `iter-17`).

## [iter-70..iter-72] — `PR-M..PR-O`: auditoría fresca 3×, `drand` en vivo y CI SHA-pineada — 2026-12-23

- **`iter-70` / `PR-M` (PR #37, `2a1abac`, CI `51393719798` 6/6)**: cierre de bypasses P0 en `TOPLOC` (exactitud de longitudes, `c < p`, heap acotado `k`), `audit.rs` fail-closed sin auditores registrados, `SHA-256` previo al pairing BLS12-381 en `drand.rs`, `CLCR1` (`coord_count == 1`), `planner.rs` Leviathan + dedup, `transparency`/`storage` (`OsString` + contador + `sync_parent_dir`), `consensus` (`Block::hash()` en stack, dedup QC, `apply_view_change_quorum` tolerante), `moev-prefill` (`total_cmp`, overflow `1e20`, `try_encode`, `.max(1.0)`, `u128`) y 12 dominios en `simulate_untrusted_world.py`.
- **`iter-71` / `PR-N` (PR #38, `078147a`, CI `51397974405` 6/6)**: panic DoS UTF-8 en decodificadores hex, `moev daemon` (`apply_view_change(&vc)` local bajo `f=1`, `DaemonRelay` vinculado a `(peer_id mTLS, session_id)` FIFO `1024` con verificación previa a inserción/expulsión + test de regresión, `BlockSyncReq` unicast max `16`, `prune_committed(32)`, tope `64` conn, timeout lectura, `worker_threads(4)`, `SIGTERM`, `DaemonConfig::validate`), `moev-rpc-shim` estricto, DER X.509 v3 y límites QUIC, `profile.rs` `MIN_PROFILE_BYTES=38`, fix panic `moev-proc`, WHOIS filtro no-global y `moev-agent/src/ledger.rs` `mode(0o600)` + symlink + `16 MiB` + temporales `pid+seq`.
- **`iter-72` / `PR-O` (PR #39)**: `drand_relays` con política SSRF dedicada (`is_blocked_drand_host`, `\`, `.redirects(0)`, `16 KiB`), **polling opt-in en vivo `drand quicknet`** (`spawn_blocking`, 60 s con backoff offline a 300 s, `last_persisted_round`, `DRND1` `kind=7` reverse-scan, `beacon_scope` dinámico), cap de frames vacíos SSE en `LlamaStreamIter`, cap + rollback en `seen_cluster_sessions`, rutas relativas `<data_dir>/gateway.toml` en `moev-desktop`, `soak_cluster.py --resume`, `cluster_llama_rpc.py`, `join-rpc-worker.ps1` (`fd00:ec2::254` canónico), `RIESGOS.md` (`R-25b`/`R-26b`), `ci-raiz.yml` SHA-pineada (`11/11` crates en release + `moev-core --no-default-features`) y **pin #23** (smoke real `OLMoE-1B` + ronda mainnet **`35081333`** + reinicio offline `drand-verified`).

## [iter-66..iter-69] — `PR-I..PR-L`: transparencia persistente, QUIC mTLS, `TOPLOC TPLC1`, `egui 0.38.1` — 2026-12-23

- **`PR-I` (PR #32, `280351f`)**: persistencia `R-28` del log RFC 6962-BLAKE3 (`CTLF1` `kind=5`, `CTSH1` `kind=6`, `<log>.lock`, `.hwm` monotónico externo) y workflow keyless Sigstore OIDC + SLSA (`.github/workflows/release.yml`).
- **`PR-J` (PR #33, `cf0cd1e`, CI `51370971437` 6/6)**: `moev daemon` sobre QUIC TLS 1.3 mTLS (`quinn 0.11` + `rustls 0.23`, Ed25519 X.509 v3 / PKCS#8 en Rust puro, `PeerTrust::Allowlist`), `sign_new_view()` (`2f+1` antes de avanzar vista), admisión DHT firmada, relay E2E con ventana anti-replay y E2E 4 nodos QUIC loopback.
- **`PR-K` (PR #35, `6229f92`, CI `51377457160` 6/6)**: `TopLocPolyProof` (`TPLC1`) sobre $p = 2^{31}-1$ (`dim = 151.936`), verificador `drand quicknet` BLS12-381 (`drand-verify 0.6`, `DRND1` `kind=7`), `ShardReceiptV2` (`SHRD2`), `POST /v1/cluster/receipt` (V1) y `moev-rpc-shim`.
- **`PR-L` (PR #36, `897fc1b`, CI `51387072216` 6/6)**: migración de `moev-desktop` a `eframe`/`egui 0.38.1` (`glow`, elimina `quick-xml 0.30.0` → **`R-30` cerrado**), `moev-gateway --init`, portada `moev/docs/moev-hero.png`, redacción neutra (`people`/`personas`) y pin #22 (`iter69-olmoe-final-smoke-real.log`).

## [iter-58..iter-65] — comités homogéneos, `ADR-022`/`025`, `MATH_ONPATH`, `B-9` LAN y `TOPLOC` — 2026-12-23

- Comités homogéneos por clase de hardware (`LocalCommittee::for_class`) y cadena de 8 receipts GPU (`iter-58`).
- `ADR-022` (`HotStuff-2` `SafeNode` + TC), bloqueo IMDS, `/metrics` OpenMetrics, auditoría adaptativa (`SessionLog kind=4`, `AUDV1`, `iter-60` / PR #26 `1cde376`) y `ADR-025` (`TierA` fail-closed, `iter-61` / PR #27 `8021f16`).
- Reconstrucción on-path (`docs/MATH_ONPATH.md`, `ONPATH_VS_OFFPATH.md`, `MULTI_CALL_PREFILL.md`, `scripts/calc_onpath.py`, `iter-61`).
- Prueba física LAN 2 hosts PC ↔ portátil (`docs/INFORME-B9.md`, `94,23/94,51 Mbps`, handoff `86,61 ms`, `iter-62`).
- `TOPLOC`, acumulador `µCU`, `AltruisticQuotaPolicy`, fix P0 `local_voted_height` (`v=0 → v=1`) y `simulate_untrusted_world.py` (`iter-63`–`iter-65`).

## [iter-53..iter-57] — `TwoChain`, RFC 6962, economía `ADR-023` y calibración GPU `T4` — 2026-12-22/23

- `CommitRule::TwoChain` por defecto (`ADR-021`), matriz CI ampliada (Windows MSVC, `linux-aarch64` QEMU, Miri), endurecimiento `receipts`/`merkle`/`storage`/`routes`/`harmony` y log de transparencia RFC 6962 (`iter-53`–`iter-55`).
- Unificación motor + economía `ADR-023` (`ResourceHour`, `SessionLog kind=3` `CLCR1`, coordinador reducido `−96,9 %` en `gpt-oss-20b` y `−98,1 %` en `qwen3-30b-a3b` con RPC loopback 2 workers, `iter-56`).
- Calibración GPU real en Tesla T4 (`ADR-024`, `HardwareClass::GpuT4 = 8,0 RH/h`), `moev-ffi -ngl 99` y hallazgo de no-determinismo CPU↔GPU (enmienda `ADR-014`, `iter-57`).

## [iter-18..iter-52] — reconstrucción, gateway OpenAI, multi-MoE, repo público `MoEV-V2` — 2026-12-11/22

- Integración del motor real (`HotStuff`, `wire`, handoff TCP federado entre procesos, rotación fractal, perfiles de hardware, `ADR-015..020`, regla `μ_B ≥ λ` en `MBB`) e informes detallados en `LEDGER.md` (`iter-18`–`iter-35`).
- Fusión de líneas temporales, `moev-gateway` OpenAI compatible (`SessionLog` CRC-32, auth en keychain, streaming SSE con uso real, receipts Ed25519/Merkle, plantilla Harmony para `gpt-oss-20b` y ChatML para `qwen3-30b-a3b`), `moev-desktop`, publicación canónica de `Forja-orca/MoEV-V2` y archivo del legado `Forja-orca/MoEV` (`iter-36`–`iter-52`).

## [0.3.5] — iter-17: cerrar lo no verificado de iter-16 — 2026-12-10

- **D-37 reciclaje #11**: git restaurado a d45a72b; contenido de iter-16 re-anclado (bc0b2dd); R1 muerto y reiniciado.
- **N4**: bundle 51/51 desde fce4817, "complete history", head == HEAD (n4-bundle-verify.log).
- **N5**: RUSTSEC-2026-0620 aceptada tras verificación EMPÍRICA: 0 features avx/simd en cargo tree + 0 zmm/vpternlog en objdump de ambos artefactos release (D-38).
- **N1.b**: perfil ci-debug (opt-level=2 + debug-assertions + overflow-checks) añadido; consensus exit 0 en 161 s con 2 CPUs; paso de CI actualizado (D-39); CI remoto declarado en BLOQUEOS_EXTERNOS (sin credenciales gh).
- **N2.a**: run fresco 10 min real_clock con --ignored (n2a-realclock-fresco.log).
- **N6.b**: qemu-system-xtensa prebuilt espressif 9.2.2 OPERATIVO (sha256 verificado contra checksum oficial; machines esp32/esp32s3); firmware esp-hal → iter-18 con camino exacto.
- **R1**: reiniciado con nohup setsid tras el reciclaje; recogida en iter-18.

## [0.3.4] — iter-16 segunda pasada: bloque 1 de banderas amarillas — 2026-12-10

- **B1.2** zip curado con 135 evidencias / 18 docs / 127 crates (b1-amarillas-iter16.log).
- **B1.3** bundle 51/52 commits desde Initial commit; historia pre-iter-15 reescrita → **D-34**.
- **B1.4** allowlist del hook pre-commit (*bundle/*cdx.json/*release/*.so) probada: atravesar y bloquear; el test descubrió el bug del patrón sin prefijo → corregido.
- **B1.5** **R-28** en RIESGOS.md (EOL pin qemu bookworm, revisar <2028).
- **B1.6** cargo audit local (b1.6-cargo-audit.log) + job supply-chain en CI desde F0.4 + **D-35**.
- **B1.1** ci.yml: timeout-minutes 45 + paso moev-consensus debug con timeout 900 s; medición local con datos.
- **Q7 re-run ×2**: PASS 2048 MB / FAIL 500 MB (gate dispara), dos veces; el primer intento con args erróneos queda en el log.
- **T4-A intento 3**: bloqueo externo B-1 (gitlab 403 berkeley-testfloat-3) documentado con comando de desbloqueo.

## [0.3.3-fase0] — iter-15.5: FASE 0 cierre de deudas y riesgos (gates ×2) — 2026-12-10

- **FASE 0 completa con los 5 gates verdes DOS VECES SEGUIDAS** (logs fase0.*.log):
  bootstrap reproducible idempotente (P1-P6, pins cosign/llama.cpp/modelo/qemu),
  higiene repo (D1: .git 82 MB → 2,8 MB con filter-repo; D2/P10 .gitignore
  exhaustivo; D9 hook pre-commit probado con dummies ×2; P11 sello UTC en
  80/80 logs + INDEX.md), scripts endurecidos (D6-D8/P14-P15: --check,
  --prefix, exclusiones explícitas, verificar_zip), tests y CI (D4/D5/P7-P9:
  regression_utc <1s, check_all.sh, Makefile, job supply-chain con cargo
  audit + deny.toml; 5 errores clippy reales corregidos) y reconciliación de
  evidencia (D10: ESTADO-13/15/16 reword, ISOLATION landlock NO VERIFICADO).
- **docs/historial/ITERACION-15.5-ESTADO.md**: inventario D1-D10/P1-P15 cerrado con
  evidencia; interpretaciones documentadas (gate 0.2 sobre mensajes
  históricos; test --release en check_all por proptest en debug).
- **D-33**: Debian trixie qemu-user-static = symlinks colgantes → pin del
  deb bookworm con sha256.

## [0.3.2] — iter-15: git fix, cualificadores de iter-14 y tests de la simulación — 2026-12-10

- **Tarea 0 (git fix) VERIFICADO** (tarea0-git-fix.log): `git filter-repo`
  purga del historial los 11 tarballs + bundle + zip + `.env` → `.git`
  312 MB → 2,7 MB en 0,81 s, 29 commits, 0 commits que tocan artefactos
  grandes o credenciales. `.gitignore` duro (D-29). `.env` strip + ignorado
  (D-30). Bundle completo 2,4 MB con `git bundle verify` OK y clone test
  29/29 commits + 375/375 ficheros idénticos. Backups en download/backups/
  FUERA de git.
- **Q2 VERIFICADO** (robot-observe-10min-fixutc.log): fix del formateador
  UTC de T6 (`civil(d)` — el bug re-escalaba días/1000 y pintaba 1970) +
  t6b 10 min de reloj REAL: 600,02 s, 120/120 eventos, 0 acciones, 0 FP,
  fechas UTC válidas 2026-12-10T02:05:11Z → 02:15:11Z, elapsed monotónico.
- **Q5 VERIFICADO** (q5-canonicidad.log + q5-referencia-python.log):
  canonicidad de receipts cross-hardware — cadena SHA256 idéntica byte a
  byte en Python x86_64, Rust x86_64 y Rust aarch64-musl bajo
  qemu-aarch64-static (`Q5_RECEIPT_FINAL=e0c7131d…`); test Rust 1/1 contra
  constantes de la referencia; paso Q5 añadido a ci.yml.
- **Q6 VERIFICADO** (q6-caos-viewchange.log): 4 escenarios nuevos de caos
  view-change (caída durante prepare, durante commit, líder en cascada,
  partición durante VC) — 6/6 tests; cadena extendida y prefijo comprometido
  preservado en los 4; saneo por replay (propuesta+VC+votos) sin bifurcación.
  Descubrimiento → ISS-5 (broadcast parcial sin QC necesita block-sync;
  moev-net).
- **Q8 VERIFICADO** (q8-pow-bench.log): PoW 2⁴ en restricción objetivo
  (taskset 2 núcleos + ulimit 2 GiB): 2 µs/identidad, sanity
  leading_zero_bits=4; decisión con datos: MANTENER 2⁴. Cualificador S-58
  (taskset≠cgroup≠hardware de voluntario; T9 pendiente).
- **Q3 VERIFICADO** (q3-cosign-pin.log): cosign v2.4.1 pineado por sha256
  (8b24b946…) + GitVersion v2.4.1 + roundtrip sign/verify «Verified OK» con
  flags clásicos; el pin está verificado también en scripts/release.sh.
- **Q4**: D-31 — identidad de producción (Sigstore keyless / KMS) con
  procedimiento exacto; el RC NO es release de producción.
- **CI**: ci.yml con paso Q5 (x86_64 vs aarch64 bajo qemu) y job rss-gate
  (Q7, scripts/rss_gate.sh con PASS esperado + FAIL simulado por límite
  artificial).
- **Docs**: ENTORNO iter-15, D-29/D-30/D-31, R-27, ISS-5, S-58,
  PARALELISMO.md, docs/historial/ITERACION-15-ESTADO.md, docs/RELEASE_NOTES.md (solo lo
  verificado).
- **NO completado en 0.3.2 (declarado, sin afirmar)**: Q1 re-medición limpia
  32K q8_0 (interrumpida por reciclaje; parcial en q1-32k-limpio-parcial.log
  con RSS pico parcial 902 MB), Q7 ejecución del gate, T4-A build, R1 24 h,
  R3 doble ejecución — scripts y desbloqueos exactos en
  docs/historial/ITERACION-15-ESTADO.md.

## [0.3.1] — iter-14: cierre de bloqueantes y release candidate — 2026-12-09

- **S-57 VERIFICADO** (s57-dual-source.log): consenso dual-source ASN en
  `verify_dual` (D-27): RIPE RIS + ipinfo dicen AS45102 para la IP de egreso
  real (consenso Confirmado); 1.1.1.1 → 13335 (cross-check); discrepancia →
  `AsnUncertain` (4/4 tests). Cualificador: whois.cymru.com:43 no resuelve en
  sandbox (gaierror verbatim); las dos fuentes verificables son HTTPS.
- **P1 INTEGRATION_OK** (integracion-iter14.log): pipeline completo real —
  descubrimiento TCP + pool PoW + prefill chunked con receipts por chunk +
  decode especulativo + cadena/anchor + liquidación CU desde cadena firmada
  + robot observe-only 0 acciones + caos (etapa cae → sondeo 2/3 →
  view-change k=2 → decode reanudado, cadena extendida). 8/8 pasos.
- **S-56 residuo CLOSED** (s56-tcb.log, D-28): política de fuente única
  (kernel.rules y broker.allowlist derivan de policy.json con sha256
  incrustado; desync → el broker no arranca) + token Ed25519 por conexión
  (sin token / reutilizado / nonce alterado / ventana vencida → REJECT_TOKEN).
- **P3 PROBADO** (runbooks-iter14.log + docs/RUNBOOKS.md, OPERATOR_GUIDE.md,
  API.md): 4 runbooks ejecutados contra fallos reales. Hallazgo: stage 3
  ejecuta RevertUpdate directamente; las propuestas sin ejecutar son stage 2.
- **P2 RC_OK** (rc-iter14.log): hash reproducible ×2 (cargo clean entre
  builds, bin y .so byte a byte iguales) + SBOM CycloneDX + cosign
  sign/verify «Verified OK» (par ad-hoc, no identidad de producción;
  hallazgo: cosign latest rompió la CLI local dos veces → pinnear v2.4.1).
- **A4/T6**: test de reloj REAL (`#[ignore]`, 720×5 s) ejecutándose — log al
  cerrar la iteración (si no termina, se recoge en la siguiente).
- **Batería 125 passed / 0 failed**, clippy pedantic+nursery 0 errores.

## [0.3.0] — iter-13 (parcial): endurecimiento de cualificadores — 2026-12-09

Solo se listan items con log. A2 (S-57 dual-source), A4 (T6 reloj real 1 h),
P1 (integración end-to-end), P2 (release candidate) y P3 (runbooks) NO tienen
log todavía: no se afirman y se trabajan en la continuación de la iteración.

- **S-56 CLOSED_WITH_MITIGATION** (s56-relay-socket.log): el bypass del relay
  era REAL y se reprodujo (TLS a example.com:443 desde N_T con policy drop
  activa, 0 pkts por el stack). Broker endurecido con espejo de allowlist:
  11/11 evasiones rechazadas. Residuo declarado (TCB, espejo de una sola
  fuente, token pendiente). Regla D-26.
- **T5 KV CLAIM_EXTENDIDO** (nivel3-kv-ext.log): medición real 4K→8K→16K→32K
  con Qwen2.5-0.5B Q2_K en llama.cpp efa8709c: compresión q8_0/f16 EXACTA
  (53,125 %) en los 4 ctx, RSS pico 1083 MB (f16 32K) / 894 MB (q8_0 32K),
  todo bajo el límite de 2 GB, sin OOM. Cualificador nuevo: el prefill con KV
  q8_0 cuesta 3,2×–3,6× en CPU sin -fa (10,81→34,82 ms/tok a 8K). Receipts
  32K q8_0 pendientes de un run interrumpido por infraestructura
  (scripts/kvext_finalize.py).
- **BLOQUEOS_EXTERNOS.md** (nuevo): T3/T4/T9 con coste/tiempo/responsable +
  análisis de la vía cloud (se rechaza: free tiers exigen tarjeta por ToS y
  no desbloquean hardware físico).

## [0.2.6] — iter-12: verificaciones pendientes cerradas con log — 2026-12-09

- **T1 EGRESO EXTERNO VERIFICADO** (egreso-veth.log): veth entre dos netns de
  un userns + cadena userspace (nat REDIRECT → SO_ORIGINAL_DST → AF_UNIX →
  broker): `curl https://example.com` DESDE el netns = HTTP 200 con TLS
  verificado; política iptables con contadores del kernel (drop 3 pkts =
  BLOCKED, allow 7 pkts = ALLOWED). passt/pasta: imposible aquí sin
  /dev/net/tun (`mknod: Operation not permitted`, error exacto).
- **T2 NFTABLES VERIFICADO** (nftables-netns.log): nft 1.0.9 (apk Alpine +
  loader musl) en unshare -rn: tabla inet moev, chain out policy drop,
  contadores por regla: bootstrap 8000 ALLOWED (HTTP 200), egress 443 BLOCKED
  (exit 28, drop 3 pkts). Hallazgo D-24: policy drop exige `ct state
  established,related accept`.
- **T3 WFP/VpnService NO_COMPROBADO con error exacto** (plataformas-egreso-iter12.log):
  netsh/wsl/adb inexistentes; kernel Linux-only. Unlock: comandos reales por
  plataforma documentados.
- **T4 ESP32/QEMU NO_COMPROBADO con error exacto** (esp32-qemu-iter12.log):
  qemu-system-xtensa 9.0.2 mainline carga limpio (20 deps musl resueltas
  automáticamente) pero NO tiene máquina esp32 (`unsupported machine type`
  verbatim; solo vive en el fork de Espressif). 0 puertos serie para hardware.
- **T5 NIVEL 3 PIPELINE_OK** (nivel3-qwen05b.log): Qwen2.5-0.5B-Instruct Q2_K
  real (415 MB, sha256 registrado) en llama.cpp efa8709c CPU-only: prefill 8K
  = 10,16 ms/token; prefill chunked/incremental medido con slots (1954-2095
  tokens/chunk); KV 48,00 MiB f16 → 25,50 MiB q8_0 (53,1%); RSS 1053 MB bajo
  límite 2 GB (ulimit -v, exit 0); cadena de receipts SHA256 encadenados con
  hash final.
- **T6 ROBOT OBSERVE-ONLY 1 H VERIFICADO** (robot-observe-1h.log): 720 eventos
  a ritmo 5 s (3600 s simulados) con el motor real en stage 1:
  acciones_ejecutadas=0, falsos_positivos=0, wall 12 ms.
- **T7 MIRI + FUZZ POST-FIX** (miri-iter12.log + T7_FUZZ en pentest_net):
  fuzz 10⁶ sobre decode_strict (125.554 aceptados / 874.446 rechazados, sin
  panic); Miri sobre moev-core (anchor/replay/malleability), moev-dht
  (admission PoW + attestation) y moev-net (decode_strict reducido 10³).
- **T8 ATTESTATION ASN VERIFICADA** (attestation-iter12.log): AsnAttestation
  Ed25519 {asn, ip, ts, node_id} + verify con lookup externo inyectable;
  spoofing entre identidades DETECTADO (firmado 64459 vs fuente real 45102);
  fuente externa real = ipinfo.io HTTPS (whois:43 imposible: DNS raw
  bloqueado, error exacto).
- **T9 NIVEL 2 NO_COMPROBADO con error exacto** (nivel2-esp32s3-iter12.log):
  0 placas (sin /dev/ttyUSB*/ttyACM*); unlock documentado.
- Docs: D-24/D-25, S-56/S-57, R-25, ISSUES, PARALELISMO (1,63×), CHANGELOG.

## [0.2.5] — iter-11: ISS-4 cerrado (falsa alarma), caos 20/20, pentest 13/13, red real en netns, ESP32 compila — 2026-12-09

- **B1/ISS-4 CERRADO**: no había deadlock — presupuesto de debug (D-23). Batería del
  workspace ahora en RELEASE (criterio del mandato): `cargo test --workspace --all-targets
  --release` (workspace-release-iter11.log).
- **B2 — CAOS 20/20**: escenarios 11-20 nuevos (pentest-caos-iter11.log): receipt replay
  cross-session (BadSignature por claves de etapa por sesión), ChainAnchor root mismatch,
  ASN spoofing por node_id (`AsnMismatch`, S-54: reverse DNS NO COMPROBADO), handshake
  flood 100→32 aceptadas/68 rechazadas, ledger rollback (BadChain), KV corruption
  (re-log iter-10), sig malleability (ed25519 estricto, BadSignature), view-change con
  líder caído ≤2 ms (presupuesto 2 s), chunk timeout 30 s → reasignación
  (`ChunkWatch`), memory exhaustion 300/300 rechazadas (ACOTADO).
- **B3 — pentest 13/13**: `decode_strict` en moev-net (longitud mínima ≥40 B + node_id
  32 B no-cero + cotas físicas + ASN 0 reservado RFC 7607 + verificación canónica de
  re-encode) → prefijos cortos 47/47 RECHAZADOS, node_id cero DETECTADO; PARCIAL de
  iter-10 cerrado (S-56 no necesario: se eligió la vía de código).
- **B4 — ESP32**: 3 alternativas probadas (espup 0.19.0 + fork Xtensa 1.100.0.0;
  pinning; cross 0.2.5). `cargo +esp check -Z build-std=core,alloc --target
  xtensa-esp32-none-elf` exit 0 en frío y release con esp-hal =1.0.0-rc.0 + esp-wifi
  0.15.1 (esp32-check-iter11.log, ESP32_UNLOCK). Solo check: hardware/flasheo SILENCIO.
- **B5 — puertas de egreso reales**: iptables 1.8.10 (apk Alpine) + loader musl
  dentro de `unshare -rn`: DROP dport 443 con contador del kernel (3 pkts dropeados)
  = BLOCKED; allowlist puerto 8000 = ALLOWED; restauración con -D verificada
  (iptables-netns.log). Egreso externo del netns: SILENCIO (sin veth de host).
- **B6 — ASN**: coherencia por node_id implementada (`AsnMismatch` en insert_admitted);
  attestación externa NO COMPROBADO (S-54 actualizado + roadmap opción A).
- Docs: D-23 (raíz del falso deadlock + release como perfil de batería), S-54
  actualizado, SILENCIO iter-11, ISSUES (ISS-4 cerrado), RIESGOS R-24, PARALELISMO.

## [0.2.4] — iter-10: ISS-1/ISS-3 cerrados, pentest/caos ampliados, clippy 0 — 2026-12-09

- **ISS-1 CERRADO (integridad de receipts)**: `ChainAnchor` (moev-core/src/anchor.rs)
  — ancla firmada Ed25519 con la clave de sesión: número esperado de receipts +
  root final blake3 encadenado. `verify` rechaza truncado de cola, ancla forjada
  y mutaciones. Pentest: truncado de cola NO_DETECTADO→DETECTADO; proptest
  `prop_anchor_detects_truncation` 1000 casos ok.
- **ISS-3 CERRADO (Sybil/eclipse)**: `moev-dht::admission` — PoW ligera
  (`blake3(node_id||nonce)`, calibración 2⁴) + tope por ASN en bucket (2) +
  `closest_diverse` (k-cercanos con diversidad). `insert_admitted` rechaza con
  NoPow/AsnCapExceeded. Pentest: sybil NO_DETECTADO→BLOQUEADO (58/58 sin minar
  rechazadas, 2 Sybil en bucket objetivo, 0 desplazados); proptest
  `prop_sybil_capped_by_asn` 1000 casos ok. `NodeProfile` gana `asn` (wire tag 8).
- **Clippy 0 errores**: `cargo clippy --workspace --all-targets -- -D warnings
  -W clippy::pedantic -W clippy::nursery` exit 0 (evidence/clippy-iter10.log);
  allows justificados en tests (D-19). El propio clippy halló un bug real:
  el ATK5 verificaba la ancla ORIGINAL en vez de la forjada — corregido.
- **Pentest ampliados (+5)**: replay guard en relay (`ReplayGuard`,
  chunk capturado → ReplayDetected), KV corruption en tránsito
  (AttestationMismatch + re-solicitud verificada), resource exhaustion
  (10 000 conexiones → 64 aceptadas/9 936 rechazadas, BLOQUEADO), protobuf
  truncado (47/47 truncaciones sin panic; 7 prefijos válidos = tolerancia
  prost documentada → PARCIAL), ancla forjada (BadSignature). Total iter-10:
  12 DETECTADO/BLOQUEADO + 1 PARCIAL documentado.
- **Caos ampliados (10/20)**: clock skew 6 s (umbral `STALENESS_MAX_MS` 300 s→5 s,
  D-20), disk full (`Ledger::with_limit` + degradación controlada a
  no-ejecutar, sin crash), líder bizantino (doble propuesta altura 1 →
  BadHeight; fork huérfano → InvalidProposal; expulsión formal = D-21 roadmap),
  receipt replay (cadena rota), KV corruption (relay).
- **Golden dataset 70→100**: precisión 100 % (100/100, ≥95 % criterio) tras
  corregir UNA etiqueta que contradecía el orden de la propia especificación
  (hc=Fail → UPDATE precede a BYZANTINE).
- **Plataformas**: ESP32 NO COMPROBADO (rustup sin target xtensa + pinning
  esp-hal↔esp-wifi no resoluble — esp32-check.log); nftables/WFP/VpnService
  NO COMPROBADO (unshare -rn da CAP_NET_ADMIN pero sin binario iptables —
  plataformas.log); seccomp seguía COMPROBADO de iter-9.
- **Gobierno**: ISSUES.md (ISS-1/3 cerrados), SILENCIO.md filas iter-10,
  DECISIONES D-19..D-22, RIESGOS R-24..R-26, SUPUESTOS S-54/S-55.

## [0.2.3] — iter-9: cierre Fase 1 + pentest/caos + puertas + guarded — 2026-12-09

- **BUG F1-4 (crítico, hallado por la suite a 128 casos)**: `run_until` giraba
  infinito cuando el master rechazaba la PRIMERA propuesta (ronda sin tokens
  → estado congelado → misma divergencia para siempre). Fix: token de
  corrección del master (patrón especulativo estándar) — el master emite su
  token y el estado avanza; trayectoria idéntica al greedy del master.
  Resultado: suites de 1000 casos ×12 propiedades verdes en release (0.97 s)
  y dev (31.7 s) — evidence/prop-1000.log. Root de selftest QEMU INTACTO
  (eb66a86c…) tras re-ejecución con exits reales (PIPESTATUS).
- **Re-verificación post-fix**: Miri 4/4 stages exit 0; QEMU arm64+armv7
  SELFTEST OK ×2 con exits reales; fuzz 3 objetivos ×10⁶ exit 0
  (evidence/reverify-post-f14.log, evidence/qemu-t3-v2.log).
- **C1 golden dataset**: 70 escenarios etiquetados (56 fallos + 14 negativos
  de frontera), precisión 100 % (≥95 % criterio) con matriz de confusión
  (evidence/golden-dataset.log) → **promoción a guarded (stage 2)** en
  config/agent_rules.toml v4 (D-15). Sandbox: 5 intentos prohibidos
  rechazados (Undeclared/Parse/WriteDenied/enums cerrados) + lote
  observe-only con 0 acciones ejecutadas (evidence/sandbox-observe-only.log).
- **C5 puertas**: demo con sockets reales — 2 BLOCKED (NotDeclared, BadPort)
  registrados en ledger SIN syscall de connect + 1 ALLOWED con handshake TCP
  (evidence/puertas-egreso.log). Seccomp aplicado REALMENTE sin privilegios
  (filtro BPF: execve/socket → EPERM con baseline de atribución,
  evidence/seccomp-nftables.log); nftables NO COMPROBADO (sin
  CAP_NET_ADMIN — evidence/ENTORNO.md).
- **C2 Nivel 1**: crate moev-relay (protocolo discovery/relay/attestation,
  blake3 end-to-end) + PIPELINE OK entre 2 nodos (procesos Linux loopback
  TCP) con 8 chunks/8 attest/8 acks (evidence/pipeline-nivel1.log); el
  pipeline halló y corrigió 2 bugs del harness (BufReader desechado, \n
  faltante). Firmware ESP32 no_std: skeleton con protocolo byte-idéntico
  (vector dorado blake3 verificado) — NO COMPILADO/NO COMPROBADO
  (firmware/esp32-relay/README.md). Nivel 2/3: NO COMPROBADO (sin hardware).
- **C3 pentest** (evidence/pentest-caos.log): receipts tamper/remove-middle/
  invalid-sig DETECTADO; truncado de cola NO DETECTADO (ISS-1); consenso
  voto doble/no-miembro/firma inválida/altura reciclada DETECTADO; DHT
  Sybil/eclipse NO DETECTADO (ISS-3: 58 Sybil, eclipse 5/5); puerta
  BLOQUEADO×2.
- **C4 caos** (5 escenarios, MTTD con Instant): value/omission/latency/
  partition/crash-breaker — 5/5 DETECTADO tras 2 mejoras del Monitor
  (cota física vram + staleness) y del ledger (registra acción guardada/
  escalada); MTTD <5 s medido; MTTR del breaker en reloj simulado (nota
  honesta) (evidence/pentest-caos.log + evidence/agent-tests.log).
- **Gobierno**: SILENCIO.md retroactivo iter-8 (7 filas) + filas iter-9;
  fuentes no verificables RETIRADAS y sustituidas por fuentes verificadas
  (Kephart&Chess 2003 IEEE Computer 36(1); Cheng et al. 2009 LNCS 5525;
  NUREG-0492; Helmert JAIR 2006) — SUPUESTOS S-50 corregido;
  evidence/ENTORNO.md + evidence/PARALELISMO.md; docs/PENTESTING_PLAN.md +
  docs/CHAOS_PLAN.md; ISSUES.md (ISS-1, ISS-3 abiertos).

## [0.2.2] — v1.3-diseño: Agente Reactivo Determinista (MAPE-K) — 2026-12-09

- **docs/AGENT_REACTIVE_DESIGN.md**: arquitectura MAPE-K completa (C1-C5+C7),
  árbol de fallos de 6 reglas, 7 acciones tipadas, FSM, presupuesto (<100 ms,
  ≤100 MB, ≤5 % CPU), modos de operación.
- **config/agent_rules.toml + config/agent_actions.toml**: reglas y acciones
  versionadas, parseadas por el motor (embebidas en el crate vía include_str).
- **docs/ISOLATION_MATRIX.md + NETWORK_POLICY.md**: tiers REALES por
  plataforma (sin microVM en Windows/Android), allowlist de egreso con 3
  destinos y DNS pinning.
- **crate moev-agent (nuevo)**: Monitor (serde estricto deny_unknown_fields),
  Analyze (clasificador puro determinista), Plan (FSM backoff/breaker),
  Execute (sandbox tipado: sin shell/sockets/binarios POR CONSTRUCCIÓN),
  Verificador determinista (golden state, rollback ≤30 s), ledger firmado
  ed25519+blake3 con hash chain, allowlist de egreso default-deny.
- **Tests (26 verdes)**: 17 unitarios + 6 fault-sim (actualización rota con
  reparación exitosa Y revertida ≤30 s, breaker→escalado, bizantino, red,
  overload, stage 1 no ejecuta) + 2 propiedades proptest (determinismo 100 %)
  + bench del bucle: 1000 iteraciones en 215 ms → 0.215 ms/iter (criterio
  <100 ms ✓). Clippy pedantic+nursery exit 0.
- **scripts/nftables-moev.sh + scripts/seccomp-moev.json**: endurecimiento
  kernel entregado y documentado (verificación real en host objetivo, S-51).

## [0.2.1] — iter-7: cierre del release-only + Miri verde + saldo CU — 2026-12-08

- **T1**: sin bug release-only del motor; causa aislada (harness F1-2
  corregido en iter-5) + hallazgo S-49 (PROPTEST_CASES ahora funcional).
- **T2**: Miri scoped 4/4 stages exit 0 (core lib 6 tests, ffi, consensus,
  node bins); dos fixes de script documentados.
- **T5**: tres alternativas de push con errores exactos + canal público
  FUNCIONANTE (tmpfiles.org) + propuesta de pago (evidence/
  push-remotos-v2-errores.txt).
- **CLI**: `moev saldo` — saldo de CU local visible (aportado/consumido/
  saldo), honesto (unidades del log, sin tasas inventadas).
- Suitas de propiedades: corrida definitiva de 1000 casos en curso +
  corridas rápidas de 128 casos (reanudables, ITERACION-7-ESTADO.md).

## [0.2.0] — Arranque de Fase 2 — 2026-12-07

### Añadido
- `moev-consensus`: máquina de estados `HotStuff` pura (bloques, votos Ed25519
  por réplica según el fallback de C1/ADR-015, quórum 2f+1, commit de
  dos-cadenas, view-change con `high_qc`, checkpoints L=100) con 5 propiedades
  × ≥1000 casos y semilla fija.
- `moev-net`: protobuf de control (prost), perfiles de nodo con políticas
  (gracia, guardián, tiers), constantes QUIC §5.1 y endpoint `quinn` detrás de
  la feature `quic`; 4 propiedades × ≥1000 casos.
- `moev-dht`: tabla Kademlia-lite (XOR, buckets, descarte del más lejano),
  bootstrap sin autoridad (S-17); 5 propiedades × ≥1000 casos.
- `DECISIONES.md` ADR-016 (Ed25519 por voto en el corte HotStuff; agregación
  BLS umbral en el corte del beacon).

### Verificado
- Workspace completo: 14 suites verdes (59 tests + 19 propiedades × ≥1000
  casos), clippy pedantic+nursery **0 errores/0 avisos**, fmt limpio.
- Fuzzing F1 re-corrido con harnesses revisados: 3 × 10⁶ iteraciones sin
  crashes de librería (harness anterior clasificado como bug del harness en
  `evidence/fuzz-resultados.txt`).

## [0.2.2] — v1.3-diseño: Agente Reactivo Determinista (MAPE-K) — 2026-12-09

- **docs/AGENT_REACTIVE_DESIGN.md**: arquitectura MAPE-K completa (C1-C5+C7),
  árbol de fallos de 6 reglas, 7 acciones tipadas, FSM, presupuesto (<100 ms,
  ≤100 MB, ≤5 % CPU), modos de operación.
- **config/agent_rules.toml + config/agent_actions.toml**: reglas y acciones
  versionadas, parseadas por el motor (embebidas en el crate vía include_str).
- **docs/ISOLATION_MATRIX.md + NETWORK_POLICY.md**: tiers REALES por
  plataforma (sin microVM en Windows/Android), allowlist de egreso con 3
  destinos y DNS pinning.
- **crate moev-agent (nuevo)**: Monitor (serde estricto deny_unknown_fields),
  Analyze (clasificador puro determinista), Plan (FSM backoff/breaker),
  Execute (sandbox tipado: sin shell/sockets/binarios POR CONSTRUCCIÓN),
  Verificador determinista (golden state, rollback ≤30 s), ledger firmado
  ed25519+blake3 con hash chain, allowlist de egreso default-deny.
- **Tests (26 verdes)**: 17 unitarios + 6 fault-sim (actualización rota con
  reparación exitosa Y revertida ≤30 s, breaker→escalado, bizantino, red,
  overload, stage 1 no ejecuta) + 2 propiedades proptest (determinismo 100 %)
  + bench del bucle: 1000 iteraciones en 215 ms → 0.215 ms/iter (criterio
  <100 ms ✓). Clippy pedantic+nursery exit 0.
- **scripts/nftables-moev.sh + scripts/seccomp-moev.json**: endurecimiento
  kernel entregado y documentado (verificación real en host objetivo, S-51).

## [0.2.1] — iter-7: cierre del release-only + Miri verde + saldo CU — 2026-12-08

- **T1**: sin bug release-only del motor; causa aislada (harness F1-2
  corregido en iter-5) + hallazgo S-49 (PROPTEST_CASES ahora funcional).
- **T2**: Miri scoped 4/4 stages exit 0 (core lib 6 tests, ffi, consensus,
  node bins); dos fixes de script documentados.
- **T5**: tres alternativas de push con errores exactos + canal público
  FUNCIONANTE (tmpfiles.org) + propuesta de pago (evidence/
  push-remotos-v2-errores.txt).
- **CLI**: `moev saldo` — saldo de CU local visible (aportado/consumido/
  saldo), honesto (unidades del log, sin tasas inventadas).
- Suitas de propiedades: corrida definitiva de 1000 casos en curso +
  corridas rápidas de 128 casos (reanudables, ITERACION-7-ESTADO.md).

## [0.2.0] — v1.2: el Prefill como Núcleo — 2026-12-08

### Nuevo crate `moev-prefill`
- Chunking causal (8K–32K) con invariante probado (suma = `LL`, proptest).
- `KV` comprimida: `Int8` y `SplitZip` 4-bit (0,5 B/elem) con escala por
  bloque de 512; roundtrip acotado por escala/2; tamaños exactos para 1M
  tokens verificados (33 280 000 001 B con `SplitZip`).
- Ring attention como modelo de coste con cota superior (sin solapado) e
  inferior (solapamiento perfecto).
- Transferencia de `KV` PARALELA (max sobre productores) con contrafactual
  en serie para medir la mejora del diseño.
- Scheduler: `assign_lpt` (homogéneo) y `assign_het` (heterogéneo por
  goodput) — deterministas.
- Simulador `sim.rs` determinista (LCG, semilla 20261208): `TTFT` de
  contexto, pared de cómputo, anillo, `KV`, throughput agregado.
- `bench-prefill`: matriz 4 longitudes × 3 tamaños de pool × 3 anchos de
  banda, JSON reproducible con semilla.

### Perfil de operador prefill-first (C1)
- `moev profile [set prefill|decode|both]` — por defecto `prefill`,
  persistido en `<data-dir>/profile`; verificado con smoke-test.

### Documentación
- `docs/PREFILL_ARCHITECTURE.md` (normativo, 10 fuentes verificadas).
- `docs/PREFILL_BENCHMARKS.md` (números medidos desde el JSON de evidencia).
- `docs/PREFILL_LIMITS.md` (límites honestos de 1M tokens en red voluntaria).

### Calidad (REGLA CERO)
- `cargo test -p moev-prefill`: 15/15 `test result: ok`.
- `cargo clippy --all-targets` pedantic+nursery: 0 errores (workspace).
- `cargo fmt --check`: OK. Selftest del nodo: `SELFTEST OK` tras el cambio.

## [0.1.4] — Iter-5: capa de operador (RF1–RF7) — 2026-12-08

### Documentos normativos (entregables 1–4 del mandato)
- `docs/OPERATOR_EXPERIENCE.md`: instalación 1 comando, perfiles Eco/
  Balanceado/Máximo con degradación a la baja, superficie de 7 comandos.
- `docs/UPDATE_DESIGN.md`: A/B dual-slot (patrón RAUC/SWUpdate), health
  check con selftest real, TUF + Sigstore fail-closed, delta updates.
- `docs/DISCOVERY_AND_BALANCE.md`: DHT Kademlia content-addressed, gossip,
  pool mínimo <60 s [F2], water-filling, saldo de CU, cuarentena de prefill.
- `docs/PORTABILITY_MATRIX.md`: matriz por plataforma con VERIFICADO/CI/
  DISEÑO y comandos exactos; ESP32 solo relay (S-43), WASM solo auditor (S-44).

### Código (entregable 5)
- `installer/install.sh` POSIX (verificado en sandbox, log incluido),
  `installer/Dockerfile.multiarch`, `installer/android/termux-install.sh`.
- `updater/moev-update-daemon.sh` + `updater/healthcheck.sh` (A/B fail-safe).

### CI (entregable 6) y rollback (entregable 7)
- `ci.yml`: + jobs `linux-armv7`, `operator-install`, `android-cross`
  (11 jobs en total; YAML validado).
- `evidence/rollback-simulacion.log`: simulación de actualización rota →
  health check la rechaza, `current` nunca se conmuta (interrupción 0 s).

### Calidad de la iteración
- BUG F1-2 REAL del harness corregido: `prop_adversarial_regressions`
  troceaba a 64 B pero LEAF_SIZE=4096 (árboles de 1 hoja, aserciones
  imposibles) — el "hang" de 1 h era proptest encogiendo el caso roto.
- Clippy pedantic+nursery: 0 errores (24+ fixes con justificación R-16).
- QEMU re-extraído desde Debian pool (Docker Hub 401 anónimo documentado).

## [0.1.3] — Iter-4: persistencia + verificación real — 2026-12-08

### Persistencia (REGLA NUEVA, primero)
- `git` commit del árbol completo (2 commits: iter-3 y restauración) +
  tarball `download/moev-backup-20261208-1711.tar.gz` (81 KB, 8 manifests
  verificados) + `RECOVERY.md` con comandos exactos + `git bundle`
  (`download/moev.bundle`).
- Intentos de push público con ERRORES EXACTOS documentados
  (`evidence/push-remotos-errores.txt`): Codeberg `remote: Not found.`, GitLab
  HTTP 403, GitHub `could not read Username ...: No such device or address`;
  act/podman/nerdctl/docker/cross/cargo-xwin NO_ENCONTRADOS.

### Incidentes y restauración
- El reciclaje borró DENTRO de la sesión el `Cargo.toml` raíz (restaurado
  desde contexto y re-commiteado) y `crates/moev-net/src/quic_config.rs`
  (reconstruido fiel al scaffold congelado; F2 NO avanzó). R-18 elevado: el
  push es el único mitigador real.
- Orquestador `scripts/iteracion.sh` (bash, PIPESTATUS, T1→T3→T4→T2) +
  `scripts/wait-and-run.sh` que espera la toolchain y ejecuta todo con logs
  por etapa en `evidence/iteracion.log`.

### Auditoría de reconstrucción
- `evidence/AUDITORIA-RECONSTRUCCION.md`: código vs normativa superviviente
  (§5.3/§6/§7.2/§11.4). 2 divergencias ⚠ documentadas para arbitraje del
  operador (cruzada intra-ronda; `verify_chain` estructural sin firmas),
  ambas fijadas por el fichero de propiedades superviviente.

## [0.1.2] — Cierre real de Fase 1 (T1–T5) — 2026-12-08


### Hecho crítico
- El sandbox se recicló y perdió `moev-core/src`, `moev-ffi`, `moev-node`,
  `benches/`, harnesses de fuzz y `scripts/`. Reconstrucción completa guiada
  por el fichero de property tests superviviente como especificación
  (R-18). Toda la evidencia anterior se re-ejecuta sobre el código
  reconstruido; los logs del 2026-12-07 quedan como históricos.

### T1 — CI externa (Camino B: sin credenciales)
- `.github/workflows/ci.yml` NUEVO con los 8 jobs del mandato (x86_64,
  aarch64, windows-msvc, windows-gnu, android-aarch64, android-armv7, miri,
  fuzz), validado YAML. `act` imposible en sandbox (sin docker) — la
  validación local equivalente: los comandos de los jobs linux/miri/fuzz son
  exactamente los ejecutados en el sandbox. Comando exacto de push + fecha +
  criterio de pase: ESTADO-FASE1 §5 (cinco columnas).

### T2 — Miri alcance declarado
- `scripts/miri-scoped.sh`: core --lib (sin property tests, S-36), ffi
  COMPLETO, consensus --lib, node --lib. Checklist manual de los 3 bloques
  unsafe como sustitución de las propiedades bajo Miri.

### T3 — Auditoría de propiedades
- `evidence/AUDITORIA-PROPIEDADES.md`: conteo canónico 26 (antes "19"/"13"
  erróneos); AUDIT-1 (rama vacua en cross_check → aislamiento real de
  RootMismatch con último receipt re-firmado); AUDIT-2 (clave por índice
  plano → por campo stage). Nueva `prop_adversarial_regressions` (clamp,
  promoción None, bytes del primer receipt, cruzada aislada).
- Semántica fijada y documentada: `verify_chain` es estructural (sin firmas);
  la cruzada aplica solo DENTRO de la misma ronda (§5.3).

### T4/T5 — Plan de desbloqueo y estado
- ESTADO-FASE1 §5: cinco columnas (bloqueo/responsable/comando/fecha/criterio)
  para Windows MSVC+MinGW, Android arm64+armv7, repo+CI, Miri y BLS en
  silicio. Windows/Android: REQUIERE-HUMANO. R-17, R-18, S-36, S-37 nuevos.
- Fase 2 CONGELADA con backlog P1/P2/P3 (ESTADO-FASE2).

## [0.1.1] — Cierre honesto de Fase 1 — 2026-12-07



### Estado
- **Fase 1 BLOQUEADA, no terminada**: Windows (MSVC/MinGW) y Android requieren
  ejecución real que este sandbox no puede dar (sin docker/sudo/Wine/emulador,
  verificado 2026-12-07). Plan de cierre con fechas y responsables en
  `evidence/ESTADO-FASE1.md` §7.

### Añadido
- Property tests `tests/properties.rs`: 11 propiedades × ≥1000 casos con semilla
  fija (Merkle: inclusión/exclusión/promoción/forja; receipts: manipulación de
  cuerpo y firma, verificación cruzada; cuantización: roundtrip con cotas y
  conservación de argmax; comité: sesiones K=1..4 con igualdad a la referencia
  densa y detección de receipt inválido). Reducción a 16 casos bajo Miri (S-35).
- Selftest ejecutado y verde en **armv7 bajo qemu-arm** (además de aarch64).
- Checklist manual de los 3 bloques `unsafe` de `moev-ffi` (ESTADO-FASE1 §4).
- Clasificación honesta de crashes de fuzzing: librería vs harness (R-16).

### Corregido
- Cuatro propiedades mal formuladas (rango de escala fuera del representable,
  mutación sobre promoción `None`, bytes del primer receipt) — eran bugs del
  test, no de la librería.

## [0.1.0] — Fase 1 (núcleo portable) — 2026-12-07


### Añadido
- Workspace Rust con `#![forbid(unsafe_code)]` salvo `moev-ffi`: `moev-core`
  (códec Int8 §5.1, árbol Merkle BLAKE3-256 con hojas de 4 KiB y pruebas de
  inclusión, receipts encadenados Ed25519 de 193 B con verificación cruzada
  `in_root`/`out_root`, TinyMoE sintético determinista, comité local de K etapas
  con receipts firmados, motor de verificación especulativa con draft model,
  auditoría por recomputo `MOEVLOG1`), `moev-ffi` (wrappers de búfer con
  `SAFETY` probados con Miri, declaraciones llama.cpp y JNI acotadas por
  features) y `moev-node` (binario `moev` con `selftest/bench/audit/client/node`
  + cdylib `libmoev` para Android).
- Traits de plataforma con implementaciones POSIX (Linux/Android), Windows y
  `sim` determinista: reloj, entropía (`getrandom`, sin degradación silenciosa),
  almacenamiento atómico (temporal+rename, permisos 0o700) y logs.
- CI externa (`.github/workflows/ci.yml`): matriz linux-x86_64 / aarch64-QEMU /
  windows-msvc / windows-gnu / android (NDK, feature `jni`) con fmt, clippy
  pedantic+nursery `-D warnings`, tests, Miri, fuzzing 10⁶ por objetivo y ASan.
- `scripts/ci-local.sh` (reproduce la matriz localmente) y
  `scripts/get_qemu_static.py`.
- Correcciones obligatorias del mandato F1: C1 (ADR-015, medición BLS/Ed25519
  nativo + qemu-aarch64 con proxy de factor de emulación y evidencia en
  `benches/bls-bench/results/`), C2 (ADR-013, fondo de arranque, Tabla E del
  script, S-31), C3 (ADR-014, Tier A no disponible en Android, S-33), C4
  (`docs/ADR-003_blinding.md`, derivación formal con contraejemplo exacto).

### Verificado en este entorno (evidencia local, Linux x86_64)
- `cargo test`: 37 tests + 2 proptest suites, todas verdes.
- `cargo clippy --all-targets -- -D warnings -W clippy::pedantic -W clippy::nursery`: **0 errores**.
- `cargo fmt --all --check`: limpio.
- Miri (`cargo +nightly miri test -p moev-core`): sin UB.
- Fuzzing: 10⁶ iteraciones por objetivo (parse_activation, parse_receipt,
  verify_merkle_proof) **sin crashes**.
- Cross aarch64-musl estático (rust-lld, BLAKE3 puro) y `moev selftest` **verde
  bajo qemu-aarch64** (α=0,682, b=3,73 con draft 6 bits — reproduce empíricamente
  el supuesto α=0,7/b=3,8 de la v1.1 §3.3).
- `cargo check --all-targets` limpio para x86_64-pc-windows-msvc,
  aarch64-linux-android y armv7-linux-androideabi.
- Pendiente de CI externa (REGLA CERO): runs verdes de la matriz en GitHub
  Actions (Windows nativo, Android NDK, miri/fuzz en runners); esta Fase 1 NO se
  declara "terminada" hasta que esos runs existan. Evidencia local registrada en
  `evidence/`.

## [1.1] — 2026-12-07 (Fase 0)


### Añadido
- **§9 Coordinación BFT real:** guardianes HotStuff 3 fases (3f+1 réplicas, commit 2f+1, QCs de
  firma umbral BLS12-381 con fallback Ed25519, view-change, checkpoints cada L=100, recuperación
  por snapshot certificado), modelo de amenaza, análisis de seguridad/vivacidad, coste de
  mensajes (25/bloque con n=7 frente a 56 en PBFT), expulsión de guardianes bizantinos y
  pseudocódigo completo de propuesta/prepare/commit/view-change/checkpoint/recuperación.
- **§7.2–7.4 Verificación en capas resistente a adversarios estratégicos:** compromisos Merkle
  BLAKE3-256 por etapa con `in_root`/`out_root` y verificación cruzada entre etapas; beacon de
  QC por ronda que hace el muestreo no anticipable (corrige la semilla-in-PLAN de la v1.0);
  muestreo adaptativo `p = clamp(p0·risk, 0,01, 0,5)` con tabla de perfiles; redundancia
  selectiva en espejo con probabilidad 1 para nodos nuevos/alto valor; ventana de fraude de
  24 h; pseudocódigo challenge/verdict; análisis de EV del adversario estratégico
  (equilibrio 4,2·10⁻⁶ vs p_min 0,01).
- **§7.5 Privacidad con coste explícito:** tiers A (TEE + attestation remota, primario de
  producción, overhead 5–15 %, attestation 100–300 ms 1×/sesión, disponibilidad declarada),
  B (división de sensibilidad + no colusión; blinding rechazado con demostración en ADR-3),
  C (público); trilema privacidad–latencia–coste documentado; precios ×1,25/1,0/0,9.
- **§8.4–8.5 Economía CU:** fianzas (10/50 CU), ventana de fraude, bloqueo de ganancias,
  tabla de slashing automática en la ledger app, τ_audit = 3 % con excedente quemado,
  precios por tier.
- **§5.1/§10.1 Término T_stream:** logits Int8 de la primera posición rechazada contabilizados
  en la fórmula de latencia (la v1.0 no los desglosaba).
- **§6.4–6.5–6.6** pseudocódigos normativos de formación de comité, contrato de etapa y
  migración/reconstrucción.
- **§11.2 Portabilidad estricta y cero errores** como criterios de aceptación de primera clase
  (Linux/Windows/Android, un binario + cdylib, `forbid(unsafe_code)` salvo `moev-ffi`,
  fuzzing/Miri/TSan/clippy pedantic).
- **Documentos de gobierno:** `SUPUESTOS.md` (S-1..S-30 + E-1/E-2), `DECISIONES.md`
  (ADR-001..012), `RIESGOS.md` (R-1..R-14), `docs/tablas_presupuesto_v1.1.md` generado por
  `calculos_moev.py`.
- **Referencias verificadas [B1]–[B10]** (HotStuff, PBFT, Tendermint, SEV-SNP, TDX, NVIDIA CC,
  blst, quinn, iroh, BLAKE3).

### Cambiado
- Receipt: hash plano BLAKE3-128 → compromisos Merkle BLAKE3-256 con `in_root`, `out_root`,
  `n_leaves` (193 B).
- Muestreo de auditoría: fijo 2–5 % anticipable → adaptativo 1–50 % no anticipable (beacon).
- Fórmula de latencia v1.1 con `T_stream`; valores GPU suben 1,6–2,6 ms/token; degradado
  81,0→83,0 / 167,7→169,8 / 455,9→458,0 ms/token (sigue cumpliendo ≤500).
- Guardianes Raft → HotStuff BFT (finalidad explícita, slashing de guardianes).
- w_modelo de la clase 40B definido como 2,0 (interpolación declarada, S-16).

### Corregido
- Tabla de capacidad de la v1.0 (doble conteo de nodos): política 70/10/10/10 + r_s ≥ 2 para
  producción; 100 nodos → 3 comités 20B (r_s=2), techo físico 10 como cota no producible.
- Perfiles V_u declarados explícitamente (1,8/7,0 GB); tamaño máximo de modelo a RTT 10 ms:
  ~240,7 GB (v1.0: ~239 por redondeo de 0,7·1,8).
- KV por etapa para contexto 8k (MoE-20B, K=10): 161,1 MB decimales — coincide con la v1.0; el
  guion anterior mezclaba MiB/MB en la re-validación.

## [1.0] — documento de origen (entregado aparte, no reeditado aquí)

- Especificación base: leyes físicas (§3), arquitectura de 8 componentes (§4), transporte y
  receipts (§5), MoE distribuido (§6), esquema criptográfico (§7), CU (§8), fallos con Raft
  (§9), presupuesto de latencia (§10), plan F0–F4 y decisión de lenguaje (§11), criterios de
  aceptación (§12), referencias [1]–[17] (§13).

## [0.3.6] — iter-18 (2026-12-11)

### Firmware / T4-A (T2)
- `firmware/esp32-relay`: primera compilación REAL del firmware xtensa
  (esp-hal 1.3.0 + build-std core/alloc del fork esp-rs v1.100.0.0 +
  crosstool-NG gcc 16.2 con dynconfig + esp-bootloader-esp-idf 0.7.0).
  Radio UART real (framing 0x7E + MAC 6B + len u16 LE), panic handler propio,
  esp_app_desc. ELF 8.548 bytes, exit 0. El ELF bootea en QEMU 9.2.2 (ROM +
  bootloader ESP-IDF 2nd stage verificados en el run 02:07-02:10Z).
- El PIPELINE 8/8 attestations NO se cerró en esta iteración (mandato de
  empaquetado llegó antes): el bloqueo restante es el chip-revision check del
  bootloader (requiere v3.0, qemu emula v0.0; el espflash --min-chip-rev 0.0
  no afectó al header — camino de desbloqueo documentado en ESTADO-18).

### Operación (T1/T3/T4/T5/T6)
- Reciclaje #12: R1 muerto y reiniciado con `nohup setsid` (PID 25703).
- T4: RECOVERY.md con procedimiento real + test de rollback verificado.
- T3.c: B-2 formalizado con coste/tiempo/responsable en BLOQUEOS_EXTERNOS.md.
- T5: cargo audit exit 0 (188 deps, 0 advisories) + dry-run 4 updates
  documentados, decisión de congelar lockfile (D-40).

### Empaquetado (P1-P6)
- Snapshot canónico autocontenido: `moev-iter18-canonico-20261211-0215.tar.gz`
  (bundle de git DENTRO + RELEASE_NOTES.md en la raíz + política de
  exclusiones `docs/PACKAGING_POLICY.md` con verificación cruzada 1/380
  ficheros excluidos, 0 críticos perdidos, sha256 registrado).
