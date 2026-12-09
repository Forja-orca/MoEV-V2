# AGENT_REACTIVE_DESIGN.md — Agente Reactivo Determinista (MoEV v1.3-diseño)

Estado: DISEÑO APROBADO PARA IMPLEMENTACIÓN CONDicionADA. El diseño es
definitivo; la implementación del crate `moev-agent` se activa cuando el
motor base tenga CI verde (Regla 6 del mandato: las suites de propiedades
de iter-7 no registran fallo, pero la corrida completa de 1000 casos y el
fuzz 1e6×3 siguen pendientes de log verde).

## 1. Propósito y restricción primordial

MoEV necesita un "robot" de operación que detecte fallos, clasifique la
causa raíz y proponga acciones de reparación **sin intervención humana y sin
ningún modelo generativo**. La restricción primordial del sistema es que
ninguna decisión de reparación depende de un LLM ni de heurísticas no
verificables: todo el bucle es MAPE-K (Monitor, Analyze, Plan, Execute sobre
un Knowledge compartido), reglas declaradas en archivos versionados y
máquinas de estados finitos. La segunda restricción es de separación de
poderes: el **Actor propone, el Verificador determinista dispone**. El
componente que ejecuta acciones y el componente que decide si la acción
sirvió son procesos distintos con datos distintos; el Actor no puede
marcar su propia reparación como exitosa.

El agente es reactivo, no predictivo: solo actúa sobre métricas ya
observadas dentro de ventanas declaradas, nunca sobre extrapolaciones. Su
espacio de respuesta es un conjunto FINITO de siete acciones tipadas; una
acción no declarada en `config/agent_actions.toml` se rechaza en tiempo de
construcción del tipo (no existe variante para shell, sockets ni escritura
del binario del motor). El objetivo operativo es contener y reparar los
fallos más frecuentes (red degradada, par bizantino, actualización rota,
sobrecarga de prefill) en minutos, dejando trazabilidad firmada de cada
decisión para auditoría posterior.

## 2. Arquitectura MAPE-K

```
 métricas tipadas (serde estricto)
        │
 ┌──────▼──────┐   ┌───────────┐   ┌──────────┐   ┌─────────┐
 │ C1 Monitor  │──▶│ C2 Analyze │──▶│ C3 Plan  │──▶│ C4 Exec │
 │ (sensores)  │   │ (árbol de  │   │ (FSM con │   │(sandbox │
 └─────────────┘   │  fallos)   │   │ guardas) │   │ mínimo) │
        │          └───────────┘   └──────────┘   └────┬────┘
        │                                             │ estado post-acción
 ┌──────▼─────────────────────────────────────────────▼────┐
 │ C5 Verificador Determinista (proceso externo)           │
 │ golden state → ACEPTA o REVIERTE en ≤30 s               │
 └────────────────────────┬────────────────────────────────┘
                          │ veredicto firmado
 ┌────────────────────────▼────────────────────────────────┐
 │ Knowledge: ledger firmado (ed25519, hash chain) +       │
 │ config/agent_rules.toml + config/agent_actions.toml     │
 └─────────────────────────────────────────────────────────┘
```

- **C1 Monitor**: consume un snapshot de métricas con esquema validado
  (`MetricSnapshot`, serde con `deny_unknown_fields` y tipos estrictos:
  floats finitos, contadores no negativos). No lee texto libre ni logs: si
  una fuente no puede expresarse en el esquema, no entra al agente.
- **C2 Analyze**: función PURA `classify(snapshot, rules) -> Decision`
  (lista de `RootCause` ordenada con `Confidence` declarado por regla).
  Determinismo total: las mismas métricas producen la misma causa raíz;
  testeado por propiedad.
- **C3 Plan**: FSM con guardas; solo propone acciones cuyas precondiciones
  se cumplen; aplica backoff exponencial y circuit-breaker por acción.
- **C4 Execute**: ejecuta la acción en el sandbox declarado
  (`docs/ISOLATION_MATRIX.md`); en Linux, backend Process (seccomp +
  landlock + namespaces) o WASM/wasmtime con fuel metering.
- **C5 Verificador**: proceso externo que recomputa el golden state y
  compara; la comparación es igualdad exacta de campos tipados, sin
  heurísticas.
- **Knowledge**: dos archivos TOML versionados (reglas y acciones) + el
  ledger firmado con TODA decisión y veredicto (hash chain ed25519,
  reproducible: re-ejecutar el bucle con el mismo snapshot y misma config
  produce el mismo ledger hasta el bit).

## 3. C1 Monitor — esquema de métricas

Las nueve métricas del esquema (nombres exactos, tipos y unidades):

| métrica | tipo | unidad | ventana típica |
| --- | --- | --- | --- |
| `cpu_usage` | f64 ∈ [0,100] | % | 30 s |
| `vram_free` | u64 | MB | 30 s |
| `quic_handshake_failures` | u32 | fallos | 60 s |
| `receipt_verification_failures` | u32 | fallos | 60 s |
| `update_healthcheck_result` | enum {PASS, FAIL, PENDING} | — | post-update |
| `peer_rtt_p95` | f64 | ms | 60 s |
| `prefill_chunk_latency` | f64 | ms | 60 s |
| `decode_latency_p95` | f64 | ms | 60 s |
| `peer_uptime` | f64 | horas | — |

Cada métrica declara en `config/agent_rules.toml` su umbral, su ventana de
medición y el ID de regla que la consume. El Monitor valida: campos
finitos (rechaza NaN/inf), contadores no negativos, timestamp monotónico;
un snapshot inválido produce `MonitorError::SchemaViolation` y se registra
en el ledger como evento de salud del propio agente (el robot puede
detectar que sus sensores mienten).

## 4. C2 Analyze — árbol de fallos y confianza determinista

Tabla de decisión evaluada en orden fijo (el orden ES parte de la semántica;
si dos reglas aplican, la de menor ID gana y la otra queda registrada como
causa secundaria). `Confidence` es una constante de la regla, no un número
aprendido: `High` para señales de protocolo (receipts, healthcheck), `Medium`
para señales agregadas (p95, tasa de handshake).

| ID | condición (ventana) | causa raíz | confianza | acción sugerida |
| --- | --- | --- | --- | --- |
| R-UPD-001 | `update_healthcheck_result == FAIL` | `UPDATE_BROKEN` | High | `RevertUpdate` |
| R-BYZ-002 | `receipt_verification_failures > 0` ∧ `peer_uptime < 1 h` | `BYZANTINE_NEW_PEER` | High | `QuarantineNode` |
| R-NET-003 | `quic_handshake_failures > 10` en 60 s ∧ `peer_rtt_p95 > 200 ms` | `NETWORK_DEGRADED` | Medium | `EvictPeer` |
| R-PREF-004 | `prefill_chunk_latency > 5000 ms` ∧ `cpu_usage > 90 %` | `PREFILL_OVERLOAD` | Medium | `ChangeProfile` |
| R-DEC-005 | `decode_latency_p95 > 2000 ms` ∧ `cpu_usage ≤ 90 %` | `DECODE_DEGRADED` | Medium | `ChangeProfile` |
| R-RES-006 | `cpu_usage > 95 %` en 3 ventanas seguidas ∧ `vram_free < 512 MB` | `RESOURCE_EXHAUSTION` | Medium | `ClearCache`, luego `RestartSubsystem` |

Criterio de aceptación C2: 100 % determinista — la misma entrada produce la
misma salida siempre (propiedad testada; sin RNG, sin reloj de pared en la
función pura, sin HashMap con orden aleatorio en la evaluación).

## 5. C3 Plan — acciones tipadas, precondiciones, FSM

Conjunto finito de acciones (enum `AgentAction`): `ClearCache`,
`OpenDiagnosticTicket`, `RestartSubsystem`, `EvictPeer`, `RevertUpdate`,
`ChangeProfile`, `QuarantineNode`. Cada una declara en
`config/agent_actions.toml`: `risk` (Low/Medium/High), `min_stage` (2 o 3),
precondiciones (campos del snapshot o del estado interno), efectos
esperados sobre el golden state, rollback asociado, `max_attempts` y
`backoff_s`.

FSM del planificador (estados y transiciones):

```
 IDLE ──causa raíz──▶ PROPOSED(a)
 PROPOSED(a) ──precondiciones ok ∧ stage≥min_stage ∧ breaker cerrado──▶ EXECUTING(a)
 PROPOSED(a) ──guarda fallida──▶ IDLE (motivo registrado en ledger)
 EXECUTING(a) ──verificador ACEPTA──▶ IDLE
 EXECUTING(a) ──verificador REVIERTE──▶ COOLDOWN(a, backoff_s × 2^n)
 EXECUTING(a) ──timeout 30 s──▶ COOLDOWN(a, backoff) + rollback forzado
 COOLDOWN(a) ──intento n+1 > max_attempts──▶ ESCALATED(a)
 ESCALATED(a) ──siempre──▶ propone OpenDiagnosticTicket + circuit OPEN
```

Reglas del breaker: `max_attempts = 3` por acción en ventana de 1 h;
backoff exponencial 30 s → 60 s → 120 s; una acción escalada queda con el
circuito ABIERTO hasta fin de ventana y se registra en el ledger como
`EscalatedToDiagnosticTicket`.

## 6. C4 Execute — sandbox de capacidades mínimas

El executor recibe el enum tipado, NO texto: no existe camino de código que
convierta una cadena en proceso. Prohibiciones estructurales:

1. **No shell**: el tipo `AgentAction` no tiene variante de ejecución de
   comandos; el executor mapea cada variante a una operación interna
   declarada (p. ej. `ClearCache` → borrar directorio de cache del
   data-dir con ruta validada). Test: intentar construir una acción no
   declarada es un error de compilación; intentar ejecutar una no
   registrada en `agent_actions.toml` devuelve `ExecError::Undeclared`.
2. **No sockets arbitrarios**: el executor corre bajo la política de red
   del sandbox (namespace de red sin dispositivos, o wasmtime sin WASI-net);
   el único canal de salida es el reporte al Verificador por IPC local.
3. **No modificación del binario**: las rutas escribibles del executor se
   validan contra una allowlist de directorios (cache, data-dir); el
   directorio de binarios NO está en la allowlist. Test con intento de
   escritura sobre el binario → denegado y registrado.

Aislamiento por plataforma (resumen; matriz completa en
`docs/ISOLATION_MATRIX.md`): Linux con KVM → WASM wasmtime+fuel
(65/100) o microVM (90/100, si hay KVM disponible); Linux sin KVM →
WASM+fuel (65/100) recomendado, Process con seccomp+landlock+namespaces
(50/100) como mínimo; Windows → AppContainer + Job Objects + WFP
(≈40/100, sin microVM); Android → VpnService + SELinux del app sandbox
(≈35/100, sin microVM). WASM con fuel metering es el backend de referencia
para acciones complejas porque su aislamiento no depende de privilegios de
kernel disponibles.

## 7. C5 Verificador Determinista — golden state y rollback

El Verificador es un BINARIO separado (`moev-verify` o modo del CLI) que
solo recibe: la acción ejecutada, el snapshot previo y el estado post. Su
golden state para considerar una reparación exitosa: (a) health_check PASS,
(b) selftest del motor OK, (c) handshake QUIC exitoso con ≥3 pares. Las
tres condiciones se comparan con igualdad exacta de valores tipados; no hay
escala de "mejor que antes". Si cualquiera falla, o si pasan >30 s desde el
fin de la acción, el veredicto es ROLLBACK: se ejecuta la acción de
rollback declarada y el par (acción, veredicto, rollback) queda en el
ledger firmado. El Verificador no comparte memoria ni estado mutable con el
Actor; su única entrada son los reportes firmados, su única salida un
veredicto firmado.

## 8. C6 — Filtrado de red default-deny (resumen)

Sin puertos entrantes; todo el tráfico es saliente contra una allowlist de
exactamente tres destinos: CDN de actualizaciones, bootstrap/guardianes,
pares del comité asignado. Linux: nftables fail-closed + eBPF/XDP en kernel
(patrón Egret); Windows: WFP por proceso+FQDN; Android: VpnService con la
misma allowlist. Diseño completo y scripts en `docs/NETWORK_POLICY.md` y
`scripts/nftables-moev.sh`. Criterio: un endpoint no autorizado se
DESCARTA y se registra; hay test que lo demuestra (la lógica de decisión
allow/deny del agente es unit-testeada; la aplicación kernel se verifica en
host con el script entregado).

## 9. C7 — Modos de operación (selfheal)

| Stage | nombre | qué hace | acciones habilitadas |
| --- | --- | --- | --- |
| 1 | `observe-only` (DEFAULT release 1) | evalúa y registra en el ledger lo que HARÍA, sin ejecutar | ninguna |
| 2 | `guarded` | ejecuta solo bajo riesgo con verificación externa | `ClearCache`, `OpenDiagnosticTicket` |
| 3 | `full` | todas las acciones, siempre con verificación y rollback | las 7 |

Promoción 1→2: requiere (a) aprobación explícita del operador en la config
(`operational_stage = 2` firmada) y (b) evidencia de CERO falsos positivos
de las reglas sobre un golden dataset de ≥1000 snapshots etiquetados
(replay determinista). Promoción 2→3: mismo criterio + 30 días de stage 2
sin rollback por falsa reparación. El stage vive en `agent_rules.toml`
(versionado) — el agente NO puede auto-promoverse.

## 10. Presupuesto de recursos y rendimiento

- Bucle MAPE-K en reposo: <100 ms por iteración (medido con instantes
  monotónicos sobre 1000 iteraciones en el bench del crate; desglose:
  Monitor <5 ms, Analyze <1 ms, Plan <1 ms, resto I/O del ledger).
- RAM ≤100 MB, CPU ≤5 % en reposo: el agente no hace polling agresivo;
  consume snapshots push con intervalo mínimo 1 s y el ledger se bufferiza.
- El ledger firmado crece acotado: rotación por sesión con resumen hash;
  la cadena permite reconstruir cualquier decisión a posteriori.

## 11. Supuestos y limitaciones honestas

1. La aplicación REAL de seccomp/landlock/nftables/XDP requiere un host
   Linux con privilegios (root/CAP_NET_ADMIN); en este entorno de
   desarrollo se entregan los scripts versionados y se verifica la LÓGICA
   (tipos, allowlist, decisión allow/deny, FSM, ledger) por tests. La
   verificación kernel-bypass de los scripts es una tarea del host objetivo,
   documentada en ISOLATION_MATRIX.
2. Windows/Android: sin microVM, tiers reales declarados; las acciones de
   alto riesgo quedan deshabilitadas en esas plataformas hasta disponer de
   backend equivalente probado.
3. El golden dataset de 1000 snapshots para la promoción de stage se
   construye a partir de logs de sesiones reales + inyección sintética
   determinista (semilla fija); es un artefacto de la release 2, no de la 1.
4. Fuentes citadas: `bcinr-logic` (MAPE-K en Rust: AutonomicKernel,
   ActionKind, ActionRisk, PolicyGuard), `selfheal` (modos observe-only /
   guarded / full, backoff y circuit-breaker), árboles de fallos y sistemas
   expertos basados en reglas para auto-recuperación ubicua, `Egret`
   (egress enforcement default-deny con eBPF + nftables), `kavach`
   (abstracción de sandbox con 10 backends y strength scoring),
   nftables fail-closed y XDP/eBPF. Las URLs se listan en SUPUESTOS.md con
   su estado de verificación.
