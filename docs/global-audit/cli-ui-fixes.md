# SchemKit — CLI / Tauri / Svelte fixes

Дата проверки: 2026-09-25. Проект: `/Volumes/Netac_SSD/ai-workstation/Projects/schemkit`.

Изменения ограничены `crates/schemkit-cli/src/main.rs`, `crates/schemkit-ui/src/lib.rs`, UI-файлами и Tauri-конфигурацией. Новые зависимости не добавлялись; `npm install` не выполнялся. README, STATUS, CHANGELOG и `schemkit-core` не редактировались.

## 1 Что исправлено

| Finding | Изменение | Файл:строка | Проверка |
|---|---|---|---|
| F-01 — false success при провале AC/transient/PSD/измерений | Ошибки анализа накапливаются в `analysis_failed`; при failure CLI завершает работу с кодом `1` до экспорта. JSON/CSV/plot/meas-файлы не создаются. Non-finite DC/transient/AC/PSD data отвергается. | `crates/schemkit-cli/src/main.rs:591-624`, `:626-675`, `:677-810` | AC singular: `ac failed ...`, `exit=1`, JSON-файл отсутствует. Неизвестный PSD node: `exit=1`. |
| F-02 — молчаливые ошибки записи | Все CLI exports проходят через `write_export`; ошибка записи идёт в stderr, успешный маркер не печатается, итоговый код становится `1`. Parity JSON использует тот же путь. | `main.rs:239-254`, `:396-423`, `:812-877` | `--json /tmp`, `--csv /tmp`, `--plot /tmp`: `cannot write ...`, каждый `exit=1`. |
| F-03 — loose CLI parser и suffixes | Убраны defaults для отсутствующих значений и игнорирование неизвестных аргументов. Все числовые CLI-опции и `.tran`/`.ac` используют `schemkit_core::unit::parse_value`; malformed directives — ошибка. N остаётся целым числом. | `main.rs:12-48`, `:124-217`, `:220-237`; тесты `main.rs:1310-1344` | `--tran 1u 2m --ac 1 1Meg 3` принимается; unknown option и missing value дают `2`; тесты проходят. |
| F-04 — Tauri `ui/ui` hooks | Hooks запускаются из `ui/`: `npm run dev` и `npm run build`, без второго `--prefix ui`. `frontendDist` оставлен `ui/dist`. | `crates/schemkit-ui/tauri.conf.json:7-10` | `cargo tauri build --ci` собрал app и DMG; `cargo tauri dev --no-watch` дошёл до Vite и запуска приложения без `ui/ui/package.json`. |
| F-05 — netlist inspect без values/issues и неполные terminals | CLI извлекает реальные numeric values, BJT C/B/E и terminal labels; JSON всегда содержит `format` и `issues`. Netlist получает стабильные `issues`, даже если `no_connect_pins` пуст. | `main.rs:1014-1060`, `:1140-1235` | `.cir --inspect` показывает R1 `1000.0`, V1 `1.0`, `format: netlist`, `issues`. |
| F-06 — ambiguous/no-match queries как успех | Exact match сохраняется; substring принимается только при единственном совпадении. No-match и ambiguity печатают actionable stderr и возвращают `1`. `--find` без результата также возвращает `1`. | `main.rs:1140-1354` | `--net __no_such_net__` и `--find __no_such_text__`: `exit=1`. |
| F-07 — `null`/NaN как успешный результат | CLI проверяет finite до экспорта; PSD без transient/unknown node/слишком короткой записи считается ошибкой. Tauri DC/transient/AC также проверяют finite и границы. UI DC table показывает `—`, а не физический `0 V`. | `main.rs:569-572`, `:595-600`, `:633-648`, `:713-805`; `crates/schemkit-ui/src/lib.rs:442-576`; `ui/src/lib/DcTable.svelte:16-90` | `zero-r.cir`: `DC solve returned non-finite data`, `exit=1`; UI helper test на non-finite проходит. |
| F-09 — `--netlist-out` зависел от DC | Netlist export выполняется после parse/load и до solver; режим экспортирует normalized netlist и завершает работу без анализа. | `main.rs:539-545`; help `:264-266` | `mosfet-only.cir --netlist-out /dev/null` завершился `0` без DC solve. |
| F-10 — UI loader обходил `load_file` | Path loader использует core `load_file`, inline text — core `load_text`; diagnostics возвращаются в graph как `diagnostics`. | `crates/schemkit-ui/src/lib.rs:25-61`, `:581-588`; `ui/src/lib/api.ts:34-45` | UI test `path_loader_resolves_includes` проходит. |
| F-11 — BJT emitter и нулевые values | Общий terminal extraction сохраняет BJT C/B/E, MOSFET D/G/S/B и controlled-source terminals. `value_num` берётся из R/C/L/V/I и gain, а не всегда `0.0`; auto-layout получает все pins. | `lib.rs:322-414`; `ui/src/lib/SchematicView.svelte:250-270` | UI test `graph_preserves_terminal_order_and_values` проходит. |
| F-12 — CPU-bound Tauri IPC | `source_info`, `analyze_source`, `export_netlist` и `save_text` являются async commands и выполняют blocking work через `tauri::async_runtime::spawn_blocking`. AC ограничен 2000 points, transient — 2 000 000 steps. | `lib.rs:421-576`, `:581-706` | `cargo test -p schemkit-ui` проходит; dev smoke достигает запуска Tauri app. |
| F-13 — AC stimulus был 1 V в API, 1 A в коде | Оставлен безопасный и явный контракт: при выбранном `AC in` добавляется 1 A current source. Result metadata содержит `stimulus`, UI показывает его и подписывает magnitude как `magnitude (dB)` / `|V| (V)`, а не `gain`. Несуществующий net отвергается. | `lib.rs:489-575`; `ui/src/lib/api.ts:65-77`, `:100`; `ui/src/lib/ResultsPanel.svelte:111-130` | UI test проверяет `stimulus.kind=current`, `magnitude_A=1.0`; Vite build проходит. |
| F-14 — stale results и overlapping runs | Source load и analysis получили revision IDs; смена источника очищает graph/result, late completion не может записать старый result. Run/export/startup errors перехватываются. | `ui/src/App.svelte:41`, `:263-317`, `:319-366`, `:403-457` | Vite build проходит; статический state contract компилируется в Svelte 5. |
| F-15 — UI показывал nonfinite как 0 | Backend не отдаёт nonfinite payload; DC table дополнительно трактует missing/nonfinite как `—`. | `lib.rs:442-476`; `ui/src/lib/DcTable.svelte:16-90` | UI test `analysis_rejects_invalid_limits_and_nonfinite_data` проходит. |
| F-16 — spread по большим массивам | Убраны `Math.min/max(...largeArray)` в bounds, voltage coloring, chart x-range и layout; используются обычные циклы/reduce. | `ui/src/lib/SchematicView.svelte:208-242`, `:334-358`, `:498-524`; `Chart.svelte:37-53`; `layout.ts:49-56`; `DcTable.svelte:27-34` | Vite build проходит; runtime browser regression test в проект не добавлялся. |
| F-17 — keyboard/contrast | Интерактивные SVG parts получили focusable tabindex; DC rows получили Enter/Space; dim color повышена до `#8b9bb0`. | `SchematicView.svelte:649-666`; `DcTable.svelte:65-82`, `:129-149`; `ui/src/app.css:10-13` | Vite build проходит. |
| F-08 — CSV escaping | UI export экранирует запятые, кавычки и переводы строк через локальный `csvCell`. | `ui/src/App.svelte:369-400` | Vite build проходит. CLI/core boundary остаётся отдельным долгом, см. раздел 3. |

Добавлены inline Rust tests: 5 CLI tests в `main.rs:1307-1354` и 10 UI backend tests в `lib.rs:808-980`, включая suffixes, unknown/missing args, exit-code mapping, export error, include loader, terminal/value graph, non-finite и limits.

## 2 Контракты exit-кодов/JSON до и после

Выбранная JSON-политика: при провале любого запрошенного анализа новый JSON-файл **не пишется**. Успешный JSON не получает искусственный `status:error`; причина всегда идёт в stderr, exit code — `1`. Успешный JSON сохраняет прежнюю стабильную структуру `nets`/`dc`/`transient`/`ac`.

| Сценарий | До | После |
|---|---|---|
| Успешный DC/tran/AC и экспорт | `0`, файл мог отсутствовать при write error | `0`, файл создан; write error отдельно даёт `1` |
| AC/transient/PSD/measurement failure | Часто `0`, stderr и/или частичный JSON | `1`, явный stderr; JSON/CSV/plot/meas export не создаётся |
| Non-finite DC/tran/AC/PSD | `0`, `null`/`NaN`/пустой результат возможны | `1`, non-finite data отвергается до экспорта |
| `--csv`, `--json`, `--plot`, `--meas-json` в несуществующий/недоступный путь | Часто `0`; plot мог написать success | `1`, `cannot write ...` в stderr |
| `--connectivity-out` / parity JSON write failure | `0` или только stderr | `1` |
| Unknown option после input | `0`, опция игнорировалась | `2`, `unknown or unexpected argument` |
| Missing option value | `0`, использовался default | `2`, `... needs a value` |
| Invalid `.tran`/`.ac` directive | Warning/default или silent fallback | `2`, actionable directive error |
| `--net`/`--part` no-match | `0` | `1` |
| Ambiguous `--net`/`--part` | Несколько результатов, `0` | `1`, перечислены кандидаты |
| `--find` no-match | `0`, пустой stdout | `1`, `no matches` |
| `--netlist-out` при DC singular | `1`, файл не создавался | `0`, normalized netlist создаётся без запуска DC |
| Parity drift | `1` | `1` без изменения |

Итоговые коды: `0` — успех; `1` — runtime/query/export failure; `2` — invalid command line. Help теперь описывает эти коды, suffixes, export-only netlist и query matching.

## 3 Сознательно не исправлено

1. **F-08 в core CSV helper.** `crates/schemkit-core/src/results.rs:39-179` не редактировался по ограничению задачи. CLI всё ещё вызывает `DcReport/TransientReport/AcReport::to_csv()` в `main.rs:824-831`, поэтому запятая/кавычка в имени net может испортить CLI CSV. UI-side исправлен в `App.svelte:369-400`. Нужен общий CSV escaping helper в core и его использование всеми report consumers.
2. **Атомарная запись.** CLI проверяет write result и возвращает nonzero, но запись остаётся обычным `fs::write`; crash midway может оставить partial artifact. Temp+rename не добавлялся, чтобы не расширять diff и не менять file UX.
3. **Cancellation/progress для Tauri analysis.** Worker pool убирает blocking main thread и добавлены явные bounds, но underlying solver не имеет cancellation token/progress protocol. Длительный run нельзя отменить после IPC dispatch; UI показывает busy state.
4. **Unsaved inline include base path.** Файловый `.cir` теперь использует `load_file` с исходным каталогом. Для несохранённого inline editor нет отдельного source directory/API, поэтому include относительно editor origin всё ещё требует CWD/search path.
5. **Полный browser/WebView regression harness.** В `ui/package.json` нет `lint`, `typecheck` или test script, а новые зависимости запрещены. Проверены Vite build и Rust inline tests; автоматизированного Playwright/WebView теста interleaving/cancel нет.
6. **Core numerical ownership.** Нечисловые проверки добавлены на CLI/UI boundary, но `schemkit-core` numerical issues (например, raw 0Ω stamps) не менялись.

## 4 Команды и вывод

### Baseline reproduction до фикса

```text
$ target/debug/schemkit <audit-ac.cir> --headless --ac 100 100k 3 --json /tmp
ac failed at 100 Hz: AC matrix singular
rc=0

$ target/debug/schemkit <rc.cir> --headless --json /tmp
# write failure был silently swallowed
rc=0

$ cargo tauri dev --no-watch
Running BeforeDevCommand (`npm run dev --prefix ui`)
... /crates/schemkit-ui/ui/ui/package.json
rc=254

$ cargo tauri build --ci
Running beforeBuildCommand `npm run build --prefix ui`
... /crates/schemkit-ui/ui/ui/package.json
rc=1
```

### Fresh-binary checks после фикса

```text
$ target/debug/schemkit <audit-ac.cir> --headless --ac 100 100k 3 --json /tmp/schemkit-failed-ac-fixed.json
ac failed at 100 Hz: AC matrix singular
failed_ac_exit=1
# файл не создан

$ target/debug/schemkit <rc.cir> --headless --json /tmp
cannot write /tmp: Is a directory (os error 21)
json_dir_exit=1

$ target/debug/schemkit <rc.cir> --headless --csv /tmp
cannot write /tmp: Is a directory (os error 21)
csv_dir_exit=1

$ target/debug/schemkit <rc.cir> --headless --tran 1e-3 2e-3 --plot /tmp
cannot write /tmp: Is a directory (os error 21)
plot_dir_exit=1

$ target/debug/schemkit <rc.cir> --tran 1u 2m --json /tmp/schemkit-suffix-fixed.json
wrote JSON to /tmp/schemkit-suffix-fixed.json
suffix_exit=0
# последний transient time: 0.002

$ target/debug/schemkit <rc.cir> --definitely-unknown --headless
error: unknown or unexpected argument '--definitely-unknown'. Use --help.
unknown_exit=2

$ target/debug/schemkit <rc.cir> --headless --tran
error: --tran needs a value. Use --help.
missing_tran_exit=2

$ target/debug/schemkit <rc.cir> --net __no_such_net__
no net matches '__no_such_net__'
no_net_exit=1

$ target/debug/schemkit <mosfet-only.cir> --headless --netlist-out /dev/null
wrote netlist to /dev/null
netlist_only_exit=0
```

### Quality gates

```text
$ cargo test --workspace
155 passed; 0 failed
  5 CLI, 133 core, 5 Polivoks fixture, 2 plot, 10 UI backend

$ cargo check --workspace
PASS

$ npm run build
PASS; 128 modules transformed
  existing warning: src/App.svelte:767:2 Unused CSS selector ".back .rot"

$ cargo tauri build --ci
PASS; built target/release/schemkit-ui
PASS; bundled SchemKit.app and SchemKit_0.1.0_aarch64.dmg

$ cargo tauri dev --no-watch
PASS smoke: Vite ready on http://localhost:5173/, Tauri app started
Process was stopped by the 30-second smoke-test timeout, not by an app error.
```

`cargo clippy --workspace --all-targets -- -D warnings` и `cargo fmt --all -- --check` остаются красными на pre-existing debt в `schemkit-core`/formatting drift; core не редактировался. `npm run` показывает только `dev` и `build`, поэтому отдельных frontend lint/typecheck/test scripts нет.

## 5 Что нужно поправить в README/STATUS

Файлы не менялись по запросу; владельцу нужно обновить:

1. `README.md:29` и `STATUS.md:41-42`: текущий результат — **155 tests**, не 117; UI backend — 10, CLI — 5.
2. `README.md:32,44-48`: `demos/rc_transient.cir` и `noise.cir` отсутствуют; заменить на существующие demo-файлы или добавить fixtures.
3. `README.md:53-55` / `docs/PROJECT_STATE.md:124-127`: сделать `cd crates/schemkit-ui && cargo tauri dev` основным dev entry point. Ручной Vite workaround можно оставить только как альтернативу; не использовать hook-команду с лишним `--prefix ui` из `ui/`.
4. `docs/PROJECT_STATE.md:67-84`: обновить inspect schema — добавлены `format`, стабильный `issues` для netlist, реальные BJT terminal labels и numeric values.
5. `docs/PROJECT_STATE.md:103`: добавить `parse_engineering_value` в список Rust commands.
6. `docs/PROJECT_STATE.md:120-121`: явно назвать AC injected stimulus 1 A current source и magnitude/phase units; `gain (dB)` больше не используется.
7. `docs/PROJECT_STATE.md:57,130-134` и `STATUS.md:39-45`: обновить test count/coverage и отдельно отметить, что CLI имеет finite/range validation, а UI имеет лимиты AC 2000 points и transient 2 000 000 steps.

Отчёт: `/Volumes/Netac_SSD/ai-workstation/Projects/schemkit/docs/global-audit/cli-ui-fixes.md`.
