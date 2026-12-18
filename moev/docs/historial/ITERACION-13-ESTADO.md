# ITERACION-13-ESTADO — 2026-12-09 (interrumpido por reciclaje; reanudado después)

## Verificado con log (se puede afirmar)

| Ítem | Afirmación | Log |
|---|---|---|
| S-56 | Bypass del relay era REAL: TLS a example.com:443 desde N_T con policy drop activa (0 pkts por stack). Mitigación: broker endurecido, 11/11 evasiones rechazadas, dial legítimo intacto. CLOSED_WITH_MITIGATION con residuo TCB declarado | s56-relay-socket.log (631 líneas) |
| T5 KV extendido | Compresión q8_0/f16 EXACTA 53,125 % a 4K/8K/16K/32K; RSS pico 1083 MB bajo 2 GB, sin OOM; prefill q8_0 cuesta 3,2×–3,6× sin -fa (limitación documentada) | nivel3-kv-ext.log (215 líneas) + kv-ext-runs/ |
| Bloqueos externos | T3/T4/T9 con coste/tiempo/responsable; vía cloud gratuita «sin alta y sin tarjeta» rechazada con análisis (ToS + no desbloquea hardware) | BLOQUEOS_EXTERNOS.md |
| Docs | D-26, S-56 actualizado, CHANGELOG 0.3.0 (solo ítems con log) | DECISIONES.md, SUPUESTOS.md, CHANGELOG.md |

## No verificado (sin log; NO se afirma; se continúa en el siguiente mensaje)

- A2/S-57: consenso dual-source ASN (Cymru+lookin glass) en attestation — código y sondas sin hacer.
- A4/T6: 1 h de reloj REAL (test #[ignore] sin escribir aún).
- B1/P1: test integración end-to-end INTEGRATION_OK — sin hacer.
- B2/P2: release candidate (doble build + hash, SBOM, cosign) — sin hacer.
- B3/P3: docs operador + runbooks probados — sin hacer.
- Receipts 32K q8_0: run interrumpido por infraestructura; scripts/kvext_finalize.py los genera al reanudar.

## Cómo continuar
Mandar el siguiente mensaje: se retoma desde este estado (HEAD anotado abajo),
sin repetir A1/A3 (logs ya existentes), ejecutando A2→A4→B1→B3→C1(docs)→B2
(código congelado al final)→batería→tabla final.
