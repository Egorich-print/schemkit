# SPICE corpus gap analysis — reference research
> Автор: субагент · Дата: 2026-09-24 · Источник: /Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs/

## 1. Package inventory

Инвентарь сделан по всему указанному архиву, а не только по двум каталогам `DATA`. Поэтому фактический корпус больше оценки «~350 `.cir`» из задания.

| Объект | Результат |
|---|---:|
| Регулярных файлов всего | 2,427 |
| Полный размер архива | 6,505,379,372 B (примерно 6.06 GiB) |
| Размер прочитанных текстовых `.cir/.lib/.inc/.ME` | 69,602,540 B |
| `.cir` | 632 |
| `.lib` | 280 |
| `.inc` | 2 |
| `.ME` | 1 |
| Уникальные расширения с учётом регистра | 83 |
| Уникальные расширения после lower-case нормализации | 65, включая 7 файлов без расширения |

Распределение целевых файлов:

| Поддерево | `.cir` | `.lib` | `.inc` | `.ME` |
|---|---:|---:|---:|---:|
| `MC11/DATA` / `MC11` | 456 | 198 | 1 | 1 |
| `Micro-Cap 9 Pro/.../CD-Contents/DATA` / `Micro-Cap 9 Pro` | 176 | 152 | 1 | 0 |
| Всего | 632 | 280 | 2 | 1 |

`MC11/0_READ_11.ME` — 2,221 B текст с русским README/настройками MC11, а не файл измерений; директив `.ME` в корпусе нет. Два `.inc` — одинаковые по размеру Micro-Cap global include-файлы (`MC11/Mcap.inc` и `Micro-Cap 9 Pro/mc9.0.0.0 CD-Contents/mcap.inc`), не отдельные SPICE-модели.

Команда evidence: `A1` из §2; в `metrics.json` это `inventory.regular_files`, `inventory.total_bytes`, `inventory.requested_extensions`, `inventory.groups`.

## 2. Что извлечено/проанализировано (пути, размеры, счётчики)

### 2.1 Метод и границы

- Источник не изменялся: скрипт только вызывает `stat/read_bytes/read_text` и пишет результат в `/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/corpus/metrics.json`.
- Архивы не распаковывались; Windows-бинарники не запускались; содержимое кряков/лицензионных обходов не использовалось.
- `.lib` и `.inc` читались как текст. Для `.cir` отдельно выделены native-контейнер Micro-Cap и SPICE-подобный payload: только секции `[Text Area]` с `Len > 0`. Это важно: строки `Arc=`, `Bus=`, `Name=...` и графика не считаются SPICE-элементами.
- Полный SPICE-интерпретатор не запускался. Использовались regex, подсчёт токенов, `.model`/`.subckt`-карточки и продолжения `+`.
- Для `.cir` сохранены два разных счётчика: 1,250,455 физических строк контейнера и 11,503 строки SPICE-подобного payload. Для native schematic дополнительно посчитаны 11,477 объектов `[Comp]`.

### 2.2 Evidence-команды

Все числовые счётчики в отчёте помечены `A1`/`A2`:

```bash
A1='python3 /Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/corpus/analyze_corpus.py /Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs /Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/corpus/metrics.json'
$A1

A2="python3 -c 'import json; p=json.load(open(\"/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/corpus/metrics.json\")); print(p[\"cir\"][\"expected_directives\"]); print(p[\"cir\"][\"elements\"]); print(p[\"lib\"][\"subckt_count_by_extension\"]); print(p[\"lib\"][\"requested_root_matches\"])'"
eval "$A2"
```

`A1` — полный быстрый проход; `A2` — выборка ключевых полей JSON. В отчёте `MC11/...:line` и `Micro-Cap 9 Pro/...:line` — пути относительно корня источника из заголовка.

Контрольный digest текстовых входов после прохода: `6149d7325d9ae7276ea3adc1c934a854da96015d0e913669c2425332f04e020c` (`A1: source_text_sha256`).

### 2.3 Что уже умеет schemkit — baseline для сравнения

- `README.md:16-22,76-87` и `docs/PROJECT_STATE.md:17-49` заявляют R/C/L/V/I/diode/BJT, B, VCVS/VCCS/CCCS/CCVS, идеальный op-amp, DC/TRAN/AC и частичный `.meas`.
- `crates/schemkit-core/src/netlist.rs:126-140` перечисляет поддерживаемый line-based формат; `netlist.rs:148-160` пропускает строки, начинающиеся с `.`, а `netlist.rs:161-347` содержит dispatch по элементам.
- Уже есть: R/C/L/V/I/D/Q/B и фиксированный E/G/F/H (`netlist.rs:161-316`), сканирование `.param` с scalar `parse_value` (`netlist.rs:11-26`) и только NPN/PNP `.model` с `IS/BF/BR` (`netlist.rs:29-59`).
- M-строка принимается, но solver трактует MOSFET как placeholder/open (`crates/schemkit-core/src/solver.rs:547-554,974-976`).
- B-source и expression engine уже покрывают `V(a,b)`, `I(V)`, арифметику, `if`, `min/max`, `exp` и конечные функции (`crates/schemkit-core/src/expr.rs:15-18,500-509`); не следует предлагать это заново.
- CLI умеет читать только literal `.tran` и `.ac` из текста (`crates/schemkit-cli/src/main.rs:12-38`); `.meas` поддерживает ограниченный набор (`crates/schemkit-core/src/measure.rs:5-13,138-247`).

Baseline воспроизводится командой `C1` из §6; cargo не запускался.

## 3. Findings (подразделы 3.1 …)

### 3.1 `.cir`: строки, элементы и payload

`A1: cir.lines = 1,250,455`, `cir.bytes = 21,996,137`, `cir.features.payload_lines = 11,503`, `cir.native_components = 11,477`.

В native `[Comp]` имена объектов дают следующий ориентир (`A1: cir.native_component_names`; это объекты схемы, не обязательно строки SPICE netlist):

| Native `Name` | Количество |
|---|---:|
| `Resistor` | 2,859 |
| `Capacitor` | 1,143 |
| `Inductor` | 438 |
| `Voltage Source` | 366 |
| `Current Source` | 44 |
| `Diode` | 347 |
| `NPN` | 449 |
| `PNP` | 120 |
| `NMOS` | 32 |
| `PMOS` | 6 |
| `Opamp` | 39 |
| `S (V-Switch)` | 72 |
| `Animated SPST Switch` | 65 |
| `Animated Digital Switch` | 38 |
| `Switch` | 9 |

В 11,503 строках `[Text Area]` распознано 786 SPICE-подобных element records (`A1: cir.elements`):

| Префикс | Count | | Префикс | Count |
|---|---:|---|---|---:|
| `R` | 219 | | `E` | 99 |
| `C` | 48 | | `F` | 18 |
| `L` | 0 | | `G` | 33 |
| `V` | 36 | | `H` | 4 |
| `I` | 15 | | `B` | 4 |
| `D` | 142 | | `Q` | 62 |
| `M` | 28 | | `J` | 2 |
| `X` | 52 | | `S` | 14 |
| `W` | 0 | | `T` | 8 |
| `K` | 0 | | `U` | 2 |

Примеры `A1: cir.element_examples`:

- `MC11/DATA/Anim7.cir:881` — `V1 23 7 0 PULSE ...`; `:886` — `S1 3 45 59 7 SM1`; `:927` — `Q1 8 25 12 QPU`.
- `MC11/DATA/ibis3.cir:1256` — `XE4 IPU 0 VCC DIE PCI_IO_MIN_PULLUP`.
- `MC11/DATA/Power Supply/A_ncp.cir:1168` — `G2 8 6 VALUE = {IF(...)}`; `:1264` — `T1 3 0 2 0 Z0=1 TD={TD1}`.
- `MC11/DATA/Power Supply/S_2FLY_CM.cir:1167` — `BDIO 5 2 I = I(VDIO)*EXP(...)`; этот B-пример частично совместим с уже существующим B/expr engine.
- `MC11/DATA/Anim7.cir:890` — `R1 9 4 R1M 0.25`; модельное имя и дополнительный параметр не являются текущим `R n1 n2 numeric_value` grammar.

В payload также посчитаны 5,284 continuation lines, 1,008 comment lines и 414 comment lines с числами (`A1: cir.features`). Числа в комментариях — эвристический признак ожидаемых значений, не golden result; **[эвристика]** отдельного эталонного result-файла не обнаружено.

### 3.2 Директивы и поведенческие конструкции

Литеральные директивы в SPICE-подобном payload (`A1: cir.expected_directives`):

| Директива | Count | Комментарий |
|---|---:|---|
| `.ac` / `.tran` / `.dc` | 0 / 0 / 0 | В native `.cir` анализ хранится как metadata `[APage]`, не как эти строки |
| `.four` / `.noise` / `.disto` | 0 / 0 / 0 | Нет доказательств из corpus |
| `.temp` / `.step` | 0 / 0 | Нет доказательств из corpus |
| `.meas` / `.ME` | 0 / 0 | Не измерятельный `.ME` файл |
| `.include` / `.inc` | 0 / 0 | Два `.inc` файла существуют, но вызовов нет |
| `.lib` | 70 | Все 70 — внутри `.cir` payload |
| `.subckt` | 149 | 52 X-записи в payload |
| `.model` | 1,554 | Карточки моделей в `.cir` |
| `.param` | 168 | Все 168 — scalar; expression/brace count = 0 |
| `.global` | 0 | Не путать с KiCAD global labels |
| `.options` | 113 | Опции анализа/моделей |
| `.ic` / `.nodeset` | 0 / 4 | Начальные условия встречаются как `.nodeset` |
| `.print` / `.plot` / `.save` | 0 / 0 / 0 | Выходные директивы не встречаются |
| `.tf` / `.pz` / `.sens` | 0 / 0 / 0 | Нет доказательств из corpus |

Дополнительные Micro-Cap конструкции: `.define` 174, `.array` 16, `.macro` 6, `.ends` 149 (`A1: cir.all_directives`). Примеры: `MC11/DATA/Filters/lp8.cir:1098` (`.array`), `MC11/DATA/Filters/lp8.cir:1131` (`.define ... if/mod/div`), `MC11/DATA/diac2.cir:789` (`.macro`), `MC11/DATA/Anim7.cir:879` (`.SUBCKT`).

Поведенческие сигналы (`A1: cir.features`):

| Признак | Count | Что это означает |
|---|---:|---|
| `{...}` | 402 | ABM/параметризованные выражения; не все braces — таблицы |
| `VALUE = {...}` | 232 | ABM-подобные присваивания |
| `IF(...)` | 178 | Условные выражения, включая `.define` |
| `EXP(...)` | 4 | Поведенческий источник/выражение |
| `PWL` | 10 | Piecewise source form |
| `TABLE` | 10 | Table-form controlled source |
| table candidate | 190 | Широкий regex-кандидат; не приравнивать к 190 таблицам |
| standard `V/I ... SINE` | 0 | Native `Sine Source` names exist, но source records с `SINE` не найдены |
| SINE с ненулевым damping | 0 | Нет подтверждённого `theta` source-record |

Поведенческие примеры:

- `MC11/DATA/Anim7.cir:901` — `EQ1 48 7 VALUE = {V(12)*V(23)}`.
- `MC11/DATA/ibis3.cir:402` — `E1 1 2 TABLE {V(3,4)} =`; `:819` — `VKUR 10 0 PWL NOBRKPNTS ...`.
- `MC11/DATA/Power Supply/A_ncp.cir:1168,1170` — G/E с `IF` и сравнениями.
- `MC11/DATA/Power Supply/S_2FLY_CM.cir:1167` — B с `EXP`; это не доказательство отсутствия B-поддержки.

### 3.3 `.lib`: subcircuits, models и параметры

`A1: lib.model_card_count = 115,387`, `lib.unique_model_names = 8,772`, `lib.subckt_count_by_extension = {".lib": 33,382, ".cir": 149}`. Отдельный read-only подсчёт даёт 18,238 уникальных имён `.subckt` в `.lib`; примеры: `Micro-Cap 9 Pro/mc9.0.0.0 CD-Contents/LIBRARY/ti.lib:2756` (`LM358_TI`), `:6087` (`TL072_TI`), `MC11/LIBRARY/irf.lib:3329` (`irf540_IR`), `Micro-Cap 9 Pro/mc9.0.0.0 CD-Contents/LIBRARY/zetex.lib:1673` (`2N2222A_ZX`).

Именованные op-amp кандидаты: 126 `.subckt` определений, 56 уникальных имён (`A1: lib.opamp_named_candidates`). Это эвристика по именам `LM*`, `TL0*`, `UA*`, `OPAMP*`, не электрическая классификация. В списке есть `TL072_TI`, `LM358_MC`, `LM358_NS`, `LM358_TI`, `TL074_TI`, `OPAMP`, `OPAMP4238`.

Транзисторные proxy-метрики (`A1: lib.transistor_*`):

| Определение | Count | Оговорка |
|---|---:|---|
| `.subckt` с Q/J/M строками | 14,152 всего; 14,115 в `.lib` | Есть op-amp и IC internals |
| Из них с 3 pins | 7,608 всего; 7,578 в `.lib` | Верхняя оценка transistor macro |
| 3-pin + имя с `2N/BC/TIP/IRF/MTP/...` | 1,905 всего; 1,883 в `.lib` | Более узкая эвристика device wrapper |

Карты типов и уникальных имён параметров (`A1: lib.model_type_counts`, `lib.model_parameters_by_type`):

| Тип | Cards | Уникальные параметры |
|---|---:|---|
| `AKO:QN` | 6 | `RC` |
| `AKO:QP` | 6 | `RC` |
| `AKO:QP350` | 14 | `BF,VA` |
| `CAP` | 15,625 | `C,TC1,TC2,T_MEASURED,VC1` |
| `CORE` | 596 | `A,AREA,C,GAP,K,MS,PATH` |
| `D` | 39,133 | `AF,BV,CJO,EG,FC,IBV,IBVL,IK,IKF,IS,ISR,KF,M,N,NBV,NBVL,NR,RL,RS,TBV1,TBV2,TCV,TIKF,TNOM,TREF,TRS1,TRS2,TT,T_ABS,T_MEASURED,VB,VJ,XTI` |
| `DINPUT` | 81 | `S0NAME,S0RHI,S0RLO,S0TSW,S1NAME,S1RHI,S1RLO,S1TSW,S2NAME,S2RHI,S2RLO,S2TSW,S3NAME,S3RHI,S3RLO,S3TSW,S4NAME,S4RHI,S4RLO,S4TSW,S5NAME,S5RHI,S5RLO,S5TSW` |
| `DOUTPUT` | 109 | `RLOAD,S0NAME,S0VHI,S0VLO,S1NAME,S1VHI,S1VLO,S2NAME,S2VHI,S2VLO,S3NAME,S3VHI,S3VLO,S4NAME,S4VHI,S4VLO,S5NAME,S5VHI,S5VLO,S6NAME,S6VHI,S6VLO` |
| `LPNP` | 8 | `BF,BR,CJC,CJE,CJS,FC,IS,MJC,MJE,MJS,TF,TR,VAF,VJC,VJE,VJS` |
| `NIGBT` | 142 | `AGD,AREA,BVF,CGS,COXD,KF,KP,MUN,MUP,TAU,VT,VTD,WB` |
| `NJF` | 1,805 | `AF,ALPHA,BETA,BETATCE,CGD,CGDO,CGS,CGSO,FC,IS,ISR,KF,LAMBDA,M,MJ,N,NR,PB,RD,RS,VK,VTO,VTOTC,XTI` |
| `NMOS` | 8,525 | `A0,A1,A2,AF,AGS,AT,B0,B1,BEX,CAPMOD,CBD,CBS,CDSC,CDSCB,CDSCD,CGBO,CGDO,CGSO,CIT,CJ,CJSW,COX,DELTA,DLC,DROUT,DSUB,DVT0,DVT0W,DVT1,DVT1W,DVT2,DVT2W,DWB,DWC,DWG,EOX,ETA,ETA0,ETAB,FC,GAMMA,GDSNOI,IS,JS,K0,K1,K2,K3,K3B,KAPPA,KETA,KF,KP,KT1,KT1L,KT2,L,LAMBDA,LD,LEVEL,LINT,LL,LLN,LW,LWL,LWN,MJ,MJSW,MOBMOD,N,NCH,NEFF,NFACTOR,NFS,NLEV,NLX,NQSMOD,NSS,NSUB,PB,PBSW,PCLM,PDIBLC1,PDIBLC2,PDIBLCB,PHI,PRT,PRWB,PRWG,PSCBE1,PSCBE2,PVAG,RB,RD,RDS,RDSW,RG,RS,RSH,TCV,THETA,TLEV,TNOM,TOX,TPG,U0,UA,UA1,UB,UB1,UC,UC1,UCRIT,UEXP,UO,UTE,UTRA,VERSION,VMAX,VOFF,VSAT,VT0,VTH0,VTO,W,W0,WD,WINT,WL,WLN,WR,WW,WWL,WWN,XJ,XL,XPART,XW` |
| `NPN` | 7,804 | `AF,APPROXQB,BF,BR,C4,CCS,CJC,CJE,CJS,EG,FC,GAMMA,GAUSS,IK,IKF,IKR,IMAX,IRB,IS,ISC,ISE,ITF,KF,LEVEL,MC,ME,MJC,MJE,MJS,NC,NE,NF,NK,NR,PC,PE,PTF,QCO,QUASIMOD,RB,RBM,RBMODEL,RC,RCO,RE,TF,TNOM,TR,TRB1,TRC1,TRE1,UNIFORM,VA,VAF,VAR,VB,VJC,VJE,VJS,VO,VTF,XCJC,XTB,XTF,XTI` |
| `OPA` | 25 | `A,C,CMRR,GBW,IBIAS,IOFF,IOSC,LEVEL,PD,ROUTAC,ROUTDC,SRN,SRP,TYPE,VCC,VEE,VNS,VOFF,VPS` |
| `PJF` | 1,340 | `AF,ALPHA,BETA,BETATCE,CGD,CGS,FC,IS,KF,LAMBDA,N,PB,RD,RS,T_ABS,VK,VTO,VTOTC` |
| `PMOS` | 4,937 | `A0,A1,A2,AF,AGS,AT,BEX,CBD,CBS,CDSC,CDSCB,CDSCD,CGBO,CGDO,CGSO,CIT,CJ,CJSW,COX,DELTA,DLC,DROUT,DSUB,DVT0,DVT0W,DVT1,DVT1W,DVT2,DVT2W,EOX,ETA,ETA0,ETAB,FC,GAMMA,IS,JS,K0,K1,K2,K3,K3B,KAPPA,KETA,KF,KP,KT1,KT1L,KT2,L,LAMBDA,LD,LEVEL,LINT,MJ,MJSW,MOBMOD,N,NCH,NEFF,NFACTOR,NFS,NLEV,NLX,NQSMOD,NSS,NSUB,PB,PBSW,PCLM,PDIBLC1,PDIBLC2,PDIBLCB,PHI,PRT,PRWB,PRWG,PSCBE1,PSCBE2,PVAG,RB,RD,RDS,RDSW,RG,RS,RSH,TCV,THETA,TLEV,TNOM,TOX,TPG,U0,UA,UA1,UB,UB1,UC,UC1,UCRIT,UEXP,UO,UTE,UTRA,VMAX,VOFF,VSAT,VT0,VTH0,VTO,W,W0,WD,WINT,WL,WLN,WR,WW,WWL,WWN` |
| `PNP` | 6,433 | `AF,BF,BR,CCS,CJC,CJE,CJS,E,EG,FC,GAMMA,IKF,IKR,IRB,IS,ISC,ISE,ITF,KF,MC,ME,MJC,MJE,MJS,NC,NE,NF,NK,NR,PC,PE,PTF,QUASIMOD,RB,RBM,RC,RCO,RE,TF,TNOM,TR,TRB1,TRC1,TRE1,VA,VAF,VAR,VJC,VJE,VJS,VO,VTF,XCJC,XTB,XTF,XTI` |
| `R` | 282 | `TC1,TC2,T_MEASURED` |
| `RES` | 22,177 | `GAUSS,LOT,R,TC1,TC2,TNOM,T_ABS,T_MEASURED,UNIFORM` |
| `TRN` | 80 | `C,L,LEN,R` |
| `UDLY` | 10 | `DLYMN,DLYMX,DLYTY` |
| `UEFF` | 316 | 30 delay/event параметров (`THDCLK*`, `TPCLK*`, `TPPCLK*`, `TSUDCLK*`, `TSUPCCLK*`, `TWCLK*`, `TWPCLK*`) |
| `UGATE` | 1,247 | `TPHLMN,TPHLMX,TPHLTY,TPLHMN,TPLHMX,TPLHTY` |
| `UGFF` | 96 | 26 event/delay параметров (`THDGMN`, `TPDQHL*`, `TPDQLH*`, `TPGQHL*`, `TPGQLH*`, `TPPCQHL*`, `TPPCQLH*`, `TSUDGMN`, `TSUDGMX`, `TSUPCGHM*`, `TWGHM*`, `TWPCLM*`) |
| `UIO` | 179 | `ATOD1,ATOD2,ATOD3,ATOD4,DIGPOWER,DRVH,DRVL,DRVZ,DTOA1,DTOA2,DTOA3,DTOA4,INLD,INR,TSWHL1,TSWHL2,TSWHL3,TSWHL4,TSWLH1,TSWLH2,TSWLH3,TSWLH4` |
| `UPLD` | 2 | — |
| `UTGATE` | 501 | `TPHLMN,TPHLMX,TPHLTY,TPHZMN,TPHZMX,TPHZTY,TPLHMN,TPLHMX,TPLHTY,TPLZMN,TPLZMX,TPLZTY,TPZHMN,TPZHMX,TPZHTY,TPZLMN,TPZLTY` |
| `VSWITCH` | 3,908 | `ROFF,RON,VOFF,VON` |

### 3.4 Gap-карта: что уже есть и чего не хватает

| Директива/конструкция | Счётчик корпуса | 1–2 доказательных примера | Что уже есть / что нужно | Effort | Риск |
|---|---:|---|---|---|---|
| Native Micro-Cap `.cir` | 632 файла; 11,477 `[Comp]`; 11,503 payload lines | `MC11/DATA/283.cir:1-9` (`[Main]`, `FileType=CIR`); `MC11/DATA/ibis3.cir:401-503` (`[Text Area]` + `.SUBCKT`) | Текущий parser line-based SPICE; нужен отдельный in-memory adapter контейнера/Text Area, иначе файл не является входом schemkit | M | High |
| `.subckt` + X calls | 149 `.subckt` в `.cir`, 33,382 в `.lib`, 52 X | `MC11/DATA/Anim7.cir:879`; `MC11/DATA/ibis3.cir:1256` | X dispatch отсутствует; нужны definition registry, pin binding, parameter substitution, hierarchy/cycle checks | L | High |
| `.lib` loading | 70 вызовов в `.cir`; 375 всего (70 `.cir` + 305 в libraries), 0 unresolved по basename | `MC11/DATA/Power Supply/A_BOOST_CM_OL.cir:487`; `MC11/DATA/Power Supply/S_BOOST_CM.cir:854-877` | `.include`=0, но loader всё равно нужен для `.lib`; определить search path/duplicate vendor copies | M | High |
| `.include` / `.inc` | 0 вызовов; 2 `.inc` файла | `MC11/Mcap.inc:1-16`; `Micro-Cap 9 Pro/mc9.0.0.0 CD-Contents/mcap.inc:1-16` | Не начинать с `.include` как P0: evidence=0; поддержать include path вместе с `.lib` | S | Low |
| `.param` | 168; expression/brace=0 | `MC11/DATA/Power Supply/S_BOOST_CM.cir:854-856` | Скалярные params уже есть; expression evaluator для param не нужен по этому корпусу, но нужен для `.define`/ABM отдельно | S | Medium |
| `.define/.array/.macro` | 174/16/6 | `MC11/DATA/Filters/lp8.cir:1098,1131`; `MC11/DATA/diac2.cir:789` | Сейчас строки `.` пропускаются; это Micro-Cap preprocessor, отдельный optional layer | M | Medium |
| ABM `E/G VALUE={}` | 402 braces; 232 assignments; 178 IF; 4 EXP | `MC11/DATA/Anim7.cir:901`; `MC11/DATA/Power Supply/A_ncp.cir:1168,1170`; `MC11/DATA/ibis3.cir:402` | B/expr частично готовы; E/G `VALUE`, `TABLE`, логические `&/|` и Micro-Cap functions отсутствуют | M | High |
| PWL/TABLE | PWL=10; TABLE=10; broad table candidates=190 | `MC11/DATA/ibis3.cir:402,819,925,1031` | Добавить parser/evaluator waveform table и continuation; не считать 190 regex-кандидатов таблицами | M | High |
| S/W switches | S=14; W=0; native S-like objects: `S (V-Switch)`=72 | `MC11/DATA/Anim7.cir:886-888` | `netlist.rs` не имеет S/W dispatch; project Switch — только JSON/KiCAD stateful path, не SPICE S/W | S/M | Medium |
| Other primitives | J=2, T=8, U=2, K=0 | `MC11/DATA/Power Supply/Lm117reg.cir:607`; `MC11/DATA/Power Supply/A_ncp.cir:1264`; `MC11/DATA/dig_power.cir:750` | J/T/U/digital primitives не поддержаны; T требует delayed transmission line, U — отдельный digital primitive | M | High |
| Source waveform syntax | V=36; `PULSE` example; standard SINE=0 | `MC11/DATA/Anim7.cir:881` (`PULSE` без `DC`) | Уже есть `WAVE PULSE/SINE`, но нет Micro-Cap `PULSE(...)`/`SIN(...)` card syntax; SINE damping evidence=0 | M | Medium |
| `.model` cards | 1,554 в `.cir`; 115,387 в `.lib`; 28 types | `MC11/LIBRARY/Small.lib:77`; `MC11/LIBRARY/ti.lib:2756` | Сейчас только NPN/PNP и 3 параметра; нужен typed registry, unknown-parameter diagnostics, model reference resolution | L | High |
| BJT/diode full cards | `.lib`: D=39,133, NPN=7,804, PNP=6,433 | `MC11/LIBRARY/Small.lib:77,107,186`; `MC11/LIBRARY/diode.lib:267` | Текущий diode/BJT — inline/default и Ebers–Moll; нужны RS/RB/RC/RE, junction caps/Early и model-linked D | L | High |
| MOSFET/JFET/IGBT | NMOS=8,525, PMOS=4,937, NJF=1,805, NIGBT=142 | `MC11/DATA/CMOS.cir:663-666`; `MC11/DATA/Power Supply/S_2FOR_CM.cir:1147` | M parser есть, solver placeholder; нужен Level 1/2 минимум и AC/transient companions; J/IGBT — отдельные модели | L | High |
| OPA model/macro | OPA cards=25; 126 named op-amp subckts | `MC11/LIBRARY/ti.lib:2756,6087`; `MC11/DATA/UA741.cir:1585-1587` | Идеальный op-amp уже есть, но нет macro loading, supply clipping/GBW/rail output | M/L | High |
| `.global` | 0 | Примеров нет; `A1` ожидаемых директив | KiCAD global labels уже есть, но `.global` netlist semantics не доказаны; defer | S | Low |
| `.four/.noise/.disto/.step/.temp/.tf/.pz/.sens` | Все 0 | Примеров нет; `A1: cir.expected_directives` | Не приоритизировать по этому корпусу; нужны отдельные эталоны/пользовательские кейсы | L | High |
| `.meas/.print/.plot/.save/.ic` | 0/0/0/0/0 | Примеров нет; `A1` | Partial `.meas` уже есть; не выводить из отсутствия в corpus новый P0 | S/M | Low |

### 3.5 Регрессионный пул

Это 15 файлов с максимальным разнообразием, а не список «золотых» численных результатов. Native `.cir` следует сначала преобразовать в payload; для каждого теста проверять parser diagnostics, model/subcircuit inventory и (после реализации) численный результат. Наличие чисел в comments/nodeset отмечено, но не трактуется как эталон.

| Файл | Строк | Фичи | Что проверяем |
|---|---:|---|---|
| `MC11/DATA/Power Supply/S_ncp.cir` | 2,813 | 12 X; 94 braces; 44 IF; 20 models; 83 payload elements; 42 numeric comments | subckt/ABM/model parse; numeric comments не golden |
| `MC11/DATA/Power Supply/A_ncp.cir` | 2,494 | 12 X; 94 braces; 13 models; 80 payload elements | `E/G VALUE={IF}`, current-controlled source, nested macro |
| `MC11/DATA/ibis3.cir` | 1,537 | 4 PWL; 4 TABLE; 10 braces; 2 X; 11 numeric comments | table interpolation, conditional trigger, continuation records |
| `MC11/DATA/Anim7.cir` | 1,881 | 7 S; 1 brace; 69 payload elements; 9 models | S switch, `PULSE` syntax, diode/BJT model references |
| `MC11/DATA/Power Supply/S_BOOST_CM.cir` | 1,827 | 1 `.lib`; 14 scalar `.param`; 6 models; 14 numeric comments | library search/duplicate selection; params with units/comments |
| `MC11/DATA/Power Supply/S_2FOR_CM.cir` | 2,150 | 1 `.lib`; 8 models; 6 payload elements | MOSFET macro and diode model expansion |
| `MC11/DATA/Power Supply/S_2FLY_CM.cir` | 2,132 | 1 `.lib`; 9 models; B `EXP` source | B/expr compatibility plus MOSFET subckt |
| `MC11/DATA/Power Supply/A_FLYBACK.cir` | 2,103 | `.lib`; 1 `.nodeset`; 1 model | `.nodeset` parsing and library resolution; no golden DC yet |
| `MC11/DATA/CMOS.cir` | 1,655 | 3 NMOS/PMOS model cards | typed model-card parser before nonlinear solver work |
| `MC11/DATA/Power Conversion/Boost Converter.cir` | 1,055 | 2 models; VSWITCH/D-family card | switch model type and diode card; `A1` model inventory |
| `MC11/DATA/UA741.cir` | 2,740 | 3 NPN/PNP model cards; 55 native components | BJT model parameters and native `[Comp]` adapter |
| `MC11/DATA/NOISEBJT.cir` | 1,582 | 2 model cards | filename must not be mistaken for `.noise` support; parse NPN only |
| `MC11/DATA/dig_power.cir` | 1,762 | U=1; 2 braces; 4 digital/UGATE models | explicit unsupported-primitive diagnostic, not silent skip |
| `MC11/DATA/Power Supply/S_BUCK_SYN2.cir` | 2,073 | 1 `.lib`; 10 models; 4 payload elements | repeated library/macro path and duplicate model names |
| `MC11/DATA/Filters/lp8.cir` | 1,639 | 16 `.array`; `.define`; `if/mod/div` | optional Micro-Cap preprocessor boundary; defer full preprocessor |

### 3.6 Модели для будущего data reuse

`8,772` — число уникальных `.model`-идентификаторов, а не доказанное число «реальных микросхем»: в корпусе есть общие фабричные имена (`DX`, `MD1`, `RMOD1`). Поэтому TOP-20 ниже — coverage shortlist, а не frequency top-20. Для `2N2222` найдено 6 model cards с вариантами `2N2222/2N2222A/2N2222C` и 2 subckt `2N2222A_ZX`; для `TL072` и `LM358` найдены macro-subckt, а не отдельные `.model` cards; `IRF540` найден как 8 subckt wrappers.

| # | Имя | Тип | Источник и строка | Размер source-файла | License / attribution |
|---:|---|---|---|---:|---|
| 1 | `2N2222` | NPN model | `MC11/LIBRARY/Small.lib:77` | 12,258 B | L1; reference-only до license audit |
| 2 | `2N2222A` | NPN model | `MC11/LIBRARY/Small.lib:82` | 12,258 B | L1 |
| 3 | `2N2222C` | NPN model | `MC11/LIBRARY/ad.lib:80` | 8,933 B | L1 |
| 4 | `2N3904` | NPN model | `MC11/LIBRARY/Small.lib:107` | 12,258 B | L1 |
| 5 | `2N3906` | PNP model | `MC11/LIBRARY/Small.lib:186` | 12,258 B | L1 |
| 6 | `2N4124` | NPN model | `MC11/LIBRARY/AnlgDemo.lib:175` | 24,367 B | L1 |
| 7 | `1N4148` | D model | `MC11/LIBRARY/Small.lib:45` | 12,258 B | L1 |
| 8 | `1N4007` | D model | `MC11/LIBRARY/diode.lib:267` | 79,459 B | L1 |
| 9 | `1N5711` | D model | `MC11/LIBRARY/diode.lib:352` | 79,459 B | L1 |
| 10 | `1N5817` | D model | `MC11/LIBRARY/diode.lib:360` | 79,459 B | L1 |
| 11 | `1N5819` | D model | `MC11/LIBRARY/diode.lib:368` | 79,459 B | L1 |
| 12 | `1N5822` | D model | `MC11/LIBRARY/diode.lib:380` | 79,459 B | L1 |
| 13 | `LM358_MC` | op-amp subckt | `MC11/LIBRARY/m_opamp.lib:638` | 58,337 B | L1; macro card, не proprietary code |
| 14 | `LM358_NS` | op-amp subckt | `MC11/LIBRARY/nation.lib:6799` | 1,196,958 B | L1 |
| 15 | `LM358_TI` | op-amp subckt | `MC11/LIBRARY/ti.lib:2756` | 1,694,270 B | L1 |
| 16 | `TL072_TI` | op-amp subckt | `MC11/LIBRARY/ti.lib:6087` | 1,694,270 B | L1 |
| 17 | `irf540_IR` | NMOS-based subckt | `MC11/LIBRARY/irf.lib:3329` | 1,714,791 B | L1 |
| 18 | `irf540n_IR` | NMOS-based subckt | `MC11/LIBRARY/irf.lib:3389` | 1,714,791 B | L1 |
| 19 | `irf540ns_IR` | NMOS-based subckt | `MC11/LIBRARY/irf.lib:3449` | 1,714,791 B | L1 |
| 20 | `irf540z` | NMOS-based subckt | `MC11/LIBRARY/irf.lib:28197` | 1,714,791 B | L1 |

`L1`: карты/параметры находятся в vendor CD Micro-Cap/Spectrum Software reference tree; per-card redistribution license не обнаружен в исследованном наборе. Нельзя копировать их в schemkit до отдельного license/attribution audit. Для регрессий безопаснее использовать пути/собственные synthetic fixtures; внешний datasheet/NPTH не нужен.

## 4. Proposals for schemkit (таблица: Feature | Why it matters (evidence) | Effort S/M/L | Where | Data reuse | Risk)

| Feature | Why it matters (evidence) | Effort S/M/L | Where | Data reuse | Risk |
|---|---|---|---|---|---|
| **P0. Micro-Cap container adapter** | 632 native `.cir`, 11,477 `[Comp]`, 11,503 Text Area lines; direct parser sees metadata, not netlist | M | `crates/schemkit-core/src/netlist.rs`; отдельный `microcap.rs` | Только in-memory read; reference files, не копировать | High: формат vendor-specific |
| **P0. Subcircuit expansion + library loader** | 149/33,382 `.subckt`, 52 X, 70 `.lib` in `.cir`; loader is prerequisite for op-amp/power macros | L | `netlist.rs`, новый registry; затем `solver`/`schematic` flattening | Использовать только после L1 audit; synthetic subckt first | High: pin/param/cycle semantics |
| **P0. Typed model registry** | 115,387 cards, 28 types, 8,772 names; current parser only NPN/PNP `IS/BF/BR` | L | `netlist.rs`, `schematic.rs`, new model structs; затем nonlinear stamps | Model parameters reference-only; no vendor code | High |
| **P1. E/G ABM + TABLE/PWL** | 402 braces, 232 assignments, 178 IF, 10 PWL, 10 TABLE; B/expr already exists, so extend rather than replace | M | `expr.rs`, `netlist.rs`, transient source evaluation | Synthetic curves first; corpus paths as read-only regression | High |
| **P1. Source/primitive syntax** | 14 S, 0 W; 2 J, 8 T, 2 U; V `PULSE` syntax at `Anim7.cir:881` | M | `netlist.rs`; `schematic.rs`; solver for T | Synthetic S/T/U fixtures; reference only | High |
| **P1. Model-linked diode/BJT** | D=39,133, NPN=7,804, PNP=6,433; current D ignores model name and BJT lacks caps/Early | L | model structs + `solver.rs` DC/transient/AC | Start with 2N2222/2N3904/1N4148 after L1 | High |
| **P1. MOSFET minimum** | NMOS=8,525, PMOS=4,937; M parser exists but solver is placeholder | L | `solver.rs` Level 1/2 companion; AC capacitances | Synthetic diode-connected MOS first | High |
| **P2. OPA model/macro support** | 25 OPA cards, 126 named op-amp subckts, TL072/LM358 examples; current ideal op-amp lacks GBW/clipping | M/L | hierarchical loader + `schematic.rs` op-amp model | `TL072_TI`/`LM358_*` reference-only after L1 | High |
| **P2. Param/preprocessor boundary** | 168 scalar `.param` (no expressions), but 174 `.define` and 16 `.array`; avoid over-investing in param expressions | S/M | `expr.rs`/new preprocessor; keep B evaluator | Synthetic `.define` fixtures; no vendor copy | Medium |
| **P3. `.global`, `.options`, `.nodeset`, `.ic` | `.global/.ic`=0; `.options`=113, `.nodeset`=4; support as small explicit metadata layer | S | `netlist.rs` directives + initial conditions in solver | Synthetic directives | Medium |
| **P3. `.four/.noise/.disto/.step/.temp/.tf/.pz/.sens`** | All literal counts=0; corpus cannot prioritize or validate them | L, defer | future analysis modules | Need independent fixtures; no data dependency | High: no evidence |

Ни одна из этих реализаций не требует другого языка или тяжёлой зависимости: parser, expression evaluator, registry и стандартные численные модели можно сделать на Rust 2024/1.98+ и std. Python используется только для offline corpus analysis; numeric golden validation с внешним SPICE не является обязательной частью implementation.

## 5. Dead ends / что игнорировать

- Не запускать `.exe/.dll` и не пытаться извлечь/использовать контент лицензионных обходов. NI/Multisim-разделы не относятся к выбранному MC11/Micro-Cap data set; их license files даже не являются доказательством лицензии карточек.
- Не реализовывать полный Micro-Cap GUI/shape renderer, `[shapedef]`, геометрию `[Comp]`, `[APage]`, `[Transient]` и прочие metadata только ради corpus compatibility. Нужен boundary parser `[Text Area]`/native component adapter.
- Не считать 190 `table_candidate` полноценными таблицами: это широкий regex-кандидат. Для доказательства использовать 10 строк `TABLE` и 10 `PWL`.
- Не считать native `Sine Source` names waveform-ами: standard `V/I ... SINE` и damped source в payload=0.
- Не делать P0 для `.four`, `.noise`, `.disto`, `.step`, `.temp`, `.tf`, `.pz`, `.sens`: все ожидаемые literal counts=0. Нужны отдельные пользовательские/лицензионно чистые fixtures.
- Не делать отдельный P0 для `.include`: вызовов 0; два `.inc` — vendor global include. P0 loader всё равно нужен из-за 70 `.lib` вызовов.
- Не считать numeric comments/nodeset эталонными результатами и не копировать proprietary model cards до license audit. Synthetic parser fixtures безопаснее и быстрее.
- Не предлагать базовый B/expr заново: 4 B records и `BDIO ... I=...EXP(...)` уже совместимы с имеющимся engine; фокус — E/G ABM, table/PWL, иерархия и модели.

## 6. Verification commands (скрипты анализа положи в скретч и дай команды запуска)

Скрипт и результат находятся в scratch; source не получает записей:

```bash
SCRATCH=/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/corpus
SOURCE=/Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs
python3 -c 'compile(open("'"$SCRATCH"'/analyze_corpus.py", encoding="utf-8").read(), "analyze_corpus.py", "exec")'
python3 "$SCRATCH/analyze_corpus.py" "$SOURCE" "$SCRATCH/metrics.json"
```

Проверка ключевых чисел без запуска симулятора:

```bash
python3 -c 'import json; p=json.load(open("'"$SCRATCH"'/metrics.json")); print(p["inventory"]["requested_extensions"]); print(p["cir"]["lines"], p["cir"]["features"]["payload_lines"], p["cir"]["native_components"]); print(p["cir"]["elements"]); print(p["cir"]["expected_directives"]); print(p["lib"]["subckt_count_by_extension"], p["lib"]["model_card_count"], p["lib"]["unique_model_names"]); print(p["lib"]["requested_root_matches"]); print(p["source_text_sha256"])'
```

Проверка только model-card/subckt/corpus paths, без Windows-бинарников:

```bash
python3 -c 'from pathlib import Path; import re; root=Path("'"$SOURCE"'"); print(sum(1 for p in root.rglob("*") if p.is_file() and p.suffix.lower()==".lib")); print(sum(1 for p in root.rglob("*") if p.is_file() and p.suffix.lower()==".cir")); print(sum(1 for p in root.rglob("*") if p.is_file() and p.suffix.lower()==".lib" for line in p.read_text(encoding="utf-8",errors="replace").splitlines() if re.match(r"(?i)^\s*\.subckt\b",line)))'
```

Проверка baseline schemkit (`C1`; команда только читает исходники; cargo не запускается):

```bash
python3 -c 'from pathlib import Path; specs={"crates/schemkit-core/src/netlist.rs":[(126,160),(287,347)],"crates/schemkit-core/src/expr.rs":[(15,18),(500,509)],"crates/schemkit-core/src/measure.rs":[(5,13),(138,247)],"crates/schemkit-core/src/solver.rs":[(547,554),(974,976)],"crates/schemkit-cli/src/main.rs":[(12,38)]}; root=Path("/Volumes/Netac_SSD/ai-workstation/Projects/schemkit");
for name,ranges in specs.items():
 print("---",name)
 for a,b in ranges:
  for n,line in enumerate((root/name).read_text().splitlines(),1):
   if a<=n<=b: print(f"{n}: {line}")'
```

Проверка неизменности источника после повторного прохода:

```bash
python3 -c 'import json; print(json.load(open("'"$SCRATCH"'/metrics.json"))["source_text_sha256"])'
# Ожидаемый digest: 6149d7325d9ae7276ea3adc1c934a854da96015d0e913669c2425332f04e020c
```

Отчёт intentionally не запускает `cargo`, не меняет Rust и не создаёт копий corpus data.
