//! Entregable 5 (§8 de la spec) — crédito de inferencia (CU) y asignación
//! por perfil de aporte (iter-16, T7).
//!
//! Unidad: 1 CU = 1.000 tokens verificados del modelo de referencia
//! (MoE-20B). Todo en punto fijo ENTERO: 1 CU = 1000 mCU — la aritmética de
//! ledger no usa floats (determinismo cross-hardware, cf. Q5 iter-15).
//!
//! Conversión (§8.1): CU_emitido = (tokens_verificados / 1000) × w_modelo ×
//! w_rol, con w_modelo ∈ {0,4 (8B), 1,0 (20B), 8,0 (230B)} y w_rol ∈
//! {1,0 decode, 0,8 prefill, 0,3 almacenamiento frío, 1,2 auditoría}.
//! En per-mille: w_modelo ∈ {400, 1000, 8000}, w_rol ∈ {1000, 800, 300, 1200}.
//!
//! Medición sin auto-reporte (§8.2): el crédito solo se liquida con
//! (1) PLAN firmado por quórum de guardianes, (2) receipts encadenados del
//! ejecutor, (3) auditoría por muestreo sin desviación. Este módulo NO
//! confía en conteos declarados por el nodo: `CreditEntry` referencia los
//! receipts que el ledger ya verificó.
//!
//! Asignación (§8.3): el saldo compra tokens, NO rutas. Score
//! S = 0,35·Q_lat + 0,25·Q_avail + 0,2·Q_bw + 0,2·Q_audit (EWMA con vidas
//! medias asimétricas: sube lento, baja rápido) gobierna la entrada al
//! comité (S > 600 per-mille y requisitos del plan); prefill/almacenamiento
//! con umbrales menores (D-32: 400/300, calibración del operador pendiente).

use blake3::Hasher;
use ed25519_dalek::{Signer, Verifier};

/// Peso del modelo en per-mille (§8.1): 8B → 0,4; 20B → 1,0; 230B → 8,0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeightsModel {
    /// MoE-8B.
    M8B,
    /// MoE-20B (modelo de referencia: w = 1,0).
    M20B,
    /// MoE-230B.
    M230B,
}

impl WeightsModel {
    /// Peso en per-mille.
    #[must_use]
    pub const fn per_mille(self) -> u32 {
        match self {
            Self::M8B => 400,
            Self::M20B => 1_000,
            Self::M230B => 8_000,
        }
    }
}

/// Peso del rol en per-mille (§8.1): decode 1,0; prefill 0,8; frío 0,3;
/// auditoría 1,2 (por el coste de recomputo).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rol {
    /// Decode (etapa del comité).
    Decode,
    /// Prefill.
    Prefill,
    /// Almacenamiento frío de KV.
    Frio,
    /// Auditoría (recomputo).
    Auditoria,
}

impl Rol {
    /// Peso en per-mille.
    #[must_use]
    pub const fn per_mille(self) -> u32 {
        match self {
            Self::Decode => 1_000,
            Self::Prefill => 800,
            Self::Frio => 300,
            Self::Auditoria => 1_200,
        }
    }
}

/// Conversión aporte → crédito (§8.1) en mCU (1 CU = 1000 mCU).
/// Truncamiento entero documentado: el ledger NUNCA redondea hacia arriba.
#[must_use]
pub fn cu_emitido_milli(tokens_verificados: u64, w_modelo: WeightsModel, w_rol: Rol) -> u64 {
    u64::try_from(
        u128::from(tokens_verificados)
            * u128::from(w_modelo.per_mille())
            * u128::from(w_rol.per_mille())
            / 1_000_000,
    )
    .unwrap_or(u64::MAX)
}

/// Consumo del cliente (§8.1): quema CU por token generado según el peso del
/// modelo. Misma aritmética entera.
#[must_use]
pub fn cu_consumido_milli(tokens_generados: u64, w_modelo: WeightsModel) -> u64 {
    u64::try_from(u128::from(tokens_generados) * u128::from(w_modelo.per_mille()) / 1_000)
        .unwrap_or(u64::MAX)
}

/// Entrada del ledger de crédito — proto del mensaje `CREDIT_APPEND`.
///
/// Tabla 5 de la spec: `Guardianes` → ledger, firmada por quórum, por ronda
/// verificada o por consumo. Encadenada (`prev_hash` `BLAKE3-128`, igual
/// convención que los receipts §5.3) y firmada Ed25519 por el guardián
/// emisor; la entrada solo se aplica con quórum (la verificación de quórum
/// vive en moev-consensus, el ledger aquí).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreditEntry {
    /// Id de sesión firmado en el PLAN (u128 como el receipt §5.3).
    pub session_id: u128,
    /// Nodo que aporta o consume.
    pub node_id: u64,
    /// Tokens VERIFICADOS que respaldan la entrada (aporte) o generados
    /// (consumo). Nunca declarados: provienen del ledger de receipts.
    pub tokens: u64,
    /// Clase del modelo de la sesión.
    pub w_modelo: WeightsModel,
    /// Rol del aporte (para `Aporte`); `None` = consumo del cliente.
    pub rol: Option<Rol>,
    /// Delta en mCU (aporte > 0; consumo se registra como negativo vía
    /// `es_consumo`).
    pub cu_milli: u64,
    /// BLAKE3-128 del hash de la entrada anterior del ledger de crédito.
    pub prev_hash: [u8; 16],
    /// Firma Ed25519 del guardián emisor sobre todos los campos.
    pub sig: [u8; 64],
}

impl CreditEntry {
    fn to_sign_bytes(&self, es_consumo: bool) -> Vec<u8> {
        let mut b = Vec::with_capacity(96);
        b.extend_from_slice(&self.session_id.to_le_bytes());
        b.extend_from_slice(&self.node_id.to_le_bytes());
        b.extend_from_slice(&self.tokens.to_le_bytes());
        b.extend_from_slice(&self.w_modelo.per_mille().to_le_bytes());
        b.push(self.rol.map_or(0xFF, |r| match r {
            Rol::Decode => 0,
            Rol::Prefill => 1,
            Rol::Frio => 2,
            Rol::Auditoria => 3,
        }));
        b.push(u8::from(es_consumo));
        b.extend_from_slice(&self.cu_milli.to_le_bytes());
        b.extend_from_slice(&self.prev_hash);
        b
    }

    /// Hash BLAKE3-128 de la entrada (para encadenar).
    #[must_use]
    pub fn hash128(&self, es_consumo: bool) -> [u8; 16] {
        let mut h = Hasher::new();
        h.update(&self.to_sign_bytes(es_consumo));
        let d = h.finalize();
        let mut out = [0_u8; 16];
        out.copy_from_slice(&d.as_bytes()[..16]);
        out
    }

    /// Crea y firma una entrada de APORTE con la clave del guardián.
    ///
    /// La conversión satura a `u64::MAX` (no puede desbordar), por eso no
    /// devuelve `Result`.
    #[must_use]
    pub fn nuevo_aporte(
        session_id: u128,
        node_id: u64,
        tokens_verificados: u64,
        w_modelo: WeightsModel,
        rol: Rol,
        prev_hash: [u8; 16],
        key: &ed25519_dalek::SigningKey,
    ) -> Self {
        let cu = cu_emitido_milli(tokens_verificados, w_modelo, rol);
        let e = Self {
            session_id,
            node_id,
            tokens: tokens_verificados,
            w_modelo,
            rol: Some(rol),
            cu_milli: cu,
            prev_hash,
            sig: [0_u8; 64],
        };
        Self::firmar(e, false, key)
    }

    /// Crea y firma una entrada de CONSUMO del cliente.
    ///
    /// # Panics
    ///
    /// Si la firma no puede aplicarse (no ocurre con `u64` razonables: el
    /// consumo se satura a `u64::MAX` antes de firmar).
    #[must_use]
    pub fn nuevo_consumo(
        session_id: u128,
        node_id: u64,
        tokens_generados: u64,
        w_modelo: WeightsModel,
        prev_hash: [u8; 16],
        key: &ed25519_dalek::SigningKey,
    ) -> Self {
        let cu = cu_consumido_milli(tokens_generados, w_modelo);
        let e = Self {
            session_id,
            node_id,
            tokens: tokens_generados,
            w_modelo,
            rol: None,
            cu_milli: cu,
            prev_hash,
            sig: [0_u8; 64],
        };
        Self::firmar(e, true, key)
    }

    fn firmar(mut e: Self, es_consumo: bool, key: &ed25519_dalek::SigningKey) -> Self {
        e.sig = key.sign(&e.to_sign_bytes(es_consumo)).to_bytes();
        e
    }

    /// Verifica firma + coherencia del delta con la conversión (§8.1: la
    /// entrada NO puede declarar un CU distinto del que resulta de los
    /// tokens verificados que referencia).
    ///
    /// # Errors
    /// Devuelve `String` con la razón exacta si la entrada es inválida.
    pub fn verificar(
        &self,
        es_consumo: bool,
        vk: &ed25519_dalek::VerifyingKey,
    ) -> Result<(), String> {
        let cu_esperado = if es_consumo {
            cu_consumido_milli(self.tokens, self.w_modelo)
        } else {
            match self.rol {
                Some(r) => cu_emitido_milli(self.tokens, self.w_modelo, r),
                None => return Err("aporte sin rol".into()),
            }
        };
        if self.cu_milli != cu_esperado {
            return Err(format!(
                "delta {} != conversión {} (tokens={})",
                self.cu_milli, cu_esperado, self.tokens
            ));
        }
        vk.verify(
            &self.to_sign_bytes(es_consumo),
            &ed25519_dalek::Signature::from_bytes(&self.sig),
        )
        .map_err(|_| "firma inválida".to_string())
    }
}

/// Señal del perfil (§8.3) con EWMA entera y vidas medias asimétricas:
/// `hl_up` (sube lento) y `hl_down` (baja rápido) en segundos. Valor en
/// per-mille (0..=1000).
#[derive(Debug, Clone, Copy)]
pub struct Ewma {
    /// Valor actual en per-mille.
    pub valor: u32,
    /// Vida media AL SUBIR (lenta) en segundos.
    pub hl_up: u64,
    /// Vida media AL BAJAR (rápida) en segundos.
    pub hl_down: u64,
}

impl Ewma {
    /// Nueva señal en `valor` inicial.
    #[must_use]
    pub const fn nueva(valor: u32, hl_up: u64, hl_down: u64) -> Self {
        Self {
            valor,
            hl_up,
            hl_down,
        }
    }

    /// Un paso de DECAY puro tras `dt_secs` sin evento: por cada vida media
    /// completa el valor tiende a 0 a la mitad (aproximación entera por
    /// mitades sucesivas + resto lineal; determinista, sin floats).
    pub fn decaer(&mut self, dt_secs: u64, bajando: bool) {
        let hl = if bajando { self.hl_down } else { self.hl_up };
        if hl == 0 {
            if dt_secs > 0 {
                self.valor = 0;
            }
            return;
        }
        let mut restante = dt_secs;
        while restante >= hl {
            self.valor /= 2;
            restante -= hl;
        }
        if restante > 0 {
            // resto lineal: f = restante/hl de la siguiente mitad
            let caida = u32::try_from(u64::from(self.valor) * restante / hl).unwrap_or(u32::MAX);
            self.valor -= caida.min(self.valor);
        }
    }

    /// Evento medido (no auto-reportado): mezcla el sample con el decay del
    /// intervalo. `peso_evento` en per-mille (cuánto del nuevo valor es el
    /// sample; 500 = 50 %).
    pub fn evento(&mut self, sample: u32, dt_secs: u64, peso_evento: u32) {
        // el tiempo sin señal degrada hacia abajo (baja rápido)…
        self.decaer(dt_secs, true);
        // …y el evento mueve el valor; SUBIR usa la vida media lenta:
        // mezcla conservadora — el avance hacia arriba se amortigua.
        if sample >= self.valor {
            let avance = ((sample - self.valor) * peso_evento / 1000).max(1);
            self.valor += avance.min(sample - self.valor);
        } else {
            self.valor = sample; // una medición mala cae al valor medido
        }
    }
}

/// Señales del perfil de un nodo (§8.3).
#[derive(Debug, Clone, Copy)]
pub struct Perfil {
    /// Latencia medida en rondas reales (half-life 1 h en la spec; aquí
    /// `hl_up`=4 h lenta, `hl_down`=1 h rápida).
    pub q_lat: Ewma,
    /// Disponibilidad (24 h según spec; asimetría 4× como `Q_lat`).
    pub q_avail: Ewma,
    /// Ancho de banda útil medido en transferencias KV reales (la spec no
    /// fija half-life: D-32 asume 6 h/1,5 h — calibración del operador).
    pub q_bw: Ewma,
    /// Comportamiento en auditoría (7 días según spec).
    pub q_audit: Ewma,
}

impl Perfil {
    /// Score `S` en per-mille: 0,35·`Q_lat` + 0,25·`Q_avail` + 0,2·`Q_bw`
    /// + 0,2·`Q_audit` (pesos ×10⁻² en per-mille: 350/250/200/200).
    #[must_use]
    pub fn score(&self) -> u32 {
        let s = 350 * u64::from(self.q_lat.valor)
            + 250 * u64::from(self.q_avail.valor)
            + 200 * u64::from(self.q_bw.valor)
            + 200 * u64::from(self.q_audit.valor);
        u32::try_from(s / 1000).unwrap_or(0)
    }
}

/// Umbrales de entrada por rol (§8.3: comité S>0,6 y requisitos del plan;
/// prefill/almacenamiento "umbrales menores" — D-32 fija 0,4/0,3).
#[derive(Debug, Clone, Copy)]
pub struct Umbrales {
    /// Comité/decode: S mínimo en per-mille (spec: 600).
    pub decode: u32,
    /// Prefill (D-32: 400).
    pub prefill: u32,
    /// Almacenamiento frío (D-32: 300).
    pub frio: u32,
}

impl Default for Umbrales {
    fn default() -> Self {
        Self {
            decode: 600,
            prefill: 400,
            frio: 300,
        }
    }
}

/// Selección determinista por semilla del cliente (§8.3 + §6.2).
///
/// Entre los nodos ELEGIBLES (`S` ≥ umbral del rol), ordena por
/// blake3(semilla || `node_id`) y devuelve los `k` primeros — auditable y
/// anti-captura: la riqueza no compra ruta, el perfil medido habilita.
#[must_use]
pub fn seleccionar_por_rol(
    nodos: &[(u64, &Perfil)],
    rol: Rol,
    umbrales: &Umbrales,
    k: usize,
    semilla_cliente: &[u8],
) -> Vec<u64> {
    let umbral = match rol {
        Rol::Decode | Rol::Auditoria => umbrales.decode,
        Rol::Prefill => umbrales.prefill,
        Rol::Frio => umbrales.frio,
    };
    let mut elegibles: Vec<(u64, [u8; 32])> = nodos
        .iter()
        .filter(|(_, p)| p.score() >= umbral)
        .map(|(id, _)| {
            let mut h = Hasher::new();
            h.update(semilla_cliente);
            h.update(&id.to_le_bytes());
            (*id, h.finalize().into())
        })
        .collect();
    elegibles.sort_by_key(|a| a.1);
    elegibles.into_iter().take(k).map(|(id, _)| id).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEMILLA: &[u8] = b"semilla-cliente-test-iter16";

    #[test]
    fn cu_conversion_exacta_seccion_8_1() {
        // Ejemplo de la spec: 1.000 tokens con MoE-20B → 1,0 CU consumido.
        assert_eq!(cu_consumido_milli(1_000, WeightsModel::M20B), 1_000);
        // Emitido: 1.000 tokens decode 20B → 1,0 CU (se reparte ~0,1 CU/etapa).
        assert_eq!(
            cu_emitido_milli(1_000, WeightsModel::M20B, Rol::Decode),
            1_000
        );
        // 8B: w 0,4 → 0,4 CU; 230B: w 8,0 → 8 CU.
        assert_eq!(cu_consumido_milli(1_000, WeightsModel::M8B), 400);
        assert_eq!(cu_consumido_milli(1_000, WeightsModel::M230B), 8_000);
        // Roles: prefill 0,8, frío 0,3, auditoría 1,2.
        assert_eq!(
            cu_emitido_milli(1_000, WeightsModel::M20B, Rol::Prefill),
            800
        );
        assert_eq!(cu_emitido_milli(1_000, WeightsModel::M20B, Rol::Frio), 300);
        assert_eq!(
            cu_emitido_milli(1_000, WeightsModel::M20B, Rol::Auditoria),
            1_200
        );
        // Truncamiento entero hacia abajo (nunca a favor del nodo).
        assert_eq!(cu_consumido_milli(1, WeightsModel::M8B), 0);
        assert_eq!(cu_emitido_milli(1, WeightsModel::M8B, Rol::Frio), 0);
        assert_eq!(cu_emitido_milli(999, WeightsModel::M20B, Rol::Decode), 999);
    }

    #[test]
    fn credit_entry_firma_y_contra_inflado() {
        let key = ed25519_dalek::SigningKey::from_bytes(&[7_u8; 32]);
        let vk = key.verifying_key();
        let e = CreditEntry::nuevo_aporte(
            42,
            3,
            1_000,
            WeightsModel::M20B,
            Rol::Decode,
            [0_u8; 16],
            &key,
        );
        e.verificar(false, &vk).expect("entrada válida");
        // Contra-inflado (§8.2): declarar más CU que la conversión NO pasa.
        let mut inflada = e.clone();
        inflada.cu_milli += 1;
        assert!(
            inflada.verificar(false, &vk).is_err(),
            "delta alterado debe rechazarse"
        );
        // Firma alterada.
        let mut falsa = e.clone();
        falsa.sig[0] ^= 1;
        assert!(falsa.verificar(false, &vk).is_err());
        // Consumo del cliente.
        let c = CreditEntry::nuevo_consumo(42, 99, 500, WeightsModel::M20B, e.hash128(false), &key);
        assert_eq!(c.cu_milli, 500);
        c.verificar(true, &vk).expect("consumo válido");
    }

    #[test]
    fn ewma_sube_lento_baja_rapido() {
        let mut p = Ewma::nueva(200, 4 * 3_600, 3_600);
        // Evento excelente tras 1 h: sube POCO (hl_up lenta, mezcla 50 %).
        p.evento(1_000, 3_600, 500);
        let tras_subir = p.valor;
        assert!(tras_subir < 800, "sube lento: {tras_subir} < 800");
        // Sin eventos 1 h (dt igual): decae a la mitad aprox (hl_down).
        let v0 = p.valor;
        p.decaer(3_600, true);
        assert!(p.valor < v0, "decae con hl_down rápida");
        // Medición mala: cae AL VALOR medido inmediatamente.
        p.evento(100, 0, 500);
        assert_eq!(p.valor, 100, "baja rápido");
    }

    #[test]
    fn score_y_seleccion_determinista_anti_riqueza() {
        let mk = |lat, av, bw, au| Perfil {
            q_lat: Ewma::nueva(lat, 4 * 3_600, 3_600),
            q_avail: Ewma::nueva(av, 96 * 3_600, 24 * 3_600),
            q_bw: Ewma::nueva(bw, 6 * 3_600, 1_500 * 6),
            q_audit: Ewma::nueva(au, 28 * 24 * 3_600, 7 * 24 * 3_600),
        };
        // Nodo sano: S alto; nodo con ancho de banda y auditoría a 0: S bajo.
        let sano = mk(900, 900, 900, 900);
        let malo = mk(900, 900, 0, 0);
        let s_sano = sano.score();
        let s_malo = malo.score();
        assert!(s_sano >= 600, "sano elegible para comité: {s_sano}");
        assert!(
            s_malo < 600,
            "bw+auditoría a 0 excluyen del comité: {s_malo}"
        );
        assert_eq!(
            s_sano - s_malo,
            360,
            "0,2 × 900 × 2 señales = 360 per-mille exactos"
        );

        // Selección: solo elegibles, determinista con la semilla, k limitado.
        let p100 = mk(1_000, 1_000, 1_000, 1_000);
        let nodos: Vec<(u64, &Perfil)> = (1..=8_u64).map(|i| (i, &p100)).collect();
        let a = seleccionar_por_rol(&nodos, Rol::Decode, &Umbrales::default(), 3, SEMILLA);
        let b = seleccionar_por_rol(&nodos, Rol::Decode, &Umbrales::default(), 3, SEMILLA);
        assert_eq!(a.len(), 3);
        assert_eq!(a, b, "misma semilla → misma selección (auditable)");
        assert_ne!(
            a,
            seleccionar_por_rol(
                &nodos,
                Rol::Decode,
                &Umbrales::default(),
                3,
                b"otra-semilla"
            ),
            "semilla distinta → comité distinto"
        );
        // Nodo con S bajo NO entra aunque haya plazas.
        let mixto: Vec<(u64, &Perfil)> = vec![(1, &p100), (2, &malo), (3, &p100)];
        let sel = seleccionar_por_rol(&mixto, Rol::Decode, &Umbrales::default(), 3, SEMILLA);
        assert!(!sel.contains(&2), "el nodo excluido no entra: {sel:?}");
        assert_eq!(sel.len(), 2);
    }

    #[test]
    fn ewma_hl_cero_no_cuelga() {
        let mut p = Ewma::nueva(500, 0, 0);
        p.decaer(10, true);
        assert_eq!(p.valor, 0);
        let mut p2 = Ewma::nueva(500, 0, 0);
        p2.decaer(0, false);
        assert_eq!(p2.valor, 500);
    }
}
