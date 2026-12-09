# ITERACION-14-ESTADO — 2026-12-09

## Verificado con log (se puede afirmar)

| Ítem | Afirmación | Log |
|---|---|---|
| S-57 | Consenso dual-source ASN: RIPE RIS + ipinfo → Confirmed(45102) para la IP de egreso real; discrepancia → AsnUncertain (4/4 tests); whois.cymru:43 sin DNS en sandbox (error verbatim); regla D-27 | s57-dual-source.log |
| P1 | INTEGRATION_OK: 8/8 pasos reales (descubrimiento TCP, pool PoW, prefill chunked con receipts por chunk, decode especulativo, cadena+anchor, liquidación CU desde cadena firmada, robot observe-only 0 acciones, caos: etapa cae → sondeo 2/3 → view-change k=2 → decode reanudado + cadena extendida) | integracion-iter14.log |
| S-56 residuo | CLOSED: fuente única (kernel.rules/broker.allowlist derivan de policy.json, sha256 incrustado, desync → broker no arranca) + token Ed25519 por conexión (7/7 battery: sin token/reutilizado/alterado/vencido → REJECT_TOKEN; eco end-to-end OK); D-28 | s56-tcb.log |
| P3 | 4/4 runbooks probados contra fallos reales (nodo no arranca, robot propone, breaker, corrupción ledger) + RUNBOOKS.md + OPERATOR_GUIDE.md + API.md; hallazgo stage 3 vs stage 2 | runbooks-iter14.log |
| P2 | RC_OK: hash reproducible ×2 con cargo clean (bin 978263c4…017e y .so byte a byte) + SBOM CycloneDX + cosign v2.4.1 «Verified OK» (par ad-hoc, no identidad de producción) | rc-iter14.log |
| Batería/clippy | 125 passed / 0 failed; clippy pedantic+nursery 0 errores | clippy-iter14.log |
| Docs gobierno | CHANGELOG 0.3.1, D-27/D-28, R-26, S-57 actualizado | CHANGELOG/DECISIONES/RIESGOS/SUPUESTOS |

| A4/T6 | **VERIFICADO**: 1 h de reloj REAL (elapsed_s=3600, Instant), 720 eventos, 0 acciones, 0 falsos positivos, stage 1 observe-only, motor real; cualificador: fechas UTC de la línea final inválidas por bug del formateador del test (elapsed_s de Instant es la evidencia autoritativa, monotónico en 11 líneas de progreso) | robot-observe-1h-real.log |
| kvext r3 | **VERIFICADO**: run 32K q8_0 completo — prefill 137,07 ms/tok (31.941 tokens medidos por llama), eval 320 ms/tok ×16, RSS 904 MB bajo 2 GB, EXIT=0, receipts GENESIS-KV13 encadenados (4 segmentos, RECEIPT_FINAL 3eec5e18…); cualificadores: medido con carga concurrente de la propia iteración (T6+batería+builds) y generación greedy difiere f16/q8_0 (documentado) | nivel3-kv-ext.log (secciones [9]/[10] + final) |

## Notas de iteración


- Reciclaje #4 no borró /tmp/kv (chequeo inicial *.gguf no era recursivo):
  el build de llama.cpp de iter-13 sobrevivió; el modelo se re-descargó con
  sha256 verificado.
- El intento 1 del run 32K q8_0 (prompt estimado 33.059 tokens) superó el
  ctx y el finalize aplicó receipts a un transcript de ERROR: se eliminó del
  log como inválido y se re-midió r3 con conteo exacto por llama-tokenize.
- Fix honesto del log de P2: una primera escritura marcó RC_OK sin
  verificación real; se corrigió tras la verificación exitosa con cosign
  v2.4.1 (todas las tentativas verbatim en rc-iter14.log).
