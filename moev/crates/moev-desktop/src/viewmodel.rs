//! `ViewModels` puros (B10/B12): la UI de egui SOLO renderiza. Toda la
//! lógica de presentación vive aquí, en structs y funciones puras
//! testables sin display (sin X11/Wayland) — el render exige display en
//! runtime y queda como verificación manual del operador (`cargo run -p
//! moev-desktop`, pendiente declarado en MEMORIA §6).
//!
//! - `DashboardViewModel::from_gateway_state`
//! - `QuotaViewModel::from_ledger` (+ banner B12 por modo de cuota)
//! - `ConnectionsViewModel::from_config`
//! - `SecurityViewModel::from_keychain_status`

use moev_gateway::bridge::QuotaSnapshot;

/// Foto del estado del gateway que el dashboard necesita (inyectada, sin
/// HTTP: el proceso es uno solo — B9).
pub struct GatewayStateView {
    /// Versión del contrato del gateway (`GATEWAY_VERSION`).
    pub version: String,
    /// Modelos expuestos en `/v1/models`.
    pub modelos: Vec<String>,
    /// Dirección de bind (texto, para mostrar).
    pub bind: String,
    /// Puerto.
    pub port: u16,
    /// `true` cuando el listener ya aceptó su primer bind (task gateway).
    pub escuchando: bool,
    /// `true` si hay `backend_url` configurado; sin él responde 503 honesto.
    pub backend_configurado: bool,
    /// Error de bind/arranque si el task del gateway falló.
    pub bind_error: Option<String>,
}

/// Pantalla Dashboard: identidad y estado del nodo.
pub struct DashboardViewModel {
    pub version: String,
    pub modelos: Vec<String>,
    pub bind: String,
    pub port: u16,
    pub escuchando: bool,
    pub backend_configurado: bool,
    pub bind_error: Option<String>,
}

impl DashboardViewModel {
    /// Constructor puro desde la foto de estado.
    #[must_use]
    pub fn from_gateway_state(s: &GatewayStateView) -> Self {
        Self {
            version: s.version.clone(),
            modelos: s.modelos.clone(),
            bind: s.bind.clone(),
            port: s.port,
            escuchando: s.escuchando,
            backend_configurado: s.backend_configurado,
            bind_error: s.bind_error.clone(),
        }
    }

    /// Estado textual del nodo (una sola decisión de formato, testeada).
    #[must_use]
    pub const fn estado_texto(&self) -> &'static str {
        if self.bind_error.is_some() {
            "error al arrancar"
        } else if self.escuchando && self.backend_configurado {
            "escuchando"
        } else if self.escuchando {
            "escuchando (sin backend)"
        } else {
            "arrancando"
        }
    }
}

/// Pantalla Cuota: saldo del ledger + banner de volatilidad (B12).
pub struct QuotaViewModel {
    pub aporte_milli: u64,
    pub consumo_milli: u64,
    pub saldo_milli: i64,
    /// `true` si el saldo sobrevive reinicios (`is_persistent`).
    pub persistente: bool,
}

impl QuotaViewModel {
    /// Constructor puro desde el snapshot del [`QuotaReader`].
    #[must_use]
    pub const fn from_ledger(s: QuotaSnapshot, persistente: bool) -> Self {
        Self {
            aporte_milli: s.aporte_milli,
            consumo_milli: s.consumo_milli,
            saldo_milli: s.saldo_milli,
            persistente,
        }
    }

    /// B12: el banner de cuota volátil aparece SOLO en modo volatile.
    /// En session-log (B8) el saldo es persistente → sin banner.
    #[must_use]
    pub const fn banner(&self) -> Option<&'static str> {
        if self.persistente {
            None
        } else {
            Some(
                "CUOTA VOLÁTIL: el saldo se pierde al cerrar. Configura \
                 [quota] mode = \"session-log\" para persistencia (B8).",
            )
        }
    }

    /// Saldo formateado (separador de miles con puntos; sin decimales:
    /// mCU es la unidad entera del §8.1).
    #[must_use]
    pub fn saldo_texto(&self) -> String {
        let s = self.saldo_milli.unsigned_abs().to_string();
        let mut con_puntos = String::new();
        for (i, c) in s.chars().enumerate() {
            if i > 0 && (s.len() - i).is_multiple_of(3) {
                con_puntos.push('.');
            }
            con_puntos.push(c);
        }
        if self.saldo_milli < 0 {
            format!("-{con_puntos} mCU")
        } else {
            format!("{con_puntos} mCU")
        }
    }
}

/// Pantalla Conexiones: cómo se conecta un cliente a este gateway.
pub struct ConnectionsViewModel {
    pub bind: String,
    pub port: u16,
    /// La key EN CLARO solo existe mientras el modal (B11) no la haya
    /// soltado; después es `None` (el keychain guarda el digest).
    pub key_visible: Option<String>,
    /// Aperturas del modal cerradas sin guardar (B11).
    pub aperturas_sin_guardar: u32,
}

impl ConnectionsViewModel {
    /// Constructor puro.
    #[must_use]
    pub fn from_config(
        bind: &str,
        port: u16,
        key_visible: Option<String>,
        aperturas_sin_guardar: u32,
    ) -> Self {
        Self {
            bind: bind.to_string(),
            port,
            key_visible,
            aperturas_sin_guardar,
        }
    }

    /// Texto de conexión para el cliente `OpenAI` (`OPENAI_API_BASE`).
    #[must_use]
    pub fn endpoint_texto(&self) -> String {
        if self.bind.contains(':') && !self.bind.starts_with('[') {
            format!("http://[{}]:{}/v1", self.bind, self.port)
        } else {
            format!("http://{}:{}/v1", self.bind, self.port)
        }
    }
}

/// Pantalla Seguridad: estado del almacén de keys.
pub struct SecurityViewModel {
    /// `true` si el digesto va al keychain del SO (no `volatile_keys`).
    pub keychain_activo: bool,
    /// Número de keys registradas en el almacén.
    pub keys_registradas: usize,
    /// Versión del contrato del gateway.
    pub version: String,
}

impl SecurityViewModel {
    /// Constructor puro.
    #[must_use]
    pub fn from_keychain_status(
        keychain_activo: bool,
        keys_registradas: usize,
        version: &str,
    ) -> Self {
        Self {
            keychain_activo,
            keys_registradas,
            version: version.to_string(),
        }
    }

    /// Texto de estado del almacén (una decisión, testeada).
    #[must_use]
    pub const fn almacen_texto(&self) -> &'static str {
        if self.keychain_activo {
            "keychain del SO (guarda el DIGEST SHA-256, nunca la key cruda)"
        } else {
            "memoria volátil (SOLO desarrollo: nada persiste)"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dashboard_vm_desde_gateway_state() {
        let estado = GatewayStateView {
            version: "iter-41-f0f1-b8b13".into(),
            modelos: vec!["tiny".into(), "standard".into(), "high".into()],
            bind: "127.0.0.1".into(),
            port: 8787,
            escuchando: true,
            backend_configurado: true,
            bind_error: None,
        };
        let vm = DashboardViewModel::from_gateway_state(&estado);
        assert_eq!(vm.version, "iter-41-f0f1-b8b13");
        assert_eq!(vm.modelos.len(), 3);
        assert_eq!(vm.bind, "127.0.0.1");
        assert_eq!(vm.port, 8787);
        assert_eq!(vm.estado_texto(), "escuchando");

        let vm_sin_backend = DashboardViewModel::from_gateway_state(&GatewayStateView {
            backend_configurado: false,
            version: estado.version.clone(),
            modelos: estado.modelos.clone(),
            bind: estado.bind.clone(),
            port: estado.port,
            escuchando: true,
            bind_error: None,
        });
        assert_eq!(vm_sin_backend.estado_texto(), "escuchando (sin backend)");

        let vm_arranque = DashboardViewModel::from_gateway_state(&GatewayStateView {
            escuchando: false,
            ..estado
        });
        assert_eq!(vm_arranque.estado_texto(), "arrancando");
    }

    #[test]
    fn quota_vm_desde_ledger() {
        let snap = QuotaSnapshot {
            aporte_milli: 1_000_000,
            consumo_milli: 120,
            saldo_milli: 999_880,
        };
        let vm = QuotaViewModel::from_ledger(snap, true);
        assert!(vm.persistente);
        assert_eq!(vm.saldo_milli, 999_880);
        assert_eq!(vm.saldo_texto(), "999.880 mCU");

        let negativo = QuotaViewModel::from_ledger(
            QuotaSnapshot {
                aporte_milli: 0,
                consumo_milli: 25,
                saldo_milli: -25,
            },
            false,
        );
        assert_eq!(negativo.saldo_texto(), "-25 mCU");
    }

    #[test]
    fn connections_vm_desde_config() {
        let vm =
            ConnectionsViewModel::from_config("127.0.0.1", 8787, Some("sk-moev-xyz".into()), 1);
        assert_eq!(vm.endpoint_texto(), "http://127.0.0.1:8787/v1");
        assert_eq!(vm.aperturas_sin_guardar, 1);
        assert_eq!(vm.key_visible.as_deref(), Some("sk-moev-xyz"));

        let vm_sin_key = ConnectionsViewModel::from_config("127.0.0.1", 8787, None, 0);
        assert!(vm_sin_key.key_visible.is_none());

        let vm_v6 = ConnectionsViewModel::from_config("::1", 8787, None, 0);
        assert_eq!(vm_v6.endpoint_texto(), "http://[::1]:8787/v1");
    }

    #[test]
    fn security_vm_desde_keychain() {
        let vm = SecurityViewModel::from_keychain_status(true, 1, "iter-41-f0f1-b8b13");
        assert!(vm.keychain_activo);
        assert_eq!(vm.keys_registradas, 1);
        assert!(vm.almacen_texto().contains("DIGEST"));

        let vm_vol = SecurityViewModel::from_keychain_status(false, 0, "x");
        assert!(vm_vol.almacen_texto().contains("volátil"));
    }

    #[test]
    fn banner_volatil_aparece_si_mode_volatile() {
        // B12: modo volatile → banner EXPLÍCITO de volatilidad.
        let vm = QuotaViewModel::from_ledger(
            QuotaSnapshot {
                aporte_milli: 10,
                consumo_milli: 0,
                saldo_milli: 10,
            },
            false,
        );
        let banner = vm.banner().expect("volatile DEBE mostrar banner");
        assert!(banner.contains("VOLÁTIL"));
        assert!(banner.contains("session-log"));
    }

    #[test]
    fn banner_volatil_ausente_si_mode_session_log() {
        // B12 + B8: session-log es persistente → SIN banner.
        let vm = QuotaViewModel::from_ledger(
            QuotaSnapshot {
                aporte_milli: 10,
                consumo_milli: 0,
                saldo_milli: 10,
            },
            true,
        );
        assert!(vm.banner().is_none(), "session-log NO debe mostrar banner");
    }
}
