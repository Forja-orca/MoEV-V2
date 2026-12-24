# RECEIPTS_VS_LITERATURE.md — receipts de MoEV frente a la literatura (iter-23 T8, deuda documental, NO bloqueante)

Ámbito: contrastar el diseño de receipts de MoEV (registro firmado de un
chunk de inferencia verificable intra-máquina, ADR-014/ADR-015) con cuatro
familias de la literatura y práctica actual: evaluación de modelos con
zkSNARKs, receipts de inferencia firmados, Enforcement Attestation Receipts
(IETF) y los híbridos TEE+hashing. Este documento NO afirma métricas de
rendimiento de esquemas externos ni resultados no reproducidos aquí: los
apartados de literatura describen el diseño publicado a alto nivel y los
puntos de contacto son de DISEÑO, no de benchmark. Todo lo que MoEV afirma
de sí mismo en este documento está cubierto por logs en `evidence/`.

## 1. Evaluación de modelos con zkSNARKs (zero-knowledge proofs of ML)

**Qué hacen (diseño publicado):** el servidor genera una prueba de conocimiento
cero de que un circuito (red neuronal cuantizada) se evaluó correctamente
sobre una entrada, sin revelar los pesos. Verificador ligero (millones de
restricciones para redes pequeñas), pruebas de minutos y herramientas tipo
zkML (ezkl y derivados) dirigidas a redes pequeñas y convolucionales.

**MoEV igual:** comparte el objetivo — un verificador SIN modelo puede validar
que un cómputo ocurrió (iter-23 T3: el coordinador valida la cadena de
receipts criptográficamente y SIN ejecutar el forward).

**MoEV distinto (decisión de diseño, no carencia):**
- MoEV NO demuestra el forward completo: demuestra la CADENA de chunks con
  `in_root → out_root` encadenados por BLAKE3 y firmados por la etapa que
  los emitió (`verify_chain_with_keys` — moev-core/src/receipt.rs). Es un
  argumento de procedencia firmada + reproducción intra-máquina (ADR-015),
  NO un argumento de correctividad no-interactiva del grafo.
- El determinismo lo aporta el propio cómputo (greedy, threads=1, semilla
  fija, ADR-014), no un circuito aritmético. Por eso MoEV no necesita
  acreditar el peso completo: el nodo que verifica reproduce (nodo con
  modelo) o valida firmas (coordinador, sin modelo).
- Coste: los receipts de MoEV son O(1) por chunk (193 B, cabecera+raíces) —
  T1 iter-22 mide 24 receipts en 4632 B de digest con el proxy real.

**Mejora asequible (roadmap, no bloqueante):** si la red necesitara
verificación SIN re-ejecución ni confianza en el emisor (caso "verificador
sin modelo y sin atestación de hardware"), un zkSNARK SOBRE UN CHUNK PEQUEÑO
(d_model=8 del Tiny del core) es un experimento contenido; el coste real
sobre Qwen 0.5B (60 M de restricciones+por capa) NO lo promete nadie en el
reglamento de este proyecto. La mejora práctica intermedia ya diseñada es la
**opción (b) de ADR-015**: raíces Int8 en el límite FFI con tolerancia
declarada (~0,7 cruces/sesión).

## 2. Signed inference receipts (artículos de receipts de inferencia firmados)

**Qué hacen (diseño publicado):** el servidor firma (Ed25519/ECDSA) un
registro de cada inferencia: id, modelo, hash de entrada/salida, timestamp,
versión — auditable ante terceros. El punto es no-repudiación ante un
árbitro, no verificación de cómputo.

**MoEV igual:** los receipts son exactamente eso (193 B canónicos: node_id,
round, stage, prev_hash, in_root, out_root, slots, drafts, ts, fee, sig —
moev-core/src/receipt.rs `Receipt`), firmados con Ed25519 por la clave de la
etapa del comité, con cadena explícita (`prev_hash = BLAKE3(receipt anterior)`).

**MoEV distinto:**
- El hash de entrada/salida NO es del texto libre sino de los ESTADOS
  canónicos (`in_root`/`out_root` = BLAKE3 del estado μ serializado): hace el
  receipt REPRODUCIBLE bit a bit (el acceptance lo demuestra: BIT_A_BIT_PASS
  intra-máquina, evidence/T1-iss7-replica.log y las corridas iter-23).
- El fee (`cu_used`/`fee`) está dentro del cuerpo firmado: el incentivo
  económico queda anclado al mismo artefacto que la prueba (no hay receipt
  "gratis").
- `ts=0` canónico entre nodos: el reloj no entra en la comparación cross-nodo
  (decisiones iter-19; el tiempo es metadato del Ledger, no del receipt).

**Mejora asequible:** el Ledger del agente ya registra veredictos; falta el
paso "receipts agregados en un ancla periódica de raíz publicada por el
coordinador" (transparencia tipo certificate-transparency). Es un trabajo de
una sesión (el `out_root` acumulado ya existe en el receipt master); queda
anotado para iter-24+ si el producto Tiny Verified lo pide.

## 3. Enforcement Attestation Receipts (IETF, borrador RATS/EAR)

**Qué hacen (diseño publicado):** receipts de atestación de ENFORCEMENT
político: un evalúa una política sobre evidencias (claimos, TCB, scores de
veredicto) y emite un receipt firmado (COSE/CWT) que autoriza o niega el
acceso; cadenas de receipts re-verificables por cualquier tercero con las
claves raíz.

**MoEV igual (concurrencia de diseño, no copia — el diseño es anterior en el
repo, iter-7/8):** receipts firmados encadenados, verificación por claves
públicas de etapas, y el patrón "verificador ligero re-verifica la cadena sin
confiar en el emisor" (moev-core::receipt::verify_chain + el rol coordinador
del T3). El `Ledger` del agente con `verify_entries` es el mismo patrón de
evidencia re-verificable.

**MoEV distinto:**
- EAR evalúa POLÍTICA de acceso; MoEV verifica CÓMPUTO de inferencia. El
  "verdict" del coordinador de MoEV (`LedgerKind::Verdict`, iter-23 T3) es de
  verificación de cadena de receipts, no de autorización de sesión.
- La atestación de HARDWARE en MoEV está declarada en NodeProfile
  (hardware/vram/ASN, diversidad anti-eclipse iter-10/11) con attestación
  criptográfica del ASN marcada como roadmap; EAR la exige como evidencia de
  TCB. MoEV NO promete attestation de hardware en v1 (mandato v1.2 §8.1).

**Mejora asequible:** el periodo de gracia de ADR-013 (`verified_stages < 50`)
es el mismo concepto del EAR "appraisal freshness": bastaría añadir al
NodeProfile un campo `receipts_verified_epoch` que el consenso ancle en los
bloques de HotStuff para que la frescura sea verificable por terceros.
Diseñable en una iteración; no bloquea el producto.

## 4. Híbridos TEE + hashing (enclaves con log de hashes)

**Qué hacen (diseño publicado):** la inferencia corre dentro de un enclave
(SGX/SEV/TDX/CCA) que mide el código y publica hashes de entradas/salidas
firmados por la clavedel-enclave; el atestador verifica la medida.

**MoEV igual:** la idea de "hash canónico de entrada y salida por chunk" es
la misma; el receipt de MoEV ES la parte de hashing, en software.

**MoEV distinto (y por qué en v1):**
- MoEV no requiere TEE: la garantía viene de la REPRODUCCIÓN determinista en
  la misma máquina (BIT_A_BIT_PASS medido) y de la diversidad de nodos en el
  DHT, no de un hardware raíz de confianza. Los nodos 2-4 GB ( mayoría del
  mundo objetivo de equidad digital, ADR-016) a menudo NO tienen TEE
  disponible.
- El punto débil honesto: sin TEE y sin re-ejecución, un nodo con modelo
  MALICIOSO puede firmar receipts falsos y solo se detecta por RE-
  verificación de muestreo (nodos que sí tienen modelo) o por el Int8 límite
  (ADR-015 opción b). Esa es exactamente la diferencia con TEE: el TEE
  bloquea la mentira en origen; MoEV la detecta por duplicación estadística
  (muestreo) + reputación (`reliability` §9.2 en NodeProfile).

**Mejora asequible:** cuando el primer nodo con TEE (placa con CCA/SEV-SNP o
un portátil con TDX) entre en la red, el receipt de MoEV ya tiene sitio para
la medida (`flags` byte en el cuerpo) — habilitar el bit `TEE-measured` y
exigirlo para las etapas guardianas (off-path, iter-9) es compatible con el
formato actual sin romper la cadena.

## 5. Resumen del contraste

| Aspecto | zkSNARK | Signed receipts | EAR (IETF) | TEE+hash | MoEV |
|---|---|---|---|---|---|
| Qué prueba | correctividad del grafo | no-repudiación | cumplimiento de política | código medido | cadena firmada + reproducción determinista |
| Verificador sin modelo | sí (prueba) | solo autenticidad | sí (re-verifica) | sí (atestación) | sí, criptográfico (T3) |
| Verificación de cómputo | completa | ninguna | ninguna | a nivel de TCB | por re-ejecución intra-máquina (ADR-015) |
| Requisito hardware | ninguno (verif.) | ninguno | ninguno | enclave obligatorio | ninguno (2 GB suficientes) |
| Coste por chunk | muy alto (circuitos) | O(1) | O(1) | O(1)+TCB | O(1) (193 B) |
| Detecta nodo mentiroso sin modelo-verificador | sí | no | n/a | sí (en origen) | por muestreo + reputación (honestidad declarada) |

**Posición de MoEV (honestidad declarada):** MoEV no gana contra zkSNARKs en
"verificación sin confianza en el emisor" y no gana contra TEE en "bloqueo de
la mentira en origen". Gana en el eje que su mandato exige (equidad digital
sobre hardware heterogéneo barato): receipts O(1) verificables SIN modelo y
SIN enclave, con determinismo real medido y la mentira detectada por
redundancia. Las mejoras listadas (ancla periódica, frescura ADR-013 anclada
al consenso, bit TEE, Int8 límite ADR-015) son incrementos compatibles con el
formato actual, ninguna rompe el contrato de v1.

Fuentes de diseño citadas a nivel de concepto (sin métricas reproducidas):
ezkl/zkML como familia de herramientas zkSNARK para ML; borrador EAR de la
lista RATS de IETF como familia de receipts de atestación de enforcement;
SGX/SEV/TDX/CCA como familia de TEE con log de hashes. Este documento NO
cita URLs específicas porque no se abrieron páginas durante la iteración
(regla: solo se cita lo consultado de verdad); cada familia es identificable
por su nombre y su organismo, y su inclusión aquí es de DISEÑO comparativo.

## 6. Literatura 2024–2026 sobre verificación de inferencia y alcance del recibo (`iter-78`)

Revisión de la iteración 78 (fuentes abiertas consultadas; datos reportados
por sus autores, no reproducidos en esta máquina):

| Trabajo | Qué prueba | Límite relevante para MoEV |
| --- | --- | --- |
| **PoSP / spML** (arXiv:2405.00295) | Cumplimiento racional por muestreo + arbitraje | No prueba correctness frente a actores irracionales/coludidos; el arbitraje necesita cómputo de `y_true`. |
| **TopLoc** (arXiv:2501.16007, ICML 2025) | Consistencia de activaciones por hash local sensible top-k | No detecta decoding especulativo barato; tolerancia deja canal; requiere pesos/GPU en el verificador. |
| **VeriLLM** (arXiv:2509.24257) | Re-ejecución de prefill por segmento + apertura de hojas | Ataque *prefill forgery* con modelo pequeño; requiere `≥ 1` verificador honesto y pesos. |
| **Verde / RepOps** (arXiv:2502.19405) | Delegación con árbitro por operación (bisección) | Asume operaciones reproducibles y árbitro capaz de ejecutar. |
| **DiFR** (arXiv:2511.20621) | Semilla de muestreo compartida / proyecciones de activación | Decisión estadística por batch, no prueba determinista. |
| **Seal, Then Sample** (arXiv:2609.27367) y **FlashProve-Next** (arXiv:2611.33741) | Commit de fronteras antes del reto + apertura selectiva | Preprints; `FlashProve-Next` no cubre ring context parallelism; coste de pruebas. |
| **zkLLM** (arXiv:2404.16109) y crítica zkML | Prueba criptográfica de ejecución fijada | `13B`/2k tokens ≈ `986 s` commit + `803 s` prove; no práctico para servir LLMs. |
| **TEE attestation** (p. ej. Confidential Prompting, arXiv:2409.19134; TEE.Fail/DDRop 2026) | Pila medida ejecutada en hardware genuino | No prueba identidad de pesos ni correctness algorítmica; confianza en fabricante + ataques físicos recientes. |
| **Dual-write / outbox** (imposibilidad de recovery solo-fuente, arXiv:2608.00501; transactional outbox) | Escritura de negocio + evento en una transacción; relay idempotente | Dos escrituras independientes no son atómicas; hace falta registro de aceptación del destino y deduplicación para reconciliar. |
| **EU AI Act** Art. 12 vs Art. 14 (Reglamento (UE) 2024/1689) | Art. 12: logs automáticos y trazabilidad; Art. 14: supervisión humana efectiva | Logs tamper-evident no prueban correctness ni supervisión efectiva; «record-keeping como problema de diseño» (ScienceDirect 2026) señala que Art. 12 ni siquiera exige tamper-evidence por sí mismo. |

Conclusión de posicionamiento (fijada en `docs/ROLES_DUAL.md` y `ADR-027`
addendum `iter-78`): MoEV certifica **integridad/no repudio** del receipt
(útil como evidencia técnica de Art. 12), **no correctness** (Art. 14/seguro)
mientras no haya re-ejecución `MCP` cableada o TEE real. `cu_used_milli` es
declarado por el rico; el auditor no lo valida sin re-ejecución.

## 7. Certificado de correctness `AUCC1` y quórum (`iter-79`)

Literatura consultada para el cableado `MCP`→gateway:

| Trabajo | Aporte relevante | Límite para MoEV |
| --- | --- | --- |
| **TensorCommitments** (arXiv:2602.12630) | Compromisos Merkle sobre activaciones/tensores | Commit no prueba correctitud por sí solo; hace falta apertura + re-ejecución. |
| **Canonifier** (arXiv:2612.08359) | Unison BFT, matching `f+1` | Con `N=5`, `2-de-5` puede tener quórums disjuntos; `3-de-5` es el mínimo con intersección frente a `f=1`. |
| **The Honest Quorum Problem** (arXiv:2607.16109) | `q > f + e_δ`; intersección `2q − N > f` | Un umbral que no es mayoría estricta no garantiza al menos un verificador honesto en cada quórum. |
| **Towards Verifiable AI** (arXiv:2603.19025) | Marco de verificación de inferencia | Sin verificador con modelo/pesos no hay correctness; el muestreo es estadístico. |
| **Seal, Then Sample** (arXiv:2609.27367) | Commit-before-challenge + apertura selectiva | Garantiza consistencia de lo comprometido, no de lo no muestreado. |
| **TEE.Fail** (IEEE 2026), **DDRop** (ACM CCS 2026), **AFTUNE** (USENIX Security 2026), «Attested Code, Unattested Behavior» (COLM 2026) | Ataques físicos/atestación y brecha atestación↔comportamiento | La atestación mide TCB/código, no pesos ni correctness; sin hardware no se simula (`ADR-025`). |
| **RFC 9334 (RATS)** | Nonce/frescura y evidencia ligada a la carga | Requisito de diseño para el TEE real de `iter-80`. |
| **EU AI Act** Art. 12/14/15 | Logs, supervisión humana, exactitud/robustez | `AUCC1` es evidencia técnica de correctitud **muestral**; no sustituye Art. 14/15 ni una certificación global. |

Posicionamiento `iter-79` (fijado en `docs/ROLES_DUAL.md`, `ADR-027` addendum
y `docs/AUDIT_ITER79.md`): `AUDC1` certifica integridad/no repudio; `AUCC1`
añade evidencia técnica de correctitud **muestral** (chunks deterministas
re-ejecutados por `≥ umbral` verificadores registrados con `TOPLOC` tolerante,
mayoría estricta `3-de-5` por defecto). Ninguno de los dos cubre decode,
chunks no muestreados, identidad del modelo sin confiar en pesos, colusión
`≥ umbral`, Art. 14 ni Art. 15. El TEE real queda para `iter-80`.
