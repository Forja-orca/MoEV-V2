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

## Gates cerrados (todos con log)

| Ítem | Resultado | Log |
|---|---|---|
| **N4** | bundle 51/51 desde fce4817, "complete history", bundle head == repo HEAD, clone test idéntico, 2,7 MB | n4-bundle-verify.log |
| **N5** | RUSTSEC-2026-0620 aceptada tras VERIFICACIÓN EMPÍRICA: cargo tree 0 features avx/simd + objdump 0 zmm/vpternlog (60.479 instrucciones contrastadas en libmoev_ffi.so y 0 en el binario moev) | n5-cargo-tree-features.log + n5-objdump.log |
| **N1 (N1.b)** | perfil ci-debug (opt-level=2 + debug-assertions + overflow-checks) en Cargo.toml; paso de CI actualizado; consensus **exit 0 en 161 s** (build+test, 2 CPUs) — 6x bajo el presupuesto de 900 s; N1.a declarado B-2 (sin credenciales gh) | n1-cidebug-consensus.log + BLOQUEOS_EXTERNOS.md B-2 |
| **N2 (N2.a)** | run FRESCO 10 min reales: `T6B_10MIN_OK acciones=0 fp=0 eventos=120/120 elapsed_s=600 inicio_utc=2026-12-10T19:54:11Z fin_utc=2026-12-10T20:04:11Z`, `test result: ok … finished in 600.02s` | n2a-realclock-fresco.log |
| **N6 (N6.b)** | qemu-system-xtensa prebuilt espressif `esp-develop-9.2.2-20261109` OPERATIVO: sha256 `fbc3bffa…815` MATCH contra el checksum oficial (dos falsos MISMATCH de grep documentados), libslirp vía dpkg -x, machines **esp32/esp32s3** listas; firmware esp-hal → iter-18 (camino exacto en el log) | n6-prebuilt-download.log |
| **N7/N3** | R1 MUERTO en el reciclaje #11 (R-27 confirmado); reiniciado 19:44:07Z con nohup setsid (PID 4183); al cierre 51+ sesiones OK / 0 caídas / 0 acciones / pool vivo — las 12/24 h NO se afirman; recogida en iter-18 | r1-continuous.log |
| D-37 | contenido de iter-16 re-anclado en bc0b2dd tras la restauración del git a d45a72b | git log bc0b2dd |
| D-38 | advisory aceptada SOLO tras las dos pruebas empíricas (N5) | DECISIONES.md |
| D-39 | B1.1 cerrado por N1.b con datos; CI remoto = B-2 | DECISIONES.md |

## Queda abierto para iter-18

- **R1 a 12/24 h**: corriendo al cierre (51+ sesiones OK); el log sobrevive en
  el zip aunque el proceso muera con el reciclaje — iter-17 lo recoge del
  evidence/ del zip si no hay sesión viva.
- **T4-A firmware**: emulador OPERATIVO; falta toolchain esp-rs (rustup fork
  xtensa-esp32-none-elf) + build esp-hal 1.0.0-rc.0 + esp-wifi 0.15.1 y el
  run Nivel 1 (camino exacto documentado en n6-prebuilt-download.log).
- **N1.a**: log de Actions al primer push a un remoto GitHub (B-2).
