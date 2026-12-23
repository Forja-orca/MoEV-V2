//! Rol operativo de un nodo MoEV (`ADR-027`, `iter-76`).
//!
//! La arquitectura ya separa dos planos: **on-path** (inferencia: comité de
//! decode/prefill + gateway) y **off-path** (verificación: receipts, pruebas
//! de Merkle, log de transparencia y auditoría `AUDV1`). `NodeRole` hace
//! explícita esa configuración sin cambiar la arquitectura:
//!
//! * [`NodeRole::Inference`] — nodo con cómputo (rico): sirve modelos y aloja
//!   además las APIs de auditoría para que otros verifiquen sus receipts.
//! * [`NodeRole::Auditor`] — nodo sin GPU (pobre): verifica receipts,
//!   transparencia y certificados; no necesita pesos ni VRAM.
//! * [`NodeRole::Hybrid`] — sirve inferencia y también actúa como auditor.
//!
//! La verificación es barata (hash + firma + Merkle) y se paga con el fondo
//! de auditoría ya retenido (`FEE_AUDIT_MILLE`), con tope duro
//! ([`crate::credit::recompensa_auditoria_milli`]); no se emite CU nuevo.

/// Rol operativo declarado por el operador para un nodo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeRole {
    /// Nodo de inferencia: sirve modelos; aloja las APIs de auditoría.
    Inference,
    /// Nodo auditor: sin modelo ni VRAM; verifica receipts y certificados.
    Auditor,
    /// Nodo mixto: sirve inferencia y también audita.
    Hybrid,
}

impl NodeRole {
    /// Nombre canónico para configuración TOML, `/health` y CLI.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Inference => "inference",
            Self::Auditor => "auditor",
            Self::Hybrid => "hybrid",
        }
    }

    /// Parsea el rol desde texto (`inference`, `auditor`, `hybrid`).
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "inference" => Some(Self::Inference),
            "auditor" => Some(Self::Auditor),
            "hybrid" => Some(Self::Hybrid),
            _ => None,
        }
    }

    /// `true` si el rol puede servir inferencia (`/v1/chat/completions`, `/message`).
    #[must_use]
    pub const fn can_infer(self) -> bool {
        matches!(self, Self::Inference | Self::Hybrid)
    }

    /// `true` si el rol puede actuar como auditor (verificar y firmar veredictos).
    #[must_use]
    pub const fn can_audit(self) -> bool {
        matches!(self, Self::Auditor | Self::Hybrid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_duales_capacidades_y_parseo_estricto() {
        assert_eq!(NodeRole::parse("inference"), Some(NodeRole::Inference));
        assert_eq!(NodeRole::parse("auditor"), Some(NodeRole::Auditor));
        assert_eq!(NodeRole::parse("hybrid"), Some(NodeRole::Hybrid));
        assert_eq!(NodeRole::parse("Inference"), None);
        assert_eq!(NodeRole::parse("both"), None);

        // Rico: infiere (aloja APIs de auditoría, pero no actúa como auditor).
        // Pobre: solo audita, nunca infiere. Mixto: ambas cosas.
        assert!(NodeRole::Inference.can_infer());
        assert!(!NodeRole::Inference.can_audit());
        assert!(!NodeRole::Auditor.can_infer());
        assert!(NodeRole::Auditor.can_audit());
        assert!(NodeRole::Hybrid.can_infer());
        assert!(NodeRole::Hybrid.can_audit());

        for r in [NodeRole::Inference, NodeRole::Auditor, NodeRole::Hybrid] {
            assert_eq!(NodeRole::parse(r.as_str()), Some(r));
        }
    }
}
