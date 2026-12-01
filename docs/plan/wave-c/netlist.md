# Wave C — зона нетлист-фронтенда (`WC-06`) + `T-04`/`T-05`

Агент: `crates/schemkit-core/src/{netlist.rs, expr.rs, unit.rs}` + новый
`crates/schemkit-core/tests/wave_c_netlist.rs`.
Дата прохода: 2026-10-04. `rustc/cargo 1.98.1`, edition 2024, std-only, **без новых
зависимостей**. `CARGO_TARGET_DIR=/var/folders/…/T/opencode/wc-netlist`.
`schematic.rs` **не менялся** (sha256 совпадает с копией «до») — `T-04` оказался
чисто тестовым пробелом.

## База и итог

| | тестов `cargo test -p schemkit-core` | провалов |
|---|---|---|
| до правки | **425** | 0 |
| после | **473** | 0 |

Прибавка **+48**: 39 в `tests/wave_c_netlist.rs` (новый файл) + 9 юнит-тестов в
`expr.rs`/`unit.rs` (из них 1 переписан — `every_spice_function_the_engine_lacks…`,
плюс 1 переписан `an_unknown_suffix_is_named_not_swallowed` в `unit.rs`).
`cargo test --workspace` — **533 passed, 0 failed**.
`cargo clippy -p schemkit-core --all-targets`: `^error` = **0**, lib-warnings
**41 → 41** (как до), новых style-варнингов нет.
`rustfmt --edition 2024` прогнан только по семи своим файлам, `--check` чисто.
`crates/schemkit-ui/gen` удалён. Шесть `demos/*.cir` — exit 0, **ноль warning'ов**,
`hier_amp.cir --tran 1u 20u` → `V(out) = 5.500905 V` (то же число, что в бэклоге).

Миссия говорила «база сейчас 485» — в дереве на момент старта было **425**
(`wave_b_models` 7 и `wave_c_kicad` 30 ещё не приземлились полностью). Все числа
ниже — от реальных прогонов, не от задания.

## Правило 4 — тест падает до правки

`wave_c_netlist.rs` целиком (старые `netlist.rs`/`expr.rs`/`unit.rs`, тесты уже
лежат), полный лог `/tmp/wc-netlist-backup/red-wave_c.txt`:

```
running 39 tests
test result: FAILED. 10 passed; 29 failed; 0 ignored; 0 measured; 0 filtered out

a_bare_value_still_refuses_a_word_it_cannot_read ... ok      <- страховка
a_clean_deck_reports_no_duplicate ... ok                     <- страховка
a_damped_sine_survives_a_deck_round_trip ... ok               <- страховка
a_plain_ac_directive_is_still_accepted_in_silence ... ok      <- страховка
a_single_class_tail_keeps_one_message ... ok                 <- страховка
a_sine_source_without_damping_is_a_plain_sine ... ok         <- страховка
… 29 FAILED …
```

Выборочные сообщения «до» (все сняты прогоном CLI на файлах из
`/tmp/wc-netlist-backup/`, полный вывод — §«Замеры до»):

```
B1 out 0 V=V(in)*2   → parse error: B needs n+ n- I|V = expr: 'B1 out 0 V=V(in)*2'
V1 a 0 5             → parse error: V needs 'DC <v>', 'AC <v>' or a transient waveform …
.param dm=5 + .model DM D(IS=2.5n) + D1 a 0 DM
                     → плоский текст: .model 5 D(IS=2.5n) / D1 a 0 5   (exit 0, 0 диагностик)
.param nm=5 + .model NM NMOS(…) + M1 d g s NM
                     → parse error: M1 references model '5', which is not a supported Level 1 NMOS/PMOS card
R1 a b 1k M=2 junk   → единственная диагностика: not modelled, values ignored: M
R1 дважды            → exit 0, 0 диагностик
Q1 c b e 0 QM        → parse error: Q1 references model '0', which is not a supported NPN/PNP card
R1 in 0 {2*3}        → parse error: invalid number: ''
.param x=2*3         → parse error: unknown suffix: '*3'
I1 a 0 DC            → parse error: invalid number: ''
.ac dec 10 1 1k      → загрузчик: 0 диагностик (CLI: exit 2, directive parse error: .ac: invalid number: '')
to_netlist 1e-300    → длины строк 317 / 308 / 323
to_netlist .model+RC → проход 1 != проход 2 (карточка и RQ1_RC меняются местами)
диодная карточка     → D1 a mid IS=… VT=… / D2 mid 0 IS=… VT=…, ни одной .model
```

Для юнит-тестов `expr.rs` красный прогон снимался через временную заглушку
`parse_numeric` (иначе `--lib` не компилируется), полный лог
`/tmp/wc-netlist-backup/red-lib.txt`:

```
test result: FAILED. 282 passed; 6 failed
FAILED expr::tests::a_braced_number_is_evaluated_without_touching_the_circuit
FAILED expr::tests::a_function_domain_error_is_an_error_not_a_number
FAILED expr::tests::every_spice_function_the_engine_lacks_is_named_in_the_error
FAILED expr::tests::logical_operators_follow_spice
FAILED expr::tests::min_and_max_take_any_arity
FAILED expr::tests::the_spice_functions_have_spice_values
```

## Что закрыто

По одному пункту бэклога-02 — с числами.

### O-13 — компактная форма B-источника (`S`)

Проверка была `toks.len() < 5`; `B1 out 0 V=V(in)*2` — это **4** токена. Стало
`< 4`, и выражение дополнительно снимает скобки: `.param`, пришедший в слот braced
(`B1 o 0 V = {2*rl}`), в движок выражений попадает без них.

```
B1 out 0 V=V(in)*2 → Behavioral { is_voltage: true, expr: Mul(V(in), Num(2)) }
B1 out 0 I=1m*V(in) → Behavioral { is_voltage: false, … }
разрядка и компактная форма дают РАВНЫЕ `schematic.components` (assert_eq, не текст)
```

Тестов: 2.

### O-14 — голое значение у источника напряжения (`S`, решение Q-08 а)

Ветка добавлена **после** `AC`, `DC`, голой волны и `WAVE`+волны, и только если
токен в позиции 3 читается как значение; иначе остаётся старая ошибка (тест
`a_bare_value_still_refuses_a_word_it_cannot_read` pin'ит `V1 a 0 5volts` как отказ).
Ошибка в тексте перечисления дополнена «a bare value».

```
V1 a 0 5   → VoltageSource { dc: 5.0, wave: Dc }, 0 диагностик
V1 a 0 DC 5 → то же самое dc
```

Тестов: 2 (второй — `a_bare_value_still_refuses_a_word_it_cannot_read`).

### O-15 — `.param` переименовывает имя карточки `.model` (`M`)

Критерий приёмки («индекс 1 строки `.model` в `protected`») **сам по себе ломает
деку**: если защитить только строку `.model`, то `D1 a 0 DM` превратится в
`D1 a 0 5`, и дек начнёт падать с «references model '5'». Поэтому защищены **обе
стороны ссылки**:

* индекс 1 строки `.model` (новое);
* слот модели в строке устройства — новая `model_token_index` (`D` — первый
  не-`k=v` с индекса 3, `M` — `mosfet_model_index`, `Q` — первый токен, называющий
  карточку, объявленную в деке).

Плюс `warn_param_name_shadowing_a_model` — по образцу `warn_param_name_shadowing_a_net`:
`.param`, названный как карточка, в SPICE законен и здесь молча бесполезен, поэтому
называется.

```
--netlist-out ДО:  .model 5 D(IS=2.5n) / D1 a 0 5      (exit 0, 0 диагностик)
--netlist-out ПОСЛЕ: .model DM D(IS=2.5n) / D1 a 0 DM
+ warning: .param name is also a .model card name, so the card wins and the
  parameter is unreachable from it: dm
MOSFET: .param nm=5 + .model NM NMOS(VTO=1 KP=2e-5) + M1 d g s NM
  ДО:  parse error: M1 references model '5', …          ПОСЛЕ: грузится, IS/VTO из карточки
```

Тестов: 2.

### O-16 — `report_unused_tokens` теряет мусор при смешанном хвосте (`S`)

Третья ветка `match` вместо `if/else`: когда в хвосте есть и `k=v`, и мусор, они
попадают в **одно** сообщение. Одиночные классы сохраняют прежний текст байт в байт
(иначе посыпались бы 8 тестов волны A).

```
R1 a b 1k M=2 junk → line 2: R1: not modelled, values ignored: M (SPICE multipliers
                      and temperature coefficients (M=, TC1=, TC2=)); unexpected
                      token(s) after the value, ignored: junk
```

Тестов: 2 (второй — страж прежних двух форм).

### O-17 — дубли имён устройств, карточек и параметров (`S`)

`report_duplicate_devices` (на **плоском** тексте, где каждый инстанс уже
переименован в свою область) и `report_duplicate_params` (на деке **до** развёртки,
где область имени однозначна). Ключ — регистронезависимый, в сообщении — написание
из деки, и названы **обе строки**.

```
R1 дважды      → duplicate device name 'R1' on lines 2 and 3: SPICE identifiers are
                 case-insensitive, so these are one device and the later one wins
R1 / r1        → то же самое (по регистру неразличимы)
.model DM ×2   → duplicate .model card 'DM' on lines 4 and 5: …
                 (дек грузится, последняя карточка выигрывает — это правило ngspice,
                  но теперь оно сказано)
.param x ×2    → duplicate .param 'x' on lines 4 and 5: the later value wins deck-wide
чистая дека    → 0 диагностик
```

Побочный (не заявленный) эффект: `X1 a o1 amp` + `X1 b o2 amp` (02:O-03) теперь
даёт `duplicate device name 'E1__X1' on lines 2 and 4` вместо тихого склеивания двух
схем. Проверено пробой: падения решателя `matrix is singular` больше нет, вместо
него — два warning'а. Сам O-03 (уникальность instance-name) **не закрыт** и не
являлся моим пунктом.

Тестов: 4.

### O-18 — BOM ломает первую строку (`S`)

`strip_bom` вызывается и в `load_file` (до `microcap_deck`, иначе `[Main]` не
узнаётся), и в `load_text_into` (покрывает `load_text` с текстом из памяти).

Тестов: 1.

### O-19 — `to_netlist` печатает `f64` без экспоненты (`S`)

`unit::format_value` — общий помощник (его же зовёт `Expr::try_to_spice`, чтобы
`V(out)` в B-источнике печаталась так же). Порог: позиционная форма короче 24
символов — оставляем как есть, иначе `{:e}`, который в Rust тоже round-trip
точен. Ни одна существующая проверка не поменялась.

```
ДО:   317 / 308 / 323 символа (V1 / R1 / D1)
ПОСЛЕ: 21 / 12 / 40
      V1 a 0 DC 1e-300 AC 0
      R1 a 0 1e300
      D1 a 0 D1_model
      .model D1_model D (IS=1e-300 VT=0.02585)
обычные числа не поменялись: 1000, 0.000001, 5, -2.5
```

Тестов: 2 (`an_extreme_value_is_written_short` в `unit.rs` — на саму функцию).

### O-20 — `to_netlist` не идемпотентен на первом проходе (`S`)

Карточки `.model` копятся и печатаются после всех компонентов, перед `.end`.

```
ДО:   … / RQ1_RC c __int_q1c 20 / .model Q1_model NPN (…)   (проход 1)
      … / .model Q1_model NPN (…) / RQ1_RC c __int_q1c 20   (проход 2)  → t1 != t2
ПОСЛЕ: t1 == t2 == t3
```

Тестов: 1.

### O-21 — имя карточки диода теряется при `to_netlist` (`M`)

`Component::Diode` не хранит имя карточки, поэтому карточка строится из
параметров, а диоды группируются по `(is.to_bits(), vt.to_bits())` — равные
параметры получают **одну** карточку, что и есть исходная дека.

```
ДО:   D1 a mid IS=0.0000000025 VT=0.03102
      D2 mid 0 IS=0.0000000025 VT=0.03102      (ни одной .model)
ПОСЛЕ: D1 a mid D1_model
      D2 mid 0 D1_model
      .model D1_model D (IS=0.0000000025 VT=0.03102)
      перечитывание → те же (IS, VT) у обоих, 0 диагностик
```

Тестов: 1.

### O-22 — `min`/`max` принимают ровно 2 аргумента (`S`)

`function_arity` теперь возвращает `(min, max)`, `max == None` — «сколько угодно».
Одна функция проверки арности (`check_arity`) на все три места: парсер,
вычислитель, сериализатор — сообщение одно.

```
min(1,2,3) = 1, max(1,2,3,4) = 4, min(2,3) = 2 (прежнее поведение)
min(1) → "min() takes at least 2 argument(s), got 1"
рендер: min(V(in),2,3,4) → parse → то же дерево
```

Тестов: 2 (+ юнит-тест `min_and_max_take_any_arity` на 14 случаях).

### O-23 — нет логических операторов (`S`)

`!`, `!=`, `<>`, `&&`, `||`. **Без новых вариантов `Expr`**: новый вариант
заставил бы править `solver.rs`, `measure.rs`, `kicad.rs` и `project.rs` (вне
зоны), а вне нашей зоны правок быть не может. Вместо этого операторы собраны из
существующего узла сравнения:

| пишут | дерево | рендер |
|---|---|---|
| `!x` | `Cmp(4, x, 0)` | `(x==0)` |
| `a != b`, `a <> b` | `Cmp(5, a, b)` | `(a!=b)` |
| `a && b` | `Mul(Cmp(5,a,0), Cmp(5,b,0))` | `((a!=0)*(b!=0))` |
| `a \|\| b` | `Call("max", [Cmp(5,a,0), Cmp(5,b,0)])` | `max((a!=0),(b!=0))` |

Приоритеты как в C/SPICE: `!` выше сравнения, `&&` ниже сравнения, `||` ниже `&&`.
`Cmp` получил код **5** (`!=`); «невалидный оператор» в юнит-тесте переехал на 6.
Одиночные `&`/`|` — не «unexpected character», а сообщение с названием оператора.

```
!0=1  !1=0  !(-1)=0  !0.0=1  1!=2 →1  1!=1 →0  1<>2 →1
1<2 && 2<3 →1   1>2 && 2<3 →0   1>2 || 2>1 →1   1>2 || 3<2 →0
!1 && !0 →0   !0 && !0 →1   !(1>2) →1   !(1<2) →0   3 && 4 →1   0 || 0 →0
1 & 2 → "'&' is not an operator here; logical and is '&&'"
1 | 2 → "'|' is not an operator here; logical or is '||'"
каждый перерендеренный вид переparse'ится в то же дерево
```

Тестов: 2 (+ юнит-тест `logical_operators_follow_spice` на 17 случаях).

### O-24 — 34 функции SPICE (`M`)

Реализованы **26** чисто-математических (ngspice-семантика): `db sgn pow pwr pwrs
limit u u2 uramp buf inv int nint floor ceil fabs fmod ternary tan atan atan2 asin
acos sinh cosh` (плюс ранее бывшие `abs sqrt exp ln log sin cos tanh min max if`).
Остаются **8**, и они по определению не считаются деревом выражений: `time`,
`temper`, `ddt`, `sdt`, `table`, `gauss`, `agauss`, `unif` — им нужны время
решателя, его состояние или источник случайности. Они **по-прежнему дают
`unknown function '<name>'`**, и это теперь зафиксировано тестом с указанием
причины.

Тонкости: `db(x) = 20·log10(|x|)` (ngspice берёт модуль, отрицательный вход — не
ошибка домена; ошибка только на `db(0)`), `pwr = |x|^y`, `pwrs = sign(x)·|x|^y`,
`u(x)` — ступенька на нуле, `u2(x)` — насыщение на 1, `buf`/`inv` — порог 0.5,
`int` — усечение к нулю, `nint` — округление с половиной от нуля, `fmod` — ошибка на
нулевом делителе, `asin`/`acos` — домен `[-1,1]`.

Тестов: 3 (таблица на 32 значения + дек-путь + «8 оставшихся громкие»).

### O-25 — суффиксы `mil` и `%` (`S`)

`"MIL" => 25.4e-6`, `"%" => 1e-2` (SPICE читает процент как долю).

```
1mil = 2.54e-5   2MIL = 5.08e-5   10mil = 2.54e-4   -50% = -0.5
R1 a 0 10mil → ohms = 0.000254 (в деке)
```

Плюс рядом: `parse_value` на **ошибке** с любым из `+ * / ^ { }` говорит
«looks like an expression: SPICE arithmetic in a value slot is braced, as {2*3}»
вместо `unknown suffix: '*3'` / `invalid number: '1+1'`. Замена касается только
ошибки, поэтому `-4k7`, `1e-3`, `1e309`, `-1e309` сохраняют свои значения и свои
сообщения (`rejects_non_finite_values` зелёный).

Тестов: 3 (+ 2 юнит-теста в `unit.rs`).

### O-26 — NOTICE-директивы объявлены, но не выполняются (`S`, **вне строки WC-06**)

Само поведение уже было верным (13 директив в `NOTICE_DIRECTIVES`, каждая даёт
ровно один warning). Не было только теста «каждая — ровно один». Добавлен
(`every_notice_directive_says_exactly_once`, 15 директив, включая `option`/`options`
из волны B). Исполнение `.dc`/`.step`/`.four`/`.noise` — это `solver.rs`/`measure.rs`,
вне зоны.

### O-28 — 4-терминальный `Q` (`M`)

SPICE для карточки Level 1 соединяет substrate с коллектором — та же цепь, что
моделирует движок, поэтому модель ищется как «тот токен, который называет
объявленную карточку», а не по фиксированному индексу.

```
Q1 c b 0 QM      → Bjt (nc=c, nb=b, ne=0)
Q1 c b 0 sub QM  → ТОТ ЖЕ Bjt (nc=c, nb=b, ne=0): substrate не стал именем модели
Q1 c b 0 QM без карточки       → "references model 'QM', …"
Q1 c b 0 sub QM без карточки  → "references model 'QM', …"
```

Тестов: 2.

### O-29 — `{…}` в значении (`M`)

`expr::parse_numeric(src, params)` — скобки снимаются в **12** местах: `R`/`C`/`L`,
inline `D` (`IS`/`VT`/`N`), три карточки `.model`, inline-параметры `M`, gain `E`/`G`,
gain `F`/`H`, значение `V`/`I` и все пять видов волны; плюс выражение `B`.
Ссылка на сеть или ток источника внутри скобок **отвергается** (иначе `V(out)`
молча разрешилась бы в землю — «сеть из ничего»).

```
R1 a 0 {2*3}              → ohms = 6
.model DM D(IS={2.5n*2})  → IS = 5e-9
.param x={2*3}            → R1 a 0 {2*3} → 6
.param x=2*3              → parse error: '2*3' looks like an expression: … as {2*3}
R1 a 0 {V(b)}             → parse error: 'V(b)' reads the circuit (a net or a source
                            current); a braced value has to be a number
```

Тестов: 3 (+ юнит-тест `a_braced_number_is_evaluated_without_touching_the_circuit`).

### O-30 — `I1 a 0 DC` без значения (`S`)

Сдвиг проверки `toks.len() > 4` на `toks.get(4)` дало имя недостающему значению.
То же для `V1 a 0 DC` — раньше оба падали в `parse_value("DC")`.

```
I1 a 0 DC → "I needs a value after DC: 'I1 a 0 DC'"
V1 a 0 DC → "V needs a value after DC: 'V1 a 0 DC'"
```

Тестов: 1 (на оба).

### O-31 — `.ac` в SPICE-форме (`S`)

Загрузчик больше не принимает `.ac dec|oct|lin N f0 f1` молча. Он говорит, что
директива узнана, что **тип развёртки не применён**, и — чтобы «ignored» не было
пустым словом — что движок исполняет `.ac <f0> <f1> <N>` **логарифмически** от f0
до f1 (проверено: `main.rs:960`, `f0 * (f1/f0)^(k/(N-1))`, и help-строка
`main.rs:444` «AC sweep (log-spaced, N points)»). Свою форму `.ac 1 1k 10`
загрузчик по-прежнему принимает в тишине.

```
line 1: '.ac dec 10 1 1k …' is recognized but not implemented; ignored; the sweep type
  is not applied — the engine runs '.ac <f0> <f1> <N>', log-spaced from f0 to f1
.ac 1 1k 10 → 0 диагностик
```

Тестов: 2.

## T-04 / T-05 — тестовые пробелы `backlog-05`

### T-04 — затухание `theta` у синуса

Источник не менялся: `SourceWaveform::Sine::at` (`schematic.rs:157-158`) считает
`env = exp(-theta·dt)` — просто никто не задавал `theta ≠ 0`.
Тест `a_sine_source_damps_by_theta` строит `Component::VoltageSource` напрямую
(vo=1.5, va=2, f=250 Гц, td=0.1 с, theta=40 1/с) и сверяет 51 точку с
`vo + va·sin(w·dt)·e^(−theta·dt)` при допуске **1e-12**. Плюс два страховочных:
до `td` источник равен `vo`, и `theta = 0` — обычная синусоида; `a_damped_sine_
survives_a_deck_round_trip` проверяет, что `WAVE SINE 1.5 2 100 0.25 4k` вообще
доезжает до `SourceWaveform` (иначе замкнутая форма проверяла бы путь, недостижимый
из деки).

Мутанты — **оба убиты**:

| мутация | результат |
|---|---|
| `S03`: `if false && *theta != 0.0` | `a_sine_source_damps_by_theta ... FAILED` |
| `R18`: `env = 1.0` | `a_sine_source_damps_by_theta ... FAILED` |

Первый прогон самого теста был красным по другой причине: окно `t` начиналось
раньше `td`, где аналитика даёт `exp(+θ·|dt|) = inf`. Параметры подобраны так,
чтобы `va·env` оставалось на 7 порядков выше допуска на всём окне (env от 1 до
0.135) — иначе тест прощал бы любую огибающую.

### T-05 — `Expr::try_to_spice`, рендер `V(a,a) → "0"`

Тест `a_rendering_of_a_node_read_is_pinned` в `expr.rs`: `V(1,1) == "0"`,
`V(1,0) == "V(n1)"`, `V(1,2) == "V(n1,n2)"`, `V(0,1) == "V(n0,n1)"`, плюс
`compile("V(n1)") == Expr::V(1, 0)` на круг. Отдельно — что замыкание `node` **не
вызывается вовсе** для `V(a,a)` (через `Cell<bool>`), то есть «нулевая» ветка не
ищет имя сети.

Тест **зелёный и до правки** — мутанта `R22`/`S06` в дереве нет, это пробел
покрытия, а не регресс. Мутациями доказано, что тест её ловит:

| мутация | результат |
|---|---|
| `R22`/`S06`: `"0"` → `"MUT"` | `left: "MUT"  right: "0"` → FAILED |

## Где бэклог соврал (перепроверено measurement'ом, не по цитате)

1. **O-19: «длина строк 317 / 323 / 308» — порядок перепутан.** В файле строки
   идут `V1` / `R1` / `D1`, и замер даёт **317 / 308 / 323** (то есть 308 — это
   резистор, а не карточка). Числа те же, но список в бэклоге не в порядке строк.
2. **O-27 (`K`/`P`/…) назван в бэклоге дефектом, но его нет в строке WC-06.**
   Волна C его не берёт — остаётся открытым (см. §«Что осталось»).
3. **O-26: «тест на „каждая NOTICE-директива даёт ровно один warning“ уже есть по
   `.dc`».** Такого теста в дереве не было ни одного — `netlist.rs` проверял `.dc`
   точечно. Теперь есть на 15 директив.
4. **O-15: критерий приёмки неполон и в применении буквально ломает деку.**
   «Индекс 1 строки `.model` попадает в `protected`» без защиты слота модели в
   строке устройства превращает `D1 a 0 DM` в `D1 a 0 5` — дек перестаёт грузиться.
   Замеренная «до» деформация для MOSFET сильнее описанной: там не тихая подмена, а
   **отказ** (`M1 references model '5'`). Бэклог говорил про диод и «схема не
   меняется» — для диода так, для MOSFET нет.
5. **O-31: «загрузчик `.ac` принимает молча» — подтвердилось, но неполно.**
   Пропущено, что `--netlist-out` на такой деке тоже падает: `main.rs` разбирает
   `.ac` до записи, поэтому даже «дека на входе → дека на выходе» (O-08, волна B)
   на `.ac dec` недостижимо, пока CLI не умеет эту форму. Именно это и нужно от
   зоны CLI.
6. **O-21: критерий «пишет карточку один раз и ссылается на неё обоими диодами»
   невыполним буквально** — `Component::Diode` не хранит имя карточки, а
   `Component` публичный тип, и его изменение сломало бы чужие файлы. Сделано по
   смыслу критерия: карточка строится из параметров, группируется по ним, и обе
   ссылки на неё восстанавливаются при обратном чтении.
7. **O-20: аудит §3.6 называл это «не дефектом: схема та же» — с формулировкой
   «карточка `.model` и явные паразитные резисторы меняются местами» подтверждено
   замером** (`t1 != t2`, `t2 == t3`). Расхождение волны B: он счёл это «причиной
   единственной и понятной», мой замер показывает, что порядок — единственная
   причина, и она устраняется переносом карточек в конец.
8. **Строки в бэклоге протухли** (проверено: `subst_params` не на 1256-й, а на
   1407-й строке после волн A/B; `report_unused_tokens` не на 1910-й, а на
   2117-й). Искать надо по именам — `parse_source_options`, `expand_instance`,
   `to_netlist`, `parse_diode_models`.

Всё остальное из O-13…O-31 воспроизвелось **буквально**, включая формулировки
(`invalid number: ''`, `unknown suffix: '*3'`, `unknown suffix: 'MIL'`,
`references model '0'`, `references model '5'`, `unknown suffix: '*3'`), номера
строк в тексте ошибок и то, что `.ac dec` даёт 0 диагностик от загрузчика.

## Решения (для CHANGELOG; формулировки мои)

* **02:Q-01 (б) — дефолты `IS`/`VTO` оставляем, предупреждаем громко.**
  Формулировка: «диод `IS = 1e-12` (ngspice `1e-14`), BJT `IS = 1e-14` (ngspice
  `1e-16`), MOSFET `VTH = 0.7` (ngspice `0`) — это выбор движка, а не потеря
  параметра; он одинаков для всех карточек и зафиксирован в `Default`-структурах и
  `PROJECT_STATE`. Дек, полагающийся на дефолт `IS`, даст у нас ток, отличающийся от
  ngspice в 400 раз, и это **известное** расхождение».
  Реализация: **в этой волне не менялась** — пункт требует нового warning'а на
  каждом использовании дефолта, то есть на каждой карточке без явного `IS`/`VTH`,
  и это меняет вывод **всех** демо-дек с диодами/транзисторами (сейчас у них ноль
  warning'ов, и это зафиксировано волнами A и B как «контракт»). Такое изменение
  вывода — не мой выбор делать молча в пакете из 19 пунктов; это заслуживает отдельного
  тика с обновлением чисел в `demos/`, `README.md` и `PROJECT_STATE`. Формулировка
  выше готова; **нужна команда «делай»**.

* **02:Q-05 (а) — только сообщать; `POLY` остаётся в роадмапе.**
  Формулировка: «`POLY(n)` на `E`/`G` — **ошибка** (уже так: „POLY(...) is not
  implemented yet; use E VALUE={expr} or a B source“), на `F`/`H` — **warning с
  exit 0**: нелинейный источник тока остаётся линейным CCCS/CCVS, и это сказано
  явно („POLY/TABLE coefficients and temperature terms" + имя токена). Реализация
  `POLY` — не в этой волне, пункт 10 роадмапа». Ничего в этом разлиении не
  «улучшено» молча: `POLY` на `F`/`H` и до волны C давал warning, волна C его не
  меняла, только добавила остальные хвосты к тому же списку.

* **02:Q-08 (а) — голую форму `V` принять.**
  Формулировка: «`V1 n1 n2 <значение>` без `DC` принимается и равно `DC <значение>`,
  как в ngspice и как уже делал источник тока. Асимметрия `V`/`I` внутри одного
  фронтенда снята; `PROJECT_STATE:28` («не намеренно») больше не соответствует
  коду». Опасность из бэклога («нужен аккуратный порядок разбора») снята: ветка
  стоит **после** `AC`/`DC`/волны/`WAVE`, срабатывает только если токен реально
  читается как значение, и `V1 a 0 5volts` остаётся отказом.

* **Новое, не из бэклога: `&&`/`||`/`!` собраны из узла сравнения, а не из трёх
  новых вариантов `Expr`.** Формулировка: «`Expr` — публичный тип, и новый вариант
  заставил бы править `solver.rs`, `measure.rs`, `kicad.rs` и `project.rs`;
  логические операторы выражены через существующее сравнение (`!x` → `x == 0`,
  `a && b` → `(a!=0)*(b!=0)`, `a || b` → `max(a!=0, b!=0)`), поэтому ни один файл
  вне зоны фронтенда не тронут, а рендер остаётся SPICE-читаемым».

* **Новое: `.param`, названный как карточка `.model`, получает warning.** Не
  «исправление» (защита слотов — это исправление), а объявление бесполезного
  параметра, по образцу уже существующего `warn_param_name_shadowing_a_net`.

* **Новое: карточки `.model` в `to_netlist` печатаются после всех компонентов.**
  Побочный эффект для потребителя: диод теперь выводится как `D1 a 0 D1_model` +
  `.model D1_model D (…)` вместо `D1 a 0 IS=… VT=…`. Оба чтения поддерживаются,
  round-trip точный; это изменение видимого вывода `--netlist-out` для деков с
  диодами.

## Мутационная проверка

21 мутация по изменённым сайтам, **все убиты** (каждая — прогон с откатом,
`/tmp/runmut.sh`):

| # | мутация | кто убил |
|---|---|---|
| M1 | O-13: `B` снова требует 5 токенов | `a_compact_behavioural_source_loads` |
| M2 | O-14: убрать ветку голого значения | `a_voltage_source_takes_a_bare_value` |
| M3 | O-15: снять защиту `.model`/слота модели | 2 теста |
| M4 | O-16: смешанный хвост теряет мусор | `a_mixed_tail_names_both_classes` |
| M5 | O-17: не звать `report_duplicate_devices` | 2 теста |
| M6 | O-17b: не звать `report_duplicate_params` | `a_duplicate_parameter_is_reported` |
| M7 | O-18: `strip_bom` — no-op | `a_utf8_bom_does_not_break_the_first_line` |
| M8 | O-19: `format_value` всегда позиционная | `an_extreme_value_round_trips_through_a_short_line` |
| M9 | O-20: карточки не печатаются | `a_netlist_is_idempotent_after_one_pass` |
| M10 | O-21: карточка на каждый диод | `a_shared_diode_model_survives_a_round_trip` |
| M11 | O-22: `min`/`max` снова ровно 2 | `min_and_max_take_any_arity` |
| M12 | O-23: убрать `!` | `logical_operators_are_understood` |
| M13 | O-24: `db` снова неизвестна | `the_spice_functions_are_evaluated` |
| M14 | O-25: убрать `MIL` | `the_mil_suffix_is_spice_accurate` |
| M15 | O-25b: убрать `%` | `the_percent_suffix_is_spice_accurate` |
| M16 | O-28: модель `Q` всегда на индексе 4 | `a_four_terminal_bjt_loads` |
| M17 | O-29: `parse_value_slot` → `parse_value` | 2 теста |
| M18 | O-30: `toks[4]` без проверки | `a_current_source_without_a_value_says_so` |
| M19 | O-31: убрать NOTICE `.ac` | `an_spice_form_ac_directive_is_accepted_or_refused_by_the_loader` |
| M20 | O-15b: убрать warning о затенении карточки | `a_param_never_renames_a_model` |
| M21 | T-04/T-05: S03, R18, R22/S06 (три) | `a_sine_source_damps_by_theta`, `a_rendering_of_a_node_read_is_pinned` |

Две «дыры теста» найдены и закрыты по ходу: (а) первая версия `O-21`-мутации
оказалась **эквивалентной** (группировка осталась, менялось только имя карточки) —
заменена настоящей мутацией M10; (б) warning о затенении карточки сначала никем не
проверялся (M20 выжил) — добавлено утверждение в `a_param_never_renames_a_model`.

## Что требует чужих файлов

1. **`crates/schemkit-cli/src/main.rs:80-97` — `.ac` в SPICE-форме (O-31, вторая
   половина).** Загрузчик теперь предупреждает, но CLI всё ещё отвергает `.ac dec
   10 1 1k` с `exit 2` / `directive parse error: .ac: invalid number: ''`, и
   `--netlist-out` на такой деке тоже падает (разбор идёт до записи). Нужно либо
   принять форму (и тогда сказать, что развёртка всё равно log — то есть `.ac lin`
   станет ложью, и это надо назвать), либо отказать так же, как загрузчик, с
   exit 2. Обе зоны сейчас честны, но не одинаковы.
2. **`crates/schemkit-cli/src/main.rs:704-710` — `--netlist-out` должен писать
   деку** (пункт из отчёта волны B, всё ещё открыт: там
   `write_export(path, &to_netlist(&sch), "netlist")`, тогда как в core уже есть
   `netlist::to_deck`). Проверено пробой: с текущим CLI `--netlist-out` на
   `.ac dec` даёт `exit 2` и **файл не создаётся**.
3. **`docs` (зона 06).** Расходятся: `docs/PROJECT_STATE.md:28` («`V1 n1 n2 5` без
   `DC` — осознанное отличие»), `:31` (перечисление `SourceWaveform`),
   `STATUS.md:41-44` («напряжение-источник обязан писать `DC`/`AC`»), раздел §Roadmap
   (в бэклоге O-10 на него ссылался), `README.md`/`CHANGELOG.md`, таблица §6
   аудита 02 (G-01/G-02/G-03/G-09/G-10) и строки O-13…O-31 бэклога-02. Плюс числа:
   **425 → 473** в `-p schemkit-core` и **533** по воркспейсу, минимум в шести
   местах.
4. **`solver.rs` / `measure.rs` — не требуется.** Ни один новый узел `Expr` не
   появился, публичные сигнатуры `netlist.rs`/`expr.rs`/`unit.rs` не менялись
   (новые — только `unit::format_value`, `expr::parse_numeric` и
   `Loaded`-независимые приватные функции). Единственное, что было бы нужно, —
   `validate_senses` (`solver.rs:394`) по синхронной коллизии регистров, но это
   остаток волны A (`WA-06`), не мой пункт.
5. **Ничего не требуется** от `kicad.rs`, `pcb.rs`, `project.rs`, `results.rs`,
   `complex.rs`, `mna.rs`, `schemkit-plot`, `schemkit-ui`.

## Проверка, что чужие числа не поехали

* Шесть `demos/*.cir`: exit 0, **ноль warning'ов**, числа те же.
  `demos/hier_amp.cir --tran 1u 20u` → `V(out) = 5.500905 V`.
* Дека с двумя инстансами подсхемы, у которой внутри есть `.param`
  (`/tmp/wc-decks/two_inst_params.cir`): дубли имён **не** ловят ложно (проверка
  `.param` идёт до развёртки), только уже существующий warning волны B;
  `V(o1) = 2.0`, `V(o2) = 4.0`.
* `demos/rectifier.cir` (диодная карточка) — `V(out) = 0.000000 V`,
  `I(V1) = -5.039850e-29 A`, то же, что до.
* 425 базовых тестов (включая 8 `wave_a_netlist`, 18 `wave_b_netlist`, 20
  `wave_b_parity`, 12 `audit_gaps`, 30 `wave_c_kicad`) — все зелёные без правок.
* Все 12 волновых файлов core — зелёные.

## sha256 файлов на выходе

```
b537ff76f1589e64a1e1cf02142bddc8d5218f4ae1470ff5dbee45c03e475fd6  crates/schemkit-core/src/netlist.rs
769e600904bb7dbddadaa85a7854c8b873955603c5e301cccad2f3c422cbdd76  crates/schemkit-core/src/expr.rs
f10b3aaf8bb2c043aec9479bb221b9e483f89110b35ce3b045b73ba3efe13b3b  crates/schemkit-core/src/unit.rs
0ba9d230e04b404c7c75e160789736b53028d57cac0b73c23a0fbb8303dc48fa  crates/schemkit-core/src/schematic.rs  (не менялся)
5ea058961bd24d2748df62bce3b888bc43f90273446fcce1f83b94931594ecd3  crates/schemkit-core/tests/wave_c_netlist.rs
```

Копии «до» — `/tmp/wc-netlist-backup/{netlist,expr,unit,schematic}.rs`
(`23325467…`, `87ce36b1…`, `3233aad0…`, `0ba9d230…`), копии «после» (перед
мутационными прогонами) — `/tmp/wc-netlist-backup/after/`. Красные логи:
`/tmp/wc-netlist-backup/red-wave_c.txt`, `/tmp/wc-netlist-backup/red-lib.txt`.
Размер: `netlist.rs` 5064 → **5398** строк, `expr.rs` 931 → **1307**,
`unit.rs` 186 → **283**, `schematic.rs` 687 (без изменений),
`tests/wave_c_netlist.rs` — новый, **862** строки.

## Что осталось

* **02:O-27** (`S`/`W`/`J`/`T`/`U`/`P`/`K`) — **вне строки WC-06**, не начат.
  Критерий приёмки («реализованы `K` (net tie) и `P` как минимальные») требует
  либо слияния сетей в графе `Schematic` (идеальная КЗ, меняет `Schematic` и
  `solver.rs`), либо резистора — то есть чужие файлы. Оставлен открытым.
* **02:O-26 (исполнение)** — `.dc`/`.step`/`.four`/`.noise`/`.tf`/`.pz` объявлены
  и честно не выполняются; исполнение — `solver.rs`/`measure.rs`. Тестная часть
  закрыта.
* **02:O-02 (решение Q-02)** и **02:O-03 (уникальность instance-name)** — не мои
  пункты волны C. Побочно O-03 теперь хотя бы говорит (см. §O-17).
* **02:O-06** — поведение deck-wide сохранено (решение Q-03 «б» волны B), новых
  слов не добавлял.
* **02:O-07** (сеть, упомянутая только в выражении) — не в строке WC-06, требует
  списка подключённых узлов от солвера.
* **02:O-31, вторая половина** — CLI (см. §«Что требует чужих файлов»).
* **02:Q-01 (б)** — формулировка готова, реализация (warning на каждый дефолт `IS`/
  `VTH`) ждёт команды, потому что меняет warning-контракт всех демо-дек.
