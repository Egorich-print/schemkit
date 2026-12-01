# Волна A — зона `export`: WA-02 (blocker)

> Агент: зона владения `crates/schemkit-core/src/results.rs` +
> `crates/schemkit-cli/src/main.rs` (и один новый тест-файл зоны core).
> Проект не под VCS, поэтому «до/после» доказано копией файлов в `/tmp/wa5/`
> (`before/results.rs` sha256 `a070b752…`, `before/main.rs` sha256 `e72ba8ec…`)
> и откатом к ним с оставленными тестами. Чужие файлы не трогались: `measure.rs`
> с его `DB_FLOOR_DB`, `solver.rs`, `netlist.rs`, `kicad.rs`, `pcb.rs` и UI — не мои.

## Базовая линия (до правки)

```
$ CARGO_TARGET_DIR=/var/folders/…/opencode/wa5-target cargo test --workspace
  280 (core --lib) + 12 (audit_gaps) + 7 (cli) + 5 (polivoks) + 4 (plot)
+ 12 (ui) + 0 doc-tests = 320, 0 failed
```

clippy `^error` = 0, rustc-warning = 0, `cargo fmt --all --check` чисто.
`crates/schemkit-ui/gen` удалён.

## WA-02 — три симптома одного класса «нет отклика, но выглядит как число»

Источник: `01:O-07` + `04:A1/A4/A5`, решение 04-D5.

### Доказательство «до»

Дек из `backlog-04-cli-ui.md` 04-A1 (`/tmp/wa5/zero.cir`):

```
V1 in 0 DC 1 AC 1
R1 in mid 1k
V2 mid 0 DC 0 AC 0
.ac 1 100 3
.end
```

`mid` зажат идеальным источником в 0 В, то есть `|V(mid)|` равен **ровно** нулю
на всех трёх точках свипа. Команда и её результат:

```
$ schemkit zero.cir --headless --csv before-zero.csv --json before-zero.json
wrote AC sweep CSV to before-zero.csv
wrote JSON to before-zero.json
exit=0        stderr: пусто
```

CSV — **93 байта**, фаза нулевого узла строкой `NaN`:

```
freq_Hz,|V(in)|,phase(in)_deg,|V(mid)|,phase(mid)_deg
1,1,0,0,NaN
10,1,0,0,NaN
100,1,0,0,NaN
```

JSON — **418 байт**, `"phase(mid)_deg": [null, null, null]` при exit 0:

```json
"phase(mid)_deg": [
  null,
  null,
  null
],
```

Текстовый отчёт (тот же дек, без `--headless`) — `mid=0.000000/NaNdeg` на всех
трёх строках, exit 0.

`validate()` ловушку не срабатывает: он проверяет `re`/`im` (у нулевого вектора
они конечны), а фаза — производная величина (`Cx::phase()` → `try_phase()` →
`Err` → `NaN` для `Cx::ZERO`, `complex.rs:48-60`).

Три пола, которые и создали класс (замер до правки):

| место | пол | что печатает на «молчащем» узле |
|-------|-----|-------------------------------|
| `ResultsPanel.svelte:49` (UI, не мой файл) | `1e-12` | −240 dB |
| `results.rs:218` (было `magnitude.max(1e-30)`) | `1e-30` | −600 dB |
| `measure.rs:446` (не мой файл) | `1e-300` | −6000 dB |

`build_json` (`main.rs:1073`) индексировал `dc.node_voltages[i]` по кругу
`net_names` без проверки: на отчёте, который `DcReport::to_json` на тех же
данных отвергает через `validate()`, CLI паниковал `index out of bounds: the
len is 0 but the index is 0` (04-A12).

## Решение: что пишется там, где отклика нет

Правило одно и оно одинаково во всех трёх выгрузках (CSV, JSON, plot-данные):
**значение, которого нет, не пишется числом — оно помечается; dB ниже пола
читается полом, и пол один на весь инструмент.**

| выгрузка | отклика нет (`|V| = 0`) | отклик ниже пола (`0 < |V| < 1e-30 В`) |
|----------|------------------------|-------------------------------------------|
| CSV (`--csv`) | ячейка фазы **пустая**, колонка остаётся | dB-колонки в CSV нет — нечего писать |
| JSON (`--json`, оба документа) | `"no response"` **на своём месте** в массиве | то же, что и при отсутствии: dB читается полом |
| plot-данные (`magnitude_series` / `phase_series`) | dB-серия = `DB_FLOOR_DB`; **фазы нет вообще** (`None`) | dB-серия = `DB_FLOOR_DB`, точка не выбрасывается |
| текстовый отчёт | `mid=0.000000/no response` | — |
| `--meas-json` | `"value": "no response"` вместо `null` | — |

Почему именно так, а не иначе:

* **Модуль не трогаем.** `|V(mid)| = 0` — это то, что действительно посчитал
  решатель. Писать `-inf` или `-600` вместо измеренного нуля значило бы стереть
  правильный результат; выбрасывать узел из линейной серии значило бы спрятать
  измерение. В CSV и JSON модуль остаётся числом `0`.
* **Фаза помечается, а не заполняется.** У нулевого вектора нет угла: `0°` —
  выдуманное измерение (ровно то, что 04-13 уже убрал из UI), а `NaN`/`null` —
  не-число, которое следующий инструмент (`pandas`, `numpy`) читает как данные и
  молча ломает среднее. Углов «нет» даже частично (провал фильтра на одной
  частоте), поэтому:
  * CSV — пустая ячейка: тип у ячейки CSV не объявлен, пустая ячейка —
    стандартный маркер «нет данных», и ровно так уже пишет фронтенд
    (`App.svelte` `csvRow`, правка 04-19);
  * JSON — строка `"no response"` **внутри массива**, а не `null` и не выброшенный
    элемент: массив `phase(mid)_deg` обязан остаться выровненным по `freq`,
    иначе `phase[2]` пришлось бы искать в другом месте;
  * plot-данные — точка не попадает в серию (у `Series` два вектора, `x` и `y`,
    они сокращаются вместе), а узел без единой фазы не имеет серии вовсе —
    иначе на графике была бы нарисована чужая линия.
* **dB — пол, а не «нет значения».** `log10(0) = −inf` — это не число, а пол
  шкалы; «ниже пола отклик считается нулём» — ровно та оговорка, которую
  требовалось произнести (унаследованная оговорка 04-D5). Поэтому у dB две
  категории сливаются в одну: и точный ноль, и `1e-40 В` дают `DB_FLOOR_DB`.
  Это же значение отдаёт соседний `measure.rs` для `.meas … vdb` (его
  `absent`/`db`), так что «пол один» получается не декларацией, а общим числом:
  `results.rs` импортирует `measure::DB_FLOOR_DB`, свою константу не заводил.
* **Оговорка произнесена и едет вместе с данными.** `--help` (строки собираются
  `format!` из `DB_FLOOR_DB`, число не продублировано текстом) и новое поле
  `"db_floor_db"` в обоих AC-документах JSON: скрипту и UI больше не нужно
  придумывать «−240» или «−6000», достаточно прочитать поле.

## Что сделано

`crates/schemkit-core/src/results.rs`

* `pub const NO_RESPONSE: &str = "no response"` — маркер, публикуемый явно, чтобы
  CLI и тесты писали ровно эту строку;
* `db_of(Cx)` = `(20.0 * |V|.log10()).max(DB_FLOOR_DB)` — единственный источник
  dB-поля, `phase_of(Cx) = try_phase().ok().map(f64::to_degrees)` — единственный
  источник «фазы или её отсутствия»; обе величины считаются через
  `measure::DB_FLOOR_DB` (импорт `results.rs:6`);
* `AcReport::to_csv` — фаза пишется `if let Some(...)`, то есть пустая ячейка
  вместо `NaN`;
* `AcReport::to_json` — фаза через `phase_json_of` (число или маркер, по одному
  элементу на выборку), плюс `"db_floor_db"`;
* `AcReport::phase_series` — выборки без отклика выпадают из `x`/`y`, серия без
  единой фазы = `None`;
* новые `phase_degrees(net) -> Option<Vec<Option<f64>>>` и
  `phase_json(net) -> Option<Vec<Value>>` — чтобы оба JSON-документа (срез
  `to_json` и слитный `build_json`) не могли разойтись, и общий приватный
  `samples_of` вместо трёх копий `validate()` + `position`.

`crates/schemkit-cli/src/main.rs`

* `build_json(...) -> Result<String, String>`: начинается с
  `dc.validate()?` / `tr.validate()?` / `ar.validate()?` — ровно тот контракт,
  что у `DcReport::to_json`; на отвергнутом отчёте печатается
  `JSON export refused: …` и возвращается 1, вместо паники по индексу;
* AC-блок `build_json` переведён на `ar.phase_json(n)` и `db_floor_db`, так что
  слитный документ помечает отсутствие так же, как срез, и не может получить
  массив фазы короче `freq`;
* текстовая таблица AC печатает `no response` вместо `NaNdeg` (формат настоящих
  фаз не тронут: `0deg`, `-32.14190763534206deg` — как было);
* `--meas-json`: не-конечное `r.value` (новое `absent` из `measure.rs`)
  записывается строкой `NO_RESPONSE`, а не `null` через serde_json;
* `--help` говорит о поле и о маркере; текст собирается в `help_text()`, чтобы
  это было проверяемо тестом.

Изменение публичного контракта JSON: в AC-блоке появился ключ `db_floor_db`, а
элемент `phase(<net>)_deg` может быть строкой `"no response"` — вместо `null`,
который и был дефектом (04-A1). Версионирующее сообщение о нём — строки `--help`
выше и этот отчёт; решение 04-D5 закрыто вариантом C в части экспорта.

## Доказательство «после»

```
$ schemkit zero.cir --headless --csv after-zero.csv --json after-zero.json
wrote AC sweep CSV to after-zero.csv
wrote JSON to after-zero.json
exit=0        stderr: пусто
```

CSV — **84 байта**, ни одного `NaN`, узел помечен пустой ячейкой:

```
freq_Hz,|V(in)|,phase(in)_deg,|V(mid)|,phase(mid)_deg
1,1,0,0,
10,1,0,0,
100,1,0,0,
```

JSON — **472 байта**, ни одного `null`/`NaN`, плюс опубликованный пол:

```json
"ac": {
  "db_floor_db": -600.0,
  "freq": [1.0, 10.0, 100.0],
  "phase(in)_deg": [0.0, 0.0, 0.0],
  "phase(mid)_deg": ["no response", "no response", "no response"],
  "|V(in)|": [1.0, 1.0, 1.0],
  "|V(mid)|": [0.0, 0.0, 0.0]
}
```

Текстовый отчёт — изменились ровно три строки:

```
  f=       1.000 Hz:  in=1.000000/0deg  mid=0.000000/no response
```

`--help` — плюс две строки (остальное байт-в-байт как было,
`diff help-before.txt help-after.txt` → `12a13,14`):

```
Responses that do not exist are marked, never guessed: a dB reading at or below -600 dB is that floor (the tool-wide floor, also in the JSON as db_floor_db),
and a node with no AC response has no phase: an empty CSV cell, "no response" in the JSON, and no phase on the plot.
```

Контроль, что правка не задела обычные деки: RC-дек `V1 in 0 DC 0 AC 1 / R1 1k /
C1 10u / .ac 10 10000 3` даёт те же числа и тот же формат, что до
(`mid=0.846733/-32.14190763534206deg`), transient-выгрузка не изменилась
(`demos/v_r_c_gnd.cir --headless --csv/--json` → `time_s,V(in),V(mid)` и
`dc`/`nets`/`transient`).

## Тесты: красные до, зелёные после

Новый файл `crates/schemkit-core/tests/wave_a_export.rs` (6 тестов) и три теста
в `main.rs` (`mod tests`).

**Откат к `/tmp/wa5/before/{results.rs,main.rs}` (оставлены тесты):**

```
$ cargo test -p schemkit-core --test wave_a_export
running 5 tests
test result: FAILED. 1 passed; 4 failed; 0 ignored
failures:
    a_silent_net_reads_the_shared_floor_in_db_and_has_no_phase
    ac_csv_of_a_silent_net_is_empty_not_nan
    ac_json_of_a_silent_net_is_marked_not_null
    one_silent_sample_is_marked_where_it_is

ac_csv_of_a_silent_net_is_empty_not_nan stdout:
CSV still holds a NaN reading:
freq_Hz,|V(in)|,phase(in)_deg,|V(mid)|,phase(mid)_deg
1,1,0,0,NaN
…
ac_json_of_a_silent_net_is_marked_not_null stdout:
JSON still holds null: … "phase(mid)_deg": [null, null, null] …

$ cargo test -p schemkit-cli
test result: FAILED. 7 passed; 1 failed
---- tests::build_json_refuses_a_mismatched_report stdout ----
panicked at crates/schemkit-cli/src/main.rs:1073:50:
index out of bounds: the len is 0 but the index is 0
build_json panicked on a report its own validate() rejects
```

(на откате финальный файл тестов компилируется только с локальной копией
маркера вместо импорта — сам импорт `NO_RESPONSE` и есть красный сигнал:
`error[E0432]: no NO_RESPONSE in results`; выше — прогон совместимого подмножества
тестов, который и показывает содержательные падения.)

**После правки:**

```
$ cargo test -p schemkit-core --test wave_a_export
running 6 tests
test result: ok. 6 passed; 0 failed
  ac_csv_of_a_silent_net_is_empty_not_nan            ok
  ac_json_of_a_silent_net_is_marked_not_null         ok
  one_silent_sample_is_marked_where_it_is            ok
  a_silent_net_reads_the_shared_floor_in_db_and_has_no_phase ok
  db_below_the_shared_floor_reads_as_the_floor       ok
  the_exported_marker_is_the_documented_one          ok

$ cargo test -p schemkit-cli
running 10 tests
test result: ok. 10 passed; 0 failed
  build_json_refuses_a_mismatched_report              ok
  build_json_marks_a_node_without_a_response         ok
  help_states_the_floor_and_the_missing_response_marker ok
```

| тест | что проверяет |
|------|---------------|
| `ac_csv_of_a_silent_net_is_empty_not_nan` | дек целиком: фазовые ячейки `mid` пусты, `|V(mid)|` = 0 (реальное измерение), `in` не тронут |
| `ac_json_of_a_silent_net_is_marked_not_null` | нет `null`/`NaN`; `phase(mid)_deg` — массив из трёх маркеров; `db_floor_db` = `DB_FLOOR_DB` |
| `one_silent_sample_is_marked_where_it_is` | частичный провал (режектор): CSV `["0", "", "45"]`, JSON — маркер ровно на своём индексе, `phase_series` теряет одну точку из трёх и остаётся выровненным по `x` |
| `a_silent_net_reads_the_shared_floor_in_db_and_has_no_phase` | dB-серия молчащего узла = `DB_FLOOR_DB`, фазы нет (`None`), линейная серия = нули |
| `db_below_the_shared_floor_reads_as_the_floor` | `1e-40 В` → `DB_FLOOR_DB`, `1 В` → `0 dB` (кламп не трогает измеримое) |
| `the_exported_marker_is_the_documented_one` | опубликованный маркер — та строка, что задокументирована |
| `build_json_refuses_a_mismatched_report` | `Err` на рассинхроне (DC/transient/AC), паники нет, валидные проходят |
| `build_json_marks_a_node_without_a_response` | слитный документ: нет `null`/`NaN`, маркер на месте, `db_floor_db` едет |
| `help_states_the_floor_and_the_missing_response_marker` | `--help` называет и пол (`DB_FLOOR_DB.to_string()`), и маркер |

## Итог по зоне

### Файлы

| файл | вид правки | размер |
|------|------------|--------|
| `crates/schemkit-core/src/results.rs` | один пол (`DB_FLOOR_DB`), маркер, пустая ячейка / маркер в JSON, `phase_series` без выдуманных углов | **+105 / −30 = +75 строк** (619 → 701) |
| `crates/schemkit-cli/src/main.rs` | `build_json` валидирует и возвращает `Result`, AC-блок и текст не печатают `NaN`, `--meas-json` не пишет `null`, `--help` про пол | **+151 / −30 = +121 строк** (1633 → 1758) |
| `crates/schemkit-core/tests/wave_a_export.rs` | новый файл, 6 тестов | 187 строк |
| `measure.rs`, `solver.rs`, `netlist.rs`, `kicad.rs`, `pcb.rs`, UI | не трогались | 0 |

Новых зависимостей нет (std-only держится с 2026-09-25).

### Проверки

```
rustfmt --edition 2024 --check crates/schemkit-core/src/results.rs -> чисто
rustfmt --edition 2024 --check crates/schemkit-cli/src/main.rs      -> чисто
cargo clippy -p schemkit-core -p schemkit-cli --all-targets         -> ^error = 0
        (4 warning в main.rs — строки 14, 94, 120, 906, все дословно
         существовавшие до правки: type_complexity, derivable_impls,
         large_enum_variant, neg_cmp_op_on_partial_ord; ни одного
         warning в results.rs и в новых строках main.rs)
cargo test -p schemkit-core --test wave_a_export   -> 6 passed, 0 failed
cargo test -p schemkit-cli                         -> 10 passed, 0 failed
cargo test --workspace
   мои цели: 280 (core --lib, без изменений) + 12 (audit_gaps) + 6 (wave_a_export)
             + 10 (cli) — все ok
   весь прогон на момент сдачи отчёта содержит 4 падения в
   crates/schemkit-core/tests/wave_a_kicad.rs (зона KiCad, WA-07/WA-10,
   чужой файл в работе): a_dangling_pin_gets_the_net_name_kicad_gives_it,
   a_dangling_unnamed_pin_is_reported_without_an_invented_name,
   a_rescued_ground_symbol_is_still_the_reference_node,
   a_rescued_rail_symbol_is_still_a_power_symbol
```

Формат применялся только к своим файлам (`rustfmt --edition 2024 <файл>`),
`cargo fmt --all` не запускался.

sha256 на момент сдачи:

```
67c1acb7740b902747760b8e2ced941c2ffeccde99b748f59b31a0d2ccca834d  crates/schemkit-core/src/results.rs
f388163487dfaa84402ab4599bcf9d7cffa046296219532ccfd2150895c7d1eb  crates/schemkit-cli/src/main.rs
e5f8408b02d148ba9128c32ee045ca598ea982430cd2e3be2124d4d6bcc8e2d0  crates/schemkit-core/tests/wave_a_export.rs
```

`crates/schemkit-ui/gen` удалён после сборок; артефактов сборки в дереве нет
(`target/` жил в `CARGO_TARGET_DIR`).

### Что осталось за рамками зоны (зафиксировано, не мой файл)

* `ResultsPanel.svelte:49` держит свой пол `1e-12` (−240 dB). Число теперь
  публикуется в AC-блоке JSON как `db_floor_db`, поэтому UI-агент может взять
  пол из ответа сервера, а не изобретать третье значение (04-D5 вариант A в
  части UI — это его правка `ResultsPanel.svelte`/`api.ts`).
* Пол `measure.rs` (`1e-300` → −6000 dB) закрыт соседним агентом через общую
  константу `DB_FLOOR_DB`; мой `results.rs` её импортирует, поэтому дубля
  числа в дереве не осталось: `rg '1e-30\b|1e-300\b' crates/schemkit-core/src/results.rs
  crates/schemkit-cli/src/main.rs crates/schemkit-core/src/measure.rs` → пусто,
  а `DB_FLOOR_DB` встречается в `results.rs` (импорт + `db_of` + `db_floor_db`
  в JSON) и в `main.rs` (импорт + `--help` + слитный документ).
* Защита не-конечного `r.value` в `--meas-json` сегодня недостижима: при провале
  измерения `main.rs` делает `exit(1)` до записи файла (04-A2, решение 04-D1 не
  принято — это волна B). Тестом не покрыта по той же причине; когда 04-D1
  выберет «экспорт пишется всегда», строка заработает как есть.
* `.meas ac … MAX vp(<молчащий узел>)` — соседняя зона (`measure.rs`): там уже
  `absent` вместо «non-finite AC sample», моя зона отдаёт ту же семантику через
  `NO_RESPONSE`.