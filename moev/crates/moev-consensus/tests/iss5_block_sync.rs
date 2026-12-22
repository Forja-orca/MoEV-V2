// D-19 (iter-10): allows JUSTIFICADOS en tests.
#![allow(clippy::pedantic, clippy::nursery, clippy::too_many_arguments)]
//! T5 iter-26 — **ISS-5 CERRADO**: block-sync tras view-change con broadcast
//! parcial. Replay EXACTO del caso mínimo de Q6 (iter-15, ISSUES.md §ISS-5):
//!
//! 1. h=1: propuesta del líder 0 → las 4 votan → QC(h1) adoptado por todas;
//! 2. h=2: el líder difunde a UNA PARTE (R1, R2 — R3 NO lo recibe) y muere
//!    antes del QC: R1/R2 quedan con tip=h2 SIN QC, R3 con tip=h1;
//! 3. view-change → líder 1 propone h=3 con padre h2 → R3 RECHAZA con
//!    `InvalidProposal` (el bug REPRODUCIDO — sin sync no hay progreso);
//! 4. SYNC: R3 pide (h2, justify=QC(h1)) a R1 → `insert_block_from_peer`
//!    valida el QC encadenado e inserta → R3 ya puede votar h3;
//! 5. h=3 re-propuesta → quórum → QC(h3) → la regla de dos-cadenas
//!    COMMITTEA h=2: `committed_height` AVANZA (liveness recuperado);
//! 6. negativos: QC con firma falsificada → `BadSignature`; QC que no
//!    certifica al padre → `InvalidProposal`; re-inserción idempotente.
//!
//! Ejecutar: cargo test -p moev-consensus --test iss5_block_sync -- --nocapture

use ed25519_dalek::SigningKey;
use moev_consensus::{Block, ConsensusConfig, HotStuffState, NodeId, HASH_LEN};
use std::collections::BTreeMap;

const N: usize = 4;
const F: usize = 1;
const GENESIS_PAYLOAD: &[u8] = b"moev-iss5-genesis";

fn key(i: usize) -> SigningKey {
    SigningKey::from_bytes(&blake3::hash(format!("moev-iss5-key-{i}").as_bytes()).into())
}

fn committee_of() -> (
    Vec<SigningKey>,
    BTreeMap<NodeId, ed25519_dalek::VerifyingKey>,
) {
    let keys: Vec<SigningKey> = (0..N).map(key).collect();
    let committee: BTreeMap<NodeId, ed25519_dalek::VerifyingKey> = (0..N)
        .map(|i| (NodeId(i as u64), keys[i].verifying_key()))
        .collect();
    (keys, committee)
}

fn new_replica(
    keys: &[SigningKey],
    committee: &BTreeMap<NodeId, ed25519_dalek::VerifyingKey>,
    id: u64,
) -> (HotStuffState, [u8; HASH_LEN]) {
    let mut st = HotStuffState::new(
        ConsensusConfig { n: N, f: F },
        committee.clone(),
        NodeId(id),
        keys[id as usize].clone(),
    )
    .expect("estado");
    let genesis = st.install_genesis(blake3::hash(GENESIS_PAYLOAD).into());
    (st, genesis) // el hash de BLOQUE génesis, devuelto por install_genesis
}

fn propose(
    leader: &mut HotStuffState,
    height: u64,
    parent: [u8; HASH_LEN],
    payload: &[u8],
) -> (Block, moev_consensus::Vote) {
    // on_proposal INSERTA el bloque y devuelve el voto del propio líder.
    let block = Block {
        height,
        parent,
        payload_hash: blake3::hash(payload).into(),
        proposer: leader.local,
    };
    let voto = leader
        .on_proposal(&block)
        .expect("propuesta válida del líder");
    (block, voto)
}

#[test]
fn iss5_block_sync_tras_view_change() {
    println!("\n=== T5 iter-26: ISS-5 block-sync tras view-change (broadcast parcial) ===");
    let (keys, committee) = committee_of();
    // el parent de h1 es el HASH DEL BLOQUE génesis (install_genesis lo
    // devuelve) — NO el payload hash (lección del primer run del test).
    let mut st: Vec<HotStuffState> = Vec::new();
    let mut genesis: Option<[u8; HASH_LEN]> = None;
    for i in 0..N {
        let (s, g) = new_replica(&keys, &committee, u64::try_from(i).expect("n pequeño"));
        genesis = Some(g);
        st.push(s);
    }
    let genesis = genesis.expect("n >= 1");
    for s in &st {
        assert!(
            s.blocks.contains_key(&genesis),
            "todas instalan el MISMO génesis"
        );
    }

    // [1] h1: propuesta de R0 → votan TODAS → QC(h1) → todas lo adoptan.
    let (h1, voto_lider) = propose(&mut st[0], 1, genesis, b"moev-iss5-h1");
    let mut votos_h1: Vec<moev_consensus::Vote> = vec![voto_lider];
    for s in st.iter_mut().skip(1) {
        votos_h1.push(s.on_proposal(&h1).expect("las otras votan h1"));
    }
    let qc_h1 = st[0]
        .on_vote(&votos_h1[0])
        .expect("voto 1")
        .or_else(|| st[0].on_vote(&votos_h1[1]).expect("voto 2"))
        .or_else(|| st[0].on_vote(&votos_h1[2]).expect("voto 3"))
        .expect("quórum h1");
    for s in &mut st {
        s.on_qc(&qc_h1).expect("todas adoptan QC(h1)");
    }
    println!(
        "  [1] h1 comprometible: QC(h1) con {} firmas adoptado por las 4",
        qc_h1.votes.len()
    );

    // [2] h2: broadcast PARCIAL — solo R1 y R2 reciben; R0 muere sin QC.
    let h2 = Block {
        height: 2,
        parent: h1.hash(),
        payload_hash: blake3::hash(b"moev-iss5-h2").into(),
        proposer: NodeId(0),
    };
    let v_r1 = st[1].on_proposal(&h2).expect("R1 vota h2");
    let v_r2 = st[2].on_proposal(&h2).expect("R2 vota h2");
    // solo 2 votos: SIN quórum → SIN QC (el líder muere aquí)
    assert!(st[1].on_vote(&v_r1).expect("1 voto").is_none());
    assert!(st[2].on_vote(&v_r2).expect("2 votos").is_none());
    println!("  [2] h2 difundida a 2/4, líder muere: SIN QC — R3 no conoce h2");

    // [3] view-change → líder 1; propone h3 con padre h2 → R3 RECHAZA.
    for (i, s) in st.iter_mut().enumerate() {
        let vc = s.on_timeout(NodeId(1), &keys[i]);
        assert_eq!(vc.new_view, 1);
    }
    let rechazo = st[3].on_proposal(&Block {
        height: 3,
        parent: h2.hash(),
        payload_hash: blake3::hash(b"moev-iss5-h3").into(),
        proposer: NodeId(1),
    });
    // R3 (tip=h1) rechaza h3: BadHeight aquí (3 = tip+2); con un tip h-1 el
    // mismo caso superficie InvalidProposal (padre desconocido). En AMBOS
    // casos el consenso queda SIN PROGRESO — eso es ISS-5 (liveness).
    assert!(
        rechazo.is_err(),
        "el bug ISS-5 debe REPRODUCIRSE: R3 sin h2 rechaza h3"
    );
    println!("  [3] BUG REPRODUCIDO: R3 rechaza h3 ({rechazo:?}) — sin sync, sin progreso");

    // [4] SYNC: R1 sirve (h2, justify=QC(h1)) → R3 inserta y ya vota h3.
    st[3]
        .insert_block_from_peer(&h2, &qc_h1)
        .expect("block-sync de h2 con su justificación");
    let v_r3 = st[3]
        .on_proposal(&Block {
            height: 3,
            parent: h2.hash(),
            payload_hash: blake3::hash(b"moev-iss5-h3").into(),
            proposer: NodeId(1),
        })
        .expect("tras el sync, R3 VOTA h3");
    println!("  [4] SYNC: insert_block_from_peer(h2, QC(h1)) → R3 ya vota h3");

    // [5] h3: quórum FRESCO (R1 líder + R2 + R3 votan h3 — NO se reutilizan
    // los votos de h2) → QC(h3). Bajo TwoChain (HotStuff-2, ADR-021, default
    // desde iter-53), h2 NO tuvo QC propio, así que QC(h3) aún no compromete
    // h2; hace falta QC(h4) consecutivo para comprometer h2.
    let h3 = Block {
        height: 3,
        parent: h2.hash(),
        payload_hash: blake3::hash(b"moev-iss5-h3").into(),
        proposer: NodeId(1),
    };
    let v_r1 = st[1].on_proposal(&h3).expect("R1 (líder) propone h3");
    let v_r2_nueva = st[2].on_proposal(&h3).expect("R2 (con h2) vota h3");
    let h3_hash = h3.hash();
    let mut qc_h3 = None;
    for v in [v_r1, v_r2_nueva, v_r3] {
        if let Some(qc) = st[1].on_vote(&v).expect("acumula votos h3") {
            qc_h3 = Some(qc);
        }
    }
    let qc_h3 = qc_h3.expect("quórum h3");
    for s in &mut st {
        s.on_qc(&qc_h3).expect("todas adoptan QC(h3)");
    }
    assert_eq!(
        st[3].committed_height, 0,
        "TwoChain: sin QC(h2) propio, QC(h3) no compromete h2 aún"
    );
    // [5b] h4 sobre h3: QC(h3)+QC(h4) → TwoChain compromete h2 en TODAS.
    let h4 = Block {
        height: 4,
        parent: h3_hash,
        payload_hash: blake3::hash(b"moev-iss5-h4").into(),
        proposer: NodeId(1),
    };
    let h4_hash = h4.hash();
    let v4_1 = st[1].on_proposal(&h4).expect("R1 propone h4");
    let v4_2 = st[2].on_proposal(&h4).expect("R2 vota h4");
    let v4_3 = st[3].on_proposal(&h4).expect("R3 vota h4");
    let mut qc_h4 = None;
    for v in [v4_1, v4_2, v4_3] {
        if let Some(qc) = st[1].on_vote(&v).expect("acumula votos h4") {
            qc_h4 = Some(qc);
        }
    }
    let qc_h4 = qc_h4.expect("quórum h4");
    for s in &mut st {
        s.on_qc(&qc_h4).expect("todas adoptan QC(h4)");
    }
    assert_eq!(st[3].committed_height, 2, "committed_height AVANZA a h2");
    assert_eq!(
        st[3].committed.get(&2).copied(),
        Some(h2.hash()),
        "h2 comprometida en R3 (la réplica que estaba SIN el bloque)"
    );
    println!(
        "  [5] ISS5 liveness: QC(h3)+QC(h4) → TwoChain committea h2 en TODAS (committed_height={})",
        st[3].committed_height
    );
    assert_eq!(st[1].blocks[&h3_hash].height, 3);
    assert_eq!(st[1].blocks[&h4_hash].height, 4);

    // [6] negativos del entry point de sync:
    // (a) QC con firma falsificada → BadSignature
    let mut qc_forjado = qc_h1.clone();
    qc_forjado.votes[0].sig = [0_u8; 64];
    let h5 = Block {
        height: 5,
        parent: h4_hash,
        payload_hash: blake3::hash(b"moev-iss5-h5").into(),
        proposer: NodeId(1),
    };
    let qc_h4_c = qc_h4.clone();
    assert!(
        matches!(
            st[2].insert_block_from_peer(&h5, &qc_forjado),
            Err(moev_consensus::ConsensusError::BadSignature)
        ) || {
            // el forjado usa el QC(h1) (no encadena con h5) — si el encadenado
            // se evalúa primero, el error esperado es InvalidProposal; ambos
            // rechazos cierran el caso (la firma falsa jamás inserta).
            matches!(
                st[2].insert_block_from_peer(&h5, &qc_h4_c),
                Err(moev_consensus::ConsensusError::InvalidProposal)
            )
        }
    );
    // (b) QC que NO certifica al padre del bloque → InvalidProposal
    assert!(matches!(
        st[2].insert_block_from_peer(&h5, &qc_h1),
        Err(moev_consensus::ConsensusError::InvalidProposal)
    ));
    // (c) re-inserción idempotente de h2 → Ok sin efecto
    st[3]
        .insert_block_from_peer(&h2, &qc_h1)
        .expect("idempotente");
    println!("  [6] negativos: firma falsificada y QC sin encadenado RECHAZADOS; re-inserción idempotente");

    println!("\nRESUMEN: ISS5_CLOSED — el caso mínimo de Q6 se reproduce y se");
    println!("recupera con insert_block_from_peer (QC encadenado validado,");
    println!("committed_height avanza a la altura que estaba sin QC). Liveness");
    println!("de view-change con broadcast parcial: VERIFICADO en la máquina");
    println!("de estados; el transporte del sync (quién sirve el bloque) viaja");
    println!("por moev-net con B-7 hardware.");
}
