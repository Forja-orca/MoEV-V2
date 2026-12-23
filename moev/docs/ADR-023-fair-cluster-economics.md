# ADR-023 — Economía justa de clústeres basada en `resource-hour`

- **Estado**: Propuesto en `iter-56a` (pendiente de revisión del operador antes de implementar `iter-56b` / `56c`).
- **Fecha**: 2026-12-23
- **Alcance**: `crates/moev-core/src/credit.rs`, `crates/moev-core/src/storage.rs` (futuro `kind = 3`), `crates/moev-gateway/src/{bridge,routes}.rs`, `docs/DESIGN_CREDIT_LEDGER.md`, `SUPUESTOS.md`.
- **Sustituye**: la política de emisión/consumo token-plana de `iter-27 T6` (`DESIGN_CREDIT_LEDGER.md §7.4`, marcada *ADR PENDIENTE*).
- **Diagnóstico base**: [`ITER56_DIAGNOSTICO.md`](ITER56_DIAGNOSTICO.md).
- **Invariantes preservados**: unidad **`CU`** (`1 CU = 1.000 mCU`), aritmética **100 % entera** sin floats (determinismo cross-hardware, `ADR-014`), truncamiento siempre hacia abajo, receipts Merkle/BLAKE3/Ed25519 intactos, compatibilidad *opt-in* con single-node.

---

## 1. Contexto

El diagnóstico de `ITER56_DIAGNOSTICO.md` demuestra que la fórmula heredada (`iter-16 T7`):

- `cu_emitido_milli = tokens_verificados × w_modelo × w_rol / 1_000_000`
- `cu_consumido_milli = tokens_generados × w_modelo / 1_000`

invierte los incentivos que necesita el motor distribuido (`ggml-rpc-server --split-mode layer`):

1. **Asimetría Prefill/Decode no acotada**: `133,95×` en `iter-27 T6` (`80,00 h/h` vs `0,60 h/h`), `1,80×–4,22×` en CPU con prompts cortos (`iter-44..47`, `iter-54b`) y `347,7×–355,3×` en contexto largo simulado (`MoEV-Ref-M2` `32K/128K`). Un factor estático `w_rol` no puede corregir una brecha que varía dos órdenes de magnitud con la longitud del prompt.
2. **Invisibilidad del clúster**: `CreditEntry` solo admite un `node_id: u64`; no hay cuenta de clúster, reparto proporcional entre workers ni incentivo para coordinar.
3. **Subcobro de modelos federados**: bajo la tarifa legacy (`8,0 CU/1k tok`), un clúster `16×8 GB + Coord` (`25 RH/h` = `360,00 CU/h` a tarifa base) que sirva `M230B` a `1,5 tok/s` (`5.400 tok/h`) solo facturaría `43,20 CU/h` — **`8,33×` por debajo** de su coste de recursos (haría falta `12,50 tok/s` para empatar con la tarifa legacy).

---

## 2. Decisión

**Principio rector (*"nadie carga el modelo solo"*)**: la unidad económica del protocolo pasa a ser la **`resource-hour` calibrada (`RH`)**, el **clúster** es la unidad económica de primera clase, y toda la contabilidad permanece expresada en **`CU`** (`1 CU = 1.000 mCU`) con punto fijo entero.

### 2.1 Parámetros globales (en enteros per-mille)

| Constante | Valor | Justificación |
|---|---:|---|
| `BASE_MCU_PER_RH` | **`14_400 mCU/RH`** (`14,4 CU/RH`) | Calibrado exactamente a la referencia histórica de `iter-27 T6` (`14,4 CU/h` para un nodo `1,0 RH/h`). |
| `FEE_AUDIT_MILLE` (`τ_audit`) | **`30‰`** (`3 %`) | Heredado de `SUPUESTOS.md S-18` (financia muestreo de auditoría). |
| `FEE_MIRROR_MILLE` (`τ_arranque`) | **`20‰`** (`2 %`) | Heredado de `SUPUESTOS.md S-31` (fondo de redundancia/espejo). |
| `TOTAL_FEE_MILLE` (`τ_total`) | **`50‰`** (`5 %`) | Neto distribuible al clúster = **`950‰` (`95 %`)**. |
| `COORD_BONUS_MILLE` | **`150‰`** (`+15 %` en `N = 8`) | Referencia de `scaled_coord_bonus_mille(N)` (`iter-56c`, Opción A entera `150 × isqrt(N × 10⁶ / 8) / 1.000`; `0` si `N < 2`). |
| `COORD_BONUS_CAP_MILLE` | **`250‰`** (`25 %`) | Doble techo duro: factor del coordinador `≤ +25 %` **y** bonus total `≤ 25 %` del pool neto. |

### 2.2 Clases de hardware (`HardwareClass`, en milli-RH por hora `h_mille`)

| Clase | `h_mille` (`mRH/h`) | `RH/h` | `CU/h` brutos (`×14,4`) | `CU/h` netos (`×0,95`) | Perfil típico |
|---|---:|---:|---:|---:|---|
| `Coordinator` | `1_000` | `1,0` | `14,40` | `13,68` (sin bonus) | Mini-PC / nodo ligero sin pesos (`PM 135–317 MB` medidos) |
| `Worker8GB` | `1_500` | `1,5` | `21,60` | `20,52` | CPU + `8 GB` RAM (cabe `1/2` de `gpt-oss-20b` o `1/8` de `M20B`) |
| `Worker8GB_VRAM4` | `2_000` | `2,0` | `28,80` | `27,36` | `8 GB` RAM + `4 GB` VRAM |
| `Worker16GB_VRAM8` | `3_000` | `3,0` | `43,20` | `41,04` | `16 GB` RAM + `8 GB` VRAM |
| Modificador `TEE_TierA` | `× 1_200 / 1_000` | `+20 %` | `× 1,20` | `× 1,20` | Hardware raro con enclave/CC verificado (`SUPUESTOS.md S-10`) |

*Nota: los multiplicadores reflejan memoria/VRAM útil y capacidad de retener shards residentes, no FLOPS pico teóricos. Se calibrarán con telemetría real cuando existan nodos físicos heterogéneos.*

### 2.3 Factores de rol (`Rol`, `r_mille`)

| Rol | `r_mille` | Factor | Motivo |
|---|---:|---:|---|
| `Prefill` | `1_000` | `1,0×` | Breakeven: `1 h` de prefill = `1,00 h` brutas (`0,95 h` netas) de uso equivalente. |
| `Decode` | `1_000` | `1,0×` | Breakeven: el cuello de botella secuencial se compensa cobrando más `RH` por token, no pagando menos por hora. |
| `Coordinator` | `1_000` | `1,0×` (+`150‰` si `N ≥ 2`) | Orquestación de clúster multi-worker; `0 %` de bonus si sirve solo (`N = 1`). |
| `Frio` | `600` | `0,6×` | Almacenamiento frío de KV (menor consumo de cómputo y ancho de banda activo). |
| `Auditoria` | `1_200` | `1,2×` | Recomputo independiente completo para verificación adversaria. |

### 2.4 Fórmulas exactas (anti-gaming, 100 % enteras)

**Regla anti-gaming crítica**: `RH` **nunca** se acredita por tiempo de reloj de pared auto-reportado (un nodo lento o malicioso podría ralentizar la generación para inflar su pago). Se deriva de **tokens verificados** divididos por el rendimiento de referencia calibrado `ρ_ref(modelo, rol, hardware_class)` en `tokens/hora`, respaldado por `PLAN` firmado + receipts Ed25519 + muestreo de auditoría:

```text
# 1. Crédito bruto generado por una carga verificada (T tokens en rol R, hw H, ref ρ_ref tok/h):
cu_gross_milli = floor( T × BASE_MCU_PER_RH × h_mille × r_mille / (ρ_ref × 1_000_000) )

#    En un clúster C = (coord h_c, workers [(h_i, r_i)]_{i=1..N}):
#      H_eff_milli = h_c + Σ (h_i × r_i / 1_000)
#      cu_consumido_milli = floor( T_prefill × BASE_MCU_PER_RH × H_eff_milli / (ρ_pp_ref × 1_000) )
#                         + floor( T_decode  × BASE_MCU_PER_RH × H_eff_milli / (ρ_tg_ref × 1_000) )
#    (Nota: para compatibilidad con entradas de gateway sin separación de fase,
#     cada fase cobra exactamente el RH que consume; si T_p=0 se reduce a decode.)

# 2. Conservación estricta (cero inflación):
fee_milli      = floor( cu_consumido_milli × TOTAL_FEE_MILLE / 1_000 )
net_pool_milli = cu_consumido_milli − fee_milli      # 95 % exacto (con piso entero)

# 3. Pesos efectivos de reparto dentro del clúster:
eff_bonus_m    = min(COORD_BONUS_MILLE, COORD_BONUS_CAP_MILLE)   si (h_c > 0 y N ≥ 2)
               = 0                                               en otro caso
w_coord_base   = h_c
w_coord_eff    = floor( h_c × (1_000 + eff_bonus_m) / 1_000 )
w_i            = floor( h_i × r_i / 1_000 )
W_sum          = w_coord_eff + Σ w_i

# 4. Asignación (truncamiento hacia abajo + doble techo al bonus del coordinador):
coord_base     = floor( net_pool_milli × w_coord_base / W_sum )
coord_share    = floor( net_pool_milli × w_coord_eff  / W_sum )
max_bonus      = floor( net_pool_milli × COORD_BONUS_CAP_MILLE / 1_000 )
si (coord_share − coord_base) > max_bonus:
    coord_share = coord_base + max_bonus

worker_share_i = floor( net_pool_milli × w_i / W_sum )
dust_milli     = net_pool_milli − coord_share − Σ worker_share_i   # 0 ≤ dust ≤ N + 1 mCU

# Invariante contable (cero inflación):
#   coord_share + Σ worker_share_i + dust_milli + fee_milli == cu_consumido_milli
#   coord_share + Σ worker_share_i ≤ cu_consumido_milli × (1 − τ_total)
```

*Nota sobre `15.552` vs `15.732 mCU` (aclaración `iter-56c`, cero inflación):*
`13.680 × 1,15 = 15.732 mCU` solo ocurriría si el bonus se **acuñara fuera del
pool** (inflación de `180 mCU/h`). Al normalizar el denominador dentro del pool
cerrado (`W_sum = 1,15 + 8 × 1,50 = 13,15`, no `13,00`), el peso base dentro
del mismo pool vale `177.840 × 1,00 / 13,15 = 13.523 mCU` y el coordinador
cobra `177.840 × 1,15 / 13,15 = 15.552 mCU` (**`+15,00 %` exactos** sobre su
peso base en el pool normalizado, con cero inflación).

*Actualización `iter-56c` — Opción A entera para escalado con `N_workers`:*
`bonus_mille(N) = min(250, 150 × isqrt(N × 1.000.000 / 8) / 1.000)` (`0` si `N < 2`):
`N = 2` → `75‰` (`14.435 mCU`), `N = 4` → `106‰` (`14.904`), `N = 8` → `150‰`
(`15.552`), `N = 16` → `212‰` (`16.440`, **`+5,7 %`** vs `N = 8`), `N ≥ 24` →
tope duro `250‰` (`16.985`).

*`dust_milli` (como máximo `1 mCU` por participante) se destina al fondo `τ_arranque`, nunca se inventa ni se redondea hacia arriba.*

### 2.5 Papel de `w_modelo` (`M8B=400`, `M20B=1000`, `M40B=2000`, `M230B=8000`)

Se conserva `WeightsModel` para:

1. **Compatibilidad single-node / legacy** (las entradas históricas `CreditEntry` siguen verificándose con la fórmula de `iter-16`).
2. **Clasificación de tier y escalado mínimo** cuando se consulta `config/models.toml`.

En modo clúster `ADR-023`, la **tarifa real por token** emerge de `H_eff / ρ_ref`, lo que coincide empíricamente con la jerarquía `M8B < M20B < M230B`:

- `OLMoE-1B-7B` single (`Worker8GB`, `1,5 RH`, `19,47–20,37 tok/s` medidos en `iter-44`): `~0,30 CU/1k tok` (vs `0,40` legacy).
- `gpt-oss-20b` single (`Worker16GB_VRAM8`, `3,0 RH`, `8,98–9,42 tok/s` medidos en `iter-54b`): `~1,27–1,34 CU/1k tok` (vs `1,00` legacy).
- `Qwen3-30B-A3B` single (`Worker16GB_VRAM8`, `3,0 RH`, `6,47–8,89 tok/s` medidos en `iter-45`): `~1,35–1,85 CU/1k tok` (vs `1,00` legacy).
- `gpt-oss-20b` 2w RPC (`Coord 1,0 + 2×Worker8GB 1,5 = 4,0 RH`, `6,28 tok/s` en `iter-47`): **`2,548 CU/1k tok`** (refleja fielmente el coste extra de distribuir en 2 workers + coordinador + `RTT × (N − 1)`).

### 2.6 Cluster como unidad económica (base para `iter-56c` / Fase D)

- Nuevo registro `SessionLog` **`kind = 3`** (`cluster_credit`), aprovechando que `0/1/2` ya están asignados y `3` está libre (`storage.rs`, `bridge.rs`, `moev-node`).
- `cluster_id = BLAKE3("MOEV-CLUSTER-1" || coord_id || sorted(worker_ids) || model_id)`.
- Cada worker firma su shard receipt (`node_id`, rango de capas, `cu_earned_milli`, Ed25519); el coordinador agrega con raíz Merkle BLAKE3 (`0x00`/`0x01`, RFC 6962 §2.1) y firma el `ClusterReceipt`.
- Gateway: cabecera opcional `X-Cluster-Id` (single-node sin cabecera mantiene compatibilidad 100 %).

---

## 3. Ejemplos numéricos verificados (salida exacta en Python)

| Ejemplo (`1 h` efectiva) | `H_eff` (`RH`) | Bruto (`CU`) | Fee `5 %` (`CU`) | Neto (`CU`) | Coordinador (`CU`) | Worker (`CU` c/u) | Dust (`mCU`) | Uso equiv. de su clase |
|---|---:|---:|---:|---:|---:|---:|---:|---|
| 1 h **Prefill** (`Worker8GB`, `72.000 tok` @ `iter47`) | `1,5` | `21,600` | `1,080` | `20,520` | — | `20,520` ×1 | `0` | **`0,95 h/h`** (`1,00` bruto) |
| 1 h **Decode** (`Worker8GB`, `22.608 tok` @ `iter47`) | `1,5` | `21,600` | `1,080` | `20,520` | — | `20,520` ×1 | `0` | **`0,95 h/h`** (`1,00` bruto) |
| 1 h **Prefill** (`Worker8GB`, tasa `T6` `1,44M tok`) | `1,5` | `21,600` | `1,080` | `20,520` | — | `20,520` ×1 | `0` | **`0,95 h/h`** (`1,00` bruto) |
| 1 h **Decode** (`Worker8GB`, tasa `T6` `8.604 tok`) | `1,5` | `21,600` | `1,080` | `20,520` | — | `20,520` ×1 | `0` | **`0,95 h/h`** (`1,00` bruto) |
| 1 h **Auditoria** (`Worker8GB`, `r=1,2`) | `1,8` | `25,920` | `1,296` | `24,624` | — | `24,624` ×1 | `0` | `1,14 h/h` (`1,20` bruto) |
| 1 h **Frio KV** (`Worker8GB`, `r=0,6`) | `0,9` | `12,960` | `0,648` | `12,312` | — | `12,312` ×1 | `0` | `0,57 h/h` (`0,60` bruto) |
| 1 h **`OLMoE` 2w RPC** (`Coord 1,0 + 2×W8GB`) | `4,0` | `57,600` | `2,880` | `54,720` | `15,163` (`+15 %`) | `19,778` ×2 | `1` | Coord `1,05 h/h` · W `0,92 h/h` |
| 1 h **`gpt-oss-20b` 2w RPC** (`Coord 1,0 + 2×W8GB`) | `4,0` | `57,600` | `2,880` | `54,720` | `15,163` (`+15 %`) | `19,778` ×2 | `1` | Coord `1,05 h/h` · W `0,92 h/h` |
| 1 h **`8×8 GB` `M20B`** (`Coord 1,0 + 8×W8GB`) | `13,0` | `187,200` | `9,360` | `177,840` | `15,552` (`+15 %`) | `20,285` ×8 | `8` | Coord `1,08 h/h` · W `0,94 h/h` (`−1,15 %` vs solo) |
| 1 h **`16×8 GB` `M230B`** (`Coord 1,0 + 16×W8GB`) | `25,0` | `360,000` | `18,000` | `342,000` | `15,638` (`+15 %`) | `20,397` ×16 | `10` | Coord `1,09 h/h` · W `0,94 h/h` (`−0,60 %` vs solo) |
| 1 h **Hetero** (`Coord 1,0 + W8V4 2,0 + W16V8 3,0`) | `6,0` | `86,400` | `4,320` | `82,080` | `15,348` (`+15 %`) | `26,692` / `40,039` | `1` | Proporcional `1:1,5` entre workers |
| 1 h **Caso extremo** (`Coord TEE 3,6 + 2×W8GB`) | `6,6` | `95,040` | `4,752` | `90,288` | `52,351` (`7,56 %` pool) | `18,968` ×2 | `1` | Bonus muy bajo del techo `25 %` |

**Comprobación de paridad Prefill vs Decode (misma clase `Worker8GB`)**:

- Precio por `1.000` tokens (`iter-47`): Prefill **`300,0 mCU/1k`**, Decode **`955,4 mCU/1k`** (`3,18×` más caro por token porque consume `3,18×` más tiempo de memoria residente).
- Precio por `1.000` tokens (tasas `T6`): Prefill **`15,0 mCU/1k`**, Decode **`2.510 mCU/1k`** (`167,4×` más caro por token).
- **Ingreso por hora de ambos roles**: **`20,520 CU/h` netos (`21,600 CU/h` brutos)** → ratio **Prefill / Decode = `1,0000×`** (frente a **`133,95×`** en `iter-27 T6` y **`355,3×`** en `128K` simulado).

**Comprobación de la visión (*"nadie carga el modelo solo"*)**:

- En `8×8 GB` (`M20B`), cada worker cede apenas **`−1,15 %`** (`20,285` vs `20,520 CU/h` solo) para financiar el **`+15 %`** de orquestación del coordinador (`1,14 %` del pool neto), y a cambio la red sirve un modelo que **ningún nodo de `8 GB` podría cargar solo**.
- En `16×8 GB` (`M230B`), la cesión por worker baja a **`−0,60 %`** (`20,397` vs `20,520 CU/h`) y el clúster factura `342,00 CU/h` netos (sumando las `25 RH/h` reales).

---

## 4. Opciones rechazadas

| Opción | Motivo del rechazo |
|---|---|
| **Token-based con ajuste fijo de `w_rol`** | Falla porque el cociente `pp_tok/s ÷ tg_tok/s` depende de la longitud del prompt y del hardware (`1,8×` en CPU corto vs `167×` en `T6` vs `355×` en `128K`). Ningún multiplicador estático logra `1:1`. |
| **FLOP-based puro** | Penaliza al decode (memory-bound, pocos FLOP/byte) frente al prefill (compute-bound, muchos FLOP/byte), reproduciendo el mismo sesgo que se quiere eliminar. |
| **Tiempo de reloj de pared auto-reportado** | Vector directo de fraude: un nodo lento o malicioso retrasaría tokens para cobrar más `CU` sin hacer trabajo adicional. Se reemplaza por `T / ρ_ref` sobre tokens verificados. |
| **Subasta dinámica en tiempo real** | Introduce complejidad de matching, volatilidad de precios y manipulación MEV/colusión antes de contar con una federación multi-máquina medida (`B-9`). |

---

## 5. Consecuencias y riesgos honestos

- **Positivas**: paridad exacta `1:1` entre Prefill y Decode (`0,95 h/h` netos tras `5 %` de tasa de seguridad), cero inflación (dust `≤ N + 1 mCU` al fondo espejo), clústeres de hardware modesto económicamente viables para `M20B` y `M230B`, compatibilidad single-node preservada.
- **Negativas / riesgos**:
  1. `ρ_ref` debe calibrarse por `(modelo, rol, hardware_class)` con benchmarks reales; un `ρ_ref` mal calibrado reintroduce desviaciones temporales (mitigable revisando `ρ_ref` por época/ADR).
  2. La inferencia distribuida sobre `ggml-rpc` añade overhead de red (`RTT × (N − 1)`), por lo que el precio por token en un clúster de `8×8 GB` **es mayor** que en una única GPU de datacenter; el valor económico real es habilitar modelos inaccesibles en hardware reciclado.
  3. Sin hardware físico multi-máquina (`B-9`) ni citas TPM/SEV/TDX reales, la clasificación `HardwareClass` y el modificador `TEE_TierA` siguen siendo declarables/auditables por benchmark hasta que se conecte atestación de silicio.
- **Alternativas futuras**: subasta de capacidad por época (solo cuando exista mercado multi-operador real), calibración automática EWMA de `ρ_ref` por clase de hardware verificada por quórum, y cuota mínima de acceso comunitario para regiones de bajos recursos.

---

## 6. Checklist de aceptación — Fase B

- [x] `docs/ADR-023-fair-cluster-economics.md` redactado con fórmulas exactas en punto fijo entero.
- [x] Ejemplos numéricos verificados en Python (1 h prefill, 1 h decode, `8×8 GB` `M20B`, `16×8 GB` `M230B`, heterogéneo, extremo TEE).
- [x] Conservación estricta `Σ earned + dust + fee == consumed` demostrada.
- [x] Opciones rechazadas y riesgos honestos documentados.
- [x] `SUPUESTOS.md` actualizado (`S-60..S-63`).
- [x] Cero código modificado en `iter-56a`.
