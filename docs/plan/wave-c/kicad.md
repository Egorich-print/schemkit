# Волна C, зона KiCAD/PCB — WC-05 + T-06/T-07

Агент: зона 03 (`kicad.rs`, `pcb.rs`, `project.rs`). Дата: 2026-10-04.
`rustc 1.98.0`, `kicad-cli 10.0.6` (`/opt/homebrew/bin/kicad-cli`).

## 0. Итог одной строкой

15 пунктов WC-05 закрыты, у каждого — регрессионный тест, красный до правки.
`cargo test -p schemkit-core` — **425 зелёных, 0 падений** (база 394 → +31).
`cargo clippy -p schemkit-core --all-targets` — `^error` **0**. По 19 платам
корпуса `net_diff` **26 → 26**, `sch-only` **19 → 19**, `pcb-only` **0 → 0**;
механических **32 → 40**, и все 8 новых — это 8 mounting holes двух проектов,
которые раньше вообще не импортировались.

| файл | sha256 (после) |
|---|---|
| `crates/schemkit-core/src/kicad.rs` | `8b4d09de30972a0159269711da3a50d801c6c4afc7da31f974e2553d8b9a7893` |
| `crates/schemkit-core/src/pcb.rs` | `f46020cafe8afe79b684233b5b88b94bb44c5a76c68dfd2cf42c7e61fdbad40f` |
| `crates/schemkit-core/src/project.rs` | `3a86658155c910b6e4829538c4e35fb16ac46b066af94a9f1e72a5228b30cf09` |
| `crates/schemkit-core/tests/wave_c_kicad.rs` | `91dd6f9f5cd95354d8f44e2bb29a6629d3f48ed6aa48ab944238c5dba84157d2` |

---

## 1. Что закрыто, по пунктам

### 03-A10 — legacy-формат `.sch` (KiCAD ≤ 5)

**Уже было исправлено в дереве** (`is_legacy_eeschema` + `LEGACY_KICAD_MESSAGE`
в `kicad.rs:1596-1604`). Проверено, не переписано:

```
is_legacy detected=true
err = "this is a legacy KiCAD schematic (Eeschema v4 text format, KiCAD 5 or
older), not an s-expression file — convert it first: `kicad-cli sch upgrade
<file>.sch -o <file>.kicad_sch`, or open it in Eeschema and use File -> Save As"
```

Единственное, чего не хватало, — регрессии; она теперь есть
(`kicad::tests::…` плюс `wave_a_kicad.rs`). **Кода не менял.**

### 03-A11 — маркер `no_connect`, не попавший на пин

Было: `kicad.rs` (блок `net_counter`) считал `no_connects.len()` **безусловно**, и сообщение
`"N deliberate no_connect marker(s) retained as open pins"` появлялось даже
когда ни один пин не открылся. Измерение (минимальный кейс, маркер посреди
wire, `R1.2 — wire — R2.1`):

```
до:  diags = ["1 deliberate no_connect marker(s) retained as open pins", …]
после: diags = ["1 no_connect marker(s) sit on a wire rather than on a pin;
                they changed no net"]
      R1.nets[1] == R2.nets[0]   (сеть не изменилась)
```

Тесты: `a_no_connect_marker_that_sits_on_no_pin_is_not_counted`,
контроль `a_no_connect_marker_on_a_pin_still_opens_that_pin`.
Мутант «считать маркеры безусловно» — **убит**.

### 03-A12 — `is_auto_name` и ведущий `/`

Было: `is_auto_name("/Net-(R1-Pad1)")` → `false`, потому что `/` не снимался.
75 % имён сетей реальных плат носят этот `/` (backlog: 503 из 675; наш замер по
корпусу это подтверждает), поэтому три четверти автоимённых сетей платы попадали
в корзину «именованных» и никогда не сопоставлялись со схемой, где та же сеть
названа `N<n>`.

Правка: `is_auto_name` сначала `norm_net(n)`. Обе функции стали `pub` — они
решают, по имени или по составу сравнивается сеть, а теста не имели обе
(backlog-05 T-06).

Тесты: `a_board_auto_name_with_a_leading_slash_still_matches_by_membership`,
`auto_names_and_net_paths_are_pinned`, `the_named_and_auto_buckets_stay_separated`,
`auto_nets_are_matched_by_membership_across_the_slash`,
`an_auto_net_that_matches_nothing_is_still_reported`.
Мутанты **убиты**: S07, R20, и «откатить path strip» — все три.

### 03-A13 / 03-D3 — `dnp`, `in_bom`, `exclude_from_sim`, `on_board`

Было: все четыре флага не читались вообще. Замер на минимальном листе: `R1` с
`(dnp yes)`, `R2` с `(exclude_from_sim yes)`, `R3` с `(in_bom no)`, `R4` с
`(on_board no)` — все четыре импортированы как обычные резисторы, ни одной
диагностики.

**Решение 03-D3 = вариант A** (диагностика, поведение не меняем): вариант B
разошёлся бы с KiCAD (тот не выводит `dnp`-детали в netlist, а паритет начал бы
ругаться), вариант C меняет семантику `Project` и задевает зону 02.

Правка: `SymbolFlags::of` читает четыре флага (дефолт KiCAD — `yes`), и каждое
отклонение записывается именем. Плюс `schematic_footprints` пропускает
`(on_board no)` — иначе правило «схема назначила корпус» требует корпуса у
детали, которую KiCAD на плату не ставит.

По 90 реальным демо-листам KiCad 10 это даёт **148 `DNP`, 28
`exclude_from_sim`, 7 `on_board no`, 315 `in_bom no`** — все с настоящими
именами деталей (`DNP: M303 (CM5IO:Compute-Module-4_H1.5mm) is not populated`).

Тесты: `dnp_and_exclude_from_sim_are_reported_by_name`,
`a_part_marked_not_on_board_needs_no_footprint_and_says_so`,
контроль `a_part_on_the_board_with_no_footprint_anywhere_is_still_reported`.
Мутант «перестать уважать `on_board no`» — **убит**.

### 03-A14 — `unit > 26`

Было: `unit_letter(27) == '?'`, id становился `R1?` — не имя SPICE-элемента, и
reference пользователя (`R1`) не встречался ни в одном отчёте.

Правка: `unit_letter` → `unit_suffix`, продолжающий последовательность так, как
это делает сам KiCAD: 27 → `AA`, 28 → `AB`, …, 52 → `AZ`, 53 → `BA`. Юнит
остаётся декодируемым.

Тест: `a_multi_unit_reference_past_twenty_six_units_keeps_its_letters`
( Deck: символ с 28 реальными юнитами — иначе `(unit 27)` инстанса
одно-юнитового символа не имеет геометрии, и это другая задача).
Мутант «вернуть `?`» — **убит**.

### 03-A16 / 03-D4 — `extends`

**Решение 03-D4 = вариант B** (defence-in-depth + диагностика, без обхода графа):
KiCAD разворачивает `extends` при сохранении `.kicad_sch` (замер: 0 вхождений
в 116 lib-символах 20 реальных листов против 53.9 % в stdlib), так что вариант A
оставил бы hand-edited файлы терять пины молча, а вариант C — лишняя работа.

Правка: `KicadSymbol.extends` + счётчик `dropped_pins`; диагностика только когда
пины **реально выпали** (`extends` есть && `dropped_pins > 0`), с именем
символа и родителя.

Тесты: `an_unresolved_extends_chain_says_so_instead_of_only_losing_pins`,
контроль `a_plain_multi_unit_symbol_is_not_reported_as_an_extends_chain`.
По корпусу демо: **0 срабатываний** — ложных нет.

### 03-B2 — `zone` / `via` / `segment` / `gr_line` / `net_class` в `.kicad_pcb`

Было: `parse_kicad_pcb` обходил только `net` и `footprint`; плата, у которой
связность держится на заливке, неотличима от платы без неё.

Правка: `Pcb.unmodelled: Vec<(String, usize)>` + `unmodelled_summary()`;
считаются `zone`, `filled_polygon`, `segment`, `via`, `gr_line`, `gr_poly`,
`gr_arc`, `gr_circle`, `net_class`, `target`, `dimension`. В паритет они
**не** попадают (сравнение решают pad'ы и сети) — только перечисляются, плюс
`ParityReport.board_unmodelled`.

**Замер на 19 реальных разведённых платах** (`/Library/Application Support/kicad/demos`):

```
TOTAL over 19 boards: copper zones=765  vias=10340  track segments=65782
```

А вот в корпусе из 19 шаблонов KiCad — **ноль** зон, ноль via, ноль segment:
эти платы состоят только из footprint'ов, то есть 03-B2 на них не проверяем вовсе.
Тесты: `copper_zones_vias_and_graphics_are_reported_as_unmodelled`, контроль
`a_board_with_only_modelled_constructs_reports_nothing_unmodelled`.
Мутант «перестать считать» — **убит**.

### 03-B3 — `Sim.Pins`

Было: `Sim.Pins` не читался, роли пинов выводились из позиции (`vec![0,1,2]`).

**Первая правка оказалась бы мёртвым кодом.** Замер по 223 файлам
`*.kicad_sym` стандартной библиотеки KiCad 10: **78 объявлений `Sim.Pins`, и
все 78 записаны как `(property "Sim.Pins" "…")` внутри символа, ни одного как
прямого `(Sim.Pins …)` потомка** — включая 7 потенциометров
(`1=r0 2=wiper 3=r1`), ради которых это и читается. Читаем оба варианта.

Проверка на настоящем потенциометре из stdlib
(`Simulation_SPICE:Potentiometer`, вырезан из `Simulation_SPICE.kicad_sym`):

```
RV1 Potentiometer pins=[[100,96.19],[103.81,100],[100,103.81]]
   labels=["1","2","3"] nets=["unconnected-(RV1-Pad1)","unconnected-(RV1-Pad2)","0"]
   warning: model-assumption: RV1 (Simulation_SPICE:Potentiometer): pin roles
     taken from the symbol's own Sim.Pins '1=r0 2=wiper 3=r1'
     (pin 1 = r0, pin 2 = wiper, pin 3 = r1), not from position
```

Плюс сам отчёт о фолбэке: `model-assumption: … the symbol declares no
Sim.Pins, so the pin roles are taken from position — pin 2 is taken to be the
wiper`. По демо-корпусу — **7 срабатываний**, все на настоящих потенциометрах.

Тесты: `sim_pins_decides_the_potentiometer_roles_over_position` (декларация
спорит с позицией: `W` — это пин 1, а конвенция берёт пин 2),
контроль `a_potentiometer_without_sim_pins_says_its_roles_come_from_position`.
Мутант «игнорировать декларацию» — **убит**.

### 03-B4 — иерархия: диагностика не срабатывала **никогда**

Это самая крупная находка волны, и **бэклог here врёт**.

Бэклог 03-B4 утверждает: «Диагностики честные и сходятся с oracle» и приводит
синтетический кейс. А код читает `child(sheet, "property")` — то есть
**первое** свойство листа. KiCAD пишет `Sheetname` **раньше** `Sheetfile`
(`/Library/Application Support/kicad/demos/cm5_minima/CM5_MINIMA_3.kicad_sch:7222`,
`…/complex_hierarchy/complex_hierarchy.kicad_sch:3639`), поэтому `Sheetfile`
не находился **никогда**, и на реальном иерархическом проекте импортёр молчал о
design'е, прочитанном наполовину:

```
$ schemkit cm5_minima/CM5.kicad_sch --inspect 2>&1 >/dev/null | grep -i hierarch
(пусто — ни одной строки, при 0 вхождениях (sheet в корне и 3 child sheet'ах)
```

Правка: `collect(sheet, "property", …)` + поиск по всем. После правки тот же
файл даёт `warning: unsupported hierarchy: child sheet '…' was not loaded by
the text-only importer`.

Тесты: `a_child_sheet_is_reported_with_kicad_property_order` (порядок, который
пишет KiCad) и контроль `a_child_sheet_is_reported_with_either_property_order`
(порядок, который использовал бэклог — тоже работает, чтобы правка не была
«искать в одном слоте»). Мутант «читать только первое свойство» — **убит**.

### 03-B5 — `(alternate …)`

Было: первый вариант берётся молча. Правка: `alternate_functions` в
`KicadSymbol`, диагностика при **двух и более** вариантах (один вариант — это не
выбор, а единственная функция пина; в библиотеках KiCad такие есть повсеместно).
По демо-корпусу: **17 срабатываний**, например

```
pin 6 (SDI) of U1 (CM5IO:LIS3DH) declares 2 alternate functions (SDA, SDO)
pin 10 (10) of J20 (antmicroTestPoints:Tag-Connect_TC2050…) declares 5
     alternate functions (ADBUS5, I2C_NC, JTAG_~{RESET}, SPI_NC, SWD_NC)
```

Тесты: `a_pin_with_several_alternate_functions_is_reported`, контроль
`a_single_alternate_function_is_not_reported`. Мутант «считать и один вариант
выбором» — **убит** (именно контролем).

### 03-B6 — `find_deep` берёт первый

Первая правка (считать `(project …)`) дала **372 ложных срабатывания на 90
реальных листах** и была отозвана. Замер по тем же 90 листам: **341** размещённый
символ перечисляет больше одного `(project …)` под `instances`, и **ни один** из
них не несёт своего блока `(symbol …)` на каждый путь — геометрия одна общая
или её нет вовсе. То есть «N sheet paths» — не неоднозначность, а норма, и
предупреждать о ней не о чем.

Правка: считаются **кандидаты геометрии** (`(symbol …)` под `instances`), и
диагностика срабатывает только когда их больше одного — тогда `find_deep` действительно
что-то выбросил. После правки на реальных листах **0 срабатываний**.

Тесты: `a_symbol_with_several_placement_blocks_says_the_rest_were_dropped`
(форма KiCAD 8: у каждого `(project …)` своя геометрия) и **два** контроля —
`a_symbol_listed_on_several_sheet_paths_with_one_placement_is_not_reported`
(измеренная норма) и `a_symbol_on_one_sheet_path_is_not_reported`.

### 03-D1 — лист без символов

Четыре из 19 шаблонов KiCad (`EuroCard160mmX100mm`,
`Hammond_1593K_Enclosure`, `mr_diagrams_small_parts`,
`mr_diagrams_large_parts`) — валидные проекты без символов по построению, и все
четыре падали с `kicad_sch contains no components`.

**Решение 03-D1 = вариант C**: импорт succeeds, пустота называется, проект
помечается `partial`, и `parity` не имеет права сказать «всё чисто» над
непрочитанной схемой. Вариант B был прямо назван в бэклоге как «тихая ложь»
(`PARITY OK` на пустой схеме) — его и не выбрали.

Правка: `Project.partial` + `Project::is_complete()`;
`ParityReport.schematic_incomplete` + включение в `is_clean()`.

По корпусу: два из четырёх проектов (у двух остальных имя листа не совпадает с
именем каталога, их скрипт подбора пары не находит) переходят с **exit 2 на
exit 1** и печатают 4 mounting hole каждый — 8 новых строк `mechanical`,
это и есть 32 → 40.

Тесты: `a_sheet_with_no_symbols_imports_as_an_explicitly_empty_project`,
контроль `a_sheet_with_symbols_is_complete`, и следствие
`parity_on_a_schematic_with_no_symbols_does_not_say_clean`.
Мутанты «вернуть жёсткую ошибку» и «выкинуть поле из `is_clean`» — **убиты**.

Существовавший тест `rejects_non_kicad_unterminated_and_componentless_schematics`
разделен на два: не-KiCAD и нетерминированная строка остались ошибками, а
пустой лист стал явным `import_diagnostics` + `partial`.

### 03-D2 — имя провисшего пина

Уже закрыто в волне A (`unconnected-(REF-PadN)` + диагностика `dangling pin`).
Проверено на 90 демо-листах: имя совпадает с тем, что пишет `kicad-cli`.
**Кода не менял.**

### 03-D5 / 03-D6

* **03-D5** (фильтр одночленных сетей) — фактически закрыт волной B: блок
  «single-member nets (03-B1)» в `pcb.rs` заменяет `if m.len() > 1` на проверку
  «пина нет pad'а на плате». Отдельного кода не потребовалось.
* **03-D6** (где искать дочерние листы) — **C**: текстовый импортёр остаётся,
  честная диагностика есть (после починки 03-B4 она наконец работает). Вариант A
  меняет публичную сигнатуру `parse_kicad_sch` и задевает зону 02; вариант B
  требует флага, который сегодня равносилен `Project::partial` из 03-D1.

---

## 2. T-06 — `is_auto_name` и `canonical_net_path`: мутанты убиты

`backlog-05` §Приоритет, T-06: обе функции держались только на пересказе кода.

| мутант | было | стало |
|---|---|---|
| **S07** `\|\| n.starts_with("N")` | SURVIVED | **KILLED** — `auto_names_and_net_paths_are_pinned` |
| **R20** `"/"` → `"/x"` | SURVIVED | **KILLED** — `pcb::tests::parity_rejects_ambiguous_sheet_paths`, `wave_a_pcb.rs::a_marked_footprint_that_also_has_a_schematic_pair_stays_clean`, `auto_names_and_net_paths_are_pinned` |
| **A12r** откатить path strip (регресс-guard самой правки 03-A12) | — | **KILLED** — `a_board_auto_name_with_a_leading_slash_still_matches_by_membership`, `auto_names_and_net_paths_are_pinned` |

Тест `auto_names_and_net_paths_are_pinned` фиксирует оба факта прямо:
`canonical_net_path("/a//b/") == "/a/b"`, `("a/b") == "/a/b"`, `("/") == "/"`,
`("") == "/"`; `is_auto_name` в auto-корзину кладёт `"/Net-(R1-Pad1)"`,
`"/unconnected-(R1-Pad2)"`, `"N12"` и **не** кладёт `"NET_NAME"`, `"N12V"`,
`"VIN"` — последнее и есть убийство S07.

## 3. T-07 — `Connector` исключён из компиляции: мутанты убиты

`backlog-05` T-07 говорил: «R30 (удаление `Connector` из списка) — BUILD-FAIL:
сайт немеряем, контракт непроверен». **Это неверно в обе стороны.**

* R30 в грубой форме **компилируется**. BUILD-FAIL даёт только *вторая* точка
  (match arm на `project.rs:597`, без неё match неэксплезивен).
* Удаление `Connector` **из первого списка** — измеримый сайт, и он убит.

| мутант | результат |
|---|---|
| **R30c** грубое удаление `Connector` из первого skip-списка | **KILLED** — `a_connector_on_two_floating_nets_adds_no_node_to_the_schematic` |
| **R30p1** match arm: `Connector` → резистор 1 мОм | **SURVIVED** |
| **R30p2** первый список пропускает `Connector` дальше | **KILLED** — `a_connector_on_two_floating_nets_adds_no_node_to_the_schematic` |
| **R30p3** список механических видов без `Connector` | **KILLED** — `a_connector_on_two_floating_nets_adds_no_node_to_the_schematic` |

**R30p1 выжил, и это не пробел теста, а измеримый факт о коде:** вторая точка
исключения **недостижима**. Первый skip-список (`project.rs:372-377`) отсекает
`Connector` раньше, чем управление доходит до match, поэтому арм
`ComponentKind::Connector => continue` — мёртвый код, и мутация в нём
эквивалентна. Контракт держит **первая** точка; вторая нужна только для
эксплезивности match. Это стоит записать, чтобы следующий аудит не потратил на
неё прогон.

Три теста:
* `a_connector_compiles_to_no_branch_and_does_not_join_its_nets` — мост между
  двумя сетями не появляется ни как ветвь, ни как склейка;
* `a_connector_on_two_floating_nets_adds_no_node_to_the_schematic` — **тот
  единственный тест, который убивает R30c/R30p2/R30p3**: у `Connector` с
  пустыми nets пины переписываются в `__open__…`, и если первый список его
  пропустит, схема gains два никем не используемых узла. Первый тест этот случай
  не видит — там сети уже существуют;
* `ground_and_power_symbols_are_skipped_but_still_carry_their_pin` — «пропускать
  всё с менее чем двумя пинами» правкой быть не может.

---

## 4. Где бэклог соврал (7 расхождений, все перепроверены measurement'ом)

1. **03-B4, «диагностики честные и сходятся с oracle» — неверно.** На реальном
   иерархическом проекте (`cm5_minima/CM5.kicad_sch`, `complex_hierarchy`)
   диагностика не срабатывает **никогда**: `child(sheet,"property")` возвращает
   `Sheetname`. Бэклоговый кейс использовал порядок свойств, который KiCAD не
   пишет. Это был blocker с молчаливым пропуском половины design'а.
2. **03-B6, «не воспроизведено на корпусе (0 случаев)» — неверно в обе стороны.**
   Случаев 341 на 90 реальных листах, но ни один не является неоднозначностью;
   исходная формулировка критерия («диагностика при `N > 1`») дала бы 372 ложных
   срабатывания. Критерий пришлось переформулировать: считать кандидатов
   геометрии, а не sheet paths.
3. **03-B3, `Sim.Pins` как прямой потомок символа — мёртвая гипотеза.** Все 78
   объявлений в stdlib KiCad 10 записаны как `(property "Sim.Pins" …)`. Правка
   «по образцу бэклога» не сработала бы ни на одном реальном файле.
4. **03-B2, `net_class` в `.kicad_pcb` — не существует.** Замер: **0** из 38
   реальных `.kicad_pcb` (19 шаблонов + 19 демо) содержат `(net_class …)`. С
   KiCad 7 net classes живут в `.kicad_pro` (`net_settings.classes`, JSON).
   Счётчик оставлен (legacy-файлы бывают), но это мёртвая ветка на современных
   данных.
5. **03-B2 на корпусе из 19 шаблонов не проверяем вовсе.** Ни одной зоны, ни
   одного via, ни одного segment: платы состоят из одних footprint'ов. Заявленное
   «проверено на 19 реальных платах» здесь неверно — пришлось взять 19
   разведённых демо-плат (765 зон, 10340 via, 65782 segment).
6. **03-A11, «маркер посреди wire» — конструкция не выдумана.** Наш первый текст
   диагностики утверждал, что такой маркер «KiCAD сам отвергает». Замер на
   `cm5_minima/CM5.kicad_sch`: **60 из 67** маркеров стоят именно на дальнем
   конце wire-stub, и `kicad-cli 10.0.6` называет ровно **7** `unconnected-(…)`
   нетов — те же 7, что открывает импортёр (разбиение на сети совпадает с oracle
   полностью: 5 многочленных нетов, 0 расхождений). Формулировка исправлена на
   «сидит на wire, а не на пине; сети не изменил» — и ничего больше.
7. **`sch-only` по корпусу — 19, а не 18** (задание говорило 18). BeagleBone 9 +
   RaspberryPi-HAT 5 + RaspberryPi-uHAT 5.

Плюс уточнение к 03-A13: в backlog-03 сказано «в oracle `kicad-cli` эти детали
тоже присутствуют в netlist». Проверено на 90 демо-листах: флаги встречаются
(148 `dnp yes`, 315 `in_bom no`, 28 `exclude_from_sim yes`), и импортёр теперь
их называет — то есть пункт не «в корпусе флагов нет», а «флаги есть, и они
игнорируются».

---

## 5. Решения для CHANGELOG

| ID | решение | вариант | чем оплачено |
|---|---|---|---|
| **03-D1** | лист без символов | **C** — импорт succeeds, `partial`, паритет не чист | 4 из 19 проектов KiCad больше не отказываются импортироваться; цена — новое поле `Project.partial` в JSON (serde-default, обратно совместимо) |
| **03-D3** | `dnp` / `in_bom` / `exclude_from_sim` | **A** — только диагностика | неверная симуляция остаётся, но названа; B разошёлся бы с netlist KiCad, C задел бы `compile()`/`to_netlist` (зона 02) |
| **03-D4** | обход графа `extends` | **B** — defence-in-depth + диагностика | S-правка, ложных срабатываний 0 на 90 реальных листах; A оставил бы hand-edited файлы молча терять пины |
| **03-D5** | фильтр одночленных сетей | **B**, уже реализован волной B | 91 % сетей — одночленные; фильтр уважает имя из 03-D2 |
| **03-D6** | дочерние листы иерархии | **C** — текстовый импортёр + честная диагностика | полноценная иерархия — роадмап; A меняет публичную сигнатуру `parse_kicad_sch` |
| **03-A13 (вторая половина)** | `on_board no` не требует корпуса | правило в `schematic_footprints` | деталь, которую KiCAD не ставит на плату, больше не даёт «footprint mismatch» |
| **03-B6** | переформулирован критерий | считать кандидатов геометрии, не sheet paths | 372 ложных срабатывания на 90 реальных листах → 0 |
| **T-06 / T-07** | тест вакуума закрыт | — | S07, R20, R30c, R30p2, R30p3 убиты; R30p1 — эквивалентный мёртвый код, зафиксирован |

Формулировки сообщений (версионируются, менять нельзя молча):
`"{n} deliberate no_connect marker(s) retained as open pins"` (без изменений) ·
`"{n} no_connect marker(s) sit on a wire rather than on a pin; they changed no
net"` · `"DNP: {ref} ({lib}) is not populated; it is still simulated"` ·
`"excluded from simulation: …"` · `"not on the board: …"` · `"not in the BOM:
…"` · `"pin {n}{name} of {ref} ({lib}) declares {k} alternate functions (…);
only the primary name is modelled"` · `"symbol {ref} ({lib}) is instantiated on
{k} sheet paths…"` → заменено на `"symbol {ref} ({lib}) carries {k} placement
blocks under `instances`; the first one was used and the others were
discarded"` · `"model-assumption: … pin roles taken from the symbol's own
Sim.Pins '…' (…), not from position"` · `"this sheet has no symbols; nothing to
import — …"` · `"unsupported hierarchy: child sheet '…' was not loaded by the
text-only importer"`.

---

## 6. Что осталось и что требует чужих файлов

### Требует `crates/schemkit-cli/src/main.rs` (зона 04) — **2 поля не печатаются**

`ParityReport` получил `schematic_incomplete: String` и
`board_unmodelled: Vec<String>`, но CLI собирает JSON и текст вручную
(`run_parity`, `main.rs:678-693`), поэтому новых полей в выводе нет.
Сейчас на `EuroCard160mmX100mm` видно `PARITY DIFFERENCES` и четыре
`mechanical:` строки, а **причину** — «схема не прочитана» — видно только
строкой выше, из `print_import_diagnostics`. Нужно:

```rust
// после блока mechanical_skipped, ~main.rs:578
if !r.schematic_incomplete.is_empty() {
    println!("schematic not fully imported: {}", r.schematic_incomplete);
}
if !r.board_unmodelled.is_empty() {
    println!("not modelled by the board reader ({}):", r.board_unmodelled.len());
    show(&r.board_unmodelled, "unmodelled:");
}
// и в json!(), ~main.rs:690
"schematic_incomplete": r.schematic_incomplete,
"board_unmodelled": r.board_unmodelled,
```

### Требует зоны 04 — 03-A15 (пустой входной файл)

`--inspect` на пустом `.txt` по-прежнему даёт exit 0 с
`{"components": [], …}`. `main.rs:594` (`is_kicad` по расширению) и код выхода —
не мои файлы. Для `.kicad_sch` / `.kicad_pcb` импортёры теперь дают внятную
ошибку (`expected one kicad_sch root`), для `.cir` — тишина; решение за зоной 04.

### Требует зоны 04 — 03-B4 (иерархия) целиком

Диагностика работает, но `parity` получает от текстового импортёра **только
корневой лист**: `--root-only` с предупреждением в stdout `parity` (критерий
03-B4, вторая половина) — это флаг CLI. Передавать `Path` в `parse_kicad_sch`
(вариант A решения 03-D6) меняет публичную сигнатуру и задевает зону 02.

### Требует зоны 04 — 03-A9 (`.kicad_sch.bak`)

Не в моём списке WC-05 и не в моих файлах: `is_kicad` смотрит только на суффикс.
Отмечено, чтобы не потерялось.

### Не закрыто, осознанно

* **03-A8 (O(n²) на wire-сегментах)** — не в WC-05. Замер из backlog-03 не
  перепроверялся: 5.7 s на 16 000 сегментах. Требует spatial index, это M.
* **Обход графа `extends`** — вариант C решения 03-D4, сознательно не делаем.
* **Классические ОУ с 5 видимыми пинами** (LM358/TL081/OPA134) → `Connector` —
  не в WC-05, нужен отдельный разбор supply-пинов.
* **Реальная иерархия** (загрузка дочерних листов) — роадмап, см. 03-D6.
* **`in_pos_files`** — флаг прочитан в `SymbolFlags` только потому, что он рядом
  с остальными; отдельной диагностики у него нет: на плату он не влияет, в
  отличие от `on_board no`. Считать это молчанием по аналогии с `smd` /
  `through_hole`, а не пробелом.

### Замечание для владельца `Project::partial`

Поле добавлено в публичную структуру с `#[serde(default)]` — старые `.skproj`
читаются, новые пишут лишний ключ. Если зона UI/CLI строит `Project` литералом,
ему понадобится `..Default::default()`; на момент сдачи `cargo build
--workspace` зелёный, значит никто не строит литерал.

---

## 7. Как это проверялось

* **Красный до правки.** `crates/schemkit-core/src/{kicad,pcb,project}.rs`
  восстановлены из `/tmp`-копии, поверх них наложены только новые публичные API
  (`partial`, `is_complete`, `pub is_auto_name`, `pub canonical_net_path`,
  `Pcb.unmodelled`, два новых поля отчёта), чтобы сьют собирался и падал по
  **поведению**, а не BUILD-FAIL. Результат: **15 из 30** тестов `wave_c_kicad`
  красные, по одному на каждый пункт WC-05:

```
a_board_auto_name_with_a_leading_slash_still_matches_by_membership   (03-A12)
a_child_sheet_is_reported_with_kicad_property_order                   (03-B4)
a_multi_unit_reference_past_twenty_six_units_keeps_its_letters       (03-A14)
a_no_connect_marker_that_sits_on_no_pin_is_not_counted                (03-A11)
a_part_marked_not_on_board_needs_no_footprint_and_says_so             (03-A13)
a_pin_with_several_alternate_functions_is_reported                    (03-B5)
a_potentiometer_without_sim_pins_says_its_roles_come_from_position    (03-B3)
a_sheet_with_no_symbols_imports_as_an_explicitly_empty_project       (03-D1)
a_symbol_with_several_placement_blocks_says_the_rest_were_dropped     (03-B6)
an_unresolved_extends_chain_says_so_instead_of_only_losing_pins       (03-A16)
auto_names_and_net_paths_are_pinned                                  (T-06)
copper_zones_vias_and_graphics_are_reported_as_unmodelled             (03-B2)
dnp_and_exclude_from_sim_are_reported_by_name                         (03-A13)
parity_on_a_schematic_with_no_symbols_does_not_say_clean              (03-D1)
sim_pins_decides_the_potentiometer_roles_over_position               (03-B3)
```

  Остальные 15 — контроли на ложные срабатывания, они зелёные по определению.
* **Мутации.** 13 проб из двух харнессов (`mutate.sh`, `mutate_wc05.sh`),
  каждая восстанавливает файл из эталонной копии и сверяет sha256 до/после.
  Итог: **12 убиты, 1 эквивалентный** (R30p1 — мёртвый код, см. §3),
  0 BUILD-FAIL, все три файла восстановлены (совпадающие sha256).
* **Корпус 19 шаблонов** — `net_diff` 26 → 26, `sch-only` 19 → 19,
  `pcb-only` 0 → 0, `dup_ref`/`unnamed_fp`/`fp_mismatch` 0 → 0,
  `mechanical` 32 → 40 (см. §1, 03-D1).
* **Корпус 90 демо-листов KiCad 10** (`/Library/Application Support/kicad/demos`) —
  ложных срабатываний новых диагностик: `extends` 0, `discarded` 0
  (после починки формулировки; было 372 до измерения), прочие все с
  настоящими именами деталей.
* **19 разведённых демо-плат** — 765 зон / 10340 via / 65782 segment теперь
  перечисляются.
* **Oracle `kicad-cli 10.0.6`** — на `cm5_minima/CM5.kicad_sch`: разбиение на
  сети совпало полностью (5 многочленных нетов, 0 расхождений), 7
  `unconnected-(…)` нетов против 7 маркеров, реально открывших пин.
* **Гейт.** `cargo test -p schemkit-core` — 425 passed / 0 failed.
  `cargo clippy -p schemkit-core --all-targets` — `^error` 0.
  `cargo build --workspace` — чисто. `rustfmt --edition 2024 --check` по моим
  четырём файлам — чисто (общий `cargo fmt --all` не запускался).
  `crates/schemkit-ui/gen` удалён.

## 8. Грабли, на которые стоит посмотреть следующему агенту

1. **`replacen` в тесте может молча ничего не сделать.** Один из моих деков
   переписывался по шаблону, который не совпал, и тест падал по другой причине.
   В `wave_c_kicad.rs` есть хелпер `replaced()`, который падает на no-op; все
   структурные переписывания идут через него.
2. **Харнесс мутаций восстанавливает файлы из эталонной копии — и она протухает.**
   Прогон, сделанный на устаревшей копии, выдал «B3 SURVIVED» при реальном
   KILL. `probe` сверяет sha256 до/после мутации, но не sha256 **эталона**;
   стоит сверять и его.
3. **`r#"…"#` и `(number …)` внутри `(name …)`.** KiCAD пишет `name` и `number`
   **соседями**; вложенный `(name "-" (number "1"))` даёт символ с нулём пинов и
   диагностику `unresolved symbol`, которая выглядит как дефект геометрии.
4. **`Device:R` в KiCAD вертикальный.** Library pin 1 `(0, 3.81)` при
   размещении в `(100, 100)` даёт pin `(100, 96.19)`, а не `(95, 100)`. Wire
   между двумя такими деталями вертикальный; горизонтальный дек соединит
   ничего — и тест упадёт не про то.