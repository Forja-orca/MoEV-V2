# CHAOS_PLAN — plan de ingeniería del caos para moev (diseño, iteración 9)

Estado: **plan de diseño, no ejecución**. Define taxonomía, los 5 escenarios de la
iteración 9 ya definidos por el orquestador, el roadmap a 20 y el método de medición.
No afirma resiliencia alguna por sí mismo: ver "SILENCIO del plan".

## 1. Taxonomía de fallos en el contexto del agente/motor

El agente MAPE-K (`crates/moev-agent/src/lib.rs`: monitor tipado → plan → execute)
consume snapshots de métricas (`MetricSnapshot` en `crates/moev-agent/src/metrics.rs`)
y decide con reglas de `config/agent_rules.toml` y acciones de
`config/agent_actions.toml`. Sobre ese lazo:

| Clase | Definición en moev |
|---|---|
| **crash** | Un componente deja de producir eventos: el snapshot deja de llegar, el lazo MAPE-K deja de ver latidos del subsistema observado. El planificador debe abrir el circuit-breaker (`crates/moev-agent/src/plan.rs`, umbrales `breaker_max_attempts` / `breaker_window_ms` de `config/agent_rules.toml`) y escalar a ticket |
| **omission** | El mensaje llega pero incompleto: campo ausente o valor sentinel en `MetricSnapshot` (p. ej. healthcheck/cpu/RTT que falta). La detección esperada es el rechazo por `MetricSnapshot::validate` sin que el planificador actúe sobre datos incompletos |
| **value** | El dato llega completo pero corrupto o fuera de rango (métrica corrupta: RTT negativo, CPU > 100 %, uptime incoherente). También debe pararlo `validate` y, si pasa, las reglas deben no actuar sobre valores imposibles |
| **latency** | El dato llega tarde: snapshot retardado por encima del umbral (>500 ms). El monitor debe tratar el snapshot como obsoleto y decidir con el último estado válido, no bloquear el lazo esperando |
| **partition** | Separación de un par: RTT y handshakes del par degradados hasta el umbral de fallo. Las reglas deben detectar el par degradado, degradar/aislar y escalar; la puerta de egreso (`crates/moev-agent/src/egress.rs`) no debe abrir rutas nuevas hacia el par particionado |

## 2. Escenarios iter-9 (5, definidos por el orquestador; ejecución pendiente)

Salida prevista: `evidence/pentest-caos.log`. Harness de referencia:
`crates/moev-agent/tests/fault_sim.rs` (ya contiene escenarios previos como
`escenario_reparacion_fallida_se_revierte_y_escalado_con_breaker` y
`escenario_par_bizantino_y_red_degradada`) y el registro firmado de
`crates/moev-agent/src/ledger.rs` (`append` / `verify_entries`).

### E1 — value (métrica corrupta)

- **Inyección**: snapshot con valor imposible (p. ej. RTT negativo o CPU fuera de rango)
  construido en el harness y entregado al monitor.
- **Detección esperada**: `MetricSnapshot::validate` rechaza; MTTD < 5 s.
- **Acción**: descartar el snapshot, registrar el descarte en el ledger, decidir con el
  último estado válido.
- **Verificación**: MTTD < 5 s y MTTR < 30 s (el lazo vuelve a decidir con un snapshot
  válido y el ledger verifica: `verify_entries` ok).

### E2 — omission (campo ausente / sentinel)

- **Inyección**: snapshot con un campo ausente o sentinel en lugar del valor.
- **Detección esperada**: rechazo por `validate` (incompleto ≠ cero); MTTD < 5 s.
- **Acción**: igual que E1; además, si los fallos se repiten en ventana, el breaker del
  planificador escala.
- **Verificación**: MTTD < 5 s, MTTR < 30 s tras recibir un snapshot completo válido.

### E3 — latency (snapshot retardado > 500 ms)

- **Inyección**: el harness entrega el snapshot con retardo simulado > 500 ms respecto
  del ciclo del monitor.
- **Detección esperada**: el monitor marca el snapshot como obsoleto por edad; MTTD < 5 s.
- **Acción**: usar el último snapshot válido, no bloquear el lazo; registrar el retraso.
- **Verificación**: MTTD < 5 s y MTTR < 30 s desde la llegada de un snapshot puntual
  (el lazo recupera la decisión fresca).

### E4 — partition (par degradado hasta umbral de fallo)

- **Inyección**: métricas del par (RTT, handshakes) llevadas al umbral de fallo de
  `config/agent_rules.toml` durante varias ventanas.
- **Detección esperada**: las reglas clasifican el par como degradado; MTTD < 5 s.
- **Acción**: degradar/aislar el par según la acción de `config/agent_actions.toml`
  (respetando riesgo/stage/writes allowlist), escalar si persiste.
- **Verificación**: MTTD < 5 s; MTTR < 30 s al restaurar las métricas del par (la acción
  se revierte y el ledger registra el ciclo completo).

### E5 — crash (trip del breaker ante fallos repetidos)

- **Inyección**: fallos repetidos de la misma acción dentro de la ventana del breaker
  (`breaker_max_attempts` intentos en `breaker_window_ms`, hoy 3 por acción según
  `config/agent_rules.toml`).
- **Detección esperada**: circuit-breaker abierto tras el N-ésimo fallo; MTTD < 5 s.
- **Acción**: dejar de reintentar, escalar a ticket (stage correspondiente), registrar
  el escalado en el ledger.
- **Verificación**: MTTR < 30 s una vez cesa la inyección: el breaker cierra en la
  ventana siguiente y el plan reanuda sin acción destructiva ejecutada.

## 3. Roadmap a 20 escenarios

De los 5 actuales a 20, añadiendo por clase: crash de red (relay/QUIC cae), omission de
handshake, value en receipts (mezcla de E-value con la matriz de pentesting #2–#4),
latencia en consenso (votos retardados), partición de comité (quórum inalcanzable),
y combinaciones (partition+value, latency+crash). Cada escenario nuevo exige:

- **Blast radius acotado**: inyección dirigida a una única instancia local en proceso,
  ventana temporal limitada y presupuesto de iteraciones por escenario; nada de fallos
  cruzados entre componentes no involucrados.
- **Guardrail de aborto**: si MTTD supera el umbral del escenario o el estado no vuelve
  a verificarse (cadena de receipts/ledger ok) al retirar la inyección, la campaña se
  aborta, el motor queda en modo observe-only y el escenario queda marcado FALLIDO con
  su log — sin reintentos automáticos.
- **Log de recuperación por escenario**: un bloque por escenario en
  `evidence/pentest-caos.log` con t_inyección, t_detección, t_recuperación, veredicto y
  verificación de integridad (`verify_entries` / `verify_chain`) al cierre.

Infraestructura que falta (limitación declarada): hoy el caos es **en proceso** (harness
Rust que muta entradas y relojes del lazo MAPE-K). Para las clases de red reales faltan
**procesos separados** (varios `moev-node` independientes) y **netns** (network
namespaces) para particiones y latencias de red verdaderas; roadmap: runner de escenarios
que levante N nodos en namespaces aislados con tc/netem, o su equivalente en microVM.

## 4. Métricas: MTTD/MTTR con `Instant::now()`

Medición en el harness (Rust, reloj monotónico):

```rust
let t_inject = std::time::Instant::now();   // justo antes de inyectar el fallo
// ... el lazo MAPE-K procesa ...
let t_detect = std::time::Instant::now();   // primer evento de detección:
                                            // validate err / regla dispara / breaker abierto
let mttd = t_detect.duration_since(t_inject);
// ... la acción se ejecuta y la inyección cesa ...
let t_recover = std::time::Instant::now();  // primer instante en que la verificación pasa:
                                            // snapshot válido, par restaurado, breaker cerrado,
                                            // ledger/receipt chain ok
let mttr = t_recover.duration_since(t_inject);
assert!(mttd < Duration::from_secs(5));
assert!(mttr < Duration::from_secs(30));
```

- **MTTD** = primer evento observable de detección tras la inyección: error de
  `MetricSnapshot::validate`, entrada de descarte en el ledger (`LedgerKind` de
  `crates/moev-agent/src/ledger.rs`), disparo de regla o apertura del breaker. Se toma
  del primer evento registrado, no del assert.
- **MTTR** = primer instante en que la verificación post-reparación pasa (snapshot
  válido y decisión fresca, par restaurado, breaker cerrado, integridad verificada) tras
  retirar la inyección.
- Ambos se imprimen al log por escenario (`MTTD_ms=…`, `MTTR_ms=…`) para que el valor
  citado en evidencia sea el medido, no el umbral.

## 5. SILENCIO del plan

Un plan no es evidencia de ejecución; las afirmaciones de resiliencia viven en los logs
citados (`evidence/pentest-caos.log` cuando exista, y los logs previos que el orquestador
cite por escenario). Cualquier escenario sin log con MTTD/MTTR medidos no vale como
verificado.
