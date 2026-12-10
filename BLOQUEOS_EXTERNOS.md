=== BLOQUEOS EXTERNOS iter-16 2026-12-10T18:38:31Z ===
B-1: gitlab.com/qemu-project/berkeley-testfloat-3 → HTTP 403 (fetch-by-SHA Y clone completo).
  comando de desbloqueo: obtener espejo accesible que contenga e7af9751d9f9fd3b47911f51a5cfd08af256a9ab
  (p. ej. git clone de un fork con ese commit) y copiarlo a
  t4a-espressif-qemu/subprojects/berkeley-testfloat-3; después ./configure --target-list=xtensa-softmmu
  coste: ~45-60 min de make -j2 una vez desbloqueado; responsable: operador/iter-17.
  softfloat-3 SÍ se obtuvo (b64af41c) — solo testfloat está bloqueado.
