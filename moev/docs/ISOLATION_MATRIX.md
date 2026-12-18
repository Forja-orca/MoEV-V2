# ISOLATION_MATRIX.md — backend de aislamiento por plataforma (MoEV v1.3)

Puntuación de aislamiento 0-100 (escala absoluta 0-100: 100 = proceso en
microVM con hypervisor dedicado, sin syscall directa al host kernel; 0 = sin
aislamiento). La columna "verificado" distingue lo que este proyecto ha
podido verificar por test de lo que depende del host objetivo.

| plataforma | backend recomendado | score | qué impide | qué NO impide | verificación |
| --- | --- | --- | --- | --- | --- |
| Linux CON KVM disponible | microVM (KVM) para acciones High | 90/100 | syscalls al host, red, disco salvo vsock/virtio declarado | errores lógicos del propio agente | pendiente de host con KVM (no verificable en este sandbox) |
| Linux CON KVM | WASM wasmtime + fuel metering (acciones Low/Medium) | 65/100 | fork, exec, sockets, filesystem arbitrario; loop infinito por fuel | timing/puertos lógicos del host process | sí — tests del crate (estructura tipada) |
| Linux SIN KVM | WASM wasmtime + fuel (recomendado) | 65/100 | ídem anterior | ídem | ídem |
| Linux SIN KVM | Process: seccomp + landlock + namespaces (`scripts/seccomp-moev.json`, `scripts/landlock-moev.rs`) | 50/100 | exec de shell (seccomp bloquea execve), sockets fuera de unix local, escrituras fuera de allowlist (landlock) | side channels del kernel | scripts entregados; la aplicación requiere root en el host objetivo (limitación honesta) |
| Windows | AppContainer + Job Objects + WFP | 40/100 | red salvo allowlist por proceso (WFP), escrituras fuera del sandbox de perfil | microVM NO disponible; landlock/seccomp no existen | limitación declarada; acciones High DESHABILITADAS en Windows hasta backend equivalente probado |
| Android | VpnService (red) + SELinux del app sandbox | 35/100 | red salvo allowlist (VpnService), acceso fuera del sandbox del app | microVM NO disponible (regla del mandato); landlock de cobertura incompleta según kernel (grado NO VERIFICADO) | limitación declarada; acciones High DESHABILITADAS en Android |

Reglas de la matriz (aplican a TODAS las plataformas):

1. `moev-agent` selecciona el backend por orden de preferencia declarado y
   registra en el ledger el backend usado y su score por acción ejecutada.
2. Las acciones `High` (`RestartSubsystem`, `RevertUpdate`) SOLO corren en
   backends con score ≥ 50 en Linux; en Windows/Android quedan deshabilitadas
   y el planificador escala a `OpenDiagnosticTicket` directamente.
3. Ningún backend permite: ejecutar shell, abrir sockets arbitrarios
   (solo IPC unix local firmado hacia el Verificador) ni escribir en el
   directorio de binarios del motor. Esto se verifica a nivel del TIPO de
   acciones (no existe la variante) y de las allowlist de rutas del
   executor; los tests del crate lo demuestran.
4. WASM+wasmtime con fuel metering es el backend de referencia para
   acciones complejas porque no depende de privilegios de kernel: el fuel
   limita el tiempo de cómputo y WASI se compone sin `wasi:net`, `fork` ni
   `exec` (no existen en el componente).
5. La matriz se re-evalúa en cada release; un backend sin verificación
   real queda marcado como tal — nunca se promete aislamiento que no se
   puede medir.

Limitaciones conocidas documentadas como SUPUESTOS S-50: la aplicación de
seccomp/landlock/nftables exige host Linux con privilegios; en este entorno
de desarrollo los scripts se entregan versionados y se testea la LÓGICA de
decisión, no la syscall kernel. Este es el límite verificable de la sesión;
se declara en lugar de prometer de más.
