# ADR-026 — Contribución voluntaria honesta: retirada de la «Regla del 1%»

- **Estado:** Aceptado (`iter-74`, 2026-12-23). Retira como concepto operativo la «Regla del 1%» de `iter-33` (`docs/ITER33_INFORME.md` §4, marcada `DEPRECATED`).
- **Alcance:** `crates/moev-core/src/credit.rs` (`ContributionPolicy`), `scripts/simulate_untrusted_world.py` (dominio 13), `docs/ITER33_INFORME.md`, `docs/SCALING_SECURITY.md`, `SUPUESTOS.md` (`S-44`), `DECISIONES.md`, `LEDGER.md`, `README.md` / `README.es.md`.
- **Sustituye:** el número fijo «1 %» y su justificación física de `iter-33` (no así sus principios, que se conservan).

## Contexto

`iter-33` propuso tomar un **1 %** de la capacidad de chips siempre encendidos y lo justificó con tres argumentos: «15 mW térmicamente invisibles», un margen de «3×10⁵» sobre el piso de Landauer y una analogía biológica («comensalismo computacional»). La revisión de `iter-74` confirma que:

1. **El 1 % es arbitrario.** Podría ser 0,5 %, 5 % o 20 %; no hay derivación física que fije ese número.
2. **La cita de Landauer no fija un techo de política.** `kT·ln2 = 2,87×10⁻²¹ J/op` a 300 K es un *suelo* termodinámico. La electrónica CMOS real (~1 pJ/op) está **~3,5×10⁸×** por encima de ese piso; el margen citado en `iter-33` («3×10⁵») no era correcto como cociente y, sobre todo, un suelo físico no justifica un tope de donación. Que 15 mW sean térmicamente invisibles justifica que *cualquier* tope razonable es invisible, no que el tope sea 1 %.
3. **«Comensalismo computacional» no es un término establecido** (la literatura usa *volunteer computing* / *opportunistic computing*). Es una metáfora, no un marco teórico.
4. **El 1 % no iguala a ricos y pobres:** el 1 % de un servidor es 1000× el 1 % de un teléfono.
5. **El consentimiento no se mide en porcentaje.** El consentimiento es binario: se da o no se da. Limita *si* contribuyes; el *cuánto* es una decisión separada.

Los principios que la regla intentaba expresar sí son legítimos y ya viven en el proyecto: consentimiento explícito y revocable (RGPD arts. 6–7; ePrivacy 5.3), crédito por lo aportado (`credit.rs`, `resource-hour`, `ADR-023`), salida en cualquier momento y SBOM + TUF en el canal de actualización (`docs/UPDATE_DESIGN.md`).

## Decisión

1. **Retirar la «Regla del 1%» como concepto operativo:** se retiran el número 1 %, el margen de Landauer como justificación y el «comensalismo computacional». El histórico de `iter-33` **no se borra** (regla epistémica del proyecto): se marca `DEPRECATED` en `docs/ITER33_INFORME.md` y `LEDGER.md`; el paquete sellado `iter33-entrega/` no se toca.
2. **Formulación vigente y honesta — «ocioso por defecto + opt-in + CU sobre lo donado + salida instantánea»:**
   - **Por defecto (`IdleOnly`):** el nodo dona solo cuando el dispositivo está ocioso (sin usuario activo y enchufado). No consume porcentaje de uso activo.
   - **Opt-in explícito (`OptInActive { max_percent }`):** el usuario puede autorizar además hasta `0..=100 %` de uso activo con un control propio. **El proyecto no impone ningún tope numérico.**
   - **Crédito (`CU`):** se calcula sobre el trabajo **realmente donado** (`cu_emitido_rh_milli`, `ADR-023`, entero, sin reloj de pared), sea 0,1 % o 100 %.
   - **Salida inmediata (`revoke`):** el usuario revoca el consentimiento en cualquier momento y **conserva el CU ya acumulado** (sin *clawback*).
   - **Consentimiento binario y revocable** como base legal; sin consentimiento no se dona nada (`may_contribute == false` incluso en ociosidad).
3. **Implementación en motor:** `moev_core::credit::ContributionPolicy` y `ContributionMode` (`Default` = sin consentimiento + `IdleOnly`; `consented_idle_only()`, `opt_in_active(0..=100) -> Option<Self>`, `active_cap_percent()`, `may_contribute(idle)`, `revoke()`, `credit_for_donated_work(...)`). Tests unitarios `contribution_policy_ocioso_por_defecto_opt_in_y_salida`.
4. **Simulación determinista:** dominio 13 de `scripts/simulate_untrusted_world.py` (ver `docs/SIMULATION_UNTRUSTED_WORLD.md` §13): muestra que `IdleOnly` dona 14 h/día de un perfil 10 h activas + 14 h ociosas (frente a 0,24 h/día de la regla fija del 1 %), que el opt-in es monótono en `0/5/25/100 %`, que el CU es lineal sobre lo donado, que revocar no hace *clawback* y que el piso de Landauer no justifica ningún tope.
5. **Aclaración en `SCALING_SECURITY.md`:** «Sybil 1 %» es una *fracción de atacantes* del modelo de seguridad, no la «Regla del 1 %» retirada; sus cifras no cambian.

## Consecuencias

- Desaparece una afirmación que no se sostenía (número arbitrario + física mal citada) sin perder ningún principio ético ni económico.
- El default protege al usuario (`IdleOnly`: el uso activo no se toca) y la autonomía decide el resto (`opt-in` 0–100 %, sin tope).
- `ContributionPolicy` no cambia la contabilidad `CU` existente: delega en `cu_emitido_rh_milli` y no toca claves, ledger ni receipts.
- Un operador que quiera donar 0 % puede hacerlo (sin consentimiento o `opt-in 0 %`); uno que quiera donar 100 % también (opt-in 100 % con advertencia en la UI).

## Alternativas descartadas

- **Mantener el 1 % con otra justificación:** seguiría siendo un número arbitrario y un tope impuesto.
- **Borrar el histórico de `iter-33` «como si nunca hubiera existido»:** viola la regla epistémica del proyecto (si no está en el `LEDGER` con log y contexto, no existe; y el histórico es la prueba de que el proyecto aprendió).
- **Dejar solo «el usuario decide» sin default:** pierde la protección de batería/uso activo que da `IdleOnly`.

## Referencias

- `docs/ITER33_INFORME.md` §4 (`DEPRECATED`), `LEDGER.md` (`iter-33` e `iter-74`), `SUPUESTOS.md` `S-44`, `docs/SCALING_SECURITY.md` (nota), `crates/moev-core/src/credit.rs` (`ContributionPolicy`), `scripts/simulate_untrusted_world.py` (dominio 13), `docs/ADR-023-fair-cluster-economics.md`.
