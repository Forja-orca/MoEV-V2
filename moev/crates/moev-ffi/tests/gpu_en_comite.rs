//! `iter-57e` — validación real de `moev-ffi` con `-ngl` (`load_with_gpu_layers`).
//!
//! Se salta limpiamente salvo que `MOEV_GPU_LAYERS` y `MOEV_GGUF` existan.
//! Ejecuta la misma entrada greedy en GPU (`n_gpu_layers = MOEV_GPU_LAYERS`) y
//! en CPU (`n_gpu_layers = 0`), firmando un receipt Ed25519 por ejecución y
//! reportando de forma honesta si los tokens/receipts coinciden bit a bit.

#![cfg(feature = "llama")]

use blake3::hash;
use moev_core::committee::LocalCommittee;
use moev_core::merkle::MerkleTree;
use moev_core::model::Model;
use moev_core::platform::sim::SimClock;
use moev_core::receipt::Receipt;
use moev_ffi::llama::QwenModel;
use std::path::Path;

fn run_once(gguf: &Path, ngl: i32, prompt_tokens: &[i32]) -> (Vec<i32>, [u8; 32], Vec<u8>, u128) {
    let t0 = std::time::Instant::now();
    let mut m = QwenModel::load_with_gpu_layers(gguf, 512, ngl).expect("load model");
    for &t in prompt_tokens {
        m.step(t).expect("prefill step");
    }
    let mut toks = Vec::with_capacity(8);
    for _ in 0..8 {
        let next = m.greedy_token();
        let next_i = i32::try_from(next).expect("token en i32");
        toks.push(next_i);
        m.step(next_i).expect("decode step");
    }
    let elapsed_ms = t0.elapsed().as_millis();
    let state = m.canonical_state();
    let out_root: [u8; 32] = hash(&state).into();
    let payload: Vec<u8> = toks.iter().flat_map(|t| t.to_le_bytes()).collect();
    let in_root = MerkleTree::from_data(&payload).root();
    let committee =
        LocalCommittee::new(b"iter-57e-gpu-t4", 0x57E, 3, 0, SimClock::new()).expect("comite k=3");
    let mut r = Receipt::new(57, 0, 0, [0_u8; 32], in_root, out_root, 8, 0, 0);
    r.sign_with(&committee.stages[0].key);
    assert!(r
        .verify_signature(&committee.stages[0].key.verifying_key())
        .is_ok());
    (toks, out_root, r.encode().to_vec(), elapsed_ms)
}

#[test]
fn gpu_offload_en_comite() {
    let Some(ngl_s) = std::env::var_os("MOEV_GPU_LAYERS") else {
        eprintln!("SALTADO gpu_offload_en_comite: falta MOEV_GPU_LAYERS");
        return;
    };
    let ngl: i32 = ngl_s
        .to_string_lossy()
        .parse()
        .expect("MOEV_GPU_LAYERS debe ser entero");
    let Some(gguf_s) = std::env::var_os("MOEV_GGUF") else {
        eprintln!("SALTADO gpu_offload_en_comite: falta MOEV_GGUF");
        return;
    };
    let gguf = std::path::PathBuf::from(gguf_s);
    assert!(gguf.is_file(), "MOEV_GGUF no existe: {}", gguf.display());
    let prompt_src = QwenModel::load_with_gpu_layers(&gguf, 512, ngl).expect("tokenize load");
    let prompt_tokens = prompt_src
        .tokenize("What is 2+2? Answer in one word:")
        .expect("tokenize");
    drop(prompt_src);

    let (cpu_toks, cpu_root, cpu_rcpt, cpu_ms) = run_once(&gguf, 0, &prompt_tokens);
    let (gpu_toks, gpu_root, gpu_rcpt, gpu_ms) = run_once(&gguf, ngl, &prompt_tokens);
    let exact_toks = cpu_toks == gpu_toks;
    let exact_rcpt = cpu_rcpt == gpu_rcpt;
    eprintln!(
        "MOEV_FFI_GPU_CHECK ngl={ngl} prompt_len={} cpu_ms={cpu_ms} gpu_ms={gpu_ms}",
        prompt_tokens.len()
    );
    eprintln!("CPU_TOKENS={cpu_toks:?}");
    eprintln!("GPU_TOKENS={gpu_toks:?}");
    eprintln!("EXACT_TOKENS={exact_toks}");
    eprintln!("EXACT_STATE_ROOT={}", cpu_root == gpu_root);
    eprintln!("EXACT_RECEIPT={exact_rcpt}");
    assert_eq!(gpu_toks.len(), 8);
}
