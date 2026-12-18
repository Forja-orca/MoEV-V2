# review/v12 — paquete de revisión MoEV (iter-27, v12) + cierre ISS-8b (iter-32)

UNA carpeta con la revisión VERIFICABLE del motor MoEV v12 y el cierre del
laboratorio de rotación fractal (ISS-8b: ventana make-before-break W = 2 s,
en el motor y en el contrato).

## Contenido de ESTA carpeta

| ruta | qué es |
|---|---|
| `moev-iter27-canonico-20261213.tar.gz.sha256` | sidecar que sella el sha256 del tar canónico v12 |
| `evidence/T0-tar-publico.log` | cadena de subida pública (rondas 1-3: errores exactos por servicio + resolución por GitHub) |
| `evidence/T1-review-package.log` | paquete en UN archivo (.md, 8.007.971 B, 485 bloques) + plan B en 4 partes fijas por bytes ≤2,5 MB |
| `evidence/T2-reconstruccion.log` | VEREDICTO `REVIEW_RECONSTRUYE_V12` (485/485 texto byte-a-byte + 68/68 binarios por sha) + cadena de 4 partes |
| `evidence/T3-docs.log` | cierre documental: LEDGER, RELEASE_NOTES, ISSUES, DECISIONES ADR-019, HANDOFF_CONTRACT §8.1 |
| `evidence/T1-iss8b-mbb.log` | la ventana MBB en el motor: matemática implementada + 75/75 tests verdes |
| `docs/ROTACION_FRACTAL.md` | el bucle E→B→A→D→C completo: admisión P-K, 2-elecciones, DRR por aporte, MBB, erasure RS |
| `engine/rotation_mod.rs` | módulo `rotation/` del motor (piezas [A]/[B]/[D]/[C]) |
| `engine/mbb.rs` | ISS-8b EN EL MOTOR: `MbbPlan` (validación demostrable), `MbbHandoff`, xorshift64\* sin dependencias |
| `engine/rotation_iss8b_mbb.rs` | criterios de cierre ISS-8b (a-d) como tests de integración |

Rutas canónicas de los ficheros `engine/`: `crates/moev-core/src/rotation/mod.rs`,
`crates/moev-core/src/rotation/mbb.rs`, `crates/moev-core/tests/rotation_iss8b_mbb.rs`.

## El paquete completo (viaja FUERA de git, por el canal del operador)

- **tar binario**: 25.143.904 B · sha256 `2d7570216add593ed7d2c66c77c1f0665bee47ebfe97b888f1bc7aab400bc8e1`
  (sellado por el sidecar de esta carpeta). Va dentro de `MOEV_v12_completo.zip`
  (26.775.339 B · sha256 `048999ab81edb666ed22c93ca9665e05680fc9f785c09652cc21dae26061d430`,
  625 ficheros, incluye `_meta.json` con el árbol completo y el `.md` único).
- **variante de transporte en TEXTO**: `MOEV_REVIEW_part_01..04_of_04.md`
  (2.001.993 / 2.001.993 / 2.001.992 / 2.001.993 B). Regla: SOLO por bytes,
  un solo nivel, sin grupos lógicos. Cabecera verbatim en la línea 1 de cada
  parte: `part N of M, bytes [a..b], files [x..y]`. Recomposición = quitar la
  línea 1 de cada parte y concatenar en orden → `.md` único byte-exacto.

## Verificación (resumen con evidencia en `evidence/`)

1. **T2**: 485/485 bloques de texto del `.md` BYTE A BYTE contra los miembros
   del tar v12 + 68/68 binarios por sha256 → `REVIEW_RECONSTRUYE_V12`.
2. **Cadena de partes**: recomposición de las 4 → 8.007.971 B, sha IDÉNTICO
   al `.md` único → `REVIEW_RECONSTRUYE_V12_VIA_PARTES`.
3. **Motor**: `cargo test --locked -p moev-core` → **75/75 verdes** (12
   binarios, 0 fallos) — probada, debugueada, verificada y confirmada dentro
   del conjunto.
4. **ISS-8b**: MBB pierde 0 en 200/200 handoffs (llegadas Poisson,
   λ = 10.000 rec/s); BBM pierde λ·H ≈ 10.500 (Poisson confirmada); pico de
   cola bajo la cota de Lyapunov; planes insuficientes RECHAZADOS.

Commits de esta carpeta: `a5d770b` (README) → `76b7159` (sidecar +
evidencias T0-T3 + iss8b) → `4c6ce70` (ROTACION_FRACTAL) → cierre (engine +
README final + T0 resuelto).
