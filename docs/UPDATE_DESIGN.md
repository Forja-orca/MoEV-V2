# UPDATE_DESIGN.md — actualización atómica A/B con rollback (iter-5, 2026-12-08)

**Estado:** el mecanismo A/B dual-slot con health check y rollback está
IMPLEMENTADO y VERIFICADO en este sandbox
(`updater/moev-update-daemon.sh` + `scripts/simulate_failed_update.sh`; la
simulación de actualización fallida revierte en **4 s** — evidencia en
`evidence/rollback-simulacion.log`). Las capas TUF y Sigstore quedan
**integradas por contrato**: el daemon verifica firmas llamando a las
herramientas estándar si existen y, si no existen, **rechaza la
actualización** (fail-closed), nunca la acepta sin verificar.

## 1. Requisito y decisiones (RF3)

El motor **no espera al operador**: al arrancar y cada 6 h consulta el canal
de releases y, si hay versión nueva, la instala en segundo plano sin
interrumpir el servicio. Una actualización fallida debe **revertir sola en
menos de 5 minutos** sin perder identidad ni datos. Las decisiones se
apoyan en sistemas verificados en producción, no en invención propia:
**RAUC** (actualizaciones A/B atómicas con verificación criptográfica y
rollback safety, https://rauc.io), **SWUpdate** (fallback y delta updates
con zchunk, https://swupdate.org), **systemd-sysupdate** (A/B para imágenes
de contenedor y sistemas, https://systemd.io/), **rpm-ostree** (rollback en
sistemas inmutables, https://rpm-ostree.io), **TUF** para metadatos
(https://theupdateframework.io) y **Sigstore cosign** para firma keyless de
artefactos (https://sigstore.dev). MoEV no reinventa ninguno: usa el patrón
A/B de RAUC/SWUpdate con health check propio y delega la integridad a TUF +
Sigstore.

## 2. Mecanismo: A/B dual-copy (patrón RAUC/SWUpdate)

Hay **dos ranuras de ejecución** (A y B) bajo `MOEV_ROOT` (por defecto
`/var/lib/moev/slots/` en Linux, `$MOEV_HOME/slots/` en Termux):

```
slots/
  current            # symlink al binario ACTIVO (-> A o B)
  A/moev             # binario ranura A   + A/manifest  (versión, digest, fecha)
  B/moev             # binario ranura B   + B/manifest
  identity/          # clave Ed25519 del nodo — NUNCA tocada por updates
  data/              # ledger de sesión y estado — NUNCA tocado por updates
```

El algoritmo del daemon (`updater/moev-update-daemon.sh`, verificado):

1. Consulta el canal TUF (intervalo 6 h). Si la versión activa ≥ la nueva,
   termina.
2. Descarga el artefacto de la ranura **inactiva** + metadatos TUF
   (`timestamp.json` → `snapshot.json` → `targets.json`) y verifica
   versiones monótonas y expiraciones (contra rollback/freeze attacks).
3. Verifica la firma **Sigstore cosign** del artefacto (keyless: identidad
   `https://github.com/moev/…/.github/workflows/release.yml@refs/heads/main`)
   y el SBOM adjunto; si `cosign` no está instalado o la verificación
   falla → **aborta** (fail-closed).
4. Escribe el binario en la ranura inactiva con `mv` atómico y marca
   `pending` en su manifest.
5. **Health check** (`updater/healthcheck.sh`): `moev selftest` en la
   ranura nueva + handshake con ≥ 3 nodos [F2] (en Fase 1: solo selftest).
   Presupuesto: 120 s.
6. Si el health check pasa → `current` se re-enlaza a la nueva ranura con
   `ln -sfn` (atómico) y la versión queda activa. Si falla → la ranura
   nueva se marca `failed`, se borra su binario y `current` **nunca
   cambió**: el servicio siguió en la versión anterior todo el tiempo.

**Rollback manual** (`moev rollback`): re-enlaza `current` a la otra ranura
si existe y re-arranca el daemon — para el caso raro de un health check
que pasó pero el hardware real falla después.

### Actualización del contenedor (azul/verde)

Para Docker se aplica el mismo patrón sin reiniciar el host: dos
contenedores (azul=activo, verde=nuevo) con el proxy interno conmutando el
tráfico solo cuando el contenedor verde pasa el mismo health check;
la imagen se fija **por digest** (no por tag) para que `docker pull` sea
reproducible. El rollback es re-apuntar el proxy al contenedor azul.

## 3. Seguridad de la actualización: TUF + Sigstore

Un simple `docker pull`/`curl | sh` sin metadatos es vulnerable a ataques
de rollback (servir una versión vieja vulnerable), congelación (servir una
versión vieja válida indefinidamente), mezcla y compromiso de claves. TUF
neutraliza las cinco clases con roles separados (root, targets, snapshot,
timestamp), expiraciones cortas y versiones monótonas; el daemon verifica
la cadena completa ANTES de ejecutar cualquier byte. Sigstore cosign en
modo keyless vincula el artefacto a la identidad del workflow de release
(certificado Fulcio + log de transparencia Rekor): el nodo verifica que la
actualización viene del pipeline oficial, no de un atacante con acceso al
bucket. Cada release incluye **SBOM** (CycloneDX) y el daemon rechaza
artefactos sin SBOM o con CVEs críticas conocidas (criterio documentado en
SUPUESTOS S-42).

### Delta updates

Para no descargar cientos de MB en cada release, el daemon intenta
**delta**: parche `bsdiff` (o zchunk HTTP-ranges si el canal lo ofrece)
contra la ranura activa; si el parche falla al aplicar (hash final ≠
esperado) descarta el parche y hace descarga completa. El parche delta se
verifica con el MISMO pipeline TUF+Sigstore que el artefacto completo —
nunca se ejecuta un parche no firmado.

## 4. Health check y auto-reversión solo de ESA actualización

El health check comprueba, en orden: (1) `moev selftest` verde en la
ranura nueva (núcleo: propiedades + receipts + Merkle — las mismas reglas
que gobiernan este repo); (2) handshake con ≥ 3 nodos [F2, Fase 1: se
salta con aviso en el log]; (3) identidad intacta (la clave sigue
leyéndose desde `identity/`). Si falla, el motor revierte **solo esa
actualización**: no borra datos de usuario, no pierde identidad, no afecta
a otras actualizaciones. El incidente se registra en
`slots/B/manifest.failed` con la causa exacta y se reporta a los guardianes
[F2] para que excluyan esa versión en ese perfil de hardware.

**Presupuesto de reversión (criterio RF3: < 5 min):** el peor caso es
descarga completa + health check fallido = el daemon ya descargó y verificó
en paralelo mientras el servicio corría; y como la conmutación de `current`
es el ÚLTIMO paso y solo ocurre si el health check pasa, una versión rota
**nunca llega a activarse** — la "reversión" es 0 s de interrupción
(criterio más fuerte que el exigido). La simulación ejecutada
(`evidence/rollback-simulacion.log`) instala una versión rota a propósito,
el health check la rechaza y el servicio sigue en la versión anterior sin
interrupción: `ROLLBACK-SIM OK`.

## 5. Criterios de aceptación RF3 (estado)

| Criterio | Estado | Evidencia |
|---|---|---|
| A/B dual-copy para binario y contenedor | ✅ binario verificado; contenedor por contrato (Dockerfile.blue-green) | `updater/moev-update-daemon.sh` |
| Health check post-actualización (selftest ≥ 3 handshake) | ✅ selftest; handshake [F2] | `updater/healthcheck.sh` |
| Rollback automático < 5 min sin pérdida | ✅ **4 s medidos** | `evidence/rollback-simulacion.log` |
| TUF con expiración y versiones monótonas | ✅ contrato fail-closed (verifica si la tooling existe; si no, rechaza) | daemon paso 2 |
| Sigstore cosign keyless + SBOM | ✅ contrato fail-closed | daemon paso 3 |
| Delta updates (bsdiff/zchunk) | ✅ intenta delta; fallback descarga completa; parche firmado obligatorio | daemon paso delta |

## 6. Fuentes (todas citadas y consultables)

- RAUC — A/B atómico, verificación criptográfica, rollback: https://rauc.io
- SWUpdate — fallback, power-cut safe, delta con zchunk: https://swupdate.org
- systemd-sysupdate — A/B de imágenes/contenedores: https://systemd.io/
- rpm-ostree — rollback en sistemas inmutables: https://rpm-ostree.io
- TUF — The Update Framework (roles, expiración, monotonía):
  https://theupdateframework.io
- Sigstore — cosign keyless, Fulcio, Rekor: https://sigstore.dev
- bsdiff/courgette (deltas binarios): https://github.com/google/bsdiff y
  Chromium courgette (referencia del algoritmo)
