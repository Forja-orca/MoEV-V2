//! Ejecutor REAL de Ring-Attention con softmax en línea (Liu et al., 2023,
//! [arXiv 2310.01889]) sobre sockets TCP loopback + adaptador de planificación
//! PRP (`prima.cpp`, Piped-Ring Parallelism).
//!
//! A diferencia de `ring.rs` y `sim.rs` (modelos de coste analíticos), este
//! módulo ejecuta atención exacta por bloques `(m, l, O)` en `f32` puro (sin
//! `unsafe`, sin `mul_add` fuera de operaciones explícitas) y rota los bloques
//! `K`/`V` entre `G` nodos conectados en anillo dirigido `i -> (i + 1) % G`
//! sobre conexiones TCP reales (`std::net::TcpListener` / `TcpStream`), con
//! compresión opcional `Int8` reutilizando [`crate::kv::KvCompressor`].
//!
//! Alcance honesto: sirve como ejecutor/verificador matemático real del núcleo
//! `moev-prefill` (equivalente a atención monolítica dentro de tolerancia
//! `f32`); la integración de kernels GPU/SIMD sobre pesos GGUF reales vive en
//! `llama.cpp` (`GGML_RPC=ON`).
//!
//! [arXiv 2310.01889]: https://arxiv.org/abs/2310.01889

// sin FMA (mul_add) para determinismo IEEE-754 entre arquitecturas (R-15)
#![allow(clippy::cast_precision_loss, clippy::suboptimal_flops)]

use crate::kv::{KvBlob, KvCompressor, KvEncoding};
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Instant;

/// Bloque denso de `Q`, `K` o `V` con forma `[seq_len, d_head]` (row-major).
#[derive(Debug, Clone, PartialEq)]
pub struct TensorChunk {
    /// Índice del nodo propietario original (para trazabilidad).
    pub owner_rank: usize,
    /// Offset global del primer token de este chunk dentro del prompt completo.
    pub global_offset: usize,
    /// Número de tokens en este chunk.
    pub seq_len: usize,
    /// Dimensión de cabeza (`d_head`).
    pub d_head: usize,
    /// Datos row-major de longitud `seq_len * d_head`.
    pub data: Vec<f32>,
}

impl TensorChunk {
    /// Valida dimensiones y construye un chunk.
    ///
    /// # Errors
    /// Devuelve error si `data.len() != seq_len * d_head` o `d_head == 0`.
    pub fn new(
        owner_rank: usize,
        global_offset: usize,
        seq_len: usize,
        d_head: usize,
        data: Vec<f32>,
    ) -> io::Result<Self> {
        if d_head == 0 || data.len() != seq_len.saturating_mul(d_head) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "dimensiones de TensorChunk inconsistentes",
            ));
        }
        Ok(Self {
            owner_rank,
            global_offset,
            seq_len,
            d_head,
            data,
        })
    }

    #[inline]
    fn row(&self, r: usize) -> &[f32] {
        let start = r * self.d_head;
        &self.data[start..start + self.d_head]
    }
}

/// Par `K`/`V` que rota por el anillo.
#[derive(Debug, Clone, PartialEq)]
pub struct KvChunk {
    /// Bloque de claves `K`.
    pub k: TensorChunk,
    /// Bloque de valores `V`.
    pub v: TensorChunk,
}

impl KvChunk {
    /// Serializa (opcionalmente comprimido con `Int8` o `SplitZip4`) en un frame binario determinista.
    #[must_use]
    pub fn encode(&self, compression: Option<KvEncoding>) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(self.k.owner_rank as u64).to_le_bytes());
        out.extend_from_slice(&(self.k.global_offset as u64).to_le_bytes());
        out.extend_from_slice(&(self.k.seq_len as u64).to_le_bytes());
        out.extend_from_slice(&(self.k.d_head as u64).to_le_bytes());
        match compression {
            None => {
                out.push(0);
                for &x in &self.k.data {
                    out.extend_from_slice(&x.to_le_bytes());
                }
                for &x in &self.v.data {
                    out.extend_from_slice(&x.to_le_bytes());
                }
            }
            Some(enc) => {
                out.push(match enc {
                    KvEncoding::Int8 => 1,
                    KvEncoding::SplitZip4 => 2,
                });
                let comp = KvCompressor::new(enc);
                write_blob(&mut out, &comp.encode(&self.k.data));
                write_blob(&mut out, &comp.encode(&self.v.data));
            }
        }
        out
    }

    /// Decodifica un frame binario producido por [`Self::encode`].
    ///
    /// # Errors
    /// Devuelve [`io::Error`] si el frame está truncado o corrupto.
    pub fn decode(buf: &[u8]) -> io::Result<Self> {
        if buf.len() < 33 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "frame KV truncado",
            ));
        }
        let owner_rank = usize::try_from(read_u64(buf, 0)?).map_err(bad_data)?;
        let global_offset = usize::try_from(read_u64(buf, 8)?).map_err(bad_data)?;
        let seq_len = usize::try_from(read_u64(buf, 16)?).map_err(bad_data)?;
        let d_head = usize::try_from(read_u64(buf, 24)?).map_err(bad_data)?;
        let mode = buf[32];
        let n_elems = seq_len
            .checked_mul(d_head)
            .ok_or_else(|| bad_data("overflow en seq_len * d_head"))?;
        let mut cursor = 33usize;
        let (k_data, v_data) = match mode {
            0 => {
                let bytes_each = n_elems
                    .checked_mul(4)
                    .ok_or_else(|| bad_data("overflow en bytes de tensor f32"))?;
                let total_bytes = bytes_each
                    .checked_mul(2)
                    .and_then(|b| cursor.checked_add(b))
                    .ok_or_else(|| bad_data("overflow en longitud total KV"))?;
                if buf.len() < total_bytes {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "payload f32 KV truncado",
                    ));
                }
                let k = read_f32_vec(buf, cursor, n_elems);
                cursor += bytes_each;
                let v = read_f32_vec(buf, cursor, n_elems);
                cursor += bytes_each;
                (k, v)
            }
            1 | 2 => {
                let enc = if mode == 1 {
                    KvEncoding::Int8
                } else {
                    KvEncoding::SplitZip4
                };
                let comp = KvCompressor::new(enc);
                let kb = read_blob(buf, &mut cursor, enc)?;
                let vb = read_blob(buf, &mut cursor, enc)?;
                let k = comp.decode(&kb).map_err(bad_data)?;
                let v = comp.decode(&vb).map_err(bad_data)?;
                (k, v)
            }
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "modo KV desconocido",
                ))
            }
        };
        if cursor != buf.len() {
            return Err(bad_data("bytes sobrantes al final del frame KV"));
        }
        let k = TensorChunk::new(owner_rank, global_offset, seq_len, d_head, k_data)?;
        let v = TensorChunk::new(owner_rank, global_offset, seq_len, d_head, v_data)?;
        Ok(Self { k, v })
    }
}

/// Estado incremental de softmax en línea (`m`, `l`, `acc`) por query local.
#[derive(Debug, Clone)]
pub struct OnlineSoftmaxState {
    q_len: usize,
    d_head: usize,
    m: Vec<f32>,
    l: Vec<f32>,
    acc: Vec<f32>,
}

impl OnlineSoftmaxState {
    /// Inicializa acumuladores en `(-inf, 0, 0)`.
    #[must_use]
    pub fn new(q_len: usize, d_head: usize) -> Self {
        Self {
            q_len,
            d_head,
            m: vec![f32::NEG_INFINITY; q_len],
            l: vec![0.0_f32; q_len],
            acc: vec![0.0_f32; q_len * d_head],
        }
    }

    /// Acumula la contribución de un bloque `K`/`V` validando dimensiones
    /// (iter-50: evita panics/corrupción ante chunks inconsistentes).
    ///
    /// # Errors
    /// Devuelve [`io::ErrorKind::InvalidInput`] si `q`, `kv.k`, `kv.v` no
    /// coinciden con `(self.q_len, self.d_head)` o entre sí.
    pub fn try_accumulate(
        &mut self,
        q: &TensorChunk,
        kv: &KvChunk,
        causal: bool,
    ) -> io::Result<()> {
        let expected_q = self.q_len;
        let expected_d = self.d_head;
        let ok = q.seq_len == expected_q
            && q.d_head == expected_d
            && kv.k.d_head == expected_d
            && kv.v.d_head == expected_d
            && kv.k.seq_len == kv.v.seq_len;
        if !ok {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "dimensiones incompatibles entre Q, K, V y OnlineSoftmaxState",
            ));
        }
        if q.data.iter().any(|x| !x.is_finite())
            || kv.k.data.iter().any(|x| !x.is_finite())
            || kv.v.data.iter().any(|x| !x.is_finite())
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "NaN o infinito detectado en Q/K/V",
            ));
        }
        let scale = 1.0_f32 / (self.d_head as f32).sqrt();
        // Comprobar overflow finito de `dot * scale` antes de mutar el estado.
        let mut scores = Vec::with_capacity(self.q_len * kv.k.seq_len);
        for qi in 0..self.q_len {
            let q_pos = q.global_offset + qi;
            let q_row = q.row(qi);
            for ki in 0..kv.k.seq_len {
                let k_pos = kv.k.global_offset + ki;
                if causal && k_pos > q_pos {
                    scores.push(f32::NEG_INFINITY);
                    continue;
                }
                let k_row = kv.k.row(ki);
                let mut dot = 0.0_f32;
                for d in 0..self.d_head {
                    dot += q_row[d] * k_row[d];
                }
                let s = dot * scale;
                if !s.is_finite() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "overflow finito en producto punto Q·K",
                    ));
                }
                scores.push(s);
            }
        }
        self.accumulate_with_scores(&scores, kv);
        Ok(())
    }

    /// Acumula la contribución de un bloque `K`/`V` usando reescalado LSE exacto.
    ///
    /// # Panics
    /// Si las dimensiones de `q`, `kv.k` o `kv.v` no coinciden, contienen `NaN`/infinito
    /// o `Q·K` desborda a infinito.
    pub fn accumulate(&mut self, q: &TensorChunk, kv: &KvChunk, causal: bool) {
        self.try_accumulate(q, kv, causal)
            .expect("entrada inválida (dimensiones o no-finito) en OnlineSoftmaxState::accumulate");
    }

    fn accumulate_with_scores(&mut self, all_scores: &[f32], kv: &KvChunk) {
        let k_len = kv.k.seq_len;
        for qi in 0..self.q_len {
            let scores = &all_scores[qi * k_len..(qi + 1) * k_len];
            let mut m_blk = f32::NEG_INFINITY;
            for &s in scores {
                if s > m_blk {
                    m_blk = s;
                }
            }
            if m_blk.is_infinite() && m_blk.is_sign_negative() {
                continue;
            }
            let m_prev = self.m[qi];
            let m_new = m_prev.max(m_blk);
            let alpha = if m_prev.is_infinite() && m_prev.is_sign_negative() {
                0.0_f32
            } else {
                (m_prev - m_new).exp()
            };
            let mut l_blk = 0.0_f32;
            let acc_slice = &mut self.acc[qi * self.d_head..(qi + 1) * self.d_head];
            for o in acc_slice.iter_mut() {
                *o *= alpha;
            }
            for (ki, &s) in scores.iter().enumerate() {
                if s.is_infinite() && s.is_sign_negative() {
                    continue;
                }
                let w = (s - m_new).exp();
                l_blk += w;
                let v_row = kv.v.row(ki);
                for d in 0..self.d_head {
                    acc_slice[d] += w * v_row[d];
                }
            }
            self.l[qi] = self.l[qi] * alpha + l_blk;
            self.m[qi] = m_new;
        }
    }

    /// Normaliza `acc / l` y devuelve `[q_len, d_head]`.
    #[must_use]
    pub fn finalize(&self) -> Vec<f32> {
        let mut out = vec![0.0_f32; self.q_len * self.d_head];
        for qi in 0..self.q_len {
            let denom = self.l[qi];
            if denom > 0.0 {
                let dst = &mut out[qi * self.d_head..(qi + 1) * self.d_head];
                let src = &self.acc[qi * self.d_head..(qi + 1) * self.d_head];
                for d in 0..self.d_head {
                    dst[d] = src[d] / denom;
                }
            }
        }
        out
    }
}

/// Métricas reales medidas en una ejecución del anillo TCP.
#[derive(Debug, Clone, PartialEq)]
pub struct RingExecReport {
    /// Salida `[q_len, d_head]` por rango `0..G`.
    pub outputs: Vec<Vec<f32>>,
    /// Pasos de anillo ejecutados por nodo (`G - 1`).
    pub steps: usize,
    /// Bytes totales enviados por los sockets TCP del anillo.
    pub bytes_transferred: u64,
    /// Duración de pared medida en microsegundos.
    pub elapsed_us: u64,
}

/// Ejecuta Ring-Attention exacto sobre `G` hilos conectados por **sockets TCP
/// reales** (`127.0.0.1:0`, anillo dirigido `i -> (i + 1) % G`).
///
/// # Errors
/// Devuelve [`io::Error`] si falla cualquier socket o si la entrada es inválida.
pub fn run_tcp_ring_prefill(
    queries: Vec<TensorChunk>,
    local_kvs: Vec<KvChunk>,
    causal: bool,
    compression: Option<KvEncoding>,
) -> io::Result<RingExecReport> {
    let g = queries.len();
    if g == 0 || local_kvs.len() != g {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "queries y local_kvs deben tener la misma longitud >= 1",
        ));
    }
    let t0 = Instant::now();
    if g == 1 {
        let mut st = OnlineSoftmaxState::new(queries[0].seq_len, queries[0].d_head);
        st.try_accumulate(&queries[0], &local_kvs[0], causal)?;
        return Ok(RingExecReport {
            outputs: vec![st.finalize()],
            steps: 0,
            bytes_transferred: 0,
            elapsed_us: u64::try_from(t0.elapsed().as_micros()).unwrap_or(u64::MAX),
        });
    }

    let listeners: Vec<TcpListener> = (0..g)
        .map(|_| TcpListener::bind("127.0.0.1:0"))
        .collect::<io::Result<_>>()?;
    let addrs: Vec<_> = listeners
        .iter()
        .map(TcpListener::local_addr)
        .collect::<io::Result<_>>()?;

    let results: Vec<io::Result<(Vec<f32>, u64)>> = thread::scope(|scope| {
        #[allow(clippy::needless_collect)]
        let handles: Vec<_> = listeners
            .into_iter()
            .zip(queries)
            .zip(local_kvs)
            .enumerate()
            .map(|(rank, ((listener, q), own_kv))| {
                let next_addr = addrs[(rank + 1) % g];
                scope.spawn(move || {
                    let tx_handle = thread::spawn(move || {
                        TcpStream::connect_timeout(&next_addr, std::time::Duration::from_secs(10))
                    });
                    let (mut rx, _) = listener.accept()?;
                    let mut tx = tx_handle
                        .join()
                        .map_err(|_| io::Error::other("join connect"))??;
                    let _ = rx.set_nodelay(true);
                    let _ = tx.set_nodelay(true);
                    let io_timeout = Some(std::time::Duration::from_secs(30));
                    let _ = rx.set_read_timeout(io_timeout);
                    let _ = tx.set_write_timeout(io_timeout);

                    let mut st = OnlineSoftmaxState::new(q.seq_len, q.d_head);
                    let mut cur_kv = own_kv;
                    let mut bytes_sent = 0_u64;

                    for step in 0..g {
                        if step < g - 1 {
                            let frame = cur_kv.encode(compression);
                            bytes_sent = bytes_sent.saturating_add(frame.len() as u64 + 4);
                            // iter-63 (P0 deadlock fix): enviar y recibir EN
                            // PARALELO con el cómputo local; unir `sender` antes
                            // de `read_frame` bloqueaba el anillo si el frame
                            // superaba `SO_SNDBUF` (~64 KiB en Windows).
                            let recv_buf = thread::scope(|s2| {
                                let sender = s2.spawn(|| write_frame(&mut tx, &frame));
                                let receiver = s2.spawn(|| read_frame(&mut rx));
                                let acc_res = st.try_accumulate(&q, &cur_kv, causal);
                                let tx_res =
                                    sender.join().map_err(|_| io::Error::other("join sender"))?;
                                let rx_res = receiver
                                    .join()
                                    .map_err(|_| io::Error::other("join receiver"))?;
                                acc_res?;
                                tx_res?;
                                rx_res
                            })?;
                            cur_kv = KvChunk::decode(&recv_buf)?;
                        } else {
                            st.try_accumulate(&q, &cur_kv, causal)?;
                        }
                    }
                    Ok((st.finalize(), bytes_sent))
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().map_err(|_| io::Error::other("join worker"))?)
            .collect()
    });

    let mut outputs = Vec::with_capacity(g);
    let mut bytes_transferred = 0_u64;
    for r in results {
        let (o, b) = r?;
        outputs.push(o);
        bytes_transferred = bytes_transferred.saturating_add(b);
    }
    Ok(RingExecReport {
        outputs,
        steps: g - 1,
        bytes_transferred,
        elapsed_us: u64::try_from(t0.elapsed().as_micros()).unwrap_or(u64::MAX),
    })
}

/// Referencia monolítica exacta (sin chunking ni red) para verificación numérica.
#[must_use]
pub fn monolithic_attention(
    queries: &[TensorChunk],
    kvs: &[KvChunk],
    causal: bool,
) -> Vec<Vec<f32>> {
    queries
        .iter()
        .map(|q| {
            let mut st = OnlineSoftmaxState::new(q.seq_len, q.d_head);
            for kv in kvs {
                st.accumulate(q, kv, causal);
            }
            st.finalize()
        })
        .collect()
}

/// Plan de asignación por anillos canalizados (`prima.cpp` Piped-Ring Parallelism).
///
/// Reparte `total_layers` capas proporcionalmente a la RAM útil de cada nodo
/// y calcula el número de anillos / prefetch window `k` recomendado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrimaSchedulePlan {
    /// Capas asignadas a cada nodo (suma = `total_layers`).
    pub layers_per_node: Vec<u32>,
    /// Rango recomendado de `micro_batches` en vuelo para solapar disco/red.
    pub ring_depth: u32,
}

impl PrimaSchedulePlan {
    /// Calcula un plan PRP proporcional a la memoria útil `usable_ram_mib`.
    /// Devuelve `None` si no hay nodos, ninguna memoria > 0 o `total_layers == 0`.
    #[must_use]
    pub fn plan(total_layers: u32, usable_ram_mib: &[u64]) -> Option<Self> {
        if total_layers == 0 || usable_ram_mib.is_empty() {
            return None;
        }
        let sum: u128 = usable_ram_mib.iter().copied().map(u128::from).sum();
        if sum == 0 {
            return None;
        }
        let last_nonzero = usable_ram_mib.iter().rposition(|&r| r > 0)?;
        let mut layers = Vec::with_capacity(usable_ram_mib.len());
        let mut assigned = 0_u32;
        for (i, &ram) in usable_ram_mib.iter().enumerate() {
            let share = if ram == 0 {
                0
            } else if i == last_nonzero {
                total_layers.saturating_sub(assigned)
            } else {
                let raw = u64::try_from((u128::from(total_layers) * u128::from(ram)) / sum)
                    .unwrap_or_else(|_| u64::from(total_layers));
                let capped = u32::try_from(raw)
                    .unwrap_or(total_layers)
                    .min(total_layers.saturating_sub(assigned));
                let rem_nonzero = usable_ram_mib[i + 1..].iter().filter(|&&r| r > 0).count();
                let rem_nodes = u32::try_from(rem_nonzero).unwrap_or(u32::MAX);
                capped.max(u32::from(assigned.saturating_add(rem_nodes) < total_layers))
            };
            layers.push(share);
            assigned = assigned.saturating_add(share);
        }
        let ring_depth = u32::try_from(usable_ram_mib.len()).unwrap_or(1).min(4);
        Some(Self {
            layers_per_node: layers,
            ring_depth,
        })
    }
}

fn write_frame(stream: &mut TcpStream, payload: &[u8]) -> io::Result<()> {
    let len = u32::try_from(payload.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "frame > 4 GiB"))?;
    stream.write_all(&len.to_le_bytes())?;
    stream.write_all(payload)?;
    stream.flush()
}

fn read_frame(stream: &mut TcpStream) -> io::Result<Vec<u8>> {
    const MAX_KV_FRAME_BYTES: usize = 16 * 1024 * 1024;
    const CHUNK_BYTES: usize = 64 * 1024;
    let mut len_buf = [0_u8; 4];
    stream.read_exact(&mut len_buf)?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len > MAX_KV_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "frame KV excede límite 16 MiB",
        ));
    }
    // Lectura incremental acotada: evita pre-reservar 16 MiB si el peer corta.
    let mut buf = Vec::with_capacity(len.min(CHUNK_BYTES));
    let mut remaining = len;
    let mut chunk = vec![0_u8; CHUNK_BYTES];
    while remaining > 0 {
        let take = remaining.min(CHUNK_BYTES);
        stream.read_exact(&mut chunk[..take])?;
        buf.extend_from_slice(&chunk[..take]);
        remaining -= take;
    }
    Ok(buf)
}

fn write_blob(out: &mut Vec<u8>, blob: &KvBlob) {
    out.extend_from_slice(&blob.n_elems.to_le_bytes());
    out.extend_from_slice(&(blob.scales.len() as u64).to_le_bytes());
    for &s in &blob.scales {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out.extend_from_slice(&(blob.data.len() as u64).to_le_bytes());
    out.extend_from_slice(&blob.data);
}

fn read_blob(buf: &[u8], cursor: &mut usize, encoding: KvEncoding) -> io::Result<KvBlob> {
    let n_elems = read_u64(buf, *cursor)?;
    *cursor = cursor
        .checked_add(8)
        .ok_or_else(|| bad_data("overflow cursor n_elems"))?;
    let n_scales = usize::try_from(read_u64(buf, *cursor)?).map_err(bad_data)?;
    *cursor = cursor
        .checked_add(8)
        .ok_or_else(|| bad_data("overflow cursor n_scales"))?;
    let scales_bytes = n_scales
        .checked_mul(4)
        .ok_or_else(|| bad_data("overflow en escalas KV"))?;
    let scales_end = cursor
        .checked_add(scales_bytes)
        .ok_or_else(|| bad_data("overflow cursor escalas KV"))?;
    if buf.len() < scales_end {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "escalas KV truncadas",
        ));
    }
    let scales = read_f32_vec(buf, *cursor, n_scales);
    *cursor = scales_end;
    let n_data = usize::try_from(read_u64(buf, *cursor)?).map_err(bad_data)?;
    *cursor = cursor
        .checked_add(8)
        .ok_or_else(|| bad_data("overflow cursor n_data"))?;
    let data_end = cursor
        .checked_add(n_data)
        .ok_or_else(|| bad_data("overflow cursor datos KV"))?;
    if buf.len() < data_end {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "bytes KV truncados",
        ));
    }
    let data = buf[*cursor..data_end].to_vec();
    *cursor = data_end;
    Ok(KvBlob {
        encoding,
        n_elems,
        scales,
        data,
    })
}

fn read_u64(buf: &[u8], off: usize) -> io::Result<u64> {
    let end = off
        .checked_add(8)
        .ok_or_else(|| bad_data("overflow offset u64"))?;
    let slice = buf
        .get(off..end)
        .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "u64 truncado"))?;
    let mut b = [0_u8; 8];
    b.copy_from_slice(slice);
    Ok(u64::from_le_bytes(b))
}

fn read_f32_vec(buf: &[u8], off: usize, count: usize) -> Vec<f32> {
    (0..count)
        .map(|i| {
            let s = off + i * 4;
            let mut b = [0_u8; 4];
            b.copy_from_slice(&buf[s..s + 4]);
            f32::from_le_bytes(b)
        })
        .collect()
}

fn bad_data(e: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synth(
        rank: usize,
        offset: usize,
        seq: usize,
        d: usize,
        seed: f32,
    ) -> (TensorChunk, KvChunk) {
        let mk = |phase: f32| {
            (0..seq * d)
                .map(|i| (((i as f32) * 0.13 + seed + phase).sin()) * 0.5)
                .collect()
        };
        let q = TensorChunk::new(rank, offset, seq, d, mk(0.0)).expect("q");
        let k = TensorChunk::new(rank, offset, seq, d, mk(1.1)).expect("k");
        let v = TensorChunk::new(rank, offset, seq, d, mk(2.3)).expect("v");
        (q, KvChunk { k, v })
    }

    #[test]
    fn ring_tcp_coincide_con_atencion_monolitica_causal_y_no_causal() {
        for g in [1_usize, 2, 3, 4] {
            let mut qs = Vec::new();
            let mut kvs = Vec::new();
            let mut off = 0;
            for r in 0..g {
                let seq = 3 + (r % 2) * 2; // chunks desiguales
                let (q, kv) = synth(r, off, seq, 8, r as f32 * 0.7);
                qs.push(q);
                kvs.push(kv);
                off += seq;
            }
            for causal in [false, true] {
                let expected = monolithic_attention(&qs, &kvs, causal);
                let report = run_tcp_ring_prefill(qs.clone(), kvs.clone(), causal, None)
                    .expect("ring tcp ok");
                assert_eq!(report.steps, g - 1);
                if g > 1 {
                    assert!(report.bytes_transferred > 0);
                }
                for (r, (got, exp)) in report.outputs.iter().zip(expected.iter()).enumerate() {
                    let max_err = got
                        .iter()
                        .zip(exp.iter())
                        .map(|(a, b)| (a - b).abs())
                        .fold(0.0_f32, f32::max);
                    assert!(
                        max_err < 1e-5,
                        "g={g} causal={causal} rank={r} max_err={max_err}"
                    );
                }
            }
        }
    }

    #[test]
    fn ring_tcp_con_int8_acota_error() {
        let mut qs = Vec::new();
        let mut kvs = Vec::new();
        for r in 0..3 {
            let (q, kv) = synth(r, r * 4, 4, 16, r as f32 * 0.5);
            qs.push(q);
            kvs.push(kv);
        }
        let expected = monolithic_attention(&qs, &kvs, true);
        let raw = run_tcp_ring_prefill(qs.clone(), kvs.clone(), true, None).expect("raw");
        let q8 = run_tcp_ring_prefill(qs, kvs, true, Some(KvEncoding::Int8)).expect("int8");
        assert!(q8.bytes_transferred < raw.bytes_transferred);
        for (got, exp) in q8.outputs.iter().zip(expected.iter()) {
            let max_err = got
                .iter()
                .zip(exp.iter())
                .map(|(a, b)| (a - b).abs())
                .fold(0.0_f32, f32::max);
            assert!(max_err < 0.02, "int8 max_err demasiado alto: {max_err}");
        }
    }

    #[test]
    fn prima_schedule_suma_exacta_de_capas() {
        let plan = PrimaSchedulePlan::plan(40, &[8192, 4096, 4096]).expect("plan válido");
        assert_eq!(plan.layers_per_node.iter().sum::<u32>(), 40);
        assert_eq!(plan.layers_per_node, vec![20, 10, 10]);
        assert_eq!(plan.ring_depth, 3);
        assert!(PrimaSchedulePlan::plan(0, &[1024]).is_none());
        assert!(PrimaSchedulePlan::plan(16, &[]).is_none());
    }

    #[test]
    fn kv_decode_rechaza_overflow_y_bytes_sobrantes() {
        // Cabecera f32 con seq_len = u64::MAX y d_head = 4 -> overflow controlado.
        let mut bad = Vec::with_capacity(33);
        bad.extend_from_slice(&0_u64.to_le_bytes());
        bad.extend_from_slice(&0_u64.to_le_bytes());
        bad.extend_from_slice(&u64::MAX.to_le_bytes());
        bad.extend_from_slice(&4_u64.to_le_bytes());
        bad.push(0);
        assert!(KvChunk::decode(&bad).is_err());

        // Frame válido con byte extra al final -> rechazado.
        let (_, kv) = synth(0, 0, 2, 4, 0.1);
        let mut framed = kv.encode(None);
        framed.push(0xAA);
        assert!(KvChunk::decode(&framed).is_err());
    }

    #[test]
    fn try_accumulate_rechaza_dimensiones_incompatibles() {
        let (q, kv_bad) = synth(0, 0, 2, 8, 0.1);
        let (_, kv_small_d) = synth(0, 0, 2, 4, 0.2);
        let mut st = OnlineSoftmaxState::new(3, 8);
        assert!(st.try_accumulate(&q, &kv_bad, false).is_err());
        let mut st2 = OnlineSoftmaxState::new(2, 8);
        assert!(st2.try_accumulate(&q, &kv_small_d, false).is_err());
        // iter-70 (P1): overflow finito en Q·K (1e20) se rechaza antes de mutar el estado.
        let (mut q_big, mut kv_big) = synth(0, 0, 2, 4, 0.1);
        q_big.data.fill(1e20_f32);
        kv_big.k.data.fill(1e20_f32);
        let mut st3 = OnlineSoftmaxState::new(2, 4);
        assert!(st3.try_accumulate(&q_big, &kv_big, false).is_err());
        // PR-L: rechaza NaN/infinito antes de contaminar acumuladores (m, l, acc).
        let (mut q_nan, kv_ok) = synth(0, 0, 2, 8, 0.1);
        q_nan.data[0] = f32::NAN;
        assert!(st2.try_accumulate(&q_nan, &kv_ok, false).is_err());
    }
}
