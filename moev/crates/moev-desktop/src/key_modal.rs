//! Modal de API key de una sola vez (B11).
//!
//! Fundamento físico: la key se guarda como DIGEST en el keychain del OS.
//! Si el operador la pierde, hay que rotar — el modal es la ÚNICA ventana
//! para guardarla en claro. Reglas:
//! - Se muestra al arrancar (primera vez o tras rotación) hasta que el
//!   operador marca "He guardado la key" (checkbox obligatorio).
//! - Cada cierre SIN guardar suma al contador.
//! - Al tercer cierre sin guardar → ROTACIÓN automática: la key anterior
//!   queda invalidada en el almacén y la nueva se vuelve a mostrar.

use moev_gateway::{AuthService, GatewayError};
use zeroize::Zeroize;

/// Estado del modal: la key en claro vive SOLO en memoria del proceso.
pub struct KeyModal {
    key_unica: String,
    guardada: bool,
    aperturas_sin_guardar: u32,
}

impl KeyModal {
    /// Nuevo modal con la key generada por el gateway.
    #[must_use]
    pub const fn new(key: String) -> Self {
        Self {
            key_unica: key,
            guardada: false,
            aperturas_sin_guardar: 0,
        }
    }

    /// Estado cerrado cuando ya existe una key almacenada en el keychain
    /// (evita generar una key nueva en cada arranque de `moev-desktop`).
    #[must_use]
    pub const fn empty_saved() -> Self {
        Self {
            key_unica: String::new(),
            guardada: true,
            aperturas_sin_guardar: 0,
        }
    }

    /// `true` mientras el operador no haya guardado la key (el modal se
    /// vuelve a mostrar con LA MISMA key — sigue en memoria — una vez más
    /// por cada cierre sin guardar, hasta la rotación).
    #[must_use]
    pub const fn debe_mostrarse(&self) -> bool {
        !self.guardada
    }

    /// La key en claro (solo desde el UI, nunca a logs).
    #[must_use]
    pub fn key(&self) -> &str {
        &self.key_unica
    }

    /// Aperturas cerradas sin guardar (la UI lo muestra como aviso).
    #[must_use]
    pub const fn aperturas_sin_guardar(&self) -> u32 {
        self.aperturas_sin_guardar
    }

    /// El operador marcó "He guardado la key": el modal se cierra, se pone
    /// a cero la memoria de la key en claro (`zeroize`) y el contador se resetea.
    pub fn marcar_guardada(&mut self) {
        self.key_unica.zeroize();
        self.guardada = true;
        self.aperturas_sin_guardar = 0;
    }

    /// Cierre SIN guardar. Devuelve `true` si este cierre dispara la
    /// ROTACIÓN automática (tercera vez). Si rota: la key anterior queda
    /// INVALIDADA en el almacén y `key()` pasa a devolver la nueva (que el
    /// modal vuelve a mostrar — `debe_mostrarse()` vuelve a ser `true`).
    ///
    /// # Errors
    /// [`GatewayError::KeyStore`] si el almacén falla al rotar (la key
    /// anterior sigue siendo válida: el fallo NO la destruye).
    pub fn cerrar(&mut self, auth: &AuthService) -> Result<bool, GatewayError> {
        self.aperturas_sin_guardar += 1;
        if self.aperturas_sin_guardar < 3 {
            return Ok(false);
        }
        let nueva = auth.rotate()?;
        self.key_unica.zeroize();
        self.key_unica = nueva;
        self.guardada = false;
        self.aperturas_sin_guardar = 0;
        Ok(true)
    }
}

impl Drop for KeyModal {
    fn drop(&mut self) {
        self.key_unica.zeroize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use moev_gateway::VolatileKeyStore;
    use std::sync::Arc;

    fn auth() -> AuthService {
        AuthService::new(Arc::new(VolatileKeyStore::default())).expect("auth volátil")
    }

    #[test]
    fn modal_key_se_muestra_una_vez() {
        let auth = auth();
        let key = auth.generate_and_store().expect("key inicial");
        let mut modal = KeyModal::new(key.clone());
        // Primera apertura: se muestra, con la key completa.
        assert!(modal.debe_mostrarse());
        assert_eq!(modal.key(), key);
        // El operador marca "He guardado la key" → el modal desaparece y se limpia de memoria.
        modal.marcar_guardada();
        assert!(!modal.debe_mostrarse());
        assert!(modal.key().is_empty(), "la key en claro debe limpiarse");
        // Y el contador quedó a cero.
        assert_eq!(modal.aperturas_sin_guardar(), 0);
        // Estado inicial cuando ya existe una key en keychain.
        let saved = KeyModal::empty_saved();
        assert!(!saved.debe_mostrarse());
        assert_eq!(saved.key(), "");
    }

    #[test]
    fn rotacion_invalida_key_anterior() {
        let auth = auth();
        let k1 = auth.generate_and_store().expect("key inicial");
        assert!(auth.verify(&k1).is_ok());
        let mut modal = KeyModal::new(k1.clone());

        // Primer y segundo cierre sin guardar: se vuelve a mostrar la
        // MISMA key, sin rotación.
        assert!(!modal.cerrar(&auth).expect("cierre 1"));
        assert!(modal.debe_mostrarse());
        assert_eq!(modal.key(), k1);
        assert!(!modal.cerrar(&auth).expect("cierre 2"));
        assert_eq!(modal.key(), k1);
        assert!(auth.verify(&k1).is_ok(), "la anterior sigue válida");

        // Tercer cierre sin guardar → ROTACIÓN automática.
        assert!(modal.cerrar(&auth).expect("cierre 3 dispara rotación"));
        assert!(
            matches!(auth.verify(&k1), Err(GatewayError::Auth)),
            "la key anterior quedó INVALIDADA"
        );
        let k2 = modal.key().to_string();
        assert_ne!(k1, k2, "la rotación genera una key distinta");
        assert!(auth.verify(&k2).is_ok(), "la nueva key verifica");
        // Y vuelve al estado inicial: modal visible hasta que se guarde.
        assert!(modal.debe_mostrarse());
        assert_eq!(modal.aperturas_sin_guardar(), 0);
    }
}
