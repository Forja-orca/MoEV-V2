# API — moev (iter-14)

Superficie pública por crate (los errores completos viven en el `error.rs` /
módulo correspondiente de cada crate; aquí se listan las variantes).

## moev-net — perfil de nodo (protocolo wire)

- `NodeProfile` (protobuf prost): `node_id`(32B), `hardware`, `vram_gb`,
  `rtt_ms`, `tiers`, `asn`, `reliability`.
- `decode_strict(&[u8]) -> Result<NodeProfile, ProfileError>`: validación
  estricta con re-encode canónico (rechaza truncados, ASN 0, bounds
  imposibles). Errores: `TooShort{len,min}` · `Malformed` · `BadNodeId` ·
  `OutOfPhysicalBounds`.

## moev-relay — transporte y attestation de tramo

- `Msg` (serde_json por líneas): `Discovery{node_id,caps,proto}` ·
  `Chunk{seq,total,data}` · `Attestation{relay_id,chunk_hash}` ·
  `Ack{seq}`; `PROTOCOL_VERSION`, `MAX_CHUNK`.
- `attestation(relay_id, seq, total, data)` / `verify_chunk(...)`.
- Errores: `RelayError::{ChunkTooLarge, BadVersion, ...}`.
- Broker de egreso userspace (scripts/t14_broker_tcb.py): protocolo binario
  80B token Ed25519 (nonce 8B + ts 8B + firma 64B) + 6B cabecera dial
  (IPv4 4B + puerto 2B); estados 0x00 DIAL_OK · 0x01 REJECT · 0x02
  REJECT_TOKEN. Allowlist desde artefacto derivado de policy.json (hash
  incrustado; desync → no arranca, D-28).

## moev-dht — tabla de enrutamiento, admisión y attestation ASN

- `RoutingTable`: `insert` · `insert_admitted` · `closest_diverse` ·
  `closest_to` · `bucket_of` · `count_asn_in_bucket` · `len`.
- `admission::{leading_zero_bits, pow_satisfies, mine_nonce}` (PoW).
- `attestation::{AsnAttestation, AsnConsensus, AttestationError}`:
  `issue` · `verify` (fuente única) · `verify_dual` (consenso D-27:
  coincidente→Ok · discrepan→`AsnUncertain{a,b}` · una sola→`LookupFailed` ·
  contra firmado→`AsnSpoof{claimed,actual}`). Errores: `BadSignature` ·
  `Stale{age_ms}` · `NodeIdMismatch` · `AsnSpoof` · `LookupFailed` ·
  `AsnUncertain`.

## moev-core — modelo, comité, receipts, sesión especulativa

- `model::{Model, ModelConfig}`: `from_seed(seed, config, quant_bits)` —
  `None` → master Int8 canónico (S-34); `Some(6)` → draft 6-bit.
- `committee::LocalCommittee`: `new(seed, session_id, k, stage_base, clock)`
  · `assign_slabs(layers)` · `issue_receipt(stage, round, prev, in_root,
  out_root, slots, drafts)` · `public_keys()`.
- `verify::SpeculativeSession`: `run_until(n)` · `run_round()` ·
  `verify_session_chain()` · `verify_with_signatures()` · `issue_anchor(key)`
  · `chain()` · `stats()` (tokens/rounds/alpha/beta/recomputo).
- `receipt::{Receipt, verify_chain, verify_chain_with_keys}`: 59 bytes
  firmados Ed25519; cadena con hash-link BLAKE3 y cobertura por etapa.
- `anchor::{ChainAnchor, session_anchor_key, chain_root}`: ancla firmada de
  la cadena (truncado de cola → rechazo, ISS-1). Errores: `CoreError` y
  `AnchorError`.

## moev-agent — robot MAPE-K y ledger

- `MapeKAgent`: `observe(&MetricSnapshot, node, now_ms) -> Result<Iter,
  MonitorError>`; `Iter.step`: `NoCause` · `WouldExecute` · `Execute` ·
  `GuardFailed` · `EscalateTicket`.
- `metrics::MetricSnapshot` (10 campos con cotas físicas; `MonitorError::
  NonFinite/OutOfRange`).
- `ledger::Ledger`: `from_seed` · `append` · `try_append` · `entries` ·
  `verify_entries` · `from_seed_and_entries`; `LedgerError::BadChain{..}`.
- `rules::classify(snapshot, rules, node)` · `plan::{Planner, PlanStep}`.
- Stages: 1 observe-only · 2 guarded (propuestas `executed=false`) ·
  3 autónomo (reparaciones ejecutadas; peligrosas siempre guardadas).
