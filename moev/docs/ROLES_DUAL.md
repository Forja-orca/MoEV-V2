# ROLES_DUAL.md — Guía operativa de los dos roles (`ADR-027`)

MoEV no necesita una arquitectura nueva para tener inferencia y verificación a
la vez: el plano **on-path** sirve tokens y el plano **off-path** verifica sin
añadir RTT por token (`docs/ONPATH_VS_OFFPATH.md`). Esta guía muestra cómo
configurar cada nodo.

## Nodo rico (inferencia)

- Computa: comité de decode/prefill (`llama.cpp` RPC / GPU) y `moev-gateway`.
- Gateway: `role = "inference"` (default) o `"hybrid"`; `backend_url` apunta
  al motor. Sirve `/v1/chat/completions`, `/message`, `/v1/receipts/*`,
  `/v1/transparency/*` y aloja `/v1/audit/*` para que otros lo auditen.
- Pago: `CU` por `resource-hour` (`ADR-023`) sobre tokens verificados.

```toml
# gateway del rico
bind = "127.0.0.1"
port = 8087
role = "inference"
backend_url = "http://127.0.0.1:8080"
receipt_key_path = "receipt.key"
```

## Nodo pobre (auditor)

- Hardware: cualquier CPU; **sin GPU, sin pesos, sin `moev-ffi`**.
- Gateway en rol auditor: `role = "auditor"`, sin `backend_url` (la validación
  rechaza la combinación). Responde `403 inference_disabled_for_role` en
  `/v1/chat/completions` y `/message`, y `[]` en `/v1/models`; conserva
  `/health`, `/v1/audit/*`, `/v1/receipts/*`, `/v1/transparency/*`.

```toml
# gateway del pobre (solo verificación)
bind = "127.0.0.1"
port = 8790
role = "auditor"
volatile_keys = true          # solo si no quieres keychain; en producción usa keychain
audit_certificate_threshold = 2
[audit_auditor_pubkeys]
2 = "<64 hex de la clave pública Ed25519 del auditor 2>"
3 = "<64 hex de la clave pública Ed25519 del auditor 3>"
[quota]
mode = "session-log"
path = "auditor-session.moevlog"
```

También se puede sobrescribir el rol en la línea de comandos:

```bash
moev-gateway --config gateway.toml --role auditor
moev profile set auditor --data-dir <dir>   # perfil local del operador
```

## Flujo de verificación y certificado

1. El rico emite un receipt Ed25519 (`GET /v1/receipts/{id}` y
   `/v1/receipts/{id}/proof`) y lo publica en el log de transparencia
   (`/v1/transparency/checkpoint`, `/consistency`).
2. Un retador abre un desafío (`POST /v1/audit/challenge`).
3. `N` auditores distintos (≥ 2) verifican el receipt y firman
   `AuditVerdict::Valid` (`POST /v1/audit/verdict`, persistido como `AUDV1`,
   `kind = 4`).
4. Un agregador empaqueta los veredictos en `AuditCertificate` (`AUDC1`) y lo
   presenta en `POST /v1/audit/certificate`. El gateway verifica firmas,
   disjunción, `challenge_id` recalculado, umbral y anti-replay, y lo persiste
   (`kind = 8`). Respuesta: `auditors`, `threshold`, `certificate_id_hex`,
   `persisted_kind = 8`.

Verificar un certificado es hash + firma Ed25519 + Merkle: no recomputa el
modelo. El registro persistido y el conteo se consultan en `GET /v1/audit/status`.

## Pago de auditoría (`moev_core::credit`)

- `AUDIT_REWARD_MILLE = 100`: el 10 % del CU auditado por auditor `Valid`.
- `recompensa_auditoria_milli(cu_auditado, auditores, fee_disponible)` aplica
  un tope duro al fondo de auditoría (`FEE_AUDIT_MILLE = 30‰` del bruto); el
  exceso y el polvo quedan en el fondo. No se emite CU nuevo.
- Caso base (`p0 = 20‰`, 2 auditores): 0,4 % del bruto, `7,5×` por debajo del
  fondo del 3 %. Simulación: `docs/SIMULATION_UNTRUSTED_WORLD.md §14`.
- El pago por fraude probado (`EscrowLedger`: 20 % de la fianza al auditor)
  ya existía y no cambia.

## Límites actuales (honestos)

- No hay aún un binario `moev auditor` que haga el ciclo completo
  (descargar → recomputar → firmar → enviar) de forma desatendida.
- El pago está modelado y probado en `credit.rs` y en la simulación; falta
  cablearlo a la liquidación automática de sesión.
- `moev daemon` (consenso/DHT/relay) no tiene `--role`: es el plano de control
  del comité; un auditor puro no lo necesita.
