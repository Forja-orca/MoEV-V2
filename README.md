# MoEV

![MoEV — motor de inferencia MoE distribuida con verificación criptográfica](docs/moev-banner.png)

Motor de inferencia MoE distribuida con verificación criptográfica del
trabajo: cada etapa de inferencia produce receipts firmados (Ed25519) con
enlaces Merkle/BLAKE3 que un comité local verifica antes de liquidar
crédito. Fase 1: núcleo portable en Rust con determinismo bit a bit
(`#![forbid(unsafe_code)]` en moev-core; todo `unsafe` vive en moev-ffi),
cuantización Int8 de escala declarada y canonicidad de receipts verificada
entre x86_64 y aarch64 (Q5).

## Arquitectura (crates)

| Crate | Papel |
| --- | --- |
| `moev-core` | Núcleo portable: Merkle, receipts Int8, comité, crédito (CU), ledger `.moevlog`, rotación de carga |
| `moev-prefill` | Presupuesto y medición de prefill |
| `moev-ffi` | Enlace a llama.cpp PINADO (feature `llama`; sin ella compila y degrada con honestidad) |
| `moev-node` | Nodo ejecutor (binario `moev` con `selftest`) |
| `moev-net` | Transporte y handoff entre clusters (`moev-handoff`) |
| `moev-consensus` | Consenso HotStuff con checkpoints y view-change |
| `moev-dht` | DHT de descubrimiento |
| `moev-agent` | Acciones del agente y canonicidad de receipts |
| `moev-relay` | Relay de sesión |

La rotación fractal de carga (ADR-019) vive en
`crates/moev-core/src/rotation/`: justicia DRR por aporte (cota
`|S_i/w_i − S_j/w_j| ≤ 2q`, independiente de N), asignación
power-of-two-choices (carga máx ∝ ln ln n / ln d + O(1)), dedup
`(epoch, seq)` idempotente del handoff make-before-break y erasure coding
Reed–Solomon Cauchy sobre GF(2⁸) (RS(20,12) sobrevive 8 pérdidas). Los
criterios cuantificados están en
`crates/moev-core/tests/rotation_cierre_iss8.rs`.

## Inicio rápido

```bash
# plan completo sin descargar nada (verifica RAM/disco del perfil)
bash bootstrap.sh --dry-run

# toolchain + modelo pineados (perfil tiny: Qwen2.5-0.5B, ~330 MB)
bash bootstrap.sh --model tiny

# selftest del nodo
cargo run --release --locked --bin moev -- selftest --data-dir /tmp/moev --k 4

# tests del núcleo
cargo test --locked -p moev-core
```

`bootstrap.sh` es idempotente y determinista: cada artefacto se verifica
por sha256/commit contra `pins/` (Rust 1.100.1, cosign 2.4.1, llama.cpp,
qemu-xtensa, modelo GGUF) y falla sin descargar nada si el pin no cuadra.
Sin modelo real, `moev-ffi` compila sin enlazar llama.cpp y los tests de
modelo real se saltan con mensaje claro: sin modelo NO se afirma nada.

## Verificación

- **CI** (`.github/workflows/ci.yml`): 11 jobs — x86_64 y aarch64 (con
  canonicidad Q5 de receipts bajo qemu), Windows MSVC y MinGW, Android
  arm64/armv7, Miri, fuzzing (10⁶ iteraciones por objetivo), gate de RSS
  2 GB bajo el contexto de 32K, cadena de suministro (`cargo audit`) y
  instalador de operador.
- **gates.sh**: suite de gates del sandbox (build + test + clippy pedantic
  + fmt + miri + fuzz).
- Los 48 tests de moev-core (38 de librería + 10 de integración) incluyen
  los criterios de cierre de ISS-8 (WDRR ≤ 2q, ln ln n, replay
  idempotente, RS(20,12) con 8 pérdidas).

## Documentos

- `LEDGER.md` — bitácora por iteración con evidencia en `evidence/`.
- `DECISIONES.md` — ADRs (019: rotación fractal; 016/017/018: roles,
  handoff, federación).
- `docs/ROTACION_FRACTAL.md` — derivaciones matemáticas del bucle
  E→B→A→D→C (admisión Pollaczek–Khinchine, 2-elecciones, DRR, MBB,
  erasure binomial exacto) con el oráculo ejecutable
  `scripts/rotation_model.py`.
- `docs/HANDOFF_CONTRACT.md`, `docs/HANDOFF_SECURITY.md`,
  `BLOQUEOS_EXTERNOS.md`, `ISSUES.md`, `RIESGOS.md`, `SUPUESTOS.md` —
  contratos y estado honesto de lo que NO está medido/verificado todavía.

## Licencia

Apache License 2.0 — ver [LICENSE](LICENSE).
