# ITERACION-8-ESTADO.md — Agente Reactivo Determinista + verificaciones (2026-12-09)

## COMPLETADO CON LOG (criterio REGLA CERO: nada verde sin log)

1. **Diseño del agente (mandato completo)**: docs/AGENT_REACTIVE_DESIGN.md
   (MAPE-K C1-C5+C7, 6 reglas, 7 acciones, FSM, modos, presupuesto),
   config/agent_rules.toml + agent_actions.toml (versionados, parseados por
   el motor vía include_str), docs/ISOLATION_MATRIX.md (tiers REALES sin
   microVM en Windows/Android), docs/NETWORK_POLICY.md (allowlist 3 destinos
   + DNS pinning), scripts/nftables-moev.sh + scripts/seccomp-moev.json.
2. **Crate moev-agent IMPLEMENTADO**: clippy pedantic+nursery EXIT 0
   (evidence/agent-clippy.log), 26 tests verdes en 5 suites
   (evidence/agent-tests.log): 17 unitarios + 6 fault-sim (reparación
   exitosa ACEPTADA + reparación fallida REVERTIDA ≤30 s + breaker→escalado
   + bizantino + red + overload + stage 1 no ejecuta, evidence/
   agent-faultsim.log) + 2 proptest de determinismo 100 % + bench del bucle
   MAPE-K: 1000 iteraciones en 215 ms → **0.215 ms/iter, criterio <100 ms ✓**
   (evidence/agent-bench-mapek.log). Ledger firmado ed25519+blake3 con hash
   chain verificable. Sandbox SIN shell/sockets/escritura de binarios POR
   CONSTRUCCIÓN (enum cerrado + allowlist, testeado).
3. **T3 QEMU CERRADO**: builds musl arm64+armv7 EXIT 0 y SELFTEST OK en
   AMBAS arquitecturas bajo QEMU con el MISMO root hash eb66a86c…
   (determinismo cross-platform) — evidence/qemu-selftest.log.
4. **T4 fuzz CERRADO**: 3 objetivos × 10^6 ejecuciones, exit 0 cada uno,
   0 crashes de librería — evidence/fuzz-t4.log.
5. **T2 Miri (iter-7)**: 4/4 stages exit 0 — evidence/miri-scoped.log.
6. **T5 push (iter-7)**: 6 alternativas con errores exactos + tmpfiles.org
   funcionando — evidence/push-remotos-v2-errores.txt.
7. **Gobierno**: SUPUESTOS S-50 (fuentes: Egret URL verificada; kavach
   candidato; bcinr-logic/selfheal nombradas por el operador) + S-51
   (kernel-bypass = host objetivo), DECISIONES D-14, CHANGELOG 0.2.2,
   RIESGOS R-17/18/19.
8. **Persistencia**: commits f7c5b45 (agente v1.3) + 667630b (verificaciones)
   + tarballs + moev.bundle.

## EN CURSO AL CORTE (sin fallo registrado — rabo lento conocido)

Suites de propiedades de 128 casos (puerta de CI del motor base para la
release del agente): prop-release-128 con 11/12 propiedades ok y
prop_committee_session ejecutándose >40 min sin fallo (rabo lento conocido
de iter-2); prop-dev-128 lanzada en paralelo, misma situación. Los procesos
mueren con la sesión: sin log final verde = NO se declara cierre de la
puerta; el agente queda en stage 1 observe-only (que NO requiere ejecutar
nada). Reanudación EXACTA:
```bash
cd /home/z/my-project/download/moev && . "$HOME/.cargo/env"
PROPTEST_CASES=128 CARGO_TARGET_DIR=/tmp/tquick cargo test --release \
  -p moev-core --test properties -- --test-threads=2   # y sin --release para dev
```
(Espera razonable: committee_session ≈ 30-60 min por suite en 2 núcleos.)

## SILENCIO OBLIGATORIO (retroactivo, iter-9)

Añadido a posteriori por el orquestador de iter-9. Las afirmaciones prohibidas de este entregable están listadas en evidence/SILENCIO.md (bloque SILENCIO RETROACTIVO de iter-8). Ninguna de esas afirmaciones puede citarse sin su desbloqueo.
