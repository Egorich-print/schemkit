# SchemKit — import parity fixes

Дата проверки: 2026-09-25. Канонический путь: `/Volumes/Netac_SSD/ai-workstation/Projects/schemkit`. В workspace нет `.git`, поэтому сравнение выполнялось по исходникам, тестам и независимым oracle-командам.

## 1 Что уже было сделано (и моя проверка этого)

- F-01 уже был закрыт в текущем коде: `parse_kicad_sch` требует единственный корень `kicad_sch`, отклоняет мусор/wrong-root/unterminated input и возвращает ошибку для корректного корня без компонентов. Проверено на `garbage`, `wrong_root`, unterminated fixture и depth cases.
- F-02: геометрический допуск `0.26 mm` уже отсутствовал; привязка использует grid/endpoint и `point_on_segment`, а не proximity merge. До этого прохода near-label fixture уже разделялся. Добавлена bilateral-регрессия.
- F-03/F-04/F-06/F-08: текущий importer уже сохраняет неподдерживаемые детали как `Connector` с `model-substitution` diagnostic, не создаёт второй synthetic rail при explicit source, моделирует net tie как `1 mΩ` и защищён от power-symbol без pin/depth overflow. Проверено тестами и независимыми fixtures.
- F-05 на Project-уровне уже сохранял `net=""` для no-connect и не смешивал одинаковые имена внутри одного root. Но после `compile()` отсутствующий pin всё ещё получал `0`, а ground alias с label `RETURN` мог снова разделяться. Это исправлено ниже.
- F-09 уже имел отдельные проверки missing value, exact ground aliases и Unicode units, но matching всё ещё терял полный sheet path и перезаписывал duplicate leaf names. Это исправлено ниже.
- F-01/F-02/F-03/F-04/F-06/F-08 baseline Polivoks connectivity не ухудшился: реальный KiCAD 10 oracle по-прежнему даёт 61/61 connected nets и 251/251 physical pins.

## 2 Что исправлено сейчас

| Finding | Изменение | Файл:строка | Регрессия |
|---|---|---|---|
| F-05 — ground alias/no-connect после `compile()` | `compile()` больше не дополняет отсутствующие electrical pins строкой `0`: возвращается явная ошибка с required pin count. Явные open pins получают уникальные `__open__...` nodes, поэтому два open pin не соединяются. Nets, связанные с `Ground`, алиасятся в `0`; это не даёт label `RETURN` и ground marker стать разными compiled nodes. | `crates/schemkit-core/src/project.rs:322-357` | `project.rs:696-724`: `open_pins_compile_to_distinct_nets`, `missing_required_pin_is_an_error`, `ground_alias_is_compiled_as_reference_net` |
| F-05 — primary/secondary ground markers | Только выбранный primary ground marker импортируется как `Ground`; secondary ground variant остаётся inert `Power` и не принудительно схлопывается в `0`. Для power-ground с отсутствующим Value используется canonical reference ground. Ground name matching ограничен exact aliases. | `crates/schemkit-core/src/kicad.rs:1161-1200`, `:1276-1289`; `pcb.rs:152-157` | `kicad.rs:1965-1990`, `:2040-2060`; Polivoks compile regression проверяет одновременно `0` и `GNDD` |
| F-09 — sheet path parity | Net matching теперь сохраняет canonical full path, сопоставляет path one-to-one и проверяет membership отдельно для каждого path. Matching duplicate paths больше не перезаписывается через `BTreeMap::insert`; root-vs-child equivalence остаётся поддержанным. | `crates/schemkit-core/src/pcb.rs:169-187`, `:363-480` | `pcb.rs:669-705`: matching duplicate paths clean; differing/ambiguous paths non-clean |
| F-09 — ground/value normalization | `GND*` больше не является широким ground alias: используется фиксированный список. Engineering normalization поддерживает spaced/Unicode forms (`1кОм`, `1 мкОм`, mega/micro units) и сохраняет missing-value mismatch. | `crates/schemkit-core/src/pcb.rs:152-157`, `:194-253` | `pcb.rs:657-666`, `:708-715`; внешний `parity_cases.py` |
| F-02 — near-label false short | Добавлена bilateral-регрессия: labels около обоих wire endpoints не присоединяются и не создают общий net; существующий positive-label случай сохранён. | `crates/schemkit-core/src/kicad.rs:1897-1934` | `label_near_wire_endpoint_does_not_short_the_net`, `bilateral_near_labels_do_not_attach_or_short` |
| F-01 — root/component validation | Проверена существующая matrix: random atom, wrong root, unterminated quote, componentless valid root → error; SAMPLE/SAMPLE8/SAMPLE10 → success. | `crates/schemkit-core/src/kicad.rs:964-1047`, `:1870-1880` | `rejects_non_kicad_unterminated_and_componentless_schematics` и существующие import tests |
| import_diagnostics core contract | Поле остаётся `Vec<String>` с `#[serde(default)]`; добавлен round-trip test для непустого diagnostics. | `crates/schemkit-core/src/project.rs:289-294`, `:670-685` | `project_json_preserves_import_diagnostics` |

## 3 Контракт `import_diagnostics`

### Данные и совместимость

- `Project.import_diagnostics` — сериализуемый `Vec<String>`, по умолчанию пустой. Старый `.skproj` без поля принимается через `#[serde(default)]`; неизвестные consumers не получают изменений в `nets`, `dc` или `issues`.
- KiCAD importer уже наполняет его model substitutions, net-name/rail conflicts, unsupported hierarchy/bus и deliberate no-connect сообщениями.

### CLI

- При KiCAD/`.skproj` запуске каждая запись печатается на stderr как `warning: ...` до compile; stdout analysis/query contract не изменён.
- `--inspect` JSON всегда содержит отдельный top-level массив `"import_diagnostics": []`. Массив не смешивается с `issues.floating_pins` и `issues.no_connect_pins`.
- `parity --json` также содержит top-level `import_diagnostics`; текстовый parity mode печатает те же warnings на stderr.
- Help описывает поле и stderr-контракт. Пример фактического CLI-вызова:

```text
warning: model-substitution: FB1 (Device:FerriteBead): ferrite bead model is unsupported; retained as Connector
"import_diagnostics": [
  "model-substitution: FB1 (Device:FerriteBead): ferrite bead model is unsupported; retained as Connector"
]
```

Netlist loader diagnostics продолжают идти через существующий stderr-путь; поле `Project.import_diagnostics` относится к KiCAD/Project import.

### UI

- `load_source` копирует `Project.import_diagnostics` при открытии `.kicad_sch` и `.skproj`; `source_info` возвращает их в `graph.diagnostics`.
- `App.svelte` показывает список строк рядом с основной областью issues/error под заголовком `Import diagnostics (N)`. Список минимальный, не меняет graph/simulation schema.
- UI regression `project_import_diagnostics_reach_source_info` проверяет, что diagnostic не теряется между core loader и Tauri payload.

## 4 Сознательно не исправлено

1. F-07: child-sheet path-aware loading, hierarchical labels и bus/vector connectivity не реализованы; importer сообщает `unsupported hierarchy/connectivity`, а не делает вид, что connectivity полна.
2. F-03: неподдерживаемые детали не получают новые физические SPICE-модели; они остаются `Connector` и видимы через diagnostics. Это сознательно безопаснее silent substitution.
3. F-04: numeric rails всё ещё идеализируются в источники к `0`; добавлена явная model-assumption диагностика и защита от второго источника, но full supply-domain policy не реализована.
4. F-10/F-11 и численные findings из `tests-docs-hygiene.md` не трогались: exact float JSON policy, unknown future KiCAD sections, solver/measurement/netlist debt остаются отдельными задачами.
5. `cargo fmt --all -- --check` и `cargo clippy --workspace --all-targets -- -D warnings` остаются красными из-за baseline debt в широком workspace; массовое форматирование не выполнялось, чтобы не менять запрещённые файлы.
6. Коммитов не создавал.

## 5 Команды и вывод

| Команда | Результат |
|---|---|
| `rustc --version; cargo --version; kicad-cli version` | `1.98.0`, `1.98.0`, `10.0.6` |
| `cargo test --workspace` | **PASS: 175 total** — 152 core + 5 Polivoks + 2 plot + 11 UI + 5 CLI |
| `cargo check --workspace` | **PASS**; existing `unused_mut` warning in `solver.rs` |
| `npm run build` в `crates/schemkit-ui/ui` | **PASS**, 128 modules; existing Svelte warning `.back .rot` в `App.svelte:779` |
| `python3 .../audit-import/parser_cases.py` | garbage/wrong-root/unterminated/power-no-pin/depth → `rc=1`; normal KiCAD cases → `rc=0` |
| `kicad-cli sch export netlist ...` + `compare_connectivity.py` на реальном Polivoks | `kicad_connected_nets 61`, `schemkit_connected_nets 61`, `kicad_connected_pin_nodes 251`, `schemkit_connected_pins 251`, `partition_equal True`, missing/extra `0/0` |
| Реальный Polivoks CLI run | `run_rc=0`; 32 diagnostics видимы на stderr; 61/61 и 251/251 сохранены |
| Реальный Polivoks schematic↔PCB parity | `parity_rc=0`, `clean=True`, `schematic_pins=251`, `pcb_pads=279`; JSON содержит 32 diagnostics |
| `near_label.kicad_sch` + `kicad-cli` + SchemKit | `partition_equal=True`, `R1=[N0,N1]`, `R2=[DATA[0],N2]`; ложный short отсутствует |
| `parity_cases.py` | missing values и differing paths → non-clean; `1кОм` и root/sheet equivalent cases → clean; deterministic output=true |
| `cargo fmt --all -- --check` | **FAIL, rc=1** (baseline formatting drift) |
| `cargo clippy --workspace --all-targets -- -D warnings` | **FAIL, rc=101** (baseline lint debt) |

## 6 Открытые вопросы

1. Нужно ли во вторичном API различать secondary ground marker и обычный `Power` отдельным enum-вариантом, или текущий минимальный `Power`-marker контракт достаточен?
2. Должны ли unsupported KiCAD components блокировать DC, или diagnostic-only режим с сохранённой геометрией является согласованной политикой для следующего этапа?
3. Следует ли переносить `import_diagnostics` из netlist loader в общий versioned inspect schema, или оставить поле KiCAD/Project-specific?
4. Нужны ли сохранённые real KiCAD 7/8/9 fixtures в CI; в этом проходе oracle реальной KiCAD 10 Polivocks и inline KiCAD 7/8-style samples прошли, а KiCAD 9 112/378 остаётся подтверждённым предыдущим аудитом.
5. Перед следующим merge стоит отдельно разобрать baseline fmt/clippy и solver numerical findings, не смешивая их с import/parity fixes.

Отчёт: `/Volumes/Netac_SSD/ai-workstation/Projects/schemkit/docs/global-audit/import-parity-fixes.md`.
