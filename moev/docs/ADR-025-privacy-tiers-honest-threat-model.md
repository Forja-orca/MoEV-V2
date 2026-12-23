# ADR-025 — Niveles de privacidad y modelo de amenaza honesto (`Hueco 3`)

- **Estado:** Aceptado (`iter-61`).
- **Contexto:** La especificación v1.0 define `Tier A` (TEE), `Tier B` (split + cifrado + rotación `S-26`) y `Tier C` (transporte estándar). Es necesario alinear el contrato del código con la literatura criptográfica verificada para no sobreprometer privacidad.

## Evidencia científica verificada

1. **`arXiv:2507.16372` (*Depth Gives a False Sense of Privacy*):** incluso las capas profundas o el split de embeddings permiten ataques de inversión de prompts. El particionado por capas *no* garantiza confidencialidad frente al nodo ejecutor.
2. **`arXiv:2606.16461` (*Privacy from Symmetry / ConjFormer*):** la rotación ortogonal secreta requiere `scalar RMSNorm`, conjugación de pesos y fine-tuning; **no es aplicable a GGUFs estándar sin modificar**.
3. **Cifrado en tránsito (`AES-GCM` / `ChaCha20` / TLS 1.3):** protege exclusivamente contra observadores de red o relays, **nunca** frente al nodo que computa sobre las activaciones.

## Decisión

1. **`PrivacyTier::TierA` (fail-closed):** exige quote TEE real verificada (AMD SEV-SNP / Intel TDX / SGX / NVIDIA CC). Sin hardware y verificador real (`tee_attested == false`), `admit_session_tier()` rechaza la sesión con `PrivacyError::TeeUnavailable`. **Prohibido simular atestación TEE.**
2. **`PrivacyTier::TierB` (default honesto):** cifrado en tránsito + particionado + rotación automática de `session_id` cada `50` rondas (`S-26`, `TierBSessionRotator`) + redacción estricta de prompts en logs (`redact_prompt_for_log`). Toda sesión expone `TIER_B_HONEST_DISCLOSURE`.
3. **`PrivacyTier::TierC`:** solo transporte estándar; exposición explícita `TIER_C_HONEST_DISCLOSURE`.
4. **Android (`S-33`):** no dispone de TEE apto para MoE en 2026; máximo honesto = `Tier B`.
5. **Trabajo futuro:** integración real de quotes DCAP/VCEK/NVIDIA CC en hardware TEE y evaluación de modelos conjugados (`ConjFormer`).
