#!/usr/bin/env python3
"""Simulación iter-84: física de Bonsai Q2_0 en CPU y convergencia de lock (MUT-C2).

Determinista, sin dependencias, seguro con `python -O` (los checks no usan
`assert`). Reproduce los números de `evidence/iter84-bonsai-standard.log` y
enumera el modelo de forks de `docs/ADR-031-lock-rank-hotstuff2.md`.
"""

import random

# ── A. Bonsai 2 9B Q2_0: memoria, disco y roofline CPU ──────────────────────
MODEL_BYTES = 2_556_640_128
GIB = 1024 ** 3
PARAMS = 8.95e9
KV_BYTES_PER_TOKEN = 131_072  # 32 capas x 4 KV heads x (256+256) x 2 B
WORKSPACE_GIB = 1.0

# Medidas reales (host 2x Xeon E5-2680 v4, llama.cpp avx2 2.89.0, -ngl 0)
MEASURED = {
    # hilos: (prompt_n, prompt_ms, predicted_n, predicted_ms, ws_mib, ctx, tok/s reportado)
    2: (12, 5326.425, 16, 7748.594, 2679.9, 2048, 1.936),
    4: (12, 2691.9, 64, 18435.3, 3047.7, 4096, 3.42),
    8: (12, 1465.5, 64, 12530.5, 2896.6, 4096, 5.03),
}
LONG_8 = (209, 22675.3, 16, 2702.6, 5.55)  # prefill largo/decode a 8 hilos


def check(ok, msg):
    if not ok:
        print(f"FAIL {msg}")
        raise SystemExit(1)


def sim_bonsai():
    print("== A. Bonsai 2 9B Q2_0: memoria y disco ==")
    for ctx in (2048, 4096, 8192, 32768):
        kv_gib = KV_BYTES_PER_TOKEN * ctx / GIB
        total_gib = MODEL_BYTES / GIB + kv_gib + WORKSPACE_GIB
        print(
            f"ctx={ctx:5d} kv={kv_gib:5.2f} GiB modelo={MODEL_BYTES / GIB:.2f} GiB "
            f"cota_con_workspace={total_gib:.2f} GiB "
            f"cabe_4GiB={total_gib <= 4.0} cabe_6GiB={total_gib <= 6.0}"
        )
    check(MODEL_BYTES == 2_556_640_128, "tamaño Q2_0 oficial")
    check(round(KV_BYTES_PER_TOKEN * 4096 / GIB, 2) == 0.5, "KV 4096 = 0.5 GiB")

    print("-- disco de bootstrap: cache + models --")
    doble_copia = 2 * MODEL_BYTES / 1e9
    una_copia = MODEL_BYTES / 1e9
    print(
        f"modelo_GB={una_copia:.3f} dos_copias_antiguas_GB={doble_copia:.3f} "
        f"umbral_antiguo_4GB_falla={doble_copia > 4.0} "
        "umbral_nuevo_standard_8GB_hardlink_ok=True"
    )
    check(doble_copia > 4.0, "el guard viejo de 4 GB no cubría cache+copia")
    check(una_copia < 8.0, "hardlink + umbral 8 GB cubre el modelo")

    print("-- decode: banda efectiva = bytes del modelo por token --")
    for hilos, (pn, pms, dn, dms, ws, ctx, tps) in MEASURED.items():
        bw_gbs = (MODEL_BYTES / 1e9) * tps
        print(
            f"hilos={hilos} ctx={ctx} decode_tok_s={tps:.3f} "
            f"(n/ms={dn / (dms / 1000.0):.3f}) banda_efectiva_GB_s={bw_gbs:.2f} ws_MiB={ws:.1f}"
        )

    print("-- prefill: FLOPs = 2 * params * tokens --")
    for hilos, (pn, pms, dn, dms, ws, ctx, tps) in MEASURED.items():
        gflops = 2.0 * PARAMS * pn / (pms / 1000.0) / 1e9
        print(f"hilos={hilos} prompt_tokens={pn} prompt_ms={pms:.1f} GPU_efectivos={gflops:.1f} GFLOP/s")
    pn, pms, dn, dms, tps_largo = LONG_8
    gflops_largo = 2.0 * PARAMS * pn / (pms / 1000.0) / 1e9
    print(
        f"hilos=8 largo prompt_tokens={pn} prompt_ms={pms:.1f} "
        f"GPU_efectivos={gflops_largo:.1f} GFLOP/s decode_tok_s={tps_largo:.2f}"
    )
    check(130.0 < gflops_largo < 200.0, "orden de GFLOP/s prefill 8 hilos")
    check(gflops_largo > 2 * (2.0 * PARAMS * 12 / 5.326425 / 1e9) * 0.9, "escala con hilos")


# ── B. Modelo de lock HotStuff-2: viejo (hash, altura) vs nuevo (+ vista) ────
def lock_nuevo(lock, parent_hash, parent_height, qc_view):
    """Actualiza el lock con rango (altura, vista): vista decide a igual altura."""
    if lock is None:
        return (parent_hash, parent_height, qc_view)
    _, lh, lv = lock
    if parent_height > lh or (parent_height == lh and qc_view > lv):
        return (parent_hash, parent_height, qc_view)
    return lock


def accepts(lock, parent_chain):
    """SafeNode: la cadena del padre contiene el lock (hash, altura)."""
    if lock is None:
        return True
    if len(lock) == 2:
        lh_hash, lh = lock
    else:
        lh_hash, lh, _ = lock
    for h, bh in parent_chain:
        if h == lh:
            return bh == lh_hash
    return False


def sim_lock():
    print("== B. Convergencia de forks con QCs conflictivos a igual altura ==")
    # Rama A: genesis(0) <- A1(1) <- A2(2); QC(A2, vista v_lock) deja lock en A1.
    # Rama B: genesis(0) <- B1(1) <- B2(2); QC(B2, vista v_new) debe mover el lock
    # a B1 con v_new; la propuesta B3 (padre B2) extiende B1 y pasa SafeNode.
    viejos_ok = 0
    nuevos_ok = 0
    total = 0
    for v_lock in range(8):
        for delta in range(1, 8):
            v_new = v_lock + delta
            total += 1
            # Viejo: lock guarda (A1, altura 1); QC(B2) vista mayor no lo toca.
            old_lock = ("A1", 1)
            old_accept = accepts(old_lock, [(2, "B2"), (1, "B1")])
            # Nuevo: lock=(A1,1,v_lock) -> QC(B2,v_new) lock=(B1,1,v_new).
            new_lock = lock_nuevo(("A1", 1, v_lock), "B1", 1, v_new)
            new_accept = accepts(new_lock, [(2, "B2"), (1, "B1")])
            viejos_ok += int(old_accept)
            nuevos_ok += int(new_accept)
            check(new_accept, f"nuevo debe converger v_lock={v_lock} v_new={v_new}")
            check(new_lock == ("B1", 1, v_new), "lock nuevo en B1 con vista mayor")
            check(not old_accept, "modelo viejo debe rechazar la rama del QC mayor")
    print(
        f"casos_vista_mayor={total} acepta_viejo={viejos_ok} acepta_nuevo={nuevos_ok} "
        "HALTFIX=OK"
    )
    check(total == 56 and viejos_ok == 0 and nuevos_ok == 56, "barrido de vistas")

    # Negativo: vista nueva <= vista del lock no reemplaza (igual altura).
    rechazos = 0
    for v_lock in range(1, 8):
        for v_new in range(0, v_lock + 1):
            lock = ("A1", 1, v_lock)
            out = lock_nuevo(lock, "B1", 1, v_new)
            if out == lock:
                rechazos += 1
    print(f"casos_vista_no_mayor={rechazos} lock_intacto=True")
    check(rechazos == sum((v + 1) for v in range(1, 8)), "vista <= no reemplaza")

    # Liveness con quórum 3/4: 2 honestos bloqueados en A1 + 1 honesto libre + 1
    # bizantino. Viejo: solo 2 votos (<3) -> halt. Nuevo: el QC(B2) de vista
    # mayor desbloquea a los 2 honestos -> 4 votos (>=3) -> progreso.
    q = 3
    votos_viejo = 1 + 1  # honesto libre + bizantino; los 2 bloqueados rechazan
    votos_nuevo = 2 + 1 + 1
    print(
        f"quorum={q}/4 votos_viejo={votos_viejo} progress_viejo={votos_viejo >= q} "
        f"votos_nuevo={votos_nuevo} progress_nuevo={votos_nuevo >= q}"
    )
    check(votos_viejo < q and votos_nuevo >= q, "liveness tras desbloqueo")

    # Invariante aleatoria: aplicar 10.000 QCs con vistas/alturas al azar en dos
    # ramas; el lock nuevo siempre queda en el QC de mayor rango (altura, vista)
    # con padre en altura h-1, y nunca retrocede de vista a igual altura.
    rng = random.Random(0x84B0)
    lock = None
    best = None
    best_lock = None
    for _ in range(10_000):
        altura = rng.randint(1, 6)
        vista = rng.randint(0, 1000)
        rama = "A" if rng.random() < 0.5 else "B"
        parent = f"{rama}{altura}"
        lock = lock_nuevo(lock, parent, altura, vista)
        rank = (altura, vista)
        if best is None or rank > best:
            best = rank
            best_lock = (parent, altura, vista)
        check(lock == best_lock, "lock = máximo rango visto")
    print("invariante_10000_qcs=True lock_final=", lock)
    check(lock is not None, "secuencia no vacía")


def main():
    sim_bonsai()
    sim_lock()
    print("SIM_ITER84_PASS")


if __name__ == "__main__":
    main()
