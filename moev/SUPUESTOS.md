# SUPUESTOS.md — MoEV v1.1

Todo supuesto tiene un identificador `S-nn`, se cita desde `docs/MoEV_v1.1.md` (incluido
en el repo desde iter-18, extraído del docx de diseño) y desde las constantes del script
de cálculo del diseño `calculos_moev.py` (artefacto EXTERNO al repo — ver
docs/PACKAGING_POLICY.md §2bis). Un supuesto no citado no debe existir; un número del documento
que no sea re-validación de la v1.0, cálculo del script o supuesto de esta lista es un defecto.

| ID | Supuesto | Valor | Dónde se usa | Justificación |
|---|---|---|---|---|
| S-1 | Presupuesto interactivo por token | 500 ms | §3.2, §10 (BUDGET_MS) | Mandato; la v1.0 fijaba 200–500 según caso de uso y usa 500 como cota conservadora |
| S-2 | Overhead de protocolo por ronda | T_proto = 4 ms | §10.1 | v1.0 §10.1 (acks QUIC, receipts en pipeline) |
| S-3 | Tasas efectivas de cómputo | GPU 2.700 GFLOPS; CPU 8 h: 30; CPU 1 h: 7 | §10.1, §10.4 | v1.0 §10.1: 30 % del pico FP16 de clase RTX 3050; conservador |
| S-4 | VRAM útil por perfil | V_u = 1,8 GB (tarjeta 2 GB); V_u = 7,0 GB (tarjeta 8 GB) | §3.2, tabla 11 | v1.0 aplicaba estos valores implícitamente (K=10 para 20B/2GB y K=25 para 230B/8GB solo salen con ellos); la v1.1 los declara como regla |
| S-5 | Pesos y KV de los modelos | W: 4,7/11,5/23,0/120 GB (Q4_K_M); KV: 128/192/192/248 KiB por token; hidden: 4096/5120/6144/6144; vocab: 128k | §3.4, §10, §7.6 | v1.0 tabla 11 y §5.1 (20B hidden 5.120); hidden/vocab de las demás clases son de arquitectura típica, declarados |
| S-6 | Especulación | k = 4 (6 para clase alta a RTT 100), α = 0,7, b = 1 + k·α | §3.3, §10 | v1.0 §3.3 (DASD 2,6–2,8× verificado; techo α ≈ 0,8) |
| S-7 | Abandono voluntario de nodos | 0,5 %/min; sesión de referencia 10 min | §9.6 | v1.0 §9 (modelo declarado por el encargo) |
| S-8 | RTT entre guardianes | ≤ 45 ms (apretado desde 50 por ADR-015: 3·45 + T_verifyQC ≤ 137,7 ≤ 150 ms) | §9.2, §9.3, ADR-015 | Los guardianes se filtran por calidad de enlace; la finalidad ≤ 150 ms lo exige; mediciones C1 en benches/bls-bench/results/ |
| S-9 | Overhead de cómputo con TEE (Tier A) | 5–15 % (punto medio 10 % usado en tablas) | §7.5, tabla 12 | Rango de proveedores (memoria cifrada/paginado de enclave, SEV-SNP/TDX/NVIDIA CC [B2][B3][B4]); verificación empírica propia en F4 |
| S-10 | Disponibilidad de TEE en la flota voluntaria | Fracción minoritaria (< 10 %) | §7.5, §11.4 | TDX/SEV-SNP están en CPUs de servidor; GPUs con CC son gama datacenter. Recurso escaso con reserva y precio, no requisito universal |
| S-11 | Uplink doméstico para STREAM de logits | 100 Mbps (sensibilidad a 25 Mbps analizada) | §5.1, §10.1 | Fibra doméstica típica 2026; a 25 Mbps el coste sube a 31,1 ms y ningún escenario GPU declarado rompe el presupuesto |
| S-12 | Vocab para T_stream | 128k tokens (logits Int8: 125 KiB por posición) | §5.1, §10.1 | Clase de modelos declarada; duplicar vocab duplica T_stream (20 ms @100 Mbps), sigue viable |
| S-13 | Throughput de BLAKE3 en el nodo | 2,5 GB/s (conservador) | §7.6 | BLAKE3 [B10] publica >1 GB/s incluso sin vectorización agresiva; 2,5 GB/s en CPU moderna AVX2 es conservador |
| S-14 | Redundancia selectiva en régimen estable | ~0,4–0,5 % del cómputo de decode | §7.3, §7.6 | Deriva de la fracción de nodos nuevos (< 50 etapas verificadas) + sesiones de alto valor; se recalibra con telemetría en F3 |
| S-15 | Parámetros de muestreo adaptativo | p0 = 0,02; p_min = 0,01; p_max = 0,5; multiplicadores de risk: nuevo ×4, reputación ×2, anomalía ×(1+2·a), colusión ×1,5, valor ×(1+0,5·v), crisis ×5 | §7.3 | La v1.0 usaba a ∈ 2–10 % plano; la v1.1 cubre el mismo rango por perfil con forma multiplicativa (mandato). Los multiplicadores son parámetros de gobierno, ajustables por veredicto de guardianes |
| S-16 | Peso w_modelo de la clase 40B | 2,0 | §8.1 | Interpolación por costo de cómputo activo entre 20B (1,0) y 230B (8,0); las tres clases de la v1.0 no cambian |
| S-17 | Subvención de arranque | Emisión inicial en genesis para fianzas y primeros consumos; el flujo recurrente es cuasi-cerrado (emisión = consumo·(1−τ) + pool τ con excedente quemado) | §8.5 | Resolución del arranque frío sin inflación estructural; cifra de genesis es decisión de despliegue, no de protocolo |
| S-18 | Parámetros económicos | τ_audit = 3 %; fianzas 10/50 CU; T_fraude = 24 h; T_lock = 1 h; g por etapa ≈ 0,0001 CU; PV futuro ≈ 14 CU | §7.4, §8.4–8.5 | g/PV derivan de w_rol y volumen de sesión; τ_audit cubre 1,2·p̄ = 2,4 % con margen; los demás son política inicial ajustable por QC |
| S-19 | Guardianes y checkpoints | n = 7 (f = 2) hasta ~300 nodos, n = 13 (f = 4) después; L = 100 bloques; bloques de 200 entradas | §9.2, §9.3, §12 | 3f+1 con margen; cadencia medida por script (≤ 9,4 bloques/s a 100 sesiones RTT 20) trivial para HotStuff |
| S-20 | Política de asignación de red | ≤ 70 % de nodos en comités; ≥ 10 % prefill; ≥ 10 % auditores; ≥ 10 % frío/throughput; producción exige r_s ≥ 2 en comités largos | §10.3, §9.6 | Corrige el doble conteo de la v1.0 y garantiza pools operativos; r_s ≥ 2 sale de la tabla de fiabilidad (97,6 % para K=10) |
| S-21 | Réplica de expertos calientes | r_e = 2 para el decil superior de calor | §6.2 | v1.0 §6.2 |
| S-22 | Timeout de ronda por etapa | 2·RTT_estimado + 100 ms, EWMA de rondas reales | §6.2 | Evita timeouts fijos desajustados por región |
| S-23 | Admisión de nodo | Benchmark reproducible firmado por 2 veteranos aleatorios + fianza 10 CU + diversidad de subred/AS | §7.4, §8.4 | v1.0 §8.3 "Resistencia a manipulación" |
| S-24 | K mínimo práctico | 4 (evita comités de 1–3 etapas para 2 GB, salvo perfil 8 GB donde K=1 es válido) | §6.4 | La v1.0 usa K=4 como base del modo degradado; el perfil 8 GB con K=1 es el caso "sin saltos" |
| S-25 | Ventana de objeción del plan | 500 ms antes de la ronda 0 | §6.4 | v1.0 §8.3 |
| S-26 | Rotación de identidad de sesión (Tier B) | session_id rota cada N = 50 rondas | §7.5 | Mitiga vinculación longitudinal de una conversación en un nodo; N ajustable |
| S-27 | Latencia de attestation TEE | ~100–300 ms, una vez por sesión, off-path | §7.5, §7.6 | Rango típico DCAP/VCEK; verificación empírica en F4 |
| S-28 | Retención de insumos para auditoría | T_retain = 24 h (= T_fraude); 25,6 MB por etapa y sesión de 1000 rondas (MoE-20B) | §6.5, §7.6 | Deriva de (k+1)·hidden por ronda; obligación contractual del contrato de etapa |
| S-29 | Elección de auditores | n = 2 + riesgo(sesión), conjunto disjunto de la sesión y sus espejos | §6.4, §7.3 | v1.0 §8.3; la disjunción es la defensa contra colusión |
| S-30 | Determinismo del planificador | Todo el plan es función de la semilla del cliente + beacon de época; registrado en el ledger | §6.4 | v1.0 §11.3; convierte cada asignación en auditable a posteriori |
| S-31 | Fondo de arranque para redundancia en espejo (corrección C2) | τ_arranque = 2 % del consumo; prima del espejo s_m = 0,2 de la emisión de etapa al ejecutar; d_onb = 10 % de etapas con redundancia preventiva (onboarding); d_onb máximo financiable = 10,5 %; sesiones de alto valor financian su espejo completo con el recargo ×1,25 (coste 0,19·B vs premium 0,25·B, margen ×1,32); gracia: nodos < 50 etapas verificadas sin slashing por mismatch no atribuible (re-ejecución + registro; 3.er no atribuible → congelación y veredicto de comité) | §8.5, script §10 (Tabla E) | Fórmula reproducible en `calculos_moev.py` `seccion_fondo()`; el fondo cierra con margen ×1,05 al d_onb declarado — si la fracción de nodos nuevos lo supera, τ_arranque escala por veredicto de guardianes |
| S-32 | Coste MPC de activaciones (evidencia de ADR-003_blinding) | L_lin = ceil(48/K)·2 mapas lineales por slab; T_mpc/b = L_lin·RTT/b → 52,6 ms/token (RTT 20) y 263,2 ms/token (RTT 100); total 506,0 ms/token a RTT 100 rompe el presupuesto | §7.5, `docs/ADR-003_blinding.md` Proposición 3, script §11 | Cifras reproducibles en `seccion_mpc()`; base para clasificar el MPC como alternativa "Tier A′" no seleccionada |
| S-35 | Casos de proptest reducidos bajo Miri | 1000 casos por propiedad en ejecución normal; 16 bajo Miri (cfg(miri)) | crates/moev-core/tests/properties.rs, SUPUESTOS S-34 | Miri interpreta ~100× más lento; la cobertura lógica no depende del número de casos cuando la semilla fija ordena los mismos inicios. Falsable: si un bug solo aparece con casos >16, Miri no lo verá — se compensa con fuzzing en runners |
| S-34 | Escala de cuantización fija en TinyMoE | quant_scale = 0,01 constante del modelo | `model.rs`, `int8.rs`, selftest F1 | Con escala fija, la función de cuantización es idéntica para el camino por lotes y el secuencial: la igualdad bit a bit del selftest es garantizada, no probabilística. En producción la escala es por tensor (máximo) y las divergencias por redondeo se tratan con tolerancia (§11.4, R-3) |
| S-33 | Tier A no disponible en Android (corrección C3) | Android no ofrece TEE apto para inferencia MoE en 2026: Trusty [B12] no admite apps de terceros ni workloads de GB de pesos (alcance: claves, DRM, pagos); ARM CCA (Realms) sin despliegue en móviles de consumo en esta fecha; StrongBox es elemento seguro a nivel keystore, no entorno de cómputo | §7.5, §12 | Documentación oficial de Trusty consultada 2026-12-07; declaración explícita: en Android el tier disponible es Tier B con garantía y límites declarados |
| S-44 | Contribución voluntaria (`iter-74`, `ADR-026`) | Sin tope numérico; consentimiento binario y revocable; default `IdleOnly` (solo ocioso y enchufado); opt-in de uso activo `0..=100 %` elegido por el usuario; `CU` sobre el trabajo realmente donado (`resource-hour`, `ADR-023`); salida inmediata sin *clawback* | `crates/moev-core/src/credit.rs` (`ContributionPolicy`), `docs/ADR-026-voluntary-contribution-honest.md` | Sustituye a la «Regla del 1 %» (`iter-33`, `DEPRECATED`): el 1 % era arbitrario y Landauer es un suelo físico, no un techo de política. RGPD arts. 6–7 y ePrivacy 5.3 exigen consentimiento explícito y revocable, no un porcentaje |

### Limitaciones del entorno (actualizado en Fase 1)

| ID | Limitación | Consecuencia | Plan de cierre |
|---|---|---|---|
| E-1 | Este sandbox no tenía toolchain Rust ni crates.io al redactar la Fase 0 | ~~La Fase 1+ no puede compilarse aquí~~ **Resuelto en Fase 1:** rustup instalado (stable 1.100.1 + nightly con miri; targets aarch64-musl/gnu, windows-msvc, android aarch64/armv7); verificación local real en Linux x86_64 y ejecución aarch64 bajo QEMU user-mode estático extraído de la imagen pública `multiarch/qemu-user-static` (sin sudo/docker). Lo que este sandbox NO puede hacer: hardware real (dispositivo Android, GPU TEE), enlaces NDK/JNI completos y la matriz completa de runners — eso sigue siendo competencia de la CI externa (ADR-012, R-9) | CI externa (GitHub Actions) con matriz de 6 targets + jobs nightly (miri, fuzz, TSan); scripts `scripts/ci-local.sh` reproducen la matriz en contenedores cuando hay docker |
| E-2 | Sin simulador de red en este entorno | Los resultados de caos (F5) no son producibles todavía | F5 define el simulador con RTT 10–150 ms, caídas, particiones y stragglers; los criterios de §12 se verifican allí |
| E-3 | Sin sudo/docker: no hay compilador cruzado C (gcc-aarch64) para blst | El bench C1 se mide con `bls12_381` puro en Rust (más lento que blst ⇒ cota superior conservadora) en x86_64 nativo y aarch64 bajo QEMU; medición de blst-C nativa x86_64 incluida como referencia | DECISIONES ADR-015 registra la medición y la decisión de fallback; en CI (con docker) se añade el job de blst-C aarch64 real |
| S-36 | Property tests excluidos de Miri | Ed25519 interpretado × ≥1000 casos ≈ horas de CPU; miri --lib + checklist manual de unsafe + propiedades completas sin Miri en CI cubren el mismo riesgo | crates/moev-core/tests (excluidos), scripts/miri-scoped.sh | El mandato T2 permite explícitamente la sustitución; falsable: si un bug de memoria solo aparece en las propiedades bajo Miri, el gate de CI con alcance ampliado lo encontraría |
| S-37 | Responsable humano = @operador-de-sesión | El agente no tiene credenciales de repo ni puede autenticarse; la única persona del loop es el operador de esta sesión | ESTADO-FASE1 §5 | Marca de rol, no un nombre ficticio; si el operador delega en otra persona, cambia la columna Responsable sin cambiar el resto del plan |

## S-41 Podroid (Android) — alternativa citada, NO verificada (iter-5)

El spec de operador cita Podroid (Alpine + Podman rootless en Android) como
vía "verificada". NO pudimos verificarlo en este entorno (sin dispositivo
Android ni emulador con kernel propio). La vía ENTREGADA y ejecutable sin
root es Termux + proot-distro (`installer/android/termux-install.sh`).
Estado de Podroid: pendiente de verificación por el operador con un
dispositivo real; no se declara verde sin log.

## S-42 SBOM y CVEs en el canal de actualización (iter-5)

El daemon de actualización rechaza artefactos sin SBOM (CycloneDX) y, en la
fase productiva, los que contengan CVEs críticas conocidas. El umbral exacto
de severidad (crítico vs alto) queda fijado por el operador en el canal TUF;
el código ya exige SBOM presente (fail-closed).

## S-43 ESP32 solo relay (iter-5)

Evidencia TinyML disponible muestra modelos de ~28,9M parámetros corriendo
en ESP32-S3 con la mayoría de parámetros en flash. Un MoE de 8B+ no cabe ni
en flash (≤ 16 MB) ni en RAM (≤ 2 MB + PSRAM). El rol de ESP32 en MoEV es
infraestructura de red (descubrimiento, relay, attestation de sensores);
NO inferencia. Cualquier producto que diga lo contrario es una promesa
sin base física.

## S-44 WASM como auditor, no como runtime de decode (iter-5)

La inferencia LLM en WASM tiene una brecha hasta ~1,38× en CPU-only frente
a nativo y el ecosistema wasi-nn es inmaduro. WASM se ofrece SOLO como
runtime opcional para AUDITORES de receipts (193 B, verificación offline,
rendimiento irrelevante), nunca para el comité de decode.

## S-45 Docker Hub anónimo caído → Debian pool (iter-5)

La extracción de qemu-user-static vía registry-1.docker.io falla con
HTTP 401 en el manifest list usando token anónimo de scope pull (error
exacto capturado en `evidence/qemu-selftests.log`). Alternativa verificada:
pool de Debian (qemu-user-static 7.2+dfsg-7+deb12u18+b3_amd64.deb; los debs
de trixie 10.x son metapaquetes con entradas de 0 B). `scripts/get_qemu_static.py`
usa la alternativa Debian.

## S-46 Modelo y pool de referencia del prefill (v1.2)

Todos los benchmarks del `PPD` usan el modelo declarado `MoEV-Ref-M2`:
`MoE` con 2.0e9 parámetros activos por token (prefill = 2 × esto FLOP/token),
32 capas, `d_kv` = 1024 (`GQA`), `d_model` = 4096. `KV` por token: fp16
128 KiB, `Int8` 64 KiB, `SplitZip` 4-bit 32 KiB (+0,8% de escalas). Pool
voluntario: mezcla fija por semilla 15% `gpu-high` (80 TFLOPS, 10 Gbps),
45% `gpu-mid` (40 TFLOPS, 1 Gbps), 40% `cpu` (0,8 TFLOPS, 100 Mbps); RTT
50 ms uniforme (criterio del mandato). Son PARÁMETROS DECLARADOS del
simulador, no mediciones de hardware real: cambiar la mezcla o el modelo
cambia los números (el simulador es determinista y reproducible).

## S-47 Cotas del modelo de coste del anillo (v1.2)

El simulador reporta DOS cotas: superior (anillo sin solapado: cada paso
transfiere + espera RTT) e inferior (solapamiento perfecto: max(bytes, RTT
acumulado)). El `TTFT` real de un backend con kernels solapados caerá entre
ambas. Los criterios del mandato se evalúan contra la COTA SUPERIOR
(conservadora): si la cota superior cumple, el sistema cumple.

## S-48 El límite de la `KV` no desaparece con topología (v1.2)

En cualquier esquema de atención cruzada de chunks (ring, jerárquico,
gather), CADA participante termina moviendo Ω(bytes de `KV` del prompt) por
su enlace — la compresión y la topología cambian constantes, no el orden.
Por eso los criterios con 100 Mbps fallan para contextos largos y se
documentan con números en `PREFILL_LIMITS.md` en vez de maquillarse.

## S-49 PROPTEST_CASES es ignorado por prop_config (v1.2, hallazgo del diagnóstico T1)

`crates/moev-core/tests/properties.rs` fija `cases: PROP_CASES (=1000, semilla
fija PROP_SEED)` dentro de `prop_config()`; la variable de entorno
`PROPTEST_CASES` NO lo sobreescribe (el literal `cases:` gana). Consecuencia:
los "diagnósticos con 64 casos" de iter-5 en realidad corrieron los 1000 —
el patrón ">26 min" era DURACIÓN de la suite completa, no fallo. El fallo
release-only real de iter-4 fue `prop_adversarial_regressions` con el bug
del harness F1-2 (caso mínimo documentado en evidence/prop-adversarial-debug.log),
que tras la corrección del harness pasa en dev Y release (verificado en la
iter-7 con ambos diag2). Cualquier diagnóstico futuro debe usar `--exact` en
la propiedad concreta o cambiar PROP_CASES, no la env var.

## S-50 Fuentes del Agente Reactivo — verificación iter-9 (corrección retroactiva)

Corrección epistémica iter-9 (verificación B2 con URLs abiertas): las citas
`bcinr-logic` y `selfheal` se RETIRAN (no localizables como fuentes de diseño;
los homónimos son un crate branchless ajeno y herramientas LLM-based) y
`kavach` se RETIRA (no localizable como framework MAPE-K/self-healing).
Fuentes VERIFICADAS en su lugar (URL abierta por el verificador):

- Kephart & Chess, "The Vision of Autonomic Computing", Computer (IEEE
  Computer Society) 36(1):41-50, enero 2003, DOI 10.1109/MC.2003.1160055
  — origen del patrón MAPE (Monitor-Analyze-Plan-Execute + Knowledge).
  https://ieeexplore.ieee.org/document/1160055
- Cheng, B.H.C., de Lemos, R., Giese, H. et al., "Software Engineering for
  Self-Adaptive Systems: A Research Roadmap", LNCS 5525, Springer 2009,
  pp. 1-26, DOI 10.1007/978-3-642-02161-9_1.
- Vesely, Goldberg, Roberts, Haasl, "Fault Tree Handbook", NUREG-0492,
  U.S. NRC, 1981 — árboles de fallos (Analyze).
  https://www.nrc.gov/regulations-legislation/nureg-series-publications/publications-prepared-by-nrc-staff/sr0492
- Helmert, M., "The Fast Downward Planning System", JAIR 26:191-246, 2006 —
  planificación determinista (Plan). https://www.fast-downward.org/latest/literature
- Egret (github.com/NX1X/Egret): verificado por búsqueda en iter-8 (egress
  default-deny con allowlist + nftables); NO re-verificado en iter-9.

## S-51 Aislamiento kernel vs. sandbox de desarrollo (v1.3-diseño)

Los scripts de endurecimiento (nftables fail-closed, seccomp OCI, landlock)
requieren un HOST con privilegios (CAP_NET_ADMIN/root). En el sandbox de
desarrollo se entrega el artefacto versionado y se verifica LA LÓGICA del
agente por tests (tipos cerrados, allowlist, FSM, ledger firmado, egreso
default-deny); la aplicación kernel-bypass y su test en vivo son tarea del
host objetivo. Declarado en ISOLATION_MATRIX.md §5 y NETWORK_POLICY.md §5.
## S-52 (iter-9) Nodos del Nivel 1 = procesos Linux en loopback

El "PIPELINE OK Nivel 1" (evidence/pipeline-nivel1.log) se ejecutó entre DOS
PROCESOS Linux del mismo host (TCP loopback) con un relay en hilo separado.
NO son placas ESP32 ni hosts distintos. La lógica de protocolo (constantes,
mensajes, attestation blake3) es compartida por diseño con el firmware
skeleton (vector dorado verificado por B6), pero la ejecución en hardware
quede NO COMPROBADA.

## S-53 (iter-9) MTTR del breaker en reloj simulado

La ventana del breaker (3600 s, config) hace inviable medir su MTTR con
reloj de pared en un test; el harness avanza el reloj simulado del planner
(now_ms) a ventana+1. El MTTD sí es reloj de pared (Instant). Declarado en
el log de caos (chaos-5) y en R-23.
## S-54 (iter-10) ASN auto-declarado

El campo `asn` de NodeProfile (wire tag 8) es auto-declarado por el nodo. El
tope por ASN mitiga eclipse de un SOLO host/operador; un atacante con ASNs
múltiples y attestación no existe aún. Desbloqueo: attestación criptográfica
de ASN (certificado del operador o RPKI) + re-ejecutar la sonda.

ACTUALIZACIÓN iter-11 (escenario caos 13): la detección LOCAL de spoofing
por coherencia de identidad está implementada — el mismo node_id que
re-anuncia un ASN distinto al ya visto es rechazado en `insert_admitted`
(`AdmissionError::AsnMismatch`). Lo que sigue NO COMPROBADO es la validación
EXTERNA del ASN contra la tabla global (reverse DNS `asn.cymru.com` o RPKI):
en el sandbox no hay una fuente verificable de mapeo ASN↔prefijo y ninguna
attestación firmada por el operador. Roadmap: Opción A del mandato (el nodo
firma {asn, ip, timestamp} con su clave Ed25519 y los peers verifican contra
reverse DNS) — requiere red externa estable; se declara SILENCIO, no se
afirma resistencia a spoofing de ASN ENTRE identidades distintas.

## S-55 (iter-10) Calibración de la PoW

Rango del mandato: 2⁰..2⁴ hashes blake3 por identidad. La sonda operativa usa
2⁴ (suerte de nonce fijo = 1/16). La calibración final es del operador; el
tope por ASN (2) es la barrera dura del eclipse, la PoW solo encarece la
inundación linealmente.

**Actualización iter-12**: S-54 ya tiene mecanismo ejecutado —
`moev-dht::attestation` (AsnAttestation Ed25519 {asn, ip, ts, node_id} +
verify con lookup externo inyectable; incoherencia → AsnSpoof, coherencia →
reputación). Spoofing entre identidades DETECTADO en test con el ASN real
del sandbox (45102 vía ipinfo HTTPS). Log: attestation-iter12.log.

## S-56 (iter-12) Egreso del netns vía relay userspace

El egreso externo verificado (egreso-veth.log, HTTP 200 con TLS verificado
desde el netns) sale por una cadena userspace: nat REDIRECT → proxy
SO_ORIGINAL_DST → socket AF_UNIX de filesystem (los AF_UNIX de /tmp cruzan
netns) → broker en el netns del sandbox → TCP real. La política del netns se
aplica en el KERNEL sobre esa ruta (contadores 3 drop / 7 accept) PERO un
proceso malicioso dentro del netns podría conectar DIRECTAMENTE al socket
unix del broker y saltarse la allowlist. Desbloqueo: broker con autenticación
(token por conexión) o mover el broker fuera del alcance del fs compartido;
en un host real, veth+pforward con CAP_NET_ADMIN hace innecesario el relay.

**Actualización iter-13**: verificado que NO es teórico — el bypass se
REPRODUJO (proceso de N_T conectó al socket unix del broker y obtuvo TLS real
a example.com:443 con iptables policy drop activa y 0 paquetes por el stack:
s56-relay-socket.log). Mitigación: broker endurecido con espejo de la
allowlist → 11/11 evasiones rechazadas (directas, hostname, texto, decimal/
hex/byte-swap, 3 abusos del dial permitido, cabecera corta). Estado
CLOSED_WITH_MITIGATION con residuo declarado: el broker es TCB (bug de parser
= hueco), espejo manual kernel↔broker debe generarse de una sola fuente
(regla en D-26), sin token por conexión aún. Queda sin verificar: fuzz del
protocolo del broker, IPv6, DoS local.

## S-57 (iter-12) Fuente externa de ASN vía HTTPS

La fuente externa de ASN verificada es ipinfo.io (HTTPS; el DNS raw del
sandbox está bloqueado: getaddrinfo Errno -3). AS45102 (Alibaba) devuelto
para la IP de egreso y usado en el test de coherencia. Es un servicio de
terceros sin contrato; para producción: reverse DNS `asn.cymru.com` o RPKI
(el código acepta cualquier `impl Fn([u8;4]) -> Option<u32>`).

## S-57 (iter-14, actualizado) — consenso dual-source verificado

`verify_dual` en producción con las dos fuentes HTTPS disponibles (RIPE RIS +
ipinfo) aplicando D-27. Cualificador viviente: el par ideal (whois.cymru:43 +
HTTPS) requiere resolución DNS externa al sandbox; en host real el lookup es
inyectable. Una fuente comprometida aislada NO basta para pasar; se necesitan
dos fuentes coherentes para afirmar y la discrepancia es incertidumbre
explicita, no decisión.

## S-58 (iter-15) — taskset + ulimit aproxima la restricción del hardware objetivo

El mandato Q8 pedía cgroup 2 núcleos/2 GB; el cgroup v2 del sandbox NO es
escribible (stat -fc %T = tmpfs, sin delegación). La aproximación usada y
declarada: `taskset -c 0,1` (pin de CPU) + `ulimit -v 2097152` (techo de
direcciones virtuales). NO es equivalente exacto a un cgroup (no limita RSS
físico ni throttling de CPU por cuota), y NO es hardware real de nodo
voluntario: la extrapolación a Cortex-A de placa sigue pendiente de T9.
La decisión de mantener 2⁴ se apoya en el margen medido (2 µs vs umbral de
5 s: factor ~10⁶), que absorbe con holgura cualquier CPU razonable del
hardware objetivo; el ajuste de bits se reabriría solo si T9 midiera >5 s.

## S-59 (iter-16) — EWMA del perfil por mitades enteras

La señal del perfil (credit.rs) aproxima 2^(−dt/hl) con mitades sucesivas
+ resto lineal (aritmética entera, sin floats). Error de la aproximación ≤
una vida media; aceptable para RANKING de selección de comité, NO para
liquidación económica exacta (esa usa la conversión CU entera, que es
exacta). Si el operador exige liquidación con decay continuo, se reemplaza
por tabla precomputada de factores por-mille.

## iter-17
Los procesos nohup setsid NO sobreviven al reciclaje del sandbox (R-27 confirmado con R1 muerto tras el reciclaje #11). El log de R1 sí sobrevive si está en el zip.

### Supuestos iter-18
- El crosstool-NG gcc 16.2.0_20261109 + fork esp-rs v1.100.0.0 son
  compatibles entre sí (el link exit 0 lo confirma para este firmware; no se
  ha validado el par para TODOS los targets xtensa).
- El chip-revision check del bootloader ESP-IDF v6.1 (min v3.0) se puede
  relajar por configuración del app image; el qemu emula rev 0.0.
- El pipeline T2 8/8 asume que el relay UART del firmware procesa chunks
  recibidos por UART0 exactamente como en el loopback de los tests host —
  sin verificar todavía (run interrumpido).

## Supuestos iter-56a — Economía justa de clústeres (`ADR-023`)

Estos supuestos superan la política token-plana de `iter-27 T6`
(`docs/DESIGN_CREDIT_LEDGER.md §7.4`, que tenía un ratio Prefill/Decode de
`133,95×` y no modelaba clústeres). Ver `docs/ITER56_DIAGNOSTICO.md` y
`docs/ADR-023-fair-cluster-economics.md`.

| ID | Supuesto | Valor | Dónde se usa | Justificación |
|---|---|---|---|---|
| S-60 | Unidad económica de emisión y reparto (`ADR-023`) | `resource-hour` (`RH`) derivada como `T_verificados / ρ_ref(modelo, rol, hw)`, `BASE_MCU_PER_RH = 14_400 mCU/RH` (`14,4 CU/RH`) | `ADR-023`, `moev-core::credit` (`iter-56b`) | Calibrado a `iter-27 T6` (`14,4 CU/h`); evita gaming por reloj de pared y elimina la asimetría `133,95×` (→ `1:1` bruto, `0,95 h/h` neto tras `τ_total = 5 %` de `S-18 + S-31`). **Supera** la emisión token-plana de `iter-27 T6`. |
| S-61 | Multiplicadores de clase de hardware (`HardwareClass`) | `Coordinator = 1,0`, `Worker8GB = 1,5`, `Worker8GB_VRAM4 = 2,0`, `Worker16GB_VRAM8 = 3,0` `RH/h`; `TEE_TierA × 1,2` | `ADR-023`, `moev-core::credit` (`iter-56b`) | Reflejan RAM/VRAM útil residente y escasez TEE (`S-10`). Son valores iniciales auditables; se recalibrarán cuando haya clústeres físicos heterogéneos (`B-9`) y atestación hardware real. |
| S-62 | Factores de rol bajo `ADR-023` | `Prefill = 1,0`, `Decode = 1,0`, `Coordinator = 1,0 (+0,15 si N≥2)`, `Frio = 0,6`, `Auditoria = 1,2` | `ADR-023`, `moev-core::credit` (`iter-56b/c`) | Paridad `1:1` entre prefill y decode; el bonus del coordinador está doblemente acotado (`≤ 25 %` del peso base **y** `≤ 25 %` del pool neto) y es `0` en single-node (`N=1`). **Supera** `w_rol` `Prefill=0,8` de `iter-27 T6`. |
| S-63 | Clúster como unidad económica de primera clase | `SessionLog kind = 3` (`cluster_credit`), `cluster_id = BLAKE3("MOEV-CLUSTER-1" \|\| coord \|\| workers_ordenados \|\| model)`, dust entero `≤ N+1 mCU` al fondo `τ_arranque` | `ADR-023`, `moev-core::storage`, `moev-gateway` (`iter-56c`) | `kind = 0/1/2` ya están ocupados (`storage.rs`, `bridge.rs`, `moev-node`). Mantiene cero inflación y compatibilidad total con single-node sin cabecera `X-Cluster-Id`. |
| S-64 | Pago de auditoría y certificado de verificación (`ADR-027`) | `AUDIT_REWARD_MILLE = 100` (`10 %` del CU auditado por auditor `Valid`), tope duro en el fondo `FEE_AUDIT_MILLE = 30‰`; `AUDC1` exige `≥ 2` auditores distintos con veredicto `Valid` (`MAX_CERT_VERDICTS = 64`, `SessionLog kind = 8`), umbral de gateway `2..=64` | `ADR-027`, `moev-core::credit`, `moev-core::audit`, `moev-gateway` (`iter-76`) | Verificar es hash + firma + Merkle (barato); pagar solo sobre la muestra auditada desde el fondo retenido evita inflación y mantiene la asimetría de coste real. Cifras iniciales auditables; el pago aún no se liquida automáticamente. |
| S-65 | Liquidación y truncamiento del pago de auditoría (`iter-77`) | `AuditFundLedger` de doble entrada (`gross = net_pool + mirror_fee + audit_fund`; `audit_fund_retained = remaining + paid`; `paid = Σ saldos`); `cu_auditado = receipt.cu_used_milli`; pago = `min(deseo, fondo disponible)` con tope duro (`capped`), **sin deuda exigible ni garantía**; una liquidación por `certificate_id` y por `receipt_hash`; registro `AUPA1` `kind = 9`; `GET /v1/audit/certificate/{receipt_hash}` con auth, `ETag` y caché inmutable | `ADR-027` addendum, `moev-core::credit`, `moev-gateway` (`iter-77`) | El auditor no tiene garantía de pago: su derecho está acotado por el 10 % del CU auditado y por el fondo publicado en `/v1/audit/status`. El truncamiento evita emisión y deuda; solo se financia con `CLCR1` (`X-Cluster-Id` o `cluster_id`). |
| S-66 | Recovery `AUDC1`→`AUPA1` (`iter-78`) | Al arrancar (`build_router`), en `GET /v1/audit/certificate/{hash}` y en replay de `POST /v1/audit/certificate`, todo `AUDC1` sin `AUPA1` se liquida una vez; `cu_used_milli` sale del receipt en memoria o del persistido (`kind = 0`) verificado (Ed25519 + `leaf_hash`); `audit_fund_ledger_strict` es fail-closed; sin receipt no hay pago ni deuda; `audit_payouts_recovered` cuenta los creados por recovery | `moev-gateway` (`routes.rs`, `bridge.rs`), test `iter78_recovery_*` (`iter-78`) | `AUDC1` y `AUPA1` no son transaccionales (doble append); el recovery idempotente cierra el crash entre ambos sin duplicar pagos ni inventar CU. |
| S-67 | Alcance del certificado `AUDC1` y umbral (`iter-78`) | `AUDC1` certifica integridad/no repudio del receipt (firma, hoja, inclusión RFC 6962, ventana, N auditores `Valid`); **no** correctness de tokens, `cu_used_milli` (declarado), completitud ni Art. 14; encaje prudente Art. 12 (record-keeping). Umbral default `2` (`2..=64`), recomendado `3-de-5` en producción | `docs/ROLES_DUAL.md`, `ADR-027` addendum `iter-78` | Con `f = 0,2` la probabilidad de quórum malo cae de `26,3 %` (2-de-5) a `5,8 %` (3-de-5); con `f = 0,3` de `47,2 %` a `16,3 %`. Evita vender «proof of correctness» donde solo hay «proof of signing». |
| S-68 | Beta de prefill multi-llamada (`MCP`, `iter-78`) | `moev-prefill::multicall`: `ChunkClaim` `TOPLOC`, `TraceCommitment` Merkle RFC 6962, `select_chunks` determinista, `ChunkOpening`, comparación tolerante, `tally_pool` con mayoría estricta (default `3-de-5`), coste lineal + atención (causal `2·L·d·T²` / completa `4·L·d·T²`); `5×131.072` a `1 TFLOP/s` = `78,64 min` lineales, `4,61 h` causales (`71,6 %` atención), `7,91 h` completas; KV `Q4` `12.288 B/tok` → `1,611 GB` (`1,50 GiB`) a 131k | `moev-prefill::multicall`, `docs/MULTI_CALL_PREFILL.md` (`iter-78`) | Núcleo probado con Ring-Attention TCP sobre tensores sintéticos; **no** cableado a `AUDC1` ni medido con pesos reales/GPU; `TOPLOC` no detecta decoding especulativo barato; colusión `≥ threshold` no se detecta; método de coste declarado, no benchmark. |
| S-69 | Traza `MCP` comprometida (`AUCT1`, `iter-79`) | `POST /v1/audit/correctness/commit`: el gateway recalcula `TraceCommitment::from_claims`, valida receipt propio/modelo/ventana 24 h, geometría (`start = i·chunk_tokens`, no-finales llenos, último `1..=chunk_tokens`), `TOPLOC` autoconsistente, `calls` `1..=64`, `top_k` `1..=256`, `chunk_tokens` `1..=32768`; persiste `AUCT1` (`kind = 12`); límites `1024` chunks, `2 MiB` blob, `10.000` trazas; idempotente por `trace_id`; muestra determinista servida por el gateway (`select_chunks`) con aperturas RFC 6962 | `moev-core::correctness`, `moev-gateway::correctness`, `routes.rs`, test `iter79_correctness_e2e_*` (`iter-79`) | El rico no elige la muestra ni impone una raíz opaca; el verificador recibe `calls` chunks con prueba de inclusión. |
| S-70 | Certificado de correctness `AUCC1` y umbral (`iter-79`) | `AUCC1` (`kind = 10`, ≤ `64` veredictos, ≤ `10.545 B`) exige `≥ umbral` verificadores distintos `Valid` con firmas Ed25519 estrictas, misma traza/receipt/acusado y `chunks_checked == sample_size`; `Valid ⇒ overlap_mille ≥ 750`; umbral default **`3`** (`AUDIT_CERT_DEFAULT_THRESHOLD`), correctness exige mayoría estricta (`threshold × 2 > claves autorizadas`; con 5 claves `3-de-5`, no `5-de-5`); `Mismatch` no suma; traza certificada rechaza veredictos nuevos; `GET /v1/audit/correctness/certificate/{trace_id}` con `ETag` y caché inmutable | `moev-core::correctness`, `moev-core::audit`, `moev-gateway` (`iter-79`) | `2-de-5` puede tener quórums disjuntos (`2q − N > f` no se cumple con `N=5, q=2, f=1`); `5-de-5` no tolera un verificador caído. `AUCC1` prueba correctitud **muestral** de chunks re-ejecutados; no decode/sampling, ni chunks no muestreados, ni Art. 14/15. |
| S-71 | Pago de correctness `AUPC1` (`iter-79`) | `CORRECTNESS_REWARD_MILLE = 100` (`10 %` del CU auditado por verificador `Valid`), mismo fondo `FEE_AUDIT_MILLE = 30‰` y tope duro sin deuda que `AUPA1`, dedup separado por `certificate_id` y `receipt_hash`; registro `AUPC1` (`kind = 13`, `encode_correctness`/`decode_correctness_strict`/`apply_correctness_to`); contabilidad: `retenido = disponible + paid_total + paid_correctness_milli`, `paid_correctness = Σ saldos_correctness`; recovery al arrancar, on-read y replay; `/v1/audit/status` publica contadores y saldos de correctness | `moev-core::credit`, `moev-gateway::routes`, test `iter79_recovery_*`, unit `liquidacion_correctness_*` (`iter-79`) | Un receipt puede cobrar integridad y correctness sin doble pago cruzado; el pago no emite CU y queda acotado por el fondo retenido. En el E2E `cu = 40.000` → `3 × 4.000 = 12.000 mCU`. |
| S-72 | Soak 24 h y TEE (`iter-79`) | `scripts/soak_24h.sh`: `--duration-hours 24` por defecto, `--duration-seconds` para smoke, checkpoint JSONL, log, manifest con `exit_code`, `checkpoint_sha256`, `full_24h` (solo `true` con exit 0 y `elapsed ≥ 86.400 s`); API key solo por variable de entorno (`--api-key-env`), nunca en argv/log. TEE real diferido a `iter-80`: sin hardware en CI, `ADR-025` prohíbe simular atestación (`TierA` fail-closed) | `scripts/soak_24h.sh`, `docs/ROLES_DUAL.md`, `docs/AUDIT_ITER79.md` (`iter-79`) | El soak de 24 h no se ejecuta en GitHub Actions (límite 6 h/job) ni en esta máquina; solo `bash -n` y smoke de error/manifest. La atestación TEE mide código/TCB, no correctness algorítmica (`TEE.Fail`, `DDRop`, COLM 2026). |
| S-73 | `MUT-L2`: `alpha` online por EMA y `b` adaptativo (`iter-81`) | `AlphaTracker` con dos EMAs (`decay = 985` per-mille, truncado entero) y razón de medias `E[aceptados]/(E[aceptados]+E[rechazo])`; `k = 4`; `b_eff = leviathan_block_mille(k, alpha_ema)`; `AdaptiveBScheduler` deriva latencia y `K_max` de `b_eff`. Simulación: `alpha` Bernoulli constante, 1000 tokens, `splitmix64` | `moev-prefill::adaptive`, `scripts/sim_iter81_b_adaptive.py`, `evidence/iter81-b-adaptive.log`, `docs/AUDIT_ITER81.md` | Leviathan: error 0,2–2,7 % con semillas canónicas (PASS ≤ 10 %); 122/128 casos ≤ 10 % en 32 semillas (media 2,3–5,1 %). Lineal `1+k·alpha`: FAIL 11,7–54,7 %. No mide `alpha` real de un modelo borrador ni el coste del draft; no cableado al gateway. |
| S-74 | `PLAN1` presupuesto de VRAM por bytes (`iter-80`/`iter-81`) | `vram_planned = densas + KV + reserve_vram + expertos GPU + caché`; no incluye baseline de otros procesos, buffers de host ni estado fijo `DeltaNet` fuera de `reserve_vram_bytes` | `moev-prefill::placement`, `evidence/iter81-placement-real.log` | Medido en 2× RTX 3060 con Qwen3-30B-A3B: delta VRAM del proceso −16 % (1 GPU, `-ncmoe 20`) y −1 % (2 GPUs, `n_cpu_moe=0`) frente al plan; el total bruto de `nvidia-smi` en 2 GPUs es +6,0 % sobre el plan porque suma 1,3 GiB de escritorio. |
| S-75 | RAM del plan y coste de CPU fuera del modelo (`iter-81`) | `ram_planned` = pesos en RAM + embed/head + MTP + otros; el plan no modela buffers de cómputo, memoria fijada de CUDA, WorkingSet del `mmap` ni tok/s con expertos en CPU | `moev-prefill::placement`, `evidence/iter81-placement-real.log` | Medido: privada 12 790 MiB (A, plan 7 385 MiB) y 19 901 MiB (B, plan 410 MiB); prefill 88,2 vs 1661,7 tok/s y decode 5,04 vs 62,35 tok/s. Un presupuesto real de RAM necesita margen (referencia: +8 GiB) y un modelo de coste de CPU queda para `iter-82`. |
| S-76 | Umbral práctico de Qwen3-30B-A3B Q4_K_M en esta máquina (`iter-81`) | 2× RTX 3060 12 GiB, 224 GiB RAM, `llama-server` LM Studio 2.89.0 CUDA 13 (commit `b4db4eb`), `-c 8192`, `-fa on`, `--fit off`, `--load-mode mmap` | `evidence/iter81-placement-real.log` | 1 GPU 12 GiB con `-ncmoe 20 --moe-cache-mib 128`: 5,04–5,09 tok/s decode, 88,2 tok/s prefill (2081 tok, TTFT 23,59 s). 2 GPUs 24 GiB sin offload: 62,35–64,33 tok/s decode, 1661,7 tok/s prefill (TTFT 1,25 s; 10,97 TFLOP/s efectivos, 86 % del pico FP16). El pin `7de1119` es CPU-only. |
| S-77 | Qwen4-35B-A3B y PLE-en-SSD (`iter-80`/`iter-81`) | **SUPERADO por S-84/S-85**: en `iter-80`/`iter-81` solo existía la parte 1/2 (911/912 tensores) y el planificador la rechazaba; en `iter-82` se descargó la tabla n-gram compartida y se midió Qwen4 real | `evidence/iter80-placement-real.log`, `evidence/iter82-qwen4-real.log` | Se conserva como historia; la afirmación vigente es S-85 (perfil calibrado) y sus límites (PLE SSD no aislada, cota pesimista 1,16–4,33 s). |
| S-78 | Modelo de coste del planner G1–G5 (`iter-82`) | `moev_core::placement::estimate_cost(plan, inputs, profile)` con `CostProfile::iter81_node()`: GPU `10_110` mili-TFLOP/s, RAM `40_323` MB/s, contexto CUDA `1,5 GiB` (G1), baseline GPU `1_354 MiB` (G2). `TTFT = max(2·params_activos·tokens / GPU, tokens·expertos_activos·bytes_offloaded/expert_count / BW)` (G4); `vram_con_baseline = vram_planned + baseline`; `ram_con_sobrecoste = ram_planned + CUDA + pesos mmap sin PLE` (G3); `KV = kv_bytes_per_token · ctx_tokens` (G5, ya estaba en `PLAN1`). `PLAN1` no cambia de formato ni de decisión | `moev-core::placement`, `moev-prefill::placement` (`cost_inputs`), `moev-node::placement_cli` (`--prompt-tokens`), `evidence/iter82-cost-model.log` | A: TTFT 23 591 ms vs 23 590,9 medidos (+0,00 %); B: 1 252 ms vs 1 252,3 (−0,02 %). G2: B 20 426 MiB vs 20 209 medidos (+1,1 % PASS; sin baseline daba +6,0 %). G1+G3: B 19 637 MiB vs 19 901 privados (−1,3 % PASS). En A el modelo es conservador: VRAM 13 579 vs 11 621 (+16,8 %) y RAM 26 612 vs 12 790 (+108 %). |
| S-79 | Tasa efectiva de expertos en RAM (`iter-82`, G4) | `ram_bandwidth_mb_s = 40_323 MB/s` = 951,25 GB de tráfico de peor caso / 23,5909 s del Plan A; el tráfico cuenta cada lectura token×experto (`tokens × expertos_activos × bytes_offloaded / expert_count`), sin reutilización por lote | `evidence/iter82-cost-model.log`, `evidence/iter82-ram-bw.log`, `scripts/bench_ram_bw.py` | El benchmark sintético de lectura (numpy 2.4.2, Xeon E5-2680 v4, 28 hilos) dio 3,28 GB/s (1 hilo), 17,11 GB/s (`sum` 28 hilos), 22,62–27,45 GB/s (`dot` de 2 arrays) y 9,11 GB/s (`copy` lectura+escritura). La tasa efectiva (40,3 GB/s) es 1,5–1,8× la lectura sintética: incluye reutilización de pesos dentro de un lote y no es una medida física independiente. |
| S-80 | Tasa efectiva GPU del perfil (`iter-82`) | `gpu_effective_tflops_milli = 10_110` (10,11 TFLOP/s) con `params_activos = 3 041 865 728` (dense 918 761 472 + routed 28 991 029 248 × 8/128 + salida 311 164 928; sin embedding de token) | `evidence/iter82-cost-model.log`, `evidence/iter81-placement-real.log` | Reproduce el Plan B: 2 × 3,0419e9 × 2081 = 12,66 TFLOP / 10,11 TFLOP/s = 1 252 ms vs 1 252,3 ms medidos. Es el 79 % del pico FP16 de una RTX 3060 (12,74 TFLOP/s); con reparto por capas, la segunda GPU añade VRAM, no cómputo, a una sola petición. |
| S-81 | G1, G2, G3 y G5 (`iter-82`) | G1: contexto CUDA `1,5 GiB` de RAM (supuesto, no aislado). G2: baseline GPU `1 354 MiB` medidos antes del Plan A. G3: `mmap_weights_bytes` = todos los tensores menos la tabla `PLE` (Qwen3-30B: 18 550 716 416 B = 17,69 GiB) sumados a la RAM como cota conservadora. G5: KV lineal ya en `PLAN1`; Qwen3-30B f16 = 98 304 B/token → 768 MiB a 8192 y 12 288 MiB a 131 072 | `evidence/iter82-cost-model.log`, `evidence/iter82-ram-bw.log` | G3 replica el WorkingSet observado (~17,7 GiB) y explica la RAM privada de B (−1,3 %); en A sobreestima porque los expertos en CPU permanecen en el fichero mapeado. Las cifras de la semilla para G5 (0,56 GiB a 8k, 1,1 GiB a 131k) no corresponden a Qwen3-30B-A3B f16 y se rechazan como premisa. |
| S-82 | Metadatos GGUF con signo (`iter-82`) | `read_gguf_header` lee enteros con signo i8/i16/i32/i64 (tipos 1, 3, 5, 6) y los convierte a `MetaValue::U64` si son ≥ 0 (si no, `Other`). `split.tensors.count` de ISTA Qwen4 es i32 (tipo 5) | `moev-prefill::gguf`, test `gguf_v3_lee_metadatos_tensores_y_tamanos` | Antes se saltaba el valor: el split se perdía y Qwen4 parte 1/2 daba `MissingPleTable` tras pasar el chequeo de split. Ahora falla cerrado con `IncompleteSplit { expected: 2, seen: 1, tensors_seen: 911, tensors_expected: 912 }`. Un shard secundario (`split.no > 0`) puede no traer `general.architecture` ni `block_count`: se admiten vacíos/0 y `summarize_model` lo salta en la coherencia (el tensor PLE cuenta para el total 912). |
| S-83 | Ficheros Qwen4 y fuentes HF (`iter-82`) | ISTA `Qwen4-35B-A3B-GSQ-RCO-GGUF`: parte 1 Q3_K_XL = 18 772 705 568 B; tabla n-gram (`--ple`) Q8_0 = 21 760 487 616 B (BF16 = 40 960 917 696 B); una tabla sirve para todos los builds y es el fichero 2/2. Unsloth UD: parte 2 = 11 520 258 240 B (IQ4_NL); paulccg Engram: tabla PTQ1_0 = 4 480 100 544 B; `benthecarman/...` no existe en la API de HF | `evidence/iter82-cost-model.log`, README de ISTA (consultado 2026-12-24) | La tabla no es «idéntica IQ4_NL en todos los quants»: ISTA publica BF16 o Q8_0; IQ4_NL es la de Unsloth (11,52 GB) y PTQ1_0 la de paulccg (4,48 GB). `hf download hf://...` falla en huggingface_hub 1.24 (`repo_id must be namespace/repo`); hay que usar `hf download REPO ARCHIVO`. Descarga completada: 18 772 705 568 B y 21 760 487 616 B exactos. La cabecera de la tabla Q8_0 no trae `general.architecture` ni `block_count` (solo split y `per_layer_token_embd.weight` `[128, 160003584]`); soportado en `S-82`. |
| S-84 | Medición real Qwen4-35B-A3B (`iter-82`) | Parte 1 Q3_K_XL + tabla ngram Q8_0 como `--ple` (= `--shard`), `--load-mode mmap --lazy-mode on -ot per_layer_token_embd=CPU`, `llama-server` LM Studio 2.89.0 CUDA 13, 2× RTX 3060 12 GiB, `-c 8192`, 2081 tokens | `evidence/iter82-qwen4-real.log` (`50d4e0b5…41e9`, 15 211 B, 0 CR) | 24 GiB (2 GPU): TTFT 2 943,7 ms vs 1 394 predicho (+111,2 %, ×2,11; 706,94 tok/s); VRAM total 19 060 vs 19 047 MiB (+0,1 %); RAM WS 17 766,7 y privada 19 565,0 vs 20 811 MiB (−14,6 % / −6,0 %); decode 6,35/36,97 tok/s; carga 46 s. 12 GiB (`n_cpu_moe=17`): TTFT 28 643,4 ms vs 9 602 (×2,98; 72,65 tok/s); tasa efectiva implícita 13,52 GB/s vs 40,323; VRAM 12 310 vs 13 625 MiB (plan `fits=false`, cupo igual); RAM WS 16 413,4 y privada 13 923,4 vs 26 489 MiB; decode 8,49/8,74 tok/s; carga 25 s. Cuello bien clasificado; TTFT no transferible desde Qwen3; `llama-server` ignora MTP `blk.40` y manda la conv depthwise de capa 1 a CPU. |
| S-85 | Perfil Qwen4 calibrado (`MUT-L3`, `iter-83`) | `CostProfile::qwen4_iter82_node()`: GPU `4_786` mili-TFLOP/s, RAM efectiva `13_517` MB/s, CUDA `1,5 GiB`, baseline `1_354 MiB`; `for_architecture("qwen4*")` lo selecciona; `iter81_node` intacto (Plan A 23 591 ms / Plan B 1 252 ms); `as_str` devuelve `custom` si no coincide todo | `moev-core::placement`, `moev-prefill::placement`, `moev-node::placement_cli`, `evidence/iter83-qwen4-calibration.log` | 24 GiB: 2 944 ms vs 2 943,68 medidos (+0,011 %); 12 GiB: 28 644 ms vs 28 643,39 (+0,002 %). Es una calibración local de dos puntos y un prompt (2081 tok); no universal. |
| S-86 | Voto por vista y rango de QC `(altura, vista)` (`MUT-C1`, `iter-83`) | `on_vote` acepta bloque distinto a igual altura solo en vista estrictamente mayor (un voto por vista); `on_proposal` local lo permite si no hay `high_qc` en/por encima de la altura; `adopt_high_qc` compara `(altura, vista)`; `locked` sigue por `(hash, altura)` (MUT-C2 pendiente) | `moev-consensus/src/lib.rs`, `tests/adversarial_negative.rs`, `docs/ADR-030` | HotStuff-2 (ePrint 2023/397), DiemBFT y AptosBFT usan regla por vista/ronda; el guard por altura provocaba halt de liveness (incidente NOVAI). Tests nuevos cubren bloque nuevo tras view-change sin QC y QC en vista superior. |
| S-87 | Límites físicos del modelo Qwen4 (`iter-83`, literatura) | Tráfico ingenuo `tokens·k/E` = 387,18 GB = 65,03× los 5,95 GB de una pasada; `E[D(B)]` toca los 256 expertos a B=2081; con ubatch 512 (5 pasadas) 29,77 GB → 1,039 GB/s; cota CPU 17/41 capas ~204 GFLOP/s; PLE pesimista por filas únicas 1,16 s (readahead 34,8 µs) o 4,33 s (130 µs) | `scripts/sim_iter83_cost_profile.py`, `docs/AUDIT_ITER83.md`, `docs/ADR-029` addendum | La tasa 13 517 MB/s agrupa CPU+RAM; el modelo no separa ambos ni modela PLE SSD, capas híbridas, fallback de conv, splits ni decode. Próximo `MUT-L4` requiere medir `n_cpu_moe`/ubatch/caché PLE fría-caliente. |
| S-88 | Perfil `standard` Bonsai Q2_0 medido en CPU (`iter-84`) | 2× Xeon E5-2680 v4 (28C/56T), 223,9 GiB RAM, llama.cpp avx2 2.89.0 LM Studio (`-ngl 0`, `--no-warmup --no-webui`); GGUF de 2.556.640.128 B con sha256 `1f884aa5…a384d` verificado; contexto 2048/4096; `temperature=0`, `seed=42` | `evidence/iter84-bonsai-standard.log` (`f6db144a…be86b`, 4 747 B, 69 líneas LF, 0 CR) | 2 hilos: decode 1,94 tok/s, prefill 2,25 tok/s, WS 2 680 MiB (`-c 2048`); 4 hilos: decode 3,38–3,46, prefill 4,2–4,6, WS 3 048 MiB; 8 hilos: decode 5,03–5,55, prefill 8,2–9,2, WS 2 897 MiB; carga 4,6–4,7 s; chat corto 31 tok con `enable_thinking=false` en 5,42 s (TTFT 2,82 s). Determinismo de texto 2/2. **Límite:** host de 224 GiB, no probado en 4–6 GB ni FFI `BONSAI_FFI_STANDARD_PASS`; thinking por defecto deja `content` vacío con `max_tokens=64`; prefill lento. |
| S-89 | Guard de disco y hardlink de `bootstrap.sh` (`iter-84`) | `tiny` ≥6 GB, `standard` ≥8 GB, `high` ≥32 GB de disco libre, comprobado en caché y repo antes de descargar; modelo enlazado con `ln` desde caché a `models/` (fallback `cp` si cambia filesystem); `real-hardware.sh` selecciona el GGUF exacto del perfil y usa `-c 2048` en `llama-cli` | `bootstrap.sh`, `tests/acceptance/real-hardware.sh`, `evidence/iter84-bootstrap-dryrun.log` (`043a9520…7bc8e`, 1 451 B, 0 CR), `scripts/sim_iter84_bonsai_lock.py` | El umbral anterior de 4 GB no cubría 2,56 GB de caché + 2,56 GB de copia = 5,11 GB; el dry-run y `bash -n` pasan. **Límite:** no se ejecutó bootstrap completo en Windows ni hardlink en filesystem Linux real; umbrales son conservadores. |
| S-90 | Lock por rango de vista (`MUT-C2`, `iter-84`, `ADR-031`) | `LockedQC { hash, height, view }`; `apply_qc_commit` reemplaza el lock si `parent.height > lock.height` o (`==` y `qc_view > lock.view`); `on_proposal` exige extensión por altura y hash; `high_qc` mantiene rango `(altura, vista)` | `moev-consensus/src/lib.rs`, `tests/adversarial_negative.rs`, `tests/properties.rs`, `evidence/iter84-sim-bonsai-lock.log` (`f5a52f0d…4ca81`, 3 334 B, 0 CR) | 56/56 forks de igual altura con vista mayor convergen (viejo 0/56); 35/35 vistas no mayores dejan el lock intacto; quórum 3/4 pasa de 2 votos (halt) a 4 (progreso); invariante 10 000 QCs; proptest 256 casos. **Límite:** sin `justifyQC` explícito en la propuesta (se usa la vista del QC que dispara el lock); sin TLA+ ni red multi-máquina real. |
| S-91 | Regla OIM de ganancias como colateral (`MUT-E1`, `iter-85`, `ADR-032`) | `OimAuditParams`: `γ=1.000‰`, `d=900‰`, `κ=2.000‰`, `W=24 h` (`T_FRAUDE_SECS`); `p_ppm = ceil(1.000·κγ·r/(d·(B+E)))` (resolución ppm); arranque `p_j = min{1, κγ/(d(j+B/r))}`, `E_j=j·r`, primera tarea auditada; fianza mínima `B ≥ max(0,γ/d−1)·r` (112 mCU para `r=1 CU`); carga `κγ·86.400/(d·W)` mili-auditorías/día; factibilidad `f/d ≤ ε/γ` | `moev-core::audit` (`OimAuditParams`, `should_audit_ppm`), `scripts/sim_iter85_oim_collateral.py`, `evidence/iter85-sim-oim.log` (`ad4f0fce…a113`, 2 236 B, 34 líneas LF, 0 CR), `docs/AUDIT_ITER85.md §4` | `W=1 d`: 2,2222 auditorías/día; `W=7 d`: 0,3175/día; `p_min` a λ=200/2.000/20.000: 11,11/1,11/0,111‰ (`1 d`) y 1,587/0,159/0,0159‰ (`7 d`); arranque exacto 11,63/16,75/21,87 (`1 d`) y 15,95/21,08/26,26 (`7 d`) frente a aprox 12,22/17,34/22,46 y 16,55/21,66/26,78; margen peor −0,80 mCU/trabajo; exceso esperado 1 d −198.910 mCU (λ=200) y −1.999.796 mCU (λ=2.000); f=0,05 % factible, f=1 % no. **Límite:** juez racional `d=0,9`, sin colusión; no persistido/cableado al flujo de pagos del gateway; `W` no configurable en gateway. |
| S-92 | Bounty al delator y colateral de ganancias (`iter-85`, `ADR-032`) | `BountyPolicy::LEGACY` 200/0/800‰ y `WHISTLEBLOWER` 100/100/800‰ (auditor/delator/quema, exacto 1.000); `apply_verdict_with_bounty` valida política, auditor registrado y disjunción; `EarningsCollateralLedger` retiene lotes `T_FRAUDE_SECS` (24 h), `release_matured` libera, `slash_fraud` slashea lotes antiguos y reparte con `BountyPolicy` (polvo a quema); invariante `accrued = pending + withdrawable + bounties + burned` | `moev-core::audit`, `moev-core::credit`, tests `oim_colateral_bounty_y_muestreo_estratificado` y `earnings_collateral_lotes_ventana_slash_y_conservacion` | 3 lotes (7.000 mCU): vencido 1 lote → `pending=2.000`, `withdrawable=3.000`, slash 50 %=1.000 → auditor 200 + delator 200 + quema 1.600; conservación exacta. `apply_verdict` mantiene `LEGACY` por defecto. **Límite:** sin endpoint de depósitos/fianzas ni `SessionLog` de lotes; el gateway no liquida bounties todavía. |
| S-94 | Colateral persistente `COLS1` y replay ordenado (`iter-86`, `ADR-033`) | `KIND_COLLATERAL_SLASH = 14`; `COLS1` 112 B (magia 5 + challenge 32 + acusado 8 + auditor 8 + bandera 1 + challenger 8 + fracción 4 + slashed 8 + auditor 8 + delator 8 + quema 8 + ts 8 + política 6); `decode_strict` rechaza longitud/magia/bandera/política/reparto; `quote_slash` + `apply_recorded_slash`; gateway acumula `CLCR1` y reconstruye recorriendo `kind 3/14` en orden de append; dedup por `challenge_id` y `collateral_write_lock` | `storage.rs`, `credit.rs`, `bridge.rs`, `routes.rs`, tests `collateral_slash_record_roundtrip_replay_y_estricto` e `iter86_colateral_ganancias_slash_bounty_replay_y_poisoning` | 5.000 mCU pendientes → slash 100 % = 500 auditor + 500 delator + 4.000 quema; sin delator 500/0/4.500; polvo 1→0/0/1; replay fiel; `CLCR1` tardío tras `COLS1` no se slashea en replay (se libera íntegro a los 24 h). **Límite:** dos appends (`AUDV1`→`COLS1`) no transaccionales; sin retiro de bounties. |
| S-95 | Binding de auditor, desafío conocido y congelación de retirada (`iter-86`, `ADR-033`) | Con `audit_auditor_pubkeys` no vacío, `post_audit_verdict` exige `node_id` registrado y `pk_bytes` igual a su clave antes de `seen_verdicts.insert`; `FraudAttributed` exige desafío en `seen_challenges` con mismo acusado; sólo auditor registrado slashea; `CHALLENGE_TTL_SECS = T_FRAUDE_SECS` (24 h); `GET /v1/earnings/collateral/{node_id}` bloquea `release_matured` si hay desafío abierto del nodo; modo sin claves no slashea | `routes.rs`, tests E2E y unit de poda | Poison rogue 400 y auditor real 200; no registrado 400; `FraudAttributed` sin desafío 400; `Valid` no slashea; desafío a 23,9 h congela retiro maduro (`release_frozen_by_challenge=true`, `released_milli=0`) y el veredicto a 24,2 h slashea; TTL 24 h conserva desafíos el borde y poda a +1 s. **Límite:** desafíos en memoria no persistidos; reinicio pierde congelación; auditor registrado sin quórum de slash. |
| S-96 | Miri ppm 200 muestras y política de slash 100 % (`iter-86`, `ADR-033`) | `trials = if cfg!(miri) { 200 } else { 10_000 }`; banda ±15 % sobre `expected = trials/2` (p=500.000 ppm); `COLLATERAL_FRAUD_SLASH_MILLE = 1_000`; `BountyPolicy::WHISTLEBLOWER` 10/10/80 o 10/0/90 sin delator real; polvo a quema | `crates/moev-core/src/audit.rs`, `credit.rs`, `scripts/sim_iter86_collateral_wiring.py` | 50× menos llamadas BLAKE3 bajo Miri (10.000→200); P(banda ±15 %) ≈ 1,0 con 10.000 y 0,9661 con 200 bajo azar (PRF determinista en el test); reparto conserva 100 %. **Límite:** reducción de trabajo PRF, no medición de tiempo hasta el run de CI; delator autodeclarado (sybil contable). |
| S-97 | Desafío persistido `AUCH1` firmado (`iter-87`, `ADR-034`) | `KIND_AUDIT_CHALLENGE = 15`; `AUCH1` 205 B (magia 5 + `challenge_id` 32 + `receipt_hash` 32 + acusado/retador/receipt_ts/created_ts/seen_at `5×8` + pubkey 32 + firma 64); `decode_strict` valida longitud, magia, `challenge_id_for(...)`, disjunción, `can_challenge(receipt_ts, created_ts)` y firma Ed25519 estricta del retador; `AuditChallenge::verify_signature` reutilizado por `verify` | `storage.rs`, `audit.rs`, test `auch1_desafio_persistido_roundtrip_estricto_y_borde` | Roundtrip 205 B; rechazados magia, longitud, `challenge_id`, firma, pubkey, auto-desafío y ventana. **Límite:** `SessionLog` CRC-32 no tamper-proof; sin test de crash/torn-write. |
| S-98 | Persistencia durable antes del ACK, dedup y hidratación fresca (`iter-87`, `ADR-034`) | `QuotaReader::record_audit_challenge`/`audit_challenge_records`/`audit_challenge_count`; `challenge_write_lock` serializa check→append `AUCH1` (`spawn_blocking`, `sync_all`)→alta en `seen_challenges`; `from_quota` hidrata solo `now - seen_at <= TTL` con tope `MAX_AUDIT_EVENTS`; respuesta de challenge declara `challenge_persisted`, `persisted_kind=15`, `challenge_seen_at_secs` | `bridge.rs`, `routes.rs`, test E2E `iter86_colateral_ganancias_slash_bounty_replay_y_poisoning` | 3 desafíos persistidos/hidratados; re-post tras reinicio 400 sin `AUCH1` duplicado; freeze del nodo 13 y del lote tardío del nodo 7 sobrevive; `FraudAttributed` directo 200; `/v1/audit/status` publica contadores, `kind`, TTL y reglas. **Límite:** desafíos sintéticos de `/v1/audit/work` no persistidos; respuesta no firmada. |
| S-99 | Frescura TTL en veredicto, congelación y certificado (`iter-87`, `ADR-034`) | `const fn challenge_entry_fresh(entry, now) = now - seen_at <= 24 h`; `lookup_fresh_challenge` filtra en `post_audit_verdict` y `maybe_build_certificate` (con `now`); `challenge_freeze_open` usa el mismo predicado; desafío caducado → 400 en `FraudAttributed`, sin freeze y sin certificado | `routes.rs`, tests `challenge_entry_fresh_*`, `lookup_fresh_challenge_ignora_desafio_caducado_sin_podar` y simulación | En el borde `seen_at+24 h` aún fresco; a +1 s caducado y rechazado; hidratación descarta caducados; freeze cesa al expirar TTL. **Límite:** el TTL se mide desde `seen_at`, no desde `created_ts`; un desafío abierto al final de la ventana del recibo puede resolverse hasta 24 h después. |
| S-100 | Liberación estricta en el borde (`iter-87`, `ADR-034`) | `EarningsCollateralLedger::release_matured` libera solo si `now > ts + T_FRAUDE_SECS`; `FraudWindow::can_release_bond` también `>` (antes `>=`) y `EscrowLedger::release_if_unlocked` lo hereda; en el borde `can_challenge` sigue inclusivo | `credit.rs`, `audit.rs`, tests core de colateral y fianza, simulación `iter87` | `ts+24 h`: colateral libera 0 y fianza `BondLocked`; `ts+24 h+1 s`: libera 3.000 mCU / fianza 4.000; desafío y veredicto aceptados en el borde; ventana antigua 1 slot vulnerable (`p≈1,157×10⁻⁵`), nueva 0. **Límite:** el freeze por desafío abierto puede extender el bloqueo hasta 48 h. |
| S-101 | Simulación, durabilidad y límites de `iter-87` | `scripts/sim_iter87_challenge_persistence.py` normal y `-O` → `SIM_ITER87_PASS`; 1 append `AUCH1` firmado (205 B) + `sync_all` por desafío; referencia externa de 16 ms mediana por full sync en arXiv:2608.17176 (Apple M4; no medida local); EIP-2982 256 epochs = 98.304 s ≈ 27,31 h > 24 h MoEV | `evidence/iter87-sim-challenge.log` (19 líneas LF, 0 CR, 1 897 B, sha256 `06ad6e2a…01dcb`), `evidence/iter87-gates.log` (30 líneas LF, 0 CR, 2 249 B, sha256 `c3cce5b4…60ca0`) | Rejilla de reinicios 4/6 supervivientes con `AUCH1` (0/6 sin persistencia); borde y desafío viejo según diseño; gates fmt/clippy 0, core 147, gateway 111, build 0; CI se anota en LEDGER. **Límites:** dual-write `AUDV1`→`COLS1` (arXiv:2608.00501), sin retiro de colateral/bounties, auditor sin quórum, delator autodeclarado, `MUT-L4`/`MUT-V1`/B-4 y bloqueos externos. |
| S-102 | Recovery `AUDV1`→`COLS1` al arrancar (`iter-88`, `ADR-035`) | `recover_pending_collateral_slashes(quota, guard, cfg)` en `build_router`: decodifica `AUDV1` (`kind=4`) `FraudAttributed`; salta `challenge_id` en `collateral_slashes`; exige `auditor_node_id` en `audit_auditor_pubkeys` y firma Ed25519 válida; resuelve retador desde `AUCH1` (`kind=15`, aunque caducado) y usa `None` si no hay o es incoherente/muestreador/acusado/auditor; re-cotiza 100 % y persiste `COLS1` (`kind=14`) con `ts_secs` del veredicto; sin claves no hace nada | `routes.rs`, test E2E `iter88_recovery_audv1_sin_cols1_al_reiniciar` | 1 `COLS1` recuperado (500/500/4.000), nodo 8 con auditor no registrado intacto, segundo reinicio idempotente (0 recuperados, 1 persistido), conservación exacta. **Límite:** re-cotiza contra pendiente actual; un `CLCR1` tardío puede cambiar el importe frente al quote del crash (no hay outbox con importe fijado). |
| S-103 | Observabilidad y límites de crash (`iter-88`, `ADR-035`) | `AuditReplayGuard.collateral_slashes_recovered: AtomicU64`; `/v1/audit/status` publica `collateral_slashes_recovered`; log stderr con `COLS1` creados al arrancar; recovery síncrono O(`AUDV1`+`AUCH1`) en `build_router`, un append por hueco | `routes.rs`, `evidence/iter88-gates.log`, simulación `iter88` | Estado `recovered=1` tras primer reinicio y `0` en el segundo; coste modelado 20 000 decodes lineales (10 000+10 000), 0 I/O extra sin huecos. **Límites:** `SessionLog` CRC-32 no tamper-proof, sin test de inyección crash/torn-write, recovery síncrono puede retrasar arranques patológicos. |
| S-104 | Simulación y verificación de `iter-88` | `scripts/sim_iter88_recovery_slash.py` normal y `-O` → `SIM_ITER88_PASS`; modelo entero mCU; `arXiv:2608.00501` (límite dual-write), Transactional Outbox, ARIES (Mohan et al. 1992, DOI 10.1145/128765.128770), Idempotent Consumer, RocksDB crash recovery, Optimism/Arbitrum | `evidence/iter88-sim-recovery.log` (11 líneas LF, 0 CR, 809 B, sha256 `e7a0c5bc…4353`), `evidence/iter88-gates.log` (30 líneas LF, 0 CR, 2 249 B, sha256 `d2b99641…4a9d`) | Recovery 1 `COLS1`, idempotencia, sin recovery pérdida 5.000·p, sin `AUCH1` 10/0/90, ventanas pre/entre/post, coste lineal; gates fmt/clippy 0, core 147, gateway 112 (31+81), build 0; CI se anota en LEDGER. **Límites:** auditor sin quórum de slash, delator autodeclarado, sin retiro de colateral/bounties, `MUT-L4`/`MUT-V1`/B-4 y bloqueos externos. |
| S-93 | Muestreo estratificado y riesgo por valor (`iter-85`, `ADR-032`) | `allocate_stratified_samples(budget, strata)`: mínimo 1 muestra por estrato no vacío si el presupuesto alcanza y resto proporcional a `count·cost_milli·max(risk_mille,1)` con resto mayor determinista, topes `count`; `risk_factors_for_value(cu_used_milli)`: `high_value_mille=min(1.000, cu_used_milli/1.000)`, `HIGH_VALUE_FULL_CU_MILLI=1.000.000` (1.000 CU); gateway `receipt_audit_decision` usa ese riesgo y `GET /v1/audit/status` publica OIM/bounty/estratificación | `moev-core::audit`, `moev-gateway::routes`, test `receipt_audit_decision_pondera_valor_por_cu`, `scripts/sim_iter85_oim_collateral.py` | 40 CU → `p=20‰`; 900 CU → `p=29‰`; estratos 95/5 con presupuesto 2/10/20/50 → `[1,1]`/`[9,1]`/`[19,1]`/`[49,1]` (generación ≥1; pool único ≈0/0/1/2); riesgo 10× con presupuesto 50 → `[45,5]`. **Límite:** presupuesto estratificado no persistido/cableado al gateway; solo el riesgo por valor se aplica; los demás factores `S-15` requieren estado por trabajador. |
