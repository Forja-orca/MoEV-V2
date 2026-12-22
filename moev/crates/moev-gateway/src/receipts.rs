//! Receipts firmados por chunk emitido (raíz Merkle BLAKE3 + firma Ed25519)
//! para `/v1/chat/completions`, SSE streaming y `/message` (iter-47).
//!
//! Cada respuesta construye una hoja por chunk de salida emitido (en SSE,
//! cada delta de texto; en no-stream, una sola hoja con el texto completo):
//! `H("MOEV-TOK-1" || index_u64_le || token_bytes)` y calcula la raíz Merkle
//! usando [`moev_core::merkle::root_from_leaf_hashes`] (sin límite `u8`). El
//! campo `token_count` es el de tokens FACTURADOS (reales del backend si los
//! reporta; estimación 4 B/token si no).
//! Después firma `(MOEV-GW-RECEIPT-1 || receipt_id || model || prompt_hash ||
//! completion_merkle_root || token_count || cu_used_milli || ts_secs)` con la
//! clave Ed25519 del gateway (generada vía CSPRNG `getrandom` al arrancar; nunca
//! viaja por TOML ni logs). La clave pública se publica en `/health`
//! (`receipt_pubkey`) y cada receipt puede consultarse en `GET /v1/receipts/{id}`.

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// Máximo de receipts retenidos en el índice en memoria (`GET /v1/receipts/{id}`).
pub const MAX_RECEIPTS_IN_MEMORY: usize = 4096;

/// Receipt firmado verificable por cualquier cliente con `pubkey_hex`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedReceipt {
    pub receipt_id: String,
    pub model: String,
    pub prompt_hash_hex: String,
    pub completion_merkle_root_hex: String,
    pub token_count: u64,
    pub cu_used_milli: u64,
    pub ts_secs: u64,
    pub pubkey_hex: String,
    pub sig_hex: String,
}

impl SignedReceipt {
    /// Bytes canónicos cubiertos por la firma Ed25519.
    #[must_use]
    pub fn canonical_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(256);
        out.extend_from_slice(b"MOEV-GW-RECEIPT-1");
        out.extend_from_slice(
            &u32::try_from(self.receipt_id.len())
                .unwrap_or(u32::MAX)
                .to_le_bytes(),
        );
        out.extend_from_slice(self.receipt_id.as_bytes());
        out.extend_from_slice(
            &u32::try_from(self.model.len())
                .unwrap_or(u32::MAX)
                .to_le_bytes(),
        );
        out.extend_from_slice(self.model.as_bytes());
        out.extend_from_slice(
            &u32::try_from(self.prompt_hash_hex.len())
                .unwrap_or(u32::MAX)
                .to_le_bytes(),
        );
        out.extend_from_slice(self.prompt_hash_hex.as_bytes());
        out.extend_from_slice(
            &u32::try_from(self.completion_merkle_root_hex.len())
                .unwrap_or(u32::MAX)
                .to_le_bytes(),
        );
        out.extend_from_slice(self.completion_merkle_root_hex.as_bytes());
        out.extend_from_slice(&self.token_count.to_le_bytes());
        out.extend_from_slice(&self.cu_used_milli.to_le_bytes());
        out.extend_from_slice(&self.ts_secs.to_le_bytes());
        out
    }

    /// Verifica estrictamente (`verify_strict`) la firma Ed25519 y que los
    /// hashes/pubkey/firma sean hexadecimal minúsculo de longitud exacta.
    #[must_use]
    pub fn verify(&self) -> bool {
        let (Some(_), Some(_), Some(pk_bytes), Some(sig_bytes)) = (
            decode_hex::<32>(&self.prompt_hash_hex),
            decode_hex::<32>(&self.completion_merkle_root_hex),
            decode_hex::<32>(&self.pubkey_hex),
            decode_hex::<64>(&self.sig_hex),
        ) else {
            return false;
        };
        let Ok(vk) = VerifyingKey::from_bytes(&pk_bytes) else {
            return false;
        };
        let sig = Signature::from_bytes(&sig_bytes);
        vk.verify_strict(&self.canonical_bytes(), &sig).is_ok()
    }
}

/// Firmante y registro acotado de receipts del gateway.
pub struct ReceiptSigner {
    signing_key: SigningKey,
    pubkey_hex: String,
    next_seq: AtomicU64,
    store: Mutex<ReceiptStore>,
}

#[derive(Default)]
struct ReceiptStore {
    by_id: BTreeMap<String, SignedReceipt>,
    order: VecDeque<String>,
}

impl ReceiptSigner {
    /// Genera un par Ed25519 fresco con `getrandom` (fail-closed: nunca
    /// cae silenciosamente a semilla nula).
    ///
    /// # Panics
    /// Hace panic si el CSPRNG del sistema falla.
    #[must_use]
    pub fn generate() -> Self {
        let mut seed = [0_u8; 32];
        getrandom::getrandom(&mut seed).expect("CSPRNG del sistema no disponible");
        Self::from_seed(seed)
    }

    /// Carga la semilla de 32 B de `path` o la crea (CSPRNG) si no existe.
    /// En Unix el fichero se crea con modo 0600; el directorio padre debe
    /// existir (se crea si falta). La clave persiste entre reinicios para que
    /// los receipts firmados sigan verificando con la misma pubkey.
    ///
    /// # Errors
    /// I/O o fichero existente con longitud distinta de 32 bytes (fail-closed).
    pub fn load_or_create_file(path: &std::path::Path) -> Result<Self, String> {
        use std::io::Write as _;
        if path.exists() {
            let bytes = std::fs::read(path).map_err(|e| format!("leer clave de receipts: {e}"))?;
            let seed: [u8; 32] = bytes.as_slice().try_into().map_err(|_| {
                format!(
                    "clave de receipts inválida en {}: {} B (se esperan 32)",
                    path.display(),
                    bytes.len()
                )
            })?;
            return Ok(Self::from_seed(seed));
        }
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("crear directorio de clave de receipts: {e}"))?;
            }
        }
        let mut seed = [0_u8; 32];
        getrandom::getrandom(&mut seed).map_err(|e| format!("RNG del sistema: {e}"))?;
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            opts.mode(0o600);
        }
        let mut f = opts
            .open(path)
            .map_err(|e| format!("crear clave de receipts: {e}"))?;
        f.write_all(&seed)
            .and_then(|()| f.sync_all())
            .map_err(|e| format!("escribir clave de receipts: {e}"))?;
        Ok(Self::from_seed(seed))
    }

    /// Constructor determinista (tests).
    #[must_use]
    pub fn from_seed(seed: [u8; 32]) -> Self {
        let signing_key = SigningKey::from_bytes(&seed);
        let pubkey_hex = encode_hex(signing_key.verifying_key().as_bytes());
        Self {
            signing_key,
            pubkey_hex,
            next_seq: AtomicU64::new(0),
            store: Mutex::new(ReceiptStore::default()),
        }
    }

    /// Clave pública hexadecimal (32 B -> 64 hex) expuesta en `/health`.
    #[must_use]
    pub fn pubkey_hex(&self) -> &str {
        &self.pubkey_hex
    }

    /// Firma un receipt a partir de los chunks/tokens emitidos y lo indexa.
    #[must_use]
    pub fn issue(
        &self,
        model: &str,
        prompt_text: &str,
        token_chunks: &[String],
        token_count: u64,
        cu_used_milli: u64,
        ts_secs: u64,
    ) -> SignedReceipt {
        let prompt_hash = *blake3::hash(prompt_text.as_bytes()).as_bytes();
        let merkle_root = merkle_root_for_tokens(token_chunks);
        let seq = self.next_seq.fetch_add(1, Ordering::Relaxed);
        let mut id_hasher = blake3::Hasher::new();
        id_hasher.update(b"MOEV-GW-RID-1");
        id_hasher.update(&prompt_hash);
        id_hasher.update(&merkle_root);
        id_hasher.update(&token_count.to_le_bytes());
        id_hasher.update(&ts_secs.to_le_bytes());
        id_hasher.update(&seq.to_le_bytes());
        // Incluye la pubkey: una clave nueva por arranque no puede colisionar
        // con ids de receipts de un proceso anterior en el mismo segundo.
        id_hasher.update(self.pubkey_hex.as_bytes());
        let id_bytes = id_hasher.finalize();
        let receipt_id = format!("rcpt-{}", &encode_hex(id_bytes.as_bytes())[..16]);

        let mut receipt = SignedReceipt {
            receipt_id: receipt_id.clone(),
            model: model.to_string(),
            prompt_hash_hex: encode_hex(&prompt_hash),
            completion_merkle_root_hex: encode_hex(&merkle_root),
            token_count,
            cu_used_milli,
            ts_secs,
            pubkey_hex: self.pubkey_hex.clone(),
            sig_hex: String::new(),
        };
        let sig = self.signing_key.sign(&receipt.canonical_bytes());
        receipt.sig_hex = encode_hex(&sig.to_bytes());

        let mut guard = self
            .store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !guard.by_id.contains_key(&receipt_id) {
            guard.order.push_back(receipt_id.clone());
            while guard.order.len() > MAX_RECEIPTS_IN_MEMORY {
                if let Some(old) = guard.order.pop_front() {
                    guard.by_id.remove(&old);
                }
            }
        }
        guard.by_id.insert(receipt_id, receipt.clone());
        receipt
    }

    /// Recupera un receipt previamente emitido por su ID.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<SignedReceipt> {
        self.store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .by_id
            .get(id)
            .cloned()
    }
}

/// Calcula la raíz Merkle BLAKE3 de los chunks emitidos (vacío -> hash dominio).
#[must_use]
pub fn merkle_root_for_tokens(token_chunks: &[String]) -> [u8; 32] {
    if token_chunks.is_empty() {
        return *blake3::hash(b"MOEV-EMPTY-COMPLETION-1").as_bytes();
    }
    let leaves: Vec<[u8; 32]> = token_chunks
        .iter()
        .enumerate()
        .map(|(idx, tok)| {
            let mut h = blake3::Hasher::new();
            h.update(b"MOEV-TOK-1");
            h.update(&(idx as u64).to_le_bytes());
            h.update(tok.as_bytes());
            *h.finalize().as_bytes()
        })
        .collect();
    moev_core::merkle::root_from_leaf_hashes(&leaves)
        .unwrap_or_else(|_| *blake3::hash(b"MOEV-EMPTY-COMPLETION-1").as_bytes())
}

/// Codifica bytes en hexadecimal minúscula sin dependencias extra.
#[must_use]
pub fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(char::from(HEX[usize::from(b >> 4)]));
        s.push(char::from(HEX[usize::from(b & 0x0f)]));
    }
    s
}

/// Decodifica una cadena hex exacta de longitud `N * 2`.
#[must_use]
pub fn decode_hex<const N: usize>(hex: &str) -> Option<[u8; N]> {
    if hex.len() != N * 2 {
        return None;
    }
    let bytes = hex.as_bytes();
    let mut out = [0_u8; N];
    for i in 0..N {
        let hi = hex_val(bytes[i * 2])?;
        let lo = hex_val(bytes[i * 2 + 1])?;
        out[i] = (hi << 4) | lo;
    }
    Some(out)
}

const fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receipt_ed25519_verifica_y_detecta_alteracion() {
        let signer = ReceiptSigner::from_seed([0x42; 32]);
        let chunks = vec!["Red".into(), ", ".into(), "blue".into()];
        let rcpt = signer.issue("olmoe-7b", "primary colors?", &chunks, 3, 1, 1_700_000_000);
        assert!(rcpt.receipt_id.starts_with("rcpt-"));
        assert!(rcpt.verify());
        assert_eq!(signer.get(&rcpt.receipt_id), Some(rcpt.clone()));

        let mut tampered = rcpt;
        tampered.cu_used_milli += 1;
        assert!(!tampered.verify());
    }

    #[test]
    fn peticiones_identicas_mismo_segundo_no_colisionan() {
        let signer = ReceiptSigner::from_seed([0x43; 32]);
        let chunks = vec!["ok".into()];
        let a = signer.issue("olmoe-7b", "hi", &chunks, 1, 0, 1_700_000_000);
        let b = signer.issue("olmoe-7b", "hi", &chunks, 1, 0, 1_700_000_000);
        assert_ne!(a.receipt_id, b.receipt_id);
        assert!(signer.get(&a.receipt_id).is_some());
        assert!(signer.get(&b.receipt_id).is_some());
    }

    #[test]
    fn merkle_tokens_soporta_mas_de_255_hojas() {
        let chunks: Vec<String> = (0..320).map(|i| format!("t{i}")).collect();
        let r1 = merkle_root_for_tokens(&chunks);
        let mut altered = chunks;
        altered[300] = "evil".into();
        let r2 = merkle_root_for_tokens(&altered);
        assert_ne!(r1, r2);
    }

    #[test]
    fn canonical_bytes_delimita_hashes_y_rechaza_hex_mayusculas() {
        let signer = ReceiptSigner::generate();
        let chunks = vec!["hola".into()];
        let rcpt = signer.issue("olmoe-7b", "prompt", &chunks, 1, 1, 1_700_000_000);
        assert!(rcpt.verify());

        // Mover caracteres entre prompt_hash_hex y completion_merkle_root_hex
        // no conserva los bytes canónicos ni el decode de 32 B exactos.
        let mut shifted = rcpt.clone();
        let moved = shifted.prompt_hash_hex.pop().expect("hex no vacío");
        shifted.completion_merkle_root_hex.insert(0, moved);
        assert_ne!(shifted.canonical_bytes(), rcpt.canonical_bytes());
        assert!(!shifted.verify());

        // Hex en mayúsculas se rechaza (sin maleabilidad).
        let mut upper = rcpt;
        upper.prompt_hash_hex = upper.prompt_hash_hex.to_ascii_uppercase();
        assert!(!upper.verify());
    }
}
