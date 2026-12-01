# KiCAD MOSFET import fixes

Дата проверки: 2026-09-25. Изменения ограничены `crates/schemkit-core/src/kicad.rs`; `solver.rs`, `netlist.rs`, `schematic.rs`, `project.rs`, CLI/UI и остальные исходники не менялись.

## 1 Что изменено

| Файл:строка | Что изменено |
|---|---|
| `crates/schemkit-core/src/kicad.rs:297-309` | В `KicadSymbol` добавлено сохранение свойств символа с нормализованными именами. Это позволяет использовать точные поля `VTO`/`VTH`, `KP`, `LAMBDA`, `GAMMA`, `PHI`, `W`, `L` и `TYPE`. |
| `crates/schemkit-core/src/kicad.rs:627-758` | `extract_symbol` собирает свойства размещённого символа, включая KiCAD 8/9/10 UUID-pin flow. |
| `crates/schemkit-core/src/kicad.rs:809-985` | Добавлены определение канала N/P, таблицы известных MOSFET-маркеров, проверка уникальности терминалов и построение порядка D/G/S/B. |
| `crates/schemkit-core/src/kicad.rs:988-1124` | После BJT-классификации добавлена MOSFET-классификация. Порядок выводов строится по именам `G`, `D`, `S`, `B`/`Body`/`Bulk`/`Substrate`, а не по номерам или позиции pin. |
| `crates/schemkit-core/src/kicad.rs:1509-1620` | `ComponentKind::Mosfet` получает Level 1-параметры и `TYPE`; для 3-terminal GDS-символа четвёртый bulk-net создаётся как source-net с явной `model-assumption` диагностикой. |
| `crates/schemkit-core/src/kicad.rs:2178-2360` | Добавлены inline-тесты NMOS, PMOS, неизвестных/лишних пинов, BJT, диода и Connector; существующая Polivoks-регрессия сохранена. |

Для неподдерживаемой/неоднозначной MOSFET-топологии diagnostic теперь говорит `no electrical model applied`, а не создаёт впечатление, что она получила MOSFET-модель.

## 2 Как распознаются MOSFET-символы

### Канал и семейство

1. `TYPE` из свойств символа имеет приоритет: `N`/`NMOS`/`N-FET` или `P`/`PMOS`/`P-FET`, а также числовой тип (`>= 0` трактуется как N по текущему контракту `project.rs`).
2. Если тип не указан, канал ищется в `lib_id` и `Value` регистронезависимо.
3. Явные маркеры `NMOS`/`N_MOS`/`N-MOS`/`NFET`/`N_FET`/`N-FET`/`N-channel` и аналогичные P-маркеры дают N/P.
4. Известные типовые детали также распознаются по имени: `2N700*`, `BSS138`, `AO3400`, `FQP*`, `ZVN*`, `DMG*` — N; `IRF9*`, `FQA*`, `ZVP*`, `DMP*`, `SI7*` — P; `IRF4/5/6/7/8*` — N.
5. `Device:M*`, `Transistor_FET:*` и MOSFET-подобные имена без явного канала не угадываются: они получают diagnostic о неопределённом типе.
6. BJT с `B/C/E` проверяется раньше MOSFET и сохраняет прежнюю классификацию. `Q_NJFET_GDS` не превращается в MOSFET.

### Терминалы

| Имя pin | Модельная роль |
|---|---|
| `G` / `Gate` | gate |
| `D` / `Drain` | drain |
| `S` / `Source` | source |
| `B` / `Body` / `Bulk` / `Substrate` | bulk/body |

- Каждый обязательный терминал должен быть уникальным; повтор или отсутствие `G/D/S` дают `MOSFET pin mapping is unsupported`.
- Лишние имена не выбрасываются: они добавляются в `pin_pts`/`pin_labels`/`nets` после D/G/S/B и попадают в `import_diagnostics` как `extra/unknown pin(s)`, не используемые Level 1.
- Если bulk отсутствует, для трёх-terminal GDS-модели создаётся виртуальный четвёртый net, равный source; это явно отмечается diagnostic-ом. Это нужно текущему `ComponentKind::Mosfet`, у которого `electrical_pins() == 4`.
- Неизвестная/неоднозначная MOSFET-топология не получает `ComponentKind::Mosfet`; она сохраняется как неподдерживаемый символ с видимой диагностикой.

### Level 1 параметры

`Project::compile` читает `TYPE` и `VTH`, поэтому свойство `VTO` нормализуется в `VTH`. Значения по умолчанию:

| Параметр | N-канал | P-канал |
|---|---:|---:|
| `TYPE` | `1.0` | `-1.0` |
| `VTH` | `0.8` | `-0.8` |
| `KP` | `3e-5` | `3e-5` |
| `LAMBDA` | `0.0` | `0.0` |
| `GAMMA` | `0.0` | `0.0` |
| `PHI` | `0.6` | `0.6` |
| `W` | `100u` | `100u` |
| `L` | `1u` | `1u` |

Числовые свойства с engineering suffix (`0.85`, `4e-5`, `200u`, `2u`) переопределяют defaults. `Value` используется для определения канала/известной детали, но произвольная строка Value не интерпретируется как набор SPICE-параметров.

## 3 Тесты и команды

| Команда | Результат |
|---|---|
| `cargo test -p schemkit-core --test polivoks` | PASS: 5/5. BJT BC847, зеркала/повороты, ground/net-tie и отсутствие ложных floating pins не изменились. |
| `cargo test --workspace` | PASS: 202 total — 179 core, 5 Polivoks, 5 CLI, 2 plot, 11 UI. |
| `cargo check --workspace` | PASS. Остались только существующие warnings в `netlist.rs:94` и `solver.rs:664,708,776`. |
| `kicad-cli sch export netlist ...` + `compare_connectivity.py` на реальном Polivoks | PASS: `kicad_connected_nets=61`, `schemkit_connected_nets=61`, `kicad_connected_pin_nodes=251`, `schemkit_connected_pins=251`, `partition_equal=True`, missing/extra `0/0`. |
| `cargo clippy --workspace --all-targets -- -D warnings` | FAIL из-за baseline debt в `complex.rs`, `measure.rs`, `netlist.rs`, `pcb.rs`, `schematic.rs`, `solver.rs` и старых участках `kicad.rs`; новые MOSFET-фрагменты проверяются компилятором и не являются причиной этого запуска. |
| `cargo fmt --all -- --check` | FAIL из-за уже существующего форматирования в workspace; массовый fmt не выполнялся, чтобы не менять запрещённые файлы. |

## 4 Что осталось на потом

1. Level 2/3 MOSFET, BSIM-подобные эффекты, температурные зависимости, junction capacitance и другие vendor model cards.
2. Автоматическое извлечение SPICE-параметров из произвольного строкового `Value` вида `VTO=... KP=...`; сейчас поддержаны отдельные свойства и известные part-name markers.
3. JFET и другие FET-семейства, MOSFET с неоднозначным каналом, конфликтующими terminal names или multi-unit MOSFET.
4. `CGS`, `CGD`, `CGB` и иные паразитные параметры, если для реальных проектов понадобится учитывать их явно.
5. Для BJT-подобных MOSFET-библиотек и BC807-подобных параметров нужны отдельные datasheet/model-card политики; этот проход не смешивает BJT и MOSFET модели.

## 5 Что нужно изменить в `project.rs`

Для поддерживаемого GDS/GDSB MOSFET функциональных правок в `project.rs` не требуется: импортёр всегда передаёт четыре nets, а bulk при отсутствии физического B корректно связывает с source.

Для буквального выполнения требования «не Connector» для неподдерживаемых MOSFET нужна отдельная правка `project.rs` (в рамки этого задания не вносилась):

1. Добавить в `ComponentKind` (`project.rs:14-45`) отдельный `Unsupported`/`Unmodeled` вместо использования `Connector` как sentinel-а.
2. Обновить exhaustive `prefix`, `as_str`, `pin_count`/`electrical_pins` и `Project::compile` (`project.rs:360-371`, `:465-531`) так, чтобы `Unsupported` не компилировался в электрическую модель.
3. Обновить UI/CLI-представление kind и JSON-совместимость. До этого `kicad.rs` может только честно вернуть существующий `Connector` как retention sentinel с diagnostic `no electrical model applied`; это не silent substitution, но enum-уровневая часть требования остаётся невыполненной.

Отдельно (на тот момент открыто, **закрыто 2026-09-25**): `project.rs` при
отсутствующем четвёртом net использовал `n2` (gate) как bulk. Fallback заменён
на `n3` (source) — см. `CHANGELOG.md` 2026-09-25.

Итог: happy path NMOS/PMOS и связность Polivoks проверены; главный остаточный риск — отсутствие отдельного enum-состояния `Unsupported` и ограниченный Level 1 model coverage.
