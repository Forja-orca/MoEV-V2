#!/usr/bin/env python3
"""soak_cluster.py — harness real de prueba de resistencia (soak) multi-proceso para MoEV.

Ejecuta un ciclo continuo contra un gateway MoEV real (ya levantado o lanzado
por el propio script contra `llama-server --rpc` + 2 `ggml-rpc-server`),
midiendo cada iteración:
  - Código HTTP, latencia cliente (ms) y p50/p95/p99.
  - Validez de la firma Ed25519 / presencia de `receipt_id` y `GET /v1/receipts/{id}`.
  - Saldo monotónico no creciente de cuota y tamaño del ledger `.moevlog`.
  - Memoria privada (PM_MB), Working Set (WS_MB) y CPU acumulada de los procesos.
  - Ausencia de fugas `sk-moev-` en el log de checkpoints JSONL.

Uso corto (p. ej. 120 s de verificación real):
  python scripts/soak_cluster.py --gateway-url http://127.0.0.1:8087 \
      --api-key-env MOEV_GATEWAY_KEY --model olmoe-7b --duration-seconds 120 \
      --checkpoint evidence/iter47-soak-short-real.jsonl

Uso completo 24 h (producción):
  python scripts/soak_cluster.py --gateway-url http://127.0.0.1:8087 \
      --api-key-env MOEV_GATEWAY_KEY --model olmoe-7b --duration-hours 24 \
      --checkpoint soak-24h.jsonl
"""
from __future__ import annotations

import argparse
import json
import os
import pathlib
import statistics
import subprocess
import sys
import time
import urllib.error
import urllib.request


def percentile(values: list[float], pct: float) -> float:
    if not values:
        return 0.0
    s = sorted(values)
    idx = min(len(s) - 1, max(0, int(round((pct / 100.0) * (len(s) - 1)))))
    return round(s[idx], 2)


def sample_process_stats(filter_substr: str) -> list[dict]:
    if sys.platform == "win32":
        # iter-55a: pasar `filter_substr` por variable de entorno en lugar de
        # interpolarlo en `-Command` (elimina inyección en PowerShell).
        env = os.environ.copy()
        env["MOEV_PROC_FILTER"] = filter_substr
        cmd = [
            "powershell.exe",
            "-NoProfile",
            "-Command",
            (
                "$f = $env:MOEV_PROC_FILTER; "
                "Get-Process ggml-rpc-server,llama-server,moev-gateway -ErrorAction SilentlyContinue "
                "| Where-Object { $_.Path -like ('*' + $f + '*') -or $_.ProcessName -eq 'moev-gateway' } "
                "| Select-Object Id,ProcessName,"
                "@{N='pm_mb';E={[math]::Round($_.PrivateMemorySize64/1MB,1)}},"
                "@{N='ws_mb';E={[math]::Round($_.WorkingSet64/1MB,1)}},"
                "@{N='cpu_s';E={[math]::Round($_.CPU,2)}} "
                "| ConvertTo-Json -Compress"
            ),
        ]
        try:
            out = subprocess.check_output(cmd, text=True, timeout=10, env=env).strip()
            if not out:
                return []
            data = json.loads(out)
            return data if isinstance(data, list) else [data]
        except Exception:
            return []
    proc_root = pathlib.Path("/proc")
    if not proc_root.exists():
        return []
    results: list[dict] = []
    for entry in proc_root.iterdir():
        if not entry.name.isdigit():
            continue
        try:
            cmdline = (entry / "cmdline").read_text(encoding="utf-8", errors="replace").replace("\x00", " ")
            if not any(n in cmdline for n in ("ggml-rpc-server", "llama-server", "moev-gateway")):
                continue
            if "moev-gateway" not in cmdline and filter_substr not in cmdline:
                continue
            status_txt = (entry / "status").read_text(encoding="utf-8", errors="replace")
            rss_kb = 0
            hwm_kb = 0
            name = "proc"
            for line in status_txt.splitlines():
                if line.startswith("Name:"):
                    name = line.split(":", 1)[1].strip()
                elif line.startswith("VmRSS:"):
                    rss_kb = int(line.split()[1])
                elif line.startswith("VmHWM:"):
                    hwm_kb = int(line.split()[1])
            results.append(
                {
                    "Id": int(entry.name),
                    "ProcessName": name,
                    "pm_mb": round(hwm_kb / 1024.0, 1),
                    "ws_mb": round(rss_kb / 1024.0, 1),
                    "cpu_s": None,
                }
            )
        except Exception:
            continue
    return results


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        raise urllib.error.HTTPError(req.full_url, code, "redirects disabled (FE-03)", headers, fp)


_OPENER = urllib.request.build_opener(_NoRedirect)


def _check_http_url(url: str) -> None:
    import ipaddress
    import urllib.parse

    parsed = urllib.parse.urlparse(url)
    if parsed.scheme not in ("http", "https") or not parsed.hostname:
        raise ValueError(f"URL rechazada (solo http/https con host): {url!r}")
    host = parsed.hostname.strip("[]")
    try:
        ip = ipaddress.ip_address(host)
    except ValueError:
        return
    if isinstance(ip, ipaddress.IPv6Address):
        if ip.ipv4_mapped is not None:
            ip = ip.ipv4_mapped
        elif ip == ipaddress.ip_address("fd00:ec2::254") or ip in ipaddress.ip_network("fe80::/10"):
            raise ValueError(f"URL rechazada (IMDS/link-local IPv6): {host!r}")
        elif ip.packed[:12] == b"\x00" * 12 and not ip.is_unspecified and not ip.is_loopback:
            ip = ipaddress.IPv4Address(ip.packed[12:])
    if ip.is_unspecified or ip.is_multicast:
        raise ValueError(f"URL rechazada (unspecified/multicast): {host!r}")
    if isinstance(ip, ipaddress.IPv4Address):
        if ip in ipaddress.ip_network("169.254.0.0/16") or ip == ipaddress.ip_address("100.100.100.200"):
            raise ValueError(f"URL rechazada (IMDS cloud): {host!r}")


def _is_lower_hex(val: object, exact_len: int) -> bool:
    return (
        isinstance(val, str)
        and len(val) == exact_len
        and all(ch in "0123456789abcdef" for ch in val)
    )


def verify_receipt_honest(
    rbody: dict, rid: str, expected_pubkey_hex: str | None = None
) -> tuple[bool, bool, str]:
    """Valida estructura del receipt, exige `expected_pubkey_hex` fijada desde
    `/health` (`FE-03`, fail-closed) y verifica firma Ed25519 (fail-closed si
    falta `cryptography` o la firma no valida)."""
    if not _is_lower_hex(expected_pubkey_hex, 64):
        return False, False, "missing-expected-pubkey"
    structural = (
        rbody.get("receipt_id") == rid
        and _is_lower_hex(rbody.get("sig_hex"), 128)
        and _is_lower_hex(rbody.get("pubkey_hex"), 64)
        and rbody.get("pubkey_hex") == expected_pubkey_hex
    )
    if not structural:
        return False, False, "invalid"
    try:
        import struct
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
    except ImportError:
        return False, False, "missing-cryptography"
    try:
        msg = bytearray(b"MOEV-GW-RECEIPT-1")
        for field in ("receipt_id", "model", "prompt_hash_hex", "completion_merkle_root_hex"):
            raw = str(rbody[field]).encode("utf-8")
            msg.extend(struct.pack("<I", len(raw)))
            msg.extend(raw)
        for field in ("token_count", "cu_used_milli", "ts_secs"):
            msg.extend(struct.pack("<Q", int(rbody[field])))
        pk = Ed25519PublicKey.from_public_bytes(bytes.fromhex(rbody["pubkey_hex"]))
        pk.verify(bytes.fromhex(rbody["sig_hex"]), bytes(msg))
        return True, True, "ed25519"
    except Exception:
        return False, False, "ed25519-failed"


def post_json(url: str, key: str, payload: dict, timeout: float = 120.0) -> tuple[int, dict, float]:
    _check_http_url(url)
    data = json.dumps(payload).encode("utf-8")
    req = urllib.request.Request(
        url,
        data=data,
        headers={
            "Authorization": f"Bearer {key}",
            "Content-Type": "application/json",
        },
        method="POST",
    )
    t0 = time.perf_counter()
    try:
        with _OPENER.open(req, timeout=timeout) as resp:
            body = json.loads(resp.read().decode("utf-8", errors="replace"))
            return resp.status, body, (time.perf_counter() - t0) * 1000.0
    except urllib.error.HTTPError as e:
        snippet = ""
        try:
            snippet = e.read(512).decode("utf-8", errors="replace")
        except Exception:
            pass
        return e.code, {"error": e.reason, "body": snippet}, (time.perf_counter() - t0) * 1000.0
    except (urllib.error.URLError, TimeoutError, ConnectionError, json.JSONDecodeError, OSError) as e:
        return 0, {"error": str(e)}, (time.perf_counter() - t0) * 1000.0


def get_json(url: str, key: str | None = None, timeout: float = 15.0) -> tuple[int, dict]:
    _check_http_url(url)
    headers = {"Authorization": f"Bearer {key}"} if key else {}
    req = urllib.request.Request(url, headers=headers, method="GET")
    try:
        with _OPENER.open(req, timeout=timeout) as resp:
            return resp.status, json.loads(resp.read().decode("utf-8", errors="replace"))
    except urllib.error.HTTPError as e:
        return e.code, {"error": e.reason}
    except (urllib.error.URLError, TimeoutError, ConnectionError, json.JSONDecodeError, OSError) as e:
        return 0, {"error": str(e)}


def main() -> int:
    ap = argparse.ArgumentParser(description="Harness de soak multi-proceso MoEV (120s..24h)")
    ap.add_argument("--gateway-url", default="http://127.0.0.1:8087")
    ap.add_argument("--api-key-env", default="MOEV_GATEWAY_KEY")
    ap.add_argument("--model", default="olmoe-7b")
    ap.add_argument("--duration-seconds", type=float, default=None)
    ap.add_argument("--duration-hours", type=float, default=None)
    ap.add_argument("--interval-seconds", type=float, default=2.0)
    ap.add_argument("--max-tokens", type=int, default=24)
    ap.add_argument("--ledger-path", default=None)
    ap.add_argument("--process-filter", default="build-rpc")
    ap.add_argument("--resume", action="store_true", help="Reanudar anexando al checkpoint JSONL existente")
    ap.add_argument("--checkpoint", required=True, help="Fichero JSONL de salida (LF, sin secretos)")
    args = ap.parse_args()

    key = os.environ.get(args.api_key_env, "")
    if not key:
        print(f"ERROR: variable de entorno {args.api_key_env} vacía.", file=sys.stderr)
        return 2

    if args.duration_seconds is not None:
        duration_s = args.duration_seconds
    elif args.duration_hours is not None:
        duration_s = args.duration_hours * 3600.0
    else:
        duration_s = 120.0

    base = args.gateway_url.rstrip("/")
    hc, health = get_json(f"{base}/health")
    if hc != 200 or not _is_lower_hex(health.get("receipt_pubkey"), 64):
        print(f"ERROR: /health devolvió {hc} o carece de receipt_pubkey válida", file=sys.stderr)
        return 1

    ckpt = pathlib.Path(args.checkpoint)
    ckpt.parent.mkdir(parents=True, exist_ok=True)
    latencies: list[float] = []
    ok_count = 0
    err_count = 0
    rcpt_ok = 0
    prev_saldo: int | None = None
    saldo_monotonic = True
    start = time.monotonic()
    deadline = start + duration_s
    step = 0

    open_mode = "a" if (args.resume and ckpt.exists()) else "w"
    with ckpt.open(open_mode, encoding="utf-8", newline="\n") as out:
        out.write(
            json.dumps(
                {
                    "event": "resume" if open_mode == "a" else "start",
                    "ts_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
                    "model": args.model,
                    "target_duration_s": duration_s,
                    "gateway_version": health.get("version"),
                    "receipt_pubkey": health.get("receipt_pubkey"),
                    "procs_initial": sample_process_stats(args.process_filter),
                }
            )
            + "\n"
        )
        out.flush()

        prompts = [
            "Define Mixture-of-Experts in one short phrase.",
            "Name the three primary colors briefly.",
            "What is 7 plus 5? Just the number.",
            "Why is open-source AI useful for schools? One short line.",
        ]

        while time.monotonic() < deadline:
            step += 1
            prompt = prompts[(step - 1) % len(prompts)]
            status, body, ms = post_json(
                f"{base}/v1/chat/completions",
                key,
                {
                    "model": args.model,
                    "messages": [{"role": "user", "content": prompt}],
                    "max_tokens": args.max_tokens,
                    "temperature": 0.0,
                },
            )
            latencies.append(ms)
            rid = body.get("receipt_id") if isinstance(body, dict) else None
            rcpt_verified = False
            rcpt_sig_verified = False
            sig_mode = "none"
            saldo = body.get("usage", {}).get("saldo_milli") if isinstance(body, dict) else None
            if status == 200:
                ok_count += 1
                if isinstance(saldo, int) and not isinstance(saldo, bool):
                    if prev_saldo is not None and saldo > prev_saldo:
                        saldo_monotonic = False
                    prev_saldo = saldo
                if rid:
                    rs, rbody = get_json(f"{base}/v1/receipts/{rid}", key=key)
                    if rs == 200 and isinstance(rbody, dict):
                        ok_s, ok_sig, sig_mode = verify_receipt_honest(
                            rbody, rid, expected_pubkey_hex=health.get("receipt_pubkey")
                        )
                        if ok_s and ok_sig:
                            rcpt_ok += 1
                            rcpt_verified = True
                            rcpt_sig_verified = True
                        else:
                            err_count += 1
                    else:
                        err_count += 1
                else:
                    err_count += 1
            else:
                err_count += 1

            ledger_b = (
                pathlib.Path(args.ledger_path).stat().st_size
                if args.ledger_path and pathlib.Path(args.ledger_path).exists()
                else None
            )
            row = {
                "event": "iter",
                "iter": step,
                "elapsed_s": round(time.monotonic() - start, 2),
                "http": status,
                "latency_ms": round(ms, 2),
                "receipt_id": rid,
                "receipt_ok": rcpt_verified,
                "receipt_sig_verified": rcpt_sig_verified,
                "sig_check_mode": sig_mode,
                "saldo_milli": saldo,
                "ledger_bytes": ledger_b,
            }
            if step == 1 or step % 5 == 0:
                row["procs"] = sample_process_stats(args.process_filter)
            out.write(json.dumps(row) + "\n")
            out.flush()
            if time.monotonic() + args.interval_seconds < deadline:
                time.sleep(args.interval_seconds)

        elapsed_total = time.monotonic() - start
        summary = {
            "event": "summary",
            "ts_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
            "elapsed_s": round(elapsed_total, 2),
            "target_duration_s": duration_s,
            "full_24h_completed": elapsed_total >= 24 * 3600.0,
            "requests": step,
            "ok": ok_count,
            "errors": err_count,
            "receipts_verified": rcpt_ok,
            "saldo_monotonic_non_increasing": saldo_monotonic,
            "latency_p50_ms": percentile(latencies, 50),
            "latency_p95_ms": percentile(latencies, 95),
            "latency_p99_ms": percentile(latencies, 99),
            "latency_mean_ms": round(statistics.mean(latencies), 2) if latencies else 0.0,
            "procs_final": sample_process_stats(args.process_filter),
        }
        out.write(json.dumps(summary) + "\n")
        out.flush()

    raw = ckpt.read_bytes()
    assert b"sk-moev-" not in raw, "Fuga de API key en checkpoint de soak"
    assert b"\r" not in raw, "CR detectado en checkpoint de soak"
    print(json.dumps(summary, indent=2))
    return 0 if (err_count == 0 and saldo_monotonic and ok_count > 0 and rcpt_ok == ok_count) else 1


if __name__ == "__main__":
    sys.exit(main())
