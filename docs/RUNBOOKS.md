# RUNBOOKS — moev (iter-14)

Cada runbook fue PROBADO contra su fallo simulado con la maquinaria real;
el test que lo ejecuta está enlazado. Sin log, no se declara probado.

## RB-1 — El nodo no arranca (perfil rechazado)

Síntoma: el nodo falla al arranque leyendo el perfil; el log muestra el error
exacto de `moev_net::profile::decode_strict` (TooShort/Malformed/BadNodeId/
OutOfPhysicalBounds).
Pasos:
1. Registrar el error exacto (no adivinar): cada variante tiene causa única
   (truncado en red → re-encode canónico distinto; ASN 0 → perfil cortado en
   frontera de campo; node_id vacío/zero → perfil malformado).
2. Restaurar el fichero de perfil desde el respaldo canónico.
3. Reintentar arranque: `decode_strict` debe devolver Ok y el re-encode debe
   ser byte a byte igual a la entrada.
Proba: `cargo test -p moev-agent --test runbooks runbook_1 -- --nocapture`
(evidence/runbooks-iter14.log).

## RB-2 — El robot propone una acción

Comportamiento REAL por stage (verificado):
- Stage 2: las acciones peligrosas (p. ej. `EvictPeer` en partición) son
  PROPUESTAS: la guarda las rechaza y quedan en el ledger con
  `executed=false`.
- Stage 3: las reparaciones rutinarias (`RevertUpdate` ante healthcheck
  fallido) se EJECUTAN directamente (`executed=true`); no hay propuesta.

Pasos para una propuesta pendiente (stage 2):
1. Leer la propuesta en el LEDGER (no en la pantalla): buscar
   `Decision { action, executed: false }`.
2. Verificar el estado real con métricas frescas: si la causa desapareció
   (red sana), el siguiente `observe` vuelve a `NoCause` y la propuesta
   caduca; si persiste, escalar stage y repetir.
3. Confirmar que `acciones_ejecutadas == 0` tras la verificación.
Proba: `cargo test -p moev-agent --test runbooks runbook_2 -- --nocapture`.

## RB-3 — La actualización falla (breaker abierto)

Síntoma: 3 healthcheck `Fail` consecutivos → el planner abre el breaker
(`EscalateTicket`); no se reintentan actualizaciones.
Pasos:
1. CONFIRMAR breaker abierto (cuarta propuesta = EscalateTicket) y NO forzar
   reintentos manuales.
2. Respetar la ventana (3600 s): el circuito cierra solo y vuelve a proponer
   (`Execute`).
3. Si el fallo persiste tras reabrir, escalar al operador humano (ticket).
Proba: `cargo test -p moev-agent --test runbooks runbook_3 -- --nocapture`.

## RB-4 — El ledger detecta corrupción

Síntoma: `Ledger::from_seed_and_entries` o `verify_entries` devuelven
`BadChain` (reordenación/truncado rompe la cadena de hashes por entrada).
Pasos:
1. Registrar el error exacto (`BadChain` con índice de entrada).
2. NO reutilizar las entradas corruptas: restaurar desde el respaldo de
   entradas válidas (última copia buena).
3. Verificar con `verify_entries` sobre el respaldo restaurado.
Proba: `cargo test -p moev-agent --test runbooks runbook_4 -- --nocapture`.
