# PACKAGING_POLICY.md — qué contiene el paquete canónico y qué se excluye

Aplicable al snapshot canónico `moev-iter18-canonico-20261211.tar.gz`
(regenerado en la iter-18 con el trabajo A1–A7). La regla del paquete:
**código + receta + ledger + bundle**; se excluyen solo artefactos
regenerables, cada uno justificado y con tamaño medido. La diferencia
completa entre el árbol fuente y el paquete se publica en
`evidence/A6-paquete-verificado.log` (fichero a fichero).

**Regla del `*`: ningún nombre de fichero dentro del paquete contiene el
carácter `*` — ni en `evidence/`, ni en `docs/`, ni en la raíz. Sin
excepciones. Verificado en cada empaquetado (A6, gate 10 de `gates.sh`).**

## 1. Incluye (obligatorio — verificado en A6)

| Contenido | Qué es |
|---|---|
| Código fuente (`*.rs`, `*.toml`, `*.md`, `*.yml`, `*.sh`, `*.json`) | crates/ (9 entradas), firmware/esp32-relay, fuzz/, installer/, updater/, config/, pins/, scripts/, .github/ |
| `evidence/` | Todos los logs de verificación (157 ficheros, 5,2 MB, sin truncar) |
| `docs/` | 19 ficheros, incluidos `docs/MoEV_v1.1.md` (spec auténtico extraído del docx) y `docs/PACKAGING_POLICY.md` |
| `bootstrap.sh` | Receta de reconstrucción determinista (A1): toolchain, cosign, llama.cpp pineado, modelo pineado, qemu pineado, cargo tools |
| `gates.sh` | Los 10 gates (A2): fmt, clippy, tests, ci-debug, miri, audit, fuzz smoke, cross-hardware, bundle, paquete |
| `LEDGER.md` | Registro acumulativo de iteraciones con afirmaciones↔logs (A3) |
| `RECOVERY.md` | Procedimiento exacto de reconstrucción desde cero (A4), probado |
| `RELEASE_NOTES.md` | Afirmaciones con log de esta iteración |
| `calculos_moev.py` | Script de cálculo reproducible del presupuesto (tablas 2/11/12/14 del spec §10 y S-31); genera `docs/tablas_presupuesto_v1.1.md` |
| `audit.toml` | Configuración de cargo-audit (gate 6) |
| `Cargo.lock` | Grafo de dependencias congelado (D-40) |
| `moev-completo.bundle` | El bundle git con el historial completo, DENTRO del paquete (no al lado) |

## 2. Excluye (justificado, tamaño medido)

| Patrón excluido | Justificación | Tamaño |
|---|---|---|
| `moev/firmware/esp32-relay/target/` y cualquier `target/` | Artefactos de compilación (cargo/xtensa); regenerables con `cargo build` / `bootstrap.sh` | ~1,5 GB |
| `moev/firmware/esp32-relay/flash-img.bin` | Imagen flash generada por `espflash save-image --merge`; regenerable desde el ELF en ~1 min (documentado en firmware/esp32-relay/README.md) | 4,0 MB |
| `.git/` | Sustituido por `moev-completo.bundle` incluido dentro | n/a |
| `*.gguf` | Modelos externos descargables (~400 MB); `bootstrap.sh` P5 los descarga con sha256 pineado `9ee36184…` | ~400 MB |
| `*.tar.gz`, `*.zip` | Snapshots de iteraciones anteriores | 0 |
| `*.bundle` salvo el canónico `moev-completo.bundle` | El canónico va DENTRO del paquete | 0 |
| `bin/`, `tools/` con binarios descargados | qemu/llama.cpp/cosign viven fuera del repo; `bootstrap.sh` los reconstruye con pines | 0 |

## 3. Artefactos de diseño citados (historia de la corrección)

| Artefacto citado | Estado | Acción aplicada |
|---|---|---|
| `docs/MoEV_v1.1.md` | No existía en el repo (el spec solo en `upload/…​.docx`) | **Incluido**: extraído del docx auténtico por `scripts/extract_spec_v11.py` (54.963 caracteres, 40 encabezados) |
| `calculos_moev.py` | Nunca estuvo versionado (ni en historial ni en el zip iter-17) | **Incluido**: reconstruido a partir de las fórmulas del spec §10 y de S-31; reproduce las tablas con assertions (`python3 calculos_moev.py`) |
| `docs/tablas_presupuesto_v1.1.md` | No existía | **Incluido**: generado por `calculos_moev.py` (55 líneas, verificaciones OK) |

También se eliminó `download/moev-iter17-completo-*.zip.sha256` (con `*` en el
nombre; rompía la extracción en Windows); el correcto
`moev-iter17-completo-20261210.zip.sha256` se conserva fuera del paquete.

## 4. Cómo verificar este paquete (A7 — procedimiento probado)

```bash
# 1) integridad (el .sha256 va junto al tar.gz, sin * en el nombre)
sha256sum -c moev-iter18-canonico-20261211.tar.gz.sha256

# 2) extraer y reconstruir desde cero
tar -xzf moev-iter18-canonico-20261211.tar.gz && cd moev
bash bootstrap.sh          # pines: llama 7de1119…, Qwen 9ee36184…, qemu fbc3bffa…, cosign 8b24b946…
bash gates.sh              # GATES_PASS=N/M; exit 0 solo si ningún FAIL

# 3) ledger: la última entrada debe corresponder a esta iteración
tail -60 LEDGER.md
```

El procedimiento completo fue ejecutado por el agente como usuario sobre el
paquete recién creado; la salida real está en
`evidence/A7-reconstruccion-usuario.log` y `evidence/A4-recovery-desde-canonico.log`.

## 5. Reproducibilidad byte a byte (iter-20 T0, D-44)

La receta completa del paquete canónico:

```bash
tar --sort=name --owner=0 --group=0 --numeric-owner \
    --mtime=2026-12-11T07:20:00Z --format=gnu \
    --mode=a-x,u+rwX,go+rX,go-w \
    --use-compress-program='gzip -n' \
    -cf moev-iterNN-canonico-YYYYMMDD.tar.gz -C <raíz> moev
```

`--mode` normaliza las entradas DENTRO del paquete (ficheros 644, directorios
755): el sha256 deja de depender de los permisos del worktree, que el sandbox
altera en cada reciclaje (el reciclaje #14 dejó 373 ficheros a 755 y rompió la
reproducción del v4 `b8da7712…`). Prueba A/B/C en
`evidence/T0-reparacion-arbol-iter20.log`: árbol 644, árbol todo-755 y árbol
con modos de HEAD producen el MISMO paquete (`d3585b17…` para el contenido
iter-19). El v4 queda regenerado como v4.1 `d3585b17…` (mismo contenido).
