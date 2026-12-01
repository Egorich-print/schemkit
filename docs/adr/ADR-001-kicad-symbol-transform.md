# ADR-001 — KiCAD symbol placement: rotate first, mirror afterwards

> Status: accepted · 2026-09-18

## Context

`place_pin` transformed library pins into sheet space by applying `(mirror x|y)`
in *library* coordinates and only then rotating by `(at … <angle>)`. Most parts
are unaffected (a resistor is symmetric), so the bug hid for a long time.

It surfaced when the connectivity of a real board was compared with
`kicad-cli sch export netlist`: mirrored + rotated symbols landed on the wrong
pins — potentiometer ends `1`/`3` swapped (`RV1.1` reported on −12 V instead of
+12 V), and `Q1` (BC847) fell off its wires entirely, producing nine false
"floating pin" findings.

## Decision

Transform in the order KiCAD uses: **rotate the library point, then mirror in
sheet space** (negate the relative `dx`/`dy` after rotation).

Ground truth for the check came from the file itself: the pin at `(194.31, 38.1)`
is wired to a `power:-12V` symbol, which is `RV1` pin **3**, fixing the sign of
the transform.

## Consequences

- Mirrored/rotated potentiometers, transistors and jacks connect correctly.
- `crates/schemkit-core/tests/polivoks.rs` asserts `0` falsely floating pins and
  the exact nets of `RV1`/`Q1`/`TP11`, so this cannot silently regress.
