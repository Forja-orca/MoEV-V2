//! Log de transparencia append-only conforme a **RFC 6962 §2.1**.
//!
//! Usa `BLAKE3` y firmas `Ed25519` estrictas para auditoría criptográfica de
//! receipts (`H-04`, `iter-55b`).
//!
//! A diferencia de [`crate::merkle`] (que mantiene la promoción impar heredada
//! para `completion_merkle_root_hex` de receipts existentes), este módulo aplica
//! estrictamente la regla de partición de **RFC 6962 §2.1**:
//! - Hoja: `H(0x00 || datos)`
//! - Nodo interno: `H(0x01 || izquierda || derecha)`
//! - Árbol vacío: `H([])`
//! - Partición para `n > 1`: `k = mayor potencia de 2 estrictamente menor que n`
//!   (`MTH(D[0:n]) = H(0x01 || MTH(D[0:k]) || MTH(D[k:n]))`).
//!
//! Esta regla hace que los subárboles izquierdos de potencia de 2 sean
//! inmutables al añadir nuevas hojas, habilitando pruebas de inclusión
//! (§2.1.1 / RFC 9162 §2.1.3.2) y de consistencia (§2.1.2 / RFC 9162 §2.1.4.2)
//! en `O(log n)`, además de checkpoints firmados ([`SignedTreeHead`], §3.5).

use crate::error::CoreError;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};

/// Dominio de firma para checkpoints (`SignedTreeHead`).
const STH_DOMAIN: &[u8] = b"MOEV-CT-STH-1";

/// Hash de hoja RFC 6962 §2.1 (`BLAKE3(0x00 || data)`).
#[must_use]
pub fn leaf_hash(data: &[u8]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(&[0x00]);
    h.update(data);
    *h.finalize().as_bytes()
}

/// Hash de nodo interno RFC 6962 §2.1 (`BLAKE3(0x01 || left || right)`).
#[must_use]
pub fn node_hash(left: &[u8; 32], right: &[u8; 32]) -> [u8; 32] {
    let mut buf = [0_u8; 65];
    buf[0] = 0x01;
    buf[1..33].copy_from_slice(left);
    buf[33..].copy_from_slice(right);
    *blake3::hash(&buf).as_bytes()
}

/// Raíz de un árbol vacío RFC 6962 §2.1 (`BLAKE3("")`).
#[must_use]
pub fn empty_root() -> [u8; 32] {
    *blake3::hash(&[]).as_bytes()
}

/// Mayor potencia de 2 estrictamente menor que `n` (requiere `n >= 2`).
const fn largest_pow2_lt(n: usize) -> usize {
    let mut k = 1_usize;
    while k < n - k {
        k <<= 1;
    }
    k
}

/// Calcula `MTH(leaves)` según RFC 6962 §2.1 sobre hashes de hoja ya
/// prefijados con `0x00`.
#[must_use]
pub fn merkle_tree_hash(leaves: &[[u8; 32]]) -> [u8; 32] {
    match leaves.len() {
        0 => empty_root(),
        1 => leaves[0],
        n => {
            let k = largest_pow2_lt(n);
            let left = merkle_tree_hash(&leaves[..k]);
            let right = merkle_tree_hash(&leaves[k..]);
            node_hash(&left, &right)
        }
    }
}

/// Prueba de inclusión RFC 6962 §2.1.1 / RFC 9162 §2.1.3.2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InclusionProof {
    /// Índice base-0 de la hoja auditada.
    pub leaf_index: u64,
    /// Tamaño del árbol en el instante de la prueba.
    pub tree_size: u64,
    /// Ruta de auditoría (de la hoja hacia la raíz).
    pub audit_path: Vec<[u8; 32]>,
}

impl InclusionProof {
    /// Verifica la inclusión de los bytes crudos de la hoja `leaf_data`.
    ///
    /// # Errors
    /// Devuelve [`CoreError::RootMismatch`] si la ruta o los índices son
    /// inconsistentes o no reconstruyen `expected_root`.
    pub fn verify(&self, leaf_data: &[u8], expected_root: &[u8; 32]) -> Result<(), CoreError> {
        self.verify_leaf_hash(&leaf_hash(leaf_data), expected_root)
    }

    /// Verifica la inclusión usando el hash de hoja precalculado (`0x00 || data`).
    ///
    /// # Errors
    /// Devuelve [`CoreError::RootMismatch`] si la ruta o los índices son
    /// inconsistentes o no reconstruyen `expected_root`.
    pub fn verify_leaf_hash(
        &self,
        leaf: &[u8; 32],
        expected_root: &[u8; 32],
    ) -> Result<(), CoreError> {
        if self.tree_size == 0 || self.leaf_index >= self.tree_size {
            return Err(CoreError::RootMismatch);
        }
        let mut fn_idx = self.leaf_index;
        let mut sn = self.tree_size - 1;
        let mut r = *leaf;

        for p in &self.audit_path {
            if sn == 0 {
                return Err(CoreError::RootMismatch);
            }
            if (fn_idx & 1) == 1 || fn_idx == sn {
                r = node_hash(p, &r);
                while fn_idx != 0 && (fn_idx & 1) == 0 {
                    fn_idx >>= 1;
                    sn >>= 1;
                }
            } else {
                r = node_hash(&r, p);
            }
            fn_idx >>= 1;
            sn >>= 1;
        }
        if sn == 0 && r == *expected_root {
            Ok(())
        } else {
            Err(CoreError::RootMismatch)
        }
    }
}

/// Prueba de consistencia RFC 6962 §2.1.2 / RFC 9162 §2.1.4.2.
///
/// Demuestra que el árbol de tamaño `second_size` es una extensión estricta
/// append-only del árbol de tamaño `first_size`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsistencyProof {
    /// Tamaño del árbol antiguo (`1 <= first_size <= second_size`).
    pub first_size: u64,
    /// Tamaño del árbol nuevo.
    pub second_size: u64,
    /// Nodos de la prueba `SUBPROOF(first_size, D[0:second_size], true)`.
    pub proof: Vec<[u8; 32]>,
}

impl ConsistencyProof {
    /// Verifica que `(first_size, first_root)` sea prefijo consistente de
    /// `(second_size, second_root)`.
    ///
    /// # Errors
    /// Devuelve [`CoreError::RootMismatch`] si los tamaños, la longitud de la
    /// prueba o los hashes reconstruidos no coinciden.
    pub fn verify(&self, first_root: &[u8; 32], second_root: &[u8; 32]) -> Result<(), CoreError> {
        if self.first_size == 0 || self.first_size > self.second_size {
            return Err(CoreError::RootMismatch);
        }
        if self.first_size == self.second_size {
            return if self.proof.is_empty() && first_root == second_root {
                Ok(())
            } else {
                Err(CoreError::RootMismatch)
            };
        }
        if self.proof.is_empty() {
            return Err(CoreError::RootMismatch);
        }

        let mut fn_idx = self.first_size - 1;
        let mut sn = self.second_size - 1;

        let (mut fr, mut sr, rest) = if self.first_size.is_power_of_two() {
            (*first_root, *first_root, &self.proof[..])
        } else {
            (self.proof[0], self.proof[0], &self.proof[1..])
        };

        while (fn_idx & 1) == 1 {
            fn_idx >>= 1;
            sn >>= 1;
        }

        for c in rest {
            if sn == 0 {
                return Err(CoreError::RootMismatch);
            }
            if (fn_idx & 1) == 1 || fn_idx == sn {
                fr = node_hash(c, &fr);
                sr = node_hash(c, &sr);
                while fn_idx != 0 && (fn_idx & 1) == 0 {
                    fn_idx >>= 1;
                    sn >>= 1;
                }
            } else {
                sr = node_hash(&sr, c);
            }
            fn_idx >>= 1;
            sn >>= 1;
        }
        if sn == 0 && fr == *first_root && sr == *second_root {
            Ok(())
        } else {
            Err(CoreError::RootMismatch)
        }
    }
}

/// Checkpoint firmado (`SignedTreeHead`, RFC 6962 §3.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedTreeHead {
    /// Número de entradas comprometidas.
    pub tree_size: u64,
    /// Raíz `MTH` correspondiente a `tree_size`.
    pub root_hash: [u8; 32],
    /// Marca de tiempo (segundos Unix o lógicos según llamador).
    pub ts_secs: u64,
    /// Clave pública `Ed25519` del operador del log.
    pub pubkey: [u8; 32],
    /// Firma `Ed25519` sobre [`Self::canonical_bytes`].
    pub sig: [u8; 64],
}

impl SignedTreeHead {
    /// Bytes canónicos firmados por `Ed25519`.
    #[must_use]
    pub fn canonical_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(STH_DOMAIN.len() + 8 + 32 + 8);
        out.extend_from_slice(STH_DOMAIN);
        out.extend_from_slice(&self.tree_size.to_le_bytes());
        out.extend_from_slice(&self.root_hash);
        out.extend_from_slice(&self.ts_secs.to_le_bytes());
        out
    }

    /// Firma un checkpoint con la clave `Ed25519` del log.
    #[must_use]
    pub fn sign(
        signing_key: &SigningKey,
        tree_size: u64,
        root_hash: [u8; 32],
        ts_secs: u64,
    ) -> Self {
        let pubkey = signing_key.verifying_key().to_bytes();
        let mut sth = Self {
            tree_size,
            root_hash,
            ts_secs,
            pubkey,
            sig: [0_u8; 64],
        };
        let sig = signing_key.sign(&sth.canonical_bytes());
        sth.sig = sig.to_bytes();
        sth
    }

    /// Verifica estrictamente (`verify_strict`) la firma `Ed25519` contra una
    /// clave pública **fijada externamente** (`iter-63`), evitando ataques de
    /// sustitución de clave sobre `self.pubkey`.
    #[must_use]
    pub fn verify_with_key(&self, expected_pk: &[u8; 32]) -> bool {
        if &self.pubkey != expected_pk {
            return false;
        }
        self.verify()
    }

    /// Verifica estrictamente (`verify_strict`) la firma `Ed25519` del checkpoint.
    ///
    /// **Aviso**: esta comprobación valida la firma contra `self.pubkey`
    /// embebida en el propio checkpoint; los clientes DEBEN fijar `pubkey`
    /// desde una fuente confiable (`/health` o configuración pineada) para
    /// impedir sustitución de clave.
    #[must_use]
    pub fn verify(&self) -> bool {
        let Ok(vk) = VerifyingKey::from_bytes(&self.pubkey) else {
            return false;
        };
        let sig = Signature::from_bytes(&self.sig);
        vk.verify_strict(&self.canonical_bytes(), &sig).is_ok()
    }

    /// Serializa un `SignedTreeHead` en registro binario `CTSH1` (149 B exactos,
    /// `KIND_TRANSPARENCY_STH = 6`, `R-28`).
    #[must_use]
    pub fn encode(&self) -> [u8; CT_STH_RECORD_LEN] {
        let mut out = [0_u8; CT_STH_RECORD_LEN];
        out[0..5].copy_from_slice(CT_STH_MAGIC);
        out[5..13].copy_from_slice(&self.tree_size.to_le_bytes());
        out[13..45].copy_from_slice(&self.root_hash);
        out[45..53].copy_from_slice(&self.ts_secs.to_le_bytes());
        out[53..85].copy_from_slice(&self.pubkey);
        out[85..149].copy_from_slice(&self.sig);
        out
    }

    /// Decodifica estrictamente un registro `CTSH1` (longitud exacta 149 B).
    ///
    /// # Errors
    /// Devuelve un mensaje de error si el magic o la longitud no coinciden.
    pub fn decode_strict(bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.len() != CT_STH_RECORD_LEN {
            return Err("longitud CTSH1 inválida (se esperan 149 B)");
        }
        if &bytes[0..5] != CT_STH_MAGIC {
            return Err("magic CTSH1 inválido");
        }
        let tree_size = u64::from_le_bytes(
            bytes[5..13]
                .try_into()
                .map_err(|_| "longitud CTSH1 inválida (tree_size)")?,
        );
        let mut root_hash = [0_u8; 32];
        root_hash.copy_from_slice(&bytes[13..45]);
        let ts_secs = u64::from_le_bytes(
            bytes[45..53]
                .try_into()
                .map_err(|_| "longitud CTSH1 inválida (ts_secs)")?,
        );
        let mut pubkey = [0_u8; 32];
        pubkey.copy_from_slice(&bytes[53..85]);
        let mut sig = [0_u8; 64];
        sig.copy_from_slice(&bytes[85..149]);
        Ok(Self {
            tree_size,
            root_hash,
            ts_secs,
            pubkey,
            sig,
        })
    }

    /// Verifica que `self` es una extensión monotónica válida de `prev` sobre
    /// `log` y firmada por `expected_pk` (anti-fork / anti-rollback).
    #[must_use]
    pub fn verify_extension(
        &self,
        prev: &Self,
        expected_pk: &[u8; 32],
        log: &TransparencyLog,
    ) -> bool {
        if !self.verify_with_key(expected_pk) {
            return false;
        }
        if self.tree_size < prev.tree_size
            || self.ts_secs < prev.ts_secs
            || self.tree_size > log.len()
        {
            return false;
        }
        let Ok(root_now) = log.root_at(self.tree_size) else {
            return false;
        };
        if root_now != self.root_hash {
            return false;
        }
        if self.tree_size == prev.tree_size {
            return self.root_hash == prev.root_hash;
        }
        if prev.tree_size == 0 {
            return true;
        }
        log.consistency_proof(prev.tree_size, self.tree_size)
            .is_ok_and(|cp| cp.verify(&prev.root_hash, &self.root_hash).is_ok())
    }
}

/// Magia del registro persistente de hoja `RFC-6962-BLAKE3` (`KIND_TRANSPARENCY_LEAF = 5`).
pub const CT_LEAF_MAGIC: &[u8; 5] = b"CTLF1";
/// Longitud fija de `CTLF1`: `5 + 8 + 32 = 45` B.
pub const CT_LEAF_RECORD_LEN: usize = 45;
/// Magia del registro persistente `SignedTreeHead` (`KIND_TRANSPARENCY_STH = 6`).
pub const CT_STH_MAGIC: &[u8; 5] = b"CTSH1";
/// Longitud fija de `CTSH1`: `5 + 8 + 32 + 8 + 32 + 64 = 149` B.
pub const CT_STH_RECORD_LEN: usize = 149;

/// Codifica una hoja del log de transparencia para `SessionLog kind = 5`.
#[must_use]
pub fn encode_leaf_record(leaf_index: u64, leaf_hash: &[u8; 32]) -> [u8; CT_LEAF_RECORD_LEN] {
    let mut out = [0_u8; CT_LEAF_RECORD_LEN];
    out[0..5].copy_from_slice(CT_LEAF_MAGIC);
    out[5..13].copy_from_slice(&leaf_index.to_le_bytes());
    out[13..45].copy_from_slice(leaf_hash);
    out
}

/// Decodifica estrictamente un registro `CTLF1` (`45` B exactos).
///
/// # Errors
/// Devuelve un error estático si la longitud o el magic no coinciden.
pub fn decode_leaf_record_strict(bytes: &[u8]) -> Result<(u64, [u8; 32]), &'static str> {
    if bytes.len() != CT_LEAF_RECORD_LEN {
        return Err("longitud CTLF1 inválida (se esperan 45 B)");
    }
    if &bytes[0..5] != CT_LEAF_MAGIC {
        return Err("magic CTLF1 inválido");
    }
    let idx = u64::from_le_bytes(
        bytes[5..13]
            .try_into()
            .map_err(|_| "longitud CTLF1 inválida (leaf_index)")?,
    );
    let mut hash = [0_u8; 32];
    hash.copy_from_slice(&bytes[13..45]);
    Ok((idx, hash))
}

/// Escribe de forma atómica el fichero `<log>.hwm` (marca alta monotónica
/// anti-rollback externa al `.moevlog`, `R-28`): escribe temporal, `sync_all`,
/// `rename` y `sync_all` del directorio padre (en Unix).
///
/// # Errors
/// Devuelve un mensaje de error en fallo de I/O.
pub fn write_hwm_atomic(path: &std::path::Path, sth: &SignedTreeHead) -> Result<(), String> {
    use std::io::Write as _;
    use std::sync::atomic::{AtomicU64, Ordering};
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    let encoded = sth.encode();
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut tmp_os = path.as_os_str().to_os_string();
    tmp_os.push(format!(".tmp.{}.{seq}", std::process::id()));
    let tmp = std::path::PathBuf::from(tmp_os);
    let mut f = std::fs::File::create(&tmp).map_err(|e| format!("crear hwm tmp: {e}"))?;
    f.write_all(&encoded)
        .and_then(|()| f.sync_all())
        .map_err(|e| format!("escribir hwm tmp: {e}"))?;
    drop(f);
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("renombrar hwm: {e}")
    })?;
    #[cfg(all(unix, not(miri)))]
    {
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
    }
    Ok(())
}

/// Lee y verifica estrictamente un fichero `<log>.hwm` contra `expected_pk`.
///
/// # Errors
/// Devuelve error si el fichero está corrupto, no mide 149 B o la firma no valida.
pub fn read_hwm_strict(
    path: &std::path::Path,
    expected_pk: &[u8; 32],
) -> Result<SignedTreeHead, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("leer hwm {}: {e}", path.display()))?;
    let sth = SignedTreeHead::decode_strict(&bytes).map_err(str::to_string)?;
    if !sth.verify_with_key(expected_pk) {
        return Err("firma o pubkey del fichero hwm inválida (anti-rollback)".to_string());
    }
    Ok(sth)
}

/// Log de transparencia append-only en memoria (almacena hashes de hoja de
/// 32 bytes y picos de frontera `O(log n)` para calcular `root()` sin
/// rehashear el árbol completo).
#[derive(Debug, Clone, Default)]
pub struct TransparencyLog {
    leaves: Vec<[u8; 32]>,
    peaks: Vec<[u8; 32]>,
}

impl TransparencyLog {
    /// Crea un log vacío.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            leaves: Vec::new(),
            peaks: Vec::new(),
        }
    }

    /// Añade una entrada cruda (aplica [`leaf_hash`] internamente) y devuelve
    /// `(leaf_index, leaf_hash)`.
    pub fn append(&mut self, entry: &[u8]) -> (u64, [u8; 32]) {
        let lh = leaf_hash(entry);
        let idx = self.append_leaf_hash(lh);
        (idx, lh)
    }

    /// Añade un hash de hoja ya prefijado con `0x00` y devuelve su índice base-0.
    ///
    /// Complejidad amortizada `O(1)` al fusionar picos binarios de frontera.
    ///
    /// # Panics
    /// Nunca hace panic: cada bit `1` en `self.leaves.len()` corresponde a un
    /// pico presente en `self.peaks`.
    pub fn append_leaf_hash(&mut self, leaf: [u8; 32]) -> u64 {
        let mut size = self.leaves.len();
        let idx = size as u64;
        let mut cur = leaf;
        while (size & 1) == 1 {
            let left = self.peaks.pop().expect("pico binario presente");
            cur = node_hash(&left, &cur);
            size >>= 1;
        }
        self.peaks.push(cur);
        self.leaves.push(leaf);
        idx
    }

    /// Número de hojas en el log.
    #[must_use]
    pub const fn len(&self) -> u64 {
        self.leaves.len() as u64
    }

    /// `true` si el log aún no tiene entradas.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.leaves.is_empty()
    }

    /// Hash de hoja en `index`, si existe.
    #[must_use]
    pub fn leaf(&self, index: u64) -> Option<[u8; 32]> {
        usize::try_from(index)
            .ok()
            .and_then(|i| self.leaves.get(i).copied())
    }

    /// Raíz `MTH` actual del log en `O(log n)` usando los picos de frontera.
    #[must_use]
    pub fn root(&self) -> [u8; 32] {
        let mut iter = self.peaks.iter().rev();
        let Some(&last) = iter.next() else {
            return empty_root();
        };
        iter.fold(last, |acc, left| node_hash(left, &acc))
    }

    /// Raíz `MTH` en el prefijo `tree_size` (`0 <= tree_size <= self.len()`).
    ///
    /// # Errors
    /// Devuelve [`CoreError::BadStage`] si `tree_size` excede el tamaño actual.
    pub fn root_at(&self, tree_size: u64) -> Result<[u8; 32], CoreError> {
        let n = usize::try_from(tree_size)
            .map_err(|_| CoreError::BadStage(usize::MAX, self.leaves.len()))?;
        if n > self.leaves.len() {
            return Err(CoreError::BadStage(n, self.leaves.len()));
        }
        Ok(merkle_tree_hash(&self.leaves[..n]))
    }

    /// Genera un checkpoint firmado del estado actual del log.
    #[must_use]
    pub fn checkpoint(&self, signing_key: &SigningKey, ts_secs: u64) -> SignedTreeHead {
        SignedTreeHead::sign(signing_key, self.len(), self.root(), ts_secs)
    }

    /// Genera una prueba de inclusión RFC 6962 §2.1.1 para `leaf_index` en el
    /// prefijo `tree_size`.
    ///
    /// # Errors
    /// Devuelve [`CoreError::BadStage`] si `tree_size == 0`, excede `len()` o
    /// `leaf_index >= tree_size`.
    pub fn inclusion_proof(
        &self,
        leaf_index: u64,
        tree_size: u64,
    ) -> Result<InclusionProof, CoreError> {
        let n = usize::try_from(tree_size)
            .map_err(|_| CoreError::BadStage(usize::MAX, self.leaves.len()))?;
        let m = usize::try_from(leaf_index).map_err(|_| CoreError::BadStage(usize::MAX, n))?;
        if n == 0 || n > self.leaves.len() {
            return Err(CoreError::BadStage(n, self.leaves.len()));
        }
        if m >= n {
            return Err(CoreError::BadStage(m, n));
        }
        let mut audit_path = Vec::new();
        build_inclusion_path(m, &self.leaves[..n], &mut audit_path);
        Ok(InclusionProof {
            leaf_index,
            tree_size,
            audit_path,
        })
    }

    /// Genera una prueba de consistencia RFC 6962 §2.1.2 entre `first_size` y
    /// `second_size`.
    ///
    /// # Errors
    /// Devuelve [`CoreError::BadStage`] si los tamaños no cumplen
    /// `1 <= first_size <= second_size <= len()`.
    pub fn consistency_proof(
        &self,
        first_size: u64,
        second_size: u64,
    ) -> Result<ConsistencyProof, CoreError> {
        let n = usize::try_from(second_size)
            .map_err(|_| CoreError::BadStage(usize::MAX, self.leaves.len()))?;
        let m = usize::try_from(first_size).map_err(|_| CoreError::BadStage(usize::MAX, n))?;
        if m == 0 || n > self.leaves.len() || m > n {
            return Err(CoreError::BadStage(m, n));
        }
        let mut proof = Vec::new();
        if m < n {
            build_consistency_subproof(m, &self.leaves[..n], true, &mut proof);
        }
        Ok(ConsistencyProof {
            first_size,
            second_size,
            proof,
        })
    }
}

fn build_inclusion_path(m: usize, leaves: &[[u8; 32]], out: &mut Vec<[u8; 32]>) {
    let n = leaves.len();
    if n <= 1 {
        return;
    }
    let k = largest_pow2_lt(n);
    if m < k {
        build_inclusion_path(m, &leaves[..k], out);
        out.push(merkle_tree_hash(&leaves[k..]));
    } else {
        build_inclusion_path(m - k, &leaves[k..], out);
        out.push(merkle_tree_hash(&leaves[..k]));
    }
}

fn build_consistency_subproof(m: usize, leaves: &[[u8; 32]], b: bool, out: &mut Vec<[u8; 32]>) {
    let n = leaves.len();
    if m == n {
        if !b {
            out.push(merkle_tree_hash(leaves));
        }
        return;
    }
    let k = largest_pow2_lt(n);
    if m <= k {
        build_consistency_subproof(m, &leaves[..k], b, out);
        out.push(merkle_tree_hash(&leaves[k..]));
    } else {
        build_consistency_subproof(m - k, &leaves[k..], false, out);
        out.push(merkle_tree_hash(&leaves[..k]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arbol_vacio_y_separacion_dominio() {
        let log = TransparencyLog::new();
        assert!(log.is_empty());
        assert_eq!(log.len(), 0);
        assert_eq!(log.root(), empty_root());
        assert!(log.inclusion_proof(0, 0).is_err());
        assert!(log.consistency_proof(0, 0).is_err());

        let left = [0xaa_u8; 32];
        let right = [0xbb_u8; 32];
        let mut concat = [0_u8; 64];
        concat[..32].copy_from_slice(&left);
        concat[32..].copy_from_slice(&right);
        assert_ne!(leaf_hash(&concat), node_hash(&left, &right));
    }

    #[test]
    fn inclusion_exhaustiva_y_negativos() {
        let max_n = if cfg!(miri) { 12_u64 } else { 32_u64 };
        let mut log = TransparencyLog::new();
        let entries: Vec<Vec<u8>> = (0..max_n)
            .map(|i| format!("rcpt-{i}").into_bytes())
            .collect();
        for e in &entries {
            log.append(e);
        }
        for n in 1..=max_n {
            let root = log.root_at(n).expect("raíz válida");
            for m in 0..n {
                let proof = log.inclusion_proof(m, n).expect("prueba válida");
                let entry = &entries[usize::try_from(m).expect("indice cabe")];
                assert!(proof.verify(entry, &root).is_ok(), "falló n={n}, m={m}");

                // Negativo 1: hoja equivocada.
                assert!(proof.verify(b"forged", &root).is_err());
                // Negativos sin clones extra: índice, hermano alterado y extra.
                let mut bad = proof;
                if n > 1 {
                    bad.leaf_index = (m + 1) % n;
                    assert!(bad.verify(entry, &root).is_err());
                    bad.leaf_index = m;
                }
                if !bad.audit_path.is_empty() {
                    let orig = bad.audit_path[0];
                    bad.audit_path[0][0] ^= 1;
                    assert!(bad.verify(entry, &root).is_err());
                    bad.audit_path[0] = orig;
                    let truncated = ConsistencyProof {
                        first_size: 1,
                        second_size: 2,
                        proof: Vec::new(),
                    };
                    assert!(truncated.verify(&root, &root).is_err());
                }
                bad.audit_path.push([0_u8; 32]);
                assert!(bad.verify(entry, &root).is_err());
            }
            assert_eq!(
                log.root_at(n).expect("raíz"),
                merkle_tree_hash(&log.leaves[..usize::try_from(n).expect("cabe")])
            );
            assert!(log.inclusion_proof(n, n).is_err());
        }
        assert_eq!(log.root(), merkle_tree_hash(&log.leaves));
    }

    #[test]
    fn consistencia_exhaustiva_y_negativos() {
        let max_n = if cfg!(miri) { 12_u64 } else { 32_u64 };
        let mut log = TransparencyLog::new();
        for i in 0..max_n {
            log.append(format!("entry-{i}").as_bytes());
        }
        for second in 1..=max_n {
            let r2 = log.root_at(second).expect("r2");
            for first in 1..=second {
                let r1 = log.root_at(first).expect("r1");
                let cp = log.consistency_proof(first, second).expect("prueba");
                assert!(
                    cp.verify(&r1, &r2).is_ok(),
                    "falló first={first}, second={second}"
                );
                // Negativo: raíz antigua o nueva alterada.
                let mut bad_r1 = r1;
                bad_r1[0] ^= 0xff;
                assert!(cp.verify(&bad_r1, &r2).is_err());
                let mut bad_r2 = r2;
                bad_r2[0] ^= 0xff;
                assert!(cp.verify(&r1, &bad_r2).is_err());
            }
            assert!(log.consistency_proof(0, second).is_err());
            assert!(log.consistency_proof(second + 1, second).is_err());
        }
        // Negativo: un log fork (sustituye una hoja previa) rompe consistencia.
        let mut forked = log.clone();
        forked.leaves[0] = leaf_hash(b"equivocated-entry-0");
        let r1 = log.root_at(5).expect("r1");
        let r2_fork = forked.root_at(max_n).expect("r2_fork");
        let cp = forked.consistency_proof(5, max_n).expect("cp");
        assert!(cp.verify(&r1, &r2_fork).is_err());

        // Negativos directos en ConsistencyProof::verify.
        let r_same = log.root_at(4).expect("r4");
        let non_empty_same = ConsistencyProof {
            first_size: 4,
            second_size: 4,
            proof: vec![[0_u8; 32]],
        };
        assert!(non_empty_same.verify(&r_same, &r_same).is_err());
        let valid_3_7 = log.consistency_proof(3, 7).expect("cp 3..7");
        let mut trailing = valid_3_7.clone();
        trailing.proof.push([0xaa_u8; 32]);
        assert!(trailing
            .verify(&log.root_at(3).expect("r3"), &log.root_at(7).expect("r7"))
            .is_err());
        let mut truncated = valid_3_7;
        truncated.proof.pop();
        assert!(truncated
            .verify(&log.root_at(3).expect("r3"), &log.root_at(7).expect("r7"))
            .is_err());
        let zero_first = ConsistencyProof {
            first_size: 0,
            second_size: 2,
            proof: Vec::new(),
        };
        assert!(zero_first.verify(&r_same, &r_same).is_err());
        let inverted = ConsistencyProof {
            first_size: 5,
            second_size: 4,
            proof: Vec::new(),
        };
        assert!(inverted.verify(&r_same, &r_same).is_err());
    }

    #[test]
    fn checkpoint_firmado_verifica_estricto() {
        let sk = SigningKey::from_bytes(&[0x55_u8; 32]);
        let mut log = TransparencyLog::new();
        log.append(b"a");
        log.append(b"b");
        log.append(b"c");
        let sth = log.checkpoint(&sk, 1_700_000_000);
        assert_eq!(sth.tree_size, 3);
        assert!(sth.verify());

        let mut tampered_size = sth.clone();
        tampered_size.tree_size = 4;
        assert!(!tampered_size.verify());

        let mut tampered_root = sth.clone();
        tampered_root.root_hash[0] ^= 1;
        assert!(!tampered_root.verify());

        let mut tampered_ts = sth;
        tampered_ts.ts_secs += 1;
        assert!(!tampered_ts.verify());
    }
}
