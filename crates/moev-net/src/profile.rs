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
