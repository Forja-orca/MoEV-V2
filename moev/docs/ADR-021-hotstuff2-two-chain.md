# ADR-021 — HotStuff-2 (two-chain commit rule) como regla por defecto

- **Estado**: Aceptado (iter-47, 2026-12-22) — **Valor por defecto desde `iter-53` (2026-12-22, H-01)**
- **Alcance**: `crates/moev-consensus/src/lib.rs` — `CommitRule::{OneChain, TwoChain}` y `HotStuffState::qcs`
- **Referencias**: Malkhi & Nayak (2023), *"HotStuff-2: Optimal Two-Phase Responsive BFT"*, IACR ePrint 2023/397; complementa a `ADR-020-commit-rule.md`.

## Contexto

`ADR-020` documentó la regla **one-chain** como comportamiento histórico del
estado `HotStuffState` (y los tests de `iter-19..iter-46` verifican sus alturas
de commit). Para entornos adversos donde se desea mayor margen de seguridad frente
a bloqueos ocultos (*hidden locks*) sin pagar las 3 rondas del HotStuff clásico,
HotStuff-2 establece la regla **two-chain**:

- Un bloque abuelo `B_0` se compromete únicamente cuando existe una cadena
  directa de **dos QCs consecutivos**: `QC(B_1)` (donde `B_1.parent == B_0` y
  `B_1.height == B_0.height + 1`) y `QC(B_2)` (donde `B_2.parent == B_1` y
  `B_2.height == B_1.height + 1`).
- El bloqueo (`locked`) avanza al padre `B_1` al observar `QC(B_2)`.
- Durante `view-change`, `apply_view_change` exige verificación criptográfica
  completa del `high_qc` (`verify_qc`, `iter-46`) antes de mutar `view`.

## Decisión

Desde **`iter-53` (H-01)**, **`CommitRule::TwoChain`** es el **valor por
defecto** de `CommitRule::default()`, `HotStuffState::new(...)` y
`HotStuffState::new_hotstuff2(...)` (que delega en `new`). La regla histórica
`CommitRule::OneChain` (`ADR-020`) se conserva únicamente como opt-in explícito
vía `HotStuffState::new_one_chain(...)` o `.with_commit_rule(CommitRule::OneChain)`
con advertencia expresa de que **no es BFT completo bajo partición**.

- Cada `QC` verificado (vía `on_vote`, `on_qc` o `insert_block_from_peer`) se
  registra en `qcs: BTreeMap<[u8; HASH_LEN], QC>`.
- Con `CommitRule::TwoChain`:
  - `apply_qc_commit(qc)` solo compromete `grandparent` cuando `parent` está
    presente en `self.qcs` y las alturas son estrictamente consecutivas
    (`grandparent.height + 1 == parent.height && parent.height + 1 == block.height`).
  - `self.locked` se actualiza al padre del bloque certificado. **Nota `iter-84`
    (`ADR-031`, `MUT-C2`):** `locked` es ahora `LockedQC { hash, height, view }`
    y, a igual altura, un QC de vista estrictamente mayor reemplaza el lock.
- `OneChain` conserva exactamente el comportamiento de `ADR-020`.

## Consecuencias

- **Positiva**: seguridad reforzada de dos QCs consecutivos disponible sin
  romper el contrato histórico de `ADR-020`.
- **Negativa**: +1 ronda/RTT de latencia de finality bajo `TwoChain` (idéntica a
  HotStuff-2 ePrint 2023/397).
- **Verificación**: tests dedicados en `crates/moev-consensus/tests/hotstuff2_two_chain.rs`.
