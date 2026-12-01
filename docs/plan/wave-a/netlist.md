# Волна A — зона `netlist`: WA-01 и WA-06

> Агент: зона владения `crates/schemkit-core/src/netlist.rs`.
> Проект не под VCS, поэтому «до/после» доказано копией файла в `/tmp`
> (`/tmp/netlist.wa1.before.rs` — sha256 `7ab9d064f5d2e210f9c6f5ab10ce999db2031a2f3a4c48ab94015bd0144e5514`,
> 4719 строк) и откатом к ней с оставленным тестом.
> Чужие файлы не трогались: `expr.rs` и `unit.rs` править не потребовалось.

## Базовая линия (до правки)

```
$ CARGO_TARGET_DIR=/var/folders/.../opencode/wa1-target cargo test --workspace
  7 passed (schemkit-cli) + 280 (core --lib) + 12 (audit_gaps) + 5 (polivoks)
+ 4 (plot) + 12 (ui) + 0 doc-tests = 320, 0 failed
```

`cargo fmt --all --check` чисто, clippy `^error` = 0 (61 warning поworkspace),
rustc-warning = 0.

## WA-01 (blocker) — `E`/`G`/`F`/`H`/`Q`/`D` молча роняют хвостовые токены

Источник: `02:NEW-01` = `02:O-01`.

### Доказательство «до»

13 дек из `backlog-02-netlist.md` O-01 (полные тексты — `/tmp/wa1/decks/01..13_*.cir`),
прогон `schemkit <deck.cir>`. **13 из 13 — exit 0, ноль диагностик:**

| # | дек | exit | warnings | что читалось вместо хвоста |
|---|-----|------|-----------|---------------------------|
| 01 | `E1 o 0 in 0 3 TEMP=30` | 0 | 0 | линейный VCVS, `V(o) = 3.000000 V` |
| 02 | `E1 o 0 in 0 3 junk` | 0 | 0 | линейный VCVS, `V(o) = 3.000000 V` |
| 03 | `G1 o 0 in 0 1m TEMP=30` | 0 | 0 | линейный VCCS, `V(o) = -1.000000 V` |
| 04 | `G1 o 0 in 0 1m junk` | 0 | 0 | линейный VCCS, `V(o) = -1.000000 V` |
| 05 | `F1 o 0 V1 10 POLY(2)` | 0 | 0 | **линейный CCCS**, `V(o) = 10.000000 V` |
| 06 | `F1 o 0 V1 10 TEMP=30` | 0 | 0 | линейный CCCS, `V(o) = 10.000000 V` |
| 07 | `H1 o 0 V1 10 junk` | 0 | 0 | линейный CCVS, `V(o) = -0.010000 V` |
| 08 | `Q1 c b 0 QM AREA=2` | 0 | 0 | `V(c) = 4.424040 V` |
| 09 | `Q1 c b 0 QM OFF` | 0 | 0 | `V(c) = 4.424040 V` |
| 10 | `Q1 c b 0 QM TEMP=30` | 0 | 0 | `V(c) = 4.424040 V` |
| 11 | `Q1 c b 0 QM junk` | 0 | 0 | `V(c) = 4.424040 V` |
| 12 | `D1 a 0 DM OFF` | 0 | 0 | `V(a) = 0.600000 V` |
| 13 | `D1 a 0 DM junk` | 0 | 0 | `V(a) = 0.600000 V` |

Худший случай — 05: `POLY(2)` на `F` — нелинейный CCCS молча становится линейным,
дека сходится, число правдоподобно.

Для контраста — уже громкие соседи (тот же `parse_flat`): `R1 a b 1k M=2`,
`R1 a 0 1k junk`, `M1 … AD=1p`, `D1 a 0 DM AREA=2` дают warning.

### Что сделано

Класс, который N-08 закрыл для `R`/`C`/`L` и который уже назван функцией
`report_unused_tokens` (`netlist.rs:1910`), распространён на шесть оставшихся
веток `parse_flat`. Ничего нового по смыслу не заведено — тот же формат
сообщения, та же подсказка, тот же `lineno + 1`:

* **`E`/`G`** — после обязательного `gain` (`toks[5]`) читается `toks[6..]`;
  раньше до него не доходил никто. Сюда же ушли дополнительные управляющие пары
  (`E1 o 0 a 0 3 b 0 5` — SPICE их допускает, движок моделирует только первую;
  теперь это названо, а не «принято как поддержанное»).
* **`E`/`G` `VALUE={…}`** — тот же дефект с другой стороны: `keyword_argument`
  возвращал только выражение внутри `{…}`, и всё, что стояло за закрывающей
  скобкой, исчезало (`E1 o 0 VALUE={V(a)*2} junk` → exit 0, 0 warning'ов).
  Функция (приватная, один вызов) теперь отдаёт и хвост. Без этой правкиWA-01
  остался бы наполовину открытым в той же ветке, что и `TEMP=30`.
* **`F`/`H`** — после `sense`/`gain` (`toks[3]`/`toks[4]`) читается `toks[5..]`.
* **`Q`** — после `<model>` (`toks[4]`) читается `toks[5..]`.
* **`D`** — модель ищется как *индекс* первого не-`k=v` токена (`position`,
  а не `find`), и голые флаги за ней (`OFF`) уходят в
  `report_unused_tokens`. `k=v` хвост (`AREA=`, `IC=`) по-прежнему сообщает
  собственный цикл `D`, поэтому дублей нет: смешанный `D1 a 0 DM OFF IC=1`
  даёт ровно два сообщения — по одному на класс.

Тексты (после, exit 0, по одному warning'у на дек — как у `R`/`C`/`L`/`M`):

```
line 2: E1: not modelled, values ignored: TEMP (extra controlling pairs, POLY/TABLE coefficients and temperature terms (TEMP=, TD=))
line 2: E1: unexpected token(s) after the value, ignored: junk
line 2: G1: not modelled, values ignored: TEMP (extra controlling pairs, POLY/TABLE coefficients and temperature terms (TEMP=, TD=))
line 2: G1: unexpected token(s) after the value, ignored: junk
line 3: F1: unexpected token(s) after the value, ignored: POLY(2)
line 3: F1: not modelled, values ignored: TEMP (POLY/TABLE coefficients and temperature terms (TEMP=))
line 3: H1: unexpected token(s) after the value, ignored: junk
line 4: Q1: not modelled, values ignored: AREA (area, temperature and operating-point overrides (AREA=, TEMP=, OFF, IC=))
line 4: Q1: unexpected token(s) after the value, ignored: OFF
line 4: Q1: not modelled, values ignored: TEMP (area, temperature and operating-point overrides (AREA=, TEMP=, OFF, IC=))
line 4: Q1: unexpected token(s) after the value, ignored: junk
line 3: D1: unexpected token(s) after the value, ignored: OFF
line 3: D1: unexpected token(s) after the value, ignored: junk
line 2: E1: unexpected token(s) after the value, ignored: junk        # E1 o 0 VALUE={V(a)*2} junk
```

Форма «not modelled, values ignored» — та же, что у `.model`
(`netlist.rs:91`) и у `report_unused_tokens`, то есть ровно то, что требовал
пункт приёмки.

### Доказательство «после»

* 13 дек: **13 из 13 дают диагностику с точным именем токена и элемента**,
  exit 0 и 1 warning — как у соседних классов. Числа не изменились
  (`V(o) = 3.000000 V`, `V(c) = 4.424040 V`, …): диагностика добавлена, семантика
  не менялась.
* Регресс-проверка, что поведение соседей не задето (`exit 0`, тексты те же):
  `D1 a 0 DM AREA=2` → `parameter AREA is not modelled` (один, не два);
  `D1 a 0 DM M=2` → `parameter M is not modelled`; `D1 a 0 1e-14` →
  `references model '1e-14', which was not found`;
  `D1 a 0 IS=2.5e-9 VT=25m` → 0 warning'ов; чистые `E`/`G`/`F`/`H`/`Q`/`D`
  без хвоста → 0 warning'ов.

### Тест

Файл: `crates/schemkit-core/tests/wave_a_netlist.rs` (новый, уникальное имя).

| тест | что проверяет |
|------|---------------|
| `trailing_tokens_are_named_on_every_device` | таблица всех 13 дек из O-01; каждый потерянный токен обязан быть назван |
| `a_trailing_token_names_its_own_device_and_line` | в сообщении есть имя элемента (`E1`) и номер строки (`line 2`) |
| `a_poly_f_source_is_no_longer_a_silent_linear_cccs` | худший случай: `POLY(2)` назван, устройство честно остаётся линейным CCCS с gain 10 |
| `a_token_after_a_value_block_is_named_too` | `E1 o 0 VALUE={V(a)*2} junk` — хвост за `}` больше не прячется |
| `a_clean_tail_stays_silent` | 9 дек без хвоста → `diagnostics` пуст (контракт `R`/`C`/`L`/`M` не сломан) |

Вывод **до** правки (старый `netlist.rs` + этот тест):

```
test trailing_tokens_are_named_on_every_device ... FAILED
test a_trailing_token_names_its_own_device_and_line ... FAILED
test a_poly_f_source_is_no_longer_a_silent_linear_cccs ... FAILED
test a_token_after_a_value_block_is_named_too ... FAILED
test a_clean_tail_stays_silent ... ok
test result: FAILED. 2 passed; 6 failed; 0 ignored; 0 measured; 0 filtered out

every dropped trailing token must be named (13 of 13 silent):
E1 o 0 in 0 3 TEMP=30 -> token 'TEMP' unnamed, got []
E1 o 0 in 0 3 junk -> token 'junk' unnamed, got []
G1 o 0 in 0 1m TEMP=30 -> token 'TEMP' unnamed, got []
G1 o 0 in 0 1m junk -> token 'junk' unnamed, got []
F1 o 0 V1 10 POLY(2) -> token 'POLY(2)' unnamed, got []
F1 o 0 V1 10 TEMP=30 -> token 'TEMP' unnamed, got []
H1 o 0 V1 10 junk -> token 'junk' unnamed, got []
Q1 c b 0 QM AREA=2 -> token 'AREA' unnamed, got []
Q1 c b 0 QM OFF -> token 'OFF' unnamed, got []
Q1 c b 0 QM TEMP=30 -> token 'TEMP' unnamed, got []
Q1 c b 0 QM junk -> token 'junk' unnamed, got []
D1 a 0 DM OFF -> token 'OFF' unnamed, got []
D1 a 0 DM junk -> token 'junk' unnamed, got []
```

Вывод **после**: 8 passed; 0 failed.

Проверка «падал до» выполнена откатом: `cp /tmp/netlist.wa1.before.rs
crates/schemkit-core/src/netlist.rs` → прогон → `cp /tmp/netlist.wa1.after.rs`
на место. sha256 после возврата совпал с новой версией
(`1e025cef3b854518eef7c60974fcd8a1919f987093af1de206b9ce01bfa37eeb`).

## WA-06 (blocker) — коллизия имён устройств без учёта регистра

Источник: `02:NEW-02` = `02:O-02`. Решение — **Q-02, вариант (б)**: регистр
идентификаторов остаётся как есть (ADR-004), коллизия отвергается громко.

### Доказательство «до»

`resolve_sense_names` (`netlist.rs:2522`) строил `HashMap<lower, spelling>`
без проверки дубликатов, и `known.insert` молча оставлял последнюю запись.

Дек `wa06_f_collision.cir`:

```
V1 a 0 DC 1
Ra a 0 1k
v1 b 0 DC 100
Rb b 0 1k
F1 d 0 V1 10
R1 d 0 1k
```

→ `V(d) = 1000.000000 V` (связался 100-вольтный источник; верно 10 V),
`I(V1) = -1.000000e-3 A`, `I(v1) = -1.000000e-1 A`, **exit 0, 0 warning'ов**.

Дек `wa06_b_collision.cir` (тот же конфликт, но через `I(V1)` в `B`):

```
V1 a 0 DC 1 / Ra a 0 1k / v1 b 0 DC 100 / Rb b 0 1k
B1 d 0 V = I(V1) / R1 d 0 1m
```

→ `V(d) = -0.100000 V` вместо `-0.001000 V` — **×100 при exit 0 и нулём
warning'ов**. Числа совпадают с замерами O-02 в бэклоге.

Контрольные деки (без коллизии) — `wa06_f_clean.cir` → `V(d) = 10.000000 V`,
`wa06_b_clean.cir` → `V(d) = -0.001000 V`.

### Что сделано

`resolve_sense_names` теперь возвращает `Result<(), String>`; при вставке в
таблицу, которая меняет написание (`previous != c.name()`), дек отвергается с
названием **обоих** участников. Публичные сигнатуры не менялись: функция
приватная, её единственный вызов — `parse_flat`, который и раньше
возвращал `Result<Schematic, String>`; `parse`/`load_text`/`load_file`
распространяют `Err` без изменений (CLI печатает `parse error:` и даёт exit 1,
`netlist.rs` при этом дописывает к ошибке собранные диагностики — как и раньше).

Проверено отдельно:

* обратный порядок в деке (`v1` до `V1`) → та же ошибка, оба имени названы
  (сообщение не зависит от того, кто «первый»);
* `V1`/`V2` → грузится как раньше;
* тело `.subckt` со своим `V1` внутри инстанса → коллизии нет (разведение имён
  инстансов работает, ложных срабатываний нет);
* `V1` дважды точно → по-прежнему принимается: это `02:O-17` (дубли имён), не
  WA-06, и он остаётся в зоне волны C. Правка намеренно не расширяет таблицу на
  все устройства — WA-06 это коллизия именно в таблице sense-имён.

### Доказательство «после»

```
$ schemkit /tmp/wa1/decks/wa06_f_collision.cir ; echo $?
parse error: 'V1' and 'v1' are the same device: SPICE identifiers are case-insensitive, so a sense reference (F/H/I(...)) cannot choose between them
1

$ schemkit /tmp/wa1/decks/wa06_b_collision.cir ; echo $?
parse error: 'V1' and 'v1' are the same device: SPICE identifiers are case-insensitive, so a sense reference (F/H/I(...)) cannot choose between them
1
```

Контрольные деки без коллизии не изменились: `V(d) = 10.000000 V` и
`V(d) = -0.001000 V`, exit 0, 0 warning'ов.

### Тест

Тот же файл `crates/schemkit-core/tests/wave_a_netlist.rs`:

| тест | что проверяет |
|------|---------------|
| `a_case_insensitive_device_collision_is_never_resolved_silently` | дек с `V1`/`v1` + `F1` → `Err`, в тексте оба имени и правило регистрозависимости |
| `a_case_insensitive_collision_is_refused_for_a_b_source_too` | тот же конфликт через `I(V1)` в `B` → `Err`, а не привязка к 100-вольтному источнику |
| `a_single_case_spelling_still_resolves_its_sense` | контроль: при единственном написании `F1 d 0 v1 10` по-прежнему связывается с `V1` (регистрозависимость не сломана) |

Оба коллизионных теста падали на старом коде с типичным для этого класса
сообщением — `expect_err` печатал собранную схему, где `F1` сидел на
`Cccs { sense: "v1", gain: 10.0 }`, а `B1` — на `Behavioral { expr: I("v1"),
src: "I(V1)" }`; ровно та молчаливая подмена, что описана в O-02.

## Итог по зоне

### Файлы

| файл | вид правки | размер |
|------|------------|--------|
| `crates/schemkit-core/src/netlist.rs` | 6 хвостов читаются в `parse_flat`; `resolve_sense_names` отвергает коллизию | **+86 / −9 = +77 строк** (4719 → 4796) |
| `crates/schemkit-core/tests/wave_a_netlist.rs` | новый файл, 8 тестов | 203 строки |
| `crates/schemkit-core/src/expr.rs`, `unit.rs` | не трогались | 0 |

Новых зависимостей нет (std-only держится), публичные сигнатуры не менялись
(`keyword_argument` и `resolve_sense_names` приватные; изменилось только
`Ok(String)` → `Ok((String, &str))` у первой и `()` → `Result<(), String>` у
второй, оба вызова — внутри `netlist.rs`).

### Проверки

```
rustfmt --edition 2024 --check crates/schemkit-core/src/netlist.rs          -> чисто
rustfmt --edition 2024 --check crates/schemkit-core/tests/wave_a_netlist.rs -> чисто
cargo clippy -p schemkit-core --lib --test wave_a_netlist                  -> ^error = 0
                                                                          -> 41 warning (lib), ровно как до правки
cargo build -p schemkit-core                                              -> rustc-warning = 0
cargo test -p schemkit-core --lib --test audit_gaps --test polivoks
                     --test wave_a_netlist
   280 passed + 12 passed + 5 passed + 8 passed = 305, 0 failed

cargo test --workspace   # на момент сдачи отчёта в дереве уже есть файлы
                         # wave_a_pcb/wave_a_export/wave_a_measure/wa2_* и
                         # правки main.rs/solver.rs/complex.rs других агентов
   349 passed, 0 failed  # = 320 базовой линии + 8 моих + 21 чужих правок
```

Мои 8 тестов в этом прогоне: `trailing_tokens_are_named_on_every_device`,
`a_trailing_token_names_its_own_device_and_line`,
`a_poly_f_source_is_no_longer_a_silent_linear_cccs`,
`a_token_after_a_value_block_is_named_too`, `a_clean_tail_stays_silent`,
`a_case_insensitive_device_collision_is_never_resolved_silently`,
`a_case_insensitive_collision_is_refused_for_a_b_source_too`,
`a_single_case_spelling_still_resolves_its_sense` — все `ok`.

Формат применялся только к своим файлам (`rustfmt --edition 2024 <файл>`),
`cargo fmt --all` не запускался — общий прогон гейтов волны делает владелец
волны, потому что пять параллельных агентов держат свои файлы открытыми.

sha256 на момент сдачи:

```
1e025cef3b854518eef7c60974fcd8a1919f987093af1de206b9ce01bfa37eeb  crates/schemkit-core/src/netlist.rs
4d256e668f61b7cdc54b7df082828eec6bf6e260c4711b72c1eacebb96281638  crates/schemkit-core/tests/wave_a_netlist.rs
```

`crates/schemkit-ui/gen` удалён после сборок; артефактов сборки в дереве нет.

### Что осталось за рамками зоны (не мой файл — только зафиксировано)

* `validate_senses` (`solver.rs:394`) строит ту же таблицу имён sense'ов и по
  замечанию `backlog-02` §Сквозные зависимости «тоже молчит на коллизии». Сейчас
  дек с `V1`/`v1` отвергается загрузчиком раньше, чем дойдёт до решателя, поэтому
  практического обхода нет; синхронную правку `solver.rs` должен сделать владелец
  зоны `01` (в моей зоне она была бы правкой чужого файла).
* `02:O-16` (`report_unused_tokens` сообщает только один класс потерь при
  смешанном хвосте `R1 a b 1k M=2 junk`) — не трогал: это пункт волны C, а
  правка функции затронула бы `R`/`C`/`L`, чьими сообщениями закреплены
  `docs/audit/02-netlist-frontend.md` N-08. Для `D`/`Q`/`E`/`F`/`H` смешанный
  хвост разбирается на месте: `k=v` сообщает их собственный цикл, голые токены —
  `report_unused_tokens`, дублей нет (проверено на `D1 a 0 DM OFF IC=1`).
* `02:O-17` (дубли имён устройств/карточек/параметров) — волна C, не трогал.
