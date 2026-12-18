//! Q5 (iter-15) — canonicidad de receipts entre hardware distinto.
//!
//! Recalcula la cadena de receipts de iter-13/14 (`kv_receipts.py`):
//!   `h_0` = SHA256(genesis)
//!   `h_i` = SHA256(h_{i-1} || `seg_i`)      (hash crudo concatenado)
//! sobre un transcript FIJO (65536 bytes deterministas, aritmética entera
//! pura — sin floats, sin reloj, sin RNG). El tamaño es múltiplo de
//! `n_segmentos`, así que los límites `n*k/nseg` son división exacta y no
//! dependen del redondeo flotante de Python.
//!
//! Ejecutar en `x86_64` Y en aarch64 (qemu-aarch64-static, build musl) y
//! comparar byte a byte:
//!   cargo build --release -p moev-agent --example `receipt_canonical`
//!   cargo build --release -p moev-agent --example `receipt_canonical` \
//!     --target aarch64-unknown-linux-musl
//!   qemu-aarch64-static target/aarch64-unknown-linux-musl/release/examples/receipt_canonical

use sha2::{Digest, Sha256};

const N_SEG: usize = 4;
const TRANSCRIPT_LEN: usize = 65_536;
const GENESIS: &[u8] = b"GENESIS-KV13";

fn transcript() -> Vec<u8> {
    // Determinista en cualquier arquitectura: solo enteros.
    (0..TRANSCRIPT_LEN)
        .map(|i| (u8::try_from(i % 251).unwrap_or(0)) ^ 0x5A)
        .collect()
}

fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize().into()
}

fn main() {
    let data = transcript();
    let n = data.len();
    let bounds: Vec<usize> = (0..=N_SEG).map(|k| n * k / N_SEG).collect();
    let mut prev = sha256(GENESIS);
    println!(
        "Q5_CANON transcript_bytes={n} segmentos={N_SEG} genesis={}",
        String::from_utf8_lossy(GENESIS)
    );
    println!("Q5_CANON blake3_transcript={}", blake3::hash(&data));
    for i in 0..N_SEG {
        let seg = &data[bounds[i]..bounds[i + 1]];
        let seg_sha = sha256(seg);
        let mut buf = Vec::with_capacity(32 + seg.len());
        buf.extend_from_slice(&prev);
        buf.extend_from_slice(seg);
        let chain = sha256(&buf);
        println!(
            "Q5_RECEIPT seg={}/{} bytes={} sha256={} prev={} chain={}",
            i + 1,
            N_SEG,
            seg.len(),
            hex(&seg_sha),
            hex(&prev),
            hex(&chain)
        );
        prev = chain;
    }
    println!("Q5_RECEIPT_FINAL={}", hex(&prev));
    println!("Q5_ARCH pointer_width={}bits", usize::BITS);
}

fn hex(b: &[u8]) -> String {
    b.iter()
        .fold(String::new(), |acc, x| format!("{acc}{x:02x}"))
}
