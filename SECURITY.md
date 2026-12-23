# Política de seguridad

## Reportar una vulnerabilidad

**No reportes vulnerabilidades de seguridad en issues públicos de GitHub.**

Usa el canal privado de GitHub: pestaña **Security** → **Report a
vulnerability** (GitHub Security Advisories) en este repositorio. Eso abre
una advisori privada visible solo para el equipo de mantenimiento.

## Qué incluir en el reporte

- Componente afectado (crate, binario o script) y versión/iteración
  (versión soportada actualmente: **iter-72** / `iter-72-final` gateway + `ADR-022..025`, `PR-I..PR-O`).
- Reproducción paso a paso: comando, entrada, salida observada.
- Plataforma: SO, arquitectura (x86_64/aarch64/otra), y si hubo modelo real
  o mock.
- Evaluación de impacto: qué puede lograr un atacante (forjar receipts,
  liquidar crédito no autorizado, sortear el comité, denegación de
  servicio, escape de aislamiento...).
- Si se conoce, la corrección sugerida o al menos la causa raíz sospechada.

## Versiones soportadas

| Versión | Soportada |
| --- | --- |
| iter-72 (actual) | Sí |
| Iteraciones anteriores | No |

Los arreglos de seguridad entran en la iteración actual; no hay ramas de
backport a iteraciones anteriores.

## El núcleo de seguridad del proyecto

El modelo de seguridad de MoEV descansa en la verificación criptográfica
del trabajo:

- **Receipts firmados Ed25519**: cada etapa de inferencia produce un
  receipt firmado por el nodo que hizo el trabajo; el comité verifica la
  firma antes de liquidar crédito.
- **Enlaces Merkle/BLAKE3**: los receipts se encadenan con enlaces Merkle
  sobre BLAKE3, de modo que alterar etapas anteriores es detectable.
- **Comité local**: el crédito (CU, entero) solo se liquida tras la
  verificación del comité; ningún nodo liquida su propio crédito.
- **Determinismo (alcance real `ADR-014` + enmienda `iter-57e`)**: la
  canonicidad bit a bit de receipts del núcleo entero/Int8 está verificada
  entre arquitecturas CPU (`x86_64` vs `aarch64`, Q5). En inferencia de modelo
  real vía `moev-ffi`, la igualdad bit a bit rige **únicamente entre nodos de
  la misma clase de hardware/backend** (`CPU↔CPU` o `GPU_T4↔GPU_T4`): en
  `iter-57e` (`moev/evidence/iter57e-colab-t4-ffi-ngl.log`), `CPU` vs `CUDA
  sm_75` coincidieron en `5/8` tokens pero divergieron (`EXACT_TOKENS=false`,
  `EXACT_STATE_ROOT=false`, `EXACT_RECEIPT=false`) por orden de reducción
  FP16/MMQ. **No mezcles nodos CPU y GPU en un comité de verificación bit a
  bit** (ver `ADR-024 §5`); desde `iter-58a` (`PR #22`) el scheduler
  `LocalCommittee::for_class` / `new_for_class` exige homogeneidad por
  `HardwareClass` (cableado en `moev-node`, `moev-core::planner` y
  `gpu_en_comite.rs`).
- **Consenso HotStuff-2 endurecido (`ADR-022`, `iter-59a` + `iter-63` + `iter-67`)**:
  `SafeNode`, quórum `2f+1` de view-change (TC), enlace criptográfico de
  `high_qc`, `FUTURE_HEIGHT_WINDOW`, bloqueo de doble propuesta conflictiva
  entre vistas sin QC (`local_voted_height`, `PR #29`), `sign_new_view()` sin
  adelantar `self.view` antes de quórum `2f+1`, guardia `on_proposal_from_leader`
  contra líderes suplantados (`PR #33`) y caos bizantino 30 % (`n=13, f=4`).
- **Transporte P2P, beacon público y pruebas compactas (`iter-67`–`iter-68`)**:
  `moev daemon` unificado sobre **QUIC TLS 1.3 mTLS** (`quinn 0.11` + `rustls 0.23`,
  certificados Ed25519 X.509 v3 / PKCS#8 en Rust puro, `PeerTrust::Allowlist`);
  beacon **`drand quicknet`** verificado con firmas **BLS12-381 RFC 9380**
  (`drand-verify 0.6`, `DRND1`, `kind = 7`, pre-filtro `SHA-256` antes del
  pairing; polling opt-in en segundo plano cableado desde `iter-72`, 60 s con
  backoff exponencial hasta 5 min, verificado en vivo contra la ronda mainnet
  `35081333` e hidratado offline — `single-gateway-blake3-fallback` si
  `drand_relays` está vacío y no hay `DRND1` válido hidratado desde `.moevlog`); compromisos **`TOPLOC` `TPLC1`** sobre
  $\mathbb{F}_{2^{31}-1}$ (`moev-core::toploc` + `moev-ffi`); recibos de
  shard **`SHRD2`** (`MOEV-SHARD-2`, `AttestationMode` explícito) en
  `moev-core` + `moev-rpc-shim`; y `POST /v1/cluster/receipt` (actualmente
  `ShardReceipt` v1) con `shards_merkle_root != [0; 32]`, claves pineadas y
  anti-replay `(cluster_id, session_id)`.
- **Auditoría adaptativa (`iter-60` + `iter-63` + `iter-65`)**:
  `moev-core::audit` (`S-15/18/28/29/31`), `SessionLog kind = 4` (`AUDV1`) y
  endpoints `/v1/audit/{status,challenge,verdict}` con `verify_strict`,
  recomputación canónica de `challenge_id`, allowlist opcional
  `audit_allowed_pubkeys`, deduplicación de replay y tope `MAX_AUDIT_EVENTS = 10_000`.
- **Privacidad honesta (`ADR-025`, `iter-61` + `iter-65`)**:
  `PrivacyTier::TierA` es **siempre fail-closed** sin quote TEE real de
  hardware (`tee_attested: false` estructural en `/health`, incluso si TOML
  fija `tee_tier_a = true`); `TierB` es el default honesto con rotación `S-26`
  cada 50 rondas y divulgación explícita de `arXiv:2507.16372` /
  `arXiv:2606.16461` tanto en `/v1/chat/completions` (no-stream y SSE) como en
  `/message`.
- **Hardening de red e IMDS (`iter-59b` + `iter-65`)**: `moev-gateway`,
  `scripts/join-rpc-worker.{sh,ps1}`, `scripts/cluster_llama_rpc.py` y
  `scripts/soak_cluster.py` bloquean `169.254.0.0/16` (incluido
  `::ffff:169.254.169.254` y `::169.254.169.254`), `100.100.100.200`,
  `fd00:ec2::254`, `fe80::/10`, IPv4 numéricas no canónicas (decimal/octal/hex),
  `0.0.0.0`, `::` y multicast; `/metrics` (OpenMetrics `0.0.4`, protegido por
  `auth_mw`) usa `MatchedPath` de baja cardinalidad; respuestas incluyen
  `X-Content-Type-Options: nosniff` y `Cache-Control: no-store`.

Una vulnerabilidad en cualquiera de los puntos anteriores es crítica por
defecto.

## Higiene de repositorio público

- Nunca hagas commit de claves API, tokens, `receipt-key.bin` ni ficheros
  `.moevlog` de sesión (ver `.gitignore`).
- **Gateway, economía de clúster (`ADR-023`, `iter-56`) y log de transparencia (`RFC-6962-BLAKE3`, `iter-55b` → `iter-69`)**:
  el gateway almacena únicamente digestos SHA-256 en el keychain del SO
  (fallo cerrado ante digesto corrupto), valida cuerpos JSON con tope de
  `2 MiB` (`413 Content Too Large`), autentica antes de deserializar (Bearer
  *case-insensitive* RFC 9110), desactiva redirecciones HTTP (`.redirects(0)`),
  acota líneas SSE upstream a `1 MiB`, rechaza userinfo/query/fragmento en
  `backend_url`, serializa líneas de auditoría con `serde_json` y rechaza por
  defecto cualquier bind no-loopback. Las liquidaciones de clúster se escriben
  en `SessionLog kind = 3` (`CLCR1`) con conservación exacta (`cero inflación`);
  `POST /v1/cluster/receipt` exige `shards_merkle_root != [0; 32]`, claves
  pineadas y anti-replay `(cluster_id, session_id)` (el sidecar loopback
  `moev-rpc-shim` declara honestamente `AttestationMode::RpcSidecar`).
  El log de transparencia (`RFC-6962-BLAKE3`) aplica `MAX_TRANSPARENCY_LEAVES = 65_536`
  en modo **fail-closed** (`503` al llenar el tope), conserva `index_by_id`
  hasta el límite completo (`FE-11`) y desde `iter-66` (`R-28`, `PR #32`) se
  **persiste en `.moevlog`** (`CTLF1` `kind = 5`, `CTSH1` `kind = 6`, lock
  exclusivo `<log>.lock`) con marca alta monotónica externa `<log>.hwm`
  (`log_persisted: true` cuando opera con `session-log`). Los verificadores
  deben fijar `pubkey_hex` fuera del JSON y ejecutar los 3 pasos documentados
  en [`moev/docs/TRANSPARENCY.md`](moev/docs/TRANSPARENCY.md).
- **Cadena de suministro y releases (`iter-66`–`iter-69`)**:
  `moev/.cargo/audit.toml` solo mantiene `RUSTSEC-2026-0620` (`curve25519-dalek`
  AVX-512 no compilado, `R-29`); `R-30` (`quick-xml 0.30.0`) quedó cerrado al
  migrar `moev-desktop` a `eframe`/`egui 0.38.1` (`quick-xml 0.41.0`). Los
  artefactos de release se firman con **Sigstore OIDC keyless** (Fulcio + Rekor)
  y atestación SLSA en [`.github/workflows/release.yml`](.github/workflows/release.yml)
  (sin HSM físico ni auditoría externa independiente todavía).
- GitHub secret scanning, push protection y Dependabot están activos en
  `Forja-orca/MoEV-V2`.

## Notas de alcance

- `moev-ffi` enlaza contra un llama.cpp PINADO (commit en `pins/`); las
  vulnerabilidades del llama.cpp upstream se reportan al proyecto llama.cpp,
  pero si afectan al camino de verificación de MoEV, repórtalas también
  aquí.
- La cadena de suministro (auditoría `cargo audit` en CI, dependencias
  pineadas con `--locked`) forma parte de la defensa; los avisos de
  dependencias que afecten al workspace están dentro del alcance.

## Respuesta

El objetivo es acusar recibo del reporte y dar una evaluación inicial en
plazo razonable. La divulgación pública se coordina con quien reporta una
vez que hay arreglo disponible.