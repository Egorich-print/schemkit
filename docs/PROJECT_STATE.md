# SchemKit Project State

**Date**: 2026-09-29 (re-audit: every number below re-measured, roadmap unified
with `../STATUS.md`)
**Status**: MVP Operational — engine, CLI, KiCAD import, plot, and a full Tauri v2 + Svelte desktop UI (schematic preview, all analyses, charts, exports) build and pass tests

This file is the **single source of truth for what the engine does today**.
`../README.md` summarises it; where they disagree, this file wins.

## What SchemKit is
A local, Rust-based SPICE-style circuit simulator. Input formats: SPICE-like
netlist (`.cir`), SchemKit project JSON (`.skproj`), or native KiCAD schematic
(`.kicad_sch`, and `.sch` **as an extension alias only** — the content must be a
KiCAD 6+ `(kicad_sch …)` document; a KiCAD 5 legacy sheet is not parsed).
Output: text/CSV/JSON results and SVG plots.

## Workspace layout
- `crates/schemkit-core` — graph, netlist, MNA solver, analyses, formats, units
- `crates/schemkit-cli` — command-line driver (headless + human-readable + export)
- `crates/schemkit-plot` — small SVG chart renderer (linear + log-x)
- `crates/schemkit-ui` — Tauri v2 + Svelte desktop app (file open → analyze → plot)

## Implemented
### Components
- Resistor, Capacitor, Inductor, Voltage Source, Current Source, Diode (Newton-Raphson), Ground.
  A **voltage** source takes `DC`/`AC` (`V1 a 0 DC 5`), a bare value
  (`V1 a 0 5`) or a transient waveform, with or without the `WAVE` keyword; a
  current source takes the same set (`I1 a 0 1m` works). The bare form was
  accepted deliberately, by decision 02:Q-08(a), which removed the asymmetry
  rather than documenting it.
- Controlled sources: **VCVS** (`E`), **VCCS** (`G`), **CCCS** (`F`), **CCVS** (`H`) — full voltage/current-controlled voltage/current source quartet (current-controlled sense through a named voltage source).
- Time-varying sources via `SourceWaveform` enum: `Dc`, `Pulse{v1,v2,td,tr,tf,pw,period}`, `Sine{vo,va,freq,td,theta}`, evaluated per-step with `at(t)` — supported on **both** voltage and current sources. `SINE` needs all five parameters (`WAVE SINE 0 5 1k` → `SINE needs 5 params`); `PULSE` needs seven; `PWL(t v …)` is variadic.
- Current sources carry `ac_mag` + `wave` (symmetric with voltage sources).
- **LED** (`Led`): a diode with a ~1.9 V forward drop (IS=1e-18, N≈2, i.e. `VT=0.0517`).
- **Op-amp macromodel** (`OpAmp`): differential input resistance `RIN` (1 MΩ) plus a VCVS `V(out) = A·(V+ − V−)` with finite gain A=2e5, output referenced to ground — so op-amp circuits solve in DC **and** AC. Both defaults are read from the symbol's params with those fallbacks (`project.rs:545,558`). Verified with the TL072 in the Polivoks fixture: three TL072 packages (`U1`, `U2`, `U4`) give six modelled units `U1A/U1B/U2A/U2B/U4A/U4B`; their `C` power units import inert with a diagnostic, which is expected. Instrumentation amplifiers such as AD623 are **not** supported: `U5` and `U3` in the fixture both import inert with a diagnostic. The output is hard-referenced to node 0, so a single-supply circuit without a ground pin cannot be expressed, and there is no `A` element or automatic subcircuit substitution, so the macromodel is unreachable from a netlist. (No supply clipping / GBW yet — see limitations.)
- **Connector** (`Connector`): jacks, USB-C, test points, switches, jumpers — drawn with their pins but not modeled electrically. 0 Ω net ties map to a 1 mΩ resistor (real connection).
- **Potentiometer** (`Potentiometer`): full 3-terminal A–W–B model — compiles to two resistors `R·(1−w)` (A–W) and `R·w` (W–B), where `w` is the wiper position. KiCAD taper values like `B100k` / `B->A100k` parse to 100 kΩ. Verified equal to the equivalent resistor divider by test.
- **Switch / button** (`Switch`): like a jumper; conducts (≈1 mΩ) when closed, nothing when open. Toggled by clicking it in the UI.
  - Wires and symbol outlines use `vector-effect="non-scaling-stroke"` so connectivity stays visible at any zoom; net-coloured wires/pins make the topology readable.
  - **Real CAD symbol rendering**: KiCAD library graphics (rectangle / polyline / circle / arc, transformed by rotation + mirror, plus pin stub lines) are imported per component, so the app draws the *actual* symbol — op-amps, USB-C, audio jacks, rotary switches, regulators, transistor, LED, test points — not generic boxes.

- **`Bjt`** — bipolar transistor, Ebers–Moll transport model (`Is`, `BF`, `BR`, NPN/PNP) with the Early effect (`VAF`), ohmic parasitics (`RB`/`RC`/`RE` behind intrinsic nodes), junction capacitances (`Cje`/`Cjc`/`Cjs`) and transit charges (`TF`/`TR`); solved with the same Newton loop as the diode plus SPICE-style junction limiting (`pnjlim`); One deviation from SPICE3f5 is deliberate: the base-charge factor's Early term is the
  engine's own `1 + Vce/VAF` rather than SPICE's `1/(1 - Vbc/VAF - Vbe/VAR)`
  (there is no `VAR`). The size of that deviation was quoted before as "about
  0.15 mV of `Vbe` and up to 7 % of `Ic` with `IKF`" — **not re-measurable from
  this repository**, because the transcription deck it came from was never
  recorded; treat the number as unverified. The roll-off part (`q2 = cbe/IKF + cbc/IKR`,
root form) and the division scope (`qb` divides only the transport pair, so beta
falls in quasi-saturation) follow `bjtload.c`. AC linearizes the junction at the DC
operating point (`gm`, `gpi`, `gmu`, `goc`); the finite-difference conductances used
when a card sets a leakage or injection parameter are accurate to ~3e-8 in the
normal region. Leakage `ISE`/`ISC` (exponent `NE`/`NC`, SPICE defaults 1.5 / 2.0 — *not* `NF`/`NR`, which belong to the transport pair) and high-level injection `IKF`/`IKR` (base charge `q1·(1 + √(1 + 4·q2))/2`, `q2 = cbe/IKF + cbc/IKR`) are modelled since 2026-09-26, with the collector current carrying `-cbc/BR - cbcn` as in `bjtload.c`; when any of them is active the four conductances come from a central difference of the same current function, so the Jacobian cannot drift from the model. Not modelled: excess phase (`VTF`/`ITF`), `VAR`, `XTB`.

- **`Behavioral`** — behavioural (B) source: `I = <expr>` or `V = <expr>` over node voltages and voltage-source currents. Expressions support engineering numbers (`2m`, `1k5`), `V(a)`, `V(a,b)`, `I(Vname)`, `+ - * / ^`, comparisons, `pi`, `.param` names and `abs sqrt exp ln log sin cos tanh min max if`. The solver linearizes it by finite differences (few nodes), so Newton handles linear *and* nonlinear expressions; AC uses the same gradient as the small-signal model. This is the cheap route to OTA/gm-cell and op-amp macromodels without `.subckt`.
  - Sign convention: a positive value drives current **from n1 to n2 through the source**, exactly as in SPICE, and `I`, `G` (VCCS), `F` (CCCS) and `B … I=` all follow it (ADR-003, since 2026-09-27). Voltage-type elements are referenced node-to-node and are unaffected.

### Analyses (`solver`)
- DC operating point (MNA + Newton-Raphson for diodes; floating branch current extraction).
- Transient (Backward Euler implicit, time-varying sources, energy-storage initial conditions, **diode companion model + per-timestep Newton iteration**).
- AC small-signal sweep (complex MNA; magnitude & phase per node).
- **GMIN fallback**: singular systems (floating nodes with no DC path to ground) are retried with a small conductance to ground, mirroring SPICE — applied to **DC, transient and AC**.
- **Operating-point consistency**: DC result fields carry the *converged* junction/terminal voltages, not the internally limited Newton guesses, so AC conductances describe the bias the circuit is actually in. A regression test checks the BJT AC solve against an independent complex-MNA reference and the MOSFET `gds` against `beta/2·vov²·λ`. Since 2026-09-27 every MOSFET conductance is also checked against **SPICE's own closed forms** in both regions, because a finite difference of the model against itself only proves self-consistency — a wrong formula is consistent with its own derivative, and that is where two of the defects lived. Seven in the end: **no linear (triode) region at all**, a missing `KP` in the linear `gds`, a saturation `gds` of `lambda*Id` instead of `lambda*KP/2·vov²`, a `gmb` with the wrong sign, conductances flipped with the polarity (a common-source PMOS stage measured a positive gain and did not invert), a reversed branch whose chain rule dropped `gmb`, and a body effect switched off for a forward-biased bulk — which cost 20 % of the current at `Vbs = +3 V` and forced `gmb` to zero at `Vbs = 0`, the commonest bias of all. (A separate eighth defect, the PMOS threshold not flipping with the polarity, is in the `CHANGELOG` 2026-09-27 entry.) One thing is deliberate: `gds` is *not* the exact derivative of the `Id` the model reports, because ngspice's `mos1load.c` mixes a modulated first term with an unmodulated `lambda` term in the linear region and reports the unmodulated value in saturation. Matching ngspice line for line is worth more than internal tidiness, and the test pins SPICE's own expression.
- **Junction limiting + convergence contract**: diode and BJT junction voltages are limited with SPICE-style `pnjlim` before each Newton step, the exponential is clamped, and a non-converged operating point is an **error** with the residual — never a silently wrong "last iterate" (this used to return 4.447 V for a 10 V/1 Ω diode instead of 0.772 V).
- **Inductors in AC**: the reserved branch unknown is completed with `V(a) − V(b) − jωL·I = 0`, so RL/RLC/LC circuits analyse instead of reporting a singular matrix; DC keeps the short, transient keeps the backward-Euler companion.
- **`preflight()`** rejects what cannot be modelled honestly before any stamping: non-positive `IS`/`BF`/`BR`, non-positive `W`/`L` on a MOSFET, negative R/C/L, non-finite values and out-of-range node indices. `0 Ω` is treated as a short (1 nΩ), which is what SPICE decks mean by it, instead of producing `NaN`.
- **MOSFET Level 1**: `M` devices with `NMOS`/`PMOS` model cards, Shichman–Hodges core with **both the linear and the saturation region**, the terminal swap a real device does when the netlist "drain" is the lower potential pin, body effect (SPICE's `sarg`, including the linearised continuation above `Vbs = 0`) and λ modulation, two body junctions that are real diodes with SPICE's own law `IS*(exp(v/vt)-1)` — `PB` is the body-effect knee, not a junction voltage — with the anode on the body side for an NMOS and junction limiting in DC and in every transient step, the Newton companion in DC/transient, small-signal stamps (gm/gds/gmb) in AC, explicit `Cgs`/`Cgd`/`Cgb` charge in AC and transient, ohmic `RD`/`RS` behind intrinsic drain/source nodes, and an operating-point report per transistor (`vgs`, `vds`, `vbs`, `gm`, `gds`, `gmb`). The terminal rows conserve current exactly: the gate and bulk draw nothing and the source mirrors the drain. A card with `LEVEL != 1` is *treated as Level 1 with an explicit diagnostic*, not rejected (the engine has no other level to fall back to). No Meyer capacitances (they need a charge-based model, not just a small-signal `C(V)`) and no subthreshold conduction; the bulk junctions and their `CBD`/`CBS` charges are modelled (see the limitations list).
- **BJT Early effect, capacitances and ohmic parasitics**: `VAF` feeds `goc` in DC, AC and transient; `Cje`/`Cjc`/`Cjs` are charge state in transient and `jωC` stamps in AC; `TF`/`TR` integrate as stored base charge. `RB`/`RC`/`RE` put the junctions on intrinsic nodes (an unspecified parasitic is a short) in DC, AC and the transient, and are written back as explicit resistors by `to_netlist`.
- **Transient charge state is physical history**: capacitor and junction charges advance only *after* a step converges. Updating them inside the Newton loop made the right-hand side move under the iteration and overdriven BJT stages diverged instead of solving.
- **Behavioural sources in AC** are linearized over every reference they use — node voltages *and* branch currents (of independent *and* dependent sources) — at the DC operating point, so a `B` source that reads `I(Vx)` behaves like the equivalent `F` element in both DC and AC.
- **Transient grid**: `tstep` is honoured; when `tstop/tstep` is not an integer the step is stretched slightly (by <1 step) so the last sample lands exactly on `tstop`. A Newton step that does not converge is an error, not a silent last iterate.
- **Result finiteness**: every solver checks its own result and returns an error instead of handing out `NaN`/`inf`; `parse_value` rejects overflow, so `1e309` is a parse error rather than a poisoned matrix.
- **AC stimulus injection**: an AC sweep can inject a 1 A (AC) current into a chosen net, so schematics that only carry DC sources still yield a meaningful Bode plot. A source without an `AC` specification has an AC magnitude of **0** (SPICE behaviour): `V1 in 0 DC 5` biases the circuit and does not drive the sweep.

### Formats / I/O
- `netlist` — parse + serialize (`.cir`), incl. `WAVE PULSE`/`WAVE SINE`/`WAVE PWL(t v …)`, `E`/`G`/`F`/`H` controlled sources and `E`/`G ... VALUE={expr}` (the expression form reuses the behavioural-source machinery). `E`/`G` `POLY(…)`, `TABLE`, `LAPLACE` and `PWL(…)` are each rejected with a message pointing at `VALUE={…}`; `VALUE={…}` itself works (`E1 out 0 VALUE={2*V(a)}` → `V(out) = 2.000000`).
- **Sweep directives: three numbers, or a keyword the sweep can honour.** `.tran TSTEP TSTOP` and `.ac F0 F1 N` (log-spaced, `N` points, `0 < f0 < f1`, `N > 1`) are the native forms. `.ac dec`/`.ac oct` are translated to the equivalent log sweep with the point count named (`.ac dec 10 1 1k` → 31 points, ngspice's own arithmetic); `.ac lin` is refused by name, since only a log sweep is implemented. All forms reject degenerate bounds instead of hanging.
- `netlist` — **hierarchical loader** (`load_file`/`load_text`): `.include`/`.inc`/`.lib file [entry]` resolved relative to the including file plus `--lib-path` dirs (cycle-detected, duplicates skipped), `+` continuation lines joined, `.subckt`/`X` instantiated recursively (formal pins mapped, formal parameters substituted with `.subckt` defaults and `X ... k=v` overrides, per-instance internal node/component/model names, `I(V…)`/`V(…)` references inside bodies rewritten, recursion rejected), global `.param` values substituted into element lines, and **native Micro-Cap `.cir` containers** (INI file with `[Text Area]`, `Len=` or `Text=` lines, non-UTF-8 (CP125x) bytes, decoded lossily so the ASCII deck survives) unwrapped to their SPICE deck. Unsupported constructs are returned as diagnostics instead of being dropped silently. See ADR-004.
- `project` — `Project`/`ProjectComponent`/`ComponentKind`/`Wire`, `compile()` → `Schematic`, JSON round-trip. Carries optional CAD geometry: `ProjectComponent.pin_pts` (absolute pin coordinates) and `Project.sketch` (wire segments `[x1,y1,x2,y2]`), both `#[serde(default)]`.
- Netlist: `B<name> n+ n- I = <expr>` (or `V = <expr>`) and `.param name=value`; the expression is re-emitted with parameters inlined, so behavioural netlists round-trip.
- Netlist: `Q<name> <c> <b> <e> <model>` plus `.model <name> NPN|PNP(IS=.. BF=.. BR=.. VAF=.. CJE=.. CJC=.. CJS=.. RB=.. RC=.. RE=..)` (ohmic parasitics included; `to_netlist` writes them as explicit resistors so the deck re-parses to the same circuit) and `M<name> <d> <g> <s> <b> <model>` plus `.model <name> NMOS|PMOS(LEVEL=.. VTH=.. KP=.. LAMBDA=.. GAMMA=.. PHI=.. W=.. L=.. CGS=.. CGD=.. CGB=.. CBD=.. CBS=.. IS=.. PB=.. RD=.. RS=..)` (parsed and re-emitted, so transistor designs round-trip).
- `kicad` — native KiCAD S-expression parser. Transistors (`Transistor_BJT:*`, `Q*`) are matched by pin *name* (B/C/E, package-independent) and PNP/NPN is inferred from the symbol name (`PNP`, BC857, 2N3906, …) with generic small-signal defaults (`IS=1e-14`, `BF=200`, `BR=2`). Supports KiCAD 7 flat, KiCAD 8 nested `instances/project/symbol`, and **KiCAD 9/10** placed symbols whose pins carry only UUIDs: pin geometry is resolved from `lib_symbols` and transformed into sheet space (rotation 0/90/180/270 + `mirror`, library Y-axis inverted). Connectivity via a coordinate registry + union-find (coincident pins with no wire are merged); **net/global-label resolution (incl. mid-wire labels)**. Geometry uses KiCAD's own order — **rotate first, mirror afterwards in sheet space** (the earlier mirror-then-rotate order put 90°/270°+mirror pins on the wrong side: pots, transistors). Grounds: the **most used ground symbol becomes SPICE node `0`**, other variants keep their name (e.g. `GNDD`) and are joined only where the sheet joins them (a net tie). Pins under a `no_connect` cross are **excluded from nets** (they used to invent phantom single-pin nets). Symbols are matched by pin *number*; multi-unit parts get KiCAD unit letters (`U1A`/`U1B`) so references stay unique, pins expose `number:name` labels, and classification no longer mistakes a connector whose *type name* contains "Ground" (analog audio jacks) for a ground symbol. Symbols that are not recognized still stay on the sheet (drawn as inert connectors) instead of being dropped — e.g. the `PS-22F03BU-250G` slide switch `S1` and the `BC847` transistor `Q1`. Power symbols are modeled correctly: `power:GND*` → reference net `0`; rails (`+12V`, `-12V`, `+5V`, `+3V3`, ...) become **named nets** and are additionally idealized as DC voltage sources (one per unique rail) so the operating point is meaningful even when the real supply circuitry is unsupported; `PWR_FLAG` is ignored.
- Multi-unit symbols (e.g. the dual TL072) are handled by `unit`-filtering the library pins.
- Classification maps `Amplifier_*`/`+`/`-` pin symbols → **op-amp**, `*LED*` → LED (anode/cathode by pin name), `Connector`/jack/USB/testpoint/switch/jumper/regulator/DC-DC → **connector**, `NetTie` → 1 mΩ resistor, BJT symbols → **BJT** (NPN/PNP by symbol name). Ferrite beads and instrumentation amps are *reported as unsupported* and drawn inert — they are not silently turned into resistors or op-amps. 0 Ω parts are guarded. On the Polivoks fixture that leaves **27 of 167 components** as `connector`: the 12 test points, 4 regulators/DC-DC (`U_LDO±1`, `PS1`), 2 audio jacks, `USB1`, `S1`/`SW1`, `JP_Triple_1`, the two AD623s (`U3`, `U5`), `FB1` and `D1` (BAV99).
- `results` — `DcReport`/`TransientReport`/`AcReport`, CSV export, magnitude/phase series.

### CLI (`schemkit-cli`)
- Input dispatch by extension: netlist, `.skproj`, `.kicad_sch`/`.sch`.
- Output: terminal text, `--csv`, `--json`, `--plot <svg>`, `--netlist-out`.
- `.tran`/`.ac` directives parsed from netlist; degenerate bounds (`tstep<=0`, `f0>=f1`, absurd step counts) are rejected with a diagnostic instead of hanging or panicking.
- `--lib-path DIR` (repeatable): extra search directories for `.include`/`.lib` (e.g. Micro-Cap's `LIBRARY/`). Loader diagnostics are printed to stderr as `warning:` lines.
- **Connectivity queries (no simulation, agent/tooling friendly)** — see below.

#### Connectivity queries (for AI agents / scripts)
Binary: `cargo run -p schemkit-cli -- <file> [query]`, or `./target/{debug,release}/schemkit <file> [query]`.
Queries exit immediately (they do not run DC/tran/AC); DC is solved best-effort only to attach node voltages and a failure never blocks a structural query.

| Flag | Output |
|------|--------|
| `--inspect` | full connectivity as JSON on stdout: `file`, `title`, `counts{components,nets,pins}`, `components[{ref,kind,value,synthetic,pins[{pin,net}]}]`, `nets[{name,pins,voltage}]`, and `issues{floating_pins,no_connect_pins}` |
| `--connectivity-out FILE` | write that JSON to a file instead of stdout |
| `--nets` | one line per net: name, pin count, voltage, and the list of `REF.pin` |
| `--net NAME` | one net (exact, else case-insensitive substring) with its pins and voltage |
| `--part REF` | one component (exact, else case-insensitive substring) with `pin label -> net` and voltages |
| `--find TEXT` | components and nets whose ref/kind/name contains TEXT |

`--net` and `--part` both fall back from an exact match to a case-insensitive
substring, and both **exit 1** when the query is empty or ambiguous, with the
reason on stderr. Measured on the Polivoks fixture 2026-09-29:
`--net "HP Out"` → exit 0; `--net gndd` → `GNDD`, exit 0; `--net zzz-nope` →
`no net matches 'zzz-nope'`, exit 1; `--part U5` → exit 0; `--part U1` →
`ambiguous component 'U1': U1B, U1A, U1C`, exit 1. An agent can therefore trust
the exit code, but must parse the string to tell "not found" from "ambiguous".

And a separate sub-command for the schematic ↔ board sync check:

```bash
schemkit parity Polivoks-Next-V4.kicad_sch Polivoks-Next-V4.kicad_pcb [--json FILE]
```

It prints refs/values/net-membership differences and exits `1` when they differ (so it can gate CI).

Pin labels are `"<number>:<name>"` (e.g. `3:+`, `A4:VBUS`) or just the number when the library pin has no name.
Multi-unit symbols get KiCAD unit letters (`U1A`, `U1B`), so references are unique and SPICE element names never collide.
`issues.floating_pins` = pins alone on a net with no `no_connect` cross (worth investigating); `issues.no_connect_pins` = pins intentionally left open in KiCAD.

#### `parity` — schematic ↔ board sync check
- `schemkit parity <a.kicad_sch> <b.kicad_pcb> [--json FILE]` compares **references**, **values** and **net membership** (per `REF.pin` / `REF.pad`) and exits non-zero when they differ, so it can gate a CI/pre-commit step.
- Board reader: `.kicad_pcb` footprints (`property`/`fp_text` reference + value) and every pad's net; no PCB editor features are needed.
- Normalisation that keeps the report signal-only: KiCAD's unit letters (`U1A`/`U1B`/`U1C` = one board footprint `U1`), `0`/`GND`-style reference grounds on each side, `/sheet/net` prefixes, `33pF` ≡ `33p`, `10k` ≡ `10000`, and auto-generated net names (`Net-(R1-Pad1)` vs `N12`) matched by **membership** instead of by name. One-pin unnamed nets (dangling pins, pads with no net) and the synthesised ideal rail sources are not reported as drift.

#### Post-processing (`.meas`, slope, PSD)
- `.meas` statements in a netlist are parsed and evaluated automatically — no plotting round-trip:
  - `.meas tran <n> MAX|MIN|AVG|RMS|PP V(out[,in])`
  - `.meas tran <n> WHEN V(out)=0.5 [RISE|FALL] [TD=t]`
  - `.meas tran <n> TRIG V(out)=0.1 RISE TARG V(out)=0.9 RISE` (rise/fall time). `TRIG` and `TARG` must name the **same signal**, otherwise the statement is rejected (`measurement parse: TRIG and TARG must use the same signal`).
  - `.meas ac <n> MAX|MIN|AVG vm|vdb|vp(out)` and `.meas ac <n> SLOPE vdb(out) FROM f1 TO f2` (**dB/octave**)
- All ten transient forms and all three AC forms were exercised end to end on a
  1 kΩ/1 µF RC deck driven by a 0→5 V pulse, 2026-09-29: `MAX/MIN/AVG/RMS/PP`,
  `WHEN … RISE`, `TRIG…TARG`, `MAX vm`, `MAX vdb`, and `SLOPE` all returned a
  value. The `SLOPE` figure is physically right: an RC low-pass over 10 Hz…1 kHz
  gave `-2.416537 dB/octave` against the analytic `-20·log10(0.1572/0.998)/log2(100) = -2.42`.
- `--psd NODE [--psd-band F1 F2]` turns a transient trace into a one-sided PSD and fits the band slope in **dB/decade** (`0` white, `-10` pink, `-20` red/brown) with `R²`, plus `--meas-json FILE` for machine-readable output. `NODE` is a net name, not an element name.
- Implementation: dependency-free radix-2 FFT with a Hann window and zero-padding; the band is averaged into log-spaced bins before the least-squares fit (so a linear FFT grid cannot skew it).
- Honesty checks: a band whose level sits far below the peak (or whose fit matches the Hann leakage signature, ≈ -60 dB/dec) is reported as **no signal in band**, and a band with fewer than 4 log-spaced bins is reported as **too narrow** — both would otherwise look like convincing slopes. Measured caveat 2026-09-29: `demos/v_r_c_gnd.cir --tran 10u 20m --psd mid --psd-band 10 5000` (a step response, which is essentially white above the 15.9 Hz corner) reports `slope = -68.28 dB/decade (R^2 = 0.981) -> red/brown`. The peak-level check did **not** fire (it only reported `-19.8 dB below peak`), so a leakage-dominated fit still gets a confident colour. Known gap, code not touched here.
- `.tran` / `.ac` directives now accept engineering suffixes (`5u`, `60m`, `1k`); they were previously parsed as plain floats and silently fell back to defaults.

### UI (`schemkit-ui`, Tauri v2 + Svelte 5)
- Rust commands: `source_info` (structured circuit graph), `analyze_source` (unified DC/tran/AC over path or inline text), `export_netlist`, `save_text`, `list_demos`.
- Structured graph payload: per-component `kind` / `name` / `pins` / `control` / engineering-formatted `value`.
- Svelte 5 (runes) front end, custom design system (no UI dependencies):
  - App shell: top bar, collapsible sidebar (built-in examples + syntax-highlighted netlist editor with line numbers), tabbed main area, status bar.
  - `SchematicView`: **real CAD geometry** when imported (components drawn at their KiCAD pin coordinates with the original wire segments — the schematic looks like the schematic), falling back to a layered (BFS-from-ground + barycenter) auto-layout for plain netlists. Real component symbols (R/C/L/V/I/D + controlled-source chips), ground symbols, pin dots, hover highlighting, dashed control links, cursor-anchored wheel zoom + drag pan with reset.
  - The desktop app accepts a schematic path on the command line (`schemkit-ui foo.kicad_sch`) and opens it in DC mode on launch.
  - **Interactive tuning**: scroll the wheel over a potentiometer to move its **wiper** (Shift+wheel changes the total resistance); the wiper tap is drawn on the pot and the analysis re-runs automatically (170 ms debounce) via per-component overrides. Cursor becomes ns-resize over pots. The wheel **always** zooms; the canvas overlay exposes explicit **− / % / + / Fit** controls, and ⌘F-search still zooms-to-fit a component or net.
  - **Potentiometer popover**: click a potentiometer to open a small tuning panel (anchored at the cursor) with a typed resistance field (`4k7`, `100k`, `1M`…), ÷10/÷2/×2/×10 nudges, a log resistance slider and a linear **wiper** slider — all live (debounced re-simulation). Plain wheel always zooms (so you can never get stuck zoomed-in next to a part); over a potentiometer **Alt+wheel** tunes the wiper and **Alt+Shift+wheel** the total resistance — alternative to the popover.
  - **Buttons / switches**: click a switch/jumper to open/close it; the state is highlighted and the circuit re-simulates.
  - **Net voltage indication**: wires and pin dots are coloured by node voltage (red = +, blue = −, grey = 0, normalised to the largest magnitude) with an on-canvas legend — from the DC operating point, the last transient sample, or the AC peak.
  - Built-in example **“Behavioural VCA (B source)”** shows a gm-cell (`I = V(ctl)*1m*V(inp)`) whose AC gain follows the control voltage — the fastest way to settle gm-C vs RC by simulation.
  - **Search (⌘F / Ctrl+F)**: floating finder over **components and nets**. Results are tagged `net`/kind; picking one highlights (amber rings / net highlight, rest dimmed) and zooms/centres the view. Enter cycles, Esc closes.
  - **Faithful sheet annotations**: net labels (local + `global_label`) are drawn with their text and colour, **positioned from the KiCAD rotation** (0 → right, 90 → up, 180 → left, 270 → down) with the global-label flag tip on the connection point; KiCAD `no_connect` crosses are drawn (blue ×); `power:` rail symbols (`+12V`, `-12V`, ...) are drawn as inert `ComponentKind::Power` markers so parts wired only to a rail no longer look floating. Auto-generated rail helper sources are flagged `synthetic` and are never drawn.
  - **Return to the opened file**: after browsing the built-in examples a `Back to <file>` chip appears in the top bar (and above the Examples list) and reopens the schematic that was loaded before.
  - **Jump to net from results**: clicking a row in the DC table or the ⌖ button on a node chip focuses that net in the schematic (same highlight/zoom as search, switching to the Schematic tab).
  - Dead nets (a single pin under a KiCAD `no_connect` cross) are hidden from the node picker, the DC table, the AC `AC in` selector and the net count.
  - `Chart`: interactive SVG (nice ticks, grid, hover crosshair + tooltip, clickable series legend), linear and log-x.
  - `ResultsPanel`: DC node-voltage table (sortable, bar column), transient chart, AC Bode view (magnitude in dB/linear + phase, log-x). Prefers named nets (not `N12`/rails) for default traces and offers a scrollable node picker so large schematics stay readable. The AC controls include an **AC in** selector that injects a 1 A AC stimulus at any net. (An earlier "65+ nets" figure was illustrative — the largest fixture in the tree, Polivoks, has 61 nets.)
  - Exports: CSV (per analysis) and canonical netlist, via native save dialog.
- Generate the window icon with `sips`/`iconutil` (see `icons/icon.icns`).

#### Running the desktop app
- Dev (hot reload, uses `devUrl`): `cd crates/schemkit-ui && cargo tauri dev`.
- Note: a bare `cargo run -p schemkit-ui` uses the embedded `frontendDist` only for release; in a debug build Tauri points at `http://localhost:5173`, so start Vite first (`npm run dev --prefix ui`) or use `cargo tauri dev`.
- Release bundle: `cargo tauri build`.

## Testing
- `cargo test --workspace` → **600 passing**: 303 core (`--lib`), 105 Wave-C integration tests
(`crates/schemkit-core/tests/wave_c_*.rs` — netlist 39, kicad 30, measure 18, plus 3 in
`wave_c_models.rs`; 13 in `crates/schemkit-cli/tests/wave_c_cli.rs`; 2 in
`crates/schemkit-plot/tests/wave_c_plot.rs`), 88 Wave-B (`wave_b_*.rs`, `wave_b_cli`,
`wave_b_plot`), 33 Wave-A (`wave_a_*.rs`), 22 CLI bin, 12 audit-gap integration tests
(`crates/schemkit-core/tests/audit_gaps.rs`), 5 Polivoks fixture, 4 plot (`--lib`),
28 UI backend; **0 doc-tests**.
The next-mission plan lives at `docs/PLAN-next-mission.md`: waves A–E over the
six zone backlogs in `docs/plan/`, every item traceable to a backlog row and a
deck with numbers.
Re-measured 2026-10-04 after waves A and B of `docs/PLAN-next-mission.md` landed
(all ten WA-01…WA-10 and all eleven WB-01…WB-11 items). The count moved across the
six-way audit and then across the waves (255 → 282 → 320 → 356 → 358 → 451 → 454 → 600); these
figures are from a tree nobody is editing.
Refresh it with

```bash
cargo test --workspace 2>&1 | rg -o '^test result: ok\. [0-9]+ passed' \
  | rg -o '[0-9]+' | paste -sd+ - | bc
```
See `../STATUS.md` §Tests for why the number carries a timestamp instead of being
a plain figure, and `INDEX.md` §Conventions for which files must move together. Coverage: incl. MOSFET Level 1 (cutoff at the exact threshold, the linear and saturation regions, every conductance against a finite difference, common-source AC gain for both polarities, PMOS mirror and swapped terminals, body effect, transient charge, `RD`/`RS` terminal drops, current conservation, bad `W`) and BJT Early effect, junction-capacitance roll-off, `RB`/`RC`/`RE` bias, `TF`/`TR` charge storage and turn-off delay, the operating-point start of the transient, potentiometer ⇔ resistor-divider equivalence, no-connect net hiding, BJT DC bias / PNP polarity / common-emitter AC gain (`gm·Rc`), behavioural sources (equivalence to VCCS/VCVS/CCCS, nonlinear square law, `if()`, branch-current sensing, gm-C pole), post-processing (`.meas` stats/rise time, PSD peak of a sine, white-vs-pink slope classification, single-pole `SLOPE` in dB/oct), and the board/schematic parity check (clean pair, value drift, net drift, missing/extra parts).
- The Polivoks fixture asserts the importer against `kicad-cli sch export netlist` ground truth: no falsely floating pins, `no_connect` pins invent no nets, `GNDA`/`GNDD` stay separate (bridged only by the `NT1` tie), mirrored pots/transistors land on the right pins, `TP11 → Notch Out`, and the removed `C15`/`C16` stay absent.
- Real-world validation: parsed the 22 425-line KiCAD 10 schematic (analog synth) → **167 components, 61 nets, 338 pins, 0 falsely floating pins, 27 deliberate `no_connect` pins**; rails resolved to 3 synthetic sources (`+12V`, `-12V`, `+5V`); op-amps modelled as a finite-gain VCVS; connectors drawn from their real CAD geometry; unsupported parts (ferrite beads, instrumentation amps, the BAV99) reported instead of silently approximated. `schemkit parity` against the production 470 813 B `.kicad_pcb` prints `PARITY OK - refs, values and nets match` and exits 0 (113 schematic components vs 104 board footprints, 251 vs 279 pads on nets, 47 unnamed nets on each side).
- The DC solve on that fixture costs ≈ **25 ms** in a **debug** build (import+serialize alone is ≈ 43 ms of a ≈ 68 ms run), so the "1–20 ms" previously quoted was a release-build figure and is not reproduced by a debug build.
- Coverage: DC divider, RC/RL/RLC transient (vs analytic), AC RC/RL frequency response, diode Newton-Raphson convergence, diode half-wave rectifier transient, waveform source (V + I), GMIN floating-node fallback, VCVS/VCCS/CCCS/CCVS controlled sources, KiCAD import (v7 + v8), KiCAD global-label net naming, project compile/JSON round-trip, netlist round-trip (sine/pulse/current-source/controlled-source).
- End-to-end CLI demos (all re-run 2026-09-29): `demos/v_r_gnd.cir`, `demos/v_r_c_gnd.cir`, `demos/rectifier.cir` (sine + diode), `demos/vcvs_amp.cir` (VCVS), `demos/cccs_mirror.cir` (CCCS), `demos/hier_amp.cir` (+ `demos/hier_models.lib`), `demos/rc_imported.kicad_sch`. Every README quick-start command was executed as written and produced output.

## Known limitations
- A behavioural (`B`) source is **open in the `--uic` initial sample**: that
  solve stamps capacitors open and has no diode model behind the expression yet,
  so the t=0 row of a UIC run can miss a `B` contribution. Every later step and
  the DC operating point are unaffected.
- **Transient initial condition**: a run starts at the DC operating point (SPICE default) with the stored capacitor/inductor/junction state and Newton seeds seeded from it. `--uic` / `.tran … UIC` / `solve_transient_uic()` start from rest instead (capacitors 0 V, inductors 0 A) for a switch-on.
- **MOSFET is Level 1 only** (Shichman–Hodges, body effect, λ, ohmic `RD`/`RS`): no Level 2/3, no Meyer capacitances — the gate charge is the explicit `Cgs`/`Cgd`/`Cgb` — no subthreshold conduction. The bulk junctions are modelled as two diodes (drain-bulk, source-bulk) with the card's `IS` and `PB` (SPICE defaults 1e-14 / 0.8), and `CBD`/`CBS` are fixed charges referenced to the bulk, in DC, transient and AC. `IS = 0` disables the two diodes and a reverse-biased junction passes the saturation current `IS` rather than nothing; a PMOS swaps the anode/cathode of both junctions, so its bulk current mirrors the NMOS one. The junction grading (`MJ`/`MJSW`) and `CJ` are not. A `LEVEL != 1` card is simulated as Level 1 with a diagnostic saying so. **`KP` follows the SPICE convention** (`Kn = µnCox·W/L`, used verbatim, so `W`/`L` do not rescale it) — fixed 2026-09-26; a regression test pins it.
- **BJT**: Early effect (`VAF`), junction capacitances and the ohmic parasitics `RB`/`RC`/`RE` are modelled (the junctions sit on intrinsic nodes behind them, and an unspecified parasitic is a short). Transit charges `TF`/`TR` are integrated as base charge. Leakage `ISE`/`ISC` and high-level injection `IKF`/`IKR` (quasi-saturation) are modelled too — see the limitation list for what is still missing. A KiCAD symbol's vendor fields (`IS`/`BF`/`BR`/`VAF`/`CJE`/`CJC`/`RB`/`RC`/`RE`/`TF`/`TR`/`ISE`/`ISC`/`IKF`/`IKR`/`NF`/`NR`/`NE`/`NC`) reach the model; without them the generic small-signal defaults apply.
- **Model cards**: `.model` cards are parsed by type and parameters (`NPN(IS=… BF=… BR=…)`, `NMOS(LEVEL=… VTH=…)` in both compact and spaced forms); card types the engine does not model are reported and ignored, and a transistor referencing an unsupported or missing model is an error rather than a silent default. A card names the parameters the engine does not model (`.model QN NPN(… XTB=… EG=… M=…)` → `not modelled, values ignored: EG, M, XTB`), and an unreadable value discards the card with a stated reason. **Diode `.model` cards are read** (`IS`, `VT`, `N`, where `N` is folded into the thermal voltage because that is the model's only knob) as of 2026-09-26; a referenced-but-missing card says so instead of silently defaulting. The KiCAD LED path sets `IS=1e-18` and `VT` (emulating `N≈2` as `2·VT`) directly, so it is unaffected.
- **Native Micro-Cap `.cir`**: only the `[Text Area]` is read (definitions, `.subckt`/`.model`, parameters). The circuits in those files live in graphical `[Comp]`/`[Wire]` sections and are not imported; such files load as definition sets and now say so. Re-measured 2026-09-29 on the corpus that is actually on disk (519 `.cir` under `Archives/Software/Schematic-research-programs`, not the 632 quoted from the 2026-09-24 snapshot): **0 circuits**, 373 definition-only loads and 146 rejections with `--lib-path …/MC11/LIBRARY`, 303/216 without it. Breakdown of the 146: 118 "container without a `[Text Area]` netlist", 22 "holds no SPICE netlist, only text", 3 unterminated `.subckt`, 2 invalid `.tran`, 1 unknown component.
- **`.param` values are numeric** — expressions in `.param` are not evaluated (a clear parse error is reported). Inside `B`/`E`/`G` expressions parameters *are* evaluated (`B1 out 0 I = gm*V(in)` with `.param gm=1m` works), so the limit is element values, not expressions.
- **Unit suffixes are single-letter**: `2mA`/`1kA` are rejected with `unknown suffix: 'MA'`, because only the one-letter SPICE suffixes are parsed. Loud, but a real deck trips on it.
- **A voltage source must carry `DC`/`AC`.** `V1 a 0 5` fails with `V needs 'DC <v>' or 'AC <v>'`; `V1 a 0 DC 5` and `V1 a 0 AC 1` are fine. A current source accepts both the bare and the `DC` form.
- **A current-controlled source cannot be drawn in a KiCAD sheet at all.** `F`/`H` exist in the netlist engine and are tested, but no KiCAD symbol maps to them, and a `Sense` property on a `Device:I` symbol is ignored without a word — which is how `demos/rc_imported.kicad_sch` came to solve as a 10 A independent source instead of the controlled one it was written to be. The demo is fixed and the test asserts its numbers; the gap is real.
- **A node with no DC path to ground is an error, not a voltage.** If a source pushes current into a node nothing returns from, the solve fails with the net's name (`DC operating point has no DC path to ground at net out: …`) instead of reporting `I/gmin`; before 2026-09-29 that produced `-1e13 V` with exit code 0. A node with no path *and* no injected current — the usual capacitor island — still answers 0 V through `gmin`, which is SPICE's convention for a point that is undetermined rather than wrong.
- **Five of the `.meas` forms SPICE documents are not implemented** (`INTEGRATE`, `FIND … AT`, `PARAM`, `ASSERT`, and measurement windows `FROM=… TO=…`), and the UI has no measurement view at all. The implemented subset is listed under §Post-processing and its arithmetic is verified against an independent recomputation.
- **Behavioural decks that need a branch choice, or that have no solution at all, end in a non-convergence report.** Re-measured 2026-09-29, unchanged from 2026-09-27: `B1 n 0 I = if(V(n)>0,1,-1)` with `R1 n 0 1k` has no root and the solver reports `DC operating point did not converge in 100 Newton iterations (residual 2.000e3 V)`; a deck that really does have two roots under this sign (`if(V(n)>0.2,-1m,1m)`) **silently returns one of them** (`V(n) = -1.000000 V`). Nothing is invented, but nothing tells the author that a choice was made either, and there is no continuation/homotopy, no `.nodeset`/`.ic` seeding and no sweep of the start value.
- **`.global` names** are case-insensitive and canonicalized to the declared spelling; ordinary net names keep the case they were written with.
- The pivot test in the dense solver is **scale invariant**: `System::solve` rejects only `maxv < f64::MIN_POSITIVE` (subnormal), i.e. only what elimination genuinely cannot divide by. The earlier **absolute** `|pivot| < 1e-15` cut-off was removed during this audit (2026-09-29, by a parallel code change) precisely because it was wrong: a 1e-15 S system is perfectly conditioned and answers exactly 1, and a CMOS inverter chain has legitimate pivots around 1e-28 (channel conductance 1e-5 S, `gmin` 1e-12 S). Consequence for this file: the old claim that "a chain of MOSFET inverter stages with 10k/20k values fails from ~28 stages on" is **void** — re-measured 2026-09-29 11:20, an *unloaded* CMOS inverter chain that was `DC matrix singular` at every size from 10 stages up now solves at 10, 20, 28, 40 and 100 stages, and a *loaded* one (20 kΩ to ground per stage) solves at 20, 28, 40 and 60. `DC matrix singular` now means a structurally singular column, which is what the message should have said all along.
- Dense Gaussian-elimination solver (O(n³) time, O(n²) memory, and the matrix is cloned before the solve, so peak memory is 2·n² doubles); no sparse scaffolding exists anywhere in the tree (`rg -l 'sparse|CSR|CSC' crates/*/src` → nothing). Measured 2026-09-29 11:20, **debug** build: a 2000-node RC ladder ≈ **1.41 s wall / 0.47 s CPU**; a 3000-node one ≈ 1.41 s wall / 0.94 s CPU. The previously quoted "≈ 0.3 s" was not reproduced at any point during this audit. A 10 000-stage 1 GΩ resistive ladder no longer returns in useful time (it exceeded 60 s) — with the old cut-off it short-circuited, so the honest statement is: this is the size at which the dense O(n³) path stops being usable.
- Non-linear devices: diode, BJT (Ebers–Moll + Early + junction capacitances + `RB`/`RC`/`RE` + `TF`/`TR`) and MOSFET Level 1 (+ `RD`/`RS`). No Meyer capacitances.
- Backward Euler only (no trapezoidal/GEAR); accuracy depends on dt.
- The op-amp model has finite gain and input resistance but **no supply-rail saturation, bandwidth, slew or output-impedance** — good for topology and AC, not yet for clipping. (Next: a supply-aware nonlinear output stage.)
- Potentiometers are modelled as two resistors (correct behaviour); the third (wiper) terminal drives only through the tap, so a pot used purely as a rheostat also works.
- Still not modeled: the BAV99 (`D1` on the Polivoks fixture) imports as an **inert connector** with `unsupported symbol or incompatible pin topology; no electrical model applied` — it is *not* imported as "a single diode" as an earlier revision of this file claimed; regulator/DC-DC internals; instrumentation amplifiers (`U3`, `U5` — AD623) and ferrite beads (`FB1`), all inert with a diagnostic. Connectors and regulators are drawn but electrically inert; BJT symbols *are* modeled.
- KiCAD import: bus/bus-alias/hierarchical-label connectivity is reported as a diagnostic (`1 bus segment node(s) were not imported`; an unloaded child sheet gets `unsupported hierarchy: child sheet 'child.kicad_sch' was not loaded by the text-only importer`), so those pins end up on separate nets, and **hidden power pins are not resolved** — each one is reported by name
  (`hidden power_in pin 3 (V+) on U1 … is not connected`), so the net is at least
  visible in the diagnostics. Symbols are drawn from their real CAD geometry (rectangle / polyline / circle / arc plus pin stubs); a symbol rotated by an angle that is not a multiple of 90° is placed as 0°, which is reported per instance (`kicad.rs:1317`). Netlist serialization round-trips byte-identically on the Polivoks fixture (98 lines, 96 elements, `--netlist-out` twice → `diff` clean).
- AC sweep assumes small-signal around DC operating point from `solve_dc`; no `.noise`/`.disto`.
- Directives: `.op` asks for exactly what the tool does with no analysis flag (the DC operating point), so it is accepted silently. All eleven of `.dc`, `.step`, `.four`, `.tf`, `.noise`, `.disto`, `.ic`, `.nodeset`, `.pz`, `.sens`, `.temp` are noticed and reported as `recognized but not implemented; ignored` (verified one deck with all eleven, 2026-09-29) — `.dc` moved into that group on 2026-09-26, it used to vanish without a word. There is no temperature model at all: `VT` is the constant `0.02585` (`solver.rs:440`).
- `E`/`G` accept `VALUE={expr}`; `POLY(n)`, `TABLE`, `LAPLACE` and `PWL(...)` are each rejected with a named diagnostic pointing at `VALUE={}` (`WAVE PWL(t v …)` on an independent source is supported and unrelated).
- Element types not implemented: `J` (JFET), `T` (transmission line), `S`/`W` (switches), `U` (URC/digital), `A` (XSPICE code model), `N` (noise). The parser's `unknown component` message enumerates only `S/W, J, T, U` and the `E`/`G` forms, so it under-reports what is missing.
- An unsupported KiCAD symbol imports as an inert `Connector`, so `--inspect`/`--nets` cannot tell an instrumentation amplifier from a real connector without also parsing `diagnostics` (27 of 167 components on the Polivoks fixture).

## Next milestone

**This section repeats the single roadmap in `../STATUS.md` §Roadmap verbatim**,
with the same marks and the same evidence. There used to be two divergent lists
(STATUS had 10 items, this file 9, and they shared nothing past item 5); that is
fixed — do not re-fork them.

Re-audited against the code on 2026-09-29; ordered wrong-answer-first, because a
plausible result with no warning costs more than a missing feature. The
Windows-EDA reference study (`reference-research/INDEX.md`, historical snapshot)
is the source of the capability list.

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
