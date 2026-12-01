# Аудит численного ядра schemkit

> **Historical snapshot (2026-09-24).** Findings below were valid for the code of that day and have since been fixed; see the `-fixes` reports, `CHANGELOG.md` 2026-09-25 and `fix-verification.md`. Test counts and BLOCKED verdicts in this file describe the pre-fix state.

> **Harness removed 2026-09-25.** During the repository cleanup the external
> harness `audit-solver` was deleted along with the other scratch harnesses. The findings
> below stand — the numbers, reproductions and verdicts are in this report — but
> the exact throwaway harness is no longer available to re-run. See
> `cleanup-2026-09-25.md`.
Дата: 2026-09-24. Область: `crates/schemkit-core/src/solver.rs`, `mna.rs`, `complex.rs`, `unit.rs`; `schematic.rs` и `netlist.rs` использованы только для контекста. Код проекта не изменялся. Внешний harness был в `/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/audit-solver/` и удалён 2026-09-25 (см. баннер выше).

## 1 Verdict

**BLOCKED: численное ядро пока не соответствует критерию «честный результат без тихих неверных ответов».**

Baseline зелёный (`104` unit-теста + `5` integration-тестов), но harness воспроизвёл обычные для заявленного SPICE-подобного ядра случаи:

- любой AC-анализ схемы с индуктивностью структурно сингулярен;
- MOSFET создаёт незанятую branch-переменную и не проходит DC/transient;
- диод без ограничения шага Newton возвращает конечный, но аналитически неверный результат;
- 0 Ω net-tie возвращает `Ok` с `NaN`, а CLI сериализует его как `null`;
- B-источник с `I(V...)` теряет branch-current AC-часть;
- transient initial solve не соответствует transient topology, а публичный API падает на malformed input.

Плотная MNA и backward Euler сами по себе выбраны разумно для небольших схем, но исправления должны сохранить эту стратегию, а не маскировать ошибки. Небезопасный Rust/UB в аудируемом production-коде не найден; найденные panic — memory-safe, но всё равно нарушают контракт `Result`.

## 2 Findings

| Severity | Файл:строка | Проблема | Влияние | Доказательство | Минимальный фикс | Effort S/M/L |
|---|---|---|---|---|---|---|
| blocker | `solver.rs:46-54, 872-878, 997-1008` | `branch_indices` резервирует branch для `Inductor`, но AC stamp использует только \(Y=1/(j\omega L)\) и не заполняет branch row/column. | Любая AC-схема с L, включая RLC, не решается. GMIN не помогает, потому что чинит только node diagonals. | `cd /Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/audit-solver && cargo run --release --quiet -- ac` → `RL f=1000.0: Err(AC matrix singular)`; `RLC AC Err(...)`. | Использовать отдельную branch-карту для AC без inductor-current unknowns либо добавить согласованное уравнение `V-jωLI=0`. | S |
| blocker | `solver.rs:46-54, 547-555, 981-984` | `Mosfet` получает branch index, но DC/transient/AC блоки являются пустыми placeholder-комментариями. | M-компонент из `schematic.rs`/netlist не анализируется ни в одном режиме. | `cargo run --release --quiet -- stamps` → `MOSFET: Err(DC matrix singular)` и `MOSFET transient: Err("transient matrix singular at step 1")`. | До реализации Level-1 companion хотя бы отклонять M до построения матрицы с явной диагностикой; полная реализация M — отдельная задача. | M |
| blocker | `solver.rs:350-405, 564-577` | Диодный Newton не вызывает `pnjlim`, не ограничивает экспоненту и не имеет отдельного `converged`-флага; после лимита итераций возвращается `last_x`. | На низком последовательном сопротивлении получается конечный неверный ответ вместо ошибки/ограничения шага. | `cargo run --release --quiet -- nonlinear` для `10 V / 1 Ω` → `out=4.447039569756431`, `gd=1.996620758994222e64`; независимый root расчёта ниже: `0.771707679196548`, остаток в точке результата `-5.161264662000210e+62`. Для `100 V / 0.1 Ω` → `Err(DC matrix singular)`. | Применить junction limiting к диоду, ограничить недопустимый экспоненциальный аргумент и возвращать ошибку с residual/iteration count при не-convergence. | M |
| major | `solver.rs:211-213, 337-340, 382-386` | `pnjlim` получает raw `Vbe/Vbc` и положительный `vcrit`; для PNP forward junction `Vbe` отрицателен, поэтому условие `vnew > vcrit` не срабатывает. Внутренний `bjt_eval` при этом переворачивает знаки. | Насыщенный PNP с сильным forward bias может упасть вместо честного DC-результата; PNP и NPN используют разные ограничители. | `cargo run --release --quiet -- nonlinear` → `PNP base=-0.7: Ok ...`; `PNP base=-1: Err(DC matrix singular)`; `-2` и `-5` также `Err`. | Ограничивать polarity-adjusted junction voltages и signed critical voltage; валидировать `is/bf/br`. | M |
| blocker | `solver.rs:451-488; mna.rs:22-29` | Нет проверки номинала и terminal validity; `1.0 / 0.0` stamps `inf`, после elimination получается `NaN`, но API возвращает `Ok`. | 0 Ω net-tie/closed switch/short ошибочно выглядит успешным результатом; CLI JSON теряет признак ошибки, выводя `null`. | `cargo run --release --quiet -- stamps` → `0ohm tie with load: Ok nodes=[NaN, NaN, NaN, NaN]`. `zero-tie.cir` через CLI → `{ "a": null, "b": null, "in": null }`. | Для passive R/C/L проверять finite/nonnegative; для shorts явно объединять узлы либо возвращать диагностируемую ошибку, но не пропускать `inf/NaN`. | M |
| major | `solver.rs:451-488, 564-577, 173-188` | Отрицательные и нечисловые параметры не проверяются: отрицательный `Is` меняет знак модели, `bf=0` даёт singular, `NaN/Inf` проходят дальше. | Возможны физически невозможные результаты вместо ошибки; passive/active semantics не определены. | `cargo run --release --quiet -- nonlinear` → `diode is=-1e-12 ... out=10.66730924914358`; `BJT is=-1e-14 ... collector=13.324614831625238`; `BJT ... bf=0 ... Err(DC matrix singular)`. | Единый preflight значений компонентов: finite, допустимые знаки, положительные time constants/model gains; для допустимого negative-R задать явную политику. | M |
| major | `solver.rs:61-69, 283-287, 371-385, 895-938`; `mna.rs:22-29`; `complex.rs:78-85` | Публичные структуры допускают malformed input, но нет preflight; `unwrap`/индексация находятся на production paths. | Panic вместо `Err` на пустой схеме, неверном node index, expression node и чужом `DcResult`; low-level API также не проверяет размеры. | `cargo run --release --quiet -- panics` → `empty Schematic::default ... PANIC` (solver.rs:67), out-of-range resistor → `mna.rs:23`, expression node → `solver.rs:285`, forged DcResult → `solver.rs:938`, wrong complex shape → `complex.rs:85`. | Валидировать `nets/components/nodes/branch vectors/result lengths` до stamp; низкоуровневые `stamp` либо оставить явно low-level, либо диагностировать через `Result`. | M |
| major | `solver.rs:250-266, 407-425, 917-935` | AC-контекст behavioral source получает только `dc.node_voltages`, без branch currents. `XCtx::branch` для индекса `>= nn` возвращает 0; Jacobian по branch currents отсутствует. | Любой `B` с `I(V...)` не имеет правильной AC small-signal части; voltage-type B с branch-current expression также неверен. | `cargo run --release --quiet -- bsrc`: B против эквивалентного CCCS → DC `0.666666666511446` против `0.666666666666667`, но AC B `re=0.5` против CCCS `re=0.666666666666667`. | Сохранить полный DC solution/branch currents и вычислять B AC stamp с ними; для связанных branch unknowns нужен полный Jacobian. | M |
| major | `solver.rs:598-603, 701-795` | Initial solve использует другую branch-карту, не ставит B/M/nonlinear components и при неудаче подставляет `vec![0.0; n]` через fallback. | `t=0` может быть физически неверным; ток/напряжение состояния и F/H/B semantics зависят от порядка компонентов. | `cargo run --release --quiet -- transient-special` → B voltage `t0=0`, `t1=2` (ожидаемое `t0=2`); F после B source → `t0=0`, `t1=1` (ожидаемое `t0=1`). Обычный diode transient → `t0=5.0`, при DC reference `0.5741473392`. | Строить initial matrix той же topology/branch map, включить companions и IC; singular/error не заменять silently нулевым vector. | L |
| major | `solver.rs:590-596, 628-693` | `tstop/tstep` округляется, но последний timestamp — `num_steps*tstep`; non-integral stop может не достигаться или перескочить. Источники выбираются только в фиксированных точках, breakpoints discontinuity отсутствуют. | Нарушается заданный stop и точность около pulse/PWL edges. | `cargo run --release --quiet -- transient` → при `dt=3 ms, stop=10 ms` последнее `t=9 ms`; при `dt=4 ms, stop=10 ms` последнее `t=12 ms`. Pulse `td=1 ms`, `dt=0.3 ms` не имеет sample at `1 ms`. | Требовать целое число шагов либо делать последний partial step; явно документировать/добавить breakpoint policy. | S |
| major | `solver.rs:845-849, 1014-1019` | `freq` не проверяется на finite/positive; `f=NaN` возвращается как `Ok(NaN)`, а `f=0` с L даёт `NaN` из `1/(jωL)`. | Невалидный sweep загрязняет результат вместо диагностики; zero-frequency policy не определена. | `cargo run --release --quiet -- ac` → `RC f=NaN: ... NaN ... finite=false`; `RL f=0.0: ... NaN ... finite=false`; отрицательная частота даёт корректную для real-system conjugation. | Ввести единый контракт `finite f>0` (или отдельно определить DC/zero), проверять результат и special-case индуктора. | S |
| major | `mna.rs:40-53`; `complex.rs:83-95`; `solver.rs:120-140, 994-1005` | Singular test использует абсолютный `1e-15` без scaling; fallback GMIN включается молча и только при singular. | Валидные high-impedance схемы получают физически неверный результат; GMIN маскирует масштаб ошибки. | `cargo run --release --quiet -- scaling` → `1pA into 2e15ohm: ... 0.9995002498750625`, аналитически `2000 V`; `System A=[1e-16], b=[1]: solve=None`, exact `1e16`. | Ввести relative/scaled pivot criterion, проверять finite solution и явно сообщать о GMIN; не применять blanket GMIN как замену singular detection. | M |
| major | `unit.rs:9-58`; `schematic.rs:9-31`; `netlist.rs:81-143, 1228-1232` | PWL не представлен в `SourceWaveform` и parser явно отвергает `WAVE PWL`; P/S/W/U не являются native solver components. | Нет явного representation для части waveform/switch/net-tie путей; KiCAD pot/LED/opamp нормализуются upstream в примитивы, а closed switch/net-tie может превратиться в необработанный 0 Ω/open path. | `cargo run --release --quiet -- stamps` → `V1 ... WAVE PWL ... = Err("unknown WAVE type 'PWL'")`; `S1`/`U1` → unknown component. Baseline release tests при этом проходят `opamp_maps_to_high_gain_vcvs`, `device_led_is_led_not_inductor`, `potentiometer_expands_to_two_resistors`, `grounds_stay_separate_and_are_tied_by_nt1`. | Либо добавить явные поддержанные representations/parser, либо оставить раннюю честную диагностику; closed switch/net-tie не должен попадать в необработанный 0 Ω path. | M |
| major | `unit.rs:23-41`; `solver.rs:452, 461, 474` | `parse_value` принимает overflow `1e309` как `Ok(inf)`, а stamps не проверяют finite values. | Нечисловой номинал проходит через публичный API и загрязняет матрицу/JSON. | `cargo run --release --quiet -- units` → `parse_value("1e309") = Ok(inf)`. | Проверять `is_finite` и диапазон после parse; не передавать inf/NaN в stamps. | S |
| minor | `mna.rs:37-83`; `complex.rs:80-123`; `solver.rs:283-285, 350-365, 632-646` | Dense solve клонирует матрицу и RHS на каждый вызов; `System::new` создаётся на каждой Newton-итерации; B gradient делает `x.to_vec()` для каждого node. | Заметная цена на больших AC/Newton прогонах; это не доказательство необходимости sparse rewrite. | `cargo run --release --quiet -- alloc` → `System::solve n=10: allocations=3`, linear DC `14`, hard diode `610`. Release benchmark: n=100 median `0.068375 ms`, n=500 `7.653792 ms`, n=1000 `54.117833 ms`; 3 allocations/solve, 8,016,000 bytes at n=1000. | Сначала переиспользовать рабочие буферы/разделить build и solve; sparse/iterator rewrite рассматривать только после измерения реальных netlist. | M |
| minor | `unit.rs:60-63` | `strip_units` только `trim`, хотя документация говорит о label parsing; trailing units (`1kOhm`, `4k7Ω`) отвергаются. | Неудобный/невнятный API, но базовый SPICE suffix/infix разбор работает. | `cargo run --release --quiet -- units` → `strip_units("10 kOhm") = "10 kOhm"`, `parse_value("1kOhm") = Err(...)`; `1K`, `1MEG`, `4k7`, `1u5`, `2M2` проходят. | Удалить dead API или реализовать обещанный strip; отдельно решить политику labels. | S |

В production `solver.rs` на момент аудита: 13 явных `unwrap/expect` (4 `expect`, 9 `unwrap`) и 11 `unwrap_or/unwrap_or_else` fallback-сайтов. Большинство внутренних branch-инвариантов безопасны для корректного `Schematic`, но `unwrap_or(0.0)` в `XCtx` и all-zero initial fallback маскируют отсутствие данных; malformed public input всё равно достигает индексации и паникует.

## 3 Проверено и корректно

### MNA, знаки и единицы

- Резистор, источник напряжения и источник тока stamp-ятся с правильными диагональными/взаимными знаками (`solver.rs:451-503`). `cargo run --release --quiet -- stamps` для 5 V, 1 kΩ/1 kΩ дал `mid=2.5`, `source_i=-0.0025`; токовый источник 1 mA через 1 kΩ дал `1.0 V`.
- Конденсатор в DC открыт (`solver.rs:458-468`), его transient companion `C/dt` использует `Vprev`; индуктор в DC замкнут (`solver.rs:470-488`), BE companion использует `-L/dt*Iprev`. Обычный RL transient из встроенного теста проходит.
- RC AC на `fc=159.154943 Hz` дал `re=0.5`, `im=-0.5`, `|H|=0.707106781186548`, phase `-45°`; dB по `20*log10(|H|)=-3.0102999566 dB` (`complex.rs:16-39`, `solver.rs:865-878`). Отрицательная частота дала сопряжённый отклик с обратным знаком фазы.
- E/G/F/H DC stamps и их AC-эквиваленты проверены harness-ом `controlled-ac`: E `(2,0)`, G `3`, F `10`, H `1` (`solver.rs:509-545, 946-979`); знаки совпали с принятой в проекте конвенцией. Встроенные тесты `vcvs_amplifier`, `vccs_transresistance`, `cccs_current_mirror`, `ccvs_transresistance` проходят.
- B-источник, зависящий только от node voltage, работает в DC/AC (`solver.rs:292-319, 917-935`); квадратичный B source и эквивалент VCCS проходят встроенные тесты. Ограничение относится только к branch-current B из finding о B-источниках.
- NPN Ebers–Moll stamp и BJT small-signal conductances согласуются с аналитикой (`solver.rs:173-248, 894-915`). Harness для `Vbe=0.65`, `Rc=10 kΩ` дал `Vc=1.6753851683748`; аналитический `Ic=0.000832461483148 A`, `Vc=1.6753851685248`. Finite-difference проверка `gpi/gmu/gm/goc` совпала с формулами до численной точности.
- Обычный 5 V/1 kΩ диод дал `Vd=0.5741473392 V`, `Id=4.4258527 mA` (`solver.rs:564-577`); встроенные DC/rectifier тесты проходят. PNP в умеренном forward bias (`-0.7 V`) также проходит.

### Transient

- Backward Euler RC-step совпал с аналитикой в пределах BE-ошибки (`solver.rs:580-696, 816-821`): при `dt/tau=0.001` итог `0.993245198309456` против точного `0.993262053000915`, при `dt/tau=0.5` — `0.982658470084167` против точного `0.993262053000915`. Это ожидаемая первая погрешность метода, а не расхождение со схемой дискретизации.
- Источники `Pulse` и `Sine`, скачки source и fixed-step sampling воспроизводятся существующими тестами (`schematic.rs:40-112`, `solver.rs:811-838`); t=0 для обычного DC divider корректен (`0.5 V`).
- При нулевых исходных состояниях ёмкость и индуктивность обновляются ожидаемо (`solver.rs:598-603, 677-690`). Для индуктивности с параллельным 1 kΩ bleed токовый ramp дал `v(0)=1 V`, `v(0.1 ms)=0.0099009901 V`; это BE-значение `1/(1+dt·R/L)`, а не точное значение непрерывной экспоненты для такого грубого шага.

### AC, fallback и parser

- RC AC transfer, phase и отсутствие DC offset проверены (`solver.rs:879-893, 987-1008`): DC `5 V` при AC source не появляется в phasor; встроенные `ac_rc_10hz_dc5` и `ac_rc_lowpass` проходят.
- Floating capacitor island и floating source terminal проходят встроенные GMIN-тесты (`solver.rs:1586-1615, 1741-1763`) и дают конечные значения. Это проверка поведения convention, но не доказательство, что GMIN не искажает high-Z схемы (см. finding о GMIN).
- `parse_value` корректно различает SPICE `M=milli` и `MEG=mega`, регистр, `k/u/n/p/f`, infix `4k7/1u5/2M2`, decimal mantissa и ошибки unknown suffix (`unit.rs:9-58`). Базовые whitespace также проходят.

### Производительность и safety

- Внутренний цикл elimination не делает heap allocation; allocation происходит на входах `solve()` и при создании матриц (`mna.rs:34-38`, `complex.rs:77-82`). На synthetic dense SPD MNA размером 100/500/1000 неизвестных release median составил `0.068375/7.653792/54.117833 ms` (3 повтора, подробности в section 5).
- `unsafe` в четырёх audited production files не найден. Это не исключает panic/OOM: malformed dimensions и чрезмерный `n*n` всё ещё требуют trust-boundary validation.

## 4 Пробелы в тестах

1. Нет AC-теста с хотя бы одной индуктивностью; нет RLC/negative/zero/NaN frequency tests.
2. Нет solver-тестов для `Mosfet`; M только проверяется upstream-импортом.
3. Нет AC-теста B-источника с `I(V...)`; существующий `bsrc_reads_branch_current` проверяет только DC.
4. Нет transient-тестов B/F/H с несколькими branch-unknown, с B/M/nonlinear initial state, и нет API для ненулевых IC ёмкости/индуктивности.
5. Нет тестов `tstop/tstep` с нецелым отношением, pulse discontinuity/breakpoint, очень малого и очень большого `dt`, а также контроля non-convergence.
6. Нет тестов 0 Ω tie/closed switch, отрицательных/NaN/Inf номиналов, `vt=0`, BJT `bf/br/is` validation и BJT PNP saturation.
7. Нет проверки масштабно-зависимого singular detection, finite residual, ill-conditioned matrix и публичного `DcResult` mismatch.
8. Нет panic-тестов для `Schematic::default`, invalid node/control index, malformed complex dimensions и `System::stamp` out-of-range.
9. Нет parser-тестов overflow (`1e309`), trailing units/labels и PWL; `strip_units` не покрыт.
10. Нет benchmark/alloc regression для 100/500/1000 unknowns и Newton с B source.
11. Нет end-to-end numeric assertions для pot/switch/LED/net-tie/opamp после upstream normalization; connectivity/import tests не доказывают корректность stamp.

## 5 Команды проверки

### Baseline

```text
cd /Volumes/Netac_SSD/ai-workstation/Projects/schemkit
cargo test -p schemkit-core --release
```

Фактический результат: `104 passed; 0 failed` для lib, `5 passed; 0 failed` для `tests/polivoks.rs`, doc-tests `0`.

### Harness

```text
cd /Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/audit-solver
cargo run --release --quiet -- all
```

Ключевые фактические строки:

```text
0ohm tie with load: Ok nodes=[NaN, NaN, NaN, NaN]
MOSFET: Err(DC matrix singular)
diode 10V/1ohm: Ok nodes=[8.617062054521033e-16, 10.0, 4.447039569756431] ... gd=[1.996620758994222e64]
B branch-feedback AC re=0.500000000000000 ... CCCS AC re=0.666666666666667
RL f=1000.0: Err(AC matrix singular)
1pA into 2e15ohm: ... 0.9995002498750625 ... exact=2000 V
```

Отдельные режимы: `stamps`, `scaling`, `nonlinear`, `bsrc`, `transient`, `transient-special`, `controlled-ac`, `ac`, `panics`, `alloc`, `bench`.

### Независимая аналитика диода

```text
python3 -c 'import math; vs=10.; r=1.; is_=1e-12; vt=.02585; f=lambda v:(vs-v)/r-is_*(math.exp(v/vt)-1.); lo,hi=0.,1.;
for _ in range(200):
 mid=(lo+hi)/2
 if f(mid)>0: lo=mid
 else: hi=mid
root=(lo+hi)/2; got=4.447039569756431
print(root, f(root), f(got), is_*(math.exp(got/vt)-1.), (vs-got)/r)'
```

Фактический результат: `0.7717076791965485`, `-3.197442310920451e-14`, `-5.16126466200021e+62`, `5.16126466200021e+62`, `5.552960430243569`.

Для BJT Jacobian отдельная независимая проверка:

```text
python3 -c 'import math; vt=.02585; i=1e-14; bf=200.; br=2.; a=.65; b=.2; h=1e-7; ib=lambda x,y:i/bf*(math.exp(x/vt)-1)+i/br*(math.exp(y/vt)-1); ic=lambda x,y:i*(math.exp(x/vt)-math.exp(y/vt))-i/br*(math.exp(y/vt)-1); gpi=i/bf/vt*math.exp(a/vt); gmu=i/br/vt*math.exp(b/vt); gm=i/vt*math.exp(a/vt); goc=-(i/vt+i/br/vt)*math.exp(b/vt); print(gpi,gmu,gm,goc); print((ib(a+h,b)-ib(a-h,b))/(2*h),(ib(a,b+h)-ib(a,b-h))/(2*h),(ic(a+h,b)-ic(a-h,b))/(2*h),(ic(a,b+h)-ic(a,b-h))/(2*h))'
```

Фактический результат: analytic `0.00016101769500145489 4.4322219743154017e-10 0.03220353900029098 -1.3296665922946205e-09`; finite-difference `0.00016101769492018255 4.4322269514502147e-10 0.0322035389847819 -1.3292318634672284e-09`.

### CLI synthetic netlists

```text
cd /Volumes/Netac_SSD/ai-workstation/Projects/schemkit
cargo run -p schemkit-cli -- "/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/audit-solver/inductor-ac.cir" --ac 100 100k 3 --headless
```

Фактический результат: `ac failed at 100 Hz: AC matrix singular`.

```text
cargo run -p schemkit-cli -- "/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/audit-solver/zero-tie.cir" --json /dev/stdout --headless
```

В JSON `dc.a`, `dc.b`, `dc.in` равны `null`; CLI при этом не сообщил numerical error.

### Allocation/performance

```text
cargo run --release --quiet -- alloc
```

Фактический результат: `System::solve n=10: allocations=3`, linear DC `14`, hard diode `610`.

```text
cargo run --release --quiet -- bench
```

Три последовательных release-запуска дали medians: n=100 `0.057125/0.068375/0.068833 ms`, n=500 `6.995750/7.722541/7.653792 ms`, n=1000 `54.792417/54.021375/54.117833 ms`; каждый `System::solve` — `3` allocations, `81,600/2,008,000/8,016,000` bytes.

### Статические проверки и неизменность audited files

```text
cargo check --workspace
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

`cargo check` прошёл. `fmt --check` и Clippy уже исходно не проходят: fmt показывает diff форматирования, Clippy сообщает существующие ошибки, включая `complex.rs:23` и `solver.rs:76,439,797,988,1338,1441`; код не исправлялся.

SHA-256 до и после аудита совпали:

```text
5e28a0960ec4d5922f4bfa6d5306e509cfd65bc040dd9a9c9a89bf8b35251eed  solver.rs
43a93543839ad56c17679e78ba23f93d07b5c6e3efc8606933bd54362f6525bc  mna.rs
9373433c77c4228075908d34edb37b048f3ca2145e35b6f812990349fd95a2d4  complex.rs
9b61226b0acdf5b0d766065de9ddf8f65f8116d1e41b8b12fce878d56be33f54  unit.rs
```
