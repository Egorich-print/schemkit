# Hierarchy loader — code review
> Ревьюер: субагент · Дата: 2026-09-24 · Ревьюимая ревизия: рабочее дерево schemkit
>
> **Снимок ревью (2026-09-24).** Вердикт ниже и «частичные» статусы §6
> описывают код того дня. Все blocker/major findings закрыты 2026-09-24–25:
> коллизия generated namespace стала **ошибкой**
> (`generated_net_name_collision_is_rejected`, ADR-004 §Residual contracts),
> лимиты глубины/size и валидация `--tran`/`--ac` добавлены, comment-only
> native-контейнеры перестали проходить как пустая схема, а корпус Micro-Cap
> пересчитан честно: **ни один из 632 `.cir` не хранит схему в `[Text Area]`**
> (460 — только определения, 141 — без текстовой области, 24 — пустая,
> 7 — vendor/unsupported). Число `484/632` ниже отозвано, см. `STATUS.md`
> и ADR-004. Актуальное состояние: `docs/PROJECT_STATE.md`.

## 1. Verdict

Не рекомендую мержить в текущем виде: flattening может тихо получить другую схему (`.lib`-секции, namespace, case/global), а malformed input всё ещё способен уронить процесс. Блокирующие проблемы — dedup `.lib` по одному пути, разбор вложенных секций и коллизия generated namespace; majors также включают CP125x includes, параметры, native `+`-продолжения и CLI-экспорт. Имеющиеся 104 теста проходят, но не покрывают эти границы.

## 2. Findings

| Severity | Файл:строка | Что не так | Почему это важно | Как воспроизвести |
|---|---|---|---|---|
| blocker | `crates/schemkit-core/src/netlist.rs:332-349` | `done` дедуплицирует include только по canonical path, но не по паре `(path, entry)`. | Два разных `.lib file section` из одного файла теряют все секции после первой; отсутствующая модель затем тихо заменяется моделью по умолчанию в `parse_flat`. | `models.lib` с `fast` и `slow`; top: `.lib models.lib fast` + `.lib models.lib slow`. Получена только `FAST` и диагностика «already included». |
| blocker | `crates/schemkit-core/src/netlist.rs:284-320` | `pick_lib_section` не различает конец библиотечной секции и `.ends` вложенного `.subckt`; `.eom` не закрывает секцию. | Реальная секция с subckt обрезается и даёт `unterminated .subckt` либо смешивает соседние секции. | `.lib section` → `.subckt foo a b` → `R1 a b 1k` → `.ends` → `.endl`; ожидается полная секция, фактически завершающая директива удаляется. |
| blocker | `crates/schemkit-core/src/netlist.rs:777-785` | Generated internal names не проверяются на коллизию с уже существующими net names. | Простое правило `{instance}__{node}` не гарантирует изоляцию: внешний net с таким именем замыкается на внутренний net. | Top-level `Rtop a X1__mid`; `X1 a b sub`, а body subckt использует внутренний `mid`. После flatten оба получают `X1__mid`. |
| major | `crates/schemkit-core/src/netlist.rs:943-970` | У `V` и `I` проверка длины не учитывает обязательное значение: проверяется `< 4`, затем читается `toks[4]`. | Вход без значения после `DC` вызывает panic, а не диагностическую ошибку; CLI на таком файле падает. | `parse("V1 a 0 DC\n.end\n")` и `parse("I1 a 0 DC\n.end\n")` — index out of bounds на строках 950/970. |
| major | `crates/schemkit-core/src/netlist.rs:439-445, 540-572` | Пробелы вокруг `=` не разбираются: token `=` записывается как параметр с пустым/ложным ключом, а следующий токен может стать pin. | Реальный синтаксис `.param r = 1k` и `.subckt ... r = 1k` заявлен комментарием как поддерживаемый, но не подставляется и ломает карту pin/параметров. | `.param r = 1k` + `R1 a 0 r` → `invalid number: ''`; `PARAMS:` сам по себе становится лишним pin, а `g = 2` не проходит корректное связывание. |
| major | `crates/schemkit-core/src/netlist.rs:601-614, 695-702, 749-754`; `crates/schemkit-core/src/solver.rs:73-109` | Case folding неполный: `ctx.models` сравнивается с исходным регистром, а внешние net names сохраняют регистр и затем сравниваются case-sensitive в `Schematic::net_index`/`build_sense_map`. | SPICE-имена должны быть case-insensitive; локальная модель может потерять namespace и получить значения по умолчанию, а `A`/`a` — разные цепи. | `.model qmod ...` + `Q1 ... QMOD` даёт `.model qmod__X1`, но Q остаётся `QMOD`; `X1 A B amp` и `X2 a b amp` создают отдельные `A/B` и `a/b`. |
| major | `crates/schemkit-core/src/netlist.rs:645-650, 777-785` | Namespace строится только из позиционных node tokens; net, встречающийся только в `V(...)`, и `.global` не попадают в `node_map`. | Два инстанса разделяют internal net, а global net превращается в локальный. На верхнем уровне `.global` действительно игнорируется, но это не сохраняет его семантику внутри иерархии. | Body: `B1 o b I = V(mid)*1m`; два `X` оставляют обе строки `V(mid)`. Body с `.global vdd` и `R2 vdd o ...` получает `X1__vdd`. |
| major | `crates/schemkit-core/src/netlist.rs:607-609, 723-730` | При выборе имени subckt берётся первый известный def, а не последний не-параметрический token. | Node, совпадающий с именем subckt, ошибочно считается моделью; call с override получает неверные pin и synthetic `nc`. | `.subckt amp a b`; `X1 amp out amp g=1` → `a`/`b` не получают узлы, выводятся `X1__nc0` и `X1__nc1`. |
| major | `crates/schemkit-core/src/netlist.rs:886-905` | `;` обрабатывается только как отдельная строка, хотя комментарий объявлен inline-маркером. | Inline annotation в `B`/expression/model directive приводит к ошибке разбора; тест покрывает только полноценную строку `; annotation`. | `B1 out 0 I = V(a) * 1m ; comment` → `unexpected character ';'. |
| major | `crates/schemkit-core/src/netlist.rs:204-215, 225-230` | Native-адаптер отбрасывает строки, начинающиеся с `+`, до `join_continuations`; тот же whitelist отбрасывает валидные refs без цифры/underscore во втором символе. | В корпусе есть строки продолжения, поэтому native-deck может терять часть карточки; `Rfoo`/`Vsource` исчезают без диагностики. | Native `[Text Area]` с `R1 a 0` и `+ 1k` → `R needs n1 n2 value`; `Rfoo a 0 1k` → component count 0. |
| major | `crates/schemkit-core/src/netlist.rs:198-216` | Наличие любого `Text=` считается netlist-ом проверкой `raw.is_empty()`, а фильтр annotation-ов выполняется позже. | Schematic-only/annotation-only контейнер возвращает пустую схему и может пройти DC solve вместо явной ошибки экспорта netlist. | `[Main]` + `FileType=CIR` + `[Text Area]` + `Text=Some annotation text` → `Loaded` с 0 компонентов вместо ошибки `export a SPICE netlist`. |
| major | `crates/schemkit-core/src/netlist.rs:341-347` | Файл верхнего уровня читается lossy UTF-8, но каждый include читается строгим `read_to_string`. | CP1251/CP1252 в комментарии или модельной карточке ломает include, хотя верхний `.cir` с такими байтами обрабатывается. | Include с одним CP1252-байтом в комментарии или модельной карточке → `stream did not contain valid UTF-8`. |
| major | `crates/schemkit-core/src/netlist.rs:258-280, 332-350` | `resolve_include` принимает absolute paths и `..` без каталога-ограничения; `read_dep` читает любой найденный файл. | Для доверенного локального deck это ожидаемо, но для недоверенного `.cir` это произвольное чтение локальных файлов: содержимое может попасть в flatten/`--netlist-out` или диагностический текст. | `.include ../../secret.cir` или `.include /absolute/secret.cir`; целевой валидный netlist включается в результат. |
| major | `crates/schemkit-core/src/netlist.rs:354-400, 709-819` | Нет лимита глубины/размера include и call expansion; лимит `out.len()` проверяется после начала рекурсивного спуска. | Цикл ловится, но длинная ациклическая цепочка уникальных subckt/include файлов может исчерпать стек или память до срабатывания 200000-line cap. | Создать subckt `s0 -> s1 -> ... -> sN`, каждый body содержит только `X` следующего; аналогичная цепочка include с уникальными файлами. |
| major | `crates/schemkit-core/src/netlist.rs:820-853` | `expand_lines` пропускает только `.subckt` blocks; `.macro`/`.array` и их тела не изолируются. | Unsupported directive диагностируется как ignored, но его элементы всё равно становятся элементами верхней схемы — тихая порча топологии. | `.macro foo` / `R1 a 0 1k` / `.ends` / `V1...` → `R1` присутствует в `schematic.components`. |
| major | `crates/schemkit-core/src/netlist.rs:893-905` | `.end` добавлен в accepted directives, но не прерывает `parse_flat`. | Любые строки после стандартной завершающей директивы всё ещё попадают в схему и решаются. | `R1 a 0 1k` + `.end` + `R2 a 0 2k` → 3 компонента вместо 2. |
| major | `crates/schemkit-core/src/netlist.rs:1120-1151` | `to_netlist` санитизирует net names, но не проверяет возникшие коллизии и не предотвращает объединение nets. | Round-trip может физически объединить разные nets; `R1__X1` сам по себе работает, но безопасной сериализации всех схем нет. | Nets `A B` и `A_B` сериализуются как два `A_B`; reparse объединяет их. |
| major | `crates/schemkit-cli/src/main.rs:421-434, 558-565` | Для netlist ветки `parse_meas` получает исходный `text`, а не `loaded.text` после include/flatten. | `.meas` из include/native Text Area silently не выполняется, хотя `.tran`/`.ac` уже читаются из flattened text. | Top `.include deck.inc`, где `deck.inc` содержит `.tran` и `.meas tran vmax MAX V(out)`; CLI запускает transient, но не печатает `== Measurements ==`. |
| major | `crates/schemkit-cli/src/main.rs:733-735` | Ошибка `fs::write` для `--netlist-out` игнорируется, но CLI всё равно печатает `wrote netlist` и возвращает 0. | Недоступный output path создаёт silent data-loss/regression для automation. | `schemkit deck.cir --netlist-out /definitely/not/a/real/dir/out.cir` → сообщение `wrote netlist`, exit 0. |
| major | `crates/schemkit-cli/src/main.rs:24-33, 92-101`; `crates/schemkit-core/src/solver.rs:587-615` | Не валидируются нулевые/нечисловые границы analysis; `.tran 0 1` доходит до `tstop / tstep` и огромного `num_steps`/allocation, а AC с `f0 = 0` строит некорректные частоты. | Malformed/untrusted deck может уронить или исчерпать память; это достижимо через directives, которые loader теперь нормализует. | Input `.tran 0 1` (не запускать в CI без лимита); ожидается диагностическая ошибка до solver. |
| minor | `crates/schemkit-cli/src/main.rs:164-168, 185-205` | `--lib-path` реализован, но отсутствует в `print_help`. | Новый флаг не виден в штатном CLI help; функционально поиск работает. | `schemkit --help` не содержит `--lib-path`. |

## 3. Что проверено и выглядит правильно

- `cargo test -p schemkit-core netlist`: 25/25; `cargo test --workspace`: 104/104. Существующие demos и обратная совместимость `parse()`/`to_netlist()` не сломались на покрытых случаях.
- Для простых decks работают поиск include по каталогу файла и `--lib-path`, canonical cycle detection, skip повторного include, `.lib` без секции и один выбранный section, plain `+` continuation, case-insensitive subckt names, positional pins, defaults/overrides, nested expansion и rejection циклов.
- Для точного регистра имён работают изоляция обычного `mid`, namespace внутренних компонентов и локальных моделей, а также `I(V...)`/`V(...)` references; `to_netlist` сохраняет `R1__X1` и не превращает его в `RR1__X1`.
- Файл верхнего уровня с CP125x читается lossy-UTF8, а diagnostics для директив (`four`, `temp`, unknown) формируются; прямых `unwrap`/`expect` в production-участке `netlist.rs` нет. `unreachable!` на строке 391 логически защищён проверкой args, но найденные boundary indexes всё равно не защищены.
- Простые whole-line `;` comments и error cases без netlist в `[Comp]`-only container покрыты.
- `--netlist-out` сериализует типизированный `Schematic`, а не `Loaded.text`: это нормализованный flat output (include/unsupported directives не сохраняются), но generated refs работают. Комментарии-«водяные знаки» не обнаружены; замечания выше — функциональные, а не стилистические предпочтения.

## 4. Пробелы в тестах

1. **Library identity + nesting:** одна библиотека с `fast` и `slow`, плюс выбранная секция с `.subckt`, `.eom`/`.endl`; ожидаются обе секции и ровно одно определение subckt.
2. **Namespace isolation:** два инстанса, body с `mid` и `V(mid)` только в expression, `.global vdd`, top-level net `X1__mid`, локальная модель `qmod`/ссылка `QMOD`; ожидаются разные internal nets, общий global, отсутствие коллизий и case-insensitive model lookup.
3. **Native/encoding:** `[Text Area]` с `Len=`, `Text=`, `+`-продолжением и `Rfoo`; include с CP1252-комментарием; ожидается полный deck. Отдельный annotation-only container должен вернуть явную ошибку.
4. **Parser boundaries:** `.param r = 1k`, subckt override с пробелами, inline `;` в `B`, `V1 a 0 DC` и `I1 a 0 DC`; ожидаются корректная подстановка/ошибка без panic и прекращение parsing на `.end`.
5. **CLI/security boundaries:** `.tran`/`.meas` внутри include/native deck должны выполняться; `--netlist-out` в несуществующий каталог должен вернуть ненулевой код и ошибку; `.tran 0 1` должен отклоняться до запуска transient.

## 5. Команды, которыми я это проверял

- `cargo test -p schemkit-core netlist` — 25 passed.
- `cargo test --workspace` — 104 passed (91 core, 5 Polivoks, 2 plot, 6 UI).
- `cargo check --workspace` — passed.
- `cargo fmt --all -- --check` — текущий workspace не проходит проверку форматирования; исходные файлы не форматировал.
- `cargo clippy --workspace --all-targets -- -D warnings` — текущий workspace не проходит `-D warnings`; в `netlist.rs` дополнительно отмечены collapsible-if, needless allocation, manual case comparison и вложенный `format!`.
- Read-only временные harness-примеры через `rustc` для публичных `load_text`/`load_file`/`parse` и запуск `target/debug/schemkit` на stdin/CLI; harness удалены, файлы репозитория не редактировались.

## 6. Re-review после исправлений

> Re-review текущего рабочего дерева выполнен 2026-09-24; этот раздел supersedes verdict и counts из разделов 1–5.

**Обновлённый вердикт: пока не рекомендую merge.** Основные regression-тесты проходят, `.lib`/include/native/CLI-исправления подтверждены, и корпусной результат 484/632 воспроизводится. Но namespace collision и nested-X вариант всё ещё дают тихую короткую схему; также остаются неограниченный include path/expand call, case-sensitive global corner, CLI-флаговая валидация и comment-only native container.

| Находка | Статус | Чем проверено |
|---|---|---|
| `.lib` dedup по `(canonical path, entry)`, lossy-UTF8 для include, глубина include 64 | `fixed` | `netlist.rs:245,358-375,388-390`; две секции одного `m.lib` одновременно содержат `FAST`/`SLOW`, CP1252 include загружается, цепочка из 70 include даёт `include nesting deeper than 64 levels`. |
| Закрытие `.lib` секции только `.endl`/`.eom` | `fixed` | `netlist.rs:319-335`; library section с вложенным `.subckt` и `.ends` загружается, `.endl` не срезает terminator subckt. |
| Generated namespace collision | `partial` | Harness по-прежнему получает `R1__X1 a X1__mid` и внешний `Rtop a X1__mid` в одной цепи. ADR-004 сейчас не содержит явного caveat о коллизиях (только общий textual ceiling), поэтому документирование не выглядит достаточным для silent short. |
| Panic `V1 ... DC` / `I1 ... DC` и остальные token indices в `parse_flat` | `fixed` | `netlist.rs:1057-1085`; 1016 malformed/combination cases через `catch_unwind` дали 0 panic, regression-тест проходит. |
| Пробелы вокруг `=` | `fixed` | `split_pins_params` (`netlist.rs:594-629`) проверен для `k=v`, `k =v`, `k= v`, `k = v` в global `.param` и X-call; все четыре формы подставляются. `PARAMS:` всё ещё превращается в pseudo-pin — отдельный residual ниже. |
| Local model case (`qmod` definition / `QMOD` use) | `fixed` | Harness показывает `Q1__X1 ... QMOD__X1` и `.model qmod__X1`; модель с `IS=1e-10 BF=10 BR=2` не заменяется default. |
| Case-sensitive policy после rollback blanket lower-case | `partial` | Top-level mixed-case policy не расширяется, но `expression_nets`/global path всё ещё lowercases: `.global VDD` + top-level `VDD` + body `V(VDD)` создаёт отдельные `VDD` и `vdd`. ADR также не описывает case-sensitive contract явно. |
| Expression-only `V(...)` nodes | `fixed` | Body без позиционного `mid` rewrites в `V(X1__mid)` и `V(X2__mid)`; прежний общий `V(mid)` не воспроизводится. |
| `.global` внутри subckt | `partial` | Явный `.global vdd` harness работает для lowercase и не создаёт `vdd__`; uppercase corner из предыдущей строки остаётся. Новый regression-тест не содержит самого `.global`, поэтому это не покрыто штатно. |
| Имя subckt выбирается обратным scan | `partial` | Top-level node-named-like-subckt тест проходит, но `node_token_indices` (`netlist.rs:671-679`) всё ещё идёт forward. Nested X с `X3 amp mid amp g = 2` оставляет `R9__X3__X1 amp mid` и `R9__X3__X2 amp mid` общими. |
| Inline `;` и `.end`/`.endc` | `partial` | Top-level B-source и `.end` regression проходят; pre-flatten не обрезает `;` в `.subckt` header (`.subckt amp p n ; comment` создаёт pins `;`/`comment`), а X-call после `.end` всё ещё падает на expansion до `parse_flat`. |
| Micro-Cap empty deck, `+` continuations, annotation diagnostics | `partial` | Native `+` deck и annotation-only error работают; corpus diagnostic count совпал: 79 файлов, 1277 dropped lines. Comment-only Text Area всё ещё возвращает `OK` с 0 components; native `Rfoo`/`Vsource` отвергаются whitelist-ом. |
| CLI `.meas`, netlist-out, help, directive/core bounds | `partial` | `.meas` из include печатается, invalid netlist-out даёт exit 1, `--lib-path` есть в help, invalid directives дают warning, core transient отвергает 0 и >5e7 steps. Command-line `--tran/--ac` не проходят ту же валидацию: `--tran 0 1` даёт solver error, но exit 0; `--ac 0 10 10` не даёт warning и тоже exit 0. |
| `.macro` как block | `not-a-bug` | Однострочный `.macro foo = 1` обрабатывается как unsupported directive с diagnostic; corpus-семантика не требует block body, поэтому finding снят. |
| Include path traversal и отсутствие общего byte/instance budget | `partial` | Depth limit закрывает include stack, но `resolve_include` по-прежнему принимает absolute/`..`, а `expand_instance` не имеет call-depth limit; 200000-line cap не защищает длинную цепочку X-only. |
| `to_netlist` collision после sanitization | `partial` | Harness с `A B` и `A_B` всё ещё выдаёт две строки `A_B`; generated `R1__X1` сам по себе по-прежнему serializes без двойного prefix. |
| Мёртвый `kv_tokens` | `nit` | `cargo check` предупреждает `function kv_tokens is never used` (`netlist.rs:633`); функционального эффекта не видно. |

### Оставшиеся blocker/major

- **Blocker:** generated namespace collision (`X1__mid` с существующим внешним net) и связанный nested-X forward-scan могут тихо закоротить разные участки схемы. Для merge это нельзя считать только косметическим ADR-ограничением, пока нет явного контракта/защиты.
- **Major:** arbitrary include path/read; отсутствие лимита глубины/размера subckt expansion; `to_netlist` net-name collision; uppercase `.global`/expression case path; отсутствие validation для CLI `--tran`/`--ac`; comment-only native container, который проходит как пустая схема.
- **Minor:** `PARAMS:` pseudo-pin, pre-flatten inline `;`/`.end` boundary, native arbitrary identifiers и отсутствие явного ADR-описания case-sensitive policy.

### Re-review команды и корпус

- `cargo test -p schemkit-core netlist` — 35 passed; `cargo test --workspace` — 114 passed; `cargo check --workspace` — passed с `kv_tokens` dead-code warning.
- Read-only `rustc` harness: 1016 malformed cases без panic; targeted lib/CP1252/parameter/case/global/native/CLI reproductions; временные бинарники удалены.
- Корпус: рекурсивный read-only harness по 632 `.cir`, `load_file` + `solve_dc`, с group-specific `MC11/LIBRARY` и `Micro-Cap 9 Pro/.../LIBRARY`: **484 load_ok, 484 dc_ok, 148 errors, 0 panics**. Ошибки: 141 schematic-only, 2 annotation-only, 1 unknown component, 1 unknown subckt, 3 unterminated subckt. Без library search paths тот же harness даёт 412/632, поэтому 484/632 воспроизводится именно с двумя library paths.

