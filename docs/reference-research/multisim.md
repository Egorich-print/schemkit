# NI Multisim (10 / 11) — reference research
> Автор: субагент · Дата: 2026-09-24 · Источник: `/Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs/Multisim 10.1.1(10.1.372)/`; `/Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs/Multisim 11.0.2/`; `/Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs/multisim/`

Исследование выполнено read-only. Windows-бинарники не запускались, исходные архивы не изменялись, каталоги с названиями `KeyGen` исключены из просмотра и из анализа. Числа ниже относятся к разрешённым файлам и к scratch-извлечению, а не к лицензионным/обходным компонентам.

## 1. Package inventory

Проверены три исходных дерева. Подсчёт сделан рекурсивно с исключением `KeyGen`; в таблице сохранены размеры и количество файлов, зафиксированные при инвентаризации.

| Каталог | Назначение | Файлов | Байт |
|---|---|---:|---:|
| `Multisim 10.1.1(10.1.372)/Circuit Design Suite 10.1.1/` | основной дистрибутив 10.1.1 | 227 | 405,071,119 |
| `Multisim 10.1.1(10.1.372)/Circuit Design Suite 10.1.1 Edu/` | Edu-вариант 10.1.1 | 228 | 424,688,406 |
| `Multisim 10.1.1(10.1.372)/Russian 10.1/` | русская локализация 10.1 | 2 | 500,909 |
| `Multisim 10.1.1(10.1.372)/Russian+Help 10.xx/` | русская локализация и help-ресурсы | 2 | 8,027,134 |
| `Multisim 11.0.2/Circuit Design Suite 11.0.2/` | основной дистрибутив 11.0.2 | 373 | 523,417,467 |
| `Multisim 11.0.2/Rus/` | русская локализация 11.0.2 | 1 | 6,717,349 |
| `Multisim 11.0.2/book/` | 5 PDF и 1 DJVU | 6 | 91,531,841 |
| `multisim/` | SFX/сырые installer-файлы 10.1 | 3 | 881,013,699 |
| **Итого** | **разрешённый архивный инвентарь** | **842** | **2,340,967,924** |

Распределение расширений в этом списке: `.mst` — 503, `.cab` — 121, `.msi` — 99, `.rtf` — 29, `.exe` — 20, `.dll` — 15, `.xml` — 13, `.txt` — 10, `.html` — 9, `.msp` — 6, `.pdf` — 5, `.inf` — 3, `.ini` — 3, `.id` — 3, `.djvu` — 1, `.dat` — 1, без расширения — 1.

Метаданные установщика подтверждают две версии: `.../Circuit Design Suite 10.1.1/setup.ini:23-29` содержит `Version=10.1.1.0`, а `.../Circuit Design Suite 11.0.2/setup.ini:23-29` — `Version=11.0.2.0`. Оба файла также показывают разделы локализации, merged resources и MSI engine (`10.1.1/setup.ini:60-77`, `11.0.2/setup.ini:60-77`). В setup-файлах присутствуют имена `ewbcore.msi`/`ewbpro.msi` и runtime-зависимости; это полезно для понимания состава пакета, но не является разрешением на использование лицензионных компонентов.

Ключевая структура установки — `ewbcore.msp` и `ewbpro.msp` (Composite Document File V2, `PatchSourceList`) плюс CAB-части. В 10 и 11 вариантах `ewbcore`/`ewbpro` являются разными слоями: core содержит runtime/simulation, pro — help, примеры и дополнительные ресурсы.

`file` показал, что `multisim/Multisim 10.1.exe` и `multisim/Multisim 10.dat` являются PE32-файлами, а не доступными текстовыми или стандартными SPICE-архивами. `7z` не смог открыть их как archive; из них не делалось предположений о внутреннем формате.

## 2. Что извлечено (пути, размеры, счётчики)

Рабочий scratch: `/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/multisim/`.

| Артефакт | Счётчик/размер | Что полезно |
|---|---:|---|
| `msp10-core/`, `msp10-pro/`, `msp11-core/`, `msp11-pro/` | 4 распакованных MSP-потока | исходные patch/resource streams |
| `payload10-core/` | 30,156,530 B | 10.1 core: simulation, parser, libraries |
| `payload10-pro/` | 15,880,430 B | 10.1 help, примеры, instrumentation |
| `payload11-core/` | 142,821,352 B | 11.0 core: simulation, parser, libraries |
| `payload11-pro/` | 14,412,252 B | 11.0 help, примеры, instrumentation |
| `chm11-msmapp/` | 1,214 извлечённых файлов; `7z l -ba` показал 1,217 записей | component reference HTML |
| `unar10-russian/`, `unar10-help/` | UTF-16LE `.ewstr` | локализованные названия и UI-строки 10 |
| `unar11-russian/` | UTF-16LE `.ewstr`, частичное извлечение solid archive | UI-строки 11; повреждённые блоки исключены |

Итоговое состояние scratch: 349 MB, 4,805 файлов и 74 каталога. Это существенно меньше лимита 1.5 GB. Основные извлечённые CAB-контейнеры до распаковки имели следующие размеры:

| CAB | Архивный размер | Число файлов |
|---|---:|---:|
| 10 `PCW_CAB_Family1` core | 28,422,598 B | 251 |
| 10 `PCW_CAB_Family1` pro | 15,863,927 B | 16 |
| 11 `PCW_CAB_Family1` core | 49,061,416 B | 415 |
| 11 `PCW_CAB_Family1` pro | 13,567,063 B | 30 |

Извлечение выполнялось командами вида `7z x <archive> -o<scratch-dir>`; для RAR SFX 7z 17.05 возвращал `ERROR: Unsupported Method`, поэтому для read-only инвентаризации локализации использовался `unar v1.10.7`. Результаты `unar` использованы только как источник строк и списков файлов.

Важное ограничение: payload-файлы имеют суффиксы `.EWB.CORE.101/.110` или `.EWB.PRO.110`, но большинство не являются текстом. `file` для них показывает `data`, а native schematic/project examples используют proprietary-упаковку.

## 3. Findings

### 3.1 Текущий baseline schemkit

По `README.md:14-22` schemkit уже имеет:

- импорт KiCAD 7/8/9/10, `.cir` и `.skproj`;
- R, C, L, V, I, diode, BJT Ebers–Moll NPN/PNP, B sources, VCVS/VCCS/CCCS/CCVS, ideal op-amp, potentiometer, switch, LED, net tie и connectors;
- DC operating point, transient Backward Euler и AC sweep;
- `.meas`, one-sided PSD, connectivity CLI, PCB parity, CSV/netlist export и Tauri/Svelte UI с Bode chart.

`README.md:76-87` и `docs/PROJECT_STATE.md:134-143` фиксируют главные пробелы: нет MOSFET, Early effect/ohmic parasitics/junction capacitances у BJT, supply clipping/GBW/slew у op-amp, нет `.subckt`/`.step`, sparse solver отсутствует, а AC не имеет `.noise`/`.disto`. В `PROJECT_STATE.md:89-98` уже есть измерительный слой (`.meas`, slope, PSD), который можно переиспользовать для новых анализов, не дублируя post-processing.

### 3.2 Форматы и граница совместимости

#### Текстовый SPICE-путь

`.../unar10-russian/Circuit Design Suite 10.1/stringfiles/Russian/SCH_CAP.ewstr:74,167,255,1265–1266` содержит фильтр SPICE Netlist, simulation filter, SPICE template и database/netlist file associations для `.prz`/`.cir`. `.../unar10-russian/Circuit Design Suite 10.1/stringfiles/Russian/CompEdit.ewstr:74,222` показывает EDA/model-family UI и ошибку загрузки SPICE file.

Официальный `multisim_rus.pdf:483–485` содержит готовый текстовый пример User Defined Analysis с `.tran` и завершающим `.end`. Это самый безопасный interchange-контур для schemkit: расширять существующий `.cir` parser, а не пытаться читать proprietary schematic binary.

#### Native `.ms`/`.ewprj`

В `payload10-pro/` и `payload11-pro/` присутствуют `rfamplifier.ms101`, `rfamplifier.ms10`, `getting_started_1.ms11`, `getting_started_final.ms11`, `gettingstarted.ewprj`, `roundrouted.ewprj` и другие примеры. `file`/первые байты показывают ASCII-сигнатуру `PA19`, после которой идут бинарные данные; `strings -n 8` на этих файлах даёт лишь короткие случайные printable-фрагменты, а не netlist или читаемую структуру.

Итог: прямой импорт native schematic/project формата не является практическим предложением для первой версии schemkit. Неизвестны стабильная схема versioning, licensing/DRM boundary, полный набор geometry/simulation payload и условия обратного декодирования. Обратная разработка не проводилась.

### 3.3 SPICE/XSPICE parser

`strings -n 8 .../payload10-core/spiceparser.dll.EWB.CORE.101` дал 2,081 printable-строк; из них 122 начинаются с `IDS_*`, а пять regression-маркеров содержат `TESTING` (включая `TESTING BASIC SPICE COMPONENTS AND MODELS`, `TESTING SPICE NUMBER FORMAT PARSER`, `TESTING SPICE EXPRESSION PARSER`). Релевантные идентификаторы включают:

- `IDS_UNKNOWNNETLISTELEMENT`, `IDS_UNKNOWNLEVELNUMBER`, `IDS_UNSUPPORTEDMODELTYPE`, `IDS_MISSINGMODELTYPE`;
- `IDS_MISSINGSUBCKTORMODELNAME`, `IDS_INCOMPLETEMODELORSUBCKTDEF`, `IDS_INVALIDMODELORSUBCKTPARAMNAME`, `IDS_DUPLICATEMODELNAME`, `IDS_DUPLICATESUBCKTNAME`;
- `IDS_BADCONTROLLEDSOURCE`, `IDS_INVALIDCURRENTREFERENCINCSOURCE`, `IDS_INVALIDCURRENTREFERENCINEXP`, `IDS_INVALIDVOLTAGEREFERENCE`;
- `IDS_UNKNOWNFUNCTION`, `IDS_UNKNOWNSYMBOL`, `IDS_BSOURCEMISSINGVORIEXPRESSION`, `IDS_XSPICENODESNOTALLOWED`.

Тот же binary содержит regression-строки `TESTING BASIC SPICE COMPONENTS AND MODELS`, `TESTING SPICE NUMBER FORMAT PARSER` и `TESTING SPICE EXPRESSION PARSER`. `.../unar10-russian/.../SpiceParser.ewstr` содержит аналогичные диагностические сообщения для model/subckt, expression и XSPICE. Это доказывает наличие развитого parser/test surface, но не является спецификацией полной совместимости Multisim.

Практический вывод: сначала добавлять в schemkit документированные текстовые constructs и diagnostics (`.model`, `.subckt`, `.func`, B-source expressions, controlled-source validation, array/digital port errors), затем расширять XSPICE по мере появления собственных regression fixtures. Не следует обещать совместимость каждой XSPICE-конструкции только по наличию строки в DLL.

### 3.4 Каталог анализов

`.../unar10-russian/.../CNC_SnapIn.ewstr:505–523` перечисляет в том числе:

- DC operating point;
- AC analyses;
- transient analysis;
- Fourier analysis;
- noise и noise figure;
- distortion;
- DC sweep;
- sensitivity;
- parameter sweep и temperature sweep;
- pole-zero и transfer function;
- worst-case и Monte Carlo;
- trace-width, batched и user-defined analyses.

`asysdll.ewstr:31–33, 59–66, 88, 182, 214, 234, 254, 273–299, 376, 414, 500–517` подтверждает наборы параметров AC/DC, noise, distortion, sweeps, pole-zero, sensitivity, temperature и transfer-function UI. Официальный User Guide дополнительно описывает DC/AC/transient/temperature sweeps на страницах 413, 417, 450–451.

Сопоставление с schemkit:

| Возможность Multisim | Текущий schemkit | Вывод |
|---|---|---|
| DC OP, AC, transient | реализованы | базовая совместимость уже есть |
| Fourier/THD | нет | высокая ценность, отдельный post-processing |
| noise/noise figure | нет | новый numerical analysis |
| distortion | нет | можно строить на Fourier/AC infrastructure |
| parameter/DC/temperature sweep | частичный интерактивный поток, нет общего batch API | orchestration gap |
| sensitivity, transfer function, pole-zero | нет | полезный later milestone |
| worst-case/Monte Carlo | нет | дорогой numerical layer, не первый приоритет |
| user-defined/batch analysis | нет отдельного API | высокая практическая ценность |

### 3.5 Устройства и модели

CHM `payload11-pro/msmapp.chm1.EWB.PRO.110`, распакованный в `chm11-msmapp/`, даёт наиболее конкретные документированные model surfaces:

| Семейство | Доказательство | Что уже/чего не хватает в schemkit |
|---|---|---|
| BJT | `Transistors4.html:21–22` — parasitic emitter/base/collector resistances и junction/diffusion/substrate capacitances; `Transistors5.html:21–22` — AC small-signal Gummel–Poon | schemkit имеет только Ebers–Moll (`README.md:17`, `PROJECT_STATE.md:31`) |
| MOSFET | `Transistors21.html:21–25` — 3/4-terminal; `Transistors22.html:21–22` и `Transistors23.html:21–22` — depletion/enhancement; `Transistors26.html:21–22` — charge storage; `Transistors27.html:21–25` — CGB/CGS/CGD; `Transistors29.html:21–25` — thermal model | нет MOSFET (`README.md:81–82`) |
| JFET/GaAsFET/IGBT | `Transistors30.html:21–25`; `Transistors35.html`–`Transistors37.html` — Statz; `Transistors38.html:21–28` | отсутствуют; лучше отдельными моделями после базовой nonlinear infrastructure |
| Diode/LED/temperature | `Transistors26.html`, `Basic32.html:31–34` — `TEMP`, `TC1`, `TC2`, `TNOM`; `Sources54.html:20–29` — thermal noise | diode/LED есть, thermal/noise models нет |
| Transformer | `Basic50.html:20–47` — ideal turns ratio; `Basic51.html:20–28` — saturation, winding/leakage/core geometry | отсутствуют; полезны для power/RF |
| Op-amp | `Analog6.html:20–25` — 3-terminal virtual op-amp, finite gain/single pole/offsets; `Analog7.html:20–23` — slew rate и output current limiting | schemkit имеет ideal VCVS macro (`PROJECT_STATE.md:24`), без supply clipping/GBW/slew |
| ADC/DAC/digital | `Mixed18.html:20–28` — ideal 8/16-bit ADC, Vref/SOC/EOC/Tconv; `Mixed2.html:20–22` — ADC/DAC; `Sources64.html:20–30` и `Sources65.html:20–25` — digital constants; `MiscDigital15.html:20–23` — digital state machine | отсутствуют; отдельный digital-domain scope |
| Behavioral/ABM | `Basic45.html:20–28`, `Basic46.html:20–28` — advanced inductor с Rdc/Cp/Rp и ABM source; `Basic47.html:20–28` — Arbitrary SPICE Block | schemkit уже имеет B sources, поэтому это дешевле, чем vendor binary integration |
| Noise/AC/table sources | `Sources54.html:20–29`, `Sources8.html:20–22`, `Sources62.html:20–22` | source-side extension gaps |

`Sources8.html:36–41` документирует per-source distortion frequency magnitude/phase и различает harmonic/intermodulation. Это полезнее, чем копирование конкретного vendor model: можно добавить источники с управляемыми спектральными параметрами и проверяемыми transient fixtures.

Не доказано и не предлагается как факт: полный список MOSFET `LEVEL`, все proprietary vendor models, точная численная семантика XSPICE и полная поддержка S-параметров. В отчёте эти пункты должны оставаться открытыми вопросами.

### 3.6 Инструменты и интерактивная симуляция

Официальный `multisim_rus.pdf:336–355` описывает:

- Logic Analyzer: до 16 digital signals, internal/external clock, pre/post-trigger samples (`p.336–339`);
- Distortion Analyzer: THD и SINAD (`p.342–343`);
- Spectrum Analyzer и Network Analyzer/S-parameters (`p.343`);
- Four Channel Oscilloscope: до четырёх каналов, Y/T и A/B/Lissajous/hysteresis, timebase, trigger, cursors и pre/post-during simulation viewing (`p.348–355`).

В `payload11-core/` присутствуют `spec_an`, `netan`, `bode`, `grapher`, `distor`, а в 11 SFX archive listing — `SignalAnalyzer`, `SignalGenerator`, `StreamingGenerator`, `BjtAnalyzer`, `Impedometer` и `LVInstrIF821/851/861/900`. `Sources64/65` и `Basic27` показывают digital/interactive sources и switch packs.

Переносимая идея для schemkit — не копировать LabVIEW DLL, а сделать runtime-сервис измерений поверх существующего solver/report model: channel selection, trigger/pre/post windows, cursors, THD/SINAD, spectrum view и сохранение waveform data. schemkit уже имеет SVG chart, CSV export и node picker (`README.md:22`, `PROJECT_STATE.md:117–119`), поэтому это естественное расширение существующей архитектуры.

### 3.7 Что можно переиспользовать без копирования

Безопасные для schemkit объекты:

1. публично документированное поведение `.cir` и пример RC netlist из PDF;
2. идеи analysis sweeps, measurements, cursor/export UX;
3. уравнения/названия стандартных SPICE-моделей, если они реализованы независимо в Rust;
4. собственные тестовые схемы и synthetic traces, созданные для schemkit;
5. публично лицензированные пользовательские model cards, если лицензия отдельно подтверждена.

Нельзя безопасно считать переиспользуемыми содержимое `.prz`, proprietary model libraries, `.ewprj/.ms*`, packed CAB payloads, DLL или содержимое `KeyGen`. В отчёте не цитируются и не переносятся такие данные; используются только названия компонентов и документированные параметры.

### 3.8 Разница поколений 10 и 11

10.1.1 и 11.0.2 используют одну общую MSP/CAB/resource architecture и одинаковые core/pro слои. В 11 легче получить структурированную документацию: в `book/` есть `multisim_rus.pdf` и `Multisim9 for Educator_Russian.pdf`, а `payload11-pro` содержит `msmapp.chm1` и `multisim.chm`. Core 11 заметно больше по числу ресурсов и содержит более современные analysis/instrument components. Это полезный reference для feature discovery, но не доказательство, что 11 нужна schemkit как runtime dependency.

## 4. Proposals for schemkit (таблица: Feature | Why it matters (evidence) | Effort S/M/L | Where | Data reuse | Risk)

Приоритет: `P0` — быстрый практический разрыв, `P1` — сильный инженерный прирост, `P2` — отдельный большой домен. Effort — S/M/L для одного небольшого MVP-инкремента, не оценка полного industrial parity.

| Feature | Why it matters (evidence) | Effort S/M/L | Where | Data reuse | Risk |
|---|---|---|---|---|---|
| P0: завершить round-trip `.cir` | Multisim документирует `.cir` (`SCH_CAP.ewstr:74,167`), а PDF p.483–485 даёт текстовый fixture; `CompEdit.ewstr:222` показывает отдельную SPICE-load error path | S | `schemkit-core` netlist, CLI, regression tests | Только собственный RC fixture и публичный синтаксис | Низкий; нужен careful SPICE sign-convention |
| P0: единый sweep/batch API | UI strings перечисляют DC, parameter, temperature, AC/transient sweeps (`CNC_SnapIn.ewstr:505–523`) | M | `schemkit-core` analysis traits, CLI, UI | Семантика из документации; не vendor data | Численная стоимость sweep может быть большой |
| P1: Fourier/THD | `multisim_rus.pdf:422`, `Distortion Analyzer` p.342–343, `Sources8.html:36–41` | M | новый postprocess/analysis, `schemkit-plot`, UI | Формат результата и критерии измерения | Окно/число гармоник и normalization требуют тестов |
| P1: noise analysis | `multisim_rus.pdf:424`, `asysdll.ewstr:182`, noise/noise-figure UI strings | M | solver/analysis и отдельный result type | Документированная семантика; synthetic passives/sources | Сложность AC noise covariance и units |
| P1: distortion analysis | `multisim_rus.pdf:429`, THD/SINAD на p.342–343 | M | postprocessing поверх transient/AC | Собственные fixtures для 1/f, THD, SINAD | Не смешивать harmonic/intermodulation и wrong-source metrics |
| P1: Grapher/Bode/cursors/export | Four-channel scope p.348–355; `bode`/`grapher` binaries; schemkit уже имеет Bode/CSV (`README.md:22`) | S/M | `schemkit-plot`, UI `ResultsPanel`, CLI export | Собственный trace data model | UI scope creep; удержать простой MVP |
| P1: SPICE diagnostics и parser extensions | 122 `IDS_*` строки и regression-test labels в `spiceparser.dll` | M | `schemkit-core` parser, diagnostics/tests | Названия стандартных constructs; не бинарный код | Неполная XSPICE-совместимость; нужен fail-fast |
| P1: behavioral op-amp macromodel | `Analog6/7.html`; schemkit уже имеет B sources (`PROJECT_STATE.md:33`) | M | core device model + UI component metadata | Независимая реализация documented gain/pole/slew/current limits | Supply rails и convergence требуют отдельных fixtures |
| P1: BJT Gummel–Poon + parasitics/caps | `Transistors4.html:21–22`, `Transistors5.html:21–22`; gap зафиксирован в schemkit README | M | core BJT model, AC/transient tests | SPICE-параметры и собственные тестовые схемы | Численная устойчивость, reverse/injection, frequency-dependent behavior |
| P2: MOSFET/JFET/IGBT/thermal | `Transistors21–23`, `26–30`, `38`; MOSFET отсутствует | L | core nonlinear device registry, tests, UI | Публичные equations/parameters; не proprietary `.prz` | Большой объём model validation |
| P2: ADC/DAC/digital state machine | `Mixed2.html`, `Mixed18.html`, `Sources64/65.html`, `MiscDigital15.html` | L | отдельный digital simulation layer + UI | Собственные protocol fixtures | Event scheduling, mixed-signal semantics, scope |
| P2: interactive instruments | Logic Analyzer, scope, distortion, spectrum, network analyzer (PDF p.336–355) | M/L | runtime measurement service, Tauri UI | Собственный measurement API; не LabVIEW DLL | UX и real-time performance |
| P2: RF/S-parameters | Network Analyzer p.343 и RF component family | L | отдельный RF analysis/adapter | Только документированные RF equations/данные | Высокая сложность, зависит от базового AC solver |

Рекомендуемый порядок: сначала P0 `.cir`/sweeps, затем P1 Fourier/noise/distortion/Grapher/parser/op-amp/BJT, и только после regression infrastructure — P2 device и RF domains. Не начинать с native Multisim import или полного списка LabVIEW-инструментов.

## 5. Dead ends / что игнорировать

1. **Прямой импорт `.ms10/.ms11/.ewprj`.** Формат `PA19` бинарный и не имеет надёжно наблюдаемой текстовой структуры. Не строить importer по догадкам; effort L/неопределённый, лицензионный и форматный риск высокий.
2. **Обратная разработка `PA19`, `spiceparser.dll` или packed CAB payload.** Это не даёт легально переиспользуемого формата и противоречит read-only/reference-only рамке.
3. **`Multisim 10.dat` как источник схем.** `file` показывает PE32, а `7z` не открывает его как архив; текстовой netlist из него не получен.
4. **Надежда на полный RAR-пакет.** 7z 17.05 возвращает `Unsupported Method`; `unar` — только исследовательский fallback, не зависимость schemkit. Solid archive 11 дал частично повреждённые `.ewstr`.
5. **Копирование `.prz`, `.usr`, model libraries или payload-файлов.** Лицензия и происхождение каждого файла не подтверждены; безопасно использовать только собственную реализацию и разрешённые fixtures.
6. **Копирование DLL/LabVIEW-инструментов.** Идея уровня приборов полезна, но Windows/proprietary runtime не переносится в Rust/Tauri.
7. **`KeyGen` и любые crack/license-bypass компоненты.** Полностью исключены; их содержимое не открывалось и не является источником функциональных или форматных выводов.
8. **Полный industrial parity в первом инкременте.** Не пытаться одновременно реализовать все 16-channel logic, S-parameters, все vendor models и все sweep modes; сначала измеримый P0/P1 слой.

## 6. Verification commands

Команды ниже предназначены для повторяемой read-only проверки. Переменные нужно задать в shell; команды не запускают Windows-бинарники и не требуют `cargo`.

```bash
ARCH10='/Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs/Multisim 10.1.1(10.1.372)'
ARCH11='/Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs/Multisim 11.0.2'
RAW='/Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs/multisim'
SCRATCH='/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/multisim'
```

Проверка версий и частей installer:

```bash
python3 - <<'PY'
from pathlib import Path
for p in [Path('/Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs/Multisim 10.1.1(10.1.372)/Circuit Design Suite 10.1.1/setup.ini'), Path('/Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs/Multisim 11.0.2/Circuit Design Suite 11.0.2/setup.ini')]:
    for i, line in enumerate(p.read_text(errors='replace').splitlines(), 1):
        if i in range(23, 30) or i in range(60, 78):
            print(f'{p}:{i}: {line}')
PY
```

Проверка scratch и количества файлов:

```bash
du -sh "$SCRATCH"
python3 - <<'PY'
from pathlib import Path
p = Path('/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/multisim')
print('files', sum(1 for x in p.rglob('*') if x.is_file()))
print('dirs', sum(1 for x in p.rglob('*') if x.is_dir()))
print('chm files', sum(1 for x in (p / 'chm11-msmapp').rglob('*') if x.is_file()))
PY
```

Проверка типов native/SFX файлов:

```bash
file "$RAW/Multisim 10.1.exe" "$RAW/Multisim 10.dat"
7z l -ba "$SCRATCH/msp10-core/PCW_CAB_Family1" 2>/dev/null | wc -l
7z l -ba "$SCRATCH/msp10-pro/PCW_CAB_Family1" 2>/dev/null | wc -l
7z l -ba "$SCRATCH/msp11-core/PCW_CAB_Family1" 2>/dev/null | wc -l
7z l -ba "$SCRATCH/msp11-pro/PCW_CAB_Family1" 2>/dev/null | wc -l
```

Проверка упаковки native schematic:

```bash
file "$SCRATCH/payload10-pro/rfamplifier.ms101.EWB.PRO.101" "$SCRATCH/payload11-pro/getting_started_1.ms11.EWB.PRO.110"
xxd -l 16 "$SCRATCH/payload11-pro/getting_started_1.ms11.EWB.PRO.110"
strings -n 8 "$SCRATCH/payload10-core/spiceparser.dll.EWB.CORE.101" | python3 -c 'import sys; s=sys.stdin.read().splitlines(); print("all", len(s)); print("IDS", sum(x.startswith("IDS_") for x in s)); print("TESTING", [x for x in s if "TESTING" in x])'
```

Проверка локализованных строк с учётом UTF-16LE:

```bash
python3 - <<'PY'
from pathlib import Path
root = Path('/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/multisim/unar10-russian/Circuit Design Suite 10.1/stringfiles/Russian')
for name, wanted in {'SCH_CAP.ewstr': (74, 167, 255, 1265, 1266), 'CompEdit.ewstr': (74, 222)}.items():
    text = (root / name).read_text(encoding='utf-16')
    lines = text.splitlines()
    for n in wanted:
        print(f'{root/name}:{n}: {lines[n-1]}')
PY
```

Проверка CHM и PDF без GUI/Windows runtime:

```bash
7z l -ba "$SCRATCH/payload11-pro/msmapp.chm1.EWB.PRO.110" | wc -l
file "$SCRATCH/payload11-pro/msmapp.chm1.EWB.PRO.110"
"/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/.venv/bin/python" - <<'PY'
from pypdf import PdfReader
p = '/Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs/Multisim 11.0.2/book/multisim_rus.pdf'
r = PdfReader(p)
for page in (295, 296, 411, 413, 417, 422, 424, 429, 450, 483, 484, 485, 348, 349, 342, 343):
    text = (r.pages[page - 1].extract_text() or '').replace('\n', ' ')
    print(f'page {page}: {text[:300]}')
PY
```

Проверка, что изменён только отчёт, выполняется отдельно в каталоге проекта:

```bash
cd /Volumes/Netac_SSD/ai-workstation/Projects/schemkit
python3 - <<'PY'
from pathlib import Path
p = Path('docs/reference-research/multisim.md')
text = p.read_text()
required = [
    '# NI Multisim (10 / 11) — reference research',
    '## 1. Package inventory',
    '## 2. Что извлечено (пути, размеры, счётчики)',
    '## 3. Findings',
    '## 4. Proposals for schemkit',
    '## 5. Dead ends / что игнорировать',
    '## 6. Verification commands',
]
missing = [x for x in required if x not in text]
print('report bytes', len(text.encode()))
print('missing sections', missing)
PY
```

Исходные архивы и extracted payloads не должны изменяться при проверке; допустимый результат этой сессии — новый report-файл в `docs/reference-research/` и read-only scratch с лимитом 1.5 GB.
