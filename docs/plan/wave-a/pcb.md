# Волна A — WA-08: `parity` и `(attr …)` у footprint'ов

> Пункт: `docs/PLAN-next-mission.md` WA-08, источник `03-A1` / `03-C1`.
> Зона владения: `crates/schemkit-core/src/pcb.rs` (+ новый тест
> `crates/schemkit-core/tests/wave_a_pcb.rs`). Чужие файлы не тронуты.

| файл | sha256 до | sha256 после |
|-------|-----------|--------------|
| `crates/schemkit-core/src/pcb.rs` | `6ce2274d39a7f47b3ced4baccc2350f87ef8d822c9da5a440b4fbe72a816c3f6` | `a621a5d311637d42be5be6e541e32b7a6e36c23ec5451f983c778339d54340f5` |
| `crates/schemkit-core/tests/wave_a_pcb.rs` | — (новый) | `77ae9fd083d36db8ab201c36a15220c49f04e57c8311786349096942a1298f34` |

## Суть дефекта

`parse_kicad_pcb` обходил только `net` и `footprint` и вытаскивал из
footprint'а `Reference`, `Value` и пады. Строка `(attr …)` читалась как
`fp_text`/`property` — то есть **никак**: KiCAD пишет её отдельным списком, а не
свойством. Дальше `pcb.rs:343-353` (старая нумерация) пропускал в `pcb-only`
только `#`-префикс и пустую ссылку, поэтому каждый mounting hole платы
превращался в «деталь есть на плате, нет на схеме».

## Что именно различается в формате `(attr …)`

Формат KiCAD: `(footprint "Lib:Name" … (attr <токен> …) …)`, токены —
не флаги-пары, а голые атомы. С корпуса библиотек KiCad 10
(`SharedSupport/footprints/**/*.kicad_mod`, **15 450 корпусов**) полный набор
токенов такой:

| набор `(attr …)` | корпусов | как трактуется |
|-----------------|---------:|----------------|
| `smd` | 7 182 | как был — деталь есть на схеме |
| `through_hole` | 7 084 | как был — деталь есть на схеме |
| `exclude_from_pos_files exclude_from_bom` | 694 | **механический** |
| `smd allow_soldermask_bridges` | 189 | как был |
| `exclude_from_pos_files exclude_from_bom allow_missing_courtyard` | 146 | **механический** |
| `board_only exclude_from_pos_files exclude_from_bom allow_missing_courtyard` | 61 | **механический** |
| `exclude_from_pos_files exclude_from_bom allow_soldermask_bridges` | 31 | **механический** |
| `board_only exclude_from_pos_files exclude_from_bom dnp` | 29 | **механический** |
| `smd exclude_from_bom` | 10 | **механический** (по критерию приёмки) |
| `through_hole exclude_from_pos_files exclude_from_bom` | 3 | **механический** |
| `smd board_only exclude_from_pos_files exclude_from_bom dnp` | 2 | **механический** |
| `exclude_from_pos_files` | 2 | **механический** |

Различающий набор — три токена, которые означают «этого корпуса нет на схеме
как детали», а не «как он построен»:

```rust
const NON_SCHEMATIC_ATTRS: [&str; 3] =
    ["board_only", "exclude_from_pos_files", "exclude_from_bom"];
```

`board_only` — прямой флаг KiCAD «только на плате»; два `exclude_from_*` — то,
что KiCAD ставит на отверстия, логотипы и прочую обвязку. `smd`,
`through_hole`, `virtual`, `dnp`, `allow_missing_courtyard`,
`allow_soldermask_bridges` ничего не подавляют. Чтение — по токенам, не по
паре «ключ-значение», поэтому форма с лишним атомом (`(attr board_only yes)`,
`(attr board_only exclude_from_pos_files exclude_from_bom dnp)`) разбирается
без специальных случаев: лишний токен просто игнорируется.

## Замер «до»: 19 плат из шаблонов KiCad 10

`/Applications/KiCad/KiCad.app/Contents/SharedSupport/template/*/*.kicad_pcb` —
19 плат, у всех 19 есть пара `.kicad_sch`. Из них 15 разбираются
(`parse_kicad_sch` возвращает ошибку на 4 board-only шаблонах без компонентов:
`EuroCard160mmX100mm`, `Hammond_1593K_Enclosure`, `KiCad_MR_diagrams_*`).
Всего 84 footprint'а, из них **47 помечены** одним из трёх токенов (56 %).

Оба прогона делает один и тот же бинарник на **одном и том же** снапшоте
дерева; между прогонами отличается ровно `pcb.rs` (`6ce2274d…` против
`a621a5d3…`).

| плата | `pcb_only` до | после | `sch_only` | `net_diff` |
|-------|--------------:|-------|-----------:|-----------:|
| API_Series-500 | 0 | 0 | 0 | 10 |
| **Arduino_Mega** | **6** | **0** | 0 | 73 |
| **Arduino_Micro** | **4** | **0** | 0 | 25 |
| **Arduino_Nano** | **4** | **0** | 0 | 23 |
| Arduino_Pro_Mini | 0 | 0 | 0 | 21 |
| **Arduino_Uno** | **4** | **0** | 0 | 23 |
| **BeagleBone-Black-Cape** | **4** | **0** | 9 | 87 |
| Edgeberry_Cartridge | 0 | 0 | 0 | 0 |
| **RaspberryPi-HAT** | **4** | **0** | 5 | 32 |
| **RaspberryPi-uHAT** | **4** | **0** | 5 | 32 |
| STM32H7_DevEBox | 0 | 0 | 0 | 77 |
| STM32_Nucleo-64_Morpho | 0 | 0 | 0 | 5 |
| **TI-LaunchPad-BoosterPack-20pin** | **1** | **0** | 0 | 18 |
| **TI-LaunchPad-BoosterPack-40pin** | **1** | **0** | 0 | 36 |
| stm32f100-discovery-shield | 0 | 0 | 0 | 54 |
| **ИТОГО** | **32** | **0** | 19 → 19 | 516 → 516 |

Ложных срабатываний из-за меток: **32 → 0**. Остальные счётчики не поехали:
`sch_only` 19 → 19, `value_mismatch` 0 → 0, `net_diff` 516 → 516. Счётчики
пинов поехали на 4 (`schematic_pins` 770 → 766, `pcb_pads` 740 → 736) — это
пины `H1…H4` на STM32H7_DevEBox, у которых есть символ на схеме; они сняты с
обеих сторон, поэтому ни одного `net_diff` не добавилось.

### Конкретные footprint'ы, которые до этого были `pcb-only`

Все 32 — механические, и по списку видно, почему «mounting hole» надо
отличать от «детали нет на схеме»:

| плата | ref | библиотека | `(attr …)` |
|-------|-----|-----------|-----------|
| Arduino_Mega | MH1…MH6 | `Arduino_MountingHole:MountingHole_3.2mm` | `board_only exclude_from_pos_files exclude_from_bom` |
| Arduino_Micro | MH1…MH4 | `Arduino_MountingHole:MountingHole_1.2mm` | то же |
| Arduino_Nano | MH1…MH4 | `Arduino_MountingHole:MountingHole_65mil` | то же |
| Arduino_Uno | MH1…MH4 | `Arduino_MountingHole:MountingHole_3.2mm` | то же |
| BeagleBone-Black-Cape | MH1…MH4 | `MountingHole:MountingHole_3.2mm_M3_DIN965` | то же |
| RaspberryPi-HAT | MH1…MH4 | `MountingHole:MountingHole_2.7mm_M2.5` | то же |
| RaspberryPi-uHAT | MH1…MH4 | `MountingHole:MountingHole_2.7mm_M2.5` | то же |
| TI-LaunchPad-BoosterPack-20pin | G1 | `LOGO` | `board_only exclude_from_pos_files exclude_from_bom` |
| TI-LaunchPad-BoosterPack-40pin | G1 | `LOGO` | то же |

`G1 LOGO` — не отверстие, а логотип: по ref это неотличимо от «детали нет на
схеме», по библиотеке — сразу видно. Поэтому в `mechanical_skipped` кладётся
`REF LIBRARY (attr: …)`.

Ещё 8 помеченных корпусов живут на 4 платах без компонентов
(`EuroCard` MH1…MH4 и `Hammond` MH1…MH4, `exclude_from_bom
exclude_from_pos_files`) — их `parity` не считает, потому что нечего сравнивать;
всего помеченных на 19 платах 47, из них 39 на 15 сравнимых.

## Тест

`crates/schemkit-core/tests/wave_a_pcb.rs`, 4 теста:

1. `a_board_only_footprint_is_skipped_not_reported_as_pcb_only` —
   синтезированная плата, `(attr board_only exclude_from_pos_files
   exclude_from_bom)`: `pcb_only` пуст, `mechanical_skipped` содержит ref,
   библиотеку и сами токены.
2. `every_non_schematic_marker_skips_and_build_markers_do_not` — каждый из
   трёх маркеров (и в комбинации с `allow_missing_courtyard`) пропускает
   корпус; `through_hole`, `smd`, `smd allow_soldermask_bridges`, `virtual` и
   отсутствие строки `(attr …)` — не пропускают, `pcb_only` остаётся.
3. `an_unmarked_footprint_without_a_schematic_pair_is_still_pcb_only` — на одной
   плате помеченный `MH1` и обычный `J9`: в `pcb_only` только `J9`.
4. `a_marked_footprint_that_also_has_a_schematic_pair_stays_clean` — кейс
   STM32H7/Nucleo: отверстие `H1` помечено только `exclude_from_pos_files`, но
   символ на схеме есть. Проверяет, что пара не превратилась в
   `schematic_only`, и что пропущенный pad не рождает `net_diff` — даже когда
   он сидит на сети `/spare`, которой на схеме нет.

### До правки (красный)

Полный тест использует новое поле `ParityReport.mechanical_skipped`, поэтому
против старого `pcb.rs` он не компилируется:

```
$ cp /tmp/wa08/pcb.rs.orig crates/schemkit-core/src/pcb.rs   # sha256 6ce2274d…
$ cargo test -p schemkit-core --test wave_a_pcb
error[E0609]: no field `attrs` on type `Footprint`
error[E0609]: no field `mechanical_skipped` on type `ParityReport`
error: could not compile `schemkit-core` (test "wave_a_pcb") due to 8 previous errors
```

Поэтому красный проверен ещё и на сокращённой версии файла, которая пользуется
только старым API (наблюдаемое поведение — то же самое):

```
running 3 tests
test a_skipped_pad_creates_no_net_difference ... FAILED
test a_board_only_footprint_is_not_a_parity_difference ... FAILED
test pos_file_and_bom_markers_are_not_parity_differences ... FAILED

---- a_board_only_footprint_is_not_a_parity_difference stdout ----
board_only reported as pcb-only: ["MH1"]

---- pos_file_and_bom_markers_are_not_parity_differences stdout ----
(attr board_only): ["MH1"]

---- a_skipped_pad_creates_no_net_difference stdout ----
skipped pad made a net diff: ParityReport { schematic_only: [], pcb_only: [],
  value_mismatch: [], net_diff: [NetDiff { net: "spare", only_schematic: [],
  only_pcb: ["net path /spare"] }, NetDiff { net: "mid", only_schematic:
  ["H1.1"], only_pcb: [] }], schematic_pins: 3, pcb_pads: 3, … }

test result: FAILED. 0 passed; 3 failed; 0 ignored; 0 measured; 0 filtered out
```

### После правки (зелёный)

```
$ cargo test -p schemkit-core --test wave_a_pcb
running 4 tests
test a_board_only_footprint_is_skipped_not_reported_as_pcb_only ... ok
test an_unmarked_footprint_without_a_schematic_pair_is_still_pcb_only ... ok
test a_marked_footprint_that_also_has_a_schematic_pair_stays_clean ... ok
test every_non_schematic_marker_skips_and_build_markers_do_not ... ok

test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

Откат для проверки выполнен копированием (`pcb.rs` до правки лежит в
`/tmp/wa08/pcb.rs.orig`), после отката sha256 файла совпал с исходным, после
возврата — с `a621a5d3…`.

## Приёмка

- **Синтезированная плата с `(attr board_only …)` перестаёт давать
  `pcb-only`** — тест 1, плюс замер 32 → 0 на корпусе.
- **Получает диагностику «mechanical skipped», а не прячется** — новое поле
  `ParityReport.mechanical_skipped`, 39 записей на корпусе, по форме
  `REF LIBRARY (attr: …)`:
  ```
  BeagleBone-Black-Cape: 4 mechanical footprints skipped
      MH3 MountingHole:MountingHole_3.2mm_M3_DIN965 (attr: board_only exclude_from_pos_files exclude_from_bom)
      …
  TI-LaunchPad-BoosterPack-20pin: 1 mechanical footprints skipped
      G1 LOGO (attr: board_only exclude_from_pos_files exclude_from_bom)
  STM32H7_DevEBox: 4 mechanical footprints skipped
      H1 MountingHole:MountingHole_3mm_Pad (attr: exclude_from_pos_files)
      …
  ---- total mechanical skipped = 39
  ```
- **Плата с расхождением без меток по-прежнему даёт `pcb-only`** — тесты 2 и 3.
- **Ложных `pcb-only` из-за меток на корпусе = 0** — таблица выше.
- **Настоящее расхождение на реальной плате остаётся видимым** (отдельно от
  синтетики): у трёх плат корпуса сняли метки (`(attr board_only
  exclude_from_pos_files exclude_from_bom)` → `(attr through_hole)`), и тот же
  код снова всё находит:
  ```
  BeagleBone-Black-Cape              pcb_only=4   →  MH3 MH4 MH1 MH2
  TI-LaunchPad-BoosterPack-20pin     pcb_only=1   →  G1
  STM32H7_DevEBox                    pcb_only=0   →  (у H1…H4 есть символы)
  ```
  То есть подавление даёт именно наличие метки, а не «отверстия игнорируются».

## Что сделано в коде

1. `Footprint` получил `library: String` (id корпуса из
   `(footprint "Lib:Name" …)`) и `attrs: Vec<String>` (все токены строки
   `(attr …)`) + предикат `is_mechanical()`.
2. `attrs_of()` читает токены `(attr …)`.
3. `ParityReport` получил `mechanical_skipped: Vec<String>`; в `is_clean()` он
   **не** участвует — пропуск детали не расхождение.
4. `parity()` собирает множество ссылок механических корпусов (плюс их
   `base_ref`, чтобы `U1A`-разбор не сломался) и снимает их с обеих сторон —
   и из сопоставления ссылок, и из сбора членства сетей. Одностороннего
   снятия не хватило бы: отверстие с символом на схеме
   (`H1…H4` на STM32H7/Nucleo) превратилось бы в `schematic_only`.

Размер правки: `pcb.rs` **+90 / −4** строки (800 → 886), из них 2 — правка
существующего теста под новое поле `Footprint`. Тест — 211 строк, новый файл.
Зависимостей не добавлено.

## Чего правка не делает (передача)

- **Печать в CLI/JSON — зона владельца `main.rs`/`results.rs`.** Данные уже
  готовы: в `run_parity` достаточно блока
  `mechanical footprints skipped (N):` + `r.mechanical_skipped` и ключа
  `"mechanical_skipped"` в JSON-документе рядом с `"pcb_only"`. Пока этого
  блока нет, `schemkit parity` на `Arduino_Mega` печатает
  `PARITY DIFFERENCES` только по сетевым расхождениям, а отверстия просто
  исчезают из вывода — их надо в этот блок вывести, иначе «сообщаем, а не
  прячем» держится только на уровне библиотеки.
- **`attr` символьной стороны схемы** (`on_board` / `exclude_from_sim`) — это
  `03-A5`, зона `kicad.rs`.
- **Пять остальных дыр паритета** (`base_ref`-коллизии, дубликат reference на
  плате, footprint без `Reference`, назначение footprint, одночленные сети) —
  **волна B (WB-01)**, не трогались.

Известная граница правила, которую видно, а не спрятано: 10 корпусов в
библиотеке KiCad имеют `smd exclude_from_bom` — реальная деталь, помеченная
«не в BOM». Если такой детали нет на схеме, она уйдёт в
`mechanical_skipped`, а не в `pcb_only`. Критерий приёмки плана требует
именно такой трактовки; при желании сузить набор до `board_only` — это одна
строка `NON_SCHEMATIC_ATTRS`.

## Проверки

```
CARGO_TARGET_DIR=/var/folders/…/T/opencode/wa4-target cargo test --workspace
```
зелёный на момент сдачи (счётчик по всему воркспейсу выше базовых 320 за счёт
новых тестов параллельных агентов; из моей зоны — 4 новых теста).
`rustfmt --edition 2024 --check` чисто по обоим моим файлам.
`cargo clippy --workspace --all-targets` → `^error` = 0; по `pcb.rs` остаются
ровно те 4 warning'а (`collapsible_if` ×3, `redundant_guards` ×1), что были до
правки, — ни одного нового. `crates/schemkit-ui/gen` удалён, артефактов сборки
в дереве нет.

Харнесс замера (вне репозитория, `/tmp/wa08/`): снапшот дерева с оригинальным
`pcb.rs` (`/tmp/wa08/before`) и снапшот с новым (`/tmp/wa08/after`), оба
используют один и тот же исходник `schemkit-core` и различаются только этим
файлом — так числа «до» и «после» сопоставимы.