# Contribuir a MoEV

Gracias por tu interés en mejorar MoEV. Este documento describe el workflow
obligatorio, las reglas del proyecto y cómo enviar cambios. El proyecto
valora la honestidad por encima del volumen: un cambio pequeño con logs vale
más que un cambio grande sin evidencia.

## Workflow obligatorio

Antes de abrir un PR, ejecuta desde la raíz del repo:

```bash
cargo fmt
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --locked
```

La toolchain está fijada en `rust-toolchain.toml` (Rust 1.100.1); no
trabajes contra "stable". Si tocas el núcleo, ejecuta también los tests del
núcleo y déjalo constar en el PR:

```bash
cargo test --locked -p moev-core
```

## Reglas del proyecto

1. **Sin `unsafe` fuera de moev-ffi.** moev-core lleva
   `#![forbid(unsafe_code)]` y el resto del workspace sigue el mismo
   criterio. Todo `unsafe` vive en moev-ffi (enlace a llama.cpp) y debe
   estar justificado y documentado.
2. **Determinismo bit a bit.** Cualquier cambio que afecte a receipts,
   hashes o al ledger debe preservar la canonicidad bit a bit entre x86_64
   y aarch64 (Q5). Si el cambio puede alterar la representación de un
   receipt, ejecuta los tests de canonicidad antes de afirmar nada.
3. **Ledger honesto: no claim sin log.** Toda afirmación en la descripción
   de un PR, en un commit o en documentación debe rastrear a un log de
   ejecución real con su contexto (modelo, hardware, mock/real). Esta es la
   regla epistémica de [LEDGER.md](LEDGER.md): "si una afirmación no está en
   el ledger con log y contexto, no existe".
4. **Tests adversariales obligatorios.** Los cambios en consenso, receipts o
   rotación deben incluir tests adversariales (fallos, replay, entradas
   Byzantinas, casos límite). Un cambio en consenso/receipts/rotación sin
   tests adversariales no es mergeable.
5. **Crédito entero.** El crédito (CU) es entero; no introduzcas flotantes
   en rutas de liquidación o contabilidad.

## Cómo enviar un PR

1. Abre un issue primero para cambios no triviales: describe el problema,
   no solo la solución.
2. Ramifica desde `main` y mantén el cambio enfocado: una concernencia por
   PR.
3. Ejecuta el workflow completo de arriba y pega el resultado, o enlaza el
   log en `evidence/` si lo añadiste.
4. En la descripción del PR indica explícitamente: qué se verificó, qué NO
   se verificó, y en qué hardware/modelo. No afirmes más de lo que el log
   soporta.
5. No reescribas entradas anteriores de `LEDGER.md`: se añaden entradas
   nuevas por iteración; las anteriores no se reescriben.

## Cómo reportar issues

- Usa GitHub Issues con reproducción mínima: comando, salida, plataforma
  (SO, arquitectura), toolchain, y si fue con modelo real o mock.
- Para vulnerabilidades de seguridad NO uses issues públicos: sigue
  [SECURITY.md](SECURITY.md) (GitHub Security Advisories).

## Qué NO hacer

- Sin marketing en PRs ni issues: sin superlativos, sin emojis, sin tono
  promocional. Este es un proyecto de ingeniería; describe lo que el código
  hace y lo que el log muestra.
- No afirmes números no verificados (tests totales del workspace,
  throughput, latencia) sin log en `evidence/`.
- No te saltes los gates (`gates.sh`, CI) para "que pase".
- No añadas dependencias sin justificarlas: la cadena de suministro se
  audita con `cargo audit` en CI y las dependencias van pineadas con
  `--locked`.

## Licencia

Al contribuir aceptas que tus contribuciones se licencian bajo la Apache
License 2.0 (ver [LICENSE](LICENSE)).