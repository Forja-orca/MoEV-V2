# Política de seguridad

## Reportar una vulnerabilidad

**No reportes vulnerabilidades de seguridad en issues públicos de GitHub.**

Usa el canal privado de GitHub: pestaña **Security** → **Report a
vulnerability** (GitHub Security Advisories) en este repositorio. Eso abre
una advisori privada visible solo para el equipo de mantenimiento.

## Qué incluir en el reporte

- Componente afectado (crate, binario o script) y versión/iteración
  (versión soportada actualmente: **iter-56** / `iter-56e-hardened`).
- Reproducción paso a paso: comando, entrada, salida observada.
- Plataforma: SO, arquitectura (x86_64/aarch64/otra), y si hubo modelo real
  o mock.
- Evaluación de impacto: qué puede lograr un atacante (forjar receipts,
  liquidar crédito no autorizado, sortear el comité, denegación de
  servicio, escape de aislamiento...).
- Si se conoce, la corrección sugerida o al menos la causa raíz sospechada.

## Versiones soportadas

| Versión | Soportada |
| --- | --- |
| iter-56 (actual) | Sí |
| Iteraciones anteriores | No |

Los arreglos de seguridad entran en la iteración actual; no hay ramas de
backport a iteraciones anteriores.

## El núcleo de seguridad del proyecto

El modelo de seguridad de MoEV descansa en la verificación criptográfica
del trabajo:

- **Receipts firmados Ed25519**: cada etapa de inferencia produce un
  receipt firmado por el nodo que hizo el trabajo; el comité verifica la
  firma antes de liquidar crédito.
- **Enlaces Merkle/BLAKE3**: los receipts se encadenan con enlaces Merkle
  sobre BLAKE3, de modo que alterar etapas anteriores es detectable.
- **Comité local**: el crédito (CU, entero) solo se liquida tras la
  verificación del comité; ningún nodo liquida su propio crédito.
- **Determinismo**: la canonicidad de receipts entre arquitecturas
  (x86_64 vs aarch64, Q5) garantiza que el mismo trabajo produzca el mismo
  receipt verificable en todas partes.

Una vulnerabilidad en cualquiera de estos cuatro puntos es crítica por
defecto.

## Higiene de repositorio público

- Nunca hagas commit de claves API, tokens, `receipt-key.bin` ni ficheros
  `.moevlog` de sesión (ver `.gitignore`).
- **Gateway, economía de clúster (`ADR-023`, `iter-56`) y log de transparencia (`RFC-6962-BLAKE3`, `iter-55b` → `iter-56e`)**:
  el gateway almacena únicamente digestos SHA-256 en el keychain del SO
  (fallo cerrado ante digesto corrupto), valida cuerpos JSON con tope de
  `2 MiB` (`413 Content Too Large`), autentica antes de deserializar (Bearer
  *case-insensitive* RFC 9110), desactiva redirecciones HTTP (`.redirects(0)`),
  acota líneas SSE upstream a `1 MiB`, rechaza userinfo/query/fragmento en
  `backend_url`, serializa líneas de auditoría con `serde_json` y rechaza por
  defecto cualquier bind no-loopback. Las liquidaciones de clúster se escriben
  en `SessionLog kind = 3` (`CLCR1`) con conservación exacta (`cero inflación`);
  `shards_merkle_root` sigue en `[0; 32]` hasta integrar firma por worker en
  `ggml-rpc`. El log de transparencia aplica `MAX_TRANSPARENCY_LEAVES = 65_536`
  en modo **fail-closed** (`503` al llenar el tope) y conserva `index_by_id`
  hasta el límite completo (`FE-11`), pero sigue siendo **volátil en memoria
  (`log_persisted: false`)**: un reinicio devuelve `tree_size = 0` (persistencia
  en `.moevlog` + marca alta monotónica prevista para `iter-57`). Los
  verificadores deben fijar `pubkey_hex` fuera del JSON y ejecutar los 3 pasos
  documentados en [`moev/docs/TRANSPARENCY.md`](moev/docs/TRANSPARENCY.md).
- GitHub secret scanning, push protection y Dependabot están activos en
  `Forja-orca/MoEV-V2`.

## Notas de alcance

- `moev-ffi` enlaza contra un llama.cpp PINADO (commit en `pins/`); las
  vulnerabilidades del llama.cpp upstream se reportan al proyecto llama.cpp,
  pero si afectan al camino de verificación de MoEV, repórtalas también
  aquí.
- La cadena de suministro (auditoría `cargo audit` en CI, dependencias
  pineadas con `--locked`) forma parte de la defensa; los avisos de
  dependencias que afecten al workspace están dentro del alcance.

## Respuesta

El objetivo es acusar recibo del reporte y dar una evaluación inicial en
plazo razonable. La divulgación pública se coordina con quien reporta una
vez que hay arreglo disponible.