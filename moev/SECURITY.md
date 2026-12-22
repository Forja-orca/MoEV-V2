# Política de seguridad

## Reportar una vulnerabilidad

**No reportes vulnerabilidades de seguridad en issues públicos de GitHub.**

Usa el canal privado de GitHub: pestaña **Security** → **Report a
vulnerability** (GitHub Security Advisories) en este repositorio. Eso abre
una advisori privada visible solo para el equipo de mantenimiento.

## Qué incluir en el reporte

- Componente afectado (crate, binario o script) y versión/iteración
  (versión soportada actualmente: **iter-53**; ver también `../SECURITY.md`).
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
| iter-53 (actual) | Sí |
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
  `.moevlog` de sesión (ver `../.gitignore`).
- El gateway almacena únicamente digestos SHA-256 en el keychain del SO,
  valida cuerpos JSON con tope de `2 MiB` (`413 Content Too Large`) y
  rechaza por defecto cualquier bind no-loopback.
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