# AUDITORIA-PROPIEDADES.md — T3 del cierre de Fase 1 (2026-12-08)

**Contexto:** el sandbox se recicló entre iteraciones y perdió parte del árbol
(`moev-core/src`, `moev-ffi`, `moev-node`, harnesses, scripts). El fichero de
property tests de Fase 1 SOBREVIVIÓ y se usó como especificación para
reconstruir la librería. Esta auditoría aplica a las propiedades la MISMA vara
que detectó los 4 fallos iniciales: ¿qué afirma cada propiedad exactamente y
hay casos vacuos (que pasan sin probar nada)?

## 1. Reconciliación del conteo (25 vs 19)

Conteo real con `grep -c '#\[test\]'` sobre los ficheros de propiedades:

| Fichero | Propiedades |
|---|---|
| `crates/moev-core/tests/properties.rs` | 11 (12 tras añadir la adversarial) |
| `crates/moev-core/src/int8.rs` (proptest interna) | 1 |
| `crates/moev-core/src/merkle.rs` (proptest interna) | 1 |
| `crates/moev-consensus/tests/properties.rs` | 5 |
| `crates/moev-net/tests/properties.rs` | 3 |
| `crates/moev-dht/tests/properties.rs` | 4 |
| **Total antes de T3** | **25** |
| **Total tras T3 (adversarial)** | **26** |

El «19» en ESTADO-FASE2 era un error de conteo (excluía dht y las 2 internas).
El «13» en ESTADO-FASE1 §2 también era erróneo. **Número canónico: 26.**
Corregido en ambos documentos en esta iteración.

## 2. Auditoría de las 7 que NO fallaron inicialmente

| # | Propiedad | Veredicto | Detalle |
|---|---|---|---|
| 1 | `prop_merkle_inclusion` | ✅ sólida | cubre todas las hojas vía `idx % n`; el patrón de datos es determinista por hoja (mitigado por 2 y 3) |
| 2 | `prop_merkle_exclusion` | ✅ sólida | `prop_assume` descarta ~13 % de casos (a==b): sin vacuos; la exclusión falla SIEMPRE que datos ≠ hoja |
| 3 | `prop_merkle_tamper` | ✅ sólida | mutación dentro de la hoja probada; offset determinista |
| 4 | `prop_receipt_bad_signature` | ✅ sólida | recorre los 64 bytes de firma; la verificación de firma aislada es la API real |
| 5 | `prop_receipt_cross_check` | ⚠️ **AUDIT-1: rama vacua** | la rama `(0,1)` afirmaba `is_ok() || is_err()` — tautología, no probaba nada. **Corregida**: el ÚLTIMO receipt se muta (in_root) y se RE-FIRMA: sin sucesor no hay enlace que romper y la firma pasa → el único chequeo que puede fallar es la cruzada → se exige `Err(RootMismatch)` EXACTO |
| 6 | `prop_committee_session` | ✅ la más fuerte | igualdad bit a bit con la referencia densa + k receipts/ronda exactos + cadena verificada; 16 semillas × k=1..4 |
| 7 | `prop_committee_detects_invalid_receipt` | ⚠️ **AUDIT-2: clave por índice plano** | derivaba la clave con el ÍNDICE PLANO del vector en vez del campo `stage` del receipt → en los casos `which % k ≠ stage` la firma fallaba por clave incorrecta (vacuo). **Corregida**: clave derivada de `receipt.stage` (misma derivación que `LocalCommittee::new`) + mensaje de error con el byte tocado |

Adicionalmente se revisó la semántica que las propiedades fijan del motor:
`verify_chain` NO verifica firmas (chequeo estructural: prev_hash cero en el
primero, enlaces, cruzada) — las firmas se verifican con
`verify_chain_with_keys`. La regla cruzada aplica SOLO dentro de la misma
ronda (al cambiar de ronda el comité recomputa el buffer de activaciones:
`in_root` libre, §5.3 v1.1). La reconstrucción de la librería respetó ambos
contratos y las propiedades lo confirman.

## 3. Propiedad adversarial añadida (T3)

`prop_adversarial_regressions` — ≥1000 casos, semilla fija, cubre las cuatro
clases de error iniciales en UNA propiedad:

- **(a) clamp**: para `|v| > 127·escala`, `dequant(quant(v)) == ±127·escala`
  EXACTO (habría detectado el error de formular roundtrip sin excluir el
  rango no representable).
- **(b) promoción None**: probar la ÚLTIMA hoja de árboles impares exige una
  entrada `None` (bug F1-2); mutar un `Some` rompe, mutar sobre `None` deja
  la prueba íntegra — la geometría de índices del verificador queda probada
  en ambos sentidos.
- **(c) primer receipt**: cualquier byte del `prev_hash` (22..54) con valor ≠ 0
  produce `Err(BrokenChain)` exacto (habría detectado la lógica errónea de
  regiones de bytes).
- **(d) cruzada aislada**: último receipt re-firmado con `in_root` mutado →
  `Err(RootMismatch)` EXACTO (habría detectado la rama vacua de AUDIT-1).

## 4. Resultado de la re-corrida post-auditoría

`evidence/verificacion-post-rebuild.txt` (job único: tests de propiedades,
selftest x86_64, clippy pedantic+nursery `-D warnings`). Estado al escribir
este fichero: **EN CURSO** — el sandbox se recicló y la caché de dependencias
se perdió, por lo que el build release con LTO fue sustituido por el camino
debug (mismos tests). El resultado real se pega en ese fichero; si al leerlo
no muestra `test result: ok` para las propiedades ni `SELFTEST OK`, NO se
declara verde. Pendiente de confirmación en la siguiente iteración junto con
Miri (script exacto: `scripts/miri-scoped.sh`) y los selftests arm64/armv7.
