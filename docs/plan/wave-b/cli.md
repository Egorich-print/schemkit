# Волна B — CLI: WB-08, WB-11 и пять швов

> Пункты: `docs/PLAN-next-mission.md` **WB-08** (источник `04-A3`) и **WB-11**
> (`03-A9`/`A10`/`A15`) плюс пять обязательных швов, которые CLI обязан был
> довести до пользователя: **WB-01** (`pcb.rs`), **WB-03** (`netlist.rs`),
> **WB-05** (`solver.rs`), **WB-07** (`measure.rs`/`results.rs`).
> Зона владения: `crates/schemkit-cli/src/main.rs`,
> `crates/schemkit-core/src/kicad.rs` (только WB-11), тесты CLI, этот файл.
> Чужие файлы не тронуты; зависимостей не добавлено.

| файл | sha256 до | sha256 после |
|------|-----------|--------------|
| `crates/schemkit-cli/src/main.rs` | `19d4fa75cde725b7aba41444d17c73f9ddaf6f97a3761de1f96bddd1e2c18268` | `21f2c31f3d3d01234a7657e51cdd6e76780043c71f4a4de8872c05782bb7289f` |
| `crates/schemkit-core/src/kicad.rs` | `a992c2c5ab8c32851060d97c9dce2013422291dad53c919cf60b8060be8462f6` | `5be78563ce6840087c35ce0a083dce956a4bbba589fa3dfa029fac268a1dfb98` |
| `crates/schemkit-cli/tests/wave_b_cli.rs` | — (новый) | `71306d15eed83d4e7d30c616abce069bccfab42884f73babb571e79f7fe414eb` |

Размер: `main.rs` 1840 → 2218 строк (+378), `kicad.rs` 3397 → 3447 (**+50, только
добавление** — `diff` показывает ни одной правки чужого кода, `rustfmt` ничего
не переформатировал), тест — 942 строки.

Гейт: `cargo test -p schemkit-cli` → **15 + 20 = 35 passed** (было 11),
`cargo test -p schemkit-core` → **390 passed** (без изменений),
`cargo clippy -p schemkit-cli --all-targets` → **0 `^error`**, 4 warning'а, все
четыре **бывшие** (сняты на файле «до»: `main.rs:14/94/120/916` → те же четыре
по смыслу, сдвинутые нумерацией строк). Новых warning'ов не добавлено.

---

## 1. WB-08 — connectivity-запрос больше не молчат о провале DC

**Что было (замер, `gmin.cir`: `Vmain in 0 12`, `R1 in mid 1k`, `R2 mid 0 1k`,
`I1 out 0 DC 1m` — у `out` только клемма источника тока):**

```
$ B gmin.cir --nets          # stderr: 0 байт
0                              3 pins  V=?          Vmain.2 R2.2 I1.2
in                             2 pins  V=?          Vmain.1 R1.1
mid                            2 pins  V=?          R1.2 R2.1
out                            1 pins  V=?          I1.1
exit=0
$ B gmin.cir --inspect        # stderr: 0 байт, "voltage": null ×4, exit=0
$ B gmin.cir                   # DC solve failed: ... at net out ..., exit=1
```

Ровно как описано в `04-A3`: полный путь отвергает деку и называет сеть, запрос
на той же деке отвечает «напряжений нет» и выходит с 0.

**Стало** (`main.rs:1615` `solve_dc_for_query`, `main.rs:1650` печать, `main.rs:1698` JSON):

```
$ B gmin.cir --nets
DC solve failed: DC operating point has no DC path to ground at net out, and a
source pushes DC current into it: nothing can carry that current, and adding GMIN
would invent a voltage instead of solving the circuit
0                              3 pins  V=?          Vmain.2 R2.2 I1.2
...
exit=1
$ B gmin.cir --inspect
exit=1 ; stderr — та же строка ; "dc_error": "<тот же текст>", "voltage": null ×4
```

Ключевые решения:

* **Текст один на оба пути.** Причина не переписывается — берётся из `solve_dc`
  и печатается с тем же префиксом `DC solve failed:`, что и полный путь
  (`main.rs:872`). Расхождение двух формулировок со временем и есть источник
  «в одном месте сказано, в другом нет».
* **Структурный ответ сохранён.** Пины/сети/компоненты — это и есть смысл
  запроса, а отказ DC их не отменяет. Поэтому `query_failed = true` и `exit 1`,
  а не отказ отвечать.
* **`dc_error` в JSON.** `--inspect` читают агенты, которые stderr не видят
  (это и есть сценарий 04-A3). Поле `null`, когда решать удалось.
* **Нефинитные данные DC — тоже провал.** `solve_dc_for_query` повторяет вторую
  проверку полного пути («DC solve returned non-finite data»), которая в
  запросах раньше не выполнялась вовсе.
* **Обратная сторона закрыта тестом:** `a_query_on_a_solvable_deck_still_succeeds`
  требует exit 0 и `V=5.0000` на решаемой деке, иначе фикс превратился бы в
  «кричать всегда».

Покрыто: `--nets`, `--inspect`, `--net`, `--part`, `--find` (один цикл на пять
флагов в `a_connectivity_query_names_the_net_it_could_not_solve`), плюс
`--connectivity-out` через тот же `query_failed`.

## 2. WB-11 — три молчания на входе

### 03-A9: KiCAD-документ под чужим именем

**Было** (`.bak` — копия `demos/rc_imported.kicad_sch`):

```
$ B design.kicad_sch.bak --inspect
parse error: unknown component '(' in '(kicad_sch (version 20230121) (generator
kicad_sch)' (S/W switches, K net ties, P potentiometers, J, T, U and E/G
POLY/TABLE forms are not implemented yet; E/G VALUE={expr} is)
exit=1
```

Файл не SPICE, а сообщение винит синтаксис SPICE и перечисляет нереализованные
формы (`S/W`, `POLY/TABLE`), которых в нём нет и быть не может.

**Стало:**

```
$ B design.kicad_sch.bak --inspect
error: design.kicad_sch.bak holds a KiCad schematic (root kicad_sch) but its name
is not *.kicad_sch: the suffix is what picks the importer, so this file was read as
a SPICE deck. Rename it (restore the .kicad_sch suffix) and re-run.
exit=1
```

Корень читается из содержимого: `kicad::kicad_root` (`kicad.rs:1322`) смотрит на
первый непустой токен после `(`, **снимая UTF-8 BOM** — иначе правка сломала бы
аудит K-10, где BOM-файл ронял head атома. Проверено: `.bak`, `.orig`, без
расширения и `design~` дают один и тот же отказ; плата под чужим именем
получает сообщение про `schemkit parity`, а не про SPICE.

Решение «отказать, а не импортировать» (бэклог предлагал оба варианта) выбрано
по трём причинам: регрессия в бэклоге требует `exit ≠ 0`; отказ называет корень
и даёт следующий шаг; молчаливый импорт файла, который пользователь назвал
`design.bak`, притворялся бы, что имя ничего не значит.

### 03-A10: legacy Eeschema ≤ 5

**Было:** `KiCAD import error: expected one kicad_sch root` — сообщение о том
документе, которого нет, вместо того, который в руках.
**Стало:** `KiCAD import error: this is a legacy KiCAD schematic (Eeschema v4 text
format, KiCAD 5 or older), not an s-expression file — convert it first:
`kicad-cli sch upgrade <file>.sch -o <file>.kicad_sch`, or open it in Eeschema
and use File -> Save As`.

Проверка стоит **до** s-expression-парсера (`kicad.rs:1359`), по заголовку
`EESchema Schematic File Version` (`kicad::is_legacy_eeschema`), сообщение —
`kicad::LEGACY_KICAD_MESSAGE`. `.sch` с документом KiCAD 6+ по-прежнему
импортируется (тест `a_modern_sheet_under_a_dot_sch_name_still_imports` —
это ограничение D-13, а не повод его расширять).

### 03-A15: пустой вход

**Было:** `empty.cir --inspect` → `{"components": [], "nets": [], …}`, **exit 0**;
то же для `/dev/null`.
**Стало:** `error: file is empty: empty.cir holds no text, so there is no circuit
to read`, exit 1 — для `.cir`, `.kicad_sch`, `.sch`, для файла из одних
пробелов и для `/dev/null`, в том числе через `schemkit parity` (`read_input`
общий для обоих входов).

**Граница решения, зафиксированная тестом.** Отвергается пустой *файл*, а не
текст без компонентов: дек из одних комментариев разбирается в схему без
компонентов, и это уже работа солвера — `a_deck_with_no_components_says_so_
instead_of_reporting_an_empty_circuit` требует, чтобы он сказал
`no components` и вышел ≠ 0 (раньше такой дек давал `{"components": []}` с
exit 0). Легальные деки вида `.title`/`.param` без компонентов этим не
задеты — у них есть текст.

---

## 3. Пять швов: что подключено и как проверено руками

### WB-01 (`pcb.rs`) — `parity_with_footprints` + четыре списка

`main.rs:560` теперь зовёт `schematic_footprints(&sch_text)` и
`parity_with_footprints`. Ручная проверка на деке, где `R1`/`R2` стоят в схеме как
`Resistor_SMD:R_0402`, а на плате как `R_0603`, плюс дубль `R3` и footprint без
`Reference`:

| | было | стало |
|---|---|---|
| текст | `PARITY OK - refs, values and nets match`, **exit 0** | `footprint mismatch (2):` + две строки с обоими library id, `footprint not assigned in the schematic (1):`, `duplicate board reference (1):`, `board footprints without a Reference (1):`, **exit 1** |
| JSON | `clean: false`, но **все четыре списка пусты** — «есть расхождения» и ни одного | `footprint_mismatch[{ref,schematic,pcb}]`, `footprint_unassigned`, `duplicate_board_reference`, `unnamed_footprints` |

Тот случай «`PARITY OK` при exit 0 на деке с заменой корпуса» — это был ответ на
*неверный* вопрос, а не отсутствие ответа, поэтому он и стоял первым в списке
швов. Обратная сторона (`parity_is_still_clean_when_the_two_sides_place_the_same_
packages`): одинаковые корпуса по-прежнему дают `PARITY OK` и `clean: true` с
пустыми массивами — сравнение не превратилось в «всё всегда красное».

### WB-03 (`netlist.rs`) — `--netlist-out` пишет деку

`main.rs:848`: `to_deck(loaded)` для входа-деки, `to_netlist` для KiCAD/проекта
(у них деки за спиной нет). Дек 12 строк / 8 директив:

| | было | стало |
|---|---|---|
| файл | `V1 in 0 DC 1 AC 0` / `R1__X1 in mid 1000` / `R2 mid out 2000` / `.end` | все 12 строк: `.title`, `.global`, `.param rl=2k`, `.width`, `.plot`, `X1 in mid amp`, `.tran`, `.meas`, `.op`, `.subckt amp a b`, комментарий |

Round-trip проверен: записанный файл снова загружается и пишется байт в байт
тот же (`netlist_out_writes_the_deck_and_not_a_flat_component_list`).

### WB-05 (`solver.rs`) — `TransientResult::warnings`

`main.rs:924`, всегда на stderr, всегда до печати траектории, `--headless`
подавляет траекторию — не диагноз. На деке с `TR = 1n` в насыщении:

```
warning: Q1 is saturated past the domain of its TR = 1e-9 s charge: the deepest
base-collector bias was 0.829234 V at t = 1e-9 s and the collector-emitter voltage
reached -0.814896 V. The stored charge TR*Ibc is then larger than the circuit can
remove, so this part of the waveform is a model artefact, not physics
(decision 01:D-03; …)
```

Тест проверяет и слово, и саму невозможность: CSV этого же прогона содержит
`V(c) = -0.814896 V` через 1 кОм к `+5 V`. Exit остаётся **0**: решение
01:D-03 — сообщить о пределе модели, а не отвергнуть деку, и CLI это не
переопределяет.

### WB-07 (`results.rs`) — `--meas-json` пишется и при провале

Экспорт перенесён **выше** `if analysis_failed { exit(1) }` (`main.rs:1215` против
`main.rs:1235`), документ собирает `meas_json()` (`main.rs:118`) ровно так, как
велел контракт: `MeasReport { results, psd, error }.to_json()`. Причина провала
набора приходит из `parse_meas` и сохраняется (`main.rs:1016`).

| | было | стало |
|---|---|---|
| одна неработающая `.meas` | exit 1, **файла нет** | exit 1, файл есть: `failed: 1`, `error: null`, строка `never` = `{"ok": false, "value": "no response", "error": "crossing of level 99 not found (rising crossing)"}`, успешная строка — число |
| нечитаемая `.meas` | exit 1, файла нет | exit 1, файл есть, верхний `error` называет форму: `unsupported measurement 'NOSUCHSTAT' in '…'` |

Ключи: `measurements[{name,value,unit,ok,error}]`, `failed`, `error`, `psd`;
`value` — число только при `ok: true`, иначе `results::NO_RESPONSE`.

### WB-07, `ToneLike` — один классификатор

`main.rs:1085` зовёт `spectral_slope_checked(&spec, f1, f2, 10)`. Ручная
переформалировка удалена целиком: ручной `narrow = fit_bins < 4` (заменён на
`fit.warning == SlopeWarning::NarrowBand`, а `fit.bins` — на `fit_bins`),
утечка-детектор `|slope + 60| < 8 && r2 > 0.9 && band_rel_db < -40` и его
собственные пороги цвета. Типа `ToneLike` в CLI не было (в задании он значился
как «дублирующий тип» — см. §4), дубликатом была сама классификация.

Цвет теперь печатается **только** при `SlopeWarning::None`:

```
== PSD of out ==
  16383 bins, df = 15.259 Hz, fitted 400.0..2000.0 Hz
  slope = -0.35 dB/decade (R^2 = 0.000) -> tone-in-band: the strongest bin of the
  band is 16.6 dB above the band mean, so the fitted slope is that one line, not
  the noise
  (a noise colour needs a band no single line dominates; move the band off that line)
```

Было на этом же деке (чистый синус 1 кГц): `-> between white and pink`.
`character = "tone-in-band"`, рядом с slope — `fit.in_band_peak.1`; в JSON
добавились машинные `warning` и `in_band_peak_db_above_mean`. Три оставшихся
вердикта сохранены дословно: `band-too-narrow`, `no-signal-in-band`
(уровневый: полоса на 80 дБ ниже пика записи — это про наличие сигнала, а не про
наклон, и `spectral_slope_checked` такого класса не даёт), и цвет для чистого
фита. `PoorFit` получил честную строку вместо цвета: R² = 0.238 — это не
прямая в log-log, и «pink» на ней ничего не значил.

**Побочно закрыт задокументированный дефект D-27.** Команда из
`docs/PROJECT_STATE.md:143` и `docs/audit/06-docs-truth.md:124`:
`demos/v_r_c_gnd.cir --tran 10u 20m --psd mid --psd-band 10 5000` давала
`-68.28 dB/decade (R² = 0.981) -> red/brown`. Стало
`-62.09 dB/decade (R² = 0.995) -> tone-in-band: … 19.8 dB above the band mean`
и `character: "tone-in-band"`. Наклон стал другим числом не из-за моей правки:
движок менялся с тех пор (WB-05/WB-06), и последний бин полосы закрыли в 04-03;
изменился именно **вердикт**, который и был дефектом. Тест на этот дек —
`the_step_response_that_used_to_be_called_red_brown_is_not_any_more`.

---

## 4. Где бэклог соврал (замер, а не пересказ)

1. **`03-A9` (backlog-03:68) — неверный текст ошибки.** Записано
   `parse error: malformed line: '(kicad_sch'`. На деле бинарь отвечал
   `parse error: unknown component '(' in '(kicad_sch (version 20230121) (generator
   kicad_sch)' (S/W switches, K net ties, P potentiometers, J, T, U and E/G
   POLY/TABLE forms are not implemented yet; E/G VALUE={expr} is)` — сообщение
   про синтаксис SPICE с перечнем **нереализованных форм**, которых в файле нет.
   Регресс-тест обязан проверять «нет `unknown component`», а не «есть
   `malformed line`», иначе он зафиксирует неверный текст.
2. **`03-A9` и `03-C8` — неверная строка.** `main.rs:594` указывало на
   `eprintln!("error: {e}. Use --help.")`; `is_kicad` жил на `main.rs:618`
   (после моих правок — `main.rs:737`).
3. **`04-A3` (backlog-04:31) — неверная строка.** `main.rs:693` указывало на
   `solve_dc(&sch).ok()`; на деле это `main.rs:717` (после правок — `main.rs:861`).
4. **Задание на шов WB-07/ToneLike — несуществующий критерий.** Указан
   «критерий `r2<0.8 && |slope|>20`»; `rg 'ToneLike|0\.8|slope.*20' main.rs` не
   находит ни одного вхождения. Реально дублирующая логика в CLI была другой:
   `leakage = (slope + 60.0).abs() < 8.0 && r2 > 0.9 && band_rel_db < -40.0`,
   ручной `narrow = fit_bins < 4` и свои пороги цвета. Удалены все пять.
5. **То же задание — «удали дублирующий тип `ToneLike` из CLI».** Типа с таким
   именем в CLI нет и не было; дубликатом был классификатор. Ничего удалять по
   имени не пришлось.
6. **`in_band_peak.0` — это пиковая **мощность**, а не частота** (её документирует
   `measure::band_peak`: «Peak power inside `f_lo..=f_hi`»), тогда как поле на
   `SlopeResult` описано как «Peak bin inside the fit band», что читается как
   частота. Я сначала напечатал это как «bin at 0.0 Hz» (0 Гц — заметно не то) и
   переделал на печать только `.1`, как и было указано в задании. **Это ловушка
   для следующего агента:** `measure.rs` не мой файл, но — либо переименование
   (`peak_power_db_above_mean`), или — лучше — возврат частоты в кортеже.

## 5. Решения для CHANGELOG

1. **`04-A3` закрыт: connectivity-запросы больше не проглатывают отказ DC.**
   `solve_dc(&sch).ok()` заменён на `solve_dc_for_query`, который возвращает и
   отчёт, и причину. Любой из `--nets/--inspect/--net/--part/--find` на деке,
   которую солвер отвергает, печатает **ту же строку `DC solve failed: …`, что и
   полный путь**, называет сеть, добавляет `dc_error` в JSON и выходит с 1.
   Структурный ответ (пины/сети) сохраняется — отказ DC его не отменяет.
   *Причина молчания:* ровно те деки, которые 04-01 стал отвергать с именем
   узла, запросы продолжали описывать как «напряжений нет», exit 0.
2. **`03-A9/A10/A15` закрыты: вход больше не проходит мимо своего формата.**
   Корень KiCAD читается из содержимого (с пропуском BOM) — документ под чужим
   именем отвергается с названием корня и подсказкой, а не с жалобой на синтаксис
   SPICE; legacy-лист Eeschema ≤ 5 получает инструкцию по конвертации; пустой
   файл — `file is empty`, exit 1, включая `/dev/null` и вход `parity`.
3. **`--netlist-out` = дека (02:Q-06).** Дек из 12 строк с 8 директивами
   переживает round-trip без потерь, включая `.subckt`, `.meas` и комментарии.
   Для KiCAD/`.skproj`, за которыми деки нет, остаётся компонентная форма.
4. **`TransientResult::warnings` доехали до пользователя.** Модельный предел
   (`TR` в насыщении) печатается на stderr **всегда** — до траектории, которой он
   касается, и независимо от `--headless`. Exit остаётся 0: 01:D-03 выбрал
   «сообщить, а не отвергнуть», и CLI это решение не переопределяет.
5. **`--meas-json` пишется всегда (04-D1/A).** Экспорт поднят выше `exit(1)`,
   документ собирает `results::MeasReport`, ключи `measurements/failed/error/psd`,
   `value` — число только при `ok: true`, иначе `results::NO_RESPONSE`. Exit-код 1
   при провале сохранён.
6. **`--psd` больше не выдаёт цвет за измерение (04-D5/B).** Классифицирует
   `spectral_slope_checked`; при `ToneLike` — `character = "tone-in-band"` и печать
   того, на сколько дБ пик полосы выше её среднего, без слов «white/pink/red».
   Пороги цвета сохранены только для чистого фита; `PoorFit` больше не
   превращается в «pink». Попутно закрыт задокументированный D-27
   (`red/brown` при R² = 0.98).
7. **Новые ключи JSON (обратная совместимость — только добавления):**
   `--inspect`: `dc_error` (string|null); parity: `footprint_mismatch`,
   `footprint_unassigned`, `duplicate_board_reference`, `unnamed_footprints`;
   `--meas-json`: `failed`, `error`; строка `--psd`: `warning`,
   `in_band_peak_db_above_mean`, новое значение `character = "tone-in-band"`
   (и `"poor-fit"`).
8. **Найденная ловушка для других зон:** `measure::band_peak().0` — мощность, а
   не частота, вопреки читающемуся описанию `SlopeResult::in_band_peak`.

## 6. Что осталось за WB-08 / WB-11

* **WB-08.** Структурный маркер `V=?` / `"voltage": null` остаётся — это
  сознательно (структура верна, решать нельзя), но читатель stdout без stderr
  для `--nets/--net/--part` машинно отличить «не решили» от «у сети нет DC-пути»
  не может: у этих трёх флагов нет JSON-формы. `--inspect` и
  `--connectivity-out` её получили (`dc_error`); для остальных нужен новый флаг
  вида `--json` у запросов — это уже за пределами 04-A3.
* **WB-08.** `pin_issues` / `schematic_pin_issues` (`floating_pins`,
  `no_connect_pins`) по-прежнему считаются без DC — они структурные, но на деке
  с провалом DC читатель может решить, что плавающий пин и есть причина.
* **WB-11.** Сниффится только `kicad_sch` / `kicad_pcb`. `.kicad_mod`,
  `.kicad_pro` и `.kicad_sym` по-прежнему уходят в SPICE-парсер с той же жалобой —
  вне `03-A9` (там про схемы), но закрыть дёшево, если решим.
* **WB-11.** Legacy опознаётся по заголовку `EESchema Schematic File Version`;
  файл с повреждённым заголовком получит прежнее `expected one kicad_sch root`.
* **WB-11.** `pcb.rs` держит собственную копию проверки корня (`pcb.rs:487`) и
  не знает про legacy — не мой файл, плата в legacy-формате невозможна.
* **Опция сознательно не добавлена.** Ни `--kicad` (принудительный импорт), ни
  `--allow-empty`: бэклог их не требовал, каждая — это новая поверхность
  комбинаций с двумя форматами входа. Отказ с называнием корня решает ту же
  задачу одним сообщением.
* **Документация (не моя зона) поехала:** `docs/audit/04-cli-ui-measure.md:120`
  описывает старую политику цветов как текущую (там же `:126` — «детектора
  дискретных линий нет», он теперь есть), `docs/PROJECT_STATE.md:143` и
  `docs/audit/06-docs-truth.md:124` описывают D-27 как открытый пробел, `README` и
  `PROJECT_STATE:9` (D-13) ничего не говорят про то, что `.sch` с legacy-листом
  теперь получает инструкцию по конвертации.

---

## 7. Регрессы: красные до, зелёные после

`cargo test -p schemkit-cli --test wave_b_cli` на файлах «до» (тесты новые,
исходники откачены) — **4 passed, 16 failed**; на файлах «после» — **20 passed**.
Полный файл `red-before.txt` снят одним и тем же деревом; отличаются только два
исходника.

```
running 20 tests
test a_legacy_eeschema_sheet_says_how_to_convert ... FAILED
test a_kicad_board_under_a_wrong_name_points_at_the_parity_command ... FAILED
test a_deck_with_no_components_says_so_instead_of_reporting_an_empty_circuit ... FAILED
test a_kicad_schematic_under_a_junk_name_is_named_instead_of_parsed_as_spice ... FAILED
test a_spice_deck_is_still_read_as_spice ... ok
test a_transient_model_limit_is_printed_with_the_trajectory_it_belongs_to ... FAILED
test a_modern_sheet_under_a_dot_sch_name_still_imports ... ok
test an_empty_sheet_is_refused_by_the_parity_command_too ... FAILED
test a_connectivity_query_names_the_net_it_could_not_solve ... FAILED
test parity_is_still_clean_when_the_two_sides_place_the_same_packages ... FAILED
test netlist_out_of_a_sheet_has_no_deck_and_says_so_by_writing_components ... ok
test an_empty_file_is_an_error_and_not_an_empty_circuit ... FAILED
test netlist_out_writes_the_deck_and_not_a_flat_component_list ... FAILED
test the_inspect_document_carries_the_reason_beside_the_missing_voltages ... FAILED
test parity_names_a_package_the_board_places_differently ... FAILED
test a_query_on_a_solvable_deck_still_succeeds ... ok
test the_measurement_document_carries_a_failure_of_the_whole_set ... FAILED
test the_measurement_document_is_written_even_when_the_run_failed ... FAILED
test the_step_response_that_used_to_be_called_red_brown_is_not_any_more ... FAILED
test a_tone_in_the_fit_band_is_named_by_its_peak_and_not_by_a_colour ... FAILED

test result: FAILED. 4 passed; 16 failed; 0 ignored; 0 measured; 0 filtered out
```

Четыре зелёных на «до» — не пропущенные тесты, а **guard'ы второй стороны**:
обычный `.cir` остаёся деком, `.sch` с документом KiCAD 6+ импортируется,
`--netlist-out` схемы не падает, запрос на решаемой деке даёт exit 0 и
напряжения. Если бы любой из них стал красным, фикс был бы «кричать всегда».

Выдержки из «до», которые стоит держать перед глазами (это и есть исходные
дефекты, а не падения тестовой обвязки):

```
---- a_legacy_eeschema_sheet_says_how_to_convert ----
--inspect must recognise the format:
  "KiCAD import error: expected one kicad_sch root\n"

---- a_kicad_schematic_under_a_junk_name_is_named_instead_of_parsed_as_spice ----
design.kicad_sch.bak --inspect must say what to do:
  "parse error: unknown component '(' in '(kicad_sch (version 20230121) …)' …"

---- a_deck_with_no_components_says_so_instead_of_reporting_an_empty_circuit ----
assertion `left != right` failed: --inspect must not exit 0
  left: 0

---- a_transient_model_limit_is_printed_with_the_trajectory_it_belongs_to ----
the limit must name the device: ""            <- stderr был пуст

---- the_measurement_document_is_written_even_when_the_run_failed ----
…/schemkit-cli-wb07-meas-json/m.json must exist: No such file or directory

---- a_tone_in_the_fit_band_is_named_by_its_peak_and_not_by_a_colour ----
a band one tone owns has no noise colour, but it read 'white':
  slope = -0.35 dB/decade (R^2 = 0.000) -> between white and pink

---- the_step_response_that_used_to_be_called_red_brown_is_not_any_more ----
a −68 dB/decade fit is not a statement about the signal:
  slope = -62.09 dB/decade (R^2 = 0.995) -> red/brown
```

Четыре новых unit-теста в `main.rs` (контракт документа, `read_input`,
`kicad_root`/`misnamed_kicad`, legacy) на файлах «до» не компилируются — они
зовут функции, которых там нет; это и есть их красное состояние.

### Мутации, которые роняют тесты (проверено логикой, а не только кодом)

| мутация | что падает |
|---|---|
| вернуть `solve_dc(&sch).ok()` | `a_connectivity_query_names_the_net_it_could_not_solve`, `the_inspect_document_carries_the_reason_beside_the_missing_voltages` |
| убрать печать `tr.warnings` | `a_transient_model_limit_is_printed_with_the_trajectory_it_belongs_to` |
| вернуть экспорт `--meas-json` ниже `exit(1)` | оба теста `--meas-json` (`file must exist`) |
| вернуть `spectral_slope` + ручные пороги | `a_tone_in_the_fit_band_…`, `the_step_response_…red_brown…` |
| вернуть `pcb::parity` вместо `parity_with_footprints` | `parity_names_a_package_the_board_places_differently` (`PARITY OK`) |
| переименовать ключ `footprint_mismatch` / `dc_error` / `error` | соответствующий JSON-тест |
| вернуть `value = 0.0` при `ok: false` | `the_measurement_document_is_written_even_when_the_run_failed`, `…keeps_the_contract_it_promises` |

## 8. Итог

`cargo test -p schemkit-cli` → `15 passed` (unit) + `20 passed`
(`tests/wave_b_cli.rs`), 0 failed.
`cargo test -p schemkit-core` → `390 passed`, 0 failed (база не сдвинулась).
`cargo clippy -p schemkit-cli --all-targets` → 0 `^error`, 4 warning'а, все
бывшие.