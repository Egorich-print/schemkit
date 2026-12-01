# Reference research: Windows EDA programs — сводка и план внедрения

> **Снимок на 2026-09-24.** Пункты P0 выполнены и частично пересмотрены после глобального аудита 2026-09-25 (`docs/global-audit/`); числа тестов и статусы ниже — исторические.

> Дата: 2026-09-24 · Исследование выполнено 5 субагентами (LTspice, Micro-Cap 9/11,
> Multisim 10/11, Proteus 8.x + сквозной анализ корпуса схем/моделей).
> Детальные отчёты: [`ltspice.md`](ltspice.md) · [`micro-cap.md`](micro-cap.md) ·
> [`multisim.md`](multisim.md) · [`proteus.md`](proteus.md) ·
> [`corpus-gap-analysis.md`](corpus-gap-analysis.md)

## 0. Где реально лежат референсы

Не в каталоге проекта, а в архиве:

`/Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs/` (4.4 ГБ)

| Пакет | Размер | Что внутри (полезное) |
|---|---:|---|
| LTspice IV / 17 / 26 (`.exe`, `.msi`, `.pkg`) | 686 МБ | 4 259 текстовых схем `.asc`, `lib/` (модели, часть — зашифрована), полная help-справка HTML |
| Micro-Cap 11 + Micro-Cap 9 Pro | 158 МБ | **632 `.cir`** (нативные + SPICE-payload), **280 `.lib`**, руководства `rm11.pdf` (17 МБ), `ug11.pdf`, CHM, `Mcap.inc` |
| Multisim 10.1.1 / 11.0.2 | 1.4 ГБ | Русские руководства PDF, CHM-справка, бинарные `.ms10/.ms11`/packed CAB |
| Proteus 8.4 / 8.9 / 8.13 / 8.17 | 1.9 ГБ | LISA-модели (строки), строки SPICE-параметров в бинарниках, CHM |

Извлечённое в скретч (не в репозиторий): `/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/`
(`ltspice` 312 МБ, `multisim` 349 МБ, `proteus` 670 МБ, `microcap` 14 МБ, `corpus` 8.6 МБ).
Исходный архив не изменён (проверено digest-ом `6149d732…`).

## 1. Что можно взять, а что — нельзя

| Категория | Вердикт | Обоснование |
|---|---|---|
| **Идеи, форматы, документированная семантика** (`.include`/`.lib`/`.subckt`/X, `.four`, `.tf`, sweep, ABM, `{…}`, PWL/TABLE, `.nodeset`, измерения) | ✅ берём | Это публично документированный SPICE; реализуем **собственным кодом на Rust**, тесты — свои |
| **Топология/структура форматов** (`.asc`, native `.cir`, `PA19`, LISA) | ⚠️ осторожно | Структуру изучаем, парсер пишем сами; vendor-парсер «под копирку» — не делаем |
| **Vendor model cards** (`ti.lib`, `irf.lib`, LTspice `lib/`) | ❌ не копируем | Внутри явные copyright/all-rights-reserved/unpublished маркеры; нет подтверждённой лицензии на redistributable |
| **Бинарники, DLL, help-справка как источник кода** | ❌ | Только чтение строк/форматов; никакого декомпилирования и копирования |
| **KeyGen / кряки / обход лицензий** | ❌ исключено | Не открывались, не использовались (зафиксировано во всех отчётах) |
| **Идея UI/инструментов** (осциллограф с cursors, THD/SINAD, snapshot/continuous, conformance) | ✅ берём | Реализуем поверх существующего solver + Chart.svelte |

**Вывод по данным:** числовые модели (`2N2222`, `LM358`, `TL072`, `1N4148` …) не вендорим,
а пишем сами по публичным уравнениям SPICE — это и быстрее, и чище, и исключает
лицензионные риски. Vendor-файлы используем **только как read-only фикстуры для
парсера** (проверка, что наш парсер принимает/отвергает с внятной диагностикой).

## 2. Сводная карта пробелов (консенсус 5 отчётов)

| Пробел | Доказательство (счётчики корпуса/справки) | Уже есть в schemkit | Effort | Модуль |
|---|---|---|:---:|---|
| **Иерархия: `.subckt` + X + `.include`/`.lib` + параметры подсхем** | 33 382 `.subckt` в 280 `.lib`; 149 в `.cir`; 52 X-вызова; 70 `.lib`-вызовов; LTspice: «X supports instance parameters», `.global` | ничего (парсер построчный) | L | `netlist.rs` + новый `ir.rs`/`library.rs` |
| **Поведенческие E/G (`VALUE={…}`, `TABLE`, `POLY`) и слой источников (PWL/EXP/SFFM/SINE-damp)** | 402 `{…}`, 232 `VALUE=`, 178 `IF`, 10 `PWL`, 10 `TABLE`; LTspice help `barbitrary…htm`, Micro-Cap `NTV/NFI/ABM` | есть B-source + expr (real-only) | M | `expr.rs`, `netlist.rs`, `schematic.rs` |
| **MOSFET (Level 1 → 2/3)** | NMOS 8 525 / PMOS 4 937 карточек; Proteus: `LEVEL 1…7`, `BSIM3V3` | `M` парсится, solver — placeholder | L | `solver.rs`, `netlist.rs` |
| **BJT: VAF (Early), RB/RE/RC, Cje/Cjc/Cjs + AC stamps** | NPN 7 804 / PNP 6 433 карточек; Proteus SPICE-параметры `VAF,RB,RC,RE,CJE,CJC` | Ebers–Moll без паразитов | M | `solver.rs`, `netlist.rs` |
| **Generic op-amp с рейками, GBW, slew, клиппингом** | 126 op-amp `.subckt` (TL072_TI, LM358_*); Proteus OPAMP macro с supply pins/clamps; LTspice `UniversalOpAmp1–3` | идеальный VCVS + RIN | M | `schematic.rs`, `solver.rs` |
| **Анализы: `.four`/THD, `.tf`, `.noise`, DC/param sweep (`.step`, list/log)**, transfer curve | LTspice: `.FOUR/.TF/.NOISE/.STEP`; Multisim/Proteus: Distortion/Noise/DC sweep/Transfer curve; у нас FFT/PSD есть | DC/tran/ac + `.meas` (частично) + FFT/PSD | M (каждый) | `measure.rs`, `solver.rs`, CLI |
| **Импорт LTspice `.asc` (топология)** | 4 259 текстовых схем; минимальная грамматика доказана `AD3541R.asc`, `res.asy` | KiCAD-импортёр (та же архитектура) | M | новый `ltspice.rs` рядом с `kicad.rs` |
| **Диагностика «unsupported construct» вместо тихого пропуска** | 28 типов `.model` в корпусе, J/T/U/KEYGEN-подобные конструкции не поддержаны | парсер молча игнорирует `.`-строки | S | `netlist.rs` (diagnostics) |
| **Conformance/golden-режим для агентов и CI** | Proteus `CONFORMANCE ANALYSIS`, `Verify Graphs` | JSON/CSV экспорт, 89 тестов | S/M | CLI + `results.rs` |
| **Адаптивный transient (LTE) + trapezoidal/Gear** | Micro-Cap: LTE accept/reject, выбор метода; LTspice: trap/gear | только backward Euler | L | `solver.rs` |
| **Native Micro-Cap `.cir` adapter (Text Area / `[Comp]`)** | 632 файла, 11 477 native-компонент | line-based парсер | M | `microcap.rs` |
| **Цифровой event-engine, MCU (AVR), VHDL, S-parameters, Monte Carlo** | Proteus/Multisim документируют | — | XL | вне scope |

Полностью не подтверждено корпусом (0 вхождений): `.four/.noise/.disto/.step/.temp/.tf/.pz/.sens`,
`.include`, `.global` в `.cir` — приоритет для них даёт **справочная документация** LTspice/Multisim,
а не корпус; это честно отражено в отчётах.

## 3. Рекомендуемый порядок (всё — Rust 2024/1.98+, std-first)

**P0 — разблокирующий слой (без него полкорпуса не запускается) — ✅ сделано 2026-09-24 (ADR-004)**
1. ✅ `.include`/`.lib`-резолвер с путями и циклами (`--lib-path`), склейка `+`-продолжений
2. ✅ `.subckt`/X: иерархия, биндинг пинов, параметры, пейсинг имён, рекурсия отвергается
3. ✅ Диагностика неизвестных директив/конструкций вместо тихого пропуска
4. ◻ Родный адаптер Micro-Cap `.cir` — Text Area разбирается (определения, диагностика), но **ни один из 632 файлов не хранит схему в Text Area**: схемы лежат в графических `[Comp]`/`[Wire]`. Нужен отдельный импорт графики (P0-M)
5. ◻ Typed model registry (28 типов карточек) и параметры `.model` — M/L, уходит на P1

**P1 — модели и анализы, которые реально меняют результат**
5. MOSFET Level 1 (+AC caps) — L · 6. BJT VAF/паразиты/ёмкости — M
7. Generic op-amp (rails/GBW/slew) — M · 8. E/G VALUE/TABLE + PWL/источники — M
9. `.four`/THD + `.tf` + `.noise` + DC/param sweep — M каждый

**P2 — импорт и численные методы**
10. LTspice `.asc` topology importer (с выходом сразу в наши `--inspect/--nets/--part`) — M
11. Адаптивный LTE + trapezoidal — L · 12. Native Micro-Cap `.cir` — M

## 4. Решения, которые нужно принять вам

1. **Toolchain.** `Cargo.toml` сейчас объявляет `edition = "2021"`, `rust-version = "1.70"`,
   хотя установлен rustc 1.98. Ваш baseline — Rust 1.98+/2024+. Поднять манифест до
   `edition = "2024"` / `rust-version = "1.98"`? (отдельная задача + `cargo build/test`).
2. **Данные моделей.** Рекомендация отчётов: **не вендорить** карточки моделей; писать
   собственные clean-room модели 2N2222/2N3904/1N4148/LM358/TL072 и держать vendor-корпус
   как read-only регрессию парсера.
3. **Что реализуем первым** (см. вопрос ниже): предлагаю P0-ядро + один P1-пункт.

## 5. Проверка

Команды перепроверки каждого утверждения — в §6 соответствующего отчёта
(`python3 …/schemkit-refs/corpus/analyze_corpus.py`, `7z l …/LTspice64.msi`,
`rg … barbitrarybehavioralvoltageorcur.htm` и т.д.). Ни одна из них не запускает
Windows-бинарники и не требует `cargo`.
