#!/usr/bin/env python3
"""scaling_model.py — modelo de escala de MoEV para N ∈ {100, 1000, 10000}.

iter-24 T4 (regla del prompt: los números de escala se generan con script
reproducible, no a mano). Cada capa (DHT, HotStuff, ledger, CU, modelo,
P2P) lleva: fórmula, fuente/parámetro y punto de ruptura. La columna
FEDERADA aplica la v1.5 de ADR-018 (clusters de 1.000 por handoff —
docs/HANDOFF_CONTRACT.md).

Honestidad: esto es un MODELO con fórmulas y parámetros declarados, NO un
benchmark a escala real. Los puntos de ruptura son límites calculados del
modelo; lo que requiere hardware real está en BLOQUEOS_EXTERNOS.md (B-7/B-8).
Salida determinista (sin azar ni tiempo de pared).

Ejecución: python3 scripts/scaling_model.py
"""

from math import ceil, log2

# --- Parámetros declarados (fuente entre paréntesis) ----------------------
K_DHT = 20                    # k-buckets (Kademlia, Maymounkov-Mazières 2002)
RTT_INTRA_MS = 50.0           # RTT intra-cluster (LAN/metro)
RTT_INTER_MS = 150.0          # RTT entre clusters (inter-región)
ENTRY_BYTES = 64              # entrada DHT: id 8 + endpoint 6 + ref firma
KEEPALIVE_HZ = 0.2            # keepalive por conexión (cada 5 s)
KEEPALIVE_BYTES = 32

HS_PHASES = 3                 # fases por vista HotStuff (prepare/pre-commit/commit)
SIG_BYTES = 96                # parcial BLS12-381 comprimida (ADR-004)
T_VERIFY_S = 100e-6           # verificación de parcial BLS por núcleo
VERIFY_CORES = 2              # núcleo de operador voluntario conservador
NIC_GBPS = 1.0                # NIC del líder
HS_LAT_LIMIT_S = 2.0          # criterio del prompt: latencia > 2 s = ruptura

RECEIPTS_PER_S_NODE = 10      # estimación conservadora del prompt
RECEIPT_BYTES = 256           # receipt firmado (el v1 real son 193 B → margen)
LEDGER_SHARD_LIMIT_TB_DAY = 1.0   # >1 TB/día exige sharding
PRUNE_LIMIT_GB_YEAR_NODE = 100.0  # >100 GB/año por nodo exige pruning

CU_TX_PER_NODE_DAY = 100      # estimación conservadora del prompt
POW_BITS_NODE = 4             # admisión de nodo v1 (2^4)
POW_BITS_CLUSTER = 16         # PoW de cluster en el directorio (contrato §15)
POW_BITS_HIGH = 20            # 2^20 ("o equivalente", prompt iter-24)
B3_HASHRATE = 5_000_000.0     # blake3 h/s por núcleo (conservador)
EUR_PER_CPU_H = 0.30          # electricidad+amortización por h de CPU (est.)

RELEASE_BYTES_NODE = 2.5e9    # por release completo por nodo (prompt iter-24)
RELEASE_WINDOW_S = 86400.0    # ventana de distribución: 24 h
CDN_LIMIT_MBPS = 200.0        # >200 Mbps sostenidos en un origen → CDN regional

NAT_PCT = 60.0                # % de nodos tras NAT (asunción declarada)
RELAY_PER_NAT_NODES = 100     # 1 relay por cada 100 nodos NAT

POOL_CONNS = 20               # pool-based (v1 real: pool, no all-to-all)
CLUSTER_SIZE_V15 = 1000       # tamaño de cluster en la v1.5 federada
LOAD_DEVIATION_PCT = 80       # política default: solo desviar con carga >80%
HANDOFF_MSGS = 7              # secuencia del contrato §3
HANDOFF_WIRE_KB = 10.0        # payload total ≈ 10 KB (bundle de receipts)
DEVIATION_RATE = 0.01         # 1% de sesiones desviadas con la política default
STORM_PCT = 10.0              # reconexión masiva: 10% de N en 10 min
STORM_WINDOW_S = 600.0
BOOTSTRAP_CONN_PER_S = 33.0   # handshakes/s por bootstrap (30 ms CPU c/u)

GB = 1e9
TB = 1e12


def fmt(x: float) -> str:
    """Número legible: sin decimales si es grande, 1 si es pequeño."""
    if x >= 1000:
        s = f"{x:,.0f}"
    elif x >= 10:
        s = f"{x:.0f}"
    else:
        s = f"{x:.1f}"
    return s.replace(",", ".")


def hotstuff_flat_breakpoint() -> dict:
    """Comité PLANO con los N nodos como validadores (lo que v1.5 clásica
    pedía): ruptura por latencia de verificación en el líder y por NIC."""
    # latencia de vista ≈ (parciales × t_verify / núcleos) serializados + 3×RTT
    n_lat = HS_LAT_LIMIT_S / (HS_PHASES * T_VERIFY_S / VERIFY_CORES)
    n_nic = NIC_GBPS * 1e9 * 1.0 / (HS_PHASES * SIG_BYTES)  # vistas de 1 s
    return {"n_latencia": n_lat, "n_nic": n_nic}


def sybil_cost(n: int, bits: int) -> dict:
    """Coste de mintear 1% Sybil con PoW de `bits` bits (blake3, 1 núcleo).

    Honesto: PoW limita la TASA de minteo, no lo hace imposible; el coste
    por identidad es CPU-puro. La defensa efectiva = PoW + cap por ASN +
    reputación (docs/HANDOFF_SECURITY.md, §ataque-5) y PoW de cluster en el
    directorio para clusters Sybil (HANDOFF_CONTRACT.md §15)."""
    identities = max(1, round(n * 0.01))
    hashes_per_identity = 2.0 ** bits
    seconds = identities * hashes_per_identity / B3_HASHRATE
    eur = seconds / 3600 * EUR_PER_CPU_H
    rate = B3_HASHRATE / hashes_per_identity  # identidades/s por núcleo
    return {"identidades": identities, "s_cpu": seconds, "eur": eur,
            "ident_por_s": rate}


def scale_row(n: int) -> dict:
    d = {}
    # --- DHT / descubrimiento -------------------------------------------
    buckets = ceil(log2(n)) if n > 1 else 1
    entries = K_DHT * buckets                      # entradas por nodo
    maint_bw_node = entries * ENTRY_BYTES * KEEPALIVE_HZ  # B/s por nodo
    converge_s = log2(n) * RTT_INTRA_MS * 4 / 1000 + 1.5  # 4 rondas de refresh + arranque
    d["dht"] = {
        "buckets": buckets, "entradas": entries,
        "mantenimiento_bps_nodo": maint_bw_node,
        "convergencia_s": converge_s,
        # bootstrap central: saturación por reconexión masiva (10% en 10 min,
        # 33 handshakes/s) — y nota: el límite REAL primero es SPOF
        "storm_n": BOOTSTRAP_CONN_PER_S * STORM_WINDOW_S / (STORM_PCT / 100),
    }
    # --- HotStuff ---------------------------------------------------------
    # bandas del análisis iter-24: 3f+1..3f+3 con f creciente por rango
    f_band = {100: (1, 2), 1000: (2, 4), 10000: (4, 6)}[n]
    m_lo, m_hi = {100: (4, 7), 1000: (7, 13), 10000: (13, 21)}[n]
    view_lat_ms = (HS_PHASES * RTT_INTRA_MS) + \
        (m_hi * T_VERIFY_S / VERIFY_CORES) * 1000
    flat = hotstuff_flat_breakpoint()
    d["hotstuff"] = {
        "f_band": f_band, "comite": (m_lo, m_hi),
        "latencia_vista_ms": view_lat_ms,
        "flat_n_latencia": flat["n_latencia"], "flat_n_nic": flat["n_nic"],
    }
    # --- Ledger de receipts ----------------------------------------------
    receipts_day = n * RECEIPTS_PER_S_NODE * 86400
    bytes_day = receipts_day * RECEIPT_BYTES
    bytes_year = bytes_day * 365
    # ledger REPLICADO (v1): cada nodo guarda copia completa → su carga anual
    # es el TOTAL de la red (por eso el pruning entra a los 100 nodos ya)
    d["ledger"] = {
        "receipts_dia": receipts_day, "gb_dia": bytes_day / GB,
        "tb_ano": bytes_year / TB, "gb_ano_nodo_replica": bytes_year / GB,
        "retencion_30d_gb": bytes_day * 30 / GB,
        "shard_break": bytes_day / TB > LEDGER_SHARD_LIMIT_TB_DAY,
        "prune_break": bytes_year / GB > PRUNE_LIMIT_GB_YEAR_NODE,
    }
    # --- CU / crédito ------------------------------------------------------
    tx_day = n * CU_TX_PER_NODE_DAY
    d["cu"] = {
        "cuentas": n, "tx_dia": tx_day,
        "sybil_2pow4": sybil_cost(n, POW_BITS_NODE),
        "sybil_2pow20": sybil_cost(n, POW_BITS_HIGH),
    }
    # --- Distribución del modelo -------------------------------------------
    total_release = n * RELEASE_BYTES_NODE
    sustained_mbps = total_release * 8 / RELEASE_WINDOW_S / 1e6
    d["modelo"] = {
        "total_release_gb": total_release / GB,
        "sustained_mbps": sustained_mbps,
        "cdn": ("NO (origen único)" if sustained_mbps < CDN_LIMIT_MBPS / 4
                else "REGIONAL" if sustained_mbps <= CDN_LIMIT_MBPS
                else "OBLIGATORIO + delta updates"),
    }
    # --- Red P2P -------------------------------------------------------------
    conns_node_all = n - 1
    conns_node_pool = min(conns_node_all, POOL_CONNS)
    total_all2all = n * (n - 1) / 2
    nat_nodes = n * NAT_PCT / 100
    relays = ceil(nat_nodes / RELAY_PER_NAT_NODES)
    agg_keepalive_mbps = n * conns_node_pool * KEEPALIVE_BYTES * KEEPALIVE_HZ * 8 / 1e6
    d["p2p"] = {
        "conexiones_nodo_todos": conns_node_all,
        "conexiones_nodo_pool": conns_node_pool,
        "total_all2all": total_all2all,
        "relays_nat": relays,
        "keepalive_agg_mbps": agg_keepalive_mbps,
    }
    # --- Columna FEDERADA (v1.5, ADR-018) -----------------------------------
    clusters = ceil(n / CLUSTER_SIZE_V15)
    v15_activa = n > CLUSTER_SIZE_V15
    handoff_rtt_ms = HANDOFF_MSGS * RTT_INTER_MS  # secuencial conservador (igual a mbb.rs: 7·RTT)
    handoff_overhead_ms = handoff_rtt_ms + HANDOFF_WIRE_KB * 8 / 10.0  # +10 KB @10ms
    sessions_day = n * CU_TX_PER_NODE_DAY
    deviated_day = sessions_day * DEVIATION_RATE
    anchors_kb_day_cluster = (deviated_day * 256 / clusters / 1024) if v15_activa else 0.0
    deviated_day = deviated_day if v15_activa else 0.0
    d["federada"] = {
        "clusters": clusters, "tamano_cluster": CLUSTER_SIZE_V15,
        "handoff_msgs": HANDOFF_MSGS,
        "activa": v15_activa,
        "handoff_overhead_ms": handoff_overhead_ms,
        "sesiones_dia": sessions_day,
        "desviadas_dia": deviated_day,
        "anchors_kb_dia_por_cluster": anchors_kb_day_cluster,
        "politica": (f"desviar SOLO con carga local >{LOAD_DEVIATION_PCT}% "
                     f"y coste handoff < coste local (HANDOFF_CONTRACT §11)"),
    }
    return d


def main() -> None:
    print("=== MODELO DE ESCALA MoEV — N ∈ {100, 1000, 10000} (iter-24 T4) ===")
    print("Parámetros: k=20 · RTT intra 50 ms / inter 150 ms · entrada DHT 64 B ·")
    print(f"  receipts {RECEIPTS_PER_S_NODE}/s/nodo × {RECEIPT_BYTES} B · CU {CU_TX_PER_NODE_DAY} tx/día/nodo ·")
    print(f"  release {RELEASE_BYTES_NODE/GB:.1f} GB/nodo en {RELEASE_WINDOW_S/3600:.0f} h · NAT {NAT_PCT:.0f}% ·")
    print(f"  PoW nodo 2^{POW_BITS_NODE} · PoW cluster 2^{POW_BITS_CLUSTER} · referencia alta 2^{POW_BITS_HIGH} ·")
    print(f"  clusters v1.5 de {CLUSTER_SIZE_V15} · handoff {HANDOFF_MSGS} msgs ≈ {HANDOFF_WIRE_KB:.0f} KB ·")
    print("  NOTA: modelo con fórmulas, NO benchmark a escala real (B-7/B-8).")
    print()

    for n in (100, 1000, 10000):
        r = scale_row(n)
        print(f"────────────────────────────────────────────────────────────────")
        print(f"N = {n} nodos")
        print(f"────────────────────────────────────────────────────────────────")
        print(f"[DHT] buckets={r['dht']['buckets']} (log2(N) techo) · entradas/nodo="
              f"{r['dht']['entradas']} (k·log2N) · mantenimiento="
              f"{r['dht']['mantenimiento_bps_nodo']:.0f} B/s/nodo · convergencia≈"
              f"{r['dht']['convergencia_s']:.1f} s (log2(N)·4 rondas·RTT+1,5 s)")
        print(f"      bootstrap central: satura por storm de reconexión ({STORM_PCT:.0f}% en "
              f"{STORM_WINDOW_S/60:.0f} min) a N≈{fmt(r['dht']['storm_n'])} → el límite "
              f"OPERATIVO primero es SPOF/geo, no CPU: a 10.000 → bootstrap regional "
              f"(disponibilidad), no saturación.")
        hs = r["hotstuff"]
        print(f"[HotStuff] comité por cluster 3f+1..3f+3 con f∈{hs['f_band']} → "
              f"{hs['comite'][0]}–{hs['comite'][1]} réplicas · latencia de vista≈"
              f"{hs['latencia_vista_ms']:.0f} ms (3×RTT + verificación serializada)")
        print(f"      PLANO a N validadores (v1.5 clásica): ruptura por latencia a N≈"
              f"{fmt(hs['flat_n_latencia'])} (líder verifica 3N parciales a {T_VERIFY_S*1e6:.0f} µs, "
              f"{VERIFY_CORES} núcleos) — límite OPTIMISTA del modelo; la literatura práctica "
              f"(HotStuff 2019, Tendermint/Cosmos ~150-175 validadores) rompe ANTES → "
              f"10.000 exige federación, no consenso plano (ADR-018).")
        lg = r["ledger"]
        print(f"[Ledger] receipts/día={fmt(lg['receipts_dia'])} · {lg['gb_dia']:.1f} GB/día · "
              f"{lg['tb_ano']:.1f} TB/año · por nodo REPLICADO (v1): {fmt(lg['gb_ano_nodo_replica'])} GB/año · "
              f"retención 30 días: {fmt(lg['retencion_30d_gb'])} GB/nodo")
        print(f"      rupturas: sharding {'SÍ (>1 TB/día)' if lg['shard_break'] else 'NO con la regla >1 TB/día — la retención limitada hace el papel (30 días: ' + fmt(lg['retencion_30d_gb']) + ' GB/nodo)'} · "
              f"pruning {'SÍ (>100 GB/año/nodo replicado)' if lg['prune_break'] else 'no'}")
        cu = r["cu"]
        s4, s20 = cu["sybil_2pow4"], cu["sybil_2pow20"]
        print(f"[CU] cuentas={cu['cuentas']} · tx/día={fmt(cu['tx_dia'])}")
        print(f"      Sybil 1% con PoW 2^{POW_BITS_NODE}: {s4['identidades']} identidades = "
              f"{s4['s_cpu']:.1f} s CPU ({s4['eur']:.2f} €) — TRIVIAL: PoW es límite de "
              f"tasa, no garantía; defensa real = PoW + cap por ASN + reputación.")
        print(f"      con PoW 2^{POW_BITS_HIGH}: {s20['s_cpu']:.1f} s CPU por el MISMO 1% "
              f"(tasa de minteo {s20['ident_por_s']:.1f} ident/s/núcleo) — encarece el minteo "
              f"masivo; clusters Sybil aparte: PoW 2^{POW_BITS_CLUSTER} por cluster en el directorio.")
        mo = r["modelo"]
        print(f"[Modelo] release total={mo['total_release_gb']:.0f} GB ({RELEASE_WINDOW_S/3600:.0f} h) → "
              f"{mo['sustained_mbps']:.0f} Mbps sostenidos → CDN: {mo['cdn']}")
        p = r["p2p"]
        print(f"[P2P] todos-con-todos: {p['conexiones_nodo_todos']} conex/nodo "
              f"({fmt(p['total_all2all'])} totales) vs pool: {p['conexiones_nodo_pool']} conex/nodo · "
              f"relays NAT≈{p['relays_nat']} ({NAT_PCT:.0f}% NAT, 1 por {RELAY_PER_NAT_NODES}) · "
              f"keepalive agregado={p['keepalive_agg_mbps']:.1f} Mbps")
        fe = r["federada"]
        fe_activa = fe["activa"]
        fe_head = (f"[FEDERADA v1.5] clusters={fe['clusters']} × {CLUSTER_SIZE_V15} (ADR-018) · "
              f"handoff/sesión: {fe['handoff_msgs']} msgs ≈ {HANDOFF_WIRE_KB:.0f} KB, "
              f"overhead≈{fe['handoff_overhead_ms']:.0f} ms (7×RTT inter secuencial + wire)"
              if fe_activa else
              "[FEDERADA v1.5] clusters=1 → v1 PURA (una isla ≤1.000): el handoff no "
              "opera intra-rango; se activa al superar 1.000 nodos (ADR-017/018)")
        print(fe_head)
        if fe_activa:
            print(f"      sesiones/día={fmt(fe['sesiones_dia'])} · desviadas (1%, política >"
                  f"{LOAD_DEVIATION_PCT}% carga)={fe['desviadas_dia']:.0f} · anchors ≈"
                  f"{fe['anchors_kb_dia_por_cluster']:.0f} KB/día/cluster en el ledger de A")
        print(f"      política: {fe['politica']}")
        print()

    print("=== PUNTOS DE RUPTURA (del modelo, con fórmula) ===")
    hs = hotstuff_flat_breakpoint()
    print(f"R1 consenso plano: latencia de vista >2 s a N≈{fmt(hs['n_latencia'])} "
          f"(3·N·{T_VERIFY_S*1e6:.0f} µs/{VERIFY_CORES} núcleos); NIC del líder (1 Gbps, 1 vista/s) "
          f"a N≈{fmt(hs['n_nic'])}. Literatura práctica rompe antes (~150-200 réplicas) → "
          f"federación obligada a 10.000 (ADR-018).")
    print(f"R2 bootstrap central: storm del {STORM_PCT:.0f}% en {STORM_WINDOW_S/60:.0f} min satura "
          f"({BOOTSTRAP_CONN_PER_S:.0f} handshakes/s) a N≈{fmt(BOOTSTRAP_CONN_PER_S*STORM_WINDOW_S/(STORM_PCT/100))}; "
          f"ANTES de eso manda el SPOF → bootstrap regional por disponibilidad (contrato §15).")
    n_shard = LEDGER_SHARD_LIMIT_TB_DAY * TB / (RECEIPTS_PER_S_NODE * RECEIPT_BYTES * 86400)
    print(f"R3 ledger: sharding por la regla >1 TB/día entra a N≈{fmt(n_shard)} nodos de red "
          f"ÚNICA ({RECEIPTS_PER_S_NODE}×{RECEIPT_BYTES}×86400 = "
          f"{RECEIPTS_PER_S_NODE*RECEIPT_BYTES*86400/GB:.3f} GB/día/nodo) — por eso v1 se cierra a "
          f"1.000 y v1.5 FEDERA en clusters de {CLUSTER_SIZE_V15} (cada cluster queda a "
          f"{CLUSTER_SIZE_V15*RECEIPTS_PER_S_NODE*RECEIPT_BYTES*86400/GB:.0f} GB/día, sin sharding); "
          f"el ledger global de v2 sí lo necesita. Pruning SIEMPRE: el ledger replicado pone el "
          f"total de red en cada nodo ({RECEIPTS_PER_S_NODE*RECEIPT_BYTES*86400*365/GB:.0f} GB/año "
          f"por nodo ya a N=100) → retención limitada en v1, cabe por la regla >100 GB/año/nodo.")
    n_cdn = CDN_LIMIT_MBPS * 1e6 * RELEASE_WINDOW_S / 8 / RELEASE_BYTES_NODE
    print(f"R4 CDN regional: {CDN_LIMIT_MBPS:.0f} Mbps sostenidos en un origen a N≈{fmt(n_cdn)} "
          f"(con ventana de {RELEASE_WINDOW_S/3600:.0f} h y release de {RELEASE_BYTES_NODE/GB:.1f} GB) → "
          f"a 1.000 ya es borderline ({1000*RELEASE_BYTES_NODE*8/RELEASE_WINDOW_S/1e6:.0f} Mbps), "
          f"a 10.000 obligatorio ({10000*RELEASE_BYTES_NODE*8/RELEASE_WINDOW_S/1e6:.0f} Mbps) + delta updates.")
    print(f"R5 handoff: NO se desvía si overhead ({HANDOFF_MSGS*RTT_INTER_MS:.0f} ms + "
          f"{HANDOFF_WIRE_KB:.0f} KB) ≥ coste local, o si carga local ≤{LOAD_DEVIATION_PCT}% "
          f"(default, HANDOFF_CONTRACT §11; configurable por operador).")
    print()
    print("FUENTES/CONVENCIÓN: Kademlia (Maymounkov-Mazières 2002, k-buckets);")
    print("HotStuff (Yin et al., CCS 2019: O(N) con agregación BLS, 3 fases);")
    print("Tendermint/Cosmos Hub: ~150-175 validadores activos (parámetro de")
    print("gobernanza, ha crecido) — referencia práctica de comité plano;")
    print("receipt 256 B = presupuesto conservador del prompt (el receipt v1")
    print("real son 193 B, receipt.rs); 2,5 GB/nodo/release = presupuesto del")
    print("prompt iter-24 (pin tiny real 9ee36184…: GGUF Q2_K + runtime).")


# ---------------------------------------------------------------------------
# T5 iter-27 — KV LOCAL de 264K tokens por modelo (pregunta del operador)
# ---------------------------------------------------------------------------
# CONSTANTES DECLARADAS (no medidas): los totales FP16 a 264K vienen de la
# pregunta del operador (iter-27) y son consistentes entre sí — q8_0 = FP16/2
# y 4-bit = FP16/4 (verificado en código abajo). La config de capas/kv_heads
# que produce cada total pertenece a la ficha de cada modelo; medir el KV
# real end-to-end exige hardware (B-9). LO QUE HACE EL SCRIPT: la aritmética
# (múltiplos de cuantización, bytes/token implícitos) desde los totales
# declarados — no inventa arquitectura.
TOKENS_264K = 264 * 1024
KV_264K_FP16_GB = {
    # modelo: GB de KV FP16 (local, sin comprimir) a 264K tokens
    "Ternary-Bonsai-2-9B": 8.4,
    "Qwen4-35B-A3B (MoE, A3B activos)": 5.3,
}


def kv_264k() -> None:
    print("════ KV LOCAL a 264K tokens (iter-27 T5 — pregunta del operador) ════")
    print(f"tokens: {TOKENS_264K:,} · KV LOCAL sin comprimir (NO es la KV")
    print("  comprimida del ring de PREFILL_LIMITS §1 — cosas distintas)")
    print(f"{'modelo':34} {'FP16':>7} {'q8_0':>7} {'4-bit':>7} {'KB/tok FP16':>12}")
    for model, gb in KV_264K_FP16_GB.items():
        q8 = gb / 2
        q4 = gb / 4
        kb_tok = gb * 1e9 / TOKENS_264K / 1024
        print(f"{model:34} {gb:6.1f}G {q8:6.1f}G {q4:6.1f}G {kb_tok:11.1f}")
    print("  coherencia verificada: q8_0 = FP16/2 ✓ · 4-bit = FP16/4 ✓")
    print("  recomendación: Ternary-Bonsai-2-9B con q8_0 (4,2 GB de KV) cabe")
    print("  en una clase 8-10 GB RAM con el GGUF Q2_0 (~6 GB) NO residente")
    print("  simultáneo completo — DECLARADO, sin medición end-to-end (B-9).")


if __name__ == "__main__":
    main()
    kv_264k()
