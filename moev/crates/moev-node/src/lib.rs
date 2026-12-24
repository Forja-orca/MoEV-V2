//! Biblioteca compartida de `moev-node`: daemón QUIC mTLS que integra
//! `moev-consensus`, `moev-dht`, `moev-net`, `moev-relay` y `moev-agent`.

#![forbid(unsafe_code)]

#[cfg(feature = "daemon")]
pub mod daemon;

/// CLI moev placement (PLAN1, iter-80).
pub mod placement_cli;
