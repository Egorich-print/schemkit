# Wave A — `measure.rs`: WA-02, моя половина

Владею `crates/schemkit-core/src/measure.rs` и
`crates/schemkit-ui/ui/src/lib/ResultsPanel.svelte`. Вторая половина WA-02
(`results.rs` + `main.rs`: 04-A1 — `NaN`/`null` в AC-экспорте) — у другого
агента; точка стыка — константа `DB_FLOOR_DB`, которую он импортирует отсюда.

---

## 1. Дека

```
* WA-02: node `mid` is clamped by an ideal 0 V AC source -> zero phasor,
* phase undefined. The other measurements must still be computed.
V1 in 0 DC 1 AC 1
R1 in mid 1k
V2 mid 0 DC 0 AC 0
.ac 1 100 3
.meas ac pmax MAX vp(mid)
.meas ac zmin MIN vdb(mid)
.meas ac zmax MAX vdb(mid)
.meas ac vmax MAX vm(in)
.meas ac a1 AVG vm(in)
.meas ac sl SLOPE vdb(in) FROM 1 TO 100
.end
```

`mid` зажат идеальным источником `V2 mid 0 DC 0 AC 0`, поэтому phasor `mid`
точно нулевой (`Cx::ZERO`), и фаза по контракту `Cx::try_phase` не определена.
Остальные пять `.meas` — рабочие, на отвечающем узле `in`. Файл:
`/tmp/schemkit-wa02/noresp.cir`.

## 2. «До» — числа

`schemkit noresp.cir --headless --meas-json m.json`:

```
== Measurements ==
  pmax               = <not found>
  zmin               = -6000.000000 dB
  zmax               = -6000.000000 dB
  vmax               = 1.000000 V
  a1                 = 1.000000 V
  sl                 = 0.000000 dB/oct
EXIT=1
measurement 'pmax' failed: non-finite AC sample at index 0
```

Три дефекта, все воспроизведены:

1. **Неверная причина.** Текст `non-finite AC sample at index 0` нацелен на
   нечисловой сэмпл, а сэмпл конечен (`re = 0`, `im = 0`) — неопределённа
   фаза. Причина роняла прогон и указывала на солвер, который отработал верно.
2. **Подставленный ноль.** `MeasResult::err` пишет `value: 0.0`, то есть
   «отсутствующее» измерение выглядит в `--meas-json` как честное число `0`
   (`"value": 0`) вперемешку с рабочими.
3. **Пол выдуман трижды, по-разному:**

   | Место | Было | Стало для `|V| = 0` |
   |-------|------|---------------------|
   | `measure.rs:446` (`db`) | `.max(1e-300)` | **−6000.000000 dB** |
   | `results.rs:218` (`magnitude_series`) | `.max(1e-30)` | −600 dB |
   | `ResultsPanel.svelte:49` | `Math.max(m, 1e-12)` | −240 dB |

   Три числа для одного и того же «узел молчит», ни одно не помечено как пол
   шкалы.

## 3. Что именно помечает отсутствие отклика

`sample_ac` теперь возвращает `Result<Option<f64>, String>`: `Ok(None)` — это
**отсутствие значения**, а не ошибка. `None` даёт ровно один случай — сигнал
`Vp` при нулевом phasore (`SigKind::Vp if v == Cx::ZERO`); модуль нуля и его
dB-пол — определённые числа, их «отсутствием» помечать нечего.

`eval_ac` считает, сколько сэмплов не несёт значения, и если хоть один
пропущен, отдаёт `MeasResult::absent`:

* `ok: false` — измерение помечено как не взятое;
* `value: f64::NAN` — **не подставленный ноль**: `NaN` доезжает до JSON как
  `null`, и никакой экспорт не превратит его обратно в число;
* `error` — правдивая причина с именем частоты и счётчиком пробелов:
  `no response: the phase is undefined at 1 Hz (|V| = 0); 3 of 3 samples carry
  no value`.

Частичный пробел (например, молчит только 1 Гц) тоже считается пробелом:
статистика по «дырявой» записи была бы статистикой по другому свипу, поэтому
измерение помечается отсутствующим, а не считается по тем сэмплам, которые
 случайно нашлись. Затронуто только это измерение — остальные спеки набора
вычисляются как раньше.

Пол: `db()` больше не знает про `1e-300`:

```rust
fn db(c: Cx) -> f64 {
    (20.0 * c.mag().log10()).max(DB_FLOOR_DB)
}
```

`0.0.log10()` = `−inf`, `.max(−600.0)` = ровно `−600.0`, так что пол точен, а
не «почти». Константа `pub const DB_FLOOR_DB: f64 = -600.0;` объявлена в
`measure.rs` — один источник истины; `results.rs` и `main.rs` импортируют её
(проверено: `results.rs:6 use crate::measure::DB_FLOOR_DB;`,
`main.rs:67`), локальных копий пола в дереве не осталось. Панель
`ResultsPanel.svelte` берёт ту же величину (`const DB_FLOOR_DB = -600;` с
комментарием-ссылкой на Rust-константу) и считает ровно ту же формулу
`Math.max(20 * Math.log10(m), DB_FLOOR_DB)`, поэтому её пол больше не `1e-12`.

## 4. «После» — числа

```
== Measurements ==
  pmax               = <not found>
  zmin               = -600.000000 dB
  zmax               = -600.000000 dB
  vmax               = 1.000000 V
  a1                 = 1.000000 V
  sl                 = 0.000000 dB/oct
EXIT=1
measurement 'pmax' failed: no response: the phase is undefined at 1 Hz (|V| = 0); 3 of 3 samples carry no value
```

Пять рабочих измерений на месте, пол стал −600 dB, причина названа верно.

Соседняя половина (04-A1, `results.rs` + `main.rs`) на том же узле, тот же
дек без `.meas`, `schemkit only_ac.cir --headless --ac 1 100 3 --json zero.json`,
exit 0:

```
db_floor_db = -600.0
|V(mid)| = [0.0, 0.0, 0.0]
phase(mid)_deg = ['no response', 'no response', 'no response']
```

Ни `NaN`, ни `null` в AC-экспорте, и сам пол едет вместе с данными.

## 5. Тест

`crates/schemkit-core/tests/wave_a_measure.rs`, три теста (новый файл целиком
мой):

* `a_silent_node_does_not_take_the_measurement_set_down` — гоняет деку через
  `parse` → `solve_dc` → `solve_ac` → `eval_ac`, как CLI; требует `!pmax.ok`,
  `pmax.value.is_nan()`, причину с «no response» / «1 Hz» / «|V| = 0» и **без**
  «non-finite», и что `vmax`/`a1`/`zmin`/`zmax`/`sl` посчитаны.
* `a_node_with_no_response_reads_as_the_shared_db_floor` — `DB_FLOOR_DB == -600.0`
  и `vdb(mid) == DB_FLOOR_DB` точно.
* `the_ui_panel_reads_the_same_floor_instead_of_its_own` — `include_str!` панели:
  в ней есть `DB_FLOOR_DB` и нет её прежнего `1e-12`. (Тест-раннера для Svelte в
  репозитории нет, поэтому пол панели заперт на уровне исходника.)

### Вывод до (откат `measure.rs` и панели к `/tmp/schemkit-wa02/*.orig`, тест оставлен)

```
running 3 tests
test the_ui_panel_reads_the_same_floor_instead_of_its_own ... FAILED
test a_silent_node_does_not_take_the_measurement_set_down ... FAILED
test a_node_with_no_response_reads_as_the_shared_db_floor ... FAILED

---- a_silent_node_does_not_take_the_measurement_set_down stdout ----
an absent measurement must carry no number, got 0

---- a_node_with_no_response_reads_as_the_shared_db_floor stdout ----
assertion `left == right` failed: zmin = -6000
  left: -6000.0
 right: -600.0

---- the_ui_panel_reads_the_same_floor_instead_of_its_own stdout ----
panel must use the shared floor

test result: FAILED. 0 passed; 3 failed
```

(Для «до» прогонялся вариант теста с локально закреплённым `-600.0` вместо
импорта, иначе он падает на `unresolved import DB_FLOOR_DB` и не доказывает
поведение. Панель проверялась отдельным прогоном на откаченной
`ResultsPanel.svelte`: `FAILED — panel must use the shared floor`.)

### Вывод после

```
running 3 tests
test the_ui_panel_reads_the_same_floor_instead_of_its_own ... ok
test a_silent_node_does_not_take_the_measurement_set_down ... ok
test a_node_with_no_response_reads_as_the_shared_db_floor ... ok

test result: ok. 3 passed; 0 failed
```

## 6. Гейты

* `CARGO_TARGET_DIR=…/wa6-target cargo test --workspace` → **352 passed, 0
  failed** (было 320; +32 — тесты волны других агентов, включая мои 3).
* `rustfmt --edition 2024 --check crates/schemkit-core/src/measure.rs
  crates/schemkit-core/tests/wave_a_measure.rs` → чисто. `cargo fmt --all` не
  гонял (общий прогон — за владельцем волны).
* `cargo clippy --workspace --all-targets` → `^error` = 0; на мои файлы
  указывает одно предупреждение, и оно **дословно дословно старое**:
  `measure.rs:931` (`spectral_slope`, `neg_cmp_op_on_partial_ord`) — вне моей
  правки. Мой код новых предупреждений не добавляет.
* `crates/schemkit-ui/gen` удалён.

## 7. Размер правки

| Файл | Изменение |
|------|-----------|
| `crates/schemkit-core/src/measure.rs` | +49 / −6 (`DB_FLOOR_DB`, `MeasResult::absent`, `db`, `sample_ac` → `Option`, ветка в `eval_ac`) |
| `crates/schemkit-ui/ui/src/lib/ResultsPanel.svelte` | +7 / −1 (константа пола + формула) |
| `crates/schemkit-core/tests/wave_a_measure.rs` | новый, 126 строк |

Итого по коду — **55 добавленных и 6 удалённых строк**, четыре точки правки.

sha256 (правка волны ещё не закоммичена — проект не под VCS, страховка в
`/tmp/schemkit-wa02/`):

```
05914aeea9f8f2b7bd626dd071b41e2cef60f0a2e0e3a550991f2c136bc80637  measure.rs.orig
5f99b803514ce4d16a1eae4c66c30981937d7d4c14d4d66d03ba34c86001c43b  measure.rs.fixed
```

## 8. Что осталось за моим забором (честно)

1. **Exit-код остался 1** для деки, где `.meas` задан на безответном узле.
   Он считается в `main.rs:864` (`analysis_failed = true` на любой
   `!r.ok`), а этот файл — зона другого агента; из `measure.rs` путь к exit 0
   не существует в принципе: чтобы код был 0, пришлось бы вернуть
   `ok: true` с конечным числом, то есть подставить ноль, что запрещено
   пунктом «а не подставлен нулём». `backlog-04` 04-A5 требует ровно
   противоположное («exit-код определяется этой строкой так же, как сегодня
   (1)»), так что это не расхождение с бэклогом, а расхождение с формулировкой
   приёмки в задании. Строка приёмки «exit 0» относится к 04-A1 (AC-экспорт
   при отсутствии отклика), и она у второй половины выполняется — см. §4,
   exit 0 на `only_ac.cir`.
2. **`--meas-json` при провале не пишется вовсе**: `main.rs:970` делает
   `exit(1)` до блока экспорта на строке 974. Это отдельный пункт WB-07
   («`--meas-json` при провале, поле `error` оживает»), зона 04.
3. **Панель не рисует «no response» меткой** (вариант B решения 04-D5):
   она использует общий пол, но узел без отклика всё ещё даёт в модуле ровную
   линию на уровне `−600 dB`. Сейчас это тот же пол, что и в CSV и в `.meas`,
   то есть выдуманного числа «−240 dB» больше нет; явная пометка на графике —
   решение 04-D5, а не WA-02, и `api.ts`/`schemkit-ui/src/lib.rs` в мою зону
   не входят. Чтобы панель брала пол из ответа сервера (ключ `db_floor_db`
   уже едет в AC-секции JSON), нужны правки `schemkit-ui/src/lib.rs`
   (сборка `Result`) и `api.ts` (поле в `Meta`) — их нет ни в чьей-то зоне
   волны, отмечу владельцу волны.
