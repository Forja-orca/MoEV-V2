# ITERACION-12-ESTADO — 2026-12-09

Marco: sin listas de prohibiciones — trabajo VERIFICADO (con log) vs trabajo
NO verificado (no se afirma). Cada tarea T1-T9 con su log.

## 1. Tabla final (Afirmación / Log / Estado)

| Tarea | Afirmación permitida | Log | Estado |
|-------|---------------------|-----|--------|
| T1 | Egreso externo REAL desde netns: HTTP 200 con TLS verificado + política con contadores kernel (drop 3 pkts / allow 7 pkts); passt imposible sin /dev/net/tun (error exacto) | egreso-veth.log | ✅ VERIFICADO |
| T2 | Motor nftables 1.0.9 real en netns: tabla+chain+policy drop+contadores; bootstrap ALLOWED (200), egress 443 BLOCKED (exit 28, drop 3 pkts). D-24: policy drop exige ct established | nftables-netns.log | ✅ VERIFICADO |
| T3 | Sin Windows ni Android en el sandbox: error exacto por plataforma + comandos de desbloqueo | plataformas-egreso-iter12.log | ❌ NO_COMPROBADO (límite sandbox) |
| T4 | QEMU mainline 9.0.2 xtensa carga limpio (20 deps musl resueltas) pero sin máquina esp32 (`unsupported machine type` verbatim); 0 puertos serie. Unlock: fork Espressif o placa | esp32-qemu-iter12.log | ❌ NO_COMPROBADO (límite sandbox) |
| T5 | Nivel 3 con modelo REAL: Qwen2.5-0.5B Q2_K (415 MB) en llama.cpp efa8709c CPU: prefill 8K 10,16 ms/tok; chunked incremental (1954-2095 tok/chunk); KV f16 48,00 MiB → q8_0 25,50 MiB; RSS 1053 MB bajo ulimit 2 GB; receipts SHA256 encadenados | nivel3-qwen05b.log | ✅ PIPELINE_OK |
| T6 | Robot observe-only 1 h simulada con motor real: 720 eventos @5 s, acciones_ejecutadas=0, falsos_positivos=0, wall 12 ms | robot-observe-1h.log | ✅ VERIFICADO |
| T7 | Fuzz 10⁶ decode_strict (125.554/874.446, sin panic) + Miri exit 0 en moev-core + moev-dht + moev-net (fuzz reducidos 10³ bajo miri, S-35) | miri-iter12.log + fuzz-iter12.log (verbatim, reproducido) | ✅ VERIFICADO |
| T8 | AsnAttestation Ed25519 {asn, ip, ts, node_id} + verify con lookup inyectable; spoofing entre identidades DETECTADO (firmado 64459 vs ASN REAL del sandbox 45102 vía ipinfo HTTPS; whois:43 sin DNS: error exacto) | attestation-iter12.log | ✅ VERIFICADO (con S-57 sobre la fuente) |
| T9 | Nivel 2 ESP32-S3 ×7: imposible sin placas (`ls /dev/ttyUSB*` verbatim) | nivel2-esp32s3-iter12.log | ❌ NO_COMPROBADO (límite sandbox) |
| Regresión | Workspace completo release: 31 suites ok, exit 0, 0 FAILED; clippy 0 errores | workspace-release-iter12.log, clippy-iter12.log | ✅ VERIFICADO |
| Paralelismo | A1 1418 s ∥ B2 2245 s → 1,63× (medido) | PARALELISMO.md | ✅ VERIFICADO |

## 2. Cambios de código iter-12
- moev-dht: `attestation.rs` (AsnAttestation + AttestationError + verify con
  lookup inyectable), dev-deps ed25519-dalek+blake3, dep regular ed25519-dalek.
- tests: t8_* en chaos_asn (6), fuzz_decode_strict_1e6 en pentest_net,
  t6_observe_only_1h_reloj_acelerado en fault_sim.
- scripts/: t2_nftables.sh, t4_qemu_resolve.py (resolvedor de deps musl).

## 3. Cualificadores honestos (no omitir al citar)
- T1: el egreso sale por relay userspace (S-56: bypass teórico por socket
  unix compartido); la política es kernel-enforced con contadores.
- T5: CPU-only (sin GPU); KV medida a ctx 4096; BLAKE3 sustituido por SHA256
  (hashlib de python no trae BLAKE3).
- T7: Miri valida lógica/safety; el volumen 10⁶ es del fuzz release.
- T8: la fuente externa real accesible es HTTPS (ipinfo.io, S-57); reverse
  DNS queda para host con DNS real; el lookup es inyectable.
- NO se afirma: puertas cerradas en Windows/Android, ESP32 en hardware/QEMU,
  Nivel 2 con placas, egreso externo sin relay userspace.
