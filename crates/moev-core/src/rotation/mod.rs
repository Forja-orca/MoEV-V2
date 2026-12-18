//! Rotación fractal de carga (ADR-019, iter-30): el bucle E→B→A→D→C EN EL
//! MOTOR, no solo en el modelo.
//!
//! Piezas y su papel en el bucle (docs/ROTACION_FRACTAL.md):
//! - [`fair::Wdrr`] — [A] justicia del desvío entre clusters: DRR ponderado
//!   por el aporte real (`credit::Rol::per_mille`), cota `|S_i/w_i −
//!   S_j/w_j| ≤ 2q` independiente de N (justicia fractal).
//! - [`two_choices::TwoChoices`] — [B] asignación de batches: power-of-two-
//!   choices, carga máx ∝ ln ln n / ln d + O(1) (casi plana a cualquier escala).
//! - [`epoch_seq::EpochSeqGuard`] — [D] dedup idempotente `(epoch, seq)` del
//!   handoff make-before-break: los duplicados del solape son inocuos y el
//!   replay NO muta el ledger.
//! - [`mbb::MbbPlan`] / [`mbb::MbbHandoff`] — [D] ISS-8b (iter-32): la
//!   VENTANA de solape W = 2,00 s con validación demostrable
//!   (`μ_A + μ_B ≥ λ` en el solape, `μ_B ≥ λ` post-cierre — frontera
//!   vinculante desde iter-35 según la ley D1b — y
//!   `W ≥ W_min = H + 3·RTT`) y simulador del motor: BBM pierde `λ·H`
//!   receipts, MBB pierde 0.
//! - [`erasure::ErasureCode`] — [C] durabilidad: Reed–Solomon sistemático
//!   con matriz de Cauchy sobre GF(256); RS(20,12) sobrevive 8 caídas.
//!
//! Oráculo ejecutable (mismas cotas, Python): `scripts/rotation_model.py`
//! (semilla 2718). Criterios de cierre de ISS-8:
//! `tests/rotation_cierre_iss8.rs`.

pub mod epoch_seq;
pub mod erasure;
pub mod fair;
pub mod mbb;
pub mod two_choices;

pub use epoch_seq::EpochSeqGuard;
pub use erasure::ErasureCode;
pub use fair::Wdrr;
pub use mbb::{MbbError, MbbHandoff, MbbPlan, MBB_WINDOW_S, RTT_INTER_REF_S, T_VERIF_REF_S};
pub use two_choices::TwoChoices;
