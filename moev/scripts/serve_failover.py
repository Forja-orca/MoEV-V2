#!/usr/bin/env python3
"""Keep llama-server up when an RPC worker dies.

llama.cpp aborts the whole process if a remote RPC worker disappears. This
supervisor restarts it with the workers that still answer, or locally when none
do. Requests in flight are lost; workers that come back are used again only
after the next restart.

    python3 serve_failover.py --llama-server ./llama-server \
        --workers 127.0.0.1:15001 -- -m model.gguf --host 127.0.0.1 --port 8080
"""
from __future__ import annotations

import argparse
import collections
import os
import signal
import socket
import subprocess
import sys
import time

# These fix the device list, so the restart would fail once a node is gone.
FORBIDDEN = ("--rpc", "-ts", "--tensor-split", "-dev", "--device", "-ot", "--override-tensor")
FORBIDDEN_ENV = ("LLAMA_ARG_RPC", "LLAMA_ARG_TENSOR_SPLIT", "LLAMA_ARG_DEVICE", "LLAMA_ARG_OVERRIDE_TENSOR")


def alive(endpoint: str, wait: float = 1.0) -> bool:
    """A live ggml-rpc server waits for the client to speak. A closed port
    refuses, and an SSH tunnel with no destination accepts and then closes."""
    host, port = endpoint.rsplit(":", 1)
    try:
        with socket.create_connection((host.strip("[]"), int(port)), timeout=wait) as s:
            s.settimeout(wait)
            try:
                return s.recv(1) != b""
            except socket.timeout:  # not TimeoutError before Python 3.10
                return True
    except OSError:
        return False


def clean_env(env: dict[str, str]) -> dict[str, str]:
    return {k: v for k, v in env.items() if k not in FORBIDDEN_ENV}


def build_cmd(server: str, extra: list[str], workers: list[str]) -> list[str]:
    # llama.cpp treats --tensor_split the same as --tensor-split
    bad = [a for a in extra if a.split("=", 1)[0].replace("_", "-") in FORBIDDEN]
    if bad:
        raise ValueError(f"{', '.join(bad)}: workers go in --workers; splits are automatic")
    return [server, *extra, *(["--rpc", ",".join(workers)] if workers else [])]


class RestartBudget:
    """At most `limit` starts per `window` seconds, so a broken setup stops."""

    def __init__(self, limit: int = 5, window: float = 600.0) -> None:
        self.limit, self.window = limit, window
        self._starts: collections.deque[float] = collections.deque()

    def allow(self, now: float) -> bool:
        while self._starts and now - self._starts[0] > self.window:
            self._starts.popleft()
        if len(self._starts) >= self.limit:
            return False
        self._starts.append(now)
        return True

    def last(self) -> bool:
        return len(self._starts) >= self.limit


def log(msg: str) -> None:
    print(f"[serve_failover] {msg}", file=sys.stderr, flush=True)


def _stop(signum: int, frame: object) -> None:
    raise KeyboardInterrupt  # so SIGTERM also stops the child


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--llama-server", required=True)
    ap.add_argument("--workers", default="", help="comma-separated host:port")
    ap.add_argument("extra", nargs=argparse.REMAINDER, help="-- followed by llama-server flags")
    args = ap.parse_args(argv)
    extra = args.extra[1:] if args.extra[:1] == ["--"] else args.extra
    wanted = [w.strip() for w in args.workers.split(",") if w.strip()]
    build_cmd(args.llama_server, extra, [])  # fail early on forbidden flags
    budget = RestartBudget()
    signal.signal(signal.SIGTERM, _stop)
    if hasattr(signal, "SIGHUP"):
        signal.signal(signal.SIGHUP, _stop)
    proc = None
    try:
        while budget.allow(time.monotonic()):
            # the last allowed attempt runs local, in case a worker is the cause
            live = [] if budget.last() else [w for w in wanted if alive(w)]
            log(f"starting with {len(live)}/{len(wanted)} workers: {','.join(live) or 'local only'}")
            proc = subprocess.Popen(build_cmd(args.llama_server, extra, live), env=clean_env(dict(os.environ)))
            code = proc.wait()
            if code == 0:
                return 0
            log(f"llama-server exited with code {code}; restarting")
            time.sleep(2)
        log("too many restarts; giving up")
        return 1
    except KeyboardInterrupt:
        return 130
    finally:
        if proc and proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(timeout=15)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()


if __name__ == "__main__":
    sys.exit(main())
