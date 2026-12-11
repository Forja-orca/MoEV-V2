//! Framing por longitud del plano de datos (iter-19 T3): varint-length +
//! cuerpo protobuf sobre TCP. La escritura usa `encode_length_delimited`
//! (varint + cuerpo); la lectura hace el parseo manual del varint porque
//! `decode_length_delimited` de prost exige `Buf` y los sockets dan `Read`.

use prost::Message;
use std::io::{BufRead, Write};

/// Serializa y escribe un mensaje con framing por longitud varint.
///
/// # Errors
/// `io::Error` de la escritura subyacente o de la codificación.
pub fn send_msg<T: Message>(w: &mut impl Write, m: &T) -> std::io::Result<()> {
    let mut buf = Vec::with_capacity(64);
    m.encode_length_delimited(&mut buf)?;
    w.write_all(&buf)
}

/// Lee un frame (varint de longitud + cuerpo) y lo decodifica.
///
/// # Errors
/// `io::Error` de la lectura, o `DecodeError` envuelto en `InvalidData`
/// si el cuerpo no decodifica como `T`.
pub fn read_msg<T: Message + Default>(r: &mut impl BufRead) -> std::io::Result<T> {
    // varint de longitud (LEB128, hasta 10 bytes — el formato de prost)
    let mut len: u64 = 0;
    let mut shift = 0_u32;
    loop {
        let mut byte = [0_u8; 1];
        r.read_exact(&mut byte)?;
        len |= u64::from(byte[0] & 0x7F) << shift;
        if byte[0] & 0x80 == 0 {
            break;
        }
        shift += 7;
    }
    let mut body = vec![0_u8; usize::try_from(len).unwrap_or(0)];
    r.read_exact(&mut body)?;
    T::decode(&body[..]).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}
