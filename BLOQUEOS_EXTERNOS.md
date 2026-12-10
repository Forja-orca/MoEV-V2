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
