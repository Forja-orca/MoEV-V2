//! Configuración estricta (`deny_unknown_fields`) de `moev daemon`.

use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::path::PathBuf;

/// Par autorizado dentro del comité BFT del demonio.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PeerConfig {
    /// Identificador lógico BFT (`0..n`).
    pub node_id: u64,
    /// Dirección UDP/QUIC accesible del par.
    pub addr: SocketAddr,
    /// Clave pública Ed25519 (64 caracteres hex minúscula/mayúscula).
    pub pubkey_hex: String,
}

/// Configuración del demonio unificado `moev daemon`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DaemonConfig {
    /// Identificador lógico BFT de este nodo (`0..n`).
    pub node_id: u64,
    /// Dirección UDP/QUIC local de escucha (p. ej. `127.0.0.1:19400`).
    pub bind: SocketAddr,
    /// Directorio persistente del nodo (identidad + ledger firmado).
    pub data_dir: PathBuf,
    /// Pares del comité BFT (puede incluir o excluir el propio nodo).
    pub peers: Vec<PeerConfig>,
    /// Fallos bizantinos tolerados (`n = 3*f + 1`).
    #[serde(default = "default_f")]
    pub committee_f: usize,
    /// Dificultad `PoW` exigida en la DHT (`AdmissionPolicy::production() = 12`).
    #[serde(default = "default_pow_bits")]
    pub pow_bits: u8,
    /// Máximo de nodos por ASN y bucket en la DHT.
    #[serde(default = "default_max_per_asn")]
    pub max_per_asn_per_bucket: u8,
    /// ASN declarado de este nodo (por defecto ASN privado RFC 6996 `64512`).
    #[serde(default = "default_asn")]
    pub asn: u32,
    /// Habilita lookups BGP/ASN externos vía `whois.cymru.com` en `spawn_blocking`.
    #[serde(default)]
    pub enable_public_asn_lookup: bool,
    /// Etapa del agente MAPE-K (`1` = observe-only por defecto).
    #[serde(default = "default_agent_stage")]
    pub agent_stage: u8,
    /// Número objetivo de alturas comprometidas (`0` = continuo hasta señal).
    #[serde(default)]
    pub target_commits: u64,
    /// Timeout de propuesta/vista en ms.
    #[serde(default = "default_view_timeout_ms")]
    pub view_timeout_ms: u64,
}

const fn default_f() -> usize {
    1
}
const fn default_pow_bits() -> u8 {
    12
}
const fn default_max_per_asn() -> u8 {
    2
}
const fn default_asn() -> u32 {
    64_512
}
const fn default_agent_stage() -> u8 {
    1
}
const fn default_view_timeout_ms() -> u64 {
    500
}

impl DaemonConfig {
    /// Carga y valida estrictamente un fichero TOML.
    ///
    /// # Errors
    /// Error descriptivo ante E/S, campos desconocidos o configuración inválida.
    pub fn from_toml_file(path: &std::path::Path) -> Result<Self, String> {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| format!("no se pudo leer {}: {e}", path.display()))?;
        let cfg: Self = toml::from_str(&raw)
            .map_err(|e| format!("TOML inválido en {}: {e}", path.display()))?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// Valida invariantes BFT, DHT y agente antes de abrir sockets.
    ///
    /// # Errors
    /// Error textual si algún parámetro incumple los invariantes.
    pub fn validate(&self) -> Result<(), String> {
        let n = self
            .committee_f
            .checked_mul(3)
            .and_then(|v| v.checked_add(1))
            .ok_or_else(|| "committee_f desborda usize".to_string())?;
        if n < 4 {
            return Err("committee_f debe ser >= 1 (n >= 4)".into());
        }
        if self.bind.ip().is_unspecified() {
            return Err("bind no puede ser 0.0.0.0 ni ::".into());
        }
        if self.node_id >= u64::try_from(n).unwrap_or(u64::MAX) {
            return Err(format!("node_id {} fuera de 0..{n}", self.node_id));
        }
        if self.agent_stage == 0 || self.agent_stage > 3 {
            return Err("agent_stage debe estar en 1..=3".into());
        }
        if self.asn == 0 {
            return Err("asn no puede ser 0 (RFC 7607)".into());
        }
        if self.max_per_asn_per_bucket == 0 {
            return Err("max_per_asn_per_bucket debe ser >= 1".into());
        }
        if self.pow_bits > 20 {
            return Err("pow_bits excede máximo seguro (20)".into());
        }
        if self.view_timeout_ms < 25 {
            return Err("view_timeout_ms debe ser >= 25 ms".into());
        }
        let mut seen_ids = std::collections::BTreeSet::new();
        let mut seen_pks = std::collections::BTreeSet::new();
        let mut seen_addrs = std::collections::BTreeSet::new();
        for p in &self.peers {
            if p.node_id >= u64::try_from(n).unwrap_or(u64::MAX) {
                return Err(format!("peer node_id {} fuera de 0..{n}", p.node_id));
            }
            if p.addr.port() == 0 {
                return Err(format!("peer {} con puerto 0", p.node_id));
            }
            if !seen_ids.insert(p.node_id) {
                return Err(format!("peer node_id duplicado: {}", p.node_id));
            }
            let pk = decode_hex_32(&p.pubkey_hex)
                .map_err(|e| format!("pubkey_hex inválida para peer {}: {e}", p.node_id))?;
            if !seen_pks.insert(pk) {
                return Err(format!("pubkey_hex duplicada en peer {}", p.node_id));
            }
            if !seen_addrs.insert(p.addr) {
                return Err(format!("addr duplicada en peer {}", p.node_id));
            }
        }
        Ok(())
    }
}

/// Decodifica exactamente 64 dígitos hexadecimales ASCII a `[u8; 32]`.
///
/// # Errors
/// Error textual si la longitud ≠ 64, contiene UTF-8 no ASCII o hex inválido.
pub fn decode_hex_32(s: &str) -> Result<[u8; 32], String> {
    if !s.is_ascii() || s.len() != 64 {
        return Err(format!(
            "esperados 64 hex chars ASCII, recibidos {}",
            s.len()
        ));
    }
    let mut out = [0_u8; 32];
    for (i, chunk) in s.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        let pair =
            std::str::from_utf8(chunk).map_err(|_| format!("UTF-8 inválido en posición {i}"))?;
        out[i] = u8::from_str_radix(pair, 16)
            .map_err(|_| format!("byte hex inválido en posición {i}"))?;
    }
    Ok(out)
}

/// Decodifica exactamente 128 dígitos hexadecimales ASCII a `[u8; 64]`.
///
/// # Errors
/// Error textual si la longitud ≠ 128, contiene UTF-8 no ASCII o hex inválido.
pub fn decode_hex_64(s: &str) -> Result<[u8; 64], String> {
    if !s.is_ascii() || s.len() != 128 {
        return Err(format!(
            "esperados 128 hex chars ASCII, recibidos {}",
            s.len()
        ));
    }
    let mut out = [0_u8; 64];
    for (i, chunk) in s.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        let pair =
            std::str::from_utf8(chunk).map_err(|_| format!("UTF-8 inválido en posición {i}"))?;
        out[i] = u8::from_str_radix(pair, 16)
            .map_err(|_| format!("byte hex inválido en posición {i}"))?;
    }
    Ok(out)
}

/// Codifica bytes a hexadecimal en minúsculas.
#[must_use]
pub fn encode_hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use core::fmt::Write as _;
        let _ = write!(s, "{b:02x}");
    }
    s
}
