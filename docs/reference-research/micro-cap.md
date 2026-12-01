# Micro-Cap (9 / 11) — reference research
> Автор: субагент · Дата: 2026-09-24 · Источник: `/Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs/MC11/`; `/Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs/Micro-Cap 9 Pro/mc9.0.0.0 CD-Contents/`; извлечённые `mc11.chm` и PDF
>
> Назначение: определить, какие идеи Micro-Cap 9/11 можно легально и практически перенести в SchemKit, не копируя исполняемые файлы, обход лицензирования или vendor model data.

## 1. Package inventory

### Scope and method

- Архивы читались только в read-only режиме.
- `mc11.chm` распакован через 7z в `/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/microcap/mc11_chm/`.
- `RM11` и `UG11` преобразованы в текст через pypdf в `/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/microcap/pdf_text/`.
- Windows EXE/DLL не запускались.
- MC9 `Key Diagnostics`, HASP/licensing tooling и любые KeyGen/patch/rus/crack-артефакты исключены из анализа. `read me.txt` не используется как источник.
- Числа ниже — инвентаризация и exploratory line scan, а не доказательство численной совместимости.

### Archive inventory

| Package | Mechanical inventory | `DATA` | `LIBRARY` | Main formats |
|---|---:|---:|---:|---|
| MC11 | 841 files, 136,656,853 B | 189 files, 11,284,325 B | 323 files, 31,217,511 B | `mc11.chm`, `Mcap.inc`, text `CMP/PKG`, `Filter.bin`, `MDL.DAT`, `use.mc11` |
| MC9 | 517 files, 96,142,013 B; 505 files / 92,531,919 B after excluding 12 `Key Diagnostics` files | 200 files, 5,344,753 B | 207 files, 24,223,331 B | binary `CMP`, text `PKG`, `Filter.bin`, `WFB.BIN`, `MCAP.DAT` |

`DATA` corpus:

| Corpus | Files | Bytes | Lines | Notes |
|---|---:|---:|---:|---|
| MC11 `DATA/**/*.cir` | 456 | 17,042,899 | 942,559 | 164 top-level and 292 nested files |
| MC9 `DATA/**/*.cir` | 176 | 4,953,238 | 307,896 | Mostly the older/smaller example set |
| MC11 `.CKT` | 12 | — | — | 11 in `DATA`, 1 in `LIBRARY` |
| MC9 `.CKT` | 12 | — | — | All under `DATA` |

### Library inventory

The `.lib` count is case-insensitive: MC11 contains both `*.lib` and `*.LIB`.

| Package | `.lib` files | Lines | `.SUBCKT` statements | Unique subckt names | `.MODEL` statements | Unique model names |
|---|---:|---:|---:|---:|---:|---:|
| MC11 | 163 | 933,222 | 18,512 | 18,223 | 64,462 | 8,794 |
| MC9 | 105 | 760,644 | 14,812 | 14,603 | 50,835 | 6,337 |

The largest/high-signal MC11 libraries are `analog.lib` (2,010,826 B; 736 subckts; 2,990 models), `avx_tantalum.lib` (1,775,018 B; 1,219/15,847), `irf.lib` (1,714,791 B; 1,146/4,901), `ti.lib` (1,694,270 B; 828/2,991), and `vishaymosfet.lib` (1,387,154 B; 1,158/4,139). Small, high-signal examples include `m_opto.lib` (3,910 B; 5 subckts), `m_igbt.lib` (5,107 B; 3/12), `m_opamp.lib` (58,337 B; 53/116), and `measure.lib`.

Model-type occurrences are dominated by diodes, resistors, capacitors, `NMOS`, `NPN`, `PNP`, `PMOS`, `VSWITCH`, and JFETs. The corpus therefore supports a model-card and macro-import roadmap, but not a single “copy all libraries” approach.

### File formats observed

| File | Observation | Reuse decision |
|---|---|---|
| MC11 `Standard.cmp` | Text INI; 6,751,302 B, 361,972 lines, `FileType=CMP`, `Count=25633` | Learn the visible schema only; do not redistribute records |
| MC11 `standard.pkg` / `Demo.pkg` | Identical text INI files; 3,266,355 B, 389,787 lines, `Count=35275` | Useful as a schema reference, not a data bundle |
| MC11 `demo.cmp` | Text INI; 6,309,269 B, 337,311 lines, `Count=32566` | Same |
| MC11 `import.cmp` | Text INI; 6,938 B, 468 lines, `Count=26` | Small and useful for format reconnaissance |
| MC9 `Standard.cmp` / `demo.cmp` | Binary component databases, not line-oriented INI; 2,822,763 B and 1,809,079 B | Defer; no reverse engineering without a concrete user need |
| MC9 `standard.pkg` / `Demo.pkg` | Text INI, `Count=23613`; files differ by two bytes | Treat as version-specific reference |
| `default.san` | Text INI for model-parameter sanity limits; identical hash in MC9/MC11 | Reimplement the concept, not the vendor bounds |
| `MDL.DAT` | Text INI for optimizer min/initial/max limits | Reimplement the concept, not the values |
| `Mcap.inc` | 52-line global include with power, warning, and skin-effect defines | Implement equivalent primitives from the documented semantics |
| `Filter.bin` | Same 101,612-byte binary in both packages; contains `Micro-Cap` and `P_*` stage strings | Not a first-phase import target |
| `WFB.BIN` | Opaque 40 bytes in MC11 and 36 bytes in MC9 with `WFB`/`Micro-Cap` header | Ignore until waveform-buffer interchange is required |
| `.CKT` | Text SPICE-like examples with `.MODEL`, `.SUBCKT`, `.TRAN`, `.AC`, `.DC`, `.TEMP`, `.PLOT`, `.PRINT`, `.PROBE`, `.LIB` | Good syntax fixtures, subject to data provenance review |

### Data governance

- 48 of 163 MC11 `.lib` files and 32 of 105 MC9 `.lib` files contain copyright, license, permission, or proprietary-use markers.
- `m_igbt.lib` contains an explicit unpublished/proprietary-software marker; it is not a redistributable fixture.
- Some vendor libraries refer to a `README.DOC` or separate license statement that is not present in the inspected package.
- Reuse policy for SchemKit: implement grammar and algorithms, write original minimal fixtures, and do not ship Micro-Cap or vendor library files without a separate license decision.

## 2. Что извлечено

### Documentation map

| Evidence | Extracted fact |
|---|---|
| `mc11_chm/html/idh_measure.htm:10-55` | General `.MEASURE` form, `FROM/TO`, `PP`, `RMS`, and the fact that measurement functions are extensible |
| `mc11_chm/html/hs250.htm:10-36` | `AVG`, result variables, scope/output integration, and the shared `measure.lib` function set |
| `mc11_chm/html/_arith.htm:10-19` | `+`, `-`, `*`, `/`, `MOD`, `DIV` |
| `mc11_chm/html/_trans.htm:10-55` | Trigonometric, inverse, hyperbolic, logarithmic, exponential, and power functions |
| `mc11_chm/html/_compl.htm:10-27` | `dB`, `dBm`, `RE`, `IM`, `MAG`, `PH`, `GD` |
| `mc11_chm/html/_relat.htm:10-20` | `MIN`, `MAX`, `LIMIT`, `IF` |
| `mc11_chm/html/_bool.htm:10-36` | `AND`, `NAND`, `NOR`, `NOT`, `OR`, `XOR`, comparisons, and SPICE3 analog Boolean forms |
| `mc11_chm/html/_signal.htm:10-61` | `HARM`, `HARMN`, `THD`, `IHD`, `FFT`, `FFTS`, inverse transforms, spectra, correlation, coherence, and window functions |
| `mc11_chm/html/_miscel.htm:10-55` | `DELAY`, `IMPORT`, `CURVEY`, `CURVEX`, `BUFFER`, `TABLE`, normalization, Bessel, Lambert W, random and device helpers |
| `mc11_chm/html/noise.htm:10-32` | Thermal, shot, flicker, input/output noise, RMS/no-phase semantics, and units of V/√Hz |
| `mc11_chm/html/what_happens_in_transient_analysis.htm:10-41` | Initialization, optional DC operating point, per-point Newton solve, LTE acceptance, and halving the step after rejection |
| `mc11_chm/html/idd_globalsettings.htm:81-136` | `RELTOL`, `VNTOL`, `TRTOL`, `EULER`, `GEAR`, `TRAPEZOIDAL`, `GMIN`, path-to-ground, and private/public model settings |
| `mc11_chm/html/idd_limit_tranatt.htm:11-23` and `idd_limit_acatt.htm:11-23` | Time/frequency ranges, point count, temperature range, and temperature stepping |
| `mc11_chm/html/idh_include.htm:10-21` and `idh_lib.htm:10-36` | `.INCLUDE` copies small text; `.LIB` resolves `.LBR` binary libraries or text `.MODEL/.SUBCKT/.MACRO` libraries and defines search order |
| `mc11_chm/html/symbolic_variables.htm:11-24` and `idh_define.htm:11-82` | Local `.DEFINE`, global `.PARAM`, function-like defines, tolerance/step/optimization semantics |
| `mc11_chm/html/pwl_desc.htm:10-71` | PWL pairs, file input, scale factors, trigger expressions, breakpoints, and repeat forms |
| `mc11_chm/html/idh_def_nfv_e.htm:19-68` and `idh_def_nfi_g.htm:19-85` | Formula-based voltage/current sources, time-domain `VALUE`, AC-only `FREQ`, algebraic/numeric derivatives, and optional frequency-only noise expressions |
| `mc11_chm/html/idh_def_ltvofv_e.htm:19-90` | Laplace formula/table sources, frequency triplets, `DB/MAG`, `DEG/RAD`, `R_I`, interpolation, and inverse-FFT convolution for transient use |
| `mc11_chm/html/idh_def_z_transform_sources.htm:19-46` | Z expressions, clock frequency, four controlled-source configurations, and Laplace-equivalent behavior |
| `mc11_chm/html/idh_def_igbt.htm:19-71` | `NIGBT` model syntax, optional `AREA/WB/AGD/KP/TAU/OFF/IC`, and NIST-compatible naming |
| `mc11_chm/html/filter_support_files.htm:9-15` | `FILTER.BIN` contains generic circuit stages; without it only the mathematical filter design remains |
| `rm11.txt` and `ug11.txt` | Reference-manual and user-guide corroboration for model parameters, convergence, Fourier/noise, and analysis workflows; CHM is preferred when PDF text extraction is garbled |

### Feature findings

#### Measurements and reusable macros

The documented command shape is analysis-specific, for example `.MEASURE TRAN PP1 PP V(OUT) FROM=0 TO=5U`, followed by result variables that can be plotted, printed, or used by another expression. `measure.lib` shows a useful composition model:

- `PW(X)` measures a pulse width from average-crossing events.
- `OVERSHOOT(X,TLIMIT)` combines `AVG`, `MAX`, and `FIND`.
- `PULSE_FREQ(X)` and `PULSE_PERIOD(X)` derive timing from repeated crossings.
- `PULSE_DELAY(X,Y)` compares two crossings.
- `POWER_FACTOR(SRC,TSTART=0)` derives real and apparent power from RMS/AVG expressions.

The transferable idea is a measurement IR with reusable derived measurements, not copying the vendor file verbatim.

#### Behavioral expression language

Micro-Cap separates expression families and source types. The documented set is substantially wider than SchemKit’s current `abs sqrt exp ln log sin cos tanh min max if` set in `crates/schemkit-core/src/expr.rs:15-18`:

- arithmetic and integer operators;
- real/complex transcendental operators;
- complex magnitude, phase, group delay, dB, and dBm;
- conditional/limiting operators;
- Boolean and inequality operators;
- time-domain, AC-frequency, and noise expressions;
- user-defined functions and symbolic variables.

Formula sources (`NFV`, `NFI`) can use time-domain node expressions, have a separate frequency-domain `FREQ` expression, and can choose algebraic or numeric differentiation. That separation is important for AC correctness: a nonlinear source evaluated in time domain is not automatically a valid frequency-dependent small-signal model.

#### Behavioral source families

- `NFV`/`NFI`: nonlinear formula voltage/current sources.
- `NTV`/`NTI`: table-based function sources.
- `LFV`, `LFI`, `LTV`, `LTI`: Laplace formula/table sources in voltage/current and controlled-source forms.
- `ZIofI`, `ZIofV`, `ZVofI`, `ZVofV`: Z-transform sources.
- `PWL`: piecewise-linear stimulus with scaling, trigger, breakpoint, file, and repeat options.
- `TABLE`: interpolation with endpoint behavior; the expression’s run-invariant `x` determines the value for the run.

Laplace table sources interpolate frequency/magnitude/phase, can interpolate logarithmically in magnitude and linearly in phase, and use inverse FFT plus convolution for transient response. This is a distinct numerical subsystem, not just another expression function.

#### Fourier and spectral operations

The documented signal-processing layer includes:

- `HARM`/`HARMN` and `THD`/`IHD`;
- `FFT`/`FFTS` and `IFT`/`IFTS`;
- cross/auto spectrum, correlation, autocorrelation, and coherence;
- magnitude/phase/real/imaginary extraction;
- Bartlett-Hann, Blackman, Blackman-Harris, cosine, flattop, Gaussian, Hamming, Hanning, Kaiser, Lanczos, Nuttall, triangular, and Tukey windows.

SchemKit already has a dependency-free FFT/PSD path in `crates/schemkit-core/src/measure.rs:1-17`; the next useful step is harmonic/THD/phase-aware metrics and reusable window definitions, not a new FFT dependency.

#### Noise

The CHM identifies three source families: resistor/parasitic thermal noise, semiconductor shot noise, and flicker noise. Input noise is output noise divided by input-to-output gain; output noise is measured at selected output nodes. Noise is RMS-like, has no phase, and is expressed in V/√Hz. A correct implementation therefore needs a separate noise network solve and a restricted result model rather than reusing the ordinary AC trace type.

#### Numerical integration and convergence

The transient workflow is materially more advanced than fixed-step backward Euler:

1. initialize state variables;
2. optionally solve a nonlinear DC operating point;
3. linearize and solve at each time point;
4. evaluate local truncation error;
5. accept the point or discard it and halve the step;
6. continue to `tmax`.

The global settings expose Euler, Gear, and trapezoidal integration, plus `RELTOL`, `VNTOL`, `TRTOL`, `GMIN`, and path-to-ground behavior. The key implementation decision for SchemKit is an adaptive-step abstraction with an explicit error estimator; adding a method selector before that abstraction would be premature.

#### Sweeps, temperature, and statistical analysis

- `.DC` supports linear, octave/decade, and list sweeps over sources, model parameters, temperature, symbolic parameters, and resistor values (`idh_dc.htm:11-40`).
- Analysis limits can step temperature linearly, logarithmically, or from a list; `TEMP` is available to expressions.
- Stepping can target component, model, or symbolic parameters; symbolic variables can be stepped and optimized.
- Monte Carlo options appear in native circuit metadata across nearly every sample, and the CHM documents random distributions, case variables, histograms, and seed-controlled random functions.
- Worst-case analysis uses model parameter extrema and reports branches; it is not equivalent to random Monte Carlo.

### Native `.cir` corpus

The scanner at `/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/microcap/cir_stats_v3.py` is exploratory because Micro-Cap native files mix INI-like attributes (`Definition=`, `Text=`, `File=`, analysis settings) with raw device/model text.

| Signal | MC11 | MC9 | Interpretation |
|---|---:|---:|---|
| Files / lines | 456 / 942,559 | 176 / 307,896 | Large regression corpus, but not a clean SPICE-only corpus |
| Literal `.MEAS/.MEASURE` | 3 files / 23 lines | 0 | Some measures are stored as native metadata, so zero is not absence of support |
| Formula ABM signals | 56 files / 275 lines | 19 / 79 | NFV/NFI and related formula usage |
| Table signals | 2 / 20 | 2 / 22 | Small but useful for table-source fixtures |
| Laplace signals | 19 / 77 | 6 / 25 | Formula/table transfer functions |
| Z-transform signals | 14 / 42 | 1 / 3 | Digital-filter modeling is present but uncommon |
| PWL signals | 30 / 39 | 7 / 11 | Source waveform fixtures |
| Noise signals | 10 / 10 | 8 / 8 | Noise settings/expressions |
| Worst-case signals | 28 / 276 | 8 / 22 | Native worst-case metadata |
| Monte Carlo sections | 455 files / 1,299 sections | 175 / 687 | Native analysis metadata, not literal `.MC` directives |
| Fourier settings | 456 files / 3,310 lines | 176 / 1,550 | Native FFT settings |
| Stepping settings | 456 files | 176 files | Native parameter-stepping settings |
| Literal `.AC`/`.DC`/`.TEMP` | 0 | 0 | Expected to be undercounted because the files are native serializations |

High-value sample files for a future, independently authored fixture set are:

| Fixture | What it exercises |
|---|---|
| `MC11/DATA/Measure Commands/Width_Period_Delay.cir` | 13 measurement lines, pulse timing and derived measurements |
| `MC11/DATA/Measure Commands/Bandwidth.cir` | AC measurement expressions |
| `MC11/DATA/Measure Commands/Ripple.cir` | conditional/crossing measurements and native metadata |
| `MC11/DATA/F3.cir` | nonlinear formula source |
| `MC11/DATA/T1.cir` | table source and interpolation |
| `MC11/DATA/L2.cir` | Laplace source |
| `MC11/DATA/Filters/zdomain.cir` | Z-transform source |
| `MC11/DATA/FFT5.cir` | Fourier/behavioral processing |
| `MC11/DATA/ibis3.cir` | subcircuits, PWL, and table-like data |
| `MC11/DATA/NOISEBJT.cir` | BJT noise settings and expressions |
| `MC11/DATA/Worst Case Analysis/WC_DC_OP0.CIR` | worst-case parameter bounds |

## 3. Findings

### What is worth borrowing

1. **A grammar/IR boundary beats line-pattern compatibility.** Micro-Cap’s native files contain attributes and analysis metadata alongside circuit elements. SchemKit should parse into a typed intermediate representation and report unsupported constructs explicitly.
2. **Library resolution is a first-class subsystem.** `.INCLUDE`, `.LIB`, search order, `.MODEL`, `.SUBCKT`, `.MACRO`, `.PARAM`, and local/global scopes are more valuable than one-off device regexes.
3. **Behavioral sources are a high-leverage extension.** SchemKit already has finite-difference B sources; adding a typed expression AST, complex values, conditional operators, and AC/noise contexts enables OTA/gm-cell, filters, and instrumentation without copying vendor models.
4. **Measurements should be composable.** Crossings, windows, derived parameters, and reusable measurement functions fit the existing `measure.rs` and CLI/JSON output model.
5. **Adaptive time stepping is a solver capability, not a parser feature.** LTE, step rejection, and integration method selection affect accuracy and should be designed together.
6. **Model cards need explicit provenance.** A model registry can identify source, license, supported parameters, and whether a model is a test fixture or distributable data.

### Gap against current SchemKit

| Area | Current SchemKit evidence | Micro-Cap reference | Assessment |
|---|---|---|---|
| Netlist model parsing | `netlist.rs:7-57` handles a small `.model` subset and scalar `.param` values | `.MODEL`/`.SUBCKT`/`.MACRO` libraries, parameters, and search order | High-value parser work |
| Expressions | `expr.rs:15-18` has a small real-valued function set | Complex, conditional, Boolean, signal, and user-defined functions | Medium/high value |
| Measurements | `measure.rs:5-17` covers stats, crossings, trig/targ, and AC slope | Extensible measurements with `FROM/TO`, `FIND`, `PARAM`, and reusable macros | Medium effort, high leverage |
| Transient | `solver.rs:1-5` and `lib.rs:3-6` describe backward Euler | LTE-controlled variable steps, Euler/Gear/trapezoidal | High-value numerical work |
| Devices | BJT exists; MOSFET is explicitly absent in `PROJECT_STATE.md:81-87,134-142` | MOSFET, IGBT, JFET, switches, macros, vendor cards | Model work is large; do not start with all vendors |
| Analyses | DC/transient/AC; no noise/disto/PSS | Noise, Fourier, distortion, PSS, Monte Carlo, worst case | Stage by user value |
| Import | KiCAD, `.cir`, project JSON | Native Micro-Cap `.cir`, text/binary CMP/PKG, `.LBR` | Native import is a later adapter |
| Output | CSV/JSON/SVG and PSD | Branch-aware numeric output, spectra, measurements, histograms | Extend existing output model |

### Important boundaries

- MC11 and MC9 are not one interchangeable file format. MC11 component databases are text INI; MC9 `CMP` files are binary, while package files are text.
- A line count for a binary `CMP` file is not a useful format metric.
- The fact that a native file contains a `Stepping` or `Monte Carlo Options` section does not mean SchemKit should silently accept it. It means a future importer must define an explicit mapping into an analysis sweep IR.
- No numerical parity claim is justified without running a licensed Micro-Cap installation on the same fixtures. This research establishes feature and format evidence, not solver equivalence.

## 4. Proposals for schemkit

| Feature | Why it matters (evidence) | Effort S/M/L | Where | Data reuse | Risk |
|---|---|---|---|---|---|
| Typed netlist IR and continuation handling | Native `.cir` mixes attributes, raw devices, models, and analysis metadata; current parser is line-oriented (`netlist.rs`) | M | `crates/schemkit-core/src/netlist.rs`, new IR beside `schematic.rs` | Reimplement grammar; use original fixtures | Medium: parser compatibility and diagnostics |
| `.SUBCKT`/macro hierarchy | MC11 has 18,512 subckt statements; Micro-Cap documents `.SUBCKT`/`.MACRO` resolution | L | `netlist.rs`, `schematic.rs`, compile path | No vendor model data | High: hierarchy, recursion, parameter binding |
| Explicit `.INCLUDE`/`.LIB` resolver | `idh_include.htm` and `idh_lib.htm` define copying, text libraries, binary `.LBR`, and search order | M | `netlist.rs` plus a library-path/config type | Syntax and path semantics only | Medium: cycles, paths, missing files |
| Scoped `.PARAM` and `.DEFINE` environment | `.PARAM` is global below its scope; `.DEFINE` supports values and functions; current parser only collects simple parameters | S/M | `expr.rs`, `netlist.rs` | Reimplement names and semantics | Low/medium: precedence and cycles |
| Measurement IR and derived measurements | `measure.lib` composes `AVG`, `MAX`, crossings, `FIND`, `PARAM`, and power factor | M | `measure.rs`, `results.rs`, CLI JSON | Original measurement fixtures | Medium: event ordering and windows |
| Extended real/Boolean expression set | Micro-Cap documents `MOD`, `DIV`, limits, Boolean operators, and comparison families | M | `expr.rs` | Function names/behavior are API design, not copied data | Medium: discontinuous derivatives |
| Complex expression context | `dB`, `dBm`, `RE`, `IM`, `MAG`, `PH`, and `GD` are needed for AC and Fourier work | M | `expr.rs`, `complex.rs` | Reimplement mathematical definitions | Medium: phase conventions and singularities |
| Formula function sources | `NFV`/`NFI` support time-domain values, AC `FREQ`, and derivative mode | M | `netlist.rs`, `schematic.rs`, `solver.rs` | Original NFV/NFI fixtures | High: AC derivative semantics |
| Table/PWL source layer | `NTV/NTI`, `TABLE`, and PWL support interpolation, trigger, scaling, files, and repeat | M | `netlist.rs`, source model in `schematic.rs` | Original tables and waveforms | Medium: breakpoints and trigger state |
| Laplace transfer sources | Formula/table Laplace sources use frequency interpolation and transient inverse-FFT convolution | L | New transfer-function model in `schematic.rs`, `solver.rs` | No vendor data | High: convolution, stability, accuracy |
| Z-transform sources | Four controlled-source forms and clock-based Z expressions are useful for digital filters | L | New source/device layer beside `schematic.rs` | Original Z expressions | High: sampling and aliasing |
| Harmonic/Fourier/THD post-processing | SchemKit already has FFT/PSD; Micro-Cap adds `HARM`, `HARMN`, `THD`, `IHD`, windows, and spectra | M | `measure.rs`, plot/CLI output | Reuse existing dependency-free FFT | Medium: window/reference-frequency semantics |
| Noise analysis | Thermal, shot, and flicker noise require a separate RMS/no-phase result model | M/L | `solver.rs`, `results.rs`, new noise evaluator | Original resistor/device noise fixtures | High: device noise models and gain definition |
| Adaptive LTE transient | Micro-Cap accepts/rejects points using LTE and halves rejected steps | L | `solver.rs`, transient result type | Reimplement numerical method | High: stability and regression tolerance |
| Trapezoidal/Gear integration | Global settings expose Euler, Gear, and trapezoidal methods; current solver is backward Euler | L | `solver.rs` | Reimplement numerical methods | High: oscillatory/stiff circuits |
| DC parameter/temperature sweeps | `.DC` supports linear/log/list sweeps; analysis limits support temperature lists and stepping | M | `netlist.rs`, `solver.rs`, CLI | Original sweep fixtures | Medium: result dimensionality |
| Monte Carlo and worst-case analysis | Native metadata and CHM show random distributions, extrema, branches, histograms, and seed control | L | `solver.rs`, `results.rs`, CLI | Original statistical fixtures | High: reproducibility and performance |
| MOSFET/IGBT/JFET model layer | Model corpus and CHM document MOSFET, `NIGBT`, JFET, and many vendor cards; current SchemKit lacks MOSFET | L | New device/model module beside `schematic.rs` and `solver.rs` | No vendor libraries; start with documented generic equations | High: capacitance, temperature, convergence |
| Native Micro-Cap adapter | MC11/MC9 `.cir`, CMP, and PKG differ by version and sometimes binary encoding | L | New format module under `netlist.rs` or a sibling module | Grammar observations only; original fixtures | High: proprietary/native details |
| Own regression corpus and provenance manifest | Vendor libraries have mixed licensing markers; tests need stable, redistributable inputs | S | `crates/schemkit-core/tests/fixtures/`, test docs | Original fixtures and explicit license metadata | Low |

### Recommended order

1. **P0:** typed IR, scoped parameters, explicit include/library resolution, measurement IR, and original regression fixtures.
2. **P1:** extended expressions, function/table/PWL sources, harmonic metrics, DC/temperature sweeps, and adaptive LTE.
3. **P2:** noise, Laplace/Z sources, MOSFET/JFET/IGBT models, Monte Carlo, and worst-case analysis.
4. **P3:** native Micro-Cap import, binary CMP/PKG decoding, filter-stage database, waveform-buffer interchange, digital/PSS/optimizer parity.

This order maximizes reuse of existing SchemKit modules (`expr`, `measure`, `solver`, `complex`) and postpones the highest-risk compatibility work.

## 5. Dead ends / что игнорировать

- Do not inspect, execute, quote, or derive anything from KeyGen, HASP, license circumvention, patch, portable-rus, crack, or diagnostic tooling. It is outside the research question and was excluded.
- Do not redistribute `analog.lib`, `irf.lib`, `ti.lib`, `m_igbt.lib`, or any other vendor model library. At least one inspected file explicitly marks its model as unpublished/proprietary; others refer to separate license terms.
- Do not copy `Mcap.inc` or `measure.lib` into SchemKit. Reimplement the small documented behaviors with original code and tests.
- Do not reverse-engineer `Filter.bin`, `WFB.BIN`, or binary MC9 `CMP` before a user-facing import requirement exists. `FILTER.BIN` is documented as a filter-stage database, not a general netlist format.
- Do not assume the MC11 text `CMP` schema applies to MC9; their headers and encodings differ.
- Do not implement all Micro-Cap device models at once. Start with documented generic equations and own fixtures, then add a model registry with provenance.
- Do not treat native metadata counts as a promise of parser support. The scanner sees `Stepping`, Monte Carlo, and Fourier settings, but literal `.AC`, `.DC`, `.TEMP`, and `.MEAS` counts are undercounted by design.
- Do not add a heavy FFT, symbolic-math, or optimization dependency merely to mirror names. SchemKit already has a dependency-free FFT/PSD path; extend it where the semantics are clear.
- Do not claim numerical equivalence from static analysis. A parity claim needs controlled, independently licensed fixtures and a reference run.

## 6. Verification commands

All commands below are read-only with respect to the archives. They use the already-created scratch directory and do not execute Micro-Cap binaries.

```bash
MC11="/Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs/MC11"
MC9="/Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs/Micro-Cap 9 Pro/mc9.0.0.0 CD-Contents"
SCRATCH="/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/microcap"
```

Re-run the exploratory `.cir` scan:

```bash
python3 "$SCRATCH/cir_stats_v3.py"
```

Verify archive inventory and explicitly excluded MC9 diagnostics:

```bash
python3 - <<'PY'
from pathlib import Path
roots = {
    "MC11": Path("/Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs/MC11"),
    "MC9": Path("/Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs/Micro-Cap 9 Pro/mc9.0.0.0 CD-Contents"),
}
blocked = ("keygen", "nohasp", "patch", "crk", "crack", "key diagnostics")
for label, root in roots.items():
    files = [p for p in root.rglob("*") if p.is_file()]
    allowed = [p for p in files if not any(x in part.casefold() for part in p.relative_to(root).parts for x in blocked)]
    print(label, len(allowed), sum(p.stat().st_size for p in allowed))
PY
```

Inspect formats without executing them:

```bash
file "$MC11/Filter.bin" "$MC11/WFB.BIN" "$MC11/Standard.cmp" "$MC9/Standard.cmp" "$MC9/standard.pkg"
strings -n 8 "$MC11/Filter.bin"
shasum -a 256 "$MC11/Filter.bin" "$MC9/Filter.bin"
```

Check the case-insensitive library inventory:

```bash
python3 - <<'PY'
from pathlib import Path
for root in [
    Path("/Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs/MC11/LIBRARY"),
    Path("/Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs/Micro-Cap 9 Pro/mc9.0.0.0 CD-Contents/LIBRARY"),
]:
    files = [p for p in root.rglob("*") if p.is_file() and p.suffix.lower() == ".lib"]
    print(root, len(files), sum(p.stat().st_size for p in files))
PY
```

Verify the required report structure and the proposal table header:

```bash
python3 - <<'PY'
from pathlib import Path
p = Path("/Volumes/Netac_SSD/ai-workstation/Projects/schemkit/docs/reference-research/micro-cap.md")
s = p.read_text(encoding="utf-8")
required = [
    "# Micro-Cap (9 / 11) — reference research",
    "## 1. Package inventory",
    "## 2. Что извлечено",
    "## 3. Findings",
    "## 4. Proposals for schemkit",
    "## 5. Dead ends / что игнорировать",
    "## 6. Verification commands",
    "| Feature | Why it matters (evidence) | Effort S/M/L | Where | Data reuse | Risk |",
]
for item in required:
    assert item in s, item
print("report structure: ok")
PY
```

Workspace checks after any later implementation work, not part of this report-only change:

```bash
cargo fmt --check
cargo check --workspace
cargo test --workspace
```

The current workspace declares Rust edition 2021 and `rust-version = 1.70` in `Cargo.toml`; any proposal that requires a newer toolchain should be treated as an explicit project decision rather than an incidental dependency change.
