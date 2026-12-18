# RELEASE_NOTES — MoEV 0.3.4 (iter-15.5 FASE 0 + iter-16) — SOLO LO VERIFICADO

Fecha: 2026-12-10. Regla de este documento: cada afirmación lleva link al
log que la demuestra; lo que no tiene log NO se afirma. MoEV es un motor de
inference distribuido con consenso HotStuff BFT (n=3f+1, quórum 2f+1),
admision PoW + diversidad ASN en la DHT, receipts SHA256 encadenados con
ancla firmada, robot de operación MAPE-K y perfil de release reproducible.

## Qué está VERIFICADO en 0.3.3-fase0 + 0.3.4 (con log)

| Afirmación | Log (evidence/) |
|---|---|
| FASE 0 completa: bootstrap reproducible idempotente (P1-P6, 4 pins con sha256), higiene git (82 MB → 2,8 MB), hook pre-commit con allowlist probado ×2, scripts endurecidos (--check ×4), regression_utc <1s (3 tests), check_all VERDE ×3, reconciliación de evidencia — los 5 gates verdes DOS VECES SEGUIDAS | fase0.1…fase0.5-*.log |
| Bandera B1.2: el zip curado contiene 135 entradas de evidence/, 18 de docs/, 127 de crates/ | b1-amarillas-iter16.log |
| Bandera B1.3: el bundle cubre 51/52 commits desde el Initial commit; la historia pre-iter-15 fue reescrita (D-34) — punto de partida nuevo | b1-amarillas-iter16.log |
| Bandera B1.4: allowlist del hook (*.bundle, *.cdx.json, *release/*.so) — el test atravesó lo permitido y bloqueó un 2 MB sin allowlist | b1-amarillas-iter16.log |
| Bandera B1.5/B1.6: R-28 (EOL del pin qemu bookworm) en RIESGOS.md; D-33/D-34/D-35 en DECISIONES.md | RIESGOS.md + DECISIONES.md |
| **Q1 32K q8_0 LIMPIO COMPLETO**: prefill 121,13 ms/token (8,26 tok/s, 32.650 tokens), eval 302,55 ms/token ×16, RSS pico 909 MB (<2 GB); −11,6 % vs 137,07 ms/tok bajo contención → claim actualizado; print_timing verbatim en el log | q1-32k-limpio.log |
| **Q7 gate RSS ejecutado contra el dato REAL de Q1**: límite 2048 MB → PASS exit 0; límite artificial 500 MB → FAIL exit 1 (el gate dispara) | q7-rss-gate.log |
| Canonicidad Q5 CONTRASTADA esta iteración: Q5_RECEIPT_FINAL=e0c7131d… idéntico en las tres cadenas del log | q5-canonicidad.log |

## Qué está VERIFICADO en 0.3.2 (con log)

| Afirmación | Log (evidence/) |
|---|---|
| Historial git purgado: `.git` 312 MB → 2,7 MB; 0 commits tocan artefactos grandes o credenciales; bundle completo `moev-completo.bundle` 2,4 MB con clone test 29/29 commits + 375/375 ficheros idénticos | tarea0-git-fix.log |
| Fix del formateador UTC de T6 (bug días/1000 → fechas 1970) + re-calificación con 10 min de reloj REAL: 600,02 s, 120/120 eventos, 0 acciones, 0 FP, fechas `2026-12-10T02:05:11Z → 02:15:11Z`, elapsed monotónico | robot-observe-10min-fixutc.log |
| Canonicidad de receipts cross-hardware: misma cadena SHA256 byte a byte en Python (referencia), Rust x86_64 y Rust aarch64-musl bajo qemu (`Q5_RECEIPT_FINAL=e0c7131d…`); paso añadido al CI | q5-canonicidad.log + q5-referencia-python.log |
| Caos view-change extendido (4 escenarios nuevos, 6/6 tests): caída durante prepare, durante commit, líder en cascada, partición durante VC — cadena extendida y prefijo comprometido preservado en los 4; sin bifurcación tras saneo | q6-caos-viewchange.log |
| PoW 2⁴ bajo restricción objetivo (2 núcleos + 2 GiB): 2 µs/identidad; decisión con datos: mantener 2⁴ | q8-pow-bench.log |
| cosign v2.4.1 pineado (sha256 8b24b946… + GitVersion) con roundtrip sign/verify «Verified OK» en flags clásicos | q3-cosign-pin.log |
| Identidad de producción documentada (Sigstore keyless / KMS); el par ad-hoc es solo reproducibilidad local | DECISIONES.md D-31 |

## Llevado de iteraciones anteriores (verificado, con log en evidence/)

S-57 dual-source ASN (s57-dual-source.log); P1 INTEGRATION_OK 8/8
(integracion-iter14.log); S-56 residuo CLOSED (s56-tcb.log); T6 1 h reloj
real (robot-observe-1h-real.log, con cualificador UTC de iter-14 — CORREGIDO
en 0.3.2); 32K q8_0 137,07 ms/tok CON contención (nivel3-kv-ext.log; la
re-medición limpia está EN CURSO, no se re-afirma); P3 runbooks 4/4
(runbooks-iter14.log); P2 RC_OK (rc-iter14.log).

## Qué NO se afirma en esta release (sin log o incompleto)

- **T4-A (QEMU Xtensa Espressif)**: build REINTENTADO en iter-16 tras corregir
  la causa exacta del fallo meson previo (submódulo berkeley-testfloat-3 sin
  inicializar → fetch fallido); estado al cierre en historial/ITERACION-16-ESTADO.md.
- **Operación continua 24 h (R1)**: R-27 (sandbox reciclable); driver lanzado
  con nohup setsid y verificado por ps al cierre — las horas NO se afirman.
- **Release script ×2 (R3)**: estado al cierre en historial/ITERACION-16-ESTADO.md.

## Identidad y firma

El «release candidate» NO es un release de producción: el par de claves es
ad-hoc para reproducibilidad local. Producción exige Sigstore keyless (OIDC
+ Fulcio + Rekor) o KMS/HSM — procedimiento exacto en DECISIONES.md D-31.

## Hardware y modelos (estado)

- Linux x86_64: motor + batería completos verificados (batería iter-14
  125/0; la de 0.3.2 se re-ejecuta en el siguiente turno).
- aarch64/armv7/Windows/Android: verificados en iteraciones previas vía CI
  y qemu estático (evidence/ de iter-10..14); sin hardware físico de placa
  (T3/T9 siguen externos).
- Modelos: Qwen2.5-0.5B Q2_K validado localmente (KV q8_0 hasta 32K, ratio
  53,125 %, RSS <2 GB); MoE-8B..20B domésticos y 230B teórico según
  especificación, NO medidos en este sandbox.
