# ADR-030 — Voto por vista y rango de QC `(altura, vista)` en HotStuff-2 (`MUT-C1`)

- **Estado:** aceptado (`iter-83`, 2026-12-24). Corrige una regla de seguridad
  demasiado estricta de `iter-63` (`no_doble_propuesta_conflictiva_entre_vistas_sin_qc`)
  y el registro `voted` por altura de `iter-73`.
- **Contexto:** la relectura fresca de `iter-83` y la literatura primaria de
  HotStuff-2 (Malkhi & Nayak, ePrint 2023/397), DiemBFT v4 y AptosBFT muestran
  que la seguridad entre vistas se apoya en (a) **un voto por vista** y (b) el
  **rango del QC** (vista en que se certificó), no en prohibir todo bloque
  distinto a la misma altura. Prohibir `vote.block != prev_block` aunque
  `vote.view > prev_view` (y rechazar localmente un bloque nuevo tras un
  view-change sin QC) impide que una altura fallida reúna `2f+1` votos nuevos:
  si más de `f` réplicas ya votaron el bloque viejo, la altura queda bloqueada
  (halt de liveness; incidente real NOVAI documentado en la comunidad Rust).
- **Decisión:**
  1. `on_vote`: `voted[altura][votante] = (última_vista, bloque)` rechaza solo
     vistas `<= última_vista` (equivocación o regresión en la misma vista). En
     una vista estrictamente mayor se acepta el voto por otro bloque a la misma
     altura, se retira el voto del bucket antiguo y cuenta para el bucket
     `(altura, vista, bloque)` nuevo. `verify_qc` ya exige vista homogénea.
  2. `on_proposal` local: `local_voted_height[altura] = (vista, bloque)` veta
     un bloque distinto en la misma vista o si existe `high_qc` en/por encima de
     la altura (un QC ya fijó la cadena); lo permite en una vista superior si
     no hay QC a esa altura. Se mantiene `proposed_by_view_height` (un bloque
     por vista y altura).
  3. `high_qc` se adopta por rango `(altura, vista_del_QC)` (`adopt_high_qc`),
     sustituyendo la comparación solo por altura en `on_vote`, `on_qc`,
     `insert_block_from_peer`, `apply_view_change` y
     `apply_view_change_quorum`. A igual altura, un QC de vista mayor reemplaza
     al de vista menor (HotStuff-2 ordena por vista).
- **Consecuencias:**
  - Liveness restaurada: una ronda sin QC puede proponer y certificar un bloque
    nuevo en la vista siguiente; dos votos de la misma vista siguen rechazados.
  - Tests actualizados: `vista_superior_sin_qc_permite_bloque_nuevo_y_veta_equivocacion_en_vista`,
    `on_vote_acepta_bloque_distinto_en_vista_superior_y_forma_qc`; se conserva
    `no_doble_voto_misma_altura_tras_qc` (misma vista) y
    `repropuesta_mismo_bloque_tras_view_change_alcanza_quorum_sin_deadlock`.
  - **Límite residual (`MUT-C2`):** `locked` sigue indexado por `(hash, altura)`
    y no guarda la vista del QC que lo fijó; con QCs conflictivos a la misma
    altura cuyos padres difieran, la poda de `locked` puede rechazar la cadena
    del QC de vista mayor.
  - **Actualización `iter-84`:** `MUT-C2` se cierra en [`ADR-031`](ADR-031-lock-rank-hotstuff2.md)
    con `LockedQC { hash, height, view }`, reemplazo del lock a igual altura
    por vista estrictamente mayor, tests de convergencia y propiedad de 256
    casos.
- **Evidencia:** `crates/moev-consensus/src/lib.rs`,
  `crates/moev-consensus/tests/adversarial_negative.rs`,
  `evidence/iter83-gates.log`; fuentes en `docs/AUDIT_ITER83.md §2`.
