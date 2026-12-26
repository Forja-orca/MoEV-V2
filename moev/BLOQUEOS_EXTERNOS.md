=== BLOQUEOS EXTERNOS iter-16 2026-12-10T18:38:31Z ===
B-1: gitlab.com/qemu-project/berkeley-testfloat-3 → HTTP 403 (fetch-by-SHA Y clone completo).
  comando de desbloqueo: obtener espejo accesible que contenga e7af9751d9f9fd3b47911f51a5cfd08af256a9ab
  (p. ej. git clone de un fork con ese commit) y copiarlo a
  t4a-espressif-qemu/subprojects/berkeley-testfloat-3; después ./configure --target-list=xtensa-softmmu
  coste: ~45-60 min de make -j2 una vez desbloqueado; responsable: operador/iter-17.
  softfloat-3 SÍ se obtuvo (b64af41c) — solo testfloat está bloqueado.

=== B-2 (iter-17): CI remoto de GitHub Actions no ejecutable desde el sandbox ===
El paso de consensus ci-debug (N1.b) está en ci.yml con timeout 900 s y
verificado LOCALMENTE (exit 0, 161 s, 2 CPUs — evidence/n1-cidebug-consensus.log).
La ejecución del CI REMOTO requiere credenciales gh/token (el sandbox no
tiene ninguna) y el repo no tiene remote de GitHub. Coste: 0 (el paso ya
está en el workflow y corre en cada push); tiempo: n/a; responsable:
operador con repo remoto en GitHub (primer push ejecuta el workflow y el
log de Actions cierra la verificación N1.a). Mientras tanto: B1.1 queda
cerrado POR N1.b (perfil ci-debug medido localmente), no por N1.a.

=== B-2 cierre T3.c (iter-18): CI remoto de GitHub Actions — bloqueo externo formal ===
Intentos documentados (sin log de ejecución posible):
- T3.a gh/token: el sandbox no tiene credenciales gh ni un remote GitHub del
  repo (git remote -v vacío). Verificado iter-17/18: `gh --version` no
  existe y no hay token en el entorno (no se busca ni almacena — regla).
- T3.b act+Docker: `docker` NO existe en el sandbox (command not found,
  verificado 2026-12-11T01:16Z); `act` requiere Docker sí o sí. Descartado.
- T3.c (elegida): registro formal del bloqueo.

| columna      | valor |
|--------------|-------|
| coste        | 0 € (paso ya en ci.yml desde iter-17; corre gratis en cada push a un repo GitHub) |
| tiempo       | 5 min de operador (push al remoto + leer el run) |
| responsable  | operador de sesión con un repo GitHub remoto |

Criterio de desbloqueo exacto: push del repo a un remoto GitHub con Actions
habilitado y revisar `gh run list --workflow ci.yml` (o la URL del run) —
el paso "moev-consensus en perfil ci-debug con timeout 900 s (B1.1/N1.b)"
debe dar `exit 0` en el log de Actions. Mientras no exista ese run, lo
VERIFICADO es solo la medición local del mismo paso (exit 0, 161 s, 2 CPUs —
evidence/n1-cidebug-consensus.log, iter-17). B1.1 queda cerrado por N1.b;
N1.a queda bloqueado externamente con este registro.

Re-verificación iter-21 T4 (2026-12-12): **B2_BLOCKED** — confirmado de nuevo:
git remote -v sigue VACÍO, gh y docker no instalados, sin tokens. Registro
formal con comando/responsable/fecha en evidence/T4-b2.log. No se reintenta
(regla 5 del prompt iter-21).

=== B-3 (iter-19 T6): despliegue del portal en ZCode Sites — credenciales rechazadas ===
El portal (landing + descargas canónicas del motor) está construido, empacado y
verificado en local: `zcode-site check` → {"status":"live","httpStatus":200}
(evidence/T6-portal-deploy.log). El `zcode-site deploy` devuelve
UNAUTHENTICATED "The Sites credentials were rejected" en 3 intentos (2 en el
turno de construcción + 1 en el turno siguiente tras el re-envío del paquete
iter-18; causa probable: reciclaje del sandbox que invalidó las credenciales
de Sites). El empacado SIEMPRE funciona (7,7 MB / 7 ficheros); solo falla la
autenticación.

| columna      | valor |
|--------------|-------|
| coste        | 0 € |
| tiempo       | ~2 min (1 comando tras re-iniciar sesión) |
| responsable  | usuario: re-iniciar sesión de ZCode Sites (o abrir sesión nueva) y ejecutar node skills/site-deploy/scripts/zcode-site.mjs deploy portal/.zcode-site/stage |

Estado del stage (iter-21 T8): reconstruido COMPLETO tras el reciclaje #14 (que borró el
andamiaje): start.sh + static-server.mjs (templates static del skill) + dist/ con index.html
(filas iter-21 ✅ 97dd5bbe… / iter-20 ✅ 8e88b078… / iter-19 v4.1 d3585b17 / iter-18 ✅) y los
4 paquetes con sus sidecars (~16 MB). `zcode-site check` → {"status":"live","httpStatus":200}.
Si un reciclaje lo borra de nuevo: copiar los 2 templates del skill a la raíz del stage + los
4 .tar.gz/.sha256 + index.html a dist/ y re-ejecutar check (2 min).

Mientras tanto: NO existe URL pública, por eso bootstrap.sh lleva CANONICAL_BASE
vacía más resolución MOEV_PORTAL_URL / PORTAL_URL (P-R). En cuanto el despliegue
ocurra, la URL se anota en la constante CANONICAL_BASE de bootstrap.sh, en el
fichero download/moev/PORTAL_URL y se regenera el paquete canónico siguiente.

=== B-4 (iter-20 T4): Ternary-Bonsai-2-9B Q2_0 no descargable en el sandbox — RAM insuficiente ===
Regla del prompt iter-20 (T4): antes de descargar 2,56 GB, ejecutar df -h y free -h; si hay menos de
4 GB de disco libre o menos de 6 GB de RAM, NO descargar y documentar B-4. Medido (evidence/
T4-bonsai-carga.log): df -h → 7,9 G libres (cumple); free -h → 3,9 Gi total / 3,2 Gi available
(< 6 GB) → NO se descarga; resultado BONSAI_LOAD_SKIP. El perfil standard queda PREPARADO para
hardware real: pin oficial tomado del SHA256SUMS del propio repo HF (API consultada 2026-12-12):
  1f884aa56aacd2bbbb2e4b7abaead2b1102b74a9c75a23fc33dab916813a384d  Ternary-Bonsai-2-9B-Q2_0.gguf
  (2.556.640.128 B = 2,56 GB; repo prism-ml/Ternary-Bonsai-2-9B-gguf, base Qwen/Qwen3.5-9B).
T5 (bit a bit con Bonsai): N/A hasta que B-4 se levante. bootstrap.sh --model standard verifica
RAM/disco ANTES de descargar y --dry-run muestra el plan sin tocar la red.

| columna      | valor |
|--------------|-------|
| coste        | 2,56 GB disco + ~6 GB RAM en el nodo que lo ejecute (portátil 4-8 GB; descarga HF pública) |
| tiempo       | descarga ~5-15 min en banda ancha; carga en llama.cpp ~1-2 min; forward pass de prueba ~1 min |
| responsable  | primer operador con nodo real de 4-8 GB RAM: bash bootstrap.sh --model standard (el paquete v5 lleva el perfil, el pin sha256 oficial y la guía) |

=== B-5 (iter-21 T1): determinismo cross-hardware de la CAPA FFI/Qwen — sin cross-toolchain aarch64 ===
T1 de iter-21 verificó CROSS_HW_PASS para la capa CORE (x86_64 nativo == aarch64-QEMU,
4 receipts idénticos byte a byte — evidence/T1-cross-hardware.log) con rustup target
aarch64-unknown-linux-musl self-contained (rust-lld) + qemu-aarch64 10.0.13 obtenido por
`apt-get download qemu-user` + dpkg -x (patrón libslirp, sin instalación system-wide). La CAPA
FFI/Qwen (mismo GGUF con llama.cpp en ambas arquitecturas) exige cross-compilar llama.cpp para
aarch64: gcc-aarch64-linux-gnu + binutils-aarch64-linux-gnu + libc6-dev-arm64-cross
(apt-get install --download-only + dpkg -x a un prefijo) + rebuild del pin 7de1119 (~15 min) +
enlace del test FFI con --target aarch64-unknown-linux-gnu + sysroot para qemu -L. El sandbox
(2 vCPU, ~3,9 GB disco libre, sin root) no puede con la cascada de debs + rebuild. El
determinismo matemático YA está probado en la capa core y el patrón de receipt (ADR-014) es el
mismo para ambas capas — el bug del reloj de pared corregido afectaba TAMBIÉN a la FFI.
| coste | ~30 min de compilación cruzada en un x86_64 con ~6 GB disco libre (o cualquier máquina arm64 real: cargo test directo) |
| tiempo | 30-45 min (debs + llama cross-build + cargo test FFI bajo qemu -L) |
| responsable | primer operador con cross-gcc aarch64 o hardware arm64 (el script scripts/run-cross-hardware.sh es la plantilla) |

=== B-6 (iter-21 T3): pin del perfil high INCOMPLETO — el repo fuente solo publicó la parte 1 de 2 ===
El repo PÚBLICO ISTA-DASLab/Qwen4-35B-A3B-GSQ-RCO-GGUF (API HF 200) publica
Qwen4-35B-A3B-GSQ-RCO-IQ2_S en DOS partes pero SOLO la -00001-of-00002 existe: la
-00002-of-00002 devuelve 404 (verificado 2026-12-12 con GET range 0-0). Parte 1 pineada por
metadatos LFS de la API (autoritativos):
  d7d93422aa6c6dc9b98aec2e641f4d623c01345e51a7252056694c794e09af11  (13.386.391.840 B ≈ 13,4 GB)
Sin la parte 2, un GGUF particionado NO es utilizable → PIN_PENDING (regla 4 del prompt: sin
checksum público COMPLETO es PENDIENTE_VERIFICAR, no "pin"). El repo tampoco trae SHA256SUMS.
Desbloqueos posibles (cualquiera):
  a) el autor completa la parte 2 → sha256sum de AMBAS partes → pinear en bootstrap.sh --model high;
  b) operador con HF_TOKEN revisa los mirrors gated (bartowski/mradermacher → 401 anónimo):
     HF_TOKEN=… huggingface-cli download bartowski/Qwen_Qwen4-35B-A3B-GGUF --include "*IQ2_S*";
  c) convertir los safetensors oficiales (Qwen/Qwen4-35B-A3B, API 200) con convert_hf_to_gguf.py
     en un nodo con RAM suficiente → pinear el resultado con la receta habitual.
| coste | 0 € (modelo apache-2.0) |
| tiempo | a) 0 min cuando exista la parte 2; c) ~1-2 h de conversión en hardware real |
| responsable | operador con HF_TOKEN (b) o con nodo de conversión (c); bootstrap.sh --model high ya trae el guard PENDIENTE_VERIFICAR que NO descarga nada sin sha completo (probado en iter-20 T6) |

=== B-6 actualización iter-83: la tabla n-gram es el fichero 2/2 compartido; Q3_K_XL+ngram medido ===
El README público de ISTA-DASLab/Qwen4-35B-A3B-GSQ-RCO-GGUF aclara que la «parte 2»
es la tabla n-gram compartida por todos los builds, servida como `ngram/…-ngram-Q8_0.gguf`
(21 760 487 616 B) y `--ple` la carga directamente. Con `Q3_K_XL-00001-of-00002.gguf`
(18 772 705 568 B) + esa tabla se midió Qwen4 real en `iter-82` (24 GiB TTFT 2 943,7 ms;
12 GiB con `n_cpu_moe=17` 28 643,4 ms; `evidence/iter82-qwen4-real.log`) y se calibró el
perfil `qwen4_iter82` en `iter-83` (2 944 / 28 644 ms predichos).
**B-6 sigue PIN_PENDING solo para el perfil `IQ2_S` de `bootstrap.sh --model high`**: su
parte 2/2 específica no está publicada y no hay sha256 público completo; no se descarga
nada sin pin. La ruta medida es Q3_K_XL + tabla n-gram, no IQ2_S.

=== B-2 cierre FINAL (iter-22): sin credenciales de ningún remote — instrucción ejecutable ===
Estado re-verificado iter-22: git remote -v VACÍO; sin gh, sin docker, sin
tokens (no se buscan — regla). El sandbox NO puede crear repos ni pushear
(ningún servicio acepta push anónimo). Vía de cierre más barata (T3.a del
prompt, Codeberg: gratis, sin tarjeta, sin evasión de ToS):

  # operador (una vez):
  1. crear cuenta en https://codeberg.org y un repo vacío `moev`
  2. git remote add origin https://codeberg.org/<usuario>/moev.git
  3. git push -u origin main
  4. Codeberg Actions (Woodpecker) lee .github/ci.yml tras activarlo en
     Settings → checar el primer run verde del paso "moev-consensus en
     perfil ci-debug con timeout 900 s"

| columna      | valor |
|--------------|-------|
| coste        | 0 € |
| tiempo       | ~10 min de operador (cuenta + push) |
| responsable  | usuario con cuenta Codeberg (o GitHub — el ci.yml ya está en el árbol) |

Mientras no exista ese run: lo VERIFICADO sigue siendo la medición local del
paso (exit 0, 161 s, evidence/n1-cidebug-consensus.log). B2_BLOCKED_FINAL.

=== B-4 actualización iter-22 (T2): el gate del bonsai ya está CABLEADO al motor (ISS-6 cerrado) ===
RAM medida en el sandbox (iter-22): 2,2–2,9 GB disponibles (< 6 GB) → el modelo de producción no se descargó en ese sandbox.
Lo que CAMBIÓ: el comité del perfil standard ya NO es SKIP intencional —
moev-ffi lleva `BonsaiModel` (feature `bonsai`, pin upstream 7de1119…,
dominio moev-bonsai-state-v1, guard de RAM) y real-hardware.sh paso 3
ejecuta el comité del bonsai con BONSAI_FFI_STANDARD_PASS (o SKIP B-4
limpio). La RUTA FFI está verificada bit a bit con el proxy
(evidence/T2-iss6-bonsai.log: BONSAI_FFI_COMPILED + BONSAI_FFI_TEST_PASS,
12/12 receipts). Desbloqueo (portátil ≥6 GB RAM):

  bash bootstrap.sh --model standard          # descarga el pin 1f884aa5… (2,56 GB)
  bash tests/acceptance/real-hardware.sh --model standard

| columna      | valor |
|--------------|-------|
| coste        | 0 € · 2,56 GB de disco + ~6 GB RAM en el nodo |
| tiempo       | descarga ~5-15 min; acceptance completo ~10 min |
| responsable  | primer operador con portátil ≥6 GB RAM |

=== B-4 actualización iter-84: Bonsai Q2_0 medido en CPU real (cierre PARCIAL) ===
En este host real (no el sandbox): 2× Xeon E5-2680 v4, 223,9 GiB RAM,
llama.cpp avx2 2.89.0 (LM Studio, `-ngl 0`) se descargaron **2.556.640.128 B**
con sha256 **1f884aa56aacd2bbbb2e4b7abaead2b1102b74a9c75a23fc33dab916813a384d**
(coincide con el pin de bootstrap) y se midió el modelo
(`evidence/iter84-bonsai-standard.log`): decode 1,94 / ~3,4 / 5,0–5,6 tok/s y
prefill 2,25 / 4,2–4,6 / 8,2–9,2 tok/s con 2 / 4 / 8 hilos (`-c 2048/4096`);
working set 2 680–3 048 MiB; carga 4,6–4,7 s; chat corto real correcto con
`enable_thinking=false` (TTFT 2,82 s, 31 tok en 5,42 s). La referencia ~6 tok/s
solo se acerca con 8 hilos. **Sigue abierto** probar en un portátil real de
4-6 GB RAM y ejecutar el gate FFI `BONSAI_FFI_STANDARD_PASS` con el build-static
Linux del pin (no ejecutado en este host Windows), y actualizar la evidencia
`T2-iss6-bonsai.log` con el modelo real. No se afirma que 4 GB basten.
También se corrigió el guard de disco de `bootstrap.sh`: `standard` exige ahora
≥8 GB libres en caché y repo y enlaza por hardlink (el umbral 4 GB anterior no
cubría 2,56 GB de caché + 2,56 GB de copia = 5,11 GB).

=== T4-A (iter-22 T4): bloqueo DEFINITIVO del sandbox — desbloqueo exacto de 5 pasos ===
Causa exacta: la toolchain Rust Xtensa NO existe en el sandbox reciclado
(~/.rustup/toolchains solo 1.100.1 + nightly; espup nunca instalado — D-41,
iter-18) y las versiones de esp-hal/esp-wifi del firmware son PLACEHOLDER a
emparejar al desbloquear (README §2). Lo PREPARADO y verificado: transporte
UART del firmware (hal_uart, feature default) + puente host
scripts/t4a-qemu-host.py con paridad de protocolo verificada (dorado blake3
byte-a-byte, framing, codec, coreografía de tramo, attestation recompute,
mutación detectada: 6/6 — evidence/T4-esp32-uart.log) +
scripts/patch_flash_rev.py verificado con buffer sintético. Comandos
completos (espup → build → flash-img → patch → QEMU/placa): ver la sección
[4] de evidence/T4-esp32-uart.log. ESP32_8_8_PASS requiere esos pasos en un
nodo con espup (~20 min) o una placa ESP32 (/dev/ttyUSB0).

=== B-5 actualización iter-22 (T3): EJECUTADO Y MEDIDO — FFI_CROSS_FAIL con causa exacta ===
La asunción de iter-21 ("el sandbox no puede con la cascada de debs + rebuild")
era FALSA: apt-get download (22 debs, 122 MB) + dpkg -x sin root + cross-gcc
14.2 + relativización de linker scripts + llama.cpp aarch64 estático
(GGML_NATIVE=OFF, CPU_AARCH64=ON, OPENMP=OFF) + cargo --target
aarch64-unknown-linux-gnu + qemu-aarch64 10.0.13 — TODO ejecutado en el
sandbox (receta reproducible: scripts/b5-ffi-cross-recipe.sh, ~35 min).

Resultado medido (evidence/T3-ffi-cross.log):
- BIT_A_BIT_PASS intra-máquina en AMBAS arquitecturas (x86_64 y aarch64-QEMU,
  INTEGRATION_OK ×2): el contrato de determinismo de operador SE CUMPLE.
- CROSS_DIGEST ENTRE arqs: DIFIERE (x86_64 bbee3117… vs aarch64 c242ebc4…).
- Primer divergente: receipt 000, campo out_root (+8): session/prev/in_root
  idénticos; out_root = blake3(logits f32 LE) → los LOGITS difieren por
  kernels CPU ggml por-arquitectura (AVX2/FMA vs NEON, orden de acumulación).
- Veredicto: **FFI_CROSS_FAIL (medido)** — el hash 74312d71… (invariante de
  iter-21) se conserva como prefix de sesión, no como digest cross-arch.

Desbloqueos (elección de diseño, en orden de coste):
  a) kernels idénticos: rebuild de llama.cpp en AMBAS arqs con
     -DGGML_NATIVE=OFF -DGGML_CPU_AARCH64=OFF
     -DCMAKE_C_FLAGS="-ffp-contract=off -fno-fast-math"
     -DCMAKE_CXX_FLAGS="-ffp-contract=off -fno-fast-math" → evaluación IEEE
     secuencial; re-ejecutar la receta y comparar digests (hipótesis NO
     ejecutada aún; ~35 min);
  b) tolerancia declarada: raíces Int8 de los logits en el límite FFI
     (ADR-014 regla 1 aplicada a canonical_state) — absorbe divergencias de
     ulp; advertencia: P≈6e-7 de cruce de frontera por logit (~0,7 esperados
     en 1,2M logits) → no garantiza 100% sin además (a);
  c) aceptar intra-máquina como contrato de flota heterogénea + attestation
     del perfil de hardware del nodo en el receipt (diseño, no código).
| columna      | valor |
|--------------|-------|
| coste        | 0 € (receta ya en el árbol) |
| tiempo       | ~35 min por intento de (a); (b) ~1-2 h de código + rerun |
| responsable  | próximo operador con el sandbox/la receta (script listo) |

=== B-6 actualización iter-22 (T6.c): comando EXACTO de conversión propia (alternativa sin parte 2) ===
Si el autor no publica la parte 2 del IQ2_S y no hay HF_TOKEN para los
mirrors, el desbloqueo AUTÓNOMO es convertir los safetensors OFICIALES
(apache-2.0, API 200 verificado iter-21) con el pin upstream del árbol:

  # nodo con ~80 GB disco y RAM ≥32 GB (mapa de tensores streaming):
  git -C /tmp/kv/moev-cache/llama.cpp checkout 7de1119        # pin P3
  pip install -r /tmp/kv/moev-cache/llama.cpp/requirements.txt
  huggingface-cli download Qwen/Qwen4-35B-A3B --local-dir /tmp/qwen4-base/
  python3 /tmp/kv/moev-cache/llama.cpp/convert_hf_to_gguf.py /tmp/qwen4-base/ \
      --outfile /tmp/qwen4-35b-a3b-f16.gguf --outtype f16
  /tmp/kv/moev-cache/llama.cpp/build/bin/llama-quantize \
      /tmp/qwen4-35b-a3b-f16.gguf Ternary-Qwen4-35B-IQ2_S.gguf IQ2_S
  sha256sum Ternary-Qwen4-35B-IQ2_S.gguf   # → pinear en bootstrap.sh --model high

Nota GSQ-RCO: el IQ2_S "GSQ-RCO" del repo ISTA-DASLab usa una receta propia
del autor (rotación Hadamard previa); la conversión upstream produce un
IQ2_S ESTÁNDAR (sin esa rotación): los números no serán idénticos a los del
repo — se pinea el sha256 del RESULTADO propio (regla 4: checksum completo
medido = pin válido).
| columna      | valor |
|--------------|-------|
| coste        | 0 € (modelo apache-2.0) · ~80 GB disco temporal + 14 GB finales |
| tiempo       | descarga ~20-60 min · conversión f16 ~1-2 h · cuantización ~30-60 min |
| responsable  | operador con nodo de conversión (el high NO corre en el sandbox — B-4/PENDIENTE) |

=== BLOQUEOS iter-23 (2026-12-12): estado tras ADR-015 — todo con comando exacto ===
| ID    | Estado iter-23 | Acción restante (comando exacto) | Responsable |
|-------|----------------|----------------------------------|-------------|
| B-2   | B2_BLOCKED_FINAL (bloqueo de IDENTIDAD: registro web con email+captcha; red OK: codeberg HTTP 200 + ls-remote) | crear cuenta+repo en codeberg.org → `git remote add origin https://codeberg.org/<USUARIO>/moev.git && git push -u origin main` → habilitar Actions (Forgejo acepta .github/workflows/ci.yml sin cambios; Woodpecker requiere .woodpecker.yml — adaptación mecánica documentada) → criterio: primer run con exit 0 del paso consensus ci-debug. Ver evidence/T3-b2-codeberg.log | usuario (~10 min) |
| B-3   | B3_PREPARADO (stage live HTTP 200 con iter-18..22 + fila iter-22; NO se reintenta en sandbox — regla) | re-login de ZCode Sites → `node skills/site-deploy/scripts/zcode-site.mjs deploy portal/.zcode-site/stage` → anotar URL pública en bootstrap.sh (CANONICAL_BASE/PORTAL_URL). Ver evidence/T4-b3-preparado.log | usuario (~2 min tras re-login) |
| B-4   | B4_PREPARADO (gate del bonsai cableado en el motor desde iter-22; pin 1f884aa5 en bootstrap; guard RAM verificado; RAM sandbox 2,2-2,9 GB < 6 GB) | `bash bootstrap.sh --model standard && bash tests/acceptance/real-hardware.sh --model standard` → BONSAI_FFI_STANDARD_PASS cierra ISS-6 en producción. Ver evidence/T5-b4-preparado.log | primer operador ≥6 GB RAM (~15 min) |
| B-5   | RESUELTO POR DECISIÓN (ADR-015): FFI_CROSS_FAIL_STILL medido en T1 iter-23 (kernels deterministas insuficientes, 5,5×, libm descartada por micro-test); contrato intra-máquina primario. Ya no es bloqueo de EJECUCIÓN | solo si alguien quisiera continuar (a): bisect por capa con instrumentación ggml (dump logits por capa) bajo ambas arqs — receta base scripts/b5a-rebuild-determinista.sh + scripts/b5-ffi-cross-recipe.sh | opcional (fuera del cierre) |
| T4-A  | T4A_PREPARADO (transporte UART + puente host 6/6 + patch verificado; sin toolchain xtensa en sandbox — D-41) | los 5 comandos exactos de evidence/T6-t4a-preparado.log (espup → build → save-image → patch → t4a-qemu-host.py --qemu; o placa /dev/ttyUSB0) → ESP32_8_8_PASS desde el paso 5 | primer operador con espup (~20 min) o placa |
| B-6   | PIN_PENDING solo para IQ2_S (su parte 2 sigue ausente); la tabla n-gram Q8_0 es el 2/2 compartido y Q3_K_XL+ngram ya se midió (`iter-82`/`iter-83`) | opciones a/b/c de la sección iter-22 (autor sube parte 2 IQ2_S / HF_TOKEN mirrors / convert_hf_to_gguf.py + llama-quantize IQ2_S) | operador con HF_TOKEN o nodo de conversión |

=== BLOQUEOS iter-24 (2026-12-12): v1.5 federada (ADR-018) y v2 — con comando exacto ===

=== B-7 (iter-24): implementar la v1.5 federada — handoff inter-cluster según HANDOFF_CONTRACT.md ===
Lo que EXISTE (verificado iter-24): el contrato formal HANDOFF_CONTRACT_v1
(16 secciones), el layout binario del HandoffAnchor de 256 B con ejemplo
verificado en sandbox (scripts/handoff_anchor_example.py →
ANCHOR_EXAMPLE_PASS 9/9, firma con pubkey, determinismo ×2,
anchor_id 07dfa0c0…), el directorio con mensajes y PoW de cluster (§15),
el versionado (§14), el contrato de determinismo por cluster (§16), la
seguridad de los 6 ataques (docs/HANDOFF_SECURITY.md) y el modelo de
escala (scripts/scaling_model.py → docs/SCALING_LIMITS.md).
Lo que NO existe: el códec Rust del anchor, los 7 mensajes, el gateway de
handoff y el directorio como servicio. Verificar el handoff entre clusters
reales NO es simulable en sandbox: requiere 2–3 clusters reales.

| columna     | valor |
|-------------|-------|
| coste       | 0 € (todo el árbol está en el paquete canónico v9) |
| tiempo      | 2–3 iteraciones (1ª: códec + test del layout contra el oráculo Python; 2ª: mensajes moev-net + gateway; 3ª: directorio + acceptance de 2–3 clusters) |
| responsable | operador con hardware (2–3 máquinas/nodos con el pin tiny) |

Comando de desbloqueo exacto (secuencia, cada paso con gate):
  # 1ª iteración — códec del anchor (moev-core, citando HANDOFF_CONTRACT.md §13):
  #   ReceiptAnchor::encode/decode con la MISMA convención de receipt.rs
  #   (cuerpo 192 B offsets fijos LE + Ed25519 64 B) y test que compara el
  #   anchor_id contra el oráculo:
  python3 download/moev/scripts/handoff_anchor_example.py   # anchor_id esperado 07dfa0c0…
  cargo test -p moev-core anchor_layout -- --nocapture       # BIT_A_BIT contra el oráculo
  # 2ª iteración — mensajes (moev-net) + gateway por configuración (§12):
  #   CapacityQuery/CapacityOffer/HandoffRequest/HandoffOffer/HandoffAccept/
  #   HandoffReceiptBundle/HandoffSettle con firmas de cluster y timeouts de §4
  # 3ª iteración — directorio (§15) + acceptance:
  bash download/moev/tests/acceptance/real-hardware.sh --model tiny   # base v1
  #   + nuevo paso HANDOFF_2CLUSTERS_PASS (desvío real de 1 sesión con anchor
  #   en el ledger de A y AC verificando offline)

=== B-8 (iter-24): v2 — CU global, directorios regionales, colocación (fuera de scope de v1) ===
CU global, ledger global (o jerárquico), directorios regionales y políticas
de colocación: NO diseñado en detalle y NO implementado. La frontera está
documentada en ADR-018 (alternativas descartadas) y ADR-017 (rango v2).
Verificarlo requiere 10.000+ nodos reales (no simulable: el modelo de
escala documenta POR QUÉ el ledger global de red única entra en sharding a
N≈4.521 y por qué la federación lo evita — scripts/scaling_model.py R3).

| columna     | valor |
|-------------|-------|
| coste       | n/a (fuera de scope de v1; requiere infraestructura de 10.000+ nodos) |
| tiempo      | n/a |
| responsable | no asignado — se activa SOLO si v1.5 (B-7) está verificada y la demanda real la justifica |

=== Revisión de B-1..B-6 y T4-A con su estado REAL tras iter-23 (iter-24) ===
| ID | Estado real tras iter-23 | Cambio en iter-24 |
|----|--------------------------|-------------------|
| B-1 | testfloat sigue sin espejo accesible (sin reintento: la attestation T4-A pasó a la ruta UART/QEMU) | sin cambio |
| B-2 | B2_BLOCKED_FINAL (bloqueo de IDENTIDAD: registro web; red OK: codeberg HTTP 200 + ls-remote) | sin cambio; sigue a un comando de usuario |
| B-3 | B3_PREPARADO (stage live HTTP 200 con filas iter-18..23; deploy público a un comando tras re-login) | sin cambio |
| B-4 | PARCIAL iter-84: Bonsai medido en CPU real (1,9–5,6 tok/s según hilos, WS 2,68–3,05 GiB); falta 4-6 GB real y gate FFI standard | ver actualización iter-84 |
| B-5 | RESUELTO POR DECISIÓN (ADR-015: contrato intra-máquina primario; FFI_CROSS_FAIL_STILL medido en iter-23 T1) | sin cambio — el contrato de determinismo por cluster (HANDOFF_CONTRACT §16) lo HEREDA como propiedad pública de cada cluster |
| T4-A | T4A_PREPARADO (UART + puente host 6/6; 5 comandos exactos en evidence/T6-t4a-preparado.log) | sin cambio |
| B-6 | PIN_PENDING solo IQ2_S (parte 2 específica ausente); tabla ngram 2/2 compartida y Q3_K_XL+ngram medido en `iter-82` | ver actualización iter-83 |

=== ESTADOS iter-25 (2026-12-12): actualización tras prototipo in-process ===

B-7 (v1.5 federada) — ACTUALIZADO a MITAD 1 VERIFICADA:
  * mitad 1 (el PROTOCOLO): VERIFICADA in-process en iter-25 T1 — los 7
    mensajes con firmas en cada frontera, códec ReceiptAnchor §13 en Rust
    bit a bit con el oráculo Python (07dfa0c0…), receipts reales 193 B del
    comité de B, verificación §9.1-4 por A, settle firmado, fraude
    rechazado. evidence/T1-handoff-in-process.log. Quedan como código del
    árbol: crates/moev-core/tests/handoff_in_process.rs (oráculo y protocolo).
  * mitad 2 (REALIDAD): PENDIENTE — Qwen 0.5B real en el tramo desviado,
    transporte TCP real (moev-net) entre clusters, y 2–3 clusters en
    MÁQUINAS DISTINTAS con el acceptance HANDOFF_2CLUSTERS_PASS. El
    desbloqueo de 3 pasos de iter-24 sigue vigente (el paso 1 del códec ya
    está hecho: el test iter-25 ES el códec + test del layout).
  | coste | 0 € · tiempo | 1–2 iteraciones (queda la mitad 2) · responsable | operador con hardware (2–3 máquinas con el pin tiny) |

B-2 (CI remoto) — B2_BLOCKED_FINAL re-confirmado con 5 intentos concretos
  (iter-25 T3): red/API OK (Forgejo 17.0.0), API 401 "token is required",
  registro web-only (404 en sign-up API), tea 0.16.0 instalado y funcional
  pero exige token de cuenta existente. Bloqueo de IDENTIDAD. Desbloqueo:
  pasos 1-5 de iter-23 + paso 6b de iter-25 (.forgejo/workflows/ci.yml o
  Woodpecker). evidence/T3-b2-codeberg.log.

B-5(a) — RESUELTO_MEDIDO (cerrado): ejecutado en iter-23 T1 con resultado
  medido (FFI_CROSS_FAIL_STILL: x86_64 46f5150a… vs aarch64 66ef6d91…;
  BIT_A_BIT_PASS intra ×2 con Qwen REAL; coste 5,5×) y decisión ADR-015
  (intra-máquina primario; Int8 en el límite condicionada). No queda
  bloqueo abierto: el estado es "resuelto por medición y decisión".
  evidence/T4-b5a-estado.log.

B-8 (v2) — sin cambio (fuera de scope de v1; requiere 10.000+ nodos reales).

=== ESTADOS iter-26 (2026-12-12/13): handoff TCP real, federated funcional, ISS-5 ===

B-7 (v1.5 federada) — ACTUALIZADO: mitad 2 VERIFICADA EN LOCALHOST:
  * iter-26 T3: HANDOFF_2CLUSTERS_PASS_TINY — los 7 mensajes del contrato
    entre DOS PROCESOS reales sobre TCP (frame.rs varint+protobuf): directorio
    estático §15, cluster B ejecutor (pin 9ee36184…), gateway A con policy
    0.0; bundle MHVB verificado OFFLINE por el verificador Python (T2,
    cross-lenguaje, anchor_id 702d04c5… idéntico en ledger de A = bundle =
    verificador). Aceptación reproducible: bash tests/acceptance/
    handoff-2clusters.sh. 4 bugs de wire corregidos y documentados (flush
    de BufWriter, self-offer del directorio, orden MHQY→MHRQ, offset del eco).
  * LO QUE SIGUE ABIERTO (bloqueo de HARDWARE, sin cambio de coste):
    Qwen 0.5B REAL emitindo los receipts del tramo (rebuild P3 del FFI en
    el proceso B) y 2-3 clusters en MÁQUINAS FÍSICAS DISTINTAS — el
    HANDOFF_2CLUSTERS_PASS (sin _TINY) y la aceptación completa quedan
    condicionados a hardware; desbloqueo de 3 pasos de iter-24 vigente.
  | coste | 0 € · tiempo | 1 iteración de integración con hardware · responsable | operador con 2-3 máquinas con el pin tiny |

--role federated — YA NO ES STUB (iter-26 T4): P-f construye moev-handoff y
  arranca el DIRECTORIO como daemon real (nohup + .moev-directorio.pid,
  puerto 9150); scripts/moev status sondea el puerto y muestra
  directory=listening (PID, peers) + el comando exacto del gateway por
  sesión. Run completo de bootstrap --role federated --peers: exit 0 con
  log (evidence/T4-federated-bootstrap.log). Multietapa (nodo se une sin
  cambiar código, §12) y CLUSTER_REGISTER dinámico: con B-7 hardware.

ISS-5 — CERRADO (iter-26 T5): block-sync en la máquina de estados
  (insert_block_from_peer con QC encadenado validado) + test de replay del
  caso mínimo de Q6 (ISS5_CLOSED, evidence/T5-iss5.log). Transporte del
  sync entre réplicas: con B-7 hardware (el entry point ya existe).

B-2 — SIN CAMBIO (B2_BLOCKED_FINAL, identidad; no se reintenta — 7 pasos
  exactos del desbloqueo en evidence/T3-b2-codeberg.log iter-25).
B-8 — SIN CAMBIO (fuera de scope de v1).

=== ESTADOS iter-27 (2026-12-13): suite post-ISS-5, seguridad por escala, economía ===

B-7 (v1.5 federada) — REFINADO (sin cambio de fondo): mitad 2 TCP localhost
  VERIFICADA (iter-26 T3: HANDOFF_2CLUSTERS_PASS_TINY, 3 PROCESOS reales,
  bundle verificado offline por el verificador Python). LO PENDIENTE ES
  FÍSICO: Qwen real en el proceso B (rebuild P3 del FFI) y 2-3 MÁQUINAS
  FÍSICAS DISTINTAS — ver B-9.

B-9 (NUEVO iter-27): verificación FÍSICA restante de v1.5 —
  (a) handoff entre MÁQUINAS FÍSICAS distintas (HANDOFF_2CLUSTERS_PASS sin
      _TINY: Qwen real + TCP entre hosts);
  (b) 264K de contexto end-to-end (PREFILL_LIMITS §5: los totales son
      constantes declaradas; medir KV real + TTFT exige hardware);
  (c) implementación del cap por ASN y réplicas 2/3 del directorio (§15
      iter-27: normativo, el prototipo TCP aún no lo aplica).
  | coste | 0 € · tiempo | 1-2 iteraciones con hardware · responsable | operador con 2-3 máquinas (pin tiny 9ee36184… ya en el paquete) |
  comando exacto de partida: bash tests/acceptance/handoff-2clusters.sh
  (localhost hoy; los endpoints del fichero de peers cambian a IPs de las
  máquinas reales — el resto del flujo NO cambia).

B-2 — SIN CAMBIO (B2_BLOCKED_FINAL, identidad; no se reintenta).
B-3 — SIN CAMBIO (deploy: zcode sites deploy — comando vigente iter-25).
B-5(a) — RESUELTO_MEDIDO (sin cambio). B-8 — SIN CAMBIO.

ISS-5 — CERRADO (verificado: ISSUES.md §ISS-5 con cabecera de cierre
  iter-26 T5 + test iss5_block_sync en la suite completa de iter-27 T0 —
  0 failed en release y ci-debug).


B-10 (NUEVO iter-31): permiso de ESCRITURA del App GitHub sobre
  Forja-orca/MoEV — la API devuelve `403 Resource not accessible by
  integration` al crear trees/commits (el App no tiene el repo en su
  scope). Lectura anónima y autenticada OK. Desbloqueo (elige uno):
  (a) Settings → Applications → la integración GitHub del agente →
      Repository access → añadir Forja-orca/MoEV (los repos de org pueden
      requerir aprobación del admin);
  (b) push manual desde cualquier máquina con credenciales propias:
      git clone download/moev-historia-completa.bundle && git push --force origin main
  | coste | 0 € · tiempo | 2 min · responsable | operador |
  NO se reintenta por API con los mismos parámetros (mandato iter-31).

=== ESTADOS iter-97b (2026-12-26): diagnóstico real en Colab Tesla T4 (9m 52s) ===

B-4 y iter-58c (`t4-pair`) — SIGUEN ABIERTOS (no cerrados en `iter-97b`):
  En Google Colab Pro `Tesla T4` (`evidence/iter97b-colab-t4-b2-b3.log`,
  SHA-256 `652b3cf6b27ac010346865df9963ef19322d2fa9ec65bbec6b30b0164ce94295`),
  los 3 GGUF descargaron con SHA-256 pineados exactos (`olmoe` `8c310f14...`,
  `qwen2.5` `9ee36184...`, `Ternary-Bonsai-2-9B-Q2_0` `1f884aa5...`), pero
  `cmake` sobre `llama.cpp` `7de1119fa` falló con `RC=2` por exigir `rdmacm`
  con `-DGGML_RPC=ON` (`ggml/src/ggml-rpc/CMakeLists.txt:48`). Ambos tests se
  saltaron limpiamente. Para el próximo intento corto (~8 min): pasar
  `-DGGML_RPC=OFF` (no lo necesita `moev-ffi`) y esperar HTTP `200` en
  `llama-server /health` antes de lanzar `soak_cluster.py`.
