# ITERACION-10-ESTADO.md — bugs de seguridad cerrados, plataformas verificadas, cobertura ampliada

Fecha: 2026-12-09. Orquestador + subagentes B2/B3. Regla epistémica: lo no
comprobado no se afirma (evidence/SILENCIO.md tiene las filas iter-10).

## 1. Tabla crítica final (Afirmación / Log / Estado)

| Afirmación | Log que la respalda | Estado |
|---|---|---|
| ISS-1 cerrado: truncado de cola DETECTADO por ancla firmada | evidence/pentest-caos-iter10.log (receipt_tail_truncation DETECTADO, anchor_forged DETECTADO) | COMPROBADO |
| ISS-1 propiedad: truncados siempre detectados | evidence/tests-iter10.log + regresion-iter10.log (prop_anchor_detects_truncation, 1000 casos, exit 0) | COMPROBADO |
| ISS-3 cerrado: Sybil/eclipse BLOQUEADO (PoW 2⁴ + tope ASN + k-diversos) | evidence/pentest-caos-iter10.log (58/58 sin minar rechazadas; 2 Sybil en bucket objetivo <5; 0 desplazados) | COMPROBADO |
| ISS-3 propiedad: 100 Sybil no superan el tope | prop_sybil_capped_by_asn, 1000 casos exit 0 | COMPROBADO |
| Clippy 0 errores (-D warnings + pedantic + nursery) | evidence/clippy-iter10.log (exit 0; allows D-19 solo en tests) | COMPROBADO |
| ESP32 firmware cargo check | evidence/esp32-check.log (target ausente + pinning no resoluble) | NO COMPROBADO |
| nftables/WFP/VpnService | evidence/plataformas.log (unshare -rn con CAP_NET_ADMIN pero sin binario iptables; ni WSL/wine/adb) | NO COMPROBADO |
| Pentest ≥10/12 DETECTADO/BLOQUEADO | evidence/pentest-caos-iter10.log: 12 DETECTADO/BLOQUEADO + 1 PARCIAL (protobuf tolerado sin panic) | COMPROBADO |
| Caos ≥10/20 con log verde | pentest-caos-iter10.log: 7 escenarios agente+consensus + receipts replay + KV corruption (relay) = 10 con veredicto | COMPROBADO |
| Golden dataset 100 escenarios ≥95 % | pentest-caos-iter10.log (aciertos=100/100 precision=100%) | COMPROBADO |
| Root de selftest intacto post-cambios | evidence/regresion-iter10.log (SELFTEST OK root=eb66a86cc9321ed3, host x86) | COMPROBADO |
| Fase 1 sigue cerrada post-cambios | regresion-iter10.log (1000 casos ×13, release 12/13... ver log: 13 passed ok) | COMPROBADO |
| Seccomp aplicado | evidence/seccomp-nftables.log (iter-9, sin cambios de plataforma) | COMPROBADO |
| Suite workspace completa verde | evidence/tests-iter10.log: 9 suites ok antes del estancamiento en consenso | PARCIAL — ISS-4 abierto (deadlock preexistente, aislado reproducible) |

## 2. SILENCIO OBLIGATORIO (extracto — completo en SILENCIO.md)

| Afirmación prohibida | Causa | Desbloqueo |
|---|---|---|
| "Pentesting 13/13" | protobuf PARCIAL (tolerancia prost documentada) | codec estricto |
| "Firmware ESP32 compila" | target xtensa ausente + pinning esp-hal/esp-wifi no resoluble | espup + pinning real |
| "Puertas con BLOCKED real" | sin binario iptables/nft ni en netns | iptables estático o host root |
| "El motor es seguro" | caos 10/20, sin microVM Kali, ASN auto-declarado | cerrar SILENCIO completo |
| "Resistencia Sybil garantizada" | ASN auto-declarado | attestación de ASN (S-54) |
| "MTTR breaker real <30 s" | reloj simulado (S-53) | procesos reales |
| "Caos 20/20" | 10/20 | 10 escenarios restantes |

## 3. Componentes (estado)

- **Integridad de receipts**: ancla firmada (ChainAnchor) — COMPROBADO.
- **DHT con admisión**: PoW + ASN cap + closest_diverse — COMPROBADO (ASN
  auto-declarado: R-24).
- **Puertas**: user-space COMPROBADO (iter-9); seccomp COMPROBADO; kernel/
  WFP/VpnService NO COMPROBADO.
- **Firmware ESP32**: skeleton + hallazgo B2 (pinning no resoluble) — NO
  COMPROBADO con desbloqueo exacto en esp32-check.log.
- **Robot**: guarded stage 2, dataset 100/100 — sin cambios operativos.

## 4. Gobierno actualizado

CHANGELOG 0.2.4 · DECISIONES D-19..D-22 · RIESGOS R-24..R-26 · SUPUESTOS
S-54/S-55 · ISSUES.md (ISS-1/ISS-3 CERRADOS) · SILENCIO.md · PARALELISMO.md ·
ENTORNO.md (nota iter-10) · evidence/tests-iter10.log · evidence/clippy-iter10.log ·
evidence/pentest-caos-iter10.log · evidence/regresion-iter10.log ·
evidence/esp32-check.log · evidence/plataformas.log
