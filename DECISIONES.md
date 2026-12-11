# DECISIONES.md — Registro de decisiones arquitectónicas (ADR) de MoEV v1.1

Formato: Contexto → Decisión → Justificación → Consecuencias/Alternativas descartadas.

## ADR-001 — Sustituir Raft por HotStuff BFT en el plano de guardianes

- **Contexto:** la v1.0 coordinaba guardianes con "quórum Raft 3f+1… tolera f=2 bizantinos".
  Incorrecto: Raft tolera f caídas (mayoría 4/7), no f fallos bizantinos; un nodo que vota dos
  historiales rompe su seguridad.
- **Decisión:** HotStuff de 3 fases [B1] con 3f+1 réplicas, commit por 3 QCs anidados, QCs de
  firma umbral BLS12-381 (2f+1), cambio de vista con NEW_LEADER/qc_máx, checkpoints firmados
  cada L=100 y recuperación por snapshot + certificado. Guardianes off-path.
- **Justificación:** finalidad explícita (la liquidación de CU la necesita), prueba de seguridad
  estándar (intersección 2f+1 ⇒ ≥ f+1 honestos), coste O(n) de mensajes (25/bloque con n=7
  frente a 56 en PBFT plano [B9]), y pseudocódigo con propiedades suficientes sin depender de un
  stack blockchain completo (Tendermint [B8] descartado por su acoplamiento a validadores con
  stake y su ABCI).
- **Consecuencias:** finalidad ≤ 150 ms off-path; el arriendo rotativo del líder es obligatorio
  (nadie propone indefinidamente); se mantiene la tabla de escenarios de fallo de la v1.0 con
  las respuestas corregidas (§9.5).

## ADR-002 — Muestreo de auditoría decidido por beacon posterior a la ronda

- **Contexto:** la v1.0 incluía las "semillas de auditoría" en el PLAN. Un ejecutor que conoce
  la semilla anticipa qué rondas serán auditadas y trampa solo fuera de la muestra: el esquema
  es evadible por diseño.
- **Decisión:** la decisión de muestrear la ronda r se toma después de que la ronda finalice,
  con `beacon_h = H(BLS_agg(firmas 2f+1 de la altura h))` del comité de guardianes e
  `HKDF(beacon_h, session_id, r)`. La tasa es adaptativa: `p = clamp(p0·risk, 0,01, 0,5)`.
- **Justificación:** la beacon es impredecible antes de la finalización del bloque (umbral BLS)
  y verificable después; el ejecutor solo conoce la distribución p, y con escalada la evasión
  requiere (1−p)^C con C = todas las etapas tramposas de la sesión. El EV del fraude queda en
  4,2·10⁻⁶ de equilibrio frente a p_min = 0,01 (margen ×2.400, script §6).
- **Consecuencias:** los guardianes participan (off-path) en cada ronda muestreada; el PLAN
  deja de llevar semillas de auditoría y pasa a llevar el compromiso de beacon de la época.

## ADR-003 — Rechazo del blinding de activaciones (Tier B honesto)

- **Contexto:** el mandato pide un Tier B con "blinded activations + no colusión". Se evaluó.
- **Decisión:** rechazar el blinding criptográfico de activaciones; Tier B = división de
  sensibilidad + no colusión declarada + rotación de tramos (§7.5), con la debilidad declarada.
- **Justificación (demostración):** la máscara aditiva solo sobrevive a operadores lineales.
  El bloque experto es `y = W₂·SiLU(W₁·x)`. Enviando `x' = x + r` el nodo obtiene
  `W₁·x' = W₁·x + W₁·r` y `SiLU(W₁·x + W₁·r) ≠ SiLU(W₁·x) + f(r)`: no existe corrección que el
  cliente pueda aplicar sin conocer `W₁`. Si el cliente conoce `W₁·r`, el nodo puede restarla
  él mismo (la máscara no protege nada); si el nodo debe conocerla para corregir, ve `W₁·x`.
  El secret-sharing correcto (Beaver/2PC) exige rondas de interacción por capa no lineal: con
  la ley de §3.1, multiplica el RTT efectivo por un factor que saca cualquier modelo del
  espacio viable.
- **Consecuencias:** Tier B no promete anti-inversión (declarado en §7.5); el trilema
  privacidad–latencia–coste se resuelve con Tier A como primario. Si el mandato exige revisar:
  la vía correcta es MPC sobre hardware específico o Tier A, no blinding parcial.

## ADR-004 — QCs con firmas umbral BLS12-381 y fallback Ed25519

- **Decisión:** los QCs y checkpoints de guardianes usan `blst` [B5] (umbral 2f+1, un QC = 1
  firma + bitmap); la beacon es el hash de la firma agregada. Fallback normativo: vectores de
  firmas Ed25519 (protocolo idéntico, QC mayor) si la plataforma no compila blst.
- **Justificación:** la beacon de §7.2 requiere una firma agregada pública e imprevista — la
  agregación BLS es el mecanismo estándar; blst está auditado y es el crate de referencia.
  Guardianes son off-path, así que el coste de emparejamiento (~1 ms) no toca el presupuesto.
- **Consecuencias:** dependencia C en algunas plataformas (Android/MinGW) — probada en CI antes
  de aceptar el atajo (§11.4); el nodo de cómputo no depende de BLS en absoluto.

## ADR-005 — Receipts con compromisos Merkle BLAKE3-256 y verificación cruzada de insumos

- **Contexto:** la v1.0 firmaba un hash plano BLAKE3-128 de la salida completa.
- **Decisión:** `in_root`/`out_root` como raíces Merkle BLAKE3-256 (hojas 4 KiB), campo
  `n_leaves`, validación `in_root[i+1] == out_root[i]` en la ledger app, y desafíos de hoja
  (`CHALLENGE_LEAF`).
- **Justificación:** (a) el corte a 128 bits dejaba seguridad de cumpleaños de 2^64 para un
  compromiso económico — inaceptable contra colusión; (b) la prueba de inclusión por hoja
  permite auditar y disputar sin recomputar el forward; (c) la verificación cruzada detecta
  mentiras sobre el insumo (colusión ejecutor previo/siguiente) y las atribuye por recomputo.
  Coste: 48 B por receipt (193 B total) y microsegundos de hashing en pipeline.
- **Consecuencias:** los auditores necesitan los insumos retenidos 24 h (obligación del
  contrato de etapa, §6.5).

## ADR-006 — Término T_stream en la fórmula de latencia

- **Contexto:** la v1.0 contaba con T_proto = 4 ms el envío de "logits de verificación", pero
  la distribución completa de vocab (125 KiB Int8 por posición) no cabe en 4 ms en un uplink
  doméstico asimétrico.
- **Decisión:** por posición solo `argmax` (~6 B); distribución completa Int8 solo de la primera
  posición rechazada; término explícito `E[T_stream] = P(rechazo)·(vocab/uplink)` en la fórmula
  de §10.1. En Tier A viaja cifrado de extremo a extremo.
- **Justificación:** sin esto, el presupuesto de la v1.0 estaba subestimado en 1,6–2,6 ms/token
  (GPU, 100 Mbps) y más en uplinks lentos; con esto, todos los escenarios GPU siguen cumpliendo
  (tabla 12) y el degradado sube de 81,0→83,0 / 167,7→169,8 / 455,9→458,0 (sigue cumpliendo).
- **Consecuencias:** el cliente muestrea con su sampler como manda la privacidad; el coste queda
  visible y auditable en la fórmula.

## ADR-007 — Corrección de la tabla de capacidad (doble conteo) y política 70/10/10/10

- **Contexto:** la tabla 13 de la v1.0 declaraba 10 comités 20B simultáneos en 100 nodos y a la
  vez 50–60 nodos para pools: 10 comités de K=10 ya consumen 100 etapas.
- **Decisión:** política explícita ≤70 % comités / ≥10 % prefill / ≥10 % auditores / ≥10 %
  frío+throughput; comités de producción con r_s ≥ 2 (tabla de fiabilidad de §9.6: 97,6 % para
  K=10); el "techo físico" sin réplicas ni pools queda como cota superior no producible.
- **Consecuencias:** números de producción honestos: 3 comités 20B (100 nodos) / 35 (1000 nodos)
  con r_s=2; 7/70 con r_s=1 asumiendo el riesgo documentado.

## ADR-008 — Economía CU: fianzas, clawback y τ_audit

- **Decisión:** fianza de nodo 10 CU y de guardián 50 CU; crédito ganado bloqueado 1 h; ventana
  de fraude 24 h con clawback; τ_audit = 3 % del consumo financia la auditoría (coste real
  1,2·p̄ ≈ 2,4 %, excedente quemado); slashing automático en la ledger app (tabla de §8.4).
- **Justificación:** el muestreo es probabilístico; la economía debe volverlo EV-negativo
  incluso en el límite p_min (§7.4). El impuesto explícito evita financiar la auditoría con
  emisión descontrolada (anti-inflación: excedente quemado).
- **Consecuencias:** un nodo nuevo puede trabajar desde el día 1 pero no retirar fianza hasta
  50 etapas verificadas; los parámetros son política de genesis, ajustables por QC.

## ADR-009 — Perfiles V_u declarados explícitamente

- **Contexto:** la v1.0 usaba V_u = 1,8 (perfil 2 GB) y un valor no declarado para 8 GB (la
  fila 230B/8GB solo cuadra con V_u = 7,0).
- **Decisión:** V_u = 1,8 GB y 7,0 GB como regla normativa (§3.2); usable para pesos =
  0,7·V_u (30 % a KV y buffers).
- **Consecuencias:** todas las filas de la tabla 11 se reproducen exactamente; el tamaño máximo
  de modelo a RTT 10 ms se re-imprime como ~240,7 GB (la v1.0 decía ~239 por redondeo).

## ADR-010 — Portabilidad estricta y cero unsafe fuera de moev-ffi

- **Decisión:** un binario `moev` (node/client/audit/bench/selftest) + cdylib `libmoev` para
  Android; `#![forbid(unsafe_code)]` en todo el workspace salvo `moev-ffi`
  (`deny(unsafe_op_in_unsafe_fn)` + comentarios de seguridad + Miri); plataformas: Linux
  x86_64/aarch64 (musl+glibc), Windows MSVC/MinGW, Android aarch64/armv7 API ≥ 26; cero
  warnings (`-D warnings`), clippy pedantic, Miri/TSan, fuzzing 10⁶ por objetivo.
- **Justificación:** mandato de cross-platform y cero errores; el nodo parsea binario hostil de
  extraños — la memoria segura no negociable ya justificaba Rust (v1.0 tabla 15).
- **Consecuencias:** el FFI a llama.cpp es la única puerta unsafe y queda aislado con pruebas;
  las abstracciones de plataforma viven detrás de traits con tres implementaciones probadas en
  CI.

## ADR-011 — Dependencias y su justificación

- **Decisión:** núcleo: `quinn` (QUIC) [B6], `rustls`, `tokio` (solo runtime), `prost`,
  `blake3` [B10], `ed25519-dalek`, `serde`, `thiserror`, `zstd` (opcional). Guardianes
  (off-path): `blst` [B5]. FFI: `llama-cpp-2`. Nada de C salvo llama.cpp y blst. Cada alta o
  baja de dependencia requiere su ADR.
- **Justificación:** mínimas para las propiedades exigidas; sin dependencias opcionales en la
  ruta crítica; Python queda en el SDK, nunca en el binario.

## ADR-012 — Realidad del entorno de esta fase y política de CI

- **Contexto:** este entorno (sandbox de redacción) no dispone de toolchain Rust ni acceso
  pleno a crates.io; las fases F1+ no pueden compilarse aquí.
- **Decisión:** la Fase 0 entrega especificación + cálculos reproducibles + estructura de
  repositorio; F1+ se desarrolla contra CI externa (GitHub Actions) con la matriz de
  plataformas del §11.2, y ningún criterio de salida de fase se declara cumplido sin evidencia
  de esa CI (runs verdes de build/test/clippy/fmt/miri/fuzz).
- **Justificación:** regla operativa 7 del mandato (no bloquear fases, no declarar terminado lo
  que no cumple); SUPUESTOS E-1/E-2 y RIESGOS R-9 lo documentan.
- **Actualización Fase 1:** el entorno ganó toolchain (rustup stable 1.100.1 + nightly/miri y
  5 targets cruzados) y red abierta a crates.io; la verificación local real (Linux x86_64 y
  aarch64 bajo QEMU user-mode estático) complementa, no sustituye, la CI externa. E-1 y R-9
  actualizados.

## ADR-013 — Fondo de arranque y gracia para financiar la redundancia en espejo (corrección C2)

- **Contexto:** la redundancia preventiva (nodos nuevos < 50 etapas verificadas y sesiones de
  alto valor) duplica cómputo sin que el pool de auditoría (τ_audit = 3 %) lo cubra. Sin
  financiación explícita, el espejo trabaja gratis o nadie acepta el rol.
- **Decisión:** fondo de arranque con τ_arranque = 2 % del consumo; prima de espejo s_m = 0,2
  de la emisión de etapa cuando ejecuta preventivamente; sesiones de alto valor se autofinancian
  con su recargo ×1,25; gracia sin slashing por mismatch no atribuible para nodos < 50 etapas
  (re-ejecución + registro; 3.er no atribuible → congelación y veredicto de comité). Las etapas
  espejo disparadas por fallo real se autofinancian (la etapa caída no cobra esa ronda).
- **Justificación (cifras reproducibles, script §10/Tabla E):** coste onboarding
  0,10·0,2·0,95·B = 0,0190·B frente a ingreso 0,0200·B (margen ×1,05; d_onb máximo 10,5 %);
  alto valor 0,1900·B frente a premium 0,25·B (margen ×1,32). Se eligió fondo (no slashing
  diferido puro) porque la demanda de redundancia es estructural (crecimiento de la flota), no
  un episodio.
- **Consecuencias:** la emisión de trabajadores pasa de (1−τ_audit) a
  (1−τ_audit−τ_arranque) = 0,95·B (etapa decode 0,095 CU por 1.000 tokens del MoE-20B); el
  margen ×1,05 es deliberadamente fino y monitoreado (`moev_fund_ratio`); excedente quemado.

## ADR-014 — Tier A no disponible en Android; Tier B es el tier de Android (corrección C3)

- **Contexto:** el mandato exige declarar qué TEE se usa en Android o renunciar a Tier A allí.
- **Decisión:** **Tier A no está disponible en Android en 2026** y no se promete. Trusty [B12]
  (el TEE documentado de AOSP) no admite aplicaciones de terceros, exige re-firmar la imagen
  completa del kernel ante el bootloader y su alcance son operaciones con secretos (claves,
  DRM, pagos) — no workloads de GB de pesos; StrongBox es un elemento seguro a nivel keystore,
  no un entorno de cómputo; ARM CCA (Realms) no tiene despliegue en móviles de consumo en esta
  fecha. En Android el tier disponible es **Tier B** (división de sensibilidad + no colusión)
  con su garantía explícita y sus límites (no anti-inversión) declarados en §7.5.
- **Justificación:** regla "no prometas lo que no puedas medir"; documentación oficial de
  Trusty consultada (SUPUESTOS S-33).
- **Consecuencias:** el planificador no acepta sesiones Tier A con etapas Android; el perfil de
  nodo Android anuncia `tier_a = false` en la DHT; si ARM CCA llega a móviles con attestation
  remota para workloads arbitrarios, esta decisión se revisa.

## ADR-016 — Votos Ed25519 por réplica en el primer corte de HotStuff; BLS umbral en el corte del beacon

- **Contexto:** el §9.3 de la v1.1 usa BLS12-381 umbral para QCs y beacon. El
  corte inicial de `moev-consensus` es una máquina de estados pura sin
  transporte; implementar la agregación umbral sin el beacon ni la red añadiría
  superficie no verificada.
- **Decisión:** el primer corte usa Ed25519 individual por voto (mismo contrato
  de seguridad 2f+1, cota de tamaño +64·n bytes por QC), conforme al fallback
  de C1/ADR-015. La agregación BLS12-381 umbral sustituye la lista de votos
  cuando el beacon (§9.3) aterrice en F2.
- **Justificación:** el tamaño del QC no está en la ruta crítica de latencia
  (§7.6); el riesgo de una implementación temprana de criptografía umbral sin
  redes de prueba supera el coste de bytes.
- **Consecuencias:** los QCs de este corte son más grandes y la verificación de
  un QC es O(n) firmas; el corte BLS reduce ambas a O(1) con verificación de
  par — el cambio es interno de `QC` y los tests de seguridad no cambian.

## D-12 (v1.2, 2026-12-08) — El prefill es el núcleo; el decode, continuación opcional

C1: perfil por defecto `prefill` (compute-bound y paralelizable); roles
prefill/decode/both en el arranque (`moev profile set`, persistido).
C2: chunking 8K–32K con ring attention y scheduler heterogéneo por goodput.
C3: `KV` comprimida (`Int8`/`SplitZip` 4-bit) y transferida UNA sola vez en
paralelo. C4: el comité de decode de v1.1 NO se toca; solo cambia su papel.
C5: se reutilizan Ring Attention, DistServe/Mooncake/Parallax, vLLM/SGLang
como referencia de kernels y llama.cpp PR #27058 (ABIERTA, sin merge —
citada con su estado exacto) como backend RPC experimental con health check.
Fuente normativa: docs/PREFILL_ARCHITECTURE.md; números:
docs/PREFILL_BENCHMARKS.md; límites honestos: docs/PREFILL_LIMITS.md.

## D-13 (iter-7, 2026-12-08) — Cierre del release-only: era el harness F1-2, no el motor

El experimento del ultimatum aisló la causa: (1.1) el caso mínimo del único
fallo release real (prop_adversarial_regressions con el bug del harness
F1-2, caso minimizado por el shrinker y guardado en
evidence/prop-adversarial-debug.log) pasa HOY en dev Y release tras la
corrección del harness de iter-5; (1.2) los experimentos de punto flotante
quedan N/A CON RAZÓN: el fallo era una aserción mal formulada del test
(troceo a 64 B en vez de LEAF_SIZE), no reordenamiento float; (1.3) grep de
debug_assert en moev-core/src: CERO ocurrencias (no hay aserciones
solo-dev); (1.4) hallazgo adicional S-49: prop_config fijaba cases=1000 y
PROPTEST_CASES se ignoraba — el ">26 min" era DURACIÓN, no fallo; arreglado
para que la env var funcione. VEREDICTO: no hay bug release-only del motor;
la suite completa de 1000 casos sigue corriendo como verificación
definitiva (comando de reanudación en ITERACION-7-ESTADO.md). T2 Miri: 4/4
stages exit 0 tras dos fixes del SCRIPT (node bin-only → --bins; aislamiento
getcwd de proptest → -Zmiri-disable-isolation, documentado en el script).

## D-14 (v1.3-diseño, 2026-12-09) — Agente Reactivo Determinista: diseñar ahora,
## implementar con CI verde (Regla 6 del mandato)

Diseño definitivo en docs/AGENT_REACTIVE_DESIGN.md (MAPE-K, 9 métricas
tipadas, 6 reglas de árbol de fallos, 7 acciones cerradas por enum, FSM con
backoff 30→60→120 s y breaker N=3, Verificador golden-state externo con
rollback ≤30 s, modos observe-only/guarded/full con promoción por golden
dataset). El crate moev-agent se implementó con CI del motor base EN
PROGRESO (suites de 128 casos al cierre de iter-7 sin fallo alguno): la
puerta dura del mandato es que ninguna acción se ejecuta en producción —
stage 1 observe-only es el default compilado (operational_stage=1 en
agent_rules.toml) y el executor DENIEGA ejecutar en stage 1
(ExecError::ObserveOnly, testeado). Sin CI verde final no hay release del
agente, solo el crate verificado en el sandbox.

## D-15 (iter-9): promoción del agente a guarded (stage 2)

Criterio del mandato: paso a guarded SOLO si las reglas aciertan ≥95 % en el
golden dataset. Resultado: 70 escenarios etiquetados (56 fallos de 6 clases +
14 negativos de frontera), precisión 100 %, matriz de confusión diagonal
perfecta (evidence/golden-dataset.log). Aplicado: operational_stage=2
(config v4) — solo ClearCache y OpenDiagnosticTicket ejecutan; EvictPeer/
RevertUpdate/QuarantineNode quedan guardados (GuardFailed, registrado en
ledger con la acción concreta). La integración con el motor base queda
validada por fault_sim+bench_loop+chaos (agent-tests exit 0).

## D-16 (iter-9): BUG F1-4 — token de corrección del master

`run_until` colgaba (la suite de 128 casos no moría por contención de CPU
como se sospechó en iter-8: era un bucle infinito REAL cuando el master
rechazaba la primera propuesta del draft). Decisión: al rechazo en posición
i, el master EMITE su token (corrección) y el estado avanza — garantiza ≥1
token por ronda y trayectoria idéntica al greedy del master (la propiedad
de igualdad con la referencia lo verifica). El root del selftest QEMU NO
cambió (eb66a86c…): las rondas del selftest no pasan por esa ruta. Los
exits de QEMU se re-capturaron con PIPESTATUS (los de iter-8 enmascaraban
el exit de tail).

## D-17 (iter-9): retirada de fuentes no verificables

bcinr-logic, selfheal y kavach se RETIRAN (B2: no localizables como fuentes
de diseño; homónimos ajenos). Sustituidas por Kephart & Chess 2003 (venue
corregido: Computer IEEE, NO IBM Systems Journal), Cheng et al. 2009
(LNCS 5525), Vesely et al. 1981 (NUREG-0492) y Helmert 2006 (JAIR 26).
Egret queda como verificado-por-búsqueda iter-8 (no re-verificado iter-9).

## D-18 (iter-9): pentest/caos con veredictos honestos

Regla aplicada: NO DETECTADO → issue abierto + prohibición de afirmar
protección. Abiertos: ISS-1 (truncado de cola de receipts indetectable sin
root anclado) e ISS-3 (Sybil/eclipse en DHT sin control de admisión). Los
huecos del Monitor que el caos iba a encontrar (cota vram, staleness) se
CORRIGIERON antes de la campaña en vez de documentarse como bugs abiertos:
value/omission/latency quedaron en DETECTADO con log.

## D-19 (iter-10): estrategia clippy pedantic/nursery

Comando del mandato ejecutado: `cargo clippy --workspace --all-targets --
-D warnings -W clippy::pedantic -W clippy::nursery` → **0 errores** (log
evidence/clippy-iter10.log). Decisión: el código de BIBLIOTECA pasa limpio
sin allows; el código de TESTS lleva allow JUSTIFICADO
(`clippy::pedantic/nursery/too_many_arguments`) porque los tests priorizan
legibilidad, trazas --nocapture y fixtures de 10 campos. Hallazgo del
propio clippy corregido: ATK5 de receipts verificaba la ancla ORIGINAL
en vez de la forjada (aserción vacua inadvertida) — arreglado antes del log.

## D-20 (iter-10): umbral de staleness 5 s

`STALENESS_MAX_MS` baja de 300 s a **5 s** (mandato caos: reloj desviado 5 s
debe detectarse). Efecto: snapshots de sensores con reloj >5 s desfasado se
rechazan (MonitorError::OutOfRange) — los snapshots del futuro también. El
caos verifica: skew 6 s → rechazado; skew 1 s → tolerado (diseño).

## D-21 (iter-10): ancla de cadena — variante "alternativa" del mandato

Se elige la variante del mandato: ancla firmada con NÚMERO ESPERADO de
receipts + root final (blake3 encadenado), emitida al cerrar la sesión y
verificada en toda lectura — frente a mutar el layout de Receipt (rompería
RECEIPT_LEN, fuzz y el root de selftest aceptado eb66a86c). El root se
recalcula cubriendo TODA la cadena. La expulsión formal del líder bizantino
queda como roadmap (la iter-10 garantiza solo la DETECCIÓN: BadHeight en
doble propuesta, InvalidProposal en fork).

## D-22 (iter-10): admisión DHT — PoW + ASN + k-diversos

Capas: (1) PoW ligera por identidad, calibración por defecto 2⁰..2⁴ — en la
sonda operativa se usa 2⁴ (16 hashes/identidad: trivial para honestos, reduce
la suerte del nonce fijo a 1/16); (2) tope `max_per_asn_per_bucket=2` — la
barrera DURA contra eclipse de un solo host; (3) `closest_diverse` garantiza
vecindad con diversidad. Limitación declarada: ASN auto-declarado (S-54);
`insert()` sin guardas se conserva SOLO para compatibilidad de tests — el
camino de producción es `insert_admitted`.

## D-23 (iter-11): ISS-4 era falsa alarma — release es el perfil de batería

Medición reproducible: release `--test-threads=1` = 5/5 en 40 s (exit 0);
debug = >60 s por propiedad (CPU del HIJO activa: 15,5 s user/60 s — la
lectura "CPU 0" de iter-10 era del proceso cargo padre). Las 4 hipótesis del
mandato (locks invertidos, mpsc sin lector, join circular, shrinker) quedan
DESCARTADAS por lectura del código (monohilo, sin locks ni canales) y por la
ejecución release verde. Decisión: la batería de aceptación del workspace es
`cargo test --workspace --all-targets --release` (también es el criterio del
mandato); el perfil debug sigue siendo válido para suites unitarias cortas.

## D-24 (iter-12): policy-drop exige rama `ct state established,related`

Caso mínimo (nftables 1.0.9 en unshare -rn): chain out con `policy drop` +
`tcp dport 8000 counter accept` → el SYN del curl se acepta (contador 1 pkt)
pero el HTTP termina en timeout: los SYN-ACK/respuestas del LISTENER también
atraviesan el hook output y caen en la policy. Regla: toda política de
egreso con policy drop necesita `ct state established,related accept` como
primera regla; en iptables legacy no ocurre si la política es ACCEPT y solo
se añaden DROP puntuales (por eso iter-11 no lo detectó). Evidencia:
nftables-netns.log (1.ª corrida con timeout + 2.ª con 200).

## D-25 (iter-12): decisiones de diseño iter-11 formalizadas con caso mínimo

1. **Re-encode canónico** (moev-net::decode_strict): un prefijo que corta en
   frontera de campo ES un perfil válido más corto; la longitud mínima sola
   no basta. La igualdad `encode(decode(buf)) == buf` rechaza todo
   truncamiento sin vetar defaults legítimos (hardware=0=Gpu2To8Gb) +
   `asn > 0` (RFC 7607 reserva el ASN 0) → 47/47 DETECTADO.
2. **Firma del último receipt** (moev-core caos 17): la cadena cubre las
   firmas en prev_hash (BLAKE3 del receipt completo codificado) — alterar un
   receipt intermedio rompe prev_hash (BrokenChain) ANTES de llegar a la
   firma. Para ejercitar el rechazo estricto ed25519 (malleability) se
   altera el ÚLTIMO receipt; la cobertura prev_hash es tamper-evident por
   dos vías.
3. **Pin esp-hal =1.0.0-rc.0 + esp-wifi 0.15.1**: la pareja 0.16/0.11 sugerida
   era falsa (esp-wifi 0.11 exige esp-hal ^0.22; xtensa-lx-rt 0.17.2 → 50×
   E0787 con ambos forks de rustc). rc.0+0.15.1 compila exit 0 (frío y
   release) con `-Z build-std=core,alloc`.

## D-26 (iter-13): el relay que diala por un netns ESPEJA la allowlist

Caso mínimo (s56-relay-socket.log): con nat REDIRECT activo, el enforcement
TCP pasa del kernel al relay — un proceso del netns que alcanza el socket
unix del broker diala cualquier destino con la policy drop del kernel intacta
(0 paquetes contados). Regla: (1) el broker aplica el MISMO allowlist que el
kernel antes de dialar (sin DNS ni texto en la trama, un dial por conexión,
rechazo con log); (2) kernel y relay se generan de UNA SOLA fuente de
política (desincronización = hueco o bloqueo falso); (3) el relay es TCB:
entra en el fuzz y en el threat model. Evidencia: bypass reproducido (TLS
real con policy drop activa) + 11/11 evasiones rechazadas por el broker
endurecido.

## D-27 (iter-14): el consenso dual-source es la única vía para afirmar ASN

Caso mínimo (s57-dual-source.log): una sola fuente externa puede mentir o
estar comprometida. Regla: el ASN solo se afirma con DOS fuentes
independientes en consenso (`verify_dual`); discrepancia → `AsnUncertain`
(no alimenta reputación en ningún sentido); una sola fuente → `LookupFailed`
(sin consenso); consenso contra lo firmado → `AsnSpoof`.

## D-28 (iter-14): enforcement de una sola fuente + token por conexión

Caso mínimo (s56-tcb.log): kernel.rules y broker.allowlist se DERIVAN de
policy.json (sha256 incrustado en ambos; desync → el broker se niega a
arrancar: denegación, nunca hueco) y toda conexión al relay exige token
Ed25519 fresco de un solo uso (nonce+ts firmados; reutilización → rechazo).
El relay y el kernel comparten el mismo origen canónico: la sincronización
manual ya no puede derivar.

## D-29 (iter-15): los artefactos grandes NO entran en git — nunca

Caso mínimo (tarea0-git-fix.log): 11 tarballs + 1 bundle + 1 zip commiteados
→ `.git` = 312 MB para un proyecto de 375 ficheros de texto. Se purgó el
historial con `git filter-repo --invert-paths` (312 → 2,7 MB en 0,81 s; 29
commits; 0 commits tocan *.tar.gz/*.zip/*.bundle) y `.gitignore` duro hacia
adelante (`*.tar.gz *.bundle *.zip target/ .env`). Los artefactos de release
son datos, no código: viven en `download/backups/` (fuera de git) y el
historial completo viaja como `download/moev-completo.bundle` (2,4 MB,
`git bundle verify` OK, clone test 29/29 commits + 375/375 ficheros).
Regla: cualquier fichero >1 MB que no sea fuente o log de evidence se
propone explícitamente antes de commitearse.

## D-30 (iter-15): las credenciales tampoco — .env strip del historial

`.env` (DATABASE_URL) estaba TRACKED y viajaba en el bundle. Se stripó del
historial en el mismo filter-repo, se restauró al working tree y quedó
ignorado. Regla: ningún fichero de credenciales se commitea ni se empaqueta
en entregables; en el zip final el `.env` se excluye siempre.

## D-31 (iter-15, Q4): identidad de firma — ad-hoc SOLO reproducibilidad local

El par ad-hoc de cosign (iter-14/15) sirve para demostrar el roundtrip
sign→verify con la CLI pineada v2.4.1, NO para firmar releases de
producción. Procedimiento EXACTO para producción (no ejecutado en el
sandbox — requiere identidad del operador):
1. **Sigstore keyless** (preferido): `cosign sign-blob --yes <binario>` con
   identidad OIDC del operador (`--identity-token` de un IdP compatible
   Fulcio) → certificado efímero + transparencia en Rekor; verificación:
   `cosign verify-blob --certificate-identity <email> --certificate-oidc-issuer <issuer> --certificate <cert> --signature <sig> --insecure-ignore-tlog=false <binario>`.
2. **KMS/HSM** (alternativa): `cosign sign-blob --key hashivault://<key>` o
   `--key awskms://...` — la clave privada JAMÁS toca disco.
3. El par ad-hoc se documenta como cualificador permanente hasta que exista
   (1) o (2). CONSECUENCIA: el «release candidate» iter-15 NO es un release
   de producción — es un artefacto reproducible con firma de prueba.

## D-32 (iter-16): parámetros abiertos del Entregable 5 fijados con valores por defecto

La spec §8.3 no fija la half-life de Q_bw ni los umbrales de prefill/
almacenamiento. Se fijan para poder implementar y testear (credit.rs):
Q_bw hl 6 h/1,5 h (asimetría 4× igual que Q_lat/Q_avail) y umbrales
prefill=400 / frío=300 per-mille (comité=600 según la spec). Son DEFAULTS
de diseño, no mediciones: el operador los calibra con datos reales de red
(descubrimiento/balance, Entregable 6) antes de producción.

## D-36 — moev-consensus en DEBUG no cabe en 900 s de sandbox: CI lo exige con margen

La medición local de B1.1 (timeout 900 cargo test --locked -p moev-consensus,
debug, 2 CPUs del sandbox) terminó con **exit 124 (agotado)**: los proptest
prop_safety_contiguous_commits y prop_view_change_preserves_prefix superan
60 s cada uno en debug y el conjunto excede 900 s. En RELEASE el mismo
conjunto tarda 2,58 s (q6-rerun-iter16.log). El paso de CI añadido
(linux-x86_64, timeout 900 s ≥ 600 s del mandato) queda en ci.yml; su
resultado real depende de los runners de GitHub (4 vCPU) y solo es
verificable al ejecutar Actions remotamente (no disponible desde este
sandbox — cualificador declarado). El check_all local usa --release (F0.4).

## D-37 — Reciclaje #11 restauró el git y borró lo no-trackeado; el contenido se re-ancló

Al abrir iter-17 el sandbox restauró la historia a `d45a72b` (48 commits,
estado F0.4c) y borró todo lo no-trackeado: bundle, zip binario,
r1-continuous.log, proceso R1 (nohup setsid NO sobrevive al reciclaje — R-27
confirmado empíricamente), tools/, target/. El CONTENIDO de iter-16
sobrevivió como ficheros modificados (127 M) y se re-ancló en `bc0b2dd`.
Los commits 24e0ea3/91ce9c3/77fbf87/7e35bef perdieron su hash pero no su
contenido. Regla reforzada: commit después de cada gate verde.

## D-38 — RUSTSEC-2026-0620 aceptada tras verificación EMPÍRICA (no solo plausibilidad)

La justificación "AVX-512 no compilado" se demostró con dos pruebas (mandato
N5): (1) `cargo tree -e features -i curve25519-dalek` muestra cero features
avx/simd en la cadena (solo precomputed-tables vía ed25519-dalek "fast");
(2) `objdump -d` de los artefactos release (libmoev_ffi.so 41 KB, moev
748 KB) contiene **cero** instrucciones zmm/vpternlog sobre 60.479
instrucciones desensambladas del .so. Logs:
evidence/n5-cargo-tree-features.log + evidence/n5-objdump.log. La advisory
queda aceptada CON VERIFICACIÓN EMPÍRICA; seguimiento en R-29 (migrar
cuando ed25519-dalek publique dalek >=5.1).

## D-39 — B1.1 se cierra por N1.b: perfil ci-debug (opt-level=2 + asserts)

El consensus en DEBUG puro no cabe en 900 s de sandbox (D-36, exit 124).
El paso de CI usa ahora el perfil `ci-debug` (opt-level=2,
debug-assertions=true, overflow-checks=true): mantiene la cobertura de
asserts y la medición local con 2 CPUs da **exit 0 en 161 s** (build+test),
6x por debajo del presupuesto de 900 s. El CI remoto sigue sin poder
ejecutarse desde el sandbox (sin credenciales gh) — se declara en
BLOQUEOS_EXTERNOS; lo VERIFICADO es el perfil y su medición local.

### D-40 — Lockfile congelado en 0.3.6 (iter-18)
`cargo update --dry-run` muestra 4 updates compatibles (combine 4.6.10,
cpufeatures 0.3.2, rand 0.10.5, schannel 0.1.31). Decisión: NO aplicar — el
lockfile queda congelado para reproducibilidad; ninguna es security-fix (el
audit de 188 deps da 0 advisories con --deny warnings). Revisión en iter-19.
Log: evidence/t5-cargo-update-dryrun.log + evidence/t5-cargo-audit-fresco.log.

### D-41 — Toolchain xtensa sin espup (iter-18)
espup 0.19 no es usable sin GITHUB_TOKEN (rate-limit de la API de GitHub).
Camino reproducible adoptado: fork esp-rs v1.100.0.0 desde las releases de
esp-rs/rust-build (rust + rust-src, install.sh a ~/.rustup/toolchains/esp) +
crosstool-NG gcc 16.2.0_20261109 (sha256 verificado) + esp-bootloader-esp-idf
0.7.0 para los linker scripts + `-mdynconfig=xtensa_esp32.so` con
XTENSA_GNU_CONFIG. Nota: `git bundle verify`/component-add no funcionan en
toolchains linked; `-Tlinkall.x` directo al gcc falla (hay que usar
`-Wl,-Tlinkall.x`). El 1.5 GB de target/ del firmware es regenerable.
Log: el build exit 0 del firmware (ELF 8.548 B).


## ADR-013 (iter-18): la verificación bit-a-bit sobrevive con pesos reales

**Contexto (B1/B2, evaluación externa):** TinyMoE garantiza dequant(quant(w)) == w
por construcción (S-34/R-15); con un modelo REAL cuantizado (Qwen2.5-0.5B Q2_K,
sha256 9ee36184…) la pregunta era si dos ejecuciones independientes del mismo
GGUF producen el mismo receipt bit a bit.

**Resultado medido** (`evidence/B1-modelo-real-comite.log`): **MODEL_REAL_OK ×3**
— dos instancias separadas de llama-server (commit pineado 7de1119…), mismas
condiciones (threads=1, temperature=0 greedy, seed=42, n_predict=32,
cache_prompt=false) → receipts blake3 idénticos `f290a1e0…e2e7` (master y nodo).

**Incidente documentado:** la primera ejecución dio BIT_A_BIT_FAIL (byte 0) por
un bug del PROPIO TEST: la cadena del rol ("master"/"node") entraba en el hash,
con lo que los receipts diferían por construcción. El receipt hashifica solo
estado del cómputo (prompt, longitud+contenido, longitud+tokens); el rol es
etiqueta de log. Corregido y re-verificado ×2 (4,16 s / 4,19 s).

**Decisión:** el comité puede verificar con modelo real SIN tolerancia numérica
siempre que se cumplan las condiciones de determinismo (threads=1 obligatorio,
greedy, seed fija). La regla del §11.3 del spec (comparar Int8 con tolerancia,
nunca floats crudos, entre GPUs distintas) queda como salvaguarda para
hardware heterogéneo, no necesaria para instancias homogéneas del mismo
binario. El parámetro `role` se conserva en `canonical_bytes()` para los
mensajes de error, fuera del hash.
