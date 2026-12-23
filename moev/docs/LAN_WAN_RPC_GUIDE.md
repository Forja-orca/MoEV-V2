# Guía LAN / WAN segura para `llama.cpp` `GGML_RPC=ON` en MoEV

Esta guía recoge las prácticas verificadas para unir 2 o más máquinas físicas
distintas (LAN privada, WireGuard, Tailscale o túnel SSH) usando `ggml-rpc-server`
y `llama-server --rpc` detrás de `moev-gateway`, **sin exponer nunca el puerto
RPC sin cifrar ni autenticar a Internet**.

## 1. Reglas de oro (por qué importa cada ajuste)

1. **`ggml-rpc` no autentica ni cifra**:
   - **Nunca** arranques `ggml-rpc-server` en `0.0.0.0` ni en una IP pública.
   - Usa `scripts/join-rpc-worker.sh` (Linux/macOS) o `scripts/join-rpc-worker.ps1`
     (Windows), ambos *fail-closed*: rechazan `0.0.0.0` e IPs públicas salvo
     flag explícito.
   - En el firewall del worker, permite el puerto TCP `50052` **solo** desde la
     IP privada/VPN del coordinador.
   - `moev-gateway` es el único servicio orientado al cliente (con auth Bearer y
     cuota `session-log`).
2. **Siempre `--split-mode layer` (nunca `tensor` en LAN/WAN)**:
   - `layer` mueve los pesos una vez al cargar y luego solo envía la activación
     oculta entre splits por token (~`8–16 KB` por salto).
   - `tensor` introduce 2 barreras de sincronización **por capa y por token**,
     colapsando con cualquier RTT ≥ 1 ms (ver `scripts/simulate_rpc_network.py`).
3. **Presupuesto de latencia (regla empírica)**:
   - `< 5 ms` (LAN 1 Gbps / 100 Mbps): sobrecoste mínimo.
   - `5–30 ms` (WireGuard / Tailscale directo P2P): usable con `layer` split.
   - `> 50 ms` (WAN lejana o relay DERP): degradación severa; evitar relays
     (`tailscale status` debe mostrar conexión **direct**, no DERP).
4. **Caché local y KV cuantizada**:
   - Activa `--cache-dir <DIR>` (`LLAMA_CACHE` + `-c`) en cada worker para no
     re-transferir gigabytes en cada reinicio.
   - Usa `-ctk q8_0 -ctv q8_0` (o `q4_0` en nodos muy cortos de RAM).
   - Si el host coordinador es más potente que los workers, usa reparto
     asimétrico con `--tensor-split` (p. ej. `3,1`).
5. **Ajustes de red Linux para WireGuard/Tailscale**:
   - MTU `1360` en WireGuard o `1280` en Tailscale para evitar fragmentación UDP/TCP.
   - Control de congestión TCP **BBR**:
     ```bash
     sudo sysctl -w net.core.default_qdisc=fq net.ipv4.tcp_congestion_control=bbr
     ```

## 2. Arranque rápido en 3 pasos

```bash
# 1. Generar el plan seguro y validado (rechaza IPs públicas por defecto)
python scripts/cluster_llama_rpc.py \
  --model qwen3-30b-a3b \
  --gguf /models/Qwen3-30B-A3B-Q4_K_M.gguf \
  --workers 100.64.0.10:50052,100.64.0.11:50052 \
  --profile tailscale --kv-type q8_0 --cache-dir /var/lib/moev/rpc-cache

# 2. En cada worker (Linux o Windows)
bash scripts/join-rpc-worker.sh --host 100.64.0.10 --port 50052 --threads 4 --cache-dir /var/lib/moev/rpc-cache
# .\scripts\join-rpc-worker.ps1 -BindHost 100.64.0.10 -Port 50052 -Threads 4 -CacheDir C:\moev\rpc-cache

# 3. En el coordinador: ejecutar el comando `llama-server -lv 4` generado y comprobar:
#    - "offloaded X/X layers"
#    - "RPC0[<ip>:<puerto>] model buffer size" para CADA worker
#    - "graph: ... splits ="
```

Alternativa sin VPN: añadir `--ssh-tunnel` a `cluster_llama_rpc.py` para tunelizar
cada worker por SSH (`127.0.0.1:15001,127.0.0.1:15002`).

## 3. Simulación determinista previa al despliegue

```bash
python scripts/simulate_rpc_network.py --assert-physics
python scripts/simulate_rpc_network.py --model gpt-oss-20b --workers 2 --kv-type q8_0 --ctx 4096 --cached
```

## 4. Nota Windows MSVC para modelos MoE profundos (`≥ 40` capas)

En Windows, MSVC asigna por defecto `SizeOfStackReserve = 1 MiB` (`1048576 B`),
frente a `8 MiB` habituales en Linux. Con `qwen3-30b-a3b` (`48` capas, `3033`
nodos) sobre 2 workers `ggml-rpc-server`, `llama-server.exe` terminó con
`0xC00000FD` (`STATUS_STACK_OVERFLOW`) incluso con `--no-warmup -np 1`. Al
elevar la reserva de pila a **`16 MiB`** (flag de enlazador MSVC
`/STACK:16777216`), `qwen3-rpc-2w` cargó y sirvió sin errores (`eval_avg = 5,12
tok/s`, coordinador `PM_MB = 271,4 MB`, ver
[`ITER56_CLUSTER_EVIDENCE.md`](ITER56_CLUSTER_EVIDENCE.md)).

> **Honestidad de estado**: la ejecución real verificada en este repositorio es
> multi-proceso sobre loopback TCP en una estación física (`olmoe-7b` en
> `iter-46`, `gpt-oss-20b` 12,11 GB en `iter-47` y `iter-56d`, y
> `qwen3-30b-a3b` 18,56 GB en `iter-56d`). El despliegue sobre 2+ PCs físicos
> distintos en LAN/WAN sigue pendiente de prueba en campo con estos scripts.
