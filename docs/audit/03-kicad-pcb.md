# 03 — Аудит импорта KiCAD и паритета schematic ↔ PCB

Дата: 2026-09-29. Канонический путь: `/Volumes/Netac_SSD/ai-workstation/Projects/schemkit`.
Workspace без `.git`, поэтому «до/после» измеряется по исходникам, тестам и независимым
oracle-командам. Правлены **только** `crates/schemkit-core/src/kicad.rs` и
`crates/schemkit-core/src/pcb.rs` (зона владения агента `03`).

Toolchain: `rustc 1.98.0`, `cargo 1.98.0`, `kicad-cli 10.0.6`, macOS arm64.
Базовая линия перед правками: 232 core + 5 CLI + 5 Polivoks + 2 plot + 11 UI.
После правок: 256 core + 7 CLI + 5 Polivoks + 4 plot + 12 UI — рост дали другие
агенты; мои 8 новых тестов входят в эти 256.

---

## 1 Метод и измерения

Ключевая находка по методу: **`kicad-cli 10.0.6` есть в системе**, поэтому связность
проверялась не «на глаз», а против настоящего netlist-экспорта KiCAD.

1. **Oracle на фикстуре.** `kicad-cli sch export netlist --format kicadsexpr` для
   `tests/fixtures/Polivoks-Next-V4.kicad_sch` (KiCAD 10, generator_version 10.0):
   **88 netlist-сетей = 61 многопиновая + 27 `unconnected-(...)`**.
   Разбиение SchemKit: **61/61 совпадение, 27/27 `no_connect` совпадение, 0 расхождений**.
   Сравнение шло по *разбиению* (партиции REF.pin), а не по именам, с нормализацией
   power-символов (`#PWR*`), синтетических рельс (`VP12V/VN12V/VP5V`) и unit-букв (`U1A→U1`).
2. **Мутационные кейсы.** Фикстура разбирается s-expression'ом, из неё вырезаются/добавляются
   placed symbols, wires, junctions, no_connect, labels; результат пишется обратно как
   `Polivoks-Next-V4.kicad_sch` (имя файла обязано совпадать с `(instances (project "…"))`,
   иначе `kicad-cli` отказывается грузить лист). Каждый кейс прогоняется через оба
   импортера и сравнивается. Прогнано 40+ кейсов; все совпали.
3. **Независимая реализация геометрии.** `place_pin` продублирован на Python
   (flipY → rotate → mirror) и сверена с `pin_pts` SchemKit на всех компонентах фикстуры:
   **155/155 совпадение, 0 расхождений** (из 164 размещённых символов 155 попали в разбор `pin_pts`). В связке с п.1 это доказывает, что и
   `place_pin`, и ADR-001 корректны.
4. **Паритет в масштабе.** `.kicad_pcb` синтезируется из netlist-экспорта KiCAD
   (104 footprint'а, 89 net'ов), затем в него вносятся точечные расхождения.
   Чистая пара: `is_clean = true`, 104/104 reference, 251 schematic pin, 278 board pad,
   47/47 auto-named net'ов с каждой стороны.
5. **Минимальные `.kicad_sch` в `/tmp`** — для негативных случаев, которые нельзя
   выразить мутацией фикстуры (extends, дубликаты pin number, `bus_entry`, unnamed diode).

---

## 2 Findings

| ID | severity | ФАЙЛ:СТРОКА | что не так | доказательство | исправлено |
|---|---|---|---|---|---|
| K-01 | major | `kicad.rs:733-743` (прежний код) | Placed pin, у которого нет пары в `lib_symbols`, **молча удалялся** (`if !lib_pins.is_empty() && libp.is_none() { continue }`), даже если сам instance нёс координаты. Любой символ с `(extends "Base")` (наследованные пины живут в родителе) терял их вместе с connectivity. | `extends`-кейс: `U1` при `pin_pts` = `[[105.0,100.0]]`, 1 pin из 2, **0 диагностик**. `kicad.rs:3056` | **да** — `kicad.rs:735-760`: приоритет у координаты instance; `libp` даёт только имя/тип/длину. Регресс `placed_pins_survive_an_incomplete_library_definition` |
| K-02 | major | `kicad.rs:733` (прежний код) | `lib_pins.iter().find(\|lp\| lp.num == num)` возвращал **первый** lib pin для каждого вхождения номера. Символы с `duplicate_pin_numbers_are_jumpers` (solder jumper, net-tie pads) схлопывались в одну точку и **замыкались**. | `Device:Jumper` с двумя pin `"1"`: `pin_pts = [[94.92,100.0],[94.92,100.0]]`, оба на net `0` — jumper «проводом» замкнут на землю. `kicad.rs:3092` | **да** — `kicad.rs:735,745-748`: `claimed_lib_pins` выдаёт каждому placed pin свой lib pin. Регресс `repeated_pin_numbers_keep_their_own_geometry` |
| K-03 | major | `kicad.rs:1196` (прежний код) | Фолбэк «диод по позиции» был `vec![0,1]`, но в библиотеке KiCAD катод — **pin 1** (`Device:LED`: `1=K, 2=A`; `Diode:BAV99`: `1=K`). Символ диода без имён пинов получал **развёрнутый диод без диагностики**. | `classify_pins("Device:D_Schottky","D1",…)` c pin names `["1","2"]` → order `[0,1]` = (K,A). `kicad.rs:3200` | **да** — `kicad.rs:1198-1211`: order `[1,0]` + диагностика `model-assumption`. Регресс `an_unnamed_diode_symbol_follows_the_kicad_pin_convention` |
| K-04 | major | `kicad.rs:1760-1764` (прежний код) | Два placed symbol'а с одинаковым `Reference` **и одинаковым `unit`** получали один и тот же id: `R1A` и `R1A`. Любой id-keyed lookup ниже по стеку молча терял один компонент; никакой диагностики. | Кейс: `components = ["R1A","R1A"]`, `0 диагностик`. `kicad.rs:3119` | **да** — `kicad.rs:1850-1862`: `taken_ids` + суффикс `_2`, диагностика `duplicate reference`. Регресс `duplicate_references_get_unique_ids_and_a_diagnostic` |
| K-05 | minor | `kicad.rs:1260-1263` (прежний код) | `bus_entry` не попадал в список неподдерживаемой bus-connectivity. Схема, рисующая **только** bus entries (типичный bus-driven design), импортировалась как обычная wire-схема **без единого сообщения**. | Кейс `bus_entry` без bus: `1 диагностика` до (про bus segment) и ни одной про entry; после — `unsupported connectivity: 1 bus entry node(s) were not imported`. `kicad.rs:3007` | **да** — `kicad.rs:1306-1311`. Регресс внутри `unsupported_hierarchy_and_bus_connectivity_are_reported` |
| K-06 | minor | `kicad.rs:1306-1314` (прежний код) | Диагностика `hidden {etype} pin … is not connected: the importer does not resolve hidden pins` была **фактически неверной**: hidden pin геометрически разрешается из `lib_symbols` и подключается как обычный. Инструмент врал пользователю, что сеть «исчезает». | Кейс: hidden `power_in` pin 4 на U1, подключён к GND → `nets = […, "0"]`, при этом текст диагностики утверждает «is not connected». `kicad.rs:3146` | **да** — `kicad.rs:1352-1370`: две честные формулировки (пин размещён → «invisible on the sheet … verify by hand»; не размещён → «could not be placed»). Регресс `hidden_pins_report_what_actually_happened` |
| K-07 | minor | `kicad.rs:1899` (новое) | Скрытый supply-pin, оказавшийся **единственным** пином на своей сети, не отслеживался: в KiCAD это «висящее» питание, и на листе его не видно. | Кейс: hidden pin 4 на U1, ground-symbol уведён → net из одного пина, `0 диагностик` | **да** — `kicad.rs:1895-1906`: подсчёт участников сети после построения компонентов. Тот же регресс |
| K-08 | minor | `kicad.rs:1255-1263` (прежний код) | Двухпиновый символ, чей lib_id ничего не говорит, моделировался **только по первой букве reference** — молча. `Custom:Varistor`, аннотированный `R5` со значением `14V`, становился резистором на **14 Ом**. | `classify_pins("Custom:Varistor","R5","14V")` → `Resistor`, `value=14`, `0 диагностик`. `kicad.rs:3225` | **да** — `kicad.rs:1255-1280`: модель та же, но решение фиксируется диагностикой `model-assumption` («chosen from the reference prefix 'R5' alone»). Стандартные `Device:R/C/L/D` не затронуты (срабатывает lib_id-ветка раньше). Регресс `a_reference_letter_only_guess_is_reported` |
| K-09 | minor | `pcb.rs:95-101` (прежний код) | `(net <code>)` без имени читался как «последний atom» → **код сети становился её именем**, и `Pcb.pads` получал фиктивный net `7`. `(net 0 "")` (KiCAD «unconnected») давал запись с пустым именем, хотя pad без `(net …)` не давал ничего — две разные формы одного и того же. | `pcb.rs:778`: pads `= [("1","/mid"),("3","7")]`; после фикса `= [("1","/mid")]` | **да** — `pcb.rs:95-110`: имя берётся только при непустом последнем atom'е и при наличии кода-числа отдельно. Регресс `a_pad_net_without_a_name_is_not_a_net` |
| K-10 | minor | `kicad.rs:38-41` | UTF-8 BOM (частый артефакт windows-редакторов) ломал head атома → `expected kicad_sch root` на валидном файле. | `printf '\xef\xbb\xbf(kicad_sch …)'` → `ERR: expected one kicad_sch root`; после фикса импорт проходит | **да** — `kicad.rs:41`. Регресс `a_utf8_byte_order_mark_is_tolerated` (покрывает и `pcb.rs`, он делит парсер) |
| K-11 | minor | `pcb.rs:68-115` | `.kicad_pcb` reader читает **только** верхнеуровневые `net` и `footprint`. `zone`, `filled_polygon`, `gr_line`, `segment`, `via`, `net_class` не читаются и **не сообщаются**. Для проверки паритета это безопасно (связность всё равно задаётся net'ами и pad'ами), но плата, у которой связность держится только на полигоне, неотличима от платы без него. | `.kicad_pcb` с zone+`filled_polygon`+`segment`+`via` → `nets=["","GND"]`, 1 footprint; ни одна из конструкций не упомянута ни в одном выводе. | **нет** — фиксируется как пробел (см. §5) |
| K-12 | major | `pcb.rs:301-565` | Паритет **не сверяет назначение footprint**: библиотека/корпус платы не парсится вообще, свойство `Footprint` схемы не читается. Замена `Resistor_SMD:R_0402` на `R_0603` у всех 104 корпусов даёт `PARITY OK`. | Синтезированная плата 104 fp, `R_0402→R_0603` во всех: `net_diff=0, value_mismatch=[], is_clean=true` | **нет** — фиксируется как пробел (см. §4) |
| K-13 | minor | `pcb.rs:405,424` | Сети из одного участника отбрасываются (`if m.len() > 1`) с обеих сторон: «висящий» пин схемы и неподключённый pad платы в отчёт не попадают. Это by design (иначе 27 `no_connect` давали бы 27 шумных diff), но означает, что **однопиновая сеть не проверяется вообще**. | Плата, у которой `S1.3` (в схеме `no_connect`) не соединён: `net_diff=0` | **нет** — осознанный компромисс, документирован |
| K-14 | minor | `kicad.rs:663-684` | Читаются `Reference`, `Value`, `Sense` и **все** property в `model_properties` (верхний регистр), но `Footprint`, `Datasheet`, `Description`, `ki_keywords`, **`Sim.Device` / `Sim.Type` / `Sim.Pins`** игнорируются. Фикстура явно декларирует `Sim.Pins "1=r0 2=wiper 3=r1"` и `Sim.Type "POT"` для `RV2`, а роль пинов выводится из позиции. | `RV2` в фикстуре: `Sim.Type "POT"`, `Sim.Pins "1=r0 2=wiper 3=r1"`; импортёр их не читает (совпадает с общепринятой нумерацией, поэтому на этой фикстуре безопасно) | **нет** — фиксируется как пробел |
| K-15 | minor | `kicad.rs` (весь файл) | `in_bom`, `dnp`, `exclude_from_sim`, `fields_autoplaced`, `on_board`, `in_pos_files` не читаются. Деталь с `(dnp yes)` импортируется и участвует в расчёте как обычная. | В фикстуре 164×`(dnp no)`, 4×`(in_bom no)`; grep по `dnp yes` / `exclude_from_sim yes` — 0 совпадений, поэтому на фикстуре не проявляется | **нет** — фиксируется как пробел |

---

## 3 Что проверил и НЕ нашёл (с измерением)

### 3.1 Форматы и S-expression

* **Парсер.** Экранирование `\"` и `\\` внутри строк, `;`-комментарии, CRLF, hex-числа
  (`0x10`), `+5.0`/`.5`/`5.`, `NaN`/`inf` (отсекаются `is_finite`), глубина 256
  (`MAX_SEXPR_DEPTH`, тест `malformed_power_and_excessive_nesting_return_errors`),
  нетерминированная строка и список, чужой root, два корня, корень без компонентов —
  всё это уже покрыто и ведёт себя правильно.
* **`(uuid …)`, `(effects (font (size …)))`, вложенные `(property …)`, отсутствующие поля.**
  Всё это есть в фикстуре в изобилии (1318 `effects`, 847 `uuid`, 1084 `property`) и
  разбирается без потерь. Отсутствующий `Reference` даёт `id = ""` — потенциальная
  коллизия, но на практике KiCAD не пишет такое (покрыто K-04 для дубликатов).
* **KiCAD 7/8/9/10.** Полностью проверена только версия 10 (единственная, которую
  воспроизводит `kicad-cli 10.0.6`; попытка скормить kicad-cli файл с
  `(version 20230121)` и legacy-layout даёт `Не удалось загрузить схему`, то есть
  ground truth для 6/7/8/9 недоступен). Ветки 6/7 (координаты на instance) и 8/9
  (`instances/project/symbol`) проверены кодом и существующими тестами
  `kicad8_nested_instance`, `SAMPLE10`, `HIDDEN_POWER`.
* **`lib_symbols` vs instance properties.** KiCAD 8 дублирует property внутри
  `instances/…/symbol`; `collect` (kicad.rs:663) обходит их после верхнего уровня, поэтому
  instance-значения побеждают — это правильный приоритет.

### 3.2 Символы

* **Pin types.** `power_in/power_out/input/output/bidirectional/tri_state/passive/
  unspecified/free/no_connect` читаются (`LibPin.etype`, kicad.rs:391) и используются
  в тексте hidden-pin диагностики. ERC-семантика (Pin 3/4, output-output conflict)
  **не реализована** — это задача ERC, а не импорта.
* **Скрытые пины.** Разрешаются и подключаются (см. K-06/K-07). На фикстуре 0
  hidden-pin диагностик: у TL072 supply-пины живут в unit 3, а размещены unit 1/2 —
  единичный фильтр `collect_lib_pins` их корректно отсекает.
* **Multi-unit / `unit` / `unit_count`.** `parse_sub_unit` (kicad.rs:355) берёт
  предпоследний сегмент имени (`R_1_1`→unit 1, `R_0_1`→unit 0 = общий), что
  совпадает со схемой `<name>_<unit>_<bodystyle>`. Проверено на TL072 (2 unit),
  AD623, USB-C. `unit_count` в файлах KiCAD 8+ не встречается — не нужен.
* **Unit-буквы id.** `U1A/U1B` строятся по счётчику повторов reference (kicad.rs:1838),
  а не по реальному unit: `U1A/U1C` при пропущенном unit 2 — корректно, а
  `base_ref` из `pcb.rs:287` их схлопывает. `unit > 26` даёт `'?'` (kicad.rs:831) —
  не проверял, практически недостижимо.
* **stacked/duplicate pins.** Stacked (совпадающие координаты разных pin number) —
  ОК, соединяются как в KiCAD. Повторяющиеся **номера** были сломаны → K-02.
* **`alternate` (pin function).** В фикстуре 0 вхождений; importer берёт первый
  вариант — тихо, но для символов без `alternate` это неважно.

### 3.3 Символьный transform (ADR-001)

* Полное совпадение с независимой Python-реализацией на 155/155 компонентах.
* Покрыты все 8 комбинаций, встречающихся в фикстуке: `(0, none)=84`, `(0,'y')=1`,
  `(180,none)=21`, `(270,none)=18`, `(270,'x')=1`, `(90,none)=36`, `(90,'x')=3`.
  `mirror=x` валидирован ground truth'ом (`RV1.1=+12V`, `RV1.3=-12V`, `Q1.3=+12V`,
  `Q1.1=0` — тест `mirrored_symbols_are_wired_like_kicad`).
* `mirror=y` встречается 1 раз (`LED1`, 2-пиновый симметричный LED) — ground truth
  его не различает; выбранная реализация симметрична `mirror=x`, что согласуется с
  «отражение относительно оси».
* Поворот не на кратное 90° — диагностируется (kicad.rs:1367), тест
  `a_symbol_at_an_angle_that_is_not_a_multiple_of_90_is_reported`.

### 3.4 Связи

* **Пин, лежащий внутри отрезка wire, НЕ соединяется** — и это совпадает с KiCAD.
  Проверено oracle'ом: wire `(137.16,90)–(137.16,125)` через оба пина R40 →
  `unconnected-(R40-Pad1)`, `unconnected-(R40-Pad2)`; с добавленным junction в точке
  пина → `R40.1 + R45.2` в одной сети. Importer повторяет ровно это
  (`point_on_segment` применяется к label и junction, но не к pin).
* **T-junction** (конец wire на середине другого) — совпадает.
* **Пересечения без junction** — совпадает (nets раздельны у обеих сторон).
* **Label / global_label** на wire, два label на одной сети, label без wire, label
  рядом с концом wire (bilateral) — 6/6 кейсов совпали с oracle.
* **Допуск геометрии.** `GRID = 1000` (1 мкм) и `point_on_segment` с допуском
  `1e-6·|segment|` — никакого «proximity merge», ложных замыканий на 1.27 мм шаге нет.
* **no_connect.** 27/27 маркеров фикстуры дают `net = ""` и не порождают сети;
  `no_connect`, посаженный на пин в мутации, ведёт себя так же (6/6 kicad net).
* **Power symbols.** `power:` распознаётся только по точному namespace
  (`MyPower:AudioJack3…` → Connector, тест `power_namespace_match_is_exact…`).
  `GND/AGND/DGND/GNDA/GNDD/VSS/EARTH/GROUND/0` — земли; `+12V/+5V/-12V/+3V3` — рельсы
  с синтетическим источником (каждая рельса — с диагностикой `model-assumption`,
  вторая на ту же сеть подавляется). `PWR_FLAG` игнорируется. Ранжирование земли
  детерминировано (тест на 32 прогона, tie-break лексический).
* **Net tie.** `Device:NetTie_2` → 1 мОм + диагностика; `GNDA`/`GNDD` остаются
  разными сетями и соединены только через `NT1` (тест `grounds_stay_separate…`).
* **Bus / bus_alias / hierarchical_label / bus_entry.** Считаются и диагностируются
  (после K-05 — включая bus_entry). `text` (7 штук на листе) корректно игнорируется
  как неэлектрический.

### 3.5 Классификация типов компонентов (замерено, 25 кейсов)

| символ | ref | pin names | результат | диагностика |
|---|---|---|---|---|
| `Device:R` | R1 | 1,2 | Resistor | — |
| `Device:C` / `Device:C_Polarized` / `Device:C_Pol` | C1 | любые | Capacitor | — |
| `Device:L` | L1 | 1,2 | Inductor | — |
| `Device:D` (без имён) | D1 | 1,2 | Diode `[1,0]` | `model-assumption: no A/K pin names` (после K-03) |
| `Device:D` / `Device:D_Schottky` | D1 | A,K | Diode `[1,0]` | — |
| `Device:LED` | D1 | K,A | Led | — |
| `Device:Q_NPN_BCE` / `Q_PNP_BCE` / `Transistor_BJT:BC847` | Q1 | B,C,E | Bjt | — |
| `Device:Q_NMOS_GDS` | Q1 | G,D,S | Mosfet | `bulk/body pin is absent …` |
| `Device:Q_PMOS_GDS` | Q1 | G,D,S,B | Mosfet (`TYPE=-1`, `VTH<0`) | — |
| `Device:M` (без маркера канала) | M1 | G,D,S | Connector | `MOSFET channel type is not explicit …` |
| `OpAmp:TL072` (3 пина) | U1 | +,-,~ | OpAmp | — |
| `OpAmp:LM358` (5 пинов, видимые V+/V−) | U1 | +,-,OUT,V+,V− | **Connector** | `unsupported symbol or incompatible pin topology` |
| `X1:Sheet` (символ вместо sheet) | X1 | 1,2 | Connector | `unsupported symbol or incompatible pin topology` |
| `Switch:SW_Push` | SW1 | 1,2 | Switch | — |
| `Switch:SW_DIP_x2` | SW1 | 1,2,3,4 | Connector | `unsupported …` |
| `Device:R_Potentiometer` | RV1 | 1,2,3 | Potentiometer | — |
| `Device:NetTie_2` | NT1 | 1,2 | Resistor 1 мОм | `net tie idealized as a 1 mΩ resistor` |
| `Transformer:EE10` | T1 | 1,2 | Connector | `unsupported …` |
| `74xx:74HC4066` (аналоговый ключ) | U1 | A,B,C,D | Connector | `unsupported …` |
| `power:+12V` / `power:GND` / `power:PWR_FLAG` | #PWR* | 1 | Power / Ground / Power | рельса: `rail … idealized` |

Итог: **ни один неоднозначный случай не угадывается молча** — после K-03 и K-08
единственные оставшиеся догадки (op-amp с 5 видимыми пинами, MOSFET без маркера
канала) честно уходят в `Connector` с диагностикой.

### 3.6 Паритет (pcb.rs) — что ловится, измерено на 104 footprint'ах

Ловится (`is_clean = false`, с конкретным diff):

1. **value drift** — `R1: 5.1K` vs `4k7` → `value_mismatch=[("R1","5.1K","4k7")]`;
2. **missing footprint** — удалён `C1` → `schematic_only=["C1"]` + 3 net_diff;
3. **extra footprint** — добавлен `R99` → `pcb_only=["R99"]`;
4. **net drift** — `R1.1` переведён на `GNDD` → `+5V: sch_only=[R1.1]`, `GNDD: pcb_only=[R1.1]`;
5. **переставленные pad'ы** — `R1` pad1↔pad2 → `+5V: sch_only=[R1.1] pcb_only=[R1.2]`;
6. **потерянный pad** — pad без net → `+5V: sch_only=[R1.1]`;
7. **лишний pad** — `R1.9` на `+5V` → `+5V: pcb_only=[R1.9]`;
8. **переименование net** — `+5V`→`VCC5` → 2 net_diff по sheet path;
9. **схемный `no_connect`, припаянный на плате** — `S1.3` на `+5V` → `pcb_only=[S1.3]`;
10. **схлопывание multi-unit** — `U2` переименован в `U1` → `schematic_only=[U2A,U2B,U2C]` + 10 net_diff;
11. **скрытый supply-pin как единственный участник** — удалён pad `U1.8` → `+12V: sch_only=[U1.8]`.

Не ловится: см. K-12 (footprint assignment), K-13 (однопиновые сети),
K-11 (полигоны), а также `DNP`/`in_bom` и pad function/type — не моделируются вообще.

Отдельно проверено и работает: нормализация `1kΩ/1k/10000`, кириллица
(`1кОм`, `1 мкОм`), `~` и пустое значение как «нет значения», точные ground-алиасы
(`GND5V` ≠ `0`), sheet-path matching one-to-one с `ambiguous sheet path` /
`sheet path mismatch`, `base_ref` для `U1A/U1B → U1`.

### 3.7 Экспорт netlist

`netlist::to_netlist(netlist.rs:2333)` на импортированной Polivoks:

* **полнота**: 96 SPICE-строк на 167 компонентов схемы. 27 немоделируемых деталей
  (jack, USB-C, test point, AD623, L78L12/L79L12, ferrite bead, BAV99, solder
  jumper, rotary switch, D/DC, slide switch) не дают ни строки, ни маркера в самом
  netlist — на уровне импорта каждая из них диагностируется. 6 OpAmp разворачиваются
  в `E…` + `RU…in`/`RU…Bin` (18 строк), 4 потенциометра — в 2 резистора каждый.
* **идемпотентность**: `to_netlist(parse(to_netlist(s))) == to_netlist(s)` — **побайтово true**.
* **полнота сетей**: 60 net'ов из 61 импортированной (одна сеть состояла только из
  немоделируемых деталей и не дошла до `Schematic`); 4 «сети» в тексте —
  внутренние sense-имена макромоделей (`NPN`, `Q1_model`, `RV2_U2_Pin_2`, `Rin_U`).
  Все имена проходят через `sanitize_net`, поэтому `Notch Out` → `Notch_Out` и
  round-trip не ломается.
* **no_connect** в netlist не выражается (SPICE-концепции нет) — открытый пин
  становится плавающим узлом. Это свойство формата, не дефект экспорта.

---

## 4 Пробелы (не исправлено, осознанно)

1. **Назначение footprint (K-12)** — самое ценное из недостающего. Нужен парсинг
   первого atom'а `(footprint "Lib:Name" …)` в `Pcb` и чтение свойства `Footprint`
   схемы; сравнение «символьная библиотека корпуса равна свойству Footprint» +
   «свойство Footprint пустое ⇒ деталь не заведена на плату».
2. **Иерархия.** `(sheet …)` с `Sheetfile` диагностируется, но дочерние листы не
   подгружаются (импортёр текстовый, без доступа к ФС). Любая иерархическая схема
   требует двухпроходного импорта. То же для `bus`/`bus_entry`/`bus_alias`:
   сообщается, но не моделируется — bus-векторные designs сейчас невосстановимы.
3. **Классические ОУ с 5 пинами** (LM358, TL081, OPA134) → `Connector`, потому что
   ветка op-amp требует ровно 3 пина (`kicad.rs:1135`). Нужно решение по supply-пинам.
4. **Аналоговые ключи/трансформаторы/регуляторы/DC-DC** → `Connector` без
   электрической модели. Сознательно: угадывать модель опаснее, чем сказать «нет модели».
5. **`in_bom` / `dnp` / `exclude_from_sim` (K-15)** — BOM/simulation-фильтры KiCAD
   игнорируются.
6. **`Sim.Pins` / `Sim.Type` / `Sim.Device` (K-14)** — файл сам декларирует роли пинов;
   импортёр выводит их из позиции. Совпадает для стандартной библиотеки, но не для
   символов с нестандартной нумерацией.
7. **Полигоны/зоны в `.kicad_pcb` (K-11)** — не читаются и не сообщаются.
8. **Однопиновые сети в паритете (K-13)** — сознательно отфильтрованы.
9. **`unit > 26`** → `'?'` в id.

---

## 5 Пробелы формата KiCAD (будущая работа)

* **`(pin … (alternate "…"))`** (pin function, GPIO/сменные функции). Сейчас берётся
  первый вариант. Нужна модель «один физический вывод — N логических функций» либо
  явная диагностика.
* **Стекированные (stacked) пины с одним и тем же именем и разными номерами** —
  сейчас соединяются (как в KiCAD), но семантика «один вывод, два номера» не
  отражается в отчёте.
* **`(extends …)`** — резолвится только потому, что координаты есть на instance.
  Если символ размещён в стиле KiCAD 8+ (пины без координат, только UUID), унаследованные
  пины по-прежнему теряются; нужен обход графа `extends` в `lib_symbols`.
* **Мульти-`project` в `instances`** (KiCAD 8, несколько листов) — `find_deep` берёт
  первый `(symbol …)`. Для иерархии это неверно, но иерархия уже помечена
  неподдерживаемой.
* **`(group …)`, `(rule_area …)`, `(table …)`, `(image …)`, `(bezier …)`** —
  неэлектрические, корректно игнорируются; при появлении ERC-нужд диагностики нет.
* **Embedded fonts / `(embedded_fonts yes)`** — содержимое `lib_symbols` может быть
  закодировано в data-секциях; не встречалось.
* **`.kicad_sch` с `sheet_instances` для нескольких листов** — читается корневой лист.
* **KiCAD 6/7 формат** не имеет ground truth (kicad-cli 10 его не грузит) — ветка
  покрыта только тестами; стоит завести эталонный `.kicad_sch` v7 из реального проекта.
* **`(net <code>)` без имени в `.kicad_pcb`** — исправлено (K-09), но формально
  KiCAD всегда пишет имя; поведение при `net_class`-переименовании net'ов не проверено.

---

## 6 Изменённые файлы и регрессии

`crates/schemkit-core/src/kicad.rs`: K-01, K-02, K-03, K-04, K-05, K-06, K-07, K-08, K-10.
`crates/schemkit-core/src/pcb.rs`: K-09.

Новые/расширенные регрессионные тесты:

* `kicad.rs:3056` `placed_pins_survive_an_incomplete_library_definition`
* `kicad.rs:3092` `repeated_pin_numbers_keep_their_own_geometry`
* `kicad.rs:3119` `duplicate_references_get_unique_ids_and_a_diagnostic`
* `kicad.rs:3146` `hidden_pins_report_what_actually_happened`
* `kicad.rs:3200` `an_unnamed_diode_symbol_follows_the_kicad_pin_convention`
* `kicad.rs:3225` `a_reference_letter_only_guess_is_reported`
* `kicad.rs:3246` `a_utf8_byte_order_mark_is_tolerated`
* `kicad.rs:3007` `unsupported_hierarchy_and_bus_connectivity_are_reported` (добавлен bus_entry)
* `pcb.rs:778` `a_pad_net_without_a_name_is_not_a_net`

Проверки после правок:

```text
$ cargo test -p schemkit-core --lib
test result: ok. 256 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

$ cargo test -p schemkit-core --test polivoks
test result: ok. 5 passed; 0 failed
# import_shape_is_stable: 167 компонентов, 61 сеть, 27 no_connect — без изменений

# oracle: kicad-cli 10.0.6 vs schemkit на Polivoks-Next-V4.kicad_sch
OK  baseline full fixture (final): kicad=61 schemkit=61
OK  label mid-wire:     kicad=7 schemkit=7
OK  pin + junction on a wire: kicad=3 schemkit=3
OK  no_connect on a pin: kicad=6 schemkit=6
# 27/27 no_connect-маркеров совпадают, ложных «плавающих» пинов нет
```

Файлы, созданные для аудита и удалённые: `crates/schemkit-ui/gen` (удалён перед сборкой,
как требовалось). Всё остальное — в `/tmp/kicaudit`, `/tmp/kicad_cases`, `/tmp/kgt*`.
