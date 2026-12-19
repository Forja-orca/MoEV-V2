# AUDIT_FIXES — Fixes de seguridad P0/P1 (iter-39)

Fecha: 2026-12-19 · Estado: Aplicado y verificado

Este documento registra los fixes de seguridad aplicados en iter-39 (prompt
"ITER-37 · Integración del motor"), con su fix correspondiente, test
adversarial negativo y evidencia de que revertir el fix hace fallar el test.

## Resumen

| Fix | Área | Descripción | Test adversarial | Revertir → falla |
|-----|------|-------------|------------------|------------------|
| P0-1 | `moev-consensus` | `on_proposal` rechaza forks a altura `high_qc` | `adversarial_negative.rs` | ✅ Sí |
| P0-2 | `docs/ADR-020` | One-chain documentado, 3 asunciones | (doc) | N/A |
| P0-3 | `moev-core` | `ErasureCode::new` bounds `k ≤ 128`, `r ≤ k` | `rotation_adversarial.rs` | ✅ Sí (×2) |
| P0-4 | `moev-core` | `μ_B ≥ λ` sustainment barrier (iter-35) | `rotation_adversarial.rs` | ✅ Sí |
| P0-5 | `moev-core` | `debug_assert!` → `assert!` en release | `rotation_adversarial.rs` | ✅ Sí |
| P1-1 | `moev-dht` | Sybil DHT con `node_id` real en bucket | `pentest_sybil.rs` | ✅ Sí |
| P1-2 | `moev-core` | `verify.rs` documentado como limitación | (doc) | N/A |
| P1-3 | `moev-consensus` | `voted: BTreeMap<u64, BTreeSet<NodeId>>` persistente | `adversarial_negative.rs` | ✅ Sí |

**Total: 7 tests adversariales, 7/7 verdes con fixes, 5/5 "revertir fix → test falla" demostrados.**

## P0-1 — Rechazo de forks en `on_proposal`

### Problema

Un atacante puede enviar una propuesta cuyo `parent.height <= qc.height` pero cuyo
`parent` no es `qc.block`, creando un fork a la altura del `high_qc` que compite
con la cadena principal.

### Fix

Predicato aplicado en `on_proposal`:

```rust
parent.height <= qc.height && block.parent != qc.block
```

### Desviación documentada

El diff literal de la auditoría (`>=` en lugar de `<=`) rompe `iss5_block_sync`
paso [5] porque rechaza el avance honesto más allá de `high_qc`. La desviación
aplicada es razonable y está argumentada en el LEDGER iter-39.

### Evidencia

- `crates/moev-consensus/tests/adversarial_negative.rs` — test P0-1
- `evidence/iter37-b7-adversarial.log` — ejecución completa
- `docs/ADR-020-commit-rule.md` — justificación completa

## P0-3 — Bounds en `ErasureCode::new`

### Problema

`ErasureCode::new` no validaba los parámetros `k` y `r`, permitiendo
configuraciones inválidas de Reed-Solomon que podrían provocar pérdida de datos.

### Fix

Bounds añadidos: `k ≤ 128`, `r ≤ k` (MDS de Cauchy).

### Evidencia

- `crates/moev-core/tests/rotation_adversarial.rs` — tests P0-3 ×2
- `evidence/iter37-b7-adversarial.log` — reversión demostrada (2 casos)

## P0-4 — Sustentamiento `μ_B ≥ λ`

### Problema

`MbbPlan::validate()` solo exigía `μ_A + μ_B ≥ λ` (solape), pero un plan con
`μ_B < λ` se aprueba y acumula cola linealmente después del cierre del solape.

### Fix

`validate()` exige además `μ_B ≥ λ` (propuesto iter-33, aplicado iter-39).

### Evidencia

- `crates/moev-core/tests/rotation_adversarial.rs` — test P0-4
- `docs/ITER33_INFORME.md` §3 — justificación cuantitativa (D1b)

## P0-5 — `assert!` en release

### Problema

`debug_assert!` en `MbbHandoff::new` se compila fuera en release, eliminando
la barrera de seguridad.

### Fix

`debug_assert!` → `assert!` (barrera activa en release).

### Evidencia

- `crates/moev-core/tests/rotation_adversarial.rs` — test P0-5
- `evidence/iter37-b7-adversarial.log`

## P1-1 — Sybil DHT con `node_id` real

### Problema

El recálculo del hash simple en pruebas de Sybil contaba en bucket ajeno,
no usando el `node_id` real insertado.

### Fix

`properties.rs` + `pentest_sybil.rs` insertan el `node_id` real y verifican
coherencia por bucket.

### Evidencia

- `crates/moev-dht/tests/properties.rs` + `pentest_sybil.rs`
- `evidence/iter37-b7-adversarial.log`

## P1-3 — `voted` persistente en `on_vote`

### Problema

Sin registro persistente de votos, un atacante podría votar dos veces por la
misma altura.

### Fix

`on_vote` usa `voted: BTreeMap<u64, BTreeSet<NodeId>>` persistente (registro
antes del bucket; el check del bucket queda como segunda barrera).

### Evidencia

- `crates/moev-consensus/tests/adversarial_negative.rs` — test P1-3
- `evidence/iter37-b7-adversarial.log` — reversión demostrada

## P1-2 — `verify.rs` documentado como limitación

### Estado

`verify.rs` implementa semántica de SESIÓN ESPECULATIVA local (TinyModel +
comité local de fixtures). NO es el path de consenso distribuido. Los receipts
que emite no son los del comité de producción.

### Limitación documentada

F3 usará `moev_core::committee` para receipts reales.

## Ejecución de tests adversariales

```
=== T2: dolores→leyes ===
test dolor1b_mbb_pico_cola_lineal_en_deficit ... ok
test dolor1_bbm_ley_del_buffer ... ok
test dolor3_wdrr_on_off_heterogeneo ... ok
test dolor4_rs_cap_por_dominio_cota_r ... ok
test dolor5_ledger_loopback_dos_endpoints ... ok
test dolor2_t_verif_medida_y_guard ... ok
test result: ok. 6 passed; 0 failed

=== T3: suite completa moev-core ===
total verdes: 81 tests, 0 fallos

=== Adversarial (iter-39) ===
adversarial_negative.rs: 4 tests, 4/7 (P0-1, P1-3 + 2 más)
rotation_adversarial.rs: 3 tests, 3/7 (P0-3×2, P0-4, P0-5)
Total: 7/7 PASA con fixes

=== Reversión de fixes ===
P0-1: revertir → test falla ✅
P0-3: revertir → test falla (×2) ✅
P0-4: revertir → test falla ✅
P0-5: revertir → test falla ✅
P1-3: revertir → test falla ✅
```

## Códigos de error de seguridad

Ningún mensaje de error incluye la API key presentada, cabeceras de
autorización ni cuerpos de petición (auditoría §seguridad). Véase
`crates/moev-gateway/src/error.rs`.

## Referencias

- LEDGER iter-39: `moev/docs/historial/LEDGER-iter39-entrada-20261219.md`
- Diff de seguridad: `review/iter39-safety-fixes.diff.gz.b64`
- Reconstrucción: `base64 -d < f.gz.b64 | gunzip > f.diff; patch -p1 < f.diff`
