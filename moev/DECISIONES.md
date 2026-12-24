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

### D-44 — Paquete canónico normalizado por modos (iter-20 T0)

**Contexto:** el reciclaje #14 dejó el worktree con 373 ficheros a modo 755.
El paquete v4 (`b8da7712…`) se había construido desde ese estado; tras
restaurar los modos de HEAD (644), el mismo contenido generaba otro sha256
(`04cca0a3…`) → la reproducibilidad byte a byte dependía de los permisos del
worktree, que el sandbox altera en cada reciclaje.

**Decisión:** la receta del paquete canónico pasa a incluir
`tar --mode=a-x,u+rwX,go+rX,go-w` (ficheros 644, directorios 755 DENTRO del
paquete). Prueba A/B/C en `evidence/T0-reparacion-arbol-iter20.log`: árbol
644, árbol todo-755 y árbol con modos de HEAD producen el MISMO paquete
(`d3585b17…`). El v4 queda regenerado como v4.1 `d3585b17…` (mismo contenido;
sidecar, portal y PACKAGING_POLICY §5 actualizados).

**Consecuencia:** `mismo árbol → mismo sha256` es ahora verdadero con
independencia del estado chmod del sandbox.

## ADR-014 (iter-21 T1): tres reglas de determinismo PORTABLE entre arquitecturas

**Contexto (T1 cross-hardware, evidence/T1-cross-hardware.log):** el mismo flujo
core (TinyMoE + comité + 4 receipts firmados) ejecutado en x86_64 nativo y en
aarch64 bajo QEMU produjo receipts DIFERENTES. El bisect por capas encontró DOS
causas reales encadenadas:
1. las raíces de los receipts hashificaban estado f32 CRUDO (no portable:
   contracción mul+add a FMA según la ISA y orden de acumulación);
2. el `ts` del cuerpo FIRMADO salía de `Instant::now()` — tiempo de PARED — con
   lo cual dos ejecuciones honestas del mismo cómputo en máquinas distintas
   producían receipts distintos (ts=0 vs ts=10 medidos).

**Reglas que se adoptan (aplican a TODO el árbol de receipts, fixture y FFI):**
1. **Raíces sobre estado Int8** con la escala FIJA declarada (S-34, §11.3):
   `serialize_int8` — aritmética entera, mismos bytes en toda ISA; el paso de
   cuantización es la tolerancia declarada del spec para hardware heterogéneo.
2. **`mul_add` explícito en TODA la matemática compartida** (R-15 evolucionado):
   el fma explícito es correctly-rounded en toda ISA → bit a bit portable; el
   backend ya no puede contraer según la arquitectura.
3. **Solo reloj LÓGICO dentro de cuerpos firmados** (§8.1): SimClock avanza un
   tick fijo (10 ms) por lectura; el tiempo de pared queda PROHIBIDO en receipts.
   El `canonical_state()` del modelo real (dominio moev-qwen-state-v1) ya era
   determinista y no cambia (verificado: BIT_A_BIT_PASS con hash idéntico).

**Coste:** los hashes de receipts del fixture CAMBIAN (deliberado: portabilidad);
el hash del test FFI/Qwen NO cambia (verificado 74312d71… = iter-20). Sin esta
decisión, MoEV no puede verificar receipts entre nodos heterogéneos — que es su
razón de ser.
Log: evidence/T1-cross-hardware.log (CROSS_HW_PASS x86_64 == aarch64-QEMU).

**Enmienda `iter-57e` (2026-12-23 — alcance real CPU vs GPU, [`docs/ADR-024-gpu-hardware-classes.md`](docs/ADR-024-gpu-hardware-classes.md) §5):**
las 3 reglas anteriores garantizan canonicidad bit a bit en el núcleo entero/Int8 de Rust (`x86_64 == aarch64`, `Q5`) y entre instancias del **mismo backend/clase de hardware** (`CPU↔CPU` o `GPU_T4↔GPU_T4`). En la medición real de `moev-ffi` con `OLMoE-1B-7B-0924-Instruct-Q4_K_M` (`evidence/iter57e-colab-t4-ffi-ngl.log`, pin #19), **`CPU` (`-ngl 0`) vs `CUDA sm_75` (`-ngl 99`, `Tesla T4`) coincidieron en `5/8` tokens pero dieron `EXACT_TOKENS=false`, `EXACT_STATE_ROOT=false` y `EXACT_RECEIPT=false`** por el orden de reducción FP16/MMQ en GPU. Por tanto, la verificación bit a bit de receipts de modelo **exige comités homogéneos por `HardwareClass`/backend** (o una futura ADR de verificación con tolerancia para cruces `CPU↔GPU`).

### D-45 — Limpieza del índice git al inicio de iter-22 (regla operativa)

**Contexto:** al abrir la sesión de iter-22 el índice git contenía 30 ficheros
pre-staged del snapshot del sandbox: `.kv-cache/*` (llama.cpp precompilado,
28 MB), `.work/*` (artefactos de iter-20/21, 479 MB) y
`download/moev/.work/*.out`. Ninguno pertenece al árbol de control de versiones
(hook D9: >1 MB fuera de git salvo `*.bundle`).

**Decisión:** `git reset HEAD .kv-cache .work download/moev/.work` al inicio de
la iteración, antes de cualquier commit. El índice queda en 0 ficheros staged;
los directorios siguen en disco como `untracked` (no se borran: contienen
artefactos de reconstrucción). La regla operativa se añade al inicio de cada
iteración: verificar `git diff --cached --name-only` y limpiar si hay ficheros
pre-staged del snapshot.

**Consecuencia:** ningún commit de iter-22 puede arrastrar binarios ni logs del
sandbox; el paquete canónico se genera con las exclusiones de política D-44
(`--mode` + exclusión `.work`), que ya no dependen del estado del índice.

### D-46 — ISS-7: réplica adaptiva EN EL MOTOR y lectura factible del umbral del 20% (iter-22 T1)

**Contexto (evidence/T1-iss7-replica.log):** iter-21 T2 midió el colapso con
hotspots (74,6 → 6,5 tok/s con Zipf(1.15)) y probó que la réplica ESTÁTICA del
top-16 aporta marginal (6,8). El prompt de iter-22 pedía la réplica ADAPTIVA
en el motor real: ventana deslizante de N tokens, umbral del 20% de
activaciones, réplica en segundo nodo/slot y enrutamiento al menos cargado.

**Hallazgo de diseño — la lectura del umbral en LLAMADAS es infactible:** con
muestreo top-k SIN reemplazo un experto recibe a lo sumo UNA llamada por
token, así que su cuota de llamadas de la ventana está acotada por
`1/top_k = 12,5%` (top_k=8): un umbral del 20% sobre llamadas NUNCA se
dispararía (primera ejecución verificada: cero réplicas, THROUGHPUT_NO_CHANGE
con esa causa). La lectura que hace el umbral operativo y fiel a la intención
("experto caliente") es la participación en TOKENS de la ventana que
activaron al experto (inclusión): e1 ≈ 0,88 con Zipf(1.15) → dispara; e2 ≈
0,59 → dispara hasta el presupuesto; los residuales (<20%) no consumen
presupuesto.

**Decisión:** `moev_core::replica::AdaptiveReplicaRouter` es código del motor
(ventana N=512, umbral 20% en tokens, réplica en segundo nodo — o segundo
slot del mismo nodo en sandbox —, enrutamiento por cola menor con desempate
por ROTACIÓN determinista, rebalance en borde de ventana con retiro por
histéresis a umbral/2). Sin azar ni tiempo de pared (ADR-014 aplica a todo el
motor). Resultado verificado: 6,5 → 8,8 tok/s (8 nodos, +34%) y 8,7 → 12,3
tok/s (16 nodos, +42%, objetivo ≥10 alcanzado). Punto de operación
recomendado: 16 nodos + réplica adaptiva.

**Coste/consecuencia:** el techo de capacidad en 8 nodos es ρ=1,0 (8
llamadas/ventana con 8 llamadas/token → 10,0 tok/s máximo teórico): por eso
el objetivo ≥10 se alcanza con 16 nodos y no con 8 (8,8 < 10) — causa
medida, no supuesta. La suite core completa queda en verde; el módulo añade
5 tests unitarios y un banco determinista. ISS-7 se cierra; la extracción de
la distribución REAL de expertos (llama.cpp instrumentado) queda como mejora
futura declarada, no como parte del cierre.

### D-47 — limpieza del índice git al inicio de iter-23 (regla operativa recurrente)

**Contexto:** el reciclaje del sandbox re-staged 4429 ficheros del snapshot
(`.kv-cache/*`, `.work/*`, `upload/*`, `download/moev/.work/*`) en el índice
del repo raíz. Mismo patrón que D-45 en iter-22.

**Decisión:** `git reset HEAD` total al abrir cada sesión, ANTES de cualquier
commit (`git diff --cached --name-only` → 0). El índice de trabajo del repo
moev (download/moev) se mantiene limpio por separado. Ningún commit de
iter-23 arrastrará binarios del snapshot (hook D9).

## ADR-015 (iter-23 T2): verificación FFI cross-hardware — contrato intra-máquina primario, Int8 en el límite como mejora futura

**Contexto (medido, no especulado):** iter-22 midió FFI_CROSS_FAIL entre
x86_64 y aarch64 con kernels por-arquitectura (AVX2/FMA vs NEON): divergencia
en `out_root` de los receipts (= blake3 de los logits f32). iter-23 T1
ejecutó la hipótesis (a): rebuild del pin 7de1119 en AMBAS arquitecturas con
kernels genéricos C (`GGML_NATIVE=OFF` sin FindSIMD, switches SIMD OFF,
`GGML_OPENMP=OFF`) y `-ffp-contract=off -fno-fast-math` con el MISMO gcc
14.2.0-19 host y cross → **FFI_CROSS_FAIL_STILL**: el digest sigue difiriendo
(x86_64 `46f5150a…` vs aarch64 `66ef6d91…`), con BIT_A_BIT_PASS intra-máquina
en ambas. El micro-test de libm (mismas flags en ambas arqs) descartó libm
como causa: expf/logf/tanhf/sinf/cosf/sqrtf/powf bit-idénticos (única
divergencia: signo del NaN de `logf(-1.5)`, dominio inválido que el forward
no llama). La causa residual queda localizada a la capa ggml/llama
(rutas `#if` por-arq, selección de instrucciones por-target, NEON-baseline en
aarch64) — discriminarlas exige bisect por capa con instrumentación del pin,
fuera de alcance de esta iteración. Coste medido del modo determinista:
~5,5× más lento en carga x86_64 (35,2 s vs 6,4 s) SIN lograr el pase.

**Opciones evaluadas:**
1. **(a) Kernels deterministas** — MEDIDA en iter-23 T1: INSUFICIENTE
   (FAIL_STILL) y cara (5,5×). Descartada como vía principal.
2. **(b) Raíces Int8 en el límite FFI** (ADR-014 regla 1 aplicada a los
   logits: `out_root` sobre Int8 con escala DECLARADA, no sobre f32) —
   absorbe divergencias de ULP pero NO es determinismo: P≈6e-7 de cruce de
   frontera por logit (~0,7 esperados en 1,2M logits) → el mismo modelo en
   dos arqs divergiría esporádicamente (~1 receipt de cada ~2 sesiones en el
   peor caso). Mejora FUTURA viable para AMORTIGUAR, no para garantizar.
3. **(c) Contrato intra-máquina** — lo MEDIDO y verde en ambas arquitecturas
   (BIT_A_BIT_PASS ×2, iter-22 e iter-23): cada nodo verifica SUS receipts
   contra SU propia ejecución del mismo GGUF (threads=1, greedy, seed fija —
   B2). La identidad entre nodos heterogéneos pasa a ser un problema de
   ATTESTATION (perfil de hardware declarado + muestreo de re-verificación
   entre nodos del MISMO perfil), no de bit-a-bit universal.

**Decisión:** se adopta **(c) como contrato primario** de la red MoEV hoy:
- La propiedad verificable que MoEV garantiza es «un nodo reproduce bit a bit
  la sesión que firma (mismo GGUF, misma máquina, determinismo B2/ADR-014)» —
  verificado en x86_64 y aarch64.
- La portabilidad bit-a-bit ENTRE arquitecturas de la capa FFI NO se afirma
  (FFI_CROSS_FAIL_STILL medido) y queda excluida de las afirmaciones públicas.
- **(b) queda registrada como mejora futura CONDICIONADA**: si MoEV necesitara
  verificación entre nodos heterogéneos, el camino es raíces Int8 de logits
  con escala declarada + límite de tolerancia declarado en el spec (§11.3),
  aceptando el riesgo de frontera (~0,7 cruces/sesión) y su resolución por
  muestreo entre nodos del mismo perfil — NO como garantía silenciosa.
- **(a) queda descartada** salvo que un bisect por capa demuestre que una
  ÚNICA ruta difiere y puede portarse (el coste 5,5× y la falta de garantía
  la vuelven mala apuesta de rendimiento).

**Consecuencias para la red MoEV:**
- HARDWARE_REQUIREMENTS/OPERATOR_GUIDE ya no prometen receipts portables
  cross-arch en la capa FFI (la capa MOTOR sí: CROSS_HW_PASS de iter-21
  T1 sobre TinyMoE+comité — ADR-014 cubre el motor propio).
- El comité de un nodo solo acepta receipts que PUEDE reproducir en local
  (el flujo iter-19/22 ya funciona así: master y nodo son instancias locales
  del mismo GGUF).
- El perfil de hardware entra en la attestation futura (§8.1): receipts
  anotados con arq+build-flags del nodo, para que el muestreo de
  re-verificación agrupe por perfil.

**Log de la decisión:** evidence/T2-adr-015.log (esta ADR escrita y
referenciada desde RELEASE_NOTES.md iter-23).

## ADR-016 (iter-23 T0): Product Scope — MoEV Tiny Verified

**Decisión de producto (formalización aceptada, base de la iteración 23):**

1. **Producto principal**: `MoEV Tiny Verified` — coordinador + verificador +
   consenso + comité con TinyMoE/Qwen 0.5B. Es lo que se instala, se documenta
   y se demuestra hoy (perfil `tiny` del bootstrap y del acceptance).
2. **Nodos 2-4 GB**: ejecutan **coordinador + verificador**, NO ejecutan
   forward completo. Participan en DHT (descubrimiento), HotStuff (réplica),
   almacenamiento de KV cache y verificación de receipts (ver ADR-015: la
   verificación intra-máquina es la garantía; el nodo sin modelo valida
   criptográficamente las cadenas de receipts que firma un nodo con modelo).
3. **Inferencia real**: solo en nodos **≥6 GB RAM** (B-4: perfil `standard`
   con Bonsai 9B Q2_0; el guard de RAM del bootstrap lo hace cumplir).
4. **Contrato de determinismo**: **core fuerte (ADR-014)** — verificado
   (CROSS_HW_PASS iter-21 sobre el motor propio). La capa **FFI se decide en
   B-5(a)**: ejecutado en iter-23 T1 → FFI_CROSS_FAIL_STILL medido → ADR-015
   (contrato intra-máquina primario; Int8 en el límite como mejora futura
   condicionada; kernels deterministas descartados).
5. **Extensión documentada (no verificada, BLOQUEOS abiertos)**: `standard`
   (Bonsai 9B, B-4 — comando listo) y `high` (Qwen4-35B, B-6 — pin IQ2_S
   pendiente, PIN_PENDING).
6. **Nota epistémica**: los logs de evidence/ de iter-1 a iter-17 preceden a
   la regla estricta (iter-18 en adelante); se leen con el contexto de su
   iteración (nota de lectura añadida al LEDGER en iter-23 T2).
7. **Referencias técnicas**: PR #16016 es CUDA — no directamente aplicable.
   Fast-HotStuff NO está en la ruta crítica (los guardianes son off-path).

**Consecuencias**: el gate de producto es ACCEPTANCE_TINY_PASS (iter-23 T4);
el modo coordinador es el camino de incorporación para la mayoría de nodos
(2-4 GB) sin modelo; los perfiles standard/high quedan documentados como
extensión con sus bloqueos B-4/B-6 explícitos.

**Referencias**: RELEASE_NOTES.md (iter-23), docs/HARDWARE_REQUIREMENTS.md,
docs/OPERATOR_GUIDE.md. Log: evidence/T0-adr-016.log.

## ADR-018 (iter-24 T2): v1.5 = federación de clusters v1 por handoff verificable

**Decisión**: la v1.5 de MoEV es la **federación de clusters v1 mediante
handoff verificable**, especificada en `docs/HANDOFF_CONTRACT.md`
(HANDOFF_CONTRACT_v1, iter-24 T1). La v1.5 "clásica" que el prompt de la
iteración 24 planteó primero (sharding de ledger + HotStuff jerárquico +
PoW adaptativo dentro de una red de 10.000 nodos) queda **DESCARTADA como
opción paralela**: hay UNA sola v1.5, la federada. La clásica se documenta
aquí como alternativa rechazada, no como camino alternativo.

**Contexto**: MoEV Tiny Verified está dimensionado para 100–1.000 nodos en
UN cluster (ADR-016). La pregunta «¿y si hay 10.000?» exige elegir entre
estirar el consenso plano hasta 10.000 réplicas o repartir el problema. La
v1.5 clásica reparte el LEDGER (sharding por hash de session_id) y el
CONSENSO (comités locales + consejo), pero es inviable en una red
VOLUNTARIA:
1. el coste de coordinación de sharding (rebalanceo, cross-shard, unión/salida
   constante de nodos voluntarios) cae sobre los MISMOS operadores
   aficionados que hoy ejecutan nodos de 2–4 GB;
2. el Sybil a 10.000 nodos requiere admisión económica fuerte (PoW alto o
   identidad), que la red voluntaria no puede imponer sin romper la
   apertura (el 1% Sybil a 10.000 = 100 atacantes — docs/SCALING_SECURITY.md);
3. un HotStuff jerárquico con consejo de 13–21 réplicas vuelve a crear una
   elite de consenso: exactamente el punto centralizador que el diseño
   evita, y exige verificación cross-cluster bit a bit que ADR-015 NO
   garantiza (FFI_CROSS_FAIL_STILL medido).

**El corte**: en vez de escalar el mecanismo interno, se escala el NÚMERO
de despliegues. El número que crece es **N_clusters, no
N_nodos_por_cluster**: cada cluster sigue siendo un despliegue v1 completo
y verificado; entre clusters, el desvío (handoff) mueve SESIONES con
verificación criptográfica offline (receipts del comité de B + HandoffAnchor
firmado por B + mensajes firmados por A — §3 y §13 del contrato). Un nodo
v1 se une a un cluster v1.5 SIN cambiar su código (§12 del contrato).

**Consecuencias**:
- El trabajo de ingeniería pasa del CONSENSO INTERNO al CONTRATO DE HANDOFF
  (mensajes, anchor, directorio, prueba de deuda). HotStuff queda a 4–21
  réplicas por cluster, donde está verificado (iter-19..23).
- El ledger GLOBAL y el CU GLOBAL quedan en **v2** (federación planetaria,
  fuera de scope de v1 y de v1.5). En v1.5 la liquidación entre clusters es
  por anchor + reputación en el directorio (§10-§11 del contrato).
- Lo implementado de v1 no cambia: receipts (ADR-014), determinismo
  intra-máquina (ADR-015), paquete canónico (D-44) intactos.
- Implementación: NO implementado en esta iteración — BLOQUEO B-7 (2–3
  clusters reales, 2–3 iteraciones, coste 0 €, comandos de desbloqueo en
  BLOQUEOS_EXTERNOS.md).

**Alternativas descartadas** (con la razón exacta):
- *Sharding interno a 10.000*: coste de coordinación en red voluntaria +
  Sybil (arriba, 1-2); además rompería el ledger replicado v1 que hoy está
  verificado.
- *HotStuff jerárquico a 10.000*: elite de consenso + exige portabilidad
  bit a bit cross-arch NO garantizada (ADR-015) para un consejo heterogéneo.
- *Ledger global a 10.000*: 8.64B receipts/día, 2,2 TB/día (modelo de
  escala, docs/SCALING_LIMITS.md) — inviable sin sharding; es v2.
- *CU global a 10.000*: exige ledger global; misma clase de imposibilidad;
  es v2.

**Relación con ADR-017**: ADR-017 (iter-24 T3, reescrita) apunta a esta
ADR como la v1.5 VIGENTE y define los rangos v1 / v1.5 / v2 con la regla
de compatibilidad y la regla de honestidad.

**Referencias**: docs/HANDOFF_CONTRACT.md (la especificación), ADR-017,
docs/SCALING_LIMITS.md, docs/HANDOFF_SECURITY.md, BLOQUEOS_EXTERNOS.md B-7.
Log: evidence/T2-adr-018.log.

## ADR-017 (iter-24 T3, REESCRITA): rangos de escala con v1.5 federada por handoff

**Nota de versión**: esta ADR sustituye a la ADR-017 "clásica" que el
primer prompt de la iter-24 planteó (v1.5 = sharding + HotStuff jerárquico
+ PoW adaptativo en una red plana de 10.000). La clásica NUNCA llegó a
escribirse en este fichero: ADR-018 (mismo día) la descarta ANTES de
escribir la ADR, y esta versión nace ya federada. La sustitución se
documenta aquí para que el historial sea explícito, no silencioso.

**Decisión — tres rangos, un mecanismo por rango:**

| Rango | Qué es | Mecanismo | Estado |
|---|---|---|---|
| **v1** (100–1.000 nodos) | MoEV Tiny Verified, UN cluster | consenso HotStuff plano 4–21 réplicas + DHT + ledger replicado + CU local (todo lo verificado en iter-19..23, ADR-016) | VERIFICADO (ACCEPTANCE_TINY_PASS; número de nodos por modelos de escala, no por benchmark a 1.000) |
| **v1.5** (1.000–10.000 nodos como SUMA de islas) | federación por handoff: N_clusters × cluster v1 | HANDOFF_CONTRACT_v1 (docs/HANDOFF_CONTRACT.md): 7 mensajes + HandoffAnchor + directorio con PoW de cluster (ADR-018) | DISEÑO DOCUMENTADO, no implementado (B-7) |
| **v2** (>10.000 nodos, o CU global, o ledger global) | federación planetaria: CU global, directorios regionales, colocación | fuera de scope de v1 y v1.5 (ADR-018, alternativas descartadas) | NO diseñado en detalle; solo frontera |

**El número que escala es N_clusters, no N_nodos_por_cluster**: cada
cluster sigue siendo v1 completo (ADR-016) y conserva sus garantías; la
federación añade UN contrato entre clusters, no un mecanismo nuevo dentro
de ellos.

**Regla de compatibilidad**: un nodo v1 puede unirse a un cluster v1.5 sin
cambiar su código — el cluster v1.5 ES un despliegue v1 con el rol de
gateway de handoff activado por configuración; el gateway actúa como proxy
del protocolo de handoff para los nodos hoja (§12 de
docs/HANDOFF_CONTRACT.md). Recíproco: un cluster v1.5 acepta sesiones de
otro cluster y las ejecuta como sesiones v1 normales (receipts 193 B,
ADR-014).

**Regla de honestidad**: v1.5 NO es "un HotStuff a 10.000" — es "muchos
Tiny Verified que se hablan". Ningún documento del proyecto afirma que un
comité plano o el ledger replicado soporten 10.000 nodos: los números que
documentan POR QUÉ no (2,2 TB/día de ledger, latencia de comités grandes,
Sybil 1% = 100 atacantes) están calculados con fórmulas reproducibles en
docs/SCALING_LIMITS.md (scripts/scaling_model.py), y cada capa lleva su
punto de ruptura. Lo no verificado a escala real queda en B-7 (v1.5) y
B-8 (v2) con coste/tiempo/responsable.

**Consecuencias**:
- Las decisiones de iter-19..23 (HotStuff plano, DHT simple, ledger
  replicado, modo coordinador) son CORRECTAS para v1 y NO se tocan.
- La inversión de ingeniería de v1.5 va al contrato de handoff y al
  directorio, no al consenso (ADR-018).
- El salto v1.5 → v2 (CU global) queda bloqueado tras dos fronteras
  explícitas (B-7/B-8) en lugar de por silencio.

**Referencias**: docs/HANDOFF_CONTRACT.md, ADR-018, docs/SCALING_LIMITS.md
(números y puntos de ruptura), docs/HANDOFF_SECURITY.md, RELEASE_NOTES.md
(Rangos de escala), BLOQUEOS_EXTERNOS.md B-7/B-8.
Log: evidence/T3-adr-017-federada.log.

## ADR-019 (iter-29): rotación fractal de carga — admisión, 2-elecciones, DRR por aporte, handoff MBB, erasure

**Contexto**: el operador pidió eficiencia, justicia, continuidad sin
ruptura y escalado "casi fractal". Los hallazgos matemáticos y sus números
están en docs/ROTACION_FRACTAL.md y evidence/T1-rotacion-model.log
(semilla 2718; ejecutable: scripts/rotation_model.py).

**Decisión (5 piezas, un bucle)**:
1. **Admisión local** (E): backpressure por Pollaczek–Khinchine con los
   tiempos MEDIDOS de prefill (32K=11,6 s, 128K=45,4 s): ρ_max = W/(W+E[S])
   con W=30 s → 224/h (32K) y 32/h (128K) por worker. El exceso λ SE DESVÍA,
   nunca se encola: el criterio de 30 s liga antes que la RAM (3,3 concurrentes
   por memoria en 16 GB) — la espera mínima la fija ρ, no el hardware.
2. **Asignación** (B): power-of-two-choices JERÁRQUICA (federación→región→
   cluster→nodo, misma regla por nivel): carga máx ∝ ln ln n/ln d + O(1)
   por nivel, verificada por MC (d=2: máx 4 a n=10⁶). Nunca asignación plana.
3. **Justicia del desvío** (A): DRR ponderado con Q_i = q·w_i, pesos w del
   CREDIT_LEDGER §4 (decode 1000 / prefill 800 / almacenamiento 300-400):
   cota |S_i/w_i − S_j/w_j| ≤ 2q INDEPENDIENTE de N — justicia fractal;
   turnos de attestation jerárquicos (R+C)·τ, nunca planos (N·τ rompe a
   N=1000 con el límite de 2 s).
4. **Continuidad** (D): handoff make-before-break: ventana W = 2 s
   (≥ H+3·RTT = 1,50 s), dual-serve con dedup (epoch,seq) idempotente y
   continuidad de seq vía ancla. MC: BBM pierde λ·H ≈ 10.500 receipts por
   handoff; MBB pierde 0 (200/200). PROPUESTA de edición a HANDOFF_CONTRACT
   §8 — el contrato vigente NO cambia hasta iteración propia.
5. **Durabilidad** (C): objetivo RS(20,12) (1,67× de overhead, sobrevive 8
   caídas, pérdida esperada 1,7e-03/año vs 1,1/año de rep 3 a menor coste).
   Shards colocados con (B), repair repartido con (A).

**Qué NO decide esta ADR**: la implementación Rust (ISS-8, bloqueada por
toolchain del sandbox, bootstrap la reconstruye); p de fallo por epoch
(B-9, supuesto); τ=2 ms del slice (estimación).

**Referencias**: docs/ROTACION_FRACTAL.md (derivaciones y números),
scripts/rotation_model.py, evidence/T1-rotacion-model.log,
evidence/T2-sin-cargo.log, ADR-017/018, HANDOFF_CONTRACT.md §3/§8.

**Estado (iter-30)**: piezas [A]/[B]/[D]/[C] IMPLEMENTADAS en el motor —
`crates/moev-core/src/rotation/` (fair.rs, two_choices.rs, epoch_seq.rs,
erasure.rs) + criterios cuantificados en
`crates/moev-core/tests/rotation_cierre_iss8.rs` (cargo test -p moev-core
verde, 38 tests). [E] (admisión λ_admit) queda en el oráculo Python:
portarla exige medir prefill con la FFI de llama.cpp (pendiente de
toolchain completo). La ventana MBB W=2 s del handoff queda abierta como
ISS-8b (no se edita HANDOFF_CONTRACT §8 en iter-30).

---

## Índice de ADRs posteriores (`ADR-020` – `ADR-027`)

- [`ADR-020`](docs/ADR-020-commit-rule.md) — Regla de commit `OneChain` (solo opt-in explícito vía `HotStuffState::new_one_chain`; no es BFT completo bajo partición).
- [`ADR-021`](docs/ADR-021-hotstuff2-two-chain.md) — HotStuff-2 `TwoChain` (default desde `iter-53`).
- [`ADR-022`](docs/ADR-022-hotstuff-safenode-tc.md) — `SafeNode`, quórum `2f+1` de view-change (TC) y enlace criptográfico de `high_qc` (`iter-59a`, PR #24).
- [`ADR-023`](docs/ADR-023-fair-cluster-economics.md) — Economía justa de clústeres basada en `resource-hour` (`Prefill = Decode = 1.0`, cero inflación, `CLCR1` `kind=3`, `iter-56`).
- [`ADR-024`](docs/ADR-024-gpu-hardware-classes.md) — Clases de hardware GPU (`GpuT4 = 8,0 RH/h` calibrada en silicio real; divergencia `CPU↔CUDA sm_75`, `iter-57`, enmienda `ADR-014`).
- [`ADR-025`](docs/ADR-025-privacy-tiers-honest-threat-model.md) — Niveles de privacidad y modelo de amenaza honesto (`TierA` fail-closed sin TEE real, `TierB` default con rotación `S-26` cada 50 rondas y divulgación `arXiv:2507.16372` / `2606.16461`, `iter-61`, PR #27).
- [`ADR-026`](docs/ADR-026-voluntary-contribution-honest.md) — Contribución voluntaria honesta: retira la «Regla del 1%» (`iter-33`, `DEPRECATED`) y fija «ocioso por defecto + opt-in 0..=100 % + CU sobre lo donado + salida instantánea» (`ContributionPolicy`, `iter-74`).
- [`ADR-027`](docs/ADR-027-dual-role-auditor-certificate-pay.md) — Roles duales: `NodeRole` explícito (`inference | auditor | hybrid`; gateway rechaza inferencia en `auditor`), certificado agregado `AUDC1` (`kind = 8`, `≥ 2` auditores `Valid`), pago de auditoría `10 %` del CU auditado con tope en el fondo del `3 %` (`iter-76`); operativo en `iter-77` (loop `moev auditor start`, liquidación `AUPA1` con tope sin deuda, `GET /v1/audit/certificate/{receipt_hash}`); `iter-78` añade recovery idempotente `AUDC1`→`AUPA1`, alcance integridad/no correctness (Art. 12 sí; Art. 14/seguro no) y beta `MCP` de prefill multi-llamada; `iter-79` cablea `MCP` al gateway (`AUCT1` `kind = 12`, `AUCV1` `kind = 11`, `AUCC1` `kind = 10` con umbral default `3` y mayoría estricta, `AUPC1` `kind = 13` con dedup propio y recovery), muestra determinista servida por el gateway y `scripts/soak_24h.sh`; TEE real diferido a `iter-80`.
- [`ADR-028`](docs/ADR-028-placement-intranodo-y-b-adaptativo.md) — Colocación intra-nodo por medio (`PLAN1`) y bloque especulativo adaptativo (`MUT-L2`, `iter-80`/`iter-81`): `PLAN1` valida VRAM por bytes en hardware real (2× RTX 3060), pero no modela CPU ni RAM de host; `b` adaptativo usa Leviathan exacto con `alpha` EMA (la fórmula lineal `1+k·α` se rechaza para planificar: error 11,7–54,7 %).
- [`ADR-029`](docs/ADR-029-modelo-coste-planner-ram.md) — Modelo de coste del planner (`iter-82`/`iter-83`): `estimate_cost` con `TTFT = max(GPU, RAM)` (G4), baseline GPU (G2), contexto CUDA (G1), `mmap` (G3) y KV lineal (G5); reproduce el Plan A (23 591 ms) y el Plan B (1 252 ms) de `iter-81`; `PLAN1` no cambia; perfil y tasa de RAM calibrados a esta máquina. Qwen4 real (`iter-82`): cuello y presupuestos de memoria OK, TTFT subestimado ×2,11 (24 GiB) y ×2,98 (12 GiB). `iter-83` añade `CostProfile::qwen4_iter82_node()` (GPU 4 786 mili-TFLOP/s, RAM efectiva 13 517 MB/s) y `for_architecture("qwen4*")`: 24 GiB predice 2 944 ms (+0,011 %) y 12 GiB 28 644 ms (+0,002 %), sin tocar `iter81_node`; límites CPU+RAM agrupadas, PLE SSD y tráfico ingenuo en el addendum.
- [`ADR-030`](docs/ADR-030-voto-por-vista-hotstuff2.md) — Voto por vista y rango de QC `(altura, vista)` (`MUT-C1`, `iter-83`): `on_vote` acepta un bloque distinto a igual altura solo en vista estrictamente mayor (un voto por vista); `on_proposal` local lo permite si no hay QC en/por encima de la altura; `adopt_high_qc` ordena por `(altura, vista)`. Corrige el halt de liveness del guard por altura (HotStuff-2 ePrint 2023/397, DiemBFT, AptosBFT); `locked` por vista (`MUT-C2`) queda pendiente.
- [`ADR-031`](docs/ADR-031-lock-rank-hotstuff2.md) — Rango del lock por vista en HotStuff-2 (`MUT-C2`, `iter-84`): `LockedQC { hash, height, view }`; a igual altura, un QC de vista estrictamente mayor reemplaza el lock (`ADQ`/`SafeNode` por altura y hash); tests deterministas + propiedad de 256 casos y simulación de forks. Límites: sin `justifyQC` explícito en la propuesta, sin TLA+, sin red multi-máquina real.
- [`ADR-032`](docs/ADR-032-colateral-ganancias-bounty-muestreo-estratificado.md) — Colateral de ganancias (OIM), bounty al delator y muestreo estratificado (`MUT-E1`, `iter-85`): `OimAuditParams` (`p_ppm`/`p_mille`, arranque en frío, fianza mínima 112 mCU para 1 CU, carga 2,2222/día con W=24 h, factibilidad `f/d ≤ ε/γ`, PRF `should_audit_ppm`), `BountyPolicy` 10/10/80 y `apply_verdict_with_bounty`, `EarningsCollateralLedger` (ventana 24 h, slash con conservación), `allocate_stratified_samples` y `risk_factors_for_value` cableado al gateway (40 CU → 20‰, 900 CU → 29‰). Límites: colateral/bounty aún no persistidos ni liquidados en `/v1/audit/verdict`; resto de factores S-15 sin estado por trabajador; simulación determinista.
- [`ADR-033`](docs/ADR-033-colateral-persistente-cols1-verdict-binding.md) — Colateral de ganancias persistente (`COLS1`, `kind = 14`, 112 B), binding `auditor_node_id ↔ pubkey` antes del dedup, desafío conocido obligatorio para `FraudAttributed`, slash único del 100 % (10/10/80; 10/0/90 sin delator real), replay ordenado `CLCR1`/`COLS1`, congelación de retirada mientras hay desafío abierto, `CHALLENGE_TTL_SECS = 24 h`, `GET /v1/earnings/collateral/{node_id}` y campos de colateral en status/veredicto (`MUT-E2`, `iter-86`). Límites: desafíos en memoria, auditor registrado sin quórum de slash, delator autodeclarado, crash `AUDV1`→`COLS1`, sin retiro de bounties.
- [`ADR-034`](docs/ADR-034-persistencia-auch1-frescura-ttl-borde-estricto.md) — Desafíos persistidos `AUCH1` (`kind = 15`, 205 B firmados con pubkey + Ed25519), escritura durable antes del ACK con `challenge_write_lock`, hidratación solo fresca (`now - seen_at <= 24 h`), frescura obligatoria en `FraudAttributed`/freeze/certificado y liberación estricta (`now > ts + 24 h`) en colateral y fianza (`MUT-E3`, `iter-87`). Límites: desafíos sintéticos de `/v1/audit/work` no persistidos, `SessionLog` CRC-32 no tamper-proof, auditor sin quórum de slash, delator autodeclarado, crash `AUDV1`→`COLS1` (dual-write), sin retiro de colateral/bounties.
- [`ADR-035`](docs/ADR-035-recovery-colateral-audv1-cols1.md) — Recovery idempotente `AUDV1`→`COLS1` al arrancar: verifica firma con pubkey registrada, resuelve retador desde `AUCH1` (`None` si no hay), re-cotiza slash 100 % y persiste `COLS1` una vez; `collateral_slashes_recovered` en `/v1/audit/status` (`MUT-E4`, `iter-88`). Límites: re-cotización al reinicio (sin outbox), desafío sintético 10/0/90, `SessionLog` CRC-32 no tamper-proof, auditor sin quórum, delator autodeclarado, sin retiro de colateral/bounties.
