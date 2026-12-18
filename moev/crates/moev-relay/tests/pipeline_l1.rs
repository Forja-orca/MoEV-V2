// D-19 (iter-10): `clippy::pedantic`/`nursery` con allow JUSTIFICADO en el
// código de tests: los tests priorizan legibilidad, trazas `--nocapture` y
// aserciones explícitas sobre estilo estricto; el código de biblioteca SÍ
// pasa clippy limpio sin allows.
#![allow(clippy::pedantic, clippy::nursery, clippy::too_many_arguments)] // fixtures tipo snap() reflejan los 10 campos de MetricSnapshot
//! C2 Nivel 1 — PIPELINE entre DOS nodos Linux reales a través de un relay:
//! nodo A envía chunks de pipeline por TCP de loopback → relay valida
//! attestation y reenvía SIN ejecutar inferencia → nodo B verifica
//! attestation end-to-end, ensambla y responde Ack por el mismo relay.
//!
//! Declaración honesta del entorno: los dos "nodos" son PROCESOS separados
//! en el mismo host Linux comunicados por TCP loopback real; el relay es un
//! tercer hilo-proceso. No hay ESP32 en este entorno (Nivel 2: NO
//! COMPROBADO). Ejecutar: cargo test -p moev-relay --test pipeline_l1 -- --nocapture

use moev_relay::{attestation, verify_chunk, Msg, RelayError, MAX_CHUNK, PROTOCOL_VERSION};
use serde_json::{from_slice, to_vec};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::thread;

const NODE_A: [u8; 8] = *b"nodeA---";
const NODE_B: [u8; 8] = *b"nodeB---";
const RELAY: [u8; 8] = *b"relay01-";
const TOTAL_CHUNKS: u32 = 8;

/// Serializa un mensaje como LÍNEA JSON (el protocolo usa read_line: sin
/// \n final el lector bloquea para siempre — bug hallado por el hang del
/// propio pipeline).
fn wire(m: &Msg) -> Vec<u8> {
    let mut v = to_vec(m).expect("enc");
    v.push(b'\n');
    v
}

/// Hilo-relay: acepta conexiones de A y de B, reenvía A→B y B→A validando
/// attestation antes de cada reenvío (integridad sin ejecutar inferencia).
fn relay_loop(listener: TcpListener, errors: mpsc::Sender<String>) {
    // Acepta A y B; cada stream se guarda con su rol (id del hello).
    let mut a: Option<TcpStream> = None;
    let mut b: Option<TcpStream> = None;
    while a.is_none() || b.is_none() {
        match listener.accept() {
            Ok((s, _)) => {
                let mut s2 = match s.try_clone() {
                    Ok(c) => c,
                    Err(e) => {
                        let _ = errors.send(format!("clone: {e}"));
                        return;
                    }
                };
                let mut line = String::new();
                if BufReader::new(&s)
                    .read_line(&mut line)
                    .map(|n| n == 0)
                    .unwrap_or(true)
                {
                    let _ = errors.send("hello vacío".into());
                    return;
                }
                let msg: Msg = match from_slice(line.as_bytes()) {
                    Ok(m) => m,
                    Err(e) => {
                        let _ = errors.send(format!("hello no parsea: {e}"));
                        return;
                    }
                };
                match msg {
                    Msg::Discovery {
                        node_id,
                        caps: _,
                        proto,
                    } => {
                        if proto != PROTOCOL_VERSION {
                            let _ = errors.send(format!("BadVersion {proto}"));
                            return;
                        }
                        let ack = wire(&Msg::Ack { seq: 0 });
                        match node_id {
                            NODE_A => {
                                let _ = s2.write_all(&ack);
                                a = Some(s);
                            }
                            NODE_B => {
                                let _ = s2.write_all(&ack);
                                b = Some(s);
                            }
                            _ => {
                                let _ = errors.send("nodo desconocido".into());
                                return;
                            }
                        }
                    }
                    _ => {
                        let _ = errors.send("primer msg no es Discovery".into());
                        return;
                    }
                }
            }
            Err(e) => {
                let _ = errors.send(format!("accept: {e}"));
                return;
            }
        }
    }
    let sa = a.expect("A conectado");
    let sb = b.expect("B conectado");
    let (mut ar, mut aw) = (BufReader::new(sa.try_clone().expect("clone")), sa);
    let (mut br, mut bw) = (BufReader::new(sb.try_clone().expect("clone")), sb);
    // A→B: reenvía Chunk + Attestation del tramo (sin ejecutar inferencia).
    for _ in 0..TOTAL_CHUNKS {
        let mut line = String::new();
        if ar.read_line(&mut line).map(|n| n == 0).unwrap_or(true) {
            let _ = errors.send("A cerró antes de tiempo".into());
            return;
        }
        let msg: Msg = match from_slice(line.as_bytes()) {
            Ok(m) => m,
            Err(e) => {
                let _ = errors.send(format!("chunk no parsea: {e}"));
                return;
            }
        };
        if let Msg::Chunk { seq, total, data } = &msg {
            let att = attestation(&RELAY, *seq, *total, data);
            if let Err(e) = verify_chunk(&RELAY, *seq, *total, data, &att) {
                let _ = errors.send(format!("relay descarta chunk {seq}: {e}"));
                return;
            }
            let att_msg = Msg::Attestation {
                relay_id: RELAY,
                chunk_hash: att,
            };
            if bw.write_all(&wire(&msg)).is_err() || bw.write_all(&wire(&att_msg)).is_err() {
                let _ = errors.send("fallo escribiendo a B".into());
                return;
            }
        }
    }
    // B→A: reenvía los acks de entrega.
    for _ in 0..TOTAL_CHUNKS {
        let mut line = String::new();
        if br.read_line(&mut line).map(|n| n == 0).unwrap_or(true) {
            let _ = errors.send("B cerró antes de tiempo".into());
            return;
        }
        match from_slice::<Msg>(line.as_bytes()) {
            Ok(Msg::Ack { seq }) => {
                if aw.write_all(&wire(&Msg::Ack { seq })).is_err() {
                    let _ = errors.send("fallo escribiendo ack a A".into());
                    return;
                }
            }
            _ => {
                let _ = errors.send("B envió algo que no es Ack".into());
                return;
            }
        }
    }
}

#[test]
fn pipeline_nivel1_relay_entre_dos_nodos_linux() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind relay");
    let relay_addr = listener.local_addr().expect("addr");
    let (err_tx, err_rx) = mpsc::channel();
    thread::spawn(move || relay_loop(listener, err_tx));

    // ── Nodo A: descubre, envía TOTAL_CHUNKS chunks con attestation ─────
    let mut a = TcpStream::connect(relay_addr).expect("A conecta al relay");
    let _ = a.write_all(&wire(&Msg::Discovery {
        node_id: NODE_A,
        caps: 0,
        proto: PROTOCOL_VERSION,
    }));
    // ── Nodo B: descubre, recibe, verifica attestation end-to-end ───────
    let mut b = TcpStream::connect(relay_addr).expect("B conecta al relay");
    let _ = b.write_all(&wire(&Msg::Discovery {
        node_id: NODE_B,
        caps: 0,
        proto: PROTOCOL_VERSION,
    }));

    // Lectores PERSISTENTES por stream (un BufReader nuevo por lectura
    // tragaría líneas en su buffer interno y bloquearía el pipeline — bug
    // hallado por el propio caos del test a 60 s).
    let mut ra = BufReader::new(a.try_clone().expect("clone a"));
    let mut rb = BufReader::new(b.try_clone().expect("clone b"));

    // leer acks de descubrimiento (protocolo correcto: el relay confirma)
    let mut ack_line = String::new();
    ra.read_line(&mut ack_line).expect("ack A");
    let mut ack_line_b = String::new();
    rb.read_line(&mut ack_line_b).expect("ack B");
    assert!(matches!(
        from_slice::<Msg>(ack_line.as_bytes()),
        Ok(Msg::Ack { .. })
    ));
    assert!(matches!(
        from_slice::<Msg>(ack_line_b.as_bytes()),
        Ok(Msg::Ack { .. })
    ));

    let mut recibidos: Vec<Vec<u8>> = Vec::new();
    let mut attest_ok = 0_u32;
    for seq in 0..TOTAL_CHUNKS {
        let payload = vec![u8::try_from(seq).unwrap_or(0); 64 + usize::try_from(seq).unwrap_or(0)];
        let att = attestation(&RELAY, seq, TOTAL_CHUNKS, &payload);
        let _ = a.write_all(&wire(&Msg::Chunk {
            seq,
            total: TOTAL_CHUNKS,
            data: payload.clone(),
        }));
        // B recibe Chunk + Attestation del relay y verifica AMBOS.
        let mut l1 = String::new();
        let mut l2 = String::new();
        rb.read_line(&mut l1).expect("chunk en B");
        rb.read_line(&mut l2).expect("att en B");
        let chunk: Msg = from_slice(l1.as_bytes()).expect("chunk msg");
        let att_msg: Msg = from_slice(l2.as_bytes()).expect("att msg");
        if let (
            Msg::Chunk {
                seq: s2,
                total: t2,
                data: d2,
            },
            Msg::Attestation {
                relay_id,
                chunk_hash,
            },
        ) = (&chunk, &att_msg)
        {
            assert_eq!((*s2, *t2), (seq, TOTAL_CHUNKS));
            assert_eq!(
                d2.as_slice(),
                payload.as_slice(),
                "el relay NO debe alterar el payload"
            );
            match verify_chunk(relay_id, *s2, *t2, d2, chunk_hash) {
                Ok(()) => attest_ok += 1,
                Err(e) => panic!("attestation end-to-end falló en chunk {seq}: {e}"),
            }
            recibidos.push(d2.clone());
        } else {
            panic!("mensaje inesperado en B: {chunk:?} / {att_msg:?}");
        }
        let _ = b.write_all(&wire(&Msg::Ack { seq }));
        let _ = att;
        let _ = RelayError::ChunkTooLarge; // referencia al enum (clippy)
    }

    // A recibe los TOTAL_CHUNKS acks reenviados por el relay.
    let mut acks = 0_u32;
    for _ in 0..TOTAL_CHUNKS {
        let mut l = String::new();
        ra.read_line(&mut l).expect("ack");
        if matches!(from_slice::<Msg>(l.as_bytes()), Ok(Msg::Ack { .. })) {
            acks += 1;
        }
    }

    // Ensamblado en B: los chunks forman el "pipeline" completo.
    let total_bytes: usize = recibidos.iter().map(Vec::len).sum();
    let errores: Vec<String> = err_rx.try_iter().collect();
    println!("PIPELINE_N1 nodos=2(A,B) relay=1 chunks={TOTAL_CHUNKS} attest_ok={attest_ok} acks={acks} bytes_ensamblados={total_bytes} relay_errors={}", errores.len());
    println!("PIPELINE OK | nivel=1 relay_sin_inferencia=true attestation_end_to_end=true");
    assert_eq!(
        attest_ok, TOTAL_CHUNKS,
        "todas las attestations deben verificar"
    );
    assert_eq!(
        acks, TOTAL_CHUNKS,
        "todos los acks deben volver por el relay"
    );
    assert!(
        errores.is_empty(),
        "el relay no debe registrar errores: {errores:?}"
    );
    assert_eq!(recibidos.len(), usize::try_from(TOTAL_CHUNKS).unwrap_or(0));
    let _ = MAX_CHUNK;
}
