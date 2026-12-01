# ADR-003 — Current sign convention (now SPICE-compatible)

> Status: superseded 2026-09-27 — the tool now follows SPICE · 2026-09-18

## Context

Behavioural `B` sources were added as the cheap way to write gm-cells and
op-amp macromodels (`B1 out 0 I = gm*V(in)`). The question was which sign
convention `I = <expr>` should follow.

Measuring the existing elements settled it: in SchemKit an independent
`I` source, a VCCS (`G`) and a CCCS (`F`) all drive their positive current
**into `n1`** (`I1 a 0 1m` into a 1 kΩ resistor gave `V(a) = +1 V`). SPICE does
the opposite for independent current sources (it *sinks* from `n+`). That
measurement is the premise of the 2026-09-18 decision and no longer holds — see
**Superseded**.

## Decision (2026-09-18, superseded)

- `B` sources follow the tool's own convention (positive current into `n1`), so
  `B`, `I`, `G`, `F` are consistent with each other; SPICE-style gm-cell code
  therefore needs `I = -V(a)/R` for a resistor to ground.
- The deviation is documented and asserted by tests that pin the sign.

## Superseded 2026-09-27

The deviation is gone. The reason it was accepted in the first place no longer
holds: a netlist that has to be edited to flip the sign of a current source is
not a netlist anyone can share with a KiCAD/ngspice user, and the Polivoks
fixtures, the reference corpora and the hand-written decks all assume SPICE.

- `I`, `G`, `F` and `B … I=` now push a positive value **from `n1` through the
  element to `n2`**, as in SPICE. `I1 a 0 1m` into a 1 kΩ resistor gives
  `V(a) = -1 V`.
- The convention lives in one constant (`PUSH` in `solver.rs:447`, `= -1.0`),
  applied at 15 stamp sites in DC, transient, the UIC start and AC alike, so it
  cannot drift between analysis types. ADR-003 originally named three tests that
  pinned the old sign; the current coverage is **four** `#[test]` functions —
  `current_source_transient_rc`, `bsrc_can_be_a_resistor`,
  `bsrc_reads_branch_current` and `the_spice_sign_holds_in_the_uic_start_and_in_ac`
  (which loops over five AC decks and three `t=0` decks). The `CHANGELOG` calls
  them "18 tests"; that is a count of assertions, not of `#[test]` functions, and
  the wording has been corrected there too.
- A gm cell is the practical consequence: `B1 out 0 I = gm*V(in)` with a load
  resistor is an inverting stage whose input node is a virtual ground — the
  textbook topology, which the old sign made non-inverting and therefore wrong
  for feedback. Measured 2026-09-29: `V(in) = 1`, `gm = 1m`, `R1 = 1k` →
  `V(out) = -1.000000 V`.

## Consequences

- Netlists are drop-in SPICE-compatible for the sign of current-pushing
  elements, re-measured 2026-09-29 (`I1 a 0 1m` + `R1 a 0 1k` → `V(a) = -1.000000 V`).
  Voltage-type elements (`V`, `E`, `H`, voltage-form `B`) are
  unaffected and always referenced node-to-node.
- One landmine found on the way: the complex helper `Cx::from_polar` rejects a
  negative magnitude and answers NaN, so the sign must be applied to the phasor
  after conversion, never to the magnitude.
