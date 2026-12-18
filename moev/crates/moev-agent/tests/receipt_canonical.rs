// D-19 (iter-10): allow de pedantic/nursery JUSTIFICADO en tests (ver chaos.rs).
#![allow(clippy::pedantic, clippy::nursery)]
//! Q5 (iter-15) — canonicidad de receipts: la cadena SHA256 del transcript
//! FIJO debe ser idéntica a la referencia autoritativa de Python
//! (`scripts/q5_reference.py`, log en evidence/q5-referencia-python.log) y al
//! ejemplo `receipt_canonical.rs` compilado para x86_64 y aarch64 (musl,
//! ejecutado bajo qemu-aarch64-static). Las constantes fueron generadas con
//! Python el 2026-12-10; SHA256 es un estándar fijo — si Rust y Python
//! coinciden aquí y aarch64 coincide con x86_64 byte a byte, el receipt es
//! canónico entre hardware.

use sha2::{Digest, Sha256};

const N_SEG: usize = 4;
const GENESIS: &[u8] = b"GENESIS-KV13";

/// (sha256_segmento, hash_previo, hash_cadena) por segmento, de la referencia.
const ESPERADO: [(&str, &str, &str); 4] = [
    (
        "fd3ed3b2d43c820712b6feb67ff2db73f5fa4390cd8c460b257bf6d03df86cb5",
        "4b1db17043ef7650a9308ff4b73e2bdca2f8322ae945112ba71093b9bdec2e3b",
        "50e512607ddd518a2bf7ecd8f1fbdd3e6247c979f9cb93d2d23115b88f446f72",
    ),
    (
        "6b4c62ed885025985f4fb547db63621fe5b979c4de84739222934d9f9118ac74",
        "50e512607ddd518a2bf7ecd8f1fbdd3e6247c979f9cb93d2d23115b88f446f72",
        "5d3b75618a132956d0ededbf722f77e6f28cd4c1eb17d032ec64d4c1e3a49a74",
    ),
    (
        "0d038ce0148f7c2d480bc4003c5c0d249fe97783922ab6d84c74334600565291",
        "5d3b75618a132956d0ededbf722f77e6f28cd4c1eb17d032ec64d4c1e3a49a74",
        "a2a52b7a28ec4a3645e22345e04ac899e3f9bf9dccca17cd9e1578fa8a0bc70a",
    ),
    (
        "5461c1982311dfa2bc8d7b6bd5ae13adf0bffd42fae9eb9a1b53269c2c1b16e8",
        "a2a52b7a28ec4a3645e22345e04ac899e3f9bf9dccca17cd9e1578fa8a0bc70a",
        "e0c7131d6594363fff5f3010fe07007a74a336a71ed9df914bed1973feeb0c86",
    ),
];

fn transcript() -> Vec<u8> {
    (0..65_536)
        .map(|i| (u8::try_from(i % 251).unwrap_or(0)) ^ 0x5A)
        .collect()
}

fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize().into()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[test]
fn q5_receipt_canonical_cadena_identica_a_referencia() {
    let data = transcript();
    let n = data.len();
    let bounds: Vec<usize> = (0..=N_SEG).map(|k| n * k / N_SEG).collect();
    let mut prev = sha256(GENESIS);
    for (i, esperado) in ESPERADO.iter().enumerate() {
        let seg = &data[bounds[i]..bounds[i + 1]];
        let seg_sha = sha256(seg);
        let mut buf = Vec::with_capacity(32 + seg.len());
        buf.extend_from_slice(&prev);
        buf.extend_from_slice(seg);
        let chain = sha256(&buf);
        println!(
            "Q5_TEST seg={}/{} bytes={} sha256={} prev={} chain={}",
            i + 1,
            N_SEG,
            seg.len(),
            hex(&seg_sha),
            hex(&prev),
            hex(&chain)
        );
        assert_eq!(
            hex(&seg_sha),
            esperado.0,
            "sha256 del segmento {} difiere de la referencia Python",
            i + 1
        );
        assert_eq!(
            hex(&prev),
            esperado.1,
            "hash previo del segmento {} difiere",
            i + 1
        );
        assert_eq!(
            hex(&chain),
            esperado.2,
            "hash cadena del segmento {} difiere",
            i + 1
        );
        prev = chain;
    }
    println!(
        "Q5_TEST_FINAL={} (x86_64 nativo; la comparación aarch64-vs-x86_64 se hace con el ejemplo receipt_canonical bajo qemu — evidence/q5-canonicidad.log)",
        hex(&prev)
    );
}
