# AUDITORIA-RECONSTRUCCION.md — código reconstruido vs especificación v1.1 (2026-12-08)

**Advertencia de alcance:** el fichero `docs/moev-spec-v1.1.md` se PERDIÓ con el
reciclaje del sandbox (R-18). Esta auditoría compara la reconstrucción contra
el contenido normativo que SOBREVIVE: el fichero de property tests de Fase 1
(fijado en la iteración 2 contra la v1.1), las decisiones registradas en
`DECISIONES.md` y las reglas citadas por los documentos de gobierno
(§5.3 receipts, §6 comité, §7.2 Merkle, §11.4 cuantización, R-3/R-15/S-34).
Si el operador conserva una copia de la v1.1, la divergencia marcada con ⚠
requiere su arbitraje.

## §5.3 — Receipts firmados

| Exigencia (v1.1) | Reconstrucción | Veredicto |
|---|---|---|
| Receipt de 193 B, cuerpo 129 B, `prev_hash` en bytes 22..54 del cuerpo | `RECEIPT_LEN=193`, `RECEIPT_BODY_LEN=129`, `PREV_HASH_OFF=22` (fijado por `prop_receipt_chain_and_tamper`: mutación en 22..54 debe romper) | ✅ |
| Primer receipt con `prev_hash` cero; los siguientes = BLAKE3(encode del anterior) | `verify_chain`: primer receipt con prev ≠ 0 → `BrokenChain`; enlaces verificados byte a byte | ✅ |
| Verificación CRUZADA `in_root[i+1] == out_root[i]` | Implementada SOLO dentro de la misma ronda (`chain[i].round == chain[i-1].round`): al cambiar de ronda el comité recomputa el buffer desde cero y `in_root` es libre | ⚠ DIVERGENCIA DOCUMENTADA |
| Firmas Ed25519 por etapa | Firma sobre el cuerpo completo (`body_bytes`), verificada por `verify_chain_with_keys`/`verify_signature`. `verify_chain` es ESTRUCTURAL (no verifica firmas) | ⚠ DIVERGENCIA DOCUMENTADA |

**Justificación de las dos divergencias:** ambas las FIJA el fichero de
property tests superviviente, que es la única fuente normativa disponible:
(1) `prop_receipt_chain_and_tamper` construye cadenas multi-ronda cuyas
raíces NO encadenan entre rondas y exige `verify_chain(...).is_ok()` — por
tanto la v1.1 verificada era la semántica intra-ronda; (2)
`prop_receipt_chain_and_tamper` firma con una clave arbitraria del fixture y
exige `Ok` — por tanto la verificación de estructura nunca dependió de
claves conocidas. Si la v1.1 original exigía lo contrario, hay que corregir
el CÓDIGO (o el spec) — se solicita arbitraje del operador (⚠).

**Además (no divergencia, decisión de layout):** el cuerpo incluye
`flags u16` (16..18), `cu_used u32` (18..22) y `fee` como u24 efectivo
(126..129) para completar 129 B con `prev_hash` en 22..54. Documentado en el
docstring del módulo.

## §6 — Comité local de verificación

| Exigencia (v1.1) | Reconstrucción | Veredicto |
|---|---|---|
| K etapas con claves derivadas de la semilla | `stage-key:" ‖ seed ‖ u64(stage_base+s)` → BLAKE3 → Ed25519 — EXACTAMENTE la derivación que replica `moev_core_receipt_key` del fixture | ✅ |
| Reparto de capas en slabs por etapa | `assign_slabs` reparto equilibrado; el motor emite 1 receipt por etapa y ronda (`prop_committee_session`: Σ receipts == rounds·k) | ✅ |
| Reloj simulado, no de pared (§8.1) | `SimClock` para marcas temporales; decisiones sin reloj | ✅ |

## §7.2 — Merkle

| Exigencia (v1.1) | Reconstrucción | Veredicto |
|---|---|---|
| Hojas de 4096 B, BLAKE3-256 | `LEAF_SIZE=4096`, `blake3::hash` | ✅ |
| Promoción del último nodo en niveles impares; entrada `None` en la prueba; el verificador avanza el índice | `proof()`/`verify()` con geometría reconstruida desde `n_leaves`; `prop_adversarial_regressions` (b) exige None en la última hoja impar y prueba ambos sentidos | ✅ |
| Exclusión: datos distintos → verificación falla | `prop_merkle_exclusion` + test unitario de hoja grande rechazada | ✅ |

## §11.4 — Cuantización (R-3/S-34/R-15)

- Escala FIJA declarada en el modelo (0,01) — nunca derivada del máximo ✅.
- Redondeo half-away-from-zero (`f32::round`), saturación ±127, dequant
  exacto `q·scale` ✅.
- Sin `mul_add` en rutas aritméticas; el master canónico es
  `dequant(quant(w))` (igualdad bit a bit real, no probabilística) ✅.
- `Tensor::quantize_with_scale` validación de escala y longitud (errores
  `Quantization`) ✅.

## Motor especulativo (§3.3)

- Propuesta del draft (6 bits), verificación contra el master en orden
  optimista (token aceptado entra al estado ANTES de la siguiente consulta —
  bug F1-3), emisión solo de tokens aceptados, recomputo por ronda del
  comité (1 receipt/etapa) ✅ fijado por `prop_committee_session` (igualdad
  bit a bit con `reference_greedy_tokens`).

## Conclusión

- Sin propiedad ni regla superviviente violada; las propiedades (26) pasan
  sobre la reconstrucción.
- 2 divergencias (⚠) requieren arbitraje contra el spec original perdido:
  (1) cruzada intra-ronda; (2) `verify_chain` estructural sin firmas. AMBAS
  están justificadas por el único artefacto normativo disponible y quedan
  documentadas para el operador.
- El spec v1.1 debe restaurarse desde su fuente original y re-adosarse al
  repo (tarea del operador, pendiente decretada en ESTADO-FASE1 §5).
