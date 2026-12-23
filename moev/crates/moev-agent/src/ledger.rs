//! Knowledge — ledger firmado con cadena de hashes (ed25519 + blake3).
//!
//! Toda decisión del agente y todo veredicto del Verificador quedan aquí.
//! Reproducible: mismas entradas + misma clave → mismo ledger hasta el bit.

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};

/// Tipos de registro del ledger (enum cerrado).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LedgerKind {
    /// Decisión del bucle (observe-only o propuesta).
    Decision {
        rule_id: String,
        action: String,
        executed: bool,
    },
    /// Veredicto del Verificador.
    Verdict {
        action: String,
        accepted: bool,
        reason: String,
    },
    /// Escalado por circuit-breaker.
    Escalated { action: String, attempts: u32 },
    /// Violación de esquema del Monitor (sensor mentiroso).
    SchemaViolation { detail: String },
    /// Endpoint de egreso denegado.
    EgressDenied { target: String },
    /// Bloque comprometido por `HotStuff` con `QC` de quórum `2f+1` (T2).
    ///
    /// Altura, hash `BLAKE3` hex del bloque y los votantes del quórum.
    ConsensusCommit {
        height: u64,
        block_hash: String,
        qc_signers: Vec<u64>,
    },
    /// Transición de vista de `HotStuff` respaldada por `2f+1` view-changes.
    ///
    /// Nueva vista, próximo líder y firmantes (iter-19 T2).
    ViewChange {
        new_view: u64,
        next_leader: u64,
        backers: Vec<u64>,
    },
}

/// Entrada del ledger: payload canónico → hash blake3 encadenado → firma.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerEntry {
    pub seq: u64,
    pub ts_ms: u64,
    pub kind: LedgerKind,
    pub payload_hash: [u8; 32],
    pub prev_hash: [u8; 32],
    /// Firma ed25519 del par (`prev_hash`, `payload_hash`) — 64 bytes.
    pub sig: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LedgerError {
    BadChain {
        at_seq: u64,
    },
    BadSignature {
        at_seq: u64,
    },
    /// Tope de entradas alcanzado (caos disk-full): el ledger rechaza
    /// escribir y queda degradado en vez de crecer sin límite.
    Full,
}

/// Génesis: 32 bytes cero como `prev_hash` de la primera entrada.
const GENESIS: [u8; 32] = [0u8; 32];

pub struct Ledger {
    entries: Vec<LedgerEntry>,
    /// ISS caos iter-10: tope de entradas (simula disco lleno); `None` =
    /// sin tope (default de `from_seed`).
    limit: Option<usize>,
    /// Se activa cuando un append se descarta por tope alcanzado.
    degraded: bool,
    key: SigningKey,
    vk: VerifyingKey,
}

fn kind_payload(kind: &LedgerKind, ts_ms: u64) -> Vec<u8> {
    serde_json::to_vec(&(kind, ts_ms)).expect("serialización de ledger no puede fallar")
}

impl Ledger {
    /// Clave determinista desde semilla (reproducibilidad: misma semilla →
    /// mismo ledger; la clave de producción entra por config del operador).
    /// Clave determinista desde semilla (reproducibilidad: misma semilla →
    /// mismo ledger; la clave de producción entra por config del operador).
    #[must_use]
    pub fn from_seed(seed: [u8; 32]) -> Self {
        let key = SigningKey::from_bytes(&seed);
        let vk = key.verifying_key();
        Self {
            entries: Vec::new(),
            limit: None,
            degraded: false,
            key,
            vk,
        }
    }

    /// Ledger con tope de entradas (caos disk-full): al alcanzar el tope,
    /// `try_append` falla y el ledger queda marcado como degradado.
    #[must_use]
    pub fn with_limit(seed: [u8; 32], max_entries: usize) -> Self {
        Self {
            limit: Some(max_entries),
            ..Self::from_seed(seed)
        }
    }

    /// ¿Se descartó alguna entrada por tope? (disk-full simulado)
    #[must_use]
    pub const fn is_degraded(&self) -> bool {
        self.degraded
    }

    /// ¿Alcanzó el tope antes de intentar un nuevo append?
    #[must_use]
    pub fn at_capacity(&self) -> bool {
        self.limit.is_some_and(|cap| self.entries.len() >= cap)
    }

    /// Persiste de forma atómica (`tmp` + `sync_all` + `rename`) las entradas
    /// firmadas del ledger en formato JSON (`PR-J`, `iter-67`).
    ///
    /// # Errors
    /// `io::Error` ante fallo de serialización o E/S.
    pub fn save_json(&self, path: &std::path::Path) -> std::io::Result<()> {
        use std::io::Write as _;
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let bytes = serde_json::to_vec_pretty(&self.entries)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        let seq = {
            static TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        };
        let tmp = path.with_extension(format!("json.tmp.{}.{seq}", std::process::id()));
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
        drop(f);
        if let Err(e) = std::fs::rename(&tmp, path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        #[cfg(unix)]
        if let Some(parent) = path.parent() {
            let dir = if parent.as_os_str().is_empty() {
                std::path::Path::new(".")
            } else {
                parent
            };
            if let Ok(d) = std::fs::File::open(dir) {
                let _ = d.sync_all();
            }
        }
        Ok(())
    }

    /// Carga y verifica criptográficamente cadena + firmas de un ledger guardado
    /// con [`Self::save_json`]. Si no existe, devuelve un ledger vacío nuevo.
    ///
    /// # Errors
    /// `io::Error` si excede 16 MiB, es symlink, el JSON no es legible o no verifica.
    pub fn load_or_create_json(seed: [u8; 32], path: &std::path::Path) -> std::io::Result<Self> {
        const MAX_LEDGER_BYTES: u64 = 16 * 1024 * 1024;
        let meta = match std::fs::symlink_metadata(path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::from_seed(seed));
            }
            Err(e) => return Err(e),
        };
        if meta.file_type().is_symlink() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "ledger symlink rechazado",
            ));
        }
        if meta.len() > MAX_LEDGER_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "ledger excede límite de 16 MiB",
            ));
        }
        let raw = std::fs::read(path)?;
        let entries: Vec<LedgerEntry> = serde_json::from_slice(&raw)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        Self::from_seed_and_entries(seed, entries).map_err(|e| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("ledger corrupto o firma inválida: {e:?}"),
            )
        })
    }

    /// Append que respeta el tope: `Err(LedgerFull)` al llenarse (el agente
    /// degrada a no-ejecutar en vez de perder auditoría silenciosamente).
    ///
    /// # Errors
    /// [`LedgerError::Full`] si el tope de entradas está alcanzado.
    pub fn try_append(
        &mut self,
        ts_ms: u64,
        kind: LedgerKind,
    ) -> Result<&LedgerEntry, LedgerError> {
        if let Some(cap) = self.limit {
            if self.entries.len() >= cap {
                self.degraded = true;
                return Err(LedgerError::Full);
            }
        }
        Ok(self.append(ts_ms, kind))
    }

    /// Reconstruye el ledger desde entradas externas (replay/auditoría).
    ///
    /// # Errors
    /// [`LedgerError`] si la cadena de hashes o alguna firma no verifica.
    pub fn from_seed_and_entries(
        seed: [u8; 32],
        entries: Vec<LedgerEntry>,
    ) -> Result<Self, LedgerError> {
        let l = Self::from_seed(seed);
        l.verify_entries(&entries)?;
        Ok(Self {
            entries,
            limit: None,
            degraded: false,
            key: l.key,
            vk: l.vk,
        })
    }

    /// Añade una entrada firmada encadenada al ledger.
    ///
    /// # Panics
    /// No paniquea: `serde_json` sobre tipos del enum no puede fallar.
    pub fn append(&mut self, ts_ms: u64, kind: LedgerKind) -> &LedgerEntry {
        let prev_hash = self.entries.last().map_or(GENESIS, |e| e.payload_hash);
        let payload_hash: [u8; 32] = *blake3::hash(&kind_payload(&kind, ts_ms)).as_bytes();
        let seq = u64::try_from(self.entries.len()).unwrap_or(u64::MAX);
        // El hash de la cadena incluye el prev para detectar reordenación.
        let mut chain_input = Vec::with_capacity(64);
        chain_input.extend_from_slice(&prev_hash);
        chain_input.extend_from_slice(&payload_hash);
        let sig = self.key.sign(&chain_input).to_bytes();
        let entry = LedgerEntry {
            seq,
            ts_ms,
            kind,
            payload_hash,
            prev_hash,
            sig: sig.to_vec(),
        };
        self.entries.push(entry);
        self.entries.last().expect("recién insertado")
    }

    #[must_use]
    pub fn entries(&self) -> &[LedgerEntry] {
        &self.entries
    }

    #[must_use]
    pub const fn verifying_key(&self) -> &VerifyingKey {
        &self.vk
    }

    /// Verifica cadena + firmas de una lista de entradas (replay/auditoría).
    ///
    /// # Errors
    /// [`LedgerError::BadChain`] ante hash/seq/prev inconsistentes o payload
    /// alterado; [`LedgerError::BadSignature`] ante firma inválida o longitud
    /// distinta de 64 bytes.
    pub fn verify_entries(&self, entries: &[LedgerEntry]) -> Result<(), LedgerError> {
        let mut prev = GENESIS;
        for (i, e) in entries.iter().enumerate() {
            let seq = u64::try_from(i).unwrap_or(u64::MAX);
            if e.seq != seq || e.prev_hash != prev {
                return Err(LedgerError::BadChain { at_seq: seq });
            }
            if e.payload_hash != *blake3::hash(&kind_payload(&e.kind, e.ts_ms)).as_bytes() {
                return Err(LedgerError::BadChain { at_seq: seq });
            }
            let mut chain_input = Vec::with_capacity(64);
            chain_input.extend_from_slice(&e.prev_hash);
            chain_input.extend_from_slice(&e.payload_hash);
            let sig_arr: [u8; 64] = match e.sig.as_slice().try_into() {
                Ok(a) => a,
                Err(_) => return Err(LedgerError::BadSignature { at_seq: seq }),
            };
            let sig = Signature::from_bytes(&sig_arr);
            if self.vk.verify_strict(&chain_input, &sig).is_err() {
                return Err(LedgerError::BadSignature { at_seq: seq });
            }
            prev = e.payload_hash;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cadena_firmada_y_verificable() {
        let mut l = Ledger::from_seed([7u8; 32]);
        l.append(
            1_000,
            LedgerKind::Decision {
                rule_id: "R-UPD-001".into(),
                action: "RevertUpdate".into(),
                executed: false,
            },
        );
        l.append(
            1_100,
            LedgerKind::Verdict {
                action: "RevertUpdate".into(),
                accepted: true,
                reason: "golden".into(),
            },
        );
        assert_eq!(l.verify_entries(l.entries()), Ok(()));
    }

    #[test]
    fn mutar_una_entrada_rompe_cadena() {
        let mut l = Ledger::from_seed([9u8; 32]);
        l.append(
            1,
            LedgerKind::Escalated {
                action: "EvictPeer".into(),
                attempts: 3,
            },
        );
        l.append(
            2,
            LedgerKind::EgressDenied {
                target: "evil".into(),
            },
        );
        let mut entries = l.entries().to_vec();
        entries[0].ts_ms = 999_999;
        assert!(matches!(
            l.verify_entries(&entries),
            Err(LedgerError::BadChain { at_seq: 0 })
        ));
    }
}
