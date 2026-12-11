=== BLOQUEOS EXTERNOS iter-16 2026-12-10T18:38:31Z ===
B-1: gitlab.com/qemu-project/berkeley-testfloat-3 → HTTP 403 (fetch-by-SHA Y clone completo).
  comando de desbloqueo: obtener espejo accesible que contenga e7af9751d9f9fd3b47911f51a5cfd08af256a9ab
  (p. ej. git clone de un fork con ese commit) y copiarlo a
  t4a-espressif-qemu/subprojects/berkeley-testfloat-3; después ./configure --target-list=xtensa-softmmu
  coste: ~45-60 min de make -j2 una vez desbloqueado; responsable: operador/iter-17.
  softfloat-3 SÍ se obtuvo (b64af41c) — solo testfloat está bloqueado.

=== B-2 (iter-17): CI remoto de GitHub Actions no ejecutable desde el sandbox ===
El paso de consensus ci-debug (N1.b) está en ci.yml con timeout 900 s y
verificado LOCALMENTE (exit 0, 161 s, 2 CPUs — evidence/n1-cidebug-consensus.log).
La ejecución del CI REMOTO requiere credenciales gh/token (el sandbox no
tiene ninguna) y el repo no tiene remote de GitHub. Coste: 0 (el paso ya
está en el workflow y corre en cada push); tiempo: n/a; responsable:
operador con repo remoto en GitHub (primer push ejecuta el workflow y el
log de Actions cierra la verificación N1.a). Mientras tanto: B1.1 queda
cerrado POR N1.b (perfil ci-debug medido localmente), no por N1.a.

=== B-2 cierre T3.c (iter-18): CI remoto de GitHub Actions — bloqueo externo formal ===
Intentos documentados (sin log de ejecución posible):
- T3.a gh/token: el sandbox no tiene credenciales gh ni un remote GitHub del
  repo (git remote -v vacío). Verificado iter-17/18: `gh --version` no
  existe y no hay token en el entorno (no se busca ni almacena — regla).
- T3.b act+Docker: `docker` NO existe en el sandbox (command not found,
  verificado 2026-12-11T01:16Z); `act` requiere Docker sí o sí. Descartado.
- T3.c (elegida): registro formal del bloqueo.

| columna      | valor |
|--------------|-------|
| coste        | 0 € (paso ya en ci.yml desde iter-17; corre gratis en cada push a un repo GitHub) |
| tiempo       | 5 min de operador (push al remoto + leer el run) |
| responsable  | operador de sesión con un repo GitHub remoto |

Criterio de desbloqueo exacto: push del repo a un remoto GitHub con Actions
habilitado y revisar `gh run list --workflow ci.yml` (o la URL del run) —
el paso "moev-consensus en perfil ci-debug con timeout 900 s (B1.1/N1.b)"
debe dar `exit 0` en el log de Actions. Mientras no exista ese run, lo
VERIFICADO es solo la medición local del mismo paso (exit 0, 161 s, 2 CPUs —
evidence/n1-cidebug-consensus.log, iter-17). B1.1 queda cerrado por N1.b;
N1.a queda bloqueado externamente con este registro.

=== B-3 (iter-19 T6): despliegue del portal en ZCode Sites — credenciales rechazadas ===
El portal (landing + descargas canónicas del motor) está construido, empacado y
verificado en local: `zcode-site check` → {"status":"live","httpStatus":200}
(evidence/T6-portal-deploy.log). El `zcode-site deploy` devuelve
UNAUTHENTICATED "The Sites credentials were rejected" en 3 intentos (2 en el
turno de construcción + 1 en el turno siguiente tras el re-envío del paquete
iter-18; causa probable: reciclaje del sandbox que invalidó las credenciales
de Sites). El empacado SIEMPRE funciona (7,7 MB / 7 ficheros); solo falla la
autenticación.

| columna      | valor |
|--------------|-------|
| coste        | 0 € |
| tiempo       | ~2 min (1 comando tras re-iniciar sesión) |
| responsable  | usuario: re-iniciar sesión de ZCode Sites (o abrir sesión nueva) y ejecutar node skills/site-deploy/scripts/zcode-site.mjs deploy portal/.zcode-site/stage |

Mientras tanto: NO existe URL pública, por eso bootstrap.sh lleva CANONICAL_BASE
vacía más resolución MOEV_PORTAL_URL / PORTAL_URL (P-R). En cuanto el despliegue
ocurra, la URL se anota en la constante CANONICAL_BASE de bootstrap.sh, en el
fichero download/moev/PORTAL_URL y se regenera el paquete canónico siguiente.
