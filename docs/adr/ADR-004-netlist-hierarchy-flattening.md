# ADR-004 — Netlist hierarchy is flattened textually, not through a typed IR

> Status: accepted · 2026-09-24

## Context

The reference study (`docs/reference-research/`) counted **33 382 `.subckt`**
definitions and **52 `X` calls / 70 `.lib` calls** across the Micro-Cap corpus,
plus LTspice `.include`/`.lib`/`.global`/parameter semantics. A study of the
five Windows tools recommended a "typed netlist IR with a library resolver" as
the P0 unblocker.

The existing parser is line-oriented: it understands element cards and reads
`.param`/`.model` with a scan, and knows nothing about hierarchy.

## Decision

Keep the line parser and add a **text-level flattening pass** in front of it:

1. resolve `.include`/`.inc`/`.lib file [entry]` (search: the including file's
   directory, then `--lib-path` dirs; cycle detection, duplicate skip),
2. join `+` continuation lines,
3. expand `.subckt`/`X` recursively: formal pins are mapped to the caller's
   nodes, every other node in the body is namespaced per instance
   (`X1__mid`), element names keep their kind letter and gain an instance suffix
   (`R1__X1`), `.model` cards inside a body are namespaced, and `V(…)`/`I(…)`
   references inside expressions and the `F`/`H` sense token are rewritten,
4. substitute global `.param` values into element lines,
5. hand the flat text to the existing parser, returning diagnostics for
   directives/devices we do not implement.

Native Micro-Cap `.cir` containers (INI-like, `[Text Area]` with `Len=`/`Text=`
lines, CP125x bytes) are unwrapped to their SPICE deck first.

## Consequences

- The P0 unblocker landed without a second parser, without new dependencies and
  without touching the solver.
- **Measured correction (2026-09-25):** the native-Micro-Cap path does *not*
  yield circuits. The original 2026-09-24 measurement of 632 `.cir` files found
  none storing a circuit in the `[Text Area]` (460 definitions only, 141 no text
  area, 24 empty, 7 vendor/unsupported); a 2026-09-26 re-count gave
  462/141/24/5. **Re-measured 2026-09-29, and the corpus itself has changed**:
  only 519 `.cir` files are on this disk now (456+176 became 345+174), so those
  splits no longer reproduce. On what is there today, with
  `--lib-path …/MC11/LIBRARY`: 0 circuits, 373 definition-only loads, 146
  rejections (118 "container without a `[Text Area]` netlist", 22 "holds no
  SPICE netlist, only text", 3 unterminated `.subckt`, 2 invalid `.tran`,
  1 unknown component); without `--lib-path`, 303/216. The earlier
  "485/632 decks solve DC" figure counted empty circuits and was withdrawn in
  2026-09-25. The conclusion survives every recount: **no Micro-Cap `.cir`
  yields a circuit**, because the circuits live in graphical `[Comp]`/`[Wire]`
  sections — reading those is a separate importer (roadmap item 12).
- Known ceiling (the reason for the "textual" qualifier): there is no separate
  IR, so error messages and `--netlist-out` show generated names (`X1__R1`), and
  constructs the rewriter does not understand positionally (e.g. `S`/`W`/`J`/`T`
  nodes inside a body) are not renamed. Parameters are numeric-only; `.param`
  expressions and `{}`-expressions in `.model` cards remain open (roadmap item
  9, the `.param` half of it).
- Residual contracts, deliberately accepted for now:
  - **Identifier case is preserved, not normalized.** `.subckt`/formal-pin/model
    lookups are case-insensitive, but two different spellings of the same
    top-level net (`A` and `a`) stay distinct nets, as they already did before
    the loader existed.
  - **A deck is trusted input.** `.include`/`.lib` may read any local file
    (absolute paths and `..` included), exactly like a build system's includes;
    do not run schemkit on an untrusted deck.
  - Generated per-instance names (`X1__mid`) are checked against the net names
    already present in the deck: a collision is a hard error instead of a silent
    short. `to_netlist` de-duplicates names that its own sanitizer would merge
    (`A B` vs `A_B`).
- If diagnostics ever need to be structured (severity, spans, codes) or the
  rewriter needs to know per-device node layouts for unsupported primitives, that
  is the moment to introduce a real IR — the flattening pass is the seam.
