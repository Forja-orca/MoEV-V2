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
use moev_core::transparency::{SignedTreeHead, TransparencyLog};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// Especificación del log de transparencia append-only del gateway (`H-04`).
pub const TRANSPARENCY_SPEC: &str = "RFC-6962-BLAKE3";

/// Tope duro de hojas (hashes de 32 B = 2 MiB) en el log de transparencia en
/// memoria para impedir crecimiento ilimitado de RAM (`iter-55b` / `iter-55a`).
///
/// Desde `iter-55a` el comportamiento al alcanzar este tope es **fail-closed**:
/// `try_issue()` rechaza nuevos receipts (`Err`) y el gateway responde `503`
/// antes de consumir cuota, garantizando que todo receipt emitido tiene prueba
/// de inclusión en el log.
pub const MAX_TRANSPARENCY_LEAVES: usize = 65_536;

/// Checkpoint firmado (`SignedTreeHead`, RFC 6962 §3.5) en formato JSON.
///
/// **Preimagen de hoja**: `BLAKE3(0x00 || receipt.canonical_bytes())` (no
/// incluye `pubkey_hex` ni `sig_hex`).
///
/// **Aviso**: `verify()` comprueba la firma contra `self.pubkey_hex`; los
/// clientes DEBEN fijar `pubkey_hex` desde `/health` o configuración confiable.
/// `log_persisted` y `log_capped` son metadatos operativos no cubiertos por la
/// firma: con `session-log` y `hydrate_persisted` (`R-28`, `iter-66`) se
/// persisten hojas `CTLF1` (`kind = 5`), `CTSH1` (`kind = 6`) y la marca alta
/// externa `<log>.hwm`, informando `log_persisted: true`; sin almacén en disco
/// informa honestamente `false`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedCheckpoint {
    pub spec: String,
    pub tree_size: u64,
    pub root_hash_hex: String,
    pub ts_secs: u64,
    pub pubkey_hex: String,
    pub sig_hex: String,
    pub log_persisted: bool,
    pub log_capped: bool,
}

impl SignedCheckpoint {
    fn from_sth(sth: &SignedTreeHead, log_persisted: bool, log_capped: bool) -> Self {
        Self {
            spec: TRANSPARENCY_SPEC.to_string(),
            tree_size: sth.tree_size,
            root_hash_hex: encode_hex(&sth.root_hash),
            ts_secs: sth.ts_secs,
            pubkey_hex: encode_hex(&sth.pubkey),
            sig_hex: encode_hex(&sth.sig),
            log_persisted,
            log_capped,
        }
    }

    /// Verifica estrictamente la firma `Ed25519` y el formato hexadecimal
    /// minúsculo del checkpoint.
    #[must_use]
    pub fn verify(&self) -> bool {
        if self.spec != TRANSPARENCY_SPEC {
            return false;
        }
        let (Some(root_hash), Some(pubkey), Some(sig)) = (
            decode_hex::<32>(&self.root_hash_hex),
            decode_hex::<32>(&self.pubkey_hex),
            decode_hex::<64>(&self.sig_hex),
        ) else {
            return false;
        };
        SignedTreeHead {
            tree_size: self.tree_size,
            root_hash,
            ts_secs: self.ts_secs,
            pubkey,
            sig,
        }
        .verify()
    }
}

/// Respuesta de `GET /v1/receipts/{id}/proof` (inclusión RFC 6962 §2.1.1 +
/// checkpoint firmado de la cabeza actual).
///
/// Nota: si el cliente pide `?tree_size=<checkpoint.tree_size`, debe verificar
/// `audit_path` contra `root_hash_hex` y enlazarlo con `checkpoint.root_hash_hex`
/// mediante `GET /v1/transparency/consistency`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReceiptInclusionBundle {
    pub spec: String,
    pub receipt_id: String,
    pub leaf_index: u64,
    pub leaf_hash_hex: String,
    pub tree_size: u64,
    pub root_hash_hex: String,
    pub audit_path: Vec<String>,
    pub checkpoint: SignedCheckpoint,
}

/// Respuesta de `GET /v1/transparency/consistency` (consistencia RFC 6962 §2.1.2
/// acompañada de un checkpoint firmado atómico de la cabeza actual).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsistencyProofBundle {
    pub spec: String,
    pub first_size: u64,
    pub second_size: u64,
    pub first_root_hex: String,
    pub second_root_hex: String,
    pub proof: Vec<String>,
    pub checkpoint: SignedCheckpoint,
}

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
    max_transparency_leaves: usize,
    log_persisted: bool,
    store: Mutex<ReceiptStore>,
}

#[derive(Default)]
struct ReceiptStore {
    by_id: BTreeMap<String, SignedReceipt>,
    index_by_id: BTreeMap<String, u64>,
    order: VecDeque<String>,
    transparency: TransparencyLog,
    /// Slots reservados en vuelo (cierra la carrera TOCTOU `FE-01` entre
    /// comprobación de tope y emisión real al finalizar la inferencia).
    reserved_slots: usize,
}

/// Reserva RAII de un hueco en el log de transparencia (`FE-01`).
///
/// Si la petición falla o se cancela antes de llamar a
/// [`ReceiptSigner::try_issue_with_slot`], `Drop` libera el hueco.
pub struct TransparencySlotGuard {
    signer: std::sync::Arc<ReceiptSigner>,
    active: bool,
}

impl TransparencySlotGuard {
    const fn disarm(&mut self) {
        self.active = false;
    }
}

impl Drop for TransparencySlotGuard {
    fn drop(&mut self) {
        if self.active {
            let mut guard = self
                .signer
                .store
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.reserved_slots = guard.reserved_slots.saturating_sub(1);
        }
    }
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
        if let Err(e) = f.write_all(&seed).and_then(|()| f.sync_all()) {
            drop(f);
            let _ = std::fs::remove_file(path);
            return Err(format!("escribir clave de receipts: {e}"));
        }
        Ok(Self::from_seed(seed))
    }

    /// Clave pública cruda de 32 bytes (para verificar `CTSH1` / `.hwm`).
    #[must_use]
    pub fn signing_pubkey_bytes(&self) -> [u8; 32] {
        self.signing_key.verifying_key().to_bytes()
    }

    /// Clona la clave privada Ed25519 para firmar `SessionLog` `MOEVLOG2`
    /// (`iter-92`, `ADR-038`).
    #[must_use]
    pub fn clone_signing_key(&self) -> SigningKey {
        self.signing_key.clone()
    }

    /// `true` cuando el log de transparencia está respaldado por `.moevlog` + `.hwm`.
    #[must_use]
    pub const fn is_log_persisted(&self) -> bool {
        self.log_persisted
    }

    /// Hidrata el log de transparencia desde un estado verificado en disco (`R-28`).
    ///
    /// # Errors
    /// Falla si el número de hojas supera `max_transparency_leaves`.
    pub fn hydrate_persisted(
        &mut self,
        state: crate::bridge::PersistedTransparencyState,
    ) -> Result<(), String> {
        if state.leaves.len() > self.max_transparency_leaves {
            return Err("log persistido excede max_transparency_leaves".to_string());
        }
        let mut guard = self
            .store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.transparency = TransparencyLog::new();
        for lh in state.leaves {
            guard.transparency.append_leaf_hash(lh);
        }
        guard.index_by_id = state.index_by_id;
        self.log_persisted = true;
        Ok(())
    }

    /// Constructor determinista (tests y tope por defecto).
    #[must_use]
    pub fn from_seed(seed: [u8; 32]) -> Self {
        Self::from_seed_with_cap(seed, MAX_TRANSPARENCY_LEAVES)
    }

    /// Constructor determinista con tope explícito de hojas del log de
    /// transparencia (fail-closed al llenarse).
    #[must_use]
    pub fn from_seed_with_cap(seed: [u8; 32], max_transparency_leaves: usize) -> Self {
        let signing_key = SigningKey::from_bytes(&seed);
        let pubkey_hex = encode_hex(signing_key.verifying_key().as_bytes());
        Self {
            signing_key,
            pubkey_hex,
            next_seq: AtomicU64::new(0),
            max_transparency_leaves,
            log_persisted: false,
            store: Mutex::new(ReceiptStore::default()),
        }
    }

    /// `true` cuando el log de transparencia (incluyendo slots reservados en
    /// vuelo) alcanzó su capacidad máxima (fail-closed).
    #[must_use]
    pub fn is_log_capped(&self) -> bool {
        let guard = self
            .store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        usize::try_from(guard.transparency.len())
            .unwrap_or(usize::MAX)
            .saturating_add(guard.reserved_slots)
            >= self.max_transparency_leaves
    }

    /// Reserva atómicamente un hueco en el log de transparencia (`FE-01`)
    /// antes de despachar la inferencia o reservar cuota.
    ///
    /// # Errors
    /// Devuelve un error si `transparency.len() + reserved_slots >= max_transparency_leaves`.
    pub fn reserve_slot(self: &std::sync::Arc<Self>) -> Result<TransparencySlotGuard, String> {
        let mut guard = self
            .store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let used = usize::try_from(guard.transparency.len())
            .unwrap_or(usize::MAX)
            .saturating_add(guard.reserved_slots);
        if used >= self.max_transparency_leaves {
            return Err("log de transparencia lleno (fail-closed)".to_string());
        }
        guard.reserved_slots = guard.reserved_slots.saturating_add(1);
        Ok(TransparencySlotGuard {
            signer: std::sync::Arc::clone(self),
            active: true,
        })
    }

    /// Clave pública hexadecimal (32 B -> 64 hex) expuesta en `/health`.
    #[must_use]
    pub fn pubkey_hex(&self) -> &str {
        &self.pubkey_hex
    }

    /// Firma un receipt consumiendo un [`TransparencySlotGuard`] y devuelve el
    /// registro `(receipt, leaf_index, leaf_hash, sth)` para persistir `CTLF1`,
    /// `CTSH1` y `<log>.hwm` (`R-28`).
    ///
    /// # Errors
    /// Devuelve un error si el log ya superó `max_transparency_leaves`.
    #[allow(clippy::too_many_arguments)]
    pub fn try_issue_with_slot_bundle(
        &self,
        mut slot: TransparencySlotGuard,
        model: &str,
        prompt_text: &str,
        token_chunks: &[String],
        token_count: u64,
        cu_used_milli: u64,
        ts_secs: u64,
    ) -> Result<(SignedReceipt, u64, [u8; 32], SignedTreeHead), String> {
        let res = self.try_issue_inner_bundle(
            model,
            prompt_text,
            token_chunks,
            token_count,
            cu_used_milli,
            ts_secs,
            true,
        );
        slot.disarm();
        res
    }

    /// Firma un receipt consumiendo un [`TransparencySlotGuard`] ya reservado
    /// (garantiza que la inserción nunca falle por tope concurrente, `FE-01`).
    ///
    /// # Errors
    /// Devuelve un error si el log ya superó `max_transparency_leaves`.
    #[allow(clippy::too_many_arguments)]
    pub fn try_issue_with_slot(
        &self,
        slot: TransparencySlotGuard,
        model: &str,
        prompt_text: &str,
        token_chunks: &[String],
        token_count: u64,
        cu_used_milli: u64,
        ts_secs: u64,
    ) -> Result<SignedReceipt, String> {
        self.try_issue_with_slot_bundle(
            slot,
            model,
            prompt_text,
            token_chunks,
            token_count,
            cu_used_milli,
            ts_secs,
        )
        .map(|(r, _, _, _)| r)
    }

    /// Firma un receipt e indexa en el log de transparencia (**fail-closed**:
    /// rechaza con `Err` si el log alcanzó `max_transparency_leaves`).
    ///
    /// # Errors
    /// Devuelve un error si el log de transparencia está lleno.
    pub fn try_issue(
        &self,
        model: &str,
        prompt_text: &str,
        token_chunks: &[String],
        token_count: u64,
        cu_used_milli: u64,
        ts_secs: u64,
    ) -> Result<SignedReceipt, String> {
        self.try_issue_inner_bundle(
            model,
            prompt_text,
            token_chunks,
            token_count,
            cu_used_milli,
            ts_secs,
            false,
        )
        .map(|(r, _, _, _)| r)
    }

    #[allow(clippy::too_many_arguments)]
    fn try_issue_inner_bundle(
        &self,
        model: &str,
        prompt_text: &str,
        token_chunks: &[String],
        token_count: u64,
        cu_used_milli: u64,
        ts_secs: u64,
        consumes_reservation: bool,
    ) -> Result<(SignedReceipt, u64, [u8; 32], SignedTreeHead), String> {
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
        let mut receipt_id = format!("rcpt-{}", &encode_hex(id_bytes.as_bytes())[..16]);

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
        if consumes_reservation {
            guard.reserved_slots = guard.reserved_slots.saturating_sub(1);
        }
        // Si hubiera colisión de 64 bits (improbable), comprobar tanto `by_id`
        // (4096) como `index_by_id` (65536 hojas de transparencia) para no
        // sobrescribir un índice RFC 6962 ya emitido.
        while guard.by_id.contains_key(&receipt_id) || guard.index_by_id.contains_key(&receipt_id) {
            let extra_seq = self.next_seq.fetch_add(1, Ordering::Relaxed);
            let mut h = blake3::Hasher::new();
            h.update(b"MOEV-GW-RID-1");
            h.update(&prompt_hash);
            h.update(&merkle_root);
            h.update(&token_count.to_le_bytes());
            h.update(&ts_secs.to_le_bytes());
            h.update(&extra_seq.to_le_bytes());
            h.update(self.pubkey_hex.as_bytes());
            receipt_id = format!("rcpt-{}", &encode_hex(h.finalize().as_bytes())[..16]);
            receipt.receipt_id.clone_from(&receipt_id);
            let new_sig = self.signing_key.sign(&receipt.canonical_bytes());
            receipt.sig_hex = encode_hex(&new_sig.to_bytes());
        }
        let used = usize::try_from(guard.transparency.len())
            .unwrap_or(usize::MAX)
            .saturating_add(guard.reserved_slots);
        if (!consumes_reservation && used >= self.max_transparency_leaves)
            || usize::try_from(guard.transparency.len()).unwrap_or(usize::MAX)
                >= self.max_transparency_leaves
        {
            return Err("log de transparencia lleno (fail-closed)".to_string());
        }
        let (leaf_index, leaf_hash) = guard.transparency.append(&receipt.canonical_bytes());
        let tree_size = guard.transparency.len();
        let root_hash = guard.transparency.root();
        guard.index_by_id.insert(receipt_id.clone(), leaf_index);
        guard.order.push_back(receipt_id.clone());
        while guard.order.len() > MAX_RECEIPTS_IN_MEMORY {
            if let Some(old) = guard.order.pop_front() {
                guard.by_id.remove(&old);
                // FE-11: NO evictar `index_by_id` aquí para mantener pruebas
                // de inclusión RFC 6962 hasta `max_transparency_leaves` (65.536).
            }
        }
        guard.by_id.insert(receipt_id, receipt.clone());
        drop(guard);
        let sth = SignedTreeHead::sign(&self.signing_key, tree_size, root_hash, ts_secs);
        Ok((receipt, leaf_index, leaf_hash, sth))
    }

    /// Conveniencia para tests: llama a [`Self::try_issue`] esperando capacidad.
    ///
    /// # Panics
    /// Hace panic si el log de transparencia alcanzó `max_transparency_leaves`.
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
        self.try_issue(
            model,
            prompt_text,
            token_chunks,
            token_count,
            cu_used_milli,
            ts_secs,
        )
        .expect("log de transparencia con capacidad")
    }

    /// Copia ordenada de los receipts retenidos en memoria (máx.
    /// `MAX_RECEIPTS_IN_MEMORY`), para `GET /v1/audit/work` (`iter-77`).
    #[must_use]
    pub fn receipts_snapshot(&self) -> Vec<SignedReceipt> {
        self.store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .by_id
            .values()
            .cloned()
            .collect()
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

    /// Busca un receipt retenido en memoria por el hash de su hoja de
    /// transparencia (`BLAKE3(0x00 || canonical_bytes)`), para liquidar el
    /// `cu_used_milli` de un `AUDC1` por `receipt_hash` (`iter-77`).
    #[must_use]
    pub fn find_by_receipt_hash(&self, receipt_hash: &[u8; 32]) -> Option<SignedReceipt> {
        self.store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .by_id
            .values()
            .find(|r| moev_core::transparency::leaf_hash(&r.canonical_bytes()) == *receipt_hash)
            .cloned()
    }

    /// Tamaño actual del log de transparencia en memoria (`O(1)`).
    #[must_use]
    pub fn tree_size(&self) -> u64 {
        self.store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .transparency
            .len()
    }

    /// Devuelve el checkpoint firmado (`SignedTreeHead`) de la cabeza actual
    /// del log de transparencia append-only (`O(log n)` gracias a picos binarios).
    #[must_use]
    pub fn checkpoint(&self, ts_secs: u64) -> SignedCheckpoint {
        let (tree_size, root_hash, capped) = {
            let guard = self
                .store
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let len = guard.transparency.len();
            let capped = usize::try_from(len).unwrap_or(usize::MAX) >= self.max_transparency_leaves;
            (len, guard.transparency.root(), capped)
        };
        let sth = SignedTreeHead::sign(&self.signing_key, tree_size, root_hash, ts_secs);
        SignedCheckpoint::from_sth(&sth, self.log_persisted, capped)
    }

    /// Devuelve la prueba de inclusión RFC 6962 §2.1.1 para `id` (si sigue
    /// indexado en el log en memoria) junto con el checkpoint firmado actual.
    ///
    /// # Errors
    /// Devuelve un mensaje de error si `tree_size` es inválido (`0`, `< leaf_index + 1`
    /// o mayor que el tamaño actual del log).
    pub fn inclusion_proof(
        &self,
        id: &str,
        tree_size: Option<u64>,
        ts_secs: u64,
    ) -> Result<Option<ReceiptInclusionBundle>, String> {
        let (leaf_index, leaf_hash, req_size, req_root, proof, head_size, head_root, capped) = {
            let guard = self
                .store
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(&leaf_index) = guard.index_by_id.get(id) else {
                return Ok(None);
            };
            let head_size = guard.transparency.len();
            let req_size = tree_size.unwrap_or(head_size);
            let proof = guard
                .transparency
                .inclusion_proof(leaf_index, req_size)
                .map_err(|e| format!("tree_size inválido ({req_size}): {e}"))?;
            let req_root = if req_size == head_size {
                guard.transparency.root()
            } else {
                guard
                    .transparency
                    .root_at(req_size)
                    .map_err(|e| format!("raíz inválida ({req_size}): {e}"))?
            };
            let leaf_hash = guard
                .transparency
                .leaf(leaf_index)
                .ok_or_else(|| "hoja ausente en el log".to_string())?;
            let head_root = guard.transparency.root();
            let capped =
                usize::try_from(head_size).unwrap_or(usize::MAX) >= self.max_transparency_leaves;
            (
                leaf_index, leaf_hash, req_size, req_root, proof, head_size, head_root, capped,
            )
        };
        let sth = SignedTreeHead::sign(&self.signing_key, head_size, head_root, ts_secs);
        Ok(Some(ReceiptInclusionBundle {
            spec: TRANSPARENCY_SPEC.to_string(),
            receipt_id: id.to_string(),
            leaf_index,
            leaf_hash_hex: encode_hex(&leaf_hash),
            tree_size: req_size,
            root_hash_hex: encode_hex(&req_root),
            audit_path: proof.audit_path.iter().map(|h| encode_hex(h)).collect(),
            checkpoint: SignedCheckpoint::from_sth(&sth, self.log_persisted, capped),
        }))
    }

    /// Devuelve la prueba de consistencia RFC 6962 §2.1.2 entre `first_size` y
    /// `second_size` (por defecto la cabeza actual), junto con un checkpoint
    /// firmado atómico de la cabeza actual.
    ///
    /// # Errors
    /// Devuelve un mensaje de error si los tamaños no cumplen
    /// `1 <= first_size <= second_size <= tree_size`.
    pub fn consistency_proof(
        &self,
        first_size: u64,
        second_size: Option<u64>,
        ts_secs: u64,
    ) -> Result<ConsistencyProofBundle, String> {
        let (second, cp, first_root, second_root, head_size, head_root, capped) = {
            let guard = self
                .store
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let head_size = guard.transparency.len();
            let second = second_size.unwrap_or(head_size);
            let cp = guard
                .transparency
                .consistency_proof(first_size, second)
                .map_err(|e| format!("rango inválido ({first_size}..={second}): {e}"))?;
            let first_root = guard
                .transparency
                .root_at(first_size)
                .map_err(|e| format!("raíz inválida ({first_size}): {e}"))?;
            let head_root = guard.transparency.root();
            let second_root = if second == head_size {
                head_root
            } else {
                guard
                    .transparency
                    .root_at(second)
                    .map_err(|e| format!("raíz inválida ({second}): {e}"))?
            };
            let capped =
                usize::try_from(head_size).unwrap_or(usize::MAX) >= self.max_transparency_leaves;
            (
                second,
                cp,
                first_root,
                second_root,
                head_size,
                head_root,
                capped,
            )
        };
        let sth = SignedTreeHead::sign(&self.signing_key, head_size, head_root, ts_secs);
        Ok(ConsistencyProofBundle {
            spec: TRANSPARENCY_SPEC.to_string(),
            first_size,
            second_size: second,
            first_root_hex: encode_hex(&first_root),
            second_root_hex: encode_hex(&second_root),
            proof: cp.proof.iter().map(|h| encode_hex(h)).collect(),
            checkpoint: SignedCheckpoint::from_sth(&sth, self.log_persisted, capped),
        })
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

/// Decodifica una cadena hex minúscula de longitud par a bytes, con tope
/// `max_bytes` (anti-DoS antes de decodificar `AUDC1`).
#[must_use]
pub fn decode_hex_vec(hex: &str, max_bytes: usize) -> Option<Vec<u8>> {
    if !hex.is_ascii() || !hex.len().is_multiple_of(2) || hex.len() / 2 > max_bytes {
        return None;
    }
    let bytes = hex.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for chunk in bytes.as_chunks::<2>().0 {
        let hi = hex_val(chunk[0])?;
        let lo = hex_val(chunk[1])?;
        out.push((hi << 4) | lo);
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
