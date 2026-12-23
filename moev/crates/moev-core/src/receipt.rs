//! Receipts firmados Ed25519 y verificación de cadenas (Fase 1, §5.3 v1.1).
//!
//! Layout del cuerpo (129 B) — campos en orden fijo:
//! `node_id` 0..8 · `round` 8..12 · `stage` 12..14 · `slots` 14 · `drafts` 15
//! · `flags` 16..18 · `cu_used` 18..22 · `prev_hash` 22..54 · `in_root`
//! 54..86 · `out_root` 86..118 · `ts` 118..126 · `fee` 126..129.
//! El receipt completo es cuerpo + firma Ed25519 (64 B) = 193 B.
//!
//! Reglas de [`verify_chain`]: el PRIMER receipt debe tener `prev_hash` cero;
//! cada firma debe verificar; `receipt[i+1].prev_hash = BLAKE3(receipt[i])`;
//! y la verificación CRUZADA `receipt[i+1].in_root = receipt[i].out_root`.

#![allow(clippy::module_name_repetitions)]

use crate::error::CoreError;
use ed25519_dalek::{Signature, Signer};

/// Longitud total del receipt serializado (cuerpo + firma).
pub const RECEIPT_LEN: usize = 193;
/// Longitud del cuerpo sin firma.
pub const RECEIPT_BODY_LEN: usize = 129;
/// Valor máximo de `fee` representable en 3 bytes LE (`u24`).
pub const MAX_RECEIPT_FEE: u32 = 0x00FF_FFFF;
/// Bit de bandera: `flags & FLAG_RECOMPUTE` obliga a recomputo completo.
pub const FLAG_RECOMPUTE: u16 = 1 << 0;
/// Bit de bandera (`PR-K`, `iter-68`): el paso compromete una prueba `TOPLOC`/`TPLC1`
/// en `out_root` manteniendo intacto `RECEIPT_LEN = 193`.
pub const FLAG_TOPLOC_COMMIT: u16 = 1 << 1;
/// Desplazamiento del `prev_hash` dentro del cuerpo.
const PREV_HASH_OFF: usize = 22;

/// Receipt de auditoría de una etapa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    /// Identificador del nodo ejecutor.
    pub node_id: u64,
    /// Ronda dentro de la sesión.
    pub round: u32,
    /// Etapa del comité.
    pub stage: u16,
    /// Número de slots (tokens) procesados en la etapa.
    pub slots: u8,
    /// Borradores del plan de la ronda.
    pub drafts: u8,
    /// Banderas de semántica (bit 0: recompute obligatorio).
    pub flags: u16,
    /// CU consumidas declaradas por la etapa.
    pub cu_used: u32,
    /// Hash del receipt anterior (BLAKE3-256; cero para el primero).
    pub prev_hash: [u8; 32],
    /// Raíz de las activaciones de ENTRADA de la etapa.
    pub in_root: [u8; 32],
    /// Raíz de las activaciones de SALIDA de la etapa.
    pub out_root: [u8; 32],
    /// Marca temporal de reloj simulado (ms).
    pub ts: u64,
    /// CU reservadas para la auditoría (u24 efectivo, cap 0xFFFFFF).
    pub fee: u32,
    /// Firma Ed25519 sobre el cuerpo.
    pub sig: Signature,
}

impl Receipt {
    /// Crea un receipt sin firmar.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        node_id: u64,
        round: u32,
        stage: u16,
        prev_hash: [u8; 32],
        in_root: [u8; 32],
        out_root: [u8; 32],
        slots: u8,
        drafts: u8,
        ts: u64,
    ) -> Self {
        Self {
            node_id,
            round,
            stage,
            slots,
            drafts,
            flags: 0,
            cu_used: 0,
            prev_hash,
            in_root,
            out_root,
            ts,
            fee: 0,
            sig: Signature::from_bytes(&[0_u8; 64]),
        }
    }

    /// Serializa el cuerpo (129 B) en orden de campo fijo.
    #[must_use]
    pub fn body_bytes(&self) -> [u8; RECEIPT_BODY_LEN] {
        let mut b = [0_u8; RECEIPT_BODY_LEN];
        b[0..8].copy_from_slice(&self.node_id.to_le_bytes());
        b[8..12].copy_from_slice(&self.round.to_le_bytes());
        b[12..14].copy_from_slice(&self.stage.to_le_bytes());
        b[14] = self.slots;
        b[15] = self.drafts;
        b[16..18].copy_from_slice(&self.flags.to_le_bytes());
        b[18..22].copy_from_slice(&self.cu_used.to_le_bytes());
        b[PREV_HASH_OFF..PREV_HASH_OFF + 32].copy_from_slice(&self.prev_hash);
        b[54..86].copy_from_slice(&self.in_root);
        b[86..118].copy_from_slice(&self.out_root);
        b[118..126].copy_from_slice(&self.ts.to_le_bytes());
        // fee: u24 efectivo (3 B LE); el cap 0xFFFFFF basta para CU de etapa
        let fee_le = self.fee.to_le_bytes();
        b[126] = fee_le[0];
        b[127] = fee_le[1];
        b[128] = fee_le[2];
        b
    }

    /// Serializa el receipt completo (193 B).
    #[must_use]
    pub fn encode(&self) -> [u8; RECEIPT_LEN] {
        let mut full = [0_u8; RECEIPT_LEN];
        full[..RECEIPT_BODY_LEN].copy_from_slice(&self.body_bytes());
        full[RECEIPT_BODY_LEN..].copy_from_slice(&self.sig.to_bytes());
        full
    }

    /// Decodifica desde 193 B exactos.
    ///
    /// # Errors
    /// Devuelve [`CoreError::BadLength`] si la longitud no es [`RECEIPT_LEN`].
    ///
    /// # Panics
    /// Nunca hace panic: el `expect` extrae 64 B fijados por el check de
    /// longitud previo (`RECEIPT_LEN` = cuerpo + firma).
    pub fn decode(bytes: &[u8]) -> Result<Self, CoreError> {
        if bytes.len() != RECEIPT_LEN {
            return Err(CoreError::BadLength(RECEIPT_LEN, bytes.len()));
        }
        let body = &bytes[..RECEIPT_BODY_LEN];
        let sig = Signature::from_bytes(
            bytes[RECEIPT_BODY_LEN..]
                .try_into()
                .expect("longitud fijada por el check"),
        );
        Ok(Self {
            node_id: u64::from_le_bytes(body[0..8].try_into().expect("layout fijo")),
            round: u32::from_le_bytes(body[8..12].try_into().expect("layout fijo")),
            stage: u16::from_le_bytes(body[12..14].try_into().expect("layout fijo")),
            slots: body[14],
            drafts: body[15],
            flags: u16::from_le_bytes(body[16..18].try_into().expect("layout fijo")),
            cu_used: u32::from_le_bytes(body[18..22].try_into().expect("layout fijo")),
            prev_hash: body[PREV_HASH_OFF..PREV_HASH_OFF + 32]
                .try_into()
                .expect("layout fijo"),
            in_root: body[54..86].try_into().expect("layout fijo"),
            out_root: body[86..118].try_into().expect("layout fijo"),
            ts: u64::from_le_bytes(body[118..126].try_into().expect("layout fijo")),
            fee: u32::from_le_bytes([body[126], body[127], body[128], 0]),
            sig,
        })
    }

    /// Firma el cuerpo con la clave de la etapa.
    pub fn sign_with(&mut self, key: &ed25519_dalek::SigningKey) {
        self.sig = key.sign(&self.body_bytes());
    }

    /// Verifica la firma contra la clave pública de la etapa (`verify_strict`, RFC 8032 / `FC-06`).
    ///
    /// # Errors
    /// Devuelve [`CoreError::BadSignature`] si no verifica.
    pub fn verify_signature(&self, pk: &ed25519_dalek::VerifyingKey) -> Result<(), CoreError> {
        if self.fee > MAX_RECEIPT_FEE {
            return Err(CoreError::BrokenChain(format!(
                "fee {} excede MAX_RECEIPT_FEE ({MAX_RECEIPT_FEE})",
                self.fee
            )));
        }
        pk.verify_strict(&self.body_bytes(), &self.sig)
            .map_err(|_| CoreError::BadSignature)
    }
}

/// Valida la estructura compartida de una cadena de receipts (`verify_chain` y
/// `verify_chain_with_keys`, `iter-59a`): enlace `prev_hash`, cruce `in_root`,
/// cota `fee <= 0xFFFFFF`, monotonía de `round` y avance estricto de `stage`
/// dentro de la misma ronda.
fn validate_chain_structure(chain: &[Receipt]) -> Result<(), CoreError> {
    if chain.is_empty() {
        return Err(CoreError::BrokenChain("cadena vacía".to_string()));
    }
    if chain[0].prev_hash != [0_u8; 32] {
        return Err(CoreError::BrokenChain(
            "el primer receipt debe tener prev_hash cero".to_string(),
        ));
    }
    if chain[0].fee > MAX_RECEIPT_FEE {
        return Err(CoreError::BrokenChain(format!(
            "receipt 0: fee {} excede MAX_RECEIPT_FEE",
            chain[0].fee
        )));
    }
    for i in 1..chain.len() {
        if chain[i].fee > MAX_RECEIPT_FEE {
            return Err(CoreError::BrokenChain(format!(
                "receipt {i}: fee {} excede MAX_RECEIPT_FEE",
                chain[i].fee
            )));
        }
        let prev_enc = blake3::hash(&chain[i - 1].encode()).as_bytes().to_owned();
        if chain[i].prev_hash != prev_enc {
            return Err(CoreError::BrokenChain(format!(
                "receipt {i}: prev_hash ≠ BLAKE3(receipt {})",
                i - 1
            )));
        }
        if chain[i].round < chain[i - 1].round {
            return Err(CoreError::BrokenChain(format!(
                "receipt {i}: round retrocede ({} < {})",
                chain[i].round,
                chain[i - 1].round
            )));
        }
        if chain[i].round == chain[i - 1].round {
            if chain[i].stage <= chain[i - 1].stage {
                return Err(CoreError::BrokenChain(format!(
                    "receipt {i}: stage no avanza en ronda {} ({} <= {})",
                    chain[i].round,
                    chain[i].stage,
                    chain[i - 1].stage
                )));
            }
            // La cruzada in_root[i] == out_root[i-1] aplica DENTRO de la misma
            // ronda (mismo buffer de activaciones). Al cambiar de ronda el comité
            // recomputa el buffer desde cero: in_root libre (§5.3 v1.1).
            if chain[i].in_root != chain[i - 1].out_root {
                return Err(CoreError::RootMismatch);
            }
        }
    }
    Ok(())
}

/// Verifica la ESTRUCTURA de una cadena de receipts.
///
/// # Errors
/// Devuelve [`CoreError::BrokenChain`] o [`CoreError::RootMismatch`] según la
/// regla violada.
pub fn verify_chain(chain: &[Receipt]) -> Result<(), CoreError> {
    validate_chain_structure(chain)
}

/// Versión de [`verify_chain`] que además verifica cada firma con las claves
/// públicas del comité indexadas por `receipt.stage` (API usada por la
/// sesión y el selftest).
///
/// # Errors
/// Igual que [`verify_chain`] más [`CoreError::BadStage`] / [`CoreError::BadSignature`].
pub fn verify_chain_with_keys(
    chain: &[Receipt],
    keys: &[ed25519_dalek::VerifyingKey],
) -> Result<(), CoreError> {
    validate_chain_structure(chain)?;
    for receipt in chain {
        let stage = usize::from(receipt.stage);
        if stage >= keys.len() {
            return Err(CoreError::BadStage(stage, keys.len()));
        }
        receipt.verify_signature(&keys[stage])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{verify_chain, Receipt, RECEIPT_BODY_LEN, RECEIPT_LEN};

    #[test]
    fn layout_y_roundtrip() {
        let r = Receipt::new(0xA11CE, 3, 2, [9; 32], [1; 32], [2; 32], 4, 4, 1_234);
        let enc = r.encode();
        assert_eq!(enc.len(), RECEIPT_LEN);
        assert_eq!(RECEIPT_BODY_LEN, 129);
        let r2 = Receipt::decode(&enc).expect("decode");
        assert_eq!(r, r2);
        assert_eq!(r.body_bytes()[22], 9);
    }

    #[test]
    fn firma_y_cadena() {
        let key = ed25519_dalek::SigningKey::from_bytes(&[5_u8; 32]);
        let mut r0 = Receipt::new(1, 0, 0, [0; 32], [1; 32], [2; 32], 1, 4, 0);
        r0.sign_with(&key);
        let mut r1 = Receipt::new(
            1,
            0,
            1,
            blake3::hash(&r0.encode()).as_bytes().to_owned(),
            [2; 32],
            [3; 32],
            1,
            4,
            1,
        );
        r1.sign_with(&key);
        // con claves de etapa: ambas firmas verifican contra key.pub
        let pks = vec![key.verifying_key(), key.verifying_key()];
        assert!(super::verify_chain_with_keys(&[r0.clone(), r1.clone()], &pks).is_ok());
        // firma manipulada
        let mut enc = r0.encode();
        enc[RECEIPT_BODY_LEN] ^= 0x01;
        let forged = Receipt::decode(&enc).expect("layout");
        assert!(forged.verify_signature(&key.verifying_key()).is_err());
        // cadena vacía y primer prev_hash no cero
        assert!(verify_chain(&[]).is_err());
        let bad_first = Receipt::new(1, 0, 0, [7; 32], [1; 32], [2; 32], 1, 4, 0);
        assert!(verify_chain(&[bad_first]).is_err());
    }

    #[test]
    fn decode_longitud_incorrecta() {
        let r = Receipt::new(1, 0, 0, [0; 32], [0; 32], [0; 32], 0, 0, 0);
        let enc = r.encode();
        assert!(Receipt::decode(&enc[..128]).is_err());
        let mut longer = vec![0_u8; 194];
        longer[..RECEIPT_LEN].copy_from_slice(&enc);
        assert!(Receipt::decode(&longer).is_err());
    }
}
