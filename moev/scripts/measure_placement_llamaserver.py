#!/usr/bin/env python3
"""Mide TTFT y decode de un llama-server real (iter-81, validación de PLAN1).

Uso:
  python scripts/measure_placement_llamaserver.py --url http://127.0.0.1:18099
  python scripts/measure_placement_llamaserver.py --url http://127.0.0.1:18099 --long-repeats 200

El servidor debe estar ya cargado con los argumentos que emitió
`moev placement` (p. ej. `-ngl 99 -ncmoe 20 --moe-cache-mib 128 ...`). El
script no arranca el servidor: solo mide. Imprime una línea por caso con
`prompt_n`, `prompt_ms`, `prompt_per_second`, `predicted_n`, `predicted_ms`,
`predicted_per_second` y `wall_s`, más el estado de `/props`.
"""

import argparse
import json
import sys
import time
import urllib.error
import urllib.request

SHORT_PROMPT = "Explica en una frase por qué el cielo es azul."
LONG_UNIT = "La atención dispersa reparte el contexto entre varios nodos. "


def post_json(url, payload, timeout):
    data = json.dumps(payload).encode("utf-8")
    req = urllib.request.Request(
        url, data=data, headers={"Content-Type": "application/json"}, method="POST"
    )
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        return json.loads(resp.read().decode("utf-8"))


def get_json(url, timeout):
    with urllib.request.urlopen(url, timeout=timeout) as resp:
        return json.loads(resp.read().decode("utf-8"))


def run_case(base_url, label, prompt, n_predict, timeout):
    body = {
        "prompt": prompt,
        "n_predict": n_predict,
        "temperature": 0.0,
        "seed": 42,
        "cache_prompt": False,
        "stream": False,
    }
    t0 = time.time()
    resp = post_json(base_url + "/completion", body, timeout)
    wall = time.time() - t0
    tm = resp.get("timings", {})
    prompt_n = tm.get("prompt_n", 0)
    prompt_ms = tm.get("prompt_ms", 0.0)
    prompt_tps = tm.get("prompt_per_second", 0.0)
    pred_n = tm.get("predicted_n", 0)
    pred_ms = tm.get("predicted_ms", 0.0)
    pred_tps = tm.get("predicted_per_second", 0.0)
    print(
        f"CASE={label} prompt_n={prompt_n} prompt_ms={prompt_ms:.1f} "
        f"prompt_per_second={prompt_tps:.1f} predicted_n={pred_n} "
        f"predicted_ms={pred_ms:.1f} predicted_per_second={pred_tps:.2f} "
        f"wall_s={wall:.2f}",
        flush=True,
    )
    return {
        "label": label,
        "prompt_n": prompt_n,
        "prompt_ms": prompt_ms,
        "prompt_per_second": prompt_tps,
        "predicted_n": pred_n,
        "predicted_ms": pred_ms,
        "predicted_per_second": pred_tps,
        "wall_s": wall,
    }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--url", default="http://127.0.0.1:18099")
    ap.add_argument("--n-predict", type=int, default=64)
    ap.add_argument("--long-repeats", type=int, default=160)
    ap.add_argument("--timeout", type=float, default=600.0)
    args = ap.parse_args()
    base = args.url.rstrip("/")
    try:
        props = get_json(base + "/props", 10)
    except (urllib.error.URLError, TimeoutError) as exc:
        print(f"ERROR props: {exc}")
        return 2
    model_path = props.get("model_path", "?")
    n_ctx = props.get("default_generation_settings", {}).get("n_ctx", "?")
    print(f"SERVER model_path={model_path} n_ctx={n_ctx}")
    run_case(base, "short", SHORT_PROMPT, args.n_predict, args.timeout)
    long_prompt = LONG_UNIT * args.long_repeats
    run_case(base, "long_prefill", long_prompt, 16, args.timeout)
    return 0


if __name__ == "__main__":
    sys.exit(main())
