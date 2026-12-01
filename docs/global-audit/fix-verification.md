# Проверка исправлений после глобального аудита SchemKit

> **Снимок на 2026-09-25 (утро).** Числа и вердикты ниже относятся к состоянию кода на момент проверки. С тех пор добавлены MOSFET Level 1 и паразиты BJT (VAF/ёмкости) и исправлено обновление зарядового состояния внутри итерации Ньютона; На вечер 2026-09-25 `cargo test --workspace` даёт 226 тестов, `cargo clippy` — без ошибок. Актуальные числа: `CHANGELOG.md` и `STATUS.md`.

Дата проверки: **2026-09-25**. Канонический проект: `/Volumes/Netac_SSD/ai-workstation/Projects/schemkit`. Режим: read-only для исходного кода; единственный намеренно записанный документный файл — этот отчёт. Численные проверки выполнены отдельным временным harness в `/var/folders/wx/lw5nmhfn60zbfb8lc9fj7nnr0000gn/T/opencode/schemkit-fix-verification-20260925/`.

Toolchain: `rustc 1.98.0`, `cargo 1.98.0`, `node v26.9.0`, `npm 11.19.1`, `kicad-cli 10.0.6`, macOS arm64.

## 1 Verdict

**FAIL — BLOCKED: заявленный набор исправлений нельзя принять целиком.**

Большинство перечисленных исправлений подтверждены: compact `.model`, `.global`, native Micro-Cap diagnostic, AC-индуктивность, transient endpoint, KiCAD/Polivoks parity, measurements, expressions/units, CLI и Tauri builds работают. Но контракт «честный результат или честная ошибка» всё ещё нарушается:

- DC после 100 итераций без сходимости возвращает `Ok` с последним iterate;
- transient повторяет тот же дефект и возвращает конечный, но нерешённый результат;
- malformed public `Schematic` всё ещё паникует на скрытых terminal/control/expression indices;
- behavioral source и source waveform с non-finite значениями возвращают `Ok` с `NaN`;
- `0 Ω` работает как короткое только в DC, но не в AC и в transient `t=0`;
- `B I(I(dependent_source))` в AC не эквивалентен `F`;
- malformed `.model` с `IS=1e309` заменяет параметр default-ом и успешно симулируется;
- пустой deck и native definitions-only deck дают успешный DC `V(0)=0`.

Поэтому вердикт по A/B/C: **A — FAIL**, **B — заявленные B7/B8/B9 PASS, но model-card boundary не полностью закрыт**, **C — PASS**, **workspace/build regression baseline — PASS**, **static quality gates — известный FAIL**.

## 2 Таблица проверок

| Пункт | Команда / кейс | Ожидание | Факт | Вердикт |
|---|---|---|---|---|
| A1.1 — diode `pnjlim` | Probe: `10 V → R=1 Ω → D(IS=1e-12,VT=25.85m)` | Реальный root, не последний iterate | `Vd=0.7717076791965484 V`; независимый bisection root `0.7717076791965485 V`; абсолютная ошибка `1.11e-16 V`; `Id=9.228292320803451 A` | PASS |
| A1.2 — DC non-convergence | Probe: `R1 n 0 1` + `B1 n 0 I=if(V(n)>0,1,-1)` | `Err` после лимита итераций | У этой схемы нет решения, но API вернул `Ok`, `V(n)=+1e6 V` | **FAIL** |
| A1.3 — BJT `pnjlim` | `schemkit pnp-saturation.cir --headless`; аналитика Ebers–Moll | PNP saturation решается | CLI: `DC matrix singular`, exit `1`; независимый root `Vc=-0.0109533244132767 V`, `Ic=4.989046675586 mA`, `Ib=92.99647278544 µA`, residual `-6.95e-16 A` | **FAIL** |
| A2.1 — AC RL | Probe: `R=1 kΩ`, `L=1 mH`, `f=1 kHz` | `H=jωL/(R+jωL)` | `3.947685912042737e-5 + j6.282937266758388e-3 V`; magnitude error `6.78e-21`, phase `89.6400047373°` | PASS |
| A2.2 — AC RLC | Probe: `R=50 Ω`, `L=1 mH`, `C=1 µF` на `0.5 f0/f0/2 f0` | Аналитическая transfer function | magnitudes `0.9176629354822471 / 0.6324555320336759 / 0.2294157338705618`; совпали с аналитикой | PASS |
| A2.3 — AC LC divider | Probe: `L=1 mH`, `C=1 µF`, `2/8 kHz` | `1/(1-ω²LC)` | `+1.187526699899889` и `-0.6550424035315467`; совпали | PASS |
| A2.4 — несколько L | Две независимые RL-ветви | Обе transfer functions | branch A: `3.947685912e-5+j6.282937267e-3`, branch B: `3.947685912e-5+j6.282937267e-3` (удвоены одновременно `R` и `L`); обе ошибки `6.78e-21` | PASS |
| A2.5 — L + dependent source | `E1 mid=2*Vin`, `R1=1 kΩ`, `L1=1 mH`, `R2=1 kΩ`, `f=1 kHz` | Независимое complex nodal уравнение | `1.999921046281759-j0.0125658745335168 V`; analytic error `0` | PASS |
| A3.1 — MOSFET | `M1 d g 0 0 NMOS` | Явная ошибка до stamp | `M1: MOSFET models are not implemented yet...` | PASS |
| A3.2 — IS/BF/BR ≤ 0 | Три compact model cards | Named preflight error | `Q1 needs IS, BF, BR > 0` для каждого случая | PASS |
| A3.3 — negative R/C/L | `R/C/L = -1` | Ошибка без stamp | Соответствующие `negative resistance/capacitance/inductance` | PASS |
| A3.4 — finite passive values | Public `Schematic`: `NaN`, `inf` | Preflight error | `R has a non-finite resistance (NaN/inf)` | PASS |
| A3.5 — out-of-range primary terminal | Public `Schematic`: `R n1=0,n2=99` | `Err` | `R references node index 99 of 1` | PASS |
| A3.6 — все terminal/control indices | Public BJT emitter=99; E control=99; `Expr::V(99,0)` | `Err` | Три panic: `mna.rs:23` (BJT/E) и `solver.rs:357` (expression) | **FAIL** |
| A3.7 — nonfinite behavioral/waveform | `Expr::Num(inf)`; `SourceWaveform::Sine{vo:NaN}` | `Err` | Core вернул `Ok` с `NaN`; transient вернул `Ok` с `NaN` во всех samples | **FAIL** |
| A4.1 — `0 Ω` DC | `V1=5; R1=0; R2=1k` | Short, finite | `V(mid)=5.000000000000001 V`, все voltages finite | PASS только для DC |
| A4.2 — `0 Ω` AC | Тот же deck, `f=1 kHz` | Short | `Err("AC matrix singular")`; AC stamp всё ещё делает `1/0` | **FAIL** |
| A4.3 — `0 Ω` transient | `R=0; C=1u`, `dt=0.1 ms`, `tstop=1 ms` | Short, finite | API вернул `Ok`, но `t=0` = `[NaN,NaN,NaN]`; последующие samples finite | **FAIL** |
| A4.4 — net tie `1 mΩ` | `R1=1m; R2=1k` | `1000/1000.001 = 0.999999000010001 V` | Получено `0.999999000010001 V`, error `0`; Polivoks `NT1=1 mΩ` | PASS |
| A5.1 — B ≡ F, фиксированный branch current | Existing/simple sense source circuit | DC/AC совпадают | DC `0.001 V` у обоих; AC `0 V` у обоих | PASS только для этого случая |
| A5.2 — B reading dependent E branch | `B1 I=I(E1)` против `F1 ... E1 1` | Эквивалентный AC | B: `0 V`; F: `-1.000000000000000 V` | **FAIL** |
| A5.3 — B reading behavioral voltage branch | `BVs V=V(in)` + `B1 I=I(BVs)` против F | Эквивалентный AC | B: `0 V`; F: `-1.000000000028756 V` | **FAIL** |
| A6 — non-integral transient endpoint | `tstep=0.3 ms`, `tstop=1 ms` | 4 samples, последний строго `tstop` | 4 steps, `dt=0.25 ms`, last `0.0010000000000000002`, bitwise equal в probe, error `0` | PASS |
| B7.1 — compact `.model` | `.model M NPN(IS=1e-15 BF=123 BR=7)` | Параметры реально применены | `IS=1e-15`, `BF=123`, `BR=7`; `Vc=9.916753851684105 V` против analytic `9.916753851685248 V`, error `1.14e-12 V` | PASS |
| B7.2 — spaced model | `.model M NPN IS=... BF=321 BR=9` | Параметры применены | `IS=1e-15`, `BF=321`, `BR=9` | PASS |
| B7.3 — unsupported type + Q | `.model NM NMOS(...)`, `Q1 ... NM` | Diagnostic + error | Error `not a supported NPN/PNP card`; model diagnostic создаётся | PASS |
| B7.4 — missing Q model | `Q1 ... MISSING` | Error, без default | Error `not a supported NPN/PNP card` | PASS |
| B7.5 — D model reference | `.model DM D(IS=2.5n)`, `D1 ... DM` | Явная диагностика | Две diagnostics: unsupported `D` card и `D1` model ignored | PASS |
| B7.6 — malformed model parameter | `.model M NPN(IS=1e309 BF=200 BR=2` | Error | CLI: warning + exit `0`; transistor решен с default `IS=1e-14`, `Vc=9.167538516837478 V` | **FAIL** (регрессия) |
| B8 — `.global`, 3 hierarchy levels | `.global VDD` + `vdd/VdD/VDD` в трёх уровнях | Один canonical net | `vdd_casefold_count=1`; все ссылки стали `VDD`; `V(out)=2.5 V` | PASS |
| B9.1 — native definitions-only | Native `[Text Area]` только с `.model` | Явное `no circuit` | `components=0`, diagnostic `...holds 1 definition lines and no circuit...` | PASS |
| B9.2 — native без Text Area | Native `[Comp]/[Wire]` без Text Area | Error с export instruction | Exit `1`: `...without a [Text Area] netlist: export a SPICE netlist...` | PASS |
| C1 — hierarchy | Include + `.lib section` + `X`; отдельно cycle/recursive/missing section | Resolve / reject | 5 components после flatten; include cycle error; recursive subckt error; missing library entry перечисляет `fast, slow` | PASS |
| C2 — KiCAD root validation | garbage / wrong root / componentless / unterminated | Exit non-zero | Все четыре exit `1` с actionable error | PASS |
| C2 — geometry без `0.26 мм` | Два wire endpoint, labels на `0.1 мм` | Нет short | `R1.1=N0`, `R2.1=N2`; labels не присоединены | PASS |
| C2 — import diagnostics/no-connect | KiCAD fixture с `R=0` и двумя NC | Diagnostics + open pins, без phantom nets | `nets=0`, `no_connect_pins={R1.1,R1.2}`, diagnostic `non-positive resistance...1 mΩ` | PASS |
| C3 — measurements | `TD`, empty, NaN, boundary, AC SLOPE | Honest status + analytics | TD-before-crossing `ok=false`; empty/NaN `ok=false`; boundary `0.0,ok=true`; sparse AC slope `-6.020599913279629 dB/oct` | PASS |
| C4 — expr/unit | Depth 64/65/5000; `1e309`; `1m/1meg/1u5` | Depth limit + finite | 64 `Ok`; 65 и 5000 `expression nested too deeply`; overflow error; units `0.001/1e6/1.5e-6` | PASS |
| C5 — CLI flags | `cli_smoke.py`: все flags из `--help` | Success / correct nonzero failures | Все 17 analysis/export/query flags exercised; success cases rc `0`; unknown/missing command rc `2`; runtime/query/export failures rc `1` | PASS |
| C6 — Tauri hooks | `npm run build`; `cargo tauri build --ci` | Success | Vite: 128 modules; Tauri собрал app и `SchemKit_0.1.0_aarch64.dmg` | PASS |
| Workspace tests | `cargo test --workspace` | 188/188 | **188 passed**: 165 core + 5 Polivoks + 2 plot + 11 UI + 5 CLI; 0 failed | PASS |
| Polivoks connectivity | `kicad-cli sch export netlist` + partition compare | 61/61 nets, 251/251 pins | `61/61`, `251/251`, `partition_equal=True`, missing/extra/mismatched `0/0/0` | PASS |
| Polivoks real DC | CLI production `.kicad_sch --headless` | Не отвергается preflight | Exit `0`; 32 видимые import diagnostics | PASS |
| Polivoks parity | `schemkit parity source.kicad_sch board.kicad_pcb --json ...` | Clean | `clean=True`; 113 schematic components, 104 footprints, 251 pins, 279 PCB pads; все четыре diff arrays пусты | PASS |
| UI / Tauri build | `npm run build`; `cargo tauri build --ci` | Success | Обе команды прошли; остался Svelte warning `.back .rot` | PASS |
| Typecheck | `cargo check --workspace --all-targets` | Success | Success; 3 existing `unused_mut` warnings | PASS с warnings |
| Format/lint gates | `cargo fmt --all -- --check`; `cargo clippy ... -D warnings` | Success | `fmt` падает на существующем formatting drift; Clippy: 37 lib / 46 test errors. Это задокументированный baseline debt | FAIL, не новая функциональная регрессия |
| Malformed empty | Пустой `.cir` через CLI | Error/no circuit | Exit `0`, пустой stdout, DC ground-only считается успешным | **FAIL** |
| Malformed bounds/depth | `tstep=0`, `f0=0`, `1e309`, recursion, include cycle, `.lib` без section, 5000 parens | Honest errors, без panic | Все перечисленные cases дали `Err`; panic не найден | PASS |

### Метод Polivoks partition

Сравнение выполнялось по физическим `REF.pin`: power/flag markers (`#PWR*`, `#FLG*`) исключены, multi-unit ссылки `U1A/U1B/U1C` нормализованы к `U1`, как и в component export `kicad-cli`. Сравнивалось не имя net, а разбиение множества pins на классы эквивалентности.

## 3 Регрессии

1. **Non-convergence всё ещё является успехом.** `converged` инициализируется `true` и больше никогда не устанавливается в `false`; блок ошибки на `solver.rs:508-513` практически недостижим. Probe с заведомо неразрешимой piecewise-B схемой получил `Ok(Vn=+1e6 V)`.
2. **Transient не проверяет convergence.** После 50 внутренних Newton iterations код выходит из цикла и принимает последний `x`, даже если `max_delta` остаётся ненулевым. Та же схема дала `Ok` transient samples `[0,1,1,1] V`.
3. **Preflight проверяет только `c.nodes()`.** Для BJT это base/collector, но не emitter; для E/G — output, но не controls; expression nodes вообще не входят в preflight. Три независимых public-input case дали panic.
4. **Non-finite bypass.** Behavioral AST и `SourceWaveform` не проверяются; core возвращает `Ok` с `NaN`. CLI/UI boundary отфильтровывают такой результат, но core/public API и документация заявляют preflight до stamp.
5. **Zero-ohm helper применён только к DC stamp.** `solve_initial` и AC делят исходный `ohms` на ноль без замены на `1 nΩ`.
6. **B/F AC equivalence неполна.** B gradient вычисляется только по node voltages; branch-current dependencies не входят в Jacobian. Кроме того, `dc_full_vector` не заполняет branch vector для voltage-type B.
7. **Model parser подменяет malformed supported parameter default-ом.** Ошибка `parse_value` превращается в warning, карточка всё равно вставляется с defaults. Это обходит B7 и non-finite policy.
8. **Пустая схема не отличима от успешного DC.** `Schematic::new()` всегда имеет ground net, поэтому `preflight` проверяет только `nets.is_empty()`. Обычный пустой deck и definitions-only native container дают rc `0`.
9. **PNP limiting остаётся polarity-asymmetric.** `bjt_eval` переворачивает PNP junctions, а `pnjlim` вызывается на raw `Vbe/Vbc` до этого переворота.
10. **Baseline quality gates не зелёные.** Formatting и Clippy debt сохраняются; docs это признают, поэтому это не скрытая новая поломка, но merge gate `-D warnings` сейчас красный.

## 4 Проверка документации

| Документ | Оценка | Доказательство |
|---|---|---|
| `README.md` | Частично честный, требует правки | Test count `188` и explicit MOSFET rejection верны. Но Quick start ссылается на отсутствующие `demos/rc_transient.cir` и `noise.cir` (`:32,:44-45`). «diagnostics instead of silent skips» (`:20`) не даёт ожидаемого reject: malformed `.model` всё ещё заменяет параметр default-ом, а card без `)` принимается без diagnostic. «faithful KiCAD importer» не ограничен явно отсутствующей child-sheet support. |
| `STATUS.md` | Частично честный | Corpus correction и `188 passing` верны. Но `:55` всё ещё говорит `no .subckt`, хотя loader реализует `.subckt`/X; `:45` называет 5 CLI tests «doc/integration». |
| `CHANGELOG.md` | Содержит ложные post-fix утверждения | `:12` non-convergence error — false; `:16-17` 0Ω/non-finite — false для AC/transient/B; `:20-21` exact B≡F — false для dependent branches; `:29` «instead of simulating an empty circuit» — native definitions-only всё ещё печатает `V(0)=0` и rc `0`. `:65` «CP125x decoding» не соответствует `String::from_utf8_lossy` в `netlist.rs`. |
| `docs/PROJECT_STATE.md` | Существенно устарел и частично неверен | `:41-44` повторяет опровергнутые convergence/0Ω/preflight/B≡F claims. `:24` говорит, что op-amp model покрывает AD623, но реальный Polivoks `U3/U5 AD623` импортируется как Connector. `:56` всё ещё говорит `BJT → skipped` и `ferrite bead → resistor`; оба утверждения неверны. `:135-137` содержат старые test counts и `141 components / 78 nets`; фактически 188 tests и 61 connected net. `:153` говорит `Still not modeled: BJTs`, хотя BJT реализован. |
| `docs/adr/ADR-004-netlist-hierarchy-flattening.md` | В основном честный | Корректно withdraws `485/632` и публикует новую Micro-Cap breakdown `460+141+24+7=632`. Это лучший текущий corpus statement. |
| `docs/reference-research/INDEX.md` | Исторический snapshot без явной метки | `:46` говорит, что hierarchy отсутствует; `:53` — parser молчит; `:54` — 89 tests; `:83-85` предлагает поднять Rust 2021/1.70, хотя manifest уже 2024/1.98. Содержание корректно для даты исследования, но не помечено как superseded. |
| `docs/global-audit/*-fixes.md` | Scoped historical logs | Датированы и в целом честны относительно своих промежуточных baselines (`155/169/175`), но их test counts нельзя читать как текущие. |
| Initial audit reports (`solver-numerics`, `numeric-oracle`, `cli-ui`, `import-parity`, `netlist-expr-measure`, `tests-docs-hygiene`) | Требуют superseded banner | Всё ещё содержат present-tense `BLOCKED`, старые 117-test baselines и снятые findings без явной пометки «historical snapshot; see fixes/fix-verification». |
| `462/632`, `485/632`, `99.6%` | Living claims удалены | Остались только в dated audit history либо в явно withdrawn statements. `STATUS`, ADR-004 и CHANGELOG не используют их как текущую метрику. |
| MOSFET | Документирован честно | README/PROJECT_STATE/CHANGELOG говорят «not implemented/rejected», не «supported». Probe подтвердил explicit error. |
| Native Micro-Cap | В основном честно, но boundary не закрыт | README/STATUS/PROJECT_STATE/ADR уточняют definitions-only и отсутствие graphical import. Но CLI всё ещё завершает DC definitions-only успешно; это нужно либо явно задокументировать как load-only, либо завершать no-circuit error. |

## 5 Остаточные находки

| ID | Severity | Файл:строка | Доказательство | Минимальный фикс |
|---|---|---|---|---|
| F-01 | **Blocker** | `crates/schemkit-core/src/solver.rs:443-513`, `:752-800` | Non-convergent DC и transient возвращают `Ok` с последним iterate. | Инициализировать `converged=false`; выставлять true только внутри convergence branch. В transient отслеживать convergence каждого timestep и возвращать `Err` с step/residual. |
| F-02 | **Major** | `crates/schemkit-core/src/solver.rs:41-108`; `schematic.rs:244-261`; `solver.rs:346-361`; `mna.rs:22-23` | BJT emitter, E/G controls и expression node indices дают panic. | Единый iterator всех physical/control/expression nodes и полная проверка bounds в preflight; не добавлять panic-специфичные guards в stamp. |
| F-03 | **Major** | `crates/schemkit-core/src/solver.rs:78-105`, `:346-361`, `:936-963` | `Expr::Num(inf)` и non-finite waveform возвращают `Ok` с `NaN`; diode/BJT infinity не отвергается preflight-ошибкой. | Валидировать все числовые поля компонента, waveform и compiled expression; проверять finite результата real linear solve до выдачи `DcResult`/transient. |
| F-04 | **Major** | `crates/schemkit-core/src/solver.rs:560-568`, `:841-847`, `:988-994` | `0 Ω`: DC short, AC singular, transient `t=0` NaN. | Один helper вроде `finite_conductance(ohms)`, используемый DC stamp, initial solve и AC; регрессии DC/AC/transient. |
| F-05 | **Major** | `crates/schemkit-core/src/solver.rs:346-361`, `:366-385`, `:1052-1070` | B reading E/BV branch: `0 V`; equivalent F: `-1 V`. | Полный DC solution vector для всех voltage-like branches + branch finite-difference/Jacobian stamps; сравнивать B/F на dependent-source regression. |
| F-06 | **Major** | `crates/schemkit-core/src/netlist.rs:48-126` | `IS=1e309` даёт warning, но модель вставляется с defaults и Q решается; card без закрывающей `)` принимается вообще без diagnostic. | Recognized NPN/PNP card должен валидировать delimiter/card structure; unreadable IS/BF/BR помечает card invalid, а Q reference даёт `Err`, не default. |
| F-07 | **Major** | `crates/schemkit-core/src/solver.rs:245-249`, `:481-489` | PNP saturation имеет analytic root `-10.9533 mV`, но solver singular. | Ограничивать polarity-adjusted junction voltages, затем возвращать raw sign; добавить точный PNP saturation regression. |
| F-08 | **Major** | `crates/schemkit-core/src/solver.rs:42-44`; `netlist.rs:1114-1117` | Пустой plain deck и native definitions-only дают rc `0`, `V(0)=0`. | `solve_*` отвергает `components.is_empty()`; load/query/`--netlist-out` для definition sets остаются разрешены. |
| F-09 | **Major** | `CHANGELOG.md:12-29`; `docs/PROJECT_STATE.md:41-44` | Living docs утверждают, что исправлены именно опровергнутые F-01/F-04/F-05 свойства. | Обновить claims до фактического verified scope; явно перечислить оставшиеся AC/initial/nonfinite ограничения. |
| F-10 | **Major** | `docs/PROJECT_STATE.md:24`, `:56`, `:135-137`, `:153`; `STATUS.md:55` | Устаревшие BJT/ferrite/AD623/test/net claims противоречат коду и текущему Polivoks oracle. | Перегенерировать feature/test matrix из кода/oracle; исправить `.subckt` typo и README examples. |
| F-11 | Minor | `CHANGELOG.md:64-66`; `netlist.rs:198-202`, `:448-452` | Заявлен CP125x decoding, фактически `from_utf8_lossy` заменяет non-ASCII bytes. | Либо добавить std-only CP125x decoder, либо писать «ASCII-safe lossy load», не «decoding». |
| F-12 | Minor | Initial files в `docs/global-audit/`; `docs/reference-research/INDEX.md` | Снятые findings и 89/117-test baselines выглядят как current status. | Добавить `Historical snapshot / superseded by ...` banner с датой и ссылкой на fix reports. |
| F-13 | Minor | Workspace-wide | `cargo fmt --check` и Clippy `-D warnings` красные. | Отдельный formatting/lint cleanup; не смешивать с numerical fixes. |

## 6 Команды

```text
cd /Volumes/Netac_SSD/ai-workstation/Projects/schemkit

rustc --version
cargo --version
node --version
npm --version
kicad-cli version

cargo test --workspace
cargo check --workspace --all-targets
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings

cargo build -p schemkit-cli
cargo run --manifest-path /var/folders/wx/lw5nmhfn60zbfb8lc9fj7nnr0000gn/T/opencode/schemkit-fix-verification-20260925/Cargo.toml

./target/debug/schemkit /var/folders/wx/lw5nmhfn60zbfb8lc9fj7nnr0000gn/T/opencode/schemkit-fix-verification-20260925/pnp-saturation.cir --headless
./target/debug/schemkit /var/folders/wx/lw5nmhfn60zbfb8lc9fj7nnr0000gn/T/opencode/schemkit-fix-verification-20260925/model-overflow-malformed.cir --headless
./target/debug/schemkit /var/folders/wx/lw5nmhfn60zbfb8lc9fj7nnr0000gn/T/opencode/schemkit-fix-verification-20260925/empty.cir --headless

kicad-cli sch export netlist --format kicadsexpr \
  -o /var/folders/wx/lw5nmhfn60zbfb8lc9fj7nnr0000gn/T/opencode/schemkit-fix-verification-20260925/polivoks-kicad.net \
  "/Users/egorich/Documents/Проекты/Polivoks/Hardware/Main PCB/Current/Source/Polivoks-Next-V4.kicad_sch"

./target/debug/schemkit \
  "/Users/egorich/Documents/Проекты/Polivoks/Hardware/Main PCB/Current/Source/Polivoks-Next-V4.kicad_sch" \
  --headless --inspect

python3 /var/folders/wx/lw5nmhfn60zbfb8lc9fj7nnr0000gn/T/opencode/schemkit-fix-verification-20260925/compare_connectivity.py \
  /var/folders/wx/lw5nmhfn60zbfb8lc9fj7nnr0000gn/T/opencode/schemkit-fix-verification-20260925/polivoks-kicad.net \
  /var/folders/wx/lw5nmhfn60zbfb8lc9fj7nnr0000gn/T/opencode/schemkit-fix-verification-20260925/polivoks-schemkit.json

./target/debug/schemkit parity \
  "/Users/egorich/Documents/Проекты/Polivoks/Hardware/Main PCB/Current/Source/Polivoks-Next-V4.kicad_sch" \
  "/Users/egorich/Documents/Проекты/Polivoks/Hardware/Main PCB/Current/Source/Polivoks-Next-V4.kicad_pcb" \
  --json /var/folders/wx/lw5nmhfn60zbfb8lc9fj7nnr0000gn/T/opencode/schemkit-fix-verification-20260925/polivoks-parity.json

python3 /var/folders/wx/lw5nmhfn60zbfb8lc9fj7nnr0000gn/T/opencode/schemkit-fix-verification-20260925/cli_smoke.py
python3 /var/folders/wx/lw5nmhfn60zbfb8lc9fj7nnr0000gn/T/opencode/schemkit-fix-verification-20260925/kicad_smoke.py

cd crates/schemkit-ui/ui && npm run build
cd crates/schemkit-ui && cargo tauri build --ci
```

Workspace build/test создают или обновляют обычные generated artifacts (`target/`, `ui/dist/`, bundle). Кроме них, в репозитории намеренно записан только `docs/global-audit/fix-verification.md`.
