# RELEASE_NOTES.md — canal público Forja-orca/MoEV

Este fichero lleva las notas de entrega PUBLICADAS en el repo. El
RELEASE_NOTES.md CANÓNICO completo del proyecto (historia iter-18→33) viaja
dentro del paquete v12 — sha256
`322431c78dcd5cdfff84b10dd96952291b07a98f548fb15f6ea215d031cd96ea` (ver
`evidence/review-v12-MANIFEST.sha256`) — y en el ZIP del operador
(MOEV_v12_completo.zip, sha256 `048999ab81edb666ed22c93ca9665e05680fc9f785c09652cc21dae26061d430`).

## iter-33 (2026-12-13) — ITERACIÓN 28: entrega pública del paquete de revisión v12

- **Paquete de revisión en UN archivo**: MOEV_REVIEW_TODO.md — 8.007.971 B,
  sha256 `6ce432028f02ecb9bc4f822460a6b11aa4b110cff46934baf935abe8ad301549`.
  Los transportes públicos rechazan su tamaño → variante de transporte en
  **4 partes fijas por bytes ≤2,5 MB**: regla del operador = SOLO por tamaño,
  un solo nivel, sin grupos lógicos; cabecera verbatim `part N of M, bytes
  [a..b], files [x..y]` en la línea 1 de cada parte; recomposición = quitar
  la línea 1 y concatenar en orden.
- **T0 (bloqueante)**: cadena tmpfiles→0x0.st→file.io→transfer.sh falló el
  round-trip sha256 en los 4 servicios — errores EXACTOS por servicio en
  `evidence/T0-tar-publico.log` → `TAR_UPLOAD_BLOCKED`. El canal público
  efectivo es este repositorio (review/v12 + evidence/) y las partes
  descargables.
- **T2**: las 4 partes reconstruyen el paquete BYTE-EXACTO →
  `REVIEW_RECONSTRUYE_V12` (evidence/T2-reconstruccion.log).
- **Motor (iter-32, cerrado)**: ventana MBB W=2 s del handoff implementada y
  probada (rotation/mbb.rs + criterios a-d; suite moev-core 75/75 verdes;
  HANDOFF_CONTRACT §8.1).
- **Integridad pública**: anclas clave en `evidence/review-v12-MANIFEST.sha256`
  (tar v12, paquete .md, las 4 partes, ZIP del operador, LEDGER y
  RELEASE_NOTES del paquete v12); el manifest ÍNTEGRO de 553 entradas viaja
  DENTRO del paquete y se verifica con `sha256sum -c` (la copia íntegra no
  se publica en git: la transcripción por el canal del agente introdujo
  errores y fue retirada — ver el propio puntero y el bloque CORRECCIÓN en
  `evidence/T3-docs.log`); tar canónico v12 sellado por sidecar
  (`2d7570216add593ed7d2c66c77c1f0665bee47ebfe97b888f1bc7aab400bc8e1`,
  25.143.904 B; viaja en MOEV_v12_completo.zip del operador, sha 048999ab…).

## iter-32 (2026-12-13) — ISS-8b CERRADO: ventana MBB en el motor y en el contrato

- **Entrega (iter-28)**: tar canónico v12 restaurado por el operador y
  verificado byte-exacto (`2d757021…`, 25.143.904 B). Primer commit real del
  proyecto: `a5d770b` — la carpeta review/v12 es el canal durable.
- **Rotación fractal [D] — ISS-8b**: ventana make-before-break W = 2 s dentro
  del motor: `rotation/mbb.rs` (validación demostrable μ_A+μ_B ≥ λ y
  W ≥ W_min = H+3·RTT; simulador determinista xorshift64\*) y
  HANDOFF_CONTRACT §8.1. BBM perdía λ·H ≈ 10.500 receipts por handoff; MBB
  pierde 0 (200/200). Suite moev-core: 75/75 verdes.
- El bucle E→B→A→D→C queda completo en las 5 piezas del motor (fair.rs,
  two_choices.rs, epoch_seq.rs, mbb.rs, erasure.rs) — ver
  `review/v12/docs/ROTACION_FRACTAL.md`.
