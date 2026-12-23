//! Framing por longitud del plano de datos (iter-19 T3): varint-length +
//! cuerpo protobuf sobre TCP. La escritura usa `encode_length_delimited`
//! (varint + cuerpo); la lectura hace el parseo manual del varint porque
//! `decode_length_delimited` de prost exige `Buf` y los sockets dan `Read`.

use prost::Message;
use std::io::{BufRead, Write};

/// Serializa y escribe un mensaje con framing por longitud varint acotado a
/// [`MAX_FRAME_BYTES`].
///
/// # Errors
/// `io::Error` de la escritura subyacente, tamaño excesivo o codificación.
pub fn send_msg<T: Message>(w: &mut impl Write, m: &T) -> std::io::Result<()> {
    let encoded_len = m.encoded_len();
    if encoded_len > MAX_FRAME_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("frame saliente de {encoded_len} B excede MAX_FRAME_BYTES"),
        ));
    }
    let mut buf = Vec::with_capacity(encoded_len.saturating_add(10));
    m.encode_length_delimited(&mut buf)?;
    w.write_all(&buf)?;
    w.flush()
}

/// Tope duro por defecto de un frame TCP (16 MiB) contra `DoS` OOM (`FC-09`).
pub const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;
/// Tamaño de lectura incremental por bloque en `read_msg_limited` (anti-OOM).
const READ_CHUNK_BYTES: usize = 64 * 1024;

/// Lee un frame (varint de longitud + cuerpo) con tope [`MAX_FRAME_BYTES`].
///
/// # Errors
/// `io::Error` de la lectura o `InvalidData` ante varint no canónico / >10 B /
/// tamaño excesivo / error de decodificación protobuf.
pub fn read_msg<T: Message + Default>(r: &mut impl BufRead) -> std::io::Result<T> {
    read_msg_limited(r, MAX_FRAME_BYTES)
}

/// Lee un frame con límite explícito de bytes (LEB128 canónico ≤ 10 bytes, `FC-09`).
///
/// # Errors
/// `io::Error` de lectura o `InvalidData` si el frame es inválido o excede `max_len`.
pub fn read_msg_limited<T: Message + Default>(
    r: &mut impl BufRead,
    max_len: usize,
) -> std::io::Result<T> {
    let mut len: u64 = 0;
    let mut shift = 0_u32;
    for i in 0..10_usize {
        let mut byte = [0_u8; 1];
        r.read_exact(&mut byte)?;
        let b = byte[0];
        if i == 9 && b > 0x01 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "varint u64 desbordado",
            ));
        }
        if i > 0 && b == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "varint no canónico (overlong)",
            ));
        }
        len |= u64::from(b & 0x7F) << shift;
        if b & 0x80 == 0 {
            let n = usize::try_from(len).map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::InvalidData, "frame > usize::MAX")
            })?;
            if n > max_len {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("frame de {n} B excede max_len={max_len}"),
                ));
            }
            // iter-64 (anti-OOM): lectura incremental en bloques de 64 KiB en vez
            // de `vec![0_u8; n]` inmediato ante un varint de 3 bytes no autenticado.
            let mut body = Vec::with_capacity(n.min(READ_CHUNK_BYTES));
            let mut remaining = n;
            let mut tmp = vec![0_u8; remaining.min(READ_CHUNK_BYTES)];
            while remaining > 0 {
                let take = remaining.min(READ_CHUNK_BYTES);
                r.read_exact(&mut tmp[..take])?;
                body.extend_from_slice(&tmp[..take]);
                remaining -= take;
            }
            return T::decode(&body[..])
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e));
        }
        shift += 7;
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        "varint excede 10 bytes",
    ))
}

/// Escribe un frame delimitado por varint LEB128 acotado a `max_len` sobre un
/// stream QUIC (`quinn::SendStream`).
///
/// # Errors
/// `io::Error` si el mensaje supera `max_len` o falla la escritura QUIC.
#[cfg(feature = "quic")]
pub async fn send_msg_quic<T: Message>(
    send: &mut quinn::SendStream,
    m: &T,
    max_len: usize,
) -> std::io::Result<()> {
    let encoded_len = m.encoded_len();
    if encoded_len > max_len {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("frame QUIC saliente de {encoded_len} B excede max_len={max_len}"),
        ));
    }
    let mut buf = Vec::with_capacity(encoded_len.saturating_add(10));
    m.encode_length_delimited(&mut buf)?;
    send.write_all(&buf)
        .await
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::BrokenPipe, e))
}

/// Lee un frame delimitado por varint LEB128 canónico sobre un stream QUIC
/// (`quinn::RecvStream`) con lectura incremental anti-OOM acotada a `max_len`.
///
/// # Errors
/// `io::Error` ante varint inválido/no canónico, tamaño > `max_len`, EOF o
/// error de decodificación protobuf.
#[cfg(feature = "quic")]
pub async fn read_msg_quic_limited<T: Message + Default>(
    recv: &mut quinn::RecvStream,
    max_len: usize,
) -> std::io::Result<T> {
    let mut len: u64 = 0;
    let mut shift = 0_u32;
    for i in 0..10_usize {
        let mut byte = [0_u8; 1];
        recv.read_exact(&mut byte)
            .await
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::UnexpectedEof, e))?;
        let b = byte[0];
        if i == 9 && b > 0x01 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "varint u64 desbordado",
            ));
        }
        if i > 0 && b == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "varint no canónico (overlong)",
            ));
        }
        len |= u64::from(b & 0x7F) << shift;
        if b & 0x80 == 0 {
            let n = usize::try_from(len).map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::InvalidData, "frame > usize::MAX")
            })?;
            if n > max_len {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("frame QUIC de {n} B excede max_len={max_len}"),
                ));
            }
            let mut body = Vec::with_capacity(n.min(READ_CHUNK_BYTES));
            let mut remaining = n;
            let mut tmp = vec![0_u8; remaining.min(READ_CHUNK_BYTES)];
            while remaining > 0 {
                let take = remaining.min(READ_CHUNK_BYTES);
                recv.read_exact(&mut tmp[..take])
                    .await
                    .map_err(|e| std::io::Error::new(std::io::ErrorKind::UnexpectedEof, e))?;
                body.extend_from_slice(&tmp[..take]);
                remaining -= take;
            }
            return T::decode(&body[..])
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e));
        }
        shift += 7;
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        "varint excede 10 bytes",
    ))
}

#[cfg(test)]
mod tests {
    use super::read_msg_limited;
    use std::io::Cursor;

    #[test]
    fn rechaza_varint_oom_y_overlong() {
        // 11 bytes con bit de continuación.
        let mut c1 = Cursor::new(vec![0x80_u8; 11]);
        assert!(read_msg_limited::<Vec<u8>>(&mut c1, 1024).is_err());
        // Overlong (0x80 0x00).
        let mut c2 = Cursor::new(vec![0x80_u8, 0x00]);
        assert!(read_msg_limited::<Vec<u8>>(&mut c2, 1024).is_err());
        // Longitud válida pero > max_len (2048 B > 1024 B).
        let mut c3 = Cursor::new(vec![0x80_u8, 0x10]);
        assert!(read_msg_limited::<Vec<u8>>(&mut c3, 1024).is_err());
    }
}
