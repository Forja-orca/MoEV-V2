//! T1 (iter-19) — **Qwen real EN el comité**: la prueba de fuego.
//!
//! Arquitectura (la del comité, con pesos reales vía FFI llama.cpp pineado):
//! - **master**: carga `QwenModel` (`GGUF` `Q2_K` pineado de iter-14, sha
//!   `9ee36184…`) y genera la referencia: prefill chunked 8×8 con receipts
//!   firmados por las etapas del comité (stage = seq % 3, el mismo patrón
//!   del pipeline P1 de iter-14) + decode greedy.
//! - **nodo**: SEGUNDA instancia FFI independiente (carga + contexto + KV
//!   propios) que REPRODUCE el mismo stream y emite SUS receipts.
//! - La verificación exige igualdad BIT A BIT de (a) los tokens, (b) los
//!   bytes canónicos de cada receipt (`encode()` completo: cabeceras,
//!   raíces y firma ed25519 — determinista por diseño), y (c) el estado
//!   canónico del modelo (`canonical_state`, dominio `moev-qwen-state-v1`).
//!
//! Determinismo exigido (heredado de B2/iter-18): threads=1 dentro del
//! contexto `FFI`, greedy con `stable_argmax` (misma regla que `TinyMoE`),
//! `ts=0` canónico en los receipts (el reloj NO entra entre nodos — la
//! lección del `BIT_A_BIT_FAIL` inicial de iter-18), sin seed de muestreo
//! (greedy no muestrea).
//!
//! Correr con:
//! ```text
//! cargo test -p moev-ffi --release --features llama --test qwen_en_comite -- --nocapture
//! ```
//! `MOEV_GGUF` sobrescribe la ruta del GGUF (bootstrap P5 lo deja en
//! `models/`). El test se SALTA con mensaje explícito si falta el GGUF:
//! sin modelo real NO se afirma `INTEGRATION_OK`.

#![cfg(feature = "llama")]

use blake3::hash;
use moev_core::committee::LocalCommittee;
use moev_core::merkle::MerkleTree;
use moev_core::model::Model;
use moev_core::receipt::{verify_chain, verify_chain_with_keys, Receipt};
use moev_ffi::llama::QwenModel;
use std::path::PathBuf;

/// Sesión de prueba (misma convención del pipeline P1).
const SESSION_SEED: [u8; 16] = *b"t1-qwen-comite19";
/// 8 chunks × 8 tokens = 64 tokens de prefill (el patrón del pipeline).
const TOTAL_CHUNKS: u32 = 8;
const TOKENS_POR_CHUNK: usize = 8;
const PROMPT_TOKENS: usize = TOTAL_CHUNKS as usize * TOKENS_POR_CHUNK;
/// Tokens greedy de decode tras el prefill.
const N_DECODE: usize = 16;
/// Contexto FFI pequeño: la prueba consume ≤ 100 posiciones.
const N_CTX: u32 = 512;

fn gguf_path() -> PathBuf {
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

/// id de sesión canónico (u64 LE de los primeros 8 bytes de la semilla —
/// Receipt::new espera u64; bucle const: slicing no es const-stable).
const SESSION_ID: u64 = {
    let mut b = [0_u8; 8];
    let mut i = 0;
    while i < 8 {
        b[i] = SESSION_SEED[i];
        i += 1;
    }
    u64::from_le_bytes(b)
};

/// Receipt canónico de prefill de un chunk: in_root = Merkle del payload LE,
/// out_root = hash del estado canónico tras el chunk, firmado por la etapa
/// `seq % 3` (patrón del pipeline P1). `ts=0`: el reloj no entra entre nodos.
fn receipt_prefill(
    committee: &LocalCommittee,
    seq: u32,
    prev: [u8; 32],
    payload: &[u8],
    state_bytes: &[u8],
) -> Receipt {
    let in_root = MerkleTree::from_data(payload).root();
    let out_root: [u8; 32] = hash(state_bytes).into();
    let idx = usize::try_from(seq).unwrap_or(0) % 3;
    let mut receipt = Receipt::new(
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
    receipt.sign_with(&committee.stages[idx].key);
    receipt
}

/// Ejecuta el prefill chunked + decode greedy sobre `model` y devuelve
/// (tokens de salida, receipts, bytes de estado canónico por chunk). El
/// NODO corre esta MISMA función sobre SU instancia: si el motor es
/// determinista, la salida es idéntica bit a bit.
fn run_side(
    model: &mut QwenModel,
    committee: &LocalCommittee,
    tokens: &[i32],
) -> Result<(Vec<i32>, Vec<Vec<u8>>), String> {
    if tokens.len() != PROMPT_TOKENS {
        return Err(format!(
            "stream de {PROMPT_TOKENS} tokens esperado, llegó {}",
            tokens.len()
        ));
    }
    let mut receipts: Vec<Vec<u8>> = Vec::new();
    let mut prev = [0_u8; 32];
    // (3) PREFILL chunked: 8 chunks × 8 tokens, un step FFI por token.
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
        let receipt = receipt_prefill(committee, seq, prev, &payload, &model.canonical_state());
        prev = hash(&receipt.encode()).into();
        receipts.push(receipt.encode().to_vec());
    }
    // (5) DECODE greedy: el token sale del argmax ESTABLE de los logits
    // actuales; EOS corta (igual que llama-server — misma regla en ambos).
    let mut out: Vec<i32> = Vec::with_capacity(N_DECODE);
    for i in 0..N_DECODE {
        let tok = model.greedy_token();
        let tok_i = i32::try_from(tok).map_err(|_| "token fuera de i32")?;
        let receipt = {
            let in_root = MerkleTree::from_data(&tok.to_le_bytes()).root();
            let out_root: [u8; 32] = hash(&model.canonical_state()).into();
            let idx =
                usize::try_from(TOTAL_CHUNKS + u32::try_from(i).unwrap_or(0)).unwrap_or(0) % 3;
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
            r
        };
        prev = hash(&receipt.encode()).into();
        receipts.push(receipt.encode().to_vec());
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
    Ok((out, receipts))
}

#[test]
fn qwen_real_bit_a_bit_en_comite() {
    let gguf = gguf_path();
    if !gguf.is_file() {
        eprintln!(
            "SKIP qwen_en_comite: falta el GGUF ({}). Sin modelo real NO se \
             afirma INTEGRATION_OK.",
            gguf.display()
        );
        return;
    }
    let t0 = std::time::Instant::now();
    // ── paso 1: carga REAL ×2 (dos nodos independientes del comité) ───────
    let mut master =
        QwenModel::load(&gguf, N_CTX).unwrap_or_else(|e| panic!("master no carga {gguf:?}: {e}"));
    let mut nodo =
        QwenModel::load(&gguf, N_CTX).unwrap_or_else(|e| panic!("nodo no carga {gguf:?}: {e}"));
    println!(
        "T1 paso=1 carga_real instancias=2 gguf={} n_ctx={N_CTX} n_vocab={}/{} carga_ms={}",
        gguf.file_name().unwrap_or_default().to_string_lossy(),
        master.vocab_len(),
        nodo.vocab_len(),
        t0.elapsed().as_millis()
    );

    // ── paso 2: tokenización bit a bit (misma lib, mismo GGUF) ────────────
    let texto = "Una red MoE de validación reparte un modelo de expertos entre \
                 nodos donantes y verifica cada activación con receipts \
                 firmados antes de aceptar el resultado final.";
    let tokens_master = master.tokenize(texto).expect("tokenize master");
    let tokens_nodo = nodo.tokenize(texto).expect("tokenize nodo");
    assert_eq!(
        tokens_master, tokens_nodo,
        "tokenización divergente entre instancias"
    );
    // stream canónico de EXACTAMENTE 64 tokens: ciclo del prompt tokenizado
    // (determinista en ambas instancias; documentado como convención T1)
    let mut tokens: Vec<i32> = Vec::with_capacity(PROMPT_TOKENS);
    let mut i = 0;
    while tokens.len() < PROMPT_TOKENS {
        tokens.push(tokens_master[i % tokens_master.len()]);
        i += 1;
    }
    println!(
        "T1 paso=2 tokenizacion_bit_a_bit prompt_tokens={} stream={} idéntico=true",
        tokens_master.len(),
        tokens.len()
    );

    let committee = LocalCommittee::new(
        &SESSION_SEED,
        0x7C0,
        3,
        0,
        moev_core::platform::sim::SimClock::new(),
    )
    .expect("comité k=3");

    // ── pasos 3-4: prefill chunked (master) y reproducción (nodo) ─────────
    let (out_m, receipts_m) =
        run_side(&mut master, &committee, &tokens).unwrap_or_else(|e| panic!("master falló: {e}"));
    let (out_n, receipts_n) =
        run_side(&mut nodo, &committee, &tokens).unwrap_or_else(|e| panic!("nodo falló: {e}"));
    println!(
        "T1 paso=3 prefill_chunked chunks={TOTAL_CHUNKS} tokens={PROMPT_TOKENS} receipts={} firma_comité=true ms={}",
        receipts_m.len(),
        t0.elapsed().as_millis()
    );

    // comparación BIT A BIT de los receipts (encode() completo: cabeceras,
    // raíces y firma ed25519 determinista de la MISMA clave de etapa)
    let divergencia = receipts_m
        .iter()
        .zip(receipts_n.iter())
        .position(|(a, b)| a != b);
    if let Some(i) = divergencia {
        let (a, b) = (&receipts_m[i], &receipts_n[i]);
        let byte = a
            .iter()
            .zip(b.iter())
            .position(|(x, y)| x != y)
            .unwrap_or(0);
        let err_m = master.take_error();
        let err_n = nodo.take_error();
        eprintln!(
            "BIT_A_BIT_FAIL: receipt {i} diverge en el byte {byte} \
             (master {:02x} vs nodo {:02x}); err_m={err_m:?} err_n={err_n:?}",
            a[byte], b[byte]
        );
        panic!("BIT_A_BIT_FAIL en receipt {i} (byte {byte})");
    }
    assert_eq!(receipts_m.len(), receipts_n.len(), "nº de receipts difiere");
    println!(
        "T1 paso=4 nodo_reproduce receipts_bit_a_bit={} idénticos=true bytes_totales={}",
        receipts_n.len(),
        receipts_n.iter().map(|r| r.len()).sum::<usize>()
    );

    // ── paso 5: decode greedy bit a bit ───────────────────────────────────
    assert_eq!(
        out_m, out_n,
        "tokens greedy divergentes entre master y nodo"
    );
    println!(
        "T1 paso=5 decode_greedy tokens={} eos={} bit_a_bit=true",
        out_m.len(),
        out_m.len() < N_DECODE
    );

    // ── paso 6: cadenas verificadas (estructura + firmas) en AMBOS lados ──
    let decoded_m: Vec<Receipt> = receipts_m
        .iter()
        .map(|r| Receipt::decode(r).expect("decode receipt master"))
        .collect();
    let decoded_n: Vec<Receipt> = receipts_n
        .iter()
        .map(|r| Receipt::decode(r).expect("decode receipt nodo"))
        .collect();
    verify_chain(&decoded_m).expect("cadena master");
    verify_chain(&decoded_n).expect("cadena nodo");
    verify_chain_with_keys(&decoded_m, &committee.public_keys()).expect("firmas master por etapa");
    verify_chain_with_keys(&decoded_n, &committee.public_keys()).expect("firmas nodo por etapa");
    println!(
        "T1 paso=6 cadenas_verificadas estructura=OK firmas_etapa=OK lados=2 \
         receipt_ref={} ms_total={}",
        hex(&receipts_m[0]),
        t0.elapsed().as_millis()
    );

    // Digest CROSS-ARCH (T3 iter-22): blake3 sobre la concatenación de TODOS
    // los receipts del lado master — una sola línea comparable bit a bit
    // entre x86_64 nativo y aarch64 bajo QEMU (B-5). Determinista: los
    // receipts son canónicos (ADR-014: reloj lógico + firma ed25519 fija).
    let mut digest = blake3::Hasher::new();
    for r in &receipts_m {
        digest.update(r);
    }
    println!(
        "CROSS_DIGEST receipts={} bytes={} digest={}",
        receipts_m.len(),
        receipts_m.iter().map(|r| r.len()).sum::<usize>(),
        digest.finalize()
    );

    println!(
        "INTEGRATION_OK qwen=real pasos=6 cargas=2 tokenizacion=OK prefill=OK \
         nodo_reproduce=OK decode_greedy=OK cadenas=OK BIT_A_BIT_PASS \
         receipt_master={} ms_total={}",
        hex(&receipts_m[TOTAL_CHUNKS as usize]),
        t0.elapsed().as_millis()
    );
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::new(), |acc, b| format!("{acc}{b:02x}"))
}
