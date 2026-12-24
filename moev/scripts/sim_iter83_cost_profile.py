#!/usr/bin/env python3
"""Simulación matemática de la calibración del perfil Qwen4 (`iter-83`).

Sin dependencias externas; usa la misma aritmética entera que
`moev_core::placement::estimate_cost` y datos reales de
`evidence/iter82-qwen4-real.log`. Verifica:
  1. Predicción 24 GiB / 12 GiB con el perfil `qwen4_iter82_node` y el perfil
     antiguo `iter81_node` (Plan A/Plan B siguen intactos).
  2. Cobertura esperada de expertos únicos en un lote:
     E[D(B)] = E · (1 - (1 - k/E)^B) y sobreconteo del tráfico ingenuo.
  3. Cota física CPU de las 17 capas descargadas a 12 GiB (el modelo agrupa
     CPU+RAM bajo `ram_bandwidth`; con 2 mediciones no se separan ambos).
  4. Coste de la tabla PLE en SSD (filas únicas, no bytes totales del fichero).
  5. Sensibilidad a ±1 % de las tasas y redondeo entero del perfil.
No usa `assert`: es seguro bajo `python -O`.
"""

from __future__ import annotations

import math
import sys

MIB = 1024 * 1024


def check(cond: bool, msg: str) -> None:
    if not cond:
        raise SystemExit(f"SIM_ITER83_FAIL: {msg}")


def div_round(num: int, den: int) -> int:
    return (num + den // 2) // den


def gpu_ms(active_params: int, prompt: int, gpu_milli: int) -> int:
    return div_round(2 * active_params * prompt, gpu_milli * 1_000_000)


def ram_ms(prompt: int, offloaded: int, used: int, count: int, bw_mb_s: int) -> int:
    traffic = prompt * offloaded * used // count
    return div_round(traffic, bw_mb_s * 1_000)


def main() -> int:
    prompt = 2081
    active = 3_385_106_304
    routed_total = 15_246_295_040
    offloaded = 5_953_814_528
    expert_count = 256
    used = 8
    gpu_q4 = 4_786
    bw_q4 = 13_517
    gpu_old = 10_110
    bw_old = 40_323
    measured_24 = 2943.68
    measured_12 = 28643.39

    print("=== 1. Predicción vs medición real Qwen4 (2081 tokens) ===")
    e24 = gpu_ms(active, prompt, gpu_q4)
    e12_ram = ram_ms(prompt, offloaded, used, expert_count, bw_q4)
    e12 = max(gpu_ms(active, prompt, gpu_q4), e12_ram)
    old24 = gpu_ms(active, prompt, gpu_old)
    old12 = max(old24, ram_ms(prompt, offloaded, used, expert_count, bw_old))
    err24_ppm = abs(e24 - measured_24) * 1_000_000 // measured_24
    err12_ppm = abs(e12 - measured_12) * 1_000_000 // measured_12
    print(
        f"24 GiB: pred={e24} ms medido={measured_24:.2f} ms "
        f"desvío={err24_ppm / 10_000:.4f} %"
    )
    print(
        f"12 GiB: pred={e12} ms (ram={e12_ram} ms) medido={measured_12:.2f} ms "
        f"desvío={err12_ppm / 10_000:.4f} %"
    )
    print(
        f"perfil iter81 sobre Qwen4: 24 GiB={old24} ms (×{measured_24 / old24:.2f}); "
        f"12 GiB={old12} ms (×{measured_12 / old12:.2f})"
    )
    check(e24 == 2944 and e12 == 28644, "perfil Qwen4 debe reproducir 2944/28644 ms")
    check(err24_ppm < 500 and err12_ppm < 500, "error < 0,05 % frente a lo medido")
    check((old24, old12) == (1394, 9602), "perfil iter81 intacto: 1394/9602 ms")
    traffic = prompt * offloaded * used // expert_count
    check(traffic == 387_184_001_024, "tráfico ingenuo 387 184 001 024 B")
    print(
        f"tráfico RAM ingenuo={traffic:,} B; GPU qwen4={gpu_q4} vs iter81={gpu_old} "
        f"(×{gpu_old / gpu_q4:.2f} más lento); RAM efectiva={bw_q4} MB/s "
        f"(×{bw_old / bw_q4:.2f} menor)"
    )

    print("\n=== 2. Cobertura esperada de expertos únicos por lote ===")
    # E[D(B)] = E * (1 - (1 - k/E)^B), routing uniforme como cota de exploración.
    for batch in (1, 8, 32, 128, 512, prompt):
        distinct = expert_count * (1.0 - (1.0 - used / expert_count) ** batch)
        coverage = distinct / expert_count
        print(
            f"B={batch:5d}: E[expertos únicos]={distinct:6.2f}/{expert_count} "
            f"({coverage * 100:6.2f} %)"
        )
    d_full = expert_count * (1.0 - (1.0 - used / expert_count) ** prompt)
    check(abs(d_full - expert_count) < 0.01, "a B=2081 se tocan casi los 256 expertos")
    naive_amp = prompt * used / expert_count
    print(
        f"amplificación del tráfico ingenuo por token={naive_amp:.2f}×; bytes de una "
        f"pasada completa de expertos descargados={offloaded:,} B "
        f"(vs {traffic:,} B ingenuos, ×{traffic / offloaded:.1f})"
    )
    check(naive_amp > 65.0, "el modelo ingenuo repite >65× cada peso de experto")
    # Con ubatch de 512 tokens, cada chunk toca ~todos los expertos: ~ceil(2081/512)=5 pasadas.
    chunks = math.ceil(prompt / 512)
    chunk_floor = chunks * offloaded
    print(
        f"cota física por ubatch=512: {chunks} pasadas × {offloaded:,} B = "
        f"{chunk_floor:,} B → {chunk_floor / measured_12 * 1000 / 1e9:.3f} GB/s "
        f"efectivos (muy por debajo de DRAM; el cuello real es CPU+RAM agrupados)"
    )

    print("\n=== 3. Cota CPU de las 17 capas con expertos en RAM (12 GiB) ===")
    cpu_layers = 17
    total_layers = 41
    flops_total = 2 * active * prompt
    # Todos los parámetros activos escalados por fracción de capas descargadas.
    cpu_flops_frac = flops_total * cpu_layers / total_layers
    # La fracción de bytes enrutados descargados (17 capas) es otra estimación.
    routed_frac = offloaded / routed_total
    print(
        f"FLOPs prefill totales={flops_total / 1e12:.3f} TFLOP; "
        f"fracción capas CPU={cpu_layers}/{total_layers}={cpu_layers / total_layers * 100:.2f} %; "
        f"fracción bytes enrutados={routed_frac * 100:.2f} %"
    )
    for label, frac in (("capas", cpu_layers / total_layers), ("routed", routed_frac)):
        gflops = flops_total * frac / (measured_12 / 1000) / 1e9
        print(f"  cota CPU [{label}]: {gflops:.1f} GFLOP/s efectivos si fuese solo CPU")
    check(routed_frac < 0.5, "menos de la mitad de los bytes enrutados están en RAM")
    # El perfil actual llama 'ram_bandwidth' a esta tasa combinada; con dos puntos
    # (24 y 12 GiB) no se puede identificar por separado CPU vs ancho de banda.
    cpu_gflops = flops_total * (cpu_layers / total_layers) / (measured_12 / 1000) / 1e9
    check(150.0 < cpu_gflops < 300.0, "cota CPU ~204 GFLOP/s plausible para el Xeon")

    print("\n=== 4. Coste de la tabla PLE (SSD) en el prompt medido ===")
    ple_table = 21_760_487_424
    ple_per_token = 2_176  # 16 filas × 136 B
    rows_per_token = 16
    row_bytes = ple_per_token // rows_per_token
    unique_rows = prompt * rows_per_token  # cota superior: todos los tokens distintos
    logical_bytes = unique_rows * row_bytes
    # Fallo de página aleatorio medido en llama.cpp (PR #137): 34,8 µs/gather con
    # readahead; 130 µs sin readahead.
    miss_ms = unique_rows * 34.8 / 1000.0
    miss_ms_no_readahead = unique_rows * 130.0 / 1000.0
    print(
        f"tabla PLE={ple_table / 1e9:.2f} GB ({ple_table / MIB:.1f} MiB); "
        f"lógico leído={logical_bytes / 1e6:.2f} MB ({logical_bytes / 1e6 / (ple_table / 1e9):.4f} % de la tabla)"
    )
    print(
        f"SSD pesimista por filas únicas: {miss_ms:.1f} ms con readahead (34,8 µs), "
        f"{miss_ms_no_readahead:.1f} ms sin readahead (130 µs) vs TTFT medido "
        f"{measured_24:.0f} ms ({miss_ms / measured_24 * 100:.1f} % / "
        f"{miss_ms_no_readahead / measured_24 * 100:.1f} %) → material y no modelado"
    )
    check(logical_bytes * 100 < ple_table, "el prompt lee <1 % de la tabla PLE")
    check(miss_ms < measured_24, "PLE SSD con readahead cabe bajo el TTFT medido")
    check(
        miss_ms_no_readahead > 0.1 * measured_24,
        "sin readahead el término PLE es material (>10 % del TTFT)",
    )

    print("\n=== 5. Memoria y sensibilidad ===")
    vram24 = (17_693 + 1_354) * MIB
    vram12 = (12_271 + 1_354) * MIB
    print(
        f"VRAM total 24 GiB pred={vram24 / MIB:.0f} MiB medido≈19060 MiB "
        f"(+{(19060 - vram24 / MIB) / 19060 * 100:.1f} % vs medido); "
        f"12 GiB pred={vram12 / MIB:.0f} MiB tope=12288 MiB (fits=false; medido 12310)"
    )
    for delta_pct in (-1, 1):
        gpu_s = gpu_ms(active, prompt, round(gpu_q4 * (1 + delta_pct / 100)))
        ram_s = ram_ms(prompt, offloaded, used, expert_count, round(bw_q4 * (1 + delta_pct / 100)))
        print(
            f"  ±1 % tasas ({delta_pct:+d} %): GPU={gpu_s} ms ({gpu_s - e24:+d}), "
            f"RAM={ram_s} ms ({ram_s - e12_ram:+d})"
        )
    check(abs(gpu_ms(active, prompt, round(gpu_q4 * 1.01)) - e24) <= 30, "sensibilidad GPU ±30 ms")
    check(abs(ram_ms(prompt, offloaded, used, expert_count, round(bw_q4 * 1.01)) - e12_ram) <= 290,
          "sensibilidad RAM ±290 ms")
    print("\nSIM_ITER83_COST_PASS")
    return 0


if __name__ == "__main__":
    sys.exit(main())
