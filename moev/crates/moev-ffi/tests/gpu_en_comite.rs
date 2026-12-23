//! `iter-57e` / `iter-58b` — validación real de `moev-ffi` con `-ngl`
//! (`load_with_gpu_layers`) y verificación de **cadena completa** de receipts
//! mediante `verify_chain_with_keys` (no solo firma individual).
//!
//! Se salta limpiamente salvo que `MOEV_GPU_LAYERS` y `MOEV_GGUF` existan.
//! Ejecuta la misma entrada greedy en GPU (`n_gpu_layers = MOEV_GPU_LAYERS`) y
//! en CPU (`n_gpu_layers = 0`), construyendo una cadena enlazada de 8 receipts
//! (`stage = i % 3`, `prev_hash = BLAKE3(prev.encode())`), verificando cada
//! cadena con `verify_chain_with_keys` y reportando honestamente si coinciden
//! bit a bit entre CPU y GPU.

#![cfg(feature = "llama")]

use blake3::hash;
use moev_core::committee::LocalCommittee;
use moev_core::credit::HardwareClass;
use moev_core::merkle::MerkleTree;
use moev_core::model::Model;
use moev_core::platform::sim::SimClock;
use moev_core::receipt::{verify_chain_with_keys, Receipt};
use moev_ffi::llama::QwenModel;
use std::path::Path;

struct ChainRun {
    tokens: Vec<i32>,
    final_state_root: [u8; 32],
    encoded_chain: Vec<Vec<u8>>,
    elapsed_ms: u128,
}

fn run_chain(gguf: &Path, ngl: i32, prompt_tokens: &[i32]) -> ChainRun {
    let t0 = std::time::Instant::now();
    let mut m = QwenModel::load_with_gpu_layers(gguf, 512, ngl).expect("load model");
    for &t in prompt_tokens {
        m.step(t).expect("prefill step");
    }
    let hw = if ngl > 0 {
        HardwareClass::GpuT4
    } else {
        HardwareClass::Worker8GB
    };
    let committee =
        LocalCommittee::new_for_class(b"iter-57e-gpu-t4", 0x57E, 3, 0, SimClock::new(), hw)
            .expect("comite homogeneo k=3");
    let pks = committee.public_keys();
    let mut toks = Vec::with_capacity(8);
    let mut chain: Vec<Receipt> = Vec::with_capacity(8);
    let mut prev_hash = [0_u8; 32];
    let mut final_state_root = [0_u8; 32];

    for i in 0..8_u32 {
        let next = m.greedy_token();
        let next_i = i32::try_from(next).expect("token en i32");
        toks.push(next_i);
        m.step(next_i).expect("decode step");

        let in_root = MerkleTree::from_data(&next_i.to_le_bytes()).root();
        let out_root: [u8; 32] = hash(&m.canonical_state()).into();
        final_state_root = out_root;
        let stage = usize::try_from(i).unwrap_or(0) % pks.len();
        let mut r = Receipt::new(
            57,
            i,
            u16::try_from(stage).unwrap_or(0),
            prev_hash,
            in_root,
            out_root,
            1,
            0,
            0,
        );
        r.sign_with(&committee.stages[stage].key);
        prev_hash = hash(&r.encode()).into();
        chain.push(r);
    }
    let elapsed_ms = t0.elapsed().as_millis();

    verify_chain_with_keys(&chain, &pks).expect("cadena válida con verify_chain_with_keys");
    // Check negativo: alterar la firma del primer receipt rompe la cadena.
    let mut tampered = chain.clone();
    tampered[0].out_root[0] ^= 0xFF;
    assert!(verify_chain_with_keys(&tampered, &pks).is_err());

    let encoded_chain = chain.iter().map(|r| r.encode().to_vec()).collect();
    ChainRun {
        tokens: toks,
        final_state_root,
        encoded_chain,
        elapsed_ms,
    }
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

    let cpu = run_chain(&gguf, 0, &prompt_tokens);
    let gpu = run_chain(&gguf, ngl, &prompt_tokens);
    let exact_toks = cpu.tokens == gpu.tokens;
    let exact_root = cpu.final_state_root == gpu.final_state_root;
    let exact_chain = cpu.encoded_chain == gpu.encoded_chain;
    eprintln!(
        "MOEV_FFI_GPU_CHECK ngl={ngl} prompt_len={} cpu_ms={} gpu_ms={}",
        prompt_tokens.len(),
        cpu.elapsed_ms,
        gpu.elapsed_ms
    );
    eprintln!("CPU_TOKENS={:?}", cpu.tokens);
    eprintln!("GPU_TOKENS={:?}", gpu.tokens);
    eprintln!("EXACT_TOKENS={exact_toks}");
    eprintln!("EXACT_STATE_ROOT={exact_root}");
    eprintln!("EXACT_CHAIN={exact_chain}");
    assert_eq!(gpu.tokens.len(), 8);
    assert_eq!(gpu.encoded_chain.len(), 8);
}
