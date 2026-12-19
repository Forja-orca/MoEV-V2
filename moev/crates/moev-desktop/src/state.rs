//! Estado compartido y utilidades de UI.

use std::time::Instant;

/// Toast notification
#[derive(Debug, Clone)]
pub struct Toast {
    pub msg: String,
    pub kind: ToastKind,
    pub created: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind { Info, Warning, Error }