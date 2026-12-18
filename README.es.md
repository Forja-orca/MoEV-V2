[English](README.md) · **Español**

# MoEV — motor de inferencia MoE distribuida con verificación criptográfica

![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg) ![Rust](https://img.shields.io/badge/rust-1.100.1-orange.svg) ![Tests](https://img.shields.io/badge/tests_moev--core-82%2F82-brightgreen.svg) ![Status](https://img.shields.io/badge/status-iter--35-lightgrey.svg)

![MoEV — motor de inferencia MoE distribuida con verificación criptográfica](docs/moev-banner.png)

MoEV es un motor de inferencia distribuida para modelos Mixture-of-Experts
(MoE) con verificación criptográfica del trabajo: cada etapa de inferencia
produce receipts firmados con Ed25519 y enlaces Merkle/BLAKE3 que un comité
local verifica antes de liquidar crédito (CU, unidades enteras). El núcleo
es Rust portable con determinismo bit a bit: `#![forbid(unsafe_code)]` en
moev-core, todo `unsafe` confinado a moev-ffi, cuantización Int8 de escala
declarada y canonicidad de receipts verificada entre x86_64 y aarch64.

## ¿Qué es y qué NO es?

**Es**: un motor de inferencia MoE donde el trabajo de cada nodo se verifica
con receipts firmados (Ed25519 + Merkle/BLAKE3), un comité local los valida
antes de liquidar crédito entero (CU), la coordinación entre nodos usa
consenso HotStuff BFT con checkpoints y view-change, la carga se reparte con
rotación fractal (ADR-019) y el descubrimiento de nodos usa una DHT con
admisión.

**NO es**: un orquestador de GPU tipo DeepSpeed o vLLM. MoEV opera en la
capa de confianza, verificación e incentivos; el cómputo real dentro de cada
nodo puede ser llama.cpp, vLLM, DeepSpeed o cualquier otro motor. MoEV
verifica qué trabajo se hizo y quién lo hizo, no cómo se implementa
internamente.

## Arquitectura: 9 crates

| Crate | Papel |
| --- | --- |
| `moev-core` | Núcleo portable: Merkle, receipts Int8, comité, crédito (CU), ledger `.moevlog`, rotación de carga make-before-break |
| `moev-prefill` | Presupuesto y medición de prefill |
| `moev-ffi` | Enlace a llama.cpp PINADO (feature `llama`; sin ella compila y degrada con honestidad) |
| `moev-node` | Nodo ejecutor (binario `moev` con `selftest`) |
| `moev-net` | Transporte y handoff entre clusters (`moev-handoff`) |
| `moev-consensus` | Consenso HotStuff con checkpoints y view-change |
| `moev-dht` | DHT de descubrimiento con admisión |
| `moev-agent` | Acciones del agente y canonicidad de receipts |
| `moev-relay` | Relay de sesión |

La rotación fractal de carga (ADR-019) vive en `crates/moev-core/src/rotation/`:
justicia DRR por aporte (cota `|S_i/w_i − S_j/w_j| ≤ 2q`, independiente de
N), asignación power-of-two-choices (carga máx ∝ ln ln n / ln d + O(1)),
dedup `(epoch, seq)` idempotente del handoff make-before-break y erasure
coding Reed–Solomon Cauchy sobre GF(2⁸) (RS(20,12) sobrevive 8 pérdidas).
Desde iter-35 rige la barrera D1b: `MbbPlan::validate()` exige además
sostenimiento post-cierre μ_B ≥ λ, con error dedicado
`MbbError::SostenimientoInsuficiente`.

## Inicio rápido

```bash
# plan completo sin descargar nada (verifica RAM/disco del perfil)
bash bootstrap.sh --dry-run

# toolchain + modelo pineados (perfil tiny)
bash bootstrap.sh --model tiny

# selftest del nodo
cargo run --release --locked --bin moev -- selftest --data-dir /tmp/moev --k 4

# tests del núcleo
cargo test --locked -p moev-core
```

`bootstrap.sh` es idempotente y determinista: verifica cada artefacto por
sha256/commit contra `pins/` (Rust 1.100.1, cosign 2.4.1, llama.cpp,
qemu-xtensa, modelo GGUF) y falla sin descargar nada si un pin no cuadra.

## Estado de verificación honesto

Este proyecto declara explícitamente qué está verificado y qué no.

**Verificado (iter-35)**:

- moev-core: 82 tests en verde en debug y en release (verificado localmente
  en este ciclo).
- Canonicidad de receipts entre x86_64 y aarch64 (Q5, bajo qemu en CI).
- CI (`.github/workflows/ci.yml`): x86_64, aarch64, Windows MSVC y MinGW,
  Android arm64/armv7, Miri, fuzzing, gate de RSS 2 GB y cadena de
  suministro (`cargo audit`).

La suite completa del workspace y sus detalles están documentados en
[LEDGER.md](LEDGER.md) y [evidence/](evidence/): cada afirmación rastrea a
un log con su contexto real (modelo, hardware, mock/real).

**NO verificado (dicho explícitamente)**:

- Red real multi-máquina.
- Operación continua 24 h.

El proyecto es honesto sobre lo que no está medido; no se afirma ningún
número que no rastree a un log en `evidence/`.

**Sin modelo real**: moev-ffi compila sin enlazar llama.cpp y los tests de
modelo real se saltan con mensaje claro. Sin modelo NO se afirma nada.

## Estructura del repo

```text
crates/              los 9 crates (ver tabla de arriba)
pins/                artefactos pineados: Rust 1.100.1, cosign 2.4.1,
                     commit de llama.cpp, qemu-xtensa, modelo GGUF
bootstrap.sh         reconstrucción determinista con verificación de pins
gates.sh             gates del sandbox: build, test, clippy, fmt, miri, fuzz
LEDGER.md            bitácora por iteración con evidencia en evidence/
evidence/            logs que respaldan cada afirmación (con contexto)
docs/                contratos y diseño: HANDOFF_CONTRACT,
                     HANDOFF_SECURITY, ROTACION_FRACTAL, ITER33_INFORME, API
.github/workflows/   CI (ci.yml)
```

## Documentación

- [LEDGER.md](LEDGER.md) — bitácora por iteración; cada afirmación con log
  y contexto real en `evidence/`.
- [DECISIONES.md](DECISIONES.md) — ADRs (019: rotación fractal;
  016/017/018: roles, handoff, federación).
- [docs/ROTACION_FRACTAL.md](docs/ROTACION_FRACTAL.md) — derivaciones
  matemáticas del bucle de rotación, con oráculo ejecutable
  (`scripts/rotation_model.py`).
- [docs/HANDOFF_CONTRACT.md](docs/HANDOFF_CONTRACT.md) y
  [docs/HANDOFF_SECURITY.md](docs/HANDOFF_SECURITY.md) — contrato de handoff
  y su análisis de seguridad.
- [docs/ITER33_INFORME.md](docs/ITER33_INFORME.md) — informe de iter-33.
- [RIESGOS.md](RIESGOS.md), [SUPUESTOS.md](SUPUESTOS.md),
  [ISSUES.md](ISSUES.md),
  [BLOQUEOS_EXTERNOS.md](BLOQUEOS_EXTERNOS.md) — estado honesto de riesgos,
  supuestos y bloqueos externos.
- [RECOVERY.md](RECOVERY.md) — recuperación desde paquete canónico.
  [PARALELISMO.md](PARALELISMO.md) — modelo de paralelismo.

## Contribuir y seguridad

- [CONTRIBUTING.md](CONTRIBUTING.md) — workflow, reglas del proyecto (sin
  `unsafe` fuera de moev-ffi, determinismo bit a bit, ledger honesto) y cómo
  enviar un PR.
- [SECURITY.md](SECURITY.md) — reporte privado de vulnerabilidades vía
  GitHub Security Advisories.
- [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) — Contributor Covenant 2.1.

## Licencia

Apache License 2.0 — ver [LICENSE](LICENSE).