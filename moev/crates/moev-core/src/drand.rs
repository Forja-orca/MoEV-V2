//! Beacon público de aleatoriedad `drand quicknet` (`PR-K`, `iter-68`).
//!
//! Parámetros oficiales de League of Entropy (`bls-unchained-g1-rfc9380`):
//! - `chain_hash`: `52db9ba70e0cc0f6eaf7803dd07447a1f5477735fd3f661792ba94600c84e971`
//! - `public_key` (G2, 96 B)
//! - `genesis_time`: `1_692_803_367` (2023-08-23 15:09:27 UTC)
//! - `period`: `3` s
//! - `randomness = SHA-256(signature)`
//!
//! Codec binario `DRND1` para `SessionLog` `kind = 7` (`KIND_DRAND_BEACON`):
//! `[b"DRND1" (5 B)][round u64 LE (8 B)][signature G1 (48 B)][randomness (32 B)]` = **93 B exactos**.

#![forbid(unsafe_code)]

use crate::error::CoreError;

/// Magic del registro binario `SessionLog kind = 7`.
pub const DRAND_MAGIC: &[u8; 5] = b"DRND1";
/// Longitud exacta de un registro `DRND1` (5 + 8 + 48 + 32 = 93 B).
pub const DRAND_RECORD_LEN: usize = 93;
/// Chain hash oficial de `drand quicknet` (mainnet).
pub const QUICKNET_CHAIN_HASH: &str =
    "52db9ba70e0cc0f6eaf7803dd07447a1f5477735fd3f661792ba94600c84e971";
/// Marca temporal Unix de génesis de `quicknet`.
pub const QUICKNET_GENESIS_UNIX: u64 = 1_692_803_367;
/// Periodo entre rondas de `quicknet` (segundos).
pub const QUICKNET_PERIOD_SECS: u64 = 3;
/// Clave pública de grupo G2 (96 B) de `drand quicknet`.
pub const QUICKNET_PUBKEY_G2: [u8; 96] = [
    0x83, 0xcf, 0x0f, 0x28, 0x96, 0xad, 0xee, 0x7e, 0xb8, 0xb5, 0xf0, 0x1f, 0xca, 0xd3, 0x91, 0x22,
    0x12, 0xc4, 0x37, 0xe0, 0x07, 0x3e, 0x91, 0x1f, 0xb9, 0x00, 0x22, 0xd3, 0xe7, 0x60, 0x18, 0x3c,
    0x8c, 0x4b, 0x45, 0x0b, 0x6a, 0x0a, 0x6c, 0x3a, 0xc6, 0xa5, 0x77, 0x6a, 0x2d, 0x10, 0x64, 0x51,
    0x0d, 0x1f, 0xec, 0x75, 0x8c, 0x92, 0x1c, 0xc2, 0x2b, 0x0e, 0x17, 0xe6, 0x3a, 0xaf, 0x4b, 0xcb,
    0x5e, 0xd6, 0x63, 0x04, 0xde, 0x9c, 0xf8, 0x09, 0xbd, 0x27, 0x4c, 0xa7, 0x3b, 0xab, 0x4a, 0xf5,
    0xa6, 0xe9, 0xc7, 0x6a, 0x4b, 0xc0, 0x9e, 0x76, 0xea, 0xe8, 0x99, 0x1e, 0xf5, 0xec, 0xe4, 0x5a,
];

/// Registro persistible `DRND1` (`KIND_DRAND_BEACON = 7`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrandBeaconRecord {
    /// Número de ronda de `quicknet` (`>= 1`).
    pub round: u64,
    /// Firma BLS12-381 G1 comprimida (48 B).
    pub signature: [u8; 48],
    /// Aleatoriedad derivada `SHA-256(signature)`.
    pub randomness: [u8; 32],
}

impl DrandBeaconRecord {
    /// Serializa a 93 bytes exactos (`DRND1`).
    #[must_use]
    pub fn encode(&self) -> [u8; DRAND_RECORD_LEN] {
        let mut out = [0_u8; DRAND_RECORD_LEN];
        out[..5].copy_from_slice(DRAND_MAGIC);
        out[5..13].copy_from_slice(&self.round.to_le_bytes());
        out[13..61].copy_from_slice(&self.signature);
        out[61..93].copy_from_slice(&self.randomness);
        out
    }

    /// Decodifica estrictamente un registro `DRND1` (sin bytes extra y `round >= 1`).
    ///
    /// # Errors
    /// [`CoreError::BadLength`] o [`CoreError::BrokenChain`] ante cabecera o datos inválidos.
    pub fn decode_strict(buf: &[u8]) -> Result<Self, CoreError> {
        if buf.len() != DRAND_RECORD_LEN {
            return Err(CoreError::BadLength(DRAND_RECORD_LEN, buf.len()));
        }
        if &buf[..5] != DRAND_MAGIC {
            return Err(CoreError::BrokenChain("magic DRND1 inválido".into()));
        }
        let round_bytes: [u8; 8] = buf[5..13]
            .try_into()
            .map_err(|_| CoreError::BrokenChain("round DRND1 inválido".into()))?;
        let round = u64::from_le_bytes(round_bytes);
        if round == 0 {
            return Err(CoreError::BrokenChain("round DRND1 debe ser >= 1".into()));
        }
        let signature: [u8; 48] = buf[13..61]
            .try_into()
            .map_err(|_| CoreError::BrokenChain("signature DRND1 inválida".into()))?;
        let randomness: [u8; 32] = buf[61..93]
            .try_into()
            .map_err(|_| CoreError::BrokenChain("randomness DRND1 inválida".into()))?;
        Ok(Self {
            round,
            signature,
            randomness,
        })
    }

    /// Verifica `SHA-256(signature) == randomness` y (con feature `drand`) la
    /// firma BLS12-381 G1/G2 RFC 9380 oficial contra [`QUICKNET_PUBKEY_G2`].
    ///
    /// # Errors
    /// [`CoreError::BadSignature`] si el hash o el pairing BLS12-381 no verifican.
    pub fn verify_quicknet(&self) -> Result<(), CoreError> {
        verify_quicknet_beacon(self.round, &self.signature, &self.randomness)
    }
}

/// Ronda esperada de `quicknet` en el instante Unix `unix_secs`.
#[must_use]
pub const fn expected_quicknet_round(unix_secs: u64) -> Option<u64> {
    if unix_secs < QUICKNET_GENESIS_UNIX {
        return None;
    }
    Some((unix_secs - QUICKNET_GENESIS_UNIX) / QUICKNET_PERIOD_SECS + 1)
}

/// Verifica `SHA-256(signature) == randomness` y la firma BLS12-381 RFC 9380
/// contra la clave pública de grupo `quicknet` (feature `drand`).
///
/// # Errors
/// [`CoreError::BrokenChain`] si `round == 0` o falta la feature `drand`;
/// [`CoreError::BadSignature`] si la firma o el hash no verifican.
#[cfg(feature = "drand")]
pub fn verify_quicknet_beacon(
    round: u64,
    signature: &[u8; 48],
    randomness: &[u8; 32],
) -> Result<(), CoreError> {
    use drand_verify::{G2PubkeyRfc, Pubkey as _};
    use sha2::{Digest as _, Sha256};

    if round == 0 {
        return Err(CoreError::BrokenChain("round drand debe ser >= 1".into()));
    }
    // Verifica primero SHA-256(sig) == randomness (barato) antes del pairing BLS12-381 (anti-DoS).
    let digest = Sha256::digest(signature);
    if digest.as_slice() != randomness.as_slice() {
        return Err(CoreError::BadSignature);
    }
    let pk = G2PubkeyRfc::from_fixed(QUICKNET_PUBKEY_G2).map_err(|_| CoreError::BadSignature)?;
    let valid = pk
        .verify(round, &[], signature)
        .map_err(|_| CoreError::BadSignature)?;
    if !valid {
        return Err(CoreError::BadSignature);
    }
    Ok(())
}

/// Comprueba si `round` cae dentro de `[expected - max_skew_rounds, expected + max_skew_rounds]`.
#[must_use]
pub const fn is_round_fresh(round: u64, unix_secs: u64, max_skew_rounds: u64) -> bool {
    let Some(expected) = expected_quicknet_round(unix_secs) else {
        return false;
    };
    round.abs_diff(expected) <= max_skew_rounds
}

/// Stub fail-closed cuando `moev-core` se compila sin la feature `drand`.
///
/// # Errors
/// Devuelve siempre [`CoreError::BrokenChain`] para no aceptar beacons sin verificar.
#[cfg(not(feature = "drand"))]
pub fn verify_quicknet_beacon(
    _round: u64,
    _signature: &[u8; 48],
    _randomness: &[u8; 32],
) -> Result<(), CoreError> {
    Err(CoreError::BrokenChain(
        "feature `drand` desactivada: no se puede verificar BLS12-381 RFC 9380".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Vector real de League of Entropy `drand quicknet` ronda 1, obtenido y
    // contrastado de forma idéntica desde `drand.cloudflare.com` y `api2.drand.sh`
    // el 2026-12-23.
    const R1_SIG: [u8; 48] = [
        0xb5, 0x5e, 0x7c, 0xb2, 0xd5, 0xc6, 0x13, 0xee, 0x0b, 0x2e, 0x28, 0xd6, 0x75, 0x0a, 0xab,
        0xbb, 0x78, 0xc3, 0x9d, 0xcc, 0x96, 0xbd, 0x9d, 0x38, 0xc2, 0xc2, 0xe1, 0x21, 0x98, 0xdf,
        0x95, 0x57, 0x1d, 0xe8, 0xe8, 0xe4, 0x02, 0xa0, 0xcc, 0x48, 0x87, 0x1c, 0x70, 0x89, 0xa2,
        0xb3, 0xaf, 0x4b,
    ];
    const R1_RAND: [u8; 32] = [
        0x14, 0x66, 0xa6, 0xcd, 0x24, 0xe3, 0x27, 0x18, 0x87, 0x70, 0x75, 0x2f, 0x61, 0x34, 0x00,
        0x1c, 0x64, 0xd6, 0xef, 0xcc, 0x59, 0x0c, 0xcc, 0x26, 0xb7, 0x21, 0x61, 0x1a, 0xd9, 0x6f,
        0x16, 0x5a,
    ];

    #[test]
    fn drnd1_codec_roundtrip_y_rechaza_basura() {
        let rec = DrandBeaconRecord {
            round: 1,
            signature: R1_SIG,
            randomness: R1_RAND,
        };
        let enc = rec.encode();
        assert_eq!(enc.len(), DRAND_RECORD_LEN);
        assert_eq!(DrandBeaconRecord::decode_strict(&enc).expect("ok"), rec);
        let mut bad = enc;
        bad[5..13].copy_from_slice(&0_u64.to_le_bytes());
        assert!(DrandBeaconRecord::decode_strict(&bad).is_err());
        let mut short = enc.to_vec();
        short.pop();
        assert!(DrandBeaconRecord::decode_strict(&short).is_err());
        assert_eq!(expected_quicknet_round(QUICKNET_GENESIS_UNIX), Some(1));
        assert_eq!(expected_quicknet_round(QUICKNET_GENESIS_UNIX + 3), Some(2));
        assert_eq!(expected_quicknet_round(QUICKNET_GENESIS_UNIX - 1), None);
    }

    // Pairing BLS12-381 completo contra vector oficial; bajo Miri es lento
    // (aritmética de extensión Fp12 en intérprete).
    #[cfg(all(feature = "drand", not(miri)))]
    #[test]
    fn drand_quicknet_round1_verifica_bls12_381_rfc9380() {
        let rec = DrandBeaconRecord {
            round: 1,
            signature: R1_SIG,
            randomness: R1_RAND,
        };
        rec.verify_quicknet()
            .expect("vector oficial quicknet ronda 1 válido");

        let mut bad_sig = rec.clone();
        bad_sig.signature[0] ^= 0x01;
        assert!(bad_sig.verify_quicknet().is_err());

        let mut bad_rand = rec.clone();
        bad_rand.randomness[0] ^= 0x01;
        assert!(bad_rand.verify_quicknet().is_err());

        let mut bad_round = rec;
        bad_round.round = 2;
        assert!(bad_round.verify_quicknet().is_err());
    }
}
