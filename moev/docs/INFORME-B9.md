# INFORME-B9 — Prueba física de clúster LAN PC ↔ `portatil-lab` (MoEV-V2)

Fecha de ejecución y limpieza: **2026-12-23**.
Rama base compilada en `portatil-lab`: `f64be56` (PR-A, `iter-59a-p0-consensus-core`).
Estándar epistémico: **solo cifras y salidas literales medidas**; ningún dato no observado se extrapola.

---

## 1. Topología física y software verificado

| Equipo | IP enlace directo | SO / Kernel | Hardware observado | Toolchains |
|---|---|---|---|---|
| **PC (estación / coordinador)** | `192.168.1.128/24` (Ethernet) | Windows 11 | Estación del operador | `rustc` workspace + `llama-server.exe` pin `7de1119fa` |
| **`portatil-lab` (worker remoto)** | `192.168.1.50/24` (`enp2s0`, cable directo) | Ubuntu 26.04, `Linux 7.0.0-44-generic` | `4` hilos, `15 GiB` RAM (`13 GiB` disponibles en la sonda), `137 G` libres en `/` (`66%` usado) | `rustc 1.99.1 (58cf8f9c3 2026-10-13)`, `cmake 4.2.3`, `g++ 15.2.0` |

Reglas de aislamiento cumplidas:
- Acceso exclusivo vía `ssh -o BatchMode=yes portatil-lab` (usuario `claude`).
- Cero credenciales copiadas al portátil; toda salida remota tratada como dato no fiable.
- Compilación aislada en `~/banco/moev-b9/` (no se tocó `~/banco/tylluan`, puerto `47004`, `apt` ni la VM Windows del portátil).
- Sin `iperf3` ni descargas por `apt`: ancho de banda medido con Python TCP puro.
- En el scratch remoto `~/banco/moev-b9/moev` se eliminó `rust-toolchain.toml` únicamente para usar el `rustc 1.99.1` ya instalado (sin escribir en `/usr/local/rustup`, que era de solo lectura).

Binarios compilados:
- `portatil-lab`: `ggml-rpc-server` (pin `7de1119facdc7d8184594929e9182774beaf16c4`): `201632` B (`task-3011`).
- `portatil-lab`: `moev-handoff` (`f64be56`): `817328` B (`task-3028`).
- `portatil-lab`: `b9-consensus` (crate temporal externo al repo, enlazando `moev-consensus`): `1007896` B (`task-3085`, `Finished release profile [optimized] target(s) in 21.12s`).
- PC: `b9-consensus` (`task-3092`, `Finished release profile [optimized] target(s) in 26.47s`).

Tests `moev-consensus` ejecutados en `portatil-lab` (`rustc 1.99.1`, `--release`, `task-3028`):
```text
running 10 tests
test commit_rule_default_two_chain_documentada ... ok
test byzantine_single_fork_vote_does_not_stall_liveness ... ok
test insert_block_from_peer_qc_invalido_rechazado ... ok
test apply_view_change_rechaza_high_qc_fabricado ... ok
test one_chain_sigue_siendo_opt_in_explicito ... ok
test on_qc_rechaza_voto_de_otra_altura ... ok
test no_doble_voto_misma_altura_tras_qc ... ok
test apply_view_change_rechaza_salto_futuro_y_on_vote_rechaza_altura_comprometida ... ok
test proposal_descendant_of_fork_above_high_qc_rejected ... ok
test proposal_extiende_fork_a_high_qc_height_rechazada ... ok

test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

running 1 test
test thirty_pct_byzantine_13_nodes_safety_and_liveness ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.03s
```

---

## 2. Medición 1 — 100 pings ICMP (`192.168.1.128` → `192.168.1.50`)

Comando: `ping -n 100 192.168.1.50` (`steps/2954/output.txt`) + percentiles calculados en Python (`scratch/b9_stats.py`, sustituyendo `<1ms` por `0.5ms`):

```text
Estadísticas de ping para 192.168.1.50:
    Paquetes: enviados = 100, recibidos = 100, perdidos = 0
    (0% perdidos),
Tiempos aproximados de ida y vuelta en milisegundos:
    Mínimo = 0ms, Máximo = 25ms, Media = 5ms
```

```text
count=100 lt1ms_count=41 min_reported=0ms mean_approx=6.18ms stdev_approx=7.32ms p50=1.0ms p95=20.0ms p99=25.0ms max=25.0ms
first50_mean=0.75ms first50_max=4.0ms | last50_mean=11.62ms last50_max=25.0ms
```

Observación: comportamiento bimodal (`first50_mean=0.75ms` frente a `last50_mean=11.62ms`).

---

## 3. Medición 2 — RTT de conexión TCP y ancho de banda (`256 MiB`, Python TCP en `enp2s0:18788`)

Script: `scratch/b9_bw.py` (`TOTAL = 268435456` bytes, 50 sondas TCP connect + subida PC→portátil + bajada portátil→PC).

**A. Bajo carga de compilación (`cargo build` concurrente, `task-3025`, `exit 0`):**
```text
TCP_CONNECT_RTT_50: min=2.728ms mean=15.283ms p50=15.053ms p95=29.945ms p99=30.332ms max=30.332ms
UPLOAD_PC_TO_LAPTOP: bytes=268435456 t_rx=49.5597s t_tx=49.5512s bw=43.33 Mbps (5.42 MB/s)
DOWNLOAD_LAPTOP_TO_PC: bytes=268435456 t_rx=22.7054s bw=94.58 Mbps (11.82 MB/s)
SRV_DONE addr=192.168.1.128 rx=268435456 rx_s=49.559723
```

**B. En reposo (`task-3041`, `exit 0`):**
```text
=== IDLE_BW ===
TCP_CONNECT_RTT_50: min=0.523ms mean=10.159ms p50=14.217ms p95=24.866ms p99=31.144ms max=31.144ms
UPLOAD_PC_TO_LAPTOP: bytes=268435456 t_rx=22.7888s t_tx=22.7794s bw=94.23 Mbps (11.78 MB/s)
DOWNLOAD_LAPTOP_TO_PC: bytes=268435456 t_rx=22.7225s bw=94.51 Mbps (11.81 MB/s)
SRV_DONE addr=192.168.1.128 rx=268435456 rx_s=22.788797
```

El enlace físico queda saturado de forma simétrica a `94.23` / `94.51 Mbps` (~94,5 % de `100BASE-TX` Fast Ethernet).

---

## 4. Medición 3 — `moev-handoff` físico LAN (Windows 11 → Ubuntu 26.04 `192.168.1.50:18788`)

Salida literal (`task-3041`, `exit 0`, claves efímeras de prueba):
```text
=== HANDOFF_LAN ===
    PID COMMAND
PID_302831_STOPPED
PUB_A=d04ab232742bb4ab3a1368bd4615e4e6d0224ab71a016baf8520a332c9778737
PUB_B=a09aa5f47a6759802ff955f8dc2d2a14a5c99d23be97f864127ff9383455a4f0
LAPTOP_CLUSTER_B_PID=302831
HANDOFF_RC=0 HANDOFF_WALL_MS=86.61
=== CLUSTER_A_STDOUT ===
[1/7] CapacityQuery al directorio 127.0.0.1:18789 → cluster 202 (192.168.1.50:18788)
  [2/7] CapacityOffer de B verificado (firma cluster B)
  [3/7] HandoffRequest enviado (request_digest 4e31d11ac5639538…)
  [4/7] HandoffOffer de B verificado (eco del request_digest)
  [5/7] HandoffAccept firmado y enviado
  [6/7] HandoffReceiptBundle verificado: 3 receipts, cu_total=750, anchor de B firma OK
  [7/7] HandoffSettle firmado; anchor de37585fa69c6a94… en el ledger de A (C:\Users\FoRJa\AppData\Local\Temp\moev-b9-ho-_y0xfy34\ledger-a.log)
HANDOFF_2CLUSTERS_PASS_TINY (in-process→TCP hecho; modelo TinyMoE, Qwen real = bloqueo de hardware B-7)
=== LEDGER_A ===
de37585fa69c6a945660712644a70efdead94e7114285614fcab0ce739392589 session=9001 handoff=42 cu=750 cluster_b=202
BUNDLE_MHVB_BYTES=1085
=== CLUSTER_B_LOG (untrusted remote data) ===
CLUSTER_B_ESCUCHANDO 192.168.1.50:18788 (id 202)
B: MHQY verificado, MHCO enviado
B: MHRQ verificado (sess 9001 handoff 42), MHHD enviado
B: MHAC verificado — ejecutando tramo
B: bundle enviado (3 receipts, anchor_id de37585fa69c6a94)
B: MHST verificado — tramo liquidado (anchor en ledger de A)
CLUSTER_B_OK
```

---

## 5. Medición 4 — Consenso `HotStuff-2` (`ADR-022`) cross-OS por TCP (`192.168.1.128` ↔ `192.168.1.50:18788`)

Réplicas `0..2` en Windows 11 (`192.168.1.128`), réplica `3` en Ubuntu 26.04 (`192.168.1.50:18788`). Salida literal (`task-3101`):
```text
=== B9_CONSENSUS_LAN ===
LAPTOP_CONSENSUS_PID=305302
PC_CONSENSUS_RC=0
=== PC_CLIENT_OUT ===
PC_VC_SENT_MS=1.71
PC_HEIGHT=1 block=b4762a8c918ece3a r3_vote_rtt_ms=14.47 committed_height=0
PC_HEIGHT=2 block=6d36a9f97503ffda r3_vote_rtt_ms=4.63 committed_height=0
PC_HEIGHT=3 block=2ff85b765500be90 r3_vote_rtt_ms=13.10 committed_height=1
PC_HEIGHT=4 block=9594b523df7c3274 r3_vote_rtt_ms=13.46 committed_height=2
PC_HEIGHT=5 block=45d17c2e37a8e5c4 r3_vote_rtt_ms=13.24 committed_height=3
CONSENSUS_LAN_PASS mean_round_rtt_ms=11.78 committed_height=3 c1=b4762a8c918ece3a c2=6d36a9f97503ffda c3=2ff85b765500be90
=== LAPTOP_SERVER_LOG (untrusted remote data) ===
CONSENSUS_R3_LISTENING 192.168.1.50:18788 genesis=933341ba50f6d99f
CONSENSUS_R3_PEER 192.168.1.128:58754
R3_HELLO_FROM=0
R3_VC_APPLIED idx=0 voter=0 view_now=0
R3_VC_APPLIED idx=1 voter=1 view_now=0
R3_VC_APPLIED idx=2 voter=2 view_now=1
R3_HEIGHT=1 block=b4762a8c918ece3a committed_height=0
R3_HEIGHT=2 block=6d36a9f97503ffda committed_height=0
R3_HEIGHT=3 block=2ff85b765500be90 committed_height=1
R3_HEIGHT=4 block=9594b523df7c3274 committed_height=2
R3_HEIGHT=5 block=45d17c2e37a8e5c4 committed_height=3
R3_SAFENODE_FORK_REJECTED=InvalidProposal
CONSENSUS_R3_OK view=2 committed_height=3 c1=b4762a8c918ece3a c2=6d36a9f97503ffda c3=2ff85b765500be90
    PID COMMAND
PID_305302_STOPPED
```

Verificado físicamente entre Windows MSVC y Ubuntu GCC:
- `1/4` y `2/4` `ViewChange`s no avanzaron vista (`view_now=0`); el 3.º (`2f+1 = 3`) avanzó a `view_now=1`.
- Alturas `1..3` comprometidas con hashes idénticos en ambos SOs (`c1=b4762a8c918ece3a c2=6d36a9f97503ffda c3=2ff85b765500be90`).
- Fork violando `SafeNode` rechazado en `portatil-lab` con `InvalidProposal`.
- RTT medio de voto de la réplica remota: `11.78 ms`.

---

## 6. Medición 5 — `ggml-rpc-server` remoto (`192.168.1.50:50052`) + `llama-server --rpc` + `moev-gateway` (`CLCR1`)

Modelo: `olmoe-1b-7b-0924-instruct-q4_k_m.gguf` (`volatile_keys = true`, `X-Cluster-Id: b9-lan-test`).

**Incidente previo (reportado literalmente):**
- `task-3049`: `b9_rpc_lan.py` v1 quedó bloqueado en `gw_proc.stdout.readline()` (`MOEVLOG_LEN = 48 B`, `0` peticiones enviadas); se canceló y se pararon por PID `15016`, `115112` y `302953`.
- `task-3101` (segunda parte): el gateway abrió el almacén del keychain del SO existente (`1 key(s) activa(s)`); se corrigió añadiendo `volatile_keys = true` en la config temporal. `LLAMA_HEALTH_OK=True STARTUP_S=176.89`, `PID_305423_STOPPED`, error `PermissionError [WinError 32]` en limpieza de `gw.out`.

**Ejecución final (`task-3112`):**
```text
LAPTOP_RPC_PID=305517
LLAMA_HEALTH_OK=True STARTUP_S=173.42
GATEWAY_HEALTH_OK=True KEY_CAPTURED=True (never logged)
REQ_1: status=200 ms=2593.2 tok=3 text='Four.'
REQ_2: status=200 ms=343.7 tok=3 text='Four.'
REQ_3: status=200 ms=372.1 tok=3 text='Four.'
REQ_4: status=200 ms=372.1 tok=3 text='Four.'
REQ_5: status=200 ms=387.9 tok=3 text='Four.'
E2E_5: min=343.7ms mean=813.8ms p50=372.1ms p95=2593.2ms max=2593.2ms
=== LLAMA_RPC_LINES ===
0.00.098.832 I srv    load_model: loading model 'D:\moev-prueba-20261213\models\olmoe-1b-7b-0924-instruct-q4_k_m.gguf'
2.52.042.368 I srv    load_model: initializing, n_slots = 1, n_ctx_slot = 512, kv_unified = 'false'
2.56.453.885 I slot print_timing: id  0 | task 0 | prompt eval time =    2261.24 ms /    24 tokens (   94.22 ms per token,    10.61 tokens per second)
2.56.453.905 I slot print_timing: id  0 | task 0 |        eval time =     249.41 ms /     3 tokens (  124.71 ms per token,     8.02 tokens per second)
2.56.453.908 I slot print_timing: id  0 | task 0 |       total time =    2510.65 ms /    27 tokens
2.56.807.619 I slot print_timing: id  0 | task 4 | prompt eval time =     103.78 ms /     1 tokens (  103.78 ms per token,     9.64 tokens per second)
2.56.807.647 I slot print_timing: id  0 | task 4 |        eval time =     188.12 ms /     3 tokens (   94.06 ms per token,    10.63 tokens per second)
2.56.807.651 I slot print_timing: id  0 | task 4 |       total time =     291.90 ms /     4 tokens
2.57.176.533 I slot print_timing: id  0 | task 8 | prompt eval time =      90.33 ms /     1 tokens (   90.33 ms per token,    11.07 tokens per second)
2.57.176.553 I slot print_timing: id  0 | task 8 |        eval time =     211.75 ms /     3 tokens (  105.88 ms per token,     9.45 tokens per second)
2.57.176.557 I slot print_timing: id  0 | task 8 |       total time =     302.07 ms /     4 tokens
2.57.546.350 I slot print_timing: id  0 | task 12 | prompt eval time =     111.04 ms /     1 tokens (  111.04 ms per token,     9.01 tokens per second)
2.57.546.370 I slot print_timing: id  0 | task 12 |        eval time =     203.00 ms /     3 tokens (  101.50 ms per token,     9.85 tokens per second)
2.57.546.373 I slot print_timing: id  0 | task 12 |       total time =     314.04 ms /     4 tokens
2.57.938.403 I slot print_timing: id  0 | task 16 | prompt eval time =     103.59 ms /     1 tokens (  103.59 ms per token,     9.65 tokens per second)
2.57.938.427 I slot print_timing: id  0 | task 16 |        eval time =     231.31 ms /     3 tokens (  115.66 ms per token,     8.65 tokens per second)
2.57.938.430 I slot print_timing: id  0 | task 16 |       total time =     334.90 ms /     4 tokens
MOEVLOG_BYTES=3778 CLCR1_COUNT=5
CLCR1_SAMPLE={"coord_id": 0, "gross_milli": 1, "fee_milli": 0, "net_pool_milli": 1, "dust_milli": 1, "coord_bonus_milli": 0, "merkle_zero": true, "participants": [[0, 0, 0, 4, 0], [1, 1, 0, 0, 0]], "conserved": true}
CLCR1_ALL_CONSERVED=True
GW_STARTUP_KEY_LINES=1 GW_OTHER_KEY_LEAKS=0
=== GW_HEALTH_AUDIT_LINES ===
{"dur_ms":0,"key_id":"-","method":"GET","path":"/health","status":200,"ts":1798006812818}
{"dur_ms":2589,"key_id":"0de3b81be576a41f","method":"POST","path":"/v1/chat/completions","status":200,"ts":1798006815439}
{"dur_ms":339,"key_id":"0de3b81be576a41f","method":"POST","path":"/v1/chat/completions","status":200,"ts":1798006815783}
{"dur_ms":352,"key_id":"0de3b81be576a41f","method":"POST","path":"/v1/chat/completions","status":200,"ts":1798006816155}
{"dur_ms":367,"key_id":"0de3b81be576a41f","method":"POST","path":"/v1/chat/completions","status":200,"ts":1798006816527}
{"dur_ms":384,"key_id":"0de3b81be576a41f","method":"POST","path":"/v1/chat/completions","status":200,"ts":1798006816916}
PID_305517_STOPPED
```

Nota de fallo menor al salir del script (`task-3112` `Command exited with code 1`): `PermissionError: [WinError 32]` al borrar `gw.out` en `TemporaryDirectory.__exit__` tras haberse detenido `PID_305517_STOPPED` y escrito toda la evidencia. Las carpetas `moev-b9-*` en `%TEMP%` se eliminaron posteriormente en la limpieza.

---

## 7. Limpieza obligatoria de `ufw` y procesos (`2026-12-23`)

Comandos ejecutados en `portatil-lab` vía `ssh -o BatchMode=yes portatil-lab`:
- `sudo ufw delete allow in on enp2s0 from 192.168.1.128 to 192.168.1.50 proto tcp port 50052` → `Regla eliminada`
- `sudo ufw delete allow in on enp2s0 from 192.168.1.128 to 192.168.1.50 proto tcp port 18788` → `Regla eliminada`

Salida literal posterior:
```text
=== UFW AFTER ===
Estado: activo
Acceso: on (low)
Predeterminado: deny (entrantes), allow (salientes), deny (enrutados)
Perfiles nuevos: skip

Hasta                      Acción      Desde
-----                      ------      -----
22/tcp                     ALLOW IN    192.168.0.46              
22/tcp                     ALLOW IN    169.254.0.0/16            
22/tcp                     ALLOW IN    192.168.1.128              # estacion por el switch de laboratorio
67/udp on enp2s0           ALLOW IN    192.168.1.0/24             # PXE laboratorio
69/udp on enp2s0           ALLOW IN    192.168.1.0/24             # PXE laboratorio
4011/udp on enp2s0         ALLOW IN    192.168.1.0/24             # PXE laboratorio
8080/tcp on enp2s0         ALLOW IN    192.168.1.0/24             # PXE laboratorio
67/udp on enp2s0           ALLOW IN    68/udp                     # PXE: DHCPDISCOVER sin IP
4011/udp on enp2s0         ALLOW IN    Anywhere                   # PXE proxyDHCP
67/udp (v6) on enp2s0      ALLOW IN    68/udp (v6)                # PXE: DHCPDISCOVER sin IP
4011/udp (v6) on enp2s0    ALLOW IN    Anywhere (v6)              # PXE proxyDHCP

192.168.0.1                ALLOW OUT   Anywhere                  
192.168.0.0/16             DENY OUT    Anywhere                  
10.0.0.0/8                 DENY OUT    Anywhere                  
169.254.0.0/16             DENY OUT    Anywhere                  

192.168.0.0/16 on wlp3s0   DENY FWD    Anywhere on enp2s0         # laboratorio no ve redes privadas
10.0.0.0/8 on wlp3s0       DENY FWD    Anywhere on enp2s0         # laboratorio no ve redes privadas
172.16.0.0/12 on wlp3s0    DENY FWD    Anywhere on enp2s0         # laboratorio no ve redes privadas
169.254.0.0/16 on wlp3s0   DENY FWD    Anywhere on enp2s0         # laboratorio no ve redes privadas
Anywhere on wlp3s0         ALLOW FWD   192.168.1.0/24 on enp2s0   # laboratorio solo a Internet

=== CHECK MOEV-B9 RULES ===
ZERO_MOEV_B9_RULES
=== PS AFTER ===
NONE
```

---

## 8. Límites honestos de esta prueba B-9

1. **Solo 2 hosts físicos en LAN directa** (`100BASE-TX`, `94.23/94.51 Mbps`): no cubre topologías WAN, NAT, ni clústeres de `K >= 4..10` máquinas físicas.
2. **Carga de pesos acotada por `100BASE-TX`**: `OLMoE-1B-7B-Q4_K_M` tardó `173.42 s` en estar listo.
3. **`ggml-rpc-server` sin autenticación ni cifrado nativo**: solo seguro en LAN controlada/firewall o túnel SSH/WireGuard.
4. **Redondeo entero en `CLCR1` para respuestas de 3 tokens**: `gross_milli=1` produce `fee_milli=0`, `dust_milli=1`, reparto `0` a cada participante (conservación exacta `true`, pero no ejercita reparto no nulo).
5. **`merkle_zero: true`**: los shards Ed25519 remotos de workers `ggml-rpc` aún no se transmiten al gateway.
6. **`moev-handoff` ejecutó `TinyMoE`**, no un modelo real de 20B–235B.
7. **`LLAMA_RPC_LINES`** filtró líneas de `load_model` y `slot print_timing`; no capturó la línea exacta de reparto de capas RPC del arranque de `llama-server`.
8. **Error menor de cierre en `b9_rpc_lan.py` (`task-3112`)**: `PermissionError [WinError 32]` en `gw.out` tras parar el worker remoto; las carpetas temporales `moev-b9-*` se eliminaron manualmente al terminar.
