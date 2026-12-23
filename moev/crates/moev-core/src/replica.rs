//! ISS-7 (iter-22 T1) — réplica ADAPTIVA de expertos calientes en el MOTOR.
//!
//! Iter-21 T2 (evidence/T2-mock-realista.log) midió el colapso con hotspots:
//! 74,6 → 6,5 tok/s con Zipf(1.15) sobre 256 expertos, y probó que la réplica
//! ESTÁTICA del top-16 aporta marginal (6,8 tok/s): el hotspot residual que
//! queda por debajo del top estático no se mueve. La política que falta vive
//! AQUÍ, como código del motor (no del test):
//!
//! 1. **Contador por experto con VENTANA DESLIZANTE** de `N` tokens
//!    (por defecto 512): al entrar un token se suma; al salir de la ventana
//!    se resta. La participación se mide en TOKENS que activaron al experto
//!    (`share`); ver la nota de factibilidad en `ActivationWindow`.
//! 2. **Umbral**: si un experto supera `share_threshold` (20%) de los tokens
//!    de la ventana, se REPLICA en un segundo nodo — o en un segundo slot
//!    del mismo nodo en el sandbox (`max_nodes_per_expert`).
//! 3. **Enrutamiento por COLA MENOR**: cada llamada del token va al nodo
//!    menos cargado entre los que sirven a ese experto; los empates se
//!    resuelven por ROTACIÓN determinista (nada de azar ni reloj de pared:
//!    ADR-014 — el motor entero es reproducible).
//!
//! El rebalance ocurre en el borde de ventana (`tokens_seen % N == 0`):
//! replica los expertos sobre el umbral ordenados por participación
//! descendente y RETIRA réplicas de expertos cuya participación caiga por
//! debajo de la mitad del umbral (histéresis simple para no oscilar).
//! Las llamadas ya en vuelo completan en su nodo asignado; el cambio solo
//! afecta a llamadas nuevas — igual que haría el plano de control real.

/// Política de réplica adaptiva (ISS-7). Valores por defecto = prompt iter-22.
#[derive(Clone, Debug)]
pub struct ReplicaPolicy {
    /// Ventana deslizante en tokens (N del prompt).
    pub window_tokens: usize,
    /// Umbral de participación en la ventana que dispara la réplica (20%).
    pub share_threshold: f64,
    /// Máximo de nodos que sirven a un experto (owner + réplicas; 2 = un
    /// segundo nodo, o segundo slot del mismo nodo en sandbox).
    pub max_nodes_per_expert: usize,
    /// Máximo de expertos replicados simultáneamente (presupuesto de memoria).
    pub max_replicated_experts: usize,
}

impl Default for ReplicaPolicy {
    fn default() -> Self {
        Self {
            window_tokens: 512,
            share_threshold: 0.20,
            max_nodes_per_expert: 2,
            max_replicated_experts: 8,
        }
    }
}

/// Ventana deslizante de activaciones por experto (regla 1).
///
/// La PARTICIPACIÓN se mide en TOKENS: `tokens que activaron al experto /
/// tokens de la ventana`. Es la única lectura factible del umbral del 20%:
/// como el muestreo top-k es SIN reemplazo, un experto recibe a lo sumo una
/// llamada por token, así que su cuota de LLAMADAS está acotada por
/// `1/top_k` (12,5% con `top_k=8`) y un umbral del 20% sobre llamadas jamás se
/// dispararía — medido en iter-22 T1 (ninguna réplica con la lectura por
/// llamadas). Los conteos son `u64`; la participación es una división float
/// SOLO para comparar contra el umbral (misma operación en toda ISA — sin
/// acumulación secuencial de floats, ADR-014).
pub struct ActivationWindow {
    capacity: usize,
    /// Tokens de la ventana que activaron a cada experto.
    counts: Vec<u64>,
    /// Expertos activados por cada token aún dentro de la ventana.
    ring: std::collections::VecDeque<Vec<u32>>,
    /// Activaciones brutas (llamadas) acumuladas en la ventana — telemetría.
    total: u64,
}

impl ActivationWindow {
    /// Crea la ventana con capacidad (tokens) y número de expertos.
    #[must_use]
    pub fn new(capacity: usize, num_experts: usize) -> Self {
        Self {
            capacity,
            counts: vec![0_u64; num_experts],
            ring: std::collections::VecDeque::with_capacity(capacity),
            total: 0,
        }
    }

    /// Registra un token (sus expertos top-k) y desliza si la ventana llena.
    /// Cada experto cuenta UNA VEZ por token aunque el motor lo repita.
    pub fn record(&mut self, experts: &[usize]) {
        if self.ring.len() == self.capacity {
            if let Some(salido) = self.ring.pop_front() {
                self.total -= salido.len() as u64;
                for e in &salido {
                    self.counts[*e as usize] -= 1;
                }
            }
        }
        let mut uniq: Vec<u32> = Vec::with_capacity(experts.len());
        for &e in experts {
            if e >= self.counts.len() {
                continue;
            }
            // R-16: índices de experto < num_experts (acotado arriba).
            #[allow(clippy::cast_possible_truncation)]
            let e_u32 = e as u32;
            if !uniq.contains(&e_u32) {
                uniq.push(e_u32);
                self.counts[e] += 1;
            }
        }
        self.total += uniq.len() as u64;
        self.ring.push_back(uniq);
    }

    /// Participación del experto `e` en la ventana, en tokens.
    ///
    /// La división float es SOLO para comparar contra el umbral (misma
    /// operación en toda ISA): no entra en receipts ni en bit a bit.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn share(&self, e: usize) -> f64 {
        if self.ring.is_empty() {
            0.0
        } else {
            self.counts[e] as f64 / self.ring.len() as f64
        }
    }

    /// Conteo bruto del experto `e` en la ventana.
    #[must_use]
    pub fn count(&self, e: usize) -> u64 {
        self.counts[e]
    }

    /// Tokens dentro de la ventana.
    #[must_use]
    pub fn len(&self) -> usize {
        self.ring.len()
    }

    /// Ventana vacía.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ring.is_empty()
    }
}

/// Enrutador adaptivo del motor (reglas 2 y 3): decide el nodo de cada
/// llamada según réplicas vigentes y cola menor, y rebalancea el conjunto
/// de réplicas en cada borde de ventana.
pub struct AdaptiveReplicaRouter {
    nodes: usize,
    num_experts: usize,
    policy: ReplicaPolicy,
    window: ActivationWindow,
    /// `assignments[e]` = nodos que sirven al experto `e` (owner primero, ASC).
    assignments: Vec<Vec<usize>>,
    /// Profundidad de cola ESTIMADA por nodo (el motor real la observa del
    /// plano de control; `release()` la decrementa al completar la llamada).
    queue: Vec<u64>,
    /// Contador de rotación por experto para desempates deterministas.
    rotation: Vec<u32>,
    tokens_seen: u64,
    rebalances: u64,
}

impl AdaptiveReplicaRouter {
    /// Crea el enrutador con asignación round-robin inicial de réplicas.
    ///
    /// # Panics
    /// Si `nodes == 0` (un router sin nodos no tiene sentido físico).
    #[must_use]
    pub fn new(nodes: usize, num_experts: usize, policy: ReplicaPolicy) -> Self {
        assert!(nodes >= 1, "al menos un nodo");
        let assignments = (0..num_experts)
            .map(|e| vec![e % nodes])
            .collect::<Vec<_>>();
        Self {
            nodes,
            num_experts,
            window: ActivationWindow::new(policy.window_tokens, num_experts),
            assignments,
            queue: vec![0_u64; nodes],
            rotation: vec![0_u32; num_experts],
            tokens_seen: 0,
            rebalances: 0,
            policy,
        }
    }

    /// Nodos que sirven al experto `e`.
    #[must_use]
    pub fn replicas_of(&self, e: usize) -> &[usize] {
        &self.assignments[e]
    }

    /// Tokens procesados y rebalances ejecutados (telemetría del motor).
    #[must_use]
    pub const fn stats(&self) -> (u64, u64) {
        (self.tokens_seen, self.rebalances)
    }

    /// Ventana de activaciones (para telemetría y tests).
    #[must_use]
    pub const fn window(&self) -> &ActivationWindow {
        &self.window
    }

    /// El plano de control reporta las colas REALES (el enrutador no las
    /// inventa: las observa). Usado por el simulador y por el pipeline.
    ///
    /// # Panics
    /// Si `depths.len() != nodes` (una profundidad por nodo, invariante).
    pub fn set_queue_depths(&mut self, depths: &[u64]) {
        assert_eq!(depths.len(), self.nodes, "una profundidad por nodo");
        self.queue.copy_from_slice(depths);
    }

    /// Una llamada en vuelo se completó: libera un crédito de cola.
    pub fn release(&mut self, node: usize) {
        self.queue[node] = self.queue[node].saturating_sub(1);
    }

    /// Registra un token (actualiza la ventana, rebalancea en el borde) y
    /// devuelve el nodo elegido para CADA llamada del token (cola menor).
    pub fn record_and_route(&mut self, experts: &[usize]) -> Vec<usize> {
        self.window.record(experts);
        self.tokens_seen += 1;
        if self
            .tokens_seen
            .is_multiple_of(self.policy.window_tokens as u64)
        {
            self.rebalance();
        }
        experts.iter().map(|e| self.route_one(*e)).collect()
    }

    /// Regla 3 (zero-alloc, `iter-63`): el nodo MENOS CARGADO entre los que
    /// sirven al experto; empate → rotación determinista entre los empatados.
    fn route_one(&mut self, e: usize) -> usize {
        let cands = &self.assignments[e];
        let mut min_q = u64::MAX;
        let mut ties = 0_usize;
        for &n in cands {
            let q = self.queue[n];
            if q < min_q {
                min_q = q;
                ties = 1;
            } else if q == min_q {
                ties += 1;
            }
        }
        let target = if ties <= 1 {
            0
        } else {
            let idx = (self.rotation[e] as usize) % ties;
            self.rotation[e] = self.rotation[e].wrapping_add(1);
            idx
        };
        let mut seen = 0_usize;
        let mut elegido = cands[0];
        for &n in cands {
            if self.queue[n] == min_q {
                if seen == target {
                    elegido = n;
                    break;
                }
                seen += 1;
            }
        }
        self.queue[elegido] = self.queue[elegido].saturating_add(1);
        elegido
    }

    /// Regla 2 en el borde de ventana: replica los expertos con participación
    /// sobre el umbral (ordenados por participación DESC, desempate por índice
    /// ASC) y retira réplicas de expertos por debajo de la mitad del umbral.
    /// Determinista: solo conteos enteros y desempates por id.
    ///
    /// # Panics
    /// Si un índice de experto queda fuera de `assignments` (invariante
    /// interna: assignments se crea con `num_experts` entradas).
    pub fn rebalance(&mut self) {
        // Candidatos a replicar, ordenados por participación descendente.
        let mut candidatos: Vec<(usize, f64)> = (0..self.num_experts)
            .map(|e| (e, self.window.share(e)))
            .filter(|(e, s)| {
                *s > self.policy.share_threshold
                    && self.assignments[*e].len() < self.policy.max_nodes_per_expert
            })
            .collect();
        candidatos.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));

        // iter-63 (P1 fix): respetar el presupuesto TOTAL de expertos replicados
        // (antes no restaba los ya replicados y acababa replicando todo el modelo).
        let already_replicated = self
            .assignments
            .iter()
            .filter(|a| a.len() > 1)
            .count();
        let budget = self
            .policy
            .max_replicated_experts
            .saturating_sub(already_replicated);
        for (e, _) in candidatos.into_iter().take(budget) {
            // Nodo destino: el MENOS CARGADO de los que aún no sirven a `e`.
            let ya_sirven = &self.assignments[e];
            if let Some((destino, _)) = (0..self.nodes)
                .filter(|n| !ya_sirven.contains(n))
                .map(|n| (n, self.queue[n]))
                .min_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)))
            {
                self.assignments[e].push(destino);
                // Preservar siempre el owner original en el índice 0 (`iter-63`).
                self.assignments[e][1..].sort_unstable();
            }
        }

        // Retiro con histéresis: participación <= umbral/2 → solo owner.
        let mitad = self.policy.share_threshold / 2.0;
        for e in 0..self.num_experts {
            if self.window.share(e) <= mitad && self.assignments[e].len() > 1 {
                self.assignments[e].truncate(1);
            }
        }
        self.rebalances += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La ventana deslizante cuenta EXACTO: entra/sale suma/resta.
    #[test]
    fn ventana_deslizante_cuenta_exacta() {
        let mut w = ActivationWindow::new(3, 8);
        for tok in [[0, 1], [0, 2], [0, 3]] {
            w.record(&tok);
        }
        assert_eq!(w.count(0), 3, "e0 en los 3 tokens");
        assert_eq!(w.count(1), 1);
        w.record(&[4, 5]); // el token [0,1] sale de la ventana (capacidad 3)
        assert_eq!(w.count(0), 2, "deslizamiento restó el token más viejo");
        assert_eq!(w.count(1), 0, "el experto 1 salió de la ventana");
        assert_eq!(w.count(4), 1);
        assert_eq!(w.len(), 3);
        assert_eq!(
            w.share(0),
            2.0 / 3.0,
            "participación en TOKENS de la ventana"
        );
    }

    /// El umbral del 20% replica SOLO al hotspot de la ventana.
    #[test]
    fn umbral_20pct_replica_solo_al_hotspot() {
        let mut router = AdaptiveReplicaRouter::new(4, 16, ReplicaPolicy::default());
        // 512 tokens con e0 en el 25% y e1 en el 10%: ventana exacta.
        for t in 0..512 {
            let mut tok = vec![2 + (t % 14)]; // relleno distribuido
            if t % 4 == 0 {
                tok.push(0); // 25% para e0
            }
            if t % 10 == 0 {
                tok.push(1); // 10% para e1
            }
            router.record_and_route(&tok);
        }
        assert_eq!(router.stats().1, 1, "un rebalance al cerrar la ventana");
        assert_eq!(router.replicas_of(0).len(), 2, "e0 (25%>20%) replicado");
        assert_eq!(router.replicas_of(1).len(), 1, "e1 (10%<20%) NO replicado");
        assert!(
            router.window().share(0) > 0.20,
            "sanidad: e0 sobre el umbral"
        );
    }

    /// Regla 3: cola menor entre réplicas; empate → rotación determinista.
    #[test]
    fn ruta_al_nodo_menos_cargado() {
        let mut router = AdaptiveReplicaRouter::new(4, 8, ReplicaPolicy::default());
        router.set_queue_depths(&[5, 1, 5, 5]);
        // experto 2 tiene owner = nodo 2; fuerza réplica en nodo 1.
        router.assignments[2] = vec![2, 1];
        assert_eq!(router.route_one(2), 1, "cola menor gana (1 < 2)");
        assert_eq!(router.queue[1], 2, "la elección carga la cola elegida");

        // Empate: dos réplicas con la misma cola → rotación determinista.
        let mut router = AdaptiveReplicaRouter::new(4, 8, ReplicaPolicy::default());
        router.assignments[3] = vec![0, 3];
        let r1 = router.route_one(3); // colas 0/0 → empate → rotación idx 0 → 0
        let r2 = router.route_one(3); // colas 1/0 → cola menor real → 3
        assert_eq!(r1, 0, "primer empate → primer empatado (rotación)");
        assert_eq!(r2, 3, "la cola menor real decide apenas se desequilibra");
        let r3 = router.route_one(3); // colas 1/1 → empate → rotación idx 1 → 3
        let r4 = router.route_one(3); // colas 1/2 → cola menor → 0
        assert_eq!(r3, 3, "empate → rotación continua");
        assert_eq!(r4, 0, "y la cola menor vuelve a mandar");
        assert_eq!(
            (router.queue[0], router.queue[3]),
            (2, 2),
            "la rotación bajo empate reparte la carga en partes iguales"
        );
        let r5 = router.route_one(3); // colas 2/2 → empate → rotación → 0
        assert!(
            r5 == 0 || r5 == 3,
            "siempre elige entre las réplicas del experto"
        );
        router.release(0);
        router.release(3);
        assert_eq!(
            (router.queue[0], router.queue[3]),
            (2, 1),
            "release() libera UN crédito por llamada completada (traza: q0={q0_final} q3={q3_final})",
            q0_final = router.queue[0],
            q3_final = router.queue[3]
        );
    }

    /// El rebalance es DETERMINISTA: mismo flujo → mismas asignaciones.
    #[test]
    fn rebalance_determinista() {
        use crate::mock_qwen4::{SplitMix64, ZipfExperts};
        // Misma semilla del proyecto (T1/T2, iter-21/22) — agrupación a posta.
        #[allow(clippy::unusual_byte_groupings)]
        const SEMILLA: u64 = 0xA11CE_C0DE;
        let zipf = ZipfExperts::new(1.15, 256);
        let flujo = |rng: &mut SplitMix64| -> Vec<Vec<usize>> {
            (0..1024)
                .map(|_| zipf.sample_top_k(rng, crate::mock_qwen4::TOP_K))
                .collect()
        };
        let mut rng_a = SplitMix64::new(SEMILLA);
        let tokens_a = flujo(&mut rng_a);
        let mut rng_b = SplitMix64::new(SEMILLA);
        let tokens_b = flujo(&mut rng_b);
        assert_eq!(tokens_a, tokens_b, "el flujo Zipf es determinista");

        let mut r1 = AdaptiveReplicaRouter::new(8, 256, ReplicaPolicy::default());
        let mut r2 = AdaptiveReplicaRouter::new(8, 256, ReplicaPolicy::default());
        let mut rutas1 = Vec::new();
        let mut rutas2 = Vec::new();
        for tok in &tokens_a {
            rutas1.push(r1.record_and_route(tok));
        }
        for tok in &tokens_b {
            rutas2.push(r2.record_and_route(tok));
        }
        assert_eq!(rutas1, rutas2, "mismo flujo → mismas rutas");
        assert_eq!(r1.stats(), (1024, 2), "2 rebalances en 1024 tokens");
        // Con la semántica por TOKENS, el hotspot e1 (inclusión ≈ 0.88 del
        // Zipf) queda replicado, y con él los expertos cuya inclusión en el
        // top-k supera el umbral del 20% (presupuesto: max_replicated_experts).
        let replicados: Vec<usize> = (0..256).filter(|e| r1.replicas_of(*e).len() > 1).collect();
        assert!(
            !replicados.is_empty(),
            "el hotspot Zipf debe disparar la réplica"
        );
        assert!(
            replicados.contains(&0),
            "e1 (participación ≈0.88 en tokens) debe estar replicado"
        );
        assert!(
            replicados.len() >= 4,
            "los expertos con inclusión >20% se replican; se obtuvieron {replicados:?}"
        );
        for e in &replicados {
            assert!(
                r1.window().share(*e) > 0.10,
                "retiro con histéresis respeta los replicados ({e})"
            );
        }
    }

    /// `release()` refleja la cola real: completar una llamada libera crédito.
    #[test]
    fn release_libera_cola() {
        let mut router = AdaptiveReplicaRouter::new(2, 4, ReplicaPolicy::default());
        router.set_queue_depths(&[0, 0]);
        let n = router.route_one(1); // owner del experto 1 = nodo 1
        assert_eq!(n, 1);
        assert_eq!(router.queue[1], 1);
        router.release(1);
        assert_eq!(router.queue[1], 0);
        router.release(1); // saturación: nunca bajo cero
        assert_eq!(router.queue[1], 0);
    }
}
