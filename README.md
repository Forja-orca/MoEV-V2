**English** · [Español](moev/README.es.md)

# MoEV — distributed MoE inference on the hardware people already have

![MoEV — ordinary and reused computers joined by light into an open, verifiable Mixture-of-Experts network](moev/docs/moev-hero.png)

> **This project is not maintained.** No support, no roadmap, no fixes. It is Apache-2.0: fork it, change it, take it wherever you want. It is **alpha** research software, not a product.

## What it is meant to be (the goal, not the current state)

1. **Share MoE models across modest, second-hand machines over the network**, so that everyone who contributes what they can gets a minimum useful inference — for example, a few children with old phones. Who gives more receives more; everyone who gives receives something. The target we would like to reach is at least 10 tokens/s for each.
2. **A free, worldwide verification network born out of distrust**: able to certify the work done for many organisations using AI, resisting abuse, and paying contributors back with faster, larger and more precise inference.

Neither goal is reached. This page says how far the code got.

## Measured on 2026-12-29

One Windows PC with one RTX 3060 (12 GB) and one old Ubuntu laptop (i5-5200U, CPU only), joined by 100 Mb cable through an encrypted SSH tunnel. Model: `gpt-oss-20b` (MXFP4, ~12 GB). Engine: llama.cpp `ba3c05f71`. Details: [RESULTS.md](moev/evidence/cierre-2026-12-29/RESULTS.md).

| Setup | Weights on the laptop | Generation, tokens/s |
| --- | --- | --- |
| GPU alone | none | 50.9 – 52.4 |
| Split, small share | 2.2 GB | 13.1 – 14.4 |
| Split, automatic | 6.5 GB | 4.9 – 5.6 |

**Splitting made it slower, 3.5 to 11 times.** It lets you run something that does not fit on one machine; it does not make anything faster. One earlier series of three runs of the small share gave only 1.7 – 2.6 tokens/s and we could not explain it. The small share was set by hand with `-ts 1,5` on `llama-server` directly; `serve_failover.py` does not accept that flag.

First load with the 6.5 GB share took **10 minutes** (the weights travel over the network). With the worker cache already filled it took under a minute.

| What happened when… | Result |
| --- | --- |
| a request had no key or a wrong key | rejected (401) |
| a request had the key | correct answer, signed receipt, streaming works |
| the session log was modified on purpose | **detected**; the gateway refuses to start |
| the remote machine died during a request | `llama-server` **aborts**; the gateway stays up and answers 502 |
| the worker **process** was killed between requests, with `serve_failover.py` | the next request fails; service returns **in 36 s**, without that machine |
| the worker **froze** (process stopped, as when a machine hangs) | **the request hangs** for as long as you wait; `/health` still says ok; `serve_failover.py` does **not** notice |

## What does not work, or was never tried

- **A hung or unplugged worker is not detected.** Recovery only happens when `llama-server` exits. Put a timeout on your requests. We tried `/health`, `/slots` response time and its counters; none told slow from hung in our runs. Power loss and a pulled cable were not tried.
- **No 10 tokens/s guarantee.** The design budget in [MATH_ONPATH.md](moev/docs/MATH_ONPATH.md) is 500 ms per token, that is 2 tokens/s. Every extra machine in the chain adds a network round trip to each step.
- **Not "100 % secure".** MoEV signs what the gateway saw and detects changes to its log. It does not prove that inputs or outputs are safe.
- **No privacy from the machine doing the work.** Whoever computes your layers can see your text.
- **Remote workers are not attested.** In these runs the receipt is signed by the gateway only; the gateway did not know the second machine existed.
- **`ggml-rpc` has no password and no encryption.** Never expose it to a network you do not fully control. Use an SSH tunnel or a VPN.
- **Never tried:** more than two physical machines, phones as compute nodes, the internet, Wi-Fi, a 24 h run, an independent security audit, verification of the release signatures with `cosign` in these tests.

## Try it

The gateway, from the published release: [QUICKSTART.md](QUICKSTART.md). On a clean Ubuntu we downloaded `v0.1.0-alpha`, checked the SHA-256, initialised, started it and ran `selftest` successfully.

Two machines:

```bash
# On the second machine (llama.cpp built with -DGGML_RPC=ON), listening only on itself:
ggml-rpc-server -H 127.0.0.1 -p 50052 -c

# On the first machine, same llama.cpp commit:
ssh -N -L 15001:127.0.0.1:50052 user@second-machine &
python3 moev/scripts/serve_failover.py --llama-server ./llama-server \
    --workers 127.0.0.1:15001 -- -m model.gguf --host 127.0.0.1 --port 8080

# Then point moev-gateway at http://127.0.0.1:8080 (for gpt-oss set chat_output = "harmony").
```

`serve_failover.py` is on `main`, not in the `v0.1.0-alpha` release. A machine that comes back is used again only after the next restart.

## If you continue it

The open problems, roughly in order: get a useful speed with several slow machines; make each remote worker sign its own work; hide the text from the worker; give `ggml-rpc` authentication; run phones as workers; test across the real internet.

What is already there to build on: an 11-crate Rust workspace with gateway, keys, signed receipts, a tamper-evident log, consensus, transport, discovery and credit accounting. Much of it is checked only by unit tests and simulations. See the [previous README](https://github.com/Forja-orca/MoEV-V2/blob/ca72188/README.md) with every historical claim and its evidence.

## License

[LICENSE](LICENSE) (Apache-2.0). Take it and help someone with it.
