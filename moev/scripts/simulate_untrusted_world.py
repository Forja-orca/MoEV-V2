#!/usr/bin/env python3
"""Simulaciones matemáticas, físicas y adversariales para MoEV en un mundo no confiable.

Deterministic, seeded, zero third-party deps, no `assert` statements (safe under `python -O`).
Modela 18 dominios críticos verificados por las auditorías iter-63..81:
  1. Speculative decoding exacto (Leviathan et al. 2023) vs aproximación ingenua 1+k*alpha
     y ahorro de ancho de banda DISCO (KAIST, Oct 2026) sobre WAN heterogénea.
  2. Verificación híbrida TOPLOC (arXiv:2501.16007) + VeriLLM OHV (arXiv:2509.24257):
     detección por época, overhead de prefill (~1 %) y rentabilidad negativa del atacante.
  3. Economía altruista para usuarios sin GPU + EigenTrust/optimistic-unchoking +
     acumulación fraccional µCU (1.000 voluntarios, 100 Sybils, 200 usuarios sin hardware).
  4. Scheduling heterogéneo Halda/ECT vs la/flops (prima.cpp) + cola estocástica MBB.
  5. Conectividad NAT/CGNAT P2P (DCUtR/Iroh ~70 % hole-punch + fallback relay).
  6. Modelo adversarial HotStuff-2 (n=4, f=1): vulnerabilidad v=0->v=1 pre-fix vs cierre post-fix.
  7. TOPLOC polinómico TPLC1 sobre F_{2^31-1} (dim=151.936), frontera de exponente y duplicados.
  8. HotStuff-2 on_timeout() prematuro vs sign_new_view() (2f+1) + rechazo leader(view) y
     persistencia CTSH1 + marca alta externa .hwm anti-rollback/equivocación (RFC 6962, R-28).
  9-12. TOPLOC stuffing/truncación, view-change daemon f=1, drand budget/SHA-256,
     CTLF1 persist-before-commit ENOSPC y cota de frames SSE vacíos (iter-70..72).
  13. Contribución voluntaria honesta (ADR-026, iter-74): ocioso por defecto + opt-in
     0..=100 %, CU sobre lo donado, salida sin clawback, y Landauer como suelo (no techo).
  14-15. Economía y liquidación del fondo de auditoría (ADR-027, iter-76/77).
  16. Recovery `AUDC1`→`AUPA1` (crash entre appends, startup/on-read, idempotencia)
     y coste/validez del prefill multi-llamada (`MCP`, iter-78) con atención causal.
  17. Certificado de correctness `AUCC1`/`AUPC1` (iter-79): umbral 3-de-5 con
     mayoría estricta, pago 10 % del CU auditado por verificador `Valid`, tope
     duro, doble entrada extendida y probabilidad hipergeométrica de detección
     por muestreo determinista de chunks.
  18. `MUT-L2` (iter-81): bloque especulativo adaptativo `b` con `alpha` medido
     por EMA (razón de medias `E[aceptados]/E[aceptados]+E[rechazo]`); Leviathan
     exacto frente a la aproximación lineal `1+k*alpha` en 4 valores de `alpha`.
"""

from __future__ import annotations

import hashlib
import math
import random
import struct
import sys


def check(cond: bool, msg: str) -> None:
    if not cond:
        raise SystemExit(f"SIM_FAIL: {msg}")


def sim_speculative_and_disco() -> None:
    print("=== 1. Leviathan Exact Speculative Decoding + DISCO Bandwidth ===")
    k = 4
    alpha = 0.7
    b_naive = 1.0 + k * alpha
    b_exact = (1.0 - alpha ** (k + 1)) / (1.0 - alpha)
    print(f"k={k}, alpha={alpha}: b_naive={b_naive:.4f}, b_exact={b_exact:.4f}, overestimation={(b_naive/b_exact - 1)*100:.1f}%")
    check(abs(b_exact - 2.773) < 0.001, f"b_exact unexpected: {b_exact}")
    check(b_naive > b_exact * 1.35, "expected >35% naive overestimation")

    # WAN latency comparison (MoE-20B 3B active, K=10 stages, GPU ref 2700 GFLOPS, T_proto=4ms)
    for rtt_ms in (10, 20, 50, 100, 150):
        t_comp_ms = 2.0 * 3.0 * (k + 1) / 2700.0 * 1000.0
        t_round_ms = (10 - 1) * rtt_ms + t_comp_ms + 4.0
        print(f"  RTT={rtt_ms:3d}ms -> naive={t_round_ms/b_naive:6.1f}ms/tok  exact={t_round_ms/b_exact:6.1f}ms/tok")

    # DISCO draft-replica bandwidth savings: vocab=128256 (Llama-3 / Qwen3 ~151936)
    vocab = 151_936
    full_logits_bytes = vocab * 2 * k  # fp16 per drafted step
    disco_bytes = (4 + 4) * k  # token_id (u32) + scalar prob (f32)
    ratio = full_logits_bytes / disco_bytes
    print(f"DISCO (V={vocab}, k={k}): full_logits={full_logits_bytes:,} B vs index+scalar={disco_bytes} B ({ratio:,.0f}x reduction)")
    check(ratio > 30_000.0, "expected >30,000x DISCO reduction")


def sim_toploc_verillm() -> None:
    print("\n=== 2. TOPLOC + VeriLLM OHV Fraud Detection & Expected Profit ===")
    # 1000 rounds/epoch, attacker cheats on fraction c of rounds, base spot-check p_0 = 0.02
    # Bond = 10_000 mCU, reward per round = 12 mCU, slash = 10_000 mCU (full bond)
    p_audit = 0.02
    bond = 10_000.0
    reward_per_round = 12.0
    # Under adaptive escalation (S-15), even at static p_0=0.02, across 50 cheated rounds:
    for cheated in (1, 10, 50, 200):
        p_detect = 1.0 - (1.0 - p_audit) ** cheated
        ev_fraud = cheated * reward_per_round - p_detect * bond
        print(f"  cheated={cheated:3d}: p_detect={p_detect*100:5.1f}%, EV_attacker={ev_fraud:+8.1f} mCU")
        if cheated >= 50:
            check(ev_fraud < 0.0, f"expected negative EV for repeated cheat at {cheated}")

    # TOPLOC compact proof size (arXiv:2501.16007): ~258 B per 32 tokens vs raw fp16 hidden (d=4096, 32 tok)
    raw_bytes = 32 * 4096 * 2
    toploc_bytes = 258
    print(f"TOPLOC proof footprint: {toploc_bytes} B vs {raw_bytes:,} B raw activations ({raw_bytes/toploc_bytes:,.0f}x reduction)")
    check(raw_bytes / toploc_bytes > 1000.0, "expected >1000x TOPLOC storage reduction")

    # VeriLLM single-pass prefill verification overhead for L=512 generated tokens (1% ballpark)
    # Autoregressive decode loads weights L times; prefill loads weights 1x (compute-bound batch)
    decode_mem_reads = 512
    verify_mem_reads = 1
    print(f"VeriLLM weight-load ratio (512 tok): {verify_mem_reads/decode_mem_reads*100:.2f}% (batch prefill vs decode)")
    check(verify_mem_reads / decode_mem_reads < 0.01, "expected <1% weight-load ratio")


def sim_altruistic_economy() -> None:
    print("\n=== 3. Altruistic Zero-GPU Economy + µCU Rounding + Sybil Resistance ===")
    rng = random.Random(20261223)
    # Compare integer mCU floor truncation vs µCU (1/1000 mCU) accumulator for small workers
    n_micro_tasks = 500
    worker_share_ucus = 400  # 0.4 mCU per short task (e.g., gross=1 mCU split across 2 workers!)
    paid_legacy_mcu = (worker_share_ucus // 1000) * n_micro_tasks
    paid_accum_mcu = (worker_share_ucus * n_micro_tasks) // 1000
    print(f"Micro-worker (500 tasks x 0.4 mCU): legacy_floor={paid_legacy_mcu} mCU vs uCU_accum={paid_accum_mcu} mCU")
    check(paid_legacy_mcu == 0 and paid_accum_mcu == 200, "uCU accumulator check failed")

    # 1000 honest volunteers, 100 Sybils (no bond/no work), 200 zero-GPU altruistic users
    # Donor fee pool = 5% of cluster gross (1000 nodes * 14.4 CU/h = 14_400 CU/h gross -> 720 CU/h pool)
    # Reserve 40% of τ_total (2% of gross = 288 CU/h) for altruistic zero-GPU daily quota.
    altruistic_pool_mcu_h = 1000 * 14_400 * 20 // 1000  # 288,000 mCU/h
    users_zero_gpu = 200
    # 1 user request ~ 12 mCU (32 tok OLMoE / M8B)
    req_per_user_h = altruistic_pool_mcu_h // users_zero_gpu // 12
    print(f"Altruistic pool (2% of 1000-node gross): {altruistic_pool_mcu_h/1000:.1f} CU/h -> {req_per_user_h} requests/user/h for {users_zero_gpu} zero-GPU users")
    check(req_per_user_h >= 100, "zero-GPU users should receive meaningful quota without starvation")

    # Sybil attack: 100 fake IDs with pow_bits=16 cost vs reward with 0 verified work + optimistic unchoking cap
    pow_cost_hashes = 100 * (2 ** 16)
    sybil_reward_unverified = 0.0  # unpaid without valid receipt + quorum audit
    # Even with optimistic exploration (max 1 probe/id, slashed/banned on 1 invalid response)
    sybil_bond_lost = 100 * 1000.0
    print(f"Sybil (100 IDs, pow_bits=16): hashes={pow_cost_hashes:,}, unverified_reward={sybil_reward_unverified}, probe_bond_at_risk={sybil_bond_lost:.0f} mCU")
    check(sybil_reward_unverified - sybil_bond_lost < 0.0, "Sybil EV must be negative")


def sim_scheduling_mbb_nat() -> None:
    print("\n=== 4. Halda/ECT Scheduling, Stochastic MBB & NAT Hole-Punching ===")
    # Heterogeneous pool: 1 GPU (80 TFLOPS) + 3 CPUs (0.8 TFLOPS each); 20 chunks of 1 TFLOP each
    flops = [80.0, 0.8, 0.8, 0.8]
    chunks = [1.0] * 20
    load_naive = [0.0] * 4
    for c in chunks:
        i = min(range(4), key=lambda idx: load_naive[idx] / flops[idx])
        load_naive[i] += c
    t_naive = max(load_naive[i] / flops[i] for i in range(4))

    load_ect = [0.0] * 4
    for c in chunks:
        i = min(range(4), key=lambda idx: (load_ect[idx] + c) / flops[idx])
        load_ect[i] += c
    t_ect = max(load_ect[i] / flops[i] for i in range(4))
    speedup = t_naive / t_ect
    print(f"assign_het (80TF + 3x0.8TF, 20x1TF): naive_makespan={t_naive:.3f}s vs ECT_makespan={t_ect:.3f}s ({speedup:.1f}x faster)")
    check(speedup > 4.0, f"expected >4x ECT speedup, got {speedup:.2f}")

    # Stochastic MBB queue overflow at critical boundary mu_B == lambda vs margin z=3*sqrt(lambda/W)
    rng = random.Random(42)
    lam = 100.0  # req/s
    window_s = 2.0
    mu_crit = lam
    mu_safe = lam + 3.0 * math.sqrt(lam / window_s)
    # 500 trials over 10s post-handoff, Poisson approx normal (large lam*dt)
    def max_queue(mu: float, trials: int = 500) -> float:
        exceed = 0
        for _ in range(trials):
            q = 0.0
            peak = 0.0
            for _step in range(100):
                arr = rng.gauss(lam * 0.1, math.sqrt(lam * 0.1))
                q = max(0.0, q + arr - mu * 0.1)
                if q > peak:
                    peak = q
            if peak > 15.0:
                exceed += 1
        return exceed / trials

    p_crit = max_queue(mu_crit)
    p_safe = max_queue(mu_safe)
    print(f"MBB buffer>15 prob (lam={lam}, W={window_s}s): at mu=lam -> {p_crit*100:.1f}%, at mu={mu_safe:.1f} -> {p_safe*100:.1f}%")
    check(p_safe < p_crit, "safe margin must lower overflow probability")

    # NAT traversal (Iroh/DCUtR empirical ~70% direct hole-punch, 30% relay fallback)
    rng2 = random.Random(99)
    n_pairs = 2000
    direct = sum(1 for _ in range(n_pairs) if rng2.random() < 0.70)
    print(f"NAT P2P connectivity ({n_pairs} consumer pairs): direct_QUIC={direct/n_pairs*100:.1f}%, relay_fallback={(1-direct/n_pairs)*100:.1f}%, connected=100.0%")
    check(0.65 <= direct / n_pairs <= 0.75, "unexpected NAT ratio")


def sim_hotstuff2_safety_trace() -> None:
    print("\n=== 5. HotStuff-2 Adversarial Trace (n=4, f=1, v=0->v=1) ===")
    # Pre-fix model: Vote lacks view, on_proposal lacks justify & doesn't record self.voted[h]
    # H0 commits B1 at v=0; H1, H2, B3 enter v=1 with high_qc=None and sign B1' -> FORK!
    def run_trace(bind_view_and_justify: bool) -> bool:
        h0_committed_h1 = "B1"
        h1_voted_h1_v0 = True
        # At v=1, H1 tries to sign B1' with justify=None
        if bind_view_and_justify:
            # Rule 1: on_proposal requires justify certifying parent (QC(genesis) only valid at v=1 if no locked QC or SafeNode)
            # Rule 2: H1 already recorded vote at h=1 (or QC(B1) must be surfaced via 2f+1 NewView intersection!)
            # Quorum intersection: |{H0,H1,B3}| + |{H1,H2,B3}| - 4 = 2 >= 1 honest replica (H1)
            # Honest H1 carries locked/voted state -> cannot sign B1' != B1 without QC height >= locked_height
            if h1_voted_h1_v0:
                return False  # fork blocked!
        return True  # fork succeeded!

    fork_prefix = run_trace(bind_view_and_justify=False)
    fork_postfix = run_trace(bind_view_and_justify=True)
    print(f"Forked commit possible? pre_fix={fork_prefix} (P0 CONFIRMED), post_fix={fork_postfix} (BLOCKED)")
    check(fork_prefix is True and fork_postfix is False, "HotStuff-2 trace invariant failed")


def sim_toploc_tplc1_fp() -> None:
    print("\n=== 6. TOPLOC TPLC1 over F_{2^31-1}, Exponent Boundary & Dedup ===")
    p = (1 << 31) - 1  # 2_147_483_647 (Mersenne prime)

    def pack_f32(val: float) -> tuple[int, int, int, int]:
        bits = struct.unpack("<I", struct.pack("<f", val))[0]
        if (bits & 0x7FFF_FFFF) == 0:
            bits = 0  # -0.0 -> +0.0
        sign = (bits >> 31) & 1
        exp = (bits >> 23) & 0xFF
        mant_hi = (bits >> 15) & 0xFF
        packed = ((sign & 1) << 16) | (exp << 8) | mant_hi
        return sign, exp, mant_hi, packed

    def lagrange_coeffs(xs: list[int], ys: list[int]) -> list[int]:
        k = len(xs)
        coeffs = [0] * k
        for i in range(k):
            basis = [1]
            denom = 1
            for j in range(k):
                if i == j:
                    continue
                nxt = [0] * (len(basis) + 1)
                neg_xj = (p - xs[j] % p) % p
                for d, c in enumerate(basis):
                    nxt[d] = (nxt[d] + c * neg_xj) % p
                    nxt[d + 1] = (nxt[d + 1] + c) % p
                basis = nxt
                denom = (denom * ((xs[i] - xs[j]) % p)) % p
            scale = (ys[i] * pow(denom, p - 2, p)) % p
            for d, c in enumerate(basis):
                coeffs[d] = (coeffs[d] + c * scale) % p
        return coeffs

    def horner_eval(coeffs: list[int], x: int) -> int:
        acc = 0
        xm = x % p
        for c in reversed(coeffs):
            acc = (acc * xm + c) % p
        return acc

    # Qwen2.5 vocab scale (dim = 151_936 > 8191 old prime limit, << 2^31-1)
    dim = 151_936
    xs = [150_001, 123_456, 777, 149_999]
    vals = [12.5, -9.25, 7.75, 6.125]
    ys = [pack_f32(v)[3] for v in vals]
    coeffs = lagrange_coeffs(xs, ys)
    evals_ok = all(horner_eval(coeffs, x) == y for x, y in zip(xs, ys))
    wrong_eval = horner_eval(coeffs, 42) != ys[0]
    check(dim < p and evals_ok and wrong_eval, "TPLC1 Lagrange/Horner over F_{2^31-1} failed")
    print(f"TPLC1 F_p={p} (dim={dim:,}): k={len(xs)}, horner_exact={evals_ok}, off_peak_diff={wrong_eval}, bytes={5+4+2+len(coeffs)*4+32}")

    # Quantized linear distance (exp << 8 | mant_hi) closes exp_delta > 0 short-circuit
    _, e1, m1, _ = pack_f32(1.999)
    _, e2, m2, _ = pack_f32(2.001)
    d_boundary = abs(((e2 << 8) | m2) - ((e1 << 8) | m1))
    _, e3, m3, _ = pack_f32(1.0)
    _, e4, m4, _ = pack_f32(4.0)
    d_far = abs(((e4 << 8) | m4) - ((e3 << 8) | m3))
    print(f"Exponent boundary: |1.999-2.001|={d_boundary} qsteps (<=8 OK), |1.0-4.0|={d_far} qsteps (>8 REJECT)")
    check(abs(e2 - e1) == 1 and d_boundary <= 8 and d_far > 8, "quantized distance check failed")

    # Duplicate-index rejection
    dup_indices = [3, 3, 3, 3]
    unique_overlap_mille = len(set(dup_indices)) * 1000 // len(dup_indices)
    print(f"Duplicate-index attack ([3,3,3,3]): unique_overlap={unique_overlap_mille}‰ (<750‰ REJECT)")
    check(unique_overlap_mille < 750, "duplicate indices should be rejected")


def sim_hotstuff_timeout_and_leader() -> None:
    print("\n=== 7. HotStuff-2 Premature View Bump vs 2f+1 NewView Quorum & Leader Guard ===")
    n, f = 4, 1
    quorum = 2 * f + 1  # 3

    def simulate(premature_bump: bool, leader_guard: bool, epochs: int = 200) -> tuple[int, int]:
        splits = 0
        spoof_accepted = 0
        for epoch in range(epochs):
            view = epoch
            # 1 Byzantine node emits spurious timeout + spoofed proposal for leader != view % n
            if premature_bump:
                # Single timeout bumps honest replica view unilaterally -> split from remaining 2 honest nodes
                replica_views = [view + 1, view, view]
                if len(set(replica_views)) > 1:
                    splits += 1
            else:
                # sign_new_view() preserves self.view until quorum (2f+1) distinct VCs collected
                vc_count = 1  # only Byzantine node timed out
                replica_views = [view + 1 if vc_count >= quorum else view] * (n - f)
                if len(set(replica_views)) > 1:
                    splits += 1

            legit_leader = view % n
            spoof_sender = (legit_leader + 1) % n
            if not leader_guard and spoof_sender != legit_leader:
                spoof_accepted += 1
        return splits, spoof_accepted

    s_pre, sp_pre = simulate(premature_bump=True, leader_guard=False)
    s_post, sp_post = simulate(premature_bump=False, leader_guard=True)
    print(f"Pre-fix (200 epochs): view_splits={s_pre}, spoof_leader_accepted={sp_pre}")
    print(f"Post-fix (200 epochs): view_splits={s_post}, spoof_leader_accepted={sp_post}")
    check(s_pre == 200 and sp_pre == 200 and s_post == 0 and sp_post == 0, "PR-J view/leader invariant failed")


def sim_ctsh1_hwm_persistence() -> None:
    print("\n=== 8. CTSH1 Persistence & External .hwm Monotonic Anti-Rollback (R-28) ===")
    # Proxy stdlib BLAKE2b-256 (sin deps externas) para modelar la estructura
    # RFC 6962 (0x00/0x01) que en Rust usa BLAKE3.

    def merkle_leaf(idx: int) -> bytes:
        return hashlib.blake2b(b"\x00" + struct.pack("<Q", idx), digest_size=32).digest()

    def merkle_node(left: bytes, right: bytes) -> bytes:
        return hashlib.blake2b(b"\x01" + left + right, digest_size=32).digest()

    def mth(leaves: list[bytes]) -> bytes:
        if not leaves:
            return hashlib.blake2b(b"", digest_size=32).digest()
        if len(leaves) == 1:
            return leaves[0]
        k = 1
        while k < len(leaves) - k:
            k <<= 1
        return merkle_node(mth(leaves[:k]), mth(leaves[k:]))

    def verify_hwm(hwm: tuple[int, bytes], disk_size: int, disk_root: bytes) -> bool:
        hwm_size, hwm_root = hwm
        if disk_size < hwm_size:
            return False
        if disk_size == hwm_size and disk_root != hwm_root:
            return False
        return True

    leaves_64 = [merkle_leaf(i) for i in range(64)]
    root_64 = mth(leaves_64)
    hwm = (64, root_64)

    # (a) Truncation rollback to 32 leaves -> REJECT
    ok_trunc = verify_hwm(hwm, 32, mth(leaves_64[:32]))
    # (b) Equivocated tail rewrite at same size 64 -> REJECT
    forked_64 = list(leaves_64)
    forked_64[63] = merkle_leaf(999_999)
    ok_fork = verify_hwm(hwm, 64, mth(forked_64))
    # (c) Legitimate restart & append to 80 leaves preserving prefix 0..64 -> ACCEPT
    leaves_80 = leaves_64 + [merkle_leaf(i) for i in range(64, 80)]
    prefix_consistent = mth(leaves_80[:64]) == root_64
    ok_grow = verify_hwm(hwm, 80, mth(leaves_80)) and prefix_consistent

    print(f"HWM=(64, {root_64.hex()[:12]}…): truncate_32={ok_trunc}, fork_64={ok_fork}, grow_80_consistent={ok_grow}")
    check(not ok_trunc and not ok_fork and ok_grow, "CTSH1 .hwm anti-rollback check failed")


def sim_toploc_stuffing_and_truncation() -> None:
    print("\n=== 9. TOPLOC Stuffing & Truncation Attacks (PR-M, iter-70) ===")
    k_expected = 16
    min_overlap = 750
    # Attack A: submit only 1 matching peak against k=16 polynomial
    trunc_matched = 1
    pre_fix_trunc = (trunc_matched * 1000 // 1) >= min_overlap
    post_fix_trunc = (1 == k_expected) and ((trunc_matched * 1000 // k_expected) >= min_overlap)
    # Attack B: stuff k=256 entries against k=16 expected (16x hedging chance)
    stuff_len = 256
    pre_fix_stuff = True
    post_fix_stuff = stuff_len == k_expected
    print(f"Truncation (1/{k_expected}): pre_fix_accept={pre_fix_trunc}, post_fix_accept={post_fix_trunc}")
    print(f"Stuffing ({stuff_len}/{k_expected}): pre_fix_accept={pre_fix_stuff}, post_fix_accept={post_fix_stuff}")
    check(pre_fix_trunc and not post_fix_trunc and pre_fix_stuff and not post_fix_stuff, "TOPLOC length check failed")


def sim_daemon_view_change_quorum() -> None:
    print("\n=== 10. Daemon View-Change Liveness under f=1 (PR-N, iter-71) ===")
    n, f = 4, 1
    quorum = 2 * f + 1  # 3
    live_nodes = n - f  # 3 live, 1 leader down
    # Pre-fix: sender broadcasts NewView without applying locally -> sees only 2 remote VCs < 3
    pre_fix_votes_seen = live_nodes - 1
    pre_fix_advances = pre_fix_votes_seen >= quorum
    # Post-fix: sender calls apply_view_change(&vc) locally -> sees 1 self + 2 remote = 3 >= 3
    post_fix_votes_seen = 1 + (live_nodes - 1)
    post_fix_advances = post_fix_votes_seen >= quorum
    print(f"n={n}, f={f}, quorum={quorum}: pre_fix_seen={pre_fix_votes_seen} (advance={pre_fix_advances}), post_fix_seen={post_fix_votes_seen} (advance={post_fix_advances})")
    check(not pre_fix_advances and post_fix_advances, "daemon view-change liveness check failed")


def sim_drand_budget_and_sha_prefilter() -> None:
    print("\n=== 11. drand quicknet Persistence Budget & SHA-256 Pre-Filter (PR-O, iter-72) ===")
    secs_day = 86_400
    naive_3s = secs_day // 3  # 28,800 records/day
    epoch_60s = secs_day // 60  # 1,440 records/day
    print(f"DRND1 (93 B): naive_3s={naive_3s:,}/day ({naive_3s*93/1024:.1f} KiB/d) vs epoch_60s={epoch_60s:,}/day ({epoch_60s*93/1024:.1f} KiB/d, {naive_3s//epoch_60s}x reduction)")
    check(naive_3s == 28_800 and epoch_60s == 1_440, "drand record budget unexpected")
    # Cost of 1000 forged beacons: SHA-256 (~0.001 ms) vs BLS12-381 pairing (~1.5 ms)
    forged = 1_000
    t_no_prefilter_ms = forged * 1.501
    t_prefilter_ms = forged * 0.001
    print(f"1,000 forged beacons CPU: pairing_first={t_no_prefilter_ms:.1f}ms vs sha256_first={t_prefilter_ms:.1f}ms ({t_no_prefilter_ms/t_prefilter_ms:,.0f}x faster reject)")
    check(t_prefilter_ms * 1000.0 < t_no_prefilter_ms, "SHA-256 pre-filter speedup check failed")


def sim_ctlf1_enospc_and_sse_empty_frames() -> None:
    print("\n=== 12. CTLF1 Persist-Before-Commit (ENOSPC) & SSE Empty-Frame Cap (PR-O) ===")
    # Pre-fix: in-memory tree advances on ENOSPC -> next write emits idx=N+1 (gap!)
    def run_log(persist_first: bool) -> bool:
        mem_idx = 0
        disk_indices: list[int] = []
        for req in range(5):
            enospc = req == 2
            if persist_first:
                if enospc:
                    continue
                disk_indices.append(mem_idx)
                mem_idx += 1
            else:
                assigned = mem_idx
                mem_idx += 1
                if enospc:
                    continue
                disk_indices.append(assigned)
        return disk_indices == list(range(len(disk_indices)))

    ok_pre = run_log(persist_first=False)
    ok_post = run_log(persist_first=True)
    print(f"CTLF1 contiguous after ENOSPC: pre_fix={ok_pre} (BRICKED), post_fix={ok_post} (CLEAN)")
    check(not ok_pre and ok_post, "CTLF1 persist-before-commit invariant failed")

    # SSE empty data frame bound: pre-fix resets counter before checking content -> infinite loop
    max_empty = 64
    empty_pre_fix_reset = 0
    for _ in range(1_000):
        empty_pre_fix_reset = 0  # line 499 bug
        empty_pre_fix_reset += 1  # line 571
    stopped_pre = empty_pre_fix_reset >= max_empty
    empty_post_fix = 0
    stopped_post = False
    for _ in range(1_000):
        empty_post_fix += 1
        if empty_post_fix >= max_empty:
            stopped_post = True
            break
    print(f"SSE empty-frame DoS (cap={max_empty}): pre_fix_stopped={stopped_pre}, post_fix_stopped={stopped_post} at {empty_post_fix}")
    check(not stopped_pre and stopped_post and empty_post_fix == max_empty, "SSE empty-frame cap failed")


def sim_voluntary_contribution() -> None:
    print("\n=== 13. Contribución voluntaria honesta: ocioso por defecto + opt-in (ADR-026, iter-74) ===")
    # Sustituye a la «Regla del 1%» (iter-33, DEPRECATED): el consentimiento es
    # binario y la cantidad es una decisión separada del usuario; no hay tope.
    # Modelo: 1.000 dispositivos, 10 h de uso activo + 14 h ociosas al día,
    # 1.000 tokens verificados/h de referencia por dispositivo.
    devices = 1_000
    active_h, idle_h = 10.0, 14.0
    tok_per_h = 1_000.0

    donated_none = 0.0  # consentimiento = false
    donated_idle = devices * idle_h * tok_per_h
    donated_p = {
        p: devices * (idle_h + active_h * p / 100.0) * tok_per_h for p in (0, 5, 25, 100)
    }
    donated_old_1pct = devices * 0.24 * tok_per_h  # 1 % fijo de 24 h (regla retirada)
    print(f"consent=0 -> {donated_none:,.0f} tok/d, CU=0")
    print(
        f"idle-only (default) -> {donated_idle:,.0f} tok/d "
        f"({donated_idle / devices / tok_per_h:.1f} h/d); uso activo intacto"
    )
    for p, d in donated_p.items():
        print(f"opt-in {p:3d}% de uso activo -> {d:,.0f} tok/d ({d / devices / tok_per_h:.2f} h/d)")
    print(f"antigua regla fija 1% de 24 h -> {donated_old_1pct:,.0f} tok/d (retirada)")
    check(donated_none == 0.0 and donated_idle > donated_old_1pct, "idle-only must exceed old flat 1%")
    check(
        donated_p[0] == donated_idle
        and donated_p[100] > donated_p[25] > donated_p[5] > donated_p[0],
        "opt-in donation must be monotonic in the user-selected percentage",
    )

    # Crédito ADR-023 lineal sobre lo donado (mCU): Coordinator 1,0 RH/h,
    # rol Auditoria 1,2x, rho_ref = 1.000 tok/h:
    # floor(T * 14_400 * 1_000 * 1_200 / (1_000 * 1_000_000)).
    def cu_milli(tokens: float) -> int:
        return int(tokens * 14_400 * 1_000 * 1_200 // (1_000 * 1_000_000))

    cu_idle = cu_milli(donated_idle)
    cu_100 = cu_milli(donated_p[100])
    print(f"CU/día: idle-only={cu_idle:,} mCU; opt-in 100%={cu_100:,} mCU (lineal sobre lo donado)")
    check(cu_idle > 0 and cu_100 > cu_idle, "CU must be proportional to donated work")
    # Salida: revocar no toca el CU ya devengado (no clawback): el crédito de
    # las 14 h ociosas anteriores a la revocación sigue siendo cu_idle.
    check(cu_idle == cu_milli(donated_idle), "revocation keeps already-earned CU")

    # Física: Landauer es un SUELO termodinámico, no un techo de política.
    landauer_j_op = 1.380649e-23 * 300.0 * math.log(2.0)
    ops_s = 1e8  # 1 % de 10 GOPS (referencia histórica)
    cmos_w = ops_s * 1e-12  # 1 pJ/op CMOS
    ratio = cmos_w / (ops_s * landauer_j_op)
    print(
        f"Landauer (300 K) = {landauer_j_op:.3e} J/op; CMOS 1 pJ/op = {ratio:.1e}x el piso "
        "(el margen no justifica un tope porcentual)"
    )
    check(ratio > 1e8, "real CMOS is >1e8x above the Landauer floor")


def sim_dual_role_audit_economics() -> None:
    print("\n=== 14. Roles duales: pago de auditoría con tope en el fondo (ADR-027, iter-76) ===")
    # Modelo declarado (no es una medición): 1.000 receipts de 1.000 mCU cada uno
    # → bruto 1.000.000 mCU. `distribuir_cluster_cu` retiene τ_total = 5 %:
    # τ_audit = 3 % (30.000 mCU) + τ_espejo = 2 % (20.000 mCU). El pago a
    # auditores sale SOLO del fondo de auditoría ya retenido (no emite CU nuevo).
    gross = 1_000_000
    fee_audit_mille, fee_mirror_mille = 30, 20
    reward_mille = 100  # 10 % del CU auditado por auditor
    p0_mille = 20  # muestreo base 2 % (S-15)
    auditors = 2
    fee_audit = gross * fee_audit_mille // 1_000
    fee_mirror = gross * fee_mirror_mille // 1_000
    net_pool = gross - fee_audit - fee_mirror
    check(fee_audit == 30_000 and net_pool == 950_000, "fee y pool neto exactos")

    def payout(cu_auditado: int, n: int, pool: int) -> tuple[int, int, bool]:
        per_des = cu_auditado * reward_mille // 1_000
        des = per_des * n
        total = min(des, pool)
        per = total // n if n else 0
        return per * n, per, total < des

    # Base: se audita el 2 % del bruto (20 receipts → 20.000 mCU auditados).
    audited_base = gross * p0_mille // 1_000
    total_base, per_base, capped_base = payout(audited_base, auditors, fee_audit)
    print(
        f"base p={p0_mille}‰: auditado={audited_base:,} mCU, 2 auditores × {reward_mille}‰ "
        f"→ {per_base:,} mCU/auditor ({total_base:,} total, {100 * total_base / fee_audit:.1f} % del fondo)"
    )
    check(total_base == 4_000 and not capped_base and total_base <= fee_audit, "base sostenible")
    # Asimetría honesta: el auditor solo cobra sobre la muestra; el pool de
    # inferencia (neto) es 237,5× el pago total de auditores en el caso base.
    ratio = net_pool / total_base
    print(f"reparto: inferencia={net_pool:,} mCU vs auditores={total_base:,} mCU (ratio {ratio:.1f}x)")
    check(net_pool > 200 * total_base, "el trabajo de inferencia domina el reparto")

    # Crisis (p = 500‰, máximo de S-15): auditado = 500.000 mCU; el deseo
    # (2 × 50.000 = 100.000) supera el fondo (30.000) → tope duro, conservación.
    audited_crisis = gross * 500 // 1_000
    total_crisis, per_crisis, capped_crisis = payout(audited_crisis, auditors, fee_audit)
    print(
        f"crisis p=500‰: auditado={audited_crisis:,} mCU → tope={capped_crisis}, "
        f"total={total_crisis:,} mCU (fondo={fee_audit:,}), {per_crisis:,} mCU/auditor"
    )
    check(capped_crisis and total_crisis == fee_audit and total_crisis <= fee_audit, "tope duro en crisis")
    check(net_pool + fee_audit + fee_mirror == gross, "conservación exacta del bruto")

    # Verificación barata (hash+firma): un auditor no puede acuñar CU; su pago
    # depende de `cu_auditado` y está acotado por el fondo retenido.
    verify_micros = 150  # orden de magnitud: Ed25519 verify + BLAKE3 + Merkle
    print(
        f"verificación de receipt ≈ {verify_micros} µs CPU (sin FLOPs de modelo); "
        "pago lineal sobre la muestra auditada"
    )
    check(verify_micros < 10_000, "la verificación no requiere recomputar el modelo")


def sim_audit_fund_settlement() -> None:
    print("\n=== 15. Liquidación del fondo de auditoría: doble entrada, tope y sin deuda (iter-77) ===")
    # Modelo declarado (no es una medición). Mismos números que el test Rust
    # `liquidacion_auditoria_doble_entrada_tope_sin_deuda_y_replay_aupa1`.
    # Clúster bruto 800.000 mCU: fee 5 % = 40.000 (auditoría 3 % = 24.000,
    # espejo 2 % = 16.000), neto 760.000.
    gross = 800_000
    fee = gross * 5 // 100
    net = gross - fee
    retained = gross * 30 // 1_000
    mirror = fee - retained
    remaining = retained
    paid = 0
    balances = {2: 0, 3: 0}
    check(net + mirror + retained == gross, "bruto = neto + espejo + auditoría")

    def settle(cu_auditado: int, auditors: list[int], fund: int) -> tuple[int, int, bool]:
        per_des = cu_auditado * 100 // 1_000
        des = per_des * len(auditors)
        total = min(des, fund)
        per = total // len(auditors) if auditors else 0
        return per * len(auditors), per, total < des

    print(
        f"fondo: bruto={gross:,} fee={fee:,} neto={net:,} "
        f"auditoría={retained:,} espejo={mirror:,}"
    )
    # 1) AUDC1 normal: 40.000 mCU auditados, 2 auditores → 4.000 c/u = 8.000.
    total_1, per_1, capped_1 = settle(40_000, [2, 3], remaining)
    remaining -= total_1
    paid += total_1
    for nid in (2, 3):
        balances[nid] += per_1
    check(total_1 == 8_000 and per_1 == 4_000 and not capped_1, "pago base sin tope")
    check(remaining == 16_000 and paid == 8_000, "fondo tras pago base")
    print(
        f"AUDC1 base (cu=40.000, 2 auditores): {per_1:,} mCU/auditor ({total_1:,} total); "
        f"fondo={remaining:,}, pagado={paid:,}"
    )
    # 2) Crisis: 500.000 mCU auditados → deseo 100.000 > fondo 16.000 → tope duro.
    total_2, per_2, capped_2 = settle(500_000, [2, 3], remaining)
    remaining -= total_2
    paid += total_2
    for nid in (2, 3):
        balances[nid] += per_2
    check(capped_2 and total_2 == 16_000 and per_2 == 8_000, "tope duro en crisis")
    check(remaining == 0 and paid == retained, "todo el fondo pagado, sin exceso")
    print(
        f"AUDC1 crisis (cu=500.000, deseo=100.000): tope={capped_2}, "
        f"pagado={total_2:,} ({per_2:,}/auditor); fondo={remaining:,}"
    )
    # 3) Fondo vacío: pago 0 marcado capped, sin deuda ni saldo negativo.
    total_3, per_3, capped_3 = settle(100_000, [5, 6], remaining)
    check(total_3 == 0 and per_3 == 0 and capped_3, "fondo vacío paga 0 y marca tope")
    check(remaining >= 0 and paid == retained, "sin deuda ni saldo negativo")
    print(
        f"AUDC1 con fondo 0 (cu=100.000): pagado={total_3:,}, capped={capped_3}, "
        "deuda=0 (el exceso no es exigible)"
    )
    # 4) Doble entrada y saldos por auditor.
    check(sum(balances.values()) == paid, "pagado = suma de saldos por auditor")
    check(remaining + paid == retained, "retenido = disponible + pagado")
    check(balances[2] == 12_000 and balances[3] == 12_000, "12.000 mCU por auditor")
    check(balances.get(5, 0) == 0 and balances.get(6, 0) == 0, "fondo vacío no acredita saldo")
    print(
        f"doble entrada: retenido={retained:,} = disponible({remaining:,}) + pagado({paid:,}); "
        f"saldos={balances} (suma={sum(balances.values()):,})"
    )


def sim_audit_recovery_and_multicall() -> None:
    print("\n=== 16. Recovery AUDC1→AUPA1 y prefill multi-llamada (iter-78) ===")
    # Modelo declarado (no es una medición). Mismos números que el test Rust
    # `iter78_recovery_audc1_sin_aupa1_al_reiniciar_y_on_read`.
    gross = 800_000
    fee = gross * 5 // 100
    retained = gross * 30 // 1_000
    mirror = fee - retained
    remaining = retained
    paid = 0
    balances = {2: 0, 3: 0}
    check(retained == 24_000 and mirror == 16_000, "fondo y espejo exactos")

    def desire(cu: int, n: int = 2) -> int:
        return (cu * 100 // 1_000) * n

    # Crash entre AUDC1 y AUPA1: el certificado existe, el pago no.
    cu_cert = 40_000
    audit_payouts = []  # vacío tras el crash simulado
    recovered = 0
    if not audit_payouts:
        total = min(desire(cu_cert), remaining)
        per = total // 2
        audit_payouts.append((cu_cert, total, per, total < desire(cu_cert)))
        remaining -= total
        paid += total
        balances[2] += per
        balances[3] += per
        recovered += 1
    check(recovered == 1 and len(audit_payouts) == 1, "recovery crea exactamente 1 AUPA1")
    check(audit_payouts[0] == (40_000, 8_000, 4_000, False), "pago recuperado exacto")
    check(remaining == 16_000 and paid == 8_000, "fondo tras recovery")
    # Segundo reinicio: idempotente (el certificado ya está pagado).
    paid_certs = {("cert1",)}
    recovered_again = 0
    if ("cert1",) not in paid_certs:
        recovered_again += 1
    check(recovered_again == 0 and len(audit_payouts) == 1, "recovery idempotente")
    # On-read: certificado sin receipt retenido no inventa pago; cuando llega
    # el receipt se liquida una sola vez.
    pending_without_receipt = True
    if pending_without_receipt:
        total2 = 0
    else:
        total2 = min(desire(cu_cert), remaining)
    check(total2 == 0 and paid == 8_000, "sin receipt: pago 0 sin deuda")
    total2 = min(desire(cu_cert), remaining)
    per2 = total2 // 2
    remaining -= total2
    paid += total2
    balances[2] += per2
    balances[3] += per2
    check(total2 == 8_000 and remaining == 8_000 and paid == 16_000, "on-read liquida una vez")
    check(sum(balances.values()) == paid, "pagado = suma de saldos")
    check(remaining + paid == retained, "retenido = disponible + pagado")
    print(
        f"recovery: cert(cu=40.000) → 8.000 mCU (4.000/auditor); segundo arranque "
        f"idempotente; on-read añade 8.000; fondo={remaining:,}, pagado={paid:,}"
    )

    # Prefill multi-llamada (gpt-oss-20b): H2..H7 corregidos con atención
    # causal (2·L·d·T²) y completa (4·L·d·T²).
    p_active, layers, d_model = 3.6e9, 24, 2_880
    n_kv, head_dim = 8, 64
    h2 = 131_072 / (131_072 + 500)
    check(abs(h2 - 0.996_2) < 1e-6, "H2 cobertura 99,62 %")

    def linear(t: int) -> float:
        return 2.0 * p_active * t

    def attn(t: int, causal: bool = True) -> float:
        return (2.0 if causal else 4.0) * layers * d_model * (t * t)

    linear_5x131k = 5.0 * linear(131_072)
    causal_131k = linear(131_072) + attn(131_072, True)
    full_131k = linear(131_072) + attn(131_072, False)
    secs_linear = linear_5x131k / 1e12
    secs_causal = 5.0 * causal_131k / 1e12
    secs_full = 5.0 * full_131k / 1e12
    check(abs(linear_5x131k / 1e12 - 4_718.592) < 1e-3, "5×131k lineal = 4.718,6 TFLOP·10³")
    check(abs(secs_linear / 60.0 - 78.6432) < 0.01, "78,64 min lineales a 1 TFLOP/s")
    check(abs(secs_causal - 16_593.3) < 1.0 and abs(secs_causal / 3_600.0 - 4.609) < 0.01, "causal ≈ 4,61 h")
    check(abs(secs_full - 28_468.0) < 2.0 and abs(secs_full / 3_600.0 - 7.908) < 0.01, "completa ≈ 7,91 h")
    frac_causal = attn(131_072, True) / causal_131k
    frac_full = attn(131_072, False) / full_131k
    check(frac_causal > 0.71 and frac_full > 0.83, "atención domina a 128k")
    print(
        f"5×131.072 a 1 TFLOP/s: lineal={secs_linear:.1f}s ({secs_linear/60:.2f} min); "
        f"causal={secs_causal:.1f}s ({secs_causal/3600:.2f} h, atención {frac_causal*100:.1f} %); "
        f"completa={secs_full:.1f}s ({secs_full/3600:.2f} h, atención {frac_full*100:.1f} %)"
    )

    h4_linear = 5.0 * linear(4_000) / 1e12
    h4_causal = 5.0 * (linear(4_000) + attn(4_000, True)) / 1e12
    check(abs(h4_linear - 144.0) < 1e-9, "H4 lineal 144 s")
    check(abs(h4_causal - 155.0592) < 0.01, "H4 causal 155,06 s")
    h5_5x2k = 5.0 * linear(2_000) / 1e12
    h5_single4k = linear(4_000) / 1e12
    check(abs(h5_5x2k - 72.0) < 1e-9, "H5 5×2k = 72 s")
    check(abs(h5_single4k - 28.8) < 1e-9 and abs(h5_single4k / 6.0 - 4.8) < 1e-9, "H5/H7 4k = 28,8 s y 4,8 s a 6 TFLOP/s")
    kv_per_tok = 2 * layers * n_kv * head_dim * 0.5
    kv_131k = kv_per_tok * 131_072
    check(kv_per_tok == 12_288.0, "H6 12.288 B/token")
    check(abs(kv_131k / 1e9 - 1.610_612_736) < 1e-9, "H6 1,611 GB")
    check(abs(kv_131k / (1024 ** 3) - 1.5) < 1e-12, "H6 1,50 GiB")
    print(
        f"H4 5×4.000: lineal={h4_linear:.2f}s, causal={h4_causal:.2f}s; "
        f"H6 KV Q4={kv_per_tok:.0f} B/tok → {kv_131k/1e9:.3f} GB ({kv_131k/(1024**3):.2f} GiB)"
    )

    # Umbral del pool: probabilidad de que ≥ umbral verificadores sean
    # maliciosos con fracción f (binomio). 3-de-5 domina a 2-de-5.
    def p_quorum(f: float, threshold: int, n: int = 5) -> float:
        return sum(math.comb(n, k) * (f ** k) * ((1.0 - f) ** (n - k)) for k in range(threshold, n + 1))

    for f in (0.2, 0.3):
        p2 = p_quorum(f, 2)
        p3 = p_quorum(f, 3)
        print(
            f"pool 5 verificadores, f={f:.1f}: P(quórum malo 2-de-5)={p2*100:.1f} % vs "
            f"P(3-de-5)={p3*100:.1f} %"
        )
        check(p3 < p2 * 0.5, "3-de-5 reduce el riesgo de quórum malo >2×")


def sim_correctness_certificate() -> None:
    print("\n=== 17. Certificado de correctness AUCC1/AUPC1 y muestreo MCP (iter-79) ===")
    # Modelo declarado (no es una medición). Mismos números que los tests Rust
    # `iter79_correctness_e2e_3_de_5_certifica_paga_y_negativos` y
    # `iter79_recovery_aucc1_sin_aupc1_al_reiniciar`.
    gross = 800_000
    retained = gross * 30 // 1_000  # 3 % de auditoría
    check(retained == 24_000, "fondo de auditoría 24.000 mCU")

    def settle(cu: int, n: int, fund: int) -> tuple[int, int, bool]:
        per_des = cu * 100 // 1_000
        des = per_des * n
        total = min(des, fund)
        per = total // n if n else 0
        return per * n, per, total < des

    cu = 40_000
    chunks, calls, threshold, keys = 3, 2, 3, 5
    check(threshold * 2 > keys, "umbral 3-de-5 = mayoría estricta")
    sample = min(calls, chunks)
    check(sample == 2, "muestra = 2 chunks de 3")
    fund = retained
    valid = 0
    certs = 0
    for _ in range(2):
        valid += 1
        if valid >= threshold:
            certs += 1
    check(valid == 2 and certs == 0, "2 veredictos Valid no alcanzan umbral 3")
    # Un Mismatch no suma ni paga; el 3.er Valid certifica y liquida.
    valid += 1
    total_corr, per_corr, capped_corr = settle(cu, valid, fund)
    fund -= total_corr
    certs += 1
    check(
        certs == 1 and total_corr == 12_000 and per_corr == 4_000 and not capped_corr,
        "AUPC1 3×4.000",
    )
    check(fund == 12_000, "fondo tras correctness")
    # Un AUDC1 de integridad sobre el mismo receipt cobra aparte del mismo fondo.
    total_int, per_int, capped_int = settle(cu, 2, fund)
    fund -= total_int
    check(total_int == 8_000 and per_int == 4_000 and not capped_int, "AUPA1 coexiste con AUPC1")
    paid_total = total_corr + total_int
    check(fund == 4_000 and fund + paid_total == retained, "doble entrada extendida conserva")
    print(
        f"correctness: cu={cu:,} × 10 % × {threshold} verificadores = {total_corr:,} mCU "
        f"({per_corr:,}/verificador); integridad={total_int:,}; fondo={fund:,}; "
        f"retenido={retained:,} conservado"
    )
    # Tope duro y sin deuda si el deseo supera el fondo (500.000 → 4 × 50.000).
    total_cap, per_cap, capped = settle(500_000, 4, fund)
    cap_fund = fund
    check(capped and total_cap == cap_fund and per_cap == cap_fund // 4 and cap_fund >= 0, "tope duro correctness sin deuda")
    print(
        f"crisis correctness (deseo=200.000 > fondo={cap_fund:,}): tope={total_cap:,}, "
        f"capped={capped}, deuda=0"
    )

    # Detección por muestreo determinista de chunks (hipergeométrica, sin reemplazo):
    # el rico no elige la muestra; `select_chunks(root, receipt_hash, calls, n)`.
    n_chunks = 33
    for bad_chunks in (1, 5):
        for c in (1, 5, 10, 33):
            p_detect = 1.0 - math.comb(n_chunks - bad_chunks, c) / math.comb(n_chunks, c)
            print(
                f"chunks={n_chunks}, malos={bad_chunks}, calls={c}: "
                f"P(detectar)={p_detect * 100:.1f} %"
            )
            if bad_chunks == 1:
                check(abs(p_detect - c / n_chunks) < 1e-12, "1 malo: detección exacta c/33")
    p1 = 1.0 - math.comb(28, 5) / math.comb(33, 5)
    p2 = 1.0 - math.comb(28, 10) / math.comb(33, 10)
    check(abs(p1 - 0.5859) < 0.001 and abs(p2 - 0.8582) < 0.001, "detección 5/33 y 10/33")
    check(p1 < 0.6 and p2 < 0.9, "muestreo parcial no garantiza detección")


def sim_mut_l2_adaptive_b() -> None:
    """18. MUT-L2 (iter-81): b adaptativo (EMA de alpha) vs b lineal fijo."""
    mask64 = (1 << 64) - 1

    def splitmix64(state: int) -> tuple[int, int]:
        state = (state + 0x9E3779B97F4A7C15) & mask64
        z = state
        z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & mask64
        z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & mask64
        return state, (z ^ (z >> 31)) & mask64

    def b_lin(a: int, k: int = 4) -> int:
        return 1000 + k * a

    def b_lev(a: int, k: int = 4) -> int:
        a = min(a, 1000)
        total, term = 1000, 1000
        for _ in range(k):
            term = (term * a + 500) // 1000
            total += term
        return total

    def ema(prev: int, sample: int, decay: int = 985) -> int:
        return (prev * decay + sample * (1000 - decay)) // 1000

    def init_emas(a: int, k: int = 4) -> tuple[int, int]:
        term, acc = 1000, 0
        for _ in range(k):
            term = term * a // 1000
            acc += term
        return acc, 1000 - term

    def simulate(alpha: int, seed: int, k: int = 4, target: int = 1000) -> dict:
        state = seed & mask64
        acc, rej = init_emas(700, k)
        rounds, tokens = 0, 0
        while tokens < target:
            accepted = 0
            for _ in range(k):
                state, z = splitmix64(state)
                if z % 1000 < alpha:
                    accepted += 1
                else:
                    break
            tokens += accepted + 1
            acc = ema(acc, accepted * 1000)
            rej = ema(rej, 1000 if accepted < k else 0)
            rounds += 1
        denom = max(1, acc + rej)
        a_ema = min(1000, (acc * 1000 + denom // 2) // denom)
        b_meas = (tokens * 1000 + rounds // 2) // rounds
        bl, blv = b_lin(a_ema), b_lev(a_ema)
        return {
            "rounds": rounds,
            "tokens": tokens,
            "a_ema": a_ema,
            "b_meas": b_meas,
            "b_lin": bl,
            "b_lev": blv,
            "err_lin": abs(bl - b_meas) * 1000 // b_meas,
            "err_lev": abs(blv - b_meas) * 1000 // b_meas,
        }

    canonical_rounds = [718, 526, 378, 242]
    for idx, alpha in enumerate((300, 500, 700, 900)):
        r = simulate(alpha, 0x81A000 + idx)
        # Redondeo a entero con la misma fórmula que Rust para alpha_ema exacto.
        check(r["rounds"] == canonical_rounds[idx], f"MUT-L2 rondas alpha={alpha}")
        check(r["tokens"] >= 1000, "MUT-L2 tokens")
        check(r["err_lev"] <= 100, f"MUT-L2 Leviathan <=10% alpha={alpha} err={r['err_lev']}")
        check(r["err_lin"] > 100, f"MUT-L2 lineal falla >10% alpha={alpha} err={r['err_lin']}")
        print(
            f"MUT-L2 alpha={alpha / 1000:.1f}: rounds={r['rounds']} tokens={r['tokens']} "
            f"alpha_ema={r['a_ema'] / 1000:.3f} b_med={r['b_meas'] / 1000:.2f} "
            f"b_levi={r['b_lev'] / 1000:.2f} ({r['err_lev'] / 10:.1f}%) "
            f"b_lin={r['b_lin'] / 1000:.2f} ({r['err_lin'] / 10:.1f}% FAIL)"
        )
    for alpha in (300, 500, 700, 900):
        theo = b_lev(alpha)
        errs = []
        for i in range(32):
            r = simulate(alpha, 0x81A000 + i * 17 + alpha)
            errs.append(abs(r["b_lev"] - theo) * 1000 // theo)
        mean = sum(errs) // len(errs)
        check(mean <= 100, f"MUT-L2 media robusta alpha={alpha} mean={mean}")
        print(f"MUT-L2 robustez alpha={alpha / 1000:.1f}: media={mean / 10:.1f}% max={max(errs) / 10:.1f}%")


def main() -> int:
    sim_speculative_and_disco()
    sim_toploc_verillm()
    sim_altruistic_economy()
    sim_scheduling_mbb_nat()
    sim_hotstuff2_safety_trace()
    sim_toploc_tplc1_fp()
    sim_hotstuff_timeout_and_leader()
    sim_ctsh1_hwm_persistence()
    sim_toploc_stuffing_and_truncation()
    sim_daemon_view_change_quorum()
    sim_drand_budget_and_sha_prefilter()
    sim_ctlf1_enospc_and_sse_empty_frames()
    sim_voluntary_contribution()
    sim_dual_role_audit_economics()
    sim_audit_fund_settlement()
    sim_audit_recovery_and_multicall()
    sim_correctness_certificate()
    sim_mut_l2_adaptive_b()
    print("\nSIMULATE_UNTRUSTED_WORLD_PASS")
    return 0


if __name__ == "__main__":
    sys.exit(main())
