# ADR-031 — Rango del lock por vista en HotStuff-2 (`MUT-C2`)

- **Estado:** aceptado (`iter-84`, 2026-12-24).
- **Alcance:** `crates/moev-consensus/src/lib.rs` (`LockedQC`, `apply_qc_commit`,
  `on_proposal`).
- **Referencias:** Malkhi & Nayak, *HotStuff-2: Optimal Two-Phase Responsive
  BFT* (IACR ePrint 2023/397); implementación de referencia `edgedlt/hotstuff2`
  (`SafeToVote`, `UpdateLockedQC`); DiemBFT (`SafetyState.preferred_round`) y
  AptosBFT (`safety_rules.rs`).
- **Relación:** completa la corrección `MUT-C1` de [`ADR-030`](ADR-030-voto-por-vista-hotstuff2.md).

## Contexto

`MUT-C1` (`iter-83`) corrigió el voto por vista y el rango `(altura, vista)` de
`high_qc`, pero dejó un residuo de liveness: `locked` seguía siendo
`(hash, altura)`, sin la vista del QC que lo fijó. Si dos QCs conflictivos
certifican la misma altura con padres distintos y el segundo tiene una vista
estrictamente mayor, `apply_qc_commit` no reemplazaba el lock del padre viejo
(`lh >= parent.height` lo saltaba). `high_qc` sí avanzaba al QC más reciente,
pero `on_proposal` rechazaba toda propuesta que no extendiera el lock viejo:
halt de liveness tras un view-change con QCs conflictivos a igual altura.

La literatura primaria es explícita:

- HotStuff-2 (ePrint 2023/397), paso «Vote and commit»: la réplica vota si el QC
  justificante `C_v'(B_{k-1})` está **rankeado no por debajo** del bloque
  bloqueado; al votar actualiza el lock a `B_{k-1}` y al certificado
  `C_v'(B_{k-1})`.
- La implementación de referencia (`SafeToVote`): vota si
  `lockedQC == nil || justifyQC.View > lockedQC.View || block.extends(lockedQC.Block)`;
  `UpdateLockedQC` reemplaza el lock cuando la vista del QC es mayor.
- DiemBFT/Aptos: `preferred_round` impone que el QC del padre tenga ronda
  `>= preferred_round`; la ronda del QC es el rango que se actualiza.

## Decisión

1. Se sustituye `locked: Option<([u8; HASH_LEN], u64)>` por
   `locked: Option<LockedQC>` con `hash`, `height` y `view` (vista del QC que
   fijó el lock).
2. En `apply_qc_commit` (regla `TwoChain`, por defecto) el lock pasa al padre
   del bloque certificado cuando:
   - la altura del padre es mayor que la del lock, o
   - la altura coincide y la vista del QC que produjo el lock es
     estrictamente mayor.
   Una vista menor o igual a igual altura **no** reemplaza el lock. La regla
   histórica `OneChain` (opt-in no BFT bajo partición) usa el mismo registro
   de lock.
3. `on_proposal` (SafeNode) exige que el padre extienda el bloque bloqueado
   comparando **altura y hash**; no se acepta un ancestro de otra altura.
4. `high_qc` conserva el rango `(altura, vista)` de `ADR-030`. `qc_view` es la
   vista común de los votos del QC (ya validada por `verify_qc`).

## Consecuencias

- **Liveness restaurada:** con `QC(A2, vista 0)` → lock `A1` y
  `QC(B2, vista 1)` conflictivo → lock `B1` con vista 1; la propuesta `B3`
  que extiende `B2` pasa SafeNode y, con `QC(B3)`, compromete `B1` (la rama A
  no estaba comprometida). Antes del fix se rechazaba con `InvalidProposal`.
- **Seguridad:** el lock nunca retrocede de vista a igual altura; un QC de
  vista menor/igual a igual altura no reemplaza el lock. La prueba de
  seguridad sigue apoyada en la intersección de quórums `2f+1` y la regla
  two-chain: un bloque ya comprometido tiene lock a altura mayor o igual que
  impide reorgs.
- **Compatibilidad:** cambia el tipo público del campo `locked`; solo lo usaban
  dos aserciones internas de tests y la documentación (`ADR-021`, actualizada
  con nota `iter-84`). Los votos y QCs en cable no cambian.

## Tests y verificación

- `tests/adversarial_negative.rs`:
  `qc_conflictivo_misma_altura_de_vista_mayor_reemplaza_lock_y_converge` y
  `qc_conflictivo_misma_altura_de_vista_menor_no_reemplaza_lock`.
- `tests/properties.rs`: `prop_convergencia_forks_misma_altura` (256 casos,
  semilla fija) verifica el lock de máximo rango `(altura, vista)` y que la
  hija `B3` pasa SafeNode.
- `tests/hotstuff2_two_chain.rs`: actualizado al nuevo `LockedQC`.
- `scripts/sim_iter84_bonsai_lock.py`: 56/56 casos de vista mayor convergen (el
  modelo viejo 0/56), 35/35 casos de vista no mayor dejan el lock intacto,
  quórum 3/4 pasa de 2 votos (halt) a 4 (progreso), invariante de 10 000 QCs.

## Límites

- El estado simplificado de MoEV no lleva un `justifyQC` explícito en cada
  propuesta; la vista del lock es la del QC que dispara `apply_qc_commit`. Si
  en el futuro el bloque viaja con su QC justificante, debe usarse directamente
  la vista de ese QC (como en el pseudocódigo de HotStuff-2).
- El rango ordena primero por altura y desempata por vista; un QC conflictivo
  de altura inferior con vista mayor no reemplaza un lock de altura superior.
  La intersección de quórums impide esa rama conflictiva si el lock ya tiene
  quórum; no se ha verificado con un modelo TLA+ ni con red real multi-máquina
  (bloqueos externos sin cambio).
- `MUT-C2` no cambia la regla de commit ni la persistencia del estado entre
  reinicios; el transporte de block-sync sigue siendo B-7.
