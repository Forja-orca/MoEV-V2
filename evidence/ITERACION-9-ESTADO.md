# ITERACION-9-ESTADO.md — cierre de Fase 1, silencio retroactivo, pentest/caos

Fecha: 2026-12-09. Orquestador + lote B (5 subagentes). Regla epistémica:
lo no comprobado no se afirma; se declara en SILENCIO OBLIGATORIO con causa
y desbloqueo (evidence/SILENCIO.md).

## 1. Lo cerrado con log (COMPROBADO)

| Afirmación | Log que la respalda | Estado |
|---|---|---|
| Fase 1 del motor cerrada (1000 casos ×12 propiedades, release+dev) | evidence/prop-1000.log (12/12 ok, 0.97 s / 31.7 s) | COMPROBADO |
| BUG F1-4 hallado y corregido (run_until infinito) | prop-1000.log + comentario en crates/moev-core/src/verify.rs | COMPROBADO |
| T3 QEMU arm64+armv7 con exits REALES, root intacto eb66a86c | evidence/qemu-t3-v2.log (SELFTEST OK ×2, PIPESTATUS) | COMPROBADO |
| Miri 4/4 stages exit 0 (post-fix) | evidence/reverify-post-f14.log | COMPROBADO |
| T4 fuzz 3×10⁶ exit 0 (post-fix) | evidence/reverify-post-f14.log | COMPROBADO |
| Robot en guarded con criterio ≥95 % (100 % en 70 escenarios) | evidence/golden-dataset.log + agent-tests.log (D-15) | COMPROBADO |
| Sandbox impide shell/sockets/binarios (5 intentos rechazados) | evidence/sandbox-observe-only.log (exit 0) | COMPROBADO |
| Observe-only: 0 acciones ejecutadas | evidence/sandbox-observe-only.log | COMPROBADO |
| Puertas user-space: BLOCKED×2 + ALLOWED×1 con TCP real | evidence/puertas-egreso.log | COMPROBADO |
| Seccomp aplicado sin privilegios (execve/socket → EPERM) | evidence/seccomp-nftables.log (baseline de atribución) | COMPROBADO |
| Nivel 1: PIPELINE OK entre 2 nodos Linux (loopback, S-52) | evidence/pipeline-nivel1.log (8/8 attest, exit 0) | COMPROBADO |
| Pentest receipts: tamper/remove-middle/invalid-sig DETECTADO | evidence/pentest-caos.log | COMPROBADO |
| Pentest consenso: doble/no-miembro/firma/altura-reciclada DETECTADO | evidence/pentest-caos.log | COMPROBADO |
| Pentest puerta de red: BLOQUEADO | evidence/puertas-egreso.log | COMPROBADO |
| Caos: 5/5 escenarios con detección real, MTTD <5 s | evidence/pentest-caos.log (chaos-*) + agent-tests.log | COMPROBADO (MTTR breaker: reloj simulado, S-53) |
| Paralelización medida | evidence/PARALELISMO.md (1488 s, speedup 1.59×) | COMPROBADO |
| Fuentes no verificables retiradas y sustituidas | SUPUESTOS.md S-50 + docs/AGENT_REACTIVE_DESIGN.md §Fuentes | COMPROBADO |
| Silencio retroactivo de iter-8 aplicado | evidence/SILENCIO.md + evidence/ITERACION-8-ESTADO.md | COMPROBADO |

## 2. SILENCIO OBLIGATORIO de iter-9 (extracto — lista completa en SILENCIO.md)

| Afirmación prohibida | Causa | Desbloqueo |
|---|---|---|
| "Red de chips validada" | Nivel 1 = procesos loopback (S-52); Nivel 2 sin placas; Nivel 3 sin nodo 2 GB/0.5B | Placas ESP32-S3 + nodo 2 GB + ggml Q2_K |
| "Resistente a Sybil/eclipse" | ISS-3: 58 Sybil, eclipse 5/5 (pentest-caos.log) | Admisión firmada + antigüedad + rate-limit |
| "Receipts inmunes a truncado de cola" | ISS-1: verify_chain no ancla el root | Root esperado en ledger |
| "Red kernel cerrada" | Sin nft/CAP_NET_ADMIN | Host root + nft list ruleset |
| "WFP/VpnService aplican política" | Sin plataforma | Test Windows/Android |
| "Firmware ESP32 funciona" | Skeleton NO compilado | espup + cargo +esp + espflash |
| "0.5B Q2_K cumple prefill en 2 GB" | No ejecutado | Build + log prefill→KV→receipt |
| "Cero errores" | ISS-1 e ISS-3 abiertos; caos 5 escenarios in-proceso | Cerrar issues + 20 escenarios + microVM Kali |
| "MTTR breaker <30 s en producción" | Reloj simulado (S-53) | Campaña con procesos reales |
| "clippy 0 en iter-9" | No ejecutado en iter-9 | cargo clippy con log |

## 3. Componentes (estado por el criterio de aceptación)

- **C1 Robot**: guarded (stage 2) con dataset 70/precisión 100 %, sandbox
  demostrado, observe-only logueado, integración con motor por
  fault_sim+bench_loop+chaos. PRODUCCIÓN sigue prohibida: guarded solo
  ejecuta ClearCache/OpenDiagnosticTicket.
- **C2 Red micro**: Nivel 1 PIPELINE OK (loopback, S-52); Nivel 2 NO
  COMPROBADO (sin placas); Nivel 3 NO COMPROBADO (sin nodo/motor de
  inferencia). Firmware: skeleton no_std NO COMPILADO.
- **C3 Pentest**: 4 ataques DETECTADO, puerta BLOQUEADO, 2 NO DETECTADO
  (ISS-1, ISS-3) → NO se puede afirmar "el motor es seguro".
- **C4 Caos**: 5/5 con detección real (2 gaps del Monitor corregidos
  antes de la campaña); roadmap a 20 escenarios en docs/CHAOS_PLAN.md.
- **C5 Puertas**: capa user-space COMPROBADA (BLOCKED/ALLOWED + ledger);
  seccomp COMPROBADO (filtro real); nftables/WFP/VpnService NO COMPROBADO.

## 4. Gobierno actualizado

CHANGELOG 0.2.3 · DECISIONES D-15..D-18 · SUPUESTOS S-50(corregido),S-52,S-53 ·
RIESGOS R-20..R-23 · ISSUES.md (ISS-1, ISS-3) · SILENCIO.md · ENTORNO.md ·
PARALELISMO.md · docs/PENTESTING_PLAN.md · docs/CHAOS_PLAN.md.
