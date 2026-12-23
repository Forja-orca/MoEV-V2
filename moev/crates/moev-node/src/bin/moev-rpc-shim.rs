//! Sidecar honesto `moev-rpc-shim` (`PR-K`, `iter-68`, endurecido `iter-71`).
//!
//! Comprueba la disponibilidad TCP de un proceso `ggml-rpc-server` **en
//! loopback** (`127.0.0.1` / `::1`) y firma un [`ShardReceiptV2`] (`SHRD2`)
//! etiquetado explícitamente como [`AttestationMode::RpcSidecar`] — dejando
//! constancia criptográfica de que el sidecar NO inspecciona pesos ni KV dentro
//! de `ggml-rpc-server` (nunca se presenta como `NativeFfi`).

#![forbid(unsafe_code)]

#[cfg(feature = "daemon")]
#[allow(clippy::too_many_lines)]
fn main() {
    use ed25519_dalek::SigningKey;
    use moev_core::cluster::{AttestationMode, ShardReceiptV2};
    use moev_core::credit::{HardwareClass, NodeHardware, Rol};
    use moev_node::daemon::config::{decode_hex_32, encode_hex};
    use moev_node::daemon::identity::load_or_create_signing_key;
    use std::net::{SocketAddr, TcpStream};
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    let args: Vec<String> = std::env::args().collect();
    let get = |flag: &str| -> Option<String> {
        args.windows(2).find(|w| w[0] == flag).map(|w| w[1].clone())
    };
    let parse_req = |flag: &str| -> String {
        get(flag).unwrap_or_else(|| {
            eprintln!("ERROR falta argumento obligatorio {flag}");
            std::process::exit(2);
        })
    };
    let Some(rpc_addr_s) = get("--rpc-addr") else {
        eprintln!(
            "uso: moev-rpc-shim --rpc-addr 127.0.0.1:50052 --cluster-id-hex HEX64 --session-id N --node-id N --layer-start A --layer-end B --cu-milli C --work-root-hex HEX64 --data-dir DIR"
        );
        std::process::exit(2);
    };
    let rpc_addr: SocketAddr = rpc_addr_s.parse().unwrap_or_else(|e| {
        eprintln!("ERROR --rpc-addr inválido: {e}");
        std::process::exit(2);
    });
    if !rpc_addr.ip().is_loopback() {
        eprintln!("ERROR seguridad: moev-rpc-shim solo envuelve ggml-rpc-server en loopback");
        std::process::exit(2);
    }
    let cluster_id = decode_hex_32(&parse_req("--cluster-id-hex")).unwrap_or_else(|e| {
        eprintln!("ERROR --cluster-id-hex: {e}");
        std::process::exit(2);
    });
    if cluster_id == [0_u8; 32] {
        eprintln!("ERROR --cluster-id-hex no puede ser todo ceros");
        std::process::exit(2);
    }
    let work_root = decode_hex_32(&parse_req("--work-root-hex")).unwrap_or_else(|e| {
        eprintln!("ERROR --work-root-hex: {e}");
        std::process::exit(2);
    });
    if work_root == [0_u8; 32] {
        eprintln!("ERROR --work-root-hex no puede ser todo ceros");
        std::process::exit(2);
    }
    let session_id: u128 = parse_req("--session-id").parse().unwrap_or_else(|e| {
        eprintln!("ERROR --session-id inválido: {e}");
        std::process::exit(2);
    });
    let node_id: u64 = parse_req("--node-id").parse().unwrap_or_else(|e| {
        eprintln!("ERROR --node-id inválido: {e}");
        std::process::exit(2);
    });
    let layer_start: u16 = parse_req("--layer-start").parse().unwrap_or_else(|e| {
        eprintln!("ERROR --layer-start inválido: {e}");
        std::process::exit(2);
    });
    let layer_end: u16 = parse_req("--layer-end").parse().unwrap_or_else(|e| {
        eprintln!("ERROR --layer-end inválido: {e}");
        std::process::exit(2);
    });
    let cu_milli: u64 = parse_req("--cu-milli").parse().unwrap_or_else(|e| {
        eprintln!("ERROR --cu-milli inválido: {e}");
        std::process::exit(2);
    });
    if layer_start >= layer_end || cu_milli == 0 {
        eprintln!("ERROR exige layer_start < layer_end y cu_milli > 0");
        std::process::exit(2);
    }
    let data_dir = PathBuf::from(parse_req("--data-dir"));
    eprintln!(
        "AVISO: moev-rpc-shim verifica solo conectividad TCP loopback (NO inspecciona pesos ni KV); mode=rpc-sidecar"
    );

    if let Err(e) = TcpStream::connect_timeout(&rpc_addr, Duration::from_secs(2)) {
        eprintln!("ERROR ggml-rpc-server no responde en {rpc_addr}: {e}");
        std::process::exit(1);
    }
    let sk: SigningKey = load_or_create_signing_key(&data_dir).unwrap_or_else(|e| {
        eprintln!("ERROR identidad sidecar: {e}");
        std::process::exit(1);
    });
    let ts_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let rec = ShardReceiptV2::sign(
        cluster_id,
        session_id,
        node_id,
        NodeHardware::new(HardwareClass::Worker8GB, false),
        Rol::Decode,
        layer_start,
        layer_end,
        cu_milli,
        ts_secs,
        work_root,
        AttestationMode::RpcSidecar,
        &sk,
    );
    let encoded = rec.encode();
    println!(
        "{{\"attestation_mode\":\"{}\",\"pubkey_hex\":\"{}\",\"shrd2_hex\":\"{}\"}}",
        AttestationMode::RpcSidecar.as_str(),
        encode_hex(&rec.base.pubkey),
        encode_hex(&encoded),
    );
}

#[cfg(not(feature = "daemon"))]
fn main() {
    eprintln!("ERROR: moev-rpc-shim requiere compilarse con la feature `daemon`");
    std::process::exit(2);
}
