# Волна A — решатель (`solver.rs`, `complex.rs`)

> Агент: зона `crates/schemkit-core/src/solver.rs` + `complex.rs`.
> Пункты: WA-09 (blocker), WA-03 (major, решение 01:D-02), WA-04 (blocker),
> WA-05 (blocker). План — `docs/PLAN-next-mission.md`, строки бэклога —
> `docs/plan/backlog-01-solver.md` (O-01/NEW-01, O-04/NEW-04, O-02/NEW-02,
> O-03/NEW-03, D-01, D-02) и `docs/plan/backlog-05-tests.md` (T-01).
>
> Базовая линия (до правок): `cargo test --workspace` → **320 тестов, 0
> провалов** (280 core `--lib` + 12 `audit_gaps` + 7 CLI + 5 Polivoks + 4 plot
> + 12 UI), `fmt` чисто, clippy `^error` = 0 (61 warning).
>
> Правки выполнялись с откатом: `cp solver.rs /tmp/solver.wa2.before.rs`,
> `cp complex.rs /tmp/complex.wa2.before.rs` — те же копии восстанавливались
> для доказательства «красным до».

---

## 1. WA-09 — паника `solve_dc` на цепочке инверторов → громкая ошибка

### Дека и числа «до»

Генератор цепочки (`n` каскадов, сигнал `i` → `i+1`, первые два вывода каждого
каскада — инверторы):

```
VDD vdd 0 DC 5
V0 g0 0 DC 0
MNI{i} o{i} g{i} 0 0 NMN          g{0} = g0, g{i} = o{i-1}
MPI{i} o{i} g{i} vdd vdd PMP
.model NMN NMOS(VTO=1 KP=200u LAMBDA=0 GAMMA=0.5)
.model PMP PMOS(VTO=-1 KP=50u LAMBDA=0 GAMMA=0.5)
```

Прогон `n = 1..=80` через `solve_dc` (debug **и** release, результат совпал):

| n | «до» |
|---|-------|
| 1…41 | `Ok`, чётность верная (5 В при нечётном, 0 В при чётном) |
| **42** | **PANIC** `min > max, or either was NaN. min = NaN, max = NaN` |
| 43 | `Ok`, 5.0000 В |
| **44** | **PANIC** (то же) |
| 45…80 | `Err("DC operating point matrix is singular: a node has no DC path to ground, or ideal voltage sources form a loop")` |

Итог прогона: `ok=42 err=36 panic=2`.

Причина: `mna::System::solve` на конечной, но неинвертируемой матрице возвращает
`Some(x)` с нефинитным `x` (это задокументировано в `mna.rs`), дальше
`solver.rs:1498-1499` клампилили `vbs`/`vds` относительно **старого** угаданного
значения, `f64::clamp` проверяет `min <= max` и паникует на NaN — то есть на
**втором** проходе Ньютона. Кламп затвора (`solver.rs:1531` до правки) сам по себе
безопасен (`-100.0, 100.0`), но он стоял на той же разошедшейся итерации.

### Что сделано

1. Внутри цикла Ньютона, сразу после `solve_with_fallback`, нефинитный ответ
   отвергается как ошибка, называющая сеть и номер итерации (`solver.rs:1576-1596`).
   Проверены все `clamp(min, max)` на пути DC: их ровно три (`m_vbs`, `m_vds`,
   `vgs`), все переведены на helper `limit_step` (`solver.rs:816-827`), который
   при нефинитном аргументе возвращает значение как есть, а не паникует.
   `min()`/`max()` на пути DC не паникуют по определению (`f64::max` игнорирует
   NaN) — их не трогал.
2. Предел длины цепочки сохранён (решение 01:D-01: сейчас — громкая ошибка,
   sparse LU по роадмапу 13), но теперь это всегда `Err`.

### Стало

| n | «после» |
|---|-------|
| 1…41 и 43 | `Ok`, чётность верная (последний каскад: 5.0 В при нечётном `n`, 0.0 В при чётном) |
| 42, 44 | `Err("DC operating point diverged: net 0 came out non-finite (NaN) on Newton iteration 1 of 100; the dense matrix cannot be inverted at this size (a longer circuit needs the sparse solver)")` |
| 45…80 | `Err(... matrix is singular ...)` |

Итог прогона: `ok=42 err=38 panic=0`. Слов «panic» в сообщениях нет.

### Тест

`crates/schemkit-core/tests/wave_a_solver.rs` →
`an_inverter_chain_of_any_length_never_panics`: перебирает `n = 1..=80`,
`solve_dc` обёрнут в `catch_unwind`; `Ok` → проверка чётности, `Err` →
непустое сообщение без слова `panic`, `Err(payload)` (паника) → падение теста
с номером `n`.

Красным до (на `/tmp/solver.wa2.before.rs`, тесты оставлены):

```
---- an_inverter_chain_of_any_length_never_panics stdout ----
thread '...' panicked at .../core/src/f64.rs:1546:9:
min > max, or either was NaN. min = NaN, max = NaN
thread '...' panicked at crates/schemkit-core/tests/wave_a_solver.rs:63:23:
n = 42: solve_dc panicked; a length limit must be an error
test result: FAILED. 0 passed; 3 failed; 0 failed ...
```

Зелёным после: `test an_inverter_chain_of_any_length_never_panics ... ok`.

---

## 2. WA-03 — AC GMIN-фолбэк изобретает напряжение

### Дека и числа «до»

`I1 out 0 DC 0 AC 1` (без компонентов): DC `Ok`, AC →

```
WA-03 AC V(out) = 1e12 V        (Vout = 1.000e+12 при exit 0)
```

### Эмпирическая проверка решения 01:D-02 (сначала измерить, потом выбирать)

Вариант (б) («оставить фолбэк и предъявить деку, где строгая AC-матрица
сингулярна, а gmin спасает») требует доказательства, что такой дек существует.
Инструментация и прогоны на дереве **до** правки:

1. **`eprintln!("AUDIT_AC_FALLBACK_REACHED")` в ветке фолбэка** + полный
   `cargo test --workspace`: маркер сработал **0 раз** при 320 тестах (плюс
   тесты соседних агентов волны). Фолбэк не выполняется ничем.
2. **Мутации значения GMIN в AC-фолбэке** (`-p schemkit-core --lib
   --test audit_gaps --test polivoks`, 297 тестов):
   | мутант | значение | результат |
   |---|---|---|
   | M30 | `GMIN → 1e-3` | **SURVIVED** (280 + 12 + 5 зелёные) |
   | R19 | `GMIN → 1e-9` | **SURVIVED** |
   | S04 | `GMIN → 0.0` | **SURVIVED** |
   Ни один тест не ограничивает это число — покрытия у фолбэка нет.
3. **Подозрение бэклога подтвердилось:** в AC конденсатор штампуется как `jωC`,
   поэтому «остров» по конденсаторам в AC не вырожден. Замер по классам
   (строгая матрица, без фолбэка):

   | дек | результат строгого AC |
   |---|---|
   | `V1 in 0 AC 1 / C1 in out / C2 out x` (старая дека gap3) | `Ok`, `V(out) = V(x) = 1.000000000` — ток нулевой, падения нет |
   | `I1 a 0 AC 1 / C1 a 0` | `Ok`, `|V| = 1.5915e5` (|Z| = 1/(ωC)) |
   | `V1 in 0 AC 1 / L1 in out` | `Ok`, `|V(out)| = 1.0` (индуктивность — не вырожденная ветвь) |
   | `V1 out 0 AC 1` (открытая клемма источника напряжения) | `Ok`, `V(out) = 1.0` (строка ветви сама фиксирует узел) |
   | `I1 out 0 AC 1` (открытая клемма источника тока) | **сингулярна**; единственный класс, который фолбэк «спасал» — и именно он давал `1e12 В` |
   | `V1 a 0 DC 1 AC 1 / R1 a b 1k / G1 c 0 a b 0` (нулевой коэффициент VCCS, тока нет) | сингулярна; фолбэк давал бы 0 В — то есть «защищённый» случай |

   Вывод: единственные сингулярные AC-матрицы — это узлы, куда не заходит
   **никакая** адмитансная связь. Для них gmin не решает задачу, а подставляет
   напряжение вместо решения (1e12 В) либо конвенциональные 0 В на
   неопределённом узле. Спасаемой деки не существует ⇒ выбран **вариант (а)**:
   фолбэк удалён.

### Что сделано

* `solver.rs:2751-2767`: фолбэк удалён целиком; `try_solve_complex` +
  диагностика по образцу DC-стороны. Новый вариант `SolveFailure::NoAcPathToGround`
  и AC-детектор « gmin-повтор выдумал бы ответ»
  (`ac_nodes_the_gmin_retry_would_invent`, `solver.rs:529-540`: диагональ
  ровно нулевая **и** в узел втекает ток).
* Текст решения записан в коде над местом удаления (`solver.rs:2752-2761`).
* Сообщения `SolveFailure` теперь параметризованы видом анализа (`kind`):
  тексты DC-ошибок не изменились ни на байт, AC говорит «no **AC** path to
  ground».

### Стало

```
I1 out 0 DC 0 AC 1  →  Err("AC analysis has no AC path to ground at net out, and a source
                          pushes AC current into it: nothing can carry that current, and adding
                          GMIN would invent a voltage instead of solving the circuit")
```

### Тесты (имя приведено в соответствие с проверяемым)

Старый тест назывался `ac_floating_cap_island_resolves_with_gmin` и утверждал
`r.is_ok()` на деке, где фолбэк **не выполняется** (подтверждено выше).
Вместо него в `solver.rs`:

* `a_series_capacitor_island_is_impedance_defined_in_ac` — та же дека, теперь
  проверяет честное свойство: строгий AC-решатель отвечает, все узлы конечны,
  `V(out) = V(x) = 1.000000000` (тупик, тока нет, падения нет; gmin прижал бы
  их к 0 В — это и есть выдуманный ответ);
* `an_open_ac_terminal_is_an_error_not_a_gmin_voltage` — дек из пункта
  приёмки `I1 out 0 DC 0 AC 1` обязан дать `Err`, называющий сеть и объясняющий
  про GMIN.

Красным до (тело нового теста временно вынесено в
`tests/wa2_wa03_before.rs`, решатель откатан):

```
---- an_open_ac_terminal_is_an_error_not_a_gmin_voltage stdout ----
an open AC terminal must be an error, got 1000000000000 V at node 1
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out
```

Зелёным после: оба теста `ok` в составе core `--lib` (281 тест).

**Замечание для владельца зоны тестов.** `tests/audit_gaps.rs::gap3_ac_gmin_fallback_is_reachable_and_finite`
названа по фолбэку, которого больше нет; обе её части (`I1 + C1 к земле` и
`V1 + C1 + C2`) — несингулярные деки, поэтому тест остаётся зелёным и после
удаления (проверено: `audit_gaps` 12/12). Имя и комментарий этого теста честно
поправить — это `backlog-05` T-01 (WC-02), файл не в моей зоне.

---

## 3. WA-04 — `solve_ac` принимает чужой `DcResult`

### Дека и числа «до»

```
дек A: V1 a 0 DC 0 AC 1 / R1 a b 1k / D1 b 0 DM / .model DM D(IS=1e-14)
дек C: тот же, но DC 4
```

| величина | «до» |
|---|---|
| `gd` при 0 В | `3.8684719535783364e-13` |
| `gd` при 4 В | `1.282122000941144e-1` (×3.3e11) |
| `solve_ac(C, 100 Гц, dc_A)` | **`0.999999996131528`** (вместо верных `0.007739207282838842`, ошибка ×129, `exit Ok`) |
| `solve_ac(A, 100 Гц, dc_C)` | **`0.007739207282838842`** (вместо верных `0.999999996131528`) |
| `solve_ac(A, 100 Гц, dc_A)` / `(C, dc_C)` | верные `0.999999996131528` / `0.007739207282838842` |

Защита проверяла только длины (`node_voltages`, `diode_conductance`, …), а у
двух дек они совпадают. В бэклоге/задании эти два смешения перечислены в
обратном порядке (там «схема A» — та, где неверный ответ `1.0000`); по
измерению `1.0000` получается именно на деке C с рабочей точкой дека A. Оба
смещения ошибочны в одно и то же отношение ×129, поэтому проверяются оба.

### Что сделано

`DcResult` получил два поля (`solver.rs:24-35`):

* `fingerprint: u64` — отпечаток схемы **и** её смещения: список сетей с
  именами, для каждого компонента имя, вид (`discriminant`), узлы
  (`all_nodes`) и `DC`-уровень источников. Считается `DefaultHasher`-ом из std
  (без новых зависимостей; доказать принадлежность, а не защититься от
  adversary). Функция `operating_point_fingerprint` (`solver.rs:373-401`).
* `solution: Vec<f64>` — полный вектор решения DC (напряжения узлов + все токи
  ветвей); он же понадобился для WA-05.

`solve_ac` (`solver.rs:2404-2413`) сверяет отпечаток **до** проверки длин и
возвращает `Err`, называющий причину и оба значения.

### Стало

```
solve_ac(A, 100, dc_C) → Err("AC analysis needs the operating point of this very schematic:
   the given DC result was computed for schematic/bias 0x935a5bec62741088,
   this schematic is 0xa12c39d3498e78da")
solve_ac(C, 100, dc_A) → Err(… 0xa12c39d3498e78da … 0x935a5bec62741088 …)
solve_ac(A, 100, dc_A) → Ok, 0.999999996131528   (своя точка принимается)
solve_ac(C, 100, dc_C) → Ok, 0.007739207282838842
```

### Тест

`crates/schemkit-core/tests/wave_a_solver.rs` →
`an_ac_run_with_a_foreign_operating_point_is_refused`: обе смешанные пары дают
`Err`, в тексте есть причина и **два разных** шестнадцатеричных отпечатка;
каждая дека со своей рабочей точкой даёт аналитический ответ делителя
`1e-3 / (1e-3 + gd)`.

Красным до:

```
---- an_ac_run_with_a_foreign_operating_point_is_refused stdout ----
a foreign operating point must be refused, not used: AcResult { node_voltages:
  [Cx { re: 0.0, im: 0.0 }, Cx { re: 1.0, im: 0.0 }, Cx { re: 0.007739207282838842, im: 0.0 }] }
test result: FAILED. 0 passed; 3 failed; 0 ignored; 0 measured; 0 filtered out
```

Зелёным после: `ok`.

---

## 4. WA-05 — `dc_full_vector` теряет токи `B`-ветвей

### Дека и числа «до»

```
V1 c 0 DC 1 AC 1
R1 c 0 1k
B1 m 0 V = 5*V(c)
R2 m 0 1k
B2 a 0 I = 100*I(B1)*I(B1) - 7.5*I(B1)
R3 a 0 1k
```

| величина | «до» | правильно |
|---|---|---|
| DC `Vm` | `5.0000` | 5.0 |
| DC `Va` | `-40.0000` | −40.0 |
| **AC `Va`** | **`-37.499500001910974`** | −42.5 |
| линейный контроль `B2 a 0 I = 0 - 1*I(B1)`, AC `Va` | `-5.0000` | −5.0 |

`branch_indices` выдаёт ветвь и для `Behavioral { is_voltage: true }`, и для
`Inductor`, а `dc_full_vector` восстанавливал ток только для
`VoltageSource`/`Vcvs`/`Ccvs`. Поэтому `I(B1)` в выражении читался как 0, и
градиент `100·I² − 7.5·I` брался в нуле: наклон `-7.5` вместо `-8.5` — отсюда
`-37.4995` вместо `-42.5`.

### Что сделано

Выбран первый (предпочтительный) вариант — **расширить** восстановление, а не
отвергать `I(B…)`: ток `B`-ветви принципиально доступен, он лежит в векторе
решения DC.

* `DcResult::solution` (см. WA-04) — полный вектор решения;
* новая `ac_operating_point` (`solver.rs:1384-1407`) отдаёт AC-штаму этот
  вектор и проверяет его длину (единый путь, второй не осталось);
* `dc_full_vector` оставлен для транзиента и **не** расширен: транзиент по
  существующему контракту (`rlc_transient_inductor` требует `5·e⁻¹`, что даёт
  только нулевой начальный ток индуктивности) стартует индуктивности из
  состояния покоя. Это не входило в приёмку WA-05 и меняло бы числа
  транзиента; семантика зафиксирована в докстринге функции.

### Стало

| величина | «после» |
|---|---|
| DC `Vm`, `Va` | `5.0000`, `-40.0000` (без изменений) |
| **AC `Va`** | **`-42.4995`** (наклон `-8.5` вместо `-7.5`) |
| линейный контроль, AC `Va` | `-5.0000` (без изменений) |

**Расхождение с числом в бэклоге, разбор.** Приведение `+42.5` в бэклоге и в
задании получается при `dI(B1) = +5 мА`, а здесь `dI(B1) = −5 мА`:
`I(B1) = −V(m)/R2 = −5 мА` (знак SPICE, он же закреплён тестом
`dc_voltage_divider`: источник 5 В на 2 кОц даёт `I = −2.5 мА`), значит
при 1 В AC `dI(B1) = −5 мА`. Наклон `200·(−5 мА) − 7.5 = −8.5`, малый сигнал
`−8.5 · (−5 мА) = +42.5 мА`, а положительный ток выражения B-источника уходит
**из** узла `a` (на DC тот же ток `+40 мА` даёт `Va = −40 В`, и это число
бэклог принимает) ⇒ `Va = −42.5 В`. Линейный контроль `-1*I(B1)` при этом
даёт ровно `-5.0000` — то есть знак тот же, что и до правки и что бэклог
называет верным. Проверка согласованности DC/AC идёт в тесте отдельной
строкой.

### Тест

`crates/schemkit-core/tests/wave_a_solver.rs` →
`an_ac_gradient_over_a_branch_current_uses_the_dc_branch_current`: DC `Vm=5.0`,
`Va=−40.0`, AC `Va = −42.5 ± 0.5`, плюс линейный контроль `−5.0 ± 1e-6`
(фиксирует знаковую конвенцию).

Красным до:

```
---- an_ac_gradient_over_a_branch_current_uses_the_dc_branch_current stdout ----
AC Va = -37.499500001910974, want -42.5
test result: FAILED. 0 passed; 3 failed; 0 ignored; 0 measured; 0 filtered out
```

Зелёным после: `ok`.

---

## Файлы и размер правки

| файл | что | размер |
|---|---|---|
| `crates/schemkit-core/src/solver.rs` | 4 пункта (WA-09, WA-03, WA-04, WA-05) | +185 / −39 строк (227/42 с `+`/`-` префиксами diff), 5903 → 6088 строк |
| `crates/schemkit-core/src/complex.rs` | `Cx::is_finite` → `pub` (нужен вызывающему в AC-диагностике) | +3 / −1 |
| `crates/schemkit-core/tests/wave_a_solver.rs` | новый, 3 теста приёмки (WA-09, WA-04, WA-05) | 185 строк |
| `crates/schemkit-core/src/solver.rs` (тесты) | переписан `ac_floating_cap_island_resolves_with_gmin` → `a_series_capacitor_island_is_impedance_defined_in_ac` + `an_open_ac_terminal_is_an_error_not_a_gmin_voltage` | +58 / −22 |

`fmt`: `rustfmt --edition 2024` только по своим файлам, `--check` чисто.
clippy по `-p schemkit-core --all-targets`: новых предупреждений нет
(все 41 в lib — до правки; строки, на которые указывают clippy в моём коде,
не входят в дифф). Публичные контракты CLI/JSON не менялись; зависимости не
добавлялись (только `std::hash`).

## Проверки

* `cargo test -p schemkit-core`: `--lib` **281/281**, `audit_gaps` 12/12,
  `polivoks` 5/5, `wave_a_solver` 3/3. Число выросло с 280 на 281: один тест
  удалён (лживое имя), два добавлены в `solver.rs`, плюс 3 в новом файле.
* `cargo test --workspace` (после того как соседние агенты закончили свои
  зоны): **355 тестов, 0 провалов** — 281 core `--lib`, 12 `audit_gaps`,
  5 Polivoks, 3 `wave_a_solver`, 28 в файлах соседних агентов
  (`wave_a_kicad` 7+1 ignored, `wave_a_netlist` 8, `wave_a_export` 6,
  `wave_a_pcb` 4, `wave_a_measure` 3), CLI 10, plot 4, UI 12, 0 doc-tests.
  Относительно базовой линии моя зона даёт +1 в `--lib` (280 → 281) и +3 в
  новом файле `wave_a_solver`. Все 90 тестов `solver::tests::*` и все тесты
  `complex::tests::*` зелёные.
* Промежуточные прогоны во время работы соседей были красными только по их
  зонам (`pcb::tests::*`, `kicad::tests::*`, `wave_a_kicad.rs`, 2 pcb-теста в
  `audit_gaps`) — на мои файлы это не влияло, они падали только когда правка
  была не мой: `sha256` моих трёх файлов не менялся с последней проверки.
* Регресс на реальных деках: CLI `--ac 10 1k 5 --tran 1u 200u` по всем
  `demos/*.cir` и `demos/rc_imported.kicad_sch` — вывод **побайтово идентичен**
  до/после (`diff -rq /tmp/wa2_cli/{before,after}` → пусто), все `exit=0`.
* Предел цепочки (решение 01:D-01) остался в силе и стал ошибкой; sparse LU —
  роадмап 13, не в этой волне.

## sha256 (конец волны, правило 7)

```
ad9a2b631d6c1db0a8008db9069f89c5f64d84c6d2231237cedf76f80892d9a5  crates/schemkit-core/src/solver.rs
521e8c89e4da70daf89466b38427ad838950f2eeb2e9d91b991d08221011965e  crates/schemkit-core/src/complex.rs
87646735d94d5d9d2ac271d55a3a25b5c49d595dce84355afeb462a59daf824c  crates/schemkit-core/tests/wave_a_solver.rs
```