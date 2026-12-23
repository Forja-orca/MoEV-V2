//! T8 (iter-12): attestación de ASN — el nodo firma {asn, ip, timestamp,
//! `node_id`} con su clave `Ed25519`.
//!
//! El peer verifica la firma, la frescura y la coherencia del ASN contra
//! una fuente externa inyectable.
//!
//! Fuentes externas inyectables: reverse DNS `asn.cymru.com`,
//! whois.cymru.com:43 o HTTPS ipinfo.io — el sandbox solo alcanza la vía
//! HTTPS, ver evidence/attestation-iter12.log.
//!
//! Incoherencia entre el ASN declarado y el ASN de la fuente externa para
//! el MISMO `node_id` → [`AttestationError::AsnSpoof`]; la coherencia alimenta
//! la reputación (S-54).

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};

/// Frescura máxima de una attestación (1 hora; el operador puede emitir
/// attestaciones periódicas).
pub const ATTESTATION_FRESH_MS: u64 = 3_600_000;

/// Tolerancia máxima de reloj hacia el futuro (5 min, criterio Kerberos RFC 4120).
///
/// Una attestación con `ts_ms` más allá de `now + skew` se rechaza: sin este
/// límite, un timestamp futuro nunca "envejece" y equivale a un token de
/// replay de larga vida.
pub const MAX_CLOCK_SKEW_MS: u64 = 300_000;

/// Frescura en DOS lados: rechaza viejo (`now - ts > FRESH`) y futuro
/// (`ts > now + SKEW`).
const fn check_freshness(ts_ms: u64, now_ms: u64) -> Result<(), AttestationError> {
    if ts_ms > now_ms.saturating_add(MAX_CLOCK_SKEW_MS) {
        return Err(AttestationError::FutureDated {
            skew_ms: ts_ms.saturating_sub(now_ms),
        });
    }
    let age = now_ms.saturating_sub(ts_ms);
    if age > ATTESTATION_FRESH_MS {
        return Err(AttestationError::Stale { age_ms: age });
    }
    Ok(())
}

/// Error de una attestación de ASN.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttestationError {
    /// Firma Ed25519 inválida.
    BadSignature,
    /// Más vieja que [`ATTESTATION_FRESH_MS`].
    Stale {
        /// Edad medida en ms.
        age_ms: u64,
    },
    /// Emitida en el futuro más allá de [`MAX_CLOCK_SKEW_MS`].
    FutureDated {
        /// Adelanto respecto al reloj local en ms.
        skew_ms: u64,
    },
    /// El `node_id` de la attestación no coincide con la clave verificadora.
    NodeIdMismatch,
    /// El ASN declarado no coincide con la fuente externa para esa IP.
    AsnSpoof {
        /// ASN firmado por el nodo.
        claimed: u32,
        /// ASN de la fuente externa.
        actual: u32,
    },
    /// La fuente externa no devolvió ASN para esa IP.
    LookupFailed,
    /// Las DOS fuentes independientes discrepan (S-57, iter-14): no hay
    /// confianza para afirmar coherencia ni spoofing — incertidumbre honesta
    /// que NO alimenta la reputación en ningún sentido.
    AsnUncertain {
        /// ASN de la fuente A.
        a: u32,
        /// ASN de la fuente B.
        b: u32,
    },
}

impl core::fmt::Display for AttestationError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::BadSignature => write!(f, "firma de attestación inválida"),
            Self::Stale { age_ms } => write!(
                f,
                "attestación obsoleta: {age_ms} ms > {ATTESTATION_FRESH_MS}"
            ),
            Self::FutureDated { skew_ms } => write!(
                f,
                "attestación emitida en el futuro: +{skew_ms} ms > {MAX_CLOCK_SKEW_MS} ms de tolerancia"
            ),
            Self::NodeIdMismatch => write!(f, "node_id de la attestación no coincide con la clave"),
            Self::AsnSpoof { claimed, actual } => {
                write!(
                    f,
                    "spoofing de ASN: firmado {claimed}, fuente externa dice {actual}"
                )
            }
            Self::LookupFailed => write!(f, "fuente externa sin ASN para esa IP"),
            Self::AsnUncertain { a, b } => {
                write!(f, "ASN incierto: las dos fuentes discrepan ({a} vs {b})")
            }
        }
    }
}

impl std::error::Error for AttestationError {}

/// Attestación de ASN: `{asn, ip, ts, node_id}` firmado por la clave del nodo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AsnAttestation {
    /// ASN auto-declarado (wire tag 8 de `NodeProfile`).
    pub asn: u32,
    /// IP de origen del anuncio (IPv4).
    pub ip: [u8; 4],
    /// Marca temporal de emisión (ms desde época).
    pub ts_ms: u64,
    /// `node_id` del firmante (blake3 de la clave pública).
    pub node_id: [u8; 32],
    /// Firma Ed25519 sobre `to_be_signed()`.
    pub sig: [u8; 64],
}

impl AsnAttestation {
    /// Bytes firmados: dominio + campos en orden fijo.
    #[must_use]
    pub fn to_be_signed(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(64);
        b.extend_from_slice(b"MOEV-ASN-ATTEST-1");
        b.extend_from_slice(&self.asn.to_le_bytes());
        b.extend_from_slice(&self.ip);
        b.extend_from_slice(&self.ts_ms.to_le_bytes());
        b.extend_from_slice(&self.node_id);
        b
    }

    /// Emite una attestación firmada con la clave del nodo.
    #[must_use]
    pub fn issue(asn: u32, ip: [u8; 4], ts_ms: u64, key: &SigningKey) -> Self {
        let vk = key.verifying_key();
        let id: [u8; 32] = blake3::hash(vk.as_bytes()).into();
        let mut a = Self {
            asn,
            ip,
            ts_ms,
            node_id: id,
            sig: [0_u8; 64],
        };
        a.sig = key.sign(&a.to_be_signed()).to_bytes();
        a
    }

    /// Verifica firma + frescura + `node_id` + coherencia del ASN contra la
    /// fuente externa (inyectable: DNS/whois en producción, fake en tests).
    ///
    /// # Errors
    /// [`AttestationError`] con la razón exacta.
    pub fn verify(
        &self,
        vk: &VerifyingKey,
        now_ms: u64,
        lookup: impl Fn([u8; 4]) -> Option<u32>,
    ) -> Result<(), AttestationError> {
        vk.verify_strict(&self.to_be_signed(), &Signature::from_bytes(&self.sig))
            .map_err(|_| AttestationError::BadSignature)?;
        let id: [u8; 32] = blake3::hash(vk.as_bytes()).into();
        if self.node_id != id {
            return Err(AttestationError::NodeIdMismatch);
        }
        check_freshness(self.ts_ms, now_ms)?;
        let actual = lookup(self.ip).ok_or(AttestationError::LookupFailed)?;
        if actual != self.asn {
            return Err(AttestationError::AsnSpoof {
                claimed: self.asn,
                actual,
            });
        }
        Ok(())
    }

    /// Verifica firma + frescura + `node_id` (igual que [`Self::verify`]) pero
    /// exige CONSENSO entre DOS fuentes independientes de ASN (S-57,
    /// iter-14): ambas coinciden con el firmado → Ok; discrepan entre sí →
    /// [`AttestationError::AsnUncertain`]; una sola responde → `LookupFailed`;
    /// coinciden entre sí pero difieren del firmado → `AsnSpoof`.
    ///
    /// # Errors
    /// [`AttestationError`] con la razón exacta.
    pub fn verify_dual(
        &self,
        vk: &VerifyingKey,
        now_ms: u64,
        lookup_a: impl Fn([u8; 4]) -> Option<u32>,
        lookup_b: impl Fn([u8; 4]) -> Option<u32>,
    ) -> Result<(), AttestationError> {
        vk.verify_strict(&self.to_be_signed(), &Signature::from_bytes(&self.sig))
            .map_err(|_| AttestationError::BadSignature)?;
        let id: [u8; 32] = blake3::hash(vk.as_bytes()).into();
        if self.node_id != id {
            return Err(AttestationError::NodeIdMismatch);
        }
        check_freshness(self.ts_ms, now_ms)?;
        match asn_consensus(&lookup_a, &lookup_b, self.ip) {
            AsnConsensus::Confirmed(actual) => {
                if actual == self.asn {
                    Ok(())
                } else {
                    Err(AttestationError::AsnSpoof {
                        claimed: self.asn,
                        actual,
                    })
                }
            }
            AsnConsensus::Uncertain { a, b } => Err(AttestationError::AsnUncertain { a, b }),
            AsnConsensus::NoData => Err(AttestationError::LookupFailed),
        }
    }
}

/// Resultado del consenso entre DOS fuentes independientes de ASN (S-57).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AsnConsensus {
    /// Ambas fuentes respondieron y devolvieron el MISMO ASN.
    Confirmed(u32),
    /// Ambas respondieron pero discrepan: incertidumbre honesta.
    Uncertain {
        /// ASN de la fuente A.
        a: u32,
        /// ASN de la fuente B.
        b: u32,
    },
    /// Alguna de las dos no respondió (no hay consenso con una sola fuente).
    NoData,
}

/// Aplica el consenso S-57 sobre dos lookups inyectables independientes.
#[must_use]
pub fn asn_consensus(
    lookup_a: &impl Fn([u8; 4]) -> Option<u32>,
    lookup_b: &impl Fn([u8; 4]) -> Option<u32>,
    ip: [u8; 4],
) -> AsnConsensus {
    match (lookup_a(ip), lookup_b(ip)) {
        (Some(a), Some(b)) if a == b => AsnConsensus::Confirmed(a),
        (Some(a), Some(b)) => AsnConsensus::Uncertain { a, b },
        _ => AsnConsensus::NoData,
    }
}

#[cfg(test)]
mod s57_tests {
    use super::{asn_consensus, AsnAttestation, AsnConsensus, AttestationError};
    use ed25519_dalek::SigningKey;

    const IP: [u8; 4] = [10, 0, 0, 2];
    const ASN: u32 = 45_102;
    const NOW: u64 = 1_000_000;

    fn att(key: &SigningKey, asn: u32) -> AsnAttestation {
        AsnAttestation::issue(asn, IP, NOW, key)
    }

    fn src(asn: u32) -> impl Fn([u8; 4]) -> Option<u32> {
        move |_| Some(asn)
    }

    fn vacia() -> impl Fn([u8; 4]) -> Option<u32> {
        |_| None
    }

    #[test]
    fn consenso_coincidente_confirma() {
        let key = SigningKey::from_bytes(&[7_u8; 32]);
        let a = att(&key, ASN);
        assert_eq!(
            asn_consensus(&src(ASN), &src(ASN), IP),
            AsnConsensus::Confirmed(ASN)
        );
        assert!(a
            .verify_dual(&key.verifying_key(), NOW, src(ASN), src(ASN))
            .is_ok());
    }

    #[test]
    fn discrepancia_da_incierto_no_spoof() {
        let key = SigningKey::from_bytes(&[7_u8; 32]);
        let a = att(&key, ASN);
        // Las fuentes discrepan ENTRE SÍ: el firmado es irrelevante hasta
        // resolver la incertidumbre (no se afirma coherencia ni spoofing).
        assert_eq!(
            a.verify_dual(&key.verifying_key(), NOW, src(ASN), src(64_459)),
            Err(AttestationError::AsnUncertain { a: ASN, b: 64_459 })
        );
    }

    #[test]
    fn una_sola_fuente_no_consensa() {
        let key = SigningKey::from_bytes(&[7_u8; 32]);
        let a = att(&key, ASN);
        assert_eq!(asn_consensus(&src(ASN), &vacia(), IP), AsnConsensus::NoData);
        assert!(matches!(
            a.verify_dual(&key.verifying_key(), NOW, src(ASN), vacia()),
            Err(AttestationError::LookupFailed)
        ));
    }

    /// Firma un `AsnAttestation`? No: extiende el módulo con attestación de
    /// hardware, challenge anti-replay y lookup TCP real `whois.cymru.com:43`.
    #[test]
    fn consenso_contra_firmado_es_spoof() {
        let key = SigningKey::from_bytes(&[7_u8; 32]);
        // Spoofing clásico: ambas fuentes reales dicen 45102, el nodo firmó 64459.
        let a = att(&key, 64_459);
        assert!(matches!(
            a.verify_dual(&key.verifying_key(), NOW, src(ASN), src(ASN)),
            Err(AttestationError::AsnSpoof {
                claimed: 64_459,
                actual: ASN
            })
        ));
    }
}

/// Nivel de verificación del ASN de un peer en la DHT (iter-47).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AttestationTier {
    /// ASN auto-declarado sin verificación externa.
    SelfDeclared,
    /// Verificado contra una fuente externa BGP/WHOIS.
    SingleSourceAsn,
    /// Confirmado por consenso de DOS fuentes independientes (S-57).
    DualConsensusAsn,
}

/// Huella de hardware declarada por un nodo (para enlazar identidad a máquina
/// y detectar clones idénticos tras NAT/ASN).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HardwareFingerprint {
    pub cpu_brand: String,
    pub logical_cores: u16,
    pub ram_mib: u64,
    pub arch: String,
    pub os: String,
}

impl HardwareFingerprint {
    /// Digest BLAKE3-256 determinista de la huella de hardware.
    #[must_use]
    pub fn digest(&self) -> [u8; 32] {
        let mut h = blake3::Hasher::new();
        h.update(b"MOEV-HW-FP-1");
        h.update(
            &u32::try_from(self.cpu_brand.len())
                .unwrap_or(u32::MAX)
                .to_le_bytes(),
        );
        h.update(self.cpu_brand.as_bytes());
        h.update(&self.logical_cores.to_le_bytes());
        h.update(&self.ram_mib.to_le_bytes());
        h.update(
            &u32::try_from(self.arch.len())
                .unwrap_or(u32::MAX)
                .to_le_bytes(),
        );
        h.update(self.arch.as_bytes());
        h.update(
            &u32::try_from(self.os.len())
                .unwrap_or(u32::MAX)
                .to_le_bytes(),
        );
        h.update(self.os.as_bytes());
        *h.finalize().as_bytes()
    }
}

/// Attestación hardware + challenge anti-replay firmada por el nodo.
///
/// Honestidad de alcance: el verificador por defecto
/// ([`Ed25519SoftwareQuoteVerifier`]) verifica vínculo de clave y frescura
/// del challenge; la verificación criptográfica de quotes TPM2/SEV/TDX se
/// conecta implementando [`HardwareQuoteVerifier`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HardwareAttestation {
    pub node_id: [u8; 32],
    pub challenge_nonce: [u8; 16],
    pub ts_ms: u64,
    pub fingerprint_digest: [u8; 32],
    pub quote_bytes: Vec<u8>,
    pub sig: [u8; 64],
}

impl HardwareAttestation {
    /// Bytes canónicos cubiertos por la firma Ed25519.
    #[must_use]
    pub fn to_be_signed(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(128 + self.quote_bytes.len());
        b.extend_from_slice(b"MOEV-HW-ATTEST-1");
        b.extend_from_slice(&self.node_id);
        b.extend_from_slice(&self.challenge_nonce);
        b.extend_from_slice(&self.ts_ms.to_le_bytes());
        b.extend_from_slice(&self.fingerprint_digest);
        b.extend_from_slice(
            &u32::try_from(self.quote_bytes.len())
                .unwrap_or(u32::MAX)
                .to_le_bytes(),
        );
        b.extend_from_slice(&self.quote_bytes);
        b
    }

    /// Emite una attestación de hardware firmada por `key`.
    #[must_use]
    pub fn issue(
        fp: &HardwareFingerprint,
        challenge_nonce: [u8; 16],
        ts_ms: u64,
        quote_bytes: Vec<u8>,
        key: &SigningKey,
    ) -> Self {
        let node_id: [u8; 32] = blake3::hash(key.verifying_key().as_bytes()).into();
        let mut a = Self {
            node_id,
            challenge_nonce,
            ts_ms,
            fingerprint_digest: fp.digest(),
            quote_bytes,
            sig: [0_u8; 64],
        };
        a.sig = key.sign(&a.to_be_signed()).to_bytes();
        a
    }
}

/// Trait enchufable para validar `quote_bytes` (software Ed25519, TPM2, SEV, TDX).
pub trait HardwareQuoteVerifier {
    /// Valida firma, challenge, frescura y quote hardware.
    ///
    /// # Errors
    /// [`AttestationError`] si cualquier comprobación falla.
    fn verify_hw(
        &self,
        att: &HardwareAttestation,
        vk: &VerifyingKey,
        expected_nonce: [u8; 16],
        now_ms: u64,
    ) -> Result<(), AttestationError>;
}

/// Verificador software Ed25519 + anti-replay nonce + frescura (sin TPM físico).
#[derive(Debug, Clone, Copy, Default)]
pub struct Ed25519SoftwareQuoteVerifier;

impl HardwareQuoteVerifier for Ed25519SoftwareQuoteVerifier {
    fn verify_hw(
        &self,
        att: &HardwareAttestation,
        vk: &VerifyingKey,
        expected_nonce: [u8; 16],
        now_ms: u64,
    ) -> Result<(), AttestationError> {
        if att.challenge_nonce != expected_nonce {
            return Err(AttestationError::BadSignature);
        }
        vk.verify_strict(&att.to_be_signed(), &Signature::from_bytes(&att.sig))
            .map_err(|_| AttestationError::BadSignature)?;
        let id: [u8; 32] = blake3::hash(vk.as_bytes()).into();
        if att.node_id != id {
            return Err(AttestationError::NodeIdMismatch);
        }
        check_freshness(att.ts_ms, now_ms)?;
        Ok(())
    }
}

/// Parsea una respuesta de `whois.cymru.com:43` (`AS | IP | AS Name`)
/// comprobando opcionalmente que la columna 2 coincide con `expected_ip` (`iter-64`).
#[must_use]
pub fn parse_cymru_whois_response_for_ip(resp: &str, expected_ip: Option<[u8; 4]>) -> Option<u32> {
    let exp_str = expected_ip.map(|ip| format!("{}.{}.{}.{}", ip[0], ip[1], ip[2], ip[3]));
    for line in resp.lines().skip(1) {
        let mut cols = line.split('|');
        let first = cols.next()?.trim();
        let ip_col = cols.next().map(str::trim);
        if first.eq_ignore_ascii_case("NA") || first.is_empty() {
            continue;
        }
        if let Some(ref exp) = exp_str {
            if ip_col != Some(exp.as_str()) {
                continue;
            }
        }
        if let Ok(asn) = first.parse::<u32>() {
            if asn > 0 {
                return Some(asn);
            }
        }
    }
    None
}

/// Parsea una respuesta de `whois.cymru.com:43` (`AS | IP | AS Name`).
#[must_use]
pub fn parse_cymru_whois_response(resp: &str) -> Option<u32> {
    parse_cymru_whois_response_for_ip(resp, None)
}

/// Límite máximo de lectura de `whois.cymru.com:43` (64 KiB, defensa OOM).
pub const MAX_WHOIS_RESPONSE_BYTES: u64 = 64 * 1024;

/// TTL por defecto del caché de lookups BGP/ASN (1 hora).
pub const ASN_CACHE_TTL_MS: u64 = 3_600_000;

/// Tope máximo de entradas en [`AsnLookupCache`] (evicción de la más antigua).
pub const ASN_CACHE_MAX_ENTRIES: usize = 4_096;

/// Caché thread-safe con TTL para evitar lookups TCP bloqueantes repetidos
/// hacia `whois.cymru.com:43` (iter-50).
#[derive(Debug)]
pub struct AsnLookupCache {
    ttl_ms: u64,
    max_entries: usize,
    entries: std::sync::Mutex<std::collections::BTreeMap<[u8; 4], (u32, u64)>>,
}

impl Default for AsnLookupCache {
    fn default() -> Self {
        Self::new(ASN_CACHE_TTL_MS, ASN_CACHE_MAX_ENTRIES)
    }
}

impl AsnLookupCache {
    /// Crea un caché con `ttl_ms` y `max_entries` explícitos.
    #[must_use]
    pub const fn new(ttl_ms: u64, max_entries: usize) -> Self {
        Self {
            ttl_ms,
            max_entries,
            entries: std::sync::Mutex::new(std::collections::BTreeMap::new()),
        }
    }

    /// Resuelve `ip` usando el caché si hay entrada fresca (`now_ms - ts <= ttl_ms`);
    /// si no, invoca `resolver` y almacena solo resultados positivos (`Some(asn)`).
    pub fn lookup(
        &self,
        ip: [u8; 4],
        now_ms: u64,
        resolver: impl FnOnce([u8; 4]) -> Option<u32>,
    ) -> Option<u32> {
        {
            let map = self
                .entries
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(&(asn, ts_ms)) = map.get(&ip) {
                if now_ms >= ts_ms && now_ms.saturating_sub(ts_ms) <= self.ttl_ms {
                    return Some(asn);
                }
            }
        }
        let asn = resolver(ip)?;
        if self.max_entries > 0 {
            let mut map = self
                .entries
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // iter-64: no borrar todo el caché si el reloj retrocede; solo podar entradas caducadas.
            map.retain(|_, &mut (_, ts)| ts > now_ms || now_ms.saturating_sub(ts) <= self.ttl_ms);
            if !map.contains_key(&ip) && map.len() >= self.max_entries {
                if let Some(oldest_ip) = map.iter().min_by_key(|(_, (_, ts))| *ts).map(|(k, _)| *k)
                {
                    map.remove(&oldest_ip);
                }
            }
            map.insert(ip, (asn, now_ms));
        }
        Some(asn)
    }

    /// Número de entradas actualmente almacenadas.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }

    /// Indica si el caché está vacío.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Lookup BGP/ASN real vía TCP `whois.cymru.com:43` (timeout 3 s, lectura
/// acotada a [`MAX_WHOIS_RESPONSE_BYTES`], fail-closed).
#[must_use]
pub fn cymru_whois_lookup(ip: [u8; 4]) -> Option<u32> {
    use std::io::{Read, Write};
    use std::net::{TcpStream, ToSocketAddrs};
    use std::time::Duration;

    if ip[0] == 0
        || ip[0] == 10
        || ip[0] == 127
        || (ip[0] == 100 && (64..=127).contains(&ip[1]))
        || (ip[0] == 169 && ip[1] == 254)
        || (ip[0] == 172 && (16..=31).contains(&ip[1]))
        || (ip[0] == 192 && ip[1] == 168)
        || ip[0] >= 224
    {
        return None;
    }
    let addrs = ("whois.cymru.com", 43_u16).to_socket_addrs().ok()?;
    let mut stream = None;
    for addr in addrs {
        if let Ok(s) = TcpStream::connect_timeout(&addr, Duration::from_secs(3)) {
            stream = Some(s);
            break;
        }
    }
    let mut stream = stream?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
    let query = format!(" -v {}.{}.{}.{}\n", ip[0], ip[1], ip[2], ip[3]);
    stream.write_all(query.as_bytes()).ok()?;
    let mut raw = Vec::new();
    stream
        .take(MAX_WHOIS_RESPONSE_BYTES)
        .read_to_end(&mut raw)
        .ok()?;
    let buf = String::from_utf8_lossy(&raw);
    parse_cymru_whois_response_for_ip(&buf, Some(ip))
}

#[cfg(test)]
mod hw_tests {
    use super::*;

    #[test]
    fn asn_lookup_cache_hit_ttl_y_eviccion() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let cache = AsnLookupCache::new(1_000, 2);
        let calls = AtomicUsize::new(0);
        let ip1 = [1, 1, 1, 1];
        let ip2 = [8, 8, 8, 8];
        let ip3 = [9, 9, 9, 9];
        let r = |asn: u32| {
            let calls = &calls;
            move |_| {
                calls.fetch_add(1, Ordering::SeqCst);
                Some(asn)
            }
        };
        assert_eq!(cache.lookup(ip1, 100, r(13_335)), Some(13_335));
        assert_eq!(cache.lookup(ip1, 500, r(99_999)), Some(13_335));
        assert_eq!(calls.load(Ordering::SeqCst), 1, "cache hit evita lookup");
        // Al expirar TTL vuelve a consultar.
        assert_eq!(cache.lookup(ip1, 1_101, r(13_335)), Some(13_335));
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        // Evicción al superar max_entries=2: se va ip1 (ts=1101) o ip2 según orden.
        assert_eq!(cache.lookup(ip2, 1_200, r(15_169)), Some(15_169));
        assert_eq!(cache.lookup(ip3, 1_300, r(19_281)), Some(19_281));
        assert_eq!(cache.len(), 2);
        // Fallo de lookup no se cachea.
        assert_eq!(cache.lookup([4, 4, 4, 4], 1_400, |_| None), None);
        assert_eq!(cache.len(), 2);
    }

    #[test]
    fn hardware_attestation_verifica_y_rechaza_replay_o_staleness() {
        let key = SigningKey::from_bytes(&[9_u8; 32]);
        let fp = HardwareFingerprint {
            cpu_brand: "Xeon E5-2680 v4".into(),
            logical_cores: 56,
            ram_mib: 229_255,
            arch: "x86_64".into(),
            os: "windows".into(),
        };
        let nonce = [0x11_u8; 16];
        let att = HardwareAttestation::issue(&fp, nonce, 10_000, b"sw-quote".to_vec(), &key);
        let v = Ed25519SoftwareQuoteVerifier;
        assert!(v
            .verify_hw(&att, &key.verifying_key(), nonce, 15_000)
            .is_ok());
        assert_eq!(
            v.verify_hw(&att, &key.verifying_key(), [0x22_u8; 16], 15_000),
            Err(AttestationError::BadSignature)
        );
        assert!(matches!(
            v.verify_hw(
                &att,
                &key.verifying_key(),
                nonce,
                10_000 + ATTESTATION_FRESH_MS + 1
            ),
            Err(AttestationError::Stale { .. })
        ));
    }

    #[test]
    fn parse_cymru_whois_real_format() {
        let sample =
            "AS      | IP               | AS Name\n15169   | 8.8.8.8          | GOOGLE, US\n";
        assert_eq!(parse_cymru_whois_response(sample), Some(15_169));
        let na = "AS      | IP               | AS Name\nNA      | 127.0.0.1        | NA\n";
        assert_eq!(parse_cymru_whois_response(na), None);
    }
}
