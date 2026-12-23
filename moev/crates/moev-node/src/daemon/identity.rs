//! Identidad Ed25519 persistente y registro de par firmado con `PoW` para DHT.

use super::config::{decode_hex_32, encode_hex};
use ed25519_dalek::{Signer as _, SigningKey};
use moev_dht::admission::mine_nonce;
use moev_dht::{NodeId as DhtNodeId, RoutingTable};
use moev_net::profile::{HardwareClass, NodeProfile, PrivacyTier};
use std::io::Write as _;
use std::path::Path;

/// Nombre del fichero de identidad del demonio dentro de `data_dir`.
pub const IDENTITY_FILE: &str = "node-identity.key";

/// Carga o genera (fail-closed) una clave Ed25519 persistida en `data_dir`.
///
/// # Errors
/// Error de E/S, entropía o formato corrupto del fichero existente.
pub fn load_or_create_signing_key(data_dir: &Path) -> Result<SigningKey, String> {
    std::fs::create_dir_all(data_dir)
        .map_err(|e| format!("no se pudo crear {}: {e}", data_dir.display()))?;
    let path = data_dir.join(IDENTITY_FILE);
    if path.exists() {
        let raw = std::fs::read_to_string(&path)
            .map_err(|e| format!("no se pudo leer {}: {e}", path.display()))?;
        let seed = decode_hex_32(raw.trim())
            .map_err(|e| format!("identidad corrupta en {}: {e}", path.display()))?;
        return Ok(SigningKey::from_bytes(&seed));
    }
    let mut seed = [0_u8; 32];
    getrandom::fill(&mut seed).map_err(|e| format!("fallo de entropía OS: {e}"))?;
    let tmp = data_dir.join(format!("{IDENTITY_FILE}.tmp.{}", std::process::id()));
    {
        let mut f = std::fs::File::create(&tmp)
            .map_err(|e| format!("no se pudo crear {}: {e}", tmp.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let perms = std::fs::Permissions::from_mode(0o600);
            let _ = std::fs::set_permissions(&tmp, perms);
        }
        f.write_all(encode_hex(&seed).as_bytes())
            .and_then(|()| f.write_all(b"\n"))
            .and_then(|()| f.sync_all())
            .map_err(|e| format!("no se pudo escribir {}: {e}", tmp.display()))?;
    }
    if let Err(e) = std::fs::rename(&tmp, &path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("no se pudo persistir {}: {e}", path.display()));
    }
    Ok(SigningKey::from_bytes(&seed))
}

/// Registro de par firmado listo para ser anunciado y admitido en la DHT.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SignedPeerRecord {
    pub hardware: i32,
    pub vram_gb: u32,
    pub rtt_ms: u32,
    pub tiers: Vec<i32>,
    pub reliability: u32,
    pub verified_stages: u32,
    pub asn: u32,
    pub pubkey_hex: String,
    pub nonce: u64,
    pub sig_hex: String,
}

impl SignedPeerRecord {
    /// Reconstruye el `NodeProfile` canónico (`node_id = blake3(pk)`).
    ///
    /// # Errors
    /// Error si `pubkey_hex` o `sig_hex` no tienen longitud válida.
    pub fn to_parts(&self) -> Result<(NodeProfile, [u8; 32], [u8; 64]), String> {
        let pk = decode_hex_32(&self.pubkey_hex)?;
        let node_id = DhtNodeId::from_public_key(&pk);
        if self.sig_hex.len() != 128 {
            return Err("sig_hex debe tener 128 caracteres hex".into());
        }
        let mut sig = [0_u8; 64];
        for (i, slot) in sig.iter_mut().enumerate() {
            *slot = u8::from_str_radix(&self.sig_hex[i * 2..i * 2 + 2], 16)
                .map_err(|_| format!("byte hex inválido en sig[{i}]"))?;
        }
        let profile = NodeProfile {
            node_id: node_id.as_bytes().to_vec(),
            hardware: self.hardware,
            vram_gb: self.vram_gb,
            rtt_ms: self.rtt_ms,
            tiers: self.tiers.clone(),
            reliability: self.reliability,
            verified_stages: self.verified_stages,
            asn: self.asn,
        };
        Ok((profile, pk, sig))
    }
}

/// Construye, mina `PoW` y firma con Ed25519 el registro de par local.
///
/// # Errors
/// Error si no se encuentra un nonce dentro del presupuesto `max_tries`.
pub fn build_signed_peer_record(
    signing_key: &SigningKey,
    asn: u32,
    pow_bits: u8,
) -> Result<SignedPeerRecord, String> {
    let pk = signing_key.verifying_key().to_bytes();
    let node_id = DhtNodeId::from_public_key(&pk);
    let profile = NodeProfile {
        node_id: node_id.as_bytes().to_vec(),
        hardware: HardwareClass::Cpu8 as i32,
        vram_gb: 0,
        rtt_ms: 1,
        tiers: vec![PrivacyTier::TierC as i32],
        reliability: 90,
        verified_stages: 0,
        asn,
    };
    let max_tries = 1_u64 << u32::from(pow_bits.min(20)).saturating_add(8);
    let nonce = mine_nonce(node_id.as_bytes(), pow_bits, max_tries)
        .ok_or_else(|| format!("no se encontró nonce PoW para pow_bits={pow_bits}"))?;
    let sig = signing_key
        .sign(&RoutingTable::peer_record_bytes(&profile))
        .to_bytes();
    Ok(SignedPeerRecord {
        hardware: profile.hardware,
        vram_gb: profile.vram_gb,
        rtt_ms: profile.rtt_ms,
        tiers: profile.tiers,
        reliability: profile.reliability,
        verified_stages: profile.verified_stages,
        asn,
        pubkey_hex: encode_hex(&pk),
        nonce,
        sig_hex: encode_hex(&sig),
    })
}
