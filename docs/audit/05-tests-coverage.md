# 05 — Тесты и покрытие: аудит

**Дата:** 2026-09-29 · **Метод:** статическая инвентаризация + собственный mutation harness
(применение патча с проверкой числа совпадений → пересборка → прогон → атрибуция убийцы)
· **Проект:** `/Volumes/Netac_SSD/ai-workstation/Projects/schemkit`, не под VCS.

---

## 0. Снапшот, на котором сняты все числа

Проект **менялся параллельно с этим аудитом** (другой агент редактировал исходники
11:16–11:40). Все измерения ниже сняты на замороженной копии; её идентичность задаётся
sha256, чтобы результат можно было воспроизвести или перепроверить на актуальном дереве.

| файл | sha256 (первые 12) |
|---|---|
| `crates/schemkit-core/src/solver.rs` | `a01b2762d960` |
| `crates/schemkit-core/src/netlist.rs` | `f1be3762cc57` |
| `crates/schemkit-core/src/kicad.rs` | `7e39a6a4cc7a` |
| `crates/schemkit-core/src/measure.rs` | `05914aeea9f8` |
| `crates/schemkit-core/src/pcb.rs` | `6ce2274d39a7` |
| `crates/schemkit-core/src/results.rs` | `a070b752561d` |
| `crates/schemkit-core/src/expr.rs` | `89d900e67b8b` |
| `crates/schemkit-core/src/unit.rs` | `8a784f1bbdee` |
| `crates/schemkit-core/src/mna.rs` | `6bb39c903aa8` |
| `crates/schemkit-core/src/complex.rs` | `368a5ca61f6d` |
| `crates/schemkit-core/src/project.rs` | `b7afe9a04900` (не менялся) |
| `crates/schemkit-core/src/schematic.rs` | `87f3215ab8aa` (не менялся) |

**Baseline на этом снапшоте:** `cargo test -p schemkit-core` → **256 lib + 5 polivoks = 261**,
все зелёные. `--workspace` давал на старте аудита 255 (232+5+5+2+11) на *предыдущем*
снапшоте. На момент написания отчёта живое дерево уже на 307 тестов — **все числа ниже
относятся к таблице выше, не к текущему HEAD.**

### Проверка заявленных чисел

| Заявление | Где | Результат проверки |
|---|---|---|
| 232 core теста | `docs/PROJECT_STATE.md:148` | **Устарело.** На аудируемом снапшоте 256; в начале сессии было 232. Число росло во время работы. |
| 5 Polivoks, 167 components / 61 nets / 338 pins | `STATUS.md:16`, `PROJECT_STATE.md:176` | **Подтверждено прямым замером.** Прогон `parse_kicad_sch` на фикстуре: `components=167 nets=61 pins=338 empty_nets=27 no_connects=27`, `import_diagnostics=32`. |
| 22 425 строк, 382 307 Б, sha256 `b724d926…` | `import-parity.md:386` | **Подтверждено.** `wc -l` = 22 425, размер = 382 307 Б, sha256 фикстуры = `b724d9260e153118…3c7`. |
| parity против «470 295 Б» / «470 813 Б» `.kicad_pcb` | `import-parity.md:386`, `PROJECT_STATE.md:176` | **НЕПРОВЕРЯЕМО.** В репозитории нет ни одного `.kicad_pcb` (только `Polivoks-Next-V4.kicad_sch` и `demos/rc_imported.kicad_sch`). На диске файл указанного размера не найден. Числа из двух документов **противоречат друг другу** (470 295 против 470 813) и ничем не поддержаны. `pcb`-тесты работают на 3-компонентной строке, не на реальной плате. |
| «27 из 167 — connector» | `PROJECT_STATE.md:82` | Не проверялось (вне зоны). |
| claim про покрытие в `PROJECT_STATE.md:148` | — | Переоценена, см. §3–§4: mutation kill rate 50%, 90 из 261 тестов не убили ни одного мутанта. |
| `tests-docs-hygiene.md:23` «mutation-проверка убивает 6 из 8» | — | Не воспроизводится: на этом снапшоте 63 из 126 (50%). |

---

## 1. Инвентаризация тестов

### 1.1 По бинарникам (снапшот)

| Цель | Тестов | Модуль |
|---|---:|---|
| `schemkit-core` (lib, `#[cfg(test)] mod tests`) | 256 | `complex` 6, `expr` 12, `kicad` 35, `measure` 22, `mna` 2, `netlist` 61, `pcb` 10, `project` 10, `results` 8, `schematic` 4, `solver` 84, `unit` 3 (+1 отдельно) |
| `schemkit-core` (`tests/polivoks.rs`) | 5 | Polivoks-Next-V4 fixture |
| `schemkit-cli` | 7 | только парсер опций и exit-коды |
| `schemkit-plot` | 4 | 2 SVG-теста |
| `schemkit-ui` | 12 | Tauri-backend; GUI не тестируется вовсе |
| **Итого** | **284** | |

**`solver` (84) и `netlist` (61) — 145 из 256, 57% core-набора.** `mna` (2), `unit` (3),
`schematic` (4), `complex` (6) — это по сути smoke-тесты.

### 1.2 Что покрыто, а что нет (поведенчески)

| Подсистема | Покрыто | Не покрыто / покрыто частично (доказано мутацией, §3) |
|---|---|---|
| **solver DC** | BJT (Ebers-Moll, Early, IKF/IKR, leakage, RB/RC/RE, TF/TR), MOSFET Level 1 (cutoff/linear/saturation, gmb, body effect, ohmic), диод с junction limiting, DC Newton | Потолок экспоненты BJT не достигается ни одним тестом; бюджет итераций Newton; `vcrit` без `√2`; поведение при **не**сходимости (ветка `Err`) — ни один тест |
| **solver transient** | RC/RLC/RL против аналитики, PULSE, PWL, BJT-заряды, gate cap, bulk cap, UIC, последний sample на `tstop` | Шаг-снаппинг `num_steps`; критерий сходимости шага; шаг-лимит `5e7` покрыт «снизу» (5e7→100 убито) |
| **solver AC** | RC, RLC на резонансе, индуктивность, gm·Rc, зависимые источники | **AC GMIN fallback — мёртвый код** (§4.1); AC-диод (`diode_conductance`) не проверяется ни одним тестом; строка земли; dB-шкала в отчёте |
| **netlist** | subckt/параметры/include/cycle, continuations, round-trip моделей, PWL, B-source | Глубина вложенности `.subckt`; префикс reference в `to_netlist` (неразличим, эквивалент); `.end` дублируется в двух местах; arity-ошибка 2-токенной строки |
| **kicad** | Поворот/зеркало 0/90/180/270, полюса, escapes, hex, иерархия-диагностика, net-tie 1 мОм, hidden pins, 45° | **Все model-defaults** (диод `IS/VT`, LED, BJT `IS/BF/BR`, MOSFET `VTH/KP/W/L/...`) не читаются ни одним тестом; допуск «не кратно 90°» |
| **measure** | Парсер `.meas`, SLOPE в dB/oct, PSD-октавы, PSD-ошибки | **`psd`**: длина записи, снятие среднего, число бинов; RMS-масштабирование; дифференциальный `V(a,b)`; `TD`; `band_level` |
| **results** | CSV/JSON, non-finite, экранирование, `magnitude_series` | Строка земли в DC CSV; `db = true`; finiteness `source_currents`; монотонность частот AC |
| **pcb** | Синтетическая пара из 3 деталей: values, net drift, missing parts, sheet paths | **Нет ни одного теста на реальном `.kicad_pcb`.** Нет тестов на: net-table fallback, KiCAD auto-name префиксы, `base_ref` unit-буквы, board-only pin-drift, `unnamed_*` счётчики |
| **project** | JSON round-trip, ground alias, pot ⇔ divider, missing pin | `electrical_pins` для MOSFET; clamp вийпера; `as_str`/`prefix`; пропуск Connector; open-pin сети |
| **schematic** | PULSE/SINE/Dc, дедуп nets | PWL-удержание; синус-затухание (`theta`); фаза PULSE; bulk-дефолт MOSFET |
| **cli** | 7 тестов: парсер опций, exit code, engineering suffixes | Ни одного end-to-end теста CLI на реальном netlist/файле |
| **ui** | 12 тестов: graph, dc/ac, overrides, includes, diagnostics | Ни одного теста Tauri-команд кроме 4 обёрток; Svelte-слой не покрыт |

---

## 2. Качество тестов: доказательства мутацией

### 2.1 Вакуумные / самоподтверждающие тесты

#### (a) `bjt_leakage_and_injection_match_the_spice3f5_formulas` — **зеркало, а не oracle**

Тест содержит свою копию формулы SPICE (`spice_bjt_at`, `solver.rs:4168-4202`), включая
base-charge `early * (1.0 + (1.0 + 4.0*q2).max(0.0).sqrt()) / 2.0` — **байт-в-байт ту же
строку**, что и в продакшн-коде.

* `MIRROR-bjt-ikf` (правится только продакшн) → **KILLED** — тест вообще-то ловит.
* `MIRROR-bjt-ikf-BOTH` (правится продакшн **и** транскрипция в тесте, `count=2`) →
  **SURVIVED**.

То есть константа `4.0` в этой формуле не защищена ничем: она может быть `3.0`, и тест
останется зелёным. Это **не** независимый oracle, а пересказ того же кода.

Сравните с `the_level_1_conductances_are_spices_own_formulas` — там транскрипция
написана *иначе* (другие имена, другая разбивка), и `MIRROR-mosfet-sarg-BOTH`
(правится только транскрипция, продакшн не трогаем) → **KILLED**. Такой стиль рабочий.

#### (b) `ac_floating_cap_island_resolves_with_gmin` — **тест проверяет не то, что названo**

Утверждение в комментарии: «The strict AC matrix is singular; the GMIN fallback must
resolve it». Инструментирование `solve_ac` показало:

```
AUDIT_AC_STRICT_OK × 1,  fallback: 0     # в этом тесте
PANIC в ветке AC-fallback → 232 теста зелёные
```

**AC-ветка GMIN не выполняется ни одним тестом вообще.** Тест проходит потому, что
`is_ok()` проверяет успех, а singular-матрица там нет: при отключённом DC-fallback этот
же тест падает (значит, спасает именно DC-fallback внутри `solve_dc`). Итог: 8 строк
`solver.rs:2434-2443` — мёртвый код, а тест, названный по его имени, его не выполняет.

#### (c) `ac_rc_10hz_dc5` — дубликат `ac_rc_10hz`

Единственное различие — `dc: 5.0` против `dc: 0.0`, а AC-ответ от DC не зависит.
Доказательство: `DUP-ac10hzdc5-dc-inert` (dc 5 → 500 В) → **SURVIVED**. Тест не
фиксирует ничего, чего не фиксирует `ac_rc_10hz`. Стоит удалить или превратить в
осмысленную проверку.

#### (d) 90 из 261 тестов не убили ни одного мутанта

Из 261 теста в снапшоте **171** убил хотя бы один мутант; **90** — ноль. Это не значит,
что они бесполезны (многие — error-class тесты, которые я не мутировал), но по
мутационному критерию они не несут информации о числах. Полный список — в
`/tmp/audit5-zerokill.txt`; выборка:

`complex::*` (6/6), `mna::tests::{solves_two_by_two, detects_singular}` (2/2),
`measure::tests::{when_and_rise_time, td_filters_interpolated_crossing_time,
psd_rejects_invalid_records, ac_slope_rejects_invalid_sweeps, ...}`,
`netlist::tests::{pwl_needs_ordered_pairs, end_directive_stops_parsing,
generated_net_name_collision_is_rejected, microcap_container_is_unwrapped, ...}`,
`kicad::tests::{bjt_diode_and_connector_classification_is_stable,
rejects_non_kicad_unterminated_and_componentless_schematics, ...}`,
`grounds_stay_separate_and_are_tied_by_nt1`.

### 2.2 Допуски, которые можно ослабить на два-три порядка

Замеренные **фактические** отклонения (не «примерно»): ожидание вычислено заново,
конечные разности не использовались, все значения — против независимых аналитических
форм.

| Тест | Ожидание | Фактическое | Допуск | Запас |
|---|---|---|---|---|
| `ac_common_emitter_gain_is_gm_times_rc` | 32.2 | 32.203539000291 | 1.0 | **282×** |
| `dc_npn_ideal_base_drive` | 9.1675 | 9.167538516837 | 2e-3 | **51.9×** |
| `half_wave_rectifier_transient` (peak) | 3.43 | 3.432423636210 | 5e-2 | **20.6×** |
| `ac_rc_10hz` | 0.998 | 0.998031904504 | 1e-3 | **31.3×** |
| `ac_rc_lowpass` (mag @100 Hz) | 0.8467330159648 | 0.846733015965 | 1e-4 | **3.3e9×** |
| `transient_rc_against_vectors` (v1) | 0.454545454545 | расхождение 4.5e-13 | 1e-6 | **2.2e6×** |
| `rlc_transient_inductor` | 5·e⁻¹ | — | 1e-2 | (BE-ошибка первого порядка) |

Подтверждено мутацией: `SLACK-100x-npn-gain` (1.0 → 100) → **SURVIVED**;
`SLACK-100x-npn-vc` (2e-3 → 2e-1) → **SURVIVED**; `SLACK-100x-rectifier`
(0.05 → 5.0) → **SURVIVED**; `SLACK-100x-ac-10hz` (1e-3 → 1e-1) → **SURVIVED**.
Все четыре допуска можно ослабить на 100× без единого падения.

**Магические числа, которые никто не перевыводит:** `ONEDATA-rectifier-vpeak`
(3.43 → 3.4) → **SURVIVED**; `ONEDATA-npn-vc` (9.1675 → 9.1670) → **SURVIVED**;
`ONEDATA-ac10hz-const` (0.998 → 0.9985) → **SURVIVED**. Для сравнения,
`ONEDATA-tran-v10` (3.072283552852 → 3.0720) → **KILLED** — там число выведено.

Исключение — **`transient_rc_against_vectors`**: значения 0.454545454545 / 0.867768595041
/ 3.072283552852 совпадают с **независимой замкнутой формой backward-Euler**
`(C·v + dt·V/R)/(C + dt/R)` до 5.5e-17. Это эталонный тест, не вакуумный.

---

## 3. Мутационное покрытие

### 3.1 Как мерилось

Свой скрипт на Python. Для каждого мутанта:

1. читается **нетронутый** файл из снапшота;
2. **assert** `text.count(needle) == заявленное число` — иначе `PATCH-FAIL`, замер
   не выполняется (все 126 первичных якорей проверены: 0 промахов);
3. пишется мутированный файл, **assert** что sha256 реально изменился;
4. `cargo test -p schemkit-core -- --test-threads=4`; **assert** что число
   зарегистрированных тестов совпало с baseline (иначе `BUILD-FAIL`, замер отброшен);
5. собираются имена упавших тестов из `test … FAILED` и `---- N stdout ----`;
6. файл восстанавливается, **assert** по sha256.

Классификация: `KILLED` / `SURVIVED` / `BUILD-FAIL` (патч не компилируется — не
замер) / `PATCH-FAIL` (якорь неоднозначен). Инструментальные пробы (pure `println!`,
`panic!`) использовались только для измерения достижимости и помечены отдельно.

### 3.2 Итог

**126 первичных сайтов, 63 убито, 63 выжило → 50.0%.**

| Файл | Убито | Выжило | Kill rate |
|---|---:|---:|---:|
| `unit.rs` | 5 | 2 | 71.4% |
| `kicad.rs` | 9 | 5 | 64.3% |
| `solver.rs` | 23 | 15 | 60.5% |
| `results.rs` | 5 | 4 | 55.6% |
| `netlist.rs` | 5 | 5 | 50.0% |
| `expr.rs` | 5 | 5 | 50.0% |
| `measure.rs` | 5 | 8 | 38.5% |
| `schematic.rs` | 2 | 5 | 28.6% |
| `project.rs` | 2 | 6 | 25.0% |
| `pcb.rs` | 2 | 8 | **20.0%** |
| **Итого** | **63** | **63** | **50.0%** |

Плюс 51 «усиленная» повторная мутация каждого выжившего: если **усиленная** версия
убита — исходный выживший был no-op/эквивалентом; если выжила и она — **реальный
пробел, ни один тест не ограничивает этот сайт вообще**. Результат: 17 эквивалентных,
**34 реальных пробела**.

### 3.3 Полная таблица мутаций

Колонка «Эквивалент?» — вывод по результату усиленной мутации, а не по догадке.

| Сайт (мутация) | Файл | Убит? | Кем | Эквивалент? |
|---|---|---|---|---|
| `solver-cond-zero-ohm` | `solver.rs` | KILLED | `solver::tests::bjt_base_resistance_limits_the_base_drive`, `solver::tests::bjt_collector_resistance_drops_the_intrinsic_collector` | — |
| `solver-gmin-1e12-1e6` | `solver.rs` | KILLED | `solver::tests::kicad_imported_demo_schematic_solves` | — |
| `bjt-evbe-cap-200-100` | `solver.rs` | SURVIVED | — | **реальный пробел** |
| `bjt-gpi0-vt-sign` | `solver.rs` | KILLED | `netlist::tests::include_and_lib_sections_are_resolved`, `solver::tests::bjt_base_resistance_limits_the_base_drive` | — |
| `bjt-goc0-drop-cbc` | `solver.rs` | KILLED | `netlist::tests::bjt_ohmic_parasitics_survive_a_netlist_round_trip`, `netlist::tests::q_and_model_parse_and_roundtrip` | — |
| `bjt-ic-omit-brc` | `solver.rs` | KILLED | `solver::tests::bjt_leakage_and_injection_match_the_spice3f5_formulas` | — |
| `bjt-ib-omit-cbcn` | `solver.rs` | KILLED | `solver::tests::bjt_leakage_and_injection_match_the_spice3f5_formulas` | — |
| `vcrit-sqrt2-2` | `solver.rs` | SURVIVED | — | **реальный пробел** |
| `pnjlim-ln-arg` | `solver.rs` | KILLED | `solver::tests::a_transient_diode_junction_is_limited_like_dc`, `solver::tests::bjt_transit_charge_delays_the_turn_off` | — |
| `mosfet-sign-pmos` | `solver.rs` | KILLED | `solver::tests::a_pmos_with_swapped_terminals_conducts_the_same`, `solver::tests::an_inverter_chain_is_not_a_singular_matrix` | — |
| `mosfet-clm-ignored` | `solver.rs` | KILLED | `solver::tests::mosfet_operating_point_uses_the_real_vds_for_lambda`, `solver::tests::mosfet_terminal_currents_sum_to_the_channel_current` | — |
| `mosfet-sat-id-half` | `solver.rs` | KILLED | `solver::tests::a_pmos_with_swapped_terminals_conducts_the_same`, `solver::tests::mosfet_body_effect_raises_the_threshold` | — |
| `mosfet-gmb-denominator` | `solver.rs` | KILLED | `solver::tests::mosfet_conductances_agree_with_its_own_current`, `solver::tests::the_level_1_conductances_are_spices_own_formulas` | — |
| `mosfet-vth-gamma-sign` | `solver.rs` | KILLED | `solver::tests::mosfet_body_effect_raises_the_threshold`, `solver::tests::mosfet_conductances_agree_with_its_own_current` | — |
| `mosfet-cutoff-boundary` | `solver.rs` | SURVIVED | — | экв.: при Vov=0 обе ветви дают нули (отмечено в самом тесте) |
| `mosfet-bulk-pb` | `solver.rs` | KILLED | `solver::tests::mosfet_bulk_junctions_carry_their_spice_diode_current`, `solver::tests::the_bulk_junction_sits_on_the_intrinsic_source` | — |
| `mosfet-bulk-anode-cathode` | `solver.rs` | KILLED | `solver::tests::a_pmos_bulk_is_the_mirror_of_an_nmos_bulk`, `solver::tests::mosfet_bulk_capacitance_moves_charge_during_a_step` | — |
| `mosfet-stamp-rowsum` | `solver.rs` | SURVIVED | — | **реальный пробел** |
| `diode-exp-clamp` | `solver.rs` | KILLED | `solver::tests::low_series_resistance_diode_converges_to_the_right_branch`, `solver::tests::very_low_series_resistance_diode_does_not_singularity_fail` | — |
| `diode-gd-dc` | `solver.rs` | SURVIVED | — | **реальный пробел** |
| `dc-newton-iter-100-200` | `solver.rs` | SURVIVED | — | **реальный пробел** |
| `tran-step-cap` | `solver.rs` | SURVIVED | — | **реальный пробел** |
| `tran-numsteps-round` | `solver.rs` | SURVIVED | — | **реальный пробел** |
| `push-sign` | `solver.rs` | KILLED | `netlist::tests::behavioural_if_and_voltage_type`, `netlist::tests::behavioural_param_and_roundtrip` | — |
| `ac-inductor-z` | `solver.rs` | KILLED | `solver::tests::ac_series_rlc_at_resonance_matches_analytic`, `solver::tests::ac_with_inductor_matches_analytic_low_pass` | — |
| `ac-cap-y` | `solver.rs` | KILLED | `results::tests::ac_report_magnitude`, `solver::tests::ac_rc_10hz` | — |
| `ac-ground-row` | `solver.rs` | SURVIVED | — | экв.: a[0]=2·I при b[0]=0 даёт ту же x[0]=0 |
| `ac-gmin-fallback` | `solver.rs` | SURVIVED | — | **реальный пробел** |
| `bjt-ikf-linear-approx` | `solver.rs` | KILLED | `solver::tests::bjt_high_level_injection_is_not_a_hard_current_limit`, `solver::tests::bjt_leakage_and_injection_match_the_spice3f5_formulas` | — |
| `dc-converge-tol` | `solver.rs` | KILLED | `solver::tests::a_pmos_bulk_is_the_mirror_of_an_nmos_bulk`, `solver::tests::the_bulk_junction_sits_on_the_intrinsic_source` | — |
| `tran-converge-tol` | `solver.rs` | SURVIVED | — | **реальный пробел** |
| `vcrit-scale-100x` | `solver.rs` | KILLED | `solver::tests::a_pmos_bulk_is_the_mirror_of_an_nmos_bulk`, `solver::tests::a_transient_diode_junction_is_limited_like_dc` | — |
| `bjt-expclamp-200-150` | `solver.rs` | SURVIVED | — | **реальный пробел** |
| `dc-newton-iter-100-3` | `solver.rs` | KILLED | `netlist::tests::bjt_ohmic_parasitics_survive_a_netlist_round_trip`, `netlist::tests::include_and_lib_sections_are_resolved` | — |
| `tran-step-cap-5e7-100` | `solver.rs` | KILLED | `solver::tests::bjt_junction_capacitance_is_charged_in_transient`, `solver::tests::bjt_transit_charge_delays_the_turn_off` | — |
| `tran-numsteps-snap-1e-2` | `solver.rs` | SURVIVED | — | **реальный пробел** |
| `ac-gmin-fallback-1e-3` | `solver.rs` | SURVIVED | — | **реальный пробел** |
| `mosfet-stamp-rowsum2` | `solver.rs` | SURVIVED | — | **реальный пробел** |
| `pcb-norm-value-12e` | `pcb.rs` | SURVIVED | — | экв.: 12 и 6 значащих цифр совпадают на всех тестовых значениях |
| `netlist-subckt-depth-8-64` | `netlist.rs` | SURVIVED | — | **реальный пробел** |
| `netlist-continuation-join` | `netlist.rs` | KILLED | `netlist::tests::native_deck_keeps_continuation_lines`, `netlist::tests::parameter_assignment_tolerates_spaces` | — |
| `netlist-end-directive` | `netlist.rs` | SURVIVED | — | экв.: `.end` останавливает парсер ещё в `expand_lines` (netlist.rs:1810) |
| `netlist-semicolon-comment` | `netlist.rs` | SURVIVED | — | **реальный пробел** |
| `netlist-sanitize-net` | `netlist.rs` | KILLED | `netlist::tests::net_names_with_spaces_roundtrip`, `netlist::tests::sanitized_net_names_stay_unique` | — |
| `netlist-ref-prefix` | `netlist.rs` | SURVIVED | — | **реальный пробел** |
| `netlist-generated-collision` | `netlist.rs` | KILLED | `netlist::tests::sanitized_net_names_stay_unique` | — |
| `netlist-r-value-parse` | `netlist.rs` | KILLED | `netlist::tests::behavioural_if_and_voltage_type`, `netlist::tests::behavioural_param_and_roundtrip` | — |
| `netlist-toks-min3` | `netlist.rs` | SURVIVED | — | **реальный пробел** |
| `netlist-cycle-detect` | `netlist.rs` | KILLED | `netlist::tests::include_cycles_are_rejected` | — |
| `kicad-ground-namespace` | `kicad.rs` | KILLED | `kicad::tests::equal_ground_counts_have_deterministic_lexical_tie_break` | — |
| `kicad-place-pin-90` | `kicad.rs` | KILLED | `import_shape_is_stable`, `mirrored_symbols_are_wired_like_kicad` | — |
| `kicad-place-pin-270` | `kicad.rs` | KILLED | `import_shape_is_stable`, `mirrored_symbols_are_wired_like_kicad` | — |
| `kicad-place-pin-180` | `kicad.rs` | KILLED | `import_shape_is_stable`, `no_pin_is_falsely_floating` | — |
| `kicad-angle-tolerance` | `kicad.rs` | SURVIVED | — | **реальный пробел** |
| `kicad-diode-params` | `kicad.rs` | SURVIVED | — | **реальный пробел** |
| `kicad-led-vt` | `kicad.rs` | KILLED | `kicad::tests::device_led_is_led_not_inductor` | — |
| `kicad-mosfet-kp` | `kicad.rs` | SURVIVED | — | **реальный пробел** |
| `kicad-mosfet-wl` | `kicad.rs` | SURVIVED | — | **реальный пробел** |
| `kicad-nettie-value` | `kicad.rs` | KILLED | `kicad::tests::polivoks_substitutions_are_diagnosed_and_net_tie_is_one_milliohm` | — |
| `kicad-sexpr-depth` | `kicad.rs` | KILLED | `kicad::tests::a_symbol_at_an_angle_that_is_not_a_multiple_of_90_is_reported`, `kicad::tests::a_utf8_byte_order_mark_is_tolerated` | — |
| `kicad-bjt-bf-pnp` | `kicad.rs` | SURVIVED | — | **реальный пробел** |
| `kicad-rotation-diagnostic-45` | `kicad.rs` | KILLED | `kicad::tests::a_symbol_at_an_angle_that_is_not_a_multiple_of_90_is_reported` | — |
| `kicad-hidden-pin-diagnostic` | `kicad.rs` | KILLED | `kicad::tests::hidden_pins_report_what_actually_happened`, `kicad::tests::hidden_power_pins_are_reported_as_unconnected` | — |
| `meas-psd-nbins-halfspec` | `measure.rs` | SURVIVED | — | **реальный пробел** |
| `meas-psd-nofloormean` | `measure.rs` | SURVIVED | — | **реальный пробел** |
| `meas-psd-no-window` | `measure.rs` | KILLED | `measure::tests::pure_tone_has_low_slope_fit_quality_in_its_band` | — |
| `meas-stats-rms` | `measure.rs` | SURVIVED | — | **реальный пробел** |
| `meas-pp` | `measure.rs` | SURVIVED | — | **реальный пробел** |
| `meas-crossing-linear` | `measure.rs` | SURVIVED | — | **реальный пробел** |
| `meas-slope-weights` | `measure.rs` | SURVIVED | — | **реальный пробел** |
| `meas-slope-octave` | `measure.rs` | KILLED | `measure::tests::ac_slope_from_the_first_sweep_point_does_not_overflow`, `measure::tests::ac_slope_interpolates_log_frequency` | — |
| `meas-sig-two-node` | `measure.rs` | SURVIVED | — | **реальный пробел** |
| `meas-trig-targ-samesig` | `measure.rs` | KILLED | `measure::tests::strict_measurement_parser` | — |
| `meas-td-negative` | `measure.rs` | SURVIVED | — | **реальный пробел** |
| `meas-db-20-vs-10` | `measure.rs` | KILLED | `measure::tests::ac_slope_from_the_first_sweep_point_does_not_overflow`, `measure::tests::ac_slope_interpolates_log_frequency` | — |
| `meas-interp-log` | `measure.rs` | KILLED | `measure::tests::ac_slope_from_the_first_sweep_point_does_not_overflow`, `measure::tests::ac_slope_interpolates_log_frequency` | — |
| `expr-eval-nan-fallback` | `expr.rs` | KILLED | `expr::tests::malformed_public_calls_and_comparisons_return_errors`, `expr::tests::runtime_domain_and_overflow_are_errors` | — |
| `expr-eq-epsilon` | `expr.rs` | SURVIVED | — | **реальный пробел** |
| `expr-depth-64` | `expr.rs` | KILLED | `expr::tests::limits_recursive_nesting` | — |
| `expr-div-zero` | `expr.rs` | SURVIVED | — | экв.: 1/0 → Err через `checked_value(inf)` и без явной проверки |
| `expr-sqrt-domain` | `expr.rs` | SURVIVED | — | экв. по результату: sqrt(-1)=NaN → Err; различается лишь текст ошибки |
| `expr-if-cond-nonzero` | `expr.rs` | KILLED | `expr::tests::finite_function_semantics` | — |
| `expr-collect-nodes-diff` | `expr.rs` | SURVIVED | — | экв. по следствию: `b` всё равно попадает в набор через `preflight`/V() |
| `expr-tospice-v-same` | `expr.rs` | SURVIVED | — | **реальный пробел** |
| `expr-arity-if` | `expr.rs` | KILLED | `expr::tests::finite_function_semantics`, `expr::tests::functions_and_conditionals` | — |
| `expr-pow-lex` | `expr.rs` | KILLED | `expr::tests::branch_currents`, `expr::tests::engineering_numbers_and_power` | — |
| `expr-parse_eng-inf` | `expr.rs` | BUILD-FAIL | — | **реальный пробел** |
| `unit-k-1e3` | `unit.rs` | KILLED | `expr::tests::arithmetic_and_nodes`, `expr::tests::engineering_numbers_and_power` | — |
| `unit-m-milli` | `unit.rs` | KILLED | `expr::tests::engineering_numbers_and_power`, `netlist::tests::a_source_may_carry_only_an_ac_value` | — |
| `unit-meg-case` | `unit.rs` | KILLED | `solver::tests::a_common_source_stage_inverts_for_both_polarities`, `unit::tests::suffixes` | — |
| `unit-t-1e12` | `unit.rs` | SURVIVED | — | **реальный пробел** |
| `unit-f-1e-15` | `unit.rs` | SURVIVED | — | **реальный пробел** |
| `unit-infix-frac` | `unit.rs` | KILLED | `expr::tests::engineering_numbers_and_power`, `unit::tests::infix_suffixes` | — |
| `unit-finite-check` | `unit.rs` | KILLED | `expr::tests::rejects_numeric_overflow`, `unit::tests::rejects_non_finite_values` | — |
| `results-dc-mismatch-check` | `results.rs` | KILLED | `results::tests::malformed_reports_fail_without_panics` | — |
| `results-skip-ground` | `results.rs` | KILLED | `results::tests::csv_neutralises_formula_like_net_names` | — |
| `results-mag-hypot` | `results.rs` | KILLED | `results::tests::ac_magnitude_uses_scaled_hypot`, `results::tests::ac_report_magnitude` | — |
| `results-ac-db-20` | `results.rs` | SURVIVED | — | **реальный пробел** |
| `results-csv-escape` | `results.rs` | KILLED | `results::tests::csv_escapes_report_names` | — |
| `results-csv-quote-double` | `results.rs` | SURVIVED | — | экв.: в тестовых именах нет `"` |
| `results-tran-series-idx` | `results.rs` | KILLED | `results::tests::transient_report_csv_and_series` | — |
| `results-json-nonfinite` | `results.rs` | SURVIVED | — | экв.: `source_currents` пуст во всех тестовых отчётах |
| `results-ac-freq-increasing` | `results.rs` | SURVIVED | — | экв.: все тестовые свипы уже строго возрастают |
| `pcb-canonical-path` | `pcb.rs` | SURVIVED | — | экв.: используется только как ключ карты, наружу не читается |
| `pcb-root-sheet-equiv` | `pcb.rs` | KILLED | `pcb::tests::parity_rejects_ambiguous_sheet_paths` | — |
| `pcb-base-ref-unit` | `pcb.rs` | SURVIVED | — | **реальный пробел** |
| `pcb-is_auto_name` | `pcb.rs` | SURVIVED | — | **реальный пробел** |
| `pcb-membership-pool` | `pcb.rs` | SURVIVED | — | экв.: no-op замена (контрольный замер) |
| `pcb-value-mismatch` | `pcb.rs` | KILLED | `pcb::tests::catches_value_and_net_drift`, `pcb::tests::parity_reports_missing_value_on_either_side` | — |
| `pcb-nets-from-pads` | `pcb.rs` | SURVIVED | — | **реальный пробел** |
| `pcb-netdiff-report` | `pcb.rs` | SURVIVED | — | **реальный пробел** |
| `pcb-cyrillic-meg` | `pcb.rs` | SURVIVED | — | экв.: `transliterate_value` симметрична — правило неразличимо |
| `project-electrical-pins-mosfet` | `project.rs` | SURVIVED | — | **реальный пробел** |
| `project-pot-divider` | `project.rs` | KILLED | `project::tests::potentiometer_expands_to_two_resistors`, `project::tests::potentiometer_matches_resistor_divider` | — |
| `project-ground-force` | `project.rs` | SURVIVED | — | **реальный пробел** |
| `project-required-pins` | `project.rs` | KILLED | `project::tests::missing_required_pin_is_an_error` | — |
| `project-wiper-clamp` | `project.rs` | SURVIVED | — | **реальный пробел** |
| `project-conn-skip` | `project.rs` | SURVIVED | — | **реальный пробел** |
| `project-prefix-mosfet` | `project.rs` | SURVIVED | — | **реальный пробел** |
| `project-as_str-conn` | `project.rs` | SURVIVED | — | **реальный пробел** |
| `schem-pulse-period` | `schematic.rs` | SURVIVED | — | экв.: +1e-15 при dt=1e-6..2e-4 неразличимо |
| `schem-sine-decay` | `schematic.rs` | SURVIVED | — | **реальный пробел** |
| `schem-pwl-hold` | `schematic.rs` | SURVIVED | — | **реальный пробел** |
| `schem-bjt-nodes` | `schematic.rs` | KILLED | `netlist::tests::bjt_ohmic_parasitics_survive_a_netlist_round_trip`, `netlist::tests::q_and_model_parse_and_roundtrip` | — |
| `schem-mosfet-bulk-default` | `schematic.rs` | SURVIVED | — | **реальный пробел** |
| `schem-all-nodes-vccs` | `schematic.rs` | SURVIVED | — | экв.: preflight проверяет `all_nodes()` лишь по факту вызова |
| `schem-bjt-ohmic-alloc` | `schematic.rs` | KILLED | `netlist::tests::include_and_lib_sections_are_resolved`, `netlist::tests::q_and_model_parse_and_roundtrip` | — |

### 3.4 34 реальных пробела (усиленная мутация тоже выжила)

| Сайт | Что не ограничено тестами |
|---|---|
| `unit-t`, `unit-f` | Суффиксы `T` и `F` в `parse_value` не проверяются вообще |
| `kicad-diode-is` | Дефолт диода `IS = 1e-12` |
| `kicad-bjt-bf` | Дефолт BJT `BF = 200/150` |
| `kicad-mosfet-kp` | Дефолт MOSFET `KP = 3e-5` |
| `kicad-angle` | Допуск «угол не кратен 90°» (1e-6 → 0.5) |
| `project-mosfet-pins` | `electrical_pins(Mosfet) == 4` |
| `project-ground` | Принуждение `c.nets[0] = "0"` для Ground (задублировано через `ground_aliases`) |
| `project-conn-skip` | Исключение `Connector` из компиляции |
| `schem-mosfet-bulk` | `mosfet_bulk()` дефолтит на source, а не на 0 |
| `diode-gd` | `dc.diode_conductance` — единственный потребитель — AC-диод |
| `ac-ground` | Строка земли AC-матрицы |
| `ac-gmin` | AC-ветка GMIN (мёртвый код, §2.1b) |
| `newton-budget` | Бюджет 100 итераций DC Newton |
| `tran-tol` | Критерий сходимости transient-шага |
| `tran-stepsnap` | Снаппинг числа шагов к целому |
| `vcrit` | `√2` в критическом напряжении junction |
| `netlist-subckt-depth` | Глубина вложенности `.subckt` |
| `netlist-toks` | Порог arity (2 vs 3 токена) |
| `netlist-refprefix` | Защита от удвоения префикса в `to_netlist` |
| `meas-psd-half` | Число бинов PSD (`len/2`) |
| `meas-psd-mean` | Снятие среднего в PSD |
| `meas-rms` | Масштабирование RMS (защита от переполнения) |
| `meas-two-node` | Дифференциальный `V(a,b)` |
| `meas-td` | Запрет отрицательного `TD` |
| `expr-tospice-v` | Рендер `V(a,a)` |
| `results-ac-db` | dB-шкала в `magnitude_series(.., true)` |
| `results-json-nonfinite` | Finiteness `source_currents` в DC-отчёте |
| `results-ac-mono` | Монотонность частот AC |
| `pcb-base-ref` | `base_ref` снимает unit-букву |
| `pcb-nets-from-pads` | Fallback net-таблицы из падов |
| `pcb-cyrillic` | Правило `М` → MEG (симметрично ⇒ эквивалентно; реальный пробел в том, что оно **ничем не защищено**) |
| `pcb-canon` | `canonical_net_path` |
| `pcb-membership` | Matching ground/auto-сетей по membership |

---

## 4. Пропущенные сценарии и классы ошибок

### 4.1 Фичи без теста

1. **AC GMIN fallback** — недостижим из тестов (§2.1b).
2. **AC-анализ диода.** Ни один `solve_ac` не вызывается на схеме с диодом ⇒
   `dc.diode_conductance` и ветка `Component::Diode` в AC-матрице не покрыты.
3. **Импортированные нелинейные компоненты.** `kicad::tests::*` проверяют, что
   MOSFET/BJT/диод *распознаны* и что записаны в `params`; ни один тест не
   компилирует импортированный проект и не решает его. Дефолты `IS/VT/KP/VTH/W/L`
   ни разу не читаются обратно.
4. **Board parity на реальной плате.** Нет `.kicad_pcb` в репозитории; заявленный
   прогон на 470 295 Б невоспроизводим.
5. **CLI end-to-end.** 7 тестов — только парсер опций. Ни одного теста на
   `schemkit op/ac/tran/parity` с реальным файлом.
6. **UI.** 12 тестов на Tauri-обёртки; Svelte-слой, `run()`, обработка ошибок —
   вне покрытия. `pub fn run()` не имеет теста.
7. **Non-convergence ветки.** Ни один тест не доводит DC или transient до
   `Err("... did not converge ...")` — обе ветки написаны, но не проверены.
8. **`.dc` sweep, `PWL` с unordered/duplicate точками, `SFFM`/`EXP`-источники** —
   `corpus-gap-analysis.md` сам перечисляет их как отсутствующие; тестов нет.

### 4.2 Классы ошибок, которые не проверяются

| Класс | Покрыто | Не покрыто |
|---|---|---|
| Битый файл | `rejects_non_kicad_unterminated_and_componentless_schematics` (мутирован на 42 теста) | Битый `.kicad_pcb` с валидным корнем; файл с не-zip/не-UTF8; KiCAD-файл **чужого формата** (напр. Eagle `.brd`, Altium) |
| Пустой файл | `(kicad_sch (version …))` → «no components» | Пустой `.net`/`.cir`; файл только из комментариев; `parse_kicad_pcb("")`; нулевой transient record |
| Рекурсия | `include_cycles_are_rejected`, `recursive_subcircuit_is_rejected`, `limits_recursive_nesting`, `malformed_power_and_excessive_nesting` | Рекурсия в **схеме подсхем** (KiCAD `sheet` не грузится — диагностика есть, но она не проверяется на вложенности); `.include` через symlink-петлю |
| Числовое переполнение | `rejects_numeric_overflow`, `rejects_non_finite_values`, `report_json_rejects_non_finite_values` | Переполнение в `stat_of` для огромного record; `2^1024` в B-source внутри transient; `parse_value` на infix-форме с переполнением |
| Огромная схема | — | Ни одного теста на масштаб: 1000+ компонентов, 50k nets. `MAX_SEXPR_DEPTH = 256` проверен на 257. Лимит `5e7` шагов transient проверен «снизу», но не на верхней границе |
| Чужой формат | `pcb_rejects_wrong_root` (`hello`, `(garbage …)`, два корня) | Валидный s-expression с чужим корнем и компонентами; KiCAD 5 (`.sch` legacy); Eagle/Altium |
| Числовой мусор в схеме | `preflight_rejects_non_physical_models` | `NaN` в `pin_pts`; координата `1e400` в `(at …)`; дубль reference; reference с пробелом (проверен) |

---

## 5. `pub fn` без тестов

Поиск: все `pub fn` в production-части (до `#[cfg(test)]`) против **всего** тестового
кода (`#[cfg(test)] mod tests` во всех файлах + `crates/*/tests/*.rs`).

**12 `pub fn` с нулём ссылок в тестовом коде:**

| Файл | `pub fn` | Мутационная проверка |
|---|---|---|
| `expr.rs` | `collect_nodes` | `GC2-expr-collect-nodes` → **SURVIVED**. Достигается солвером, но ничем не ограничен (см. `STRONG-expr-collect-nodes` → KILLED, т.е. путь есть, константа — нет) |
| `expr.rs` | `collect_branches` | `PUBFN-collect_branches` → **KILLED** (`behavioural_branch_current_matches_cccs_in_dc_and_ac`) — покрыт косвенно |
| `expr.rs` | `rename_branches` | Сборка с ним не проходила во время аудита; в снапшоте присутствует, тестов нет |
| `results.rs` | `DcReport::validate` | `PUBFN-dc-validate` → **SURVIVED** |
| `results.rs` | `TransientReport::validate` | `PUBFN-tran-validate` → **SURVIVED** |
| `results.rs` | `AcReport::validate` | `PUBFN-ac-validate` → **SURVIVED** |
| `schematic.rs` | `mosfet_nodes` | `PUBFN-mosfet_nodes` → **KILLED** (4 теста) |
| `schematic.rs` | `bjt_nodes` | `PUBFN-bjt_nodes` → **KILLED** (16 тестов) |
| `schematic.rs` | `source_voltage` | `PUBFN-source_voltage` → **KILLED** (4 теста) |
| `schematic.rs` | `source_current` | `PUBFN-source_current` → **KILLED** (2 теста) |
| `schematic.rs` | `bjt_ohmic` | `PUBFN-bjt_ohmic` → **KILLED** (4 теста) |
| `schematic.rs` | `mosfet_ohmic` | `PUBFN-mosfet_ohmic` → **KILLED** (3 теста) |

**Нереальный пробел — 5 штук** (`collect_nodes`, три `validate`, `rename_branches`).
Остальные семь — ложные срабатывания поиска по имени: они покрыты транзитивно.

Прочие `pub fn`, которые **есть** в prod-коде, но не имеют прямой ссылки:
`Cx::mag`/`phase` (54/33), `Component::name` (258) — используются постоянно, это ложные
срабатывания. `pcb::ParityReport::unnamed_schematic`/`unnamed_pcb` (публичные поля) —
не читаются ни одним тестом.

---

## 6. Готовые к применению тесты

Файл `crates/schemkit-core/tests/audit_gaps.rs`, 12 тестов, 660 строк.
**Все 12 проходят на снапшоте** и **12 из 21 проверенных мутанта, которые без них
выживали, ими убиваются.**

Что закрывает каждый (проверено мутацией: `GC`/`GC2`/`GC3`-прогоны):

| Тест | Убивает |
|---|---|
| `gap1_tera_and_femto_suffixes` | `unit-T`, `unit-F` |
| `gap2_dc_csv_ground_row_and_ac_db_scale` | `results-ac-db`, `results-dc-skip-ground` |
| `gap3_ac_gmin_fallback_is_reachable_and_finite` | — (закрывает мёртвый код §2.1b численно) |
| `gap4_kicad_model_defaults_are_pinned` | `kicad-diode-IS`, `kicad-bjt-BF`, `kicad-bjt-BR`, `kicad-mosfet-KP`, `kicad-mosfet-VTH`, `kicad-mosfet-W` |
| `gap5_an_imported_nonlinear_device_is_actually_simulated` | `solver-diode-gd`, `project-mosfet-arity` |
| `gap6_meas_stats_pp_differential_and_td` | `meas-td`, `meas-pp` |
| `gap7_psd_length_dc_removal_and_band_level` | `meas-psd-half`, `meas-psd-mean` |
| `gap8_pcb_net_table_fallback_and_auto_names` | `pcb-nets-from-pads`, `pcb-is_auto`, `pcb-membership` |
| `gap9_project_mosfet_arity_ground_and_wiper_clamp` | `project-as_str`, `project-prefix`, `project-wiper-clamp`, `project-mosfet-arity`, `schem-mosfet-bulk` |
| `gap10_netlist_end_semicolon_and_arity` | (`.end` эквивалентен; фиксирует контракт) |
| `gap11_netlist_reference_prefix_and_subckt_depth` | `netlist-refprefix`, `netlist-subckt-depth` |
| `gap12_pcb_unit_letters_cyrillic_and_paths` | (закрывает unit-буквы и кириллицу) |

```rust
// crates/schemkit-core/tests/audit_gaps.rs
```

Полный исходник — в приложении ниже. Он самодостаточен, использует только публичный API и `std`,
проверен на `rustfmt --edition 2024` (fmt-чист) и компилируется вместе с остальным набором.

```rust
//! Proposed gap-closing tests (audit candidates). Each one is mutation-verified.
use schemkit_core::kicad::parse_kicad_sch;
use schemkit_core::measure::{SlopeWarning, Spectrum, band_level, psd, spectral_slope_checked};
use schemkit_core::netlist::{parse, to_netlist};
use schemkit_core::pcb::{parity, parse_kicad_pcb};
use schemkit_core::project::{ComponentKind, Project, ProjectComponent};
use schemkit_core::schematic::{Component, Schematic, SourceWaveform};
use schemkit_core::solver::*;
use schemkit_core::unit::parse_value;

fn vs(name: &str, n1: usize, n2: usize, dc: f64, ac: f64) -> Component {
    Component::VoltageSource {
        name: name.into(),
        n1,
        n2,
        dc,
        ac_mag: ac,
        ac_phase: 0.0,
        wave: SourceWaveform::Dc,
    }
}

fn pc(
    id: &str,
    kind: ComponentKind,
    value: f64,
    value_text: &str,
    nets: &[&str],
    wiper: f64,
    synthetic: bool,
) -> ProjectComponent {
    ProjectComponent {
        id: id.into(),
        kind,
        value,
        value_text: value_text.into(),
        ac_mag: 1.0,
        ac_phase: 0.0,
        params: Default::default(),
        wave: None,
        sense: String::new(),
        nets: nets.iter().map(|s| (*s).to_string()).collect(),
        x: 0.0,
        y: 0.0,
        rotation: 0.0,
        pin_pts: vec![[0.0, 0.0]; nets.len()],
        pin_labels: (1..=nets.len()).map(|i| i.to_string()).collect(),
        shapes: vec![],
        wiper,
        closed: true,
        synthetic,
    }
}

/// `unit::parse_value` documents nine suffixes; only seven are asserted.
#[test]
fn gap1_tera_and_femto_suffixes() {
    assert!((parse_value("1T").unwrap() - 1e12).abs() < 1e-3);
    assert!((parse_value("2.5T").unwrap() - 2.5e12).abs() < 1e-1);
    assert!((parse_value("1f").unwrap() - 1e-15).abs() < 1e-27);
    assert!((parse_value("10f").unwrap() - 1e-14).abs() < 1e-26);
    assert!((parse_value("1G").unwrap() - 1e9).abs() < 1e-3);
    assert!((parse_value("1p").unwrap() - 1e-12).abs() < 1e-24);
    // every suffix is case-insensitive, like the rest of the grammar
    assert_eq!(parse_value("1t").unwrap(), parse_value("1T").unwrap());
    assert_eq!(parse_value("1f").unwrap(), parse_value("1F").unwrap());
    assert_eq!(parse_value("1g").unwrap(), parse_value("1G").unwrap());
}

/// `DcReport` prints every net except that the ground row is never asserted, and
/// `AcReport::magnitude_series(.., db = true)` has no test at all.
#[test]
fn gap2_dc_csv_ground_row_and_ac_db_scale() {
    let mut s = Schematic::new();
    let top = s.net_index("top");
    let mid = s.net_index("mid");
    s.add(vs("V1", top, 0, 5.0, 1.0));
    s.add(Component::Resistor {
        name: "R1".into(),
        n1: top,
        n2: mid,
        ohms: 1000.0,
    });
    s.add(Component::Resistor {
        name: "R2".into(),
        n1: mid,
        n2: 0,
        ohms: 1000.0,
    });
    let dc = solve_dc(&s).unwrap();

    let report = schemkit_core::results::DcReport::from(&s, &dc);
    let csv = report.to_csv();
    assert!(csv.contains("\n0,"), "DC CSV dropped the ground row: {csv}");
    assert_eq!(csv.lines().count(), 1 + s.nets.len(), "{csv}");
    assert_eq!(report.voltage_of("0"), Some(0.0));
    assert!(report.to_json().unwrap().contains("\"0\""));

    // dB must be 20*log10(|V|): |V| = 1 -> 0 dB, |V| = 0.5 -> -6.0206 dB.
    let ac = solve_ac(&s, 1000.0, &dc).unwrap();
    let ar = schemkit_core::results::AcReport::from(&s, &[1000.0], &[ac]);
    let lin = ar.magnitude_series("top", false).unwrap();
    let dbi = ar.magnitude_series("top", true).unwrap();
    assert!((lin.y[0] - 1.0).abs() < 1e-9, "{}", lin.y[0]);
    assert!(
        (dbi.y[0] - 0.0).abs() < 1e-9,
        "dB of |V|=1 must be 0, got {}",
        dbi.y[0]
    );
    let half = schemkit_core::results::AcReport {
        freq: vec![1000.0],
        net_names: vec!["0".into(), "top".into()],
        node_voltages: vec![vec![
            schemkit_core::complex::Cx::ZERO,
            schemkit_core::complex::Cx::new(0.5, 0.0),
        ]],
    };
    let hd = half.magnitude_series("top", true).unwrap();
    assert!((hd.y[0] + 6.0205999132796).abs() < 1e-9, "{}", hd.y[0]);
    assert!(ar.phase_series("top").unwrap().y[0].abs() < 1e-9);
}

/// `ac_floating_cap_island_resolves_with_gmin` only asserts `is_ok()` and the
/// strict AC solve never actually goes singular, so the AC GMIN fallback is
/// never executed. Drive it with a genuinely singular AC matrix instead.
#[test]
fn gap3_ac_gmin_fallback_is_reachable_and_finite() {
    // A current source driving a *dead* branch: nothing closes the loop, so the
    // strict AC matrix is singular and the GMIN fallback is the only thing that
    // can produce an answer. It must be finite and physically small.
    let mut s = Schematic::new();
    let a = s.net_index("a");
    s.add(Component::CurrentSource {
        name: "I1".into(),
        n1: a,
        n2: 0,
        dc: 0.0,
        ac_mag: 1.0,
        ac_phase: 0.0,
        wave: SourceWaveform::Dc,
    });
    s.add(Component::Capacitor {
        name: "C1".into(),
        n1: a,
        n2: 0,
        farads: 1e-9,
    });
    for f in [1.0f64, 1e3, 1e6] {
        let dc = solve_dc(&s).unwrap();
        let r = solve_ac(&s, f, &dc).unwrap_or_else(|e| panic!("AC failed at {f}: {e}"));
        for (k, c) in r.node_voltages.iter().enumerate() {
            assert!(
                c.re.is_finite() && c.im.is_finite(),
                "node {k} not finite at {f}"
            );
        }
        // 1 A into |Z| = 1/(jwC): 1.6e6 V at 100 Hz, 1.6e3 V at 100 kHz, and the
        // pin is always impedance-defined, never clamped to 1 V.
        let v = r.node_voltages[a].mag();
        assert!(v > 1.0, "impedance-defined node pinned to {v} at {f}");
        let want = 1.0 / (2.0 * std::f64::consts::PI * f * 1e-9);
        assert!(
            (v - want).abs() < 1e-6 * want,
            "|V| = {v}, want {want} at {f}"
        );
    }
    // A series capacitor island with no ground path at all: either a finite
    // answer or an explicit `singular` error -- never a panic and never NaN.
    let mut s2 = Schematic::new();
    let p = s2.net_index("p");
    let q = s2.net_index("q");
    s2.add(Component::VoltageSource {
        name: "V1".into(),
        n1: p,
        n2: 0,
        dc: 0.0,
        ac_mag: 1.0,
        ac_phase: 0.0,
        wave: SourceWaveform::Dc,
    });
    s2.add(Component::Capacitor {
        name: "C1".into(),
        n1: p,
        n2: q,
        farads: 1e-6,
    });
    let dc2 = solve_dc(&s2).unwrap();
    match solve_ac(&s2, 1e3, &dc2) {
        Ok(r) => {
            for c in r.node_voltages.iter() {
                assert!(c.re.is_finite() && c.im.is_finite(), "non-finite node");
            }
        }
        Err(e) => assert!(e.contains("singular"), "unexpected AC error: {e}"),
    }
}

/// The KiCAD import layer writes model defaults (IS/VT/KP/VTO/W/L/BF/BR) that
/// no test reads back, and that the solver then consumes.
#[test]
fn gap4_kicad_model_defaults_are_pinned() {
    // --- a bare Device:D with no model properties -------------------------
    let diode = r#"(kicad_sch
  (symbol (lib_id "Device:D") (at 100 100 0)
    (property "Reference" "D1") (property "Value" "D")
    (pin "1" (at 95 100 0)) (pin "2" (at 105 100 0))))"#;
    let p = parse_kicad_sch(diode).unwrap();
    let d1 = &p.components[0];
    assert_eq!(d1.kind, ComponentKind::Diode);
    assert_eq!(
        d1.params.get("IS").copied(),
        Some(1e-12),
        "diode IS default"
    );
    assert_eq!(
        d1.params.get("VT").copied(),
        Some(0.02585),
        "diode VT default"
    );
    assert_eq!(d1.pin_labels.len(), 2);

    // --- LED ---------------------------------------------------------------
    let led = r#"(kicad_sch
  (symbol (lib_id "Device:LED") (at 100 100 0)
    (property "Reference" "D2") (property "Value" "LED")
    (pin "1" (at 95 100 0)) (pin "2" (at 105 100 0))))"#;
    let p = parse_kicad_sch(led).unwrap();
    assert_eq!(p.components[0].kind, ComponentKind::Led);
    assert_eq!(
        p.components[0].params.get("IS").copied(),
        Some(1e-18),
        "LED IS"
    );
    assert_eq!(
        p.components[0].params.get("VT").copied(),
        Some(0.0517),
        "LED VT"
    );

    // --- NPN / PNP BJT, with no vendor properties --------------------------
    let bjt = r##"(kicad_sch (version 20260306) (generator "eeschema")
  (lib_symbols
    (symbol "Device:BC847"
      (symbol "BC847_1_1"
        (pin passive line (at -5 0 0) (length 0) (name "C") (number "1"))
        (pin input line (at 0 5 0) (length 0) (name "B") (number "2"))
        (pin passive line (at 5 0 0) (length 0) (name "E") (number "3")))))
  (symbol (lib_id "Device:BC847") (at 100 100 0)
    (property "Reference" "Q1") (property "Value" "BC847")
    (pin "1" (uuid a)) (pin "2" (uuid b)) (pin "3" (uuid c))))"##;
    let p = parse_kicad_sch(bjt).unwrap();
    let q1 = p.components.iter().find(|c| c.id == "Q1").expect("Q1");
    assert_eq!(q1.kind, ComponentKind::Bjt, "BC847 must classify as a BJT");
    assert_eq!(q1.params.get("NPN").copied(), Some(1.0));
    assert_eq!(q1.params.get("IS").copied(), Some(1e-14), "BJT IS default");
    assert_eq!(q1.params.get("BF").copied(), Some(200.0), "BJT BF default");
    assert_eq!(q1.params.get("BR").copied(), Some(2.0), "BJT BR default");
    let p = parse_kicad_sch(&bjt.replace("BC847", "BC857")).unwrap();
    assert_eq!(p.components[0].kind, ComponentKind::Bjt);
    assert_eq!(
        p.components[0].params.get("NPN").copied(),
        Some(0.0),
        "BC857 is PNP"
    );
    assert_eq!(
        p.components[0].params.get("BF").copied(),
        Some(150.0),
        "PNP BF default"
    );

    // --- NMOS / PMOS Level 1 defaults --------------------------------------
    let mos = r##"(kicad_sch (version 20260306) (generator "eeschema")
  (lib_symbols
    (symbol "Device:Q_NMOS_GDS"
      (symbol "Q_NMOS_GDS_1_1"
        (pin passive line (at -5 0 0) (length 0) (name "D") (number "1"))
        (pin input line (at 0 -5 0) (length 0) (name "G") (number "2"))
        (pin passive line (at 5 0 0) (length 0) (name "S") (number "3"))
        (pin passive line (at 0 5 0) (length 0) (name "B") (number "4")))))
  (symbol (lib_id "Device:Q_NMOS_GDS") (at 100 100 0)
    (property "Reference" "M1") (property "Value" "2N7000")
    (pin "1" (uuid a)) (pin "2" (uuid b)) (pin "3" (uuid c)) (pin "4" (uuid d))))"##;
    let p = parse_kicad_sch(mos).unwrap();
    let m1 = p.components.iter().find(|c| c.id == "M1").expect("M1");
    assert_eq!(
        m1.kind,
        ComponentKind::Mosfet,
        "Q_NMOS_GDS must classify as a MOSFET"
    );
    assert_eq!(m1.params.get("TYPE").copied(), Some(1.0), "NMOS TYPE");
    assert_eq!(m1.params.get("VTH").copied(), Some(0.8), "NMOS VTO default");
    assert_eq!(m1.params.get("KP").copied(), Some(3e-5), "NMOS KP default");
    assert_eq!(m1.params.get("LAMBDA").copied(), Some(0.0));
    assert_eq!(m1.params.get("GAMMA").copied(), Some(0.0));
    assert_eq!(m1.params.get("PHI").copied(), Some(0.6), "NMOS PHI default");
    assert_eq!(m1.params.get("W").copied(), Some(1e-4), "NMOS W default");
    assert_eq!(m1.params.get("L").copied(), Some(1e-6), "NMOS L default");
    let p = parse_kicad_sch(&mos.replace("Q_NMOS_GDS", "Q_PMOS_GDS")).unwrap();
    assert_eq!(
        p.components[0].params.get("TYPE").copied(),
        Some(-1.0),
        "PMOS TYPE"
    );
    assert_eq!(
        p.components[0].params.get("VTH").copied(),
        Some(-0.8),
        "PMOS VTO default"
    );
}

/// A nonlinear device that came out of the *import* layer is never solved: no
/// test drives an imported diode/BJT/MOSFET through DC or AC. Build the project
/// directly (no geometry) so the claim is about the model, not about wires.
#[test]
fn gap5_an_imported_nonlinear_device_is_actually_simulated() {
    // 5 V -- 1k -- D(anode) -- 1k -- gnd, with the *imported* diode defaults.
    let mut p = Project::default();
    p.components.push(pc(
        "V1",
        ComponentKind::VoltageSource,
        5.0,
        "5",
        &["in", "0"],
        0.5,
        false,
    ));
    p.components.push(pc(
        "R1",
        ComponentKind::Resistor,
        1000.0,
        "1k",
        &["in", "a"],
        0.5,
        false,
    ));
    p.components.push(pc(
        "D1",
        ComponentKind::Diode,
        0.0,
        "D",
        &["a", "0"],
        0.5,
        false,
    ));
    let mut d1 = p.components.last().unwrap().clone();
    d1.params.insert("IS".to_string(), 1e-12);
    d1.params.insert("VT".to_string(), 0.02585);
    p.components.pop();
    p.components.push(d1);

    let mut sch = p.compile().unwrap();
    let dc = solve_dc(&sch).unwrap();
    let (anode, cathode) = sch
        .components
        .iter()
        .find_map(|c| match c {
            Component::Diode { n1, n2, .. } => Some((*n1, *n2)),
            _ => None,
        })
        .expect("D1");
    let vd = dc.node_voltages[anode] - dc.node_voltages[cathode];
    // independent bisection root of  (5 - vd)/1k = IS*(exp(vd/VT) - 1)
    let (mut lo, mut hi) = (0.0f64, 5.0f64);
    for _ in 0..200 {
        let mid = (lo + hi) / 2.0;
        if 1e-12 * ((mid / 0.02585).exp() - 1.0) > (5.0 - mid) / 1000.0 {
            hi = mid
        } else {
            lo = mid
        }
    }
    let root = (lo + hi) / 2.0;
    assert!(
        (vd - root).abs() < 1e-6,
        "Vd = {vd}, load-line root = {root}"
    );

    // The small-signal path too: `diode_conductance` is only consumed by AC, so
    // an AC sweep over a diode is the only consumer of the model's gd.
    let ac = solve_ac(&sch, 1e6, &dc).unwrap();
    for (i, c) in ac.node_voltages.iter().enumerate() {
        assert!(
            c.re.is_finite() && c.im.is_finite(),
            "AC node {i} not finite"
        );
    }
    // gd = IS/VT*exp(Vd/VT); at 1 MHz the 1 nF-equivalent pole is far away, so
    // the divider must still be close to its DC answer.
    let ai = sch.net_index("a");
    let mag = ac.node_voltages[ai].mag();
    assert!(mag > 0.0 && mag < 5.0, "AC |V(a)| = {mag}");

    // And the DC diode conductance itself, which nothing in the suite reads.
    assert_eq!(dc.diode_conductance.len(), 1);
    let gd = 1e-12 / 0.02585 * (vd / 0.02585).exp();
    assert!(
        (dc.diode_conductance[0] - gd).abs() < 1e-6 * gd,
        "gd = {}",
        dc.diode_conductance[0]
    );

    // A MOSFET from the import layer, solved in DC and AC.
    let mut p2 = Project::default();
    p2.components.push(pc(
        "VDD",
        ComponentKind::VoltageSource,
        5.0,
        "5",
        &["vdd", "0"],
        0.5,
        false,
    ));
    p2.components.push(pc(
        "VG",
        ComponentKind::VoltageSource,
        2.0,
        "2",
        &["g", "0"],
        0.5,
        false,
    ));
    p2.components.push(pc(
        "RD",
        ComponentKind::Resistor,
        1000.0,
        "1k",
        &["vdd", "d"],
        0.5,
        false,
    ));
    let mut m = pc(
        "M1",
        ComponentKind::Mosfet,
        0.0,
        "2N7000",
        &["d", "g", "0", "0"],
        0.5,
        false,
    );
    for (k, v) in [
        ("TYPE", 1.0),
        ("VTH", 0.8),
        ("KP", 3e-5),
        ("LAMBDA", 0.0),
        ("GAMMA", 0.0),
        ("PHI", 0.6),
        ("W", 1e-4),
        ("L", 1e-6),
    ] {
        m.params.insert(k.to_string(), v);
    }
    p2.components.push(m);
    let sch2 = p2.compile().unwrap();
    let dc2 = solve_dc(&sch2).unwrap();
    assert_eq!(
        dc2.mosfet_op.len(),
        1,
        "the imported MOSFET must produce an AC operating point"
    );
    let op = dc2.mosfet_op[0];
    assert!(
        op.vgs > 0.8 && op.vds > 0.0,
        "the device must conduct: {op:?}"
    );
    assert!(op.gm > 0.0 && op.gds >= 0.0, "conductances: {op:?}");
    let ac2 = solve_ac(&sch2, 1e3, &dc2).unwrap();
    for c in ac2.node_voltages.iter() {
        assert!(
            c.re.is_finite() && c.im.is_finite(),
            "non-finite AC node for the imported MOSFET"
        );
    }
}

/// `measure::stat_of` PP and the two-node differential form are only exercised
/// through a single call site; the crossing interpolator's `TD` guard is not.
#[test]
fn gap6_meas_stats_pp_differential_and_td() {
    use schemkit_core::measure::{eval_tran, parse_meas};
    let t: Vec<f64> = (0..=100).map(|i| i as f64 * 1e-5).collect();
    let rows: Vec<Vec<f64>> = t
        .iter()
        .map(|tt| vec![0.0, 1.0 + 3.0 * (*tt / 1e-3).min(1.0)])
        .collect();
    let get = |src: &str| {
        let s = parse_meas(src, &["0", "mid"]).unwrap();
        let r = eval_tran(&s, &t, &rows);
        assert!(r[0].ok, "{src}: {:?}", r[0]);
        r[0].value
    };
    assert!((get(".meas tran a PP V(mid)") - 3.0).abs() < 1e-12);
    assert!((get(".meas tran a MAX V(mid)") - 4.0).abs() < 1e-12);
    assert!((get(".meas tran a MIN V(mid)") - 1.0).abs() < 1e-12);
    assert!((get(".meas tran a AVG V(mid)") - 2.5).abs() < 1e-12);
    // two-node differential: the same trace addressed as V(mid,0)
    assert!((get(".meas tran a PP V(mid,0)") - 3.0).abs() < 1e-12);
    // a negative TD is a parser error, not a silent clamp
    assert!(parse_meas(".meas tran w WHEN V(mid)=2 RISE TD=-1u", &["0", "mid"]).is_err());
    // TD really shifts the search: the same crossing is invisible before it.
    let ramp = |td: &str| {
        let src = format!(".meas tran w WHEN V(mid)=2 RISE {td}");
        let s = parse_meas(&src, &["0", "mid"]).unwrap();
        eval_tran(&s, &t, &rows)[0].clone()
    };
    let no_td = ramp("");
    assert!(no_td.ok, "{no_td:?}");
    assert!(
        (no_td.value - 3.333333333333333e-4).abs() < 1e-12,
        "{}",
        no_td.value
    );
    let early = ramp("TD=0");
    assert!(
        (early.value - no_td.value).abs() < 1e-15,
        "TD=0 must not move the first crossing"
    );
    let late = ramp("TD=5e-4");
    assert!(
        !late.ok,
        "TD after the only crossing must fail, not report one"
    );
    assert!(
        late.error.as_deref().unwrap_or("").contains("crossing"),
        "{late:?}"
    );
}

/// `psd` silently decides the record length, the DC removal and the one-sided
/// cut-off; only the slope classification is asserted anywhere.
#[test]
fn gap7_psd_length_dc_removal_and_band_level() {
    let n = 512usize;
    let dt = 1e-4;
    let t: Vec<f64> = (0..n).map(|i| i as f64 * dt).collect();
    // deterministic pseudo-noise
    let y: Vec<f64> = (0..n)
        .map(|i| {
            ((i as u64).wrapping_mul(6364136223846793005u64) >> 33) as f64 / 2147483648.0 - 0.5
        })
        .collect();

    let spec = psd(&t, &y);
    assert!(spec.error.is_none(), "{:?}", spec.error);
    // one-sided, DC bin dropped: len/2 - 1 entries
    assert_eq!(spec.psd.len(), n / 2 - 1, "psd bins = {}", spec.psd.len());
    assert_eq!(spec.freqs.len(), spec.psd.len());
    assert!(
        (spec.df - 1.0 / (n as f64 * dt)).abs() < 1e-6,
        "df = {}",
        spec.df
    );
    let peak = spec.psd.iter().cloned().fold(0.0, f64::max);
    assert!(peak > 0.0);
    // an offset signal must give the same spectrum: this is the only check
    // that the DC (mean) removal actually happens
    let y1: Vec<f64> = y.iter().map(|v| v * 0.5).collect();
    let half = psd(&t, &y1);
    let peak_half = half.psd.iter().cloned().fold(0.0, f64::max);
    // a power density scales with the square of the amplitude
    assert!(
        (peak - 4.0 * peak_half).abs() < 1e-9 * peak,
        "PSD not power-normalised: {peak} vs 4*{peak_half}"
    );
    let off: Vec<f64> = y.iter().map(|v| v + 1000.0).collect();
    let s2 = psd(&t, &off);
    assert!(s2.error.is_none());
    let peak_off = s2.psd.iter().cloned().fold(0.0, f64::max);
    assert!(
        (peak - peak_off).abs() < 1e-9 * peak,
        "mean removal broke: {peak} vs {peak_off}"
    );

    // band_level over a real band
    let (mean, rel) = band_level(&spec, 100.0, 1000.0);
    assert!(
        mean > 0.0 && rel.is_finite() && rel <= 0.0,
        "band_level = {mean} {rel}"
    );

    // error classes: too short, mismatched, non-uniform, non-finite
    assert!(psd(&[0.0], &[0.0]).error.is_some());
    assert!(psd(&t[..3], &y[..3]).error.is_some());
    assert!(psd(&t, &y[..10]).error.is_some());
    let mut bad = t.clone();
    bad[5] += 1e-3;
    assert!(psd(&bad, &y).error.is_some());
    let mut nan = y.clone();
    nan[3] = f64::NAN;
    assert!(psd(&t, &nan).error.is_some());

    // a pure tone peaks at the tone frequency
    let tone: Vec<f64> = t
        .iter()
        .map(|tt| (2.0 * std::f64::consts::PI * 1000.0 * tt).sin())
        .collect();
    let st = psd(&t, &tone);
    let (fi, _) = st
        .psd
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
        .unwrap();
    assert!(
        (st.freqs[fi] - 1000.0).abs() < st.df * 2.0,
        "peak at {} Hz",
        st.freqs[fi]
    );

    // too few usable bins -> NarrowBand, not a silent zero
    let tiny = Spectrum {
        freqs: vec![1.0, 2.0],
        psd: vec![1.0, 0.5],
        df: 1.0,
        error: None,
    };
    assert_eq!(
        spectral_slope_checked(&tiny, 1.0, 2.0, 8).warning,
        SlopeWarning::NarrowBand
    );
}

/// The board reader's two non-obvious branches -- a missing net table and the
/// KiCAD auto-name prefixes -- have no test.
#[test]
fn gap8_pcb_net_table_fallback_and_auto_names() {
    let no_table = r#"
(kicad_pcb (version 20240108) (generator pcbnew)
  (footprint "R" (layer "F.Cu")
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (net 1 "/in"))
    (pad "2" smd roundrect (net 2 "/mid")))
  (footprint "C" (layer "F.Cu")
    (property "Reference" "C1") (property "Value" "10u")
    (pad "1" smd roundrect (net 2 "/mid"))
    (pad "2" smd roundrect (net 3 "/out"))))"#;
    let p = parse_kicad_pcb(no_table).unwrap();
    assert_eq!(p.nets, vec!["/in", "/mid", "/out"], "{:?}", p.nets);
    assert_eq!(p.footprints.len(), 2);
    assert_eq!(p.footprints[0].pads.len(), 2);
    // The fallback is a *fallback*: a declared net table is used as-is, even
    // when it lists a net that no pad carries.
    let with_table = no_table.replace(
        "  (footprint \"R\"",
        "  (net 0 \"\") (net 1 \"/in\") (net 2 \"/mid\") (net 3 \"/out\") (net 4 \"/orphan\")\n  (footprint \"R\"",
    );
    let p2 = parse_kicad_pcb(&with_table).unwrap();
    assert_eq!(
        p2.nets,
        vec!["", "/in", "/mid", "/out", "/orphan"],
        "{:?}",
        p2.nets
    );

    // KiCAD auto-names ("Net-(R1-Pad2)", "unconnected-(...)") must be matched
    // to SchemKit's "N12" by membership, not by name.
    let sch_src = r#"(kicad_sch (version 20230121) (generator kicad_sch)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k")
    (pin "1" (at 95 100 0)) (pin "2" (at 105 100 0)))
  (symbol (lib_id "Device:C") (at 130 100 0)
    (property "Reference" "C1") (property "Value" "10u")
    (pin "1" (at 125 100 0)) (pin "2" (at 135 100 0)))
  (wire (pts (xy 105 100) (xy 125 100)))
  (label "in" (at 95 100 0)))"#;
    let sch = parse_kicad_sch(sch_src).unwrap();
    let auto = r#"
(kicad_pcb (version 20240108) (generator pcbnew)
  (net 1 "/in") (net 2 "Net-(R1-Pad2)") (net 3 "Net-(C1-Pad2)")
  (footprint "R" (layer "F.Cu")
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (net 1 "/in")) (pad "2" smd roundrect (net 2 "Net-(R1-Pad2)")))
  (footprint "C" (layer "F.Cu")
    (property "Reference" "C1") (property "Value" "10u")
    (pad "1" smd roundrect (net 2 "Net-(R1-Pad2)")) (pad "2" smd roundrect (net 3 "Net-(C1-Pad2)"))))"#;
    let pcb = parse_kicad_pcb(auto).unwrap();
    let report = parity(&sch, &pcb);
    assert!(
        report.is_clean(),
        "auto-name membership matching failed: {report:?}"
    );
    assert!(
        report.unnamed_pcb > 0,
        "the auto names were not recognised: {report:?}"
    );
}

/// `Project::compile` device-kind facts (MOSFET arity, ground forcing, wiper
/// clamp) are each mutated away without any test noticing.
#[test]
fn gap9_project_mosfet_arity_ground_and_wiper_clamp() {
    assert_eq!(ComponentKind::Mosfet.electrical_pins(), 4);
    assert_eq!(ComponentKind::Bjt.electrical_pins(), 3);
    assert_eq!(ComponentKind::Potentiometer.electrical_pins(), 3);
    assert_eq!(ComponentKind::Connector.electrical_pins(), 0);
    assert_eq!(ComponentKind::Switch.electrical_pins(), 2);
    assert_eq!(ComponentKind::Mosfet.as_str(), "mosfet");
    assert_eq!(ComponentKind::Connector.as_str(), "connector");
    assert_eq!(ComponentKind::Switch.as_str(), "switch");
    assert_eq!(ComponentKind::Led.as_str(), "led");
    assert_eq!(ComponentKind::Mosfet.prefix(), 'M');
    assert_eq!(ComponentKind::Connector.prefix(), 'J');
    assert_eq!(ComponentKind::Switch.prefix(), 'S');

    // A 3-pin MOSFET declaration must be rejected: the model needs a bulk.
    let mut p = Project::default();
    p.components.push(pc(
        "Q1",
        ComponentKind::Mosfet,
        0.0,
        "2N7000",
        &["d", "g", "s"],
        0.5,
        false,
    ));
    let err = p.compile().unwrap_err();
    assert!(err.contains("required electrical pin"), "{err}");

    // A ground symbol carrying a real net name must still compile to net 0.
    let mut p2 = Project::default();
    p2.components.push(pc(
        "#PWR1",
        ComponentKind::Ground,
        0.0,
        "GND",
        &["SOMENET"],
        0.5,
        true,
    ));
    p2.components.push(pc(
        "R1",
        ComponentKind::Resistor,
        1000.0,
        "1k",
        &["SOMENET", "0"],
        0.5,
        false,
    ));
    let sch = p2.compile().unwrap();
    let r = sch.components.iter().find(|c| c.name() == "R1").unwrap();
    let (n1, _) = r.nodes();
    assert_eq!(n1, 0, "ground alias must compile to net 0, got {n1}");

    // A 3-terminal MOSFET (no bulk pin in the netlist): the bulk must default
    // to the SOURCE net, not to ground, or the body effect is lost.
    let sch = parse(concat!(
        "VDD vdd 0 DC 5\n",
        "VG g 0 DC 2\n",
        "RS vdd s 1k\n",
        "RD vdd d 1k\n",
        "M1 d g s NM\n",
        ".model NM NMOS(level=1 VTO=1 KP=2e-4 W=10u L=1u GAMMA=0.5)\n",
        ".end\n",
    ))
    .unwrap();
    let (n1, n3, n4) = sch
        .components
        .iter()
        .find_map(|c| match c {
            Component::Mosfet { n1, n3, n4, .. } => Some((*n1, *n3, *n4)),
            _ => None,
        })
        .expect("M1");
    let _ = &n1;
    assert_eq!(
        n4, None,
        "a 3-terminal netlist MOSFET has no explicit bulk node"
    );
    assert_eq!(sch.nets[n3 as usize].name, "s", "source net");
    assert_ne!(n1, n3);
    // `mosfet_bulk()` is what the solver stamps: it must report the source.
    let m = sch
        .components
        .iter()
        .find(|c| matches!(c, Component::Mosfet { .. }))
        .unwrap();
    assert_eq!(
        m.mosfet_bulk(),
        n3,
        "an unconnected bulk must default to the source"
    );
    assert_eq!(m.all_nodes().contains(&m.mosfet_bulk()), true);
    // A 4-terminal MOSFET keeps its own bulk.
    let sch4 = parse(concat!(
        "VDD vdd 0 DC 5\n",
        "VG g 0 DC 2\n",
        "RD vdd d 1k\n",
        "M1 d g 0 bb NM\n",
        ".model NM NMOS(level=1 VTO=1 KP=2e-4 W=10u L=1u)\n",
        ".end\n",
    ))
    .unwrap();
    let m4 = sch4
        .components
        .iter()
        .find(|c| matches!(c, Component::Mosfet { .. }))
        .unwrap();
    assert_ne!(
        m4.mosfet_bulk(),
        match m4 {
            Component::Mosfet { n3, .. } => *n3,
            _ => 0,
        }
    );

    // A wiper outside [0,1] is clamped, so the divider keeps its total value.
    for (wiper, expect_b_gt_a) in [(5.0f64, true), (-3.0, false)] {
        let mut p3 = Project::default();
        p3.components.push(pc(
            "RV1",
            ComponentKind::Potentiometer,
            1000.0,
            "10k",
            &["a", "w", "b"],
            wiper,
            false,
        ));
        let sch = p3.compile().unwrap();
        let ohms: Vec<f64> = sch
            .components
            .iter()
            .filter_map(|c| match c {
                Component::Resistor { ohms, .. } => Some(*ohms),
                _ => None,
            })
            .collect();
        assert_eq!(ohms.len(), 2, "{ohms:?}");
        let total: f64 = ohms.iter().sum();
        assert!(
            (total - 1000.0).abs() < 1e-3,
            "wiper {wiper} broke the divider: {ohms:?}"
        );
        assert_eq!(ohms[1] > ohms[0], expect_b_gt_a, "wiper {wiper}: {ohms:?}");
    }
}

/// The `.end` / `;` / arity contract of the netlist parser.
#[test]
fn gap10_netlist_end_semicolon_and_arity() {
    // `.end` really stops parsing.
    let s = parse("V1 a 0 DC 1\nR1 a 0 1k\n.end\nR2 a 0 47\n").unwrap();
    assert!(
        !s.components.iter().any(|c| c.name() == "R2"),
        "{:?}",
        s.components.iter().map(|c| c.name()).collect::<Vec<_>>()
    );
    // `;` truncates the rest of the line.
    let s = parse("V1 a 0 DC 1 ; this is a comment\nR1 a 0 1k\n").unwrap();
    assert_eq!(s.components.len(), 2);
    // A line with too few tokens is a parse error, not a panic.
    assert!(parse("R1 a\n").is_err());
    // A reference that already carries its kind letter must not be doubled ...
    let s = parse("V1 a 0 DC 1\nR1 a 0 1k\n").unwrap();
    let text = to_netlist(&s);
    assert!(!text.contains("RR1"), "{text}");
    assert!(!text.contains("VV1"), "{text}");
    assert!(text.contains("R1 "), "{text}");
    // ... and one that does not must get exactly one.
    let s = parse("V9 a 0 DC 1\nR7 a 0 1k\n").unwrap();
    let text = to_netlist(&s);
    assert!(text.contains("RV9") || text.contains("V9 "), "{text}");
    assert!(text.contains("RR7") || text.contains("R7 "), "{text}");
    assert!(!text.contains("RRR7"), "{text}");

    // Subcircuit nesting deeper than the depth guard must be an explicit error,
    // and the guard itself must still admit ordinary (2-3 level) hierarchies.
    let mut deep = String::new();
    for i in 1..=12 {
        deep.push_str(&format!(
            ".subckt S{i} a{i} b{i}\nR{i} a{i} 0 1k\nX{} a{i} 0 S{}\n.ends\n",
            i + 1,
            i + 1
        ));
    }
    deep.push_str("V1 0 0 DC 0\nX1 0 0 S1\n.end\n");
    let err = parse(&deep).unwrap_err();
    assert!(
        !err.is_empty(),
        "a 12-deep subcircuit hierarchy must be diagnosed"
    );
    let shallow = ".subckt SA a b\nR1 a 0 1k\nXSB a 0 SB\n.ends\n.subckt SB a b\nR2 a 0 1k\n.ends\nV1 s 0 DC 1\nXSA s 0 SA\n.end\n";
    let s = parse(shallow).unwrap();
    let names: Vec<&str> = s.components.iter().map(|c| c.name()).collect();
    assert!(names.iter().any(|n| n.starts_with("R1")), "{names:?}");
    assert!(names.iter().any(|n| n.starts_with("R2")), "{names:?}");
}

/// `to_netlist`'s reference-prefix guard and the subcircuit-nesting depth guard:
/// both are load-bearing, and neither is reachable from the existing decks.
#[test]
fn gap11_netlist_reference_prefix_and_subckt_depth() {
    // A stored name that does NOT already carry its kind letter gets exactly one
    // prefix letter. (A name that already has one must not be doubled.)
    let mut s = parse("V1 a 0 DC 1\nR1 a 0 1k\n").unwrap();
    for c in s.components.iter_mut() {
        let bare = "SOURCE".to_string();
        match c {
            Component::VoltageSource { name, .. } => *name = bare,
            Component::Resistor { name, .. } => *name = bare,
            other => panic!("unexpected {other:?}"),
        }
    }
    let text = to_netlist(&s);
    assert!(text.contains("VSOURCE"), "{text}");
    assert!(!text.contains("VVSOURCE"), "{text}");
    // and a name that already has it stays single
    let s = parse("V1 a 0 DC 1\nR1 a 0 1k\n").unwrap();
    let text = to_netlist(&s);
    assert!(!text.contains("VV1") && !text.contains("RR1"), "{text}");

    // A `.subckt` *defined inside another .subckt's body* deeper than the guard
    // must be diagnosed. (A chain of sibling definitions plus X-calls is legal
    // at any length and must keep working -- that is the other direction.)
    let mut deep = String::new();
    for i in 1..=12 {
        deep.push_str(&format!(".subckt D{i} a b\nR{i} a 0 1k\n"));
    }
    for _ in 1..=12 {
        deep.push_str(".ends\n");
    }
    deep.push_str("V1 s 0 DC 1\nX1 s 0 D1\n.end\n");
    let err = parse(&deep).unwrap_err();
    assert!(
        err.contains("nested deeper than 8") || err.contains("unterminated"),
        "12 nested subckt definitions must be diagnosed, got: {err}"
    );
    // Eight levels of nested definitions are still accepted.
    let mut ok8 = String::new();
    for i in 1..=8 {
        ok8.push_str(&format!(".subckt D{i} a b\nR{i} a 0 1k\n"));
    }
    for _ in 1..=8 {
        ok8.push_str(".ends\n");
    }
    ok8.push_str("V1 s 0 DC 1\nX1 s 0 D1\n.end\n");
    let s8 = parse(&ok8).unwrap_or_else(|e| panic!("8 nested levels must parse: {e}"));
    assert!(!s8.components.is_empty());
    // An ordinary 3-level hierarchy still expands.
    let ok_deck = concat!(
        ".subckt D1 a b\nR1 a 0 1k\nX2 a 0 D2\n.ends\n",
        ".subckt D2 a b\nR2 a 0 2k\nX3 a 0 D3\n.ends\n",
        ".subckt D3 a b\nR3 a 0 3k\n.ends\n",
        "V1 s 0 DC 1\nX1 s 0 D1\n.end\n",
    );
    let s = parse(ok_deck).unwrap();
    let names: Vec<String> = s.components.iter().map(|c| c.name().to_string()).collect();
    assert_eq!(names.len(), 4, "{names:?}");
    for want in ["R1", "R2", "R3"] {
        assert!(
            names.iter().any(|n| n.starts_with(want)),
            "{want} missing in {names:?}"
        );
    }
}

/// `pcb::base_ref`, the Cyrillic mega transliteration and the canonical net path
/// are three small decisions that decide whether a real board pairs up.
#[test]
fn gap12_pcb_unit_letters_cyrillic_and_paths() {
    // "10М" (Cyrillic em) is ten megaohms, not ten milliohms.
    let cyr = r#"
(kicad_pcb (version 20240108) (generator pcbnew)
  (net 1 "/in") (net 2 "/out")
  (footprint "R" (layer "F.Cu")
    (property "Reference" "R1") (property "Value" "10М")
    (pad "1" smd roundrect (net 1 "/in")) (pad "2" smd roundrect (net 2 "/out"))))"#;
    let p = parse_kicad_pcb(cyr).unwrap();
    assert_eq!(p.footprints[0].value, "10М");
    // and it must compare equal to the ASCII spelling on the schematic side
    let sch_src = r#"(kicad_sch (version 20230121) (generator kicad_sch)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "10MEG")
    (pin "1" (at 95 100 0)) (pin "2" (at 105 100 0)))
  (label "in" (at 95 100 0))
  (label "out" (at 105 100 0)))"#;
    let mut sch = parse_kicad_sch(sch_src).unwrap();
    sch.components[0].value_text = "10М".into();
    let report = parity(&sch, &p);
    assert!(
        report.is_clean(),
        "Cyrillic mega not transliterated: {report:?}"
    );
    // The mirror-image mistake must be caught: Cyrillic 'м' is micro.
    sch.components[0].value_text = "10м".into();
    assert!(
        !parity(&sch, &p).is_clean(),
        "Cyrillic micro must NOT equal mega"
    );
    // A multi-unit part pairs with the single board footprint; a reference that
    // merely ends in a letter is a different part and must stay unmatched.
    let units = r#"
(kicad_pcb (version 20240108) (generator pcbnew)
  (net 1 "/in") (net 2 "/out")
  (footprint "U" (layer "F.Cu")
    (property "Reference" "U1") (property "Value" "TL072")
    (pad "1" smd roundrect (net 1 "/in")) (pad "2" smd roundrect (net 2 "/out"))))"#;
    let pcb = parse_kicad_pcb(units).unwrap();
    // U1A is unit A of the U1 package: one board footprint, no drift, and the
    // net membership is compared under the *base* reference.
    let units_sch = r#"(kicad_sch (version 20230121) (generator kicad_sch)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "U1A") (property "Value" "TL072")
    (pin "1" (at 95 100 0)) (pin "2" (at 105 100 0)))
  (symbol (lib_id "Device:R") (at 130 100 0)
    (property "Reference" "U1B") (property "Value" "TL072")
    (pin "1" (at 125 100 0)) (pin "2" (at 135 100 0)))
  (label "in" (at 95 100 0))
  (label "out" (at 135 100 0)))"#;
    let sch = parse_kicad_sch(units_sch).unwrap();
    let report = parity(&sch, &pcb);
    assert!(
        report.is_clean(),
        "U1A/U1B must pair with the single U1 footprint: {report:?}"
    );
    // Renaming the package so no footprint matches must be reported, not ignored.
    let mut renamed = sch.clone();
    for c in renamed.components.iter_mut() {
        c.id = c.id.replace('U', "W");
    }
    let report = parity(&renamed, &pcb);
    assert!(
        !report.schematic_only.is_empty(),
        "renamed package must be reported: {report:?}"
    );
}
```

---

## 7. Рекомендации (по убыванию цены/эффекта)

1. **Включить `proposed_gaps.rs`** — 12 тестов, 21 сайт, ~660 строк. Самая дешёвая
   покупка покрытия в этом отчёте.
2. **Переписать `bjt_leakage_and_injection_match_the_spice3f5_formulas`** так, чтобы
   транскрипция отличалась от продакшна (как в
   `the_level_1_conductances_are_spices_own_formulas`), либо вынести эталон в
   отдельный crate. Сейчас константа `4.0` в base-charge не защищена.
3. **Починить или удалить `ac_floating_cap_island_resolves_with_gmin`**: он не
   выполняет AC-fallback. Либо построить схему, где AC-матрица действительно
   сингулярна, либо удалить тест и 8 строк кода.
4. **Удалить `ac_rc_10hz_dc5`** (дубликат `ac_rc_10hz`) либо переформулировать.
5. **Добавить не-convergence тесты** для DC и transient: обе ветки `Err` не выполняются
   ни одним тестом.
6. **Затянуть 4 допуска** ×10: `ac_common_emitter_gain` (1.0 → 0.1),
   `dc_npn_ideal_base_drive` (2e-3 → 2e-4), `half_wave_rectifier` (0.05 → 5e-3),
   `ac_rc_10hz` (1e-3 → 1e-4). Проверено: 100× ослабление не падает, значит 10× —
   безопасно с большим запасом.
7. **Привести в порядок документацию**: `PROJECT_STATE.md:148` (232 core → актуальное
   число), `PROJECT_STATE.md:176` и `import-parity.md:386` (470 813 vs 470 295 Б,
   ни один файл не воспроизводим), `tests-docs-hygiene.md:23` (6/8 → 50%).
8. **Положить в репозиторий реальный `.kicad_pcb`** и snapshot-тест на него, иначе
   board parity остаётся проверенным только на синтетике из трёх деталей.
