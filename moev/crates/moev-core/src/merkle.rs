//! Árbol y pruebas de Merkle sobre hojas de 4096 B (Fase 1).
//!
//! Promoción en niveles impares: el ÚLTIMO nodo de un nivel de longitud impar
//! sube sin cambiar; su entrada en la prueba es `None` (bug F1-2 corregido:
//! el verificador debe avanzar el índice igualmente).
//!
//! Separación de dominio RFC 6962 §2.1 (`iter-54a`, cierre de segunda
//! preimagen): las hojas se hashean con prefijo `0x00` (`H(0x00 || hoja)`) y
//! los nodos internos con prefijo `0x01` (`H(0x01 || izq || der)`), impidiendo
//! confundir una hoja de 64 bytes con un nodo interno. El log de transparencia
//! append-only completo (pruebas de consistencia + endpoint HTTP) entra en
//! `iter-55` (`H-04`).

use crate::error::CoreError;

/// Tamaño de hoja (4096 B de activaciones comprimidas).
pub const LEAF_SIZE: usize = 4096;

/// Árbol de Merkle con promoción de nodos impares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MerkleTree {
    /// Raíz (BLAKE3-256).
    root: [u8; 32],
    /// Nodos por nivel (nivel 0 = hojas).
    levels: Vec<Vec<[u8; 32]>>,
    /// Número de hojas.
    n_leaves: u8,
}

/// Prueba de inclusión de una hoja: una entrada por nivel.
///
/// `None` = el nodo fue PROMOCIONADO en ese nivel (sin hermano);
/// `Some((hash, es_izquierdo))` = hermano con su hash y su posición
/// (true = hermano a la izquierda).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MerkleProof {
    /// Índice de la hoja probada.
    pub leaf_index: usize,
    /// Número de hojas del árbol (para reconstruir la geometría al verificar).
    pub n_leaves: u8,
    /// Hermanos por nivel, de la hoja hacia la raíz.
    pub siblings: Vec<Option<([u8; 32], bool)>>,
}

impl MerkleTree {
    /// Construye el árbol desde datos crudos (última hoja truncada si no
    /// llega a [`LEAF_SIZE`]).
    ///
    /// # Panics
    /// Hace panic si los datos están vacíos (usar [`Self::try_from_data`]
    /// para la variante que reporta error).
    #[must_use]
    pub fn from_data(data: &[u8]) -> Self {
        Self::try_from_data(data).expect("datos no vacíos")
    }

    /// Variante que reporta error en lugar de hacer panic.
    ///
    /// # Errors
    /// Devuelve [`CoreError::BadLength`] si los datos están vacíos.
    pub fn try_from_data(data: &[u8]) -> Result<Self, CoreError> {
        if data.is_empty() {
            return Err(CoreError::BadLength(1, 0));
        }
        let leaves: Vec<[u8; 32]> = data.chunks(LEAF_SIZE).map(hash_leaf).collect();
        let n_leaves =
            u8::try_from(leaves.len()).map_err(|_| CoreError::BadLength(255, leaves.len()))?;
        tree_from_leaf_hashes(leaves, n_leaves)
    }

    /// Raíz del árbol.
    #[must_use]
    pub const fn root(&self) -> [u8; 32] {
        self.root
    }

    /// Número de hojas.
    #[must_use]
    pub const fn n_leaves(&self) -> u8 {
        self.n_leaves
    }

    /// Prueba de inclusión para la hoja `idx`.
    ///
    /// # Errors
    /// Devuelve [`CoreError::BadStage`] si el índice sale del rango.
    pub fn proof(&self, idx: usize) -> Result<MerkleProof, CoreError> {
        if idx >= usize::from(self.n_leaves) {
            return Err(CoreError::BadStage(idx, usize::from(self.n_leaves)));
        }
        let mut siblings = Vec::new();
        let mut cur = idx;
        for level in &self.levels {
            let n = level.len();
            if n == 1 {
                break;
            }
            if cur == n - 1 && n % 2 == 1 {
                siblings.push(None); // promoción: este nodo sube sin cambio
                cur = (n - 1) / 2;
            } else {
                let sib = cur ^ 1;
                let is_left = sib < cur;
                siblings.push(Some((level[sib], is_left)));
                cur /= 2;
            }
        }
        Ok(MerkleProof {
            leaf_index: idx,
            n_leaves: self.n_leaves,
            siblings,
        })
    }
}

impl MerkleProof {
    /// Verifica la prueba contra la raíz y los datos de la hoja.
    ///
    /// # Errors
    /// Devuelve [`CoreError::BadLength`] si la hoja está vacía o excede
    /// [`LEAF_SIZE`], y [`CoreError::RootMismatch`] si la reconstrucción no
    /// llega a la raíz.
    pub fn verify(&self, root: &[u8; 32], leaf: &[u8]) -> Result<(), CoreError> {
        if leaf.is_empty() || leaf.len() > LEAF_SIZE {
            return Err(CoreError::BadLength(LEAF_SIZE, leaf.len()));
        }
        let mut cur = hash_leaf(leaf);
        let mut idx = self.leaf_index;
        let mut n = usize::from(self.n_leaves);
        if n == 0 || idx >= n {
            return Err(CoreError::RootMismatch);
        }
        for entry in &self.siblings {
            if n <= 1 {
                return Err(CoreError::RootMismatch);
            }
            match *entry {
                // promoción: la geometría debe coincidir con el último impar
                None => {
                    if idx != n - 1 || n % 2 != 1 {
                        return Err(CoreError::RootMismatch);
                    }
                    idx = (n - 1) / 2;
                    n = (n - 1) / 2 + 1;
                }
                Some((h, is_left)) => {
                    // FC-13: vinculación posicional (RFC 6962 §2.1.1 / RFC 9162).
                    if idx == n - 1 && n % 2 == 1 {
                        return Err(CoreError::RootMismatch);
                    }
                    if is_left != (idx % 2 == 1) {
                        return Err(CoreError::RootMismatch);
                    }
                    cur = if is_left {
                        hash_pair(&h, &cur)
                    } else {
                        hash_pair(&cur, &h)
                    };
                    idx /= 2;
                    n = n.div_ceil(2);
                }
            }
        }
        if n == 1 && idx == 0 && cur == *root {
            Ok(())
        } else {
            Err(CoreError::RootMismatch)
        }
    }
}

/// Raíz de Merkle sobre un número arbitrario (`usize`) de hashes de hoja, con
/// la misma regla de promoción en niveles impares que [`tree_from_leaf_hashes`].
///
/// Útil cuando el número de hojas supera el límite `u8` (p. ej. receipts por
/// token de respuestas largas en `moev-gateway`).
///
/// # Errors
/// Devuelve [`CoreError::BadLength`] si `leaves` está vacío.
pub fn root_from_leaf_hashes(leaves: &[[u8; 32]]) -> Result<[u8; 32], CoreError> {
    if leaves.is_empty() {
        return Err(CoreError::BadLength(1, 0));
    }
    let mut cur = leaves.to_vec();
    while cur.len() > 1 {
        let mut next = Vec::with_capacity(cur.len().div_ceil(2));
        for pair in cur.chunks(2) {
            if pair.len() == 2 {
                next.push(hash_pair(&pair[0], &pair[1]));
            } else {
                next.push(pair[0]);
            }
        }
        cur = next;
    }
    Ok(cur[0])
}

/// Constructor compartido (usado también por los tests con hojas pequeñas).
///
/// # Errors
/// Devuelve [`CoreError::BadLength`] si hay más hojas de las representables.
///
/// # Panics
/// Nunca hace panic: el `expect("nivel presente")` opera sobre el último
/// nivel acaban de insertarlo (`is_some_and` garantiza su presencia).
pub fn tree_from_leaf_hashes(leaves: Vec<[u8; 32]>, n_leaves: u8) -> Result<MerkleTree, CoreError> {
    if leaves.is_empty() {
        return Err(CoreError::BadLength(1, 0));
    }
    if leaves.len() != usize::from(n_leaves) {
        return Err(CoreError::BadLength(usize::from(n_leaves), leaves.len()));
    }
    let mut levels = vec![leaves];
    while levels.last().is_some_and(|l| l.len() > 1) {
        let cur = levels.last().expect("nivel presente");
        let mut next = Vec::with_capacity(cur.len().div_ceil(2));
        for pair in cur.chunks(2) {
            if pair.len() == 2 {
                next.push(hash_pair(&pair[0], &pair[1]));
            } else {
                next.push(pair[0]); // promoción
            }
        }
        levels.push(next);
    }
    let root = levels.last().expect("raíz")[0];
    Ok(MerkleTree {
        root,
        levels,
        n_leaves,
    })
}

/// Hash de una hoja con separación de dominio RFC 6962 §2.1 (`0x00 || hoja`).
fn hash_leaf(data: &[u8]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(&[0x00]);
    h.update(data);
    *h.finalize().as_bytes()
}

/// Hash de un par de nodos internos con separación de dominio RFC 6962 §2.1
/// (`0x01 || izquierda || derecha`).
fn hash_pair(left: &[u8; 32], right: &[u8; 32]) -> [u8; 32] {
    let mut input = [0u8; 65];
    input[0] = 0x01;
    input[1..33].copy_from_slice(left);
    input[33..].copy_from_slice(right);
    blake3::hash(&input).as_bytes().to_owned()
}

#[cfg(test)]
mod tests {
    // fixtures con índices acotados (≤16 hojas): los casts no pierden rango
    #![allow(clippy::cast_possible_truncation)]

    use super::{tree_from_leaf_hashes, LEAF_SIZE};

    fn prop_config() -> proptest::prelude::ProptestConfig {
        proptest::prelude::ProptestConfig {
            cases: if cfg!(miri) { 16 } else { 1000 },
            rng_seed: proptest::test_runner::RngSeed::Fixed(0x5EED_2026_1207),
            ..proptest::prelude::ProptestConfig::default()
        }
    }

    proptest::proptest! {
        #![proptest_config(prop_config())]

        /// Inclusión para árboles de 1..=16 hojas, todas las posiciones
        /// (hojas de 64 B para que sea rápido bajo Miri).
        #[test]
        fn prop_proofs(n_leaves in 1usize..=16usize, leaf_idx in 0usize..16usize) {
            let data: Vec<u8> = (0..n_leaves * 64).map(|i| (i % 251) as u8).collect();
            let leaves: Vec<[u8; 32]> = data
                .chunks(64)
                .map(super::hash_leaf)
                .collect();
            let n = leaves.len();
            let tree = tree_from_leaf_hashes(
                leaves,
                u8::try_from(n).expect("≤255 hojas"),
            )
            .expect("árbol");
            proptest::prop_assert_eq!(usize::from(tree.n_leaves()), n_leaves);
            let idx = leaf_idx % n_leaves;
            let proof = tree.proof(idx).expect("prueba");
            let start = idx * 64;
            let end = (start + 64).min(data.len());
            proptest::prop_assert!(proof.verify(&tree.root(), &data[start..end]).is_ok());
        }
    }

    #[test]
    fn inclusion_exclusion_y_promocion() {
        let data: Vec<u8> = (0..7 * LEAF_SIZE)
            .map(|i| (i.wrapping_mul(7919) % 251) as u8)
            .collect();
        let tree = super::MerkleTree::from_data(&data);
        assert_eq!(tree.n_leaves(), 7);
        for idx in 0..7usize {
            let proof = tree.proof(idx).expect("prueba");
            let start = idx * LEAF_SIZE;
            assert!(proof
                .verify(&tree.root(), &data[start..start + LEAF_SIZE])
                .is_ok());
            let other = (idx + 1) % 7;
            let s2 = other * LEAF_SIZE;
            assert!(proof
                .verify(&tree.root(), &data[s2..s2 + LEAF_SIZE])
                .is_err());
        }
        let proof6 = tree.proof(6).expect("prueba");
        assert!(proof6.siblings.iter().any(std::option::Option::is_none));
    }

    #[test]
    fn vacio_rechazado() {
        assert!(super::MerkleTree::try_from_data(&[]).is_err());
        let result = std::panic::catch_unwind(|| super::MerkleTree::from_data(&[]));
        assert!(result.is_err());
    }

    #[test]
    fn hoja_grande_rechazada_en_verificacion() {
        let data = vec![7_u8; LEAF_SIZE];
        let tree = super::MerkleTree::from_data(&data);
        let proof = tree.proof(0).expect("prueba");
        let big = vec![7_u8; LEAF_SIZE + 1];
        assert!(proof.verify(&tree.root(), &big).is_err());
    }

    #[test]
    fn rfc6962_separacion_dominio_bloquea_segunda_preimagen_y_valida_n_leaves() {
        let left = [0x11_u8; 32];
        let right = [0x22_u8; 32];
        let mut concat = [0_u8; 64];
        concat[..32].copy_from_slice(&left);
        concat[32..].copy_from_slice(&right);
        assert_ne!(
            super::hash_leaf(&concat),
            super::hash_pair(&left, &right),
            "0x00 || (L||R) nunca debe colisionar con 0x01 || L || R"
        );
        assert!(
            tree_from_leaf_hashes(vec![left, right], 1).is_err(),
            "leaves.len() != n_leaves debe rechazarse"
        );
        // FC-13: prueba que miente sobre leaf_index/is_left en árbol de 2 hojas debe rechazarse.
        let tree =
            tree_from_leaf_hashes(vec![super::hash_leaf(&left), super::hash_leaf(&right)], 2)
                .expect("2");
        let forged = super::MerkleProof {
            leaf_index: 1,
            n_leaves: 2,
            siblings: vec![Some((super::hash_leaf(&right), false))],
        };
        assert!(
            forged.verify(&tree.root(), &left).is_err(),
            "leaf_index falsificado debe rechazarse"
        );
        let oob = super::MerkleProof {
            leaf_index: 2,
            n_leaves: 2,
            siblings: vec![],
        };
        assert!(oob.verify(&tree.root(), &left).is_err());
    }
}
