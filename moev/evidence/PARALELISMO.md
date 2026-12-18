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

## Iter-10 (2026-12-09)

- Lote temprano: B2 (ESP32 cargo check) y B3 (plataformas) CONCURRENTES.
  Duraciones medidas: B2 268 s, B3 139 s → wall ≈ 268 s vs secuencial
  estimado 407 s → **speedup ≈ 1.52×**.
- A1 (ISS-1) y A2 (ISS-3) los ejecutó el ORQUESTADOR en línea (no subagentes):
  son cambios de código crítico que afectan al wire-format y al verificador —
  la regla "sin solapamiento" y la verificación inmediata exigían un solo
  editor. Declarado: NO se paralelizó A1/A2.
- B4/B5/B6 y clippy: orquestador en serie (lock de cargo sobre el único
  target dir; concurrencia efectiva 1).


## Medición iter-11 (2026-12-09)

Paralelización a nivel de ORQUESTACIÓN (2 subagentes en un batch):
- B4 (ESP32, 3 alternativas): 1542 s de reloj, 49 tool-uses.
- B5 (iptables netns): 319 s de reloj, 28 tool-uses.
- Suma serial estimada: 1861 s; paralelo real: 1542 s → **1,21×** (medido, no estimado).
-Nota: A1 (ISS-4) se resolvió por lectura de código + medición release/debug sin
 competir por CPU con los subagentes (bloqueante primero, regla del mandato).

## Medición iter-12 (2026-12-09)

Subagentes en un batch: A1/T1 (veth+egreso): 1418 s ∥ B2/T5 (Qwen2.5-0.5B Q2_K):
2245 s. Serial=3663 s, paralelo=2245 s → **1,63×** (medido).
