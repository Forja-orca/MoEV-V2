# OPERATOR_EXPERIENCE.md — experiencia del operador MoEV (iter-5, 2026-12-08)

**Estado de implementación:** diseño normativo + código instalador del A/B
(verificado en este sandbox, ver `evidence/rollback-simulacion.log`); los
flujos de red (DHT, guardianes) requieren F2 y se marcan como [F2] donde
aplican. **Fuente de verdad:** este documento es normativo para la capa de
operador; cualquier divergencia entre código y este documento es un bug.

## 1. Qué ve el operador: instalación y arranque en tres pasos

El objetivo es que el operador **no configure nada técnico**. Solo elige
cuánto donar y el motor hace el resto. Los tres pasos son: instalar,
arrancar, y (opcionalmente) elegir perfil — el motor degrada el perfil a la
baja si el hardware no cumple, así que elegir "Máximo" en un portátil
modesto es seguro: el motor arranca en "Balanceado" y lo notifica. Nada de
esto exige root, puertos entrantes ni tocar el firewall del host: el nodo
solo necesita **salida** a Internet (HTTPS para actualizaciones y QUIC para
hablar con otros nodos), lo que elimina la clase entera de errores de
configuración de red que históricamente bloquean a operadores novatos.

### Instalación (un comando, sin dependencias)

```bash
# Opción A: contenedor (recomendada)
docker run -d --name moev --restart=unless-stopped \
  -v moev-data:/data \
  ghcr.io/moev/node:latest

# Opción B: binario estático (sin Docker)
curl -fsSL https://get.moev.network | sh
moev node --data-dir /var/lib/moev
```

El instalador POSIX (`installer/install.sh` de este repo) implementa la
Opción B: detecta arquitectura (x86_64/arm64/armv7), descarga el binario
musl estático correspondiente desde el canal TUF firmado (ver
`UPDATE_DESIGN.md`), lo instala en `/usr/local/bin` o `~/.local/bin` según
permisos, genera la identidad Ed25519 del nodo en un volumen separado
(`~/.local/share/moev/identity/`) y añade la entrada de arranque automático
si systemd existe. **Criterio RF1:** instalación < 5 min en Linux x86_64,
ARM64, ARMv7, Windows (WSL2) y Android (vía Termux) — verificado en el
sandbox para Linux x86_64 y emulado para ARM64/ARMv7 con QEMU (T3).

En **Android** no hay Docker nativo accesible sin root. La vía que
entregamos es **Termux + proot-distro** (verificable, sin root):
`installer/android/termux-install.sh` instala una distro Alpine en proot,
dentro de ella el binario musl del nodo, y arranca automáticamente. La vía
**Podroid** (Alpine + Podman rootless) citada en la especificación queda
como **alternativa documentada pendiente de verificación** (SUPUESTOS.md
S-41): no la declaramos verificada porque no pudimos probarla en este
entorno. En **ESP32** no corre el motor: solo firmware de descubrimiento y
relay (PORTABILITY_MATRIX.md §ESP32).

### Arranque: selección de perfil en una sola pantalla

Al primer arranque, el motor **mide el hardware real** (hilos disponibles,
RAM, VRAM si hay GPU, ancho de banda y RTT a los bootstrap nodes) y muestra
un menú de **tres perfiles**:

| Perfil | Qué dona | Qué recibe | Ideal para |
|---|---|---|---|
| **Eco** | 1–2 hilos CPU, 2 GB RAM | CU base, prioridad baja | Portátil, mini-PC, móvil antiguo |
| **Balanceado** | 4 hilos, 8 GB RAM | CU × 2,5, prioridad media | Escritorio, consola, móvil moderno |
| **Máximo** | 8+ hilos, 16+ GB RAM | CU × 5, prioridad alta, comité preferente | Estación, servidor doméstico |

La selección no es una promesa abstracta: si el operador elige "Máximo" con
4 GB de VRAM, el motor **ajusta a la baja** (arranca en Balanceado) y lo
notifica en pantalla y en el log (`INFO profile: degradado a balanced`).
Esto evita que el nodo sea lastre para el pool y que el operador reciba
slashing por incumplir lo prometido. El comando `moev profile set
eco|balanced|max` renegocia en caliente sin reiniciar [F2: renegociación
con guardianes; el cambio local ya es operativo].

Además del perfil de rendimiento (eco/balanced/máximo), desde v1.2 el
operador elige el **ROL de donación**: `moev profile set
prefill|decode|both`. El rol por defecto es `prefill` — el prefill es
compute-bound y paralelizable, así que aprovecha mejor el hardware
heterogéneo; el decode queda como servicio de continuación opcional
(mandato v1.2 C1). El rol se persiste en `<data-dir>/profile` y los
arranques siguientes lo reutilizan (verificado con smoke-test en la
iteración v1.2: `perfil actual: prefill` por defecto y `set both` persiste).

## 2. Qué NO ve el operador (y por qué es una decisión de diseño)

Tres cosas están deliberadamente fuera de la interfaz del operador. Primero,
**ninguna configuración de red**: el descubrimiento es automático (DHT +
gossip, ver DISCOVERY_AND_BALANCE.md) porque cada campo configurable de red
es un punto donde un operador novato puede aislar su nodo o, peor, aceptar
peers maliciosos. Segundo, **ninguna gestión de claves**: la identidad
Ed25519 se genera en el primer arranque y vive en un volumen separado del
binario, de modo que las actualizaciones A/B (UPDATE_DESIGN.md) nunca
pueden perderla; el operador no la ve, solo un identificador legible
(`moev-7f3a…`). Tercero, **ninguna fórmula de CU visible**: el operador ve
un medidor de saldo y una recomendación ("suba a Balanceado para reducir la
cola de espera"), no el algoritmo de medición — la medición la hace quien
asigna el trabajo (el guardián), no el nodo (anti-fraude §11).

## 3. Ciclo de vida del nodo desde el punto de vista del operador

El flujo completo, tal como lo experimenta una persona sin conocimientos
técnicos: instala (1 comando), arranca (auto), elige perfil (1 tecla),
mira el medidor de saldo (auto), recibe actualizaciones (auto, con
rollback automático si algo falla) y, si un día el hardware cambia, cambia
el perfil en caliente (1 comando). Cada paso produce un evento de log
legible (`INFO`/`WARN`) y cada paso tiene un criterio de éxito verificable
en los logs de evidencia de este repo. Los fallos que el motor no puede
auto-reparar (sin salida a Internet, disco lleno) se muestran en una línea
clara con el comando exacto para resolverlos — nunca con un stack trace.

## 4. Verificación de esta experiencia (mandato: logs, no promesas)

| Paso | Verificado con | Evidencia |
|---|---|---|
| Instalación binario estático Linux x86_64 | `installer/install.sh` ejecutado en el sandbox | `evidence/operador-instalacion.log` |
| Arranque + selftest completo | `moev selftest --k 4` → `SELFTEST OK` | `evidence/verif-completa.log` (T1-D) |
| ARM64/ARMv7 | cross musl + QEMU `SELFTEST OK` | `evidence/qemu-selftests.log` (T3) |
| Actualización con rollback | simulación A/B ejecutada | `evidence/rollback-simulacion.log` |
| CI de instalación | job `operator-install` en ci.yml | Camino A cuando exista repo público |

## 5. Comandos de superficie (todos los que el operador necesita)

```bash
moev node --data-dir /var/lib/moev   # arrancar (bloqueante o --daemon)
moev profile set eco|balanced|max    # cambiar perfil en caliente
moev status                          # saldo de CU, cola, versión, uptime
moev selftest                        # verificación completa del núcleo
moev update --check                  # comprobar nueva versión (TUF)
moev rollback                        # volver a la ranura anterior (manual)
moev help
```

Ningún otro comando existe en la superficie del operador DE NODO: todo lo
demás (perfiles de transporte, tipos protobuf, parámetros de DHT) es
interno y se gobierna por perfil, no por flags — reducir la superficie de
error del operador a siete comandos sigue siendo la decisión central de
esta capa.

**Ampliación por el rol federated (iter-27 T2 — 7 → 9 familias)**: el rol
`federated` de iter-26 T4 arranca el DIRECTORIO de la federación como
daemon — sin ciclo de vida el operador tendría que matar el proceso a
mano (deuda de UX). Se añaden DOS familias (start|stop|status cada una),
que SOLO existen con ese rol:

```bash
scripts/moev moev-directory start|stop|status [--port N] [--peers FICH]
scripts/moev moev-cluster start|stop|status [args del gateway]
```

La superficie de NODO sigue en 7; las 2 familias nuevas son de FEDERACIÓN
(el 9 no rompe la regla: quien no opera federado no las ve). Aceptación
con logs: evidence/T2-federated-lifecycle.log — incluida la nota de que
`moev-cluster` ejecuta UN flujo de handoff por sesión y sale POR DISEÑO
(status → exited), no es un daemon permanente en el prototipo.
