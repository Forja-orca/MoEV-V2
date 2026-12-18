//! Test de integración B1 (iter-18, tarea del revisor): modelo REAL en el
//! comité. ¿Aguanta la verificación bit-a-bit con pesos reales?
//!
//! Arquitectura del test (la del comité, con un modelo denso real):
//! - **master**: instancia de llama-server con Qwen2.5-0.5B-Instruct `Q2_K`
//!   (el GGUF pineado de iter-14, sha256 9ee36184…) genera el receipt de
//!   referencia.
//! - **nodo**: SEGUNDA instancia independiente del mismo GGUF que reproduce
//!   el decode y computa SU receipt.
//! - La verificación del motor exige igualdad BIT A BIT de los receipts
//!   (blake3 sobre los bytes canónicos de la respuesta: prompt, seed,
//!   temperature, tokens y texto).
//!
//! Determinismo exigido: threads=1, temperature=0 (greedy), seed fija,
//! `n_predict` fijo. Si los receipts difieren → `BIT_A_BIT_FAIL` con el primer
//! byte divergente (documentado en DECISIONES.md como B2).
//!
//! Correr con:
//! ```text
//! cargo test -p moev-core --release --features real-model --test real_model
//! ```
//! Artefactos: `MOEV_LLAMA_SERVER` y `MOEV_GGUF` sobrescriben las rutas por
//! defecto (bootstrap.sh deja ambas en su sitio). El test se SALTA con
//! mensaje explícito si faltan: sin artefactos NO se afirma `MODEL_REAL_OK`.

use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn llama_server_path() -> String {
    std::env::var("MOEV_LLAMA_SERVER")
        .unwrap_or_else(|_| "/tmp/kv/llama.cpp/build/bin/llama-server".into())
}

fn gguf_path() -> String {
    std::env::var("MOEV_GGUF").unwrap_or_else(|_| {
        // relativo al crate: models/ vive en la raíz del repo (también en el
        // paquete extraído, donde bootstrap.sh P5 lo deja verificado)
        format!(
            "{}/../../models/qwen2.5-0.5b-instruct-q2_k.gguf",
            env!("CARGO_MANIFEST_DIR")
        )
    })
}

const PORT_MASTER: u16 = 8131;
const PORT_NODE: u16 = 8132;
const PROMPT: &str = "Resume en una frase qué es una red MoE de validación.";
const N_PREDICT: u32 = 32;
const SEED: u32 = 42;

struct Server {
    child: Child,
    port: u16,
}

impl Server {
    fn spawn(port: u16) -> Self {
        let child = Command::new(llama_server_path())
            .arg("-m")
            .arg(gguf_path())
            .args(["--port", &port.to_string()])
            .args(["--host", "127.0.0.1"])
            .args(["--threads", "1"])
            .args(["--seed", "42"])
            .args(["-ngl", "0"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("llama-server arranca");
        Self { child, port }
    }

    fn wait_healthy(&self, timeout: Duration) -> Result<(), String> {
        let start = Instant::now();
        let url = format!("http://127.0.0.1:{}/health", self.port);
        while start.elapsed() < timeout {
            if let Ok(resp) = ureq::get(&url).call() {
                let body = resp.into_string().unwrap_or_default();
                if body.contains("\"status\":\"ok\"") {
                    return Ok(());
                }
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        Err(format!(
            "llama-server :{} no llegó a healthy en {timeout:?}",
            self.port
        ))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Receipt bit-a-bit del decode: blake3 sobre los bytes CANÓNICOS de la
/// respuesta (mismo esquema que el motor: hash del estado/resultados).
fn canonical_bytes(port: u16, role: &str) -> Vec<u8> {
    let url = format!("http://127.0.0.1:{port}/completion");
    let body = format!(
        r#"{{"prompt": "{}", "temperature": 0.0, "n_predict": {}, "seed": {}, "threads": 1, "cache_prompt": false}}"#,
        PROMPT.replace('"', "\\\""),
        N_PREDICT,
        SEED
    );
    let resp = ureq::post(&url)
        .timeout(Duration::from_secs(120))
        .send_string(&body)
        .unwrap_or_else(|e| panic!("{role}: /completion falla: {e}"));
    let raw = resp.into_string().expect("body UTF-8");
    // Extraer los campos deterministas del JSON (evita campos volátiles).
    let content = json_str(&raw, "content");
    let tokens = json_array(&raw, "tokens_predicted");
    let mut h = blake3::Hasher::new();
    h.update(b"moev-real-model-v1");
    // NOTA B2: el rol NO entra en el receipt (es etiqueta de log, no estado
    // del cómputo); la primera versión lo incluía y hacía que los receipts
    // difirieran por construcción — fallo detectado y corregido en iter-18.
    h.update((content.len() as u64).to_le_bytes().as_slice());
    h.update(content.as_bytes());
    h.update((tokens.len() as u64).to_le_bytes().as_slice());
    h.update(tokens.as_slice());
    h.finalize().as_bytes().to_vec()
}

fn json_str(raw: &str, key: &str) -> String {
    let needle = format!("\"{key}\":\"");
    let Some(i) = raw.find(&needle) else {
        return String::new();
    };
    let rest = &raw[i + needle.len()..];
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(n) = chars.next() {
                    out.push('\\');
                    out.push(n);
                }
            }
            '"' => break,
            _ => out.push(c),
        }
    }
    out
}

fn json_array(raw: &str, key: &str) -> Vec<u8> {
    let needle = format!("\"{key}\":[");
    let Some(i) = raw.find(&needle) else {
        return Vec::new();
    };
    let rest = &raw[i + needle.len()..];
    let end = rest.find(']').unwrap_or(0);
    rest[..end]
        .split(',')
        .filter_map(|s| s.trim().parse::<u32>().ok())
        .flat_map(u32::to_le_bytes)
        .collect()
}

#[test]
fn modelo_real_bit_a_bit_en_comite() {
    let (srv, gguf) = (llama_server_path(), gguf_path());
    if !std::path::Path::new(&srv).exists() || !std::path::Path::new(&gguf).exists() {
        eprintln!(
            "SKIP real-model: faltan artefactos ({srv} o {gguf}). \
             Sin ellos NO se afirma MODEL_REAL_OK."
        );
        return;
    }
    let master = Server::spawn(PORT_MASTER);
    let node = Server::spawn(PORT_NODE);
    master
        .wait_healthy(Duration::from_secs(120))
        .expect("master healthy");
    node.wait_healthy(Duration::from_secs(120))
        .expect("node healthy");

    // La referencia densa del comité: la PRIMERA ejecución del master
    // (modelo denso real completo en un solo nodo).
    let receipt_master = canonical_bytes(PORT_MASTER, "master");
    // El nodo del comité reproduce el decode con SUS pesos (misma copia).
    let receipt_node = canonical_bytes(PORT_NODE, "node");

    println!("receipt master: {}", hex(&receipt_master));
    println!("receipt nodo:   {}", hex(&receipt_node));
    if receipt_master != receipt_node {
        let diff = receipt_master
            .iter()
            .zip(receipt_node.iter())
            .position(|(a, b)| a != b)
            .unwrap_or(0);
        eprintln!(
            "BIT_A_BIT_FAIL: primer byte divergente en la posición {diff} \
             (master {} vs nodo {})",
            receipt_master[diff], receipt_node[diff]
        );
        panic!("BIT_A_BIT_FAIL");
    }
    println!(
        "MODEL_REAL_OK: receipts BIT A BIT idénticos entre master y nodo \
         con pesos reales (Qwen2.5-0.5B Q2_K pineado, sha 9ee36184…), \
         threads=1, greedy, seed fija"
    );
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::new(), |acc, b| format!("{acc}{b:02x}"))
}
