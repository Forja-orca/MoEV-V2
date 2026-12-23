//! Errores del núcleo de `MoEV` (Fase 1).

/// Errores de verificación y codificación del motor.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CoreError {
    /// Longitud de bytes inesperada (esperada, recibida).
    BadLength(usize, usize),
    /// Etapa fuera del rango del comité (recibida, k).
    BadStage(usize, usize),
    /// Firma Ed25519 inválida sobre un receipt.
    BadSignature,
    /// Enlace de cadena roto (`prev_hash` no corresponde).
    BrokenChain(String),
    /// Verificación cruzada de raíces fallida (`in_root` ≠ `out_root` previo).
    RootMismatch,
    /// Error de almacenamiento del ledger de sesión.
    Storage(String),
    /// Violación de las reglas de cuantización (S-34/R-3).
    Quantization(&'static str),
    /// Violación de las reglas de rotación de carga (ADR-019).
    Rotation(String),
    /// Intento de formar un comité mixto entre clases de hardware incompatibles (`ADR-024 §5`, `iter-58a`).
    HeterogeneousCommittee(String),
}

impl std::fmt::Display for CoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadLength(e, g) => write!(f, "longitud inesperada: esperados {e}, recibidos {g}"),
            Self::BadStage(s, k) => write!(f, "etapa {s} fuera de rango (k={k})"),
            Self::BadSignature => write!(f, "firma Ed25519 inválida"),
            Self::BrokenChain(w) => write!(f, "cadena de receipts rota: {w}"),
            Self::RootMismatch => write!(f, "verificación cruzada de raíces fallida"),
            Self::Storage(w) => write!(f, "almacenamiento: {w}"),
            Self::Quantization(w) => write!(f, "cuantización: {w}"),
            Self::Rotation(w) => write!(f, "rotación de carga: {w}"),
            Self::HeterogeneousCommittee(w) => write!(f, "comité heterogéneo rechazado: {w}"),
        }
    }
}

impl std::error::Error for CoreError {}
