# SILENCIO.md — histórico de afirmaciones prohibidas

Las filas de iter-9 las añade el orquestador tras verificar los logs; este archivo lo inicia B1 con el bloque retroactivo de iter-8.

## SILENCIO RETROACTIVO de iter-8 (añadido en iter-9)

| Afirmación de iter-8 | Por qué está prohibida | Desbloqueo |
|---|---|---|
| "moev-agent COMPLETO" | "Completo" implica C1–C7 + integración; C6 (integración con motor) y golden dataset no verificados en iter-8 | Golden dataset ≥50 fallos con matriz ≥95% + integración testeada con motor base |
| "observe-only no requiere ejecutar nada" | Es predicción de producción, no observación real | Log de despliegue observe-only ≥1 h con 0 acciones y 0 falsos positivos |
| "Prohibiciones por construcción y testeado" | Faltaba test de intento de shell/socket/escritura (no basta que el enum no los tenga) | Test con shell → exit ≠0, socket → Denied, /etc → WriteDenied, logs firmados |
| "nftables-moev.sh y seccomp-moev.json entregados" | Entregar script ≠ aplicarlo | nft list ruleset con policy drop + journalctl con BLOCKED |
| "Fuentes: bcinr-logic/selfheal (S-50)" | Fuente no localizable ≠ fuente | URL/DOI/repositorio verificable, o retirar cita |
| "Puerta de CI sin fallo al corte" | "Sin fallo al corte" ≠ pasó | Log con test result: ok |
| "Prefill-first construido" (implícito) | PREFILL_LIMITS.md dice 128K ≤30 s solo a ≥1 Gbps | Log a 100 Mbps o declarar régimen |

## SILENCIO de iter-9 (orquestador, verificado contra logs)

| Afirmación prohibida en iter-9 | Por qué | Desbloqueo |
|---|---|---|
| "Red de chips validada" | Nivel 1 ejecutado solo entre 2 procesos Linux loopback (no placas); Nivel 2 sin ESP32-S3; Nivel 3 sin nodo 2 GB ni 0.5B Q2_K ejecutado | Nivel 1 con placas ESP32 reales (espup+espflash, log PIPELINE OK en hardware); Nivel 2: 7 placas; Nivel 3: nodo 2 GB + ggml Q2_K ~300 MB |
| "El motor es seguro" / "resistente a Sybil" | DHT Sybil/eclipse NO DETECTADO (ISS-3): 58 Sybil aceptados, 5/5 más cercanos Sybil, 5 legítimos desplazados (evidence/pentest-caos.log) | Control de admisión: perfiles firmados + antigüedad mínima + rate-limit por prefijo; luego re-ejecutar sonda |
| "Cadena de receipts inmune a truncado de cola" | verify_chain NO detecta truncado de cola (ISS-1): la cadena restante es internamente consistente | Anclar root esperado en ledger y comparar en cada lectura; re-ejecutar sonda |
| "La red (kernel) está cerrada" | nftables NO COMPROBADO: sin binario nft ni CAP_NET_ADMIN (evidence/ENTORNO.md, evidence/seccomp-nftables.log) | Host con root: nft -f config/nftables-moev.sh + nft list ruleset + journalctl con BLOCKED |
| "Windows/Android aplican la política (WFP/VpnService)" | No existe la plataforma | Test en Windows/Android reales con log ALLOWED/BLOCKED |
| "Firmware ESP32 funciona" | Skeleton no_std NO COMPILADO (sin toolchain xtensa) ni ejecutado | espup + cargo +esp build + espflash en placa; log PIPELINE OK seq=<n> hash |
| "0.5B Q2_K en nodo 2 GB cumple prefill" | No ejecutado (no hay motor de inferencia ni nodo 2 GB dedicado) | Build llama.cpp + gguf Q2_K + log prefill→KV→receipt |
| "Cero errores" / "motor robusto a todo" | Pentest con 2 NO DETECTADOS abiertos (ISS-1, ISS-3); caos solo 5 escenarios in-proceso | Cerrar ISS-1/ISS-3 + 20 escenarios con procesos reales + microVM Kali |
| "Fue más rápido gracias a subagentes" sin números | Prohibido sin PARALELISMO.md | Medido: evidence/PARALELISMO.md (speedup real 1.59x del lote B; cargo serializado) |
| "MTTR del breaker <30 s en producción" | Medido en reloj SIMULADO del planner (ventana 3600 s) — nota honesta en chaos-5 | Campaña con procesos reales y reloj de pared |
| "clippy 0 en iter-9" | No se ejecutó clippy en esta iteración | cargo clippy --workspace -D warnings con log |

## SILENCIO de iter-10 (orquestador, verificado contra logs)

| Afirmación prohibida en iter-10 | Por qué | Desbloqueo |
|---|---|---|
| ~~"Pentesting 13/13 DETECTADO"~~ **LEVANTADA en iter-11**: decode_strict (codec estricto) rechaza 47/47 + node_id cero; sin PARCIAL colgando (ver SILENCIO iter-11) | — (criterio cumplido) |
| ~~"Firmware ESP32 compila"~~ **PARCIALMENTE LEVANTADA en iter-11**: `cargo +esp check -Z build-std=core,alloc --target xtensa-esp32-none-elf` exit 0 (frío+release) con esp-hal =1.0.0-rc.0 + esp-wifi 0.15.1 (esp32-check-iter11.log). El hardware/flasheo sigue SILENCIO | flasheo + ESP-NOW real |
| ~~"Puertas aplicadas con BLOCKED real en alguna plataforma"~~ **LEVANTADA en iter-11**: iptables 1.8.10 (apk Alpine) + loader musl dentro de unshare -rn → DROP con contador del kernel (3 pkts) = BLOCKED + allowlist ALLOWED (iptables-netns.log). Egreso externo del netns: NO COMPROBADO | veth + forward en host |
| "El motor es seguro" | caos 20/20 + codec estricto CUMPLIDOS en iter-11; la campaña Kali/microVM sigue pendiente (mantener la cautela: «seguro» sin Kali solo con cualificador explícito) | microVM Kali (roadmap) |
| "Resistencia Sybil garantizada" | ASN auto-declarado (sin attestación); PoW calibrable 2⁰..2⁴ | Attestación de ASN + calibración operativa |
| "Detector de skew 5 s validado en producción" | Implementado en el Monitor con reloj simulado en tests | Despliegue con relojes reales |
| "MTTR del breaker <30 s real" | Reloj simulado (S-53, ventana 3600 s) | Campaña con procesos reales |
| "Caos 20/20" | 10/20 escenarios con log verde | 10 escenarios restantes del CHAOS_PLAN |
| "Suite completa del workspace verde" | ISS-4: prop_view_change_preserves_prefix con deadlock (CPU 0, también en aislado) — código preexistente de consenso | Depurar el bucle de view-change (patrón F1-4) y re-ejecutar batería |


## SILENCIO iter-11 (2026-12-09)

### Afirmaciones PROHIBIDAS tras esta iteración (y su causa)

1. «Resistencia Sybil segura contra spoofing de ASN ENTRE identidades
   distintas» — PROHIBIDO. Causa: el ASN sigue siendo auto-declarado
   (S-54); solo la coherencia POR node_id está verificada (caos 13,
   AsnMismatch DETECTADO). Desbloqueo: attestación Ed25519 {asn, ip, ts} +
   reverse DNS (asn.cymru.com) o RPKI, con log de verificación real.
2. «Red de chips ESP32 validada en hardware» — PROHIBIDO. Causa: solo
   `cargo check` exit 0 (frío+release) del source del skeleton para
   xtensa-esp32-none-elf (esp-hal =1.0.0-rc.0 + esp-wifi 0.15.1, -Z
   build-std=core,alloc); sin flasheo ni hardware ni API real de ESP-NOW.
   Desbloqueo: esp32-check-iter11.log → ESP32_UNLOCK paso a paso.
3. «Egreso externo filtrado dentro del netns» — PROHIBIDO. Causa: el netns
   recién creado no tiene rutas externas ni DNS (exit 6 de curl); el
   BLOCKED/ALLOWED real (contador del kernel: 3 pkts dropeados) se midió
   con listeners loopback en 443/8000. Desbloqueo: veth + forward en el
   host (CAP_NET_ADMIN del host, imposible sin sudo).
4. «Attestation de ASN disponible» — PROHIBIDO (causa = regla 1).

### Lo que SÍ se afirma en esta iteración (con log)

- ISS-4 CERRADO como falsa alarma: release 5/5 en 40 s con
  `--test-threads=1` (comando del mandato); el «deadlock» era presupuesto
  de debug (D-23). Batería `cargo test --workspace --all-targets
  --release` = criterio B1.
- Caos 20/20 con logs fallo→detectado→acción→verificado
  (pentest-caos-iter11.log; escenarios 11-20 nuevos, 1-10 conservados).
- Pentesting 13/13: gate estricto protobuf DETECTADO 47/47 + node_id cero
  DETECTADO; sin PARCIAL colgando (decode_strict: longitud mínima +
  verificación canónica de re-encode + ASN 0 reservado RFC 7607).
- Puertas de egreso BLOQUEADO_REAL en netns con iptables 1.8.10 (apk Alpine
  + loader musl): contador de paquetes del kernel como evidencia.
- ESP32: el source del skeleton COMPILO para xtensa con el pinning
  documentado (3 alternativas probadas, la fallida incluida, con errores
  exactos).
