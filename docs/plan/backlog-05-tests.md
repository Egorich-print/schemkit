# Бэклог зоны тестов и проверяемости (источник: docs/audit/05-tests-coverage.md)

Зона: весь тестовый код дерева + мутационная проверяемость production-кода.
Снапшот, к которому относятся все числа ниже (полный sha256, первые 12 знаков —
как в отчёте 05 §0; команда: `sha256sum crates/schemkit-core/src/*.rs`):

| файл | sha256 (первые 12) | изменился с аудита? |
|---|---|---|
| `crates/schemkit-core/src/solver.rs` | `a58513604aad` | да (`a01b2762d960` → новый; правки пивота/диагностик + тесты) |
| `crates/schemkit-core/src/netlist.rs` | `7ab9d064f5d2` | да (`f1be3762cc57` → новый) |
| `crates/schemkit-core/src/kicad.rs` | `7e39a6a4cc7a` | нет, тот же |
| `crates/schemkit-core/src/measure.rs` | `05914aeea9f8` | нет, тот же |
| `crates/schemkit-core/src/pcb.rs` | `6ce2274d39a7` | нет, тот же |
| `crates/schemkit-core/src/results.rs` | `a070b752561d` | нет, тот же |
| `crates/schemkit-core/src/expr.rs` | `87ce36b161e2` | да (`89d900e67b8b` → новый) |
| `crates/schemkit-core/src/unit.rs` | `3233aad00749` | да (`8a784f1bbdee` → новый; новый тест суффиксов) |
| `crates/schemkit-core/src/mna.rs` | `6bb39c903aa8` | нет, тот же |
| `crates/schemkit-core/src/complex.rs` | `368a5ca61f6d` | нет, тот же |
| `crates/schemkit-core/src/project.rs` | `b7afe9a04900` | нет, тот же |
| `crates/schemkit-core/src/schematic.rs` | `87f3215ab8aa` | нет, тот же |
| `crates/schemkit-core/tests/audit_gaps.rs` | `511f479e8976` | новый файл (12 тестов отчёта, применены) |

**Время замера: 2026-09-29 16:48 MSK.** `cargo 1.98.x`, edition 2024, macOS arm64,
std-only, без новых зависимостей.

**Базовая линия** (команда:
`CARGO_TARGET_DIR=/var/folders/wx/lw5nmhfn60zbfb8lc9fj7nnr0000gn/T/opencode/plan5c-target cargo test --workspace`):

- **320 passed, 0 failed** (280 core `--lib` + 12 `audit_gaps` + 7 CLI + 5 Polivoks +
  4 plot + 12 UI; 0 doc-tests). Разбивка командой:
  `cargo test --workspace 2>&1 | rg -o 'test result: ok\. [0-9]+ passed.*'`.
- `cargo fmt --all --check` → exit 0.
- `cargo clippy --workspace --all-targets` → `^error` = 0
  (команда: `… | rg -c "^error"` → пусто), **61 warning**
  (команда: `… | rg -c "^warning"` → `61`).
- Файлов в дереве: **101** без dot-файлов на момент замера до создания этого файла
  (команда: `find . -type f -not -path "./target/*" -not -name ".*" | wc -l` → `101`;
  с `.gitignore` — 102; с этим файлом — 102/103 соответственно). `crates/schemkit-ui/gen` удалён
  (`rm -rf crates/schemkit-ui/gen`; `ls crates/schemkit-ui/gen` → `No such file`).
- Приватные копии для мутаций лежали только в
  `/var/folders/wx/lw5nmhfn60zbfb8lc9fj7nnr0000gn/T/opencode/plan5-<ID>.bak`
  и удалены после каждого замера (`ls …/plan5-*.bak` → `no matches found`);
  скрипты харнесса `plan5-mut*.py` удалены тем же проходом.
  Внутрипроектный `target/` (724 МБ) замерами не менялся как источник истины —
  сборка шла в `CARGO_TARGET_DIR=…/plan5c-target`.

**Как переизмерялось.** Харнесс по образцу отчёта 05 §3.1: assert
`text.count(needle) == заявленное число` (иначе `PATCH-FAIL`, без замера) →
запись мутированного файла → assert sha256 изменился → пересборка (assert: mtime
тестовых бинарей вырос) → прогон → сбор имён упавших тестов из
`---- <name> stdout ----` (атрибуция убийц) → восстановление файла → assert
sha256 совпал с доснапшотным. Три раунда: (1) 35 слабых/средних мутантов,
только `-p schemkit-core --lib`; (2) 30 сильных мутантов, полный
`cargo test -p schemkit-core` (lib + `audit_gaps` + `polivoks`); (3) 9
точечных no-op проб + 6 вакуумных проб (slack-100x, onedata, mirror-both).
Итог раунда 1: 7 KILLED / 28 SURVIVED — но раунд 1 гонял **только lib** и потому
для сайтов, закрытых интеграционными `audit_gaps`-тестами, невалиден
(ложные SURVIVED: kicad-дефолты, pcb, project — все они убиты в раунде 2,
где интеграционные тесты участвуют). Валидным итогом считается раунд 2+3.

---

## Сводка покрытия

Строки: `wc -l crates/schemkit-core/src/*.rs` (solver 5903, netlist 4719,
kicad 3261, measure 1435, pcb 800, results 619, schematic 615, expr 931,
unit 186, mna 133, complex 291, project 922).
Мутанты — только те, что прогнаны в этой сессии полными прогонами
(`cargo test -p schemkit-core`: lib 280 + audit_gaps 12 + polivoks 5);
«Убито» = убит хотя бы сильной версией (слабая версия фиксирует точность
существующего теста). `mna.rs`/`complex.rs` в этой сессии не мутировались
(мутантов 0) — их строка наследует вывод отчёта 05 (mna — 2 smoke-теста,
complex — 6/6 zero-kill, §2.1d).

| Файл | Строк | Мутантов | Убито | Доля | Эквивалентных | Реальных дыр |
|---|---:|---:|---:|---:|---:|---:|
| `solver.rs` | 5903 | 13 | 9 | 69% | 1 (`mosfet-cutoff` `<=`/`<`) | 3 (`vcrit`, `tran-stepsnap`, `ac-gmin`) |
| `netlist.rs` | 4719 | 2 | 2 | 100% | 0 | 0 (оба guard'а держит только gap11) |
| `kicad.rs` | 3261 | 5 | 5 | 100% | 0 | 0 (все 5 держит только gap4; в `--lib` выживают) |
| `measure.rs` | 1435 | 5 | 5 | 100% | 0 | 0 (pp/rms/td/psd-half/psd-mean убиты lib-тестами + gap6/gap7) |
| `pcb.rs` | 800 | 3 | 1 | 33% | 0 | 2 (`is_auto_name`, `canonical_net_path`; `base_ref` держит gap12) |
| `results.rs` | 619 | 1 | 1 | 100%* | 0 | 0 (*слабая 20→10 выживает — см. T-09) |
| `schematic.rs` | 615 | 3 | 2 | 67% | 0 | 1 (`sine-theta`; bulk держит gap9, pwl-hold — lib-тест) |
| `expr.rs` | 931 | 2 | 1 | 50% | 0 | 1 (`to_spice` `V(a,a)`) |
| `unit.rs` | 186 | 2 | 2 | 100% | 0 | 0 (T/F держит новый lib-тест суффиксов) |
| `project.rs` | 922 | 3 | 1 | 33% | 1 (`ground-force` дублируется алиасами) | 1 (`conn-skip`; мутация не компилируется) |
| `mna.rs` | 133 | 0 | — | — | — | наследуются из 05 §1.1: 2 smoke-теста |
| `complex.rs` | 291 | 0 | — | — | — | наследуются из 05 §2.1d: 6/6 zero-kill |
| **Итого выборки** | — | **39** | **29** | **74%** | **2** | **8** |

Доля 74% — это kill rate **выборки из 39 сайтов**, а не всего дерева;
сравнивать напрямую с 50.0% отчёта (126 сайтов) нельзя — наборы разные.
Честный вывод: все слабые мутации, пережившие аудит и перепроверенные здесь,
либо убиты gap-тестами (12 из 12 проверенных gap-покрытий держатся),
либо остались выжившими и разобраны в разделах ниже (8 реальных дыр +
вакуумные тесты + допуски).

Классификация выживших (сильная мутация тоже выжила → реальный пробел;
no-op проба выжила вместе со смысловой → эквивалент):

- Эквивалент (доказуемо неразличим): `mosfet-cutoff` (`vov <= 0.0` vs `<`,
  при `Vov=0` обе ветви дают нули — код `solver.rs:895-896`; слабая выжила,
  сильная `vov <= 1000000` убита 5 тестами); `project-ground`
  (`c.nets[0] = "0"` vs `String::from("0")` — SURVIVED, а семантика держится
  `ground_aliases`, `project.rs:313-344`, т.е. строка продублирована).
- Реальный пробел: `vcrit` (даже `+0.5 В` к порогу — SURVIVED, S01);
  `tran-stepsnap` (`+0.4999` к округлению — SURVIVED, S02);
  `ac-gmin` (`GMIN×1000` и `GMIN→0` — оба SURVIVED, S04/R19);
  `expr-tospice` (`V(a,a)→"MUT"` — SURVIVED, S06/R22);
  `pcb-isauto` (расширение `|| n.starts_with("N")` — SURVIVED, S07);
  `pcb-canon` (`"/x"` вместо `"/"` — SURVIVED, R20);
  `sine-theta` (`theta` выключен — SURVIVED, S03/R18);
  `project-connskip` (удаление `Connector` из списка — BUILD-FAIL, R30:
  сайт немеряем точечно, контракт непроверен).

---

## Приоритет: 10 участков кода

Порядок — риск × дыра: молчаливый неверный ответ и парность выше слабых допусков.

| # | Участок | Риск × дыра | Доказательство мутацией | Критерий приёмки |
|---|---------|-------------|------------------------|------------------|
| T-01 | AC GMIN-фолбэк, `solver.rs:2621-2631` | Мёртвый код, который при срабатывании **изобретает** напряжение (backlog-01 O-04: открытые клеммы → `1e12 В`, exit Ok) | `GMIN→1e-3` (M30), `GMIN×1000` и `GMIN→0` (S04/R19) — все SURVIVED, total=320 без единого падения; gap3-тест фолбэк не выполняет (см. «Вакуумные») | Либо фолбэк удалён и gap3 переписан в честный `Err("singular")`, либо предъявлен дек, где строгая AC-матрица сингулярна и gmin спасает (инструментация как в 05 §2.1b); мутанты M30/S04 после этого убиваются. Совместно с зоной 01 (O-04/D-02) |
| T-02 | `vcrit`, `solver.rs:755-756` | Порог junction-лимитера; дрейф на 0.5 В молча меняет сходимость | S01 (`+0.5 В`) SURVIVED; слабая `SQRT_2→2` (M02) SURVIVED | Тест пинает `vcrit(1e-14, VT)` с допуском 1e-9 (защита константы) либо комментарий со ссылкой на формулу SPICE; мутанты M02/S01 убиваются |
| T-03 | Снаппинг шагов transient, `solver.rs:1806-1810` | `ceil` vs `floor` и сдвиг на 0.4999 неразличимы — число шагов и `dt` не зафиксированы | M04 (`ceil→floor`) и S02 (`+0.4999`) — оба SURVIVED | Тест на нецелое `steps` (например `tstop/dt = 10.4`): `num_steps == 11`, `dt == tstop/11`, последний сэмпл ровно на `tstop`; мутанты M04/S02 убиваются |
| T-04 | Затухание синуса `theta`, `schematic.rs:157-158` | Ни один тест не задаёт `theta≠0` (rg `theta` по `src/` + `tests/` — только определения и `theta: 0.0`) | S03 (ветка выключена) и R18 (`env→1.0`) — оба SURVIVED | Тест `source_voltage` с `theta≠0` против аналитики `vo+va·sin(w·dt)·e^(−theta·dt)`, допуск 1e-12; мутанты S03/R18 убиваются |
| T-05 | `Expr::try_to_spice` `V(a,a)→"0"`, `expr.rs:246-248` | Единственный caller — `netlist.rs:2766` (сериализация B-источников); рендер нуля непроверен | R22/S06 (`"0"→"MUT"`) SURVIVED | Юнит-тест `try_to_spice(V(1,1)) == "0"`, `V(1,0) == "V(1)"`, `V(1,2) == "V(1,2)"`; мутант убивается |
| T-06 | `is_auto_name` + `canonical_net_path`, `pcb.rs:182-208` | От них зависит парность реальной платы (зона 03, 03-A1 смежно); `base_ref` держит gap12, а эти двое — нет | S07 (расширение на `"N"`) и R20 (`"/"→"/x"`) — оба SURVIVED; R14 (`base_ref`) KILLED gap12 — контроль, что харнесс рабочий | Тесты: `"N12"` распознаётся как auto-name, `canonical_net_path("/a//b/") == "/a/b"`, membership-матчинг gap8-стиля для `"N12"`; мутанты S07/R20 убиваются |
| T-07 | Исключение `Connector` из компиляции, `project.rs:349-355,575` | Механический пин, попавший в решатель, — короткое замыкание или сингулярность молча | R30 (удаление `Connector` из списка) — BUILD-FAIL: сайт немеряем, контракта нет | Тест: проект с `Connector` на 2 сетях компилируется в схему **без** новых ветвей (число компонентов не растёт, сети не склеиваются); грубая мутация превращается в точечную и убивается |
| T-08 | Зеркальный BJT-тест, `solver.rs:4227` vs `678` | Константа `4.0` в base-charge защищена только пересказом того же кода (комментарий в самом тесте это признаёт) | V06 (`4.0→3.0` в проде **и** в транскрипции, count=2) SURVIVED | Транскрипция `spice_bjt_at` переписана иначе, чем прод (другие имена/разбивка, как в `the_level_1_conductances_are_spices_own_formulas`), либо эталон вынесен; мутант V06 убивается |
| T-09 | Допуски ×100 в 4 тестах | `gain ±1.0`, `Vc ±2e-3`, `vpeak ±0.05`, `ac10hz ±1e-3` — ослабление в 100 раз не падает | V01 (gain→100), V02 (vc→2e-1), V03 (ac10hz→1e-1) — все SURVIVED; V04/V05 (onedata-сдвиги) SURVIVED | Затянуть ×10: gain `1.0→0.1`, vc `2e-3→2e-4`, rectifier `0.05→5e-3`, ac10hz `1e-3→1e-4` (рекомендация 05 §7 п.6: 100× не падает ⇒ 10× безопасно); каждый затянутый допуск проверяется обратным ослаблением (slack-проба падает) |
| T-10 | Дубликат `ac_rc_10hz_dc5` + нулевой kill у `mna`/`complex` | Дубликат фиксирует то же число тем же путём; `mna` (2 теста) и `complex` (6 тестов) не убили ни одного мутанта в аудите (§2.1d) | V03 (slack дубликата) SURVIVED; структура: `ac_rc_10hz_dc5` (`solver.rs:3410`) отличается от `ac_rc_10hz` (`:3376`) только `dc: 5.0`, а AC-ответ от DC не зависит | `ac_rc_10hz_dc5` удалён либо превращён в осмысленную проверку (DC влияет на AC только через нелинейность — её там нет); для `mna`/`complex` добавлены directed-тесты (сингулярность 3×3, `try_phase` нуля, `from_polar` отрицательной амплитуды — стык с зоной 01 O-07) |

---

## Вакуумные тесты

Каждый пункт доказан мутацией на текущем дереве (все пробы ниже — SURVIVED,
т.е. меняют проверяемое свойство, а набор остаётся зелёным).

1. **Зеркало BJT** (`bjt_leakage_and_injection_match_the_spice3f5_formulas`,
   транскрипция `solver.rs:4227-4250` vs прод `solver.rs:678`): проба
   V06-mirror-both — `(1.0 + 4.0*q2) → (1.0 + 3.0*q2)` **в обоих местах**
   (assert count=2, sha изменился, бинарь пересобран, восстановлен) →
   SURVIVED. Константа `4.0` ничем не защищена. Исключение, подтверждающее
   правило: `the_level_1_conductances_are_spices_own_formulas` написан иначе и
   ловит (см. 05 §2.1a). Критерий: T-08.
2. **AC GMIN-тест проверяет не то, что назван** 
   (`ac_floating_cap_island_resolves_with_gmin`, `solver.rs:5460-5490`):
   утверждает только `r.is_ok()`; пробы S04/R19/M30 (любое изменение GMIN,
   вплоть до обнуления) — SURVIVED, т.е. фолбэк этим тестом **не выполняется**.
   Вывод аудита (§2.1b: строгая AC-матрица там не сингулярна, спасает
   DC-фолбэк) справедлив и на текущем дереве. Критерий: T-01 (удалить фолбэк
   или построить дек, где он реально выполняется, с инструментацией).
3. **Дубликат `ac_rc_10hz_dc5`** (`solver.rs:3410` vs `ac_rc_10hz`, `:3376`):
   единственное различие — `dc: 5.0` vs `0.0`; проба V03 (допуск `1e-3→1e-1`
   в оригинале) SURVIVED, а slack в самом дубликате тривиален по построению.
   Критерий: T-10.
4. **Допуски, ослабляемые в 100 раз** (пробы V01/V02/V03 — все SURVIVED):
   `ac_common_emitter_gain_is_gm_times_rc` (`solver.rs:2920`, `±1.0`),
   `dc_npn_ideal_base_drive` (`:2758`, `±2e-3`),
   `ac_rc_10hz` (`:3376`, `±1e-3`); `half_wave_rectifier_transient`
   (`:4983`, `vpeak ±0.05`, строка `:5040`) — ослабление того же класса,
   по структуре допуска аналогичен проверенным трём. Фактические запасы —
   в 05 §2.2 (282×/51.9×/20.6×/31.3×), допуски не затянуты до сих пор.
   Критерий: T-09.
5. **Магические числа без перевывода** (пробы V04/V05 — SURVIVED):
   `9.1675→9.1670` (Vc) и `0.998→0.9985` (AC) не падают.
   Исключение — **не** вакуумный: `transient_rc_against_vectors`
   (`solver.rs:3273`): значения `0.454545454545/0.867768595041/3.072283552852`
   совпадают с независимой замкнутой формой backward-Euler
   `(C·v + dt·V/R)/(C + dt/R)`; в аудите `ONEDATA-tran-v10` — KILLED.
   Критерий: числа в тестах п.4 сопровождаются формулой в комментарии
   (как `Ic = 1e-14·(e^(0.65/0.02585)−1)` уже сделано для Vc) либо тест
   считается эталонным явно.
6. **90 zero-kill тестов из 05 §2.1d**: перепроверка поточечно не выполнялась;
   частичное покрытие пробела дают новые тесты (unit-суффиксы, `parse_and_stats`,
   `pwl_source_interpolates`, `comparison_and_conditional_semantics` — все
   выступили убийцами в раунде 2). Остаток zero-kill множества
   (`complex::*`, часть `measure`/`netlist`/`kicad` error-class тестов) —
   это в основном тесты классов ошибок, которые мутациями чисел не ловятся
   по построению; критерий для них — не kill rate, а T-10 (directed-тесты)
   и покрытие веток `Err` (см. зону 01 O-15: ветки `did not converge`
   не выполняются ни одним тестом — `rg "did not converge"` даёт только
   `solver.rs:1566,2044` в проде).

---

## pub fn без тестов

Метод: все `pub fn` в проде (до `#[cfg(test)]`) против всего тестового кода
(`#[cfg(test)] mod tests` всех файлов + `crates/*/tests/*.rs` + тесты CLI/plot/UI).
Команда инвентаризации:
`rg -n "^pub fn|^    pub fn" crates/schemkit-core/src/*.rs crates/schemkit-cli/src/main.rs crates/schemkit-plot/src/lib.rs crates/schemkit-ui/src/lib.rs`.
Позиция каждого вызова: номер строки относительно `#[cfg(test)]` своего файла
плюс поиск по `crates/*/tests/`. Итог — 5 реальных пробелов (аудит называл 5,
состав подтверждается с поправками):

| `pub fn` | Вызовы из тестов | Что сломается при откате |
|---|---|---|
| `expr.rs:144 collect_nodes` | **0** (прод: `solver.rs:99,1273,1319` — preflight и линеаризация) | Откат (не собирать узлы из выражений) молча создаёт плавающие сети вида `V(outt)` (дефект зоны 02 O-07): решатель посчитает, тесты не заметят — прямого теста нет |
| `results.rs:40 DcReport::validate` | **0 прямых** (вызывается из `to_csv`/`to_json`/конструкторов продa) | Откат валидации → повреждённые отчёты (несовпадение длин, non-finite) уходят в CSV/JSON без `Err`; ловится только косвенно |
| `results.rs:127 TransientReport::validate` | **0 прямых** (та же картина; прод: `main.rs:755`, `results.rs:144-171`) | То же: обрезанный transient-ряд пишется как валидный CSV (смежно с зоной 04 04-A12: `build_json` валидацию не вызывает вовсе) |
| `results.rs:247 AcReport::validate` | **0 прямых** (прод: `main.rs:809`, `results.rs:263-295`) | То же для AC: фаза-NaN (зона 01 O-07 / зона 04 04-A1) проходит без `Err` |
| `ui/src/lib.rs:813 run()` | **0** (Tauri entrypoint; тесты UI — 12 обёрток вокруг `analyze_source` и др.) | Неоткатываем в headless по построению; Svelte-слой (3864 строки) не покрыт ничем — зафиксировано как долг, тест невозможен без запуска приложения |

Не пробелы (ложные срабатывания поиска по имени, подтверждены заново):
`collect_branches` (тест `expr.rs:928`), `rename_branches` (тест `expr.rs:926`
+ прод `netlist.rs:2546`), `mosfet_nodes`/`bjt_nodes`/`source_voltage`/
`source_current`/`bjt_ohmic`/`mosfet_ohmic` (0 вызовов в тестах, но вызываются
из `solver.rs` десятками мест: откат роняет решатель и ловится сотнями тестов),
`try_solve_complex`/`from_polar`/`try_from_polar`/`try_phase` (тесты
`complex.rs:227-289`), `spectral_slope` (тесты `measure.rs:1182-1373`),
`band_level`/`spectral_slope_checked` (gap7 + CLI `:891-893`),
`Project::from_json` (тесты `project.rs:712-730`), `ParityReport::is_clean`
(gap8/gap12 + CLI). Поля `unnamed_schematic`/`unnamed_pcb` (`pcb.rs:159-160`)
читает только gap8 (`report.unnamed_pcb > 0`) — наполовину покрыты.

Критерий приёмки раздела: для каждой из 5 строк — либо прямой тест
(`collect_nodes` на выражении с новым именем; `validate` на обрезанном отчёте
требует `Err`; для `run()` — зафиксированный в `docs/INDEX.md` контракт
«фронтенд проверяется `npm run check`, а не `cargo test`», как уже требует
зона 04 04-B12), либо строка вычеркнута из таблицы с указанием убийцы.

---

## Уже исправлено после отчёта

12 тестов `crates/schemkit-core/tests/audit_gaps.rs` (1024 строки,
sha256 `511f479e8976…`) применены и зелёные в базовой линии 320.
Их заявленные убийства перепроверены выборочно на текущем дереве
(сильные мутанты, полный `cargo test -p schemkit-core`):

| Тест | Заявлено в 05 §6 | Перепроверка сегодня |
|---|---|---|
| `gap1_tera_and_femto_suffixes` | `unit-T`, `unit-F` | держатся: M08/M09 (`"T"→1e9`, `"F"→1e-12`) KILLED; плюс новый lib-тест `the_whole_spice_suffix_table_is_case_insensitive` (`unit.rs:126`) убивает оба независимо |
| `gap2_dc_csv_ground_row_and_ac_db_scale` | `results-ac-db`, `results-dc-skip-ground` | держится: R06 (обнуление dB) KILLED именно gap2 |
| `gap3_ac_gmin_fallback_is_reachable_and_finite` | мёртвый код §2.1b «закрыт численно» | **не держится**: S04/R19/M30 (любые изменения GMIN) SURVIVED — тест фолбэк не выполняет (см. «Вакуумные» п.2, T-01) |
| `gap4_kicad_model_defaults_are_pinned` | diode-IS, bjt-BF/BR, mosfet-KP/VTH/W | держатся: R09/R26/R27/R28 (×1000 и ÷10 дефолтов) KILLED именно gap4. Важно: слабые (×10, M14–M16) в `--lib`-прогоне выживали — эти сайты держит **только** интеграционный тест |
| `gap5_an_imported_nonlinear_device_is_actually_simulated` | `diode-gd` | держится: R05 (`gd→0`) KILLED именно gap5 |
| `gap6_meas_stats_pp_differential_and_td` | `meas-td`, `meas-pp` | держатся: M21 (`td`) KILLED gap6-тестами + lib; M22/R12 (`pp`) KILLED через `measure::tests::parse_and_stats` |
| `gap7_psd_length_dc_removal_and_band_level` | `meas-psd-half`, `meas-psd-mean` | держатся: R11/R13 KILLED lib-тестами (`psd_normalization_and_known_slopes`, `pure_tone_…`) + gap7 |
| `gap8_pcb_net_table_fallback_and_auto_names` | `pcb-nets-from-pads`, `is_auto`, `membership` | частично: R14 (`base_ref`) KILLED gap12; `is_auto`/`canonical` (S07/R20) SURVIVED — пробел внутри закрытой зоны (см. T-06) |
| `gap9_project_mosfet_arity_ground_and_wiper_clamp` | arity, ground, wiper, bulk, `as_str`/`prefix` | держатся: R15 (pins 4→2), R17 (bulk→source+1e6) KILLED именно gap9 |
| `gap10_netlist_end_semicolon_and_arity` | контракт `.end`/`;`/arity | держится (эквивалент `.end` подтверждён: две остановки парсера — `netlist.rs:1812` и `:1978`) |
| `gap11_netlist_reference_prefix_and_subckt_depth` | `refprefix`, `subckt-depth` | держится: R10 (`depth 8→800000`) KILLED именно gap11 |
| `gap12_pcb_unit_letters_cyrillic_and_paths` | unit-буквы, кириллица | держится: R14 KILLED именно gap12 (включая зеркальную проверку `10м` ≠ mega) |

Дополнительно закрыто без gap-тестов (новая работа после аудита):
`unit.rs` суффиксы (lib-тест таблицы, M08/M09),
`measure::tests::parse_and_stats` (`measure.rs:958` — pp/rms, M20/M22/R12),
`pwl_source_interpolates_between_its_points` (pwl-hold, R29),
`comparison_and_conditional_semantics` (eq-epsilon, R07),
`nmos_cutoff_leaves_the_load_untouched` + `a_symbol_at_an_angle…` (R08/R23 —
контроли точности харнесса). Не закрыто и не должно считаться закрытым:
зеркало BJT (V06), допуски (V01–V05), дубликат `ac_rc_10hz_dc5`, AC GMIN (T-01),
`sine-theta` (T-04), `to_spice` (T-05), `is_auto`/`canonical` (T-06),
`conn-skip` (T-07), `validate`/`collect_nodes`/`run()` (раздел pub fn).

---

## Сквозные зависимости на другие зоны

- **Зона 01 (solver, `backlog-01`).** T-01 — это их O-04/D-02 (AC GMIN
  изобретает `1e12 В`); gap3-тест, названный по фолбэку, его не выполняет —
  двум зонам нужен один честный тест/удаление. T-02 (`vcrit`) — их O-12;
  потолок `.min(200)` (их O-11) моей выборкой не мутировался, вывод аудита
  (оба SURVIVED, реальные пробелы) не опровергнут. T-10 (mna/complex) —
  стык с их O-07 (фаза-NaN: `try_phase` покрыт, а контракт «ноль отклика»
  нет). Ветки `did not converge` (`solver.rs:1566,2044`) — их O-15;
  ни один тест их не выполняет.
- **Зона 02 (netlist, `backlog-02`).** T-05: `to_spice` вызывается только из
  `to_netlist` (`netlist.rs:2766`) — контракт сериализации B-источников
  принадлежит им. Глубина `.subckt` (`netlist.rs:1128-1131`, guard `> 8`)
  держится только gap11 — при смене guard'а (их O-03/O-06, область `.param`)
  тест должен двигаться вместе. `collect_nodes` (preflight заводит сети из
  выражений) — причина их O-07 (опечатка в узле создаёт сеть).
- **Зона 03 (kicad/pcb, `backlog-03`).** T-06: `is_auto_name`
  (`pcb.rs:182`), `canonical_net_path` (`:198`) — основание membership-матчинга;
  их 03-A1 (attr `board_only`) ложится на тот же код. Все 5 kicad-дефолтов
  держит только gap4 — при смене дефолтов (их решение по `IS/VTO`, зона 02
  Q-01) gap4 упадёт первым, и это правильно: тест-сторож, а не регрессия.
- **Зона 04 (cli/ui/measure, `backlog-04`).** `results::validate` ×3 —
  причина их 04-A12 (`build_json`, `main.rs:1066`, валидацию не вызывает).
  dB-пол `1e-30` (`results.rs:218`) — предмет их 04-A4 (три разных пола:
  `1e-12`/`1e-30`/`1e-300`); моя слабая мутация `20→10` выживает именно
  потому, что пол и масштаб не разделены. `spectral_slope`/`band_level` —
  единственный экспорт PSD в CLI (`main.rs:891-893`); их 04-A6 (цвет шума)
  сменит вердикт — slope-тесты должны это пережить. `run()` нетестируем —
  их 04-B12 (`npm run check`) единственный честный гейт фронта.
- **Зона 06 (docs, `backlog-06`).** Счётчик «320» живёт в 6 местах
  (их B-03/B-13/B-15); разбивка для этого бэклога:
  280 lib + 12 audit_gaps + 7 CLI + 5 polivoks + 4 plot + 12 UI
  (команда разбивки — в шапке). `crates/schemkit-ui/gen` (их B-16) удалён
  перед замером файлов. Числа этой сводки (39/29/74%) — снимок на
  2026-09-29 16:48 MSK; при следующем прогоне мутаций снапшот-таблица шапки
  обновляется целиком, иначе числа невоспроизводимы (урок 05 §0).
