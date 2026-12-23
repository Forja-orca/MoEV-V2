//! Perfil de nodo publicado en la DHT (§6.2 de la v1.1): hardware, tier de
//! privacidad y disponibilidad. El perfil es auto-declarado y los veredictos
//! de auditoría lo corrigen a posteriori (§7.3).

/// Clase de hardware del nodo (para el planificador, §6.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, prost::Enumeration)]
#[repr(i32)]
pub enum HardwareClass {
    /// GPU doméstica 2-8 GB.
    Gpu2To8Gb = 0,
    /// GPU > 8 GB.
    GpuOver8Gb = 1,
    /// CPU 8 hilos.
    Cpu8 = 2,
    /// CPU 1 hilo (modo frío).
    Cpu1 = 3,
    /// Android (aarch64/armv7).
    Android = 4,
}

/// Tier de privacidad que el nodo puede servir (§7.5 de la v1.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, prost::Enumeration)]
#[repr(i32)]
pub enum PrivacyTier {
    /// TEE con attestation (Linux/Windows; no disponible en Android — C3).
    TierA = 0,
    /// División de sensibilidad + no colusión (tier de Android).
    TierB = 1,
    /// Público.
    TierC = 2,
}

/// Perfil público de nodo.
#[derive(Clone, PartialEq, Eq, prost::Message)]
pub struct NodeProfile {
    /// Identificador del nodo (32 B).
    #[prost(bytes = "vec", tag = "1")]
    pub node_id: Vec<u8>,
    /// Clase de hardware auto-declarada.
    #[prost(enumeration = "HardwareClass", tag = "2")]
    pub hardware: i32,
    /// VRAM útil declarada (GB; S-24: 1,8/7,0 por clase).
    #[prost(uint32, tag = "3")]
    pub vram_gb: u32,
    /// RTT medido hacia el anuncio (ms; S-8: ≤45 ms para guardianes).
    #[prost(uint32, tag = "4")]
    pub rtt_ms: u32,
    /// Tiers que el nodo puede servir (orden: A, B, C).
    #[prost(enumeration = "PrivacyTier", repeated, packed = "false", tag = "5")]
    pub tiers: Vec<i32>,
    /// Score de fiabilidad S (0..100; §9.2).
    #[prost(uint32, tag = "6")]
    pub reliability: u32,
    /// Etapas verificadas (para el periodo de gracia, ADR-013).
    #[prost(uint32, tag = "7")]
    pub verified_stages: u32,
    /// Número de sistema autónomo declarado (ISS-3: diversidad por ASN en
    /// buckets y k-cercanos). Auto-declarado en v2 del perfil; la attest-
    /// ation criptográfica del ASN es roadmap (S-54).
    #[prost(uint32, tag = "8")]
    pub asn: u32,
}

impl NodeProfile {
    /// El nodo está en periodo de gracia (ADR-013: < 50 etapas verificadas).
    #[must_use]
    pub const fn in_grace_period(&self) -> bool {
        self.verified_stages < 50
    }

    /// El nodo es elegible a guardián (S-8: RTT ≤ 45 ms y S > 0,8 →
    /// reliability > 80 en escala 0..100).
    #[must_use]
    pub const fn guardian_eligible(&self) -> bool {
        self.rtt_ms <= 45 && self.reliability > 80
    }

    /// Puede servir el tier dado (Tier A nunca en Android — ADR-014).
    #[must_use]
    pub fn serves_tier(&self, tier: PrivacyTier) -> bool {
        let t = tier as i32;
        if t == PrivacyTier::TierA as i32 && self.hardware == HardwareClass::Android as i32 {
            return false;
        }
        self.tiers.contains(&t)
    }
}

/// Error de la validación estricta de perfiles (iter-11, B3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileError {
    /// Buffer demasiado corto para ser un perfil real (prefijo truncado).
    TooShort {
        /// Longitud recibida.
        len: usize,
        /// Mínimo exigido.
        min: usize,
    },
    /// Decodificación prost falló (malformado, no solo corto).
    Malformed,
    /// `node_id` ausente, de longitud distinta a 32 o todo ceros.
    BadNodeId,
    /// Campos físicos fuera de cotas (vram/rtt/reliability absurdos).
    OutOfPhysicalBounds,
}

impl core::fmt::Display for ProfileError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::TooShort { len, min } => write!(f, "perfil truncado: {len} < {min} bytes"),
            Self::Malformed => write!(f, "perfil malformado"),
            Self::BadNodeId => write!(f, "node_id inválido (≠32 bytes o cero)"),
            Self::OutOfPhysicalBounds => write!(f, "campos físicos fuera de cotas"),
        }
    }
}

impl std::error::Error for ProfileError {}

/// Longitud mínima de un perfil REAL: campo 1 (`node_id`) requiere al menos
/// 2 bytes de cabecera + 32 de id; cualquier perfil anunciado legítimo la
/// supera con holgura (hardware, vram, rtt, tiers, reliability...).
pub const MIN_PROFILE_BYTES: usize = 38;

/// Decodificación ESTRICTA (B3 iter-11): cierra el PARCIAL de iter-10 —
/// prost tolera prefijos cortos (decodifican como perfil con defaults);
/// el gate del protocolo exige identidad completa y cotas físicas antes de
/// confiar en el perfil.
///
/// # Errors
/// [`ProfileError`] con la razón exacta del rechazo.
pub fn decode_strict(buf: &[u8]) -> Result<NodeProfile, ProfileError> {
    use prost::Message as _;
    if buf.len() < MIN_PROFILE_BYTES {
        return Err(ProfileError::TooShort {
            len: buf.len(),
            min: MIN_PROFILE_BYTES,
        });
    }
    let p = NodeProfile::decode(buf).map_err(|_| ProfileError::Malformed)?;
    if p.node_id.len() != 32 || p.node_id.iter().all(|&b| b == 0) {
        return Err(ProfileError::BadNodeId);
    }
    // Un prefijo truncado decodifica con DEFAULTS prost (0) y al
    // RE-ENCODE pierde los campos cortados: la igualdad canónica
    // (re-encode == entrada) rechaza cualquier truncamiento sin vetar
    // defaults legítimos (p. ej. hardware = Gpu2To8Gb = 0).
    if p.vram_gb > 4_096 || p.rtt_ms > 600_000 || p.reliability > 100 {
        return Err(ProfileError::OutOfPhysicalBounds);
    }
    // ASN 0 está reservado en BGP (RFC 7607): el campo asn es REQUERIDO del
    // protocolo moev; un perfil sin ASN declarado (default 0 por un corte
    // en frontera de campo) no es admisible.
    if p.asn == 0 {
        return Err(ProfileError::OutOfPhysicalBounds);
    }
    if p.node_id.is_empty() || p.tiers.is_empty() || p.tiers.len() > 3 {
        return Err(ProfileError::Malformed);
    }
    // Validar discriminantes de HardwareClass y PrivacyTier (PR-J / iter-67)
    // y exigir la regla física ADR-014 (Android nunca anuncia TierA).
    let hw = HardwareClass::try_from(p.hardware).map_err(|_| ProfileError::Malformed)?;
    let mut seen_tiers = [false; 8];
    for &t in &p.tiers {
        let tier = PrivacyTier::try_from(t).map_err(|_| ProfileError::Malformed)?;
        if hw == HardwareClass::Android && tier == PrivacyTier::TierA {
            return Err(ProfileError::OutOfPhysicalBounds);
        }
        let idx = usize::try_from(t).unwrap_or(seen_tiers.len());
        if idx >= seen_tiers.len() || seen_tiers[idx] {
            return Err(ProfileError::Malformed);
        }
        seen_tiers[idx] = true;
    }
    let re = p.encode_to_vec();
    if re.as_slice() != buf {
        return Err(ProfileError::Malformed);
    }
    Ok(p)
}
