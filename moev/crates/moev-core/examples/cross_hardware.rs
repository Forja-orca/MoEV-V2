//! T1 iter-21 — determinismo cross-hardware de la capa `moev-core`, CON
//! BISECCIÓN por capas: imprime checkpoints intermedios para localizar el
//! PRIMER punto de divergencia entre `x86_64` y `aarch64` (QEMU user).
//!
//! CKPT en orden: pesos (RNG) → estado tras 1 `apply_token` → salida de la
//! capa 0 → logits crudos + argmax → trayectoria de rondas → receipts.
//! El primer CKPT que difiera entre ISAs delata la capa culpable.

// R-16: el cast i8→u8 es reinterpretación de bits (offset Int8, ADR-014 —
// mismo bytes en toda ISA); la telemetría hex no entra en receipts.
#![allow(clippy::cast_sign_loss, clippy::format_push_string)]

use moev_core::committee::LocalCommittee;
use moev_core::int8::{quantize_one, stable_argmax};
use moev_core::model::{ModelConfig, TinyModel};
use moev_core::platform::sim::SimClock;
use moev_core::verify::SpeculativeSession;

fn q8(state: &[f32], scale: f32) -> Vec<u8> {
    state
        .iter()
        .map(|v| quantize_one(*v, scale) as u8)
        .collect()
}

fn le_bytes(state: &[f32]) -> Vec<u8> {
    state.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn hex(b: &[u8]) -> String {
    b.iter()
        .fold(String::with_capacity(b.len() * 2), |mut acc, x| {
            use std::fmt::Write as _;
            let _ = write!(acc, "{x:02x}");
            acc
        })
}

fn main() {
    println!("VER=adr014-muladd-ckpt2");
    let seed = *blake3::hash(b"moev-cross-hw-iter21").as_bytes();
    let h = *blake3::hash(b"moev-cross-hw-iter21-sid").as_bytes();
    let sid = u128::from_le_bytes(h[..16].try_into().expect("16 bytes"));

    let model = TinyModel::from_seed(&seed, ModelConfig::tiny(), None);
    let scale = model.config.scale;
    println!(
        "CKPT weights0={}",
        blake3::hash(&le_bytes(&model.weights[0][0]))
    );
    println!("CKPT emb0={}", blake3::hash(&le_bytes(&model.embedding[0])));

    let ini = vec![0.5_f32; model.config.d_model];
    let st1 = model.apply_token(&ini, 3);
    println!("CKPT apply_token={}", blake3::hash(&q8(&st1, scale)));
    let l0 = model.layer_forward(0, &ini);
    println!("CKPT layer0={}", blake3::hash(&q8(&l0, scale)));
    let logits = model.forward_logits(&ini);
    println!("CKPT logits_raw={}", blake3::hash(&le_bytes(&logits)));
    println!("CKPT argmax={}", stable_argmax(&logits));

    let committee = LocalCommittee::new(&seed, sid, 2, 0, SimClock::new()).expect("comité");
    let draft = TinyModel::from_seed(&seed, ModelConfig::tiny(), Some(6));
    let mut session = SpeculativeSession::new(sid, committee, draft, 4, 3);
    session.run_until(8).expect("sesión determinista");
    for r in session.rounds() {
        println!("ROUND accepted={} proposed={}", r.accepted, r.proposed);
    }
    let chain: Vec<_> = session
        .rounds()
        .iter()
        .flat_map(|r| r.receipts.iter().cloned())
        .collect();
    for (i, r) in chain.iter().enumerate() {
        println!("RECEIPT {i:03}");
        println!("  in_root={}", hex(&r.in_root));
        println!("  out_root={}", hex(&r.out_root));
        println!("  prev={}", hex(&r.prev_hash));
        println!(
            "  ts={} cu={} fee={} slots={} drafts={}",
            r.ts, r.cu_used, r.fee, r.slots, r.drafts
        );
        println!("  body={}", blake3::hash(&r.body_bytes()));
        println!("  sig={}", hex(&r.sig.to_bytes()));
        println!("  encode={}", blake3::hash(&r.encode()));
    }
    println!(
        "CROSS_HW_TOTAL={} ARQ={}",
        chain.len(),
        std::env::consts::ARCH
    );
}
