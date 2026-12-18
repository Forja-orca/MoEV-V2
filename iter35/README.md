# iter35 — Paquete de la iteración 35: frontera post-cierre `μ_B ≥ λ` vinculante

**Qué es**: corrección de contrato en `MbbPlan::validate()` — la condición
de cero pérdidas del handoff make-before-break tenía la frontera del SOLAPE
(`μ_A + μ_B ≥ λ`) validada desde iter-32, pero la del TRAMO POST-CIERRE
(`μ_B ≥ λ`) era sólo declarativa. La ley D1b (iter-33) midió la pendiente:
pico de cola ≈ `ε·λ·(W−H)`; con ε = 0,12 el buffer de 1.000 slots desborda.
iter-35 la convierte en gate (fail-closed): los planes con `μ_B < λ` se
RECHAZAN con `MbbError::SostenimientoInsuficiente` — el handoff se aplaza,
nunca se abre una ventana que puede perder trabajo.

## Contenido y rutas canónicas de integración (repo canónico `moev/`)

| Fichero en este paquete | Ruta canónica en el workspace |
|---|---|
| [`engine/mbb.rs`](engine/mbb.rs) | `crates/moev-core/src/rotation/mbb.rs` |
| [`engine/rotation_mod.rs`](engine/rotation_mod.rs) | `crates/moev-core/src/rotation/mod.rs` |
| [`tests/iter33_dolores_cierre.rs`](tests/iter33_dolores_cierre.rs) | `crates/moev-core/tests/iter33_dolores_cierre.rs` |
| [`ITER35_INFORME.md`](ITER35_INFORME.md) | (informe; no integra) |
| [`LEDGER_iter35_entrada.md`](LEDGER_iter35_entrada.md) | (entrada para `LEDGER.md`) |
| [`evidence/iter35-harness-cargo-test.log`](evidence/iter35-harness-cargo-test.log) | `evidence/` |
| [`evidence/iter35-sha256.txt`](evidence/iter35-sha256.txt) | `evidence/` (sidecar) |
| [`iter35-paquete-MANIFEST.sha256`](iter35-paquete-MANIFEST.sha256) | MANIFEST del paquete (`sha256sum -c`) |

## Verificación (resumen; detalle en ITER35_INFORME §5)

- Harness sandbox sin dependencias (mbb.rs entregable bit-idéntico,
  sha256 `9d2e1fd1…`, contra stub de `EpochSeqGuard`): **4/4 debug**,
  **4/4 release**, **clippy --all-targets 0 warnings**.
- Pendiente en máquina del operador / CI: suite completa (base 157) y
  revisión de compatibilidad de `tests/rotation_iss8b_mbb.rs` /
  `tests/rotation_cierre_iss8.rs` (no revisables desde el sandbox).

## Integridad

`sha256sum -c iter35-paquete-MANIFEST.sha256` desde la RAÍZ del repo (el
manifest incluye además los dos ficheros raíz editados). Hashes
pre/post de las 3 piezas corregidas en `evidence/iter35-sha256.txt`. El
paquete es ADITIVO: no modifica `review/v12` ni su MANIFEST de 553 ficheros.
