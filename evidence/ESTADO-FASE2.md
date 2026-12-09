# ESTADO-FASE2.md — CONGELADA (2026-12-08)

**Fase 2 está CONGELADA** (mandato: no se avanza hasta que Fase 1 cierre).
El scaffold de 2026-12-07 se conserva intacto y sin avance posterior:
`moev-consensus` (HotStuff puro + 5 propiedades), `moev-net` (protobuf de
control + perfiles + constantes QUIC, endpoint `quinn` tras feature `quic`),
`moev-dht` (Kademlia-lite + bootstrap). Estado del scaffold: NO VALIDADO
como sistema (es código puro con gates de lógica, no integración).

## Backlog al reanudar (P1/P2/P3, en este orden)

**P1 — HotStuff: variante, safety y conteo de mensajes.**
1. Citar la variante exacta. El scaffold actual implementa el patrón
   dos-cadenas con commit del padre al formarse el QC del hijo (regla
   `parent.height+1 == block.height && parent.height > committed_height`).
   Debe decidirse y DOCUMENTARSE si eso es "chained HotStuff con commit de
   2-cadenas" (fast-path) o si se migrar al 3-chain clásico; la diferencia
   de safety en vistas asíncronas es la parte a justificar contra el §9.2 de
   la v1.1 (sincronía parcial, quórum 2f+1, intersección de quórums).
2. Demostrar safety: invariante a demostrar con las propiedades existentes +
   una nueva (dos réplicas honestas no comprometen bloques distintos a la
   misma altura ni tras view-change con QCs arrastrados).
3. Conteo de mensajes con Ed25519 individual: propuesta+2f+1 votos+QC por
   bloque → n=7: 1+(5)+difusión ≈ 7+13 = 20–26 msgs/bloque; n=13: ≈ 45–52.
   La afirmación "25 mensajes/bloque" del spec v1.1 queda en revisión hasta
   medirlo; si excede, se actualiza el spec (tarea de F2, no especular ahora).
4. Latencia de commit Ed25519 vs BLS agregado: números ya medidos en F1
   (Ed25519 ~0,7–1,3 ms; BLS ARM ~2,0–2,7 ms emulado, x86 ~0,9–2,3 ms). El
   punto de cruce (n*64 bytes por QC vs agregado) se calcula y ADR-016 se
   JUSTIFICA CON NÚMEROS, no con intuición.

**P2 — QUIC real.** Endpoint `quinn` funcional (feature `quic` ya declara el
helper) que transporte un mensaje de control entre DOS PROCESOS con test de
integración verde en Linux (`cargo test --release -p moev-net --features quic
--test integration_quic`). Sin eso `moev-net` sigue siendo esqueleto.

**P3 — DHT con bootstrap real.** Test de integración con ≥3 nodos (procesos
o tareas tokio) que se descubren, publican `NodeProfile` y se encuentran
mutuamente vía `closest_to`. Sin eso es Kademlia-lite de libro.

## Gates ya declarados para F2 (sin cambios)

TSan en `moev-net` cuando haya hilos/QUIC · Miri en `moev-consensus` · fuzzing
10⁶ de parsers protobuf/QUIC · E2E 5–10 nodos heterogéneos con
`moev selftest --distributed` · caída de líder ≤2 s · partición sin doble
gasto · ≤500 ms/token · 30 % bizantinos con slashing.
