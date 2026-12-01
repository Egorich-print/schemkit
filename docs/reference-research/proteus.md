# Proteus 8 — reference research
> Автор: субагент · Дата: 2026-09-24 · Источник: `/Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs/Proteus 8.4 SP0/`; `/Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs/Proteus 8.9 SP2  28501  Portable/`; `/Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs/Proteus Professional v8.13 SP0 Build 31525/`; `/Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs/proteus8.17.SP5/`

## 1. Package inventory

Исследование выполнено без запуска Windows-бинарников. Для исходных каталогов использованы только `file`, `stat`, `7z l -ba`/`7z x` и `strings -n 8`. В четырех исходных каталогах нет обычного развёрнутого дерева Proteus: три пакета — один PE-файл, а 8.4 содержит setup, отдельный updater и текстовый readme.

| Сборка | Наблюдаемое содержимое | Доказательство | Практическая ценность |
|---|---|---|---|
| Proteus 8.4 SP0 | `Proteus 8.4 SP0 Pro-Demo Setup.exe` — 280,152,664 bytes, PE32; `7z l -ba` показывает 38 записей и opaque payload `[0]` размером 279,733,312 bytes. `ReadMe.txt` — 485 bytes, ISO-8859/CRLF. | `file ".../Proteus 8.4 SP0/Proteus 8.4 SP0 Pro-Demo Setup.exe"` → `PE32 executable (GUI) Intel 80386`; `7z l -ba ...` → `[0] 279733312`; `7z l -ba ... | wc -l` → `38`; `ReadMe.txt:L1-L7`. | Только безопасная проверка упаковки. Установщик и updater не извлекались и не запускались. |
| Proteus 8.9 SP2 Portable | `Proteus 8.9 SP2 Pro Portable.exe` — 1,577,022,193 bytes logical size, PE32; `du` показывает 497M disk usage. `7z l -ba` не открывает файл как архив. | `file` → `PE32 executable (GUI) Intel 80386`; `7z l -ba` → `ERROR: ... Can not open the file as archive`; `stat` → `1577022193 bytes`; `du -sh` → `497M`. | Самый полезный источник строковых метаданных: `strings` показывает Proteus/ISIS/ARES/VSM/PROSPICE. Файл не извлекался. |
| Proteus Professional 8.13 SP0 | `Proteus 8.13 SP0 Pro.exe` — 467,780,915 bytes, PE32; `7z l -ba` также не открывает как архив. | `file` → `PE32 executable (GUI) Intel 80386`; `7z l -ba` → `Can not open the file as archive`; `stat` → `467780915 bytes`; `strings` → `Inno Setup Setup Data (5.5.7)`, `SetupLdr`, `ADVINSTSFX`. | Виден только Inno Setup stub/упаковщик; содержимое Proteus и документация не извлечены. |
| Proteus 8.17 SP5 | `proteus8.17.SP5.exe` — 702,088,368 bytes, PE32; `7z l -ba` показывает 39 записей и `[0]` размером 701,662,944 bytes. Отдельно `avr_tiny0series.zip` — 180,529 bytes. | `7z l -ba ... | wc -l` → `39`; `7z l -ba` → `[0] 701662944`; `file` → PE32; `7z x` выбирает `[0]`; `7z l -ba avr_tiny0series.zip` → одна запись `avr_tiny0series.dll`, 444,416 bytes. | Из payload удалось получить только opaque installer data, а из ZIP — один Proteus VSM DLL для AVR Tiny0. |

Дисковое потребление исходных пакетов: `du -sh` → `269M` (8.4), `497M` (8.9), `446M` (8.13), `670M` (8.17). Это не сумма логических размеров: у 8.9 `stat` сообщает 1,577,022,193 bytes, а `du` — 497M.

### Текстовые ресурсы и ограничения инвентаризации

1. Реальный standalone-текст найден только в `Proteus 8.4 SP0/ReadMe.txt`; содержимое использовано только для инвентаризации: `ReadMe.txt:L1-L7`.
2. В 8.9 строковые ссылки указывают на `ARES.CHM` (`S89:L165947`), `Help\\User_Guide.pdf` (`S89:L44269`), `manufacturing_notes.pdf` (`S89:L166084`), `BOMTemplates.ini` (`S89:L22904`), `WIN32S.INI` (`S89:L165676`) и `index.html` (`S89:L28616`). Это доказательство имён/ссылок, но не извлечённые документы.
3. В 8.17 ZIP находится только `avr_tiny0series.dll`; CHM/PDF/HTML/RTF/XML/INI/CFG/LIB/CIR/NET/MOD/INC в исходном дереве не обнаружены. `avr_tiny0series.zip` не содержит текстовой схемы или netlist.
4. Служебные бинарные/конфигурационные записи исходных пакетов не исследовались и не использовались.

## 2. Что извлечено (пути, размеры, счётчики)

| Scratch-путь | Размер | Тип/получено | Доказательство |
|---|---:|---|---|
| `/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/proteus/p817/[0]` | 701,662,944 bytes | Извлечён только payload `[0]` из 8.17; `file` определяет его как `data`; `7z l` этот файл не открывает. | `7z x -y -o".../p817" ".../proteus8.17.SP5.exe" "[0]"`; вывод 7z: `Size: 701662944`, `Everything is Ok`; затем `file` → `data`. |
| `/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/proteus/p817/avr/avr_tiny0series.dll` | 444,416 bytes | Извлечён из `avr_tiny0series.zip`; PE32 DLL. | `7z x -y -o".../p817/avr" ".../avr_tiny0series.zip"`; `file` → `PE32 executable (DLL) (GUI) Intel 80386`. |
| Всего scratch | `du -sh` → `670M`; сумма двух перечисленных файлов — 702,107,360 bytes | Ниже лимита 1.5 GB. | `du -sh "/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/proteus"`. |

`strings -n 8` не создавал новые проектные файлы: это только чтение и вывод в терминал/временный вывод opencode. Основной результат для форматов и моделей получен из 8.9; 8.13 дал только строки Inno Setup stub, а 8.17 — строки opaque installer data и AVR DLL. Windows-бинарники не исполнялись.

Извлечение 8.17 сопровождалось предупреждением 7z `Checksum error` на PE, но сам `[0]` был извлечён полностью; повторная проверка `file`/`7z l` показала, что payload остаётся нестандартным архивом. PDF через pypdf не открывался, потому что ни одного PDF-файла не удалось извлечь.

## 3. Findings

### 3.1. Границы доказательств и архитектура Proteus

В 8.9 строки явно разделяют ISIS, ARES и SPICE-подсистемы: `SYSTEM (ISIS/PROSPICE)` (`S89:L185381-L185394`), `PROTEUS VSM - VIRTUAL SYSTEM MODELLING` (`S89:L185666`) и `ISIS SCHEMATIC FILE` (`S89:L32780-L32798`). Это полезная модель разделения, но не спецификация формата.

`S89` ниже означает вывод команды `strings -n 8` на исходном 8.9 EXE. Номера строк относятся к этому выводу, а не к строкам исходного файла. Короткие строки используются только как доказательство поведения; проприетарные model decks и DLL в отчёт не копируются.

Основные положительные выводы:

- Proteus имеет текстовую/model-format сторону, но не найдено открытой спецификации `.dsn` или LISA.
- 8.9 — единственная исследованная сборка с большим количеством доступных строк о PROSPICE, моделях, анализах и библиотеках.
- 8.13 и 8.17 не позволили получить внутренние Proteus-файлы разрешёнными командами; их findings нельзя автоматически приписывать 8.9.
- 8.4 и 8.17 — установочная упаковка, а не готовый набор открытых sample-файлов.

### 3.2. Форматы и текстовый netlist

#### 3.2.1. Проект, схема и PCB

| Объект/формат | Что подтверждено | ASCII/бинарный статус | Следствие для schemkit |
|---|---|---|---|
| ISIS schematic `.dsn` | `ISIS SCHEMATIC FILE`, `ISIS SECTION V3.5`, `ISIS CIRCUIT FILE` (`S89:L32780-L32798`); UI-фильтр `Design files (*.dsn *.ses)` (`S89:L44100`). | Внутренний формат и наличие object records видны по строкам, но standalone `.dsn` не найден. Нельзя доказать наличие ASCII-части. | Не начинать полный reverse-engineering. Нужен только стандартный text/netlist путь. |
| Session `.ses` | `Session Files (*.ses *.SES)` и `Save As Session` (`S89:L44082-L44083`, `L44326-L44330`). | Только имя/назначение; бинарность не установлена. | Не включать в MVP. |
| PCB/ARES | `ARES.CHM` (`S89:L165947`), `*PARTLIST`, `*NETLIST` (`L166018-L166023`), CAM/Gerber/NC drill и stackup строки (`L165955-L166083`). | ARES — отдельный PCB-контур; открытый schema не найден. | Не обещать Proteus PCB parity. |
| Package/model metadata | `PACKAGE=TO263`, `SPICEPINS=C,G,E`, `SPICELIB=IRIGBT` (`S89:L1873857-L1873873`). | Это текстовая metadata-карта, но не полный PCB/3D/модельный формат. | Использовать только идею pin/package metadata. |

#### 3.2.2. LISA и model-format netlist

Строки 8.9 показывают два уровня текстового представления:

- `LISA MODEL DESCRIPTION FORMAT 3.0` с секциями `*PROPERTIES`, `*MODELDEFS`, `*PARTLIST`, `*NETLIST` (`S89:L12305905-L12305946`). Внутри есть records вида `Q...,BJT`, `J...,JFET`, `D...,DIODE` и список pin/net связей (`L12305914-L12305932`).
- `LISA MODEL DESCRIPTION FORMAT 8.0` (`S89:L12316857-L12316869`) с `U1,SUBCKT,OPAMP`, `SPICEPINS="+IP,-IP,V+,V-,OP"` и явным списком pin/net records.
- `SPICE LIBRARY` и `SPICELIB`/`SPICEMODEL`/`SPICEFILE` (`S89:L165645-L165658`, `L250007-L250010`) показывают связь component metadata с внешней SPICE library.

Важно: это доказывает существование текстовой model-description/netlist-формы, но не открывает её как стандарт. В пакетах нет standalone `.cir`, `.net`, `.mod`, `.lib` или `.inc`, которые можно было бы легально и независимо проверить как полный schema.

#### 3.2.3. SPICE-подобная сторона

Наиболее открытая для переиспользования часть — обычный SPICE-подобный deck:

- UI-команды: `Netlist Compiler — Generate netlist for all or part of current design` и `Model Compiler — Generate model-format netlist for current sheet` (`S89:L188201-L188204`).
- `GETSPICE - Get SPICE model files from library`, ключи `-D`, `-A`, `-F`, `-L` и сообщение `Created SPICE file` (`S89:L165600-L165610`).
- Parser/linking строки: `.include`, `SPICE input deck...`, `SUBCKT`, `SPICEPINS`, `Loaded SPICE model` (`S89:L250217-L250238`).
- Встречаются `.SUBCKT`/`.ENDS`, `.MODEL`, BJT/diode/opamp netlists и выражения `VALUE={...}` (`S89:L12331333-L12331432`).
- В LISA model mapping видны параметры `GAIN`, `CMRR`, `FT`, `SR`, `IB`, `IBOS`, `VOS`, `VPLIM`, `VNLIM` (`S89:L12316885-L12316891`).

**Ответ на отдельный вопрос:** да, у Proteus есть текстовая netlist/model-format сторона и импорт/экспорт SPICE-like deck; она поддерживает как минимум component/model linking, `.include`, subcircuits, device cards и model libraries. Но это не доказательство открытой или полностью документированной схемы. Для schemkit рационально реализовать стандартный `.cir` subset, а не пытаться читать LISA как открытый формат.

#### 3.2.4. Оценка импорта Proteus в schemkit

| Уровень | Содержание | Оценка |
|---|---|---|
| S | Проверка/отказ на `.dsn` с понятным сообщением; сохранить существующий `.cir` → `.skproj`/JSON путь. | Нужен сразу, почти не добавляет риска. |
| M | Импорт/экспорт стандартного SPICE `.cir`: `.include`, `.subckt`, `.model`, `.param`, B/Q/J/M/D/X cards, diagnostics и round-trip. | Максимальная практическая польза для агентов; текущий parser уже имеет базовую SPICE-структуру. |
| L | Адаптер LISA/MDF для авторизованных sample-файлов: `*PARTLIST`, `*MODELDEFS`, `*NETLIST`, `SPICELIB`, `SPICEPINS`. | Только после получения легально доступных samples; прямой parser не рекомендуется. |
| XL | Полный `.dsn` + PCB/ARES + hierarchical sheets + geometry/package round-trip. | Не нужен для текущего schemkit; нет доказательства открытого schema и нет sample-файлов. |

### 3.3. Покрытие моделей и gap-таблица

| Категория | Доказательство Proteus | Текущий schemkit | Gap |
|---|---|---|---|
| MOSFET | `Only MOS device levels 1-7 are supported in this binary` (`S89:L349366-L349395`), отдельные `LEVEL 1 MOSFETS` (`L350201-L350205`), проверки `BSIM3V3` (`L350173-L350190`, `L351591-L351595`). В одном бинарнике также есть строки `BSIM1/BSIM2/MOS6/BSIM3 not available`, поэтому нельзя считать все уровни гарантированно включёнными. | `Component::Mosfet` есть, но stamping временной модели и AC оставлены placeholder (`crates/schemkit-core/src/solver.rs:L825-L827`, `L974-L977`); `PROJECT_STATE.md:L136` фиксирует отсутствие MOSFET. | Высокий. Сначала рабочий Level 1, затем Level 3/limited BSIM; не обещать сразу 1–7. |
| BJT | LISA records `QAP/Q1N/Q2N/QOUT` с NPN/PNP, `BJT`, `BETAF`, `ISAT` (`S89:L12305914-L12305918`); параметры SPICE включают forward/reverse Early, base/emitter/collector resistance и junction capacitances (`L350295-L350329`). | Ebers–Moll NPN/PNP; `README.md:L17`, `PROJECT_STATE.md:L31`; нет Early, ohmic parasitics и junction capacitance. | Средний: добавить VAF/RB/RE/RC/Cje/Cjc/Cjs и AC stamps. |
| Диоды | LISA records `D...DIODE` (`S89:L12305927-L12305932`), generic LED/SC/tunnel/Zener library (`L1509466-L1509469`), spice diode parameters (`L350411-L350438`). | Diode Newton + LED (`README.md:L17-L18`, `PROJECT_STATE.md:L19-L24`). | Средний: базовая поддержка есть; не хватает breadth breakdown, capacitance, temperature/flicker noise. |
| JFET | `JON/JST,NJFET,JFET` (`S89:L12305925-L12305926`), N/P JFET и G-S/G-D capacitance parameters (`L351228-L351241`). | Нет JFET. | Средний/большой: добавить отдельный nonlinear companion. |
| MESFET | `N-type or P-type MESfet model`, pinch-off/saturation/channel modulation (`S89:L351247-L351259`). | Нет. | Низкий приоритет, но отдельный S/M primitive после JFET. |
| IGBT | Library records `SUBCAT=IGBT`, `PRIMITIVE=ANALOG,SUBCKT`, `SPICEPINS=C,G,E`, `SPICELIB=IRIGBT` (`S89:L1873860-L1873873`). Это макромодель/подсхема, а не доказанный компактный IGBT solver device. | Нет IGBT и нет полноценного `.subckt`. | Большой: сначала generic SUBCKT, затем специализированная модель. |
| Аналоговые ключи | `VSWITCH`, `CSWITCH`, `DSWITCH` с `RON/ROFF`, thresholds и `RTSWITCH` (`S89:L250081-L250094`, `L250140-L250141`). | Есть ideal on/off switch, без RON/ROFF/controlled threshold semantics. | Средний: добавить voltage/current controlled switch с finite resistance. |
| Трансформаторы | Simple/center-tap/multi-winding/three-phase/saturated transformer library entries (`S89:L1509392-L1509463`); properties `LP`, `LS`, `M`, `RP`, `RS` (`L1510210-L1510223`), saturation/flux/leakage properties (`L1513579-L1513669`). | Есть отдельный L, но нет mutual inductance/transformer primitive. | Большой: ideal/coupled transformer — M, saturation — L. |
| Операционные усилители | Ideal/single-pole OPAMP library entries (`S89:L1509296-L1509298`); OPAMP SUBCKT с 5 pins и supply rails (`L12316868-L12316876`); macromodel с BJT, dominant pole, clamps и output stage (`L12331357-L12331432`). | Finite-gain VCVS + RIN; нет supply clipping, GBW, slew, output impedance (`README.md:L17`, `PROJECT_STATE.md:L24`, `L138`). | Средний для generic supply-aware model, большой для полного набора vendor macro-models. |
| Логические primitive | `INVERTER`, `BISTABLE`, `TRIBUFFER`, `BIBUFFER`, `SHIFTREG`, `SELECTOR`, `FUNCTION`, `COMPARATOR` (`S89:L30958-L30968`), digital I/O subcircuits (`L12361001-L12361082`). | Нет digital event engine. | Большой: отдельный event-driven mixed-signal слой. |
| EasyHDL/скриптовые digital models | `[EASYHDL] loading script`, ошибки, breakpoint/single-step/function-step и `EASYHDL.dll` (`S89:L37739-L37760`). | Нет. | Большой; отдельный минимальный scripting API, не смешивать с analog solver. |
| Микроконтроллеры | Извлечённый `p817/avr/avr_tiny0series.dll`: `strings -n 8` показывает `ATTINY202`, `ATTINY402`, `ATTINY204`, `ATTINY404`, `ATTINY804`, `load_hex`, `load_ubrof`, `load_coff`, `load_elf`, `load_obj`, `LOADERS.DLL`, `AVR\\CPU Registers`. | Нет MCU. | Очень большой/XL; DLL не переиспользовать. |
| VHDL | В 8.9 есть `QsciLexerVHDL` (`S89:L255778-L255783`), то есть доказательство VHDL editor/lexer, но не VHDL simulation engine. | Нет VHDL. | Не считать поддержку VHDL доказанной; отдельный внешний runtime/другой язык, абсолютно не нужен для MVP. |
| PCB/схемотехника | ISIS/ARES, package/pin metadata, `ARES.CHM`, netlist/PCB synchronization и CAM output (`S89:L165945-L166094`, `L1873857-L1873873`). | KiCAD schematic/PCB parity уже есть (`README.md:L21`, `PROJECT_STATE.md:L84-L87`). | Не добавлять Proteus PCB parser; максимум — neutral metadata exchange. |

### 3.4. Анализы, инструменты и UX

#### 3.4.1. Analysis matrix

В строке меню 8.9 перечислены `TRANSIENT`, `FREQUENCY RESPONSE`, `DC SWEEP`, `AC SWEEP`, `DC TRANSFER CURVE`, `NOISE`, `DISTORTION`, `FOURIER`, `INTERACTIVE` и `CONFORMANCE` (`S89:L185611-L185650`). schemkit уже имеет DC, transient и AC, `.meas` и PSD (`README.md:L18-L20`), но прямо фиксирует отсутствие `.noise`/`.disto` (`PROJECT_STATE.md:L142`).

| Возможность | Референс Proteus | Отсутствующее/слабое место schemkit | Размер |
|---|---|---|---|
| DC sweep | Отдельный `DC SWEEP ANALYSIS`, `dcsw_edit` (`S89:L185625-L185627`). | Только operating point; нужен sweep API/CLI JSON. | M |
| AC sweep | `AC SWEEP ANALYSIS`, magnitude/phase UI. | Уже есть single-frequency solve и UI Bode; нужен удобный sweep/agent output. | S/M |
| Noise | `NOISE ANALYSIS`, input/output noise (`S89:L185635-L185639`). | Нет noise analysis. | M |
| Fourier | `FOURIER ANALYSIS`, `fft_edit` (`S89:L185647-L185649`). | Есть radix-2 FFT/PSD, но не пользовательский Fourier analysis. | M |
| Distortion/transfer | `DISTORTION ANALYSIS`, `DC TRANSFER CURVE` (`S89:L185631-L185645`). | Нет `.disto`, transfer curve. | M/L |
| Interactive/real-time | `INTERACTIVE ANALYSIS`, `Real Time Simulation failed to start`, excessive CPU warning, voltage/current/digital breakpoints (`S89:L185650`, `L250136-L250153`). | Есть live re-simulation UI, но нет pause/step/event session и probe runtime. | M/L |
| Conformance | `CONFORMANCE ANALYSIS`, сохранённые/новые результаты, `Verify Graphs`, batch mode (`S89:L185569-L185605`, `L188248-L188257`). | Есть regression tests, но нет пользовательского golden-result workflow. | S/M |

#### 3.4.2. Virtual instruments и probes

Proteus перечисляет `$IOSCILLOSCOPE`, `$ILOGIC ANALYSER`, `$ICOUNTER TIMER`, `$IVIRTUAL TERMINAL`, `$ISPI DEBUGGER`, `$II2C DEBUGGER`, signal/pattern generators и meters (`S89:L185694-L185705`). Отдельно есть `Probe Selector`, `Instrument Selector`, `VPROBE`/`IPROBE`, `SNAPSHOT`, `CONTINUOUS` и real-time switch messages (`S89:L188424-L188426`, `L250096-L250153`).

Слабые места schemkit:

- `Chart.svelte` уже даёт интерактивный SVG, hover/crosshair и легенду (`PROJECT_STATE.md:L117`), поэтому отдельный «осциллограф» не требует нового графического движка.
- UI уже умеет кликать switch и подстраивать potentiometer с автоматическим re-simulation (`PROJECT_STATE.md:L107-L110`); не следует дублировать эту механику.
- Logic analyser, SPI/I2C debugger, counter/timer и breakpoint-driven stepping требуют digital/event runtime, а не только Svelte UI.
- Полезная маленькая идея — единый probe object с `snapshot/continuous` режимом и JSON-историей; это можно сделать текущими `serde`/`serde_json` без нового языка.

#### 3.4.3. UX, который стоит перенять на уровне идей

- `Global actuator key 0..9` и `Assigned active component` (`S89:L188368-L188375`) → единый слой интерактивных override компонентов в core, а не логика только в Svelte.
- `Graph Selector`, `Generator Selector`, `Probe Selector`, `Instrument Selector` (`S89:L188419-L188427`) → компактные панели выбора сигналов/приборов.
- `Simulate Graph`, `View Simulation Log`, `Export Graph Data`, `Verify Graphs` (`S89:L188242-L188257`) → действие `Run`, просмотр structured log, export CSV/JSON и golden comparison.
- Идея «живого» запуска и тюнинга деталей прямо на схеме уже частично реализована в schemkit; следующий слой — pause/step, а не повторная реализация potentiometer tuning.

### 3.5. Примеры/демо для регрессионных тестов парсера

Standalone `.dsn`/`.cir` samples в разрешённых пакетах не найдены. Лучшие найденные текстовые фрагменты полезны как **типы тестовых контрактов**, но их нельзя копировать в schemkit:

| Приоритет | Найденный фрагмент | Что проверять | Ограничение |
|---|---|---|---|
| 1 | LISA 3.0 `Design: 7805` и `7812`, `*PARTLIST`, `*MODELDEFS`, `*NETLIST` (`S89:L12305905-L12305946`, `L12306012-L12306052`). | Секции, record counts, Q/J/D component records, net records, parameter placeholders. | Это vendor model description, не открытая спецификация; нужен собственный синтетический fixture. |
| 2 | LISA 8.0 `oa_multi.pdsprj` и `oa_sbip.pdsprj` (`S89:L12316857-L12316891`). | `SUBCKT` component, `SPICEPINS`, net records, `*MAPPINGS` с `GAIN/CMRR/FT/SR/IB/VOS`. | Не переносить mapping table или proprietary model text. |
| 3 | SPICE-like `OPAMP0`/`AEIOPAMP0` cards (`S89:L12331357-L12331432`). | Subckt expansion, nested controlled sources, diode/BJT cards, `VALUE={...}`, supply pins. | Создать только минимальный independently authored fixture. |
| 4 | Digital `DTOA_STD`, `INTERNALOPAMP`, `MUX`, `NAND` (`S89:L12361001-L12361139`). | Digital parameters, optional power pins, subcircuit calls, delay/state metadata. | Не реализовывать digital engine только ради этих строк. |
| 5 | `p817/avr/avr_tiny0series.dll` (`strings -n 8`, fragments `ATTINY202`, `load_hex`, `AVR\\CPU Registers`). | Проверка только будущего plugin boundary/model manifest. | DLL — proprietary binary; не декомпилировать, не копировать и не запускать. |

### 3.6. Что можно переиспользовать legally и data-wise

Безопасные для schemkit артефакты — это идеи и имена стандартного SPICE-формата, аналитические режимы, JSON-схема результатов, модель pin/package metadata и UX-паттерны. Нельзя считать легальным повторным использованием содержимого LISA/MDF, proprietary model decks, `avr_tiny0series.dll`, внутренних библиотек или reverse-engineered geometry. В этом отчёте используются только короткие строковые фрагменты для доказательства; исходные model/DLL/код в проект не переносятся.

Фактическая версия workspace на момент исследования: `Cargo.toml:L10-L14` всё ещё содержит `edition = "2021"` и `rust-version = "1.70"`. Предложения ниже ориентированы на требуемый Rust 2024/1.98+, но миграция metadata/toolchain должна быть отдельной задачей, а не смешиваться с feature implementation.

## 4. Proposals for schemkit

| Feature | Why it matters (evidence) | Effort S/M/L | Where | Data reuse | Risk |
|---|---|---|---|---|---|
| Расширить `.cir` importer/exporter: `.include`, `.subckt`, `.model`, `.param`, X/Q/J/M/D cards и машинные diagnostics | Proteus явно использует SPICE input deck, `.include`, subcircuits и model linking (`S89:L250217-L250238`, `L188201-L188204`). Для агентов это даёт воспроизводимый headless-вход. | M | `crates/schemkit-core/src/netlist.rs`, `schematic.rs`; CLI flags в `crates/schemkit-cli/src/main.rs` | Только стандартный SPICE-синтаксис и собственные тестовые decks | Несовместимость dialect/неизвестные cards; нужен явный reject-with-diagnostics, а не silent ignore |
| Добавить model-adapter слой для внешних macro-models и сохранять provenance | `SPICELIB`, `SPICEMODEL`, `SPICEPINS`, `.SUBCKT` подтверждены (`S89:L250007-L250010`, `L12316868-L12316876`). | M | `schemkit-core` model registry; `project.rs`/JSON | Собственные registry records, имена стандартных полей | Нельзя смешивать proprietary LISA с canonical `.cir`; нужен whitelist источников |
| Улучшить BJT: Early effect, RB/RE/RC, Cje/Cjc/Cjs и AC/transient stamps | В Proteus видны `VAF`, resistances и capacitances (`S89:L350295-L350329`); schemkit ограничен Ebers–Moll (`PROJECT_STATE.md:L31`). | M | `solver.rs`, `netlist.rs`, `schematic.rs` | Названия стандартных SPICE-параметров; equations — собственные | Регрессии DC gain и numeric stability; incremental rollout с golden fixtures |
| Реализовать MOSFET Level 1, затем Level 3; не обещать сразу 1–7 | В Proteus есть Level 1 иLevel 1–7/BSIM3V3 строки (`S89:L349366-L349395`, `L350201-L350205`, `L351591-L351595`), а schemkit пока имеет placeholder (`solver.rs:L825-L827`). | M → L | `solver.rs`, `netlist.rs`, `kicad.rs`/`project.rs` classification | Только parameter names и documented behavior | Высокий: nonlinear convergence, charge/capacitance, body effect; нужен stepwise scope |
| Добавить JFET и ideal/coupled transformer, затем saturation | JFET и transformer library/property evidence (`S89:L12305925-L12305926`, `L1509392-L1509463`, `L1510210-L1510223`). | L | `solver.rs`, `schematic.rs`, `netlist.rs` | Общие SPICE/LISA parameter concepts; не vendor model files | Transformer mutual inductance и saturation требуют отдельной numeric strategy |
| Generic supply-aware op-amp macromodel | Proteus OPAMP macro имеет supply pins, dominant pole и clamps (`S89:L12316868-L12316876`, `L12331357-L12331432`), а schemkit ограничен finite-gain VCVS (`PROJECT_STATE.md:L24,L138`). | M | `solver.rs`/`schematic.rs`; UI pin mapping | Собственная generic macro; не копировать named vendor decks | Clipping/slew/GBW могут ухудшить Newton convergence; сначала bounded rails |
| Добавить `.noise`, Fourier, transfer curve и DC sweep | Proteus перечисляет `NOISE`, `FOURIER`, `DC TRANSFER CURVE`, `DC SWEEP` (`S89:L185625-L185650`); schemkit уже имеет FFT/PSD и AC/DC/transient (`README.md:L18-L20`). | M | `solver.rs`, `measure.rs`, `results.rs`, CLI | Собственные noise/frequency semantics; FFT std-only | Noise correlations и transfer definitions требуют явной спецификации |
| Интерактивная сессия: pause/continue/step, voltage/current/digital probes, snapshot | Proteus имеет real-time simulation, breakpoints и snapshot/continuous (`S89:L250136-L250153`). schemkit уже умеет live re-simulation (`PROJECT_STATE.md:L107-L110`). | M | `solver.rs` session API, CLI commands, Tauri bridge, `SchematicView.svelte`/`ResultsPanel.svelte` | Только interaction protocol/UX ideas | Нужно сохранять детерминизм; threads/channels можно сделать std-only, но state machine nontrivial |
| Conformance/golden results как CLI gate | Proteus сравнивает сохранённые и новые graph results (`S89:L185569-L185605`); schemkit уже имеет JSON/CSV и regression tests. | S/M | `results.rs`, `measure.rs`, CLI JSON schema, test fixtures | Собственные JSON schema и tolerances | Численные tolerance/platform differences; не смешивать с лицензионными данными |
| Digital event engine + минимальный EasyHDL-подобный scripting | В Proteus есть digital primitives и script stepping (`S89:L30958-L30968`, `L37739-L37754`). | L | новый модуль core рядом с `solver.rs`, затем UI instruments | Только собственные event primitives/JSON schema | Очень большой scope; отдельный mixed-signal solver, не расширение BJT |
| Импорт Proteus `.dsn`/ARES PCB | ISIS/ARES и PCB metadata подтверждены (`S89:L165945-L166094`), но нет samples/open schema. | XL | отдельный future importer, не текущий `kicad.rs` | Нет vendor data; только documented names | Технически и legal-risk high; не рекомендуется и абсолютно не нужно для MVP |
| VHDL co-simulation | Найден только `QsciLexerVHDL` (`S89:L255778-L255783`), не доказательство VHDL engine. | XL / отдельный runtime | отдельный optional adapter | Никакой VHDL implementation data | Потребует другого языка/тяжёлой зависимости или внешнего VHDL tool; абсолютно не приоритет |

## 5. Dead ends / что игнорировать

1. **Лицензионные файлы и updater.** `Grassington North Yorkshire.lxk`, `Licence2.lxk` и `Update ... PRO ENG` не исследовались и не использовались.
2. **8.9/8.13 как архивы.** `7z l -ba` возвращает `Can not open the file as archive`; не нужно тратить время на подбор альтернативных Windows-инструментов. Разрешённый `7z` не дал внутреннего дерева.
3. **8.17 `[0]`.** `file` → `data`, `7z l` → `Can not open the file as archive`; это opaque Inno/installer payload, а не доступный текстовый каталог. Не делать вывод о полном отсутствии/наличии моделей только по этому payload.
4. **`.dsn` parser.** В этих пакетах нет standalone `.dsn`, а строки не доказывают ASCII-часть. Полный Proteus import без легального sample и открытой спецификации — тупик для MVP.
5. **VHDL claim.** `QsciLexerVHDL` доказывает только editor/lexer. Это не следует выдавать за VHDL simulation support.
6. **Vendor model decks и DLL.** Не копировать `.SUBCKT`/model text, LISA/MDF или `avr_tiny0series.dll`; использовать только короткие evidence fragments и независимо написать тестовые fixtures.
7. **Полный PCB/3D/ARES стек.** KiCAD parity уже покрывает практическую потребность schemkit; Proteus PCB integration не должна конкурировать с ним в этом milestone.
8. **Полный цифровой/микроконтроллерный runtime.** Не оправдан до появления собственного event-solver и понятного use case; внешний HDL/AVR DLL не являются переиспользуемыми данными.
9. **Проверка кода во время исследования.** `cargo` не запускался по условию задачи; Rust-код не изменялся.

## 6. Verification commands

Команды ниже повторяют исследование без запуска Windows-кода:

```sh
BASE="/Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs"
file "$BASE/Proteus 8.4 SP0"/* "$BASE/Proteus 8.9 SP2  28501  Portable"/* "$BASE/Proteus Professional v8.13 SP0 Build 31525"/* "$BASE/proteus8.17.SP5"/*
stat -f '%N|%z bytes' "$BASE/Proteus 8.4 SP0"/* "$BASE/Proteus 8.9 SP2  28501  Portable"/* "$BASE/Proteus Professional v8.13 SP0 Build 31525"/* "$BASE/proteus8.17.SP5"/*
du -sh "$BASE/Proteus 8.4 SP0" "$BASE/Proteus 8.9 SP2  28501  Portable" "$BASE/Proteus Professional v8.13 SP0 Build 31525" "$BASE/proteus8.17.SP5"
```

```sh
7z l -ba "$BASE/Proteus 8.4 SP0/Proteus 8.4 SP0 Pro-Demo Setup.exe"
7z l -ba "$BASE/Proteus 8.9 SP2  28501  Portable/Proteus 8.9 SP2 Pro Portable.exe"
7z l -ba "$BASE/Proteus Professional v8.13 SP0 Build 31525/Proteus 8.13 SP0 Pro.exe"
7z l -ba "$BASE/proteus8.17.SP5/proteus8.17.SP5.exe"
7z l -ba "$BASE/proteus8.17.SP5/avr_tiny0series.zip"
7z l -ba "$BASE/Proteus 8.4 SP0/Proteus 8.4 SP0 Pro-Demo Setup.exe" | wc -l
7z l -ba "$BASE/proteus8.17.SP5/proteus8.17.SP5.exe" | wc -l
7z l -ba "$BASE/proteus8.17.SP5/avr_tiny0series.zip" | wc -l
```

Ожидаемые контрольные фрагменты: 8.4 → `38`, 8.17 EXE → `39`, AVR ZIP → `1`; 8.9 и 8.13 → `Can not open the file as archive`.

```sh
mkdir "/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/proteus/p817"
7z x -y -o"/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/proteus/p817" "$BASE/proteus8.17.SP5/proteus8.17.SP5.exe" "[0]"
mkdir "/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/proteus/p817/avr"
7z x -y -o"/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/proteus/p817/avr" "$BASE/proteus8.17.SP5/avr_tiny0series.zip"
file "/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/proteus/p817/[0]"
file "/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/proteus/p817/avr/avr_tiny0series.dll"
stat -f '%N|%z bytes' "/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/proteus/p817/[0]" "/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/proteus/p817/avr/avr_tiny0series.dll"
du -sh "/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/proteus"
```

```sh
strings -n 8 "$BASE/Proteus 8.9 SP2  28501  Portable/Proteus 8.9 SP2 Pro Portable.exe"
strings -n 8 "$BASE/Proteus Professional v8.13 SP0 Build 31525/Proteus 8.13 SP0 Pro.exe"
strings -n 8 "$BASE/Proteus 8.4 SP0/Proteus 8.4 SP0 Pro-Demo Setup.exe"
strings -n 8 "$BASE/proteus8.17.SP5/proteus8.17.SP5.exe"
strings -n 8 "/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/proteus/p817/avr/avr_tiny0series.dll"
```

Ключевые фрагменты, по которым проверялись findings: `PROSPICE.SML`, `GETSPICE - Get SPICE model files from library`, `Only MOS device levels 1-7 are supported in this binary`, `LISA MODEL DESCRIPTION FORMAT 3.0`, `.SUBCKT`, `INTERACTIVE ANALYSIS`, `Real Time Simulation failed to start`, `ATTINY202`, `load_hex`, `Inno Setup Setup Data (5.5.7)`.
