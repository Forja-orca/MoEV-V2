# Closing tests, 2026-12-29

Raw figures behind the root README. Code under test: `main` at `ca72188` (gateway built from source), llama.cpp `ba3c05f71` (build 11671) on both ends; CUDA build on the PC, CPU `ggml-rpc-server` on the laptop.

Hardware: PC with 2x Xeon E5 v4, one RTX 3060 12 GB used; laptop i5-5200U, 16 GB, running an unrelated virtual machine during the tests. Link: direct 100 Mb cable, ~8 ms mean ping, SSH tunnel. Flags: `-c 4096 -np 1 -t 8 --split-mode layer`; small share adds `-ts 1,5`. 342 prompt tokens, 128 generated, temperature 0, three runs.

| Run | prompt tokens/s | generation tokens/s | load s |
| --- | --- | --- | --- |
| GPU alone | 345.8 / 799.5 / 807.4 | 49.71 / 52.42 / 50.92 | 28.8 |
| small share (CUDA 8791 MiB, RPC 2159 MiB) | - | 14.18 / 13.06 / 14.40 and 14.26 / 14.12 / 14.30 | 41.8, 31.3 |
| small share, one outlier | 17.2 / 19.5 / 21.5 | 1.68 / 2.62 / 2.53 | 31.2 |
| automatic (CUDA 4473 MiB, RPC 6477 MiB) | 9.4 / 10.5 / 10.6 | 4.88 / 5.53 / 5.63 | 55.2 (618.5 first time) |

Chat check in every setup: `17*23` -> `391`.

Gateway chain (small share): no key 401; wrong key 401; three keyed requests and one stream 200; worker killed 6 s into a long request -> 502, `llama-server` exited, gateway alive; a flipped byte in the session log -> `raiz Merkle invalida en registro MOEVLOG2`, exit 1.

`serve_failover.py`: start with the worker 55.4 s; `kill -9` the worker; the worker was idle; the next request fails; healthy again and answering 36.3 s later with `0/1 workers: local only`.

Frozen worker (`kill -STOP`): no answer after 150 s, `/health` ok, supervisor did nothing. `/slots` answered in 0.02 s while frozen and its counters stayed at zero both healthy (first seconds) and frozen. The supervisor run with the final code recovered in 35.7 s after `kill -9`.

Raw figures: [raw.json](raw.json).

Release `v0.1.0-alpha` on Ubuntu 26.04 without Rust: `sha256sum` OK, `--init`, start, `/health` ok, audit without key 401, `selftest` OK.

Wi-Fi not tested: the laptop firewall does not accept the PC there.
