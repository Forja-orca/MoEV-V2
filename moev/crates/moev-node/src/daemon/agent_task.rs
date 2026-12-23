//! Integración MAPE-K y persistencia firmada del ledger en `moev daemon`.

use moev_agent::ledger::{Ledger, LedgerKind};
use moev_agent::testcfg;
use moev_agent::MapeKAgent;
use std::path::{Path, PathBuf};

/// Nombre del fichero JSON persistente del ledger del agente.
pub const LEDGER_FILE: &str = "agent-ledger.json";

/// Agente + ruta de persistencia atómica del demonio.
pub struct DaemonAgent {
    pub agent: MapeKAgent,
    pub ledger_path: PathBuf,
}

impl DaemonAgent {
    /// Carga (y verifica cadena/firmas) o crea el ledger firmado e instancia
    /// el agente MAPE-K con la etapa solicitada (`1` = observe-only por defecto).
    ///
    /// # Errors
    /// Error si el ledger existente está corrupto o no verifica firmas.
    pub fn open(data_dir: &Path, seed: [u8; 32], stage: u8) -> Result<Self, String> {
        let ledger_path = data_dir.join(LEDGER_FILE);
        let ledger = Ledger::load_or_create_json(seed, &ledger_path)
            .map_err(|e| format!("ledger inválido en {}: {e}", ledger_path.display()))?;
        let mut rules = testcfg::rules();
        rules.stage = stage;
        let actions = testcfg::actions();
        Ok(Self {
            agent: MapeKAgent::new(rules, actions, ledger),
            ledger_path,
        })
    }

    /// Registra un commit `HotStuff-2` en el ledger firmado.
    pub fn record_commit(
        &mut self,
        ts_ms: u64,
        height: u64,
        block_hash: String,
        qc_signers: Vec<u64>,
    ) {
        let _ = self.agent.ledger.try_append(
            ts_ms,
            LedgerKind::ConsensusCommit {
                height,
                block_hash,
                qc_signers,
            },
        );
    }

    /// Registra un cambio de vista respaldado por quórum `2f+1`.
    pub fn record_view_change(
        &mut self,
        ts_ms: u64,
        new_view: u64,
        next_leader: u64,
        backers: Vec<u64>,
    ) {
        let _ = self.agent.ledger.try_append(
            ts_ms,
            LedgerKind::ViewChange {
                new_view,
                next_leader,
                backers,
            },
        );
    }

    /// Guarda atómicamente el ledger en disco.
    ///
    /// # Errors
    /// Error de E/S si falla el guardado.
    pub fn persist(&self) -> Result<(), String> {
        self.agent
            .ledger
            .save_json(&self.ledger_path)
            .map_err(|e| format!("no se pudo persistir {}: {e}", self.ledger_path.display()))
    }
}
