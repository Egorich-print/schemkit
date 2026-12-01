# Волна B — WB-01: пять дыр в `pcb::parity`

> Пункт: `docs/PLAN-next-mission.md` WB-01, источники `03-A4`, `03-A5`, `03-A6`,
> `03-A7`, `03-B1` (аудит `docs/audit/03-kicad-pcb.md`, бэклог
> `docs/plan/backlog-03-kicad.md`). Зона владения: `crates/schemkit-core/src/pcb.rs`
> + новый тест `crates/schemkit-core/tests/wave_b_parity.rs`. Чужие файлы не
> тронуты.

| файл | sha256 до | sha256 после |
|------|-----------|--------------|
| `crates/schemkit-core/src/pcb.rs` | `66e4fd9a8d606894ca35af93e6375ecfd780039cb6b7d0c6bd536b495b673693` | `d47cf5e0bbd5b4073083d40dc851aec7abcbac2ee55e5f24defa26569d6f72eb` |
| `crates/schemkit-core/tests/wave_b_parity.rs` | — (новый) | `f7c02ed147a23e135940d99d32ead4dbae481713bd0e8a8c89b8462522398136` |

Размер: `pcb.rs` 891 → 1217 строк (+340 / −14, из них −2 — правка существующего
теста под новое поле `Footprint`), тест — 700 строк. Зависимостей не добавлено.

---

## 1. Итог одной строкой

`schemkit parity` больше не молчит ни об одной из пяти вещей: земельная сеть
теперь сравнивается по разнице, а не по «совпало ли множество целиком»; дубль
reference на плате, footprint без `Reference`, замена корпуса и пин без pad'а
найдены и названы. Ложных срабатываний на корпусе из 19 плат KiCad 10 — **0**.

---

## 2. Что было не так (замер, а не пересказ бэклога)

Все пять пунктов воспроизведены на синтетических деках, которые лежат в тесте
дословно. «До» снято одним и тем же бинарником на одном снапшоте дерева;
единственное отличие между прогонами — `pcb.rs`
(`66e4fd9a…` против `d47cf5e0…`).

Полный файл `red-before.txt` (временный зонд на старом API, удалён после
фиксации):

```
running 5 tests
test wb01_a6_unnamed_footprint ... ok
test wb01_a4_ground_net ... FAILED
test wb01_a5_duplicate_reference ... FAILED
test wb01_a7_footprint_swap ... FAILED
test wb01_b1_single_member_net ... FAILED

---- wb01_a4_ground_net stdout ----
A4: net_diff=2 [NetDiff { net: "0 (ground/unnamed net)", only_schematic:
["R1.2", "R2.2", "R3.2"], only_pcb: [] }, NetDiff { net: "GND (ground/unnamed net)",
only_schematic: [], only_pcb: ["R1.2", "R2.2"] }]
assertion `left == right` failed: A4: expected one difference
  left: 2
 right: 1

---- wb01_a5_duplicate_reference stdout ----
A5: is_clean=true pcb_only=[] schematic_only=[]
A5: a duplicate reference must not be clean

---- wb01_a7_footprint_swap stdout ----
A7: is_clean=true net_diff=[]
A7: swapping the package of every part must be caught

---- wb01_b1_single_member_net stdout ----
B1: is_clean=true net_diff=[]
B1: a pin with no pad on the board must be reported

test result: FAILED. 1 passed; 4 failed
```

(зонд `wb01_a6` проходил, потому что проверял только `!is_clean()`, а этот флаг и
до правки был false — из-за `sch-only: R1`; настоящий дефект A6 — footprint не
**назван**, и его pad'ы втекали в отчёт как `.1`; это видно в основном тесте,
который до правки не компилировался: `no field unnamed_footprints on type
ParityReport`).

### 03-A4 — земельные/автоимённые сети «всё или ничего`

Истина в деке — **одно** отличие: pad `R3.2` на плате отсутствует.
`pcb.rs` сравнивал множества через `pool_pcb.iter().position(|(_, pm)| pm == m)`,
то есть требовал полного совпадения. На той же паре на реальном шаблоне
`RaspberryPi-HAT`:

| | `net_diff` | перечислено пинов | из них ложных |
|---|---:|---:|---:|
| до | 6 | 18 | **16** |
| после | 5 | 2 | 0 |

Было:

```
net 0 (ground/unnamed net)   only in schematic: C1.2 J1.14 J1.20 J1.25 J1.30 J1.34 J1.39 J1.6 J1.9 U1.4
net GND (ground/unnamed net) only on the board:  J1.14 J1.20 J1.25 J1.30 J1.34 J1.39 J1.6 J1.9
```

Стало:

```
net 0 ↔ GND (ground/unnamed net) only in schematic: C1.2 U1.4
```

`C1` и `U1` — ровно те две детали, которых на плате нет (они же в `sch-only`),
то есть правда наконец напечатана, а 16 пинов, которые на обеих сторонах,
перестали быть частью «расхождения».

### 03-A5 — дубль reference на плате

Два footprint'а, оба `Reference "R1"` (разные библиотеки, разные стороны), против
схемы с одним `R1`: `is_clean=true`, `pcb_only=[]`, `schematic_only=[]` —
`PARITY OK`, exit 0. `base_ref`-фолбэк (`pcb.rs:460-472`) матчил второй корпус
первым, и дубль не доходил ни до одной категории. Переименование второго в `R2`
(дека `dup3` из бэклога) давало `pcb-only: R2` — то есть видно становилось
только тогда, когда дубль переставал быть дублем.

### 03-A6 — footprint без свойства `Reference`

`(property "Value" "5.1K")` и pad на `/in`, без `Reference`. Старый код
пропускал такой корпус в сравнении ссылок (`reference.is_empty()`), но **не** в
сборе членства сетей — и pad попадал в отчёт как `.1`:

```
net in  only in schematic: R1.1
        only on the board: .1
```

Деталь стоит на плане, стоит на меди, и в отчёте у неё нет даже номера.

### 03-A7 — назначение footprint не сверялось

`parity()` получает импортированный `Project`, а `ProjectComponent` не хранит
свойство `Footprint` символа, поэтому сравнивать было нечем. Замена
`Resistor_SMD:R_0402` → `R_0603` на плате — `is_clean=true`, `net_diff=[]`.

### 03-B1 — одночленные сети

`if m.len() > 1` с обеих сторон. Пин, который схема оставила висящим
(`unconnected-(R1-Pad2)`), а на плате для которого **нет pad'а**:

```
B1: is_clean=true net_diff=[]
```

Кейс «плата, у которой `S1.3` не припаян», из аудита K-13, — то же самое.

---

## 3. Что изменено в коде

### Новые поля `ParityReport` (все — с именами, ни одного молчаливого числа)

| поле | формат | влияет на `is_clean()` | пункт |
|------|--------|:---:|-------|
| `duplicate_board_reference` | `R1 (2 footprints: Resistor_SMD:R_0402 on F.Cu, Capacitor_SMD:C_0402 on B.Cu)` | да | A5 |
| `unnamed_footprints` | `Resistor_SMD:R_0402 at 10,10` | да | A6 |
| `footprint_mismatch` | кортеж `(ref, схема, плата)`, как `value_mismatch` | да | A7 |
| `footprint_unassigned` | `U5 (the board has Package_SO:SOIC-8, the schematic assigns no footprint)` | да | A7 |

`net_diff` по-прежнему остаётся единственным каналом для сетевых расхождений
(A4, B1) — печатающий код `main.rs` править для них не нужно.

### Новые поля `Footprint`

`at: (f64, f64)` (координаты `(at …)`) и `layer: String` — без них безымянный
корпус и дубль нечем назвать; `pad_numbers: Vec<String>` — номера **всех** pad'ов,
включая несетевые: несетевой pad значит «пин открыт с обеих сторон», а его
отсутствие значит «пина на плате нет». `library` из WA-08 оказался ровно тем, с чем
сравнивается свойство `Footprint` схемы.

### Сопоставление земельных/автоимённых сетей (A4)

Три прохода вместо одного сравнения «равно ли множество»:

1. совпадающие имена — как было, через `difference()`;
2. одинаковое членство — снимается молча (это и есть «ничего не изменилось»);
3. **лучшее перекрытие**: пары, делящие не меньше половины пинов
   (`shared * 2 >= union`), жадно, от лучшего к худшему, с детерминированной
   сортировкой по (доля, имя схемы, имя платы). Разница такой пары печатается как
   разница: `net 0 ↔ GND (ground/unnamed net) only in schematic: R3.2`;
4. что не нашло пары — по-прежнему целиком, как было.

Порог ½ — единственное новое число в правке; смысловой смысл: «сеть совпадает,
если половина её пинов на обеих сторонах». На корпусе он даёт 0 ложных пар и −3
`net_diff` (см. §5).

### Одночленные сети (B1)

Одночленная сеть земельного/автоимённого класса больше не «сравнивается как сеть»
(и не может: KiCAD зовёт её `unconnected-(R1-Pad2)` или `Net-(R1-Pad2)`,
SchemKit раньше звал `N12`). Сравнивается **состояние пина**: одночленная схема
даёт «пин открыт», плата даёт «pad есть» / «pad есть и на сети» / «pad'а нет».
Расхождение одно — «пин открыт, а pad'а на плате нет»:

```
net unconnected-(R1-Pad2) (no pad on the board)
   only in schematic: R1.2
```

Три guard'а, без которых это превратилось бы в 91 % мусора:

* имя с **объявленным** именем (`spare`) уходит в старую ветку «сравнить по
  имени» — иначе каждое расхождение печаталось бы дважды;
* деталь, которой на плате нет вообще, — это `schematic_only`, а не «нет pad'а»
  (иначе BeagleBone получил бы 9 дублей одной и той же правды);
* footprint без `Reference` не может быть приписан ни к одному пину (иначе
  обратно всплывает `.1` из A6).

Обратное направление («пин на схеме на сети, pad на плате открыт») уже ловилось
сравнением именованных сетей — новой проверки для него нет и не нужно;
регрессия на это есть в тесте.

### Назначение footprint (A7)

Две новые публичные функции, потому что `parity()` физически не видит свойство
`Footprint` символа:

```rust
pub fn schematic_footprints(text: &str) -> Result<Vec<(String, String)>, String>
pub fn parity_with_footprints(project: &Project, pcb: &Pcb,
                              schematic_footprints: &[(String, String)]) -> ParityReport
```

`schematic_footprints` обходит **прямых потомков корня** `kicad_sch` — именно
это отсекает `lib_symbols`, где лежат заглушки `Reference "R"` / `Footprint "~"`
(иначе в отчёт уехали бы десятки пустых сравнений; отдельный тест).
Многоединичные символы сворачиваются на базовую ссылку; если юниты назвали
разные корпуса, приходят одной строкой через `|` — расхождение видно, а не
разрешено молча. `~` и пустая строка = «не назначено».

`parity_with_footprints` = `parity` + четыре записи. `parity()` остаётся
нетронутым и для обратной совместимости (его вызывают `main.rs` и
`tests/audit_gaps.rs` — ломать их нельзя, у них чужой владелец).

---

## 4. Тесты

`crates/schemkit-core/tests/wave_b_parity.rs`, **18 тестов**, все зелёные; до
правки файл не компилировался (`no field duplicate_board_reference`,
`unresolved import parity_with_footprints`), поведенческий «красный» зафиксирован
зондом выше.

| тест | пункт |
|------|-------|
| `a_ground_net_missing_one_pin_is_a_difference_of_one_pin` | A4, главный кейс |
| `a_ground_net_with_an_extra_board_pin_is_a_difference_of_one_pin` | A4, обратное направление |
| `an_unrelated_ground_net_is_still_reported_as_a_whole` | A4, порог не превращается в «всё со всем» |
| `a_duplicate_board_reference_is_reported_with_both_footprints` | A5 (`dup2`) |
| `two_different_references_are_not_a_duplicate` | A5 (`dup3`) |
| `a_unit_letter_pair_is_not_a_duplicate_board_reference` | A5 + WA-08: `U1A` + `U1` — не дубль |
| `a_footprint_without_a_reference_is_named_instead_of_skipped` | A6 (`noref`) |
| `a_swapped_package_is_a_named_footprint_mismatch` | A7 (`footswap`) |
| `every_swapped_package_of_a_design_is_reported` | A7, приёмка «замены у всех деталей» |
| `a_part_the_board_carries_without_a_schematic_assignment_is_reported` | A7, `~`/пусто |
| `an_unassigned_symbol_that_is_absent_from_the_board_is_not_a_difference` | A7, без ложных на корпусе |
| `library_placeholders_are_not_compared_against_the_board` | A7, `lib_symbols` |
| `an_unconnected_pin_without_a_pad_on_the_board_is_reported` | B1, `dup`-кейс `s1` |
| `an_unconnected_pin_with_an_open_pad_on_the_board_stays_clean` | B1 |
| `an_unconnected_pin_named_the_older_kicad_way_is_not_a_difference` | B1, `Net-(…)` против `unconnected-(…)` |
| `a_no_connect_pin_does_not_become_a_missing_pad` | B1, кейс Arduino/stm32f100 |
| `a_pad_moved_from_open_onto_a_real_net_is_still_reported` | B1, обратное направление |
| `a_labelled_single_pin_net_is_still_compared_by_name` | B1, именованная одночленная сеть |

Регрессии волны A, которые обязаны остаться зелёными, зелёные:
`wave_a_pcb.rs` 5/5, включая
`a_mechanical_unit_letter_does_not_hide_the_real_part_it_shares_a_base_with`
(механические корпуса по-прежнему отсекаются **по точному** reference, и
`mechanical_skipped` не входит в `is_clean()`); `audit_gaps.rs` 12/12, включая
проверку «`Net-(R1-Pad2)` со схемы сопоставляется по членству» — единственное
место, где сопоставление многочленных автоимённых сетей по-прежнему обязано
работать.

---

## 5. Замер на корпусе: 19 плат KiCad 10

`/Applications/KiCad/KiCad.app/Contents/SharedSupport/template/*/*` — тот же
корпус, что использовала WA-08, тот же бинарник, различается только `pcb.rs`.

| плата | `pcb_only` до/после | `sch_only` | `net_diff` до → после | `mech` | `dup` | `unnamed` |
|-------|---:|---:|---:|---:|---:|---:|
| RaspberryPi-HAT | 0 → 0 | 5 | **6 → 5** | 4 | 0 | 0 |
| RaspberryPi-uHAT | 0 → 0 | 5 | **6 → 5** | 4 | 0 | 0 |
| BeagleBone-Black-Cape | 0 → 0 | 9 | **13 → 12** | 4 | 0 | 0 |
| остальные 16 | 0 → 0 | 0 | 4 → 4 | 27 | 0 | 0 |
| **ИТОГО** | **0 → 0** | 19 | **29 → 26** | 39 | **0** | **0** |

Счётчики `pins on nets`, `pads on nets`, `unnamed nets` не сдвинулись ни на одной
плате (проверено на трёх: RPi-HAT 53/40/(2,1), BeagleBone 117/92/(5,1), Nucleo
76/76/(1,1)) — в членство сетей ничего не добавилось и ничего не ушло.

Новые категории на корпусе дают ровно **0** записей, и это проверено отдельно
перебором всех 19 досок: дублей нет, безымянных корпусов нет, ложных
`footprint_unassigned` нет.

### A7 в масштабе: замена корпусов у всех деталей

Замер через `schematic_footprints` + `parity_with_footprints` (временный харнесс,
удалён):

| | значение |
|---|---:|
| размеченных символов на 15 сравнимых платах корпуса | 63 |
| расхождений на неизменённом корпусе | **0** |
| расхождений после замены **каждого** корпуса | **44** |
| «деталей схемы, которых нет на плате» (63 − 44) | 19 |
| `footprint_unassigned` / `duplicate_board_reference` / `unnamed_footprints` | 0 / 0 / 0 |

19 = 9 (BeagleBone) + 5 + 5 (RPi-HAT/uHAT) — ровно те символы, у которых нет
footprint'а на плате, поэтому сравнивать нечего. Каждая деталь, которая есть на
плате, названа: 44 из 44.

На фикстуре репозитория `Polivoks-Next-V4.kicad_sch` (синтезированная плата из
собственных свойств `Footprint` и сетей схемы):

| | значение |
|---|---:|
| размеченных символов | **104** |
| footprint'ов на синтезированной плате | 101 |
| расхождений до / после замены всех корпусов | **0 / 101** |

104 — то же число, что в бэклоге («104 fp, 89 net'ов»), так что цифра
аудита подтверждается, а не воспроизводится по памяти. Разница 104 − 101 = три
ссылки (`U1`, `U2`, `U4`), которых в `Project` нет дословно: на иерархическом
листе импортёр называет их иначе. Это ограничение **моего харнесса-генератора**,
не проверки: сама проверка ключуется по ссылкам платы и от `Project` не зависит.

---

## 6. Решения, которые пришлось принять (в CHANGELOG — ваш черновик)

1. **A7 разделён на две функции, а не изменён в `parity()`.** Свойство
   `Footprint` живёт в `ProjectComponent`, а это `project.rs`/`kicad.rs` — чужая
   зона; менять сигнатуру `parity()` нельзя, её держат `main.rs` и
   `tests/audit_gaps.rs`. Поэтому `parity()` не менялся, а рядом появились
   `schematic_footprints()` и `parity_with_footprints()`.
2. **`footprint not assigned` выводится только для деталей, которые плата
   несёт.** Бэклог просит сообщать про каждое размеченное свойство `~`, но
   замерено: размеченных символов на BeagleBone 2 из 11 (остальные 9 — на
   схеме и правильно отсутствуют на плате), на RaspberryPi-HAT 1 из 6. Отчёт по
   всем даёт 19 ложных записей на корпусе и `exit 1` на готовых шаблонах KiCad.
   Молча не бросать тоже нельзя, поэтому условие — «символ без назначения И
   деталь есть на плате» (тогда KiCAD удалил бы её при обновлении платы из
   схемы, это настоящая ошибка), и это попадает в `is_clean()`.
3. **Одночленные сети сравниваются по пину, а не по имени.** Решение 03-D5-B
   («фильтр должен уважать имя») исполнимо только через 03-D2, а WA-07 дал
   одночленным сетям имя `unconnected-(REF-PadN)`; имя **содержит пина**, но
   KiCAD 6/7 пишут тот же пин как `Net-(REF-PadN)` (замерено: 32 таких сетей на
   Edgeberry, 61 на Nucleo, и оба набора сходятся с импортёром дословно).
   Сравнение по имени дало бы ложные расхождения на 4 платах корпуса (6 pad'ов);
   сравнение по пицу даёт 0.
4. **Порог спаривания земельных сетей — половина пинов.** На корпусе это −3
   `net_diff` и 0 ложных; альтернатива «любое пересечение» связала бы сеть из
   20 пинов с сетью из 2, общих 1.
5. **Безымянный footprint не участвует в членстве сетей.** Иначе он продолжает
   ронять `.1` в отчёт (это и было измерено в «до»). Цена: его pad'ы не
   сравниваются ни с чем — их нечем сравнивать; вместо этого корпус назван
   библиотекой и координатами.
6. **`unnamed_schematic`/`unnamed_pcb` не меняли смысл** (это «земельные и
   автоимённые сети с более чем одним участником»). Одночленные теперь
   считаются отдельно — как расхождение или как «пин открыт с обеих сторон».
7. **`is_clean()` не считает «пин открыт с обеих сторон» расхождением** — так же,
   как `mechanical_skipped`: отсутствие соединения по замыслу не дефект.

---

## 7. Что осталось за WB-01

* **Печать в CLI — зона `main.rs`/`results.rs`.** Библиотека всё нашла и
  назвала, но `run_parity` не печатает четыре новых поля. Точное место — после
  блока `mechanical footprints skipped` в `crates/schemkit-cli/src/main.rs:533`:

  ```
  duplicate board references (N):   r.duplicate_board_reference
  unnamed footprints (N):           r.unnamed_footprints
  footprint mismatch (N):           r.footprint_mismatch  (ref / schematic=… board=…)
  footprint not assigned (N):       r.footprint_unassigned
  ```
  и те же ключи в JSON-документе рядом с `"mechanical_skipped"`. Пока их нет:
  * `dup2` — `PARITY DIFFERENCES` и **exit 1**, но текст пуст (детект есть,
    показать нечего);
  * `noref` — показан как `sch-only: R1` + `net path /in`, безымянный корпус не
    назван;
  * `footswap` — **всё ещё `PARITY OK`**, потому что CLI не вызывает
    `parity_with_footprints`. Нужна ровно одна строка:
    `let fp = schematic_footprints(&sch_text)?; let r = parity_with_footprints(&project, &pcb, &fp);`
    (`sch_text` в `run_parity` уже в руках).
* **`attr`/`dnp`/`in_bom` схемной стороны** — `03-A13`, зона `kicad.rs`. Проверка
  назначения корпуса это не заменяет: деталь с `(on_board no)` без назначенного
  footprint, но присутствующая на плате, будет названа — и это правильно.
* **`K-11` (зоны/полигоны), `K-14`, `K-15`** — вне параритета.
* **Детект, которого по-прежнему нет и который я не добавлял:** board-pad с
  номером, которого нет на символе (на плате 3 pad'а, в схеме 2 вывода), — это
  расхождение числа выводов, а не паритет; и `zone`-связность, о которой
  говорит K-11.

## 8. Что я НЕ трогал, но считаю дефектом в чужих файлах

* **`crates/schemkit-core/src/project.rs` / `kicad.rs`:** `ProjectComponent` не
  хранит `Footprint`. Пока это так, проверку назначения корпуса нельзя сделать
  частью `parity()` — приходится второй раз разбирать `.kicad_sch` в `pcb.rs`
  (~40 строк ходьбы по `Sexpr`, зависимость от `parse_sexprs`). Одно поле
  `#[serde(default)] pub footprint: String` в `ProjectComponent` + заполнение в
  импортёре убрали бы его и дали `parity()` полную картину без второго парсера.
  Мешает только владелец файла; я не правлю.
* **`kicad.rs:1717-1739`:** dangling-пин получает `unconnected-(REF-PadN)`, но
  одноимённый **pad на плате** может называться иначе, если библиотечный вывод
  имеет имя (`unconnected-(D1-A-Pad1)` против `unconnected-(D1-Pad1)` — такой
  кейс закрыт тестом в `wave_a_kicad.rs`, так что это уже согласовано).
* **Настоящую плату Polivoks для замера A7 использовать не удалось — и виноват
  не SchemKit.** Пара `Polivoks-Next-V4-audited-2026-09-04.kicad_sch` (385 КБ) +
  `Polivoks-Next-V4-synchronized.kicad_pcb` (7.9 МБ) лежит в
  `~/Documents/Codex/2026-09-04/new-chat/outputs/`, и **чтение оттуда виснет**:
  и `cp`, и `head -c 200000` на файле в 385 КБ не вернулись за 45 с и 200 с
  соответственно (файл виден в `ls` с полным размером, то есть это не
  Permissions, а stalls тома — облачное хранилище). Первая версия этого отчёта
  утверждала, что «parity на 7.9-МБ плате не завершается за 5 минут»; замер был
  сделан на копии в 0 байт, то есть мерил не `parity`, а зависшее копирование.
  Замер A7 сделан на фикстуре репозитория и на 19 шаблонах KiCad — их A7 и
  показывает.