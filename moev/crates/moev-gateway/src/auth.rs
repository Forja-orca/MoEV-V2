//! Autenticación Bearer: generación de API keys y verificación en tiempo
//! constante sobre DIGESTOS.
//!
//! Decisiones de seguridad (revisión del operador, 2026-12-17):
//! - La key cruda (`sk-moev-…`, 32 bytes de entropía) se genera en memoria,
//!   se devuelve UNA vez en `generate_and_store`/`rotate` y no se vuelve a
//!   materializar nunca más.
//! - El almacén ([`KeyStore`]) solo contiene DIGESTOS SHA-256 — ni siquiera
//!   el keychain del OS guarda la key cruda (el operador no puede "recuperar"
//!   una key perdida, solo rotarla: fail-closed).
//! - La verificación compara digestos con `subtle::ConstantTimeEq`, recorre
//!   TODAS las entradas sin salida temprana y decide el resultado sobre el
//!   valor constante (no sobre un early-return por clave).

use crate::error::GatewayError;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fmt;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex, RwLock};
use subtle::ConstantTimeEq;

/// Prefijo de las API keys generadas.
pub const KEY_PREFIX: &str = "sk-moev-";

/// Identificador público de una key: primeros 8 bytes del digest en hex
/// (64 bits; 32 bits permitían colisión dirigida por cumpleaños).
/// NO es secreto (es un hash) — sirve para logs de auditoría y UI.
pub type KeyId = String;

/// Genera una key cruda: `sk-moev-` + 43 chars base64url (32 B de entropía).
///
/// # Panics
/// Nunca en la práctica: solo si el RNG del SO falla (se propaga como panic
/// porque sin entropía no hay seguridad que mantener).
#[must_use]
pub fn generate_key() -> String {
    let mut buf = [0u8; 32];
    getrandom::getrandom(&mut buf).expect("RNG del sistema no disponible");
    format!("{KEY_PREFIX}{}", b64url(&buf))
}

/// Digest SHA-256 de una key cruda (lo único que se almacena jamás).
#[must_use]
pub fn digest(key: &str) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(key.as_bytes());
    h.finalize().into()
}

/// `KeyId` derivado del digest (hex de los primeros 8 bytes).
/// Los ids antiguos de 8 hex siguen funcionando: el mapa guarda el id del
/// almacén y la verificación devuelve ese id, no lo recomputa.
#[must_use]
pub fn key_id_of(d: &[u8; 32]) -> KeyId {
    let mut s = String::with_capacity(16);
    for b in &d[..8] {
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// Forma enmascarada para la UI: `sk-moev-••••` + `KeyId`.
#[must_use]
pub fn mask(id: &KeyId) -> String {
    format!("{KEY_PREFIX}••••{id}")
}

/// Almacén de digestos de API keys.
///
/// Implementaciones: [`VolatileKeyStore`] (memoria, tests/dev) y
/// `OsKeychainStore` (keychain del SO, feature `os-keychain`). El contrato
/// POR DISEÑO solo transporta digestos: ninguna implementación puede
/// terminar guardando la key cruda.
pub trait KeyStore: Send + Sync {
    /// Guarda (o reemplaza) el digest de una key.
    ///
    /// # Errors
    /// Fallo del almacén subyacente (sin secretos en el mensaje).
    fn upsert_digest(&self, id: &KeyId, d: [u8; 32]) -> Result<(), GatewayError>;
    /// Elimina una key (rotación).
    ///
    /// # Errors
    /// Fallo del almacén subyacente.
    fn remove(&self, id: &KeyId) -> Result<(), GatewayError>;
    /// Ids actualmente almacenados.
    ///
    /// # Errors
    /// Fallo del almacén subyacente.
    fn list_ids(&self) -> Result<Vec<KeyId>, GatewayError>;
    /// Digest almacenado para un id, si existe.
    ///
    /// # Errors
    /// Fallo del almacén subyacente.
    fn digest_of(&self, id: &KeyId) -> Result<Option<[u8; 32]>, GatewayError>;
}

/// Almacén VOLÁTIL en memoria: solo para tests y desarrollo explícito
/// (`volatile_keys = true`). No toca el filesystem (lo prueba el test
/// `volatile_store_no_persiste`).
#[derive(Default)]
pub struct VolatileKeyStore {
    entries: Mutex<HashMap<KeyId, [u8; 32]>>,
}

impl KeyStore for VolatileKeyStore {
    fn upsert_digest(&self, id: &KeyId, d: [u8; 32]) -> Result<(), GatewayError> {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(id.clone(), d);
        Ok(())
    }

    fn remove(&self, id: &KeyId) -> Result<(), GatewayError> {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(id);
        Ok(())
    }

    fn list_ids(&self) -> Result<Vec<KeyId>, GatewayError> {
        Ok(self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .keys()
            .cloned()
            .collect())
    }

    fn digest_of(&self, id: &KeyId) -> Result<Option<[u8; 32]>, GatewayError> {
        Ok(self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(id)
            .copied())
    }
}

/// Keychain del SO (macOS/Windows/Linux Secret Service).
///
/// Guarda el digest HEX por entrada `moev-gateway-key-<KeyId>` más un
/// índice con los ids (el keychain no permite enumerar entradas).
#[cfg(feature = "os-keychain")]
pub struct OsKeychainStore {
    service: String,
}

#[cfg(feature = "os-keychain")]
impl OsKeychainStore {
    #[must_use]
    pub fn new(service: &str) -> Self {
        Self {
            service: service.to_string(),
        }
    }

    fn entry(&self, user: &str) -> Result<keyring::Entry, GatewayError> {
        keyring::Entry::new(&self.service, user)
            .map_err(|e| GatewayError::KeyStore(format!("keychain: {e}")))
    }

    fn hex32(d: &[u8; 32]) -> String {
        let mut s = String::with_capacity(64);
        for b in d {
            let _ = write!(s, "{b:02x}");
        }
        s
    }

    fn parse_hex32(s: &str) -> Option<[u8; 32]> {
        if s.len() != 64
            || !s
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return None;
        }
        let mut out = [0u8; 32];
        for (i, b) in out.iter_mut().enumerate() {
            *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
        }
        Some(out)
    }
}

#[cfg(feature = "os-keychain")]
impl KeyStore for OsKeychainStore {
    fn upsert_digest(&self, id: &KeyId, d: [u8; 32]) -> Result<(), GatewayError> {
        self.entry(&format!("moev-gateway-key-{id}"))?
            .set_password(&Self::hex32(&d))
            .map_err(|e| GatewayError::KeyStore(format!("keychain: {e}")))?;
        let mut ids = self.list_ids()?;
        if !ids.contains(id) {
            ids.push(id.clone());
            self.index_entry()?
                .set_password(&ids.join("\n"))
                .map_err(|e| GatewayError::KeyStore(format!("keychain: {e}")))?;
        }
        Ok(())
    }

    fn remove(&self, id: &KeyId) -> Result<(), GatewayError> {
        // FE-13: actualizar el índice ANTES de borrar la credencial para evitar
        // estados partidos si el índice falla durante `rotate()`.
        let ids: Vec<KeyId> = self.list_ids()?.into_iter().filter(|i| i != id).collect();
        self.index_entry()?
            .set_password(&ids.join("\n"))
            .map_err(|e| GatewayError::KeyStore(format!("keychain: {e}")))?;
        let entry = self.entry(&format!("moev-gateway-key-{id}"))?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(GatewayError::KeyStore(format!("keychain: {e}"))),
        }
    }

    fn list_ids(&self) -> Result<Vec<KeyId>, GatewayError> {
        match self.index_entry()?.get_password() {
            Ok(s) => Ok(s
                .lines()
                .filter(|l| !l.is_empty())
                .map(String::from)
                .collect()),
            Err(keyring::Error::NoEntry) => Ok(Vec::new()),
            Err(e) => Err(GatewayError::KeyStore(format!("keychain: {e}"))),
        }
    }

    fn digest_of(&self, id: &KeyId) -> Result<Option<[u8; 32]>, GatewayError> {
        match self
            .entry(&format!("moev-gateway-key-{id}"))?
            .get_password()
        {
            Ok(s) => Self::parse_hex32(&s)
                .map(Some)
                .ok_or_else(|| GatewayError::KeyStore("digesto corrupto en keychain".into())),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(GatewayError::KeyStore(format!("keychain: {e}"))),
        }
    }
}

#[cfg(feature = "os-keychain")]
impl OsKeychainStore {
    fn index_entry(&self) -> Result<keyring::Entry, GatewayError> {
        self.entry("moev-gateway-index")
    }
}

/// Servicio de autenticación: cache de digestos + almacén persistente.
pub struct AuthService {
    digests: RwLock<HashMap<KeyId, [u8; 32]>>,
    store: Arc<dyn KeyStore>,
    /// Serializa mutaciones (`generate_and_store` / `rotate`) para impedir
    /// carreras que dejen keys zombis en el keychain tras `map.clear()`.
    mutate_lock: std::sync::Mutex<()>,
}

impl fmt::Debug for AuthService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Sin digestos ni ids en el Debug (higiene de logs).
        f.debug_struct("AuthService").finish_non_exhaustive()
    }
}

impl AuthService {
    /// Carga el servicio desde un almacén (digestos ya almacenados quedan
    /// activos: el gateway sobrevive a reinicios).
    ///
    /// # Errors
    /// Fallo del almacén.
    pub fn new(store: Arc<dyn KeyStore>) -> Result<Self, GatewayError> {
        let mut map = HashMap::new();
        for id in store.list_ids()? {
            if let Some(d) = store.digest_of(&id)? {
                map.insert(id, d);
            }
        }
        Ok(Self {
            digests: RwLock::new(map),
            store,
            mutate_lock: std::sync::Mutex::new(()),
        })
    }

    /// Genera una key NUEVA, la activa y devuelve la cruda — que el llamador
    /// muestra UNA vez (UI) y jamás persiste.
    ///
    /// # Errors
    /// Fallo del almacén.
    pub fn generate_and_store(&self) -> Result<String, GatewayError> {
        let _mut_guard = self
            .mutate_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let raw = generate_key();
        let d = digest(&raw);
        let id = key_id_of(&d);
        self.store.upsert_digest(&id, d)?;
        self.digests
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(id, d);
        Ok(raw)
    }

    /// Rotación: genera una key nueva e INVALIDA todas las anteriores en
    /// caliente (almacén + cache). Orden atómico seguro (iter-48): inserta la
    /// nueva key en el almacén ANTES de eliminar las antiguas; si el almacén
    /// falla al guardar la nueva, las keys previas siguen válidas (sin
    /// split-brain ni bloqueo permanente).
    ///
    /// # Errors
    /// Fallo del almacén.
    pub fn rotate(&self) -> Result<String, GatewayError> {
        let _mut_guard = self
            .mutate_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let raw = generate_key();
        let d = digest(&raw);
        let id = key_id_of(&d);
        let antiguos: Vec<KeyId> = self
            .digests
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .keys()
            .cloned()
            .collect();
        self.store.upsert_digest(&id, d)?;
        for viejo in &antiguos {
            if viejo != &id {
                self.store.remove(viejo)?;
            }
        }
        let mut map = self
            .digests
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.clear();
        map.insert(id, d);
        Ok(raw)
    }

    /// Verifica una key presentada (comparación en tiempo constante).
    /// Devuelve el `KeyId` del primer digest que coincide — tras recorrer
    /// TODAS las entradas.
    ///
    /// # Errors
    /// [`GatewayError::Auth`] si no coincide ninguna.
    pub fn verify(&self, presented: &str) -> Result<KeyId, GatewayError> {
        let pd = digest(presented);
        let map = self
            .digests
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut ids: Vec<KeyId> = map.keys().cloned().collect();
        let digests: Vec<[u8; 32]> = map.values().copied().collect();
        drop(map);
        // Comparación y selección SIN branches sobre el resultado: el bucle
        // recorre TODAS las entradas siempre (sin salida temprana) y el id
        // elegido se selecciona con máscara constante (hit=1 conserva i;
        // hit=0 conserva el elegido previo). La ÚNICA decisión de flujo que
        // depende del resultado es la construcción del Result final, tras
        // el agregado de todas las comparaciones.
        let mut elegido: usize = usize::MAX;
        for (i, d) in digests.iter().enumerate() {
            let hit = u8::from(bool::from(d.as_slice().ct_eq(pd.as_slice())));
            let mask = usize::from(hit).wrapping_sub(1); // hit=1 → 0x…0; hit=0 → 0x…FF
            elegido = (elegido & mask) | (i & !mask);
        }
        if elegido == usize::MAX {
            Err(GatewayError::Auth)
        } else {
            Ok(ids.swap_remove(elegido))
        }
    }

    /// Ids activos (para la UI: lista enmascarada).
    #[must_use]
    pub fn ids(&self) -> Vec<KeyId> {
        self.digests
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .keys()
            .cloned()
            .collect()
    }
}

/// Extrae la key cruda de una cabecera `Authorization: Bearer <key>`
/// (esquema case-insensitive según RFC 9110 §11.1, `FE-27`).
///
/// # Errors
/// [`GatewayError::Auth`] si el esquema no es `Bearer` o la key está vacía.
pub fn strip_bearer(auth_header: &str) -> Result<&str, GatewayError> {
    let Some((scheme, rest)) = auth_header.split_once(' ') else {
        return Err(GatewayError::Auth);
    };
    if !scheme.eq_ignore_ascii_case("bearer") {
        return Err(GatewayError::Auth);
    }
    let rest = rest.trim();
    if rest.is_empty() {
        return Err(GatewayError::Auth);
    }
    Ok(rest)
}

/// Base64 URL-safe sin padding (suficiente para los 32 B de la key; sin
/// dependencia extra).
fn b64url(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((data.len() * 4).div_ceil(3));
    for ch in data.chunks(3) {
        let b0 = u32::from(ch[0]);
        let b1 = u32::from(*ch.get(1).unwrap_or(&0));
        let b2 = u32::from(*ch.get(2).unwrap_or(&0));
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        if ch.len() > 1 {
            out.push(T[(n >> 6) as usize & 63] as char);
        }
        if ch.len() > 2 {
            out.push(T[n as usize & 63] as char);
        }
    }
    out
}
