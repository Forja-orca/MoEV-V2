// D-19 (iter-10): `clippy::pedantic`/`nursery` con allow JUSTIFICADO en el
// código de tests: los tests priorizan legibilidad, trazas `--nocapture` y
// aserciones explícitas sobre estilo estricto; el código de biblioteca SÍ
// pasa clippy limpio sin allows.
#![allow(clippy::pedantic, clippy::nursery)]
//! Demo ejecutable de las puertas default-deny (C5): endpoint no autorizado
//! BLOCKED antes de cualquier syscall de red y registrado en el ledger;
//! endpoint autorizado (par del comité declarado) ALLOWED con handshake TCP
//! real. Ejecutar: cargo run --release -p moev-agent --example egress_gate_demo

use moev_agent::egress::{classify_endpoint, EgressDeny, EgressDest};
use moev_agent::ledger::{Ledger, LedgerKind};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

fn main() {
    let mut ledger = Ledger::from_seed([0x5Au8; 32]);
    let mut blocked = 0_u32;
    let mut allowed = 0_u32;

    // ── Test 1: endpoint NO autorizado (example.com:443) ────────────────
    // El gate decide ANTES de cualquier syscall: si niega, no hay connect().
    let committee: Vec<(String, u16)> = vec![]; // allowlist sin example.com
    let verdict = classify_endpoint("example.com", 443, &committee);
    match verdict {
        Err(reason) => {
            ledger.append(
                1_000,
                LedgerKind::EgressDenied {
                    target: "example.com:443".to_string(),
                },
            );
            println!(
                "DOOR_TEST unauthorized host=example.com:443 -> BLOCKED ({reason:?}) registered_in_ledger=true connect_syscall=false"
            );
            blocked += 1;
        }
        Ok(_) => panic!("endpoint no autorizado NO debe pasar la puerta"),
    }

    // ── Test 2: endpoint NO autorizado con puerto raro ──────────────────
    let committee2: Vec<(String, u16)> = vec![("peer1.moev.local".to_string(), 44_301)];
    match classify_endpoint("peer1.moev.local", 8_080, &committee2) {
        Err(EgressDeny::BadPort) => {
            ledger.append(
                1_100,
                LedgerKind::EgressDenied {
                    target: "peer1.moev.local:8080".to_string(),
                },
            );
            println!(
                "DOOR_TEST declared_host_wrong_port host=peer1.moev.local:8080 -> BLOCKED (BadPort) registered_in_ledger=true"
            );
            blocked += 1;
        }
        _ => panic!("puerto no asignado NO debe pasar"),
    }

    // ── Test 3: endpoint AUTORIZADO (par del comité) con TCP real ───────
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind local");
    let port = listener.local_addr().expect("addr").port();
    let committee3 = vec![("127.0.0.1".to_string(), port)];
    match classify_endpoint("127.0.0.1", port, &committee3) {
        Ok(EgressDest::CommitteePeer) => {
            // Gate ALLOW → AHORA sí hay syscall de conexión (handshake real).
            let h = std::thread::spawn(move || {
                let (mut s, _) = listener.accept().expect("accept");
                let mut b = [0_u8; 1];
                s.read_exact(&mut b).expect("leer byte");
                s.write_all(&b).expect("eco");
            });
            let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
            stream.write_all(&[0x42]).expect("escribir");
            let mut back = [0_u8; 1];
            stream.read_exact(&mut back).expect("leer eco");
            h.join().expect("hilo eco");
            assert_eq!(back[0], 0x42, "eco debe volver igual");
            println!(
                "DOOR_TEST authorized host=127.0.0.1:{port} -> ALLOWED (CommitteePeer) tcp_handshake_ok=true echo_ok=true"
            );
            allowed += 1;
        }
        other => panic!("par del comité declarado debe pasar: {other:?}"),
    }

    // ── Verificación del ledger con los descartes registrados ───────────
    let denied = ledger
        .entries()
        .iter()
        .filter(|e| matches!(e.kind, LedgerKind::EgressDenied { .. }))
        .count();
    ledger
        .verify_entries(ledger.entries())
        .expect("ledger debe verificar tras los registros");
    println!(
        "DOORS_RESULT blocked={blocked} allowed={allowed} egress_denied_in_ledger={denied} ledger_chain_ok=true"
    );
    assert_eq!(
        blocked, 2,
        "dos intentos no autorizados deben quedar BLOCKED"
    );
    assert_eq!(allowed, 1, "el par autorizado debe pasar");
    assert_eq!(denied, 2, "los dos descartes deben estar en el ledger");
}
