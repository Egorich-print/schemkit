# Аудит netlist + expressions + measurements

> **Historical snapshot (2026-09-24).** Findings below were valid for the code of that day and have since been fixed; see the `-fixes` reports, `CHANGELOG.md` 2026-09-25 and `fix-verification.md`. Test counts and BLOCKED verdicts in this file describe the pre-fix state.

> **Harness removed 2026-09-25.** During the repository cleanup the external
> harness `audit-expr` was deleted along with the other scratch harnesses. The findings
> below stand — the numbers, reproductions and verdicts are in this report — but
> the exact throwaway harness is no longer available to re-run. See
> `cleanup-2026-09-25.md`.
Дата проверки: 2026-09-24. Ревизия: рабочее дерево `/Volumes/Netac_SSD/ai-workstation/Projects/schemkit` без изменения исходного кода. Harness: `/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/audit-expr`.

## 1 Verdict

**Не рекомендую объявлять подсистему готовой для agent-facing измерений.** Для конечных, корректно сформированных данных ядро в целом считает ожидаемые значения: приоритеты выражений, простые `.meas`, нормализация Hann PSD, сходимость белого/розового сигналов и dB/octave AC SLOPE подтверждены. Но на границах есть несколько тихо неверных результатов, которые опаснее явной ошибки: uppercase `.global` меняет схему, неизвестные model cards превращаются в NPN/default, нечисловые значения доходят до JSON как `null`, а пустые/NaN измерения получают `ok=true`.

Основные блокеры для merge/публикации JSON-контракта:

1. silent split глобальной сети из-за несовпадения регистра (`VDD` → `vdd`);
2. silent fallback модели для 28 проверенных типов и отсутствие диагностики;
3. accepted `1e309` → невалидные `NaN/inf`, которые CLI/UI сериализуют как обычные значения или `null`;
4. измерения принимают пустые/NaN данные и пересечение до `TD` как успешные;
5. AC SLOPE и PSD-предупреждения могут выдавать правдоподобный, но неверный slope.

Границы include и expansion выглядят лучше: 64 уровня проходят, 65 дают явную ошибку; 18 malformed netlist cases не вызвали panic. Это не отменяет отсутствие лимита глубины рекурсивного expression parser: 5000 вложенных скобок завершили процесс stack overflow.

## 2 Findings

| Severity | Файл:строка | Проблема | Влияние | Доказательство | Минимальный фикс | Effort |
|---|---|---|---|---|---|---|
| **Blocker** | `netlist.rs:678-701, 703-729, 896-903` | `expression_nets()` и `.global` приводят имя к lowercase, но top-level `Schematic::net_index` остаётся case-sensitive. `V(VDD)` внутри subckt превращается в `V(vdd)`, а исходный `VDD` остаётся отдельной сетью. | Глобальная шина фактически разрывается; результат DC расходится без ошибки. | `cd /Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/audit-expr && cargo run --quiet -- global` → `solve=Ok(-0.0) nets=["0", "VDD", "vdd", "a"] flat=... R1__X1 vdd a 1k ... B1__X1 ... V(vdd)`. Ожидаемая шина дала бы `a=1.0`. | Хранить canonical spelling глобального имени и использовать один case-insensitive lookup map также в `expression_nets`/`rewrite_refs`; добавить uppercase regression. | S |
| **Blocker** | `unit.rs:23-41`; `netlist.rs:49-77, 1246-1413`; `results.rs:39-45, 77-96, 155-178`; `cli/main.rs:781-810`; `ui/lib.rs:379-407, 445-465` | `f64` parse допускает overflow (`1e309 → inf`), а отчёты не проверяют finite. JSON сериализует nonfinite как `null`, CSV пишет `NaN/inf`; UI затем может отобразить это как обычное значение. | Агент не может отличить «нет данных/ошибка» от `null`, `0` или `-240 dB`; CSV теряет строгий числовой контракт. | `cargo run --quiet -p schemkit-cli -- .../schemkit-audit-nonfinite.cir --json ... --csv ... --headless` → `EXIT=0`, JSON `"0": null, "a": null`, CSV `0,NaN` и `a,inf`. Harness: `REPORT JSON nonfinite => {"inf":null,"nan":null}`. | Reject nonfinite на входе и после solve; в JSON использовать явный status/error или конечное значение, а не `null`; CSV/UI проверять finite. | M |
| **Major** | `netlist.rs:49-77, 1105-1122, 1155-1167, 1200-1227` | `parse_models` считает любой type без `PNP` NPN; compact `NPN(IS=...)` не разбирает `IS`, потому что он слит с token типа; D/M cards вообще не используют model lookup; неизвестная Q model заменяется default. | Vendor/справочная карточка может тихо изменить transistor или быть проигнорирована. | `cargo run --quiet -- models`: `MODEL NPN/compact => ...is=1e-14...`, `MODEL NPN/spaced => ...is=2e-9...`; `MODEL D/spaced => npn=true... diagnostics=0`; те же `npn=true` для `NMOS`, `JFET` и остальных проверенных типов. `cargo run --quiet -- netlist-cards` → `Q1 ... MISSING => Ok(1)`, `D ... .model DMOD D(...) => Ok(1)`. | Сделать typed model parser: принимать только явно поддержанный type, диагностировать остальные, разбирать type и список параметров раздельно; неизвестную Q model считать ошибкой, D/M usage — явной неподдержкой. | M |
| **Major** | `netlist.rs:30-45, 566-599, 1144-1145` | `.param` поддерживает только numeric substitution. Выражения не вычисляются; в B source substitution зависит от whitespace, так как `gm*V(a)` — один token. | Обычные `.param r=2*3` и `.param gm=...` либо отвергаются, либо случайно работают только в зависимости от пробелов; параметрические subckt-схемы не имеют expression graph. | `cargo run --quiet -- params` → numeric R: `OK`; expression R: `ERR unknown suffix: '*3'`; no-space B: `ERR ... unknown name 'gm'`; spaced B: `OK ... I = 2*3 * V(a)`; subckt expression: `ERR unknown suffix: '*3'`. | Либо ввести dependency-aware numeric expression resolver с типизированными scope, либо явно отвергать expression params; для B использовать token-aware substitution, а не замену целого token. | M |
| **Major** | `measure.rs:252-274` | `TD` фильтрует только интервал по правой точке, но не проверяет вычисленное время пересечения. Строгие знаки также теряют пересечение, начинающееся ровно на sample boundary. | Задержки и rise/fall time могут быть меньше заданного `TD` или отсутствовать при точной границе. | `cargo run --quiet -- measures` → `TD interpolation ... TD=0.9 => value: 0.5`; `exact initial crossing ... RISE => value: 0.0, ok: false`. | Сначала интерполировать `tc`, затем отбрасывать `tc < td`; явно обработать `y0 == level` и `y1 == level` с epsilon/направлением. | S |
| **Major** | `measure.rs:325-377` | Статистика не проверяет наличие данных, finite и совпадение размеров; `stat_of` возвращает `0.0, ok=true` на пустом массиве, `f64::max/min` скрывают NaN, а суммы могут переполняться. | Невалидное измерение выглядит успешным; `MAX/MIN` могут выбрать второй sample, а `AVG/RMS` вернуть NaN/inf. | `cargo run --quiet -- measures` → `empty stats ... value: 0.0, ok: true`; `NaN stats` → `MAX=1.0`, `MIN=1.0`, `AVG=NaN`, `RMS=NaN`, все `ok=true`. | Валидировать nonempty/finite/aligned inputs; для отсутствия данных возвращать `ok=false` или error; использовать устойчивое суммирование и явную политику NaN. | M |
| **Major** | `measure.rs:104-128, 138-248`; `cli/main.rs:591-607` | `FROM/TO` не входят в модель и silently игнорируются; лишние аргументы сигнала не отвергаются; mixed-case `Vdb/vM` не принимается, хотя модуль заявляет case-insensitive syntax. `.meas dc` принимается parser, но CLI не запускает DC measurement. | Пользователь получает другую временную/дифференциальную величину вместо запрошенной; часть agent-команд неожиданно не выполняется. | `cargo run --quiet -- measures` → `PP ... FROM=0 TO=1 => value: 2.0`; `V(out,in,extra)` успешно парсится; `Vdb(out)` → `unsupported signal`. `cargo run --quiet -p schemkit-cli -- .../schemkit-audit-dc-meas.cir --meas-json ... --headless` → `measurements: []`, exit 0. | Сделать строгий grammar parser с reject неизвестных tokens; реализовать/явно отвергать DC; нормализовать signal function case до matching. | S/M |
| **Major** | `measure.rs:299-315` | AC SLOPE выбирает nearest sample, но делит разницу dB на `log2(to/from)` запрошенных частот, а не на фактические частоты выбранных samples. | На разрежённом или не совпадающем sweep получается неверный dB/octave без `ok=false`. | `cargo run --quiet -- ac`: для 3 kHz…30 kHz на grid 1…64 kHz → `-4.934146`; для идеального `1/f` на точных 4/32 kHz → `-6.0205999` (и это правильный dB/oct); при `FROM=0` и `to<from` → `ok=false`. | Требовать exact endpoints или интерполировать dB по log-frequency; делить на `log2(f2/f1)` выбранных/интерполированных точек; проверять finite sorted frequencies. | S |
| **Major** | `measure.rs:394-428, 501-550`; `cli/main.rs:625-670` | PSD предполагает uniform `t`, но проверяет только знак среднего `dt`; пустые/невалидные bands дают нулевой slope; warning logic ловит floor/узкий band, но не ловит низкий R² и чистую tone line. | Неравномерная запись даёт спектр с неверной шкалой; одиночный тон может быть назван «between white and pink». | `cargo run --quiet -- psd` → nonuniform `bins=3, df=0.5` без warning; invalid band → `(0.0, 0.0, 0)`. На CLI 500 Hz tone, band 100…1000 Hz → `slope = 45.74 dB/decade (R^2 = 0.238) -> between white and pink`; band 2000…5000 Hz правильно печатает `NO SIGNAL in this band`. | Проверять finite и постоянный timestep; возвращать invalid status; warning/character должен учитывать R², occupancy и наличие тональных пиков, а не только уровень и число bins. | M |
| **Major** | `expr.rs:78-99, 165-186`; `measure.rs:296-307, 331-333`; `results.rs:39-45, 66-96, 155-178` | Публичные `Expr::Call`, `MeasSpec/Signal` и report structs допускают malformed values, но eval/report делают прямые индексы. В `measure.rs` есть production `partial_cmp(...).unwrap()`. | Внешний Rust caller может получить panic вместо `Result`; stack/host process падает. Parser-created calls валидны, но public API не total. | `cargo run --quiet -- expr-panics` → `abs/no-args => panic`, `min/one-arg => panic`, `Cmp(5)/to_spice => panic`; `measure-panics` → invalid node и short row `panic`; `reports` → short DC/transient/AC `panic`. `rg` count: 15 `a[0..2]` accesses в expr, 1 production unwrap в measure. | Валидировать AST/индексы при построении, возвращать `Result` из eval/serialization, заменить indexing на checked access; минимум — defensive guards. | M |
| **Major** | `netlist.rs:286-307, 351-383` | `resolve_include` принимает absolute paths и `..` без каталога-ограничения. | Недоверенный deck может прочитать произвольный локальный файл и включить его содержимое в flatten/diagnostics. | `cargo run --quiet -- netlist-misc` → `INCLUDE traversal => Ok(1)` для `.include ../secret.cir`. | Разрешать include только под deck directory/явными search roots; отвергать выход за корень и absolute paths по политике. | S/M |
| **Major** | `expr.rs:355-434` | Рекурсивный descent parser не имеет depth/token budget. | Очень глубокое выражение из netlist вызывает abort stack overflow, не диагностическую ошибку. | `cargo run --quiet -- expr-depth 1000` → `parsed`; `cargo run --quiet -- expr-depth 5000` → `thread 'main' has overflowed its stack`, fatal runtime error. | Ввести счётчик глубины/лимит токенов до рекурсивного входа и вернуть `Err`. | S |
| **Minor** | `expr.rs:81-95` | `sqrt`, `ln`, `log`, `exp` не сообщают domain/overflow: отрицательный sqrt становится 0, log domain — конечным `-300/-690.7755`, `exp(1000)` ограничивается до `exp(200)`. | Behavioural source получает правдоподобное, но не заявленное значение; ошибка_domain невидима. | `cargo run --quiet -- expr` → `sqrt(-1)=0.0`, `ln(0)=-690.7755279`, `log(-1)=-300.0`, `exp(1000)=7.225973768e86`. | Выбрать и документировать политику ( propagating NaN/error или explicit clamp diagnostic); не смешивать clamp с обычным результатом. | S |
| **Minor** | `expr.rs:300-305`; `measure.rs:104-128` | Имена спецсимволов и часть constants/logic не поддержаны: `V(out-net)`, `V(out+)`, `V(a.b)`; `e`, `time`, `temperature`, `!=`, `&`, `|` дают parse error. | Это не silent corruption, но функциональность уже, чем заявленная SPICE-like grammar, и ошибки не показывают supported surface. | `cargo run --quiet -- expr` → соответствующие `ERR`; round-trip поддержанных форм проходит. | Либо добавить token grammar/константы, либо зафиксировать минимальный dialect в справке и диагностировать его единообразно. | M |
| **Minor** | `complex.rs:31-34`; `results.rs:118-137, 166-175` | `Cx::mag` вычисляет `sqrt(re²+im²)`; при больших finite re/im промежуточное переполнение даёт inf. | AC magnitude/dB и CSV/UI могут показать inf вместо конечной нормы. | `cargo run --quiet -- psd` → `PSD complex magnitude => inf` для `Cx(1e308, 1e308)`, хотя magnitude конечна. | Использовать масштабированный `hypot` (`re.hypot(im)`). | S |
| **Minor** | `results.rs:38-45, 77-96, 155-178`; `ui/App.svelte:340-362` | CSV не экранирует names, core и UI используют разные headers/semantics (`net` против `node`, разные phase headers), а UI не использует `results.rs` measurement/PSD model. | Одни и те же данные нельзя автоматически сравнивать между CLI и UI; запятые/кавычки ломают CSV. | `cargo run --quiet -- reports` → `net,voltage_V | ... | a,b,1 | n 1,NaN | ...`; source UI строит собственный CSV. | Вынести общий finite-aware CSV writer/схему и использовать escaping либо запретить небезопасные names; унифицировать headers и measurement status. | S/M |

### Дополнительные наблюдения без отдельного finding

- `I(Vx)` через standalone `Expr::eval` с `Ctx::branch` без значения возвращает `0.0`; netlist/solver path даёт полезную ошибку: `B1 reads I(Missing) which is not a voltage source` (`cargo run --quiet -- netlist-cards`).
- В production `measure.rs` найден один unwrap на строке 307; остальные найденные unwrap — внутри inline tests. `unsafe` в проверенных пяти исходниках не найден.
- 15 прямых `a[0..2]` обращений в `expr.rs` действительно присутствуют в текущей версии, а не 13; parser сам проверяет arity, но публичный `Expr` — нет.

## 3 Таблицы семантики

### expr

Команда таблицы: `cd /Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/audit-expr && cargo run --quiet -- expr`.

| Вход | Фактический вывод | Смысл/риск |
|---|---|---|
| `2+3*4` | `14.0` | Приоритет `*` выше `+` корректен. |
| `-2^2` | `-4.0` | Унарный минус ниже степени, ожидаемо для этого grammar. |
| `2^-2` | `0.25` | Отрицательный показатель степени работает. |
| `1<2`, `2<=2`, `3>4`, `3>=3` | `1.0`, `1.0`, `0.0`, `1.0` | Базовые сравнения корректны. |
| `1==1.0000000000005` | `1.0` | Epsilon comparison `1e-12`; policy неявна. |
| `1<2<3` | `1.0`, AST `((1<2)<3)` | Chaining принят как вложенная comparison, не rejected; это не обычная non-associative comparison semantics. |
| `1!=2` | `ERR unexpected character '!'` | `!=` не поддержан. |
| `1&2`, `1\|2` | `ERR unexpected character '&'/'|'` | Boolean operators не поддержаны. |
| `if(0,7,8)` | `8.0` | Нулевая condition выбирает else. |
| `if(0.2,7,8)` | `7.0` | Ненулевая condition выбирает then. |
| `if(0/0,7,8)` | `7.0` | NaN трактуется как true (`NaN != 0`). |
| `1/0`, `0/0` | `inf`, `NaN` | Деление на ноль не диагностируется. |
| `1e308*10`, `1e308+1e308`, `2^1024` | `inf`, `inf`, `inf` | Overflow не диагностируется. |
| `sqrt(-1)` | `0.0` | Negative domain clamp. |
| `sqrt(4)` | `2.0` | Finite positive case корректен. |
| `ln(0)` | `-690.7755278982137` | Clamp на `1e-300`, не `-inf`. |
| `ln(1)` | `0.0` | Finite case корректен. |
| `log(-1)` | `-300.0` | Clamp на `1e-300`. |
| `log(10)` | `1.0` | Base-10 case корректен. |
| `exp(1000)` | `7.225973768125749e86` | Фактически clamps input до 200. |
| `exp(1)` | `2.718281828459045` | Finite case корректен. |
| `abs(-3)` | `3.0` | Корректен. |
| `sin(0)`, `sin(1)` | `0.0`, `0.8414709848078965` | Корректны. |
| `cos(0)`, `cos(1)` | `1.0`, `0.5403023058681398` | Корректны. |
| `tanh(0)`, `tanh(1)` | `0.0`, `0.7615941559557649` | Корректны. |
| `min(2,3)`, `max(2,3)` | `2.0`, `3.0` | Finite cases корректны. |
| `min(0/0,2)`, `max(0/0,2)` | `2.0`, `2.0` | Rust `f64::min/max` скрывают NaN. |
| `(1/0)==(1/0)` | `0.0` | `inf == inf` не распознаётся из-за `inf-inf`. |
| `pi` | `3.141592653589793` | Поддержан. |
| `e`, `time`, `temperature` | `ERR unknown name` | Не поддержаны. |
| `I(Missing)` standalone | `0.0` | Standalone context API silently substitutes zero; solver path отдельно отвергает. |
| `V(n1)`, `V(a,b)`, `V(out_1)` | `2.0`, `-3.0`, `2.0` | Цифры/underscore работают. |
| `V(out-net)`, `V(out+)`, `V(a.b)` | `ERR` | Спецсимволы не поддержаны. |
| `1k5`, `1e3`, `2n2`, `4.7k`, `.5`, `1meg` | `1500.0`, `1000.0`, `2.2000000000000003e-9`, `4700.0`, `0.5`, `1000000.0` | Инфиксы и engineering suffixes работают; `2n2` имеет обычную f64 погрешность. |
| `1e309` | `inf` | Numeric overflow не отвергается. |

Round-trip команда: `cargo run --quiet -- expr-roundtrip`. Для `1k5+2n2`, `pi`, `V(n1)`, `V(n1,n2)`, `I(Vsrc)`, `if(...)`, `-2^2+...`, `1<2`, `1==1`, `max(...)` фактический вывод содержал `equal=true`; это корректно для поддержанных форм.

### measure

Команда: `cargo run --quiet -- measures`; AC-команда: `cargo run --quiet -- ac`.

| Форма/вход | Фактический результат | Проверка |
|---|---|---|
| monotonic `MAX/MIN/AVG/RMS/PP V(out)` для `0,1,2` | `2, 0, 1, 1.2909944487, 2` | Finite monotonic stats корректны. |
| empty `MAX` | `0.0, ok=true` | Неверно: нет данных, но успех. |
| `MAX/MIN` с одним NaN | `1.0 / 1.0, ok=true` | NaN скрыт. |
| `AVG/RMS` с одним NaN | `NaN, ok=true` | Невалидный результат помечен успешным. |
| `WHEN ... RISE`, level `0.5`, ramp `0→1` | `0.5, ok=true` | Линейная интерполяция корректна. |
| `WHEN ... TD=0.9`, crossing `0.5` | `0.5, ok=true` | Ошибка: результат до TD. |
| `WHEN ... RISE`, level `0`, signal starts at `0` | `0.0, ok=false` | Exact initial boundary пропущен. |
| `TRIG 0.1 RISE TARG 0.9 RISE` | `1.0, ok=true` | На простом rising ramp корректно. |
| no crossing | `0.0, ok=false` | Отсутствие crossing сообщается. |
| `FIND ... AT=1` | `ERR unknown measurement 'FIND'` | Не поддержан. |
| `PP ... FROM=0 TO=1` | `2.0` | FROM/TO silently игнорируются. |
| `MAX V(out,in,extra)` | parse OK | Третий node silently игнорируется. |
| `Vdb(out)` | `ERR unsupported signal` | Mixed-case alias не принят. |
| `MAX VDB(out)` | parse OK | Uppercase alias принят. |
| AC ideal `1/f` 4 kHz→32 kHz | `-6.020599913279625 dB/oct` | Единица dB/oct соответствует справке. |
| AC nearest grid 3 kHz→30 kHz | `-4.934146147252218` | Неверный endpoint ratio. |
| AC `FROM=0` или `to<from` | `0.0, ok=false` | Граница диагностируется флагом. |
| `.meas dc` через CLI | `measurements: []`, exit `0` | Parser accepts, CLI не выполняет. |

### PSD

Команда: `cargo run --quiet -- psd`; CLI fixture: `cargo run --quiet -p schemkit-cli -- .../schemkit-audit-tone.cir --tran 1e-5 0.02 --psd out --psd-band 2000 5000 --meas-json ... --headless`.

| Signal/band | Фактический вывод | Интерпретация |
|---|---|---|
| 500 Hz Hann tone, `fs=10000`, `N=4096` | `bins=2047`, `df=2.44140625`, peak `500.48828125 Hz` | FFT peak корректен. |
| Тот же tone, интеграл PSD × df | `0.500000140301944` | Variance пробы `0.4999999999999994`; V²/Hz normalization сходится. |
| White pseudo-noise, slope 100…3000 Hz | `0.578384 dB/dec`, R² `0.18181` | В пределах белого шума. |
| Pink harmonic signal, slope 100…2000 Hz | `-10.323965 dB/dec`, R² `0.99254` | Pink classification сходится. |
| Tone band 2000…5000 Hz | `-62.03 dB/dec`, relative level `-118.8 dB`, character `no-signal-in-band` | Hann leakage warning работает для out-of-band. |
| Tone band 100…1000 Hz | `45.74 dB/dec`, R² `0.238`, character `between white and pink` | Ошибочно выглядит broadband slope; line/fit не проверяется. |
| Record `<4` samples | `bins=0`, slope `(0,0,0)`, CLI `band-too-narrow` | Warning есть, но JSON status не машинно-типизирован. |
| Nonuniform `t` | `bins=3`, `df=0.5` | Неравномерность не обнаружена. |
| Invalid band | `(0.0, 0.0, 0)` | Неверная полоса выглядит как нулевой результат. |

## 4 Проверено и корректно

- `cargo test --workspace`: 117 тестов прошли (104 core, 5 Polivoks, 2 plot, 6 UI).
- `cargo check --workspace`: passed.
- Арифметический порядок, unary minus/power и все заявленные finite-domain функции проверены таблицей expr.
- Engineering numbers и infix numbers работают также в карточках: harness `NUMBERS netlist => R1:R:1500 | C1:C:0.0000000022000000000000003 | L1:L:4700 | V1:V:dc=1000000`.
- `to_netlist` для конечной схемы со всеми поддержанными карточками дал `components=14/14 text_equal=true`; повторная сериализация идемпотентна.
- R/C/L/V/I/D/Q/B/E/G/F/H/M/X карточки разбираются в harness; отсутствующие обязательные значения дают errors, а не panic.
- `+`-continuation и inline `;` работают: `MISC semicolon/continuation => components=2 text=R1 a 0 1k | V1 a 0 DC 1`.
- Include/subckt expansion имеет границу: depth 64 → `Ok`, depth 65 → explicit error. Cycle detection также покрыт существующим passing test.
- Missing voltage source в B expression диагностируется solver path: `B1 reads I(Missing) which is not a voltage source`.
- 18 malformed netlist cases дали `panics=0`.
- PSD finite tone/white/pink paths показывают корректную V²/Hz normalization и ожидаемые наклоны; AC SLOPE на точных endpoints даёт `-6.0205999 dB/oct`, то есть dB/octave, а не dB/decade.
- В production `measure.rs` один unwrap находится в public invalid-frequency path; inline test unwrap не являются runtime API. Unsafe-кода в scoped files нет.

## 5 Пробелы в тестах

1. Expr: таблица domain/NaN/inf, overflow, `!=`, `&`, `|`, special node names, missing constants, depth 64/65 и public malformed AST.
2. Netlist: `.param` expressions с/без whitespace, numeric dependencies/cycles, compact model syntax, все model types из корпуса, missing model errors, D/M model diagnostics.
3. Hierarchy: uppercase `.global` + expression-only node, include path escape, exact depth boundary, nested X corner cases, recursive diagnostics.
4. Measurements: empty/NaN/inf samples, mismatched row lengths, `TD` interpolation, exact boundary crossings, `FROM/TO`, mixed-case signals, `.meas dc`, AC endpoint nearest sampling.
5. PSD: nonuniform timestamps, invalid/zero bands, pure-tone line, low R², sparse bins, DC/Nyquist edge, short record и JSON status для `null`.
6. Results/UI: CSV escaping, finite JSON contract, nonfinite solver output, core-vs-UI headers и deliberate malformed public report structs.
7. Численный fuzz: large finite values around `1e308`, cancellation in AVG, RMS overflow, Cx magnitude near `f64::MAX`, parser values `1e309`.
8. UI: currently нет `.meas`/PSD consumption; нужен явный контракт «CLI-only» или общий report layer, иначе UI и CLI расходятся по measurement semantics.

## 6 Команды

Все исходники проекта не редактировались. Внешний harness собирает path dependency на canonical `schemkit-core` и использует только std + уже присутствующие workspace-зависимости.

| Команда | Фактический результат |
|---|---|
| `cargo test --workspace` | `TEST_EXIT=0`; 104 + 5 + 2 + 6 passed; один existing warning. |
| `cargo check --workspace` | `CHECK_EXIT=0`. |
| `cargo fmt --all -- --check` | `FMT_EXIT=1`; 4193 строк formatter diff, существующий workspace не проходит check. |
| `cargo clippy --workspace --all-targets -- -D warnings` | `CLIPPY_EXIT=101`; 36 library errors и 43 test errors, включая pre-existing style/API warnings; исходники не форматировались. |
| `cd /Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/audit-expr && cargo run --quiet -- expr` | полная expr-таблица; `1e309 => inf`, special names/literals дают ERR. |
| `... cargo run --quiet -- expr-roundtrip` | все 10 поддержанных round-trip cases `equal=true`. |
| `... cargo run --quiet -- expr-panics` | malformed public calls и invalid Cmp op дают panic; parser-created calls не затронуты. |
| `... cargo run --quiet -- netlist-cards` | все 14 card prefixes распознаны; missing Q/D models дают `Ok` без diagnostics; missing sense даёт полезную ошибку. |
| `... cargo run --quiet -- models` | 28 representative types; compact/spaced model output показывает соответственно default `is=1e-14` и parsed `is=2e-9`; non-PNP types становятся NPN без diagnostics. |
| `... cargo run --quiet -- params` | numeric global param OK; expression/resistor и no-space B fail; spaced B проходит. |
| `... cargo run --quiet -- hierarchy` | include/subckt depth 64 OK; 65 explicit error. |
| `... cargo run --quiet -- global` | `VDD`/`vdd` split, `a=-0.0`. |
| `... cargo run --quiet -- roundtrip` | finite full deck `14/14`, `text_equal=true`; `NaN` resistor serializes as `NaN` и не reparses. |
| `... cargo run --quiet -- netlist-misc` | semicolon/continuation OK; numbers OK; `../secret.cir` include accepted; 18 malformed cases, 0 panic. |
| `... cargo run --quiet -- measures` | monotonic stats, empty/NaN, TD, boundary, TRIG/TARG, parser gaps. |
| `... cargo run --quiet -- ac` | exact ideal slope `-6.020599913279625`; nearest endpoint case `-4.934146147252218`; NaN frequency panic. |
| `... cargo run --quiet -- psd` | tone energy/variance, white `+0.578 dB/dec`, pink `-10.324 dB/dec`, nonuniform/invalid boundaries, Cx overflow. |
| `... cargo run --quiet -- reports` | nonfinite JSON `null`, finite JSON `1e+20/1e-20`, CSV unescaped names, public report panics. |
| `cargo run --quiet -p schemkit-cli -- .../schemkit-audit-tone.cir --tran 1e-5 0.02 --psd out --psd-band 2000 5000 --meas-json ... --headless` | exit 0; out-of-band PSD `NO SIGNAL in this band`, slope `-62.03 dB/dec`. |
| `cargo run --quiet -p schemkit-cli -- .../schemkit-audit-nonfinite.cir --json ... --csv ... --headless` | exit 0; JSON `null`, CSV `NaN/inf`. |
| `cargo run --quiet -p schemkit-cli -- .../schemkit-audit-dc-meas.cir --meas-json ... --headless` | exit 0; `measurements: []`. |
| `rg -o 'a\\[[012]\\]' crates/schemkit-core/src/expr.rs \| wc -l` | `15` indexed accesses. |
| `rg -n '\\.unwrap\\(\|\\.expect\\(' crates/schemkit-core/src/measure.rs` | 7 matches: 1 production at line 307, 6 inline-test matches. |
| `rg -n '\\bunsafe\\b' crates/schemkit-core/src/{expr,measure,results,complex,netlist}.rs` | no matches. |

**Итоговый вердикт:**finite-domain ядро пригодно как basis, но текущий verifier/commit gate не должен пропускать эти граничные случаи без явного nonfinite/status error. Топ-5 для исправления: uppercase global-case, model fallback, nonfinite→`null`, invalid/NaN measurement semantics, AC/PSD slope honesty.
