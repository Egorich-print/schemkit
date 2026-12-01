# ADR-002 — Grounds: one reference node, the others stay separate nets

> Status: accepted · 2026-09-18

## Context

The importer mapped every `power:GND*` symbol to the single SPICE node `0`.
Real boards do not work that way: Polivoks-Next-V4 has **GNDA** (25 symbols) and
**GNDD** (7 symbols), joined on the PCB only by the net tie `NT1`. Collapsing
them merged analogue and digital grounds, floated nothing, and produced a
nonsensical merged net (and false "connected" reports for shields and mounting
holes).

Both counts re-verified against the fixture on 2026-09-29:
`rg -o '\(lib_id "power:GND[^"]*"' crates/schemkit-core/tests/fixtures/Polivoks-Next-V4.kicad_sch | sort | uniq -c`
→ `25 power:GNDA`, `7 power:GNDD`.

## Decision

- The **most used ground variant on the sheet becomes node `0`**; other variants
  keep their own net name (`GNDD`) and are joined **only where the schematic
  joins them** — the net tie is modelled as the 1 mΩ resistor it is.
- `no_connect` pins join **no** net (`net = ""`) instead of creating phantom
  single-pin nets. They are reported separately from real floating pins
  (`no_connect_pins` vs `floating_pins` in the CLI).
- Coincident pins without a wire are merged (the union-find registry works on
  coordinates), so direct pin-to-pin contacts (`C10.2 ↔ JackIN1.T`) connect.
- A connector whose *type name* merely contains "Ground"
  (`AudioJack3_Ground_SwitchTR`) is no longer classified as a ground symbol.

## Consequences

- `V(GNDD)` in Polivoks is `0.6 mV` (through `NT1`), which is physically honest.
  Exact value re-measured 2026-09-29 from `--inspect`:
  `6.348693703177294e-07 V` (0.635 mV), on a net of 23 pins.
- The parity check treats `0`/`GND*` nets as ground aliases and matches them by
  membership, so schematic/board naming differences do not raise noise.
- Asserted by `grounds_stay_separate_and_are_tied_by_nt1` and
  `no_connect_pins_create_no_nets` in the Polivoks fixture test.
