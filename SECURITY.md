# Política de seguridad

## Reportar una vulnerabilidad

**No reportes vulnerabilidades de seguridad en issues públicos de GitHub.**

Usa el canal privado de GitHub: pestaña **Security** → **Report a
vulnerability** (GitHub Security Advisories) en este repositorio. Eso abre
una advisori privada visible solo para el equipo de mantenimiento.

## Qué incluir en el reporte

- Componente afectado (crate, binario o script) y versión/iteración
  (versión soportada actualmente: **iter-65** / `iter-65-hardened` gateway + `ADR-022..025`).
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
| iter-65 (actual) | Sí |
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
- **Consenso HotStuff-2 endurecido (`ADR-022`, `iter-59a` + `iter-63`)**:
  `SafeNode`, quórum `2f+1` de view-change (TC), enlace criptográfico de
  `high_qc`, `FUTURE_HEIGHT_WINDOW`, bloqueo de doble propuesta conflictiva
  entre vistas sin QC (`local_voted_height`, `PR #29`) y caos bizantino 30 %
  (`n=13, f=4`).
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

Una vulnerabilidad en cualquiera de estos cuatro puntos es crítica por
defecto.

## Higiene de repositorio público

- Nunca hagas commit de claves API, tokens, `receipt-key.bin` ni ficheros
  `.moevlog` de sesión (ver `.gitignore`).
- **Gateway, economía de clúster (`ADR-023`, `iter-56`) y log de transparencia (`RFC-6962-BLAKE3`, `iter-55b` → `iter-56e`)**:
  el gateway almacena únicamente digestos SHA-256 en el keychain del SO
  (fallo cerrado ante digesto corrupto), valida cuerpos JSON con tope de
  `2 MiB` (`413 Content Too Large`), autentica antes de deserializar (Bearer
  *case-insensitive* RFC 9110), desactiva redirecciones HTTP (`.redirects(0)`),
  acota líneas SSE upstream a `1 MiB`, rechaza userinfo/query/fragmento en
  `backend_url`, serializa líneas de auditoría con `serde_json` y rechaza por
  defecto cualquier bind no-loopback. Las liquidaciones de clúster se escriben
  en `SessionLog kind = 3` (`CLCR1`) con conservación exacta (`cero inflación`);
  `shards_merkle_root` sigue en `[0; 32]` hasta integrar firma por worker en
  `ggml-rpc`. El log de transparencia aplica `MAX_TRANSPARENCY_LEAVES = 65_536`
  en modo **fail-closed** (`503` al llenar el tope) y conserva `index_by_id`
  hasta el límite completo (`FE-11`), pero sigue siendo **volátil en memoria
  (`log_persisted: false`)**: un reinicio devuelve `tree_size = 0` (persistencia
  en `.moevlog` + marca alta monotónica siguen pendientes en roadmap). Los
  verificadores deben fijar `pubkey_hex` fuera del JSON y ejecutar los 3 pasos
  documentados en [`moev/docs/TRANSPARENCY.md`](moev/docs/TRANSPARENCY.md).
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