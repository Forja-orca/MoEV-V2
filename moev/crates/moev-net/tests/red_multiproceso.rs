// D-19 (iter-10): allows JUSTIFICADOS en tests.
#![allow(clippy::pedantic, clippy::nursery)]
//! T3 (iter-19) — **Red multi-proceso REAL**: cliente, prefill, comité y
//! relay como CUATRO PROCESOS SEPARADOS (binario `moev-proc`, un rol por
//! proceso), comunicados por TCP con protobuf (framing varint-length) —
//! sin memoria compartida ni sockets Unix.
//!
//! Flujo por el wire: el cliente envía 8 chunks de tokens → el relay los
//! atestigua y los enruta al prefill → el prefill aplica los tokens al
//! modelo por el trait `Model` (T1) y firma receipts por etapa del comité →
//! el comité (PROCESO DISTINTO del prefill) verifica la cadena + firmas
//! ed25519 y emite veredictos → el cliente los recibe y imprime
//! `PIPELINE_OK`.
//!
//! Ejecutar: cargo test -p moev-net --test red_multiproceso -- --nocapture

use std::io::{BufRead, BufReader};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

/// Proceso hijo con su stdout en BufReader PERSISTENTE (read_line conserva
/// el buffer entre llamadas — un BufReader nuevo por llamada perdería datos).
struct Proc {
    child: Child,
    out: Option<BufReader<ChildStdout>>,
}

impl Proc {
    fn spawn(cmd: &mut Command) -> Self {
        cmd.stdout(Stdio::piped());
        cmd.stderr(Stdio::piped());
        let mut child = cmd.spawn().expect("spawn del proceso");
        let out = child.stdout.take().map(BufReader::new);
        Self { child, out }
    }

    /// Lee UNA línea del stdout del proceso (vacía si cerró).
    fn line(&mut self) -> String {
        let mut line = String::new();
        if let Some(out) = self.out.as_mut() {
            let _ = out.read_line(&mut line);
        }
        line.trim().to_string()
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn pipeline_cuatro_procesos_por_red() {
    let t0 = Instant::now();
    let bin = env!("CARGO_BIN_EXE_moev-proc");

    // ── (1) RELAY como proceso aparte: descubre su puerto por stdout ──────
    let mut relay = Proc::spawn(Command::new(bin).args(["relay", "--bind", "127.0.0.1:0"]));
    let addr_line = relay.line();
    assert!(
        addr_line.starts_with("RELAY_ADDR=127.0.0.1:"),
        "el relay no reportó su dirección: {addr_line:?}"
    );
    let addr = addr_line.trim_start_matches("RELAY_ADDR=").to_string();
    println!(
        "T3 paso=1 relay_proceso=1 addr={addr} proto=prost_tcp_framing ms={}",
        t0.elapsed().as_millis()
    );

    // ── (2) PREFILL y COMMITTEE como procesos aparte, conectados por red ──
    let mut prefill = Proc::spawn(Command::new(bin).args(["prefill", "--relay", &addr]));
    let mut committee = Proc::spawn(Command::new(bin).args(["committee", "--relay", &addr]));
    println!(
        "T3 paso=2 prefill_proceso=1 committee_proceso=1 claves=seed_determinista ms={}",
        t0.elapsed().as_millis()
    );

    // ── (3) CLIENT como cuarto proceso: 8 chunks → 8 acks → 8 veredictos ──
    let mut client = Proc::spawn(Command::new(bin).args(["client", "--relay", &addr]));
    // el cliente termina cuando recibe los 8 veredictos del comité
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut client_out = String::new();
    loop {
        let line = client.line();
        if !line.is_empty() {
            client_out.push_str(&line);
            client_out.push('\n');
        }
        if client_out.contains("PIPELINE_OK") || client_out.contains("PIPELINE_FAIL") {
            break;
        }
        if Instant::now() > deadline {
            panic!("timeout del cliente (30 s): {client_out}");
        }
        if let Ok(Some(_)) = client.child.try_wait() {
            // salió sin PIPELINE_OK (o con FAIL): también salir del bucle
            break;
        }
    }
    let ecode = client.child.wait().expect("wait client");
    assert!(
        client_out.contains("PIPELINE_OK"),
        "el cliente no reportó PIPELINE_OK: {client_out}"
    );
    assert!(ecode.success(), "exit del cliente no es 0: {ecode}");
    println!("T3 paso=3 cliente_proceso=1 {}", client_out.trim());

    // ── (4) los DEMÁS procesos reportan su rol completado ─────────────────
    // el relay sale al rutear el último mensaje y cierra las conexiones:
    // los roles terminan a su vez → DRENAMOS el stdout completo de cada uno
    // hasta EOF (con deadline de seguridad) antes de afirmar nada
    for (nombre, p) in [("prefill", &mut prefill), ("committee", &mut committee)] {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut out = String::new();
        loop {
            let line = p.line();
            let eof = line.is_empty() && matches!(p.child.try_wait(), Ok(Some(_)));
            if !line.is_empty() {
                out.push_str(&line);
                out.push('\n');
            }
            let marca = if nombre == "prefill" {
                "PREFILL_OK"
            } else {
                "COMMITTEE_OK"
            };
            if out.contains(marca) || eof || Instant::now() > deadline {
                break;
            }
        }
        let marca = if nombre == "prefill" {
            "PREFILL_OK"
        } else {
            "COMMITTEE_OK"
        };
        assert!(out.contains(marca), "{nombre} no completó: {out}");
        println!("T3 paso=4 {nombre}_proceso_completo {}", out.trim());
    }

    println!(
        "T3_RED_MULTIPROCESO_OK procesos=4 (client+prefill+committee+relay) proto=prost_tcp \
         chunks=8 attest_e2e=true receipts_firmados_en_un_proceso_verificados_en_otro=true \
         ms_total={}",
        t0.elapsed().as_millis()
    );
}
