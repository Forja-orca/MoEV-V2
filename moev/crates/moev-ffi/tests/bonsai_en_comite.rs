//! T2 (iter-22) — **ISS-6: el bonsai EN el comité del motor**.
//!
//! Dos pruebas:
//! 1. `bonsai_ruta_ffi_proxy_bit_a_bit` — la RUTA FFI del bonsai verificada
//!    con el proxy `qwen2.5-0.5b-instruct-q2_k.gguf` cargado A TRAVÉS de
//!    `BonsaiModel` (el cable nuevo, pesos pequeños): master y nodo cargan,
//!    prefill chunked con receipts firmados por el comité, decode greedy y
//!    comparación BIT A BIT de receipts + estados canónicos. La ruta queda
//!    probada; solo los pesos del bonsai esperan hardware (B-4).
//! 2. `bonsai_9b_gate_standard` — el gate del modelo de PRODUCCIÓN
//!    (`ternary-bonsai-2-9b-q2_0.gguf`, ≥6 GB RAM): si el GGUF no está o la
//!    RAM no alcanza → **`BONSAI_FFI_SKIP (B-4)`** con el comando de
//!    desbloqueo; si hay hardware → comité completo bit a bit.
//!
//! Correr con:
//! ```text
//! cargo test -p moev-ffi --release --features bonsai --test bonsai_en_comite -- --nocapture
//! ```
//! `MOEV_GGUF` sobrescribe el proxy; `MOEV_BONSAI_GGUF` sobrescribe el GGUF
//! del bonsai. Sin GGUF NO se afirma nada (misma regla de `qwen_en_comite`).

#![cfg(feature = "bonsai")]

use blake3::hash;
use moev_core::committee::LocalCommittee;
use moev_core::merkle::MerkleTree;
use moev_core::model::Model;
use moev_core::receipt::{verify_chain_with_keys, Receipt};
use moev_ffi::bonsai::{BonsaiModel, BONSAI_GGUF_NAME, MIN_RAM_GB};
use std::path::PathBuf;

const SESSION_SEED: [u8; 16] = *b"t2-bonsai-comite";
/// 4 chunks × 8 tokens = 32 tokens de prefill (versión compacta del patrón
/// P1: la verificación bit a bit no depende de la longitud del stream).
const TOTAL_CHUNKS: u32 = 4;
const TOKENS_POR_CHUNK: usize = 8;
const PROMPT_TOKENS: usize = TOTAL_CHUNKS as usize * TOKENS_POR_CHUNK;
const N_DECODE: usize = 8;
const N_CTX: u32 = 256;

const SESSION_ID: u64 = {
    let mut b = [0_u8; 8];
    let mut i = 0;
    while i < 8 {
        b[i] = SESSION_SEED[i];
        i += 1;
    }
    u64::from_le_bytes(b)
};

fn proxy_gguf() -> PathBuf {
    std::env::var_os("MOEV_GGUF").map_or_else(
        || {
            let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
            manifest
                .parent()
                .and_then(|p| p.parent())
                .map_or_else(|| manifest.join("models"), |root| root.join("models"))
                .join("qwen2.5-0.5b-instruct-q2_k.gguf")
        },
        PathBuf::from,
    )
}

fn bonsai_gguf() -> PathBuf {
    std::env::var_os("MOEV_BONSAI_GGUF").map_or_else(
        || {
            let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
            manifest
                .parent()
                .and_then(|p| p.parent())
                .map_or_else(|| manifest.join("models"), |root| root.join("models"))
                .join(BONSAI_GGUF_NAME)
        },
        PathBuf::from,
    )
}

fn comite() -> LocalCommittee {
    LocalCommittee::new(
        &SESSION_SEED,
        0x7C0,
        3,
        0,
        moev_core::platform::sim::SimClock::new(),
    )
    .expect("comité k=3")
}

/// Salida de un lado del comité: (tokens de decode, receipts, estado canónico).
type SideOutput = Result<(Vec<i32>, Vec<Vec<u8>>, Vec<u8>), String>;

/// Prefill chunked + decode greedy sobre `model`, receipts firmados por la
/// etapa `seq % 3` (patrón del pipeline P1). MISMA función en ambos lados.
fn run_side(model: &mut BonsaiModel, committee: &LocalCommittee, tokens: &[i32]) -> SideOutput {
    if tokens.len() != PROMPT_TOKENS {
        return Err(format!(
            "stream de {PROMPT_TOKENS} esperado, llegó {}",
            tokens.len()
        ));
    }
    let mut receipts: Vec<Vec<u8>> = Vec::new();
    let mut prev = [0_u8; 32];
    for seq in 0..TOTAL_CHUNKS {
        let base = usize::try_from(seq).unwrap_or(0) * TOKENS_POR_CHUNK;
        let chunk = &tokens[base..base + TOKENS_POR_CHUNK];
        let mut payload: Vec<u8> = Vec::with_capacity(TOKENS_POR_CHUNK * 4);
        for t in chunk {
            payload.extend_from_slice(&t.to_le_bytes());
            model
                .step(*t)
                .map_err(|e| format!("prefill seq={seq}: {e}"))?;
        }
        if let Some(e) = model.take_error() {
            return Err(format!("prefill seq={seq}: error FFI diferido {e}"));
        }
        let in_root = MerkleTree::from_data(&payload).root();
        let out_root: [u8; 32] = hash(&model.canonical_state()).into();
        let idx = usize::try_from(seq).unwrap_or(0) % 3;
        let mut r = Receipt::new(
            SESSION_ID,
            seq,
            u16::try_from(idx).unwrap_or(0),
            prev,
            in_root,
            out_root,
            u8::try_from(TOKENS_POR_CHUNK).unwrap_or(u8::MAX),
            0,
            0,
        );
        r.sign_with(&committee.stages[idx].key);
        prev = hash(&r.encode()).into();
        receipts.push(r.encode().to_vec());
    }
    let mut out: Vec<i32> = Vec::with_capacity(N_DECODE);
    for i in 0..N_DECODE {
        let tok = model.greedy_token();
        let tok_i = i32::try_from(tok).map_err(|_| "token fuera de i32")?;
        let in_root = MerkleTree::from_data(&tok.to_le_bytes()).root();
        let out_root: [u8; 32] = hash(&model.canonical_state()).into();
        let idx = usize::try_from(TOTAL_CHUNKS + u32::try_from(i).unwrap_or(0)).unwrap_or(0) % 3;
        let mut r = Receipt::new(
            SESSION_ID,
            TOTAL_CHUNKS + u32::try_from(i).unwrap_or(0),
            u16::try_from(idx).unwrap_or(0),
            prev,
            in_root,
            out_root,
            1,
            0,
            0,
        );
        r.sign_with(&committee.stages[idx].key);
        prev = hash(&r.encode()).into();
        receipts.push(r.encode().to_vec());
        out.push(tok_i);
        if model.is_eog(tok_i) {
            break;
        }
        model
            .step(tok_i)
            .map_err(|e| format!("decode i={i}: {e}"))?;
        if let Some(e) = model.take_error() {
            return Err(format!("decode i={i}: error FFI diferido {e}"));
        }
    }
    let estado = model.canonical_state();
    Ok((out, receipts, estado))
}

/// La RUTA FFI del bonsai verificada con el proxy (cable nuevo, pesos
/// pequeños). Este test corre en el sandbox: es la prueba de que el wiring
/// compila, carga, ejecuta el comité y produce receipts bit a bit.
#[test]
fn bonsai_ruta_ffi_proxy_bit_a_bit() {
    let gguf = proxy_gguf();
    if !gguf.is_file() {
        eprintln!(
            "BONSAI_FFI_SKIP: falta el GGUF proxy ({}). Sin modelo NO se afirma nada.",
            gguf.display()
        );
        return;
    }
    let t0 = std::time::Instant::now();
    let mut master =
        BonsaiModel::load(&gguf, N_CTX).unwrap_or_else(|e| panic!("master no carga: {e}"));
    let mut nodo = BonsaiModel::load(&gguf, N_CTX).unwrap_or_else(|e| panic!("nodo no carga: {e}"));
    println!(
        "ISS6 paso=1 carga_via_BonsaiModel instancias=2 gguf={} ram_gb_disponible={:.1} (guard B-4: {:.1} GB para el 9B) ms={}",
        gguf.file_name().unwrap_or_default().to_string_lossy(),
        BonsaiModel::ram_available_gb(),
        MIN_RAM_GB,
        t0.elapsed().as_millis()
    );

    let texto = "El comité verifica cada activación del motor con receipts \
                 firmados antes de aceptar el resultado del nodo.";
    let tokens_m = master.tokenize(texto).expect("tokenize master");
    let tokens_n = nodo.tokenize(texto).expect("tokenize nodo");
    assert_eq!(tokens_m, tokens_n, "tokenización divergente");
    let mut tokens: Vec<i32> = Vec::with_capacity(PROMPT_TOKENS);
    let mut i = 0;
    while tokens.len() < PROMPT_TOKENS {
        tokens.push(tokens_m[i % tokens_m.len()]);
        i += 1;
    }
    println!(
        "ISS6 paso=2 tokenizacion prompt_tokens={} stream={} dominio_estado=moev-bonsai-state-v1",
        tokens_m.len(),
        tokens.len()
    );

    let committee = comite();
    let (out_m, rec_m, est_m) =
        run_side(&mut master, &committee, &tokens).unwrap_or_else(|e| panic!("master: {e}"));
    let (out_n, rec_n, est_n) =
        run_side(&mut nodo, &committee, &tokens).unwrap_or_else(|e| panic!("nodo: {e}"));

    assert_eq!(rec_m.len(), rec_n.len(), "nº de receipts difiere");
    for (i, (a, b)) in rec_m.iter().zip(rec_n.iter()).enumerate() {
        assert_eq!(a, b, "receipt {i} diverge (BIT_A_BIT_FAIL)");
    }
    assert_eq!(out_m, out_n, "tokens greedy divergentes");
    assert_eq!(est_m, est_n, "estado canónico diverge (dominio bonsai)");
    let decodificados: Vec<Receipt> = rec_m
        .iter()
        .map(|r| Receipt::decode(r).expect("decode"))
        .collect();
    verify_chain_with_keys(&decodificados, &committee.public_keys())
        .expect("firmas de etapa inválidas");
    println!(
        "ISS6 paso=3 comité_bit_a_bit receipts={}/{} idénticos=true estado_canónico=idéntico firmas=OK ms={}",
        rec_m.len(),
        rec_m.len(),
        t0.elapsed().as_millis()
    );
    println!(
        "BONSAI_FFI_TEST_PASS ruta_ffi=BonsaiModel proxy=qwen2.5-0.5b receipts_bit_a_bit=OK \
         dominio=moev-bonsai-state-v1 ms_total={}",
        t0.elapsed().as_millis()
    );
}

/// Gate del modelo de PRODUCCIÓN (9B): en el sandbox da BONSAI_FFI_SKIP
/// (B-4) con el comando exacto de desbloqueo; en hardware ≥6 GB RAM con el
/// GGUF descargado corre el comité completo bit a bit.
#[test]
fn bonsai_9b_gate_standard() {
    let gguf = bonsai_gguf();
    if !gguf.is_file() {
        println!(
            "BONSAI_FFI_SKIP modelo={} gguf={} causa=B-4 (GGUF no descargado: sin modelo NO se \
             afirma nada) desbloqueo=\"bash bootstrap.sh --model standard\" (portátil ≥{} GB \
             RAM; el pin upstream 7de1119… sirve el Q2_0; NO PTQ1_0/fork PrismML)",
            BONSAI_GGUF_NAME,
            gguf.display(),
            MIN_RAM_GB
        );
        return;
    }
    let ram = BonsaiModel::ram_available_gb();
    if ram < MIN_RAM_GB {
        println!(
            "BONSAI_FFI_SKIP modelo={} gguf={} causa=B-4 (RAM disponible {:.1} GB < {} GB) \
             desbloqueo=\"MOEV_BONSAI_GGUF={} cargo test -p moev-ffi --release --features bonsai \
             --test bonsai_en_comite -- --nocapture\" en un equipo ≥{} GB",
            BONSAI_GGUF_NAME,
            gguf.display(),
            ram,
            MIN_RAM_GB,
            gguf.display(),
            MIN_RAM_GB
        );
        return;
    }
    // Hardware real: comité completo con el bonsai-9B.
    let t0 = std::time::Instant::now();
    let mut master = BonsaiModel::load(&gguf, N_CTX)
        .unwrap_or_else(|e| panic!("bonsai master no carga {gguf:?}: {e}"));
    let mut nodo = BonsaiModel::load(&gguf, N_CTX)
        .unwrap_or_else(|e| panic!("bonsai nodo no carga {gguf:?}: {e}"));
    let texto = "Attestation del motor MoEV sobre el modelo de producción.";
    let tokens_m = master.tokenize(texto).expect("tokenize");
    let mut tokens: Vec<i32> = Vec::with_capacity(PROMPT_TOKENS);
    let mut i = 0;
    while tokens.len() < PROMPT_TOKENS {
        tokens.push(tokens_m[i % tokens_m.len()]);
        i += 1;
    }
    let committee = comite();
    let (out_m, rec_m, est_m) =
        run_side(&mut master, &committee, &tokens).unwrap_or_else(|e| panic!("master: {e}"));
    let (out_n, rec_n, est_n) =
        run_side(&mut nodo, &committee, &tokens).unwrap_or_else(|e| panic!("nodo: {e}"));
    assert_eq!(rec_m, rec_n, "receipts divergen");
    assert_eq!(out_m, out_n, "tokens divergen");
    assert_eq!(est_m, est_n, "estados divergen");
    println!(
        "BONSAI_FFI_STANDARD_PASS receipts_bit_a_bit={} ms_total={}",
        rec_m.len(),
        t0.elapsed().as_millis()
    );
}
