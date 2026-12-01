# SchemKit

A small, dependency-light SPICE-like circuit simulator in Rust with a KiCAD
importer **verified against `kicad-cli` ground truth on one real board**, a
**CLI built for scripts and AI agents**, and a desktop UI (Tauri v2 + Svelte 5)
that draws the real schematic.

It was built to answer practical questions about real boards — e.g. *"does my
schematic revision and my PCB still agree?"*, *"is this filter pole where I think
it is?"*, *"which pins are actually floating?"* — without exporting data into a
script.

## Features

| Area | What works |
|------|------------|
| **Import** | KiCAD 7/8/9/10 `.kicad_sch` (symbols, wires, labels, `no_connect`, power symbols, multi-unit parts), plus a SPICE-like netlist format (`.cir`) and the project JSON (`.skproj`). The file must be a KiCAD 6+ `(kicad_sch …)` document; a `.sch` extension is accepted but a KiCAD 5 legacy sheet is **not** parsed. |
| **Devices** | R, C, L, V, I, diode, **BJT** (Ebers–Moll NPN/PNP, Early `VAF`, `Cje`/`Cjc`/`Cjs`, `RB`/`RC`/`RE`, `TF`/`TR`), **MOSFET Level 1** (NMOS/PMOS, body effect, `RD`/`RS`, `Cgs`/`Cgd`/`Cgb`), **behavioural `B` sources** (`I = expr`, `V = expr`) and `E`/`G ... VALUE={expr}`, VCVS/VCCS/CCCS/CCVS, op-amp macromodel (finite `A=2e5` + `RIN=1 MΩ`), potentiometer (wiper model), switch, LED, net tie, connectors. |
| **Analyses** | DC operating point (Newton–Raphson with junction limiting), transient (backward Euler), AC small-signal sweep. Both sweep directives take three numbers — a deck's `.tran TSTEP TSTOP` and `.ac F0 F1 N` (log-spaced, `N` points); the SPICE `DEC`/`OCT`/`LIN` keywords are **not** accepted. |
| **Devices (new)** | **К140УД12 / LM13600-class OTA** (`U … UD1208`: eight pins BAL1, −IN, +IN, V−, BAL2, OUT, V+, ISET; datasheet parameters `ISET`/`AU`/`F1`/`II`/`RIN`/`VSAT`), and an op-amp with a real bandwidth (`GBW`, `CP`, `VSAT`) on top of the historic VCVS model — see [`docs/ud1208-model.md`](docs/ud1208-model.md). |
| **Post-processing** | `.meas` statements (MAX/MIN/AVG/RMS/PP, `WHEN`, `TRIG…TARG`, AC `SLOPE`), one-sided **PSD** with a band-slope fit ("white/pink/red?"). |
| **Hierarchical netlists** | `.include`/`.inc`/`.lib file [entry]` (search paths, cycle detection), `.subckt`/`X` with pin mapping and parameters, `+` continuations, `.param` substitution, `.model` cards parsed by type, and diagnostics instead of silent skips. Native **Micro-Cap `.cir`** containers are read from their `[Text Area]` — definitions and parameters only, not the graphical schematic; re-measured 2026-09-29, **none** of the 519 reference `.cir` files on disk yields a circuit, because every circuit lives in the graphical `[Comp]`/`[Wire]` sections. |
| **Agent/tooling CLI** | Connectivity queries (`--inspect`, `--nets`, `--net`, `--part`, `--find`) with JSON output and an `issues` section (floating pins vs. deliberate no-connects). |
| **PCB sync** | `schemkit parity <sch> <pcb>` compares references, values and net membership, exits non-zero on drift. |
| **UI** | Real-geometry schematic view (wires, symbols, net labels, no-connect crosses, live net-voltage colours), search over parts and nets, potentiometer popover, DC table / transient / Bode charts, CSV + netlist export. |

## Quick start

```bash
cargo build --release              # binaries in target/release
cargo test --workspace             # 600 tests (2026-10-04, after waves A–C; see STATUS.md)

# 1. Simulate a netlist
./target/release/schemkit demos/v_r_c_gnd.cir

# 2. Open a real KiCAD schematic (DC operating point)
./target/release/schemkit path/to/board.kicad_sch

# 3. Ask connectivity questions (no simulation)
./target/release/schemkit board.kicad_sch --inspect  --connectivity-out conn.json
./target/release/schemkit board.kicad_sch --net "HP Out"
./target/release/schemkit board.kicad_sch --part U5
./target/release/schemkit board.kicad_sch --find opa

# 4. Measurements and noise character (`--psd` takes a *net name*)
./target/release/schemkit demos/hier_amp.cir --tran 1u 2m --meas-json m.json
./target/release/schemkit demos/v_r_c_gnd.cir --tran 10u 20m --psd mid --psd-band 10 5000

# 5. Hierarchical deck: includes, libraries, subcircuits
./target/release/schemkit demos/hier_amp.cir

# 6. Schematic ↔ board sync check (exit code 1 on drift)
./target/release/schemkit parity board.kicad_sch board.kicad_pcb --json parity.json

# 7. Desktop UI (dev: start Vite first, Tauri loads it)
cd crates/schemkit-ui && npm run dev --prefix ui      # in one shell
cargo run -p schemkit-ui -- path/to/board.kicad_sch   # in another
```

`./target/release/schemkit --help` lists every flag, including the
post-processing and connectivity sections.

## Layout

```
crates/schemkit-core/   importer, device models, solver, measures, PCB/parity
crates/schemkit-cli/    the `schemkit` binary (analyses + agent queries + parity)
crates/schemkit-plot/   dependency-free SVG plots
crates/schemkit-ui/     Tauri v2 backend + Svelte 5 front end
demos/                  small netlists, imported schematics and sample outputs
docs/                   project documentation (state, ADRs)
```

## Documentation

- [`docs/INDEX.md`](docs/INDEX.md) — map of everything under `docs/`.
- `docs/PROJECT_STATE.md` — living technical state: features, model details,
  limitations, test coverage. **The single source of truth for what the engine
  does today**; this README is a summary of it.
- `docs/adr/` — architecture decision records (importer geometry, ground policy,
  behavioural-source sign convention, netlist flattening).
- `docs/audit/` — dated audit reports, each with its evidence.
- Knowledge notes (ru): `Obsidian Vault/Projects/schemkit/`.

## Known limitations

- The op-amp is a finite-gain VCVS (`A=2e5`) + input resistance: no supply clipping, slew or
  GBW; AC gain of a stage is frequency-independent until junction/compensation
  capacitors matter.
- MOSFET is Level 1 only: no Level 2/3, no Meyer capacitances (the gate charge is
  the explicit `Cgs`/`Cgd`/`Cgb`), no subthreshold conduction. The two bulk
  junctions are diodes with the card's `IS`/`PB` and carry `CBD`/`CBS`; the
  junction grading (`MJ`) and `CJ` are not modelled.
  BJTs model Early, junction capacitances, ohmic `RB`/`RC`/`RE`, transit charges
  `TF`/`TR`, leakage `ISE`/`ISC` and high-level injection `IKF`/`IKR`; excess
  phase (`VTF`/`ITF`), `VAR` and `XTB` are not modelled.
- Current-pushing elements (`I`, `G`, `F`, `B … I=`) follow the SPICE sign: a
  positive value flows from `n+` through the element to `n-`.
- Buses are reported as a diagnostic, and each **hidden power pin is reported
  by name**; resolving it to its supply is still not implemented.
- `.op` is the default analysis; `.dc`, `.step`, `.four`, `.tf`, `.noise`,
  `.disto`, `.ic`, `.nodeset`, `.pz`, `.sens` and `.temp` are recognised and
  reported as unimplemented. `.param` values must be numeric (expressions in
  `.param` are not evaluated), and only single-letter unit suffixes are accepted
  (`2mA` is rejected).
- A **voltage** source must carry `DC`/`AC` (`V1 a 0 DC 5`); the bare SPICE form
  `V1 a 0 5` is a parse error. A current source accepts both forms
  (`I1 a 0 1m` works).
- The `unknown component` message names `S`/`W`/`J`/`T`/`U` and the `E`/`G`
  `POLY`/`TABLE` forms, but `N` (noise) and `A` (XSPICE) are rejected too — the
  message is not the full list of what is missing.
- MOSFET `LEVEL != 1` is simulated as Level 1 with a diagnostic; a card names the
  parameters the engine does not model; a symbol rotated by an angle that is not
  a multiple of 90° is placed as 0° and reported.
- A behavioural deck with several solutions returns one of them silently — there
  is no continuation and no way to pick a branch.
- A transient starts at the DC operating point (SPICE behaviour); pass `--uic`
  (CLI), `.tran … UIC` (deck) or `solve_transient_uic()` (API) to start from
  rest instead.
- Subcircuits are flattened textually, which keeps the parser small but means
  diagnostics point at generated names like `X1__R1` (ADR-004).
- Dense Gaussian elimination. Measured 2026-09-29 on this machine, **debug**
  build: a 2000-node RC ladder ≈ 1.4 s wall / 0.5 s CPU, a 3000-node one
  ≈ 0.9 s CPU, and a 10 000-stage 1 GΩ resistive ladder no longer finishes in
  useful time. The wall is memory (2·n² doubles — the matrix is cloned before
  elimination), and the practical size limit is the dense O(n³) path, not a
  numeric threshold: the pivot test is scale invariant and rejects only
  subnormals. `DC matrix singular` now means a structurally singular column.
  Details and numbers in `docs/PROJECT_STATE.md`.
