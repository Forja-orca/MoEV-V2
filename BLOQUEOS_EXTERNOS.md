# BLOQUEOS_EXTERNOS — iter-13 (2026-12-09)

Bloqueos que este sandbox no puede levantar solo. Coste/tiempo/responsable por
fila; hasta que existan, NO se afirma que T3/T4/T9 están verificados.

| Tarea | Bloqueo exacto | Recurso requerido | Coste | Tiempo | Responsable |
|---|---|---|---|---|---|
| T3 WFP/VpnService | netsh/wsl/adb inexistentes (plataformas-egreso-iter12.log) | Host Windows con licencia o dispositivo Android con adb | VPS Windows ~10 €/mes, o móvil propio 0 € | 1–2 h | Operador provee acceso → agente ejecuta los comandos ya documentados |
| T4-A QEMU esp32 | QEMU mainline sin máquina esp32 (esp32-qemu-iter12.log) | Compilar el fork de Espressif (github.com/espressif/qemu) — NO requiere hardware | 0 € | 1–2 h de build | Agente (iteración siguiente, ejecutable localmente) |
| T4-B placa real | 0 puertos serie (/dev/ttyACM*) | ESP32 (~10 € + envío) | ~10 € | 1 día envío + 1 h flasheo | Operador compra/conecta → agente flashea (espflash) |
| T9 Nivel 2 ×7 placas | Sin hardware | 7× ESP32-S3 + cables | ~80 € | 2 días | Operador → agente ejecuta el plan ya escrito |

## Nota sobre la vía «servidores cloud gratuitos» solicitada por el operador

Se analiza y se rechaza por tres razones verificables:
1. **Los free tiers legítimos exigen registro + tarjeta por sus ToS** (AWS,
   GCP, Azure, Oracle). Usar servidores «sin alta y sin tarjeta» implica
   evadir la verificación del proveedor: violación de ToS y, en la práctica,
   fraude. No se hace.
2. **No desbloquean T3/T4/T9**: T4/T9 necesitan USB físico para placas ESP32
   (las VM cloud no pasan USB al guest), y T3 necesita licencia Windows, que
   ningún free tier incluye.
3. **No se necesita para el resto del mandato**: S-56, S-57, T5-extendido,
   T6-1 h, P1/P2/P3 son 100 % locales al sandbox y ya se están ejecutando así.

Vía legítima para lo externo: el operador registra su propio host/VM/placa y
el agente entrega los comandos exactos (ya documentados por tarea).

## R1 24 h continuas (iter-15)

- **Qué se intentó**: driver reanudable `scripts/r1_driver.sh` (motor +
  robot stage 1 + DHT + pool mínimo, sesiones encadenadas con elapsed_s).
- **Por qué no se completa aquí**: el sandbox se recicla entre turnos y los
  procesos NO sobreviven al cierre del mensaje; «dejarlo corriendo entre
  iteraciones» es imposible por diseño de la plataforma.
- **Coste/tiempo de desbloqueo**: VM dedicada 1 vCPU / 2-4 GB con uptime
  ≥24 h (≈24 h de VM; operador). El driver corre igual en la VM sin cambios.
- **Responsable**: operador. Mientras, R1 se reporta como parcial con
  cualificador explícito (horas reales acumuladas y criterios verificados).
