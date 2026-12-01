# SchemKit — CLI / Tauri / Svelte audit

> **Historical snapshot (2026-09-24).** Findings below were valid for the code of that day and have since been fixed; see the `-fixes` reports, `CHANGELOG.md` 2026-09-25 and `fix-verification.md`. Test counts and BLOCKED verdicts in this file describe the pre-fix state.

Дата проверки: 2026-09-24. Канонический проект: `/Volumes/Netac_SSD/ai-workstation/Projects/schemkit`. Режим: read-only; production-код не изменялся. Вручную добавлен только этот отчёт; build-generated `ui/dist` не относится к authored changes. Временные fixtures и harness находятся только в `/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/audit-cli/`.

Toolchain: `rustc 1.98.0`, `cargo 1.98.0`, Node `v26.9.0`, macOS arm64. В workspace нет `.git`, поэтому git-diff/status как доказательство неизменности недоступны.

Severity: **Blocker** — ломает заявленный entry point или допускает ложный успех; **Major** — ломает обычный CLI/UI/data contract; **Minor** — локальная надёжность, accessibility или эксплуатационная гигиена.

## 1 Verdict

**BLOCKED: CLI и desktop UI нельзя считать trustworthy для agent-facing и обычного пользовательского сценария.** Числовой baseline и Vite frontend зелёные, но CLI возвращает `0` после провала AC и при отсутствии экспортированного файла, Tauri dev/build не запускаются, а UI имеет собственные несовпадения с CLI по loader, graph topology и AC-stimulus semantics.

Топ-5:

1. **Blocker — CLI false success.** Провал AC печатается в stderr, но процесс завершается `0`; `--json` всё равно пишет валидный частичный JSON без секции `ac`. Неудачный CSV/JSON/plot export также может быть безошибочным, а `--meas-json`/connectivity export — ошибка без ненулевого кода.
2. **Blocker — Tauri entry points сломаны.** `beforeDevCommand` и `beforeBuildCommand` запускаются из `ui/`, но добавляют `--prefix ui`; получается `ui/ui/package.json`. И `cargo tauri dev`, и `cargo tauri build` падают до запуска приложения.
3. **Major — CLI parser принимает опечатки и неверные числа как успешный запуск.** Неизвестные flags после input игнорируются, отсутствующие значения заменяются defaults, а `--tran 1u 2m`/`--ac 1 1Meg 3` не используют тот же suffix parser, что directives.
4. **Major — UI graph/loader не эквивалентен CLI.** UI вызывает `parse_netlist` для path `.cir` и не разрешает includes; BJT graph возвращает только base/collector и теряет emitter, а numeric values для netlist components становятся `0.0`.
5. **Major — desktop analysis blocking и AC contract неясны.** Tauri commands синхронные и CPU-bound; по контракту Tauri v2 они выполняются на main thread. Одновременно API комментирует AC injection как `1 V`, код добавляет `1 A`, а UI называет результат `gain (dB)`.

Положительный baseline: `cargo test --workspace` проходит (`117`), `cargo test -p schemkit-ui` проходит (`6`), Vite build проходит. Это не отменяет findings: они находятся на CLI/UI boundaries, которые текущие тесты не покрывают.

## 2 Findings

### F-01 — Blocker: failed analysis returns success and partial JSON

- **Контракт:** `crates/schemkit-cli/src/main.rs:507-579`. Transient failure только пишет `transient failed`; AC failure ставит `ok=false`, ломает цикл, но не меняет финальный exit code. Экспорт выполняется позже в `main.rs:689-722`.
- **Доказательство:**

```text
$ ./target/debug/schemkit /Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/audit-solver/inductor-ac.cir --headless --ac 100 100k 3 --json /tmp/sk-ac-failed.json
ac failed at 100 Hz: AC matrix singular
wrote JSON to /tmp/sk-ac-failed.json
rc=0
json_keys=['dc', 'nets'] ac_present=False
```

- **Impact:** CI/agent получает exit `0` и валидный JSON, хотя запрошенный AC sweep отсутствует. Для transient используется тот же путь `main.rs:527-529`; при ошибке запрос также может быть потерян при export.
- **Минимальный фикс:** накапливать analysis errors, возвращать ненулевой exit при любом запрошенном failure и не записывать успешный artifact без запрошенного результата; при необходимости добавить машинный `status/errors` рядом с report.

### F-02 — Major: export write failures have inconsistent exit semantics

- **Контракт:** `main.rs:689-750` игнорирует ошибки `fs::write` для `--meas-json`, `--csv`, `--json`; plot дополнительно печатает success без проверки. Для `--netlist-out` есть `exit(1)` в `main.rs:756-762`. Parity JSON только логирует ошибку в `main.rs:333-347`.
- **Доказательство:**

```text
$ ./target/debug/schemkit <rc.cir> --headless --csv /tmp
csv rc=0 out=[] err=[]
$ ./target/debug/schemkit <rc.cir> --headless --json /tmp
json rc=0 out=[] err=[]
$ ./target/debug/schemkit <rc.cir> --headless --tran 1e-3 2e-3 --plot /tmp
plot rc=0 out=[wrote transient plot to /tmp]
$ ./target/debug/schemkit <rc.cir> --headless --tran 1e-3 2e-3 --meas-json /tmp
meas rc=0 err=[cannot write /tmp: Is a directory (os error 21)]
$ ./target/debug/schemkit <rc.cir> --inspect --connectivity-out /tmp
conn rc=0 err=[cannot write /tmp: Is a directory (os error 21)]
$ ./target/debug/schemkit <rc.cir> --headless --netlist-out /tmp
netlist rc=1 err=[cannot write /tmp: Is a directory (os error 21)]
```

  Для clean Polivoks parity `--json /tmp` также дал `PARITY OK` и `rc=0` при `cannot write /tmp`.
- **Impact:** caller не может отличить отсутствующий artifact от успешного; один и тот же класс ошибки имеет разные exit codes.
- **Минимальный фикс:** один общий export-result/status path, ненулевой exit при write failure, атомарная запись через temp+rename.

### F-03 — Major: option parser silently accepts malformed commands and mishandles suffixes

- **Контракт:** `main.rs:73-190`. Unknown argument после input попадает в `other` и просто игнорируется; missing values используют defaults. `--tran`/`--ac` используют `str::parse()` (`:99-110`), тогда как directives используют `unit::parse_value` (`:23-40`).
- **Доказательство:**

```text
$ ./target/debug/schemkit <rc.cir> --definitely-unknown --headless
unknown_after_rc=0 stdout_bytes=0 stderr_bytes=0
$ ./target/debug/schemkit <rc.cir> --headless --tran
missing_tran_rc=0 stdout_bytes=0 stderr_bytes=0
$ ./target/debug/schemkit <rc.cir> --headless --ac
missing_ac_rc=0 stdout_bytes=0 stderr_bytes=0
$ ./target/debug/schemkit <rc.cir> --headless --json
missing_json_rc=0 stdout_bytes=0 stderr_bytes=0
$ ./target/debug/schemkit <rc.cir> --headless --net
missing_net_rc=0 stdout_bytes=0 stderr_bytes=0
$ ./target/debug/schemkit <rc.cir> --headless --tran 1u 2m --json /tmp/sk-suffix.json
n=11 times=[0.0, 0.001, ..., 0.01]
$ ./target/debug/schemkit <rc.cir> --headless --ac 1 1Meg 3 --json /tmp/sk-ac.json
[1.0, 31.622776601683793, 1000.0]
```

- **Impact:** typo или потерянный positional argument запускает другую симуляцию с exit `0`; `1u`/`1Meg` не означают SPICE-инженерные значения, хотя README использует такой синтаксис.
- **Минимальный фикс:** strict positional/option parser с обязательными значениями, unknown-option error и `unit::parse_value` для всех числовых flags; не подставлять default при missing/invalid value.

### F-04 — Blocker: Tauri before hooks resolve `ui/ui`

- **Контракт:** `crates/schemkit-ui/tauri.conf.json:6-10` задаёт `npm run dev --prefix ui` и `npm run build --prefix ui`; фактический cwd Tauri — frontend `ui/`. `ui/package.json:6-8` уже содержит нужные scripts.
- **Доказательство:**

```text
$ cargo tauri dev --no-watch
Running BeforeDevCommand (`npm run dev --prefix ui`)
npm error ... /Volumes/Netac_SSD/ai-workstation/Projects/schemkit/crates/schemkit-ui/ui/ui/package.json
Error The "beforeDevCommand" terminated with a non-zero status code.
rc=254

$ cargo tauri build --ci
Running beforeBuildCommand `npm run build --prefix ui`
npm error ... /Volumes/Netac_SSD/ai-workstation/Projects/schemkit/crates/schemkit-ui/ui/ui/package.json
Error beforeBuildCommand ... failed with exit code 254
rc=1
```

- **Impact:** документированные `cargo tauri dev` и release build не работают; workaround с ручным Vite скрывает сломанный стандартный entry point.
- **Минимальный фикс:** изменить hooks на `npm run dev` и `npm run build`; добавить CI smoke обеих команд.

### F-05 — Major: `--inspect` schema is silently format-dependent and values are wrong for netlists

- **Контракт:** `main.rs:899-919` строит `Conn` из `Schematic` и всегда ставит `value: 0.0`; pin labels становятся только `1,2,3`. `main.rs:1033-1039` добавляет `issues` только при `Project`; для `.cir` ключ отсутствует. README `README.md:21,67-84` описывает issues/value как общий agent-facing контракт.
- **Доказательство:**

```text
$ ./target/debug/schemkit <audit-cli>/rc.cir --inspect
keys=['components', 'counts', 'file', 'nets', 'title']
component_values=[('V1', 'vsource', 0.0), ('R1', 'resistor', 0.0), ('R2', 'resistor', 0.0)]
```

  Для того же `.cir` `--part R` также сообщает `value=0`; project/KiCAD path получает реальные component values и `issues`.
- **Impact:** агент, читающий универсальный inspect schema, получает ложные номиналы и не знает, отсутствует ли `issues` из-за формата или из-за ошибки.
- **Минимальный фикс:** извлекать value/pin metadata из `Component` для netlists либо явно разделить schema/version для `cir` и CAD; добавить стабильный `issues` object и `format`.

### F-06 — Major: query matching contradicts help and no-match is successful

- **Контракт:** help `main.rs:207-213` обещает exact/unique substring для `--net` и one component для `--part`; реализация `main.rs:1062-1119` собирает все case-insensitive substring matches и никогда не сообщает ambiguity. Любой query branch завершает общий `exit(0)` на `main.rs:466-479`.
- **Доказательство:**

```text
$ ./target/debug/schemkit <Polivoks fixture> --net Out
net BP Out ...
net Filtered Out ...
net HP Out ...
net LP Out ...
net Notch Out ...
net SIGNAL OUT ...
net_out_rc=0
$ ./target/debug/schemkit <Polivoks fixture> --net __no_such_net__
no_net_rc=0 stderr=[no net matches '__no_such_net__']
$ ./target/debug/schemkit <Polivoks fixture> --part __NO_SUCH_PART__
no_part_rc=0 stderr=[no component matches '__NO_SUCH_PART__']
$ ./target/debug/schemkit <Polivoks fixture> --find __no_such_text__
no_find_rc=0 stdout_bytes=0 stderr_bytes=0
```

- **Impact:** common substring silently expands output (`Out` → 6 nets), while a typo looks like a successful query with no data. Help contract and automation behavior disagree.
- **Минимальный фикс:** exact match first, затем explicit ambiguity error with candidates или документированный all-match mode; no-match и malformed query должны иметь distinct non-zero exit/status.

### F-07 — Major: nonfinite and missing analysis data are serialized as successful null/NaN

- **Контракт:** CLI JSON builder `main.rs:765-812` и reports `crates/schemkit-core/src/results.rs:38-45,77-96,155-178` не проверяют finite values. PSD branch `main.rs:610-698` оставляет `psd_row=None` при unknown node/no transient и всё равно пишет JSON.
- **Доказательство:**

```text
$ ./target/debug/schemkit <audit-cli>/zero-r.cir --headless --csv /tmp/sk-zero.csv --json /tmp/sk-zero.json
zero_rc=0
{'dc': {'0': None, 'in': None, 'out': None}, 'nets': ['0', 'in', 'out']}
net,voltage_V
0,NaN
in,NaN
out,NaN
$ ./target/debug/schemkit <audit-cli>/rc.cir --headless --tran 1e-3 2e-3 --psd __missing__ --meas-json /tmp/sk-psd-missing.json
--psd: unknown node '__missing__'
{"measurements": [], "psd": null}
missing_node_rc=0
$ ./target/debug/schemkit demos/v_r_gnd.cir --headless --psd out --meas-json /tmp/sk-psd-dc-only.json
--psd needs a transient analysis ...
{"measurements": [], "psd": null}
rc=0
```

- **Impact:** `null` смешивает «нет данных», «неизвестный node» и numerical failure; CSV `NaN` не является переносимым числовым результатом. Root numerical nonfinite problem уже зафиксирован в `solver-numerics.md`, но CLI boundary превращает его в ложный успех.
- **Минимальный фикс:** finite preflight/reporting; JSON должен иметь явный status/error, CSV — reject или documented non-finite policy; unknown PSD/no-transient — non-zero exit.

### F-08 — Major: CSV is not escaped and changes column count for legal net names

- **Контракт:** `results.rs:38-45,77-96,155-178` вставляет net names через `format!` без CSV quoting; UI `App.svelte:340-362` делает то же для `node`, `V(...)`, `|V(...)|`.
- **Доказательство:**

```text
$ ./target/debug/schemkit <audit-cli>/comma-net.cir --headless --csv /tmp/sk-comma.csv
comma_rc=0
net,voltage_V
0,0
a,b,1
```

  Имя `a,b` экспортируется как три CSV-поля вместо одного; JSON при этом содержит одну net `a,b`.
- **Impact:** любой agent/spreadsheet consumer получает silently corrupted CSV; core output и UI export share the same defect.
- **Минимальный фикс:** один CSV escape helper для headers/rows, applied to CLI и UI; regression с comma, quote и newline-like names.

### F-09 — Major: `--netlist-out` is gated by a DC solve

- **Контракт:** `main.rs:481-488` всегда выполняет DC перед export branch `main.rs:756-762`, хотя help `main.rs:203` описывает `--netlist-out` как netlist-mode export.
- **Доказательство:**

```text
$ ./target/debug/schemkit <audit-cli>/mosfet-only.cir --headless --netlist-out /tmp/sk-mosfet-export.cir
DC solve failed: DC matrix singular
exists=False
rc=1
```

- **Impact:** нельзя нормализовать/выгрузить netlist, если numerical analysis не проходит; export operation зависит от несвязанного solver state.
- **Минимальный фикс:** выполнять parse/load и netlist export до DC или добавить явный export-only mode.

### F-10 — Major: Tauri UI bypasses the hierarchical loader used by CLI

- **Контракт:** `crates/schemkit-ui/src/lib.rs:25-48` использует `parse_netlist(&raw)` и для file path, и для inline text. CLI `main.rs:443-457` использует `load_file`, который разрешает `.include/.inc/.lib`; `netlist.rs:1001-1003` прямо отделяет эти API.
- **Доказательство:** временный harness `audit-cli/ui-contract-harness` повторяет путь UI и сравнивает с loader:

```text
$ cargo run --quiet
hierarchy parse=Err("include not found: 'child.cir' (tried: child.cir)") load=Ok(1)
```

  Deck с `.include child.cir` работает через CLI `load_file`, но `source_info`/`analyze_source` UI получают error, потому что relative base path не передан.
- **Impact:** заявленная hierarchical/netlist support не доступна через desktop file picker; один и тот же `.cir` имеет разные результаты в CLI и UI.
- **Минимальный фикс:** для path использовать `load_file(path, &[])` и сохранять diagnostics; для inline — `load_text` с явным base/search path.

### F-11 — Major: plain-netlist graph loses BJT emitter and reports zero numeric values

- **Контракт:** `lib.rs:314-330` для всех обычных components вызывает `c.nodes()` и делает `vec![n(a), n(b)]`; `schematic.rs:246-270` для BJT возвращает только `(nb,nc)`, хотя `terminal_count()` возвращает `3`. `lib.rs:331-344` также пишет `value_num: 0.0` для каждого netlist component и не добавляет `synthetic`.
- **Доказательство:**

```text
$ cargo run --quiet  # audit-cli/ui-contract-harness
bjt terminal_count=3 nodes=2 1
default_ac_input=in injected_current_A=1 out_mag=0.500000
zero_r_is_nan=true values=[NaN, NaN, NaN]
```

  `SchematicView.svelte:251-256` строит auto-layout edges только из `c.pins[0]` и `c.pins[1]`, поэтому emitter BJT не связывается в UI graph.
- **Impact:** поиск/фокус/цвет net и auto-layout для BJT не отражают фактическую connectivity; frontend type `GraphComponent.value_num: number` не соответствует runtime `0.0` для реальных components.
- **Минимальный фикс:** отдельный terminal extraction для BJT/MOSFET/controlled sources, сохраняющий pin order/labels; возвращать numeric values из `Component` и одинаковые required fields для project/netlist graph.

### F-12 — Major: heavy Tauri commands run synchronously on the main thread

- **Контракт:** `lib.rs:471-505,507-626` регистрирует synchronous `fn` commands; `analyze_source` вызывает parse, `solve_dc`, `solve_transient` и `solve_ac` без `async`/`spawn_blocking`. `App.svelte:273-292` показывает только `busy` state, но не отменяет request.
- **Контракт Tauri v2:** synchronous commands выполняются на main thread, если не задать `#[tauri::command(async)]`; async commands выполняются отдельной task: <https://v2.tauri.app/develop/calling-rust/>.
- **Доказательство:** `cargo test -p schemkit-ui -- --list` показывает только 6 helper tests; нет IPC/main-thread/performance test. `App.svelte:500-505` permits large `points` input, а `lib.rs:412-414` enforces only minimum `2`; transient core permits up to 50 million steps at `solver.rs:587-593`.
- **Impact:** большой KiCAD parse, длинный transient или тысячи AC points monopolizes UI thread; пользователь не может надёжно отменить или явно отделить queued run. Runtime WebView freeze не измерялся: browser automation недоступна, но execution contract Tauri подтверждён документацией и кодом.
- **Минимальный фикс:** async command wrapper с `spawn_blocking`, явные bounds/cancellation/progress и тест на large input; не полагаться только на disabled button.

### F-13 — Major: AC stimulus unit/semantics are contradictory

- **Контракт:** `api.ts:87-100` документирует `acIn` как 1 V; `lib.rs:415-431` комментирует 1 V, но реально добавляет `CurrentSource { ac_mag: 1.0 }`; `ResultsPanel.svelte:119-125` подписывает результат `gain (dB)`. `App.svelte:52-55` выбирает первый net с `in` автоматически.
- **Доказательство:** harness, повторяющий Tauri path, выводит `injected_current_A=1`; `ResultsPanel` не знает, был ли stimulus 1 V или 1 A. При отсутствии ideal voltage source результат имеет единицы V/A, а не безразмерный voltage gain.
- **Impact:** одинаково выбранный `AC in` даёт разный физический смысл в зависимости от источника; `gain` label может показывать transfer impedance или искаженную сумму stimulus. `api.ts` и implementation также расходятся.
- **Минимальный фикс:** выбрать один явный stimulus contract (`1 V` source или `1 A` probe), валидировать existing net, отражать stimulus в result metadata и подписывать magnitude accordingly.

### F-14 — Major: stale results and overlapping runs survive source changes

- **Контракт:** `App.svelte:257-271` очищает `graph` только при error, но не очищает `result`; `App.svelte:333-338` `applyNetlist` загружает новый source без нового run. `run()` (`:273-293`) не имеет request id/abort/controller и не проверяет `busy` перед запуском; `runAndShow` (`:328-331`) вызывает его независимо от disabled button. `onMount` (`:399-412`) и `exportCsv` (`:365-370`) не имеют общего error boundary.
- **Impact:** после Load netlist старый result остаётся видимым, может использоваться для voltage coloring и export; overlapping/stale response может записать result для другого source. Failed pick/save/startup promises могут стать unhandled UI errors.
- **Доказательство:** это static trace в указанных строках; automated UI tests отсутствуют (`npm run` показывает только `dev` и `build`). Browser automation в audit environment отсутствует, поэтому runtime interleaving не воспроизводился.
- **Минимальный фикс:** очищать/помечать result при смене source, использовать monotonically increasing request id/abort, единый `try/catch` для startup/file/export; тестировать stale completion.

### F-15 — Major: Tauri/UI can display numerical null as a real 0 V

- **Контракт:** `lib.rs:377-389` сериализует каждое solver value через `json!(v)` без finite check; `DcTable.svelte:16-23` делает `nodeVoltages[n] ?? 0`; `App.svelte:203-213` передаёт эти значения в voltage coloring. TypeScript при этом объявляет `Record<string, number>` (`api.ts:82-85`).
- **Доказательство:** тот же nonfinite boundary воспроизводится в CLI: `zero-r.cir` даёт JSON `null` и CSV `NaN` при `rc=0`; `solve_dc` в harness даёт `zero_r_is_nan=true`.
- **Impact:** UI получает `null` в поле, объявленном как `number`, и показывает его как `0 V`/нейтральный цвет вместо ошибки. Пользователь принимает failed numerical solve за физический ground.
- **Минимальный фикс:** finite preflight до Tauri response, explicit `null + error/status` contract и UI `—/error` вместо numeric fallback.

### F-16 — Minor: unbounded spread syntax can crash large graph/chart rendering

- **Контракт:** `SchematicView.svelte:230-233,335-337`, `Chart.svelte:41-43`, `DcTable.svelte:23` и `layout.ts:49-55` используют `Math.min/max(...largeArray)`.
- **Доказательство:**

```text
$ node -e "console.log(Math.min(...Array(125000).fill(0)))"
RangeError: Maximum call stack size exceeded
Node.js v26.9.0
```

  WebView threshold может отличаться, но зависимость от argument limit не ограничена и не имеет regression test.
- **Impact:** sufficiently large imported CAD, node count или user-defined AC point count может уронить только rendering/derived state после успешного analysis.
- **Минимальный фикс:** обычный loop/reduce без spread, preflight/cap graph and point sizes.

### F-17 — Minor: interactive SVG/table controls are not keyboard accessible; dim text fails normal contrast

- **Контракт:** `SchematicView.svelte:624-635` объявляет `<g role="button">` с `tabindex="-1"`; `DcTable.svelte:53-57` делает `<tr>` clickable без keyboard handler/tabindex. `app.css:10-13` задаёт `--dim: #5f7186` для мелкого текста.
- **Доказательство:** WCAG contrast calculation для `#5f7186` на `#0b0f14` = `3.8373:1`, на `#111923` = `3.5319:1`, ниже `4.5:1` для normal text.
- **Impact:** keyboard users cannot reach pot/switch activation or DC row navigation; hints/sort values have insufficient contrast.
- **Минимальный фикс:** native `<button>`/focusable controls или complete keyboard semantics; поднять contrast variable.

## 3 README ↔ help ↔ код

| Surface | Заявление | Код/факт | Вердикт |
|---|---|---|---|
| CLI units | `README.md:43-46` использует `--tran 1u 100m`; `PROJECT_STATE.md:100` заявляет engineering suffixes | flags `main.rs:99-110` используют raw `f64::parse`; фактически `1u 2m` → `0.001/0.01` | **Major**: docs/example и implementation расходятся |
| Tauri dev/build | `README.md:53-55`, `PROJECT_STATE.md:124-127` предлагают `cargo tauri dev/build` | `tauri.conf.json:7-8` формирует `ui/ui/package.json`; обе команды падают | **Blocker**: entry point не работает |
| Connectivity JSON | `README.md:21,67-84` описывает `issues` и values как agent-facing output | `main.rs:1033-1039` добавляет issues только для project; `conns_from_schematic` задаёт value `0.0` (`:899-919`) | **Major**: schema зависит от формата, values ложны |
| Query matching | help `main.rs:211-212` говорит unique substring/one component | `main.rs:1062-1119` печатает все matches; `--net Out` дал 6 nets | **Major**: help contract неверен |
| PSD/measurement status | agent-facing JSON подразумевает результат | unknown PSD/no transient → `psd:null`, exit `0` (`:610-698`) | **Major**: null не различает failure/no-data |
| AC stimulus | `api.ts:93` говорит 1 V; `PROJECT_STATE.md:120` говорит 1 A | `lib.rs:419-430` добавляет 1 A current source; `ResultsPanel.svelte:124` пишет `gain` | **Major**: units/semantics не определены |
| UI hierarchy | README/project state заявляют hierarchical netlists | UI `lib.rs:25-48` вызывает `parse`, CLI `main.rs:443-457` — `load_file`; harness: `parse=Err`, `load=Ok(1)` | **Major**: один deck работает только в CLI |
| README fixtures | `README.md:32,44-48` ссылается на `demos/rc_transient.cir` и `noise.cir` | оба файла отсутствуют; оба запуска дали `rc=1` | **Major**: Quick start не воспроизводится |
| Test count/state | `PROJECT_STATE.md:129-134` содержит старую feature/test matrix | baseline = `117` (`104 core + 5 Polivoks + 2 plot + 6 UI`); BJT/switch descriptions противоречат `PROJECT_STATE.md:27-34` | **Minor/Major**: living state misleading |

## 4 Проверено и корректно

- **Сборка и Rust baseline:** `cargo build --workspace` и `cargo check --workspace` проходят. `cargo test --workspace` проходит `117/117`; UI backend — `6/6`; остаётся существующий `unused_mut` warning.
- **CLI happy path:** `demos/hier_amp.cir --headless --tran ... --csv/--json/--meas-json` завершился `rc=0`, записал `vout_max = 0.325939`, JSON содержит `dc`, `nets`, `transient`, а measurement JSON — `{"ok":true,"value":0.325939...}`.
- **Структурные запросы на реальном fixture:** `--net Out` выводит реальные net/pin memberships; `--part R` выводит `97` components; `parity` реальной Polivoks schematic/PCBpair даёт `PARITY OK`, `rc=0` (`113 schematic components` против `104 footprints`, normalization работает).
- **Vite frontend:** ручной `npm run dev -- --host 127.0.0.1` поднимается; `/`, `/src/main.ts`, `/src/App.svelte` отвечают HTTP `200`. Это подтверждает, что frontend сам по себе компилируется/отдаётся, а ломается Tauri hook.
- **Vite build:** `npm run build` проходит; единственный frontend warning — `src/App.svelte:720:2 Unused CSS selector ".back .rot"`.
- **UI backend unit baseline:** `cargo test -p schemkit-ui -- --list` показывает `engineering_suffixes`, `no_connect_net_is_hidden`, `graph_has_components_and_nets`, `dc_analysis_runs`, `ac_injection_excites_network`, `overrides_change_component_value`; все шесть проходят.
- **Core numerical limitations не скрыты здесь повторно:** AC с индуктивностью, low-R diode convergence, 0 Ω и transient boundaries уже описаны в `solver-numerics.md`/`numeric-oracle.md`; CLI/UI findings показывают, как эти ошибки превращаются в `null`, `NaN` или exit `0`.

## 5 Пробелы в тестах

1. **CLI:** нет ни одного теста (`cargo test -p schemkit-cli -- --list` → `0 tests`) для parser, unknown/missing args, engineering suffixes, exit codes, analysis failure, export write failure, atomicity, PSD/measurement status и parity JSON failure.
2. **Tauri config:** нет smoke-теста `cargo tauri dev/build`, cwd/package resolution или release artifact check.
3. **Tauri IPC:** шесть тестов проверяют private helpers, но не `invoke_handler`, command argument conversion, errors, startup path, save dialogs, list demos и concurrent calls.
4. **Sync UI:** нет теста main-thread blocking, large KiCAD parse, 2000+ points, transient upper bound, cancellation или progress.
5. **UI loader parity:** нет теста, что `.cir` с `.include/.lib/.subckt` одинаково загружается CLI и UI; нет inline/path diagnostics contract.
6. **Graph schema:** нет BJT/MOSFET/controlled-source terminal-order tests, emitter connectivity test, numeric `value_num` test или project-vs-netlist required-field test.
7. **AC semantics:** нет проверки 1 V vs 1 A, transfer-impedance units, invalid `acIn`, existing-net validation и frequency/point bounds.
8. **Frontend state:** нет тестов stale result after `applyNetlist`, overlapping request completion, source switch, keyboard error path или failed export.
9. **Nonfinite UI:** нет теста `null`/NaN DC result и запрета отображения его как `0 V`.
10. **Rendering/accessibility:** нет large-array regression, keyboard activation для SVG/table controls, screen-reader semantics или contrast gate.
11. **CSV:** нет escaping regression для comma/quote names и parity test между CLI `results.rs` и Svelte `buildCsv`.
12. **Quality gates:** в `ui/package.json:6-18` нет `lint`, `typecheck`, `test` scripts; `tsconfig`/Svelte type-check config не найден. `cargo fmt --check` и `cargo clippy -D warnings` уже fail на baseline, поэтому их нельзя считать зелёным gate.

## 6 Команды

| Команда | Фактический результат |
|---|---|
| `cargo build --workspace` | PASS |
| `cargo check --workspace` | PASS; existing warning |
| `cargo test --workspace` | PASS: `117 passed`, 0 failed |
| `cargo test -p schemkit-ui -- --list` | 6 helper tests, 0 doc tests |
| `cargo test -p schemkit-cli -- --list` | 0 tests |
| `npm run build` из `crates/schemkit-ui/ui` | PASS; Svelte unused CSS warning at `App.svelte:720` |
| `npm run` из `crates/schemkit-ui/ui` | только `dev` и `build`; lint/typecheck/test отсутствуют |
| `cargo tauri dev --no-watch` | FAIL `rc=254`, `ui/ui/package.json` |
| `cargo tauri build --ci` | FAIL `rc=1`, `ui/ui/package.json` |
| `npm run dev -- --host 127.0.0.1` + local HTTP probe | Vite ready; `/`, `/src/main.ts`, `/src/App.svelte` = `200` |
| `target/debug/schemkit ... --ac 100 100k 3 --json ...` | AC singular в stderr, partial JSON, `rc=0` |
| `target/debug/schemkit ... --tran 1u 2m --json ...` | 11 samples до `0.01`, suffix не применён |
| `target/debug/schemkit ... --csv /tmp` и аналогичные export paths | write errors, inconsistent exit codes; plot falsely says wrote |
| `target/debug/schemkit <comma-net.cir> --inspect` | components exist, values all `0.0`, `issues` absent |
| `target/debug/schemkit <Polivoks>.kicad_sch --net Out` | 6 matching nets, `rc=0`; no ambiguity status |
| `target/debug/schemkit parity <sch> <pcb>` | `PARITY OK`, `rc=0`; `--json /tmp` write failure still `rc=0` |
| `cargo run --quiet` из `audit-cli/ui-contract-harness` | `parse=Err(...) load=Ok(1)`; BJT `terminal_count=3 nodes=2 1`; `injected_current_A=1`; zero-R NaN |
| `node -e "Math.min(...Array(125000).fill(0))"` | `RangeError: Maximum call stack size exceeded` |
| `cargo fmt --all -- --check` | FAIL на pre-existing formatting drift |
| `cargo clippy --workspace --all-targets -- -D warnings` | FAIL на pre-existing lint findings |

**Итог:** сначала закрыть F-01/F-04 (false-success и Tauri entry points), затем F-03/F-05/F-06/F-10/F-11 (CLI и UI contracts), после этого F-12/F-13/F-14/F-15 (blocking, AC semantics, stale/nonfinite state). Только после этого `117 passing` можно считать baseline для заявленного CLI/UI сценария.

Отчёт: `/Volumes/Netac_SSD/ai-workstation/Projects/schemkit/docs/global-audit/cli-ui.md`.
