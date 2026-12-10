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

## ISS-5 (ABIERTO en iter-15, descubierto por Q6): recuperación de bloques sin QC tras view-change con broadcast parcial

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
