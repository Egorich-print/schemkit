# LTspice — reference research
> Автор: исследовательский агент · Дата: 2026-09-24 · Источники: `LTspiceIV.exe`, `LTspice64.exe`, `LTspice64.msi`, `LTspice_26.pkg` в `/Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs/`
>
> Назначение: определить документированную и пригодную для clean-room реализации функциональность LTspice, полезную SchemKit, не копируя исполняемые файлы, примеры, proprietary model data или undocumented device behavior.

## 1. Package inventory

### Scope and method

- Проверены ровно четыре пакета. Исходные файлы только читались; Windows-бинарники не запускались.
- Механический анализ выполнялся через `file`, `7z l -ba`, `7z x` и `strings -n 8`. License bypass, KeyGen, crack и обратная разработка шифрованных библиотек не выполнялись.
- Scratch: `/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/ltspice/`, после уборки диагностических срезов — около 312 MiB.
- Актуальный источник синтаксиса — `LTspice64.msi`: его `LTspiceChangeLog.txt:1` фиксирует LTspice 26.0.2.
- Числа модельных параметров ниже — обзорно наблюдаемые ключи в читаемых cards, а не нормативный список поддерживаемых LTspice параметров. Зашифрованные и opaque-файлы не анализировались.
- Proposals целятся в Rust 2024 / 1.98+ и используют std или уже имеющиеся dependencies; тяжёлые зависимости и другой язык не требуются.

### Archive inventory

| Package | Bytes | Mechanical observation | Research value |
|---|---:|---|---|
| `LTspiceIV.exe` | 17,240,064 | PE32/x86; `7z` показывает 20 PE sections; section timestamps 2016-08-25 (`listing-iv.txt:1-20`) | Старый installer/reference; не baseline синтаксиса |
| `LTspice64.exe` | 62,961,528 | PE32/x86, несмотря на имя; 748 PE/resource entries; section timestamps 2022-12-13 (`listing-x64-exe.txt:1-748`) | Старый Windows installer/reference; не baseline синтаксиса |
| `LTspice64.msi` | 178,244,096 | MSI x64, 450 database pages, create/save date 2026-05-08; `disk1.cab` 138,636,995 B (`listing-msi.txt:19`; `listing-disk1-cab.txt:1-761`) | Основной источник: current help, examples и libraries |
| `LTspice_26.pkg` | 386,681,797 | macOS xar; 7z 17.05 извлёк только первый 16,777,216-B `Payload~` stream (`listing-pkg.txt:1`) | Проверка упаковки/current Mac delivery; payloads не использовались |

`LTspice64.msi` содержит current `LTspice.exe` 68,247,664 B, `examples.zip` 3,744,217 B, `lib.zip` 38,947,602 B, HTML help, `License.txt` и changelog (`listing-disk1-cab.txt:1-14`). Windows CAB содержит 761 listing entry; полностью извлечены нужные docs и оба ZIP, а не весь GUI payload.

## 2. Что извлечено (пути, размеры, счётчики)

### 2.1 Examples corpus

Scratch: `/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/ltspice/extracted/examples/examples/`.

| Metric | Value |
|---|---:|
| Files | 4,338 |
| Extracted bytes | 10,654,517 |
| `.asc` | 4,259 |
| `.plt` | 57 |
| `.asy` | 13 |
| `.lib` / `.txt` / `.wav` / `.vector` | 4 / 3 / 1 / 1 |
| `.cir` / `.raw` | 0 / 0 |
| `.asc` lines | 460,586 |
| `SHEET` records | 4,246 |
| `SYMBOL` records | 52,849 |
| Unique case-folded symbol basenames | 4,210 |

Exploratory scan active `TEXT ... !` blocks после раскрытия escaped `\n` показывает: `.tran` 4,052, `.param/.params` 394/19, `.model` 311, `.ac` 188, `.step` 58, `.meas/.measure` 53/41, `.dc` 40, `.noise` 32, `.options` 23, `.ic` 18, `.func` 14, `.op` 12, `.fra` 12, `.net` 11, `.lib` 8, `.four` 6, `.temp` 6, `.include` 5. Счётчик включает directives внутри embedded `.subckt` и потому не является строгим языковым conformance count.

Формат `.asc` — line-oriented text. `Applications/AD3541R.asc:1-41` показывает `Version`, `SHEET`, `WIRE`, `FLAG`; `:42-82` — `SYMBOL`, `WINDOW`, `SYMATTR`; `:83-87` — active и закомментированные directives. Embedded SPICE text использует escaped line breaks, например `.subckt` и `.step` в `Educational/dimmer.asc:74-77`.

`.plt` не является числовым golden dataset. Например, `Educational/MeasureBW.plt:1-14` хранит pane/trace/axis settings, но не значения waveform.

### 2.2 Library corpus

Scratch: `/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/ltspice/extracted/lib/lib/`.

| Metric | Value |
|---|---:|
| Files | 11,486 |
| Extracted bytes | 68,776,367 |
| `.asy` symbols | 6,566 |
| `.sub` / `.lib` | 2,886 / 2,022 |
| `cmp/standard.*` databases | 8 |
| Other | 4 |

В 4,916 model/primitive artifacts (`4,908` `.sub/.lib` + 8 `standard.*`) классификация даёт 1,199 line-oriented/clear-text files, 840 encrypted text containers и 2,877 opaque/binary files. В `.sub/.lib` отдельно: 1,198 text, 840 encrypted, 2,870 opaque.

Encrypted header прямо запрещает reverse engineering: `lib/sub/Contrib/Toshiba/DIODE/BAS516_enc.lib:1-11` — `LTspice Encrypted File`, permission только для simulations. Это совпадает с documented `.lib` behavior в `msi/payload/libincludealibrary.htm:67-90`. Encrypted payload не исследовался.

В 1,198 читаемых `.sub/.lib` line-start scan даёт 5,685 `.subckt` / 5,573 unique names и 7,331 `.model` / 851 unique names. Комментарии и opaque/encrypted content исключены. Model-type и key inventory:

| Type | Count | Unique observed keys |
|---|---:|---|
| `D` | 4,180 | `AF BV CJO EG EPSILON FC IBV IBVL IKF ILIMIT IS ISR KF LEVEL M N NBV NBVL NR REVEPSILON REVILIMIT ROFF RON RREV RS TIKF TNOM TRS1 TRS2 TT T_ABS VFWD VJ VREV XTI` |
| `SW` | 1,165 | `EPSILON ILIMIT LEVEL LSER ROFF RON VH VSER VT` |
| `VDMOS` | 725 | `CGDMAX CGDMIN CGS CJO G GDSNOI IS KP KSUBTHRES LAMBDA MTRIODE NLEV RB RD RDS RS SUBTHRES VTO` |
| `NPN` | 508 | `AF BF BR C2 CJC CJE CJS FC GAMMA IK IKF IKR IRB IS ISC ISE ISS ITF KF MJC MJE MJS NC NE NF NK NR PTF RB RBM RC RCO RE TF TR VA VAF VAR VJC VJE VJS VTF XCJC XTF` |
| `PNP` | 289 | `AF BF BR CJC CJE CJS FC GAMMA IK IKF IKR IRB IS ISC ISE ITF KF LEVEL MJC MJE MJS NC NE NF NR PTF RB RBM RC RCO RE TF TR TRB1 VA VAF VAR VJC VJE VJS VTF XCJC XTB XTF` |
| `NMOS` | 232 | `AF CGBO CGDO CGSO CJ CJSW DELTA ETA GAMMA IS JS KAPPA KF KP L LAMBDA LD LEVEL MJ MJSW NEFF NFS NSS NSUB PB PHI RD RS RSH THETA TOX TPG U0 UCRIT UEXP UO VMAX VTO W WD XJ` |
| `PMOS` | 91 | `AF CGDO CGSO CJ CJSW DELTA ETA GAMMA KAPPA KF KP L LAMBDA LD LEVEL MJ MJSW NEFF NFS NSS NSUB PB PHI RD RS RSH THETA TOX TPG U0 UCRIT UEXP UO VMAX VTO W XJ` |
| `RES` | 64 | `TCE T_ABS` |
| `PJF` | 36 | `BETA IS VTO` |
| `VSWITCH` | 15 | `ROFF RON VH VOFF VON` |
| `LTRA` | 12 | `C L LEN R` |
| `NJF` | 5 | `BETA CGD CGS IS LAMBDA RD RS VTO` |
| `AKO:P1` | 4 | `CJC CJE IKF IRB IS ISC ISE ITF NE RB RBM RCO RE` |
| `AKO:N1` | 4 | `CJC CJE IKF IRB IS ISE ITF RB RBM RCO RE VAF` |
| `R` | 1 | `R TC1` |

### 2.3 Symbol format

`.asy` также line-oriented text. `lib/sym/res.asy:1-20` содержит `SymbolType`, `LINE`, `WINDOW`, `SYMATTR`, `PIN`, `PINATTR`, `SpiceOrder`; `lib/sym/bv.asy:1-19` аналогично определяет B-source prefix и terminals. Этого достаточно для topology importer, если загружать `.asy` рядом со schematic и применять placement/rotation/mirror к pin coordinates.

## 3. Findings

### 3.1 Current SchemKit baseline

- DC/transient/AC и MNA описаны в `crates/schemkit-core/src/solver.rs:1-5`; `.noise`/`.disto` отсутствуют как analysis modes (`docs/PROJECT_STATE.md:36-42,142`).
- B expressions поддерживают `abs sqrt exp ln log sin cos tanh min max if` и basic comparisons (`crates/schemkit-core/src/expr.rs:3-18,50-100`), но не `time`, `table`, `ddt`, `idt/sdt`, `rand/random` и B `R=/P=/laplace=`.
- E/G parser принимает только numeric gain (`crates/schemkit-core/src/netlist.rs:287-301`), не `table`, `value`, `POLY` или `Laplace`.
- Independent source model содержит только `Dc`, `Pulse`, `Sine` (`crates/schemkit-core/src/schematic.rs:5-32`); SINE здесь не имеет `Phi/Ncycles`, PWL/EXP/SFFM/waveform отсутствуют.
- `.meas` умеет MAX/MIN/AVG/RMS/PP, WHEN и TRIG/TARG, плюс AC SLOPE (`crates/schemkit-core/src/measure.rs:5-13,29-90,138-249`), но не FIND/PARAM/DERIV/INTEG/noise measurements.
- `.param` parser принимает только numeric values (`crates/schemkit-core/src/netlist.rs:10-26`); `.model` — только transistor subset (`netlist.rs:29-57`).
- CLI dispatch читает только `.tran` и `.ac` (`crates/schemkit-cli/src/main.rs:12-38`).
- Dependency-free FFT/PSD и slope уже существуют (`docs/PROJECT_STATE.md:89-98`); circuit `.noise` и waveform `.four` — отдельные gaps.
- Workspace сейчас `edition = "2021"`, `rust-version = "1.70"` (`Cargo.toml:10-14`). Research не меняет эти значения.

### 3.2 Behavioral sources and expressions

LTspice B help документирует:

- `V=`, `I=`, `R=`, `P=`; `ic`, `tripdv`, `tripdt`, `Rpar`; `laplace`, `window`, `nfft`, `mtol` — `msi/payload/barbitrarybehavioralvoltageorcur.htm:43-62`.
- voltage/current nodes, element-current probes, keyword `time` и `pi` — `:63-70`.
- `absdelay/delay`, `ddt`, `idt`, `idtmod`, `sdt`, `table`, `rand/random/white`, Boolean functions/operators — `:71-179,217-243,250-279,305-373`.
- `rand()` детерминирован по integer argument; `random()` меняется плавно. Exact sequence/compatibility не специфицированы и не должны копироваться как black box.

Текстовая проверка current help не находит `temper(`, `dt(` или `sdd(`. Подтверждённые names — keyword `time`, `ddt(x)`, `idt(...)`/`sdt(...)`, `rand(x)`/`random(x)`. Поэтому старые rumors про `temper/dt/sdd` не следует реализовывать как LTspice 26 feature без отдельного источника.

E/G help документирует linear gain, table/CSV table, `Laplace`, `value={expr}` и legacy `POLY(N)`:

- `msi/payload/evoltagedependentvoltagesource.htm:43-68`.
- `msi/payload/gvoltagedependentcurrentsource.htm:43-67`.

`Laplace` — не только parser feature: frequency response получается подстановкой `s=j2πf`, а transient impulse response — inverse Fourier (`evoltagedependentvoltagesource.htm:60-61`). Это отдельная numerical capability.

### 3.3 Independent sources

- SINE поддерживает damping, phase и finite `Ncycles`: `msi/payload/vvoltagesource.htm:120-155`.
- EXP задан двумя time constants: `:156-201`; SFFM — carrier/modulator formula: `:202-240`.
- PWL поддерживает time/value scale factors, nested points, `REPEAT FOR`, `REPEAT FOREVER`, `FILE`, `SCOPEDATA`, expressions, trigger и step-rejection controls: `:241-303`.
- WAV source и multi-channel PCM указан в `:304-308`.
- `dimmer.asc:45,74` и `HalfSlope.asc:21,26-31` показывают, что waveform forms и Laplace чаще записаны прямо в `SYMATTR Value/SpiceLine`, а не в отдельном netlist token stream.

### 3.4 Analyses and post-processing

Current LTspice help перечисляет ровно семь analysis modes: AC, DC sweep, noise, OP, TF, transient и FRA (`msi/payload/dotcommands.htm:43-45`). `.disto`, `.pz` и `.sens` в этом help/reference не документированы; их нельзя выдавать за подтверждённую LTspice 26 surface.

- `.noise` требует отдельного frequency-domain noise solve, output/input-referred density и per-device contributions (`noiseperformanoiseanalysis.htm:43-79`). Вход шума — noiseless independent source; `.meas NOISE ... INTEG` считает quadrature integral (`measureevaluateuserdefinedele.htm:115-126`).
- `.four <freq> [Nharmonics] [Nperiods] traces` выполняется post-transient; default 9 harmonics, window — последний период или весь trace при `Nperiods=-1` (`fourcomputeafouriercomponent.htm:43-51`).
- `.tf` — DC small-signal transfer от node voltage/branch current к independent source (`tffindthedcsmallsignaltransfe.htm:43-51`).
- `.step` поддерживает linear/log/list/file sweeps для source, global param, model param и temperature, до трёх вложенных dimensions (`stepparametersweeps.htm:43-98`).
- `.meas` различает point/range forms, FIND/DERIV/PARAM/WHEN/AT, AVG/MAX/MIN/PP/RMS/INTEG, TRIG/TARG и зависимые measurements (`measureevaluateuserdefinedele.htm:43-75,110-130`).

### 3.5 Netlist composition

- `.param` допускает numeric/string values, expression graph без circular dependencies, subcircuit scope и прямые instance parameters (`paramuserdefinedparameters.htm:43-103`).
- `.include` вставляет file относительно including file (`includeincludeanotherfile.htm:43-50`).
- `.lib` имеет search path, section selection через `.lib ... entry` / `.endl` и encrypted-file mode (`libincludealibrary.htm:43-76`).
- `.subckt` раскрывается до flat netlist; boundary — `.ends` (`subcktdefineasubcircuit.htm:43-56`).
- `X` поддерживает instance parameters и string-valued subcircuit selection (`xsubcircuit.htm:43-63`).
- `.global` переопределяет local nodes на absolute globals; `$G_*` и node 0 уже глобальны (`globaldeclareglobalnodes.htm:43-49`).
- `.save` ограничивает saved traces, wildcards и hierarchy (`savelimitthequantityofsaveddat.htm:43-48`).
- `.backanno` добавляет pin-name port-current metadata в raw output (`backannoannotatethesubcircuitp.htm:43-46`).

Для SchemKit это нельзя реализовать набором regex: нужны typed directives, expression environment, scoped symbols/models, include graph, section selection, path safety и hierarchy flattening.

### 3.6 A-devices and models

A-device help сам называет их proprietary и сообщает, что часть behavior undocumented (`msi/payload/aspecialfunctions.htm:43-48`). Документированы gates, Schmitt triggers, VARISTOR, MODULATE, OTA и terminal behavior (`:48-115`). Это полезный behavioral surface, но не спецификация exact numerics.

- `UniversalOpAmp1.lib:3-13` использует OTA, параметры и expression-defined pole; это clean-room target для generic opamp macromodel, не redistributable data.
- `UniversalOpAmp2.lib:3-18` добавляет switches, diodes и B expressions; `UniversalOpAmp3a.lib:3-18` — table-based G sources. Они показывают staging: linear gain → slew → nonlinear table.
- `PC817.sub:3-11` и `4N25.sub:3-11` используют D, G, C и BJT; текущий SchemKit BJT без parasitics/capacitances ещё не покрывает их полностью.
- `2ndOrderBandpass.sub:3-13` использует expressions, G sources и parameter equations — хороший target для generic behavioral building blocks.
- `capometer.sub:3-37` heavily использует B/G time-domain I/Q equations; это хороший stress test, но не первый production model.

### 3.7 Recommended model candidates

Это reference selection для independently authored equivalents, не список файлов для vendoring. Все выбранные cards содержат ADI/Linear Technology copyright/all-rights-reserved markers; redistributable license не подтверждена.

| Candidate | Size / lines | Coverage | Clean-room implementation | Effort |
|---|---:|---|---:|---:|
| `UniversalOpAmp1.lib` | 548 B / 14 | OTA, gain, output R/C, noise parameter surface | Generic finite-gain/GBW opamp core | M |
| `UniversalOpAmp2.lib` | 921 B / 25 | Switch/diode/B-source slew stage | Supply/output macromodel stage | M |
| `UniversalOpAmp3a.lib` | 1,049 B / 26 | Table nonlinearities and OTA | Saturating nonlinear output | M |
| `UniversalOpAmp3b.lib` | 1,144 B / 35 | Stronger nonlinear output path | Stability/complexity stress test | L |
| `4N25.sub` | 301 B / 11 | Optocoupler D+G+C+BJT | Generic phototransistor optocoupler | M |
| `4N27.sub` | 301 B / 11 | Alternate optocoupler CTR | Parameterized CTR fixture | M |
| `PC817.sub` | 311 B / 11 | LED + current-controlled BJT | CTR parameter and temperature-independence fixture | M |
| `CNY17.sub` | 305 B / 11 | Phototransistor optocoupler | Cross-vendor generic fixture | M |
| `MOC205.sub` | 307 B / 11 | Optotriac-style load | AC optocoupler fixture | M |
| `2ndOrderBandpass.sub` | 357 B / 13 | G-source active filter | Reusable filter macro | M |
| `2ndOrderHighpass.sub` | 357 B / 13 | Parameterized G/L/C high-pass | Reusable filter macro | M |
| `2ndOrderLowpass.sub` | 359 B / 13 | Parameterized G/L/C low-pass | Reusable filter macro | M |
| `2ndOrderNotch.sub` | 367 B / 14 | Parameterized notch | Reusable filter macro | M |
| `capometer.sub` | 928 B / 37 | Time-domain B/G quadrature model | Behavioral IQ test | M |
| `ISO16750-2.lib` | 9,715 B / 259 | Automotive transient source library | Public-standard waveform fixtures after standards review | M/L |

### 3.8 Objective regression references

В corpus нет `.raw` или числовых golden traces. Эти примеры поэтому являются parser/structural fixtures; численные ожидания нужно выводить из equations и создавать self-authored inputs, а не приписывать LTspice.

| Example | Lines | High-value syntax | Objective use |
|---|---:|---|---|
| `Applications/AD4084.asc:369-429` | 446 | PULSE/SINE, params, noise INTEG, AC FIND/WHEN, dependent PARAM | Проверка нового noise/measurement IR на реальном dependency graph |
| `Applications/ADAQ7768-1.asc:177-190,236-265` | 285 | `table()` params, list step, noise/AC measurements | Expression table + batch measurements |
| `Educational/100W.asc:316-320` | 319 | `.four`, detailed BJT, step, THD comment | Self-authored THD oracle; vendor card не копировать |
| `Applications/AD4884.asc:213-257` | 269 | Expressions, PULSE/SINE, noise, AC FIND, options | Behavioral param/measurement compatibility |
| `Applications/ADAQ4380-4.asc:174-257` | 264 | PULSE/SINE, parameter expressions, noise | Mixed source/noise parser stress |
| `Applications/LTZ1000.asc:149-156` | 156 | `startup`, `.meas PARAM`, `.temp`, `.step`, `.options` | Startup + sweep orchestration |
| `Educational/dimmer.asc:61-77` | 79 | B expression, embedded `.subckt/.model/.param`, step | Hierarchy plus B source; nonstandard symbol prefix stress |
| `Educational/UHFpreamp.asc:82-216` | 232 | Transmission line, BJT subckt, SpiceLine SINE, AC | BJT/tline/import regression |
| `Educational/PLL.asc:43-86` | 88 | MODULATE/XOR/Schmitt, E/G Laplace, `rand(time)` | Behavioral and A-device boundary test |
| `Educational/HalfSlope.asc:19-31` | 33 | Laplace G, PULSE, transient | Analytic transfer-function oracle from displayed formula |

`HalfSlope.asc:26` gives `H(s)=1/sqrt(1+1u*s)/(1+5n*s)^2`; magnitude and cutoff can be calculated independently. `dimmer.asc:65` gives a small behavioral voltage×current product invariant. These are stronger than copying vendor output.

### 3.9 `.asc` import boundary

- **S:** line tokenizer/parser for `Version`, `SHEET`, `WIRE`, `FLAG`, `SYMBOL`, `SYMATTR`, `TEXT`; preserve unknown records losslessly.
- **M:** topology importer: resolve `.asy` `PIN`/`SpiceOrder`, placement R0/R90/… and M0/M90/…, union coincident transformed pin/wire coordinates, map `Value`/`Value2`/`SpiceLine`, decode `!` directives and escaped `\n`.
- **L:** faithful editor import: annotation, fonts, `LINE`/`RECTANGLE`/`ARC`, junction dots, probes, hierarchy and all symbol attribute variants.
- **XL:** bidirectional native editor compatibility с round-trip всех undocumented/version-specific fields. Не начинать с этого.

`AD3541R.asc:1-87` и `res.asy:1-20` уже доказывают минимальный M-scope. Full-fidelity rendering — отдельный L milestone. Agent-first output должен сразу попадать в существующие `--inspect/--nets/--part` JSON/текстовые queries (`docs/PROJECT_STATE.md:59-82`), а editor fidelity — в отдельный последующий milestone.

## 4. Proposals for schemkit

| Feature | Why it matters (evidence) | Effort S/M/L/XL | Where | Data reuse | Risk |
|---|---|---|---|---|---|
| P0: `.asc` topology importer | 4,259 text schematics; `AD3541R.asc:1-87` + `res.asy:1-20` дают минимальный grammar | M | new importer beside `kicad`, project graph | Clean-room parser; self-authored fixtures | Medium: rotations, duplicate coordinates, symbol variants |
| P0: typed netlist/composition IR | LTspice имеет params, include/lib sections, subckt/X, global; current parser line-based | L | `netlist.rs`, new directive/library IR, compile path | Syntax and public semantics only | High: precedence, recursion, paths, cycles |
| P0: expression-backed `.param` | Current numeric-only parser; LTspice supports scoped graph and strings (`paramuserdefinedparameters.htm:43-103`) | M | `expr.rs`, `netlist.rs` | Reuse expression evaluator | Medium: string typing and cycles |
| P0: source waveform layer | PWL/EXP/SFFM/SINE extensions and WAV in `vvoltagesource.htm:120-308`; current only DC/Pulse/Sine | M | `schematic.rs`, `netlist.rs`, transient evaluator | Original tables/waveforms | Medium: discontinuity, trigger/reset, file parsing |
| P1: B source forms and solver context | B `R/P/ic/Rpar/trip`, `time/table/ddt/idt/random` (`barbitrary...htm:43-279`) | M/L | `schematic.rs`, `expr.rs`, `solver.rs` | Documented behavior, original fixtures | High: stateful functions, AC semantics, trip rejection |
| P1: E/G table, `value`, POLY | E/G help `43-68`; current parser numeric gain only | M | `netlist.rs`, `schematic.rs` | Standard interpolation/equation behavior | Medium: interpolation/extrapolation and nonlinear AC |
| P1: `.four` and measurement completion | Existing FFT; `.four` and FIND/PARAM/INTEG semantics documented | M | `measure.rs`, CLI/UI result model | Reuse current FFT; own waveforms | Medium: phase/window and noise integration |
| P1: `.tf` | Small DC linearized analysis (`tffind...htm:43-51`) | S | `solver.rs`, results/CLI | DC derivatives or linear solve | Low/medium: source handling and sign conventions |
| P1: `.step` batch orchestration | Source/param/model/temp, log/list/file sweeps (`stepparametersweeps.htm:43-98`) | M | analysis plan, CLI/UI | Own sweep cases | Medium: dependencies, cancellation, result shape |
| P1: circuit `.noise` | Requires Johnson/shot/flicker sources and separate output/input traces (`noiseperformanoiseanalysis.htm:43-79`) | M/L | device noise descriptors, `solver.rs`, results | Synthetic resistor/diode/BJT fixtures | High: covariance, units, small-signal operating point |
| P2: Laplace E/G/B | Documented frequency + inverse-FFT transient response (`evoltagedependent...htm:60-61`) | L | transfer-function parser/evaluator, transient convolution | Original rational functions | High: stability, bandwidth, accuracy |
| P2: documented A-device subset | Gates, Schmitt, VARISTOR, MODULATE, OTA are documented but proprietary (`aspecialfunctions.htm:43-115`) | L | behavioral device registry, tests | Reimplement documented behavior; no cards | High: undocumented details and convergence |
| P2: full proprietary A/library parity | Help explicitly says proprietary/undocumented; corpus has thousands of cards | XL | ecosystem/device registry | Not feasible as blanket vendor import | Very high: licensing and numerical fidelity |
| P2: faithful `.asc` editor import | Geometry, annotations, hierarchy, all attributes are beyond topology extraction | L | UI/import/export layer | Format grammar reimplemented independently | Medium/high: version drift and round-trip |

Рекомендуемый порядок: сначала `.asc` topology import + typed netlist/composition, затем params/waveforms и B/E/G, затем measurements/`.tf`/`.step`/noise. Laplace и proprietary A-device parity — после появления regression infrastructure.

## 5. Dead ends / что игнорировать

1. **Копировать или vendor-ить `examples.zip`/`lib.zip`.** `License.txt:6-14` разрешает internal use/copy PC Software, запрещает distribution и derivative works; model cards дополнительно имеют собственные copyright/all-rights-reserved terms.
2. **Считать software license гарантией для model data.** Appendix A перечисляет отдельные third-party licenses, но каждый файл всё равно требует проверки provenance. Нет blanket redistributable license на весь corpus.
3. **Расшифровывать 840 encrypted files.** Header прямо запрещает reverse engineering; simulation permission не даёт права извлекать technology.
4. **Копировать A-device code/equations из undocumented behavior.** Help прямо называет devices proprietary; допустима только независимая реализация явно documented behavior.
5. **Строить numeric compatibility по `strings`.** `strings` годится для поиска syntax/UI candidates, но не доказывает semantics, defaults или compatibility.
6. **Заявлять solver parity без numeric golden data.** В examples нет `.raw`; `.plt` содержит plot settings. Нужны self-authored analytic fixtures и отдельно лицензированный differential oracle, если он вообще доступен.
7. **Добавлять `.disto/.pz/.sens` как доказанные LTspice 26 features.** Их нет в current dot-command/analysis help; сначала нужен отдельный источник/требование.
8. **Добавлять `ringmod`, `one-shot`, отдельный `S`-element behavioral source или `temper/dt/sdd` без evidence.** В current help подтверждены `MODULATE`, `time`, `ddt`, `idt/sdt`, `rand/random`; `S` — voltage-controlled switch.
9. **Тратить время на полный `LTspice_26.pkg` payload.** 7z извлёк только partial concatenated xz stream; MSI уже даёт нужные current docs/corpus.
10. **Сначала строить full-fidelity `.asc` editor.** Для агентного workflow topology/connectivity/directives importer даёт больше ценности при меньшем риске.
11. **Импортировать все vendor models.** Model-type corpus dominated by D/SW/VDMOS/BJT и proprietary macros; сначала generic primitives, optos, filters и behavioral building blocks.

Это исследовательская оценка, не legal advice; redistribution и compatibility decisions требуют отдельной license/provenance review.

## 6. Verification commands

Команды read-only, не запускают LTspice и не требуют `cargo`.

```bash
ARCH='/Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs'
SCRATCH='/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/ltspice'

file "$ARCH/LTspiceIV.exe" "$ARCH/LTspice64.exe" \
  "$ARCH/LTspice64.msi" "$ARCH/LTspice_26.pkg"
stat -f '%N|%z' "$ARCH/LTspiceIV.exe" "$ARCH/LTspice64.exe" \
  "$ARCH/LTspice64.msi" "$ARCH/LTspice_26.pkg"
du -sh "$SCRATCH"
```

```bash
7z l -ba "$ARCH/LTspice64.msi" | wc -l
7z l -ba "$SCRATCH/msi/disk1.cab" | wc -l
7z l -ba "$SCRATCH/msi/payload/examples.zip" | wc -l
7z l -ba "$SCRATCH/msi/payload/lib.zip" | wc -l
```

```bash
python3 - <<'PY'
from collections import Counter
from pathlib import Path

root = Path('/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/ltspice/extracted')
for name in ('examples/examples', 'lib/lib'):
    files = [p for p in (root / name).rglob('*') if p.is_file()]
    print(name, 'files=', len(files), 'bytes=', sum(p.stat().st_size for p in files))
    print(Counter(p.suffix.lower() for p in files).most_common())

asc = list((root / 'examples/examples').rglob('*.asc'))
lines = symbols = sheets = 0
names = set()
for p in asc:
    text = p.read_bytes().decode('cp1252', errors='replace')
    lines += len(text.splitlines())
    sheets += sum(line.startswith('SHEET ') for line in text.splitlines())
    for line in text.splitlines():
        if line.startswith('SYMBOL '):
            symbols += 1
            names.add(line.split()[1].replace('\\', '/').split('/')[-1].lower())
print('asc=', len(asc), 'lines=', lines, 'sheets=', sheets,
      'symbols=', symbols, 'unique_symbols=', len(names))
PY
```

```bash
python3 - <<'PY'
from collections import Counter
from pathlib import Path

root = Path('/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/ltspice/extracted/lib/lib/sub')
files = [p for p in root.rglob('*') if p.suffix.lower() in {'.sub', '.lib'}]
classes = Counter()
types = Counter()
for p in files:
    data = p.read_bytes()
    if data.startswith(b'* LTspice Encrypted File'):
        classes['encrypted'] += 1
        continue
    text = None
    for encoding in ('utf-8', 'cp1252', 'latin-1'):
        try:
            text = data.decode(encoding)
            break
        except UnicodeDecodeError:
            pass
    printable = sum(c.isprintable() or c in '\r\n\t' for c in text)
    if '\0' in text or not text or printable / len(text) < 0.98:
        classes['opaque'] += 1
        continue
    classes['text'] += 1
    for line in text.splitlines():
        stripped = line.strip()
        if stripped.startswith('*'):
            continue
        fields = stripped.split()
        if len(fields) >= 3 and fields[0].lower() == '.model':
            types[fields[2].split('(')[0].upper()] += 1
print('sub_lib=', len(files), classes)
print('model_types=', types.most_common())
PY
```

```bash
rg -n 'LTspice 26\.0\.2' "$SCRATCH/msi/payload/LTspiceChangeLog.txt"
rg -n 'Syntax of behavioral (voltage|current)|Rpar|laplace=|time|ddt\(|idt\(|sdt\(|rand\(|random\(' \
  "$SCRATCH/msi/payload/barbitrarybehavioralvoltageorcur.htm"
rg -n 'There are seven different types|\.TF|\.NOISE|\.FOUR|\.STEP' \
  "$SCRATCH/msi/payload/dotcommands.htm"
rg -n 'reverse engineer|not distribute|PC Software' \
  "$SCRATCH/msi/payload/License.txt"
```
