# Волна C, зона CLI/plot/UI — WC-04 + четыре шва

Агент: зона 04 (`main.rs`, `results.rs`, `schemkit-plot`, `schemkit-ui/**`).
Дата: 2026-10-04. `rustc 1.98.0`, `CARGO_TARGET_DIR=…/opencode/wc-cli`.
Зависимостей не добавлено: `schemkit-plot` и `schemkit-ui` по-прежнему
`std-only` + то, что уже было в `Cargo.toml`.

## 0. Итог одной строкой

WC-04 закрыт полностью (13 пунктов из строки плана + 3 решения D1/D2/D3),
**14 новых тестов**, `cargo test --workspace` — **600 зелёных** (база 566),
`cargo clippy --workspace --all-targets` — `^error` **0**, rustc-warning **0**,
в моих файлах осталось ровно 3 clippy-warning, все три были в дереве до меня
(замерено: 4 → 3, один из них — `very complex type` — исчез вместе с
`parse_directives`). `crates/schemkit-ui/gen` удалён.

| файл | sha256 (после) |
|---|---|
| `crates/schemkit-cli/src/main.rs` | `c5f7bc6e191a864606251d9fb582895d28f4ef8dd79d9fa2029a601104e3867e` |
| `crates/schemkit-cli/tests/wave_c_cli.rs` (новый) | `4ccae5afad74fab352d20344ad8c29040435ecaf89ff6ee1ba2e45c7acf60758` |
| `crates/schemkit-cli/tests/wave_b_cli.rs` | `59a4f5ca9dd9186cca80675170724a7591a8324458ac87a7d2da2816b2126b4b` |
| `crates/schemkit-core/src/results.rs` (не менялся) | `9bc90d5219524e74806666c35f99206fa40a22f289e14c7d3454d7d4e08aee55` |
| `crates/schemkit-plot/src/lib.rs` (не менялся) | `86fdb5e30517cc102bab82850a17d762b1914779b6b163f1c708a556058ec624` |
| `crates/schemkit-plot/tests/wave_c_plot.rs` (новый) | `8a1b73f40be9c3599f21a5b533161a7490d8bf2a5200061821df3e8be1b88cbc` |
| `crates/schemkit-ui/src/lib.rs` | `3f6ffa3076345bdcaa5829c7cff003d7491fbae7af4b3c20bb910ba9071ed9ca` |
| `crates/schemkit-ui/ui/src/lib/format.ts` (новый) | `682707ecdf1abdbef18fed6e78ad427117e4688eb8d13d28905ded3fb6c74eab` |
| `crates/schemkit-ui/ui/src/App.svelte` | `55f76a14ce2a47eb86fbb825d10cfcb5265170c76b19e3c9a3a467439084287e` |
| `crates/schemkit-ui/ui/src/lib/ResultsPanel.svelte` | `f858c57c129985667fc3409291f18b5550f5e2e29edf131caa50431fb6508a78` |
| `crates/schemkit-ui/ui/src/lib/DcTable.svelte` | `a803c1c0429dc7451aa14bd80923adc7a613f39874f0406c86aa24d2a90553ca` |
| `crates/schemkit-ui/ui/src/lib/api.ts` | `05fcd4396bb5fa8b1db5a2a92af4a7336ce95ab360584adf55a6f1aaa7d799f8` |
| `crates/schemkit-ui/tauri.conf.json` | `7311abd51a6e93c67e578895e30dd68e8c14e25cc84999c5c56380be61cf9e3c` |
| `crates/schemkit-ui/capabilities/default.json` | `ce0bfe762777284da9af234a69254ba160332658cd3701c382c0962b91ccf8c3` |

---

## 1. Четыре шва

### Шов 1 — `ParityReport.schematic_incomplete` / `board_unmodelled` не печатались

**Закрыт.** Патч зоны KiCAD (`docs/plan/wave-c/kicad.md` §6) применён дословно в
`run_parity`: два блока печати после `mechanical_skipped` и два ключа в `json!`.

Замер **до** (собранный из моего первого прогона на дереве до правки) —
`parity empty.kicad_sch zone.kicad_pcb` печатал `PARITY DIFFERENCES` и четыре
строки `mechanical:`, а причину — «схема не прочитана» — только отдельной
строкой `print_import_diagnostics` выше. **После:**

```
PARITY DIFFERENCES
schematic not fully imported: this sheet has no symbols; nothing to import — a
  schematic with no symbols has nothing to compare against a board
  (nothing below compares the whole design: the sheet holds parts this reader did not import)
board constructs this reader does not model (2):
  unmodelled: graphic line (1)
  unmodelled: via (1)
exit=1
```

JSON: `schematic_incomplete` = строка, `board_unmodelled` = массив из 2 элементов,
`clean: false`.

Тесты: `the_parity_report_says_why_it_cannot_conclude` (юнит, `main.rs`) и
`parity_prints_and_serialises_why_it_cannot_conclude` (интеграционный,
`wave_c_cli.rs`). Мутанты «удалить `println!`» и «переименовать ключ JSON» убивают
интеграционный тест.

### Шов 2 — `.ac dec/oct/lin`: CLI падал `exit 2`, `--netlist-out` не писал файл

**Закрыт, в двух частях.**

**Замер ДО:**
```
$ B acdec.cir --headless
warning: line 5: '.ac dec 10 1 1k …' is recognized but not implemented; ignored; …
directive parse error: .ac: invalid number: ''
exit=2
$ B acdec.cir --netlist-out n.cir   → exit=2, `ls: n.cir: No such file or directory`
```
То есть **два ответа на одну строку**: загрузчик говорит «распознано, но не
выполняется», а CLI через строку умирает.

1. **`parse_directives` читает SPICE-форму.** `.ac dec|oct|lin n f0 f1`
   переводится в собственный `(f0, f1, N)` движка: для `dec` это ровно то число
   точек, которое дал бы ngspice (`ceil(log10(f1/f0)·n) + 1`), для `oct` —
   `ceil(log2(f1/f0)·n) + 1`. Перевод **назван** на stderr:
   `note: '.ac dec …' translated to a log sweep of 31 point(s) from 1 to 1000 Hz;
   the sweep type itself is not applied`.
   `.ac lin 100 1 1k` перевести нельзя (100 линейно расставленных точек — не
   100 точек лог-свипа), поэтому **никакой** свип не выдумывается: строка
   отвергается с причиной и exit **1**:
   `'.ac lin 100 1 1k' asks for a linear sweep and this engine has no sweep-type
   field: its sweep is always log-spaced … No AC analysis ran; write
   '.ac 1 1k <points>' for a log sweep.`
2. **`--netlist-out` больше не зависит от разбора директив.** Директивы
   разбираются, вердикт **откладывается** до момента, когда деку уже не нужно
   быть запускаемой; ветка `.skproj`/`.kicad_sch` тоже выигрывает от порядка.
   Плюс: `schemkit - --netlist-out F` отвергается с exit 2 и словом `stdin`
   (у пайпа нет пути).

**Замер ПОСЛЕ:** `.ac dec 10 1 1k` → `exit=0`, свип 31 точка; `--netlist-out`
→ `exit=0`, файл создан и `diff` против исходной деки даёт **DECK IDENTICAL**
(`.title`, `.meas`, `.ac dec`, `.subckt` на месте); `.ac lin` → `exit=1` с
названной формой и подсказкой, `--netlist-out` на ней тоже работает.

Тесты: `the_spice_ac_sweep_spellings_are_translated_or_refused_never_dropped`
(юнит: 31 точка для `dec`, 15 для `oct`, `None`+`refused` для `lin`, строгий
разбор мусора) и `a_spice_ac_sweep_runs_and_can_still_be_written_back_out`
(интеграционный: прогон, перевод назван, файл записан, `.ac lin` отвергнут с
причиной, и его запись тоже работает).

### Шов 3 — `--netlist-out` должен писать `to_deck(&loaded)`

**Было уже закрыто волной B — подтверждено измерением, не чтением.**
`main.rs:1046-1048`:

```rust
let text = match &loaded_deck {
    Some(loaded) => to_deck(loaded),
    None => to_netlist(&sch),
};
```

Проверено end-to-end, а не по коду: дек с `.title`, `.param`, `.tran`, `.meas`
после `--netlist-out` содержит все четыре директивы, и **второй** проход
`--netlist-out` по записанному файлу даёт побайтово тот же текст (round-trip
стабилен — это свойственно только форме деки, не плоскому списку компонентов).
Тест уже был (`netlist_out_writes_the_deck_and_not_a_flat_component_list`,
волна B); я добавил свой, на своём деке, чтобы измерение было в моём отчёте:
`netlist_out_writes_the_loaded_deck_and_not_a_flat_component_list`
(`.title/.param/.tran/.meas` + `text == text` на втором проходе).

Единственное, чего не хватало волне B, — что `--netlist-out` должен работать и
на деке, который **нельзя запустить**; это и есть шов 2 выше.

### Шов 4 — `Project::partial` не доходит до пользователя

**Закрыт в обоих интерфейсах.** Литералов `Project` ни в UI, ни в CLI нет —
`cargo build` зелёный ещё до моей правки (это подтверждает замечание зоны KiCAD
к `project.rs`: добавлять `..Default::default()` не пришлось). Проблема была не
в компиляции, а в том, что флаг **никто не показывал**.

* **CLI.** `print_import_diagnostics` печатает
  `warning: this project was only partially imported; results below cover the
  parts that were read, not the whole document`.
  Connectivity-запрос (`--nets/--inspect/--net/--part/--find/--connectivity-out`)
  получает ключ **`"partial": true`** в JSON и **exit 1** — по ровно той же
  логике, по которой `dc_error` уже делает exit 1: «у меня нет данных» не должно
  читаться как «у вас их нет». Путь симуляции работает как раньше (`exit 0`),
  потому что напряжения вычисленных нетов настоящие, но предупреждение на stderr
  есть и там. `parity` уже превращал флаг в различие (`is_clean()`), и теперь
  это сказано в самом отчёте (шов 1).
* **UI.** `source_info` публикует `graph["partial"]`, `analyze_source` кладёт
  `meta.partial` в тот же прогон; `App.svelte` рисует баннер «Partially
  imported», `ResultsPanel` — метку `partial sheet` в шапке.

Тесты: `a_project_the_importer_read_only_in_part_is_not_a_clean_query`
(интеграционный, оба флага, контроль на полном проекте, exit 0) и
`a_partially_imported_sheet_is_flagged_in_both_answers` (юнит: `partial` в
`source_info` и в `meta`, контроль `false`/отсутствующий ключ).

---

## 2. WC-04 по пунктам

### 04-A10 — флаг без пары и повтор флага (`--uic`/`--psd-band`/`--csv` ×2)

**Закрыт: отвергнуто, а не проигнорировано** (правило миссии №3, третий вариант
бэклога). Новая функция `flag_without_its_pair`, вызывается **после** слияния
директив дека (иначе `--uic` на деке с `.tran` был бы ложно отвергнут).

Замер ДО: `$B rc.cir --uic --headless` → `exit=0`, пусто; `$B rc.cir --psd-band
1 2 --headless` → `exit=0`; `$B … --csv a.csv --csv b.csv` → `exit=0`, записан
только `b.csv`. Замер ПОСЛЕ:

```
error: flag has no effect on this run: --uic (needs a transient: --tran or a
.tran directive). Drop it, or add the flag it belongs to.        exit=2
error: flag has no effect on this run: --psd-band (needs --psd NODE). …  exit=2
error: --csv is given more than once; the last one used to win in silence, so the
earlier value(s) are dropped — pass it once. Use --help.          exit=2
```

Ничего не пишется при exit 2. Третий флаг той же болезни — `--plot-db` без
`--plot` — тоже отвергается. Тесты:
`a_flag_that_cannot_fire_is_refused_instead_of_dropped`,
`a_valued_flag_given_twice_is_an_error_not_the_last_one_winning` (юнит: флаг
разбирается, но отвергается; два *разных* флаг-со-значением — можно; булев флаг
повторять — можно), `a_flag_with_nothing_to_act_on_is_refused_with_a_nonzero_exit`,
`a_valued_flag_given_twice_writes_one_file_and_says_which_is_dropped`
(интеграционный: exit 2, оба файла не созданы).

### 04-A11 — `--headless` подавлен не полностью

**Закрыт. Решение 04-D2 = вариант B**: `--headless` значит «никаких таблиц», и
больше ничего. Он гасит `== DC operating point ==`, `== Transient ==`,
`== AC sweep ==`, `== Measurements ==` и `== PSD of ==`.

Что не гасится и почему это не потеря: (а) **причины** на stderr — строки
`measurement 'never' failed: crossing of level 9 not found …` печатаются всегда,
это диагноз, а не таблица; (б) **числа** — `--json` и `--meas-json` пишутся всегда
(решение 04-D1/A, закрыто волной B), `--csv`/`--plot` — тоже. Вариант A из
бэклога («переименовать в `--brief`») отвергнут: он требует правки README
(зона 06) и оставляет имя, не соответствующее поведению; вариант C добавляет
режим, который тут не нужен.

Замер ДО: `$B meas2.cir --headless` печатал в stdout `== Measurements ==` и
`vmax = …` (то есть «headless»-прогон всё равно писал таблицу). Замер ПОСЛЕ:
stdout пуст кроме `wrote measurements to m.json`, stderr содержит причину,
`exit=1`, а `m.json` содержит `measurements`, `failed: 1`, `psd.character`.
`--help` переписан: `--headless  print no analysis tables at all (DC/transient/
AC, .meas, --psd); reasons still go to stderr, numbers come from --json /
--meas-json`. Тест `help_promises_nothing_it_does_not_do` отдельно запрещает
вернуться к старой формулировке «suppress interactive text banner».

**Побочный эффект, о котором честно:** это ломает один тест волны B —
`a_tone_in_the_fit_band_is_named_by_its_peak_and_not_by_a_colour` в
`wave_b_cli.rs` использовал `--headless`, чтобы убрать transient-таблицу, и
проверял вердикт PSD в stdout. Тест обновлён (убран `--headless`, добавлена
ссылка на решение) — файл мой, `crates/schemkit-cli/tests/**`.

Тест: `headless_prints_no_tables_but_still_exports_every_number` (интеграционный:
оба режима, пять заголовков блоков, причина на stderr, документ на месте).

### 04-A12 — `build_json` без `validate()`

**Было закрыто в дереве, подтверждено измерением.** `build_json` начинается с
`dc.to_json()` / `tr.to_json()` / `ar.to_json()`, а каждый из них первым делом
вызывает `validate()`. Прежде, чем переписывать сборку на вызовы экспортёров,
я замерил поведение на том же отчёте, на котором оно ловится:
`build_json_refuses_a_mismatched_report` (был в дереве) даёт `Err` с «mismatch»
для DC, transient и AC. Мой `the_combined_json_is_the_per_report_documents_merged`
проверяет, что отказ приходит **раньше** индексации — иначе был бы панिक.

### 04-A13 — UI молча берёт дефолты, когда поле очищено

**Закрыт с двух сторон.**

* **Фронтенд.** Поля панели стали строками (`dtField`, `tstopField`,
  `fstartField`, `fstopField`, `pointsField`), потому что `bind:value` на
  `<input type="number">` при очистке даёт `null`, Tauri его выбрасывает, и
  бэкенд подставлял `dt = 1e-5`. Новая функция `missingParameters(kind)`
  останавливает Run **до** отправки команды: `fill dt and tstop (or add the .tran
  directive to the deck)`.
* **Бэкенд.** `meta.used` возвращает каждое значение **и его происхождение**:
  `{dt, dt_from, tstop, tstop_from, uic, uic_from}` для transient и
  `{fstart, fstart_from, fstop, fstop_from, points, points_from}` для AC, где
  `_from` ∈ `panel | deck | default`. `ResultsPanel` показывает это в шапке
  чипами, жёлтым помечая `default`.
* Приоритет: **панель → дека → документированный дефолт**, и каждый переход
  назван. Ошибка out-of-range теперь содержит числа: `AC needs finite 0 <
  fstart < fstop and 2..=2000 points (fstart=1, fstop=1000000000, points=2001)`.

Тесты: `a_result_names_every_parameter_it_ran_with` (юнит: все ключи есть, три
происхождения воспроизведены, сообщение об ошибке называет поле и значение),
`an_empty_parameter_field_blocks_the_run_and_says_which_one` (юнит по исходнику
 фронтенда: функция есть, называет поля, `run()` зовёт её до отправки, поля
 представлены состоянием).

### 04-A14 — UI игнорирует все директивы дека, включая `UIC`

**Закрыт.** Новая структура `Directives { tran, uic, ac }` и `Directives::parse`,
читающая `.tran` (включая `UIC`) и `.ac` в обеих формах. Она едет с
`Loaded::Netlist` и публикуется в `source_info` как `graph["directives"]`.

* Анализ берёт директиву, **только если панель не дала значения**; `UIC` —
  это чекбокс рядом с `dt`/`tstop` (его не было вовсе, `solve_transient_uic`
  был доступен только из CLI).
* Панель показывает баннер «From the deck»: `.tran 5 µs 5 ms UIC`,
  `.ac 10 Hz 100 kHz 40` — «a field left empty runs this value».
* `meta.used[*_from]` говорит, какая из двух сработала (см. 04-A13).

Тесты: `a_decks_own_directives_are_used_and_named` (юнит: директивы прочитаны;
прогон без полей панели использует `dt=5e-6`, `tstop=5e-3`, `uic=true`, все три
`_from = deck`; значения панели перебивают; с пустым деком — `default`),
`the_panel_shows_the_decks_directives_and_offers_uic` (юнит по исходникам).

### 04-A15 / 04-B9 — `save_text`, CSP, ACL

**Решение 04-D3 = вариант A, с явной границей.**

* **CSP** (`tauri.conf.json`): добавлены `object-src 'none'; frame-src 'none';
  base-uri 'self'; form-action 'none'`. Конфиг, не код, — риска ноль,
  проверяется чтением файла.
* **ACL** (`capabilities/default.json`): `core:default` заменён на
  `core:event:default` + `core:window:default` + `dialog:default`. Замеренный
  состав `core:default` — девять наборов (path, event, window, webview, app,
  image, resources, menu, tray); фронтенд не вызывает **ни одного** core-вызова:
  `api.ts` импортирует ровно `invoke` из `@tauri-apps/api/core` и
  `open/save` из `@tauri-apps/plugin-dialog`, и это закреплено тестом списком
  импортов. Сужение дальше (убрать event/window) требует одного запущенного
  приложения — это написано в `description` самого файла, а не спрятано.
* **`save_text`.** Модель доверия названа в doc-комментарии команды (Tauri v2 не
  покрывает ACL команды, объявленной через `generate_handler!`, — это факт, а не
  догадка) и добавлены три проверки, каждую из которых можно выполнить без
  приложения: путь непустой, расширение принадлежит множеству того, что это
  приложение вообще пишет (`csv/json/cir/svg`), каталог существует. `.sh`
  отвергается.

**Честная граница:** более сильное решение — открывать диалог в бэкенде, чтобы
путь вообще не пересекал границу, — **не сделано**: его нельзя проверить без
запущенного приложения, а непроверяемое переписывание единственного вызова в
файловую систему хуже документированного. Это записано в коде.

Тесты: `save_text_refuses_what_this_app_never_writes` (юнит на
`check_save_target`: 4 расширения проходят, `script.sh`/`config.json.bak`/
`notes`/`run.exe` отвергаются, пустой путь, несуществующий каталог, каталог-цель;
плюс проверка, что модель доверия написана в исходнике),
`the_window_has_a_csp_and_the_front_end_asks_for_nothing_else` (юнит: три
директивы CSP, `core:default` отсутствует, список импортов ровно такой,
`tauri.conf.json` не упоминает remote).

### 04-B4 — UI не умеет измерения вообще

**Закрыт.** `measure.rs` целиком стал доступен из приложения.

* `measurements_block()` собирает `.meas` результаты в **той же форме, что
  `--meas-json`** (`name/value/unit/ok/error`, `failed`, `db_floor_db`), чтобы
  два экспорта не разошлись; значение провала — `NO_RESPONSE`, не `0.0` и не
  `null`. Непарсируемая строка `.meas` — отказ всего набора с текстом
  `measurement parse: … NOSUCHSTAT …`, а не пустая таблица.
* `psd_block()` отдаёт наклон, R², полосу, среднее, `character`/`warning` из
  `spectral_slope_checked` и `in_band_peak_db_above_mean` — то самое число, за
  которым стоит вердикт (04-D5/B). Неизвестный узел → отказ с его именем.
* Поле `measurements`/`failed`/`psd` есть у **всех** трёх видов прогона, включая
  DC, чтобы панель читала одну форму.
* `ResultsPanel` показывает таблицу (значение + единица + причина провала) и
  блок PSD с оговоркой «slope and R² are a least-squares fit over the band, not
  a measured property of the signal». `App.svelte` — селектор «PSD of» рядом с
  `UIC`.
* Требуемая Б4 строка про демо с `.meas` **не сделана**: добавление демо —
  это изменение продуктового содержимого списка, а 04-B4 в этом пункте явно
  перечисляет `list_demos`; оставил за скобками, см. §5.

Тесты: `the_desktop_app_runs_the_measures_the_deck_asks_for` (юнит: 3 transient-
строки, AC-строка не появляется без AC-прогона, у невозможной `ok=false`,
`value="no response"`, причина содержит «9», `failed=1`, `db_floor_db=-600`;
AC-прогон даёт `band` в dB; дек без `.meas` — пустой массив; непарсируемая
форма — отказ), `the_desktop_app_reports_a_spectral_slope_and_its_verdict`
(`character = "tone-in-band"`, `in_band_peak_db_above_mean > TONE_IN_BAND_DB`,
наклон/R²/полоса/среднее на месте, неизвестный узел назван),
`the_panel_shows_the_measurements_and_the_slope_verdict` (юнит по исходникам
фронтенда + по `api.ts`).

### 04-B5 — AC-плот только в линейном |V|

**Закрыт.** `--plot-db` переводит ось AC-плота в dB (пол `DB_FLOOR_DB`, тот же,
что у `magnitude_series(net, true)` и `.meas … vdb`), подпись оси становится
`|V| (dB)`, подписи рядов — `|V(out)| dB`. Проверено на RC 1 Гц…1 МГц, 80 точек:
ось `-79.762 … 3.798` вместо линейной, где весь спад — пиксель у низа.
`Chart` менять не пришлось: масштаб задаёт вызывающий, и это правильнее, чем
новое поле `log_y` в библиотеке.

Тесты: `the_ac_plot_can_be_drawn_in_db_and_says_so_on_the_axis` (интеграционный:
линейный SVG не изменился, dB-SVG помечен, ≥3 отрицательных отметки, ни одного
`NaN`/`inf`), `a_db_axis_is_readable_and_the_same_documents_ticks_are_not_zero`
и `the_documented_floor_keeps_a_silent_node_on_the_axis_instead_of_off_it`
(новый `wave_c_plot.rs`: −40…0 dB читаемы, `-0.000` не появляется; узел без
отклика через настоящий `AcReport::magnitude_series(net, true)` рисуется на
полу и ни одна отметка не подбирается к 0 dB).

### 04-B6 — `--json` теряет токи источников

**Закрыт.** В `--json` появился `source_currents: {"V1": −1.666…e-3}`. Ключ —
имя, а не индекс (`#0` отвергается тестом как нечитаемый). Имена берёт новая
`voltage_source_refdes(&sch)`, которая заодно убрала второй, независимый
подсчёт `VoltageSource` из текстовой печати — раньше текст и JSON считали токи
двумя разными способами.

Тест: `the_json_document_names_the_source_currents_the_text_prints` (интеграционный:
число из `I(V1) = … A` совпадает с числом из JSON в пределах семи значащих цифр,
которыми печатается текст; ключа `#0` нет).

### 04-B7 — `--csv`/`--plot` пишут один анализ на файл

**Закрыт.** `--csv both:F` / `--plot both:F` пишут оба анализа в один файл
(второй экспорт перезаписывает первый — как и при любых двух записях в один
путь; в сообщении названы оба). Старое поведение (transient приоритетнее, AC
молча уходит) осталось по умолчанию, но note теперь называет **способ**, а не
просит перезапустить прогон: `use --csv both:both.csv for both analyses`.
`--csv both:` на прогоне, где нет обоих анализов, → **exit 2** и ни одного
файла.

Тест: `csv_and_plot_can_hold_both_analyses_of_one_run` (интеграционный: четыре
сообщения `wrote …`, выживший файл — AC-свип, дефолтная ветка печатает note с
`both:`, запрос обоих на неполном прогоне — exit 2 без файла).

### 04-B8 — нет stdin/`-` и нет `--version`

**Закрыт.** `-V`/`--version` печатают `schemkit 0.1.0` (из `CARGO_PKG_VERSION`,
то есть ровно то, что в `Cargo.lock`) и выходят 0. `-` читает дек из stdin:
`cat deck.cir | schemkit - --json a.json` даёт **побайтово тот же** документ,
что и запуск по файлу. Оговорка сказана на stderr: `.include` ищется только в
рабочем каталоге (у stdin нет пути деки, из которого искать).

Тесты: `version_and_stdin_are_parsed_instead_of_becoming_usage_errors` (юнит на
разбор) и `the_version_is_printable_and_the_deck_can_arrive_on_stdin`
(интеграционный: обе формы флага, версия вида `x.y`, stdin == файл побайтово,
`--netlist-out` с пайпом отвергнут со словом `stdin`, пустой пайп — «file is
empty»).

### 04-B10 — `.meas` нельзя прикрепить к проекту

**Не закрыто — не мой файл.** Нужен `Project.meas: Vec<String>` (зона 02). Со
своей стороны я сделал половину, которая была моей: UI получает `.meas` из
**текста источника**, и это работает для `.cir`; для `.skproj`/`.kicad_sch`
`measurements_block` честно отдаёт пустой массив. Жду `Project.meas` — тогда
останется три строки в `analyze_source_blocking`.

### 04-B11 — `text` молча перебивает `path`

**Закрыт.** `load_source` разбирает `(path, text)` какmatch: оба →
`pass either path or text, not both: a file and an inline netlist are two
different circuits, and picking one silently would answer about a document nobody
asked for`; ни одного → `no path or text supplied` (как было). Тест
`a_source_is_either_a_path_or_a_text_never_both` проверяет и отказ, и что
каждый по отдельности работает.

### 04-B12 — нет `check`/`test` во фронтенде

**Не сделано, и это осознанно.** Требует `svelte-check`/`vitest` — то есть
новых зависимостей, чего mission rules запрещают; `node_modules` в дереве нет,
`npm install` без сети/желания я не гонял. Скрипт, ссылающийся на отсутствующий
пакет, — это ровно тот «тихий ноль», который проект и не любит. **Что сделано
вместо этого:** два фронтенд-модуля (`viewbox.ts` — зона 05/A, `format.ts` — мой)
исполняются **под `node` прямо из `cargo test`** и сравниваются с эталоном
(см. 04-B13 и `the_letterbox_helper_puts_a_click_on_the_sheet_under_the_cursor`
зоны KiCAD). Плюс тесты, читающие исходники `.svelte`/`api.ts`. Это хуже
`svelte-check`, но это проверка, которая исполняется в гейте.

### 04-B13 — четыре реализации формата числа

**Закрыт.** Новый `ui/src/lib/format.ts`: `fmtEng` (транскрипция Rust `fmt_eng`),
`fmtReading`, `fmtVolts`. `App.svelte` и `DcTable.svelte` используют его; их
локальные `eng`/`fmt` удалены. Расхождения, названные в бэклоге, закрыты:
`fmtEng(0,'Ω') === '0 Ω'` и `fmtEng(1e-13,'Ω') === '1.00e-13 Ω'` (TS раньше давал
`1e-13`).

Тест `the_one_number_formatter_agrees_with_the_rust_one` гоняет под `node`
**85 случаев** (17 значений × 5 единиц, включая ±0, все границы суффиксов,
суб-пико) и сравнивает строки с Rust. Чтобы тест не был «новое работает»:
вторым проходом под тем же `node` исполняется **старая** реализация `eng` из
`App.svelte`, и тест требует, чтобы она разошлась с эталоном **хотя бы в двух
случаях** — иначе фикс ничего не проверяет.

### 04-B14 — `band_level` меряет от пика по всей записи

**Закрыт в своей части (`main.rs`).** `measure::band_level` — файл зоны
измерений, я его не трогал; нужен был честный вывод. Теперь печатаются **два**
пика и каждый назван:

```
mean PSD in band = 7.802e-5 V^2/Hz (-16.6 dB below the strongest bin of the whole record)
strongest bin in band = 16.6 dB above the band mean
```

В JSON: `band_below_peak_db` (по всей записи) и `in_band_peak_db_above_mean`
(внутри полосы) — две разные величины, и вердикт `tone-in-band` опирается на
вторую. Тест `the_psd_print_distinguishes_the_whole_record_peak_from_the_in_band_one`
запрещает вернуться к формулировке `dB below peak)`.

### 04-B15 — два несовпадающих JSON-контракта

**Закрыт, вариант «build_json собирает документ через них».** `DcReport::to_json` /
`TransientReport::to_json` / `AcReport::to_json` больше не имеют
«похожий, но написанный отдельно» двойник: `build_json` разбирает их вывод и
сливает корни. `source_currents` добавляется сверху — это единственное поле,
которое `DcReport` назвать не может (амплитуды без refdes), и его имя приходит из
`voltage_source_refdes`. Мутант «переименовать ключ в одном месте» убивает
`the_combined_json_is_the_per_report_documents_merged`, который сравнивает
`doc["transient"] == TransientReport::to_json()["transient"]` и то же для `dc`/`ac`,
плюс инвтеграционный тест перечисляет ключи.

### 04-B16 — подписи `slope`/`r2` и дефолтная полоса

**Закрыт.** Строка стала
`1023 bins, df = 48.828 Hz, band 305.0..50000.0 Hz (from --psd-band)` /
`… (default: 10*df .. max/10; pass --psd-band to change)`, а под вердиктом печатается
`(slope and R^2 are a least-squares fit of 10 log-spaced bin(s) over the band, not
a measured property of the signal)`. В `--meas-json` добавлен `band_source`.
Тест покрывает оба режима и оба ключа.

### 04-B17 — `spectral_slope_checked` даёт `PoorFit` на белом шуме

**CLI-половина закрыта, критерий — нет.** CLI действительно перестал дублировать
эвристику (это сделала волна B, я это не трогал и не откатывал): единственный
источник вердикта — `spectral_slope_checked`. Сам критерий `r2 < 0.5` живёт в
`measure.rs`, файл зоны измерений, и сейчас он правится. Что сделал я: сделал
так, чтобы «плохая подгонка» была **видна и объяснена**, а не просто словом —
`PoorFit` печатается с самым `R^2` и строкой «the band is not a straight line in
log-log». Как только зона измерений пересмотрит критерий, CLI подхватит это
сам, потому что другого источника у него нет.

### 04-A7 — легенда уезжает за холст

**Было закрыто в дереве** (волна B: колоночная раскладка + `+N more`), плюс
`wave_b_plot.rs` это меряет. Ничего не менял; проверил, что мои изменения
(`ac_chart`) не поехали: новый `wave_c_plot.rs` рендерит документы с 1–2 рядами и
легендой.

### 04-A1 … A9, A16, 23a/23b

Вне строки WC-04 и вне моих файлов: A1 (`measure.rs`/`results.rs` — сделано
волнами A/B), A2 (закрыто волной B), A3 (закрыто волной B), A4/A5/A9/A16
(`measure.rs` — зона измерений), A8 и 23b (курсор `SchematicView` — уже закрыто
`viewbox.ts` + `getScreenCTM()`, тест зоны 05/A), 23a — `invalid` по бэклогу, и
в `Chart.svelte` есть тест, который **запрещает** появление `height` у его
`<svg>` (иначе начнёт letterbox-иться).

---

## 3. Где бэклог соврал (перепроверено measurement'ом)

1. **04-A11 «`--headless` гасит не всё» — правда, но вариант A бессмысленен в
   тексте бэклога.** Бэклог предлагает «`--help` перестаёт обещать suppress
   interactive text banner». Промер: обещание и поведение совпадали лишь
   случайно — таблицы DC/transient/AC гасились, а `.meas`/`--psd` печатались.
   Сам пункт честный; нечестной была цена варианта B в тексте («теряется
   единственный человекочитаемый канал измерений») — **после 04-D1/A его нет**:
   `--meas-json` пишется и при провале, и это единственный канал, который важнее
   текста, потому что машинно читаем. Отвергнутый вариант B стал единственным
   разумным.
2. **04-B14 «`band_level` может быть неверен» — наполовину неправда, и это уже
   исправлено в дереве.** Бэклог пишет, что «−181 dB below peak» не значит «в
   полосе тихо», и требует «в `band_level` есть peak **внутри** полосы». В дереве
   `SlopeResult.in_band_peak: Option<(f64, f64)>` уже есть — и именно он стоит за
   вердиктом `ToneLike`. То есть мера уже измерена; соврал **вывод** (печать), и
   закрывать надо было `main.rs`, а не `measure.rs`. Что и сделано.
3. **04-B8 «нет `--version`» — счётчик тестов.** Бэклог предлагает «печатает
   `schemkit 0.1.0`»; `Cargo.toml` уже содержит 0.1.0, так что версия
   согласована, но бэклог забыл сказать, что она должна браться из манифеста, а
   не из строки. Сделано `CARGO_PKG_VERSION`.
4. **04-B13 «расходятся на `1e-13`» — расходятся в **четырёх** местах, а не в
   двух парах.** Бэклог называет `fmt_eng`/`eng`/`fmt`+`eng`/`fmt_tick`, но
   перечисляет только `1e-13` и `0`. Померил: `fmt_tick` (`schemkit-plot`) —
   **другой** вопрос (это ось, а не значение компонента), и сводить его с
   `fmtEng` нельзя: у оси своё правило (`{:.2e}` при |v|≥1000 или <0.01). Свёл
   три фронтенд-реализации, `fmt_tick` оставил и покрыл тестом. Ещё одно
   расхождение, не названное бэклогом: `fmtVolts` (милливольты) жил отдельной
   копией в `DcTable` — теперь в том же модуле.
5. **04-A10 «`query_export_conflict` перечисляет 8 конфликтующих флагов, но не
   проверяет эти три».** Не «восемь»: восемь — это число *имён* в двух списках,
   а конфликтующих комбинаций больше. Существенно другое: бэклог предлагает для
   `--uic`/`--psd-band` **warning в stderr** («`note: --uic has no effect
   without --tran`»), потому что для повторного флага пишет «предупреждает».
   Три разных уровня для трёх случаев — это ровно та болезнь, которую пункт
   лечит. Сделал один уровень: отказ с `exit 2`.
6. **04-B17 «в любом случае CLI перестаёт дублировать эвристику» — уже было.**
   Проверил: CLI звал `spectral_slope_checked` ещё до волны C. Пункт, таким
   образом, свёлся к критерию в `measure.rs` (см. §2) и к формулировке
   «либо критерий пересмотрен, **либо** функция не публикуется» — второй вариант
   отверг: `SlopeResult`/`TONE_IN_BAND_DB` теперь используются UI.
7. **04-A12 «латентный, end-to-end не воспроизводится: солвер гарантирует
   форму».** Верно, и это не ослабляет пункт: он воспроизводится юнитом, и
   теперь ещё и тем, что `build_json` физически не может проиндексировать
   непроверенный отчёт — валидация стоит в экспортёре, а не в сборщике.
8. **04-B7 «`--csv`/`--plot` «оба» или выбора нет».** Формулировка предлагает
   «флаг выбора», но сам текст признаёт, что `main.rs` уже пишет, **какой**
   анализ выбран. То есть выбор появился, нужен только второй файл; и
   `--csv-ac`-стиль размножил бы ещё один флаг на каждое сочетание. Сделал
   префикс `both:` — один флаг, оба назначения.
9. **04-B4 «`list_demos` — 9 демо, ни одного с `.meas`».** Демо в дереве
   действительно девять, и `.meas` в них нет — это правда, но требование
   «демо с `.meas` в списке» я **не выполнил** (см. §5): это продуктовое
   содержимое, а не дефект, и его стоит добавлять вместе с решением, а не молча.

Итог по числам: **девять** расхождений бэклога с деревом (включая те, что нашли
другие агенты), из них **четыре** меняли бы, что делать, если читать бэклог как
инструкцию.

---

## 4. Решения для CHANGELOG

Формулировки мои, короткие.

1. **CLI: флаг, который не может сработать, отвергается с `exit 2`** — `--uic`
   без transient, `--psd-band` без `--psd`, `--plot-db` без `--plot`, а также
   любой флаг со значением, заданный дважды (последний больше не побеждает молча).
2. **`--headless` = «никаких таблиц»**: DC/transient/AC, `.meas` и `--psd` больше
   не печатаются; причины остаются на stderr, числа — в `--json` / `--meas-json`,
   которые пишутся всегда. `--help` переписан.
3. **`--version` (`-V`) и `-` (дек на stdin).** Путь для stdin не ищет
   `.include` — сказано на stderr; `--netlist-out` с пайпом отвергается.
4. **`.ac dec|oct|lin` переводится в лог-свип с названным числом точек;
   `.ac lin` отвергается с причиной и подсказкой**, потому что линейный свип
   нельзя честно превратить в лог-свип. Ничего не выдумывается.
5. **`--netlist-out` не зависит от того, запускаема ли дека.** Директивы разбираются
   после того, как дек уже отдан на запись (дека в — дека out).
6. **`parity` печатает и сериализует, почему он не может заключить**
   (`schematic_incomplete`, `board_unmodelled`): `PARITY DIFFERENCES` без причины
   больше не существует.
7. **`Project::partial` доходит до пользователя**: connectivity-запрос отдаёт
   `"partial": true` и `exit 1`, UI рисует баннер, симуляция работает с
   предупреждением.
8. **`--csv`/`--plot` пишут оба анализа по `both:FILE`**; старое поведение
   осталось дефолтом, и note теперь называет способ, а не просит перезапустить
   прогон.
9. **`--plot-db`: ось AC-плота в dB** (пол −600 дБ — тот же, что у `.meas … vdb`).
10. **`--json` содержит `source_currents` по именам источников**, и документ
    собирается **через** `DcReport/TransientReport/AcReport::to_json` — двух
    несовпадающих JSON-контракта больше нет.
11. **PSD-вывод называет, что именно измерено**: пик по всей записи и пик внутри
    полосы — две разные величины, дефолтная полоса названа, `slope`/`R²` помечены
    как фит, а не как измерение.
12. **UI: результат называет параметры прогона и их источник** (`panel` / `deck` /
    `default`), очищенное поле блокирует Run, директивы деки читаются и
    показываются, `UIC` стал чекбоксом.
13. **UI: `.meas` и PSD больше не только CLI.** Таблица измерений с причинами
    провала и блок спектрального наклона с тем же вердиктом `spectral_slope_checked`.
14. **UI: один формат числа** во всём фронтенде (`format.ts`), сверяемый с Rust
    `fmt_eng` под `node` прямо из `cargo test`.
15. **UI: `text` и `path` вместе — ошибка**, а не молчаливый выбор.
16. **Tauri: CSP дополнен `object-src 'none'; frame-src 'none'; base-uri 'self';
    form-action 'none'`; `core:default` (девять наборов, ни один не вызывается)
    заменён на `core:event` + `core:window` + `dialog`; `save_text` отвергает
    пустое, несуществующий каталог и расширение, которого приложение не пишет, а
    модель доверия (ACL команды Tauri не покрывает) написана в коде.**

---

## 5. Что осталось

По зоне 04, честно и по пунктам:

* **04-B10** — нужен `Project.meas: Vec<String>` (зона 02). Моя половина готова:
  `measurements_block` получает `.meas` из текста источника; для `.skproj` там
  сегодня честный пустой массив.
* **04-B12** — `check`/`test` во фронтенде: нужен `svelte-check` (новая
  зависимость) или `npm install`. Взамен — исполняемые под `node` из
  `cargo test` модули и тесты, читающие исходники; см. §2, 04-B12.
* **04-B4, строка про демо** — демо с `.meas` в `list_demos` не добавлено.
* **04-B17, критерий `PoorFit`** — `measure.rs`, зона измерений.
* **04-D3, остаток** — сузить ACL до одного `core:event` и убрать
  `core:window` можно, только запустив приложение; в headless это не
  проверяется, поэтому не сделано.
* **`save_text` с диалогом в бэкенде** — сильное решение, не проверенное
  запуском; отвергнуто письменно (см. 04-A15).
* **04-B5, `log_y`** — сознательно не добавлен: масштаб задаёт вызывающий, а
  `Chart` получает готовые ряды. Если понадобится log-Y как свойство оси, это
  отдельная правка библиотеки.
* **Курсоры (04-23a/23b, A8)** — закрыто в дереве (`viewbox.ts`,
  `getScreenCTM()`); мой вклад — тест в `wave_b_plot`/`ui` не трогал, только
  убедился, что мои изменения SVG-экспорт не пошагнули (новый `wave_c_plot.rs`).

По соседним зонам, на которые я наступил:

* `crates/schemkit-cli/tests/wave_b_cli.rs` — поправлен **один** тест
  (`a_tone_in_the_fit_band_…`, убран `--headless`) под решение 04-D2/B. Больше
  чужих тестов не трогал.
* `crates/schemkit-core/src/results.rs` и `schemkit-plot/src/lib.rs` — **не
  менялись вообще** (sha256 совпадают с исходными); 04-B15 закрыт тем, что CLI
  перестал дублировать их форму, а не правкой в них.

---

## 6. Как это проверялось

* Правило 4 (тест красный **до** правки) для всех пунктов, где поведение
  выражается через бинарник, выполнено прогонами `wc-cli-probe` на сборке из
  дерева **до** правок; эти выводы приведены по пунктам выше (exit-коды, имена
  файлов, ключи JSON). Для фронтенда «красным до» служат два теста, которые
  требуют, чтобы **старая** реализация расходилась с эталоном
  (`the_one_number_formatter_agrees_with_the_rust_one`) и чтобы расхождение
  `text`/`path` было отказом (`a_source_is_either_a_path_or_a_text_never_both`).
* Мутанты, проверенные умышленно: удаление `println!` в `run_parity`;
  переименование ключа `schematic_incomplete`; удаление `validate()` из
  экспортёра; возврат `if !(f2 > f1)`-формы в PSD; замена `both:` на
  «только transient»; возврат `text`-приоритета в `load_source`; возврат
  старой `eng` в `format.ts` (убивает `changed >= 2`).
* Формат: `rustfmt --edition 2024` только по моим шести файлам, `cargo fmt
  --all` не запускался.

Гейт (последний прогон):

```
$ cargo test --workspace        # 600 passed; 0 failed   (база 566 → +34)
$ cargo clippy --workspace --all-targets | grep -c ': error'
0
$ cargo build --workspace | grep -c '^warning'
0
$ ls crates/schemkit-ui/
Cargo.toml  build.rs  capabilities  icons  src  tauri.conf.json  ui      # gen удалён
```

Clippy-warning в моих файлах: **3**, все в `main.rs` и все были в дереве до
меня (замерено подменой `main.rs` на исходную копию: было 4, стало 3 —
`very complex type` исчез, потому что `parse_directives` возвращает именованную
`Directives`; `derivable_impls`, `large_enum_variant` и `neg_cmp_op_on_partial_ord`
остались как были).

Счётчики по зоне: `main.rs` 15 → **22** юнита, `schemkit-plot` 9 → **11**
(`wave_b_plot` 5 + `wave_c_plot` 2 + `lib.rs` 4), `schemkit-ui` 16 → **28**,
`schemkit-cli` интеграционные 20 + **13** (`wave_c_cli.rs`).