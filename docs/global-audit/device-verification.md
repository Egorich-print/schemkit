# Numerical verification of the device models (2026-09-25 night session)

Independent check of the non-linear models after the night's fixes. The verifier
built its own harness against the public `schemkit_core` API and re-derived the
expected numbers from scratch (independent DC roots, a NumPy complex-MNA solve
and a separate backward-Euler charge model) instead of trusting the engine's own
formulas. The project source was not modified by the verification.

| # | Check | Verdict | Reference → schemkit |
|---|-------|---------|----------------------|
| 1 | BJT with `RE`: `Vbe = Vbias − Ic·(RE_ext+RE)`, `Vbe = Vt·ln(Ic/Is)` | PASS | `Ic` 84.0061885 → 84.0041012 µA (2.1e-6 rel), internal `Vbe` equal to 2.2e-16 |
| 2a | BJT `TF`/`TR` in AC (`C = TF·gpi`, `TR·gmu`) | PASS | 30 MHz gain 28.3676398 (no TF) → 18.0248347 (TF=10 n), agreement 2e-16; saturated `TR=10 µs` 0.05715098 → 0.02651226 at 1 MHz |
| 2b | BJT `TF` stored charge delays turn-off | PASS | base 0.7611284247 V right after the drive falls, 0.6897413443 V after 4 ns; `TF=0` gives ~1e-13 V |
| 3a | MOSFET terminal currents with `RD`/`RS` | PASS | `Id` through the load, `RD` and `RS` equal to 2.5e-15 rel |
| 3b | MOSFET operating point `beta/2·vov²·(1+λ·vds)` | PASS | `Vd` 3.003990028 V, 4.9e-15 rel |
| 3c | MOSFET body-effect threshold shift | PASS | 0.3353135052 → 0.3353135052 V, 6.2e-15 rel |
| 4 | Terminal-current invariant (BJT three-terminal KCL, MOSFET `Id = −Is`) | PASS | BJT residual 1.0e-17 A, MOSFET 2.5e-18 A |
| 5 | A source without an `AC` keyword must not drive the sweep | PASS | max AC magnitude 0 without `AC`, 28.3676398 with `AC 1` |
| 6 | Transient starts at the operating point, `uic` from rest | PASS | 5 V vs 5 V (OP), 0 V vs 0 V (UIC) |

## Defect found by the verification (fixed)

**P1 — the `t = 0` sample ignored the operating point for nonlinear devices.**
The operating-point start seeds the stored state and the Newton guesses, but
the first sample was still produced by the initial-condition solve, which models
diodes/BJTs as open and MOSFETs at an arbitrary `VTO+0.1` gate bias. A saturated
BJT therefore reported `Vb = 1.0 V, Vc = 5.0 V` at `t = 0` while its DC
operating point is `Vb = 0.7722 V, Vc = 0.0373 V`; the first timestep is
correct. `t = 0` is now the converged DC solution vector itself, and
`solver::tests::transient_first_sample_is_the_operating_point_with_devices`
pins it for a BJT and a MOSFET.

## Two findings that were not defects

- **P2**: the verification task's own formula used the external `Vb − Ve` with
  the full 110 Ω. With `RE` present the external base-emitter voltage and the
  intrinsic junction voltage are different by design (`schematic::Component::
  bjt_nodes`), and the engine's intrinsic voltage is the correct one.
- **P3**: the literal invariant `Ic = −Ie` is wrong for a BJT — `Ie = −(Ib+Ic)`,
  so the emitter current includes the base current. The engine's terminal
  currents sum to zero exactly; the verifier's corrected invariant passes.
