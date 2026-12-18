# PYTHON_DEPS.md — dependencias Python de los scripts del paquete (iter-27 T3)

Los scripts de `scripts/` son Python 3 estándar salvo estas dependencias
pip (NINGUNA opcional — sin ellas el script AVISA y sale con exit 2, no
degrada el resultado):

| Script | Dependencia | Comando | Por qué NO hay fallback |
|---|---|---|---|
| `handoff_anchor_example.py` | `blake3` (pip) + `cryptography` (pip) | `pip install blake3 cryptography` | el anchor_id es BLAKE3-256 canónico compartido con el códec Rust (receipt.rs / moev-handoff): otro hash cambiaría TODOS los digests |
| `handoff_verify_offline.py` | `blake3` (pip) + `cryptography` (pip) | `pip install blake3 cryptography` | ídem: la verificación offline cruza digests con el lado Rust bit a bit (iter-26 T3) |
| `scaling_model.py`, `calculos_moev.py` | (ninguna — stdlib) | — | — |

Verificación del comportamiento sin dependencias (aceptación iter-27 T3):

```bash
python3 -m venv /tmp/v && /tmp/v/bin/pip install cryptography
/tmp/v/bin/python scripts/handoff_verify_offline.py --selftest
# → mensaje con el comando exacto + exit 2 (NO ImportError crudo)
```

Nota: `cryptography` es la primitiva Ed25519 (misma curva que
ed25519-dalek en Rust); `blake3` es el digest canónico del proyecto
(ADR-014). Ambas están en el entorno del sandbox; el usuario que reciba
el paquete debe instalarlas antes de ejecutar el verificador offline.
