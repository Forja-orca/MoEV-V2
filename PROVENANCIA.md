# Procedencia de MoEV-V2

Este repo es la continuación de [Forja-orca/MoEV](https://github.com/Forja-orca/MoEV).
Se creó nuevo porque el original está en **formato de objetos SHA-256** y GitHub
Actions no soporta ese formato: `actions/checkout` hace `git init` en SHA-1 y git
rechaza el fetch contra un remoto SHA-256, así que ningún workflow podía
ejecutarse allí (ver actions/checkout#1843). El repo original queda como
archivo histórico con su historial de empuje por lotes.

## Qué hay aquí y de dónde viene

- `main`: copia **byte a byte** del árbol que estaba en `main` del repo original
  en el commit `eb11ba5…` (633 ficheros; 591 bajo `moev/`). La identidad se
  verificó comparando SHA-256 fichero a fichero: 0 discrepancias.
- `historial-moev`: los 64 commits del repo de trabajo del crate (raíz = árbol
  `moev/`), **sin squash y con sus SHA-1 intactos**, incluidos los que cita el
  LEDGER (`01ec301`, `2cc7875`). Su layout es el del crate en la raíz, no bajo
  `moev/`: es el historial de desarrollo, no el de publicación.
- El historial de publicación del repo original (commits de empuje tipo
  "solo10 parte 2a/2") está en SHA-256 y **no se puede trasladar** a un repo
  SHA-1: git no permite mezclar algoritmos de objeto. Ese historial vive en el
  repo original.

## Contratos que siguen vigentes

- `sha256sum -c iter35/iter35-paquete-MANIFEST.sha256` se ejecuta **desde la raíz
  del repo**: ese manifiesto usa rutas relativas a la raíz (`iter35/engine/mbb.rs`,
  y también los `README.md` y `RELEASE_NOTES.md` de la raíz). Por eso el paquete
  `iter35/` y la carpeta `evidence/` raíz NO se mueven de sitio: moverlos rompe
  la verificación sellada. (`iter33-entrega/MANIFEST.sha256`, en cambio, usa
  rutas relativas a su propio paquete.)
- Fines de línea: `.gitattributes` en la raíz fuerza `* text=auto eol=lf`. Los
  espejos de evidencia y paquetes publicados se excluyen (`*.b64`, `*.gz`,
  `*.tar`, `*.zip`, …) para que la normalización no rompa sellos verificados por
  `blob-sha256` en los commits de empuje.

## CI

- `.github/workflows/ci-raiz.yml` (raíz): sí se ejecuta en este repo. Reproduce
  los gates duros que afirma el LEDGER sobre `moev/` (build, `fmt --all --check`,
  clippy `--all-targets -D warnings -W pedantic -W nursery`, `test`, `test
  --release`, y `moev-consensus` en perfil `ci-debug` con presupuesto de 900 s)
  con `working-directory: moev`.
- `moev/.github/workflows/ci.yml` (matriz de 13 jobs) sigue **inerte**: GitHub
  solo lee workflows de la raíz. Activarla exige adaptar rutas de artifacts al
  prefijo `moev/`, y eso es decisión del operador.
- Evidencia local en la máquina del operador (2026-12-18): `fmt --check` EXIT 0,
  clippy estricto EXIT 0, `moev-core` 82/82 en debug y en release,
  `cargo test --locked --workspace` EXIT 0 con 0 fallos.

## Reparaciones de integridad aplicadas al montar V2 (2026-12-18)

Al montar este árbol se comprobó que **los contratos de paquete del repo
publicado no verificaban**, por contaminación de CRLF en la propia lista de
hashes y en los ficheros sellados:

- `iter35/iter35-paquete-MANIFEST.sha256` estaba en CRLF: `sha256sum -c` leía
  los nombres como `…rs\r` y respondía «10 listed files could not be read».
  Normalizado a LF.
- 8 ficheros del paquete `iter35/` estaban en CRLF en el repo publicado, mientras
  sus sellos corresponden a contenido LF. Reparados (**contenido idéntico módulo
  EOL**, verificado hash a hash antes de tocar nada). Con eso el manifiesto
  histórico verifica **8/10 OK**; fallan solo `README.md` y `RELEASE_NOTES.md` de
  la raíz, cuyas entradas quedaron obsoletas porque esos dos documentos
  evolucionaron en empujes posteriores a la emisión del paquete.
- Se añadió `iter35/iter35-paquete-MANIFEST-V2.sha256` con los hashes actuales del
  árbol: verifica **10/10 OK** desde la raíz del repo. El manifiesto original se
  conserva intacto como registro histórico de la época del paquete.
- `iter33-entrega/MANIFEST.sha256` sufría el mismo problema; sus 7 ficheros
  reparados (CRLF→LF) y verificados: **7/7 OK** ejecutando
  `sha256sum -c MANIFEST.sha256` dentro de `iter33-entrega/`.
- `review/v12/moev-iter27-canonico-20261213.tar.gz.sha256` **no es verificable
  en el repo**: el `.tar.gz` canónico que sella es un entregable pesado de 23 MB
  excluido deliberadamente por `.gitignore`. Vive en `archive/` del workspace.

### Qué listas de hashes son comprobables y cuáles son punteros

Auditadas las 8 listas `.sha256`/`MANIFEST` del árbol:

| Fichero | Naturaleza | Estado en V2 |
|---|---|---|
| `iter35/iter35-paquete-MANIFEST-V2.sha256` | manifiesto comprobable (rutas desde la raíz) | **10/10 OK** |
| `iter35/iter35-paquete-MANIFEST.sha256` | manifiesto histórico de la época del paquete | 8/10 OK; `README.md` y `RELEASE_NOTES.md` de raíz obsoletos |
| `iter33-entrega/MANIFEST.sha256` | manifiesto comprobable (rutas del paquete) | **7/7 OK** desde `iter33-entrega/` |
| `moev/evidence/iter33-paquete-MANIFEST.sha256` | copia-evidencia del anterior | no comprobable desde `moev/` (sus rutas viven en `iter33-entrega/`) |
| `evidence/review-v12-MANIFEST.sha256` | **puntero declarado**: la copia íntegra (553 entradas) no se publica | no comprobable por diseño |
| `iter35/evidence/iter35-sha256.txt` | anclas de integridad anotadas (`(pre-fix)`) | no es formato `sha256sum -c` |
| `review/v12/moev-iter27-canonico-20261213.tar.gz.sha256` | sello del paquete pesado | fuera de repo a propósito |
| `moev/pins/COSIGN_SHA256.txt` | ancla de pin de utilidad | referencia, no manifest |

Comprobación ejecutada con `sha256sum` de Git for Windows sobre el árbol
publicado en V2, no sobre una copia local.

## Hero image (2026-12-19)

El banner original del repo público (`moev/docs/moev-banner.png`, 108 KB) **era
un JPEG renombrado a .png** (magic bytes `FF D8 FF E0` = JFIF) y sus metadatos
EXIF contenían etiqueta `AIGC` (contenido generado por IA). El enlace en los
READMEs (`![...](docs/moev-banner.png)`) fallaba en GitHub porque el formato
real no coincidía con la extensión.

Se ha sustituido por una lámina **dibujada a mano en código** (PNG real,
2560×1440 → 3840×2160 @ 2×, 471 KB) que fusiona tres fuentes:

1. **Exactitud técnica** de la placa «Drafted Certainty»: cada elemento
   corresponde a código real (9 crates, Merkle BLAKE3/Ed25519, comité
   HotStuff 2f+1, make-before-break μB≥λ, DHT Kademlia-lite XOR/PoW,
   relay ESP32, estratos discovery/transport y engine).
2. **Estética papel/grid** de los bocetos previos: cuadrícula de ingeniería,
   marco de lámina con ticks, grano de archivo sutil.
3. **Pila isométrica de expertos** (E1–E7) y **callouts** (`VERIFIABLE
   INFERENCE`, `HOTSTUFF BFT`, `KADEMLIA DHT`, `ESP32 RELAY`) para
   navegación visual inmediata.

Ningún número decorativo aparece sin rastro en `moev/evidence/` (regla
cero del proyecto). El JPEG original se archiva en
`archive/old-moev-banner.jpeg` como registro histórico. Los READMEs
(raíz, `moev/README.md`, `moev/README.es.md`) apuntan ahora a
`moev/docs/moev-hero.png`.
