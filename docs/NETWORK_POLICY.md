# NETWORK_POLICY.md — filtrado de red default-deny (MoEV v1.3)

## 1. Modelo

MoEV no abre NINGÚN puerto entrante. Todo el tráfico es SALIENTE contra una
allowlist de exactamente TRES destinos, declarada en este archivo y en la
config del nodo (mismos valores):

| # | destino | propósito | protocolos/puertos |
| --- | --- | --- | --- |
| 1 | CDN de actualizaciones (hosts concretos de la release) | descarga de binarios firmados | HTTPS 443, pin de certificado |
| 2 | bootstrap / guardianes (lista hardcodeada de la release) | discovery inicial y asistencia | QUIC/UDP 443 |
| 3 | pares del comité asignado (IP:puerto de la asignación vigente) | tráfico del comité | QUIC/UDP 443 |

Todo lo demás: DROP + registro. La resolución DNS se hace SOLO contra los
resolvers pineados en la config (DNS pinning) con respuesta validada
(DNSSEC cuando el dominio lo firma); un dominio de la allowlist que resuelva
fuera de su rango publicado se descarta (anti-DNS-rebinding).

## 2. Linux — nftables fail-closed + eBPF/XDP

`scripts/nftables-moev.sh` instala (requiere root en el host objetivo):
una cadena base de salida con política ACCEPT para loopback y el usuario
del nodo, DROP por defecto para el resto, y accept solo hacia la allowlist
de IPs/rangos pinneados; la cadena XDP se engancha a la interfaz física para
filtrar en el punto más temprano del kernel (patrón Egret: enforcement de
egreso en eBPF antes de que el paquete salga de la cola). El script es
fail-closed por construcción: si el sistema no puede cargar el conjunto de
reglas, la interfaz queda SIN red (no se degrada a "permitir todo").

Orden de defensas: XDP/eBPF (kernel, antes de pila) → nftables (pila netfilter)
→ allowlist en espacio de usuario del propio motor (tercera capa: el motor
rechaza conexiones no declaradas aunque el kernel las permitiera). Tres capas
independientes; el fallo de una no habilita la siguiente.

## 3. Windows — WFP

Windows Filtering Platform con filtros por proceso: solo el proceso del
motor (y su updater firmado) pueden conectar; los destinos se validan por
FQDN resuelto contra los resolvers pineados. Sin microVM y sin equivalente
de landlock: la limitación se declara en ISOLATION_MATRIX.md y las acciones
de alto riesgo quedan deshabilitadas.

## 4. Android — VpnService

`VpnService` con la misma allowlist de tres destinos: el VPN local captura
el tráfico del app y solo reenvía lo declarado. Igual limitación de tier.

## 5. Verificación

- **Lógica testada en el crate**: la función `egress_allow(destination,
  committee, config) -> Allow | Deny(reason)` del agente/motor decide sobre
  el enum de los tres destinos; los tests incluyen un endpoint no autorizado
  (p. ej. `evil.example.net:443`) que DEBE ser descartado y registrado.
- **Aplicación kernel**: el script nftables se verifica en el host objetivo
  con `nft list ruleset` + intento real de conexión al endpoint no autorizado
  (debe timeouts). Este entorno de desarrollo no tiene CAP_NET_ADMIN: se
  declara como limitación honesta en vez de simular un test kernel.

## 6. Registro

Todo paquete/bloqueo de la capa usuario y todo evento del script kernel
(vía journal) llegan al agente como métricas del esquema tipado (p. ej.
contador `blocked_egress_attempts`) — nunca como texto libre; el texto del
journal se procesa FUERA del agente, por un collector que traduce a
contadores tipados.
