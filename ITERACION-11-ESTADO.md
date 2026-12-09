# ITERACION-11-ESTADO — 2026-12-09

Cierre de la iteración 11 del proyecto moev. Regla epistémica intacta: lo no
comprobado no se afirma; lo no verificable va a SILENCIO con su causa y su
comando de desbloqueo.

## 1. Bloqueantes de la iteración: estado final

| # | Bloqueante | Estado | Evidencia |
|---|------------|--------|-----------|
| B1 | ISS-4 «deadlock» en consenso | **CERRADO — falsa alarma**: release 5/5 en 40 s con `--test-threads=1` (comando del mandato); debug era lento (1000 casos con ed25519), la señal «CPU 0» era el proceso cargo PADRE. D-23 | evidence/workspace-release-iter11.log (BATTERY_EXIT=0, 109 tests, 0 FAILED) |
| B2 | Caos 11-20 | **20/20**: 11 cross-session replay, 12 anchor mismatch, 13 ASN spoof, 14 flood 100→32/68, 15 ledger rollback, 16 KV corruption, 17 sig malleability, 18 view-change ≤2 ms, 19 chunk timeout → reasignación, 20 memory exhaustion ACOTADO | evidence/pentest-caos-iter11.log |
| B3 | protobuf PARCIAL (7/47 prefijos cortos) | **CERRADO**: `decode_strict` (longitud mínima ≥40 B + node_id 32 B no-cero + cotas + ASN 0 RFC 7607 + re-encode canónico) → 47/47 RECHAZADOS + node_id cero DETECTADO; sin PARCIAL colgando | evidence/pentest-caos-iter11.log (PENTEST_ATK protobuf_truncation_strict) |
| B4 | ESP32 | **cargo check exit 0** (frío + release) para xtensa-esp32-none-elf con esp-hal =1.0.0-rc.0 + esp-wifi 0.15.1 y `-Z build-std=core,alloc`; 3 alternativas probadas con errores exactos (espup 0.19.0 + fork 1.100.0.0; pinning 0.16/0.11 FALSA — exige esp-hal ^0.22, 50×E0787 en xtensa-lx-rt; cross 0.2.5 sin imagen docker). Hardware/flasheo: SILENCIO | evidence/esp32-check-iter11.log (ESP32_UNLOCK paso a paso) |
| B5 | netns sin iptables | **BLOQUEADO_REAL**: iptables 1.8.10 (apk Alpine) + loader musl en `unshare -rn`: DROP dport 443, contador del kernel 3 pkts/180 B dropeados; allowlist 8000 ALLOWED; `-D` restaura. Egreso externo del netns: NO COMPROBADO (sin veth de host) | evidence/iptables-netns.log (líneas GATE) |
| B6 | ASN auto-declarado | **Parcial por diseño**: coherencia por node_id implementada y probada (`AsnMismatch`); attestación externa NO COMPROBADO → S-54 actualizado + roadmap opción A + SILENCIO | crates/moev-dht (admission.rs), SUPUESTOS.md S-54, evidence/SILENCIO.md |

## 2. Tabla crítica final (Afirmación / Log / Estado)

| Afirmación | Log | Estado |
|------------|-----|--------|
| Suite completa del workspace verde (release, criterio B1) | workspace-release-iter11.log — BATTERY_EXIT=0, 31 suites ok, 109 tests, 0 FAILED | ✅ (prohibición LEVANTADA) |
| Caos 20/20 | pentest-caos-iter11.log — CHAOS_RESULT escenarios=1..20 | ✅ |
| Pentesting 13/13 | pentest-caos-iter11.log — strict_gate=DETECTADO_47/47, veredicto_final=BLOQUEADO sin PARCIAL | ✅ |
| Clippy 0 (pedantic+nursery) | clippy-iter11.log — 0 errores, EXIT=0 | ✅ |
| Fase 1 / Miri / fuzz / QEMU (iter-9) | prop-1000.log, miri-scoped.log, fuzz-t4.log, qemu-t3-v2.log | ✅ conservado |
| ISS-1 / ISS-3 (iter-10) | pentest-caos-iter10.log | ✅ conservado |
| Golden dataset 100/100 | pentest-caos-iter11.log (golden_dataset en release) | ✅ |
| Puertas de egreso BLOCKED+ALLOWED con kernel como testigo | iptables-netns.log — GATE egress_443=BLOCKED (3 pkts), egress_allowlisted=ALLOWED | ✅ netns (egreso externo: SILENCIO) |
| ESP32 compila para xtensa | esp32-check-iter11.log — ESP32_STATUS=COMPILO | ✅ check (hardware: SILENCIO) |
| Resistencia Sybil por ASN | S-54 — attestación externa NO COMPROBADO; coherencia por node_id sí (caos 13) | ⚠️ acotada |
| Paralelización orquestación 1,21× | PARALELISMO.md (B4 1542 s ∥ B5 319 s) | ✅ medido |

## 3. SILENCIO OBLIGATORIO (extracto — texto completo en evidence/SILENCIO.md)

- NO se afirma «segura contra spoofing de ASN entre identidades» (S-54;
  desbloqueo: attestación Ed25519 + reverse DNS/RPKI con log real).
- NO se afirma «red de chips validada en hardware» (solo cargo check exit 0;
  desbloqueo: ESP32_UNLOCK en esp32-check-iter11.log).
- NO se afirma «egreso externo filtrado en netns» (desbloqueo: veth+forward
  en host con CAP_NET_ADMIN).

## 4. Cambios de código de esta iteración

- moev-net: `ProfileError`, `MIN_PROFILE_BYTES`, `decode_strict()` (gate estricto).
- moev-dht: `AdmissionError::AsnMismatch` + coherencia ASN por node_id en `insert_admitted`.
- moev-relay: `ChunkWatch` + `CHUNK_TIMEOUT_MS` (reasignación de chunks).
- Tests nuevos: chaos_iter11 (core 11/12/17), chaos_asn (dht 13), chaos_consensus 18,
  pentest_relay 14/16/19, chaos (agent 15/20), pentest_net probe strict 47/47.

## 5. Lecciones

1. Comparar CPU del HIJO de test, no del proceso cargo padre (raíz del falso ISS-4).
2. Un prefijo que corta en frontera de campo ES un perfil válido más corto: la
   longitud mínima sola no basta; la igualdad canónica de re-encode + ASN>0 sí.
3. La cadena de receipts cubre las firmas en prev_hash: tamper-evident por dos vías
   (BrokenChain + BadSignature); el escenario de malleability debe mutar el último.
