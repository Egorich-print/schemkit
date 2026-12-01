# SchemKit — аудит KiCAD import и schematic↔PCB parity

> **Historical snapshot (2026-09-24).** Findings below were valid for the code of that day and have since been fixed; see the `-fixes` reports, `CHANGELOG.md` 2026-09-25 and `fix-verification.md`. Test counts and BLOCKED verdicts in this file describe the pre-fix state.

Дата проверки: 2026-09-24. Канонический путь: `/Volumes/Netac_SSD/ai-workstation/Projects/schemkit`. Режим: read-only для production-кода; единственный файл, созданный в репозитории, — этот отчёт. Временные fixtures/harness находятся в `/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/audit-import/`.

Toolchain: `rustc 1.98.0`, `cargo 1.98.0`, `kicad-cli 10.0.6`, macOS arm64. В workspace нет `.git`, поэтому `git status/diff` недоступны. До и после аудита совпали SHA-256 production-файлов:

```text
kicad.rs     62d8455dd16d5f714438049a559123e0891c4d026a7f2b1382a5d8610348f950
pcb.rs       c4db6b77a06370c9bfaebfafbc890b95b069221063b94fb55a24646b7072392b
project.rs   5d061b067e17bf22ef457accec293c8c8432a290c574af8ee2e7a86be2a64316
schematic.rs 7b40c4d3161c800fcfc9426214ee81dc804dfe57234e80d9a93d652e04452b95
CLI main.rs  61ee1015de5236106bac05cd4622e0ae764e5aa94b830f9875e8ef9c6bd9a971
UI lib.rs    5d8c952df75a8f330b3081b7588805d21fb452e36d170d8fd6ad6b0610ff6b04
```

Severity: **blocker** — ложный успех или недостоверный основной результат; **major** — ломает обычный импорт/модель/agent contract; **minor** — локальная потеря точности, совместимости или тестовая/serialization-дыра; **nit** — гигиена без изменения основного результата.

## 1 Verdict

**BLOCKED: связность физической части Polivoks импортируется хорошо, но importer/parity пока нельзя считать trustworthy для опорного сценария “faithful KiCAD import”.** На реальной KiCAD 10 схеме совпали с `kicad-cli` все 61 многопиновых сетей и все 251 connected physical pin nodes; на реальной KiCAD 9 — 112 сетей и 378 pin nodes. Но на валидных тестовых схемах importer создаёт как short, так и split, принимает мусор как пустую схему, теряет hierarchy/bus connectivity, а обычный DC может завершиться успехом на неверной модели деталей без диагностики.

Топ-5 находок:

1. **Blocker F-01 — случайный текст/wrong-root/unterminated quote импортируется как пустая схема; обычный CLI печатает `V(0)=0` и завершается `rc=0`.**
2. **Blocker F-02 — геометрический допуск `0.26 mm` создаёт физический short, которого нет в KiCad.**
3. **Blocker F-03 — строковый classifier молча подменяет физические части другими SPICE-моделями; Polivoks DC проходит без указания этих подмен.**
4. **Major F-05 — ground label/no-connect компиляция нарушает ADR-002 и создаёт фиктивные private nets.**
5. **Major F-09 — parity возвращает `PARITY OK` на заведомо различающихся path/value/ground-name парах и ложное различие на эквивалентной кириллической записи.**

Главный положительный результат: на текущей Polivoks pair connectivity действительно faithful — 61/61 net partitions, 251/251 connected physical pins, 27/27 deliberate no-connect, pin partition equality. Проблемы проявляются на границах parser validation, aliases/geometry tolerance, hierarchy/bus, semantic models и parity normalization.

## 2 Findings

### F-01 — Blocker: malformed/non-KiCAD input is a successful empty circuit

- **Файл:строка:** `crates/schemkit-core/src/kicad.rs:95-104`, `crates/schemkit-core/src/kicad.rs:904-911`; тот же root fallback в `crates/schemkit-core/src/pcb.rs:58-65`.
- **Проблема:** `parse_kicad_sch` при отсутствии `kicad_sch` берёт `top.first()`; произвольный atom или чужой root становятся `Project`. При unterminated quote нет проверки достижения EOF: `i += 1` может пройти за конец, а следующая встретившаяся quote способна закрыть мусорный token. PCB reader также принимает первый список любого head. Root/version/обязательные поля не валидируются.
- **Влияние:** агент получает exit `0` и верифицируемый JSON результат для не-KiCad файла. Пустой `Project` компилируется в ground-only схему, поэтому расчёт не падает. Это worst-case false success на основном entry point.
- **Доказательство:**

```text
$ python3 audit-import/parser_cases.py
CASE garbage rc 0 ... components 0, nets 0
CASE wrong_root rc 0 ... components 0, nets 0
CASE unterminated_quote rc 0 ... components 0, nets 0

$ target/release/schemkit audit-import/garbage.kicad_sch
== DC operating point == (Imported from KiCAD)
  V(0) = 0.000000 V
garbage_dc_rc=0

$ target/release/schemkit audit-import/wrong_root.kicad_sch
  V(0) = 0.000000 V
wrong_root_dc_rc=0

$ target/release/schemkit audit-import/unterminated_quote.kicad_sch
  V(0) = 0.000000 V
quote_dc_rc=0
```

- **Минимальный фикс:** требовать `head == kicad_sch` / `kicad_pcb`, supported `version`/`generator`, EOF после closing quote и осмысленную root structure. Валидную пустую KiCad-схему можно оставить, но не arbitrary atom. Ошибку файла возвращать как `Err`, а не пустой project.
- **Effort:** S.

### F-02 — Blocker: `0.26 mm` proximity creates a short absent in KiCad

- **Файл:строка:** `crates/schemkit-core/src/kicad.rs:1034-1045` — label/junction соединяется с сегментом при `dist_point_segment(...) < 0.26`.
- **Проблема:** KiCAD attachment/snap-семантика не эквивалентна произвольному евклидову допуску. В oracle-valid fixture label с координатой `130.1 mm` находится в 0.1 mm от wire endpoint `130 mm`, но KiCad 10 его не присоединяет; schemkit присоединяет.
- **Влияние:** два физически раздельных узла получают один net; результат topology, DC, parity и issue report become false. На Polivoks допуск не проявился, поэтому regression test `no_pin_is_falsely_floating` его не ловит.
- **Доказательство:**

```text
$ /opt/homebrew/bin/kicad-cli sch export netlist --format kicadsexpr \
    -o /tmp/near-label-live.net audit-import/near_label.kicad_sch
$ target/debug/schemkit audit-import/near_label.kicad_sch --inspect \
    --connectivity-out audit-import/near_label.live.json
$ python3 audit-import/compare_connectivity.py \
    /tmp/near-label-live.net audit-import/near_label.live.json
kicad_components_raw 2 schemkit_components 2
kicad_nets_raw 4 kicad_connected_nets 0 schemkit_connected_nets 1
missing_connected_pins 0 []
extra_connected_pins 2 [('R1', '1'), ('R2', '1')]
partition_equal False
status MISMATCH
```

  KiCad netlist содержит только `R2.1` на `/DATA[0]`; `R1.1` — `unconnected-(R1-Pad1)`. schemkit объединил `R1.1` и `R2.1`.
- **Минимальный фикс:** использовать точные KiCad grid/snap rules: endpoint equality плюс правила crossing/T/junction; label attachment проверять по допустимому endpoint/segment class, а не любым `<0.26 mm`. Добавить bilateral near-label regression.
- **Effort:** M.

### F-03 — Blocker: silent device substitution makes plausible DC physically untrustworthy

- **Файл:строка:** `crates/schemkit-core/src/kicad.rs:779-900`; electrical pin budgets в `crates/schemkit-core/src/project.rs:93-117`; skipped connector/power/open-switch paths в `crates/schemkit-core/src/project.rs:344-350`, `crates/schemkit-core/src/project.rs:498-509`.
- **Проблема:** классификация основана на substring/reference/name heuristics и всегда выбирает один `ComponentKind`. Multi-terminal/unsupported parts не получают explicit diagnostic. На Polivoks это меняет физическую модель:
  - `Diode:BAV99` имеет три пина `2:A`, `1:K`, `3:K` (local KiCad library: `/Applications/KiCad/KiCad.app/Contents/SharedSupport/symbols/Diode.kicad_sym:16051-16273`), но `Diode` использует только первые два; pin `1` не моделируется.
  - `Device:FerriteBead` (`FB1`, source `Polivoks-Next-V4.kicad_sch:10498-10575`) становится resistor `0.001 Ω` — silently выбранным short, а не frequency-dependent/unsupported device.
  - `Connector_Audio:AudioJack3_Ground_SwitchTR` попадает в branch `switch` раньше connector branch и становится `Switch`, не `Connector`.
  - `AD623`/`УД1208` (`U3`, `U5`) становится generic ideal OpAmp; `Id`, balance и supply semantics не моделируются, extra pins остаются только для drawing.
  - Стандартные `Device:Q_NMOS` и `Device:Q_NJFET_GDS` становятся `Connector`; 3-пиновый connector с names `+`, `-`, `SHIELD` становится `OpAmp`.
- **Влияние:** расчёт может завершиться `0` и выдать числовой operating point, хотя модель физически другая. `issues` сообщает только floating/no-connect; нет coverage/unsupported/model-substitution status. Для agent это выглядит как faithful simulation.
- **Доказательство:**

```text
$ python3 -c '... current-live.schemkit.json ...'
kind_counts {'bjt': 1, ..., 'led': 1, 'opamp': 8, 'resistor': 42, 'switch': 4}
non_passives ... D1 diode 99.0 [('2:A','+12V'),('3:K','N11'),('1:K','-12V')]
                 FB1 resistor 0.001
                 JackIN1 switch 0.0
                 JackOUT1 switch 0.0

$ python3 audit-import/project-harness/target/release/schemkit-project-harness
component id=D1 kind=diode value=99 text="BAV99"
  nets=["+12V", "N11", "-12V"] labels=["2:A", "3:K", "1:K"]
component id=FB1 kind=resistor value=0.001 text="FerriteBead"
component id=JackIN1 kind=switch value=0 text="Вход"

$ kicad-cli sch export netlist --format kicadsexpr \
    -o /tmp/classification-cases.net audit-import/classification_cases.kicad_sch
kicad_rc=0
$ target/debug/schemkit audit-import/classification_cases.kicad_sch --inspect \
    --connectivity-out audit-import/classification_cases.schemkit.json
[('Q1','connector',['1:G','2:D','3:S']),
 ('Q2','connector',['1:G','2:D','3:S']),
 ('J1','opamp',['1:+','2:-','3:SHIELD']),
 ('D1','led',['1:A','2:K']),
 ('Q3','bjt',['2:C','1:B','3:E'])]

$ target/release/schemkit Polivoks-Next-V4.kicad_sch
== DC operating point == ...
  V(+12V) = 12.000000 V
  V(-12V) = -12.000000 V
  V(GNDD) = 0.000635 V
... rc=0
```

- **Минимальный фикс:** заменить free-form fallback на explicit capability/allowlist registry: multi-diode, instrumentation amp, ferrite, rotary/audio switch, MOSFET/JFET должны быть либо точно supported, либо retained Connector + blocking diagnostic. Электрические pins сверять с `pin_count/electrical_pins`; default numeric passives не получать из part number. До запуска DC выдавать non-empty diagnostics/status при unsupported semantics.
- **Effort:** L.

### F-04 — Major: numeric rail idealization creates unflagged parallel/conflicting voltage sources

- **Файл:строка:** `crates/schemkit-core/src/kicad.rs:1233-1277`; source generation не проверяет existing drivers перед `rails_seen.insert`.
- **Проблема:** любой numeric power symbol создаёт synthetic ideal DC source от rail к `0`, даже если на том же net уже есть explicit voltage source или иной modeled supply. Нет diagnostic о synthetic assumption/conflict.
- **Влияние:** конфликт источников превращается в DC failure вместо import diagnostic, а structural `--inspect` всё равно exit `0`. На текущем Polivoks создаются три synthetic rails (`+12V`, `-12V`, `+5V`) без notice.
- **Доказательство:** валидный KiCad 10 harness содержит explicit `V1=3V` на net, который power symbol называет `+5V`; KiCad экспортирует это без скрытого schemkit source.

```text
$ kicad-cli sch export netlist --format kicadsexpr \
    -o /tmp/ground-sources-valid.net audit-import/ground_sources_valid.kicad_sch
kicad_rc=0
$ target/debug/schemkit audit-import/ground_sources_valid.kicad_sch --inspect \
    --connectivity-out audit-import/ground_sources_valid.schemkit.json
inspect_rc=0
# JSON: V1=3.0 на +5V/0 и synthetic VP5V=5.0 на +5V/0; voltage=null

$ target/debug/schemkit audit-import/ground_sources_valid.kicad_sch
DC solve failed: DC matrix singular
dc_rc=1
```

- **Минимальный фикс:** перед synthetic source проверять explicit drivers и net policy; не добавлять second ideal source. Если rail idealization неоднозначна, требовать явного opt-in и возвращать diagnostic до solver.
- **Effort:** M.

### F-05 — Major: ground aliases and no-connect violate ADR-002 after compile

- **Файл:строка:** `docs/adr/ADR-002-ground-nets-and-net-ties.md:16-25`; label/power naming в `crates/schemkit-core/src/kicad.rs:1079-1095`; принудительный ground net в `crates/schemkit-core/src/kicad.rs:1160-1162`; превращение empty net в `N{id}` в `crates/schemkit-core/src/project.rs:323-340`.
- **Проблема:** две независимые проблемы:
  1. На одном physical root label записывается первым, power symbol — через `or_insert`, а `Ground` затем принудительно переименовывается в `0`. Один KiCad net может получить два разных schemkit names.
  2. `Project::compile` заменяет каждый `""` на `N<component-id>`. Два no-connect пина одного component получают **одну** private net; это short, а не два open pins. ADR требует `net=""` без phantom net.
- **Влияние:** physical ground split даёт floating rails; закрытый AudioJack/switch может замкнуть два deliberately-open пина. CLI connectivity JSON показывает исходные `""`, поэтому `--inspect` может выглядеть корректно при уже неверном compiled graph.
- **Доказательство:**

```text
# ground_sources_valid: R1.2 и GND power pin находятся на одном wire,
# local label называет этот physical net RETURN.
$ python3 -c '... ground_sources_valid.schemkit.json ...'
R1.2 -> RETURN
#PWR03.1 -> 0
issues.floating_pins = ['R1.1', 'R1.2']
# DC solve затем singular из-за F-04; геометрический split виден независимо.

$ target/release/schemkit Polivoks-Next-V4.kicad_sch
V(NJackIN1) = 0.000000 V
V(NJackOUT1) = 0.000000 V

$ python3 -c '... current-live.schemkit.json ...'
empty_pins 27
refs {'JackIN1':4, 'JackOUT1':4, 'U3':2, 'U5':2, ...}

$ target/release/schemkit-project-harness
import components=167 sketch_nets=170 ...
project JSON/compile -> compiled components=102 nets=63
```

  Исходный project имеет 61 named net; после compile появляются 63 nets. Ровно private `NJackIN1`/`NJackOUT1` созданы из двух пустых pins каждого jack. Project-level test `no_connect_pins_create_no_nets` проверяет только `Project`, не compiled `Schematic`.
- **Минимальный фикс:** назначать aliases одной canonical net identity; power/ground marker и label на одном root обязаны получить один name (при конфликте — diagnostic). `compile` должен различать deliberate open и unspecified; deliberate open не объединять между pins. Минимум — отдельный private node на каждый open pin плюс warning о modeled open circuit.
- **Effort:** M.

### F-06 — Major: Polivoks net tie is 1 Ω, not ADR-mandated 1 mΩ; equal ground counts are nondeterministic

- **Файл:строка:** `docs/adr/ADR-002-ground-nets-and-net-ties.md:16-18`; `crates/schemkit-core/src/kicad.rs:795-797`, `crates/schemkit-core/src/kicad.rs:1048-1070`, `crates/schemkit-core/src/kicad.rs:1169-1173`; source value `Polivoks-Next-V4.kicad_sch:8622-8653`.
- **Проблема:** `NT1` распознаётся как Resistor, но 1 mΩ гарантируется только для parse result `<=0`. Value `"NT1"` превращается в `1 Ω` функцией, которая берёт первую digit (`parse_kicad_value`, `kicad.rs:750-766`). Сам ADR также внутренне противоречив: decision требует 1 mΩ в `:18`, а consequence в `:29` фиксирует именно 0.6 mV — результат для 1 Ω. При равном числе ground variants `HashMap::iter().max_by_key` не имеет total tie-break; выбор primary ground зависит от per-process hash seed.
- **Влияние:** численный GNDD offset в 1000 раз больше ADR intent; tie case меняет reference `0` между запусками, нарушая детерминированный agent/project output.
- **Доказательство:**

```text
# source: Device:NetTie_2, Value "NT1"
$ python3 -c '... current-live.schemkit.json ...'
NT1 kind=resistor value=1.0 nets=['GNDD','0']
FB1 kind=resistor value=0.001 nets=['N14','N15']

$ target/release/schemkit Polivoks-Next-V4.kicad_sch
V(GNDD) = 0.000635 V
# JSON exact: 0.0006347469889146825 V

$ for i in {1..40}; do target/debug/schemkit equal_ground.kicad_sch --inspect \
    | python3 -c '... print ground pin nets ...'; done | sort | uniq -c
 18 0,GNDB
 22 GNDA,0
```

- **Минимальный фикс:** identify net-tie по `lib_id`/reference и всегда force `1e-3 Ω`; если schematic value иной, выдавать explicit conversion diagnostic. Для equal-count grounds задать documented total order (например, exact `GND` priority затем ordinal/name) и regression на несколько process runs.
- **Effort:** S.

### F-07 — Major: valid hierarchy and bus connectivity are silently omitted

- **Файл:строка:** `crates/schemkit-core/src/kicad.rs:163-176`, `crates/schemkit-core/src/kicad.rs:653-706`, `crates/schemkit-core/src/kicad.rs:904`; собираются только `label`/`global_label` в `crates/schemkit-core/src/kicad.rs:972-997`, но не `bus`/`bus_alias`/`hierarchical_label`; external `Sheetfile` нигде не открывается.
- **Проблема:** API принимает только `text: &str`, поэтому не знает base directory и не может загрузить child sheet. `collect_placed_symbols` рекурсивно заходит только внутрь inline `(sheet ...)`, но не следует `Sheetfile`. `extract_symbol` перебирает только pins, присутствующие в placed instance; скрытые `power_in` из library definition не синтезируются. Bus segments и aliases не участвуют в union-find. Даже если root формат имеет валидные ссылки, child components исчезают, а CLI возвращает `0`.
- **Влияние:** целые valid KiCad designs получают неполную схему; локальные labels из разных sheets потенциально склеиваются глобально, а vector bus members теряются. Для boards с digital buses это делает import и parity недостоверными.
- **Доказательство:**

```text
# valid root Sheetfile=hier-child.kicad_sch; child содержит R1
$ kicad-cli sch export netlist --format kicadsexpr -o /tmp/hier-root.net \
    audit-import/hier-root.kicad_sch
kicad_rc=0
$ python3 -c '... /tmp/hier-root.net ...'
components R0, R9, R1; sheet /child/

$ target/debug/schemkit audit-import/hier-root.kicad_sch --inspect \
    --connectivity-out audit-import/hier-root.schemkit.json
schemkit {'components': 2, ...} [('R0',...), ('R9',...)]
# R1 отсутствует, schemkit_rc=0

$ kicad-cli sch export netlist --format kicadsexpr \
    -o audit-import/bus_vector.kicad.net audit-import/bus_vector.kicad_sch
$ target/debug/schemkit audit-import/bus_vector.kicad_sch --inspect \
    --connectivity-out audit-import/bus_vector.schemkit.json
$ python3 audit-import/compare_connectivity.py \
    audit-import/bus_vector.kicad.net audit-import/bus_vector.schemkit.json
kicad_connected_nets 1 schemkit_connected_nets 0
kicad_connected_pin_nodes 2 schemkit_connected_pins 0
partition_equal False
status MISMATCH
```

  Валидный bus `DATA[0..1] ↔ DATA[0]` KiCad соединяет `R1.1` и `R2.1`; schemkit оставляет четыре isolated pins.
- **Минимальный фикс:** добавить path-aware recursive project loader с sheet UUID/path scoping; bus members хранить как vector aliases/children и включать в connectivity. До полной поддержки — blocking diagnostic, а не exit `0`.
- **Effort:** L.

### F-08 — Major: malformed power symbol panics; deep nesting aborts the process

- **Файл:строка:** recursive parser `crates/schemkit-core/src/kicad.rs:69-92`; recursive collectors `kicad.rs:138-147`, `kicad.rs:344-403`, `kicad.rs:483-574`; power component допускается с нулём pins в `kicad.rs:930-938`, получает order `[0]` в `kicad.rs:1113-1117`, затем индексируется в `kicad.rs:1132-1137`.
- **Проблема:** отсутствуют depth/input limits; corrupt power symbol без pin достигает production index-out-of-bounds. Recursive nesting вызывает stack overflow/abort, а не `Err`.
- **Влияние:** простая битая/враждебная file selection может уронить CLI/UI process; stack overflow не перехватывается `Result`. Это нарушает требуемую устойчивость к мусору.
- **Доказательство:**

```text
$ python3 audit-import/parser_cases.py
CASE power_no_pin rc 101
  thread 'main' panicked at crates/schemkit-core/src/kicad.rs:1136:29:
  index out of bounds: the len is 0 but the index is 0
DEPTH 5000 rc 0 ms 3.49
DEPTH 10000 rc -6
  thread 'main' has overflowed its stack; fatal runtime error: stack overflow
DEPTH 20000 rc -6
```

  Дополнительный локальный fuzz set из 13 files не нашёл других panic/abort, но эти два детерминированно достижимы.
- **Минимальный фикс:** валидировать nonempty electrical pin set до постро order; iterative parser/collectors либо явный max depth с `Err`; preflight atomic-size/depth limits. Recovery на depth boundary не должен зависеть от test thread stack.
- **Effort:** M.

### F-09 — Major: parity has material false negatives and one false positive

- **Файл:строка:** value comparison пропускает любую пустую сторону в `crates/schemkit-core/src/pcb.rs:236-242`; `norm_net` отбрасывает весь sheet path в `pcb.rs:166-169`; duplicate normalized names перезаписываются через `BTreeMap::insert` в `pcb.rs:302-324`; ground alias расширен до любого `GND*` в `pcb.rs:151-155`; value normalization ASCII-only в `pcb.rs:171-189`.
- **Проблема:** parity clean означает не полное равенство, а результат нескольких lossy допущений. Missing value не отмечается; разные hierarchical full paths склеиваются; signal/rail names с `GND` prefix получают ground exemptions; кириллические engineering units дают ложный mismatch.
- **Влияние:** CI/agent может пропустить board drift под `PARITY OK`; затем получить ложное различие для эквивалентного value. Для sync-check это ломает основную функцию, даже если happy path Polivoks clean.
- **Доказательство:**

```text
$ python3 audit-import/parity_cases.py
CASE missing_board_value rc 0 {'clean': True, 'value_mismatch': []}
CASE missing_schematic_value rc 0 {'clean': True, 'value_mismatch': []}
CASE cyrillic_value rc 1 {'clean': False,
  'value_mismatch': [{'ref':'R1','schematic':'1кОм','pcb':'1000'}]}

# schematic /a/foo + /b/foo; PCB /a/foo + /c/foo
$ target/release/schemkit parity sheet_name_collision.kicad_sch \
    /tmp/sheet-path-mismatch.kicad_pcb --json /tmp/sheet-path-mismatch.json
PARITY OK - refs, values and nets match
rc=0
{'clean': True, 'net_diff': []}

# GND5V ↔ GND3V3, same membership
$ target/release/schemkit parity /tmp/gnd-suffix-sch.kicad_sch \
    /tmp/gnd-suffix-pcb.kicad_pcb --json /tmp/gnd-suffix-parity.json
PARITY OK - refs, values and nets match
rc=0
{'clean': True, 'net_diff': []}
```

- **Минимальный фикс:** сравнивать `Option<String>` и явно report missing; сохранять canonical full sheet path (root-only normalization должна быть доказуемой); не использовать `insert` для duplicate keys — хранить keyed groups/collision diagnostic;ground aliases задать точным списком/configuration; value parser нормализовать Unicode `кОм`, `мкФ`, separators/tolerance policy.
- **Effort:** M.

### F-10 — Minor: numeric/quote parser and unknown sections fail open

- **Файл:строка:** `crates/schemkit-core/src/kicad.rs:179-187` (`f64::parse` only), `kicad.rs:95-104` (no escape decoding), `kicad.rs:750-766` (first-digit fallback), `kicad.rs:913-1009` (known sections выборочно собираются, unknown content не диагностируется).
- **Проблема:** decimal/scientific/uint работают, но hex atom не поддерживается и превращается в default coordinate `(0,0)`. `\"`/`\\` не декодируются, поэтому reference становится `R\`. Part numbers вроде `BC847`, `BAV99`, `TL072` превращаются в numeric 847/99/72; для неизвестного passive invalid value становится `0.0` без error. Unknown future section пропускается без diagnostic: surrounding known geometry импортируется, но unsupported content не сообщается.
- **Влияние:** геометрия/value text может быть искажены без диагностики; будущий KiCad syntax или ручной hex atom будет fail-open. На BJT/opamp/diode число обычно не используется, но fallback создаёт опасный precedent для passive/rail values.
- **Доказательство:**

```text
$ target/release/schemkit-project-harness
numeric hex_coordinate at=(0, 0)
numeric fraction_scientific at=(12.5, 20)

$ python3 audit-import/parser_cases.py
CASE escaped_quote rc 0 ... component ref='R\'
component D1 value=99 text='BAV99'
component Q1 value=847 text='BC847'
component U1A value=72 text='TL072'
```

- **Минимальный фикс:** поддержать/явно отклонить hex; реализовать KiCad escape decoding; `parse_kicad_value` должен вернуть `Result<Option<f64>>` и не искать произвольную digit внутри part number. Неподдерживаемое numeric значение — diagnostic/error, не `0`.
- **Effort:** S.

### F-11 — Minor: Project JSON is not exact-roundtrip stable and UI graph schema differs by input kind

- **Файл:строка:** float serialization dependency `crates/schemkit-core/Cargo.toml:9-12`; `Project::to_json/from_json` в `crates/schemkit-core/src/project.rs:516-524`; serde fields/defaults в `project.rs:120-178`, `project.rs:273-296`; project graph `crates/schemkit-ui/src/lib.rs:254-305`; netlist graph `schemkit-ui/src/lib.rs:307-357`; frontend type `crates/schemkit-ui/ui/src/lib/api.ts:6-48`; BJT `nodes()` в `crates/schemkit-core/src/schematic.rs:244-261`.
- **Проблема:** semantic JSON equality проходит, но exact text и compiled f64 не равны. `serde_json` собран без `float_roundtrip`. Unknown top-level fields принимаются и теряются. UI project components содержат `synthetic`/`pin_labels`, а netlist graph не содержит обязательного по TS `synthetic`; BJT path использует `c.nodes()`, возвращающий только base/collector, и теряет emitter.
- **Влияние:** agent/project byte-diff и solver bitwise reproduction не гарантированы; unknown metadata исчезает при round-trip. UI JSON contract зависит от формата, хотя TypeScript объявляет общий `GraphComponent`. KiCAD project path сохраняет все Project pins; BJT issue относится к inline/file netlist UI path.
- **Доказательство:**

```text
$ target/release/schemkit-project-harness
json_bytes=324497 exact_roundtrip=false semantic_roundtrip=true
compile components=102 nets=63 exact_shape=false
compile_diff left=C1 right=C1
  left farads=9.999999999999999e-6
  right farads=1e-5
unknown_kind=unknown variant `FuturePart`, expected one of ...
unknown_field=true
missing_project_wires=missing field `wires`

$ cargo tree -p schemkit-core -e features -i serde_json
serde_json v1.0.151
├── serde_json feature "default"
└── serde_json feature "std"
# float_roundtrip отсутствует
```

- **Минимальный фикс:** включить `serde_json` `float_roundtrip`; добавить exact Project semantic/compile regression и явную policy для unknown fields. UI отдавать один versioned graph schema для project/netlist, с обязательными `synthetic`; использовать terminal extraction, а не `nodes()` для BJT.
- **Effort:** S (core JSON), M (versioned UI schema).

### F-12 — Minor: UUID-only symbol without resolved library geometry disappears silently

- **Файл:строка:** `crates/schemkit-core/src/kicad.rs:653-684`, `crates/schemkit-core/src/kicad.rs:930-938`.
- **Проблема:** для KiCad 9/10 placed pin обычно содержит только UUID. Если соответствующий `lib_symbols` entry отсутствует/имеет иной layout, pin без explicit `(at ...)` отбрасывается; symbol с пустым `pins` и без power semantics затем полностью удаляется. Inline test `unknown_symbol_is_kept_as_connector` проверяет только legacy explicit-coordinate path и не покрывает UUID-only failure.
- **Влияние:** неизвестная/будущая library geometry может потерять компонент и pins без warning; visual fidelity и parity одновременно теряют reference.
- **Доказательство:**

```text
$ python3 audit-import/semantic_cases.py
CASE missing_library_geometry rc 0
 counts {'components': 0, 'nets': 0, 'pins': 0} components []

$ target/debug/schemkit audit-import/missing_library_geometry.kicad_sch --inspect
# valid JSON empty graph, rc=0
```

- **Минимальный фикс:** сохранить symbol/reference/value как unresolved component, вернуть structured diagnostic и block simulation/parity, пока electrical pin geometry не разрешена; не silently drop.
- **Effort:** S.

## 3 Сверка с kicad-cli

Основной oracle: `/opt/homebrew/bin/kicad-cli sch export netlist --format kicadsexpr`. Polivoks fixture, Downloads copy и current source имеют одинаковый SHA-256 `b724d926...33c7` и 382307 bytes. Current PCB на указанном пути сейчас 470295 bytes; 8.34 MB board — revision `pre-instruction-update-2026-09-16` (SHA-256 `ee247d04...c8c09`).

| Метрика | kicad-cli 10.0.6 | schemkit | Вывод |
|---|---:|---:|---|
| KiCad 10 physical component refs | 104 | 104 base physical refs | **PASS** |
| Project rows | — | 167: 104 physical + 6 extra multi-unit rows + 54 power/flag markers + 3 synthetic rails | units/markers/synth явно отделены; banner count неэквивалентен refs |
| Raw nets | 88 | 61 named + 27 empty deliberate-open dispositions | **PASS по количеству** |
| Net size distribution | 61 multi-pin; 27 one-pin | 61 named; 27 `no_connect`, 0 floating | **PASS** |
| Connected nets | 61 | 61 | **PASS** |
| Connected physical pin nodes | 251 | 251 | **PASS** |
| Missing / extra connected pins | — | 0 / 0 | **PASS** |
| Connected partition equality | source of truth | `partition_equal=True` | **PASS** |
| Physical component pins | 278 | 278 | **PASS** |
| Wires / junctions / global labels / NC | 170 / 63 / 29 / 27 | sketch 170 / registry 63 / labels 29 / NC 27 | **PASS** |
| `GNDA` physical membership | 41 pins | 41 pins, 25 markers → `0` | **PASS topology** |
| `GNDD` physical membership | 15 pins | 15 pins, 7 markers remain `GNDD` | **PASS topology** |
| `V(GNDD)` | n/a | 0.0006347469889146825 V | numeric, но через `NT1=1 Ω`, не ADR 1 mΩ |
| Synthetic rails | n/a | +12 V, −12 V, +5 V | topology-driven, source conflict не диагностируется |
| Polivoks schematic parse | n/a | release first 7.796 ms; repeat min 2.940 / median 3.728 / max 5.884 ms | performance хороший |
| Polivoks CLI `--inspect` end-to-end | n/a | release 30 runs: min 6.799 / median 8.430 / p95 10.124 / max 11.134 ms | performance хороший |
| 8.34 MB PCB parse | n/a | first 51.247 ms; repeat min 36.927 / median 37.746 / max 42.405 ms | performance приемлемый |
| KiCad 9 real file: components / connected nets / pins | 168 / 112 / 378 | 215 Project rows = 168 physical + 45 power + 2 synthetic; 112 / 378; partition equal | **PASS** |
| Current schematic↔current PCB | 104 footprints | 104 physical refs; 251 connected schematic pins vs 279 netted board pads | `PARITY OK`, rc 0 |
| Real bad pair 2026-09-16 sch ↔ 2026-09-04 pcb | different revisions | 2 sch-only, 5 pcb-only, 6 values, 14 nets | `PARITY DIFFERENCES`, rc 1 |
| Bad parity JSON determinism | — | 2 identical files SHA-256 `998c6d...524a` | **PASS** |
| Inspect JSON determinism | — | 2 identical files SHA-256 `83ec17...b075` | **PASS** |

Команда основной partition comparison:

```text
$ kicad-cli sch export netlist --format kicadsexpr \
    -o /tmp/schemkit-audit-current.net .../Current/Source/Polivoks-Next-V4.kicad_sch
$ target/debug/schemkit .../Polivoks-Next-V4.kicad_sch --inspect \
    --connectivity-out audit-import/current-live.schemkit.json
$ python3 audit-import/compare_connectivity.py \
    /tmp/schemkit-audit-current.net audit-import/current-live.schemkit.json
kicad_components_raw 104 schemkit_components 167 schemkit_synthetic 3
kicad_nets_raw 88 kicad_connected_nets 61 schemkit_connected_nets 61
kicad_connected_pin_nodes 251 schemkit_connected_pins 251
missing_connected_pins 0 []
extra_connected_pins 0 []
partition_equal True
false_splits 0 []
false_merges 0 []
 special +12V 18 ['+12V']
 special -12V 16 ['-12V']
 special GNDA 41 ['0']
 special GNDD 15 ['GNDD']
```

## 4 Проверено и корректно

1. **Polivoks physical connectivity:** 61/61 multi-pin nets, 251/251 connected physical pins, exact set partition, 0 missing/extra, 0 floating. Это не только happy-path counts: сравнивались полные sets `REF.pin`.
2. **Wires/junction/direct pin contact:** 170 wire segments, 63 junctions; partition equality покрывает их комбинации. Direct contact `C10.2 ↔ JackIN1.T` присутствует в одной `N23`, как требует ADR-002.
3. **No-connect на уровне Project:** 27 source markers → 27 empty pin nets; physical 278 pins = 251 connected + 27 deliberate open. Project-level test зелёный. Compile-level regression отсутствует — см. F-05.
4. **Mirrors/rotations/pin order:** Polivoks regression проверил `RV1.1=+12V`, `RV1.3=-12V`, `Q1.3=+12V`, `Q1.1=0`, `TP11.1=Notch Out`; полный partition equality подтверждает остальные pins.
5. **Units и labels:** `U1A/U1B/U1C`, BJT `[C,B,E]`, pin labels `3:C`, `3:+`, `2:G`, `pin:name` работают. KiCad 9/10 UUID-only pins и lib geometry проверены на реальных файлах.
6. **Power symbols/rails на Polivoks:** GNDA/GNDD membership совпадает; numeric rails получают 12/−12/5 V. Проблемы — model coverage, net-tie resistance и conflict diagnostics, не partition naming на этом fixture.
7. **KiCad 9:** real `version 20250114` gives 112/112 connected nets and 378/378 pins, `partition_equal=True`.
8. **Parity happy/bad paths:** current pair rc 0; real revision mismatch rc 1 и показывает refs/values/nets. JSON deterministic на повторе.
9. **Value/net normalization:** `1k`, `1000`, `1 kΩ`, `1kΩ`, infix `4k7` и root-vs-`/sheet/` suffix case проходят. Ошибочные cases перечислены в F-09.
10. **Project serde:** defaults работают (`value_text=""`, `ac_mag=0`, `wiper=.5`, `synthetic=false`); unknown `ComponentKind` отклоняется; unknown top-level field принимается, но теряется — F-11.
11. **Производительность:** parser median 3.728 ms на 382 KB schematic; release CLI median 8.430 ms; 8.34 MB PCB median 37.746 ms.
12. **Baseline tests:** `cargo test --workspace` проходит 117/117 (104 core + 5 Polivoks + 2 plot + 6 UI). `cargo fmt --check` и `clippy -D warnings` на baseline красные; это не изменилось и не относится к import semantics.
13. **Unknown legacy symbol retention:** custom `S1` с explicit pin coordinates остаётся Connector и сохраняет pins. UUID-only path без library geometry, наоборот, теряется — F-12.
14. **Production panic audit:** в четырёх target core modules нет production `unwrap`; остальные прямые indexes либо guarded (`list_at`, `parse_sub_unit`), либо protected by `electrical_pins` padding/invariants. Единственная подтверждённая достижимая production panic — missing power pin из F-08; project indices themselves не паникуют на валидном/минимальном JSON.

## 5 Пробелы в тестах

1. **Нет oracle test полной partition.** `tests/polivoks.rs:12` ссылается на `kicad-cli`, но test suite не хранит/export netlist и не сравнивает все 251 memberships. `no_pin_is_falsely_floating` способен пропустить false merge — именно F-02.
2. **Нет KiCAD 7/8 real fixtures.** Локально доступны real KiCAD 9/10; version 7/8 покрыты только synthetic inline samples, не oracle.
3. **Нет parser validation matrix:** wrong root, random atom, EOF quote, escape, hex, NaN/Inf, depth boundary, missing power pin, missing lib geometry.
4. **Нет hierarchy/bus regression:** child sheet loading, repeated sheet UUID/path, local-vs-global label scope, bus aliases/vector ranges, bus-to-wire adapters.
5. **Нет ground policy regressions:** label на ground root, two aliases same root, equal-count determinism, `power:EARTH/VSS` aliases, NT1 force 1 mΩ.
6. **Нет compiled no-connect test:** проверяется только `Project.nets`; не проверяются private-net count, per-pin open identity и switch closure.
7. **Нет rail-driver conflict test:** explicit source + synthetic rail, same/different voltage, source on non-reference “ground”.
8. **Нет classification matrix:** BAV99 dual diode, AD623, AudioJack Ground Switch, ferrite, rotary switch, NMOS/PJFET/NMOS, 3-pin `+/-/shield` connector, unknown symbol diagnostic.
9. **Нет parser performance gate:** нет fixture >1 MB schematic/depth/perf budget; 8.34 MB PCB измеряется только внешним harness.
10. **Нет parity false-negative tests:** missing one-side value, full sheet-path mismatch, broad `GND*`, duplicate leaf names, duplicate refs, empty net membership. Happy/drift tests не покрывают эти классы.
11. **Нет value Unicode/tolerance tests:** `1кОм`, `10 кОм`, comma decimal, `1k 5%`, package/rating text.
12. **Нет exact Project round-trip:** test сравнивает только compiled counts, не JSON bytes/semantic values/floats; нет unknown-field retention policy.
13. **Нет UI IPC schema snapshot:** private helpers проверяются, но Tauri `source_info` project-vs-netlist required fields и BJT terminal order не snapshot-ятся.
14. **Non-hermetic inline test:** `kicad.rs:1635-1645` `dbg_pot` читает абсолютный `/Users/egorich/Downloads/...`; проходит только на этой machine.
15. **Нет crash regression для import process boundary:** panic/stack abort не включены в CI test matrix.

## 6 Команды

В командах `audit-import/` означает `/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/audit-import/`; `target/...` и `crates/...` — относительно `/Volumes/Netac_SSD/ai-workstation/Projects/schemkit`.

| Команда | Результат |
|---|---|
| `rustc --version; cargo --version; kicad-cli version` | `1.98.0`, `1.98.0`, `10.0.6` |
| `cargo test --workspace` | PASS: 117 tests; existing `unused_mut` warning |
| `cargo clippy --workspace --all-targets -- -D warnings` | FAIL baseline: 36 lib / 43 lib-test findings, включая target `kicad.rs`/`pcb.rs` |
| `cargo fmt --all -- --check` | FAIL baseline: pre-existing formatting drift |
| `python3 audit-import/parser_cases.py` | garbage/wrong root/quote false success; power panic; depth 10k abort; 12 debug perf samples |
| `python3 audit-import/semantic_cases.py` | ground-label split, duplicate rail, local hierarchy/bus loss, junction/direct-pin/NC cases |
| `python3 audit-import/parity_cases.py` | suffix/determinism pass; missing values false clean; Cyrillic false diff; sheet/ground cases |
| `kicad-cli sch export netlist --format kicadsexpr -o /tmp/schemkit-audit-current.net <Polivoks>` | oracle netlist, 104 components / 88 raw nets |
| `target/debug/schemkit <Polivoks> --inspect --connectivity-out audit-import/current-live.schemkit.json` | 167 rows, 61 named nets, 27 NC, 0 floating |
| `python3 audit-import/compare_connectivity.py /tmp/schemkit-audit-current.net audit-import/current-live.schemkit.json` | exact partition, 251/251 pins |
| `target/release/schemkit <Polivoks>` | DC values; `V(GNDD)=0.000635 V`; rc 0 |
| `cargo run --release` в `audit-import/project-harness` | timings, JSON/compile round-trip, defaults, kinds, PCB parse |
| `target/release/schemkit parity <current sch> <current pcb> --json /tmp/...` | `PARITY OK`, rc 0 |
| `target/release/schemkit parity <2026-09-16 sch> <2026-09-04 pcb> --json /tmp/...` | 2/5/6/14 differences, rc 1; два JSON SHA-identical |
| `kicad-cli ... near_label.kicad_sch` + `compare_connectivity.py` | KiCad split, schemkit false merge |
| `kicad-cli ... bus_vector.kicad_sch` + `compare_connectivity.py` | KiCAD 1 connected net, schemkit 0 |
| `kicad-cli ... hier-root.kicad_sch` + `compare_connectivity.py` | KiCAD child `R1`, schemkit only root `R0/R9` |
| `kicad-cli ... ground_sources_valid.kicad_sch` + schemkit inspect/DC | ground split, synthetic conflict, singular DC |
| `kicad-cli ... classification_cases.kicad_sch` + schemkit inspect | NMOS/JFET→connector; `+/-/shield` connector→opamp |
| `cargo tree -p schemkit-core -e features -i serde_json` | нет `float_roundtrip` |
| `shasum -a 256 <six production files>` до/после | hashes совпали; source не изменён |

**Итог:** исправлять сначала F-01/F-02/F-03 (ложный успех, geometry short, silent model substitution), затем F-05/F-06/F-07 (ADR/no-connect/net-tie/hierarchy-bus) и F-09 (parity normalization). До этого 117 passing tests и точный Polivoks partition являются сильной базой, но не достаточным основанием назвать import fully trustworthy.
