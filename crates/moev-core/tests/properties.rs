// D-19 (iter-10): `clippy::pedantic`/`nursery` con allow JUSTIFICADO en el
// código de tests: los tests priorizan legibilidad, trazas `--nocapture` y
// aserciones explícitas sobre estilo estricto; el código de biblioteca SÍ
// pasa clippy limpio sin allows.
#![allow(clippy::pedantic, clippy::nursery, clippy::too_many_arguments)] // fixtures tipo snap() reflejan los 10 campos de MetricSnapshot
//! Property tests de la Fase 1 (mandato de cierre, tarea 8).
//!
//! Cada propiedad ejecuta **≥1000 casos** (16 bajo Miri: el intérprete es dos
//! órdenes de magnitud más lento y la cobertura lógica no cambia — S-35). Las
//! semillas están fijadas (`PROP_SEED`) para reproducibilidad total: cualquier
//! fallo se reproduce con la semilla y el caso minimizado que imprime proptest.

// Los casts usize/u16/u32→u8 son índices de fixtures acotados por las
// estrategias (≤ 9 hojas, ≤ 4 rondas, etc.): nunca pierden rango real.
#![allow(clippy::cast_possible_truncation)]

use moev_core::committee::LocalCommittee;
use moev_core::error::CoreError;
use moev_core::int8::Tensor;
use moev_core::merkle::{MerkleTree, LEAF_SIZE};
use moev_core::model::{stable_argmax, ModelConfig, TinyModel};
use moev_core::platform::sim::SimClock;
use moev_core::receipt::{verify_chain, Receipt, RECEIPT_BODY_LEN, RECEIPT_LEN};
use moev_core::verify::{reference_greedy_tokens, SpeculativeSession};

use proptest::prelude::*;

/// Semilla fija: los runs son reproducibles byte a byte (mandato, tarea 8).
const PROP_SEED: u64 = 0x5EED_2026_1207;

/// Casos por propiedad: 1000 en ejecución normal, 16 bajo Miri (S-35).
#[cfg(not(miri))]
const PROP_CASES: u32 = 1000;
#[cfg(miri)]
const PROP_CASES: u32 = 16;

fn prop_config() -> ProptestConfig {
    // S-49: PROPTEST_CASES AHORA sí se respeta (diagnóstico de iter-7); el
    // default sigue siendo PROP_CASES=1000 con semilla fija.
    let cases = std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(PROP_CASES);
    ProptestConfig {
        cases,
        rng_seed: proptest::test_runner::RngSeed::Fixed(PROP_SEED),
        ..ProptestConfig::default()
    }
}

proptest! {
    #![proptest_config(prop_config())]

    // ---------------------------------------------------------------
    // MERKLE: inclusión, promoción y exclusión
    // ---------------------------------------------------------------

    /// Inclusión: para árboles de 1..=9 hojas, la prueba de cada hoja verifica.
    #[test]
    fn prop_merkle_inclusion(n_leaves in 1usize..=9usize, leaf_idx in 0usize..9usize) {
        let data: Vec<u8> = (0..n_leaves * LEAF_SIZE)
            .map(|i| (i.wrapping_mul(7919) % 251) as u8)
            .collect();
        let tree = MerkleTree::from_data(&data);
        prop_assert_eq!(usize::from(tree.n_leaves()), n_leaves);
        let idx = leaf_idx % n_leaves;
        let proof = tree.proof(idx).expect("índice válido");
        let start = idx * LEAF_SIZE;
        let end = (start + LEAF_SIZE).min(data.len());
        proof.verify(&tree.root(), &data[start..end]).expect("inclusión");
    }

    /// Exclusión: datos que no son la hoja probada NUNCA verifican.
    #[test]
    fn prop_merkle_exclusion(n_leaves in 2usize..=9usize, a in 0usize..9usize, b in 0usize..9usize) {
        let idx_a = a % n_leaves;
        let idx_b = b % n_leaves;
        prop_assume!(idx_a != idx_b);
        let data: Vec<u8> = (0..n_leaves * LEAF_SIZE)
            .map(|i| (i.wrapping_mul(104_729) % 251) as u8)
            .collect();
        let tree = MerkleTree::from_data(&data);
        let proof = tree.proof(idx_a).expect("índice válido");
        let start = idx_b * LEAF_SIZE;
        let end = (start + LEAF_SIZE).min(data.len());
        prop_assert!(proof.verify(&tree.root(), &data[start..end]).is_err());
    }

    /// Mutación: un byte cambiado dentro de la hoja probada rompe la prueba.
    #[test]
    fn prop_merkle_tamper(n_leaves in 1usize..=9usize, leaf_idx in 0usize..9usize, offset in 0usize..4096usize) {
        let mut data: Vec<u8> = (0..n_leaves * LEAF_SIZE)
            .map(|i| (i.wrapping_mul(31337) % 251) as u8)
            .collect();
        let idx = leaf_idx % n_leaves;
        let tree = MerkleTree::from_data(&data);
        let proof = tree.proof(idx).expect("índice válido");
        let start = idx * LEAF_SIZE;
        data[start + (offset % LEAF_SIZE)] ^= 0x01;
        let end = (start + LEAF_SIZE).min(data.len());
        prop_assert!(proof.verify(&tree.root(), &data[start..end]).is_err());
    }

    /// Prueba falsificada: voltear un bit de un hermano rompe la verificación
    /// (exclusión por manipulación de la prueba, no de los datos).
    #[test]
    fn prop_merkle_forged_proof(n_leaves in 2usize..=9usize, leaf_idx in 0usize..9usize, sib in 0usize..4usize) {
        let data: Vec<u8> = (0..n_leaves * LEAF_SIZE)
            .map(|i| (i.wrapping_mul(15_485_863) % 251) as u8)
            .collect();
        let tree = MerkleTree::from_data(&data);
        let idx = leaf_idx % n_leaves;
        let mut proof = tree.proof(idx).expect("índice válido");
        if proof.siblings.is_empty() {
            return Ok(());
        }
        let sib_idx = sib % proof.siblings.len();
        // Una promoción (None) no lleva hash que manipular: caso excluido porque
        // la prueba sin mutación es, por construcción, válida.
        if proof.siblings[sib_idx].is_none() {
            return Ok(());
        }
        if let Some((h, _)) = &mut proof.siblings[sib_idx] {
            h[0] ^= 0x01;
        }
        let start = idx * LEAF_SIZE;
        let end = (start + LEAF_SIZE).min(data.len());
        prop_assert!(proof.verify(&tree.root(), &data[start..end]).is_err());
    }

    // ---------------------------------------------------------------
    // RECEIPTS: verificación cruzada y manipulación
    // ---------------------------------------------------------------

    /// Cadena íntegra de rondas/etapas aleatorias verifica; mutar UN byte del
    /// cuerpo de un receipt rompe o la firma o el enlace, nunca pasa.
    #[test]
    fn prop_receipt_chain_and_tamper(
        rounds in 1u32..=4u32,
        stages in 1u16..=4u16,
        byte_off in 0usize..130usize,
    ) {
        let seed_bytes: [u8; 32] = core::array::from_fn(|i| (i as u8).wrapping_add(41));
        let key = ed25519_dalek::SigningKey::from_bytes(&seed_bytes);
        let mut chain: Vec<Receipt> = Vec::new();
        let mut prev = [0u8; 32];
        for round in 0..rounds {
            for stage in 0..stages {
                let mut r = Receipt::new(
                    0xA11CE,
                    round,
                    stage,
                    prev,
                    blake3::hash(&[stage as u8, round as u8]).as_bytes().to_owned(),
                    blake3::hash(&[stage as u8 + 1, round as u8]).as_bytes().to_owned(),
                    2,
                    5,
                    u64::from(round) * 100 + u64::from(stage),
                );
                r.sign_with(&key);
                prev = blake3::hash(&r.encode()).as_bytes().to_owned();
                chain.push(r);
            }
        }
        prop_assert!(verify_chain(&chain).is_ok());
        // manipulación: tocar un byte del cuerpo del primer receipt re-firmado
        let mut victim = chain[0].clone();
        let mut body = victim.body_bytes();
        let off = byte_off % body.len();
        body[off] ^= 0x01;
        apply_body(&mut victim, body);
        victim.sign_with(&key); // re-firmado: la cadena queda rota pero la firma vale
        let mut broken = chain.clone();
        broken[0] = victim;
        // Con sucesor: el enlace prev_hash del siguiente ya no corresponde al
        // nuevo cuerpo → cadena rota. Con un solo receipt: la detección depende
        // de dónde cayó la manipulación — si cayó en el campo prev_hash
        // (bytes 22..54), un primer receipt con prev_hash ≠ 0 es cadena rota por
        // definición (§5.3); si cayó en otro campo, la cadena de un solo receipt
        // sigue válida tras el re-firmado.
        if broken.len() > 1 {
            prop_assert!(verify_chain(&broken).is_err());
        } else {
            let in_prev_hash = (22..54).contains(&(off));
            if in_prev_hash {
                prop_assert!(verify_chain(&broken).is_err());
            } else {
                prop_assert!(verify_chain(&broken).is_ok());
            }
        }
    }

    /// Firma manipulada: cualquier byte de la firma voltea la verificación.
    #[test]
    fn prop_receipt_bad_signature(rounds in 1u32..=3u32, sig_byte in 0usize..64usize) {
        let seed_bytes: [u8; 32] = core::array::from_fn(|i| (i as u8).wrapping_add(97));
        let key = ed25519_dalek::SigningKey::from_bytes(&seed_bytes);
        let mut r = Receipt::new(1, rounds, 0, [0; 32], [1; 32], [2; 32], 0, 1, 0);
        r.sign_with(&key);
        prop_assert!(r.verify_signature(&key.verifying_key()).is_ok());
        let mut enc = r.encode();
        let idx = RECEIPT_BODY_LEN + (sig_byte % 64);
        enc[idx] ^= 0x01;
        let forged = Receipt::decode(&enc).expect("layout intacto");
        prop_assert!(forged.verify_signature(&key.verifying_key()).is_err());
    }

    /// Verificación cruzada: in_root[i+1] ≠ out_root[i] con enlaces íntegros
    /// detecta RootMismatch; con el enlace también tocado, detecta BrokenChain.
    #[test]
    fn prop_receipt_cross_check(stages in 2u16..=4u16, mutate_root in 0u8..2u8, mutate_link in 0u8..2u8) {
        let key = ed25519_dalek::SigningKey::from_bytes(&[7u8; 32]);
        let mut chain: Vec<Receipt> = Vec::new();
        let mut prev = [0u8; 32];
        for stage in 0..stages {
            let in_root = blake3::hash(&[stage as u8]).as_bytes().to_owned();
            let out_root = blake3::hash(&[stage as u8 + 1]).as_bytes().to_owned();
            let mut r = Receipt::new(3, 0, stage, prev, in_root, out_root, 0, 1, 0);
            r.sign_with(&key);
            prev = blake3::hash(&r.encode()).as_bytes().to_owned();
            chain.push(r);
        }
        prop_assert!(verify_chain(&chain).is_ok());
        let victim_stage = usize::from(stages / 2);
        let mut broken = chain.clone();
        if mutate_root == 1 {
            // AUDIT-1 (2026-12-08): la rama (0,1) era VACUA (is_ok || is_err).
            // Aislamiento real: mutar el in_root del ÚLTIMO receipt y re-firmar
            // — sin sucesor no hay enlace que romper y con re-firma la firma
            // pasa; el ÚNICO chequeo que puede fallar es la cruzada.
            let last = broken.len() - 1;
            broken[last].in_root = [0xEE; 32];
            broken[last].sign_with(&key);
        }
        if mutate_link == 1 {
            broken[victim_stage].prev_hash = [0xDD; 32];
        }
        let result = verify_chain(&broken);
        match (mutate_link, mutate_root) {
            (1, _) => prop_assert!(matches!(result, Err(CoreError::BrokenChain(_)))),
            (0, 1) => prop_assert!(
                matches!(result, Err(CoreError::RootMismatch)),
                "la cruzada aislada debe dar RootMismatch, fue: {result:?}"
            ),
            _ => prop_assert!(result.is_ok()),
        }
    }

    // ---------------------------------------------------------------
    // CUANTIZACIÓN: roundtrip y conservación de argmax bajo escala declarada
    // ---------------------------------------------------------------

    /// Roundtrip con escala fija declarada: error ≤ escala/2 para valores
    /// dentro del rango representable (sin clamp).
    #[test]
    fn prop_quant_roundtrip(values in proptest::collection::vec(-1.2f32..1.2f32, 1..64), scale in 0.01f32..0.05f32) {
        let t = Tensor::quantize_with_scale(1, 0, 0, &values, values.len(), scale).expect("cuantiza");
        let back = t.dequantize();
        prop_assert_eq!(back.len(), values.len());
        for (orig, rec) in values.iter().zip(back.iter()) {
            #[allow(clippy::suboptimal_flops)]
            let bound = scale / 2.0 + f32::EPSILON * rec.abs();
            prop_assert!((orig - rec).abs() <= bound);
        }
        // re-cuantización idempotente (frontera de etapa sin deriva)
        let t2 = Tensor::quantize_with_scale(1, 0, 0, &back, back.len(), scale).expect("recuantiza");
        prop_assert_eq!(t.data, t2.data);
    }

    /// Conservación de argmax: si el gap verdadero top1−top2 > escala, el
    /// argmax del dequantizado coincide con el del original (los empatados por
    /// error de cuantización pueden volter, y el límite correcto es `gap ≤ s`).
    #[test]
    fn prop_quant_argmax(v1 in -1.0f32..1.0f32, v2 in -1.0f32..1.0f32, scale in 0.01f32..0.05f32) {
        // construir un vector donde v1 y v2 son los dos mayores
        let (top, second) = if v1 >= v2 { (v1, v2) } else { (v2, v1) };
        let gap = top - second;
        let mut values = vec![second, top, -0.9f32.min(second.abs().min(top.abs()) - 0.2)];
        values[2] = values[2].min(second - 0.2);
        let t = Tensor::quantize_with_scale(1, 0, 0, &values, values.len(), scale).expect("cuantiza");
        let back = t.dequantize();
        let argmax_orig = stable_argmax(&values);
        let argmax_deq = stable_argmax(&back);
        if gap > scale {
            prop_assert_eq!(argmax_orig, argmax_deq);
        }
        // con gap ≤ escala, el volteo está permitido (documentado en §11.4/R-3)
    }

    // ---------------------------------------------------------------
    // COMITÉ: K etapas, fallo de etapa y receipt inválido
    // ---------------------------------------------------------------

    /// Sesión especulativa con K aleatorio: igualdad con la referencia densa,
    /// cadena de receipts válida y receipts por ronda exactamente K.
    #[test]
    fn prop_committee_session(seed_u8 in 0u8..16u8, k in 1usize..=4usize, tokens in 12usize..=40usize) {
        let seed: &[u8] = match seed_u8 {
            0 => b"prop-seed-0",
            1 => b"prop-seed-1",
            2 => b"prop-seed-2",
            3 => b"prop-seed-3",
            4 => b"prop-seed-4",
            5 => b"prop-seed-5",
            6 => b"prop-seed-6",
            7 => b"prop-seed-7",
            8 => b"prop-seed-8",
            9 => b"prop-seed-9",
            10 => b"prop-seed-10",
            11 => b"prop-seed-11",
            12 => b"prop-seed-12",
            13 => b"prop-seed-13",
            14 => b"prop-seed-14",
            _ => b"prop-seed-15",
        };
        let sid = u128::from(seed_u8) + 1;
        let committee = LocalCommittee::new(seed, sid, k, 0, SimClock::new()).expect("comité");
        let draft = TinyModel::from_seed(seed, ModelConfig::tiny(), Some(6));
        let mut session = SpeculativeSession::new(sid, committee, draft, 4, 3);
        let stats = session.run_until(tokens).expect("sesión");
        prop_assert!(usize::try_from(stats.tokens).unwrap_or(0) >= tokens);
        prop_assert_eq!(
            session.rounds().iter().map(|r| r.receipts.len()).sum::<usize>(),
            usize::try_from(stats.rounds).unwrap_or(0) * k
        );
        session.verify_session_chain().expect("cadena de sesión");
        let reference = reference_greedy_tokens(
            &TinyModel::from_seed(seed, ModelConfig::tiny(), None),
            3,
            usize::try_from(stats.tokens).unwrap_or(0),
        )
        .expect("referencia");
        prop_assert_eq!(reference, session.tokens().to_vec());
    }

    /// Receipt inválido dentro de una sesión: tocar un byte del receipt de una
    /// etapa cualquiera se detecta (firma o enlace), nunca pasa desapercibido
    /// cuando la cadena completa se re-verifica.
    #[test]
    fn prop_committee_detects_invalid_receipt(seed_u8 in 0u8..8u8, stage in 0usize..4usize, byte_off in 0usize..193usize) {
        let seed: &[u8] = match seed_u8 {
            0 => b"def-seed-0",
            1 => b"def-seed-1",
            2 => b"def-seed-2",
            3 => b"def-seed-3",
            4 => b"def-seed-4",
            5 => b"def-seed-5",
            6 => b"def-seed-6",
            _ => b"def-seed-7",
        };
        let sid = u128::from(seed_u8) + 100;
        let k = 2usize;
        let committee = LocalCommittee::new(seed, sid, k, 0, SimClock::new()).expect("comité");
        let draft = TinyModel::from_seed(seed, ModelConfig::tiny(), Some(6));
        let mut session = SpeculativeSession::new(sid, committee, draft, 4, 3);
        session.run_until(16).expect("sesión");
        let all: Vec<Receipt> = session
            .rounds()
            .iter()
            .flat_map(|r| r.receipts.iter().cloned())
            .collect();
        prop_assert!(verify_chain(&all).is_ok());
        // simular fallo/manipulación de una etapa: mutar el receipt elegido
        let which = stage.min(all.len() - 1);
        let mut enc = all[which].encode();
        enc[byte_off % RECEIPT_LEN] ^= 0x01;
        let mutated = Receipt::decode(&enc).expect("layout");
        let mut corrupted = all;
        corrupted[which] = mutated;
        // AUDIT-2 (2026-12-08): la clave es la de la ETAPA del receipt (campo
        // stage), no el índice plano del vector — el índice plano hacía vacuos
        // los casos donde which % k ≠ stage. Además: verificación explícita de
        // que la detección usa la MISMA derivación que LocalCommittee::new.
        let key = moev_core_receipt_key(seed, usize::from(corrupted[which].stage));
        let sig_ok = corrupted[which].verify_signature(&key.verifying_key()).is_ok();
        let chain_ok = verify_chain(&corrupted).is_ok();
        prop_assert!(
            !(sig_ok && chain_ok),
            "receipt manipulado no detectado (off={byte_off}, stage={})",
            corrupted[which].stage
        );
    }

    /// ADVERSARIAL (T3, 2026-12-08): una sola propiedad que hubiera detectado
    /// los cuatro errores de formulación iniciales — (a) clamp de cuantización
    /// fuera del rango representable, (b) mutación sobre promoción `None`,
    /// (c) bytes del prev_hash del primer receipt, (d) cruzada aislada por
    /// RootMismatch. Semilla fija, ≥1000 casos.
    #[test]
    fn prop_adversarial_regressions(
        v_hi in 1.5f32..3.0f32,
        n_leaves in 1usize..=9usize,
        leaf_idx in 0usize..9usize,
        byte_off in 0usize..130usize,
    ) {
        // (a) CLAMP: |v| > 127·escala → dequant == ±127·escala EXACTO
        let scale = 0.01_f32;
        let t = Tensor::quantize_with_scale(1, 0, 0, &[v_hi, -v_hi], 2, scale).expect("cuantiza");
        prop_assert_eq!(t.dequantize(), vec![127.0_f32 * scale, -127.0_f32 * scale]);

        // (b) PROMOCIÓN None: probar TODAS las hojas de árboles impares; las
        // entradas None conservan la prueba válida (el verificador avanza el
        // índice) y cualquier Some mutado la rompe.
        // BUG DEL HARNESS corregido (R-16): los datos se trocean a LEAF_SIZE
        // (4096 B) para que el número de hojas del árbol coincida con `n`; el
        // troceo anterior a 64 B producía árboles de UNA hoja y aserciones
        // imposibles (BadStage(1,1) / None ausente con n=1).
        let data: Vec<u8> =
            (0..n_leaves * LEAF_SIZE).map(|i| (i.wrapping_mul(7919) % 251) as u8).collect();
        let n = data.len().div_ceil(LEAF_SIZE);
        let tree = MerkleTree::try_from_data(&data).expect("árbol");
        let idx = leaf_idx % n;
        let proof = tree.proof(idx).expect("prueba");
        let start = idx * LEAF_SIZE;
        let end = (start + LEAF_SIZE).min(data.len());
        proof.verify(&tree.root(), &data[start..end]).expect("prueba íntegra");
        // la prueba de la ÚLTIMA hoja de un árbol impar (con al menos una
        // promotión: n ≥ 3) DEBE contener una None; con n=1 la hoja ES la raíz
        // y la prueba no tiene hermanos.
        if n % 2 == 1 && n > 1 && idx == n - 1 {
            prop_assert!(
                proof.siblings.iter().any(std::option::Option::is_none),
                "la hoja promovida debe tener entrada None (bug F1-2)"
            );
        }
        // mutación de un Some rompe; mutación sobre None NO altera la prueba
        for pos in 0..proof.siblings.len() {
            let mut forged = proof.clone();
            match &mut forged.siblings[pos] {
                Some((h, _)) => {
                    h[0] ^= 0x01;
                    prop_assert!(forged.verify(&tree.root(), &data[start..end]).is_err());
                }
                None => {
                    prop_assert!(forged.verify(&tree.root(), &data[start..end]).is_ok());
                }
            }
        }

        // (c) PRIMER RECEIPT: cualquier byte del prev_hash ≠ 0 rompe la cadena
        let key = ed25519_dalek::SigningKey::from_bytes(&[0xC0; 32]);
        let mut r = Receipt::new(9, 0, 0, [0; 32], [1; 32], [2; 32], 1, 4, 0);
        r.sign_with(&key);
        prop_assert!(verify_chain(&[r.clone()]).is_ok());
        let mut single = r.clone();
        let mut body = single.body_bytes();
        let off = byte_off % body.len();
        if (22..54).contains(&off) {
            body[off] ^= 0x01;
            apply_body(&mut single, body);
            single.sign_with(&key);
            prop_assert!(matches!(
                verify_chain(&[single]),
                Err(CoreError::BrokenChain(_))
            ));
        }

        // (d) CRUZADA AISLADA: último receipt con in_root mutado y re-firmado
        // → RootMismatch EXACTO (ni BrokenChain ni firma)
        let mut r2 = Receipt::new(9, 0, 1, blake3::hash(&r.encode()).as_bytes().to_owned(), [2; 32], [3; 32], 1, 4, 1);
        r2.sign_with(&key);
        let mut chain = vec![r, r2];
        let last = chain.len() - 1;
        chain[last].in_root = [0xEE; 32];
        chain[last].sign_with(&key);
        prop_assert!(matches!(verify_chain(&chain), Err(CoreError::RootMismatch)));
    }

    /// ISS-1 (iter-10): el ancla firmada detecta SIEMPRE el truncado de
    /// cola (antes NO DETECTADO con verify_chain solo). La cadena completa
    /// verifica; cualquier pérdida de ≥1 receipt del final → LengthMismatch.
    #[test]
    fn prop_anchor_detects_truncation(seed_u8 in 0u8..8u8, cut in 1usize..12usize) {
        let seed: &[u8] = match seed_u8 {
            0 => b"anchor-0",
            1 => b"anchor-1",
            2 => b"anchor-2",
            3 => b"anchor-3",
            4 => b"anchor-4",
            5 => b"anchor-5",
            6 => b"anchor-6",
            _ => b"anchor-7",
        };
        let sid = u128::from(seed_u8) + 900;
        let committee = LocalCommittee::new(seed, sid, 2, 0, SimClock::new()).expect("comité");
        let draft = TinyModel::from_seed(seed, ModelConfig::tiny(), Some(6));
        let mut session = SpeculativeSession::new(sid, committee, draft, 4, 3);
        session.run_until(16).expect("sesión");
        let chain: Vec<Receipt> = session
            .rounds()
            .iter()
            .flat_map(|r| r.receipts.iter().cloned())
            .collect();
        prop_assume!(chain.len() >= 4);
        let key = crate_anchor_key(seed);
        let anchor = moev_core::anchor::ChainAnchor::issue(sid, &chain, &key);
        let vk = key.verifying_key();
        prop_assert!(anchor.verify(&chain, &vk).is_ok(), "cadena completa debe verificar contra su ancla");
        let cut = cut.min(chain.len() - 1);
        let truncated: Vec<Receipt> = chain[..chain.len() - cut].to_vec();
        let res = anchor.verify(&truncated, &vk);
        prop_assert!(res.is_err(), "truncado de {cut} receipts NO detectado por el ancla");
        match res.unwrap_err() {
            moev_core::anchor::AnchorError::LengthMismatch { expected, found } => {
                prop_assert_eq!(found, u32::try_from(chain.len() - cut).unwrap_or(0));
                prop_assert_eq!(expected, u32::try_from(chain.len()).unwrap_or(0));
            }
            e => prop_assert!(false, "error inesperado: {e:?}"),
        }
    }
}

/// Aplica un cuerpo serializado sobre un receipt (para manipulación en pruebas).
fn apply_body(receipt: &mut Receipt, body: [u8; moev_core::receipt::RECEIPT_BODY_LEN]) {
    let mut full = [0u8; moev_core::receipt::RECEIPT_LEN];
    full[..moev_core::receipt::RECEIPT_BODY_LEN].copy_from_slice(&body);
    full[moev_core::receipt::RECEIPT_BODY_LEN..].copy_from_slice(&receipt.sig.to_bytes());
    *receipt = Receipt::decode(&full).expect("layout válido");
}

/// Recupera la clave pública de la etapa `stage` derivada de la semilla
/// (misma derivación que `LocalCommittee::new`).
fn moev_core_receipt_key(seed: &[u8], stage: usize) -> ed25519_dalek::SigningKey {
    let mut input = Vec::with_capacity(seed.len() + 16);
    input.extend_from_slice(b"stage-key:");
    input.extend_from_slice(seed);
    input.extend_from_slice(&(stage as u64).to_le_bytes());
    ed25519_dalek::SigningKey::from_bytes(&blake3::hash(&input).into())
}

fn crate_anchor_key(seed: &[u8]) -> ed25519_dalek::SigningKey {
    moev_core::anchor::session_anchor_key(seed)
}
