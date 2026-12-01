# Исправления expression engine, units и complex numerics

Дата: 2026-09-25. Область: `expr.rs`, `unit.rs`, `complex.rs` и их inline-тесты. Новые зависимости и изменения других исходных файлов не добавлялись.

## 1 Что исправлено

| Finding | Изменение | Файл:строка | Регрессия |
|---|---|---|---|
| Числовой overflow проходил как `inf` (`1e309`, суффиксные и infix-формы) | `parse_value` теперь проверяет finite после multiplier и после infix-вычисления. Expression lexer сохраняет диагностический результат `parse_value`; знак scientific exponent (`1e+400`) тоже корректно включается в токен. Non-finite `.param`, переданный напрямую в `expr::parse`, отвергается. | `crates/schemkit-core/src/unit.rs:10-54`; `crates/schemkit-core/src/expr.rs:312-384` | `unit.rs:97` `rejects_non_finite_values`; `expr.rs:674` `rejects_numeric_overflow` |
| Рекурсивный parser падал на глубокой вложенности | Добавлен лимит 64 и счётчик синтаксической вложенности. Ограничиваются скобки, аргументы функций, цепочка unary и рекурсивный exponent. 64 уровня проходят; 65 и 5000 возвращают `expression nested too deeply`. | `expr.rs:390`, `expr.rs:420`, `expr.rs:481`, `expr.rs:496`, `expr.rs:508`, `expr.rs:557` | `expr.rs:688` `limits_recursive_nesting` |
| Malformed public `Expr::Call`/`Expr::Cmp` могли приводить к panic через индексацию | Добавлены `Expr::try_eval` и `Expr::try_to_spice`. Slice-patterns и проверка function arity заменяют 15 обращений `a[0..2]`; invalid operator и unknown/malformed call дают `Err`. Совместимые `eval`/`to_spice` больше не panicky: возвращают `NaN` либо явный `<invalid expression>`. | `expr.rs:67`, `expr.rs:80-141`, `expr.rs:209-261`, `expr.rs:266-273` | `expr.rs:701` `malformed_public_calls_and_comparisons_return_errors`; внешний `expr-panics`: все cases `returned` |
| `sqrt/ln/log/exp` молча clamp-или домен, `min/max` скрывали NaN, division/overflow давали бесконечность | Runtime evaluator стал строгим: domain, division by zero, overflow и non-finite context дают ошибку в `try_eval`. Clamp-ы удалены. `min/max` монотонны на finite domain; `if` использует любой finite nonzero condition. | `expr.rs:80-141` | `expr.rs:724` `runtime_domain_and_overflow_are_errors`; `expr.rs:751` `finite_function_semantics` |
| Chained comparison silently становился left-nested AST вопреки grammar | `1<2<3` теперь отвергается с `comparison operators cannot be chained`. | `expr.rs:434-446` | `expr.rs:674` `rejects_numeric_overflow` |
| `strip_units` был dead no-op API | Поиск по репозиторию не нашёл вызовов; misleading API удалён. `1Meg`, `4k7`, `1u5` и overflow-covered infix остаются в `parse_value`. | `unit.rs`, удалённый бывший API около прежней строки 60; текущий public parser: `unit.rs:10-54` | `unit.rs:78-103`; `rg '\bstrip_units\b' --glob '*.rs'` в репозитории — 0 matches |
| `Cx::mag` переполнял промежуточные квадраты; деление зависело от `o.re²+o.im²` | Magnitude использует `hypot`; complex division масштабирует denominator и больше не выдаёт ложный `NaN` для конечных huge/tiny operands. | `complex.rs:50-52`, `complex.rs:98-115`; внешний PSD: `Cx(1e308,1e308).mag() = 1.4142135623730951e308` | `complex.rs:227-260` |
| Polar/phase boundary были неявными | Добавлены `try_from_polar` и `try_phase`: negative/infinite magnitude и non-finite phase отвергаются; phase нулевого значения не определена. Совместимые методы возвращают `NaN` при ошибке. | `complex.rs:16-67` | `complex.rs:227-247` |
| `solve_complex` падал при неверной форме матрицы и мог вернуть non-finite solution | Добавлен `try_solve_complex -> Result` с проверкой `n*n`, finite входа/промежуточных значений и решения. `solve_complex` сохранён как безопасный `Option`-adapter для запрещённых callers. На обычной real matrix с row pivot complex solution совпал с real MNA. | `complex.rs:118-197` | `complex.rs:263-290` |
| `to_spice` round-trip поддерживаемых форм не имел regression | Добавлена проверка parse → `try_to_spice` → parse → AST equality для engineering numbers, `pi`, `V`, `I`, conditional, unary/power, comparisons и `max`. | `expr.rs:209-261` | `expr.rs:785-803`; внешний `expr-roundtrip`: все 10 cases `equal=true` |

## 2 Сознательно не исправлено

- `solver.rs` и `netlist.rs` запрещено менять. Они всё ещё вызывают совместимые `eval`/`to_spice`, поэтому runtime domain/overflow доходят до solver как `NaN`, а malformed public AST сериализуется marker-ом вместо propagated `Err`. Для полной диагностики нужно перевести `bsrc_eval` и netlist serialization на `try_eval`/`try_to_spice` и вернуть `Result` из внешнего API.
- dB находится не в `complex.rs`, а в `measure.rs:278`: `mag().max(1e-300)` даёт floor для zero и маскирует NaN. Это отдельный trust-boundary fix; `complex.rs` теперь гарантирует корректный modulus, но не меняет запрещённый dB policy.
- `solve_complex` сохранён как `Option` из-за двух callers в `solver.rs`. Новый diagnostics API доступен как `complex::try_solve_complex`; переключение solver требует изменения запрещённого файла и позволит различать shape/non-finite/singular вместо общего `AC matrix singular`.
- Неизменённый absolute pivot threshold `1e-15` остаётся общим дефектом real/complex numerical core. В этой задаче проверялась согласованность на нормально масштабированной уникальной матрице, а не отдельный scaling redesign.
- Не расширялась grammar: `e`, `time`, `temperature`, `!=`, `&`, `|`, `V(out-net)`, `V(out+)`, `V(a.b)` по-прежнему дают явный parse error. Это unsupported surface, а не silent fallback.
- Standalone `Ctx::branch` всё ещё определяет policy missing source (`0.0` в harness). `try_eval` отвергнет non-finite значение, но не может диагностировать намеренно возвращённый контекстом zero; solver path отдельно валидирует voltage-source names.
- `audit-solver` импортирует удалённый `strip_units`, поэтому после выбранного удаления harness не компилируется. Harness не редактировался согласно заданию; regression покрыт inline-тестами.
- Финальную workspace verification блокируют параллельные изменения вне scope в `crates/schemkit-core/src/kicad.rs`: отсутствующий fixture, несовпавший tuple на строке 1882 и некорректно завершающиеся raw strings на строках 1936-2014. Предыдущий UI E0023 был параллельно устранён; финальный rerun упал уже на `kicad.rs`. Эти файлы не изменялись.

## 3 Таблица семантики expr

`eval` — совместимый total adapter: при любой диагностируемой ошибке возвращает `NaN`. Контракт с текстом ошибки — `try_eval`; `to_spice` имеет тот же принцип через `try_to_spice`.

| Функция / форма | Граничные случаи | Результат |
|---|---|---|
| Number / engineering suffix | `1k`, `.5`, `1meg`, `4k7`, `1u5` | Конечное значение; SPICE `M=milli`, `MEG=mega` |
| Number overflow | `1e309`, `1e400`, `1e+400`, overflow infix | `Err(value must be finite)` при parse, не `inf` |
| Parser depth | 64 / 65 / 5000 nested или unary | `Ok` / `Err(expression nested too deeply)` / тот же `Err` |
| `V(a)`, `V(a,b)` | Missing/out-of-range index | Зависит от `Ctx`; non-finite subtraction → `Err` |
| `I(name)` | Missing branch | Зависит от `Ctx`; solver отдельно проверяет source; non-finite → `Err` |
| Унарные `+`/`-` | `--1`, длинная цепочка | Право-ассоциативно; глубина ограничена; `-2^2=-4`, `(-2)^2=4` |
| `+`, `-`, `*` | Result overflow | `Err(expression produced a non-finite value)` |
| `/` | Нулевой denominator | `Err(division by zero)` |
| `^` | `2^-2=0.25`; overflow/domain | Корректный finite result либо `Err`, silent clamp отсутствует |
| `<`, `>`, `<=`, `>=` | Equal/non-equal finite values | `1.0` / `0.0` |
| `==` | Exact equality; absolute tolerance `<1e-12` | Сохранённая epsilon policy; non-finite operands → error |
| Chained comparison | `1<2<3` | `Err(comparison operators cannot be chained)` |
| `abs` | Negative, zero, finite extremes | `|x|`, монотонна по модулю |
| `sqrt` | `0`, positive, negative | `0`, finite root, `Err(sqrt() domain error)` |
| `exp` | Normal, overflow | IEEE result; overflow → non-finite `Err`, без clamp до 200 |
| `ln` | `1`, `0`, negative | `0`, `Err(ln() domain error)`, `Err(ln() domain error)` |
| `log` | `10`, `0`, negative | `1`, `Err(log() domain error)`, `Err(log() domain error)` |
| `sin`, `cos`, `tanh` | `0`, positive, large finite | IEEE finite result; монотонность `tanh` проверена |
| `min`, `max` | Equal/order/reversed arguments | Finite min/max; монотонность по каждому аргументу; non-finite child → error, а не скрытый NaN |
| `if` | `0`, nonzero, negative, non-finite condition | `0` → else; любой finite nonzero → then; non-finite → error |
| Unknown/malformed call | Wrong arity/unknown function | Parser: `Err`; public AST: `try_eval`/`try_to_spice` `Err`, compatibility API без panic |
| `to_spice` | Поддерживаемые 10 форм | Reparse даёт тот же AST; malformed/non-finite AST → diagnostics API `Err` |

## 4 Команды

### Воспроизведение до фикса

```text
audit-expr: expr
  1e309 => inf
  sqrt(-1) => 0.0
  ln(0) => -690.7755278982137
  exp(1000) => 7.225973768125749e86

audit-expr: expr-panics
  abs/no-args, min/one-arg, max/one-arg, if/one-arg, Cmp(5)/to_spice => panic

audit-expr: expr-depth 100
  parsed

audit-expr: expr-depth 5000
  fatal stack overflow path (запуск не завершился штатно)

audit-solver: units
  parse_value("1e309") = Ok(inf)
  strip_units("10 kOhm") = "10 kOhm"

audit-solver: panics
  solve_complex wrong a length => panic
```

### Проверка после фикса

```text
cargo test -p schemkit-core expr::tests
  10 passed; 0 failed

cargo test -p schemkit-core unit::tests
  3 passed; 0 failed

cargo test -p schemkit-core complex::tests
  6 passed; 0 failed

cargo check -p schemkit-core
  passed

rustfmt --edition 2024 --check crates/schemkit-core/src/{expr,unit,complex}.rs
  passed

audit-expr: expr
  1e309 => ERR value must be finite: '1e309'
  1<2<3 => ERR comparison operators cannot be chained
  runtime invalid domains/overflow => NaN compatibility sentinel

audit-expr: expr-panics
  все malformed cases => returned, panic=0

audit-expr: expr-depth 5000
  DEPTH 5000 => error

audit-expr: expr-roundtrip
  10/10 equal=true

audit-expr: psd
  PSD complex magnitude => 1.4142135623730951e308

rustc --edition=2024 --test <scoped-module-wrapper> && <wrapper>
  21 passed; 0 failed (19 scoped + 2 mna consistency helpers)

cargo test --workspace
  FAILED TO COMPILE: kicad.rs:1882, 1936-2014 и отсутствующий fixture (outside scope)

cargo check --workspace
  FAILED TO COMPILE: те же kicad.rs errors (outside scope)
```

Предыдущий полный `cargo test -p schemkit-core` до следующих параллельных правок прошёл 120/121; единственный failure был вне scope: `kicad::tests::device_led_is_led_not_inductor` (`Connector` вместо `Led`). После новых правок Cargo уже не компилирует core, поэтому финальный scoped wrapper использовался как независимая проверка ровно изменённых модулей.

## 5 Открытые вопросы

1. Перевести ли production B-source path с `eval -> NaN` на `try_eval -> Err`, чтобы domain/overflow доходили до CLI/JSON как статус ошибки, а не non-finite numeric payload?
2. Нужен ли отдельный token/node budget для очень длинных flat chains и вручную построенного глубокого `Expr`? Текущий лимит защищает recursive syntax parser, но левый AST длинной суммы всё ещё глубок.
3. Какой публичный контракт dB предпочтителен: error для non-finite, `-inf` для zero или явный floor? Текущий `measure.rs` выбирает floor и маскирует NaN.
4. Считать ли `NaN` phase у ground/zero совместимым для CSV/UI или сериализаторы должны выдавать status/error вместо numeric `NaN`?
5. Нужно ли поднять `try_solve_complex` и новые expr diagnostics methods в root re-exports; `lib.rs` был вне разрешённого scope.
