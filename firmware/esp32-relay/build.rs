fn main() {
    // El -Tlinkall.x lo emite el build script de esp-bootloader-esp-idf (0.7.0):
    // NO duplicarlo aquí (ld falla con "appears multiple times"). El dynconfig
    // del core (esp32 LE) va via -mdynconfig + XTENSA_GNU_CONFIG (gcc 16.2).
}
