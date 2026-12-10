# ENTORNO — inventario real de recursos (iter-9)

Fecha de medición: 2026-12-09. Todo lo que no se midió aquí se declara NO COMPROBADO.

## Cómputo

- CPU: 2 núcleos (`nproc`=2) → concurrencia real de workers de compilación: 2. La paralelización de subagentes es de E/S-ligeros (docs/probes); todo trabajo `cargo` corre SERIALIZADO por el orquestador (un único CARGO_TARGET_DIR).
- RAM: 4041 MB total, ~3054 MB disponibles al medir.
- Kernel: 5.10.134-013.15.kangaroo.al8.x86_64, x86_64. Sin `/dev/kvm`.

## Toolchain (verificado ejecutando `--version`)

- rustc 1.100.1 (20ddd0171 2026-11-25)
- cargo 1.100.1 (3acc79c0c 2026-11-05)
- clippy 0.1.100 (estable) — clippy nightly NO instalado
- miri (cargo +nightly miri 0.1.0, nightly 2026-12-07) — usado en re-verificación post-F1-4: 4/4 exit 0
- cargo-fuzz 0.13.2 — usado en T4: 3 objetivos × 10⁶, exit 0
- QEMU estáticos: qemu-aarch64-static, qemu-arm-static (re-extraídos esta sesión)
- gcc/cc presentes (sonda seccomp)
- NO presente: cross, wasmtime (binario), docker, podman, kvm

## Red (probe HTTP con curl, timeout 8 s)

- https://tmpfiles.org → 200 (canal de push usado en iter-7)
- https://huggingface.co → 200 (no usado aún; Nivel 3 depende de descarga ~300 MB → NO COMPROBADO)
- https://crates.io → 403 en GET raíz (alcanzable; 403 esperado sin ruta de API)
- Rate limits de los tres: NO COMPROBADO (no se midieron)

## Contenedores / virtualización

- Ninguno. `unshare -n` → Operation not permitted (sin netns). Sin docker/podman/kvm.
- Consecuencia: pentesting SIN contenedor Kali ni microVM → se ejecuta como ataques en proceso contra el motor, declarado en cada log.

## Hardware especial

- NO hay ESP32, ni placas ESP32-S3, ni nodos ARM físicos, ni GPU, ni nodo dedicado de 2 GB.
- Consecuencia: C2 Nivel 2 = NO COMPROBADO (sin placas). C2 Nivel 3 = NO COMPROBADO (sin nodo 2 GB; el host tiene 4 GB pero no se ejecutó 0.5B Q2_K). El relay Nivel 1 se ejecuta entre 2 PROCESOS Linux en loopback TCP (declarado así, no como placas).

## Privilegios

- uid=1001 (no root). Sin sudo sin contraseña. Sin CAP_NET_ADMIN. Binario `nft` NO instalado.
- Consecuencia: nftables NO COMPROBADO — desbloqueo: host con root y `nft -f config/nftables-moev.sh` + `nft list ruleset` con policy drop + journalctl con registros BLOCKED.
- seccomp: kernel 5.10 permite filtro sin privilegios vía prctl(PR_SET_NO_NEW_PRIVS) + seccomp(SECCOMP_SET_MODE_FILTER) → se PROBARÁ con sonda real (scripts/seccomp_probe.c) antes de afirmar.
- WFP (Windows) y VpnService (Android): NO COMPROBADO (no existe la plataforma).

## Medición iter-10 (2026-12-09, sandbox reciclado)

- Toolchain REINSTALADA tras reciclaje: rustc 1.100.1 (20ddd0171), cargo
  1.100.1, clippy 0.1.100 — misma versión exacta que iter-9. cargo check
  --workspace exit 0 (23 s).
- CPU 2 núcleos / RAM 4041 MB (sin cambios). QEMU estáticos RE-EXTRAÍBLES
  con scripts/get_qemu_static.py (/tmp volátil entre turnos).
- Sin cambios en privilegios (uid 1001, sin CAP_NET_ADMIN) ni hardware.
ENTORNO

## Medición iter-11 (2026-12-09, mismo sandbox que iter-10)

- Sin reciclaje nuevo: toolchain 1.100.1 viva, commit iter-10 (e1104d2) en HEAD.
- CORRECCIÓN iter-11: gdb NO está disponible (which gdb vacío — la nota
  anterior era falsa y se retira). El stack del deadlock ISS-4 se diagnostica
  por lectura de código + /proc/PID/task/*/wchan como máximo.
- Reciclaje DETECTADO entre iter-10 e iter-11: el commit e1104d2 se perdió
  del historial git pero el working tree conservó los 157 cambios; se
  re-commitean (hash nuevo) tras cargo check.


## Medición iter-12 (2026-12-09, sandbox tras reciclaje de iter-11→12)

- Marco epistémico NUEVO del mandato: sin SILENCIO.md — trabajo verificado
  (con log) vs trabajo no verificado (no se afirma). Los silencios de iter-11
  se convierten en tareas T1-T9 con criterio de cierre por log.
- Disco, toolchain y RAM se miden al inicio de la iteración (ver comandos
  del log de arranque); lo que el sandbox no puede (sudo, placas, WSL/adb)
  se documenta con error exacto y comando de desbloqueo.

## Medición iter-13 (2026-12-09, sandbox tras reciclaje #3)

- HEAD de partida: 9cb3337 (iter-12 anotación), árbol limpio, 6,9 GB disco.
- Reciclaje borró de nuevo rustup (~/.cargo) y /tmp/t5 (llama.cpp + modelo
  Q2_K): se reinstala toolchain 1.100.1 y el build de llama.cpp se repite
  desde las recetas persistidas (scripts/t5_*.py, evidence/nivel3-qwen05b.log).
- Scripts persistidos de iteraciones anteriores disponibles: t1_broker.py,
  t1_proxy.py, t1_gate.sh, t1_make_log.py (S-56), t5_*.py (KV ext),
  t4_qemu_resolve.py.
- Aviso del operador sobre servidores cloud gratuitos: se analiza en
  BLOQUEOS_EXTERNOS.md — los free tiers legítimos (AWS/GCP/Oracle) exigen
  registro + tarjeta por sus ToS; no se crean cuentas «sin alta», y las
  tareas T3/T4/T9 no se desbloquean con VM cloud de todos modos (T4/T9
  necesitan hardware USB físico, T3 necesita licencia Windows). El trabajo
  iter-13 es 100 % local al sandbox.

## Medición iter-14 (2026-12-09, sandbox tras reciclaje #4)

- HEAD de partida: f6b4710 (iter-13), árbol limpio, 6,0 GB disco.
- Reciclaje #4 borró rustup (~/.cargo) y /tmp (incluido /tmp/kv con el build
  de llama.cpp y los gguf): toolchain reinstalada; kvext_finalize se apoya en
  los artefactos crudos respaldados en evidence/kv-ext-runs/ (33 ficheros)
  porque /tmp/kv ya no existe.
- Scripts disponibles de iteraciones previas: t1_*/t13_*/s56_* (relay,
  broker endurecido, evasiones), t5_*/kvext_* (KV, receipts GENESIS-KV13),
  t4_qemu_resolve.py.
- Puntos de anclaje del workspace: crates/moev-relay/tests/pipeline_l1.rs
  (pipeline Nivel 1), crates/moev-agent/tests/{chaos,fault_sim,bench_loop,
  properties}.rs (robot MAPE-K), crates/moev-dht/src/attestation.rs
  (AsnAttestation, verify, lookup inyectable).
- Orden del mandato: A4/T6 1 h real en background desde el minuto 1,
  kvext_finalize en paralelo, S-57, P1 como bloqueante grande, P2/P3,
  residuo S-56, docs, batería, tabla final.

## Medición iter-15 (2026-12-10, sandbox tras reciclaje #5)

- HEAD de partida: 44ff3be (iter-14 FINAL re-escrito por Tarea 0), disco
  6,9 GB libres tras la purga, CPU 2 núcleos / RAM 4041 MB (sin cambios).
- Reciclaje #5 borró rustup (~/.cargo) y /tmp (incluido /tmp/kv con
  llama.cpp y los gguf): toolchain reinstalada con `scripts/toolchain-iter15.sh`
  — rustc/cargo 1.100.1 + clippy 0.1.100 (misma versión exacta que iter-14;
  sin nightly/miri/cargo-fuzz: iter-15 no los usa). `cargo check --workspace`
  exit 0.
- Tarea 0 (git fix): historial purgado con git-filter-repo (312 MB → 2,7 MB,
  29 commits; 0 commits tocan *.tar.gz/*.zip/*.bundle/.env). `.env` estaba
  TRACKED (DATABASE_URL) y se stripó del historial + ignorado (D-30).
  Bundle completo: `download/moev-completo.bundle` (2,4 MB, `git bundle
  verify` OK, clone test 29/29 commits y 375/375 ficheros idénticos).
  Backups antiguos restaurados en `download/backups/` FUERA de git.
- cgroup v2: root NO escribible (stat -fc %T = tmpfs) → Q8 se mide con
  `taskset -c 0,1` + `ulimit -v 2097152` (equivalente aproximado, declarado
  como cualificador; cgroup real requiere host con delegación).
- Red: github 200, pypi 200, static.crates.io alcanzable (404 en raíz HEAD,
  normal), crates.io 403 en raíz (alcanzable). HuggingFace re-verificada en
  la descarga del modelo Q2_K.
- Sin sudo, sin KVM, sin docker (sin cambios desde iter-9).

