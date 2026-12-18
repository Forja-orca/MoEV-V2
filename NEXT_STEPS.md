# NEXT_STEPS — MoEV (2026-12-14)

Pendientes tras la reorganización del workspace. Orden sugerido:
**§1** (debugging del fallo en real — la misión declarada), luego §2-§4.

---

## 1. Fallo del primer test en REAL — RESUELTO (2026-12-14)

**Síntoma** (informado por el operador): el primer test ejecutado en
hardware real falló; causa desconocida en ese momento.

**Hallazgo local (2026-12-14)**. En esta máquina (Xeon E5-2680 v4 de
2016, Windows 11), la suite completa `cargo test -p moev-core` da
79/81 en debug y **81/81 en release**. Los 2 fallos en debug son
asserts de PRESUPUESTO DE TIMING que fallan cerrado:

| Test | Medida local | Presupuesto | Origen del presupuesto |
|---|---|---|---|
| `dolor2_t_verif_medida_y_guard` (iter33_dolores_cierre) | 16,19–16,25 ms/op (estable entre corridas) | ≤ 10 ms (`T_VERIF_REF_S`) | paquete iter-33, calibrado en el sandbox CI: 7,87 ms/op |
| `coste_serializacion` (mock_qwen4_routing) | 267 µs/op | ≤ 100 µs | presupuesto del test |

En release ambos pasan: la compilación optimizada es de órdenes de
magnitud más rápida en estas operaciones (BLAKE3 usa el feature
`pure` — sin SIMD — y en debug es especialmente lento; el propio
informe iter-33 documenta que "el motor real corre en release, 10-50×
más rápido").

**Causa raíz (establecida con instrumentación, 2026-12-14)**. El operador
confirmó que el fallo original es estos 2 tests. Diagnóstico completo en
`moev/evidence/debug-real-20261214.log` (commit `a78eb9e`). Resumen:

- **No es regresión ni bug del motor**: código idéntico byte a byte a los
  paquetes sellados; en release pasan 81/81 en esta misma máquina.
- **Qué domina el coste**: en debug, `ed25519-dalek` (aritmética de cuerpo
  de Curve25519 sin optimizar) es el **91%** de dolor2 (13,8 de 15,1 ms);
  BLAKE3 `pure` solo aporta 8,5%. `encode_le` en debug: 229 µs (85× más
  lento que release).
- **Por qué falla aquí**: la cota `T_VERIF_REF_S=0.01` se calibró con la
  medición debug del sandbox CI (7,8 ms) con margen de solo 1,28×. Esta
  máquina (Xeon Broadwell 2016) es ~2× más lenta que el hardware de GitHub
  Actions (Ice Lake 2021+) en aritmética criptica sin optimizar → 15-18 ms
  > cota 10 ms. El guard fail-closed funcionó como diseñó.

**Resolución**: fix mínimo aplicado (opción (a), decisión del operador) —
ver §2. `cargo test -p moev-core` ahora da **81/81 en debug y release** en
esta máquina.

## 2. Tests de presupuesto de timing — RESUELTO (fix (a) aplicado)

El operador eligió la opción **(a)** el 2026-12-14. **Aplicada** en el
commit `01ec301`: el ASSERT de presupuesto de cada test se gatea en
`cfg!(not(debug_assertions))` — se verifica en **release** (el perfil en
que corre el motor), y en debug se imprime la medición como telemetría.
Los guards independientes del perfil (`T_VERIF_REF_S > 0.0`, margen ×20
de la ventana, `buf.len()==8192`) siguen **siempre activos**. Las
constantes selladas (`T_VERIF_REF_S=0.01`, λ·H=10600) **no se tocaron**.
Verificado: debug 81/81 + release 81/81 en la máquina del operador.

Las tres opciones que se evaluaron quedan documentadas por si se revierte
el fix (cambian semántica de tests sellados o de CI; decisión del autor):

- **a. Ejecutar los tests de presupuesto en release** (en CI, ese paso
  con `--release`). Hay precedente: el workspace ya define el perfil
  `ci-debug` (opt-level=2, ~10× más rápido que debug, conserva
  debug-assertions y overflow-checks) creado en iter-17 para los
  proptests de moev-consensus — el mismo problema ya se resolvió así
  una vez.
- **b. Calibrar cotas por hardware**: medir en runtime y comparar
  contra una cota relativa al hardware, no absoluta.
- **c. Subir las cotas con margen** (p. ej. `T_VERIF_REF_S` 0,01 →
  0,02–0,05 cubriría hardware lento en debug). Ojo: `T_VERIF_REF_S=0.01`
  forma parte del paquete sellado iter-33 (MANIFEST
  `evidence/iter33-paquete-MANIFEST.sha256`); cambiarlo invalida el
  sello y debe registrarse como iter-34.

## 3. Pendientes técnicas menores

- **`HANDOFF_CONTRACT` §8.1**: `docs/ROTACION_FRACTAL.md` (iter-32) lo
  referencia como fuente de la ventana W=2,00 s, pero ese documento no
  está en el workspace (ni en el paquete iter-32 ni en los archivos).
  Localizarlo o marcar la referencia como pendiente en `ISSUES.md`.
- **Re-exports de `rotation/mod.rs`**: no re-exporta `T_VERIF_REF_S`
  (sí `MbbPlan`, `W_min`, `H`, errores). Los tests importan
  `moev_core::rotation::mbb::T_VERIF_REF_S` con ruta completa.
  Cosmético; añadirlo al `pub use` de `mod.rs` es trivial y no toca el
  sello (mod.rs no está en el paquete iter-33).
- **`docs/ROTACION_FRACTAL.md` desactualizado tras iter-33**: conserva
  los números iter-32 (λ·H = 10.500, `T_verif = 0,0` "medida",
  H = 1,05, W_min = 1,50). El `docs/ITER33_INFORME.md` los corrige
  (10.600, 0,01 cota medida, 1,06, 1,51). Actualizarlo es decisión del
  autor: ese doc viaja en el paquete iter-32 y editarlo crea
  divergencia local/remoto (el repo público tiene la versión iter-32).
- **Conteo de commits en LEDGER**: una entrada del bundle habla de
  "60 commits"; el bundle tiene 51. No crítico (no afecta hashes ni
  builds); registrado por transparencia.

## 4. GitHub — dos historias NO relacionadas (decisión del operador)

Verificado el 2026-12-14: el repo público `Forja-orca/MoEV`
(`entrega-github/`, 9 commits desde "Initial commit" `213c4f8`) y la
historia de desarrollo del bundle (`moev/`, 51 commits + 4 nuevos)
**no comparten ningún commit**. Son dos líneas independientes:

- `moev/`: desarrollo del motor (bundle histórico iter-0…iter-31 +
  iter-32/33 integrados + verificación local).
- `Forja-orca/MoEV`: repo de **entrega pública** — artefactos de review
  (`review/v12`), evidencias T0-T3, README/RELEASE_NOTES públicos. Sus
  commits iter-28/32/33 sólo tocan ficheros de entrega; el engine
  aparece como pieza suelta en `review/v12/engine/` (mbb.rs,
  rotation_mod.rs), no como workspace compilable.

Implicaciones:

- Un `git push` de `moev/` a `Forja-orca/MoEV` **no sería fast-forward**
  (historias no relacionadas). Si el operador quiere publicar la
  historia de desarrollo, opciones:
  - **(a)** repo GitHub nuevo para la historia de desarrollo (la línea
    de entrega pública queda intacta) — la opción menos destructiva;
  - **(b)** push forzado que reemplace la historia de entrega — destruye
    la línea pública de entrega; NO recomendado sin decisión explícita;
  - **(c)** mantener las dos líneas como están (estado actual).
- Los 4 commits nuevos de `moev/` (`44163fa` .gitattributes, `2cedc65`
  iter-32, `2077588` iter-33, `e29f034` verificación) son aditivos
  sobre el bundle; no hay nada que corregir en ellos.
- Nota de integridad: el commit `f3042a6` de GitHub retiró una copia
  corrupta del MANIFEST de review-v12 (57.060 B ≠ 56.975 B canónicos) y
  la sustituyó por un puntero. Es el MANIFEST del paquete de review
  (553 ficheros), distinto del MANIFEST del paquete iter-33
  (`moev/evidence/iter33-paquete-MANIFEST.sha256`, 542 B, verificado
  contra las piezas). Sin conflicto entre ambos.
- Ninguna acción de GitHub se ha ejecutado (por indicación del operador
  de no tocar el remoto sin preguntar).

## 5. Limpiezas futuras (cuando el operador lo confirme)

- `archive/paquetes/` ocupa ~500 MB. Candidatos a poda si se confirma
  que no hacen falta: `moev-sesion-completa-20261210.zip` (151 MB,
  snapshot iter-10) y `MoEV_Motor_inferencia_Distribuida.zip` (snapshot
  del workspace caótico original).
- Los sidecars de iter-17/20/24 (cuyo paquete original se perdió antes
  de la reorganización) se pueden borrar si se asume que esos paquetes
  no recuperarán.
- `entrega-github/` (unos cuantos MB) podría archivarse igual que el
  resto si el operador ya no lo necesita como referencia activa.