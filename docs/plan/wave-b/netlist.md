# Wave B — зона нетлист-фронтенда (`WB-02`, `WB-03`, `WB-04`, `WB-10`)

Агент: зона `crates/schemkit-core/src/netlist.rs` + `schematic.rs`.
Дата прохода: 2026-10-04. `rustc/cargo 1.98.1`, edition 2024, std-only, **без новых
зависимостей**. `CARGO_TARGET_DIR=/var/folders/…/T/opencode/wb-netlist`.

## База и итог

| | тестов | провалов |
|---|---|---|
| до правки (`-p schemkit-core`) | **349** | 0 |
| после (`-p schemkit-core`) | **366** | 0 |

Прибавка — **17** новых тестов в `crates/schemkit-core/tests/wave_b_netlist.rs`.
`wave_a_netlist.rs` (8) зелёный, `wave_b_parity.rs` (18) зелёный.
`cargo clippy -p schemkit-core --all-targets`: `^error` = **0**, новых
style-варнингов нет (lib-warnings 41 → 41, как до). `rustfmt --edition 2024`
прогнан только по трём своим файлам. `crates/schemkit-ui/gen` удалён.

## Правило 4 — тест падает до правки

Прогон зафиксирован (`/tmp/wb-netlist-backup/red-before.txt`):

```
running 13 tests
test result: FAILED. 3 passed; 10 failed; 0 ignored; 0 measured; 0 filtered out
```

Три «зелёных» на этом прогоне — не забытые тесты, а страховки от регрессии
(`a_formal_parameter_of_the_subcircuit_is_still_accepted`,
`a_subckt_param_covered_by_a_formal_does_not_warn`,
`an_unsupported_wave_keyword_is_still_a_loud_error`): они фиксируют поведение,
которое правка обязана сохранить.

Красными были:

```
---- options_is_reported_as_recognised_but_not_implemented ----
no '.options' notice in []
---- the_singular_option_spelling_is_reported_as_well ----
[]
---- an_undeclared_instance_parameter_is_refused ----
called `Result::unwrap_err()` on an `Ok` value: … E1__X1 … (gain 3 из тела)
---- every_undeclared_instance_parameter_is_named_at_once ----
---- a_param_inside_a_subckt_warns_and_still_applies_deck_wide ----
no warning names 'rb': []
---- every_transient_waveform_is_accepted_without_the_wave_keyword ----
'V1 in 0 PULSE(0 1 1u 1n 1n 10u 20u)' must load: V needs 'DC <v>' or 'AC <v>'
---- the_bare_and_wave_spellings_give_the_same_transient ----
---- a_bare_waveform_survives_the_serializer ----
---- a_wave_spelling_keeps_working_with_and_without_brackets ----
'V1 in 0 DC 0 WAVE PULSE(…)' must load: unknown WAVE type 'PULSE(0'
---- an_incomplete_waveform_is_named_in_the_error ----
```

Три пункта WB-03 не компилировались против старого API (`to_deck` не существует) —
поэтому они проверены **откатом**: `to_deck` временно заменён на сегодняшнее
поведение (`to_netlist(&loaded.schematic)`), тесты остались:

```
running 16 tests
test result: FAILED. 14 passed; 2 failed
---- a_deck_with_eight_directives_round_trips_through_the_deck_writer ----
  left:  [".title",".global",".param",".width",".plot",".tran",".meas",".op",".end",".subckt",".ends"]
  right: [".end"]
---- the_deck_writer_keeps_the_subcircuit_body_that_the_component_writer_drops ----
V1 in 0 DC 1 AC 0 / R1__X1 in mid 1000 / R2 mid out 2000 / .end
```

11 директив на входе → 1 на выходе. После возврата реализации — 16/16.

## Что закрыто

### WB-10 (02:O-04, 02:Q-07 вариант «а») — `.options` больше не молчит

`.options`/`.option` перенесены из `ACCEPTED_DIRECTIVES` в `NOTICE_DIRECTIVES`
(`netlist.rs:26-42`), плюс сообщение называет **значения**, а не только
директиву, — иначе «ignored» остаётся не-actionable:

```
.options reltol=1e-3 temp=50 method=gear
→ line 1: '.options' is recognized but not implemented; ignored;
  not applied: reltol=1e-3, temp=50, method=gear
```

Было: **0** диагностик на ту же деку (проверено пробой до правки). Тестов: 2.

### WB-04 (02:O-05 + 02:O-06, 02:Q-03 вариант «б»)

**O-05 — неизвестный параметр инстанса → ошибка.** `expand_instance`
(`netlist.rs:1811-1838`) сравнивает ключи `k=v` с формальными параметрами
`.subckt` и, если есть лишние, **отвергает деку**, называя инстанс, имя
подсхемы, лишние ключи и объявленные:

```
X1 in out amp g=2   (в .subckt amp параметра g нет)
→ X1: unknown parameter g for subcircuit 'amp' (declared there: none)
```

Несколько лишних ключей перечисляются разом (`g, h`). Раньше `entry().or_insert()`
молча ронял ключ, и дека считалась с gain 3 из тела — «правдоподобный неверный
ответ». Формальный параметр и `X … k=v` работают как раньше
(`a_formal_parameter_of_the_subcircuit_is_still_accepted`).

**O-06 — `.param` внутри `.subckt`: warning, поведение deck-wide.** Поведение по
решению 02:Q-03 («б») **не менялось** (оно и сейчас deck-wide — полное
отслеживание области это L-размер и риск для иерархии); добавлен голос.
`warn_subckt_params_leak` (`netlist.rs:1247-1270`) обходит определения и
перечисляет `.param`, объявленные в теле и **не перекрытые formal'ом**:

```
'.param rb' in subcircuit 'amp': declared inside a subcircuit;
SPICE scopes it there, schemkit applies it deck-wide
```

Сообщение одно на деку, отсортированное и дедуплицированное (иначе на каждый
инстанс). Обратное направление (верхний `.param` затирает formal) по-прежнему
молча выигрывает в пользу formal — и **не шумит**, как и требует Q-03 («б»:
warning только на не-прикрытый случай). Вложенные подсхемы перечисляются обе
(`.param go` в `outer` и `.param gi` в `inner`) — лексически это правда.

Тестов: 4.

### WB-02 (02:O-10, 02:Q-04 вариант «а») — обе формы источника

1. **Голая SPICE-форма.** `V1 in 0 PULSE(0 1 1u …)` больше не отвергается:
   ветка `V` (`netlist.rs:2280-2302`) узнаёт спецификацию волны в позиции 3 и
   берёт `dc = 0` — в SPICE волна *и есть* значение источника. То же для `I`
   (иначе `I1 n 0 PULSE(…)` падало бы в «unknown suffix»).
2. **Скобочная форма для всех пяти.** Раньше компактную скобку понимал только
   `PWL(`; `WAVE PULSE(…)` и `WAVE SINE(…)` падали с `unknown WAVE type 'PULSE(0'`.
   Теперь один разбор `wave_spec` (`netlist.rs:610-687`) покрывает
   `PULSE 0 1 1u` и `PULSE(0 1 1u)` для всех пяти видов, а `build_wave`
   (`netlist.rs:700-760`) строит форму и **отказывает по имени** при нехватке
   значений: `PULSE needs 7 params: '…'`, `EXP needs 6 params: '…'`.
3. **`EXP` и `SFFM` — настоящие волны, а не отказ.** Добавлены варианты
   `SourceWaveform::Exp{v1,v2,td1,tau1,td2,tau2}` и
   `SourceWaveform::Sffm{vo,va,fc,mdfs,fs}` в `schematic.rs` — с `values()`,
   `at(t)` (замкнутые формы) и записью в `to_netlist` (`WAVE EXP …`,
   `WAVE SFFM …`). До правки они не принимались **ни в одной** из двух записей
   (`WAVE EXP(...)` → `unknown WAVE type 'EXP(0'`), то есть это была не дыра
   записи, а отсутствующая фича; разрыв закрыт, потому что приёмка требует
   «5 дек считаются».
4. **Ключ `AC` не съедает волну.** Эвристика «число после `AC` — это фаза»
   получила проверку `wave_spec(toks, i+2).is_none()`, иначе `AC 1 PULSE(0 1 1u)`
   прочитал бы `PULSE(0` как фазовый угол. Проверено пробой: `AC 1 45 PULSE(…)`
   → `ac_phase = 45`, волна на месте.

Приёмка «две записи дают побайтно одинаковый transient-CSV» проверена как
равенство `solve_transient(...).node_voltages` для всех пяти форм
(`the_bare_and_wave_spellings_give_the_same_transient`). Плюс
`the_bare_waveforms_hold_their_own_closed_forms`: равенство двух записей не ловит
**совместно неверную** раскладку значений, поэтому каждая форма прибита к своей
замкнутой формуле (`wave.at(t)`, 2001 точка, допуск 1e-9).

Тестов: 5 (плюс 1 переписанный в `netlist.rs`).

### WB-03 (02:O-08, 02:Q-06) — `--netlist-out` = дека

`Loaded` получил публичное поле `deck` (`netlist.rs:14-21`) — это текст деки
после подстановки `.include` и склейки `+`, но **до** развёртки подсхем:
`.title`, `.global`, `.param`, `.width`, `.plot`, `.tran`, `.meas`, `.op`, тела
`.subckt` и комментарии `*` на месте. Новая `pub fn to_deck(&Loaded) -> String`
(`netlist.rs:996-1011`) пишет его обратно и дописывает `.end`, если его нет.

Замер на деке из 16 строк (13 до блока подсхем, 8 точечных директив плюс
`.subckt`/`.ends`/`.end`) с `.include models.lib`:

```
to_netlist (сегодняшний --netlist-out), 5 строк:
V1 in 0 DC 1 AC 0 / D1__X1 o in IS=… / R1__X1 o 0 1000 / R9 o 0 1000 / .end

to_deck, 16 строк: .title .global .options .subckt/.ends .param .tran .meas .op .end
  + комментарий `* deck comment`, + строка `X1 in o amp`, + карточка `.model DM`
перезагрузка to_deck: flat-текст идентичен первому (true), компонентов 4 → 4,
диагностики те же
```

**Потери нет** — решение «без потерь», а не «только комментарии». Единственное
отличие от входа: `.include models.lib` записан **свёрнутым содержимым**
(`.model DM D(IS=1e-12)` на месте `.include`). Это сделано сознательно: относительные пути
`include` после переноса файла в другое место перестали бы работать, а модель в
тексте переносима. Строка `.include` как таковая не восстанавливается — это
единственная точка расхождения с исходным текстом, и она названа здесь, а не
оставлена без слов.

`to_netlist` **не тронут** и остаётся тем, чем был: плоская нормализованная
сериализация компонентов (её контракт — идемпотентность, см. аудит §3.6).
Проверено явно: `to_netlist` по-прежнему не содержит `.subckt`
(`the_deck_writer_keeps_the_subcircuit_body_that_the_component_writer_drops`).

Тестов: 3.

## Где бэклог соврал (перепроверено пробой, не по цитате)

1. **02:O-08: «даёт на выходе 3 строки» — на самом деле 5.** В тексте перечислены
   четыре строки (`V1…` / `R1__X1…` / `R9…` / `.end`) и названы «3 строками».
   Реальный вывод `to_netlist` на их деке — 5 строк (у них карточка диода
   разворачивается в параметры элемента, это и есть 4-я строка). Число «3» не
   переиспользовать.
2. **02:O-08 и 02:O-10: «Зависит от роадмап `STATUS.md` п. 1» — ссылка протухла.**
   `STATUS.md` §Roadmap п. 1 — это «Stop returning silently wrong answers (MOSFET
   KP, diode `.model`)», помечен **сделано 2026-09-26**. Транзиентных форм там
   нет; ссылка осталась от старой нумерации (`аудит 02 §6 G-01` ещё говорит
   «P1-роадмап»). EXP/SFFM не были дорожной картой — их просто не было.
3. **02:O-10: «самая частая форма записи в ngspice-деках» и «N-02 превратил тихую
   подмену на DC в громкий отказ — это правильно» — формулировка про четыре
   волны из пяти неверна.** `PULSE`/`SINE`/`PWL` действительно отвергались
   только из-за обязательного `WAVE`, а `EXP`/`SFFM` **не принимались ни с
   `WAVE`, ни без** (`unknown WAVE type 'EXP(0'`). То есть «без `WAVE`» — дефект
   для трёх видов и отсутствующая фича для двух. Правка закрывает и то, и то.
4. **02:O-10: критерий приёмки «`netlist.rs:600-700`, `2080-2091`» указывал на
   диапазоны, которых в файле нет** (файл 4719 строк; `2080-2091` — это как раз
   ветка `V`/`I`, `600-700` — хвост `parse_models`). Номера строк в бэклоге
   протухли относительно текущего дерева; искать надо по именам
   (`parse_source_options`, `expand_instance`, `to_netlist`).
5. **02:O-05: «`split_pins_params` (`netlist.rs:1365`)» — номер строки тоже
   протух** (функция на 1495-й строке после WB-01). Не ошибка по сути, но
   привязка к номерам строк в бэклоге непригодна для проверки.
6. **Аудит 02 §6 G-04 vs §3.3 — внутреннее противоречие источника:** таблица
   директив говорит «`.options`/`.option` — принимается **молча**», и это
   подтвердилось пробой (0 диагностик). Ничего неправильного, но §6 G-04
   сформулирован как «почему не чинил», а §3.3 — как «состояние»; после правки
   обе строки меняются.

Всё остальное из O-04/O-05/O-06/O-08/O-10 воспроизвелось **буквально**: имена
функций, показанные значения (`R3 b 0 1000`, `V(out) = 12.000000` из gain 3,
0 warning'ов на `.options`), диапазоны строк по смыслу.

## Решения (для CHANGELOG)

* **02:Q-07 (a) — `.options` = NOTICE.** Перенос в `NOTICE_DIRECTIVES` плюс
  перечисление неприменённых ключей в том же сообщении. `.options` больше не
  «работает по привычке» молча, но и не ломает деку: warning, не отказ.
  Следствие: **деки с `.options` теперь печатают warning** — это ожидаемое
  изменение вывода, а не регресс.
* **02:Q-03 (б) — `.param` внутри `.subckt`: поведение deck-wide + warning.**
  Область действия по-прежнему не отслеживается (это L-размер и риск для
  иерархии); теперь это объявлено пользователю. Покрытый formal'ом случай не
  шумит.
* **02:Q-04 (a) — принимаются обе записи.** Плюс `EXP`/`SFFM` получили настоящие
  волны, а не отказ: без этого «принять обе формы» означало бы «принять три из
  пяти».
* **02:Q-06 — `--netlist-out` = дека.** Реализовано как `Loaded.deck` +
  `netlist::to_deck`, потому чтоQ-06(б) («новый тип в `Schematic`») меняет
  публичный тип `Schematic` и ломает **все** литералы `Schematic` в `kicad.rs`,
  `project.rs` и 8 тестовых файлах — чужие файлы. Вариант (а) (`Loaded.text`)
  слабее: в нём иерархия уже раскрыта, `.subckt` потерян. `deck` — это уровень
  между (а) и (б): директивы и структура целы, `Schematic` не тронут.
* **Новое, не из бэклога: неизвестный параметр инстанса подсхемы — отказ, а не
  warning.** ngspice отказывает, и «посчитать с дефолтом» — это ровно тот
  «правдоподобный неверный ответ», который волна B и вытаскивает. Это меняет
  контракт загрузчика: дек, передававший лишний `k=v`, перестаёт грузиться.
  Один такой фикстур-деск был в дереве (`netlist.rs`, тест
  `a_param_reference_is_resolved_in_the_value_slot_of_a_key_value_token`) — в нём
  добавлен formal `wf=1u`, иначе дек невалиден по новым правилам.

## Что требует чужих файлов

1. **`crates/schemkit-ui/src/lib.rs:150-167`, `fn wave_note` — СРОЧНО, ломает
   сборку воркспейса.** Новые варианты `SourceWaveform::Exp`/`Sffm` не покрыты
   исчерпывающим `match`, и `schemkit-ui` не компилируется:
   `patterns &SourceWaveform::Exp { .. } and &SourceWaveform::Sffm { .. } not
   covered`. Правка — две ветки в чужом файле (не трогал, файл принадлежит
   WB-09/WC-04):

   ```rust
           W::Pwl { points } => Some(format!("PWL, {} points", points.len())),
   +        W::Exp { v1, v2, .. } => Some(format!("exp {}→{} V", v1, v2)),
   +        W::Sffm { va, fc, .. } => Some(format!(
   +            "sffm {} @ {}",
   +            fmt_eng(*va, "V"),
   +            fmt_eng(*fc, "Hz")
   +        )),
       }
   ```

   Больше нигде в дереве исчерпывающего `match` по `SourceWaveform` нет
   (`solver.rs` только конструирует `Dc`/`Pulse`/`Sine`).
2. **`crates/schemkit-cli/src/main.rs:704-710` — `--netlist-out` должен писать
   деку.** Сейчас там `write_export(path, &to_netlist(&sch), "netlist")`, то есть
   WB-03 в core готов, а флаг по-прежнему пишет плоский список компонентов.
   Нужна одна строка:

   ```rust
   use schemkit_core::netlist::to_deck;                    // :9
   …
   exit(if write_export(path, &to_deck(&loaded), "netlist") { 0 } else { 1 });
   ```

   Переменная с декой в этом месте уже есть (`main.rs:674` заводит `deck_text`
   из `loaded.text`), но ей нужен весь `Loaded`, а не только текст, — так что
   замена должна идти на `loaded`, а не на `deck_text`.
3. **Документация (зона 06).** Расходятся: `STATUS.md:41-44` («`WAVE PULSE`/`SINE`/
   `PWL`», «напряжение-источник обязан писать `DC`/`AC`» — bare-форма больше не
   отказ, `EXP`/`SFFM` появились), `docs/PROJECT_STATE.md:31` (перечисление
   вариантов `SourceWaveform`) и `:74`, `STATUS.md` §Roadmap (п. 1 в бэклоге
   ссылался на неё), `README.md`/`CHANGELOG.md`, таблица §6 аудита 02
   (G-01/G-04/G-06/G-08) и строки O-04/O-05/O-06/O-08/O-10 бэклога.
   Плюс числа: 349 → 366 тестов `-p schemkit-core` в шести местах.
4. **Ничего не требуется** от `solver.rs` (`SourceWaveform` он только строит, не
   разбирает), `pcb.rs`, `measure.rs`, `results.rs`, `kicad.rs`,
   `schemkit-plot`.

## Мутационная проверка (правило 6)

9 мутантов по изменённым сайтам, все **убиты**:

| # | Мутация | Кто убил |
|---|---|---|
| M1 | `.options` обратно в `ACCEPTED_DIRECTIVES` | 2 теста |
| M2 | убрать вызов `warn_subckt_params_leak` | 1 тест |
| M3 | отключить проверку неизвестного параметра (`if false &&`) | 2 теста |
| M4 | убрать bare-форму из ветки `V` | 4 теста |
| M5 | запретить скобочную форму `wave_spec` | 6 тестов |
| M6 | `EXP`: поменять `td1`/`tau1` местами | 1 тест |
| M7 | `SFFM`: `mdfs = 0` | 1 тест |
| M8 | `Exp::at`: затухание по `tau1` вместо `tau2` | 1 тест |
| M9 | `Exp::at`: всегда возвращать `v1` | 1 тест |

Первый прогон выжил на M6 — это была **дыра теста**, не мутант: `EXP(0 1 1u 1u 3u 1u)`
не различает `td1` и `tau1` (оба 1 мкс). Форма заменена на `EXP(0 1 0.5u 2u 3u 1u)`
и добавлен `the_bare_waveforms_hold_their_own_closed_forms`. Второй «выживший»
(`None.or_else(|| head.find('('))`) был **эквивалентен** — заменён настоящей
мутацией M5.

## Проверка, что чужие числа не поехали

Все шесть `demos/*.cir` грузятся и считаются. `demos/hier_amp.cir` — единственный
дек с параметрами инстансов (`X1 … preamp gain=2`, `X2 … divider rload=4k7`),
оба объявлены formal'ами, новая проверка его пропускает: `V(out) = 5.500905 V` —
то же число, что записано в бэклоге и в отчёте аудита.

## sha256 файлов на выходе

```
f154b68a172fa5e3d9bfbc498a23a23ea4965497b0fc9cceceee06a6e53ce957  crates/schemkit-core/src/netlist.rs
0ba9d230e04b404c7c75e160789736b53028d57cac0b73c23a0fbb8303dc48fa  crates/schemkit-core/src/schematic.rs
```

Копии «до» — `/tmp/wb-netlist-backup/{netlist,schematic}.rs`
(`1e025cef…`, `87f3215a…`), полный лог красного прогона —
`/tmp/wb-netlist-backup/red-before.txt`.