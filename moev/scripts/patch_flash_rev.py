#!/usr/bin/env python3
"""patch_flash_rev.py — parche de EMULACIÓN del header de app ESP-IDF
(iter-18 C3, documentado): pone min_chip_rev_full (u16 LE en offset
0x1000F del header de app, campo empacado tras min_chip_rev u8 en
0x1000E) a 0x0000 para que el bootloader de QEMU (esp_develop 9.2.2,
rev 0.0) acepte la imagen. SOLO emulación: el código del firmware no
cambia y en placa real NO se usa (la placa reporta su rev real).

Uso: python3 scripts/patch_flash_rev.py [flash-img.bin]
     (default: firmware/esp32-relay/flash-img.bin)
"""
import sys
from pathlib import Path

OFF_MIN_CHIP_REV = 0x1000E          # u8
OFF_MIN_CHIP_REV_FULL = 0x1000F     # u16 LE (empacado tras el u8)

def patch(path: Path) -> None:
    data = bytearray(path.read_bytes())
    if len(data) < OFF_MIN_CHIP_REV_FULL + 2:
        sys.exit(f"FATAL: {path} demasiado pequeño ({len(data)} B)")
    prev = int.from_bytes(data[OFF_MIN_CHIP_REV_FULL : OFF_MIN_CHIP_REV_FULL + 2], "little")
    if prev == 0:
        print(f"PATCH_SKIP rev_min_full ya es 0 ({path})")
        return
    data[OFF_MIN_CHIP_REV_FULL : OFF_MIN_CHIP_REV_FULL + 2] = (0).to_bytes(2, "little")
    path.write_bytes(data)
    print(f"PATCH_OK min_chip_rev_full 0x{prev:04X} → 0x0000 en {path} (solo emulación)")

if __name__ == "__main__":
    target = Path(sys.argv[1]) if len(sys.argv) > 1 else Path("firmware/esp32-relay/flash-img.bin")
    if not target.is_file():
        sys.exit(f"FATAL: no existe {target} (generar con espflash save-image --merge, README §3)")
    patch(target)
