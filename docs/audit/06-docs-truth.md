# 06 — Правдивость документации (аудит 2026-09-29)

> Область: **только markdown**. Исходники не менялись; найденные дефекты кода
> записаны здесь, а не исправлены.
> Метод: каждое числовое и поведенческое утверждение в `README.md`, `STATUS.md`,
> `docs/PROJECT_STATE.md`, `docs/INDEX.md`, `docs/adr/*`, витрине
> (`~/Documents/Проекты/schemkit/`) и заметках Obsidian
> (`~/Documents/Obsidian Vault/Projects/schemkit/`) перепроверено замером или
> запуском, а не чтением кода.

## 0. Условия замера и главное предупреждение

**Дерево не под VCS, и во время аудита его параллельно правили другие агенты.**
Два числа в отчёте поэтому датированы временем:

| Что | 11:00 MSK | 11:21 MSK | 11:25 MSK |
|-----|-----------|-----------|-----------|
| `cargo test --workspace` | 255 (232 core, 5 CLI, 5 Polivoks, 2 plot, 11 UI) | 267 (239 core, 7 CLI, 5 Polivoks, 4 plot, 12 UI) | **282** (254 core, 7 CLI, 5 Polivoks, 4 plot, 12 UI) |
| Порог пивота в `mna::System::solve` | абсолютный `\|pivot\| < 1e-15` | **`maxv < f64::MIN_POSITIVE`** (масштабо-инвариантный) | то же |

Счётчик тестов рос трижды за 25 минут: другие агенты добавляли тесты. Поэтому в
документах он теперь записан **с меткой времени и командой пересчёта**, а не как
константа, и в `INDEX.md` §Conventions добавлено правило на этот счёт (D-36).

Порог пивота сменился *в ходе* этого аудита. Утверждения о нём в отчёте
описывают состояние на 11:20–11:21, и они противоположны тому, что было
документировано до этого. Ссылки вида `файл:строка` даны там, где строка
устойчива; в горячих файлах (`solver.rs`, `mna.rs`) указан **символ**, а не
номер строки, иначе ссылка протухнет до конца дня.

Команды из отчёта воспроизводятся так:

```bash
cd /Volumes/Netac_SSD/ai-workstation/Projects/schemkit
rm -rf crates/schemkit-ui/gen
export CARGO_TARGET_DIR=/var/folders/wx/lw5nmhfn60zbfb8lc9fj7nnr0000gn/T/opencode/audit6-target
cargo build --workspace
B=$CARGO_TARGET_DIR/debug/schemkit
```

---

## 1. Инвентаризация документов

### 1.1 Живые документы (переписывались)

| Файл | Строк до | Что утверждает | Ключевые числа, которые проверялись |
|------|---------:|----------------|--------------------------------------|
| `README.md` | 112 | Возможности, quick start, ограничения | 255 тестов; состав устройств; заявленная поддержка KiCAD/SPICE; точность солвера |
| `STATUS.md` | 199 | Статус, что работает, пробелы, роадмап P- пунктов | 255; 167/61/61; 632 корпуса Micro-Cap; «28 каскадов»; «3 blockers и ~10 majors»; «18 тестов» |
| `docs/PROJECT_STATE.md` | 214 | Полное техсостояние движка, модели, тесты, роадмап | 255; 167/61/338; 22.4k строк; 0.3 с; 1e-15; BJT 2.334470 мА; BAV99 |
| `docs/INDEX.md` | 74 | Карта `docs/`, конвенции | «шесть аудитов», баннеры снимков, где живут счётчики тестов |
| `docs/adr/ADR-001..004` | 30+33+50+68 | Четыре архитектурных решения | GNDA 25 / GNDD 7; `V(GNDD)` 0.6 мВ; 3 vs 18 тестов; 632/462/141/24/5 |
| `docs/audit/06-docs-truth.md` | — | Этот отчёт | — |
| `~/Documents/Проекты/schemkit/README.md` | 21 | Витрина, 5 пунктов + скриншоты | 255 тестов; 167/61; `PARITY OK`; 0.47 МБ |
| `~/Documents/Проекты/schemkit/STATUS.md` | 70 | Витрина: работает / тесты / 7 пунктов | 255; роадмап из 7 пунктов |
| `Obsidian/…/Overview.md` | 58 | «Что умеет» + «проверено на железе» | 167/61; 0.47 МБ; «точным импортом KiCAD» |
| `Obsidian/…/Decisions.md` | 45 | Зеркало ADR + долги (8 пунктов + «2а») | ADR-003; роадмап из 8 пунктов |
| `Obsidian/…/Links.md` | 16 | Навигация | **244 теста** |
| `Obsidian/…/Reference Test Vectors.md` | 126 | Эталонные значения | 5 В/5 мА; 3 значения BE; fc и 100 Гц; 0.574147 В |

### 1.2 Снимки — НЕ трогались

`docs/global-audit/*` (14 файлов) и `docs/reference-research/*` (7 файлов).
Проверено, что баннеры на месте и что `INDEX.md` описывает их верно:

| Файл | Баннер в тексте | Что пишет INDEX | Вердикт |
|------|-----------------|-----------------|---------|
| `global-audit/solver-numerics.md` | `Historical snapshot` | «historical snapshot, 2026-09-24» | ✅ |
| `global-audit/import-parity.md` | `Historical snapshot` | «(snapshot)» | ✅ |
| `global-audit/netlist-expr-measure.md` | `Historical snapshot` | «(snapshot)» | ✅ |
| `global-audit/cli-ui.md` | `Historical snapshot` | «(snapshot)» | ✅ |
| `global-audit/tests-docs-hygiene.md` | `Historical snapshot` | «(snapshot)» | ✅ |
| `global-audit/numeric-oracle.md` | `Historical snapshot` | «(snapshot)» | ✅ |
| `global-audit/fix-verification.md` | `Снимок на …` | «snapshot: 2026-09-25 morning» | ✅ |
| `global-audit/device-verification.md` | только дата 2026-09-25 | «(2026-09-25 night)», снимком **не** называет | ✅ |
| `global-audit/cleanup-2026-09-25.md` | только дата | без снимка | ✅ |
| 5 файлов `*-fixes.md` | только дата | «Fix log» | ✅ |
| `reference-research/INDEX.md` | `Снимок на 2026-09-24` | «historical snapshot, 2026-09-24» | ✅ |
| `reference-research/hierarchy-review.md` | `Снимок ревью (2026-09-24)` | «snapshot 2026-09-24» | ✅ |
| `reference-research/{ltspice,micro-cap,multisim,proteus,corpus-gap-analysis}.md` | только дата/автор, **баннера нет** | снимком не называет | ⚠️ см. D-11 |

**D-11.** Пять файлов `reference-research/` не имеют баннера, но `INDEX.md` в
них описывает «числа тестов и статусы — исторические», а числа в них
(632 `.cir`, 4259 `.asc`) **не воспроизводятся** — см. D-08. Это не «снимок
нашего кода», поэтому править содержимое нельзя, но `INDEX.md` теперь прямо
говорит, что корпусные числа в этой папке исторические и не перепроверялись.
Сами файлы не тронуты.

---

## 2. Таблица дефектов

`ID | ФАЙЛ:СТРОКА (до правки) | что утверждалось | что на самом деле | доказательство (команда) | исправлено`

| ID | Файл:строка (до) | Что утверждалось | Что на самом деле | Доказательство | Исправлено |
|----|-------------------|------------------|-------------------|----------------|------------|
| **D-01** | `STATUS.md:168-174` + `docs/PROJECT_STATE.md:211-214` | Два **разных** роадмапа: в `STATUS.md` 10 пунктов, в `PROJECT_STATE.md` 9, и с пункта 6 они не совпадают ни одним пунктом. `PROJECT_STATE.md:185` при этом утверждал «matching `STATUS.md`» | Совпадения нет: в `STATUS.md` п.6 = неидеальный ОУ, в `PROJECT_STATE.md` п.6 = шины KiCAD; «разреженный солвер» есть только в `PROJECT_STATE.md` п.8, «импорт `.asc`» — только в `STATUS.md` п.9 | `diff <(sed -n '/### Next/,/Performance/p' STATUS.md) <(sed -n '/## Next milestone/,$p' docs/PROJECT_STATE.md)` | **да** — один канонический список из 14 пунктов, продублирован дословно в обоих файлах; `diff` блоков пуст |
| **D-02** | `STATUS.md:153` | «3 blockers и ~10 majors … с регрессионным тестом на каждый» | В `hierarchy-review.md` **3 blockers, 17 majors, 1 minor**. «Тест на каждый» неправда: §6 ревью помечает многие пункты как `partial` | `rg -o '^\| *(blocker\|major\|minor) *\|' -i docs/reference-research/hierarchy-review.md \| tr -d ' ' \| sort \| uniq -c` → `3 blocker`, `17 major`, `1 minor` | **да** — цифры исправлены, добавлена оговорка про `partial` |
| **D-03** | `docs/PROJECT_STATE.md:168` | «Scaling the pivots is part of the **P9** sparse-LU work» | Символа «P9» нет ни в одном списке проекта: `P1`–`P10` встречаются только в снимке `reference-research/INDEX.md`. Sparse LU был пунктом **8** | `rg -n 'P9\|P1\b' README.md STATUS.md docs/ 2>/dev/null` | **да** — ссылка переведена на «roadmap 13» |
| **D-04** | `docs/adr/ADR-004:53` | «`.param` expressions … are still **P1**» | «P1» не существует ни в одном живом списке | то же | **да** — ссылка на «roadmap item 9» |
| **D-05** | `STATUS.md:201`, `docs/PROJECT_STATE.md:205`, `CHANGELOG.md:13` | «the **18 tests** that pinned the old sign were re-pinned» | `#[test]`-функций, несущих знак, **четыре**: `current_source_transient_rc`, `bsrc_can_be_a_resistor`, `bsrc_reads_branch_current`, `the_spice_sign_holds_in_the_uic_start_and_in_ac`. «18» — это число утверждений внутри них, не тестов | `rg -n 'fn (current_source_transient_rc\|bsrc_can_be_a_resistor\|bsrc_reads_branch_current\|the_spice_sign_holds_in_the_uic_start_and_in_ac)' crates/schemkit-core/src/solver.rs`; внутри последней 2+2·2+3+2·5 = 19 `assert!` | **частично** — `ADR-003`, `STATUS.md`, `PROJECT_STATE.md` исправлены на «четыре»; `CHANGELOG.md` — **историческая запись, не переписывается** (вне зоны владения), расхождение зафиксировано здесь |
| **D-06** | `ADR-003:35-37` | «The **three** tests that pinned the old sign now pin the SPICE one» | Прямо противоречит `STATUS.md:201` («18 tests») и `CHANGELOG.md:13` | — | **да** — ADR теперь говорит: называл три, покрытие сейчас четыре |
| **D-07** | `README.md:3-4` | «a **faithful** KiCAD importer» | Сверка с `kicad-cli` — на **одной** плате (Polivoks-Next-V4). 27 из 167 её компонентов импортируются инертными разъёмами | `$B crates/schemkit-core/tests/fixtures/Polivoks-Next-V4.kicad_sch --inspect \| python3 -c "…"` → `connector: 27` из 167 | **да** — «verified against `kicad-cli` ground truth on one real board» |
| **D-08** | `STATUS.md:22-30`, `docs/PROJECT_STATE.md:163`, `README.md:21`, `ADR-004:39-48`, витрина, Obsidian | «ни один из **632** Micro-Cap `.cir` … 462/141/24/5», «4 259 схем LTspice доступны» | Корпус на диске **изменился**: 519 `.cir` (было 456+176), `.asc` LTspice на диске **нет вообще**. Числа 632 и 4259 не перепроверяемы | `find /Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs -name '*.cir' \| wc -l` → `519`; `… -name '*.asc' \| wc -l` → `0` | **да** — везде заменено на пересчёт 2026-09-29 (см. §3) |
| **D-09** | `STATUS.md:140`, `docs/PROJECT_STATE.md:169,196` | «a 2000-node RC ladder ≈ **0.3 s** in a debug build» | 0.3 с не воспроизвелось ни разу: 11:00 — 0.65 с wall / 0.43 с CPU; 11:20 (после чужой правки пивота) — **1.41 с wall / 0.47 с CPU** | `time $B ladder2000.cir` (2000 ступеней `R1k`+`C1u`) | **да** — оба числа, с указанием времени замера |
| **D-10** | `docs/PROJECT_STATE.md:168` | «цепочка MOSFET-инверторов с 10k/20k падает примерно с 28 каскадов; это абсолютный порог, а не размер» | Порог был **неверным** и убран другим агентом во время аудита. На 11:00 утверждение **не воспроизводилось** вовсе (загруженная цепочка решалась до 60 каскадов, незагруженная была вырождена с 10 — но по другой причине: у затворов нет пути DC). На 11:20 после исправления решаются оба варианта, включая 100 каскадов | `$B pure{10,20,28,40,100}.cir` → до правки `DC matrix singular`, после → `I(VCC) = 0` | **да** — старая формулировка помечена **void**, описана причина, дано новое измерение |
| **D-11** | `docs/INDEX.md:25-29` | Числа в `reference-research/` поданы как актуальное обоснование роадмапа | Это измерения 2026-09-24 по **чужим корпусам**, не перепроверявшиеся; 519 ≠ 632 | см. D-08 | **да** — в `INDEX.md` добавлен абзац «historical, re-measure before quoting» |
| **D-12** | `Obsidian/…/Links.md:8` | «`cargo test --workspace` (244)» | 244 — число трёхдневной давности; на 11:00 было 255, на 11:21 — 267 | `cargo test --workspace` | **да** |
| **D-13** | `README.md:16`, `docs/PROJECT_STATE.md:9` | «native KiCAD schematic (`.kicad_sch` / `.sch`)» | Расширение `.sch` принимается, но разбирается только KiCAD 6+ документ. Настоящий лист KiCAD 5 (`(EESchema Schematic …)`) падает | `printf '(EESchema Schematic (version 20211123))\n' > l.sch; $B l.sch` → `KiCAD import error: expected one kicad_sch root`; а `cp demos/rc_imported.kicad_sch rc.sch; $B rc.sch` → работает | **да** — ограничение написано явно |
| **D-14** | — (не документировано) | Нигде не сказано, что **источник напряжения обязан указать `DC`/`AC`** | Голый SPICE-вид `V1 a 0 5` — ошибка разбора; у источника тока работают обе формы | `printf 'V1 a 0 5\nR1 a 0 1k\n.op\n.end' \| $B /dev/stdin` → `parse error: V needs 'DC <v>' or 'AC <v>'`; `I1 a 0 1m` → exit 0 | **да** — добавлено в README, STATUS, PROJECT_STATE, витрину, Obsidian |
| **D-15** | — (не документировано) | Нигде не сказано, что `.ac` в нетлисте принимает только `F0 F1 N` | Ключевые слова SPICE `DEC`/`OCT`/`LIN` — **жёсткая ошибка**, не диагностика | `printf 'V1 c 0 DC 1\nG1 a 0 c 0 2m\nR1 a 0 1k\n.ac dec 10 1 1k\n.end' > x.cir; $B x.cir` → exit 2, `directive parse error: .ac: invalid number: ''` | **да** — добавлено в README, STATUS, PROJECT_STATE, витрину, Obsidian |
| **D-16** | `docs/PROJECT_STATE.md:174` | «Still not modeled: the second junction of a BAV99 (**it imports as a single diode**)» | `D1` (BAV99) импортируется **инертным разъёмом**, а не диодом: `unsupported symbol or incompatible pin topology; no electrical model applied` | `$B …Polivoks-Next-V4.kicad_sch --inspect 2>&1 >/dev/null \| rg BAV99`; `python3 -c "…"` → `D1 | connector` | **да** |
| **D-17** | `README.md:112`, `docs/PROJECT_STATE.md:169` | «Dense Gaussian elimination: fine for hundreds of nodes, **not thousands**» | Тысячи узлов решаются: 3000-узловая RC-лестница ≈ 0.94 с CPU в debug. Предел — плотный O(n³), а не «сотни» | `time $B rl3000.cir` | **да** — переписано на измеренное |
| **D-18** | `docs/PROJECT_STATE.md:33-34` | Отклонение Early-члена BJT «стоит около 0.15 мВ по `Vbe` и до 7 % по `Ic`» | Дек, на котором снято, **нигде не записан**; воспроизвести нельзя | попытка воспроизведения по текстовому описанию («0.7 V base through 1 kΩ into 47 Ω load») даёт 0.688 мА, а не 2.334 мА — описание недостаточно | **да** — помечено «not re-measurable from this repository» |
| **D-19** | `STATUS.md:194-198` (и `CHANGELOG.md:239-240`) | «2.334470 мА / 1.674462 / 2.106276 / 1.398249, совпадение до 6–7 знаков» | Дек SPICE3f5-транскрипции не записан; те же 0.7 В / 1 кОм / 47 Ом дают у движка 0.688 мА. Числа **не воспроизводимы** | как D-18 | **да** — в `STATUS.md` убрано вместе со старым пунктом 3; в `PROJECT_STATE.md` оставлена явная пометка; `CHANGELOG.md` не переписывается |
| **D-20** | `docs/PROJECT_STATE.md:61` | «Seven in the end» и перечисление из **шести** дефектов MOSFET | В перечислении не хватало «нет линейного (триодного) режима» — без него список из шести не сходится с «семью». Восьмой (порог PMOS) живёт отдельным абзацем в `CHANGELOG` | `sed -n '70,95p' CHANGELOG.md` — список из 6 + отдельный пункт про порог PMOS | **да** — пункт добавлен, восьмой отмечен отдельно |
| **D-21** | `docs/PROJECT_STATE.md:138` | «large schematics (**65+ nets**)» | Иллюстративное число; крупнейшая фикстура в дереве — 61 сеть | `--inspect` → `nets: 61` | **да** — оговорка |
| **D-22** | `docs/PROJECT_STATE.md:150` | «DC operating point **~1–20 ms**» | В debug-сборке ≈ 25 мс (импорт+сериализация ≈ 43 мс из ≈ 68 мс прогона). 1–20 мс — цифра release-сборки, нигде не помеченная как такая | `python3 -c "…"` вокруг `$B <fixture> --netlist-out` и `$B <fixture>` | **да** — указана debug-сборка и измеренное значение |
| **D-23** | `README.md:24`, `docs/PROJECT_STATE.md:30` | ОУ «verified with the TL072 in the Polivoks fixture» | Верно, но расплывчато: три корпуса TL072 дают **шесть** моделируемых юнитов, а их силовые юниты `U1C/U2C/U4C` импортируются инертными — это ожидаемо, но не сказано | `--inspect` → `opamp: 6` (`U1A/U1B/U2A/U2B/U4A/U4B`), `connector` среди прочих: `U1C`, `U2C`, `U4C` | **да** — расписано |
| **D-24** | `README.md:21` | Микро-Cap контейнеры «read from their `[Text Area]`» | Верно, но не сказано **ни одного** схемы корпуса не даёт — а это главный вывод исследования 2026-09-26 | пересчёт 519 файлов, §3 | **да** — цифра перенесена в README |
| **D-25** | `STATUS.md:141-147` | «Missing element types: `J`, `T`, `S`/`W`, `U`, `A`» | Пропущен `N` (шум). При этом сообщение парсера перечисляет только `S/W, J, T, U` и формы `E`/`G`, то есть **не** называет ни `N`, ни `A` | `printf 'N1 a 0 NM\n' \| $B /dev/stdin` → `unknown component 'N' … (S/W switches, J, T, U and E/G POLY/TABLE forms are not implemented yet)` | **да** — `N` добавлен; расхождение текста ошибки с реальностью отмечено (дефект кода, не чинил) |
| **D-26** | `docs/PROJECT_STATE.md:112-113` | `.meas … TRIG V(out)=0.1 RISE TARG V(out)=0.9 RISE` | Форма верна, но не сказано, что `TRIG`/`TARG` обязаны называть **один сигнал** | `…TRIG V(in)=0.1 RISE TARG V(out)=0.9 RISE` → `measurement parse: TRIG and TARG must use the same signal` | **да** |
| **D-27** | `docs/PROJECT_STATE.md:137` | PSD: проверки честности ловят «утечку окна» (≈ −60 дБ/дек) | Проверка **не срабатывает** на собственной команде из README: степ-отклик RC (белый выше угловой 15.9 Гц) даёт `slope = -68.28 dB/decade (R² = 0.981) -> red/brown`, а проверка уровня сообщила лишь `-19.8 dB below peak` | `$B demos/v_r_c_gnd.cir --tran 10u 20m --psd mid --psd-band 10 5000` | **да** — записано как известный пробел; код не трогал |
| **D-28** | `docs/PROJECT_STATE.md:112-116` | Формы `.meas` перечислены, но не проверены | Все десять transient-форм и все три AC-формы сработали; `SLOPE` дал `-2.416537 dB/oct` против аналитических `-2.42` | `$B meas.cir --meas-json …` | **да** — добавлен фактический прогон |
| **D-29** | `docs/adr/ADR-002:8-9` | «GNDA (25 symbols) и **GNDD (7 symbols)**» | Точно: 25 и 7 | `rg -o '\(lib_id "power:GND[^"]*"' …Polivoks-Next-V4.kicad_sch \| sort \| uniq -c` | **нет** — утверждение верное; добавлена только воспроизводимая команда |
| **D-30** | `docs/adr/ADR-002:29` | «`V(GNDD)` = **0.6 mV**» | 6.3487e-07 В = 0.635 мВ — округление грубовато, но по сути верно | `--inspect` → `net GNDD 6.348693703177294e-07` | **нет** — верно; добавлено точное значение |
| **D-31** | `docs/INDEX.md:43-44` | «Six independent audits …» | Верно: в таблице ровно 6 исходных аудитов, 5 fix-log’ов, `fix-verification`, `device-verification`, `cleanup` — 14 файлов, все перечислены | `ls docs/global-audit \| wc -l` → `14` | **нет** — верно |
| **D-32** | `docs/INDEX.md:72-73` | «Test counts live in README, STATUS, **CHANGELOG** and PROJECT_STATE; they are refreshed together» | `CHANGELOG.md` хранит **датированные** числа (226, 117, 104) и не обновляется; требование « refreshing together» невыполнимо и провоцирует переписывание истории | `rg -n '[0-9]+ (тест\|tests\|passing)' CHANGELOG.md` → `226`, `117`, `104` | **да** — `CHANGELOG.md` явно исключён из правила |
| **D-33** | `README.md:30`, `STATUS.md:55`, `PROJECT_STATE.md:148`, витрина, Obsidian | «**255** тестов» | 255 на 11:00, **267** на 11:21 (дерево правилось параллельно) | `cargo test --workspace 2>&1 \| rg -o '^test result: ok\. [0-9]+ passed' \| …` | **да** — 267 везде, с оговоркой про параллельные правки |
| **D-34** | `STATUS.md:167` | `DC matrix singular` как «порог, а не размер» | Порог убран (см. D-10); теперь singular = структурно вырожденный столбец | `sed -n '30,70p' crates/schemkit-core/src/mna.rs` → `if maxv < f64::MIN_POSITIVE` | **да** |
| **D-36** | `docs/INDEX.md:72-74` | Конвенция «счётчики тестов живут в четырёх файлах и обновляются вместе» | При параллельной правке дерева эта конвенция невыполнима: за 25 минут аудита счётчик прошёл 255 → 267 → 282. Гоняться за числом в документации бессмысленно | `cargo test --workspace` трижды за 25 мин, см. §0 | **да** — конвенция переписана: счётчик хранится **с меткой времени** и командой пересчёта; приведён сам пересчёт |
| **D-35** | `docs/PROJECT_STATE.md:184` | `.meas` в `hier_amp.cir` | Работает, но `.meas-json` пишет JSON только по флагу; в README пример верный | `$B demos/hier_amp.cir --tran 1u 2m --meas-json m.json` → `vout_max = 5.500905` | **нет** — верно |

---

## 3. Пересчёт корпуса Micro-Cap (вместо снимка 2026-09-26)

Команда (read-only, рекурсивно по архиву):

```bash
BASE=/Volumes/Netac_SSD/ai-workstation/Archives/Software/Schematic-research-programs
find "$BASE" -name '*.cir' | wc -l          # 519
find "$BASE" -name '*.asc' | wc -l          # 0
```

Прогон всех 519 файлов через `load + --netlist-out` (считается число элементов
в нормализованном нетлисте):

| Режим | Только определения (0 элементов) | Ошибки | Схем |
|------|----------------------------------|--------|------|
| с `--lib-path …/MC11/LIBRARY` | 373 | 146 | **0** |
| без `--lib-path` | 303 | 216 | **0** |

Разбивка 146 отказов: 118 «container without a `[Text Area]` netlist», 22
«holds no SPICE netlist, only text», 3 «unterminated `.subckt`», 2 «invalid
`.tran`», 1 «unknown component».

**Вывод не изменился:** ни один Micro-Cap `.cir` не даёт схему — цепи лежат в
графических `[Comp]`/`[Wire]`. Изменились только числа. Изменение зафиксировано
в `STATUS.md`, `docs/PROJECT_STATE.md`, `README.md`, `ADR-004`, витрине и
Obsidian; сами снимки в `reference-research/` не тронуты.

---

## 4. Роадмап: честные отметки

Канонический список — `STATUS.md` §Roadmap, дословно продублирован в
`docs/PROJECT_STATE.md` §Next milestone. Отметки выставлены против кода:

| # | Пункт | Отметка | Доказательство |
|---|-------|---------|---------------|
| 1 | Молчаливые неверные ответы (`KP`, карточки `.model`, имя несмоделированных параметров) | **сделано** 2026-09-26 | `solver::tests::mosfet_kp_is_the_spice_kn_parameter_and_w_l_do_not_scale_it` (зелёный); `.model QN NPN(… EG=1.11 XTB=3 M=0.5)` → `not modelled, values ignored: EG, M, XTB` |
| 2 | Честность директив (`.op`, `.dc`, угол не кратный 90°) | **сделано** частично | `.op` → рабочая точка; `.dc V1 0 5 1` → `warning: '.dc' is recognized but not implemented`; `kicad.rs` шлёт `… is rotated by 45 deg, which is not a multiple of 90 …`. Настоящий свип `.dc` не сделан |
| 3 | Утечки `ISE`/`ISC` и `IKF`/`IKR` у BJT | **сделано** частично | `solver.rs`: поля карточки, `has_leakage_or_injection`, `cben = ise·(exp(vbe/vtn)−1)`. Не сделано: `VTF`/`ITF`, `VAR`, `XTB`. мА-цифры не воспроизводимы (D-19) |
| 4 | SPICE-совместимый знак `I`/`G`/`F`/`B` | **сделано** 2026-09-27 | `const PUSH: f64 = -1.0` в `solver.rs`, 15 мест штамповки; `$B sign_I.cir` → `V(a) = -1.000000 V` |
| 5 | Ёмкость перехода `CBD`/`CBS` и два диода подложки | **сделано** частично | карточка принимает `CBD`/`CBS`/`IS`/`PB`, отвергает `RD/RS < 0` с причиной. Не сделано: Meyer-ёмкости, Level 2/3 |
| 6 | Слово о нескольких рабочих точках | **не начато** | `if(V(n)>0.2,-1m,1m)` + `R1 n 0 1k` → `V(n) = -1.000000 V` молча; кода продолжения/гомотопии в `solver.rs` нет |
| 7 | Шины и скрытые питающие пины | **частично** — сообщаются, не соединяются | `1 bus segment node(s) were not imported`; `hidden power_in pin 3 (V+) on U1 …` (тест `kicad.rs`) |
| 8 | Неидеальный ОУ, доступный из нетлиста | **не начато** | `project.rs` — фиксированные `A=2e5` + `RIN=1e6`; `A1 out 0 lmt vcc` → `unknown component 'A'` |
| 9 | `.dc` свип, `.step`, `.four`, `.tf`, `.noise` | **не начато** | все 11 директив: `warning: '…' is recognized but not implemented; ignored` |
| 10 | `POLY`/`TABLE`/`LAPLACE`/`PWL(...)` у `E`/`G` | **не начато**; `VALUE={…}` **сделано** | `E1 out 0 POLY(2) …` → `E POLY(...) is not implemented yet; use E VALUE={expr} or a B source`; `E1 out 0 VALUE={2*V(a)}` → `V(out) = 2.000000` |
| 11 | Импорт топологии LTspice `.asc` | **не начато** | `rg -l asc crates/` — совпадений нет; корпуса `.asc` на диске тоже нет |
| 12 | Графические `[Comp]`/`[Wire]` Micro-Cap | **не начато** | 519 файлов, 0 схем; обработки `[Comp]` в коде нет |
| 13 | Разреженный солвер | **частично**: масштабирование пивотов сделано 2026-09-29, сам солвер — нет | `mna::System::solve` отбрасывает только субнормали; `rg -l 'sparse\|CSR\|CSC' crates/*/src` → пусто; 2000 узлов ≈ 1.4 с wall в debug |
| 14 | Редактируемый холст схемы в UI | **не начато** | редактируется только потенциометр; `App.svelte` — единственное место с debounce-ре-симуляцией |

---

## 5. Что подтвердилось без изменений

Не сломанные и не преувеличенные утверждения (чтобы отчёт не читался как
придирка ко всему подряд):

| Утверждение | Замер |
|-------------|-------|
| 255/267 тестов, разбивка по крейтам | `cargo test --workspace` |
| 167 компонентов / 61 сеть / 338 выводов | `--inspect` → `counts: {components: 167, nets: 61, pins: 338}` |
| 0 ложно висящих, 27 намеренных `no_connect` | `issues: {floating_pins: 0, no_connect_pins: 27}` |
| `PARITY OK` на производственной плате | `$B parity <sch> <pcb>` → `PARITY OK - refs, values and nets match`, exit 0 |
| плата 0.47 МБ | 470 813 Б = 0.4708 МБ (декаб.) / 0.449 МиБ |
| 22 425 строк KiCAD 10 | `wc -l` по фикстуре |
| GNDA 25 / GNDD 7 | `rg -o '\(lib_id "power:GND…'` |
| ОУ `A=2e5`, `RIN=1 MΩ` | `project.rs`: `.unwrap_or(2.0e5)` / `.unwrap_or(1.0e6)` |
| LED `IS=1e-18`, `VT=0.0517` | `kicad.rs`: `IS = 1e-18`, `VT = 0.02585*2` |
| `VT = 0.02585` без температурной модели | `solver::VT` |
| `PUSH = -1.0`, 15 мест | `rg -c PUSH crates/schemkit-core/src/solver.rs` |
| 11 директив «recognized but not implemented» | один дек со всеми одиннадцатью |
| «dependency-light»: у core только `serde` + `serde_json` | `crates/schemkit-core/Cargo.toml` |
| Svelte 5 + руны, без UI-зависимостей | `ui/package.json` (только svelte + tauri api) |
| UI-debounce 170 мс | `App.svelte`: `setTimeout(…, 170)` |
| Нет разреженности: матрица клонируется, 2·n² | `mna.rs`: `let mut a = self.a.clone();` |
| `--netlist-out` round-trip идентичен | два прогона на Polivoks, `diff` пуст |
| Все демо запускаются; все команды README работают как написаны | прогон каждой |
| Эталонные векторы (Obsidian) сходятся в пределах 1 ULP | DC 5 В / BE-рекурсия / АЧХ 100 Гц / диод 0.574147 В |
| `.param` числовой; `2*r0` → `unknown suffix: '*R0'`; в выражениях `B`/`E`/`G` параметры считаются | замеры |
| Только однобуквенные суффиксы: `2mA` → `unknown suffix: 'MA'` | замер |
| `--net`/`--part`: точное → подстрока без регистра; нет/несколько → exit 1 | 6 запросов к Polivoks с фиксацией кода возврата |
| Баннеры снимков на месте, `INDEX.md` описывает их верно | таблица §1.2 |

---

## 6. Оставшиеся непроверяемые утверждения

Это то, что **нельзя** подтвердить из этого дерева. Не выкинуто и не
украшено — помечено в документах как непроверяемое.

| # | Утверждение | Где | Почему не проверяется |
|---|-------------|-----|------------------------|
| **U-1** | «2.334470 / 1.674462 / 2.106276 / 1.398249 мА, совпадение до 6–7 знаков с SPICE3f5» | `CHANGELOG.md` 2026-09-26; было в `STATUS.md` | Дек транскрипции не записан. Пересобрать по описанию «0.7 В база через 1 кОм в 47 Ом» нельзя: это даёт 0.688 мА. Помечено в `PROJECT_STATE.md` и ADR-003-контексте |
| **U-2** | «отклонение Early-члена BJT стоит ~0.15 мВ `Vbe` и до 7 % `Ic`» | `docs/PROJECT_STATE.md` | Тот же незаписанный дек |
| **U-3** | «4 259 текстовых схем `.asc` в корпусе LTspice» | `reference-research/INDEX.md` (снимок), `STATUS.md` п.11 | LTspice-корпуса на этом диске нет вообще (`find … -name '*.asc' → 0`). Установщики есть, распакованных схем нет |
| **U-4** | «33 382 `.subckt` в 280 `.lib`; 52 X-вызова; 70 `.lib`-вызовов» | `reference-research/INDEX.md`, цитируется в `ADR-004:7-9` | `.lib` на диске 253 шт. (148 MC11 + 105 MC9), не 280; пересчёт не воспроизводит исходную методику. Цифра оставлена как цитата снимка 2026-09-24 и помечена как таковая |
| **U-5** | «632 `.cir` / 462 / 141 / 24 / 5» | `reference-research/*` (снимок), было в живых файлах | Корпус сжался до 519; пересчёт 2026-09-29 в §3. Снимки не тронуты |
| **U-6** | «484/632 load_ok; 148 ошибок» | `reference-research/hierarchy-review.md` | Устаревший прогон того же корпуса; баннер снимка на месте, содержимое не тронуто |
| **U-7** | «фьючер 20 % потери тока при `Vbs = +3 V`», «81× ошибка порога PMOS», «338× на обратном смещении bulk у PMOS», «19 % / 128 % на перевёрнутой ветви» | `CHANGELOG.md` 2026-09-27, `docs/PROJECT_STATE.md` | Дефекты **уже исправлены**, поэтому пере-измерить их величины нельзя — только сами утверждения, что они были. Числа оставлены как историческая запись в changelog; в живых файлах — без конкретных величин, кроме прямо проверяемых |
| **U-8** | «все 16 односайтовых мутаций `PUSH` ловятся сьютом» | `CHANGELOG.md` 2026-09-27 | Требует harness-а мутаций, которого в дереве нет |
| **U-9** | Поведение UI (поповер потенциометра, ⌘F-поиск, `Back to <file>`, цвета по напряжению, переход к сети из таблицы) | `docs/PROJECT_STATE.md` §UI | Tauri-приложение в этом окружении не запускается. Проверено только **наличие** кода (`App.svelte`, `SchematicView.svelte`, `PotMenu.svelte`, debounce 170 мс) и `package.json`. Утверждения «нарисует», «откроет», «переключит» — по коду, не по запуску |
| **U-10** | «DC operating point ~1–20 ms» (release) | было в `PROJECT_STATE.md` | Release-сборка в аудите не делалась; измерена debug-версия (≈25 мс) |
| **U-11** | «22.4k-line schematic → 167/61/338, rails resolved» | `docs/PROJECT_STATE.md`, `STATUS.md` | Проверено по **фикстуре** в дереве. Живой файл `~/Documents/Проекты/Polivoks/Hardware/Polivoks-Next-V4.kicad_sch` того же размера (382 307 Б) не сравнивался побайтно с фикстурой | 
| **U-12** | «`.meas` R² / характер PSD», «white-vs-pink классификация» | `docs/PROJECT_STATE.md` | Проверено, что формы возвращают значения и что `SLOPE` верен аналитике; но сам классификатор «белый/розовый/красный» на видимой команде даёт неверный «red/brown» (D-27). Точность классификатора как такового не измерялась |

---

## 7. Дефекты кода, найденные попутно (не чинились)

| # | Дефект | Где | Как видно |
|---|--------|-----|-----------|
| **C-1** | Текст ошибки `unknown component` перечисляет не всё, что не реализовано: в сообщении нет `N` (шум) и `A` (XSPICE), хотя оба отвергаются | `netlist.rs`, ветка неизвестного компонента | `N1 a 0 NM` → `unknown component 'N' … (S/W switches, J, T, U and E/G POLY/TABLE forms are not implemented yet)` |
| **C-2** | Проверка «утечки окна» в PSD не ловит случай, ради которого написана: степ-отклик RC получает `red/brown` с `R² = 0.981` | `measure.rs`, фит полосы | `demos/v_r_c_gnd.cir --tran 10u 20m --psd mid --psd-band 10 5000` |
| **C-3** | Голый SPICE-вид напряжения `V1 a 0 5` не принимается, хотя вид тока `I1 a 0 1m` принимается — асимметрия не выглядит намеренной | `netlist.rs`, разбор `V` | см. D-14 |
| **C-4** | `.ac dec 10 1 1k` (синтаксис SPICE) даёт **жёсткую ошибку разбора** с пустым числом в сообщении (`invalid number: ''`), а не диагностику с подсказкой | `cli/main.rs`, ветка `.ac` | см. D-15 |
| **C-5** | `.sch` в списке поддерживаемых входов вводит в заблуждение: расширение проходит диспетчер, но содержимое обязано быть KiCAD 6+ | `cli/main.rs`, `kicad.rs` | см. D-13 |

---

## 8. Что изменено (сводка по файлам)

| Файл | Правок по существу |
|-------|--------------------|
| `README.md` | 255→267; «faithful» → «verified on one board»; ограничение `.sch`; форма `.ac`; требование `DC`/`AC` у источника напряжения; неполнота текста `unknown component`; ноль схем в корпусе Micro-Cap; честные замеры солвера; ссылка на `docs/audit/` |
| `STATUS.md` | Единый роадмап из 14 пунктов (было 10 и расходился с `PROJECT_STATE`); 3 blockers / 17 majors; «18 tests» → четыре; корпус 519; 28 каскадов → void с причиной; тест-матрица 267; пересобрана битая секция «Correctness (silent wrong answers)»; `.ac`/`DC`/`.sch`/справедливость `--part` |
| `docs/PROJECT_STATE.md` | Тот же роадмап дословно; BAV99 → инертный разъём (было «один диод»); Early-отклонение и мА-цифры → «не воспроизводимо»; 22.4k → 22 425 строк + 338 выводов + 0 floating + 27 no_connect + точные счётчики parity; 0.3 с → измеренные 1.41/0.47; 1e-15 → масштабо-инвариантный порог; «Seven in the end» дополнено до семи; 65+ нетов; 1–20 мс; PSD-пробел; все формы `.meas` проверены; требуемый `DC`/`AC`; форма `.ac`; 27 из 167 инертных компонентов перечислены |
| `docs/INDEX.md` | Добавлен слой `audit/`; таблица баннеров снимков с фактической проверкой; предупреждение про исторические корпусные числа; `CHANGELOG.md` исключён из правила счётчиков; правило «один нумерованный роадмап»; правило «непроверяемое — пишем явно» |
| `docs/adr/ADR-001` | не трогался (проверено: `RV1.1`/`Q1`/`TP11` закреплены тестом) |
| `docs/adr/ADR-002` | Добавлены воспроизводимые команды для 25/7 и точное `V(GNDD)` |
| `docs/adr/ADR-003` | «три теста» → «называл три, покрытие четыре»; 15 мест `PUSH`; замер gm-каскада; оговорка про «18 tests» в changelog |
| `docs/adr/ADR-004` | Пересчёт корпуса 2026-09-29; «P1» → «roadmap 9» |
| `docs/audit/06-docs-truth.md` | создан |
| витрина `README.md` | 255→282 (с меткой времени); точные 167/61/338 и 470 813 Б; блок «честные ограничения» |
| витрина `STATUS.md` | Роадмап приведён к 14 пунктам канона; добавлены требования `DC`/`AC`, форма `.ac`, `TRIG`/`TARG`; коды возврата `--net`/`--part`; 13 → частично |
| `Obsidian/Overview.md` | «точным импортом» → «сверена на одной плате»; раздел «Чего нет (честно)»; 22 425 / 338 / 0 floating / 27 no_connect; истина по техсостоянию |
| `Obsidian/Decisions.md` | ADR-003/004 уточнены; долги переписаны **по номерам канонического роадмапа** вместо собственной нумерации с «2а» |
| `Obsidian/Links.md` | 244 → 267; путь к отчёту; честная пометка о состоянии эталонных корпусов |
| `Obsidian/Reference Test Vectors.md` | Все четыре набора **проверены движком**, добавлены воспроизводимые дек-и и колонка «schemkit»; раздел «что здесь НЕ покрыто» с прямым запретом цитировать U-1 |
| `docs/global-audit/*`, `docs/reference-research/*` | **не трогались** — исторические свидетельства |
| `CHANGELOG.md` | **не трогался** — вне зоны владения; расхождения D-05/D-19/D-32 зафиксированы здесь |
| исходники `crates/**` | **не трогались** — дефекты в §7 |
