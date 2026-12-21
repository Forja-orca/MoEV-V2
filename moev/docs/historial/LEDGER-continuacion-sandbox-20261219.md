Iteración 32 — 2026-12-13 (iter-28 cerrado con el operador + ISS-8b cerrado en el motor)
- **Contexto**: el operador RESTAURÓ el tar canónico v12
  (upload/moev-iter27-canonico-20261213(1).tar.gz → 25.143.904 B, sha256
  2d757021… byte-exacto contra sidecar y _meta.json) y aportó el ZIP
  MOEV_v12_completo.zip (26.775.339 B, sha 048999ab…, 625 ficheros). La
  cadena de custodia queda re-sellada sin reconstrucciones.
- **T0 ronda 2 (evidencia exacta)**: tmpfiles.org acepta el binario
  (HTTP 200) pero la descarga devuelve HTML de 2.876 B (302 → página, sin
  round-trip de sha); 0x0.st y transfer.sh connection timeout; file.io
  timeout a 300 s. VEREDICTO: TAR_UPLOAD_BLOCKED (ronda 2),
  evidence/T0-tar-publico.log. Canal durable ADOPTADO: el repo GitHub.
- **GitHub DESBLOQUEADO (B-10 resuelto)**: el 403 "Resource not accessible
  by integration" de iter-31 desapareció tras ampliar el operador el
  alcance del App. Primer commit REAL del proyecto:
  a5d770b (review/v12/README.md). La carpeta UNA queda publicada en
  github.com/Forja-orca/MoEV/tree/main/review/v12.
- **T1 plan B por bytes**: MOEV_REVIEW_part_01..04_of_04.md (2.001.993 /
  2.001.993 / 2.001.992 / 2.001.993 B; ≤2,5 MB), cabecera verbatim
  "part N of M, bytes [a..b], files [x..y]", un solo nivel, sin grupos
  lógicos. Recomposición (quitar línea 1 + concatenar) = 8.007.971 B
  byte-idénticos al MOEV_REVIEW_TODO.md canónico. evidence/T1-review-package.log
- **T2 RE-CONFIRMADO**: contra el tar restaurado, 485/485 bloques de texto
  BYTE A BYTE + 68/68 binarios por sha → REVIEW_RECONSTRUYE_V12; cadena de
  4 partes también verificada. evidence/T2-reconstruccion.log
- **LAB — ISS-8b CERRADO**: la ventana make-before-break W=2 s ya es motor
  y contrato: crates/moev-core/src/rotation/mbb.rs (MbbPlan con validación
  demostrable μ_A+μ_B ≥ λ y W ≥ W_min = H+3·RTT; MbbHandoff simulador
  determinista xorshift64*; sin dependencias nuevas; unsafe prohibido) +
  tests/rotation_iss8b_mbb.rs (criterios a-d) + HANDOFF_CONTRACT §8.1.
  Suite completa moev-core: 75/75 verde (12 binarios, 0 fallos) — probada,
  debugueada, verificada y confirmada dentro del conjunto.
  evidence/T1-iss8b-mbb.log
- **Docs**: ISSUES.md ISS-8b → CERRADO; DECISIONES.md ADR-019 [D]
  actualizada (propuesta → motor+contrato); RELEASE_NOTES iter-32.
- **Veredicto**: ENTREGA_CERRADA_ITER_28 + ISS8B_CERRADO — el bucle
  fractal E→B→A→D→C está completo en las cinco piezas; el canal público
  durable es la carpeta review/v12 del repo (el binario viaja por el ZIP
  del operador con su sha sellado).

## Iteración 33 — 2026-12-13 (ITERACIÓN 28 cerrada: entrega pública del paquete de revisión v12)
- **T0 (bloqueante) — TAR_UPLOAD_BLOCKED, errores exactos por servicio**:
  cadena prescrita tmpfiles→0x0.st→file.io→transfer.sh con round-trip sha256
  (éxito solo si el GET devuelve los bytes EXACTOS del tar): tmpfiles sube
  (HTTP 200) pero su /dl/ devuelve HTML de 2.873 B (sha MISMATCH — reproduce
  la ronda 1); 0x0.st y transfer.sh: Network unreachable (Errno 101, salida
  del sandbox); file.io: HTTP 200 con la landing HTML en vez del JSON de su
  API. Disciplina de salida aplicada: veredicto + error EXACTO de cada
  servicio en evidence/T0-tar-publico.log.
- **T1 — T1_OK**: MOEV_REVIEW_TODO.md (8.007.971 B, sha 6ce432028f02ecb9…)
  troceado en 4 PARTES FIJAS POR BYTES (2.001.993 / 2.001.993 / 2.001.992 /
  2.001.993 B — todas ≤2,5 MB), cabeceras verbatim `part N of M, bytes
  [a..b], files [x..y]`, UN solo nivel, sin troceado anidado, sin grupos
  lógicos (fronteras solo aritméticas), cobertura contigua [0..8007971].
  evidence/T1-review-package.log
- **T2 — REVIEW_RECONSTRUYE_V12**: recomposición independiente (quitar línea
  1 de cada parte, concatenar en orden 1→4) → 8.007.971 B con sha256
  IDÉNTICO al paquete original; cabeceras en orden y rangos contiguos
  verificados. evidence/T2-reconstruccion.log
- **T3 — docs y canal público**: RELEASE_NOTES.md actualizado (iter-33) y
  publicado en github.com/Forja-orca/MoEV junto con el MANIFEST de
  integridad del paquete (evidence/review-v12-MANIFEST.sha256, 553 entradas
  = 485 texto + 68 binarios) y los 4 logs de evidencia (T0-T3). LEDGER.md
  actualizado localmente (esta entrada, canónica para el próximo paquete);
  su push va con la sincronización completa del árbol.
- **Canal de entrega efectivo**: github.com/Forja-orca/MoEV — carpeta
  review/v12 (README de recomposición, evidencias T0-T3, motor ISS-8b con
  mbb.rs + criterios, ROTACION_FRACTAL.md) + partes descargables de la
  sesión; el ZIP del operador MOEV_v12_completo.zip (048999ab81edb666…) lleva
  el tar binario (2d7570216add593ed7d2c66c77c1f0665bee47ebfe97b888f1bc7aab400bc8e1).
  ISS-8b sigue CERRADO (iter-32): ventana MBB W=2 s en motor y contrato.
- **Corrección iter-33 (misma sesión)**: la copia íntegra del MANIFEST
  publicada en GitHub contenía errores de transcripción del canal del agente
  (57.060 B vs 56.975 B canónicos); retirada y sustituida por un puntero con
  las anclas de integridad clave. El manifest canónico (553 entradas) viaja
  dentro del paquete v12 y se verifica con sha256sum -c.
  evidence/T3-docs.log (bloque CORRECCIÓN).

## Iteración 34 — 2026-12-16 (reconfirmación post-reciclaje + empaquetado sellado del paquete iter-33)

- **Reconfirmación fresca en sandbox nuevo**: el toolchain volvió a
  desaparecer con el reciclaje; reconstruido con el método canónico (rustup
  estático + pin 1.100.1, RECOVERY.md) y la suite de moev-core re-ejecutada
  COMPLETA con `cargo test --locked -p moev-core`: 13 binarios OK, **81
  tests verdes, 0 fallos, exit 0**. Refuerza la evidencia del run final
  previo (iter33-entrega/evidence/T2-T3-tests.log, post-fix del assert que
  codificaba el cero). Copia de evidencia moev: evidence/D1b-suite-iter34-
  fresco.log; en el paquete: evidence/T4-suite-fresca-iter34.log.
- **Empaquetado sellado**: MANIFEST.sha256 regenerado sobre iter33-entrega
  (7 ficheros: informe + engine/{iter33_dolores_cierre.rs, mbb.rs} + 3 logs
  de evidencia + oráculo; `sha256sum -c` OK) y zip construido y verificado
  BYTE A BYTE (8 miembros re-leídos del zip y comparados contra el origen):
  `moev-iter33-dolores-regla1porciento.zip` (35.285 B), sha256
  1acc2612ee8d24797ca1da18e8141e9e0f7527dcef162c320da03d7d7bc9b63a, con
  sidecar `.zip.sha256` verificado. El oráculo iter-33 re-ejecutado en el
  sandbox nuevo (cota 2q en dominio: 0 violaciones; cap ≤ r: mejora ×1667).
- **Hallazgo μ_B ≥ λ**: queda PROPUESTO (informe §3, evidencia D1b) para la
  iteración siguiente — la corrección de `MbbPlan::validate()` no se aplica
  en cierre de contrato; el test D1b ya es la barrera cuantitativa que falla
  si alguien aprueba un plan insostenible sin el check.
- **Veredicto**: PAQUETE_ITER33_SELLADO + SUITE_81/81_RECONFIRMADA.

## Iteración 35 — 2026-12-17 (validate() exige μ_B ≥ λ: la ley D1b se convierte en PUERTA + estado del motor en GitHub)

- **La corrección propuesta en iter-34 queda APLICADA** (barrera D1b):
  `MbbPlan::validate()` exige AHORA las dos condiciones de capacidad —
  solape `μ_A + μ_B ≥ λ` (drift ≤ 0, sin cambios) **Y** sostenimiento
  post-solape `μ_B ≥ λ` (NUEVA, frontera INCLUSIVA: `μ_B = λ` es drift 0).
  Justificación cuantitativa: desde el cierre de A (`t ≥ H`) B sirve
  SOLO; con `μ_B = λ(1−ε)` la ley medida por D1b da pico
  `≈ ε·λ·(W−H)` en el solape y crecimiento SIN cota tras `W` → desborde
  del buffer de 1.000. iter-32/33 aceptaban planes de esa clase — la
  propia referencia 6.000/6.000 lo era: ε = 0,4 → pico ≈ ε·λ·(W−H) =
  3.760 > buffer 1.000, y cola no acotada después del cierre de A.
- **API** (`crates/moev-core/src/rotation/mbb.rs`): nuevo
  `MbbError::CapacidadPostSolapeInsuficiente { lambda, mu_b }` y
  `MbbPlan::sostenible_post_solape()`; `viable()` conserva su semántica
  documentada (condición del SOLAPE — sin cambiar llamadores existentes).
  Orden de rechazo fail-closed: capacidad del solape → sostenimiento →
  ventana. Doc de módulo (`rotation/mod.rs`) actualizada.
- **Tests**: nuevo `rotation::mbb::tests::plan_rechaza_b_solo_insostenible_iter35`
  (rechaza la referencia antigua 6.000/6.000 y el déficit ε = 0,12 de
  dolor1b; frontera exacta μ_B = λ aceptada). `dolor1b` verifica ahora
  que la PUERTA rechaza los planes deficitarios y SIGUE midiendo la ley
  con el simulador local (que no pasa por la puerta). La referencia del
  contrato pasa a μ_B = λ = 10.000 — la misma elección que `plan_sim()`
  de `tests/rotation_iss8b_mbb.rs` ya usaba desde iter-33 («Plan
  SOSTENIBLE… B sostiene λ en régimen»); H, W_min, λ·H = 10.600 y
  λ·W = 20.000 NO cambian. Las constantes selladas iter-33 no se tocan.
  **Suite: 82 tests (42 lib + 40 integración) VERDES en debug Y release,
  exit 0 en ambos perfiles** (81 previos + 1 nuevo; toolchain pin 1.100.1).
  → evidence/iter35-mbb-muB-ge-lambda.log ·
  patch: evidence/iter35-mbb-validate-muB-ge-lambda.patch
- **Estado en GitHub (CORREGIDO 2026-12-17)**: la versión anterior de esta
  entrada afirmaba un repo `Forja-orca/MoEV-motor` que NUNCA llegó a
  crearse (verificado por API el 2026-12-17: la cuenta sólo tiene
  `tylluan` y `MoEV`) — afirmación sin log, retirada. Lo REAL, con el
  permiso explícito del operador («subir la última versión total que
  tengamos íntegra») y el plugin GitHub autenticado como Forja-orca
  (resuelve el B-10 de iter-31, 403): empuje ADITIVO del árbol del motor
  COMPLETO a **Forja-orca/MoEV** bajo el prefijo `moev/` — la línea de
  entrega pública existente (LICENSE, README, RELEASE_NOTES, evidence/,
  iter35/, review/) queda INTACTA. Canal: API GitHub por lotes
  (`push_files`), verificación byte a byte por blob-sha256 de cada
  fichero y del árbol completo. Los 68 binarios (corpus fuzz, banner,
  log P4) y los 16 ficheros de texto > 60 KB (14 de kv-ext-runs y 2 CDX
  de SBOM) viajan como ESPEJOS etiquetados (`*.gz.b64`, chunks de
  banner) reconstruibles con `base64 -d | gunzip`; cada fichero queda
  verificado por sha256 en el MANIFEST `SUBIDA-2026-12-17.sha256`.
  El HISTÓRICO git (55+ commits, historias no relacionadas) sigue
  siendo push manual del operador.
  → evidence/iter35-github-push.log
- **Verificación fresca (2026-12-17, re-ejecución en sandbox reciclado)**:
  toolchain reinstalada desde cero (rustup-init local, pin 1.100.1) y
  suite `cargo test --locked -p moev-core --no-fail-fast`: **82/82 VERDES
  en debug (DEBUG_EXIT=0) y 82/82 en release (RELEASE_EXIT=0)** —
  confirma la PUERTA en ambos perfiles sobre entorno reconstruido.
  → evidence/iter35-baseline-fresco-20261217-debug.log ·
  evidence/iter35-baseline-fresco-20261217-release.log
- **Workspace COMPLETO (2026-12-17, gate D1 canónico)**:
  `cargo test --workspace --release --locked --no-fail-fast`:
  **188 tests PASSED, 0 FAILED, 58 suites, WORKSPACE_RELEASE_EXIT=0**,
  incl. `pentest_receipts ... ok` explícito. En debug el workspace corre
  parcial (51 tests de 16 suites, 0 fallos) y los proptests de
  moev-consensus en debug puro NO son viables (>60 min; de ahí el perfil
  `ci-debug` de iter-17) — el conteo canónico del workspace se toma en
  release (gate D1). La base no cae: 81 (iter-34 core) → 82 (iter-35
  core) → 188 (workspace release).
  → evidence/iter35-baseline-workspace-20261217-release.log ·
  evidence/iter35-baseline-workspace-20261217-debug-PARCIAL.log
- **Veredicto**: PUERTA_μB≥λ_APLICADA + SUITE_82/82_RECONFIRMADA
  (debug+release, 2026-12-16 y re-verificada 2026-12-17) + ARBOL_EN_GITHUB.
- **Restauración post-reciclaje del árbol (2026-12-17, carga completa a
  GitHub)**: el reciclaje del sandbox degradó ficheros en disco. Se
  verificó el árbol contra el estado pool sellado
  (`SUBIDA-2026-12-17.sha256`, 533 entradas): 497 exactas de partida;
  restauración con bytes verificados de 17 ficheros desde el oráculo v12
  (`MOEV_v12_completo`), 7 sidecars de paquetes desde `upload/`/
  `download/` y `docs/ITER35_INFORME.md` desde el paquete iter-35
  (504/533 exactas al final; las 15 restantes son docs legítimamente
  más nuevas: LEDGER/DECISIONES/ISSUES/BLOQUEOS/RELEASE_NOTES + este
  árbol de publicación). NO recuperables los bytes pool de
  `crates/moev-core/src/lib.rs` (19973fed…) y `error.rs` (9eec9eaf…):
  reconstruidos con comentario en el propio fichero — lib.rs = oráculo
  v12 (ab84da73…, declara `mock_qwen4`) + `pub mod rotation;`
  (integrado iter-32); error.rs = oráculo + variante
  `CoreError::Rotation(String)` con la firma exacta de sus 13 usos en
  `rotation/*.rs`. El reciclaje además había dejado un
  `moev-net/Cargo.toml` pre-iter-26 que rompía la consistencia del lock:
  restaurado con bytes del oráculo y `Cargo.lock` eb222fcc… verificado
  CONSISTENTE (`cargo metadata` sin diff). Suite re-ejecutada tras la
  restauración: `evidence/iter35-regresion-final.log`.

---

## Iteración 36 — Gateway local para la app de escritorio (F0+F1, en revisión)

**Objetivo**: el operador pidió la app de escritorio (egui como UI; Rune
como capa de reglas, no interfaz — propuesta revisada 2026-12-17). F0+F1 =
esqueleto del gateway con el contrato de seguridad completo, ANTES de meter
la UI. El diff viaja aparte para revisión del operador antes de cualquier
integración a la línea canónica.

- **F0 `crates/moev-gateway`** (nuevo, librería): axum 0.8 en
  `127.0.0.1:8787` (loopback fail-closed; un bind no-loopback exige
  `allow_remote_bind`), endpoints `/health` (sin auth), `/v1/models`,
  `/v1/chat/completions` y `/message`; auth Bearer con keys `sk-moev-…`
  generadas en memoria y mostradas UNA vez; el almacén (`KeyStore`) guarda
  SOLO digestos SHA-256 — ni el keychain del SO (feature `os-keychain`,
  default ON) ve la key cruda; comparación en tiempo constante (subtle)
  sin salida temprana; rate limit 429 con `Retry-After` por key; config
  TOML que RECHAZA claves de secreto (fail-closed); rotación de keys en
  caliente; `stream:true` → 501 (F3).
- **F1 puente con el motor**: el consumo se contabiliza con las funciones
  puras de `moev_core::credit` (`cu_consumido_milli`/`cu_emitido_milli`,
  §8.1 — la MISMA aritmética entera del comité, sin contadores propios);
  saldo en `QuotaReader` volátil (F1); el trait ya es el contrato para
  `LedgerQuotaReader` sobre `SessionLog` cuando moev-node publique la
  codificación del ledger de crédito (iter-37). Backend: trait
  `InferenceBackend` con `DisabledBackend` (503 fail-closed sin config) y
  proxy mínimo a llama-server (`/completion`, ureq).
- **Tests**: 17 nuevos (`tests/gateway_tests.rs`): auth 401 ×3, /health
  sin auth, /v1/models con formato de key, rate limit 429+Retry-After,
  cuota insuficiente 429 `insufficient_quota`, cargo real 40 mCU para 100
  tokens tiny/M8B, backend 503, stream 501, modelo 404, config sin
  secretos, bind no-loopback, keys volátiles sin persistencia, rotación
  invalida la anterior. Clippy nivel CI (`--no-deps`, `-D warnings -W
  pedantic -W nursery`): 0 errores. Suite moev-core: 82/82 SIN CAMBIOS.
  → evidence/iter36-gateway-f0f1.log
- **Cargo.lock**: deps nuevas (axum, keyring, tower…; subtle/sha2/ureq ya
  estaban) — el pin 1.100.1 no cambia.
- **Nota honesta**: clippy SIN --no-deps señala lints pedantic
  preexistentes en moev-core/src/rotation/{erasure,mbb,epoch_seq}.rs
  (estado previo al gateway; el CI de Actions aún no corre en el repo).
  Fuera del alcance F0+F1 — reportado para iter-37.
- **Estado del empuje a GitHub** (hilo paralelo): solo01+solo02 en main
  (b87e3acb, 951054c4, 6619846d) verificados 14/14 blob-sha256;
  BLOQUEOS_EXTERNOS.md sellado recuperado localmente (mdzip+\n reproduce
  `3e9f6d3b…` exacto); la continuación (solo03+) requiere reexponer el
  canal de escritura GitHub en el sandbox.
- **Veredicto**: F0+F1_COMPLETADOS — DIFF_EN_REVISION_DEL_OPERADOR (sin
  merge a la línea canónica hasta el visto bueno).

### Iteración 36 — CIERRE de F0+F1 tras revisión del operador (2026-12-17)

El operador firmó sign-off condicional con 8 preguntas de verificación
(P1-P8). Respuestas y hardening aplicado ANTES de dar luz verde a F2:

- **P1 (CSPRNG)**: `getrandom::getrandom(&mut buf)` explícito en
  `generate_key` (auth.rs:38) — cumplido de fábrica, sin cambios.
- **P3 (tiempo constante)**: `verify()` reescrito SIN branches por
  entrada: bucle completo sin salida temprana + selección del id por
  máscara constante (`hit=1 → conserva i`). La única decisión de flujo
  sobre el resultado es construir el `Result` final tras el agregado.
- **P5 (auditoría)**: implementada (era F4, subida por revisión): módulo
  `audit.rs` — middleware con línea JSON por petición a stdout: `ts`,
  `method`, `path`, `status`, `dur_ms`, `key_id` (8 hex del SHA-256 de la
  cabecera; jamás la key cruda ni cuerpos). Función pura testeable
  (`audit_line`) + test `audit_line_sin_secretos`.
- **P7 (CORS/bind)**: `CorsLayer::new()` — cero cabeceras CORS emitidas
  (cerrado por diseño, los navegadores quedan bloqueados); aviso
  EXPLÍCITO al arrancar con bind no-loopback.
- **P4 (rate limit)**: documentado volátil/por-key + tope duro de 4096
  subjects con denegación fail-closed (un subject solo entra con key
  VÁLIDA; el cap es cinturón y tirantes). Test `rate_limit_map_acotado`.
- **P6 (schema OpenAI)**: campos desconocidos (`n`, `top_p`, `stop`,
  `presence_penalty`, `frequency_penalty`) se ACEPTAN y se IGNORAN
  (serde default) — test `chat_campos_openai_desconocidos_ignorados`;
  `stream:true` sigue → 501.
- **P2 (key perdida)**: intencional y documentado en
  `docs/DESKTOP_APP.md` §1.2 — no hay recuperación, solo rotación.
- **P8 (receipts)**: confirmado — F1 no verifica receipts en NINGÚN
  endpoint; F3 introduce receipts reales con comité.
- **§6.2**: lista fail-closed ampliada 7→10 (`credentials`, `auth`,
  `bearer` — captura secciones `[auth]`); test añadido.
- **C2 (cuota volátil)**: requisito F2-2 fijado en `docs/DESKTOP_APP.md`
  §3.2 (banner obligatorio en la pantalla Cuota).
- **C3 (CI)**: verificado que `ci.yml` lintea el workspace completo sin
  `--no-deps` (líneas 36/97) y fallaría con los lints preexistentes de
  `moev-core/src/rotation/` → decisión B del operador: fixear en commit
  separado en iter-37.
- **C1 (FUSE)**: incidente del 2026-12-17 (~17:30-18:30 UTC, 93 ficheros
  perdidos y restaurados byte-exacto desde el espejo PolarFS con sha256
  contra el sello; 0 sin fuente). Si reaparece en iter-37 → diagnosticar
  el mount (comparar `/home/z/my-project` vs `/tmp/my-project`, remontar)
  y NO asumir que los tests verdes implican árbol íntegro: barrer el
  sello SIEMPRE antes de firmar una iteración.
- **Nuevos tests**: 21 en total (17 + 4 de hardening). Clippy nivel CI
  (`--no-deps`): 0 errores. moev-core 82/82 sin cambios. Regresión
  release del workspace completo re-ejecutada tras el hardening (209
  esperados) → evidence/iter36-gateway-f0f1.log +
  evidence/iter36-release-workspace-f0f1.log.
- **Veredicto**: F0+F1_CERRADO_TRAS_REVISION — luz verde a F2 con los
  requisitos de `docs/DESKTOP_APP.md` §3.

## Iteración 37 — Fusión de las dos líneas temporales y rescate a GitHub (2026-12-19)

Contexto: el árbol V1 (589 ficheros) quedó salvado en GitHub por el sync
del operador (commit `eb11ba57`, 2026-12-18, gates verdes en su máquina:
clippy estricto EXIT 0, fmt EXIT 0, moev-core 82/82, workspace EXIT 0).
Esta sesión completa la fusión subiendo la línea V2 (gateway iter-36):

- **Descubrimiento de formato**: el repo GitHub usa objetos git SHA-256
  (los IDs de blob de la API son de 64 hex = sha256("blob N\\0"+contenido)).
  Verificación round-trip byte-exacto por curl de raw.githubusercontent +
  gitblob local: **11/11 ficheros del crate moev-gateway OK**.
- **Subido**: `moev/crates/moev-gateway/` completo (Cargo.toml + 8 src +
  tests/gateway_tests.rs, 21 tests F0+F1) — commits `622480c0` + `9e3fe3c1`.
- **Subido tras el crate**: `moev/evidence/iter36-gateway-f0f1.log`,
  `moev/evidence/iter36-release-workspace-f0f1.log`,
  `moev/docs/DESKTOP_APP.md` y
  `moev/docs/historial/LEDGER-continuacion-sandbox-20261219.md` (la cola
  canónica de este LEDGER desde iter-32, byte-exacta).
- **MEMORIA_SESIONES.md** en la raíz del repo (`a630bb83`) + actualización
  v2 de esta sesión con el estado de la fusión.
- **LEDGER remoto**: el `moev/LEDGER.md` de GitHub (blob `f8953783…`,
  94.861 B) es la versión del sync del operador: prefijo compartido con el
  local verificado byte a byte (0..80378) + cola propia del operador
  (14.482 B, sha256 `fa330b00…`, 214 líneas únicas: su cuenta de iter-32/33
  y la reorganización del workspace con verificación Windows). NO se
  sobrescribe a ciegas (regla A9): la continuación canónica del sandbox
  queda archivada en docs/historial/ y la fusión completa del LEDGER queda
  documentada como tarea (receta en MEMORIA_SESIONES.md §4).
- **Delta de Cargo NO aplicado al árbol remoto** (decisión explícita): el
  crate queda INERTE hasta aplicar el diff `iter36-moev-gateway-f0f1.diff`
  (alta del miembro en Cargo.toml + deps nuevas en Cargo.lock; 77.513 B,
  copia local en el sandbox y en poder del operador — fue la base de la
  revisión F0+F1). Sin el delta, cargo ignora el crate: los gates del
  árbol sincronizado siguen intactos.
- **MoEV-V2**: verificado que NO existe como repo bajo Forja-orca (solo
  `tylluan` y `MoEV`). La línea V2 vive dentro de `Forja-orca/MoEV`.
- **Pendientes**: (1) fusionar las dos colas del LEDGER (receta en
  MEMORIA §4); (2) aplicar el delta de Cargo y re-verificar
  `cargo test --locked --workspace` con el gateway activo; (3) subir el
  diff a `review/` cuando el ancho de banda de sesión lo permita;
  (4) F2 (app de escritorio) según `docs/DESKTOP_APP.md` §3.
