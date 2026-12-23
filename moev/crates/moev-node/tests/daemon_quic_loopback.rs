//! Test E2E real multi-nodo loopback de `moev daemon` (`PR-J`, `iter-67`).
//!
//! Arranca 4 instancias reales de `moev daemon` (`n = 4, f = 1`) sobre
//! **QUIC mTLS Ed25519** en loopback (`127.0.0.1`), verifica:
//! 1. Handshake mTLS con `PeerTrust::Allowlist` (un 5.º peer no autorizado es rechazado).
//! 2. Descubrimiento DHT firmado (`node_id == blake3(vk)` + `PoW`).
//! 3. Verificación relay E2E Ed25519 + rechazo de replay y mutación.
//! 4. Consenso `HotStuff-2` (`TwoChain`) compromete `>= 2` alturas en los 4 nodos.
//! 5. Persistencia atómica y verificación criptográfica de `agent-ledger.json`.

#![cfg(feature = "daemon")]

use ed25519_dalek::SigningKey;
use moev_agent::ledger::{Ledger, LedgerKind};
use moev_dht::admission::AdmissionPolicy;
use moev_net::quic_config::{build_endpoint_with_identity, PeerTrust, MOEV_QUIC_SNI};
use moev_node::daemon::config::{encode_hex, DaemonConfig, PeerConfig};
use moev_node::daemon::relay_task::SignedRelayChunk;
use moev_node::daemon::spawn_daemon;
use moev_node::daemon::transport::{send_envelope, KIND_RELAY_CHUNK};
use std::net::SocketAddr;
use std::time::Duration;

#[allow(clippy::too_many_lines)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn daemon_cuatro_nodos_quic_mtls_commit_dht_relay_y_ledger() {
    assert_eq!(AdmissionPolicy::production().pow_bits, 12);

    let tmp_root = std::env::temp_dir().join(format!("moev-daemon-prj-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_root);
    std::fs::create_dir_all(&tmp_root).expect("tmp");

    let keys: Vec<SigningKey> = (0..4_u64)
        .map(|i| SigningKey::from_bytes(&[u8::try_from(0x30 + i).expect("u8"); 32]))
        .collect();

    // Reservar 4 puertos UDP loopback distintos antes de levantar el comité.
    let mut addrs: Vec<SocketAddr> = Vec::with_capacity(4);
    {
        let mut socks = Vec::new();
        for _ in 0..4 {
            let s = std::net::UdpSocket::bind("127.0.0.1:0").expect("udp bind");
            addrs.push(s.local_addr().expect("addr"));
            socks.push(s);
        }
        drop(socks);
    }

    let peers: Vec<PeerConfig> = (0..4_u64)
        .map(|i| PeerConfig {
            node_id: i,
            addr: addrs[usize::try_from(i).expect("idx")],
            pubkey_hex: encode_hex(
                keys[usize::try_from(i).expect("idx")]
                    .verifying_key()
                    .as_bytes(),
            ),
        })
        .collect();

    let mut handles = Vec::new();
    for i in 0..4_u64 {
        let idx = usize::try_from(i).expect("idx");
        let cfg = DaemonConfig {
            node_id: i,
            bind: addrs[idx],
            data_dir: tmp_root.join(format!("node-{i}")),
            peers: peers.clone(),
            committee_f: 1,
            pow_bits: 4, // Rápido para test determinista; producción usa AdmissionPolicy::production() = 12.
            max_per_asn_per_bucket: 4,
            asn: 64_512 + u32::try_from(i).expect("u32"),
            enable_public_asn_lookup: false,
            agent_stage: 1,
            target_commits: 2,
            view_timeout_ms: 2_000,
        };
        let h = spawn_daemon(&cfg, keys[idx].clone()).expect("spawn_daemon");
        handles.push(h);
    }

    // Enviar desde el peer 1 un chunk relay válido, su replay y una mutación.
    let client_ep = build_endpoint_with_identity(
        "127.0.0.1:0".parse().expect("addr"),
        &keys[1],
        PeerTrust::AnyVerifiedEd25519,
    )
    .expect("client_ep");
    let chunk = SignedRelayChunk::sign(&keys[1], 42, [7; 8], 0, 2, b"kv-chunk-ok".to_vec());
    let chunk_bytes = serde_json::to_vec(&chunk).expect("json");
    let mut tampered = chunk.clone();
    tampered.data[0] ^= 0xff;
    let tampered_bytes = serde_json::to_vec(&tampered).expect("json");

    send_envelope(&client_ep, addrs[0], KIND_RELAY_CHUNK, chunk_bytes.clone())
        .await
        .expect("send valid");
    send_envelope(&client_ep, addrs[0], KIND_RELAY_CHUNK, chunk_bytes)
        .await
        .expect("send replay");
    send_envelope(&client_ep, addrs[0], KIND_RELAY_CHUNK, tampered_bytes)
        .await
        .expect("send tampered");

    // Verificar que un 5.º peer no autorizado no puede abrir/usar stream (rechazado por mTLS TLS 1.3).
    let rogue_key = SigningKey::from_bytes(&[0xFE; 32]);
    let rogue_ep = build_endpoint_with_identity(
        "127.0.0.1:0".parse().expect("addr"),
        &rogue_key,
        PeerTrust::AnyVerifiedEd25519,
    )
    .expect("rogue_ep");
    let rogue_accepted = match rogue_ep
        .connect(addrs[0], MOEV_QUIC_SNI)
        .expect("connect rogue")
        .await
    {
        Err(_) => false,
        Ok(c) => tokio::time::timeout(Duration::from_secs(2), async {
            let (mut s, mut r) = c.open_bi().await.map_err(|e| e.to_string())?;
            s.write_all(&[0x00]).await.map_err(|e| e.to_string())?;
            let mut b = [0_u8; 1];
            r.read_exact(&mut b).await.map_err(|e| e.to_string())?;
            Ok::<(), String>(())
        })
        .await
        .is_ok_and(|res| res.is_ok()),
    };
    assert!(
        !rogue_accepted,
        "rogue fuera de allowlist no debe poder enviar datos al daemon"
    );

    // Esperar a que los 4 nodos alcancen target_commits = 2 con timeout duro.
    let mut snaps = Vec::new();
    for h in handles {
        let snap = tokio::time::timeout(Duration::from_secs(15), h.join())
            .await
            .expect("timeout esperando commit daemon")
            .expect("daemon terminó con error");
        snaps.push(snap);
    }
    client_ep.close(0_u32.into(), b"done");
    rogue_ep.close(0_u32.into(), b"done");

    for (i, s) in snaps.iter().enumerate() {
        assert!(
            s.committed_height >= 2,
            "nodo {i} no alcanzó committed_height >= 2: {s:?}"
        );
        assert!(
            s.dht_len >= 1,
            "nodo {i} debería haber admitido al menos 1 par DHT firmado: {s:?}"
        );
    }
    assert_eq!(snaps[0].relay_accepted, 1, "chunk E2E válido aceptado");
    assert_eq!(snaps[0].relay_rejected, 2, "replay y mutación rechazados");

    // Verificar persistencia atómica y firmas criptográficas de agent-ledger.json.
    for (i, key) in keys.iter().enumerate() {
        let path = tmp_root.join(format!("node-{i}")).join("agent-ledger.json");
        let loaded =
            Ledger::load_or_create_json(key.to_bytes(), &path).expect("ledger firmado válido");
        let commits = loaded
            .entries()
            .iter()
            .filter(|e| matches!(e.kind, LedgerKind::ConsensusCommit { .. }))
            .count();
        assert!(commits >= 2, "nodo {i} ledger commits={commits}");
    }

    let _ = std::fs::remove_dir_all(&tmp_root);
}
