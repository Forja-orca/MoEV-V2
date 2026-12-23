# ADR-022 — HotStuff-2: `SafeNode`, quórum `2f+1` de view-change y enlace de `high_qc`

- **Estado:** Aceptado e implementado (`iter-59a`, cierra `FC-01..FC-05`).
- **Contexto:** La auditoría fresca sobre `main @ 1b64d83` detectó que `ADR-022` se referenciaba en auditorías previas sin documento ni cierre real en código:
  1. `view_bytes` no incluía `high_qc`, permitiendo reutilizar la firma de un `ViewChange` con un `high_qc` distinto.
  2. `apply_view_change` avanzaba `self.view` con **un único** `ViewChange` firmado (un solo nodo bizantino podía desincronizar vistas y saltar `+FUTURE_VIEW_WINDOW`).
  3. `on_proposal` calculaba `tip_height` global sobre todos los forks (bloqueando propuestas honestas tras equivocación), no verificaba `block.proposer ∈ committee` y nunca leía `self.locked` (`SafeNode`).
  4. `on_vote` aceptaba votos de bloques desconocidos sin cota superior (`OOM` y envenenamiento de `high_qc`), y `height == 0` en génesis.
  5. `insert_block_from_peer` no invocaba `apply_qc_commit(justify)`, y `WireQC.votes` carecía de cota de decodificación.
- **Decisión:**
  1. `view_bytes(new_view, next_leader, voter, high_qc)` vincula criptográficamente el digest `BLAKE3` de `high_qc` (o `[0; 32]` para `None`).
  2. `apply_view_change` acumula respaldos válidos en `pending_vc[(new_view, next_leader)]` y **solo** avanza `self.view` al alcanzar **`2f+1` votantes distintos** del comité (además de `apply_view_change_quorum` explícito para `TimeoutCertificate`).
  3. `on_proposal` valida altura **local a la rama** (`block.height == parent.height + 1`), cota `FUTURE_HEIGHT_WINDOW = 50`, pertenencia `block.proposer ∈ committee` y **`SafeNode`** (`self.locked` debe ser ancestro de `block.parent`).
  4. `on_vote` exige `vote.height > 0`, `vote.height > committed_height`, `vote.height <= committed_height + FUTURE_HEIGHT_WINDOW`, existencia de `vote.block` en `self.blocks` y `block.height == vote.height`.
  5. `on_qc` valida `qc.height > 0` y coincidencia con `block.height` si el bloque es conocido; `insert_block_from_peer` aplica `apply_qc_commit(justify)`.
  6. `WireQC.votes` se acota a `MAX_QC_VOTES = 1024` al decodificar JSON.
- **Verificación:** `moev-consensus/tests/chaos_30pct_byzantine.rs` (`n = 13, f = 4`, `30.8 %` bizantinos) + tests adversariales actualizados.
- **Referencia:** Malkhi & Nayak (2023), *HotStuff-2: Optimal Two-Phase Responsive BFT*, ePrint 2023/397.
