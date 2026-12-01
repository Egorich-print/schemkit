# Аудит 04 — измерения (`.meas`), отчёты, CLI, plot, UI

**Дата:** 2026-09-29 · **Зона:** `schemkit-core/src/measure.rs`,
`schemkit-core/src/results.rs`, `schemkit-cli/src/main.rs`,
`schemkit-plot/src/**`, `schemkit-ui/src/**` + `schemkit-ui/ui/**`
(фронтенд) · **Проект не под VCS**, поэтому «исправлено» = изменённый код +
регрессионный тест в том же пакете.

Базовые команды проверки:

```
CARGO_TARGET_DIR=<tmp>/audit4-target cargo test -p schemkit-cli \
  && cargo test -p schemkit-plot && cargo test -p schemkit-ui
```

Итог после правок: **7 CLI + 4 plot + 12 UI + 261 core (256 lib + 5 polivoks)**,
`rustfmt --edition 2024` чист по всем пяти моим файлам, `cargo clippy
--all-targets` по четырём пакетам: **0 error** (warnings — только ранее
существовавшие, новых нет), `cargo build`: **0 rustc-warning**.
`crates/schemkit-ui/gen` после сборок удалён, артефактов (`gen/`, `dist/`,
`node_modules/`, `target/`) в дереве нет.

Счётчики core растут не только за счёт моих тестов: параллельно в `core`
работают другие агенты (netlist/kicad/pcb/solver).

## Находки

| ID | severity | ФАЙЛ:СТРОКА | что не так | доказательство | исправлено |
|----|----------|--------------|------------|----------------|-----------|
| 04-01 | **blocker** (вне моей зоны) | `solver.rs:434` `solve_with_fallback` + `mna.rs:39` | Узел, к которому подключён **только терминал источника тока**, структурно неопределён. Строгая система сингулярна, GMIN-retry превращает её в конечное число `V = I/GMIN`, и это число печатается как обычное напряжение. `V(out) = -1e13 В` в DC, во всех отсчётах transient и в `.meas` — с `ok: true` и exit 0 | `demo.cir` (тот же текст, что даёт `demos/rc_imported.kicad_sch`):<br>`Vmain N0 in DC 1 AC 1 / R1 in q 1000 / V1 q 0 DC 0 AC 1 / R2 N1 N1 1000 / IF1 out 0 DC 10 AC 1` → `V(out) = -10000000000000.000000 V`; `.meas tran outmax MAX V(out)` = `-1e13 V`, `.meas ac outdb MAX vdb(out)` = `240.000000 dB`; `--nets` печатает `out … V=-10000000000000.0000`; `--inspect` при этом честно помечает `floating_pins: ["IF1.1", …]`, но путь симуляции об этом не говорит | **нет** — фикс принадлежит `solver.rs`/`mna.rs`. Порог «абсурдных» вольт в слое отчётов был бы эвристикой, срабатывающей и на легитимных высоковольтных схемах; нужна топологическая проверка (см. «Пробелы») |
| 04-02 | **high** | `measure.rs:476` `interpolate_log` | **Паника** `attempt to subtract with overflow` на легитимной форме: `FROM` AC-слайпа равен первой частоте свипа ⇒ `partition_point` даёт 0, затем `right - 1` | `.ac 1 1Meg 20` + `.meas ac sl SLOPE vdb(out) FROM 1 TO 100` → `panicked at measure.rs:471: attempt to subtract with overflow`, **exit 101**. В release `0usize-1` оборачивается в `usize::MAX`, `y.get()` → `None`, и пользователь получает ложное «SLOPE endpoints are outside the AC sweep» | **да** — `right == 0` возвращает `y[0]`; тест `ac_slope_from_the_first_sweep_point_does_not_overflow` (плюс `FROM 1 TO 1Meg` → −4.813795 dB/oct, точное значение для 1-го порядка) |
| 04-03 | **high** | `measure.rs:854` `spectral_slope` | Последний логарифмический бин полосы был **неограничен сверху** (`\|\| b + 1 == bins`), поэтому вся мощность выше `f_hi` (тон, утечка окна) попадала в него и тянула наклон | Python-эталон (n=65536, fs=10 кГц, белый шум + тон 3 В на 4 кГц, полоса 100…1000 Гц, 10 бинов): было **+5.109 dB/dec** (R²=0.284), истинное значение 0; стало **+0.074 dB/dec**. На розовом шуме (`psd_normalization_and_known_slopes`, полоса 100…2000 Гц, 8 бинов): было **−13.89 dB/dec, R²=0.879** — CLI печатал «red/brown» (порог `slope < -13.0`); стало **−10.21 dB/dec, R²=0.998** → «pink» | **да** — бин закрыт на `f_hi`; тест `slope_band_ignores_power_above_f_hi`; существующий pink-тест ужесточён до `\|slope+10\| < 3.0 && r2 > 0.95` (на старом коде он падал бы) |
| 04-04 | **high** | `schemkit-plot/src/lib.rs` (до правки: 78 в биндах, 209 в path) | `Chart::render()` на публичном входе: (а) **паниковал** `index out of bounds`, если `x.len() != y.len()`; (б) нефинитное `y` попадало в SVG как `NaN`/`inf` → документ невалиден и браузером не открывается | `Series { x: [0,1,2], y: [] }` → `panicked at lib.rs:78:36: index out of bounds: the len is 0 but the index is 0`; `y = [0, NaN, 1]` → `<path d="M 64.00 356.91 L 384.00 NaN L 704.00 55.09" …>`; `y = [0, inf, 1]` → 7 gridline/text с координатами `NaN` | **да** — нефинитные и «непарные» точки пропускаются, границы считаются только по конечным значениям; тест `non_finite_and_mismatched_series_never_reach_the_svg` (5 случаев) |
| 04-05 | **high** | `main.rs:695` (путь `run_queries`) | Connectivity-query (`--inspect/--nets/--net/--part/--find/--connectivity-out`) делал `exit(run_queries(...))` и **молча выбрасывал** `--csv/--json/--plot/--meas-json/--psd/--tran/--ac/--netlist-out`, возвращая **exit 0** | `schemkit rc.cir --inspect --csv q.csv --json q.json --plot q.svg --meas-json q.mj --tran 1u 5m` → `exit=0`, stderr пуст, `q.csv/q.json/q.svg/q.mj` не созданы. `schemkit rc.cir --nets --psd out` → `exit=0`, PSD не напечатан | **да** — `query_export_conflict()` (main.rs:304) отвергает комбинацию **до** чтения файла, exit 2 с перечислением конфликтующих флагов; тест `a_query_cannot_swallow_an_export_flag`; директивы самого дека (`.tran` в файле) конфликтом не считаются |
| 04-06 | **medium** | `measure.rs:339` (`TRIG`/`TARG`) | `TRIG V(a)=x TARG V(a)=y` **без** квалификаторов ребра отвергалось: `cursor` инкрементировался безусловно после TARG-сигнала, поэтому опциональный `RISE`/`FALL` сдвигал проверку `cursor != rest.len()` | `.meas tran x TRIG V(out)=0.5 TARG V(out)=2.5` → `measurement parse: unexpected token in TRIG/TARG measurement`, exit 1; та же строка с `RISE` после TRIG работала | **да** — `let mut targ_edge = Edge::Any; if let Some(token) = rest.get(cursor) {…}`; тест `trig_targ_edges_are_optional_on_both_sides` (три комбинации + вычисление 0.8 с) |
| 04-07 | **medium** | `measure.rs:255` (`WHEN`) | Голый `WHEN V(out)=level` (задокументированная форма, квалификаторы в doc-comment в квадратных скобках) отвергался проверкой `rest.len() < 3`, а сообщение винило неверный синтаксис уровня | `.meas tran bare WHEN V(out)=2.5` → `measurement parse: WHEN needs 'V(out)=level': '.meas tran bare WHEN V(out)=2.5'` — форма в сообщении дословно присутствует в строке | **да** — `rest.len() < 2`, сообщение переименовано в `WHEN needs 'V(out)=level [RISE|FALL] [TD=<t>]'`; тест `when_qualifiers_are_all_optional` |
| 04-08 | **medium** | `results.rs:407` `csv_field` | **CSV-инъекция / поломка в таблицах**: текстовое поле, начинающееся с `= + - @`, Excel/LibreOffice/Sheets исполняют как формулу. Имена питающих рельс `+3V3`, `-5V` — норма для схем | `schemkit rails.cir --csv` → строки `+3V3,3.3` и `-5V,-5` (в Excel → `#NAME?`; для имени вида `=cmd|…` — исполнение) | **да** — текстовые поля с such-first-symbol получают префикс `'` (кавычки RFC 4180 не помогают); числа не затрагиваются, т.к. `csv_field` вызывается только для текста. Тест `csv_neutralises_formula_like_net_names`. То же правило продублировано в UI (`App.svelte:390`) |
| 04-09 | **medium** | `measure.rs:120` + `main.rs:854` | Отчёт печатал **число без единицы**: `sl = -6.020266` (dB/oct) и `tdly = 0.006932` (с) выглядят одинаково; в `--meas-json` единицы не было вовсе | `schemkit ac.cir --headless` → `sl = -6.020266`, `vmax = -0.017112`; `{"name":"sl","value":-6.02,"ok":true}` | **да** — `MeasSpec::unit` + `MeasResult::unit` (`unit_of`, measure.rs:107): `V` / `dB` / `deg` / `s` / `dB/oct`. Печать `= {:.6} {}`, в JSON добавлены `unit` и `error`. Тест `measurement_units_follow_the_form` |
| 04-10 | **medium** | `main.rs:860` / `main.rs:981` | Причина провала измерения терялась: на stdout `<not found>`, на stderr `measurement 'x' failed` — **без причины**; в `--meas-json` поля `error` не было вовсе | `.meas tran toohigh WHEN V(out)=99 RISE` → `toohigh = <not found>` + `measurement 'toohigh' failed` (строка `crossing not found at or after TD` нигде не появлялась) | **да** — `eprintln!("measurement '{}' failed: {}", name, error)`; в JSON `{"error": "crossing not found at or after TD", "ok": false, …}` |
| 04-11 | **medium** | `schemkit-plot/src/lib.rs:164` | Метки оси Y печатались как `{:.3}`: у сигнала микровольтного диапазона **все пять** подписей были `0.000` — график выглядит как «плоская линия на нуле» | `y = [1e-6, 2e-6, 1.5e-6]` → 5× `<text …>0.000</text>` | **да** — используется `fmt_tick` (экспонента для |v| ≥ 1000 и < 0.01); тест `tiny_signals_keep_readable_y_ticks` |
| 04-12 | **medium** | `schemkit-ui/src/lib.rs:530` (`analyze_schematic`, ветка `ac`) | `acIn = "0"` (земля) принимался: источник тока из земли в землю не даёт штампа, свип возвращался нулевым, а `meta.stimulus` рапортовал `{"kind":"current","net":"0","magnitude_A":1.0}` — «измерение», которого не было | `analyze_schematic(..., Some("0"))` → `Ok`, все `magnitude` = 0.0, `stimulus.net = "0"` | **да** — отказ с текстом «AC input net '0' is ground; pick a signal net to inject into»; тест `ac_injection_rejects_ground_and_missing_nets` |
| 04-13 | **medium** | `ui/src/lib/ResultsPanel.svelte:52`, `ui/src/lib/Chart.svelte:72` | Фаза AC-узла с нулевой амплитудой — **NaN**, `json!` пишет его как `null`. TS-контракт `phase: number[]` нарушался, а фронтенд это не замечал: в JS `isFinite(null) === true`, `null` арифметически становится 0, поэтому (а) график фазы рисовал «ровные 0°» для узла, у которого фазы нет, (б) `py()`/`fmt()` могли получить `null` (`null.toExponential()` бросает) | `analyze_schematic` AC → `{"name":"mid","magnitude":[0,0,0,0],"phase":[null,null,null,null]}` | **да** — узлы без AC-отклика исключены из графика фазы (в графике модуля остаются), `null` → `NaN` перед передачей в chart, `Chart` пропускает не-числовые точки в `ymin/ymax`, `py`, `points`, `markers`, `fmt`; тип `AcSeries.phase` исправлен на `(number \| null)[]` с комментарием |
| 04-14 | **medium** | `main.rs:251` `validate_analysis_options` | Ни CLI, ни `parse_directives` не ограничивали размер свипа: `--ac 1 1Meg 1e9` доходил до `Vec::with_capacity(1e9)` (8 ГБ `Cx` на результат), а `--tran 1n 1` упирался только в лимит 5e7 шагов внутри solver | `--ac 1 1000 100000` выполнялся (100 000 комплексных solves без спроса); UI при этом уже ограничен 2000 точками / 2e6 шагов | **да** — `MAX_AC_POINTS = 2000`, `MAX_TRAN_STEPS = 2_000_000` (те же значения, что в UI), проверка с ожидаемым и полученным значением в сообщении; тест `analysis_flags_are_capped_so_a_run_cannot_run_away` |
| 04-15 | **low** | `measure.rs:370` | Валидные, но неподдерживаемые формы SPICE давали `unknown measurement 'FIND-AT'` — вина на пользователе, хотя `.meas` такой формы просто нет. `TD=1m` внутри TRIG/TARG давало `unsupported crossing qualifier 'TD=1m'`; `RISE=2` (счётчик вхождений SPICE3) — то же самое | см. таблицу «Формы `.meas`» ниже | **да** — `unsupported measurement 'X' … (supported: MAX MIN AVG RMS PP, WHEN, TRIG/TARG, and AC SLOPE)`; отдельные тексты для `TD=` и `RISE=`/`FALL=`; тест `rejected_forms_explain_what_is_supported`. Список неподдерживаемого добавлен в doc-comment `measure.rs` |
| 04-16 | **low** | `main.rs:997` / `main.rs:1025` | `--csv` и `--plot` при наличии и transient, и AC писали только transient, а сообщение `wrote CSV to x.csv` не называло выбранный анализ | `schemkit both.cir --headless --csv both.csv --plot both.svg` → `wrote CSV to both.csv` (внутри только `time_s,V(in),V(out)`), про AC — ни слова | **да** — `wrote transient CSV to …` + `note: --csv holds the transient only; re-run with --ac alone for the sweep` (то же для `--plot`) |
| 04-17 | **low** | `main.rs:1110` `build_json` vs `results.rs:317` | Два «JSON-экспорта» одного и того же расходились в именах ключей: CLI писал `phase(out)`, `AcReport::to_json` — `phase(out)_deg` | `both.json` → `['freq','phase(in)','phase(out)','|V(in)|','|V(out)|']` | **да** — CLI использует `phase({n})_deg`. Форма документа по-прежнему различается (`build_json` сливает dc+tran+ac, `to_json` сериализует один срез) — это оставлено как различие API, см. «Пробелы» |
| 04-18 | **low** | `ui/src/App.svelte:228` | Одна и та же цветовая шкала «Net voltage» (+/−/0) подписывала DC (знаковые вольты), последний отсчёт transient (знаковые вольты) и **пиковую амплитуду AC** (всегда ≥ 0, то есть ветка «−» недостижима), причём при stimulus 1 A величина измеряется в **омах**, а не в вольтах | AC с `acIn` → `voltmap` = пики `|V|`, легенда всё равно «Net voltage» | **да** — `voltagesLabel` в `App.svelte` + проп `voltagesLabel` в `SchematicView`: `Node voltage (V)` / `Voltage at t_stop (V)` / `Peak |V| (V)` / `Peak |V| from 1 A at <net> (Ω)` |
| 04-19 | **low** | `ui/src/App.svelte` `buildCsv` | Для DC-строки, которой нет в результате, писался `0` — напряжение, которое никто не измерил | `names.map((n) => csvRow([n, r.node_voltages[n] ?? 0]))` | **да** — пустая ячейка (`null` → `''`). Проверено, что `graph.nets ⊆ node_voltages` (на `demos/rc_imported.kicad_sch` совпадают 6 из 6), так что путь сегодня недостижим — правка защитная |
| 04-20 | **low** | `measure.rs:924` `spectral_slope_checked` | Публичная функция возвращает `SlopeWarning::PoorFit` для **идеально белого** шума: R² фита плоского спектра ≈ 0 по построению (мощность бинов распределена экспоненциально), а проверка `r2 < 0.5` безусловна | `psd` белого шума (8192 отсчёта), полоса 100…3000 Гц → `raw = (-0.423, r2 = 0.114, bins 8)`, `checked.warning = PoorFit` | **нет** (сознательно) — функция нигде в дереве не вызывается, CLI её не использует; менять контракт публичного API без callers — спекуляция. Вывод зафиксирован здесь и в § «Пробелы» |
| 04-21 | **low** | `main.rs` (нет кода) | Нет `--version`; `--uic` без transient игнорируется молча; `schemkit -` (stdin) не поддержан и падает как «unknown argument» | `schemkit --version` → `error: unknown or unexpected argument '--version'` (exit 2); `schemkit -` → то же; `schemkit demo.cir --uic --headless` → exit 0, эффекта нет | **нет** (см. «Пробелы функциональности») |
| 04-22 | **info** | `schemkit-ui/capabilities/default.json`, `tauri.conf.json` | Права: `core:default` + `dialog:default`; плагинов `fs`/`shell`/`http` нет, `save_text` — своя команда (ACL её не касается), CSP задан (`default-src 'self'`, без `object-src 'none'`/`frame-src 'none'`) | Файл целиком; `capabilities/` содержит только `default.json` | **нет** (оценка: минимально разумно; `core:default` шире необходимого — window/webview/menu/tray/image/path/event — но это дефолт Tauri, и сузить без запуска приложения я не мог) |
| 04-23 | **info** | `ui/src/lib/Chart.svelte:116` `onMove` | Курсор пересчитывается как `(clientX - rect.left)/rect.width * W`, а `<svg width="100%" viewBox="0 0 900 H">` при несовпадении aspect ratio letterbox-ится (`preserveAspectRatio` по умолчанию) → попадание в sample «плывёт» по краям | Расчёт из кода; на типовом окне 1280×800 область рисования ≈ 900×380 при высоте контейнера ≠ 380 | **нет** (косметика, требует визуальной проверки в приложении) |

## Что проверил и не нашёл

**Арифметика измерений — сходится с независимым пересчётом (Python).**

* RC-ступенька `R=1k, C=10u` (τ = 10 мс), шаг 1 мкс, 0…40 мс, 40001 отсчёт:
  * `MAX` = 4.908403 против `5(1−e^{−4})` = 4.90840;
  * `WHEN V=0.5 RISE` = 0.001054 против `τ·ln(1/0.9)` = 1.0536 мс;
  * `WHEN V=2.5 RISE` (задержка 50 %) = 0.006932 против `τ·ln 2` = 6.9315 мс;
  * `TRIG 0.5 → TARG 4.5` (10–90 %) = 0.021973 против `τ(ln10 − ln(1/0.9))` = 0.021972;
  * `TRIG 1.0 → TARG 4.0` (20–80 %) = 0.013864 против `τ(ln5 − ln1.25)` = 0.0138630;
  * `AVG`/`RMS` совпали с средним по **экспортированному** CSV до последнего бита (3.772805 / 3.981506) и с интегралами (3.772895 / 3.981570) в пределах дискретизации. Временная сетка transient равномерна (`dt = tstop/num_steps`), поэтому выборочное среднее, а не интегральное, здесь корректно.
* AC RC-низкочастотный: `MAX vdb` = −0.017112 (при 1 Гц), `MIN vdb` = −75.963597 (100 кГц, `−20·log10(6283)`), `MAX vp` = −3.595274° (`−atan(1/15.915)`), `SLOPE 1k→10k` = −6.020266 dB/oct = −20 dB/dec для первого порядка; `SLOPE 1→100` = −2.419834 dB/oct против точных −2.4162 (ошибка log-линейной интерполяции между отсчётами 0.15 %).
* `dB`-шкала AC `MAX` для узла с нулевой амплитудой даёт 240 dB при `V = 1e12` — арифметика `db()` верна (поломка верхом, см. 04-01).
* `stat_of` `RMS` нормирован по максимуму (нет переполнения), `AVG` — устойчивое рекуррентное среднее, `PP = max − min`: сверено с вручную посчитанными наборами.
* Пересечения: линейная интерполяция, оба направления, попадание ровно в первый/последний отсчёт, `TD=`-фильтр (включая «пересечение до TD не считается»), `TRIG`/`TARG` ищет первое пересечение **после** триггера, разные сигналы у TRIG/TARG отвергаются.

**Устойчивость к краям — без падений.**

* Пустой дек (`.end` и только комментарий) → `DC solve failed: schematic has no components to simulate`, exit 1.
* Transient из 3 отсчётов, `MAX` → 5.0, CSV из 4 строк.
* `.ac 1k 1k 5` → `directive parse error: invalid .ac: need 0 < f0 < f1 and N > 1, got 1000, 1000, 5`, exit 2.
* `.meas` при отсутствии данных: длина t ≠ длина рядов, разная ширина ряда, индекс узла вне диапазона, NaN/Inf в сигнале, нестрого возрастающее `t`, пустой AC-свип, нестрогие частоты, `SLOPE` вне полосы — все дают `ok: false` с внятным `error`, без паник (покрыто тестами `invalid_stats_fail_with_diagnostics`, `mismatched_measurement_inputs_fail_without_panics`, `ac_slope_rejects_invalid_sweeps`, `invalid_slope_band_is_not_a_zero_success`).
* Невалидные отчёты: `DcReport/TransientReport/AcReport` с рассогласованными размерами и нефинитными значениями → `to_csv` отдаёт `status,error`, `to_json` → `Err`, `series()`/`magnitude_series()` → `None`. Падений нет.
* PSD: неравномерная сетка, < 4 отсчётов, несовпадение длин, нефинитные отсчёты, константа, полный ноль — отдают `error` или `(0, 0, 0)`; энергия PSD сходится с дисперсией (относит. расхождение < 1e-3, как в тесте).
* Пути: запись в несуществующий каталог (`--csv`, `--json`, `--plot`, `--netlist-out`, `--connectivity-out`) → `cannot write …: No such file or directory`, **exit 1**; чтение отсутствующего файла → `cannot read …`, exit 1. Запись в `/` (каталог) отвергается (тест `export_directory_is_an_error`).

**Коды возврата — соответствуют `--help` (0 / 1 / 2), проверено фактически.**

| Ситуация | Факт | Заявлено в `--help` |
|---|---|---|
| `schemkit --help`, `schemkit in.cir --help`, `schemkit parity --help` | 0 | — |
| без аргументов | 2 (`no input file`) | 2 — неверная командная строка |
| неизвестный флаг, второй оперант, `--json` без значения | 2 | 2 |
| `--tran 1 0`, `--ac 10 1 20`, `--ac 1 10 1`, `--ac 1 10 x`, `--psd-band 0 0` | 2 (в сообщении есть и ожидаемое, и полученное) | 2 |
| нечитаемый вход, ошибка парсинга деки/проекта, ошибка компиляции | 1 | 1 |
| провал transient/AC, нефинитные данные, провал `.meas` | 1, экспорт не пишется | 1 |
| ошибка записи экспорта | 1 | 1 |
| `parity` без 2 файлов / нечитаемый файл / ошибка разбора | 2 | — |
| `parity` с расхождениями | 1 | задокументировано в `parity --help` |
| `parity` совпадение | 0 | — |

**Разбор аргументов.** `--tran/--ac/--psd-band` понимают инженерные суффиксы (`1u`, `2m`, `1Meg`); `--ac N` требует целое; `--lib-path` повторяем и работает (`.lib inc/models.lib` находится через `--lib-path lib`); второй позиционный аргумент отвергается; `--help` в любой позиции печатает справку и выходит 0. Все флаги из `--help` существуют, все существующие флаги описаны в `--help` (кроме отмеченного в 04-21).

**Отчёты (results.rs).** Структура DC/transient/AC осмысленна; CSV-экранирование корректно для `, " \n \r` (плюс добавлен префикс `'` для formula-like, 04-08); transient/AC пропускают землю `0` в колонках; `validate()` ловит рассогласование длин, нестрогий `t`, невозрастающие/неположительные частоты AC и любые нефинитные значения. JSON через `serde_json` никогда не эмитит `null`/NaN для значений, потому что `validate()` отвергает их раньше (тест `report_json_rejects_non_finite_values`).

**Plot.** Только SVG, линейная и log-10 по X, 5 делений по обеим осям, легенда, экранирование `& < > "` в подписях. Проверено на сгенерированном CLI SVG (`both.svg` парсится `xml.dom.minidom`), на 0/1/2 точках, на константе, на log-свипе 1 Гц…1 МГц (деления 1e0…1e6), на утечке HTML в подписях. После 04-04/04-11 нефинитные данные и микро-вольтовые диапазоны больше не ломают документ и не дают «нулевую» шкалу.

**UI (бэкенд).** Все 7 команд присутствуют в `generate_handler!`; `dt ≤ 0`, `tstop ≤ dt`, `points` вне 2..=2000, шаги > 2e6, несуществующий `acIn`-нет, `acIn` = земля — всё отвергается с текстом; `text`/`path` без обоих → `no path or text supplied`; `startup_path` возвращает существующий первый не-флаговый аргумент; `fmt_eng` — `1 kΩ`, `10 µF`, `5 V`, `0 A` (тест); `dead_nets` прячет однопиновые no-connect неты; `project_graph`/`schematic_graph` отдают фронтенду ровно те поля, которые объявлены в `api.ts` (`pins`, `pin_pts`, `pin_labels`, `control`, `value`, `value_num`, `shapes`, `wiper`, `closed`, `editable`, `toggle`, `synthetic`, `sketch*`, `labels`, `no_connects`, `diagnostics`) — расхождений нет. `value_num`/`pins`/`pin_labels` для BJT и резистора сверены с ожиданием.

**UI (фронтенд).** Состояние: единственный `analysisRevision`/`sourceRevision` гард от гонки «быстрые клики Pot → устаревший результат» — логика проверена чтением, устаревший ответ отбрасывается и по id, и по ревизии источника. Ошибки: `catch → error = String(e)`, баннер с кнопкой закрытия — сообщение бэкенда доходит до пользователя целиком. Экспорт: `saveText` через диалог, toast после успеха, ошибка записи показывается. `layeredLayout` детерминирован, BFS-уровни от земли, несвязанные неты — строка 1, координаты зажаты в [48, W−48].

**Формат/честность `.meas` — полная таблица проверенного.**

| Форма | Результат |
|---|---|
| `MAX/MIN/AVG/RMS/PP V(a[,b])` | работает, case-insensitive по ключевому слову; имена нот — **case-sensitive** (согласовано с парсером нетлиста: `IN` и `in` — разные неты) |
| `WHEN V(a)=level` | работает (04-07), с `RISE`/`FALL`/`RISING`/`FALLING`, с `TD=<t>` (в т.ч. `td=`), дубликаты `TD`/квалификатора отвергаются |
| `TRIG … TARG` | работает, квалификаторы с обеих сторон опциональны (04-06); TRIG и TARG должны быть на одном сигнале |
| `AC MAX/MIN vm/vdb/vp` | работает; `V(out,b)` — дифференциальный |
| `AC SLOPE vdb(x) FROM f1 TO f2` | работает, dB/octave, log-интерполяция по частоте; требует `0 < f1 < f2`, `f1 ≥ f0` свипа |
| `WHEN … AT=`, `FIND-AT`, `INTEGRATE`, `PARAM`, `ASSERT`, `FROM=`/`TO=` окно, `TD=` в TRIG/TARG, `RISE=n` | **не поддерживаются**, отвергаются с внятным сообщением (04-15) |
| `.meas dc …` | отвергается: `DC measurements are not supported` |
| Вложенный `;`-комментарий | работает: `load_file` отдаёт `parse_meas` уже очищенный текст |
| Отсутствие анализа для `.meas` | `no requested analysis was available for .meas statements`, exit 1 |
| Любая неподдерживаемая строка `.meas` | **весь** набор измерений не выполняется, exit 1, причина в stderr — лучше, чем «часть посчиталась» |

**Классификация white/pink.** Пороги CLI: `floor` (в полосе нет сигнала) → «NO SIGNAL»; `slope < −13` → «red/brown»; `slope < −6` → «pink»; иначе «between white and pink». После 04-03 розовый шум действительно попадает в «pink» (−10.2 dB/dec, R² = 0.998), белый — в «between white and pink» (−0.42…+0.09 dB/dec). Детекторы утечки окна (`|slope+60| < 8 && r2 > 0.9 && band < −40 dB`) и «слишком узкая полоса» (`fit_bins < 4`) работают: `--psd-band 1e9 2e9` → `--psd produced non-finite data`, exit 1.

**Честность чисел (то, что специально искал).**

* Каждое измерение теперь печатается с единицей и при провале — с причиной (04-09, 04-10).
* «Ненадёжные» числа помечены: узкая полоса → «slope = unreliable: only N log-spaced bin(s)», полоса без сигнала → «NO SIGNAL in this band» + пояснение про Hann-утечку; JSON отдаёт `character: "band-too-narrow" | "no-signal-in-band" | …` и `fit_bins`.
* Классификация цвета шума остаётся эвристикой без детектора дискретных линий: чистый тон 1 кГц в полосе 305 Гц…50 кГц даёт `slope = -84.19 dB/decade (R^2 = 0.838) -> red/brown`. Наклон арифметически верен (это действительно наклон спектра утечки), но слово «red/brown» — утверждение о сигнале, которое измерение не подтверждает; внятного признака у инструмента нет (см. «Пробелы»).
* `band_level` возвращает среднюю мощность **относительно пика по всей записи**, а не по полосе, поэтому «-181 dB below peak» не означает «в полосе тихо» — это задокументировано в doc-comment функции, но в выводе CLI читается как «уровень в полосе». Ошибки не создаёт (значение заведомо пессимистично), но и не защищает от вывода «NO SIGNAL» при корректной полосе с тоном снаружи.
* Единственное место, где инструмент показывает число, не обозначая его надёжность, — **04-01** (GMIN-ответ на структурно неопределённом узле). Это не дефект слоя отчётов, и латать его здесь нечем.

## Пробелы функциональности

1. **Структурно висящий узел не отвергается (корень 04-01).** Нужен либо отказ («node `out` carries only a source terminal»), либо пометка результата, либо `GMIN`-запись в поле «ненадёжно». Место — `solver.rs`/`mna.rs` + поле в `DcResult`. Пока этого нет, любая схема с подвешенным источником тока даёт правдоподобно выглядящую чушь во всех отчётах, `--csv`, `--json`, `--plot` и в UI.
2. **Нет детектора дискретных линий в полосе фита PSD.** Из-за этого вердикт «white/pink/red» может быть неверен при наличии тона (см. выше). Нужен peak-to-mean **внутри** полосы; в core уже есть `band_level`, но не внутриполосный peak.
3. **`spectral_slope_checked` даёт `PoorFit` на белом шуме** (04-20) — либо пересмотреть критерий, либо не публиковать; сейчас функция без callers.
4. **Нет измерений по окну `FROM=`/`TO=`** — `AVG`/`RMS`/`MAX` всегда по всей записи. Для «шум в полосе 1…10 мс» деку приходится обрезать вручную.
5. **Нет `FIND-AT`, `INTEGRATE`, `PARAM`, `ASSERT`, `WHEN … AT=`, `TD=` в `TRIG`/`TARG`, счётчиков `RISE=n`.** Отвергаются громко, но это ~15 % форм SPICE `.meas`.
6. **`.meas dc` не поддерживается** — при том, что DC operating point считается всегда и печатается.
7. **Нет именованных convenience-форм** rise/fall time, overshoot, delay: 10–90 % и 20–80 % собираются вручную из `TRIG`/`TARG` (работает, см. проверку выше), отдельных `.meas RISE`/`FALL` нет. Overshoot/delay вообще не имеют готовой формы.
8. **UI не показывает измерения вообще.** Весь `measure.rs` (`.meas`, PSD, спектральный наклон) доступен только из CLI; в Tauri-приложении нет ни команды, ни поля в результате, ни графика PSD/спектра.
9. **UI не умеет UIC** (в CLI есть `--uic` и `.tran … UIC`).
10. **Нет stdin/`-` и нет `--version`.** Скрипт не может передать дек по пайпу; версию нельзя запросить машинно (04-21).
11. **`--csv`/`--plot` пишут один анализ на файл.** Нет флага «оба» или выбора; теперь хотя бы сказано, какой именно (04-16).
12. **AC-плот из CLI только в линейном |V|** — для фильтра, где всё интересное происходит в −60…0 dB, график бесполезен; dB-режима и log-Y нет.
13. **`--json` теряет токи источников.** Текстовый вывод печатает `I(V1)`, `DcReport.source_currents` есть, но ни `build_json`, ни `DcReport::to_json` их не включают.
14. **Два несовпадающих JSON-контракта** (04-17): `build_json` (сливной документ) и `DcReport/TransientReport/AcReport::to_json` (срез на отчёт) дают разные формы, а методы `to_json` вообще нигде в дереве не вызываются.
15. **UI: `text` молча перебивает `path`** в `load_source`; фронтенд так не комбинирует, но контраст команды это допускает.
16. **UI: очистка поля `dt`/`tstop`/`fstart`/`points`** даёт `undefined` → Tauri-опционал → бэкенд молча берёт значение по умолчанию. Пользователь, стёрший поле, не увидит, какие параметры реально использовались.
17. **Легенда plot при > 6 рядах** вылезает за верхнюю область графика, и подписи могут наезжать друг на друга (косметика, `schemkit-plot/src/lib.rs:225`).
18. **`include not found: … (tried: inc/models.lib, lib/inc/models.lib, inc/models.lib)`** — путь повторяется дважды в сообщении (`netlist.rs`, вне моей зоны).
19. **Tauri-конфиг**: `core:default` шире минимально нужного; CSP без `object-src 'none'` / `frame-src 'none'` (04-22). Приложение я не запускал, поэтому правки не вносил.

## Что менялось в коде

`measure.rs`: `interpolate_log` (04-02), `spectral_slope` (04-03), TRIG/TARG-курсор (04-06), WHEN-минимум токенов (04-07), `parse_edge`/тексты ошибок (04-15), `MeasSpec::unit` + `MeasResult::unit` + `unit_of` (04-09), doc-comment. Тесты: `ac_slope_from_the_first_sweep_point_does_not_overflow`, `slope_band_ignores_power_above_f_hi`, `trig_targ_edges_are_optional_on_both_sides`, `when_qualifiers_are_all_optional`, `rejected_forms_explain_what_is_supported`, `measurement_units_follow_the_form`; ужесточен `psd_normalization_and_known_slopes` (pink).

`results.rs`: `csv_field` (04-08). Тест `csv_neutralises_formula_like_net_names`.

`main.rs`: `MAX_AC_POINTS`/`MAX_TRAN_STEPS` (04-14), `query_export_conflict` + вызов до чтения файла (04-05), печать единиц и причины провала (04-09, 04-10), `unit`/`error` в `--meas-json` (04-09, 04-10), имя анализа в сообщениях `--csv`/`--plot` (04-16), `phase(...)_deg` (04-17), `--help` дополнен. Тесты: `analysis_flags_are_capped_so_a_run_cannot_run_away`, `a_query_cannot_swallow_an_export_flag`.

`schemkit-plot/src/lib.rs`: `Chart::point`, границы только по конечным точкам, пропуск непарных/нефинитных, `fmt_tick` для Y (04-04, 04-11). Тесты: `non_finite_and_mismatched_series_never_reach_the_svg`, `tiny_signals_keep_readable_y_ticks`.

`schemkit-ui/src/lib.rs`: запрет `acIn` = земля (04-12). Тест `ac_injection_rejects_ground_and_missing_nets`.

`schemkit-ui/ui/`: `ResultsPanel` — фаза только для узлов с откликом (04-13); `Chart` — `point()`/`py`/`ymin`/`ymax`/`markers`/`fmt` не пропускают `null`/NaN (04-13); `App` — `voltagesLabel` (04-18), CSV: апостроф против формул и пустая ячейка вместо 0 (04-08, 04-19); `api.ts` — честный тип `phase: (number | null)[]`.

**Не сделано сознательно:** 04-01 (вне зоны), 04-17 частично (форма документа), 04-20 (контракт публичного API без callers), 04-21…04-23 (функциональные пробелы / конфиг, который я не могу проверить запуском).
