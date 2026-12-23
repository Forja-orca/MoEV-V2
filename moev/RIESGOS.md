# RIESGOS.md — Registro de riesgos de MoEV v1.1

Formato: Riesgo → Probabilidad → Impacto → Mitigación → Detección.

| ID | Riesgo | Prob. | Impacto | Mitigación | Detección |
|---|---|---|---|---|---|
| R-1 | Fracción de flota con TEE demasiado pequeña para sostener demanda Tier A | Alta | Medio: sesiones sensibles en cola o rechazo | Tier A como recurso escaso con precio ×1,25 y reserva por planificador; Tier B/C como fallback con consentimiento explícito; medición de oferta atestada en la DHT | Métrica `moev_tee_offer_ratio` y tasa de rechazo por tier (F4) |
| R-2 | Overhead TEE fuera del rango 5–15 % en workloads reales (paginado de enclave, KV grande) | Media | Medio: presupuesto de tabla 12 para Tier A impreciso | Benchmark TEE propio en F4 antes de prometer cifras; recalibrar `S-9` y regenerar tablas con `calculos_moev.py` | Benchmarks F4 comparados contra 5–15 % |
| R-3 | No determinismo de punto flotante entre GPUs marca fraude falso | Media | Alto: slashing injusto destruye confianza de la red | Comparación solo sobre Int8 con umbral de tolerancia; veredicto por comité de 3 auditores disjuntos; penalización al auditor falso | Ratio de veredictos "indefinido" por GPU/firmware (F3) |
| R-4 | blst (C) no compila en alguna plataforma objetivo (MinGW/armv7) | Media | Bajo: retraso, no arquitectura | Fallback normativo Ed25519-vector QCs (ADR-004); CI compila las tres familias antes de aceptar atajos | CI de plataforma roja |
| R-5 | Colusión organizada ejecutor-auditor o entre etapas | Baja | Alto: CU inflado silencioso si supera todas las capas | Beacon no anticipable + disjunción + redundancia en espejo + señal de colusión (risk ×1,5) + slashing colectivo; el EV sigue negativo (§7.4) | Patrones de desviación sistemática entre pares repetidos |
| R-6 | Churn alto (abandonos) degrada la fiabilidad prometida | Alta | Medio: cola y sesiones reparadas | r_s ≥ 2 en producción, réplicas precalentadas, histéresis de scores, admisión ralentizada bajo vendaval | p95 de reparaciones por sesión y tabla de fiabilidad medida vs §9.6 |
| R-7 | Granjas Sybil con IPs rotadas y benchmarks legítimos | Media | Medio: presión sobre pools y sobre cuotas de guardianes | Fianza 10 CU por identidad, diversidad AS, límites de admisión por época, honestidad económica (un Sybil honesto es un nodo) | Clústeres de perfiles correlacionados en la DHT |
| R-8 | Adopción insuficiente (red < 100 nodos efectivos) | Media | Alto para la clase alta; bajo para 8B | Modo degradado RD4 (nunca termina en fallo); arranque federado de guardianes; crédito de onboarding | Conteo de nodos vivos y comités viables por región |
| R-9 | Dependencia de CI externa para Windows/Android nativos | Cierta hasta que existan runs verdes | Bloqueante solo para la DECLARACIÓN de fase terminada, no para el código | El código compila (cargo check) para windows-msvc, android-aarch64 y armv7 en este entorno; la CI activa de raíz (`.github/workflows/ci-raiz.yml`, el legacy `ci.yml` quedó archivado en `docs/historial/`) ejecuta `consensus`, `gates`, `linux-aarch64`, `windows-msvc`, `miri` y `cargo-audit` | Runs verdes del workflow en GitHub Actions |
| R-10 | Deriva entre especificación y código | Media | Alto: cifras prometidas no sostenidas por el motor | Los benchmarks de F5/F6 fijan seeds, versiones y hashes; cada PR que toca la ruta crítica cita la tabla de presupuesto que verifica | CI de benchmarks con regresión > 5 % bloqueante |
| R-11 | Regulación de incentivos/tokens en jurisdicciones concretas | Baja–Media | Medio para el despliegue comercial | CU es crédito de uso interno (no moneda); el despliegue por jurisdicción es decisión operativa fuera del alcance del protocolo | Asesoría legal en F6 (fuera del repo) |
| R-12 | El almacenamiento frío se convierte en punto de cuello para migraciones | Baja | Medio: reconstrucciones lentas | Réplicas r_e = 2 de expertos calientes; migración off-path; precalentamiento | p95 de tiempo de migración (F5) |
| R-13 | Privacidad Tier B sobreestimada por usuarios ("creo que es privado") | Media | Medio reputacional | Documentación explícita de la debilidad (§7.5); el cliente marca el tier por sesión y la UI no permite confusión entre tiers | Revisión de documentación en F6; telemetría de tiers elegidos |
| R-14 | El protocolo HotStuff mal implementado (corto-circuitos de seguridad) | Media | Alto: historiales divergentes, slashing arbitrario | Pruebas de propiedad sobre intersección de QCs y no-doble-finalización; fuzzing del decoder de consenso; revisión externa en F6 antes de RC | Suite de propiedades F2; auditoría externa F6 |
| R-15 | Igualdad bit a bit entre camino por lotes y secuencial (cuantización Int8) | Mitigada por diseño | Medio: el test de igualdad de F1 sería probabilístico | Escala de cuantización FIJA declarada en el modelo (S-34): la función es idéntica para cualquier número de filas; el mandato de no usar mul_add fuera de funciones compartidas está en comentarios de código; en producción la tolerancia Int8 aplica (§11.4, R-3) | Test de igualdad de selftest verde en x86_64, aarch64-QEMU y armv7-QEMU |
| R-16 | Harness de fuzzing con bugs propios contamina la señal | Ocurrió (panic `rest[32]` en verify_merkle_proof, 2026-12-07) | Bajo: dispara falsos "crashes" de la librería | Regla: el harness se revisa antes de cada corrida y cualquier crash se clasifica como librería o harness con el artefacto adjunto; el reporte nunca mezcla ambos | fuzz-resultados.txt con clasificación explícita |
| R-17 | CI externa imposible desde el sandbox (sin credenciales/docker) | Gestionada | Alto si no se resuelve: Fase 1 no puede cerrarse | Camino B ejecutado (workflow 8 jobs validado YAML + comando/fecha/criterio de pase en ESTADO-FASE1 §5); responsable humano nombrado | El job `linux-x86_64` verde con URL adjunta es el hito que degrada este riesgo |
| R-18 | Pérdida de código por reciclaje del sandbox | OCURRIDO 2026-12-08 (perdidos moev-core/src, ffi, node, benches, fuzz, scripts) | Alto: resetea la verificación de Fase 1 | Reconstrucción guiada por el fichero de propiedades superviviente como especificación; TODO entregable bajo download/ (persistente); push del repo quita la dependencia del sandbox | verificacion-post-rebuild.txt verde + git push (elimina la clase de riesgo) |

- R-16bis (iter-7): el diagnóstico del release-only (T1) confirmó que el
  único fallo release real fue el harness F1-2 (test mal formulado),
  corregido en iter-5; el resto era duración (1000 casos fijados por
  prop_config, S-49). Mitigación: suite release completa en background con
  `--test-threads=2` y log persistente (evidence/prop-release-full.log).

- R-17b (v1.3-diseño): el Agente Reactivo NO puede auto-promoverse de stage
  (operational_stage vive en config versionada del operador). Mitigación
  activa: stage 1 observe-only compilado como default y el executor deniega
  ejecutar en stage 1 (ExecError::ObserveOnly, test stage1_nunca_ejecuta).
- R-18b (v1.3-diseño): sensores mentirosos (NaN, fuera de rango, campos
  extra) envenenarían el árbol de fallos. Mitigación: MetricSnapshot con
  serde deny_unknown_fields + validate() (finito/rango) + la violación se
  registra en el ledger (SchemaViolation) y la iteración no clasifica.
- R-19 (v1.3-diseño): la aplicación kernel de nftables/seccomp/landlock no
  es verificable en el sandbox de desarrollo (sin root/CAP_NET_ADMIN). El
  motor declara S-51: scripts entregados, LÓGICA testada, aplicación y test
  en vivo = tarea del host objetivo (ISOLATION_MATRIX §5).
- R-20 (iter-9, EVIDENCIADO): eclipse Sybil en moev-dht — la sonda insertó
  58 identidades gratuitas y desplazó a los 5 legítimos más cercanos
  (evidence/pentest-caos.log). Mitigación propuesta (ISS-3): perfiles
  firmados + antigüedad mínima + rate-limit por prefijo. PROHIBIDO afirmar
  resistencia Sybil hasta cerrar el issue.
- R-21 (iter-9, EVIDENCIADO): truncado de cola de la cadena de receipts
  indetectable por verify_chain solo (ISS-1). Mitigación: anclar root
  esperado en ledger y comparar en cada lectura.
- R-22 (iter-9): firmware ESP32 es skeleton NO COMPILADO (sin toolchain
  xtensa en sandbox); el pinning de esp-hal/esp-wifi es placeholder. Riesgo
  de incompatibilidad de API al desbloquear.
- R-23 (iter-9): el MTTR del breaker se midió en reloj SIMULADO (ventana
  3600 s); en producción el MTTR real puede diferir. Campaña con procesos
  reales pendiente (roadmap CHAOS_PLAN.md).
- R-24 (iter-10): el ASN del perfil es AUTO-DECLARADO — un atacante con
  múltiples ASNs (redes distribuidas) vuelve a poder eclipsar. Mitigación
  roadmap: attestación criptográfica de ASN (S-54).
- R-25 (iter-10): la tolerancia de prost a prefijos decodificables permite
  "mensajes cortos válidos" (7/47 en la sonda) — no es un crash, pero
  endurece la puerta si el codec pasa a estricto.
- R-26 (iter-10): el ancla vive junto a la cadena; si un atacante compromete
  AMBOS (cadena + ancla + clave de sesión), el anclaje no protege. La clave
  de sesión debe residir fuera del almacén de receipts.


## R-24b (iter-11): release como perfil de batería — riesgo de drift debug↔release

Las propiedades de consenso (1000 casos con ed25519 por caso) solo caben en el
presupuesto del sandbox en RELEASE (~40 s); en debug exceden 60 s por propiedad y
provocaron el falso «deadlock» ISS-4 (D-23). Riesgo: un cambio futuro puede compilar
solo en debug (o solo en release) y la batería release no lo vería — o al revés.
Mitigación: `cargo clippy --workspace --all-targets --release` + `cargo check
--workspace` (debug) se ejecutan en cada iteración; cualquier suite nueva debe medir
su presupuesto en ambos perfiles antes de sumarse a la batería.

## R-25 (iter-12): dependencias del pipeline de verificación en el sandbox

1. El egreso externo del netns (T1) depende del relay userspace (S-56): si el
   sandbox pierde /tmp compartido o cambia el broker, la verificación deja de
   ser reproducible; en host real la ruta es veth+forward (más corta y sin
   bypass unix-socket).
2. QEMU mainline NO tiene máquina esp32 (`unsupported machine type`, verbatim
   en esp32-qemu-iter12.log): toda verificación de firmware exige el fork de
   Espressif o hardware; el CI no puede asumir QEMU upstream.
3. Fuentes externas (ipinfo.io) sin contrato: la attestación ASN debe
   funcionar con degradación controlada si la fuente cae (lookup → None →
   LookupFailed, no aceptación por defecto).

## R-26 (iter-14): TCB del relay de egreso y firma de release

- El broker endurecido es TCB: un bug de parser/allowlist es un hueco. Mitigado
  con fuente única (D-28) y token por conexión; el fuzz del protocolo del
  broker queda como trabajo futuro (el protocolo es de 80+6 bytes binarios).
- Firma de release con par ad-hoc: la identidad de producción requiere
  HSM/OIDC del operador (coste: soporte de firma en su infra).
- cosign latest rompió la CLI local dos veces (rc-iter14.log): pinnear la
  versión del firmante en el procedimiento de release.

## R-27 (iter-15): operación continua 24 h imposible en sandbox reciclable

El sandbox se recicla entre iteraciones y los procesos lanzados NO
sobreviven al cierre del turno: R1 (24 h continuas) no puede completarse
aquí ni dejarse «corriendo entre iteraciones». Mitigación: harness real
reanudable `scripts/soak_cluster.py` (el driver heredado `scripts/r1_driver.sh`
no está presente en `v2-stage/moev/scripts/`; `soak_cluster.py` ejecuta la
verificación real Ed25519 fail-closed con checkpoints JSONL). Desbloqueo real:
VM dedicada con uptime ≥24 h (coste: ~1 vCPU/2-4 GB por 24 h; responsable:
operador). Riesgo residual: el claim de continuous operation 24 h permanece
NO VERIFICADO hasta entonces.

## R-28 — Persistencia del log de transparencia (`RFC-6962-BLAKE3`)

El log de transparencia en memoria (`MAX_TRANSPARENCY_LEAVES = 65.536`) opera
en modo **fail-closed** (`503` al llenar el tope), pero sigue siendo volátil
(`log_persisted: false`): un reinicio reinicia `tree_size = 0`. Pendiente de
persistencia append-only en `.moevlog` con marca alta monotónica.

## R-29 — curve25519-dalek 4.1.3 (RUSTSEC-2026-0620) bloqueada upstream

El audit marca RUSTSEC-2026-0620 (bug del backend AVX-512 de
curve25519-dalek). La actualización a >=5.1.0 NO es posible hoy: ed25519-dalek
2.2.0 (última 2.x) aún depende de curve25519-dalek 4.x (`cargo update` →
"Locking 0 packages"). El backend afectado (avx512) NO se compila en este
workspace (ed25519-dalek con default-features = false). La advisory queda
aceptada y documentada en .cargo/audit.toml con su justificación. Revisar en
cada iteración si ed25519-dalek publica soporte de dalek >=5.1 (coste: bump
de ed25519-dalek + re-verificación del suite de receipts; responsable:
siguiente iteración de mantenimiento).

## R-30 — quick-xml 0.30.0 (RUSTSEC-2026-0194 / -0195) bloqueada en `eframe 0.29`

`cargo audit` (activado en CI en `iter-62`) detectó dos advisories `7.5` en
`quick-xml 0.30.0` (DoS por namespaces y tiempo cuadrático en atributos
duplicados, parcheadas en `>=0.41.0`). Traza exacta en `Cargo.lock`:
`moev-desktop` → `eframe 0.29.1` → `egui-winit 0.29.1` → `accesskit_winit 0.22.4`
→ `accesskit_unix 0.12.3` → `atspi-common 0.6.0` → `zbus-lockstep 0.4.4` →
`zbus_xml 4.0.0` → `quick-xml 0.30.0`. Solo afecta al stack de accesibilidad
local AT-SPI D-Bus en Linux de `moev-desktop`; ningún crate de servidor/consenso
ni entrada XML no fiable pasa por `quick-xml 0.30.0`. `wayland-scanner` ya
resuelve `quick-xml 0.41.0`. Aceptadas temporalmente en `.cargo/audit.toml`
(revisión `2027-03-12`) hasta la iteración dedicada de migración breaking
`egui 0.29 → 0.38` (Dependabot PR #7).

## Estado `R-13` y `B-9` (`iter-61`–`iter-62`)

- **`R-13` (privacidad Tier B sobreestimada):** mitigado por diseño en `iter-61`
  ([`docs/ADR-025-privacy-tiers-honest-threat-model.md`](docs/ADR-025-privacy-tiers-honest-threat-model.md)):
  `TierA` falla cerrado sin quote TEE real, y `TierB`/`TierC` exponen
  `privacy_disclosure` explícito tanto en `/health` como en
  `/v1/chat/completions` (`arXiv:2507.16372`, `arXiv:2606.16461`).
- **`B-9` (prueba física en 2 máquinas LAN):** **cerrado parcialmente** para
  2 hosts físicos en cable directo `100BASE-TX` (`192.168.1.128` Windows 11 ↔
  `192.168.1.50` Ubuntu 26.04, `94,23/94,51 Mbps`, handoff TCP `86,61 ms`,
  consenso LAN y RPC `2w`), documentado con salidas literales y 8 límites
  honestos en [`docs/INFORME-B9.md`](docs/INFORME-B9.md). Siguen abiertos:
  WAN real (>2 hosts), `GPU_T4↔GPU_T4` en vivo (`iter-58c`), `GpuL4`/`GpuA100`,
  TEE hardware real, `ConjFormer`, decodificación especulativa multi-host sobre
  QUIC TLS 1.3 y soak continuo de 24 h (`R-27`).
