# ITERACION-18-ESTADO — cierre (2026-12-11)

HEAD de esta iteración: `34dabb9` (+ commits de cierre). Regla: sin log no se
afirma.

## Cerrados con log

| Tarea | Resultado | Log / commit |
|---|---|---|
| T1 | Reciclaje #12 (cargo/llama/R1/log perdidos, repo commitado intacto). R1 reiniciado `nohup setsid` PID 25703 @ 01:51:37Z, `ps` verificado | `evidence/r1-continuous.log` |
| T3.c | B-2 bloqueo externo formal: 0 € / 5 min / operador; desbloqueo = `gh run list --workflow ci.yml` | `BLOQUEOS_EXTERNOS.md`, commit `5b31c92` |
| T4 | RECOVERY.md actualizado (procedimiento real #12) + test de rollback VERIFICADO (reset --hard + fsck + status 0 + retorno) | `evidence/t4-recovery-test.log`, commit `e579be1` |
| T5 | cargo audit --deny warnings: exit 0, 188 deps, 0 advisories; dry-run: 4 updates, decisión congelar (D-40) | `evidence/t5-cargo-audit-fresco.log`, `evidence/t5-cargo-update-dryrun.log` |
| T2 (parcial) | Firmware xtensa COMPLETO: compila (ELF 8.548 B exit 0) + bootea en QEMU (ROM + bootloader ESP-IDF verificados). PIPELINE 8/8 NO cerrado | build exit 0; run qemu 02:07-02:10Z; `evidence/t2-pipeline-qemu.log` (0/8) |
| P1-P6 | Paquete canónico autocontenido con verificación cruzada completa | `evidence/P1/P3/P4/P6-*.log`, `docs/PACKAGING_POLICY.md` |

## T2 — bloqueo exacto restante y comando de desbloqueo

El bootloader ESP-IDF v6.1 rechaza el app: `boot_comm: chip revision check
failed. Required >= v3.0, found v0.0` (QEMU emula esp32 rev 0.0). El
`espflash save-image --min-chip-rev 0.0` NO corrigió el header (el espflash
4.7.0 escribió min_chip_rev_full=399); el patch manual del header (0x10000+17)
y del app desc (0x10020+176/178) dejó min=0/max=FFFF sin cambiar el veredicto
del boot — queda diagnosticar qué campo lee exactamente el boot_comm v6.1
(probables candidatos: byte@15 legacy del header o un campo del desc con otro
offset en el struct del bootloader 0.7). Desbloqueo en iter-19: correr el
qemu ≥60 s con el flash parcheado y/o compilar el bootloader con
`CONFIG_BOOTLOADER_APP_VERSION_...`/min-rev 0, o usar el `espflash
--min-chip-rev` en el save-image SIMPLE + qemu `-drive` (el hil-test de
esp-hal usa ese flujo). El resto del stack (compilación, layout DROM,
bootloader) ya funciona.

## Abiertos (honestos)

- **T4-A**: PIPELINE 8/8 en QEMU — el firmware compila y bootea; falta el run
  end-to-end (bloqueo del chip-rev arriba). Sin hardware externo.
- **R1 12/24 h**: R1 reiniciado tras el reciclaje #12; ventana continua se
  recoge cuando el sandbox no recicle antes (R-27 empírico).
- **B-2**: externo (ver BLOQUEOS_EXTERNOS.md).
