//! C6 — allowlist de egreso default-deny (lógica testable del motor).
//!
//! Exactamente tres destinos declarados (`docs/NETWORK_POLICY.md` §1).
//! Cualquier otro endpoint se DESCARTA y se registra en el ledger.

use serde::{Deserialize, Serialize};

/// Los tres destinos de la allowlist. Enum cerrado: no hay "otro".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EgressDest {
    /// CDN de actualizaciones (HTTPS 443, pin de certificado).
    CdnUpdate,
    /// Bootstrap / guardianes (QUIC/UDP 443).
    BootstrapGuard,
    /// Pares del comité asignado (QUIC/UDP 443, IP:puerto vigente).
    CommitteePeer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EgressDeny {
    /// No es ninguno de los tres destinos.
    NotDeclared,
    /// Puerto no permitido para el destino declarado.
    BadPort,
}

/// Decide allow/deny. Los puertos legales: 443 (HTTPS/QUIC) para todos;
/// el canal de IPC local unix hacia el Verificador NO pasa por aquí.
///
/// # Errors
/// [`EgressDeny::NotDeclared`] si el destino no es uno de los tres;
/// [`EgressDeny::BadPort`] si el puerto no es 443.
pub const fn egress_allow(dest: Option<EgressDest>, port: u16) -> Result<EgressDest, EgressDeny> {
    match dest {
        None => Err(EgressDeny::NotDeclared),
        Some(d) if port == 443 => Ok(d),
        Some(_) => Err(EgressDeny::BadPort),
    }
}

/// Decide si un endpoint tipo `host:puerto` está DECLARADO en la allowlist.
///
/// (Los hosts concretos entran por config del nodo.) Un par del comité usa
/// el puerto de su asignación; cualquier otro destino → Deny.
///
/// # Errors
/// [`EgressDeny::NotDeclared`] si el host no figura en la lista del comité;
/// [`EgressDeny::BadPort`] si el host está declarado pero el puerto no
/// coincide con el de su asignación.
pub fn classify_endpoint(
    host: &str,
    port: u16,
    committee: &[(String, u16)],
) -> Result<EgressDest, EgressDeny> {
    for (h, p) in committee {
        if h == host {
            if *p == port {
                return Ok(EgressDest::CommitteePeer);
            }
            return Err(EgressDeny::BadPort);
        }
    }
    Err(EgressDeny::NotDeclared)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_no_autorizado_se_descarta() {
        let committee = vec![
            ("peer1.moev.example".to_string(), 443_u16),
            ("peer2.moev.example".to_string(), 443_u16),
            ("peer3.moev.example".to_string(), 443_u16),
        ];
        // endpoint malicioso: DENEGADO
        assert_eq!(
            classify_endpoint("evil.example.net", 443, &committee),
            Err(EgressDeny::NotDeclared)
        );
        // puerto raro aunque el host sea legítimo: DENEGADO
        assert_eq!(
            classify_endpoint("peer1.moev.example", 8080, &committee),
            Err(EgressDeny::BadPort)
        );
        // par del comité: permitido
        assert_eq!(
            classify_endpoint("peer2.moev.example", 443, &committee),
            Ok(EgressDest::CommitteePeer)
        );
    }

    #[test]
    fn allowlist_solo_tres_destinos() {
        assert!(egress_allow(Some(EgressDest::CdnUpdate), 443).is_ok());
        assert!(egress_allow(Some(EgressDest::BootstrapGuard), 443).is_ok());
        assert!(egress_allow(Some(EgressDest::CommitteePeer), 443).is_ok());
        assert!(egress_allow(None, 443).is_err());
        assert!(egress_allow(Some(EgressDest::CdnUpdate), 80).is_err());
    }
}
