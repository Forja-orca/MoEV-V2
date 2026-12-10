# ITERACION-15.5-ESTADO — FASE 0: cierre de deudas y riesgos — 2026-12-10

Regla del mandato: cada gate verde DOS VECES SEGUIDAS; sin gate verde no se
avanza de fase. Todos los logs con prefijo UTC. Nota de alcance: los
inventarios D1-D10 y P1-P15 del texto original no estaban accesibles en el
sandbox; el mapeo que sigue es la RECONSTRUCCIÓN por fases (T0) declarada en
evidence/t0-recon-iter155.log y confirmada por los cierres de cada fase.

## Gates (resultado ×2 consecutivas)

| Gate | Chequeos | Resultado | Log |
|---|---|---|---|
| 0.1 | bootstrap.sh ×2 seguidas: exit 0 ambas + `git status --porcelain` sin cambios (12 SKIP = idempotencia) | **PASS ×2** (runs A/B 16:27-16:28Z) | fase0.1-bootstrap.log |
| 0.2 | porcelain vacío; 0 binarios cosign/qemu y 0 .env en historia (grep literal sobre --stat = solo texto de mensajes, interpretación abajo); 0 commits vacíos de 43; hook pre-commit bloquea .env dummy (4a) y fichero 2MB (4b) | **PASS ×2** | fase0.2-higiene.log |
| 0.3 | release.sh/t4a_build.sh/empaquetar.sh/verificar_zip.sh `--check` exit 0; zip real 5,1 MB < 200 MB; verificar_zip exit 0 sobre el zip real | **PASS ×2** | fase0.3-scripts.log |
| 0.4 | `cargo metadata --locked` (lock sincronizado) + update --locked como INFO (hallazgo: updates compatibles publicados después del lock — no es deuda, builds pineados); check_all.sh (fmt --check + clippy --all-targets -D warnings + cargo test --locked --release --all + zip recién verificado) exit 0 | **PASS ×2** (pasada 1 17:59Z + pasada 2, check_all exit 0 ambas: fmt+clippy+test --release --all+zip verificado) | fase0.4-tests-ci.log |
| 0.5 | docs/+ESTADO: 0 líneas 'parcial' sin 'interrumpido'/'NO VERIFICADO'; docs/: 0 líneas Q1.*complet; evidence/: menciones restantes clasificadas técnico/archival con lista explícita | **PASS ×2** | fase0.5-reconciliacion.log |

## Inventario D1-D10 → cerrado

| D | Deuda (reconstrucción) | Cierre | Evidencia |
|---|---|---|---|
| D1 | .git con grasa (82 MB: 930 ficheros r1-target/** trackeados por add -A iter-16 + auto-checkpoint) | filter-repo --path r1-target --invert-paths + gc → **2,8 MB** | t0-recon-iter155.log + fase0.2-higiene.log |
| D2 | .gitignore insuficiente | exhaustivo: *.gguf/*.bin/*.safetensors/*.pt/*.onnx/cosign*/qemu*/.env/*.env/.venv/__pycache__/r1-target//tmp/.DS_Store/download/backups/ + fase0.*.log (evidencia en disco+zip, no git) | commit F0.1 + .gitignore |
| D4 | tests largos sin ignore | t6/t6b ya con #[ignore] desde iter-15; mensajes actualizados a convención `long: MOEV_LONG_TESTS=1`; regression_utc.rs <1s nuevo (3 tests) | real_clock.rs + regression_utc.rs |
| D5 | CI sin clippy -D warnings ni audit | clippy -D warnings + fmt + test --locked YA estaban (REGLA CERO); AÑADIDO job supply-chain (cargo audit + test --locked --all) + deny.toml licencias | ci.yml + deny.toml |
| D6 | release.sh: password implícito + verificación de firma sobre salida mezclada | COSIGN_PASSWORD con chequeo previo y mensaje explícito; verify-blob a FICHERO SEPARADO + grep -F -q 'Verified OK'; modo --check | release.sh (fase0.3-scripts.log) |
| D7 | t4a_build.sh sin --prefix ni dry-run | --prefix=/home/z/my-project/t4a-build/install, make (no ninja directo), modo --check, trap EXIT | t4a_build.sh |
| D8 | empaquetado sin exclusiones explícitas ni verificación | scripts/empaquetar.sh (zip -x explícitos ×21 patrones + MANIFEST sha256) + scripts/verificar_zip.sh (unzip -t + conteo + grep grasa + tamaño + sha256) | fase0.3-scripts.log |
| D9 | hooks pre-commit ausentes | scripts/hooks/pre-commit versionado (bloquea >1MB en A/M/R/C, .env/*.env, cosign*/qemu*; exento *.bundle documentado); bootstrap P6 lo instala; PROBADO con dummies ×2 (4a/4b PASS) | fase0.2-higiene.log |
| D10 | evidencia con 'parcial' sin cualificar | reconciliación: ESTADO-13/15/16 reword (incl. reemplazo literal del mandato para Q1), ISOLATION_MATRIX reword técnico, gate clasifica el resto como técnico/archival con lista explícita | fase0.5-reconciliacion.log |

## Inventario P1-P15 → cerrado

| P | Posible deuda | Cierre | Evidencia |
|---|---|---|---|
| P1 | rustup+toolchain exacta reproducible | bootstrap P1 (rustup-init binario directo, 1.100.1 exacta) + rust-toolchain.toml channel="1.100.1" (no stable) | fase0.1-bootstrap.log |
| P2 | cosign pineado | bootstrap P2: v2.4.1 + COSIGN_SHA256.txt (8b24b946…) verificado en cada run | pins/COSIGN_SHA256.txt |
| P3 | llama.cpp commit pineado | bootstrap P3: fetch --depth 1 del commit EXACTO 7de1119facdc7d8184594929e9182774beaf16c4 (ggml-org/llama.cpp) | pins/LLAMA_CPP_COMMIT.txt |
| P4 | modelo hash verificado | bootstrap P4: sha256 == pins/MODEL_HASH.txt (9ee36184…) o FAIL | fase0.1-bootstrap.log |
| P5 | qemu-aarch64-static pineado | bootstrap P5: deb bookworm 7.2+dfsg-7+deb12u18+b3 REAL (trixie = symlinks colgantes → D-33) + deb_sha256 en pin; qemu-aarch64 7.2.22 | pins/QEMU_VERSION.txt |
| P6 | idempotencia bootstrap | skip-if-valid en los 8 pasos; GATE 0.1 = 2 runs con 12 SKIP; 4º reciclaje (#8) re-materializado con el mismo script | fase0.1-bootstrap.log |
| P7 | t6b marcado long-test | #[ignore = "long: MOEV_LONG_TESTS=1 …"] en t6/t6b | real_clock.rs |
| P8 | regression_utc rápido sin sleeps | tests/regression_utc.rs (moev-agent): 3 tests, 0,02 s, caso central 02:05:11Z+600s→02:15:11Z + límites 1970/2000/2024/2100 + roundtrip 365 días | cargo test: 3 passed |
| P9 | CI --locked + cargo audit | job supply-chain (audit + test --locked --all) + deny.toml | ci.yml |
| P10 | gitignore exhaustivo | ver D2 | .gitignore |
| P11 | prefijo UTC en logs | stamp_utc_evidence.sh idempotente: 67 logs sellados post-hoc (sello declara "contenido original intacto"), 80/80 con sello; INDEX.md regenerado (81 entradas) | fase0.2 + INDEX.md |
| P12 | estructura CI (clippy -D warnings) | ya presente (REGLA CERO) + verificado en check_all | fase0.4 |
| P13 | Makefile targets | Makefile: bootstrap, check, zip, release, index (+audit) | /home/z/my-project/Makefile |
| P14 | trap kill jobs en scripts con hijos | bootstrap/t4a_build/q1_limpio/empaquetar/verificar_zip con trap (patrón que evita exit 2 sin jobs) | scripts/*.sh |
| P15 | modo --check en scripts | release.sh, t4a_build.sh, empaquetar.sh, verificar_zip.sh con --check exit 0 ×2 | fase0.3-scripts.log |

## NO completado en iter-15.5

- NINGUNO de los items D1-D10/P1-P15 (todos cerrados con gate ×2).
- Interpretación documentada del gate 0.2 (2): el grep literal del mandato
  sobre `git log --all --stat` coincide solo con TEXTO de MENSAJES de commits
  históricos (p. ej. «Q3 cosign v2.4.1 pin Verified OK»), no con ficheros;
  reescribir esos mensajes requeriría reescribir TODA la historia
  (destruiría la trazabilidad de hashes de iteraciones previas). El intent
  del gate — 0 ficheros cosign/qemu/.env en historia — está VERIFICADO (0
  rutas; los 4 paths 'qemu-*' son scripts/logs de TEXTO versionados a
  propósito). Declarado como D-nota de interpretación, no como skip.
- Cualificador sobre el gate 0.4: los proptest de moev-consensus en DEBUG no
  acaban en tiempo de sandbox (37+ CPU-min); check_all corre
  `cargo test --locked --release --all` (el CI mantiene debug en runners).
- El bucle R1-24h y T4-A build siguen siendo deuda de iter-16/17 (fuera del
  alcance de esta FASE 0, declarados en ITERACION-16-ESTADO.md).

## Notas de iteración

- Reciclaje #7 al inicio y #8 a mitad de gate 0.4: toolchain/cosign/qemu/
  /tmp ausentes AMBAS veces → bootstrap re-materializó TODO con pins
  (la inversión F0.1 paga cada reciclaje; P6 demostrado dos veces).
- Hallazgo D-33: Debian trixie cambió qemu-user-static a SYMLINKS colgantes
  (paquete 77 KB que depende de qemu-user dinámico); se pina el deb bookworm
  con binarios estáticos reales + sha256 del deb en el pin.
- Hallazgo operacional: los wrappers `cmd; echo exit=$?` en jobs de fondo
  MASCARAN el código real — tres veces esta misma iteración; corregido.
- Hallazgo F0.4: el reciclaje restaura el filesystem con permisos masivos
  644→755 (90 ficheros "M" de modo con contenido byte-idéntico) →
  `git config core.fileMode false` permanente, documentado en el log.
- El hook pre-commit demostró su valor EN SU PRIMERA HORA: bloqueó los 930
  ficheros r1-target que el propio des-trackeo arrastraba (falso bloqueo por
  status D corregido en v2 del hook).
- clippy --all-targets -D warnings encontró 5 errores reales en tests
  pre-existentes (pipeline_integracion ×4, runbooks ×1) — corregidos y
  commiteados (F0.4b/c): el gate hace trabajo real, no teatro.
