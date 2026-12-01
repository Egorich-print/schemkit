# Wave B — зона измерений (`WB-07`, часть `measure.rs` / `results.rs`)

Агент: `crates/schemkit-core/src/measure.rs`, `crates/schemkit-core/src/results.rs`,
тест `crates/schemkit-core/tests/wave_b_measure.rs`.
Дата прохода: 2026-10-04. `rustc/cargo 1.98.1`, edition 2024, std-only, **без новых
зависимостей**. `CARGO_TARGET_DIR=/var/folders/…/T/opencode/wb-measure`.
Зона `main.rs` (флаги `--meas-json`, PSD-вердикт) не трогалась — в конце отчёта
точный контракт, который обязан подключить её агент.

## База и итог

| | тестов | провалов |
|---|---|---|
| до правки (`-p schemkit-core`) | **373** | 0 |
| после (`-p schemkit-core`) | **390** | 0 |

Прибавка — **17** тестов в `crates/schemkit-core/tests/wave_b_measure.rs`.
`wave_a_measure.rs` (3), `wave_a_export.rs` (6), `audit_gaps.rs` (12),
`wave_b_parity.rs` (18), `wave_b_netlist.rs` (17), `wave_b_models.rs` (7),
`polivoks.rs` (5) — зелёные. `cargo clippy -p schemkit-core --all-targets`:
`^error` = **0**; в моих файлах остался один до-этапный варнинг
(`measure.rs:1464 neg_cmp_op_on_partial_ord` в `spectral_slope`, не мой код).
`cargo check -p schemkit-cli` — **проходит**, то есть API `measure`/`results`
обратно совместим с текущим `main.rs`. `rustfmt --edition 2024` прогнан только
по трём своим файлам. `crates/schemkit-ui/gen` не появился.

## Правило 4 — тест падает до правки

Первая волна тестов намеренно написана **только против сегодняшнего API**
(`parse_meas`/`eval_tran`), чтобы красный прогон был честным, а не
«не компилируется». Зафиксировано:

```
running 2 tests
test a_bare_from_is_told_to_use_the_equals_form ... FAILED
test a_window_line_is_not_rejected_as_a_two_signal_line ... FAILED

---- a_bare_from_is_told_to_use_the_equals_form stdout ----
the message must name the window spelling it wants, got:
AVG takes exactly one signal: '.meas tran a AVG V(out) FROM 1m'

---- a_window_line_is_not_rejected_as_a_two_signal_line stdout ----
a windowed AVG is a valid line:
"AVG takes exactly one signal: '.meas tran a AVG V(out) FROM=1m TO=2m'"
```

Обе строки совпадают с доказательством 04-A9/04-B1 бэклога дословно — дефект
воспроизведён, а не пересказан.

Остальные 15 тестов родились вместе с формами (`FIND-AT`, `PARAM`, `ASSERT`,
`INTEGRATE`, `MeasReport`), которых до правки не существовало; их «красность»
зафиксирована отдельным замером поведения (ниже, §«Замер до правки»).

## Замер до правки (тот же обход, что в отчёте зоны 04)

Прогон через `parse_meas` по списку форм (`cargo test` на временном
`tests/tmp_probe.rs`, файл удалён):

```
.meas tran t FIND-AT V(out)=2.5   => Err("unsupported measurement 'FIND-AT' … (supported: MAX MIN AVG RMS PP, WHEN, TRIG/TARG, and AC SLOPE)")
.meas tran t FIND V(out)=2.5      => Err("unsupported measurement 'FIND' …")
.meas tran a INTEGRATE V(out) FROM=1m TO=2m => Err("unsupported measurement 'INTEGRATE' …")
.meas tran p PARAM='2*vmax'       => Err("unsupported measurement 'PARAM='2*VMAX'' in '.meas tran p PARAM='2*vmax'' …")
.meas tran a ASSERT vmax<3 ERROR="overvoltage" => Err("unsupported measurement 'ASSERT' …")
.meas tran w WHEN V(out)=2.5 RISE AT=2m  => Err("duplicate crossing qualifier in '.meas tran w WHEN V(out)=2.5 RISE AT=2m'")
.meas ac x MAX vdb(out) FROM=1k TO=2k   => Err("MAX takes exactly one signal: …")
.meas ac sl SLOPE vdb(out) FROM=1k TO=2k => Err("SLOPE needs 'vdb(out) FROM f1 TO f2': …")
.meas tran p PARAM='2*vmax' FROM=1m TO=2m => Err("unsupported measurement 'PARAM='2*VMAX'' …")
.meas tran a MAX V(out) FROM=1m TO=2m     => Err("MAX takes exactly one signal: …")
```

Что закрыто и чем измеряется после правки (тот же дек
`V1 in 0 PULSE(0 5 0 1u 1u 20m 40m) / R1 in out 1k / C1 out 0 10u`, τ = 10 мс,
`dt = 1 мкс`):

```
toohigh = 0.000000000 s    ok=false  err=Some("crossing of level 99 not found (rising crossing)")
vmax    = 4.323323585 V    ok=true
t50     = 0.006931818 s    ok=true    (FIND-AT V(out)=2.5 RISE; τ·ln2 = 6.9315 мс)
area    = 0.000694635 V*s  ok=true    (INTEGRATE FROM=1m TO=2m; ручной трапецоид = то же)
gain    = 2.161661792 1    ok=true    (PARAM='vmax/2')
safe    = 1.000000000 1    ok=true    (ASSERT vmax<6)
unsafe  = 0.000000000 1    ok=false  err=Some("the node never rose above 1 V")
```

## Что сделано

### 1. Окно `FROM=`/`TO=` (04-A9, 04-B1) — **сделано, не «сообщение об отказе»**

`take_window` снимает `FROM=`/`TO=` с хвоста строки **до** разбора формы, дальше
`window_range` сужает выборку индексов, и весь остальной разбор/расчёт работает с
уже сужённым куском записи. Одна точка расширения, все формы:

* `MAX/MIN/AVG/RMS/PP`, `INTEGRATE`, `WHEN`, `TRIG/TARG`, `FIND-AT` (transient);
* `MAX/MIN vdb|vm|vp` (AC — окно по частоте, гц);
* окно шире записи/уже шага выборки → `ok: false` с именем границы и оси, а не
  статистика по «оставшимся» отсчётам;
* `TO < FROM` → ошибка разбора с обоими числами;
* окно без сигнала (`PARAM`/`ASSERT`) и `SLOPE`'s `FROM=…` → отказ с текстом,
  называющим окно, а не «takes exactly one signal»;
* окно, написанное как у `SLOPE` (`FROM 1m`, без `=`) → «measurement windows are
  written 'FROM=<t> TO=<t>', with an equals sign».

Фактические тексты (замер на деке τ = 10 мс, запись 0…0.04 с, шаг 1 мкс):

```
.meas tran a MAX V(out) FROM=50m TO=60m
  -> "FROM=0.05 is past the end of the record (the time axis runs to 0.04)"
.meas tran a MAX V(out) TO=-1m
  -> "TO=-0.001 is before the start of the record (the time axis starts at 0)"
.meas tran a MAX V(out) FROM=5.0005m TO=5.0006m
  -> "the measurement window 0.0050005..0.0050006 holds no sample of a record spanning the time axis = 0..0.04"
.meas tran a MAX V(out) FROM=2m TO=1m        (parse)
  -> "the measurement window TO=0.001 ends before it starts at FROM=0.002: …"
.meas tran a MAX V(out) FROM 1m               (parse)
  -> "measurement windows are written 'FROM=<t> TO=<t>', with an equals sign: …"
.meas ac x SLOPE vdb(out) FROM=1 TO=2        (parse)
  -> "SLOPE carries its own frequency band: write 'FROM f1 TO f2', not 'FROM=' / 'TO=': …"
.meas tran p PARAM='1' FROM=1m                (parse)
  -> "PARAM has no signal of its own, so a FROM=/TO= window has nothing to restrict: …"
.meas tran t FIND-AT V(out)=9 RISE
  -> "crossing of level 9 not found (rising crossing, inside the measurement window)"
.meas tran p PARAM='2*nothing'
  -> "PARAM expression '2*nothing': unknown name 'nothing'"
.meas tran p PARAM='V(out)*2'
  -> "PARAM expression 'V(out)*2' reads V(), but it computes from measured values, not from samples: measure the signal first (.meas tran vout MAX V(out)) and then use 'vout'"
.meas tran x INTEGRATE vdb(out)              (parse)
  -> "INTEGRATE requires V(out): the area under dB or degrees is not a quantity: …"
.meas tran x FLUX V(out)                      (parse)
  -> "unsupported measurement 'FLUX' in '…' (supported: MAX MIN AVG RMS PP, INTEGRATE, FIND-AT, WHEN, TRIG/TARG, PARAM, ASSERT, and AC SLOPE; every form except PARAM/ASSERT takes an optional FROM=/TO= window)"
```

Приёмка 04-B1 выполнена буквально: среднее по окну [1 мс, 2 мс] совпало с ручным
пересчётом по той же записи (`every_statistic_reads_the_window`, `a_window_line_is_not_rejected_as_a_two_signal_line`).

### 2. `FIND-AT` (04-B2) — сделано

`FIND` и `FIND-AT` в форме `<name> FIND-AT V(out)=<level> [RISE|FALL]` дают момент
пересечения; при провале текст называет уровень и окно
(«crossing of level 9 not found (rising crossing, inside the measurement window)»).
`FIND V(out) AT=2.5` (уровень после `AT=`) отвергается текстом, который объясняет
правильную запись и почему `AT=`-как-время здесь не определено.

### 3. `INTEGRATE` (04-B2) — сделано

Трапецоид по окну, единица `V*s`. Проверено на функции с известным интегралом:
`y = t` на [0, 1] → `0.5` (точно), на окне [0.25, 1] → `0.46875`; окно в один
отсчёт → `ok: false`, «INTEGRATE needs at least two samples in the window».
`INTEGRATE vdb(...)` отвергается: «the area under dB or degrees is not a
quantity». (Побочно найденная и исправленная ошибка: в первой версии ширина
трапецоида считалась как `t[i] + t[i+1]` — тест на точной площади это поймал.)

### 4. `PARAM` (04-B2) — сделано

`.meas <ana> <name> PARAM='<expr>'` (и `PARAM <expr>`) считает по **измерениям,
взятым раньше в деке**; выражения компилируются существующим `expr.rs`
(без новых зависимостей), имена — имена измерений, регистр не важен.
`vmax*2`, `vmax / 2 + 1`, `max(vmax, 3)*10`, `sqrt(...)` — работают.
Провал всегда с причиной:

* неизвестное имя → `unknown name 'nothing'`;
* `V(out)` → «reads V(), but it computes from measured values, not from samples:
  measure the signal first»;
* провалившееся измерение **не** читается как `0.0` — только как `unknown name`.

Выражение читается до конца строки (а не по токенам), поэтому
`PARAM='vmax * 2'` и `ERROR="out of range"` не рвутся пробелом.

### 5. `ASSERT` (04-B2) — сделано

`.meas <ana> <name> ASSERT <expr> [ERROR="message"]`: истина → `ok: true`,
`value = 1.0`, `unit = "1"`; ложь → `ok: false`, `value = 0.0`, `error` = текст
деки (проверено, что приходит **целиком**, включая пробелы) либо
`ASSERT condition 'vmax>1000' is false`, если `ERROR=` нет. Неизвестное имя в
условии — провал, а не «истина».

### 6. `WHEN … AT=` (04-B2, отдельный пункт приёмки) — сделано

`AT=<t>` = ближайшее к `t` пересечение, а не первое (проверено на пиле: пересечения
1/3/5 мс, `AT=3.1m` → 3 мс, `AT=5m` → 5 мс).

### 7. Единый dB-пол (04-A4/04-A5) — **уже было сделано в WA-02, проверено и закреплено тестом**

`measure::DB_FLOOR_DB = -600.0` — единственная константа; `measure.rs` и
`results.rs` не содержат приватных полов (`1e-300`, `1e-30` проверяются
`include_str!`-тестом). Замер: для узла, зажатого идеальным источником в 0 В,
`.meas ac zmin/zmax MIN|MAX vdb(mid)` = −600.000000 dB и
`AcReport::magnitude_series("mid", true)` = −600.0 во всех точках. Набор измерений
при этом не роняется (WA-02).

### 8. `ToneLike` (04-A6 / 04-D5-B) — **критерий переписан на измерение, рублику отдана зоне `main.rs`**

`SlopeWarning::ToneLike` больше не гадает по `r2 < 0.8 && |slope| > 20`: он
ставится по **пику внутри полосы** — `band_peak()` публично возвращает
`(peak_psd, peak_above_band_mean_db)`, порог `TONE_IN_BAND_DB = 12.0`. Замер на
`psd` 8192 отсчётов, полоса 100…1000 Гц: тон 500 Гц + шум → `ToneLike`, пик на
десятки дБ выше среднего; белый шум → не `ToneLike` (пик < 12 дБ над средним).
`SlopeResult` получил поле `in_band_peak`, чтобы вызывающий печатал **число**, а не
слово, выведенное по своему собственному критерию.

### 9. Сериализация `--meas-json` (04-A2) — контракт готов, флаг подключает зона `main.rs`

`results::MeasReport { results, psd, error }.to_json()` — документ пишется и при
провале. Ключи строки те же (`name`, `value`, `unit`, `ok`, `error`), плюс
`failed` (счётчик) и `error` верхнего уровня (причина, оборвавшая весь набор).
`value` — число **только** там, где измерение существует; провал и отсутствие
дают строку-маркер `results::NO_RESPONSE` (`"no response"`), а не `0.0` (которое
читается как измеренный ноль) и не `null` (который читается как значение в
массиве чисел). Поля `error` физически может появиться только при этом.

## Где бэклог соврал (перепроверено measurement'ом)

1. **04-B2 неверно описывает сообщение для `WHEN … AT=`.** Заявлено
   `unsupported crossing qualifier 'AT=2m'`; фактически (замер выше)
   `duplicate crossing qualifier in '.meas tran w WHEN V(out)=2.5 RISE AT=2m'` —
   проверка «уже был квалификатор» срабатывала раньше, чем `parse_edge` видел
   `AT=`. Обе формулировки винили не то. Теперь `AT=` реализован, а сообщение о
   дубликате переименовано («WHEN takes one of RISE or FALL»).
2. **04-A9/04-B1 недооценили класс:** виновата не одна строка `measure.rs:375`,
   а отсутствие понятия окна вообще; окно не понимал ни один путь, включая AC
   (`MAX vdb(out) FROM=1k TO=2k` → то же «takes exactly one signal»). Это же
   покрывает `INTEGRATE … FROM=`, который в бэклоге числился отдельной строкой
   ошибки.
3. **04-B2 перечисляет `FIND` и `FIND-AT` как две отсутствующие формы** — в коде
   это был один общий текст «unsupported measurement 'X' … (supported: MAX MIN
   AVG RMS PP, WHEN, TRIG/TARG, and AC SLOPE)», который **не перечислял** окна и
   потому дал 04-A9 отдельным пунктом. Список поддерживаемого теперь один и
   включает окно (`an_unsupported_form_lists_what_is_supported`).
4. **04-B2: `PARAM='2*vmax'` в старом коде печатался в ошибке как
   `unsupported measurement 'PARAM='2*VMAX''`** — сообщение цитировало
   **верхний регистр** токена, то есть выглядело как текст деки, которого в деке
   нет. Исправлено: цитируется исходный токен.
5. **Единый dB-пол в бэклоге числится открытым (04-A4), а в дереве он уже
   закрыт WA-02** (и `measure.rs`, и `results.rs`, и `ResultsPanel.svelte` берут
   `DB_FLOOR_DB`; тест `the_ui_panel_reads_the_same_floor_instead_of_its_own`
   сверяет и значение, и имя). Пункт закрыт по факту, в моём отчёте — замером,
   а не правкой.
6. **04-A2 «поле `error` физически не может появиться» — верно только про
   `main.rs`;** в `measure.rs`/`results.rs` причина уже доходила до
   `MeasResult.error` (и в текст, и в stderr). Не доделан был только экспорт,
   который живёт в чужом файле.
7. Мелкое: `04-B2` относит `RISE=n`/`TD=` в TRIG/TARG к «либо реализованы, либо
   отдельный текст» — они остались неподдержанными, но с **именованными**
   сообщениями (проверено тестом), то есть критерий приёмки выполнен.

## Решения для CHANGELOG

1. **`FROM=`/`TO=` — окно, а не отказ.** Окно снимается до разбора формы и
   ограничивает выборку для всех форм с сигналом (tran — секунды, ac — герцы);
   окно вне записи/уже шага — провал с именем границы. Объявлено
   `measure::Window { from, to }` и `MeasSpec::window`.
2. **`INTEGRATE` — площадь (V·s), трапецоид по окну.** Не среднее значение:
   среднее остаётся `AVG`. Единица результата — `V*s`; `INTEGRATE vdb/vp`
   отвергается.
3. **`FIND-AT`/`FIND` — момент пересечения уровня** (первое пересечение в окне),
   **`WHEN … AT=` — ближайшее к времени пересечение.** `AT=`-как-уровень не
   поддержан и назван в тексте.
4. **`PARAM`/`ASSERT` считают по измерениям, а не по отсчётам.** Видят только те,
   что уже посчитаны в том же анализе; провалившееся измерение не даёт значения;
   `V()`/`I()` отвергнуты с указанием, что делать вместо них. Единица `PARAM`/
   `ASSERT` — `1` (безразмерное выражение), а не единица случайного сигнала.
5. **`ASSERT` = `ok: false` при лжи**, `error` = `ERROR="…"` деки или
   `ASSERT condition '<expr>' is false`; истинное условие даёт `1.0`.
6. **`--meas-json`: решение 04-D1/A принято на стороне core** — документ
   пишется всегда; у провала `value` = `NO_RESPONSE`, `error` = причина; на
   верхнем уровне `failed` (счётчик) и `error` (причина на уровне набора). Это
   делает скриптовый сценарий «прогнать деку в CI и проверить, что все `.meas`
   прошли» возможным без разбора текста.
7. **`ToneLike` переопределён** по пику внутри полосы (`band_peak`,
   `TONE_IN_BAND_DB = 12.0`) вместо догадки по `r2`; `SlopeResult` получил
   `in_band_peak`. `PoorFit`/`NarrowBand` на прежних местах
   (`fit_bins < 4` → `NarrowBand` первый, как держал `audit_gaps.rs`).
8. Сообщения о неподдерживаемых формах перечисляют окно; «takes exactly one
   signal» больше не достаётся валидной строке с `FROM=`/`TO=`.
9. Публичный API: `Op` больше не `Copy` (появились `String`), у `MeasSpec` новое
   поле `window`. Внешних конструкторов `MeasSpec` в дереве нет; `main.rs`
   компилируется без правок.

## Контракт для агента зоны `main.rs` (что обязано подключить)

### A. `--meas-json` при провале (04-A2, решение 04-D1/A)

Сейчас в `main.rs` экспорт стоит **после** `if analysis_failed { exit(1); }`
(`main.rs:998` → блок `:1003`), поэтому `error` недостижим. Три правки:

1. **Перенести блок `--meas-json` выше `exit(1)`** (или не выходить, а
   запомнить код). Ничего больше для «живого `error`» не нужно.
2. **Заменить инлайновый сборщик строк** (`main.rs:1004-1030`) на вызов ядра:

```rust
use schemkit_core::results::{MeasReport, NO_RESPONSE};

let document = MeasReport {
    results: &results,                 // &[MeasResult] — уже накопленный вектор
    psd: psd_row.as_ref(),             // Option<serde_json::Value> из блока --psd
    error: parse_error.as_deref(),     // Option<&str>: текст «measurement parse: …»
}
.to_json()
.map_err(|e| e.to_string())?;          // Result<String, String>
```

   Ключи документа: `measurements[{name,value,unit,ok,error}]`, `failed` (usize),
   `error` (null или причина на уровне набора), `psd` (null или прежний ряд).
   `value` — число только при `ok == true`, иначе строка `NO_RESPONSE`.
   `parse_error` — это то, что сейчас печатается как
   `eprintln!("measurement parse: {}", e)` (сейчас `e` теряется, попадая в
   `Vec::new()`); его надо сохранить в `Option<String>` и передать сюда.
3. **Exit-код оставить 1** при `analysis_failed` (решение 04-D1/A: экспорт пишется
   всегда, код возврата прежний), но печать причины в stderr — сохранить.
   `NO_RESPONSE` в CLI уже импортирован — новых констант не нужно.

Сигнатура, которую надо вызвать (публичная, `results.rs`):
`pub fn MeasReport<'a> { results: &'a [MeasResult], psd: Option<&'a serde_json::Value>, error: Option<&'a str> }::to_json(&self) -> Result<String, String>`.

### B. `ToneLike` из CLI-дубля (04-A6)

Удалить эвристику `main.rs:931-942` (`slope < -13` → «red/brown», `< -6` →
«pink») и позвать единственный источник вердикта:

```rust
use schemkit_core::measure::{band_peak, spectral_slope_checked, SlopeWarning, TONE_IN_BAND_DB};

let fit = spectral_slope_checked(&spec, f1, f2, 10);   // вместо spectral_slope()
match fit.warning {
    SlopeWarning::NarrowBand => /* «slope = unreliable: only N log-spaced bin(s)» */,
    SlopeWarning::ToneLike   => /* НЕ печатать «red/brown»/«pink»:
                                 * «slope = … dB/decade (R² = …), but the band holds a line:
                                 *   peak bin is {fit.in_band_peak.unwrap().1} dB above the band
                                 *   mean (> {TONE_IN_BAND_DB} dB) — no colour verdict»,
                                 * character = "tone-in-band" */,
    _ => /* обычный вердикт по slope; character = colour, как сейчас */,
}
```

Требования к печати:

* слово о цвете **не выводится**, если `warning == ToneLike`
  (`character: "tone-in-band"`), иначе 04-A6 воспроизводится;
* печатается **число** `fit.in_band_peak`, а не только слово;
* `band_level(&spec, f1, f2)` оставить как есть, но 04-B14 (среднее «ниже пика по
  всей записи») теперь лечится печатью рядом пика **внутри** полосы:
  `band_peak(spec, f1, f2)` даёт и сам пик, и его отношение к среднему;
* `SlopeResult.bins` — это тот же `fit_bins`, что печатается как «only N
  log-spaced bin(s)», так что `narrow` считать больше не нужно.

Проверено ядром: тон 500 Гц в полосе 100…1000 Гц → `ToneLike`, пик > 12 дБ над
средним; белый шум → не `ToneLike`.

### C. Мелочь, которую видно из моих правок

* `INTEGRATE` печатается как `area = 0.000695 V*s` — единица приходит из
  `MeasResult::unit`, печать `= {:.6} {}` даёт «V*s» без изменений в CLI.
* `PARAM`/`ASSERT` печатаются как `gain = 2.161662 1`.
* `.meas` с окном теперь не может быть отвергнут как «две сигнальные формы» —
  если где-то в UI/CLI остался текст про «takes exactly one signal», он устарел.

## Итоговые строки `cargo test -p schemkit-core`

```
running 281 tests   (lib)
test result: ok. 281 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
running 12 tests    (audit_gaps)
test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
running 5 tests     (polivoks)
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.03s
running 6 tests     (wave_a_export)
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
running 7 tests     (wave_a_kicad)
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s
running 3 tests     (wave_a_measure)
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
running 8 tests     (wave_a_netlist)
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s
running 5 tests     (wave_a_pcb)
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
running 4 tests     (wave_a_solver)
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.11s
running 17 tests    (wave_b_measure)
test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.34s
running 7 tests     (wave_b_models)
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
running 17 tests    (wave_b_netlist)
test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
running 18 tests    (wave_b_parity)
test result: ok. 18 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
Doc-tests schemkit_core: 0 passed; 0 failed
```

`cargo clippy -p schemkit-core --all-targets`: `^error` = **0**.