# ITERACION-17-ESTADO — cerrar lo no verificado de iter-16

Regla: sin log no se afirma. Fecha de inicio: 2026-12-10T19:31Z (UTC).

## Evento 0 — reciclaje #11 y recuperación (D-37)

Al abrir iter-17 el sandbox restauró el git a `d45a72b` (48 commits, estado
F0.4c de iter-15.5) y borró todo lo no-trackeado: bundle, zip binario,
r1-continuous.log, proceso R1 (muerto — como predice R-27), tools/, target/.
El CONTENIDO de iter-16 sobrevivió como ficheros modificados (127 M) y se
re-ancló en el commit de recuperación `bc0b2dd` (D-37). El log de R1 de
20 min se perdió (estaba gitignored en evidence/): R1 reinicia desde cero.
Lección reforzada: commit después de cada gate — lo trackeado sobrevive.

## Gates N (en curso — se completan con log al cerrar cada uno)

| Ítem | Estrategia elegida | Estado |
|---|---|---|
| N7/N3 | R1 muerto en el reciclaje → reiniciar desde cero con nohup setsid cuando el stack esté; recogida en iter-18 si no llega a 12 h | reinicio pendiente de llama-server |
| N4 | bundle regenerado del HEAD re-anclado; verify + conteo | pendiente |
| N5 | N5.1 cargo tree -e features: **0 avx/simd** (evidence/n5-cargo-tree-features.log); N5.2 objdump zmm/vpternlog sobre libmoev_ffi.so release | N5.1 hecho; N5.2 tras build |
| N1 | **N1.b**: perfil `[profile.ci-debug]` (opt-level=2 + debug-assertions + overflow-checks) en Cargo.toml; paso de CI actualizado; medición local con 2 CPU y timeout 900 s | build en curso |
| N2 | **N2.a**: run fresco 10 min = test real_clock (120 iter × 5 s) con fechas UTC y elapsed_s monotónico | tras build release |
| N6 | **N6.b**: prebuilt oficial espressif/qemu `esp-develop-9.2.2-20261109`, qemu-system-xtensa x86_64-linux-gnu, sha256 verificado contra el checksum oficial de la release (fbc3bffa…815 MATCH — dos falsos MISMATCH del grep documentados en el propio log) | binario extraído; libslirp.so.0 pendiente (dpkg -x .deb) |
