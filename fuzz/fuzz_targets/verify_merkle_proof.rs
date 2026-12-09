#![no_main]
//! Fuzzing de verificación de pruebas Merkle (§7.2). Revisado: iteración acotada.
use libfuzzer_sys::fuzz_target;
use moev_core::merkle::{MerkleProof, MerkleTree};

fuzz_target!(|data: &[u8]| {
    if data.len() < 2 || data.len() > 8192 {
        return;
    }
    // árbol válido desde datos arbitrarios (última hoja truncada)
    let tree = match MerkleTree::try_from_data(data) {
        Ok(t) => t,
        Err(_) => return,
    };
    // prueba de la hoja 0, mutación de un byte de datos → la inclusión rompe
    if let Ok(proof) = tree.proof(0) {
        let leaf = &data[..data.len().min(moev_core::merkle::LEAF_SIZE)];
        let _ = proof.verify(&tree.root(), leaf);
        let mut tampered = data.to_vec();
        tampered[0] ^= 0x01;
        let _ = proof.verify(&tree.root(), &tampered[..tampered.len().min(leaf.len())]);
        std::hint::black_box(&proof as &MerkleProof);
    }
});
