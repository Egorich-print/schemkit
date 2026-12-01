# Волна A — зона KiCAD: WA-07 и WA-10

Владелец: `crates/schemkit-core/src/kicad.rs`.
Тесты: `crates/schemkit-core/tests/wave_a_kicad.rs` (новый).
Оракул: `kicad-cli 10.0.6` (`Eeschema 10.0.6`, `/opt/homebrew/bin/kicad-cli`),
корпус — 19 проектов KiCAD 10 из
`/Applications/KiCad/KiCad.app/Contents/SharedSupport/template/*/`.
Измерения CLI — на `CARGO_TARGET_DIR=/var/folders/wx/lw5nmhfn60zbfb8lc9fj7nnr0000gn/T/opencode/wa3-target/debug/schemkit`.
Всё в `/tmp/wa-kicad`; репозиторий не менялся, кроме двух перечисленных файлов.

## Итог одной строкой

| | было | стало |
|---|---|---|
| rescue-namespace делителя (DC) | `0 = 0 V, N0 = +2.5 V, N1 = −2.5 V, N2 = 0 V`, exit 0 | `0 = 0 V, N0 = 5 V, N1 = 2.5 V`, exit 0 — то же, что у `power:` |
| `parity` на `API_Series-500` | `net differences (3)`, exit 1 | `PARITY OK`, exit 0 |
| провисший пин в деке | сеть `N2`, `import_diagnostics` пуст | сеть `unconnected-(C1-Pad2)`, `dangling pin C1.2: …` |
| тесты волны | 3 passed, 4 failed | 7 passed, 0 failed |

---

## WA-07 (blocker) — rescue-namespace ломает power-символы

### 1. Почему namespace `power:` не годится

KiCAD при rescue (символ не найден в библиотеке) переименовывает
`power:GND` в `<проект>-rescue:GND-power`. `power_net()` смотрел только на
префикс, поэтому rescue-символ переставал быть power-символом: земля
переставала быть узлом `0`.

Кросс-таблица по **19** листам корпуса (свой s-expression-парсер, `lib_symbols`
верхнего уровня), пересчитана заново:

| namespace | с `(power)` | без `(power)` |
|---|---|---|
| `power` | **51** | 0 |
| `API_Series-500-rescue` | **4** | 0 |
| `Connector_Generic` | 0 | 21 |
| `Device`, `Memory_EEPROM`, `Jumper`, `Mechanical`, `Switch`, `Connector`, `Edgeberry` | 0 | 11 |
| **всего** | **55** из 91 | 36 |

Правило «маркер ⇒ power-символ» на корпусе **без единого ложного срабатывания**:
ни один из 36 символов без маркера не является power-символом. Все 51 символ
namespace `power` маркер несут, так что фолбэк по namespace ничего не теряет.
Единственные 4 маркера вне `power:` — ровно те 4 rescue-символа из
`API_Series-500`.

Оракул на этом же корпусе (экспорт netlist) ведёт себя так же: rescue-символы
`API_Series-500-rescue:{GND,+16V,+48V,-16V}-power` дают именованные сети
`GND`, `+16V`, `+48V`, `-16V`, а не безымянные.

### 2. Минимальный A/B-дек

Одна схема, отличается **только** namespace у земли: `power:GND` против
`div-rescue:GND-power`. Обе версии грузятся в `kicad-cli 10.0.6`
(деки `/tmp/wa-kicad/div_power.kicad_sch`, `/tmp/wa-kicad/div_rescue.kicad_sch`,
сгенерированы тем же кодом, что и тестовые, побайтно проверено).

Делитель: `V1 = 5 V` (пин «+» сверху), `R1`, `R2` равные, земля снизу.
Средняя точка физически обязана быть **2.5 V** относительно земли.

**Оракул, `kicad-cli 10.0.6 sch export netlist` — оба варианта идентичны:**

```
--- div_power.net ---            --- div_rescue.net ---
net 'GND': ['R2.2', 'V1.2']      net 'GND': ['R2.2', 'V1.2']
net 'Net-(R1-Pad2)': [R1.2,R2.1]  net 'Net-(R1-Pad2)': [R1.2,R2.1]
net 'Net-(V1-+)': [R1.1, V1.1]    net 'Net-(V1-+)': [R1.1, V1.1]
```

**SchemKit ДО** (`--headless --csv`, exit 0 в обоих случаях):

```
power:GND           0,0      N0,5      N1,2.5
div-rescue:GND-power 0,0   N0,2.500000289120581
                              N1,-2.499999710879419
                              N2,0.00000028912058048473665
```

В rescue-варианте сети `0` на листе **нет вообще** (у неё 3 вывода), узлов
три вместо двух, и вся абсолютная шкала съехала: физическая земля стала
произвольной парящей точкой, а делитель «разъехался» на ±2.5 V. `--nets`:

```
N0  2 pins  V=+2.5000   V1.1:+ R1.1
N1  3 pins  V=-2.5000   V1.2:- R2.2 #PWR01.1:GND
N2  2 pins  V= 0.0000   R1.2 R2.1
warning: model-substitution: #PWR01 (div-rescue:GND-power): unsupported symbol
         or incompatible pin topology; no electrical model applied
```

**SchemKit ПОСЛЕ** — оба варианта дают одно и то же:

```
power:GND            0,0   N0,5   N1,2.5
div-rescue:GND-power 0,0   N0,5   N1,2.5
```

`--nets` для rescue:

```
0  3 pins  V=0.0000  V1.2:- R2.2 #PWR01.1:GND
N0 2 pins  V=5.0000  V1.1:+ R1.1
N1 2 pins  V=2.5000  R1.2 R2.1
```

### 3. Реальный проект из корпуса: `API_Series-500`

Единственный проект корпуса с rescue-символами (4 штуки).

**ДО**

```
$ schemkit parity API_Series-500.kicad_sch API_Series-500.kicad_pcb
warning: model-substitution: #PWR0101 (API_Series-500-rescue:GND-power): unsupported symbol …
warning: model-substitution: #PWR0102 (API_Series-500-rescue:+48V-power): unsupported symbol …
warning: model-substitution: #PWR0103 (API_Series-500-rescue:+16V-power): unsupported symbol …
warning: model-substitution: #PWR0104 (API_Series-500-rescue:-16V-power): unsupported symbol …
schematic: 1 components, 15 pins on nets (0 unnamed nets)
board:     1 footprints, 30 pads on nets (0 unnamed nets)

PARITY DIFFERENCES
net differences (3):
  net +16V   only on the board: net path /+16V
  net +48V   only on the board: net path /+48V
  net -16V   only on the board: net path /-16V
exit=1
```

**ПОСЛЕ**

```
warning: model-assumption: rail +48V idealized as an ideal 48 V source to net 0
warning: model-assumption: rail +16V idealized as an ideal 16 V source to net 0
warning: model-assumption: rail -16V idealized as an ideal -16 V source to net 0
schematic: 4 components, 15 pins on nets (0 unnamed nets)
board:     1 footprints, 30 pads on nets (0 unnamed nets)

PARITY OK - refs, values and nets match
exit=0
```

Три ложных `net_diff` → ноль. Сети стали `+16V`, `+48V`, `-16V`, `0`
(вместо `N0..N3`), как их называет оракул.

### 4. Проверка на корпусе из 19 проектов

`sk --inspect` + `kicad-cli sch export netlist` по всем 19 листам,
до и после одной и той же сборки (две бинарники, `schemkit_before` /
`schemkit_after`, различаются только `kicad.rs`).

**Ни один power-символ не потерян** — число компонентов вида
`ground`+`power` (+синтетические рельсы) до → после:

| проект | power-символов до → после | разбиение на сети по реальным пинам |
|---|---|---|
| API_Series-500 | **0 → 7** | изменено (это и есть фикс; теперь совпадает с оракулом) |
| Arduino_Mega | 9 → 9 | без изменений |
| Arduino_Micro | 7 → 7 | без изменений |
| Arduino_Nano | 7 → 7 | без изменений |
| Arduino_Pro_Mini | 6 → 6 | без изменений |
| Arduino_Uno | 7 → 7 | без изменений |
| BeagleBone-Black-Cape | 16 → 16 | без изменений |
| Edgeberry_Cartridge | 0 → 0 | без изменений |
| RaspberryPi-HAT | 9 → 9 | без изменений |
| RaspberryPi-uHAT | 9 → 9 | без изменений |
| STM32H7_DevEBox | 17 → 17 | без изменений |
| STM32_Nucleo-64_Morpho | 13 → 13 | без изменений |
| TI-LaunchPad-BoosterPack-20pin | 3 → 3 | без изменений |
| TI-LaunchPad-BoosterPack-40pin | 6 → 6 | без изменений |
| stm32f100-discovery-shield | 8 → 8 | без изменений |
| EuroCard160mmX100mm, Hammond_1593K_Enclosure, KiCad_MR_diagrams_small/large_parts | — | нет компонентов, ошибка импорта одинаково до и после (это 03-C9 / 03-D1, не моя волна) |

Итог: **14/15** проектов с компонентами — разбиение на сети по реальным
пинам побайтово то же; единственное изменение (`API_Series-500`) — это
спасённые rescue-символы. Число сетей не изменилось ни на одном проекте.
Разбиение, совпадающее с оракулом, стало **8/15 → 9/15** (прибавился
`API_Series-500`).

### 5. Тесты

| тест | файл |
|---|---|
| `a_rescued_ground_symbol_is_still_the_reference_node` | `tests/wave_a_kicad.rs` |
| `a_rescued_rail_symbol_is_still_a_power_symbol` | `tests/wave_a_kicad.rs` |
| `a_non_power_symbol_in_a_rescue_namespace_is_not_ground` | `tests/wave_a_kicad.rs` |

`a_non_power_symbol_in_a_rescue_namespace_is_not_ground` закрывает вторую
половину приёмки: символ `div-rescue:Fabricator` без маркера `(power)`
(одна ножка, `Value` = `Fabricator`, графика как у земли) **не** становится
землёй и **не** становится power-символом — он остаётся `Connector` на своей
сети, а настоящий `power:GND` по-прежнему владеет узлом `0`.

**Падал до** (sha256 `kicad.rs` = `7e39a6a4cc7a760ca86ae44d6effbef7860342ffc5a7c0084f706b3cc33d4c5b`,
оригинал восстановлен из `/tmp/wa-kicad/kicad.rs.orig`):

```
$ cargo test -p schemkit-core --test wave_a_kicad
test a_rescued_ground_symbol_is_still_the_reference_node ... FAILED
  left: {"0": ["#PWR01.1", "R2.2", "V1.2"], "N0": ["R1.1", "V1.1"], "N1": ["R1.2", "R2.1"]}
 right: {"N0": ["R1.1", "V1.1"], "N1": ["#PWR01.1", "R2.2", "V1.2"], "N2": ["R1.2", "R2.1"]}
test a_rescued_rail_symbol_is_still_a_power_symbol ... FAILED
  a rescued rail must name its net +5V, got ["0", "N0", "N1"]
test result: FAILED. 3 passed; 4 failed; 0 ignored
```

**Зелёный после** (sha256 `kicad.rs` = `a992c2c5ab8c32851060d97c9dce2013422291dad53c919cf60b8060be8462f6`):

```
$ cargo test -p schemkit-core --test wave_a_kicad
test a_non_power_symbol_in_a_rescue_namespace_is_not_ground ... ok
test a_rescued_rail_symbol_is_still_a_power_symbol ... ok
test a_rescued_ground_symbol_is_still_the_reference_node ... ok
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

---

## WA-10 (major) — провисший одиночный пин получает выдуманное имя `N<n>`

### 1. Масштаб

Oracle (`kicad-cli sch export netlist`) по корпусу:

| | сетей | одночленных | доля | как называет KiCAD |
|---|---|---|---|---|
| 19 проектов KiCAD 10 (15 с компонентами) | 668 | **623** | **93.3 %** | все 623 — `unconnected-(…)` |
| Polivoks-Next-V4 | 88 | 27 | 30.7 % | все 27 — `unconnected-(…)` |

Формат имени KiCAD, снят с оракула на трёх источниках:

* `unconnected-(C1-Pad2)` — библиотечный пин без имени (в KiCAD 10
  `Device:C`/`Device:R` хранят имя пин как пустую строку, не `~`);
* `unconnected-(D1-A-Pad2)` — библиотечный пин с именем (`Device:D`: `K`/`A`);
* `unconnected-(U3-BAL1-Pad1)`, `unconnected-(USB1-D+-PadA6)`,
  `unconnected-(H1-GND-Pad16)` — то же на реальных проектах;
* имя `~` в токен не попадает: на корпусе **0 из 132** имён `unconnected-(…)`
  содержат `~`.

### 2. Минимальный дек

`V1 = 5 V` → `R1` → `C1`, верхняя обкладка `C1` никуда не подключена
(`/tmp/wa-kicad/float.kicad_sch`), и вариант с диодом
(`/tmp/wa-kicad/rust_floatd.kicad_sch`), у которого библиотечный пин назван `A`.
Оба грузятся в `kicad-cli 10.0.6`.

**Оракул:**

```
--- float.net ---                  --- floatd.net ---
net 'unconnected-(C1-Pad2)': [C1.2] net 'unconnected-(D1-A-Pad2)': [D1.2]
net 'Net-(C1-Pad1)': [C1.1, R1.2]  net 'Net-(D1-K)': [D1.1, R1.2]
```

**SchemKit ДО** (`--inspect`):

```
import_diagnostics: []
nets: [('0', 2), ('N0', 2), ('N1', 2), ('N2', 1)]
```

Сети `N2` не соответствует ничто: ни один pin в проекте не имеет номера,
из которого её можно было бы восстановить.

**SchemKit ПОСЛЕ:**

```
import_diagnostics: ['dangling pin C1.2: it is the only pin on its net, called N2 here
                     and unconnected-(C1-Pad2) by KiCAD; nothing on the sheet connects it']
nets: [('0', 2), ('N0', 2), ('N1', 2), ('unconnected-(C1-Pad2)', 1)]
```

То же в отчётах решателя — имя теперь указывает на конкретный вывод:

```
$ schemkit float.kicad_sch --headless --csv out.csv
net,voltage_V
0,0
N0,5
N1,4.999999995
unconnected-(C1-Pad2),0
```

### 3. Решение 03-D2 — выбран вариант A, обоснование

**Выбрано: A)** называть одночленную сеть так, как KiCAD, **плюс**
диагностика на библиотечном уровне. Обе части обязательны: имя даёт
прослеживаемость, диагностика — видимость в момент импорта.

Почему не B (оставить `N<n>`, добавить только диагностику):

1. `pcb.rs:244` `is_auto_name()` уже знает префикс `unconnected-(`, поэтому
   замена имени **не** ломает паритет: такие сети попадают в ту же
   «авто»-корзину и тем же фильтром `m.len() > 1` отсекаются. Страх
   «91 % мусора в паритете» из бэклога снимается существующим кодом, а не
   гипотезой (проверено на Polivoks, § 4).
2. `N<n>` — имя, не несущее следа: у него нет соответствия пину ни в одном
   отчёте, и оно совпадает между разными платами. `unconnected-(C1-Pad2)`
   совпадает с оракулом побайтно, поэтому расхождение видно и глазом, и
   `parity`.
3. Правило волны — «неверный ответ важнее отсутствующей фичи»: расхождение
   имён с оракулом и есть расхождение ответа.
4. Round-trip netlist не ломается: `sanitize_net()` превращает
   `unconnected-(C1-Pad2)` в `unconnected-_C1-Pad2_`, и второй проход
   идемпотентен (проверено, § 4).

Что **не** менялось: имена, которые задал сам лист (label, power-символ),
остаются как были — даже когда такая сеть одночленная. Именно на этом
сломались первые пять `pcb::tests` после первой версии правки: label `in`
на одном выводе R1 должен остаться `in`. Отслеживается отдельным списком
выдуманных имён, а не сопоставлением по форме имени.

Текст решения записан в коде — комментарий перед блоком переименования в
`kicad.rs` (строки 1922–1937).

### 4. Проверка на корпусе из 19 проектов и на Polivoks

* **93** провисших вывода по корпусу (32 в `Edgeberry_Cartridge`,
  61 в `STM32_Nucleo-64_Morpho`), и **93 из 93** новых имён совпадают
  с именами оракула **дословно**. Остальные 489 одночленных сетей корпуса
  сохранили имя, заданное листом (label или power-символ), — это правильно,
  так поступает и KiCAD.
* **Polivoks-Next-V4, 167 компонентов:** сети **61** (как было), одночленных
  сетей **0** (как было), новых диагностик **0**. Все 27 одночленных сетей,
  которые KiCAD называет `unconnected-(…)`, у Polivoks сидят на маркерах
  `no_connect` — они и раньше получали пустую сеть, и теперь получают её же.
  То есть на реальной плате из 167 деталей переименование не меняет ни
  одного имени.
* `polivoks.rs` (5 тестов) — зелёные без единой правки; `nets.len() == 61`,
  `no_pin_is_falsely_floating` выполняется.
* Round-trip netlist на Polivoks: `--netlist-out` → повторный
  `--netlist-out` → `diff` пуст, 98 строк, стабильно.

### 5. Тесты

| тест | файл |
|---|---|
| `a_dangling_pin_gets_the_net_name_kicad_gives_it` | `tests/wave_a_kicad.rs` |
| `a_dangling_named_pin_keeps_its_pin_name_in_the_net_name` | `tests/wave_a_kicad.rs` |
| `a_no_connect_pin_is_not_reported_as_dangling` | `tests/wave_a_kicad.rs` |
| `polivoks_invents_no_net_names` | `tests/wave_a_kicad.rs` |

`a_no_connect_pin_is_not_reported_as_dangling` — обратная сторона: пин с
маркером `no_connect` сохраняет пустую сеть и не даёт диагностики
(это решение автора, а не дефект).

**Падал до:**

```
$ cargo test -p schemkit-core --test wave_a_kicad
test a_dangling_pin_gets_the_net_name_kicad_gives_it ... FAILED
  the dangling net must carry KiCAD's name, got {"0": [#PWR01.1, V1.2], "N0": [R1.1, V1.1],
                                                   "N1": [C1.1, R1.2], "N2": [C1.2]}
  left: ["N2"]
 right: ["unconnected-(C1-Pad2)"]
test a_dangling_named_pin_keeps_its_pin_name_in_the_net_name ... FAILED
  left: ["N2"]
 right: ["unconnected-(D1-A-Pad2)"]
test result: FAILED. 3 passed; 4 failed; 0 ignored
```

**Зелёный после:**

```
$ cargo test -p schemkit-core --test wave_a_kicad
test a_dangling_named_pin_keeps_its_pin_name_in_the_net_name ... ok
test a_dangling_pin_gets_the_net_name_kicad_gives_it ... ok
test a_no_connect_pin_is_not_reported_as_dangling ... ok
test polivoks_invents_no_net_names ... ok
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

---

## Что осталось за пределами этой волны

1. **Сообщение решателя не называет пин.** Требование «ошибка сингулярности
   называет конкретный вывод» из приёмки 03-A3 относится к `solver.rs`
   (зона 01, WA-09). Измеренный факт: на моих деках `solve_dc` **не**
   падает — висячая обкладка конденсатора молча получает
   `unconnected-(C1-Pad2),0` (в `float`), а в деке с ОУ висячие ножки
   вообще выпадают из CSV-отчёта. То есть на этих деках симптом —
   не «singular», а **выдуманное напряжение на узле, имя которого ни о чём
   не говорит**; после правки это напряжение хотя бы адресно. Число
   «singular без имени пина» проверить на моих деках не удалось и я его
   не утверждаю.
2. **Одночленные сети в `parity` по-прежнему не сверяются** (`m.len() > 1`
   в `pcb.rs`) — это 03-B1 / WB-01, зона `pcb.rs`.
3. **`CHANGELOG.md` не тронут** (не мой файл). Записи, которые туда должны
   попасть от этой волны: «WA-07: признак power-символа читается из
   `(power)` в `lib_symbols`, namespace — только фолбэк» и «WA-10: решение
   03-D2 — вариант A, имя `unconnected-(REF-PadN)` плюс диагностика
   `dangling pin REF.Pin`».
4. **`(dnp yes)` / `exclude_from_sim`** — 03-A13 / 03-D3, волна C.

---

## Файлы и размер правки

| файл | было | стало | правка |
|---|---|---|---|
| `crates/schemkit-core/src/kicad.rs` | 3261 строка, sha256 `7e39a6a4cc7a760ca86ae44d6effbef7860342ffc5a7c0084f706b3cc33d4c5b` | 3397 строк, sha256 `a992c2c5ab8c32851060d97c9dce2013422291dad53c919cf60b8060be8462f6` | 7 hunks, **+142 −6** строк |
| `crates/schemkit-core/tests/wave_a_kicad.rs` | — | 705 строк, sha256 `5f98e94bcb5e2181c346a26b583ec3f36ba60b767115d973e3e40d31052b3e51` | новый файл, 7 тестов |

Что именно в `kicad.rs`:

* `power_net()` — третий аргумент `marked_power` и обоснование (25 строк
  комментария с числами по корпусу);
* `extract_symbol()` — 6 строк: `marked_power` из `lib_defs` через
  `child(lib, "power")`;
* 3 строки в цикле компонентов: учёт выдуманных имён в `invented_nets`;
* ~85 строк после цикла компонентов: переименование одночленных сетей по
  правилу KiCAD, дедупликация токена и диагностика `dangling pin`.

Зависимостей не добавлено, публичные сигнатуры не менялись
(`parse_kicad_sch(text) -> Result<Project, String>` та же), чужие файлы
не тронуты.

## Проверки волны

```
CARGO_TARGET_DIR=…/wa3-target cargo test --workspace
  → passed: 355, failed: 0, ignored: 0
    (320 базовой линии + 7 моих + 28 параллельных агентов волны;
     изоляция: cargo test -p schemkit-core --test wave_a_kicad → 7 passed, 0 failed)

rustfmt --edition 2024 --check crates/schemkit-core/src/kicad.rs \
                              crates/schemkit-core/tests/wave_a_kicad.rs
  → чисто (fmt применялся только к этим двум файлам)

cargo clippy --workspace --all-targets
  → ^error = 0
  → профиль предупреждений kicad.rs до и после: идентичен
    (2 elided lifetimes, 2 partial_cmp, 18 collapsible-if, 2 map-identity,
     1 useless-format, 4 manual-contains) — ни одного нового
  → wave_a_kicad.rs не даёт ни одного предупреждения

crates/schemkit-ui/gen — удалён (артефакт tauri-build)
```
