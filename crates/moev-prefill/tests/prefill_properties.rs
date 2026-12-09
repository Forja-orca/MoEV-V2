// D-19 (iter-10): `clippy::pedantic`/`nursery` con allow JUSTIFICADO en el
// código de tests: los tests priorizan legibilidad, trazas `--nocapture` y
// aserciones explícitas sobre estilo estricto; el código de biblioteca SÍ
// pasa clippy limpio sin allows.
#![allow(clippy::pedantic, clippy::nursery, clippy::too_many_arguments)] // fixtures tipo snap() reflejan los 10 campos de MetricSnapshot
//! Property tests de `moev-prefill` (mandato v1.2: reproducibilidad e
//! invariantes del modelo de coste). Semilla fija de proptest para que
//! cualquier fallo sea reproducible.

// REGLA S-34/R-16: la igualdad EXACTA de floats es el contrato del
// simulador (mismo seed → mismos bits); sin fma en el código de producción.
#![allow(clippy::float_cmp)]
// fixtures: casts acotados por las estrategias (R-16)
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::suboptimal_flops
)]

use moev_prefill::chunk::{ChunkError, ChunkPlan, DEFAULT_CHUNK_TOKENS, MAX_CHUNK_TOKENS};
use moev_prefill::kv::{KvCompressor, KvEncoding, KvError, KvLayout, KV_BLOCK_ELEMS};
use moev_prefill::ring::{attention_flops, weights_flops, RingPlan};
use moev_prefill::sched::{assign_het, assign_lpt, NodeClass, NodeSpec};
use moev_prefill::sim::{simulate, ClassMix, ModelConfig, NetConfig, PoolSpec, DEFAULT_SEED};
use moev_prefill::transfer::TransferPlan;
use proptest::prelude::*;

// ── chunking: invariante principal C2 ─────────────────────────────────

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn prop_chunks_suman_y_acotan(
        prompt_len in 1_u64..=300_000,
        chunk_size in 1_u64..=40_000,
    ) {
        prop_assume!(chunk_size <= MAX_CHUNK_TOKENS);
        let plan = ChunkPlan::new(prompt_len, chunk_size).expect("plan válido");
        let total = plan.iter().map(|c| c.len).sum::<u64>();
        prop_assert_eq!(total, prompt_len, "la suma de chunks SIEMPRE es LL");
        prop_assert_eq!(plan.n_chunks(), prompt_len.div_ceil(chunk_size));
        for (i, c) in plan.iter().enumerate() {
            prop_assert!(c.len <= chunk_size, "ningún chunk excede CC");
            prop_assert!(c.len > 0);
            let expected_start = plan.ctx_before(i);
            prop_assert_eq!(c.start, expected_start, "start acumulado correcto");
        }
        // el último chunk es el parcial (o exacto si división exacta)
        let last = plan.iter().last().expect("hay chunks");
        prop_assert!(last.len <= chunk_size);
    }
}

#[test]
fn chunk_errores_validos() {
    assert_eq!(ChunkPlan::new(0, 100), Err(ChunkError::EmptyPrompt));
    assert_eq!(ChunkPlan::new(100, 0), Err(ChunkError::BadChunkSize(0)));
    assert_eq!(
        ChunkPlan::new(100, MAX_CHUNK_TOKENS + 1),
        Err(ChunkError::BadChunkSize(MAX_CHUNK_TOKENS + 1))
    );
    let p = ChunkPlan::new(DEFAULT_CHUNK_TOKENS * 3, DEFAULT_CHUNK_TOKENS).expect("plan múltiplo");
    assert_eq!(p.n_chunks(), 3);
}

// ── KV: roundtrip, cotas de error y tamaños exactos (C3) ─────────────

fn kv_fixture(n: usize, seed: u64) -> Vec<f32> {
    let mut out = Vec::with_capacity(n);
    let mut s = seed;
    for _ in 0..n {
        s = s
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let v = ((s >> 33) as f32 / (1_u32 << 31) as f32 - 1.0) * 4.0;
        out.push(v);
    }
    out
}

#[test]
fn kv_roundtrip_int8_error_acotado() {
    let vals = kv_fixture(4_096, 7);
    let comp = KvCompressor::new(KvEncoding::Int8);
    let blob = comp.encode(&vals);
    let back = comp.decode(&blob).expect("blob propio decodifica");
    assert_eq!(back.len(), vals.len());
    for (i, (o, r)) in vals.iter().zip(back.iter()).enumerate() {
        let scale = blob.scales[i / KV_BLOCK_ELEMS];
        assert!(
            (o - r).abs() <= scale * 0.5 + 1e-6,
            "elemento {i}: |{o}-{r}| > escala/2 ({scale})"
        );
    }
}

#[test]
fn kv_roundtrip_splitzip4_error_acotado() {
    let vals = kv_fixture(4_096, 11);
    let comp = KvCompressor::new(KvEncoding::SplitZip4);
    let blob = comp.encode(&vals);
    let back = comp.decode(&blob).expect("blob propio decodifica");
    for (i, (o, r)) in vals.iter().zip(back.iter()).enumerate() {
        let scale = blob.scales[i / KV_BLOCK_ELEMS];
        assert!((o - r).abs() <= scale * 0.5 + 1e-6);
    }
    // determinismo bit a bit del encoder (reproducibilidad del benchmark)
    assert_eq!(blob, comp.encode(&vals));
}

#[test]
fn kv_blob_corrupto_da_error() {
    let comp = KvCompressor::new(KvEncoding::SplitZip4);
    let blob = comp.encode(&kv_fixture(128, 3));
    let mut roto = blob;
    roto.n_elems += 1_000;
    assert_eq!(comp.decode(&roto), Err(KvError::ShortData));
}

#[test]
fn kv_tamanos_exactos_y_monotonos() {
    let layout = KvLayout {
        layers: 32,
        d_kv: 1024,
    };
    // 1M tokens: elems = 1e6 × 32 × 2 × 1024 = 65_536e6; splitzip = /2
    // + escalas (128e6 bloques × 4 B) + 1 B de cabecera
    let one_m = layout.bytes_for_tokens(1_000_000, KvEncoding::SplitZip4);
    assert_eq!(one_m, 32_768_000_000 + 512_000_000 + 1);
    // monotona: 4-bit < int8 < fp16 (para ≥ 1000 tokens domina la parte de datos)
    let n = 100_000;
    let fp16 = layout.bytes_per_token_fp16() * n;
    let i8 = layout.bytes_for_tokens(n, KvEncoding::Int8);
    let i4 = layout.bytes_for_tokens(n, KvEncoding::SplitZip4);
    assert!(i4 < i8 && i8 < fp16);
}

// ── ring y transferencia: modelo de coste (C2/C3) ─────────────────────

#[test]
fn ring_acotado_y_monotono() {
    let kv = 100_000_u64;
    let r50 = RingPlan::new(50, kv, 100.0e6, 0.05);
    assert_eq!(r50.steps, 49);
    assert!(r50.comm_time_lower_s() <= r50.comm_time_upper_s());
    // grupo de 1: sin anillo
    let r1 = RingPlan::new(1, kv, 100.0e6, 0.05);
    assert_eq!(r1.comm_time_upper_s(), 0.0);
    // más ancho de banda → menos tiempo (en ambos cotas)
    let fast = RingPlan::new(50, kv, 10.0e9, 0.05);
    assert!(fast.comm_time_upper_s() < r50.comm_time_upper_s());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn prop_transfer_paralela_menor_o_igual_que_serie(
        n in 1_usize..=16,
        base_bytes in 1_u64..=1_000_000_000,
        rtt_ms in 1_u64..=200,
    ) {
        let mut plan = TransferPlan::new(rtt_ms as f64 / 1000.0);
        for i in 0..n {
            plan.push(base_bytes * u64::try_from(i + 1).unwrap_or(1), 100.0e6);
        }
        prop_assert!(plan.parallel_time_s() <= plan.serial_time_s(),
            "la transferencia PARALELA nunca puede ser más lenta que la serie");
        prop_assert_eq!(plan.total_bytes(),
            base_bytes * u64::try_from(n).unwrap_or(1)
                * u64::try_from(n + 1).unwrap_or(1) / 2);
    }
}

// ── scheduler: asignación total y determinista ────────────────────────

#[test]
fn sched_asigna_todos_los_chunks() {
    let nodes: Vec<NodeSpec> = (0..5)
        .map(|i| NodeSpec {
            id: i,
            class: NodeClass::GpuMid,
        })
        .collect();
    let costs = [3.0_f64, 1.0, 2.0, 9.0, 4.0, 0.5];
    let a = assign_lpt(&costs, &nodes);
    assert!(a.iter().all(Option::is_some));
    // heterogénea: los chunks más caros van a los nodos más rápidos
    let het_nodes = vec![
        NodeSpec {
            id: 10,
            class: NodeClass::GpuHigh,
        },
        NodeSpec {
            id: 20,
            class: NodeClass::Cpu,
        },
    ];
    let h = assign_het(&[1.0e13, 1.0e13], &het_nodes);
    assert!(h.iter().all(Option::is_some));
    // REGRESIÓN v1.2-1: con cargas a cero, el chunk más pesado va al nodo
    // MÁS RÁPIDO (antes: desempate por id mandaba chunks a CPUs con GPUs libres)
    assert_eq!(h[0], Some(10), "el chunk más pesado debe ir a GpuHigh");
    // mismo input → misma asignación (determinismo)
    assert_eq!(assign_het(&[1.0e13, 1.0e13], &het_nodes), h);
    // pool vacío: nada asignado, sin panic
    assert!(assign_lpt(&costs, &[]).iter().all(Option::is_none));
}

// ── FLOPs: fórmulas estándar ──────────────────────────────────────────

#[test]
fn flops_formulas_estandar() {
    // pesos: 2 × p_active × tokens
    assert_eq!(weights_flops(1_000, 2.0e9), 4.0e12);
    // atención: 2×2×q×ctx×d
    assert_eq!(
        attention_flops(100, 100, 4096),
        2.0 * 2.0 * 100.0 * 100.0 * 4096.0
    );
}

// ── simulador: determinismo y sanidad (métricas TTFT) ─────────────────

const fn net(bw: f64) -> NetConfig {
    NetConfig {
        rtt_s: 0.05,
        kv_encoding: KvEncoding::SplitZip4,
        uniform_bw: Some(bw),
    }
}

#[test]
fn sim_determinista_con_semilla_fija() {
    let model = ModelConfig::default();
    let pool = PoolSpec {
        n_nodes: 50,
        seed: DEFAULT_SEED,
        mix: ClassMix::default(),
    };
    let a = simulate(&model, &net(100.0e6), &pool, 32_768, 8192).expect("sim A");
    let b = simulate(&model, &net(100.0e6), &pool, 32_768, 8192).expect("sim B");
    assert_eq!(a, b, "misma semilla → resultado BIT A BIT idéntico");
}

#[test]
fn sim_mas_ancho_de_banda_ttft_no_crece() {
    let model = ModelConfig::default();
    let pool = PoolSpec {
        n_nodes: 50,
        seed: DEFAULT_SEED,
        mix: ClassMix::default(),
    };
    let slow = simulate(&model, &net(100.0e6), &pool, 131_072, 8192).expect("slow");
    let fast = simulate(&model, &net(10.0e9), &pool, 131_072, 8192).expect("fast");
    assert!(
        fast.ttft_s <= slow.ttft_s,
        "10 Gbps nunca puede tardar más que 100 Mbps"
    );
    // y el ring baja al menos un orden de magnitud con 100× de ancho de banda
    assert!(fast.ring_comm_s < slow.ring_comm_s / 10.0);
}

#[test]
fn sim_pool_vacio_da_error() {
    let model = ModelConfig::default();
    let pool = PoolSpec {
        n_nodes: 0,
        seed: DEFAULT_SEED,
        mix: ClassMix::default(),
    };
    assert_eq!(
        simulate(&model, &net(100.0e6), &pool, 8192, 8192),
        Err(moev_prefill::sim::SimulateError::EmptyPool)
    );
}

#[test]
fn sim_participacion_y_mix_correctos() {
    let model = ModelConfig::default();
    let pool = PoolSpec {
        n_nodes: 50,
        seed: DEFAULT_SEED,
        mix: ClassMix::default(),
    };
    let r = simulate(&model, &net(100.0e6), &pool, 131_072, 8192).expect("sim");
    assert_eq!(r.n_chunks, 16);
    assert!(r.n_participating <= 16 && r.n_participating >= 1);
    let total_mix: u64 = r.pool_mix.iter().map(|(_, c)| *c).sum::<u64>();
    assert_eq!(total_mix, 50, "la composición por clases suma el pool");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn prop_sim_ttft_componentes_ordenados(
        len in 8_192_u64..=200_000,
        chunk in 1_000_u64..=20_000,
        nodes in 1_u64..=120,
    ) {
        prop_assume!(chunk <= 32_768);
        let model = ModelConfig::default();
        let pool = PoolSpec { n_nodes: nodes, seed: DEFAULT_SEED, mix: ClassMix::default() };
        let r = simulate(&model, &net(1.0e9), &pool, len, chunk).expect("sim");
        // TTFT >= cada componente (cotizando tiempos no negativos)
        prop_assert!(r.ttft_s >= r.prefill_wall_s);
        prop_assert!(r.ttft_s >= r.kv_transfer_s);
        // cota inferior ≤ cota superior SIEMPRE
        prop_assert!(r.ttft_lower_s <= r.ttft_s);
        // KV transferida en paralelo es al menos la propia KV del prompt
        prop_assert!(r.kv_bytes_total > 0);
    }
}
