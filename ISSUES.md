# ISSUES.md — issues abiertos que PROHÍBEN afirmaciones

## ISS-1 (CERRADO en iter-10): truncado de cola de la cadena de receipts

**Cierre (iter-10)**: implementado `ChainAnchor` (crates/moev-core/src/anchor.rs)
— compromiso firmado Ed25519 con la clave de sesión: número esperado de
receipts + root final (blake3 encadenado sobre toda la cadena). El verificador
`ChainAnchor::verify` rechaza longitud o root que no coincidan y anclas
forjadas (BadSignature). Evidencia: evidence/pentest-caos-iter10.log
(`receipt_tail_truncation result=DETECTADO`, `anchor_forged result=DETECTADO`)
+ proptest `prop_anchor_detects_truncation` 1000 casos exit 0
(evidence/tests-iter10.log). Limitación documentada: `verify_chain` SOLO
sigue sin detectar truncado de cola — el anclaje es la mitigación.

- Evidencia: evidence/pentest-caos.log (`receipt_tail_truncation
  result=NO_DETECTADO`).
- Causa: verify_chain valida estructura + enlaces prev_hash; al eliminar el
  ÚLTIMO receipt, la cadena restante es internamente consistente.
- Impacto: un atacante con acceso de escritura al almacén puede ocultar la
  actividad reciente truncando la cola sin que verify_chain lo note.
- PROHÍBE afirmar: "cadena de receipts inmune a truncado".
- Desbloqueo: anclar el root esperado de la cadena en el ledger firmado y
  compararlo en cada lectura; re-ejecutar la sonda y obtener DETECTADO.

## ISS-2 (RESUELTO en iter-9, referenciado por numeración): huecos del Monitor

Los dos huecos que la campaña de caos iba a evidenciar (vram sin cota
física — sentinel u64::MAX aceptado; snapshots obsoletos/del futuro sin
chequeo de staleness) se CORRIGIERON ANTES de la campaña
(crates/moev-agent/src/metrics.rs: VRAM_FREE_MAX_MB;
crates/moev-agent/src/lib.rs: STALENESS_MAX_MS). Los escenarios
value/omission/latency terminaron en DETECTADO con log
(evidence/pentest-caos.log). Sin issue abierto.

## ISS-3 (CERRADO en iter-10): Sybil/eclipse en moev-dht

**Cierre (iter-10)**: admisión con control — `insert_admitted` con PoW ligera
(calibración 2⁴ hashes por identidad) + tope por ASN en cada bucket (2) +
`closest_diverse` (los k-más-cercanos con diversidad de ASN). Evidencia:
evidence/pentest-caos-iter10.log (`dht_sybil_eclipse result=BLOQUEADO`:
58/58 sin minar rechazadas, solo 2 Sybil en el bucket del objetivo <5,
0 legítimos desplazados, eclipse imposible) + proptest
`prop_sybil_capped_by_asn` 1000 casos exit 0. Limitación: el ASN es
AUTO-DECLARADO (attestación criptográfica del ASN = roadmap S-54).

- Evidencia: evidence/pentest-caos.log (`dht_sybil_eclipse
  result=NO_DETECTADO sybil_aceptados=58 sybil_en_5_cercanos=5/5
  legit_desplazados=5`).
- Causa: insert() sin control de admisión (identidad gratuita, sin
  antigüedad, sin rate-limit) — la regla de cercanía de Kademlia deja que
  un atacante con claves ilimitadas ocupe la vecindad de un objetivo.
- Impacto: eclipse de un nodo por inundación de prefijo.
- Estado anterior (iter-9): NO DETECTADO → ver cierre arriba.

## ISS-4 (CERRADO en iter-11: falsa alarma — presupuesto de debug, no deadlock)

**Cierre (iter-11)**: reproducción con el comando del mandato
(`timeout 300 cargo test -p moev-consensus --release -- --nocapture --test-threads=1`)
→ **exit 0, 5/5 propiedades verdes en 40 s**. Diagnóstico: NO hay lock
invertido, ni canal sin lector, ni join circular, ni shrinker colgado — el
código del test es monohilo y lineal (verificación por lectura). La señal
"CPU 0.0" de iter-10 era el proceso `cargo` PADRE, no el binario de test: en
DEBUG, 1000 casos con firma/verificación ed25519 por caso tardan >60 s
(15,5 s de CPU user medidos en 60 s = computando activamente), y el timeout
de 60 s del diagnóstico anterior los mató. Fix aplicado: la batería del
workspace se ejecuta en RELEASE (criterio del mandato iter-11). Lección:
comparar CPU del hijo de test (moev_consensus-…), no del padre cargo.

- Evidencia: evidence/tests-iter10.log — la batería `cargo test --workspace`
  se estanca en `prop_view_change_preserves_prefix` (y `prop_safety_contiguous_commits`
  >60 s) con CPU 0.0; en ISOLADO también (`--test-threads=1`, timeout 124).
- Alcance: moev-consensus/tests/properties.rs, código PREEXISTENTE (el lib de
  consenso no se tocó en iter-10). Es el primer intento de batería completa
  del workspace (iteraciones previas corrieron per-crate).
- Impacto: NO bloquea los logs per-crate (pentest/caos/1000-cases core verdes),
  pero impide una única puerta verde del workspace completo.
- Estado: cerrado; ver arriba (D-23).


## Cierres y estados iter-11 (2026-12-09)

- **ISS-4**: CERRADO — falsa alarma (presupuesto de debug, no deadlock; D-23).
- **B2 (caos 11-20)**: CERRADO — 20/20 con logs (pentest-caos-iter11.log).
- **B3 (protobuf PARCIAL)**: CERRADO — decode_strict 47/47 DETECTADO; sin PARCIAL.
- **B4 (ESP32)**: CERRADO parcial — cargo check exit 0 (pinning esp-hal =1.0.0-rc.0 +
  esp-wifi 0.15.1); hardware/flasheo sigue SILENCIO (3 alternativas documentadas).
- **B5 (netns)**: CERRADO parcial — BLOCKED/ALLOWED reales con contador del kernel;
  egreso externo del netns NO COMPROBADO (sin veth de host).
- **B6 (ASN)**: NO CERRADO por diseño — attestación externa NO COMPROBADO
  (S-54 actualizado, roadmap opción A del mandato); coherencia por node_id sí
  implementada y probada (caos 13).


## T1-T9 (iter-12): estado por verificación (2026-12-09)

| Tarea | Estado | Log |
|-------|--------|-----|
| T1 egreso externo netns | VERIFICADO | egreso-veth.log |
| T2 nftables | VERIFICADO | nftables-netns.log |
| T3 WFP/VpnService | NO_COMPROBADO (error exacto por plataforma) | plataformas-egreso-iter12.log |
| T4 ESP32 hardware/QEMU | NO_COMPROBADO (qemu mainline sin -M esp32 verbatim) | esp32-qemu-iter12.log |
| T5 Nivel 3 Q2_K 0.5B | PIPELINE_OK con tiempos | nivel3-qwen05b.log |
| T6 robot observe-only 1 h | VERIFICADO (720 eventos, 0/0) | robot-observe-1h.log |
| T7 Miri + fuzz post-fix | VERIFICADO (fuzz 10⁶ + miri 3 crates) | miri-iter12.log, T7_FUZZ |
| T8 attestation ASN | VERIFICADO (spoof DETECTADO con ASN real 45102) | attestation-iter12.log |
| T9 Nivel 2 ESP32-S3 | NO_COMPROBADO (0 placas) | nivel2-esp32s3-iter12.log |

Sin nuevas incidencias abiertas: las tareas NO_COMPROBADO no son issues de
código sino límites del sandbox (documentadas con su comando de desbloqueo).

## ISS-5 (CERRADO en iter-26 T5 — block-sync en la máquina de estados; transporte del sync con B-7 hardware)

**Estado iter-26**: `HotStuffState::insert_block_from_peer(block, justify)`
implementado en crates/moev-consensus/src/lib.rs — valida quórum 2f+1 de
firmas del QC justificante (misma disciplina que on_qc), encadenado
estricto (justify.block == block.parent ∧ justify.height+1 == block.height),
existencia del padre e idempotencia; el high_qc avanza si la justificación
es más alta. Test de REPLAY: crates/moev-consensus/tests/iss5_block_sync.rs
— reproduce el caso mínimo de Q6 (h2 difundida a 2/4, líder muere), R3
rechaza h3 (sin progreso), sync → R3 vota h3 → QC(h3) → dos-cadenas
COMMITTEA h2 (`committed_height` avanza) + negativos (firma falsificada →
BadSignature, QC sin encadenado → InvalidProposal) + re-inserción
idempotente. **ISS5_CLOSED** (evidence/T5-iss5.log).

Queda FUERA de la máquina de estados: el TRANSPORTE del sync (qué réplica
sirve el bloque por moev-net cuando otra lo pide) — viaja con B-7 mitad 2
entre máquinas reales; el entry point ya existe y está verificado.

**Descubrimiento con caso mínimo (Q6, iter-15)**: si el líder difunde una
propuesta de altura h a UNA PARTE del comité y muere antes de formar el QC,
las réplicas que recibieron el bloque quedan con `tip = h` y las que no lo
recibieron con `tip = h-1`. Tras el view-change, el nuevo líder propone h+1
con padre h: las réplicas sin el bloque h rechazan con `InvalidProposal`
(crátes/moev-consensus/src/lib.rs: `!self.blocks.contains_key(&block.parent)`)
y el consenso queda SIN PROGRESO hasta que exista sincronización de bloques.

- Impacto: liveness (NO safety) — el prefijo comprometido NO se rompe en
  ningún caso (los 4 escenarios Q6 lo verifican: committed_height nunca
  retrocede). Pero la recuperación requiere block-sync, que vive en moev-net
  (fuera de la máquina de estados pura).
- Mitigación actual: el caso se evita si el líder muere ANTES de difundir
  (escenario Q6.1: el nuevo líder re-propone h con payload nuevo y la cadena
  se extiende; VERIFICADO) o si el broadcast llegó a todas (Q6.2: VERIFICADO).
- PROHÍBE afirmar: «el view-change recupera cualquier caída del líder».
- Desbloqueo: entry point de block-sync en HotStuffState (insertar bloques
  de otras réplicas tras validar QC encadenado) + test de replay.

## ISS-6 (CERRADO en iter-22 T2 — wiring del bonsai EN EL MOTOR; el 9B espera hardware B-4)

- Contexto: T4 iter-20 preparó el perfil `standard` (pin oficial del
  SHA256SUMS del repo HF: `1f884aa5…`, 2,56 GB) pero el sandbox NO puede
  cargar el modelo: RAM 3,9 Gi < 6 GB (BLOQUEOS_EXTERNOS.md B-4,
  evidence/T4-bonsai-carga.log). El modelo no se descargó.
- **Cerrado en iter-22 T2**: el wiring existe como código del motor —
  `crates/moev-ffi/src/bonsai.rs` (`BonsaiModel`, feature `bonsai = ["llama"]`):
  reutiliza la ruta FFI bit a bit de `QwenModel` contra el pin UPSTREAM de
  llama.cpp `7de1119…` (Q2_0; NO PTQ1_0/fork PrismML), implementa el trait
  `Model` (interfaz de iter-19), añade dominio canónico propio
  `moev-bonsai-state-v1` y guard de RAM (`load_with_ram_guard`, ≥6 GB →
  SKIP limpio B-4, no error).
- Verificación (evidence/T2-iss6-bonsai.log): **BONSAI_FFI_COMPILED** (la
  feature compila y enlaza `libllama.a` estática del pin) +
  **BONSAI_FFI_TEST_PASS** — la ruta se probó con el PROXY
  `qwen2.5-0.5b-instruct-q2_k.gguf` cargado A TRAVÉS de `BonsaiModel`: 12/12
  receipts bit a bit entre 2 instancias, estados canónicos idénticos, firmas
  de etapa verificadas. El gate del modelo de producción
  (`bonsai_9b_gate_standard`) da **BONSAI_FFI_SKIP** con causa B-4 y el
  comando de desbloqueo exacto.
- real-hardware.sh paso 3 ACTUALIZADO (iter-22): el perfil `standard` ya no
  es SKIP intencional — ejecuta el comité del bonsai vía `BonsaiModel`
  (BONSAI_FFI_STANDARD_PASS en hardware ≥6 GB) o SKIP B-4 documentado; el
  perfil `tiny` verifica además la ruta con proxy.
- PROHÍBE afirmar: «el bonsai-9B pasa el comité». Estado real verificado: la
  RUTA FFI pasa bit a bit con proxy; los PESOS del bonsai se verifican cuando
  exista nodo con ≥6 GB RAM (B-4) — el gate ya está cableado para hacerlo.

## ISS-7 (CERRADO en iter-22 T1 — réplica ADAPTIVA implementada EN EL MOTOR; verificado con throughput)

- Medido (evidence/T2-mock-realista.log, simulación determinista): con
  Zipf(1.15) sobre 256 expertos (p(e1)=0.230, top-8 = 55,6% de activaciones),
  el nodo caliente recibe 1,53 llamadas/token y su servicio secuencial
  (1 llamada/RTT) limita el throughput a 6,5 tok/s con 8 nodos — 11,5× peor
  que el mock uniforme de iter-20 (74,6 tok/s). p99=400 ms < 500 ms →
  ROUTING_VIABLE_REALISTA: la latencia cabe; el throughput NO escala.
- Medido también: 16 nodos mejoran (p99 300 ms, 8,7 tok/s, +34%); la réplica
  ESTÁTICA del top-16 apenas aporta (6,8 tok/s) — el hotspot residual y el
  coste de mantener réplicas no compensan con Zipf moderado.
- **Cerrado en iter-22 T1**: la política de réplica ADAPTIVA es ahora código
  del motor — `crates/moev-core/src/replica.rs` (`AdaptiveReplicaRouter`):
  ventana deslizante de N=512 tokens, umbral del 20% de los tokens que
  activaron al experto, réplica en segundo nodo/slot, enrutamiento por COLA
  MENOR con desempate por rotación determinista (ADR-014: sin azar ni reloj
  de pared), rebalance en cada borde de ventana con retiro por histéresis
  (umbral/2). Verificación: evidence/T1-iss7-replica.log —
  **THROUGHPUT_IMPROVED**: 6,5 → 8,8 tok/s (+34%) con 8 nodos y
  8,7 → **12,3 tok/s** (+42%, objetivo ≥10 alcanzado) con 16 nodos; el
  baseline REPRODUCE iter-21 exacto (6,5 tok/s, 1,53 llam/token) y la suite
  core completa queda en verde (sin regresión).
- La adaptiva SUPERA a la estática de iter-21 (6,5→6,8 con top-16 fijo) porque
  el presupuesto de réplica se gasta SOLO en los expertos calientes medidos de
  la ventana actual, no en un top fijo.
- Hallazgo de diseño (D-46): el umbral del 20% medido sobre LLAMADAS es
  INFACTIBLE con top_k=8 sin reemplazo (techo 1/top_k = 12,5%): ninguna
  réplica se dispararía. La participación se mide en TOKENS de la ventana que
  activaron al experto — interpretación documentada en DECISIONES.md.
- Fuente empírica futura (quedó abierta como mejora, NO como ISS-7): extraer
  la distribución REAL de expertos de un GGUF MoE exige llama.cpp
  instrumentado (dump de gates por experto); upstream no lo expone. El Zipf
  sigue siendo el sustituto honesto declarado como supuesto.
- PROHÍBE afirmar: «74,6 tok/s de enrutamiento» — esa cifra era del mock
  UNIFORME; con hotspots realistas y réplica adaptiva del motor el rango
  verificado es 8,8 tok/s (8 nodos) y 12,3 tok/s (16 nodos).

## ISS-8 (IMPLEMENTADO iter-30 — bucle de rotación fractal EN EL MOTOR; los 4 criterios cuantificados verdes en cargo test -p moev-core)
- **Qué se implementó (iter-30)**: módulo `crates/moev-core/src/rotation/`
  portando el oráculo scripts/rotation_model.py (semilla 2718) al motor:
  (1) `fair.rs` — WDRR con los pesos REALES de `credit::Rol::per_mille`
  (decode 1000 / prefill 800 / frío 300 / auditoría 1200), cota
  `|S_i·w_j − S_j·w_i| ≤ 2q·w_i·w_j` (forma exacta de |S_i/w_i−S_j/w_j| ≤ 2q
  sin divisiones) y cap de déficit 2·Q_i; (2) `two_choices.rs` — d-elecciones
  con xorshift64\* determinista (sin dep rand) y test jerárquico de 2 niveles;
  (3) `epoch_seq.rs` — dedup (epoch,seq) idempotente: el replay no muta;
  (4) `erasure.rs` — RS(n,k) sistemático con matriz de Cauchy sobre GF(2⁸)
  (polinomio 0x11D, tablas exp/log en OnceLock), reconstrucción Gauss–Jordan,
  MDS exhaustivo RS(6,4) (los 15 subsets) y RS(20,12) con 8 pérdidas.
- **Criterio de cierre (CUMPLIDO iter-30)**: cargo test -p moev-core verde
  (48 tests: 38 de librería + 10 de integración), incl.
  `tests/rotation_cierre_iss8.rs`: (a) WDRR ≤ 2q con
  reparto EXACTO en saturación y cap verificado en transitorio, (b) carga
  máx ≤ 6 a n=10⁶ (ln ln n / ln 2 + 3 = 6,79) y d=1 estrictamente peor,
  (c) el replay de (epoch,seq) NO añade registros al SessionLog (reabierto
  del disco: 100 originales en orden), (d) RS(20,12) reconstruye con 8
  shards borrados (peor caso 4 dato + 8 paridad + 25 subsets aleatorios).
  Nota: `coste_serializacion` (iter-20) es sensible a carga de CPU —
  exige <100 µs por serialización de 8 KB — y solo falla si la suite
  COMPLETA del workspace corre a la vez en la misma máquina; verde en
  máquina desahogada (re-verificado al cierre de iter-30).
- **ISS-8b → IMPLEMENTADO (iter-32)**: ventana MBB W=2,00 s EN EL MOTOR.
  `rotation/mbb.rs`: `MbbPlan` con validación demostrable (capacidad
  μ_A+μ_B ≥ λ en el solape; ventana W ≥ W_min = H + 3·RTT; planes
  insuficientes RECHAZADOS → aplazar) y `MbbHandoff` (simulador del
  takeover con xorshift64* sin dependencias). Criterios de cierre (a-d)
  en `tests/rotation_iss8b_mbb.rs`: MBB pierde 0 en 200/200 handoffs
  Poisson (λ=10.000 rec/s); BBM pierde ≈λ·H en 200/200; solape con dedup
  idempotente `(epoch, seq)`; pico de cola bajo la cota de Lyapunov.
- **Pendiente known (iter-32)**: `docs/HANDOFF_CONTRACT.md` §8.1 — la
  sección que codifica el solape OBLIGATORIO está referenciada por
  `docs/ROTACION_FRACTAL.md` pero NO viaja en ningún paquete local
  (bundle git ni zips del operador). Recuperar o reescribir en iteración
  propia; el código ya implementa la política (§8.1 describiría lo que
  `MbbPlan::validate()` + `EpochSeqGuard` ya hacen).
- **Bloqueo resuelto**: rustup + toolchain 1.100.1 reconstruidos vía
  bootstrap P1 (idempotente); moev-ffi compila sin enlazar llama.cpp sin la
  feature `llama` (degradación honesta, sin modelo real NO se afirma nada).
