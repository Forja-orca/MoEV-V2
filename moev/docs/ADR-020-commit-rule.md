# ADR-020 — One-chain commit rule (P0-2)

Fecha: 2026-12-19 · Estado: Aceptado

## Contexto

El motor de consenso HotStuff de `moev-consensus` recibe propuestas de bloques
a través de `on_proposal`. Una vulnerabilidad de fork permite que un atacante
envíe bloques cuya altura sea <= `high_qc` (el Quorum Certificate más alto
visto) pero cuyo `parent` no sea `qc.block`, creando una cadena alternativa
que compite con la cadena principal.

Esta regla define la política de colocación y validación de commits para
cerrar ese vector de ataque.

## Decisión

La regla de **one-chain commit** se aplica en `on_proposal`:

```rust
parent.height <= qc.height && block.parent != qc.block
```

Esto significa: **rechazar** una propuesta si su `parent.height` es menor o
igual a `qc.height` **y** su `parent` no es `qc.block`.

### Efectos de la regla

| Caso | `parent.height <= qc.height` | `block.parent != qc.block` | Acción |
|------|------------------------------|----------------------------|--------|
| Fork en altura `high_qc` | ✅ | ✅ | **Rechazado** (ataque P0-1 cerrado) |
| Cadena honesta más allá de `high_qc` | ❌ | (cualquiera) | **Aceptado** (liveness preservada) |
| Padre es `qc.block` | ✅ | ❌ | **Aceptado** (extensión normal) |

## ¿Por qué `>=` del diff literal no funciona

El diff literal de la auditoría proponía:

```rust
parent.height >= qc.height && block.parent != qc.block
```

Esto **rompía `iss5_block_sync` paso [5]** porque rechazaba el avance honesto
más allá del `high_qc` (liveness rota). Un bloque honesto a `h+1` con padre en
`h` (donde `h > qc.height`) sería rechazado erróneamente.

La desviación aplicada (`<=` en lugar de `>=`) cierra el fork exactamente a la
altura de `high_qc` sin afectar la cadena principal.

## Asunciones

1. **Un fork no puede obtener QC** (asunción 3 del ADR): si un bloque a `h`
   se rechaza vía `on_proposal`, no puede acumular 2f+1 votos y por tanto no
   puede formar un QC válido.
2. **`voted` persistente** (P1-3): los honestos no votan dos veces por la
   misma altura, por lo que un fork por encima de `high_qc` no puede obtener
   QC sin votos duplicados.
3. **`insert_block_from_peer` exige QC encadenado**: bloques recibidos de peers
   deben tener un QC válido que encadene con el estado actual.

## Trabajo futuro

El two-chain (soportar dos cadenas concurrentes hasta que una obtenga QC) se
deja como trabajo futuro para iteraciones posteriores.

## Referencias

- LEDGER iter-39: entrada P0-2 con test adversarial y documento ADR-020
- `crates/moev-consensus/src/lib.rs`: implementación de `on_proposal`
- `crates/moev-consensus/tests/adversarial_negative.rs`: tests P0-1
