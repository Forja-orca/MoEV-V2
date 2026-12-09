# OPERATOR GUIDE — moev (iter-14)

Estado: release candidate preparado en iter-14 (ver evidence/rc-iter14.log).
Este guía describe instalación, arranque, perfiles, actualización, rollback
y diagnóstico con los comandos reales del workspace.

## 1. Instalación y build

Requisitos: Rust stable (1.100+ probado), cmake/make para dependencias C.
```bash
cargo build --release --workspace        # binario de release
cargo test  --release --workspace        # batería completa (31 suites)
cargo clippy --release --workspace --all-targets -- -W clippy::pedantic -W clippy::nursery
```
El build de release es reproducible: dos builds consecutivos con mismo
toolchain/Cargo.lock producen el mismo hash (verificado en
evidence/rc-iter14.log; el binario firmado y su SBOM viven junto al hash).

## 2. Arranque y perfiles

Los nodos se anuncian con un `NodeProfile` (protobuf, validación estricta
`decode_strict`: bounds físicos, ASN ≠ 0, re-encode canónico). El nodo puede
arrancar en tres stages de autonomía del robot MAPE-K:
- stage 1 (observe-only): solo observa y registra; 0 acciones.
- stage 2 (guarded): propone acciones; las peligrosas quedan guardadas
  (executed=false) hasta que el operador las revisa (RB-2).
- stage 3 (autónomo): ejecuta reparaciones rutinarias; las peligrosas siguen
  guardadas. Regla de operación: subir de stage solo tras ≥1 h observe-only
  sin falsos positivos (evidence/robot-observe-1h-real.log).

## 3. Actualización y rollback

- La actualización vigila con `update_healthcheck_result`: 3 fallos
  consecutivos abren el breaker (`EscalateTicket`); ventana 3600 s; tras la
  ventana el circuito cierra y reintenta (RB-3).
- Rollback: `RevertUpdate` es la acción de reparación en stage 3; el ledger
  registra cada decisión con hash-chain (verificable; corrupción → RB-4).

## 4. Diagnóstico

- Redes: política de egreso kernel+relay de UNA SOLA fuente
  (scripts/t14_policy_emit.py; desync → el broker no arranca, D-28). El
  relay exige token Ed25519 por conexión (anti-replay).
- Receipts: toda sesión emite cadena firmada + ChainAnchor; verificar con
  `verify_with_signatures` + `anchor.verify` (truncado → rechazo, ISS-1).
- ASN: attestación dual-source con consenso (D-27): discrepancia entre
  fuentes → `AsnUncertain` (no alimenta reputación).
- Logs de verificación: todo en `evidence/`; cada afirmación del CHANGELOG
  enlaza su log. Sin log, no se afirma.
