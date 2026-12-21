## Iteración 40 — 2026-12-20 (el diff iter-39 se aplica al árbol: los fixes P0/P1 dejan de existir solo como parche)

Contexto: el operador revisó el repo (2026-12-19/20) y firmó el gateway
F0+F1 (iter-37 V2) y la honestidad de la entrada iter-39, pero NO los
fixes P0-1..P0-5/P1-1/P1-3: existían SOLO como diff sellado en
review/iter39-safety-fixes.diff.gz.b64, sin aplicación al árbol
público. Esta iteración ejecuta el paso mecánico pendiente («aplicar
el diff, subir lo staged, y actualizar el README raíz»).

- **FASE 0 — reconstrucción post-reciclaje**: el sandbox se recicló entre
  sesiones y /tmp se perdió; el árbol local conservó el estado iter-38
  (crate gateway F0+F1 + docs/historial), PERO los ficheros de FEATURE
  staged de iter-39 NO sobrevivieron (crate crates/moev-desktop, gateway
  B8/B13, MEMORIA v4, Cargo.lock con eframe, 6 de los 7 logs
  evidence/iter37-b*) — sin espejo, NO recuperables: se DECLARAN
  perdidos, no se fabrican. Sobrevive y se sube en esta iteración:
  evidence/iter37-verificacion-final.log (round-trip de la fusión,
  FUSION_VERIFICADA 18/18).
- **FASE 1 — cadena de custodia del diff (verificada dos veces)**: el
  parche se reconstruyó desde el remoto en DOS pasadas independientes
  (antes y después del reciclaje) con el mismo resultado byte a byte:
  descarga de review/iter39-safety-fixes.diff.gz.b64 (14.232 B, blob
  efbbf17c…), `base64 -d | gunzip` → 31.867 B, sha256 =
  d14ed555b81bcbb786a806bd3dde747644d5b0b25f61e8069fbbfa43f22fc973
  (sello de iter-39, SELLO_OK ×2); `patch -p1 --fuzz=0` contra el árbol
  base f5d6b587… → DRYRUN limpio, 0 rechazos, 0 fuzz; segunda ancla:
  sha256(docs/ADR-020-commit-rule.md) = b6b7cc46… (el mismo sha anotado
  en iter-39 B2). Predicado P0-1 en el árbol parcheado: 0 ocurrencias de
  `>= qc.height`; el aplicado es la desviación aprobada por el operador
  (`parent.height <= qc.height && block.parent != qc.block`, con su nota
  completa en el código de `on_proposal`).
- **FASE 2 — push a rama lateral + verificación byte a byte**: cada uno
  de los 9 ficheros se re-descargó de raw.githubusercontent (protocolo
  iter-35/37/39; con cache-buster para esquivar la caché CDN, que sirvió
  contenido viejo durante minutos tras el push — incidente documentado)
  y se comparó sha256 contra el árbol parcheado: 9/9 MATCH; el gitblob
  del remoto (sha256 de "blob N\0"+bytes) coincide con el que reporta la
  API del repo (formato SHA-256, ver iter-37).
- **FASE 3 — README raíz y comunidad**: README.md raíz reescrito (el
  staged iter-39 se perdió con el reciclaje; versión REGENERADA y marcada
  como tal, con el estado real del árbol y las anclas de la entrega v12
  preservadas); CONTRIBUTING.md, SECURITY.md y CODE_OF_CONDUCT.md
  copiados a la RAÍZ (mismos bytes que moev/; LICENSE ya estaba en raíz,
  mismo blob) y enlazados desde el README.
- **FASE 4 — MANIFEST**: review/iter40-aplicacion-diff-MANIFEST.sha256
  sella los bytes de los 9 ficheros aplicados + los docs de esta
  iteración (excluye a sí mismo).
- **Lo pendiente declarado (no se afirma)**:
  - Feature iter-39: gateway B8 (SessionLogQuota) + B13 (SSE) — el
    gateway público sigue en F0+F1 (21 tests); crate moev-desktop (F2);
    Cargo.lock con eframe; logs evidence/iter37-b0.1/b0.2/b0.3/b2/b7/
    b9-desktop-skeleton/b9-desktop-build/b13/b18 (incluido el sha
    30b88e09… del log final). La suite 225/225 del 2026-12-19 corresponde
    a ese árbol perdido: este push NO re-ejecuta tests en sandbox — la
    verificación es byte-exacta contra el diff sellado, cuya validez fue
    demostrada el 2026-12-19 (7/7 adversariales PASAN con los fixes;
    5/5 casos revertir-fix→FALLA); la corrida del CI raíz sobre estos
    commits queda como verificador en curso.
  - Fusión de la cola iter-39/40 en moev/LEDGER.md monolítico: la
    entrada canónica vive en docs/historial/ (iter-39) y en ESTE
    fichero; la fusión exige transportar ~140 KB en un solo parámetro de
    contenido (límite de canal observado: truncado ~30 KB, iter-38) —
    pendiente de sesión con canal apto o de la receta de espejos por
    partes (MEMORIA §4).
  - MEMORIA_SESIONES.md v5: pendiente; la foto de esta sesión queda en
    esta entrada y en el README raíz.
- **Commits (rama iter40-aplicacion-diff → main vía PR)**:
  - 1a3116a7 — adversarial_negative.rs + rotation_adversarial.rs +
    ADR-020-commit-rule.md + AUDIT_FIXES.md (4 ficheros nuevos)
  - bf00e870 — erasure.rs (P0-3) + pentest_sybil.rs + properties.rs (P1-1)
  - b2f43e22 — mbb.rs (P0-5: assert! también en release)
  - 0a2cfbe0 — consensus lib.rs (P0-1 + P1-3 voted + P0-2 comentarios)
  - (docs) — README raíz + comunidad en raíz + esta entrada +
    evidence/iter37-verificacion-final.log + MANIFEST.
- **Veredicto**: FIXES_P0P1_EN_ARBOLO — «HotStuff BFT con one-chain
  documentado» vuelve a sostenerse EN el repo público y los tests
  adversariales están en su sitio como puerta permanente de CI. La
  re-revisión y firma del operador queda pendiente sobre este árbol.

## Adenda iter-40e (2026-12-20) — fmt canónico completo + primera verificación completa del workspace + empaquetado integral

- **fmt canónico**: los 4 ficheros que quedaban fuera de iter-40d
  (gateway: `config.rs`, `lib.rs`, `routes.rs`,
  `tests/gateway_tests.rs`) aplican `cargo fmt --all`; verificado
  `cargo fmt --all --check` EXIT 0 sobre TODO el workspace
  (rustfmt 1.11.0-stable, toolchain 1.100.1).
- **Primera corrida completa del workspace sobre el árbol con fixes**:
  `cargo build --locked --workspace --profile ci-debug` EXIT 0;
  `cargo test --locked --workspace --profile ci-debug` EXIT 0 →
  **63 suites · 216 PASSED · 0 FAILED · 2 ignored** (los ignorados
  exigen modelo GGUF/display en runtime). Evidencia:
  `evidence/iter40-test-workspace-completo.log`. Esto cubre el
  «verificador en curso» que esta entrada dejaba pendiente: los 7
  adversariales (4/4 consensus + 3/3 core) corren DENTRO de esa cifra,
  incluido `iss5_block_sync` (liveness que protege la desviación P0-1).
  Nota honesta: 216 corresponde a ESTE árbol (gateway F0+F1, 21 tests,
  sin el FEATURE B8/B13/desktop perdido de FASE 0); la cifra histórica
  225 corresponde al árbol perdido, como ya se declara arriba.
- **Gates previos de la sesión, ahora commiteados** (quedaban sin
  commitear tras el reciclaje; renombrado documentado):
  `evidence-final.log` → `evidence/iter40-gates-preclone.log`
  (gates sobre el árbol pre-clon: build/fmt/adversariales 4/4+3/3/
  iss5/gateway 21/21/consensus ci-debug, ZERO fallos),
  `evidence/iter40-gates-locales.log` (mismos gates en el clon;
  el fichero que el mensaje de 07a133dc ya citaba),
  `evidence/iter40-postfmt.log` (verificación post-fmt iter-40d).
- **MANIFEST re-verificado**: `sha256sum -c` sobre
  `review/iter40-aplicacion-diff-MANIFEST.sha256` → 13/13 MATCH
  contra el árbol actual.
- **Empaquetado integral**: zip íntegro del repo (sin `.git` ni
  `target/`), sello sha256 junto al paquete, round-trip verificado
  byte a byte (`diff -r` vacío) contra el árbol que pasó los tests.
- **Estado del push de esta adenda**: iter-40e es un commit LOCAL
  (la sesión de empaquetado no disponía de credenciales de GitHub);
  queda pendiente de `git push` a `iter40-aplicacion-diff` en la
  sesión con canal apto. El zip integral LO INCLUYE, de modo que el
  operador dispone de estos bytes aunque el push se retrase.
