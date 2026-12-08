//! Buffers FFI de `MoEV` — ÚNICA zona de `unsafe` del workspace (mandato §4).
//!
//! Checklist manual (ESTADO-FASE1 §4, revisado 2026-12-08):
//! 1. `copy_into`: `src.len() ≤ dst.len()` verificado ANTES de tocar
//!    punteros; rangos completamente inicializados (el buffer nace
//!    cero-inicializado); emisor y receptor nunca solapan (el origen es un
//!    slice prestado de Rust, el destino es almacenamiento propio).
//! 2. `read_window`: ventana `offset..offset+len` validada con
//!    `checked_add`; `with_capacity(len)` antes de `set_len(len)`, y TODO el
//!    rango se escribe antes del `set_len`.
//! 3. `cabi::moev_selftest_ffi`: contrato C — `out` no nulo y
//!    `bytes.len() ≤ out_len` verificados antes; el puntero no se conserva
//!    ni se reutiliza después de la llamada.

#![allow(unsafe_code)]

use moev_core::error::CoreError;

/// Buffer FFI de tamaño fijo, cero-inicializado (memoria siempre inicializada).
#[derive(Debug)]
pub struct MoevBuffer {
    data: Vec<u8>,
}

impl MoevBuffer {
    /// Asigna un buffer de `len` bytes a cero.
    #[must_use]
    pub fn new(len: usize) -> Self {
        Self {
            data: vec![0_u8; len],
        }
    }

    /// Copia `src` al inicio del buffer. INVARIANTE 1: la longitud se valida
    /// ANTES de los punteros; `copy_nonoverlapping` con slice prestado como
    /// origen (disjunto del almacenamiento propio por contrato del motor).
    ///
    /// # Errors
    /// Devuelve [`CoreError::BadLength`] si `src` no cabe.
    // `copy_from_slice` no es const; el lint no puede verlo (R-16)
    #[allow(clippy::missing_const_for_fn)]
    pub fn copy_into(&mut self, src: &[u8]) -> Result<(), CoreError> {
        if src.len() > self.data.len() {
            return Err(CoreError::BadLength(self.data.len(), src.len()));
        }
        // SAFETY: src.len() ≤ self.data.len() (verificado arriba); los rangos
        // de memoria origen/destino son disjuntos por contrato.
        unsafe {
            std::ptr::copy_nonoverlapping(src.as_ptr(), self.data.as_mut_ptr(), src.len());
        }
        Ok(())
    }

    /// Lee la ventana `[offset, offset+len)` como `Vec<u8>` nueva.
    /// INVARIANTE 2: ventana validada con `checked_add`; `with_capacity(len)`
    /// antes de `set_len(len)`; el rango completo se escribe antes.
    ///
    /// # Errors
    /// Devuelve [`CoreError::BadLength`] si la ventana sale del buffer.
    pub fn read_window(&self, offset: usize, len: usize) -> Result<Vec<u8>, CoreError> {
        let end = offset
            .checked_add(len)
            .ok_or(CoreError::BadLength(usize::MAX, self.data.len()))?;
        if end > self.data.len() {
            return Err(CoreError::BadLength(self.data.len(), end));
        }
        let mut v = Vec::with_capacity(len);
        // SAFETY: ventana dentro de los límites (arriba); el destino tiene
        // capacidad exacta len y se escribe TODO antes de set_len.
        unsafe {
            std::ptr::copy_nonoverlapping(self.data.as_ptr().add(offset), v.as_mut_ptr(), len);
            v.set_len(len);
        }
        Ok(v)
    }

    /// Contenido completo del buffer.
    #[must_use]
    pub fn as_slice(&self) -> &[u8] {
        &self.data
    }

    /// Capacidad fija.
    #[must_use]
    pub const fn capacity(&self) -> usize {
        self.data.len()
    }
}

/// Identificador de sesión serializado por la ABI C.
#[must_use]
pub fn session_bytes(session_id: u128) -> Vec<u8> {
    session_id.to_le_bytes().to_vec()
}

#[cfg(test)]
mod tests {
    use super::{CoreError, MoevBuffer};

    #[test]
    fn copia_y_lectura_de_ventana() {
        let mut buf = MoevBuffer::new(16);
        buf.copy_into(b"MOEV-FFI-OK").expect("copia");
        let back = buf.read_window(0, 11).expect("ventana");
        assert_eq!(back, b"MOEV-FFI-OK");
        // ventana intermedia
        let mid = buf.read_window(5, 6).expect("ventana");
        assert_eq!(mid, b"FFI-OK");
        // el resto permanece a cero (buffer cero-inicializado)
        assert!(buf.as_slice()[11..].iter().all(|b| *b == 0));
    }

    #[test]
    fn buffer_corto_rechazado() {
        let mut buf = MoevBuffer::new(4);
        assert!(matches!(
            buf.copy_into(b"demasiado largo"),
            Err(CoreError::BadLength(4, _))
        ));
    }

    #[test]
    fn ventana_fuera_de_rango() {
        let buf = MoevBuffer::new(8);
        assert!(buf.read_window(8, 1).is_err());
        assert!(buf.read_window(0, 9).is_err());
        assert!(buf.read_window(usize::MAX, 1).is_err());
        assert!(buf.read_window(0, 0).is_ok());
    }

    #[test]
    fn sobreescritura_y_reuso() {
        let mut buf = MoevBuffer::new(8);
        buf.copy_into(&[1, 2, 3, 4]).expect("copia");
        buf.copy_into(&[9, 9]).expect("copia");
        assert_eq!(buf.read_window(0, 4).expect("ventana"), vec![9, 9, 3, 4]);
    }
}
