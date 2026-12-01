# SchemKit — Status

> Updated: 2026-09-29 (re-audited against the code, this file and
> `docs/PROJECT_STATE.md` brought back into agreement)
> Living technical detail: `docs/PROJECT_STATE.md`
> The roadmap below is the **only** numbered list; `docs/PROJECT_STATE.md` §Next
> milestone repeats it verbatim. Older revisions of this file and the Obsidian
> notes carried three different lists — that is fixed.

## State: Active

Working end to end: import → solve → measure → compare with the board, from the
CLI and from the desktop UI.

**Verified against real hardware:** the Polivoks-Next-V4 analog-synth schematic
(KiCAD 10, 22 425 lines, 167 components, 61 nets, 338 pins) is a test fixture;
its connectivity is asserted against `kicad-cli sch export netlist` ground truth,
and `schemkit parity` runs against the production `.kicad_pcb` (470 813 B =
0.47 MB; the current board, not the older multi-megabyte revisions) and prints
`PARITY OK - refs, values and nets match`, exit 0.

### Works
- **Hierarchical netlists**: `.include`/`.lib` (with `--lib-path`, cycle
  detection), `.subckt`/`X` with pin mapping and parameters, `+` continuations,
  `.param` substitution, native Micro-Cap `.cir` containers, and loud
  diagnostics for anything unsupported. **Re-measured 2026-09-29 on the corpus
  that is actually on disk: 519 Micro-Cap `.cir` files, and not one of them
  yields a circuit** — with `--lib-path …/MC11/LIBRARY` 373 load their `[Text
  Area]` definitions only (0 components, now reported as "the text area holds
  definitions and no circuit") and 146 fail: 118 "container without a `[Text
  Area]` netlist", 22 "holds no SPICE netlist, only text", 3 unterminated
  `.subckt`, 2 invalid `.tran`, 1 unknown component. Without `--lib-path` 70
  more fail on missing includes. The circuits live in the graphical
  `[Comp]`/`[Wire]` sections, which the importer does not read yet (item 10).
  Definition loading is useful for `.subckt` libraries, not for circuits.
  (The earlier "632 files, 462/141/24/5" split came from a corpus that is no
  longer on this disk; the *conclusion* — zero circuits — reproduces.)

- **KiCAD import** — geometry (rotate-then-mirror), labels, `no_connect`,
  power/ground symbols, multi-unit parts (`U1A/U1B`), pin labels (`3:V+`),
  coincident-pin merging, several grounds kept separate (`GNDA`/`GNDD`).
- **Sources** — DC, `AC`, `WAVE PULSE`/`SINE`/`PWL` (`SINE` needs its full five
  parameters `vo va freq td theta`); `E`/`G` accept `VALUE={expr}` as well as a
  linear gain; `POLY` is reported as unimplemented. A **voltage** source takes
  `DC`, `AC`, a bare value (`V1 a 0 5`) or a transient waveform, with or without
  the `WAVE` keyword; a current source takes the same set.
- **Devices** — R/C/L/V/I, diode, BJT (Ebers–Moll + Early `VAF` + junction
  capacitances `Cje`/`Cjc`/`Cjs` + ohmic `RB`/`RC`/`RE`), MOSFET Level 1
  (Shichman–Hodges with both the linear and the saturation region, body effect,
  λ modulation, `Cgs`/`Cgd`/`Cgb`, bulk junctions `CBD`/`CBS` and the two body
  diodes with `IS`/`PB`), behavioural `B` sources,
  VCVS/VCCS/CCCS/CCVS, a finite-gain op-amp macromodel (`A=2e5`, `RIN=1 MΩ`),
  potentiometer, switch, LED, net tie.
- **Analyses** — DC (Newton + `pnjlim`), transient (backward Euler, charge
  state carried per step for capacitors and BJT/MOSFET junction
  capacitances), AC (complex stamps for C, L and junction capacitances). A deck's
  `.ac` takes `F0 F1 N` (log-spaced) — the SPICE `DEC`/`OCT`/`LIN` keyword form
  is a parse error.
- **Measures** — `.meas` stats/crossings/rise time, AC `SLOPE` (dB/octave),
  transient PSD + band slope with window-leakage and narrow-band warnings.
  `TRIG`/`TARG` must use the *same* signal.
- **Agent CLI** — connectivity queries + JSON, `parity` with a non-zero exit.
- **UI** — real-geometry view, search, pot popover, DC/transient/AC results,
  CSV/netlist export, `Back to <file>` after browsing examples.

### Tests

`cargo test --workspace` → **600 passing**
(303 core (`--lib`), 105 Wave-C integration tests (`wave_c_*.rs`: netlist 39, kicad 30,
measure 18, cli 13, models 3, plot 2), 88 Wave-B (`wave_b_*.rs` + `wave_b_cli` + plot 5),
33 Wave-A (`wave_a_*.rs`), 22 CLI bin, 12 audit-gap (`audit_gaps.rs`), 5 Polivoks fixture,
4 plot (`--lib`), 28 UI backend; **0 doc-tests**).
The next-mission plan lives at `docs/PLAN-next-mission.md` (waves A–E, every
item traceable to a `docs/plan/backlog-0N-*.md` row and a deck with numbers).
Re-measured 2026-10-04 after waves A and B of `docs/PLAN-next-mission.md` landed
(all ten WA-01…WA-10 and all eleven WB-01…WB-11 items). The count moved across the
six-way audit and then across the waves (255 → 282 → 320 → 356 → 358 → 451 → 454 → 600) because
audits, waves and verifier fixes land tests in parallel; these figures are from a tree
nobody is editing.
Refresh it with

```bash
cargo test --workspace 2>&1 | rg -o '^test result: ok\. [0-9]+ passed' \
  | rg -o '[0-9]+' | paste -sd+ - | bc
``` The hierarchy loader additionally survived an independent
code review (`docs/reference-research/hierarchy-review.md`): **3 blockers and 17
majors** (plus 1 minor) were reported; the blockers and majors were closed
2026-09-24–25, the minors partially. Do **not** read "a regression test for each"
into it — §6 of that review still marks several items `partial`.

### Known gaps

Audited against the code on 2026-09-29 (previous pass 2026-09-26); the list
below is what is *actually* missing, worst first. Every silent wrong answer the
audits found has been fixed (see the items marked *сделано* under
**Roadmap**), so nothing here carries a **[silent]** marker: what is left is
either a real modelling gap, a convention deviation, or an input the tool
refuses loudly.

**Solver — several operating points**

- **A behavioural deck whose solution is not unique, or not reachable, is
  reported as non-convergence rather than answered — but a deck that genuinely
  has two roots still gets one of them in silence.** Re-measured 2026-09-29,
  unchanged from 2026-09-27: `B1 n 0 I = if(V(n)>0,1,-1)` with `R1 n 0 1k` has
  **no** solution and the solver says `DC operating point did not converge in
  100 Newton iterations (residual 2.000e3 V)`. A deck that really does have two
  roots under this sign — `if(V(n)>0.2,-1m,1m)` — **silently returns one of
  them** (−1.000000 V), and so does its mirror image; nothing in the output says
  a choice was made. The tool invents no answer, but it also gives no hint that
  a solution exists, and there is no continuation, homotopy or sweep of the start
  value to find or expose the branch. This is the one item under **Next** that
  is about *reporting* rather than *capability*.

**Not modelled**

(Everything that used to be in this list as a silent wrong answer is fixed as of
2026-09-26: `KP` follows SPICE, diode `.model` cards are read, and a card names
the parameters the engine ignores.)

- Op-amp: a finite-gain macromodel (`A=2e5`, differential `RIN=1 MΩ`) whose
  output is hard-referenced to node 0 — no supply rails, GBW, slew, clipping or
  output impedance. It is not reachable from a netlist at all (no `A` element, no
  automatic subcircuit substitution), and a single-supply circuit without a
  ground pin cannot be expressed.
- BJT: `VAF`, `Cje`/`Cjc`/`Cjs`, `RB`/`RC`/`RE`, `TF`/`TR`, the `ISE`/`ISC`
  leakage (exponent `NE`/`NC`, SPICE defaults 1.5 / 2.0), and the `IKF`/`IKR` high-level
  injection (quasi-saturation) are modelled. Not modelled: excess phase (`TF`/
  `TR` are integrated as charge, not as a pole), `VAR` (base-width modulation
  with reverse bias) and `XTB` (temperature).
- MOSFET: the two bulk junctions (drain-bulk, source-bulk) are diodes with the
  card's `IS`/`PB` and carry `CBD`/`CBS` as fixed charges in DC, transient and AC;
  `IS=0` turns the diodes off, and a reverse-biased junction passes the
  saturation current `IS` (not zero). The junction grading (`MJ`/`MJSW`) and `CJ`
  are absent, as are Meyer capacitances and Level 2/3. `LEVEL != 1` is treated as
  Level 1 **with an explicit diagnostic**.
- No temperature model at all: `VT` is the constant `0.02585`, `.temp` is only
  noticed and ignored.
- No noise sources (no `N` element, no `.noise`).

**Input and directives**

- Buses, bus aliases and hierarchical labels are reported as diagnostics, so
  their pins end up on separate nets. **Hidden power pins are still not
  resolved** — but as of 2026-09-27 each one is reported (`hidden power_in pin 3
  (V+) on U1 … is not connected`), so a net that exists only through them is at
  least named. Resolving them to their supply is still open.
- `E`/`G` support `VALUE={expr}`; `POLY(n)`, `TABLE`, `LAPLACE` and `PWL(...)`
  are rejected with a named diagnostic pointing at `VALUE={}`. (`WAVE PWL(t v …)`
  on an independent source is supported and unrelated to `E`/`G`.)
- `.op` is not reported at all: it asks for exactly the DC operating point the
  tool prints with no analysis flag, so a deck that only requests it gets it.
  `.dc` sweeps, `.step`, `.four`/THD, `.tf`, `.noise`, `.disto`, `.ic`,
  `.nodeset`, `.pz`, `.sens` and `.temp` are all noticed and reported as
  unimplemented.
- `.param` values are numeric (`PROJECT_STATE.md`), and substitution into
  *element values* works only as a whole token: `R1 a 0 2*r0` is a parse error
  (`unknown suffix: '*R0'`), while `2 * r0` is two tokens and is not substituted
  either. Inside `B`/`E`/`G` expressions parameters *are* evaluated by the
  expression engine (`B1 out 0 I = gm*V(in)` works), so the limitation is
  element values, not expressions.
- Missing element types: `J` (JFET), `T` (transmission line), `S`/`W` (switches),
  `U` (URC/digital), `A` (XSPICE code model), `N` (noise).
- Only single-letter SPICE unit suffixes are accepted: `2mA` fails with
  `unknown suffix: 'MA'` (loud, not silent). Micro-Cap `[Comp]`/`[Wire]`
  graphical circuits are not read — of the 519 reference `.cir` files on disk
  **none** yields a circuit, because the circuits live in those graphical sections.
- A deck's `.ac` is `.ac F0 F1 N` (log-spaced, `N` points). The SPICE keyword
  form is **not** a hard parse error any more: `dec`/`oct` are translated to an
  equivalent log sweep with the resulting point count named
  (`.ac dec 10 1 1k` → 31 points), and `lin` is refused with a named message,
  because the engine only sweeps logarithmically.
- A **voltage** source takes `DC`, `AC`, a bare value (`V1 a 0 5` loads, per
  decision 02:Q-08(a)) or a transient waveform; a current source takes the same
  set. Both reject a trailing garbage token with a message that lists what is
  supported.
- Unsupported symbols import as an inert `Connector` (`--inspect`/`--nets`), so
  an instrumentation amplifier and a real connector are indistinguishable unless
  the agent also parses `diagnostics`. On the Polivoks fixture that is 27 of 167
  components, including `D1` (BAV99), `FB1` (ferrite bead) and `U5` (AD623).

**Solver**

- Dense Gaussian elimination, `O(n³)` time and `O(n²)` memory (the matrix is
  cloned before elimination, so peak memory is 2·n² doubles), with no sparse
  scaffolding anywhere in the tree. Measured 2026-09-29, **debug** build: a
  2000-node RC ladder ≈ 0.65 s wall / 0.43 s CPU; a 3000-node ladder and a
  10 000-stage 1 GΩ ladder both solve. The wall is memory, not time.
- The pivot test is **scale invariant**: `System::solve` rejects only
  `maxv < f64::MIN_POSITIVE`, i.e. only what elimination cannot divide by. The old
  **absolute** `|pivot| < 1e-15` cut-off was removed on 2026-09-29 during this
  audit — it wrongly called a well-conditioned 1e-15 S system singular and
  aborted CMOS inverter chains whose legitimate pivots are around 1e-28. The
  earlier note in this file, "a chain of MOSFET inverter stages with 10k/20k
  values fails from ~28 stages on", is therefore **void**: re-measured at 11:20,
  a chain that was singular at every size now solves at 10, 20, 28, 40 and 100
  stages. `DC matrix singular` now means a structurally singular column.
- Backward Euler only (no trapezoidal/gear).
- Linearisation is a fixed-point iteration on voltages, and the convergence test
  is `max_delta` on the *limited* junction voltages (`pnjlim`, `junction_limit`,
  the MOSFET gate clamp). The accepted point is self-consistent — a still-moving
  limit would keep the delta large — but a deck with several solutions gets one
  of them silently (see above).

## Roadmap

**This list is the only numbered one.** `docs/PROJECT_STATE.md` §Next milestone
repeats it verbatim; the Obsidian notes and the showcase copy point here.
Each item carries an honest mark and the evidence behind it. Re-audited against
the code on 2026-09-29; the order is **wrong-answer-first**, because a plausible
result with no warning costs more than a missing feature. The Windows-EDA
reference study (`docs/reference-research/INDEX.md`, historical snapshot) is the
source of the capability list.

| # | Item | Mark | Evidence |
|---|------|------|----------|
| 1 | Stop returning silently wrong answers (MOSFET `KP` = SPICE `Kn`, diode `.model` cards, card names unmodelled parameters) | **сделано** 2026-09-26 | `solver.rs:3441` `mosfet_kp_is_the_spice_kn_parameter_and_w_l_do_not_scale_it`; `.model QN NPN(… EG=1.11 XTB=3 M=0.5)` → `not modelled, values ignored: EG, M, XTB` |
| 2 | Honesty for what is already parsed (`.op` accepted, `.dc` reports, non-90° symbol reported) | **сделано** 2026-09-26, частично | `.op` → DC result; `.dc V1 0 5 1` → `warning: '.dc' is recognized but not implemented`; `kicad.rs:1317` rotation diagnostic. A real `.dc` sweep is still missing (→ item 9) |
| 3 | BJT leakage `ISE`/`ISC`, high-level injection `IKF`/`IKR` | **сделано** 2026-09-26, частично | `solver.rs:188-220` card fields, `solver.rs:413-430`, `solver.rs:529`. Excess phase `VTF`/`ITF`, `VAR`, `XTB` still open. The mA figures in the 2026-09-26 CHANGELOG entry are **not reproducible** from the docs — the transcription deck was never recorded |
| 4 | SPICE-compatible sign for the current-pushing elements (`I`, `G`, `F`, `B`) | **сделано** 2026-09-27 | `solver.rs:447` `const PUSH: f64 = -1.0` at 15 sites. `I1 a 0 1m` into 1 kΩ → `V(a) = -1.000000 V` (ADR-003 superseded) |
| 5 | MOSFET bulk capacitance and body diode | **сделано** 2026-09-27, частично | `CBD`/`CBS` bulk-referenced charges; two body diodes with the card's `IS`/`PB`. Meyer capacitances and Level 2/3 still open |
| 6 | Say something when a deck has several operating points (report, continuation, homotopy, start-value sweep) | **не начато** | `if(V(n)>0.2,-1m,1m)` + `R1 n 0 1k` → `V(n) = -1.000000 V`, no warning; no continuation code in `solver.rs` |
| 7 | KiCAD bus/bus-alias/hierarchical-label connectivity; resolve hidden power pins to their rail | **частично** (reported, not resolved) | `kicad.rs:1261-1262`, `kicad.rs:1972` test. Neither is connected |
| 8 | Op-amp macromodel with supply rails, GBW, slew and clipping, reachable from a netlist (`A` element or automatic subcircuit substitution) | **не начато** | `project.rs:544-560` is a fixed `A=2e5` VCVS + `RIN` resistor; `A1 out 0 lmt vcc` → `unknown component 'A'` |
| 9 | `.dc` sweep, `.step`, `.four`/THD, `.tf`, `.noise` | **не начато** | all eleven unimplemented directives verified reported as `recognized but not implemented` |
| 10 | `E`/`G`: `POLY(n)`, `TABLE`, `LAPLACE`, `PWL(...)` | **не начато** | `E1 out 0 POLY(2) …` → `E POLY(...) is not implemented yet; use E VALUE={expr} or a B source`; same for `TABLE`, `LAPLACE`, `PWL(...)`. `VALUE={…}` **сделано**. Отдельно от фич: неотловленные хвосты (`TEMP=`, мусор) молча роняются — это уже не роадмап, а пункт плана WA-01 |
| 11 | LTspice `.asc` topology importer | **не начато** | no `asc` code anywhere in `crates/`; the "4 259 example schematics" corpus of the 2026-09-24 snapshot is not on this disk, so the number is not re-checkable |
| 12 | Micro-Cap `[Comp]`/`[Wire]` graphical circuits — the only route to any reference circuit | **не начато** | 519 `.cir` re-measured 2026-09-29: 0 circuits. `[Comp]` is not read anywhere |
| 13 | Sparse LU solver (the pivot-scaling half was **сделано** 2026-09-29: the absolute `1e-15` cut-off is gone, `System::solve` now rejects only subnormals) | **частично** | no `sparse`/`CSR`/`CSC` symbol in the tree; `mna::System::solve` is still dense Gaussian elimination. A 2000-node RC ladder ≈ 1.41 s wall / 0.47 s CPU in a debug build; a 10 000-stage 1 GΩ ladder no longer returns in useful time |
| 14 | UI: editable schematic canvas (place/move/rotate, draw wires) feeding the project JSON | **не начато** | only the potentiometer is editable; `App.svelte:73` re-runs on a 170 ms debounce for pots only |

Items that were on older lists and are **done**, so they are not roadmap items any
more: full KiCAD v8 instance geometry (pin rotation resolved from `lib_symbols`,
ADR-001); the hierarchy loader itself (ADR-004, 2026-09-24); `.op`/`.dc`/non-90°
diagnostics (item 2).

Deliberately last: performance (13) and the editable canvas (14). The solver is
fast enough to a few thousand nodes even in a debug build, and correctness bugs
cost more than speed.
