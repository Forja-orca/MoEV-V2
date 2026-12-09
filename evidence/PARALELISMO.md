# PARALELISMO.md — reporte real de paralelización (iter-9)

Regla: no se afirma "más rápido" sin números medidos. Todo lo que no se
midió queda como estimación etiquetada.

## Lote B — 5 subagentes concurrentes (orquestador)

- T0/T1 reales (epoch): 1796785503 → 1796786991 → **wall 1488 s**.
- Subagentes: B1 (silencio retroactivo), B2 (verificación de fuentes, web),
  B3 (sonda seccomp en C + log), B4+B5 (planes de diseño), B6 (firmware
  skeleton).
- Duración individual (medida por el harness): B1 121 s, B2 394 s, B3 297 s,
  B4/B5 193 s, B6 1360 s.
- Suma secuencial estimada: 2365 s → **speedup real del lote ≈ 1.59×**,
  limitado por el subagente más lento (B6, 1360 s) y por 2 núcleos de CPU.
- Concurrencia efectiva: 5 bucles de agente E/S-ligeros sobre 2 CPU; sin
  contención de CARGO_TARGET_DIR (ninguno usó cargo por contrato).

## Fase del orquestador (cargo) — SERIALIZADA

- Concurrencia efectiva: **1** (lock de cargo sobre un único target dir +
  regla de no solapamiento). No se paralelizó y NO se afirma lo contrario.
- Tiempos medidos en logs: suite 1000 casos release 1 s / dev 31 s
  (prop-1000.log); agent-tests completo (con caos) en la corrida de
  evidence/agent-tests.log; sondas pentest en evidence/pentest-caos.log.
- Excepción documentada: la sonda Sybil se compiló con CARGO_TARGET_DIR
  separado (/tmp/tsyb) para no bloquearse tras el lock — serialización por
  recurso, registrada aquí.

## Agregación con verificación

- El orquestador verificó la salida de cada subagente (archivos abiertos,
  logs grepeados): SILENCIO.md (7 filas + separador añadido por el
  orquestador), fuentes B2 (URLs citadas solo si abiertas), seccomp
  (baseline de atribución en el log), planes (solo diseño), firmware
  (vector dorado blake3 cruzado con moev-relay).
