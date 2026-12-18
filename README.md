# MoEV — motor de inferencia MoE distribuida (Rust)

Repositorio público del proyecto MoEV (HotStuff / Ledger / DHT / PoW /
relay ESP32). Punto de entrada de la entrega actual — ITERACIÓN 28, paquete
v12 (2026-12-13):

- **[`review/v12/`](review/v12/README.md)** — UNA carpeta con la revisión
  verificable: cadena de integridad (tar v12 ↔ paquete `.md` ↔ 4 partes por
  bytes), evidencias T0–T3, el bucle de rotación fractal E→B→A→D→C
  (`docs/ROTACION_FRACTAL.md`) y el motor ISS-8b (ventana make-before-break
  W = 2 s: `engine/mbb.rs` + criterios a–d; suite moev-core **75/75**).
- **[`RELEASE_NOTES.md`](RELEASE_NOTES.md)** — notas de entrega públicas
  (iter-32/iter-33).
- **[`evidence/`](evidence/)** — evidencias de la entrega (T0/T1/T2/T3) y
  puntero de integridad del paquete v12.

Anclas: tar v12 `2d7570216add593ed7d2c66c77c1f0665bee47ebfe97b888f1bc7aab400bc8e1`
(25.143.904 B) · paquete .md `6ce432028f02ecb9bc4f822460a6b11aa4b110cff46934baf935abe8ad301549`
(8.007.971 B) · ZIP del operador `048999ab81edb666ed22c93ca9665e05680fc9f785c09652cc21dae26061d430`.

