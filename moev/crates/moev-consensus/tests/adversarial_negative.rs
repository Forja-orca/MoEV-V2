// iter-37 FASE 2 (B7): tests adversariales NEGATIVOS de consenso — puerta
// permanente de CI. Cada test falla SIN el fix correspondiente y pasa CON él
// (demostrado en evidence/iter37-b7-adversarial.log, casos "revertir fix →
// el test falla" para P0-1, P1-3 y el sanity ISS-5).
//
// D-19 (iter-10): `clippy::pedantic`/`nursery` con allow JUSTIFICADO en el
// código de tests (legibilidad sobre estilo estricto).
#![forbid(unsafe_code)]
#![allow(clippy::pedantic, clippy::nursery)]

use ed25519_dalek::SigningKey;
use moev_consensus::{
    Block, CommitRule, ConsensusConfig, ConsensusError, HotStuffState, LockedQC, NodeId, Vote,
    HASH_LEN, QC,
};
use std::collections::BTreeMap;

/// Comité de 4 réplicas (n=4, f=1) con claves deterministas (seed = índice).
struct Comite {
    state: HotStuffState,
    keys: Vec<SigningKey>,
}

fn comite(local: NodeId) -> Comite {
    let keys: Vec<SigningKey> = (0..4)
        .map(|i| {
            let mut seed = [0u8; 32];
            seed[..8].copy_from_slice(&(0xA11CE_u64 + i).to_le_bytes());
            SigningKey::from_bytes(&seed)
        })
        .collect();
    let committee: BTreeMap<NodeId, ed25519_dalek::VerifyingKey> = (0..4)
        .map(|i| {
            (
                NodeId(u64::try_from(i).expect("idx")),
                keys[i].verifying_key(),
            )
        })
        .collect();
    let state = HotStuffState::new(
        ConsensusConfig { n: 4, f: 1 },
        committee,
        local,
        keys[local.0 as usize].clone(),
    )
    .expect("comité válido n=4 f=1");
    Comite { state, keys }
}

impl Comite {
    fn vote_from(&self, voter: usize, block_hash: &[u8; HASH_LEN], height: u64) -> Vote {
        Vote::sign(block_hash, height, NodeId(voter as u64), &self.keys[voter])
    }

    fn qc_en_vista(&self, block_hash: &[u8; HASH_LEN], height: u64, view: u64) -> QC {
        QC {
            block: *block_hash,
            height,
            votes: (0..3_usize)
                .map(|voter| {
                    Vote::sign_in_view(
                        block_hash,
                        height,
                        view,
                        NodeId(voter as u64),
                        &self.keys[voter],
                    )
                })
                .collect(),
        }
    }

    /// Lleva `block` (altura 1) hasta QC: propuesta local + votos 1..=2
    /// (quórum 3) procesados por `on_vote` del estado bajo test.
    fn qc_de_altura1(&mut self, payload: [u8; HASH_LEN]) -> [u8; HASH_LEN] {
        let genesis = self.state.install_genesis([0; HASH_LEN]);
        let a = Block {
            height: 1,
            parent: genesis,
            payload_hash: payload,
            proposer: NodeId(0),
        };
        let hash = a.hash();
        let voto_local = self.state.on_proposal(&a).expect("propuesta válida");
        self.state.on_vote(&voto_local).expect("voto local");
        for voter in 1..3_usize {
            let v = self.vote_from(voter, &hash, 1);
            self.state.on_vote(&v).expect("voto válido");
        }
        hash
    }
}

/// P0-1 (iter-37 B1): un fork a la MISMA altura del `high_qc` no puede
/// extenderse. SIN el fix `parent.height <= qc.height && parent != qc.block`
/// este test FALLA (el check antiguo `<` dejaba pasar la cadena del fork).
/// Semántica aplicada: `<=` en vez del `>=` literal de la auditoría — la
/// versión `>=` rompía liveness en ISS-5 (avance honesto más allá del
/// high_qc sin QC aún; ver el comentario en `on_proposal`).
#[test]
fn proposal_extiende_fork_a_high_qc_height_rechazada() {
    let mut c = comite(NodeId(0));
    let hash_a = c.qc_de_altura1([1; HASH_LEN]); // QC sobre A(1) → high_qc(A,1)

    // Fork A'(1, mismo padre génesis, payload distinto) insertado directamente
    // en `blocks` (vía block-sync / réplica comprometida, como en la auditoría).
    let genesis = c
        .state
        .blocks
        .values()
        .find(|b| b.height == 0)
        .expect("génesis")
        .hash();
    let fork = Block {
        height: 1,
        parent: genesis,
        payload_hash: [2; HASH_LEN],
        proposer: NodeId(3),
    };
    c.state.blocks.insert(fork.hash(), fork.clone());

    // C(2, parent=A'): extiende el fork a la altura del high_qc → RECHAZADA.
    let c2 = Block {
        height: 2,
        parent: fork.hash(),
        payload_hash: [3; HASH_LEN],
        proposer: NodeId(3),
    };
    let err = c
        .state
        .on_proposal(&c2)
        .expect_err("el fork a high_qc.height se rechaza");
    assert_eq!(err, ConsensusError::InvalidProposal);

    // Sanidad liveness: extender el bloque CERTIFICADO sí se acepta.
    let ok = Block {
        height: 2,
        parent: hash_a,
        payload_hash: [4; HASH_LEN],
        proposer: NodeId(0),
    };
    assert!(
        c.state.on_proposal(&ok).is_ok(),
        "la cadena honesta sigue viva"
    );
}

/// P1-3 (iter-37 B6): tras formar QC a la altura h, un votante que ya votó
/// NO puede votar de nuevo a esa misma altura (fork). SIN el `voted` map este
/// test FALLA (el bucket `pending` se vacía al formar QC y el re-voto entraba
/// en un bucket nuevo).
#[test]
fn no_doble_voto_misma_altura_tras_qc() {
    let mut c = comite(NodeId(0));
    let hash_a = c.qc_de_altura1([1; HASH_LEN]); // pending[1] se vació al formar QC

    // El bloque fork A'(1): hash distinto (payload distinto), misma altura.
    let genesis = c
        .state
        .blocks
        .values()
        .find(|b| b.height == 0)
        .expect("génesis")
        .hash();
    let fork = Block {
        height: 1,
        parent: genesis,
        payload_hash: [9; HASH_LEN],
        proposer: NodeId(1),
    };

    // ADR-022: un voto sobre un bloque desconocido se rechaza (anti-OOM).
    let re_voto = c.vote_from(1, &fork.hash(), 1);
    assert_eq!(
        c.state.on_vote(&re_voto),
        Err(ConsensusError::InvalidProposal)
    );
    // Insertar el fork en el mapa de bloques conocidos para probar doble voto.
    c.state.blocks.insert(fork.hash(), fork.clone());
    let err = c
        .state
        .on_vote(&re_voto)
        .expect_err("doble voto a la misma altura");
    assert_eq!(err, ConsensusError::BadVoter);

    // Sanidad: el hash del fork difiere del certificado (el voto apunta al fork).
    assert_ne!(fork.hash(), hash_a);
}

/// H-01 / M53-01 (iter-53): la regla de commit por defecto es `TwoChain`
/// (HotStuff-2, `ADR-021`). `OneChain` (`ADR-020`) queda solo como opt-in
/// explícito con advertencia de que no es BFT completo bajo partición y sus 3
/// asunciones históricas siguen documentadas.
#[test]
fn commit_rule_default_two_chain_documentada() {
    // 1. Coherencia de defaults en código (enum y estado).
    assert_eq!(CommitRule::default(), CommitRule::TwoChain);
    let c = comite(NodeId(0));
    assert_eq!(c.state.commit_rule, CommitRule::TwoChain);

    // 2. ADR-021 declara TwoChain como regla por defecto desde iter-53.
    let adr21 = include_str!("../../../docs/ADR-021-hotstuff2-two-chain.md");
    assert!(
        adr21.contains("ADR-021"),
        "el ADR-021 debe existir en docs/"
    );
    assert!(
        adr21.contains("Valor por defecto desde `iter-53`"),
        "el ADR-021 debe declarar TwoChain como default desde iter-53"
    );
    assert!(
        adr21.contains("two-chain"),
        "el ADR-021 debe documentar two-chain"
    );

    // 3. ADR-020 queda superado como default pero mantiene las 3 asunciones
    //    del modo legacy opt-in OneChain y la advertencia explícita.
    let adr20 = include_str!("../../../docs/ADR-020-commit-rule.md");
    assert!(
        adr20.contains("ADR-020"),
        "el ADR-020 debe existir en docs/"
    );
    assert!(
        adr20.contains("Superado como valor por defecto"),
        "el ADR-020 debe marcarse como superado como default"
    );
    assert!(
        adr20.contains("NO es BFT completo bajo partición"),
        "el ADR-020 debe advertir que one-chain no es BFT completo bajo partición"
    );
    for asuncion in [
        "no votan dos veces",
        "No hay QC para forks",
        "no particiona en dos ramas",
    ] {
        assert!(
            adr20.contains(asuncion),
            "asunción legacy ausente en el ADR-020: {asuncion}"
        );
    }

    // 4. `src/lib.rs` fija `TwoChain` como default y retira `dos-cadenas`.
    let src = include_str!("../src/lib.rs");
    assert!(
        src.contains("commit_rule: CommitRule::TwoChain"),
        "HotStuffState::new debe fijar CommitRule::TwoChain por defecto"
    );
    assert!(
        src.contains("NO es BFT completo bajo partición"),
        "new_one_chain debe advertir que one-chain no es BFT completo bajo partición"
    );
    assert!(
        !src.contains("dos-cadenas"),
        "la referencia a 'dos-cadenas' debe estar retirada (P0-2)"
    );
}

/// H-01 / M53-01 (iter-53): `OneChain` (`ADR-020`) sigue accesible solo como
/// opt-in explícito vía `HotStuffState::new_one_chain`.
#[test]
fn one_chain_sigue_siendo_opt_in_explicito() {
    let keys: Vec<SigningKey> = (0..4)
        .map(|i| {
            let mut seed = [0u8; 32];
            seed[..8].copy_from_slice(&(0xD0D_u64 + i).to_le_bytes());
            SigningKey::from_bytes(&seed)
        })
        .collect();
    let committee: BTreeMap<NodeId, ed25519_dalek::VerifyingKey> = (0..4)
        .map(|i| {
            (
                NodeId(u64::try_from(i).expect("idx")),
                keys[i].verifying_key(),
            )
        })
        .collect();
    let st = HotStuffState::new_one_chain(
        ConsensusConfig { n: 4, f: 1 },
        committee,
        NodeId(0),
        keys[0].clone(),
    )
    .expect("opt-in explícito OneChain");
    assert_eq!(st.commit_rule, CommitRule::OneChain);
}

/// H-01 / iter-54a: una réplica bizantina no puede saltar la vista a `u64::MAX`
/// (ni más allá de `FUTURE_VIEW_WINDOW`) y `on_vote` rechaza votos en alturas
/// ya comprometidas cuando `committed_height > 0`.
#[test]
fn apply_view_change_rechaza_salto_futuro_y_on_vote_rechaza_altura_comprometida() {
    let mut c = comite(NodeId(0));
    let genesis = c.state.install_genesis([0; HASH_LEN]);
    let other = comite(NodeId(3));

    for bad_view in [moev_consensus::FUTURE_VIEW_WINDOW + 1, u64::MAX] {
        let vc = other
            .state
            .sign_new_view(bad_view, NodeId(1), &other.keys[3]);
        assert_eq!(
            c.state.apply_view_change(&vc),
            Err(ConsensusError::FutureView)
        );
        assert_eq!(
            c.state.view, 0,
            "la vista no debe saltar con view-change hostil"
        );
    }

    // Avanzar 3 bloques con TwoChain para comprometer h=1 (committed_height == 1).
    let mut parent = genesis;
    for h in 1_u64..=3 {
        let b = Block {
            height: h,
            parent,
            payload_hash: [u8::try_from(h).expect("h"); HASH_LEN],
            proposer: NodeId(0),
        };
        let hb = b.hash();
        c.state.on_proposal(&b).expect("propuesta");
        for voter in 0..3_usize {
            let v = c.vote_from(voter, &hb, h);
            c.state.on_vote(&v).expect("voto");
        }
        parent = hb;
    }
    assert_eq!(c.state.committed_height, 1);
    let old_vote = c.vote_from(3, &[0x77; HASH_LEN], 1);
    assert_eq!(c.state.on_vote(&old_vote), Err(ConsensusError::BadHeight));
}

/// ISS-5 sanity (iter-26): `insert_block_from_peer` rechaza justificaciones
/// sin quórum o con firma inválida. Si esto fallara, la barrera de sync
/// habría desaparecido.
#[test]
fn insert_block_from_peer_qc_invalido_rechazado() {
    let mut c = comite(NodeId(0));
    let genesis = c.state.install_genesis([0; HASH_LEN]);
    let a = Block {
        height: 1,
        parent: genesis,
        payload_hash: [1; HASH_LEN],
        proposer: NodeId(0),
    };
    let hash_a = a.hash();

    // (a) QC con solo 2 votos (< quórum 3) → NoQuorum.
    let qc_corto = QC {
        block: hash_a,
        height: 1,
        votes: vec![c.vote_from(0, &hash_a, 1), c.vote_from(1, &hash_a, 1)],
    };
    let b = Block {
        height: 2,
        parent: hash_a,
        payload_hash: [5; HASH_LEN],
        proposer: NodeId(0),
    };
    let err = c
        .state
        .insert_block_from_peer(&b, &qc_corto)
        .expect_err("QC sin quórum se rechaza");
    assert_eq!(err, ConsensusError::NoQuorum);

    // (b) QC con quórum pero UNA firma inválida → BadSignature.
    let mut voto_falso = c.vote_from(2, &hash_a, 1);
    voto_falso.sig[0] ^= 0xFF;
    let qc_falso = QC {
        block: hash_a,
        height: 1,
        votes: vec![
            c.vote_from(0, &hash_a, 1),
            c.vote_from(1, &hash_a, 1),
            voto_falso,
        ],
    };
    let err = c
        .state
        .insert_block_from_peer(&b, &qc_falso)
        .expect_err("firma inválida en el QC se rechaza");
    assert_eq!(err, ConsensusError::BadSignature);
}

/// iter-42: un único votante bizantino que emite un voto válido por un fork
/// a la altura `h` NO puede paralizar la formación de QC de los honestos
/// (antes `pending` estaba indexado solo por `height` y no por `(height, block)`).
#[test]
fn byzantine_single_fork_vote_does_not_stall_liveness() {
    let mut c = comite(NodeId(0));
    let genesis = c.state.install_genesis([0; HASH_LEN]);
    let honest = Block {
        height: 1,
        parent: genesis,
        payload_hash: [0x11; HASH_LEN],
        proposer: NodeId(0),
    };
    let fork = Block {
        height: 1,
        parent: genesis,
        payload_hash: [0x22; HASH_LEN],
        proposer: NodeId(3),
    };
    assert_ne!(honest.hash(), fork.hash());

    // El bizantino (R3) vota primero por el fork: si es desconocido se rechaza;
    // si es conocido, queda en su propio bucket sin bloquear `honest`.
    let byz_vote = c.vote_from(3, &fork.hash(), 1);
    assert_eq!(
        c.state.on_vote(&byz_vote),
        Err(ConsensusError::InvalidProposal)
    );
    c.state.blocks.insert(fork.hash(), fork.clone());
    assert_eq!(c.state.on_vote(&byz_vote), Ok(None));

    // Ahora los 3 honestos (R0, R1, R2) votan por `honest` → debe formar QC.
    let v0 = c.state.on_proposal(&honest).expect("propuesta honesta");
    assert_eq!(c.state.on_vote(&v0), Ok(None));
    let v1 = c.vote_from(1, &honest.hash(), 1);
    assert_eq!(c.state.on_vote(&v1), Ok(None));
    let v2 = c.vote_from(2, &honest.hash(), 1);
    let qc = c
        .state
        .on_vote(&v2)
        .expect("liveness preservada con 1 voto bizantino de fork")
        .expect("se alcanza quórum 3/4 para el bloque honesto");
    assert_eq!(qc.block, honest.hash());
    assert_eq!(qc.height, 1);
    assert_eq!(qc.votes.len(), 3);
}

/// iter-42: incluso cuando el padre está por encima de `high_qc.height`,
/// una propuesta cuya ascendencia desciende de un fork en `high_qc.height`
/// se rechaza.
#[test]
fn proposal_descendant_of_fork_above_high_qc_rejected() {
    let mut c = comite(NodeId(0));
    let _hash_a = c.qc_de_altura1([1; HASH_LEN]); // high_qc en (A, 1)
    let genesis = c
        .state
        .blocks
        .values()
        .find(|b| b.height == 0)
        .expect("génesis")
        .hash();
    let fork1 = Block {
        height: 1,
        parent: genesis,
        payload_hash: [0xFA; HASH_LEN],
        proposer: NodeId(3),
    };
    let fork2 = Block {
        height: 2,
        parent: fork1.hash(),
        payload_hash: [0xFB; HASH_LEN],
        proposer: NodeId(3),
    };
    c.state.blocks.insert(fork1.hash(), fork1);
    c.state.blocks.insert(fork2.hash(), fork2.clone());

    let tip3 = Block {
        height: 3,
        parent: fork2.hash(),
        payload_hash: [0xFC; HASH_LEN],
        proposer: NodeId(3),
    };
    assert_eq!(
        c.state.on_proposal(&tip3),
        Err(ConsensusError::InvalidProposal)
    );
}

/// iter-46: una réplica bizantina que envía un `ViewChange` correctamente
/// firmado pero con un `high_qc` fabricado (sin quórum o con votos inválidos)
/// a una altura absurda NO puede secuestrar `self.high_qc` ni avanzar `self.view`.
#[test]
fn apply_view_change_rechaza_high_qc_fabricado() {
    let mut c = comite(NodeId(0));
    let _hash_a = c.qc_de_altura1([1; HASH_LEN]);
    let prev_view = c.state.view;
    let prev_qc = c.state.high_qc.clone();

    let other = comite(NodeId(3));
    let mut vc = other
        .state
        .sign_new_view(prev_view + 1, NodeId(1), &other.keys[3]);
    vc.high_qc = Some(QC {
        block: [0xEE; HASH_LEN],
        height: 999_999,
        votes: Vec::new(),
    });

    assert_eq!(
        c.state.apply_view_change(&vc),
        Err(ConsensusError::BadSignature)
    );
    assert_eq!(
        c.state.view, prev_view,
        "la vista no debe mutar ante QC falso"
    );
    assert_eq!(
        c.state.high_qc, prev_qc,
        "high_qc no debe cambiar ante QC fabricado"
    );

    // Firmando explícitamente un high_qc sin quórum -> NoQuorum.
    vc = other
        .state
        .sign_new_view(prev_view + 1, NodeId(1), &other.keys[3]);
    let mut forged_state = other.state.clone();
    forged_state.high_qc = Some(QC {
        block: [0xEE; HASH_LEN],
        height: 999_999,
        votes: Vec::new(),
    });
    let vc_no_quorum = forged_state.sign_new_view(prev_view + 1, NodeId(1), &other.keys[3]);
    assert_eq!(
        c.state.apply_view_change(&vc_no_quorum),
        Err(ConsensusError::NoQuorum)
    );

    // También debe rechazar un QC con quórum nominal pero una firma inválida.
    let fake_hash = [0xDD; HASH_LEN];
    let mut bad_vote = other.vote_from(2, &fake_hash, 999_999);
    bad_vote.sig[0] ^= 0xAA;
    forged_state.high_qc = Some(QC {
        block: fake_hash,
        height: 999_999,
        votes: vec![
            other.vote_from(0, &fake_hash, 999_999),
            other.vote_from(1, &fake_hash, 999_999),
            bad_vote,
        ],
    });
    let vc_bad_qc_sig = forged_state.sign_new_view(prev_view + 1, NodeId(1), &other.keys[3]);
    assert_eq!(
        c.state.apply_view_change(&vc_bad_qc_sig),
        Err(ConsensusError::BadSignature)
    );
    assert_eq!(c.state.view, prev_view);
    assert_eq!(c.state.high_qc, prev_qc);
    let _ = vc;
}

/// iter-46: `on_qc` debe rechazar votos firmados correctamente pero emitidos
/// para una altura distinta de `qc.height`.
#[test]
fn on_qc_rechaza_voto_de_otra_altura() {
    let mut c = comite(NodeId(0));
    let genesis = c.state.install_genesis([0; HASH_LEN]);
    let b = Block {
        height: 1,
        parent: genesis,
        payload_hash: [0x33; HASH_LEN],
        proposer: NodeId(0),
    };
    let h = b.hash();
    let qc = QC {
        block: h,
        height: 2,
        votes: vec![
            c.vote_from(0, &h, 1),
            c.vote_from(1, &h, 1),
            c.vote_from(2, &h, 1),
        ],
    };
    assert_eq!(c.state.on_qc(&qc), Err(ConsensusError::NoQuorum));
    assert!(c.state.high_qc.is_none());
}

/// iter-63 (P0), corregido en iter-83 (`MUT-C1`): si la ronda v=0 no produjo
/// QC, la réplica que firmó B1(h=1) SÍ puede firmar el bloque nuevo B1'(h=1)
/// del líder de v=1 (regla por vista de HotStuff-2/DiemBFT/Aptos). Prohibirlo
/// bloqueaba la liveness: 2f+1 votantes de la ronda fallida no podían certificar
/// ninguna altura nueva. Dentro de la misma vista la equivocación sigue vetada.
#[test]
fn vista_superior_sin_qc_permite_bloque_nuevo_y_veta_equivocacion_en_vista() {
    let mut c = comite(NodeId(1));
    let genesis = c.state.install_genesis([0; HASH_LEN]);
    let b1 = Block {
        height: 1,
        parent: genesis,
        payload_hash: [0x11; HASH_LEN],
        proposer: NodeId(0),
    };
    assert!(c.state.on_proposal(&b1).is_ok());

    // Cambio de vista a v=1 con high_qc=None (simula ataque v=0 -> v=1).
    let vcs: Vec<moev_consensus::ViewChange> = (0..3)
        .map(|i| {
            let mut st = comite(NodeId(i as u64)).state;
            st.install_genesis([0; HASH_LEN]);
            st.sign_new_view(1, NodeId(1), &c.keys[i])
        })
        .collect();
    for vc in &vcs {
        c.state.apply_view_change(vc).expect("VC válido");
    }
    assert_eq!(c.state.view, 1);
    let b1_fork = Block {
        height: 1,
        parent: genesis,
        payload_hash: [0x22; HASH_LEN],
        proposer: NodeId(1),
    };
    let nuevo = c
        .state
        .on_proposal(&b1_fork)
        .expect("vista superior sin QC permite el bloque nuevo del líder");
    assert_eq!(nuevo.block, b1_fork.hash());
    assert_eq!(nuevo.view, 1);
    // El mismo líder no puede proponer un segundo bloque distinto en v=1.
    let b1_fork2 = Block {
        height: 1,
        parent: genesis,
        payload_hash: [0x23; HASH_LEN],
        proposer: NodeId(1),
    };
    assert_eq!(
        c.state.on_proposal(&b1_fork2),
        Err(ConsensusError::BadHeight)
    );
    // Tras votar B1' en v=1, B1 (del líder anterior) se rechaza: no es el
    // líder acordado de v=1 ni un bloque ya votado en esta vista.
    assert_eq!(c.state.on_proposal(&b1), Err(ConsensusError::BadVoter));
}

/// iter-73 (`PR-P`, `MOEV-VOTE-2`): `Vote` liga criptográficamente `view`,
/// `on_vote` acota `vote.view` por `FUTURE_VIEW_WINDOW` y ni `on_vote` ni
/// `on_qc` permiten mezclar votos de vistas distintas en un mismo QC.
#[test]
fn vote_view_binding_impide_replay_y_mezcla_en_qc() {
    let mut c = comite(NodeId(0));
    let genesis = c.state.install_genesis([0; HASH_LEN]);
    let b1 = Block {
        height: 1,
        parent: genesis,
        payload_hash: [0x33; HASH_LEN],
        proposer: NodeId(0),
    };
    let h1 = b1.hash();
    let v0 = c.state.on_proposal(&b1).expect("propuesta válida");
    assert_eq!(v0.view, 0);

    // 1. Replay de firma view=0 con view=1 falla verificación estricta.
    let mut forged = v0.clone();
    forged.view = 1;
    assert_eq!(
        forged.verify(&c.keys[0].verifying_key()),
        Err(ConsensusError::BadSignature)
    );

    // 2. Vista futura fuera de FUTURE_VIEW_WINDOW rechazada.
    let far_v = Vote::sign_in_view(
        &h1,
        1,
        moev_consensus::FUTURE_VIEW_WINDOW + 1,
        NodeId(1),
        &c.keys[1],
    );
    assert_eq!(c.state.on_vote(&far_v), Err(ConsensusError::FutureView));

    // 3. on_qc rechaza QC que mezcle votos de vista 0 y vista 1.
    let v1_same_view = Vote::sign_in_view(&h1, 1, 0, NodeId(1), &c.keys[1]);
    let v2_other_view = Vote::sign_in_view(&h1, 1, 1, NodeId(2), &c.keys[2]);
    let mixed_qc = QC {
        block: h1,
        height: 1,
        votes: vec![v0.clone(), v1_same_view.clone(), v2_other_view.clone()],
    };
    assert_eq!(c.state.on_qc(&mixed_qc), Err(ConsensusError::NoQuorum));

    // 4. on_vote separa buckets por vista: 2 votos en v=0 + 1 en v=1 no forman QC.
    assert!(c.state.on_vote(&v0).expect("v0").is_none());
    assert!(c.state.on_vote(&v1_same_view).expect("v1").is_none());
    assert!(c
        .state
        .on_vote(&v2_other_view)
        .expect("v2 en v=1")
        .is_none());
    assert!(c.state.high_qc.is_none());
}

/// iter-73 (`PR-P`, regresión de liveness): si `0` y `1` votan `B1` en `v=0`
/// (sin quórum), tras view-change a `v=1` con `high_qc=None` deben poder
/// re-votar el **mismo** `B1` en `v=1` y formar QC, sin permitir equivocación.
#[test]
fn repropuesta_mismo_bloque_tras_view_change_alcanza_quorum_sin_deadlock() {
    let mut c = comite(NodeId(0));
    let genesis = c.state.install_genesis([0; HASH_LEN]);
    let b1 = Block {
        height: 1,
        parent: genesis,
        payload_hash: [0x44; HASH_LEN],
        proposer: NodeId(0),
    };
    let h1 = b1.hash();
    let v0_v0 = c.state.on_proposal(&b1).expect("propuesta v0");
    let v1_v0 = Vote::sign_in_view(&h1, 1, 0, NodeId(1), &c.keys[1]);
    assert!(c.state.on_vote(&v0_v0).expect("v0 en v0").is_none());
    assert!(c.state.on_vote(&v1_v0).expect("v1 en v0").is_none());

    // Cambio de vista a v=1 con high_qc=None.
    let vcs: Vec<moev_consensus::ViewChange> = (0..3)
        .map(|i| {
            let mut st = comite(NodeId(i as u64)).state;
            st.install_genesis([0; HASH_LEN]);
            st.sign_new_view(1, NodeId(1), &c.keys[i])
        })
        .collect();
    for vc in &vcs {
        c.state.apply_view_change(vc).expect("VC válido");
    }
    assert_eq!(c.state.view, 1);

    // La misma vista v=0 no admite un bloque distinto del mismo votante.
    let b1_fork = Block {
        height: 1,
        parent: genesis,
        payload_hash: [0x55; HASH_LEN],
        proposer: NodeId(1),
    };
    c.state.blocks.insert(b1_fork.hash(), b1_fork.clone());
    let equiv_misma_vista = Vote::sign_in_view(&b1_fork.hash(), 1, 0, NodeId(0), &c.keys[0]);
    assert_eq!(
        c.state.on_vote(&equiv_misma_vista),
        Err(ConsensusError::BadVoter)
    );

    // Re-votar el MISMO B1 en v=1 sí forma QC (sin deadlock).
    let v0_v1 = c.state.on_proposal(&b1).expect("repropuesta B1 en v1");
    assert_eq!(v0_v1.view, 1);
    let v1_v1 = Vote::sign_in_view(&h1, 1, 1, NodeId(1), &c.keys[1]);
    let v2_v1 = Vote::sign_in_view(&h1, 1, 1, NodeId(2), &c.keys[2]);
    assert!(c.state.on_vote(&v0_v1).expect("v0 en v1").is_none());
    assert!(c.state.on_vote(&v1_v1).expect("v1 en v1").is_none());
    let qc = c
        .state
        .on_vote(&v2_v1)
        .expect("v2 en v1")
        .expect("quórum 3/3 en v=1");
    assert_eq!(qc.block, h1);
    assert!(qc.votes.iter().all(|v| v.view == 1));
    // Regresión de vista tras votar en v=1 sigue rechazada.
    assert_eq!(c.state.on_vote(&v0_v0), Err(ConsensusError::BadVoter));
}

/// iter-83 (`MUT-C1`): el receptor acepta el voto de un votante por un bloque
/// distinto a la misma altura en una vista estrictamente superior (la ronda
/// anterior no formó QC) y ese voto cuenta para el QC de la vista nueva.
#[test]
fn on_vote_acepta_bloque_distinto_en_vista_superior_y_forma_qc() {
    let mut c = comite(NodeId(2));
    let genesis = c.state.install_genesis([0; HASH_LEN]);
    let b_a = Block {
        height: 1,
        parent: genesis,
        payload_hash: [0x61; HASH_LEN],
        proposer: NodeId(0),
    };
    let b_b = Block {
        height: 1,
        parent: genesis,
        payload_hash: [0x62; HASH_LEN],
        proposer: NodeId(1),
    };
    c.state.blocks.insert(b_a.hash(), b_a.clone());
    c.state.blocks.insert(b_b.hash(), b_b.clone());
    // Ronda v=0: dos votos por A (sin quórum 3/4).
    for voter in 0..2_usize {
        let v = Vote::sign_in_view(&b_a.hash(), 1, 0, NodeId(voter as u64), &c.keys[voter]);
        assert!(c.state.on_vote(&v).expect("voto A v0").is_none());
    }
    // Ronda v=1: los mismos votantes cambian a B (permitido por vista).
    let v0_b = Vote::sign_in_view(&b_b.hash(), 1, 1, NodeId(0), &c.keys[0]);
    let v1_b = Vote::sign_in_view(&b_b.hash(), 1, 1, NodeId(1), &c.keys[1]);
    assert!(c.state.on_vote(&v0_b).expect("voto B v1 de 0").is_none());
    assert!(c.state.on_vote(&v1_b).expect("voto B v1 de 1").is_none());
    let qc = c
        .state
        .on_vote(&Vote::sign_in_view(
            &b_b.hash(),
            1,
            1,
            NodeId(2),
            &c.keys[2],
        ))
        .expect("voto B v1 de 2")
        .expect("quórum 3/4 en v=1");
    assert_eq!(qc.block, b_b.hash());
    assert_eq!(qc.height, 1);
    assert!(qc.votes.iter().all(|v| v.view == 1));
}

/// iter-84 (`MUT-C2`, ADR-031): con dos QCs conflictivos a la misma altura
/// cuyos padres difieren, el lock debe guardar la vista del QC que lo fijó y
/// ser reemplazado por el QC de vista estrictamente mayor. Antes del fix el
/// lock `(hash, altura)` se quedaba en el padre de la rama vieja y rechazaba
/// la cadena del QC más reciente (halt de liveness tras view-change).
#[test]
fn qc_conflictivo_misma_altura_de_vista_mayor_reemplaza_lock_y_converge() {
    let mut c = comite(NodeId(0));
    let genesis = c.state.install_genesis([0; HASH_LEN]);
    // Rama A (vista 0): A1(h1) y A2(h2) certificados; lock = A1(vista 0).
    let a1 = Block {
        height: 1,
        parent: genesis,
        payload_hash: [0x71; HASH_LEN],
        proposer: NodeId(0),
    };
    let a2 = Block {
        height: 2,
        parent: a1.hash(),
        payload_hash: [0x72; HASH_LEN],
        proposer: NodeId(0),
    };
    let (a1h, a2h) = (a1.hash(), a2.hash());
    c.state.blocks.insert(a1h, a1.clone());
    c.state.blocks.insert(a2h, a2.clone());
    c.state
        .on_qc(&c.qc_en_vista(&a1h, 1, 0))
        .expect("QC A1 vista 0");
    c.state
        .on_qc(&c.qc_en_vista(&a2h, 2, 0))
        .expect("QC A2 vista 0");
    assert_eq!(
        c.state.locked,
        Some(LockedQC {
            hash: a1h,
            height: 1,
            view: 0
        })
    );
    assert_eq!(c.state.committed_height, 0);

    // Rama B conflictiva con QC(B2) en vista 1 (mayor): el lock debe pasar a
    // B1 con vista 1, no quedarse anclado en A1.
    let b1 = Block {
        height: 1,
        parent: genesis,
        payload_hash: [0x73; HASH_LEN],
        proposer: NodeId(1),
    };
    let b2 = Block {
        height: 2,
        parent: b1.hash(),
        payload_hash: [0x74; HASH_LEN],
        proposer: NodeId(1),
    };
    let (b1h, b2h) = (b1.hash(), b2.hash());
    c.state.blocks.insert(b1h, b1.clone());
    c.state.blocks.insert(b2h, b2.clone());
    c.state
        .on_qc(&c.qc_en_vista(&b2h, 2, 1))
        .expect("QC B2 vista 1");
    assert_eq!(
        c.state.locked,
        Some(LockedQC {
            hash: b1h,
            height: 1,
            view: 1
        })
    );
    assert_eq!(c.state.high_qc.as_ref().map(|q| q.block), Some(b2h));

    // View-change a v=1 con líder 1: la propuesta B3 que extiende B2 pasa
    // SafeNode y el QC(B3) compromete B1 (la rama B sustituye a la no
    // comprometida A en altura 1).
    let vcs: Vec<moev_consensus::ViewChange> = (0..3_usize)
        .map(|i| {
            let mut st = comite(NodeId(i as u64)).state;
            st.install_genesis([0; HASH_LEN]);
            st.sign_new_view(1, NodeId(1), &c.keys[i])
        })
        .collect();
    for vc in &vcs {
        c.state.apply_view_change(vc).expect("VC a v=1");
    }
    let b3 = Block {
        height: 3,
        parent: b2h,
        payload_hash: [0x75; HASH_LEN],
        proposer: NodeId(1),
    };
    let voto = c
        .state
        .on_proposal(&b3)
        .expect("B3 extiende el lock B1 actualizado");
    assert_eq!(voto.block, b3.hash());
    c.state
        .on_qc(&c.qc_en_vista(&b3.hash(), 3, 1))
        .expect("QC B3 vista 1");
    assert_eq!(
        c.state.locked,
        Some(LockedQC {
            hash: b2h,
            height: 2,
            view: 1
        })
    );
    assert_eq!(c.state.committed_height, 1);
    assert_eq!(c.state.committed.get(&1), Some(&b1h));
}

/// iter-84 (`MUT-C2`): un QC conflictivo a la misma altura con vista MENOR o
/// IGUAL no reemplaza el lock de vista mayor; la cadena del fork viejo sigue
/// vetada por `high_qc`/`locked`.
#[test]
fn qc_conflictivo_misma_altura_de_vista_menor_no_reemplaza_lock() {
    let mut c = comite(NodeId(0));
    let genesis = c.state.install_genesis([0; HASH_LEN]);
    let a1 = Block {
        height: 1,
        parent: genesis,
        payload_hash: [0x81; HASH_LEN],
        proposer: NodeId(0),
    };
    let a2 = Block {
        height: 2,
        parent: a1.hash(),
        payload_hash: [0x82; HASH_LEN],
        proposer: NodeId(0),
    };
    c.state.blocks.insert(a1.hash(), a1.clone());
    c.state.blocks.insert(a2.hash(), a2.clone());
    c.state
        .on_qc(&c.qc_en_vista(&a1.hash(), 1, 2))
        .expect("QC A1 vista 2");
    c.state
        .on_qc(&c.qc_en_vista(&a2.hash(), 2, 2))
        .expect("QC A2 vista 2");
    let lock_previo = c.state.locked;
    assert_eq!(
        lock_previo,
        Some(LockedQC {
            hash: a1.hash(),
            height: 1,
            view: 2
        })
    );

    let b1 = Block {
        height: 1,
        parent: genesis,
        payload_hash: [0x83; HASH_LEN],
        proposer: NodeId(1),
    };
    let b2 = Block {
        height: 2,
        parent: b1.hash(),
        payload_hash: [0x84; HASH_LEN],
        proposer: NodeId(1),
    };
    c.state.blocks.insert(b1.hash(), b1.clone());
    c.state.blocks.insert(b2.hash(), b2.clone());
    c.state
        .on_qc(&c.qc_en_vista(&b2.hash(), 2, 1))
        .expect("QC B2 vista 1");
    assert_eq!(c.state.locked, lock_previo, "vista 1 < lock vista 2");
    let b3 = Block {
        height: 3,
        parent: b2.hash(),
        payload_hash: [0x85; HASH_LEN],
        proposer: NodeId(1),
    };
    assert_eq!(
        c.state.on_proposal(&b3),
        Err(ConsensusError::InvalidProposal)
    );
}
