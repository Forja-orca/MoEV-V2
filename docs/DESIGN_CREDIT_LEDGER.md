# Entregable 5 — Ledger de crédito (CU) y asignación por perfil de aporte

Iter-16, T7. Fuente: §8 de `MoEV_Especificacion_Motor_MoE_Distribuida.pdf`
(§8.1 unidad de cuenta, §8.2 medición sin auto-reporte, §8.3 algoritmo de
asignación). Implementación: `crates/moev-core/src/credit.rs` (proto +
aritmética + tests). Estado: DISEÑO + PROTO + TESTS UNITARIOS — la
integración con el ledger replicado real (quórum de guardianes vía
moev-consensus) queda para la siguiente iteración.

## 1. Unidad de cuenta (§8.1)

- **CU** = crédito de inferencia. 1 CU = 1.000 tokens generados del modelo
  de referencia MoE-20B. Gastable por llamada, transferible; toda entrada
  del ledger va firmada por quórum de guardianes y es medible.
- **Punto fijo entero**: 1 CU = 1000 mCU. NADA de floats en el ledger
  (determinismo cross-hardware — lección Q5 de iter-15). El truncamiento es
  SIEMPRE hacia abajo (nunca a favor del nodo que cobra).
- **Conversión aporte → crédito** (solo reconoce trabajo con receipt
  verificado):
  `CU_emitido = (tokens_verificados / 1000) × w_modelo × w_rol`
  - `w_modelo` per-mille: 8B = 400, 20B = 1000, 230B = 8000.
  - `w_rol` per-mille: decode = 1000, prefill = 800, almacenamiento frío =
    300, auditoría = 1200 (por el coste de recomputo).
- **Consumo del cliente**: `CU_consumido = (tokens_generados / 1000) ×
  w_modelo`. Ejemplo de la spec verificado en test: sesión de 1.000 tokens
  MoE-20B → 1,0 CU quemados y ~1,0 CU emitidos repartidos entre las 10
  etapas, prefill y auditores.

## 2. Medición sin auto-reporte (§8.2)

El aporte NO se declara: se mide quien lo asigna. Cadena de confianza que
ya existe en el repo y sobre la que se apoya `CreditEntry`:

1. Un nodo solo ejecuta trabajo contenido en un **PLAN firmado por el
   quórum de guardianes** (mensaje PLAN, tabla 5).
2. El trabajo ejecutado queda testimoniado por **receipts encadenados**
   (BLAKE3-128 + Ed25519, §5.3 — implementado en moev-core/receipt.rs y
   verificado hasta 32K en iter-13/14).
3. El crédito SOLO se liquida si la muestra de auditoría no detecta
   desviación (AUDIT_REQ/VERDICT, 2-5 % de rondas; tabla 8: con escalado
   adaptativo la P(no detectar) cae a <0,001 para sesiones de valor con
   R=100).
4. Inflar el crédito exigiría falsificar un plan de quórum + suplantar la
   clave Ed25519 de una etapa + sobrevivir al muestreo. El test
   `credit_entry_firma_y_contra_inflado` fija el contrato mínimo: una
   entrada cuyo `cu_milli` no coincide con la conversión de los tokens que
   referencia se RECHAZA (el delta no es declarable, es derivable).

## 3. Proto `CREDIT_APPEND` (tabla 5 de la spec)

`CreditEntry` en `credit.rs` (estructura exacta):

```
CreditEntry {
  session_id: u128,      // id firmado en el PLAN
  node_id: u64,          // aporte o consumo
  tokens: u64,           // VERIFICADOS (aporte) / generados (consumo)
  w_modelo, rol,         // clase de modelo; rol (None = consumo)
  cu_milli: u64,         // delta en mCU — derivado, no declarado
  prev_hash: b128,       // BLAKE3-128 de la entrada anterior (cadena)
  sig: Ed25519(guardián) // sobre todos los campos
}
```

Dirección: Guardianes → ledger, por ronda verificada / por consumo (como la
tabla 5). La verificación de QUÓRUM de la entrada (2f+1 firmas de
guardianes) reutiliza el bucket de votos de moev-consensus — quedará
cableado en la iteración siguiente con el ledger replicado.

## 4. Asignación por perfil de aporte (§8.3)

- **Separación estructural**: el saldo de CU compra tokens, NO compra
  rutas. La entrada al comité la decide el perfil MEDIDO del nodo.
- **Perfil** = 4 señales EWMA con vidas medias asimétricas (sube lento,
  baja rápido — el nodo que se degrada sale rápido; el que mejora gana
  sitio despacio):
  - `Q_lat` (latencia en rondas reales; spec hl 1 h; here hl_up 4 h /
    hl_down 1 h),
  - `Q_avail` (24 h),
  - `Q_bw` (medido en transferencias KV reales; la spec no fija hl —
    **D-32 asume 6 h/1,5 h**, calibración del operador pendiente),
  - `Q_audit` (comportamiento en auditoría, 7 días).
- **Score** (per-mille en el código): `S = 0,35·Q_lat + 0,25·Q_avail +
  0,2·Q_bw + 0,2·Q_audit`; el comité exige S > 600 y requisitos del plan
  (GPU presente, RTT P95 bajo); prefill y almacenamiento con umbrales
  menores (**D-32: 400/300** — números no especificados en la spec).
- **Selección determinista por semilla del cliente** (§6.2 + §8.3): entre
  los elegibles (S ≥ umbral del rol), orden por `blake3(semilla ||
  node_id)` y los k primeros — auditable, anti-captura plutocrática. El
  test verifica: misma semilla → mismo comité; semilla distinta → comité
  distinto; un nodo con S bajo NO entra aunque haya plazas.

## 5. Supuestos y decisiones nuevas

- **D-32**: los números que la spec deja abiertos se fijan con valor por
  defecto y se marcan para calibración del operador: hl de Q_bw (6 h/1,5 h)
  y umbrales de prefill/almacenamiento (400/300 per-mille).
- S-59 (SUPUESTOS.md): la EWMA es por-mitades entera (aprox. determinista
  sin floats de 2^(−dt/hl)); el error de la aproximación es ≤1 período de
  vida media y se documenta como aceptable para ranking (no para liquidación
  económica exacta).

## 6. Criterios de aceptación de esta entrega (T7)

- [x] Diseño con trazabilidad a §8.1-8.3 (este documento).
- [x] Proto `CREDIT_APPEND` (`CreditEntry`) con firma y encadenamiento.
- [x] Test mínimo del algoritmo: conversión exacta del ejemplo de la spec,
      contra-inflado (delta derivable), EWMA asimétrica, score con pesos
      exactos (0,35/0,25/0,2/0,2), selección determinista con exclusión.
      Ejecución: `cargo test -p moev-core credit` (log en evidence/).
- [ ] Integración con quórum de guardianes y liquidación real — iter-17.

## 7. Economía del aporte (iter-27 T6 — pregunta del operador)

**Qué responde esta sección**: "1 hora de prefill = ¿cuántas horas de uso?"
La aritmética está ejecutada en código (evidence/T6-economia-aporte.log con
la salida íntegra); NADA de esta tabla se calculó a mano.

### 7.1 Consumo de uso (CU/hora del cliente)

Con la fórmula de §1 (`CU_consumido = tokens/1000 × w_modelo`):

| Modelo de uso | Velocidad | CU/hora consumidos |
|---|---|---|
| MoE-8B | 10 tok/s | 14,4 |
| MoE-20B | 4 tok/s | 14,4 |

Ambos dan 14,4 CU/h por la DEFINICIÓN de CU (1 CU = 1.000 tokens de la
referencia 20B; el 8B pesa 0,4 pero genera 2,5× más rápido al mismo
coste por token ponderado). Es la referencia de consumo de toda la tabla.

### 7.2 Emisión por rol (CU/hora aportadas) y su conversión

Cifras DECLARADAS de la pregunta del operador (iter-27; clase de hardware
mini-PC/estación, modelo Ternary-Bonsai-2-9B). NOTA honesta: la tabla
w_modelo de §1 solo define 8B/20B/230B — el peso exacto del 9B y la
medición real de estos CU/h con receipts quedan para el ADR que esta
sección abre:

| Rol aportado | CU/hora emitidas | 1 h aportada = X h de uso |
|---|---|---|
| prefill (Ternary-Bonsai-2-9B) | ~1.152 | **80,0 h** |
| decode (Ternary-Bonsai-2-9B) | ~8,6 | 0,60 h (~36 min) |
| coordinador (DHT+HotStuff+auditoría) | ~30 | 2,08 h |

### 7.3 Declaración explícita (lo que el sistema GARANTIZA y lo que no)

**Los t/s que recibes como usuario NO dependen de tu aporte.** La
velocidad de tu sesión depende del MODELO, de K (productores del ring) y
del RTT del pool — PREFILL_LIMITS.md §1-§2. El aporte compra CU
(CANTIDAD de uso futuro), no VELOCIDAD: quien aporta más obtiene más
horas, no horas más rápidas.

### 7.4 Pregunta abierta para ADR (decisión de política PENDIENTE)

¿Es equitativo que el hardware grande reciba ~40× más acceso que el
pequeño? Los ratios del modelo:

- El **prefill rinde ~134× más CU/hora que el decode** (1.152 vs 8,6):
  una hora de prefill equivale a 80 h de uso; una hora de decode a 0,6 h.
- El **hardware de 16 GB aporta prefill** (80 h de uso por hora
  aportada); **el de 2 GB solo puede coordinar** (2,1 h por hora
  aportada) → ratio de ACCESO a la red de ~38× entre clases de hardware.
- Opciones a decidir por ADR: (a) mantener la proporcionalidad cruda
  (el prefill financia la red, el coordinador la gobierna — los CU no
  son la única recompensa), (b) pisar el ratio con un factor de
  igualación por rol, (c) cuota mínima garantizada por nodo activo.
  SIN DECISIÓN AÚN — marcada como política pendiente, no como número
  del protocolo.
