# Auditoría de ojos nuevos — iter-75 (2026-12-23): aislamiento del keychain en los smokes

Base: `iter-74` (`PR-Q`). Cierre de la brecha P2 «aislamiento keychain en `smoke-*.sh`» de la auditoría fresca anterior.

## 1. Hallazgo y mutación

| ID | Sev | Archivo | Defecto / brecha real | Base técnica | Fix aplicado | Verificación |
| --- | --- | --- | --- | --- | --- | --- |
| F-75-01 | P2 (operación / secretos) | `scripts/smoke-olmoe-gateway.sh`, `scripts/smoke-moe-gateway.sh`, `scripts/smoke-rpc-cluster.sh`, `scripts/smoke-rpc-gptoss.sh` | Los smokes lanzaban `moev-gateway --config "$GATEWAY_CFG" --new-key` con las configs de referencia (`config/gateway.*.toml`), que no fijan `volatile_keys` (default `false`): cada corrida escribía el digest de la key en el **keychain del operador** (servicio `moev-gateway`). Un smoke no debe mutar el keychain de la máquina. | `moev-gateway/src/config.rs`: `volatile_keys = true` usa `VolatileKeyStore` (clave solo en memoria, impresa una vez en `gw.out`); `deny_unknown_fields` exige la clave en la raíz del TOML. | Cada script construye una copia efectiva `$WORK_DIR/gateway-effective.toml`: si la config ya trae `volatile_keys = true` la copia tal cual; si no, antepone `volatile_keys = true` y elimina cualquier `volatile_keys` previo (sustituye `false`). El gateway se lanza con `--config "$EFFECTIVE_CFG"`; se registra `gateway_cfg_effective: ... (volatile_keys = true: keychain del operador intacto)`. | `bash -n` OK en los 4 scripts; smoke real `smoke-olmoe-gateway.sh` con config temporal **sin** `volatile_keys` (puertos `8092/8093`, `WORK_DIR` aislado): `gateway-effective.toml` generado con `volatile_keys = true` en la primera línea, `SMOKE_OLMOE_GATEWAY_OK`, `sse_receipt_token_count: 32`, `sse_receipt_cu_used_milli: 12`, `key_leak_check_sk_moev_occurrences=0` (`evidence/iter75-smoke-keychain-isolation.log`). |

## 2. Evidencia

- `evidence/iter75-smoke-keychain-isolation.log` (`14 564 B`, LF, 0 CR, sha256 `200bfa5feae9a52835ebeb66aeed5e9142066398eb7e3fba20eab7d024314e5c`): smoke real con `llama-server` + `OLMoE-1B-7B-0924-Instruct Q4_K_M` + `moev-gateway` release (`/d/cargo-target/moev-iter48/release/moev-gateway.exe`) en loopback `127.0.0.1:8092/8093` (sin tocar la demo viva `8080/8087`). La config de entrada `/d/moev-prueba-20261213/gateway-olmoe-i75-src.toml` es `config/gateway.olmoe.toml` con puertos `8092/8093` y **sin** `volatile_keys`; el script generó `gateway-effective.toml` y el gateway arrancó con él.
- El binario release usado es el ya existente; `iter-75` solo cambia scripts (no hay cambio de comportamiento del gateway que requiera recompilar para esta prueba). Los smokes `smoke-moe-gateway.sh`, `smoke-rpc-cluster.sh` y `smoke-rpc-gptoss.sh` se validaron por sintaxis (`bash -n`) y por la misma lógica de bloque efectivo; no se ejecutaron en esta iteración.

## 3. Límite honesto

- No se verificó en esta máquina que el keychain del SO no reciba escrituras (no se inspecciona el keychain del operador por política); la garantía es estructural: el binario recibe una config con `volatile_keys = true` y `--new-key` usa el almacén volátil en ese camino (verificado para el smoke OLMoE por `evidence/iter75-...` y el comportamiento de `iter-51`).
