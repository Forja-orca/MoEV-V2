//! ABI C de `MoEV` (Fase 1): smoke-test exportado y contratos de buffer.
//!
//! INVARIANTE 3 (checklist ESTADO-FASE1 §4): `out` no nulo y
//! `bytes.len() ≤ out_len` verificados ANTES de `copy_nonoverlapping`; el
//! puntero no se conserva ni se reutiliza tras la llamada.

#![allow(unsafe_code)]

use crate::buffer::MoevBuffer;

/// Versión de la ABI C exportada por `moev-ffi` (`iter-63`).
#[unsafe(no_mangle)]
pub const extern "C" fn moev_abi_version() -> u32 {
    1
}

/// Escribe el resumen del smoke-test FFI en `out` (estilo C).
/// Devuelve el número de bytes escritos, o `-1` si el buffer es corto/nulo.
///
/// # Safety
/// El llamador garantiza que `out` apunta a `out_len` bytes escribibles.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn moev_selftest_ffi(out: *mut u8, out_len: usize) -> i32 {
    if out.is_null() {
        return -1;
    }
    let bytes = b"MOEV-FFI-OK\x00";
    if bytes.len() > out_len {
        return -1;
    }
    // SAFETY: contrato del llamador + out no nulo + bytes.len() ≤ out_len.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len());
    }
    i32::try_from(bytes.len()).unwrap_or(-1)
}

/// Copia `src` en `dst` con contrato C completo (tolera solapamiento vía `ptr::copy`).
/// Devuelve `0` si va bien, `-1` si los punteros/longitudes no cumplen el contrato.
///
/// # Safety
/// `dst` debe apuntar a `dst_len` bytes escribibles; `src` a `src_len`
/// bytes legibles.
#[unsafe(no_mangle)]
// una función extern "C" nunca puede ser const (ABI); el lint no lo sabe (R-16)
#[allow(clippy::missing_const_for_fn)]
pub unsafe extern "C" fn moev_copy(
    dst: *mut u8,
    dst_len: usize,
    src: *const u8,
    src_len: usize,
) -> i32 {
    if src_len == 0 {
        return 0;
    }
    if dst.is_null() || src.is_null() || src_len > dst_len || isize::try_from(src_len).is_err() {
        return -1;
    }
    // SAFETY: contrato del llamador + no-null + longitud válida en isize; `copy` admite solapamiento (`FC-12`).
    unsafe {
        std::ptr::copy(src, dst, src_len);
    }
    0
}

/// Smoke-test del buffer desde Rust (usado por el selftest del nodo).
///
/// # Errors
/// Devuelve [`CoreError`] si el roundtrip falla.
pub fn buffer_smoke() -> Result<usize, moev_core::error::CoreError> {
    let mut buf = MoevBuffer::new(16);
    buf.copy_into(b"MOEV-FFI-OK")?;
    let back = buf.read_window(0, 11)?;
    if back == b"MOEV-FFI-OK" {
        Ok(back.len())
    } else {
        Err(moev_core::error::CoreError::Storage(
            "ffi roundtrip falló".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{buffer_smoke, moev_copy, moev_selftest_ffi};

    #[test]
    fn smoke_desde_rust() {
        assert_eq!(buffer_smoke().expect("smoke"), 11);
    }

    #[test]
    fn contratos_c() {
        let mut out = [0_u8; 16];
        // SAFETY: buffers válidos en stack de longitud exacta.
        unsafe {
            let n = moev_selftest_ffi(out.as_mut_ptr(), out.len());
            assert_eq!(n, 12);
            assert_eq!(&out[..11], b"MOEV-FFI-OK");
            // buffer corto y nulo
            assert_eq!(moev_selftest_ffi(out.as_mut_ptr(), 5), -1);
            assert_eq!(moev_selftest_ffi(std::ptr::null_mut(), 16), -1);
            // copia con contrato (incl. solapamiento y longitud > isize::MAX)
            let mut dst = [0_u8; 8];
            assert_eq!(moev_copy(dst.as_mut_ptr(), 8, b"abc".as_ptr(), 3), 0);
            assert_eq!(&dst[..3], b"abc");
            assert_eq!(moev_copy(dst.as_mut_ptr().add(1), 7, dst.as_ptr(), 3), 0);
            assert_eq!(&dst[1..4], b"abc");
            assert_eq!(moev_copy(dst.as_mut_ptr(), 2, b"abc".as_ptr(), 3), -1);
            assert_eq!(moev_copy(std::ptr::null_mut(), 8, b"abc".as_ptr(), 3), -1);
            assert_eq!(moev_copy(dst.as_mut_ptr(), 8, b"abc".as_ptr(), 0), 0);
        }
    }
}
