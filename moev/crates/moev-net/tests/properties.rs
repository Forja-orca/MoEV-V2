// D-19 (iter-10): `clippy::pedantic`/`nursery` con allow JUSTIFICADO en el
// código de tests: los tests priorizan legibilidad, trazas `--nocapture` y
// aserciones explícitas sobre estilo estricto; el código de biblioteca SÍ
// pasa clippy limpio sin allows.
#![allow(clippy::pedantic, clippy::nursery, clippy::too_many_arguments)] // fixtures tipo snap() reflejan los 10 campos de MetricSnapshot
//! Property tests del plano de control (Fase 2): roundtrip protobuf con
//! mensajes válidos y basura hostil; perfiles y políticas. ≥1000 casos,
//! semilla fija, reducción a 16 bajo Miri (S-35).

use moev_net::control::{ControlHeader, MsgType, PlanProposal, StageAssignment};
use moev_net::profile::{HardwareClass, NodeProfile, PrivacyTier};
use proptest::prelude::*;
use prost::Message as _;

const PROP_SEED: u64 = 0x5EED_2026_1207;
#[cfg(not(miri))]
const PROP_CASES: u32 = 1000;
#[cfg(miri)]
const PROP_CASES: u32 = 16;

fn prop_config() -> ProptestConfig {
    ProptestConfig {
        cases: PROP_CASES,
        rng_seed: proptest::test_runner::RngSeed::Fixed(PROP_SEED),
        ..ProptestConfig::default()
    }
}

proptest! {
    #![proptest_config(prop_config())]

    /// Roundtrip protobuf de una propuesta de plan con K etapas.
    #[test]
    fn prop_plan_roundtrip(k_stages in 1usize..=12usize, session in 0u64..1_000_000u64) {
        let header = ControlHeader {
            version: moev_net::CONTROL_VERSION,
            session_id: session,
            msg_type: MsgType::PlanPropose as i32,
            round: 7,
        };
        // los casts usize→u8/u32 son exactos para k_stages ≤ 12 (acotado)
        #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
        let stages: Vec<StageAssignment> = (0..k_stages)
            .map(|i| StageAssignment {
                node_id: vec![i as u8; 32],
                from_layer: i as u32 * 10,
                to_layer: (i as u32 + 1) * 10,
                tier: PrivacyTier::TierB as u32,
            })
            .collect();
        let plan = PlanProposal { header, stages, k_drafts: 4 };
        let bytes = prost::Message::encode_to_vec(&plan);
        let decoded: PlanProposal = prost::Message::decode(bytes.as_slice()).expect("roundtrip");
        prop_assert_eq!(&decoded, &plan);
        prop_assert_eq!(decoded.stages.len(), k_stages);
    }

    /// Basura hostil: cualquier bytes aleatorio o falla en decode o produce un
    /// mensaje cuyos campos son coherentes con el tipo — nunca pánico.
    #[test]
    fn prop_hostile_decode(data in proptest::collection::vec(any::<u8>(), 0..200)) {
        // idempotencia: lo que decodifica, se re-serializa y re-decodifica igual
        if let Ok(plan) = PlanProposal::decode(data.as_slice()) {
            let re = prost::Message::encode_to_vec(&plan);
            let again: PlanProposal = prost::Message::decode(re.as_slice()).expect("re-decode");
            prop_assert_eq!(&again, &plan);
        }
        // decode exitoso de basura es válido; el rechazo por semántica
        // (versión, firmas) vive en la capa de sesión
        let _ = moev_net::control::Verdict::decode(data.as_slice());
    }

    /// Políticas del perfil: gracia < 50 etapas, elegibilidad a guardián (S-8)
    /// y Tier A nunca en Android (ADR-014).
    #[test]
    fn prop_profile_policies(verified in 0u32..200u32, rtt in 0u32..120u32, rel in 0u32..101u32) {
        let android = NodeProfile {
            node_id: vec![1; 32],
            hardware: HardwareClass::Android as i32,
            vram_gb: 0,
            rtt_ms: rtt,
            tiers: vec![PrivacyTier::TierA as i32, PrivacyTier::TierB as i32],
            reliability: rel,
            verified_stages: verified,
            asn: 100 + rtt,
        };
        prop_assert_eq!(android.in_grace_period(), verified < 50);
        prop_assert!(!android.serves_tier(PrivacyTier::TierA));
        prop_assert!(android.serves_tier(PrivacyTier::TierB));
        prop_assert_eq!(android.guardian_eligible(), rtt <= 45 && rel > 80);
    }
}
