# MoEV — Motor de Inferencia Distribuida

Workspace reorganizado el **2026-12-14**: deduplicación con hashes
verificados, archivo histórico, integración de las piezas iter-32/33
(que solo existían fuera de la historia del motor) en el repo canónico,
y verificación local de la suite completa en Windows.

## Mapa del workspace

| Directorio | Qué es |
|---|---|
| `moev/` | **Repo canónico del motor** (git, rama `main`, 55 commits). Aquí se desarrolla y depura. |
| `entrega-github/` | Clon del repo público `Forja-orca/MoEV` (repo de **entrega**: `review/v12`, evidencias T0-T3; historia git independiente de la del motor — ver abajo). Intacta, no se ha tocado. |
| `archive/` | Histórico: paquetes sellados, exports de documentación, bundle git, snapshots. Índice con hashes en [archive/README.md](archive/README.md). |
| `NEXT_STEPS.md` | Pendientes técnicos + plan de debugging del fallo en hardware real. |

## El repo del motor (`moev/`)

- Rust, workspace con **9 crates**: `moev-core` (motor), `moev-net`,
  `moev-consensus`, `moev-agent`, `moev-node`, `moev-prefill`,
  `moev-relay`, `moev-dht`, `moev-ffi`. Toolchain fijada por
  `rust-toolchain.toml` (1.100.1).
- Documentación clave: `LEDGER.md` (historial vivo),
  `RELEASE_NOTES.md`, `ISSUES.md`, `docs/ROTACION_FRACTAL.md`
  (iter-32, ventana MBB), `docs/ITER33_INFORME.md` (iter-33, cierre de
  los 5 dolores + Regla del 1%), `docs/HANDOFF_CONTRACT.md`.
- Historia reciente: **iter-31** (estado del bundle original) →
  **iter-32** (ventana MBB make-before-break W=2,00 s, integrada desde
  los blobs LF del repo público) → **iter-33** (cierre científico de
  los 5 dolores: buffer BBm, T_verif medida con guard, WDRR
  heterogéneo, cap de shards por dominio de fallo, ledger sobre TCP;
  integrada desde el paquete sellado
  `moev-iter33-dolores-regla1porciento.zip`) → **verificación local
  Windows** (esta entrada).

## Compilar y testear

```powershell
cd moev
cargo test --locked -p moev-core              # 81 tests; ver nota de hardware abajo
cargo test --release --locked -p moev-core    # 81/81 en verde en esta máquina
```

`target/` se borró durante la reorganización (794 MB de artefactos
reproducibles): el primer build recompila desde cero (~minutos en esta
máquina, 28 hilos).

## Estado de verificación (2026-12-14, esta máquina)

Máquina: Windows 11 Pro, 2× Intel Xeon E5-2680 v4 @ 2,40 GHz (2016),
224 GB RAM.

- **debug** (`cargo test --locked -p moev-core --no-fail-fast`):
  **79/81**. Los 2 fallos son asserts de presupuesto de timing que
  fallan cerrado en este hardware (Xeon de 2016, perfil debug):
  `dolor2_t_verif_medida_y_guard` (16,2 ms/op > cota 10 ms) y
  `coste_serializacion` (267 µs > 100 µs). **No son regresiones.**
- **release** (`cargo test --release --locked -p moev-core`):
  **81/81 VERDES**, 0 errores de compilación.
- Evidencia commiteada en `moev/evidence/reorg-20261214-*.log`;
  análisis en `LEDGER.md` (sección "Reorganización del workspace") y
  en `NEXT_STEPS.md` §1 — relevante para el fallo del "primer test en
  REAL" del operador.

## GitHub: dos historias git sin relación

Verificado el 2026-12-14 (el clon de GitHub no contiene ningún commit
de la historia del bundle — son líneas independientes):

- `moev/` — **historia de desarrollo del motor**: 51 commits del bundle
  histórico (`archive/historial-git/`, iter-0…iter-31) + 4 commits de
  esta reorganización. Es el repo canónico donde se desarrolla y depura.
- `entrega-github/` — clon del repo público `Forja-orca/MoEV`: 9 commits
  de historia propia ("Initial commit" → iter-33) con los **artefactos
  de entrega**: carpeta `review/v12` (paquete de review que incluye las
  piezas de engine iter-32 como ficheros sueltos), evidencias T0-T3,
  README y RELEASE_NOTES públicos. No es la historia de desarrollo.

El remoto `origin` de `moev/` apunta al bundle local (ruta corregida el
2026-12-14). El repo público **no se ha tocado**. Publicar la historia
de desarrollo en GitHub requiere decidir estrategia (historias no
relacionadas: push forzado, repo nuevo, o mantener las dos líneas —
estado actual); detalle y opciones en `NEXT_STEPS.md` §4.