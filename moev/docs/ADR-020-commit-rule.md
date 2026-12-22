# ADR-020 — Regla de commit del consenso: one-chain documentado

- **Estado**: Superado como valor por defecto en `iter-53` (2026-12-22, H-01) por [`ADR-021-hotstuff2-two-chain.md`](ADR-021-hotstuff2-two-chain.md) (`CommitRule::TwoChain`). Conservado únicamente como opt-in explícito legacy (`HotStuffState::new_one_chain`). **Advertencia: `one-chain` NO es BFT completo bajo partición con dos QCs simultáneos.**
- **Alcance**: `crates/moev-consensus/src/lib.rs` — `HotStuffState::apply_qc_commit`
- **Referencias**: §9.1 de la v1.1; P0-2 de la auditoría externa (iter-37);
  dependencias: P0-1 (rechazo de forks a la altura del `high_qc`) y
  P1-3 (`voted` map anti doble voto).

## Contexto

La auditoría externa (iter-37) detectó una divergencia entre el comentario
y el código de `apply_qc_commit`: el comentario decía "regla de commit de
dos-cadenas (§9.1)" pero la implementación es **one-chain** — cuando un
bloque hijo `(h+1)` forma QC, se compromete el PADRE `(h)`, sin exigir que
el padre tuviera QC propio. El comentario estaba desactualizado respecto al
código que lleva en producción desde iter-19 (T2, HotStuff conectado).

## Decisión

Se **documenta one-chain como regla vigente** (no se implementa two-chain):

> Regla de commit one-chain (ADR-020): el padre del bloque certificado se
> compromete al obtener el hijo QC. NO exige QC consecutivo en el padre.

Las tres asunciones explícitas bajo las que one-chain es seguro:

1. **Los honestos no votan dos veces a la misma altura** — garantizado por
   el `voted` map persistente de P1-3 (defensa en profundidad; el bucket
   `pending` se vacía al formar QC y no cubría el re-voto posterior).
2. **No hay QC para forks** — garantizado por P0-1: `on_proposal` rechaza
   cualquier bloque cuyo padre esté a la altura del `high_qc` sin ser el
   bloque certificado (`block.parent != qc.block`), y por el encadenado
   estricto de `insert_block_from_peer` (ISS-5).
3. **La red no particiona en dos ramas con QC simultáneo** — con quórum
   `2f+1` de `n = 3f+1`, dos QCs de la misma altura implican intersección
   ≥ `f+1`; un honesto no firma dos bloques a la misma altura (asunción 1),
   por lo que un QC de fork exige `f+1` Byzantine > `f`.

## Consecuencias

- **Positiva**: commit un RTT antes que two-chain (el padre compromete con
  el primer QC del hijo, no con el segundo nivel).
- **Negativa**: la seguridad descansa íntegramente en las tres asunciones
  anteriores; un bug en P0-1 o P1-3 rompe la irreversibilidad del commit.
  Por eso los tests adversariales de iter-37 (Fase 2) son puerta de CI
  permanente: si alguien rompe uno de esos fixes, la CI falla.
- **Neutral**: el `locked` (bloque bloqueado tras el primer QC consecutivo)
  se mantiene como está; el checkpoint cada `L = 100` no cambia.

## Opción two-chain (implementada en iter-47; valor por defecto desde iter-53)

Implementada en [`ADR-021-hotstuff2-two-chain.md`](ADR-021-hotstuff2-two-chain.md)
y activada como valor por defecto de `HotStuffState::new` y
`CommitRule::default()` desde `iter-53` (H-01). La descripción original del
plan de migración se conserva como referencia histórica:

- Añadir `qcs: BTreeMap<[u8; 32], QC>` al estado.
- En `apply_qc_commit`: commitear `grandparent` solo si
  `qcs.contains_key(&parent_hash)` (el padre tiene QC propio).
- Coste: +1 RTT de latencia por commit; requiere su propio ADR y tests
  adversariales que demuestren el cambio de frontera.
- Migra la regla de §9.1 de la v1.1 a la variante de dos QCs consecutivos;
  el contrato de handoff MBB (ventana W = 2 s) NO depende de la regla de
  commit elegida (usa H = 7·RTT + t_verif medido sobre el flujo real).
