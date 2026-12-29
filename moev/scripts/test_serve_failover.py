"""Pruebas del supervisor: stdlib, sin GPU ni modelo."""
import socket
import sys
import threading
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import serve_failover as sf


def fake_worker(close_at_once):
    """Servidor TCP local: vivo (espera al cliente) o muerto tras aceptar (túnel sin destino)."""
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    s.listen(4)
    held = []

    def loop():
        while True:
            try:
                c, _ = s.accept()
            except OSError:
                return
            c.close() if close_at_once else held.append(c)

    threading.Thread(target=loop, daemon=True).start()
    return s, f"127.0.0.1:{s.getsockname()[1]}"


class Probe(unittest.TestCase):
    def test_live_worker(self):
        s, ep = fake_worker(False)
        self.addCleanup(s.close)
        self.assertTrue(sf.alive(ep, wait=0.3))

    def test_tunnel_that_accepts_and_closes_is_dead(self):
        s, ep = fake_worker(True)
        self.addCleanup(s.close)
        self.assertFalse(sf.alive(ep, wait=1.0))

    def test_refused_is_dead(self):
        s = socket.socket()
        s.bind(("127.0.0.1", 0))
        port = s.getsockname()[1]
        s.close()
        self.assertFalse(sf.alive(f"127.0.0.1:{port}", wait=0.3))


class Command(unittest.TestCase):
    def test_with_workers(self):
        self.assertEqual(sf.build_cmd("srv", ["-m", "x"], ["a:1", "b:2"]), ["srv", "-m", "x", "--rpc", "a:1,b:2"])

    def test_without_workers_has_no_rpc_flag(self):
        self.assertEqual(sf.build_cmd("srv", ["-m", "x"], []), ["srv", "-m", "x"])

    def test_rejects_flags_that_break_after_a_node_is_lost(self):
        for flag in ("--rpc", "--rpc=a:1", "-ts", "--tensor-split", "--tensor_split", "-dev", "--device", "-ot"):
            with self.assertRaises(ValueError):
                sf.build_cmd("srv", [flag, "1"], [])


class Env(unittest.TestCase):
    def test_device_variables_are_not_inherited(self):
        env = sf.clean_env({"PATH": "p", "LLAMA_ARG_RPC": "a:1", "LLAMA_ARG_TENSOR_SPLIT": "1", "LLAMA_ARG_DEVICE": "x"})
        self.assertEqual(env, {"PATH": "p"})


class Budget(unittest.TestCase):
    def test_knows_the_last_attempt(self):
        b = sf.RestartBudget(limit=2, window=60)
        b.allow(0)
        self.assertFalse(b.last())
        b.allow(1)
        self.assertTrue(b.last())

    def test_stops_a_crash_loop(self):
        b = sf.RestartBudget(limit=3, window=60)
        self.assertEqual([b.allow(t) for t in (0, 1, 2, 3)], [True, True, True, False])

    def test_old_restarts_expire(self):
        b = sf.RestartBudget(limit=1, window=60)
        self.assertTrue(b.allow(0))
        self.assertTrue(b.allow(61))


if __name__ == "__main__":
    unittest.main()
