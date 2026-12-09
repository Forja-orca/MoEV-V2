# ISSUES.md — issues abiertos que PROHÍBEN afirmaciones

## ISS-1 (abierto, iter-9): truncado de cola de la cadena de receipts NO DETECTADO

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

## ISS-3 (abierto, iter-9): Sybil/eclipse en moev-dht NO DETECTADO

- Evidencia: evidence/pentest-caos.log (`dht_sybil_eclipse
  result=NO_DETECTADO sybil_aceptados=58 sybil_en_5_cercanos=5/5
  legit_desplazados=5`).
- Causa: insert() sin control de admisión (identidad gratuita, sin
  antigüedad, sin rate-limit) — la regla de cercanía de Kademlia deja que
  un atacante con claves ilimitadas ocupe la vecindad de un objetivo.
- Impacto: eclipse de un nodo por inundación de prefijo.
- PROHÍBE afirmar: "resistencia Sybil", "motor seguro".
- Desbloqueo: perfiles firmados + antigüedad mínima + rate-limit por
  prefijo; re-ejecutar la sonda y obtener DETECTADO o PARCIAL documentado.
