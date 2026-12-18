//! Criterios de cierre de ISS-8 (abierto en iter-29, implementado en
//! iter-30): los CUATRO checks cuantificados, sobre el MOTOR y no sobre el
//! modelo Python. Referencias: `docs/ROTACION_FRACTAL.md` (derivaciones),
//! DECISIONES.md ADR-019 (decisión), evidence/T2-sin-cargo.log (el bloqueo
//! de toolchain que motivó este fichero).
//!
//! (a) WDRR: desviación ≤ 2q en saturación — pesos REALES de `credit::Rol`.
//! (b) 2-elecciones: carga máx ≤ ln ln n / ln d + 3 a n = 10⁶.
//! (c) replay de `(epoch, seq)` duplicado NO muta el ledger (`SessionLog`).
//! (d) RS(20,12): reconstrucción con 8 shards borrados.

use moev_core::credit::Rol;
use moev_core::rotation::{EpochSeqGuard, ErasureCode, TwoChoices, Wdrr};
use moev_core::storage::SessionLog;

/// Pesos REALES del sistema de crédito (§8.1) para 10 clusters: los mismos
/// per-mille que liquidan CU (decode 1000, prefill 800, frío 300,
/// auditoría 1200).
fn pesos_rol() -> Vec<u32> {
    [
        Rol::Decode,
        Rol::Prefill,
        Rol::Frio,
        Rol::Auditoria,
        Rol::Decode,
        Rol::Prefill,
        Rol::Frio,
        Rol::Auditoria,
        Rol::Prefill,
        Rol::Decode,
    ]
    .iter()
    .map(|r| r.per_mille())
    .collect()
}

/// PRNG determinista (xorshift64\*), sin dependencias.
const fn lcg(state: &mut u64) -> u64 {
    *state ^= *state >> 12;
    *state ^= *state << 25;
    *state ^= *state >> 27;
    state.wrapping_mul(0x2545_F491_4F6C_DD1D)
}

/// (a) WDRR en saturación sostenida: la desviación del reparto observado
/// frente al derecho por aporte es 0 (caso de igualdad del teorema de
/// Shreedhar–Varghese) y, por tanto, ≤ 2q (la cota, con q = 50).
#[test]
fn criterio_a_wdrr_cota_2q_en_saturacion() {
    let pesos = pesos_rol();
    let q: u64 = 50;
    let quantum = u32::try_from(q).expect("quantum de referencia: cabe en u32");
    let mut w = Wdrr::new(pesos.clone(), quantum).expect("pesos válidos");
    let n = pesos.len();
    let inflow = |i: usize| (3 * q * u64::from(pesos[i])) / 2; // 1,5×: saturado
    let mut queues: Vec<u64> = (0..n).map(inflow).collect();
    let mut served = vec![0u64; n];
    for _ in 0..300 {
        w.begin_round();
        for i in 0..n {
            let take = w.grant(i).min(queues[i]);
            w.consume(i, take);
            queues[i] -= take;
            served[i] += take;
            queues[i] += inflow(i);
        }
    }
    // cota de Shreedhar–Varghese en su forma exacta sin divisiones:
    // |S_i/w_i − S_j/w_j| ≤ 2q ⟺ |S_i·w_j − S_j·w_i| ≤ 2q·w_i·w_j
    for i in 0..n {
        for j in 0..n {
            let lhs = served[i] * u64::from(pesos[j]);
            let rhs = served[j] * u64::from(pesos[i]);
            let bound = 2 * q * u64::from(pesos[i]) * u64::from(pesos[j]);
            assert!(
                lhs.abs_diff(rhs) <= bound,
                "cota 2q violada ({i},{j}): {lhs} vs {rhs}, cota {bound}"
            );
        }
    }
    // en saturación el reparto es EXACTO (caso de igualdad del teorema)
    for i in 0..n {
        for j in 0..n {
            assert_eq!(
                served[i] * u64::from(pesos[j]),
                served[j] * u64::from(pesos[i]),
                "reparto exacto esperado en saturación ({i},{j})"
            );
        }
    }
}

/// (b) Power-of-two-choices: con d = 2 la carga máxima a n = 10⁶ queda en
/// la banda doble-logarítmica `ln ln n / ln d + O(1)` (criterio: ≤ 6), y
/// d = 1 es ESTRICTAMENTE peor (la elección doble aporta de verdad).
#[test]
fn criterio_b_two_choices_maximo_ln_ln_n() {
    let n = 1_000_000usize;
    let mut d2 = TwoChoices::new(n, 2, 2718).expect("bins válidos");
    for _ in 0..n {
        d2.assign();
    }
    assert!(
        d2.max_load() <= 6,
        "d=2: carga máx {} > ln ln n/ln 2 + 3",
        d2.max_load()
    );
    let mut d1 = TwoChoices::new(n, 1, 2718).expect("bins válidos");
    for _ in 0..n {
        d1.assign();
    }
    assert!(
        d1.max_load() > d2.max_load(),
        "d=1 (máx {}) debe ser peor que d=2 (máx {})",
        d1.max_load(),
        d2.max_load()
    );
}

/// (c) Handoff MBB: el replay completo de 100 receipts (epoch 5) a través
/// del guard `(epoch, seq)` NO añade ni un registro al `SessionLog`; el
/// ledger reabierto del disco tiene exactamente los 100 originales, en
/// orden y con el mismo payload.
#[test]
fn criterio_c_replay_duplicado_no_muta_ledger() {
    let dir = std::env::temp_dir().join("moev-test-iss8");
    std::fs::create_dir_all(&dir).expect("tmp dir");
    let path = dir.join("rot.moevlog");
    let _ = std::fs::remove_file(&path);
    let mut log = SessionLog::create(&path).expect("create");
    let mut guard = EpochSeqGuard::new();
    for seq in 1..=100u64 {
        if guard.apply(5, seq) {
            log.append(0, &seq.to_le_bytes()).expect("append");
        }
    }
    assert_eq!(log.records().len(), 100, "100 receipts nuevos");
    for seq in 1..=100u64 {
        assert!(
            !guard.apply(5, seq),
            "replay de seq {seq} debe ser duplicado"
        );
    }
    assert_eq!(log.records().len(), 100, "el replay NO muta el ledger");
    let reabierto = SessionLog::open(&path).expect("open");
    assert_eq!(reabierto.records().len(), 100);
    for (i, r) in reabierto.records().iter().enumerate() {
        assert_eq!(r.payload, ((i + 1) as u64).to_le_bytes(), "orden y payload");
    }
}

/// (d) RS(20,12) del objetivo ADR-019: se borran 8 shards y SIEMPRE se
/// reconstruye — peor caso (solo 4 de dato + 8 de paridad) y 25 subsets
/// aleatorios con semilla fija.
#[test]
fn criterio_d_rs_20_12_reconstruye_con_8_perdidas() {
    let code = ErasureCode::new(12, 8).expect("código válido");
    let mut st = 0xBEEF_u64 | 1;
    let data: Vec<Vec<u8>> = (0..12)
        .map(|_| (0..256).map(|_| (lcg(&mut st) & 0xFF) as u8).collect())
        .collect();
    let parity = code.encode(&data).expect("encode");
    assert_eq!(parity.len(), 8, "r = 8 shards de paridad");
    let shards: Vec<Vec<u8>> = data.iter().chain(parity.iter()).cloned().collect();
    // peor caso: SOLO 4 shards de dato + los 8 de paridad
    let mut peor: Vec<(usize, Vec<u8>)> = (0..4).map(|i| (i, shards[i].clone())).collect();
    peor.extend((12..20).map(|i| (i, shards[i].clone())));
    assert_eq!(code.reconstruct(&peor).expect("rec"), data, "peor caso");
    // 25 subsets aleatorios de 12 de 20
    for _ in 0..25 {
        let mut idxs: Vec<usize> = (0..20).collect();
        for i in (1..idxs.len()).rev() {
            let j = usize::try_from(lcg(&mut st) % (i as u64 + 1)).expect("indice < len");
            idxs.swap(i, j);
        }
        idxs.truncate(12);
        let avail: Vec<(usize, Vec<u8>)> = idxs.iter().map(|i| (*i, shards[*i].clone())).collect();
        assert_eq!(
            code.reconstruct(&avail).expect("rec"),
            data,
            "subset {idxs:?} falla"
        );
    }
}
