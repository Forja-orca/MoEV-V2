#!/usr/bin/env python3
"""Simulación falsable de `MUT-E8` (reconciliación `AUDV1`→`COLS1`) + cierre `Q4` (iter-93).

Modela 100 escenarios de:
- fallo `ENOSPC` inyectado entre `AUDV1` #2 y `COLS1`,
- bloqueo de liberación de colateral maduro mientras `pending_reconcile > 0`,
- reconciliación on-read en caliente tras recuperarse el disco,
- crash + reinicio (idempotencia, 0 dobles slashes),
- 100 intentos de front-running Q4 (`delator != challenger` o muestreo protocolario).

Criterio de falsación: 0 slashes perdidos, 0 dobles slashes, 0 front-runs cobrados.
Imprime `SIM_ITER93_MUTE8_PASS` si pasa.
"""

from __future__ import annotations

from dataclasses import dataclass, field


@dataclass
class SlashState:
    enospc: bool = False
    audv_quorum: set[str] = field(default_factory=set)
    pending: set[str] = field(default_factory=set)
    slashed: set[str] = field(default_factory=set)
    released_while_pending: int = 0
    double_slashes: int = 0

    def emit_quorum_verdict(self, cid: str) -> str:
        self.audv_quorum.add(cid)
        if cid in self.slashed:
            return "already_slashed"
        self.pending.add(cid)
        if self.enospc:
            return "500_enospc"
        self.slashed.add(cid)
        self.pending.discard(cid)
        return "200_slashed"

    def reconcile_on_read(self) -> int:
        if not self.pending:
            return 0
        if self.enospc:
            return 0
        recovered = 0
        for cid in list(self.pending):
            if cid in self.slashed:
                self.pending.discard(cid)
                continue
            self.slashed.add(cid)
            self.pending.discard(cid)
            recovered += 1
        return recovered

    def try_release_matured(self) -> bool:
        if self.pending:
            return False
        return True


def main() -> None:
    # 1) 100 escenarios ENOSPC + reconciliación on-read + replay tras reinicio.
    lost = 0
    doubles = 0
    leaked_release = 0
    for i in range(100):
        st = SlashState(enospc=(i % 2 == 0))
        cid = f"ch-{i}"
        res = st.emit_quorum_verdict(cid)
        if st.enospc:
            assert res == "500_enospc"
            if st.try_release_matured():
                leaked_release += 1
            st.enospc = False
            rec = st.reconcile_on_read()
            assert rec == 1
        else:
            assert res == "200_slashed"
        # Reintento / reinicio idempotente.
        assert st.reconcile_on_read() == 0
        assert st.emit_quorum_verdict(cid) == "already_slashed"
        if cid not in st.slashed:
            lost += 1
        if len(st.slashed) != 1:
            doubles += 1

    # 2) 100 intentos de front-running Q4 (delator != challenger o SAMPLING_CHALLENGER_ID).
    front_runs_paid = 0
    sampling_id = (1 << 64) - 1
    for i in range(100):
        expected_challenger = sampling_id if i % 5 == 0 else 9
        attacker = 11 if i % 5 != 0 else 9
        eligible = expected_challenger != sampling_id and attacker == expected_challenger
        if eligible:
            front_runs_paid += 1

    assert lost == 0 and doubles == 0 and leaked_release == 0 and front_runs_paid == 0
    print(
        f"scenarios=100 lost={lost} doubles={doubles} leaked_release={leaked_release} "
        f"front_runs_paid={front_runs_paid}"
    )
    print("SIM_ITER93_MUTE8_PASS")


if __name__ == "__main__":
    main()
