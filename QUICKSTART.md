# QUICKSTART — MoEV en 5 pasos (hardware modesto → beta verificable)

Esta guía está pensada para alguien con un **portátil antiguo sin GPU**, un **móvil Android con Termux/proot** o un **PC doméstico** con GPU de consumo. No hace falta un centro de datos para probarlo. El crédito (`CU`) es contabilidad local del coordinador, no un pago.

## Paso 1 — Elige tu rol

| Tu hardware | Rol recomendado | Qué aporta |
| --- | --- | --- |
| Portátil sin GPU | `auditor` | Verifica recibos firmados (`Ed25519` + Merkle + `TOPLOC`); **no necesita GPU ni pesos**. En móviles Android (ARM64) solo se publica `moev` (autoprueba del núcleo), no la pasarela: **no probado**. |
| PC doméstico (RAM 16 GB+, GPU 6–12 GB opcional) | `hybrid` o `inference` | Ejecuta modelos MoE abiertos (`olmoe-7b`, `gpt-oss-20b`, `qwen3-30b-a3b`) vía `llama-server` y también audita. |

> **Nota honesta:** el `moev-gateway` actual funciona con registro cerrado de claves operado por un coordinador de confianza (`TCB`, `ADR-039`). El onboarding sin permisos por DHT (`self_certifying_node_ids`) queda planificado para `iter-96+`.

## Paso 2 — Consigue el binario y verifica su firma

El workflow [`.github/workflows/release.yml`](.github/workflows/release.yml) genera artefactos firmados con **Sigstore OIDC keyless** y procedencia **SLSA** para:

- `linux-x86_64`: `moev-linux-x86_64`, `moev-gateway-linux-x86_64`, `moev-desktop-linux-x86_64` (+ SBOM CycloneDX).
- `windows-x86_64`: `moev-windows-x86_64.exe`, `moev-gateway-windows-x86_64.exe`, `moev-desktop-windows-x86_64.exe`.
- `linux-aarch64` (musl estático): `moev-linux-aarch64` (compatible con SBCs ARM64 y Android Termux/proot).

> **Proyecto sin mantenimiento.** Ver el [README](README.md) para lo que funciona y lo que no.

Verifica integridad y firma antes de ejecutar:

```bash
sha256sum -c SHA256SUMS --ignore-missing
cosign verify-blob \
  --bundle moev-gateway-linux-x86_64.sigstore.json \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com \
  --certificate-identity-regexp '^https://github\.com/Forja-orca/MoEV-V2/\.github/workflows/release\.yml@' \
  moev-gateway-linux-x86_64
```

Los ficheros descargados llevan la plataforma en el nombre. **Después de verificarlos**, en Linux dales permiso de ejecución y llámalos por su ruta (donde los pasos dicen `moev-gateway`, usa `./moev-gateway`):

```bash
chmod +x moev-gateway-linux-x86_64
ln -s moev-gateway-linux-x86_64 moev-gateway
```

O compila desde fuente con Rust pineado (`1.100.1`):

```bash
git clone https://github.com/Forja-orca/MoEV-V2.git
cd MoEV-V2/moev
cargo build --locked --release -p moev-node -p moev-gateway
```

Para comprobar el núcleo en cualquier dispositivo (incluido ARM64):

```bash
./moev-linux-aarch64 selftest --data-dir ./moev-data --k 4
```

## Paso 3 — Inicializa configuración sin secretos

```bash
moev-gateway --init --config gateway.toml
```

- La clave API se guarda en el **keychain del SO**, nunca en `gateway.toml`. Se muestra **una sola vez**: expórtala como `MOEV_GATEWAY_KEY`.
- Con `gpt-oss-20b` cambia `chat_output = "raw"` por `chat_output = "harmony"`.
- Para activar el log tamper-proof `MOEVLOG2` + `.sl.hwm` (`ADR-038`), configura `receipt_key_path = "./gw-receipt.key"` en `gateway.toml`.
- Si eres solo verificador sin GPU, pon `role = "auditor"` (no admite `backend_url` y devuelve `403` si alguien intenta pedir inferencia).
- Puedes ajustar el quórum de slashing (`MUT-E10`) con `audit_slash_quorum = 3` (rango `2..=64`, defecto `2`) y registrar las claves de auditores/delatores/workers permitidos.

## Paso 4 — Arranca y comprueba salud criptográfica

```bash
moev-gateway --config gateway.toml
curl -s http://127.0.0.1:8787/health | python3 -m json.tool
curl -s -H "Authorization: Bearer $MOEV_GATEWAY_KEY" http://127.0.0.1:8787/v1/audit/status | python3 -m json.tool
```

Confirma en `/v1/audit/status`:
- `"session_log_tamper_proof": true` (`MOEVLOG2` + `.sl.hwm` activo).
- `"collateral_slash_quorum"` coincide con tu política (`2` o `3+`).
- `"collateral_conserves": true`.

## Paso 5 — Consulta crédito, retira `COLW1` y valida estabilidad (soak 24 h)

- Consulta saldo pendiente, madurado (`> 24 h`), bounties y retiros:
  `GET /v1/earnings/collateral/{node_id}`
- Retira ganancias maduras y/o bounties con registro firmado `COLW1` (`kind = 17`, sin timestamps futuros):
  `POST /v1/earnings/withdraw`
- Para validar operación continua de 24 h en tu propio host (GitHub Actions tiene límite de 6 h por job):

```bash
cd moev
MOEV_GATEWAY_KEY="$TU_API_KEY" bash scripts/soak_24h.sh \
  --gateway-url http://127.0.0.1:8787 \
  --model olmoe-7b \
  --checkpoint evidence/soak-24h.jsonl \
  --log evidence/soak-24h.log \
  --ledger-path /ruta/moev-session.moevlog
```

## Límites honestos de esta beta

- El gateway registra retiros `COLW1` en su ledger local `MOEVLOG2` (no ejecuta liquidación on-chain ni bancaria externa).
- `Qwen4-35B-A3B` parte 2/2 (tabla PLE) aún no está descargada en el entorno local.
- Multi-host WAN (>2 nodos), soak real de 24 h, TEE real y auditoría externa de terceros siguen abiertos antes de declarar producción general.
