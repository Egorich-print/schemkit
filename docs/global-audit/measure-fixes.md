# SchemKit measurements/results fixes

> **Harness removed 2026-09-25.** During the repository cleanup the external
> harness `audit-expr` was deleted along with the other scratch harnesses. The findings
> below stand — the numbers, reproductions and verdicts are in this report — but
> the exact throwaway harness is no longer available to re-run. See
> `cleanup-2026-09-25.md`.
Дата: 2026-09-25. Область: `crates/schemkit-core/src/measure.rs`, `crates/schemkit-core/src/results.rs` и inline-тесты этих файлов.

## 1 Что исправлено

| Finding | Изменение | Файл:строка | Регрессионный тест |
|---|---|---|---|
| Blocker: пустая/NaN/разноразмерная transient-выборка считалась успешной | `MeasResult` получил `error: Option<String>`; все failure возвращают конечное `value=0.0`, `ok=false`. `eval_tran` проверяет длины, одинаковую ширину строк, индексы, finite/монотонное время; `stat_of` возвращает `Result` и валидирует все `MAX/MIN/AVG/RMS/PP`. RMS нормирован по максимуму, AVG использует incremental mean. | `measure.rs:93-119`, `measure.rs:501-610` | `measure.rs:920`, `measure.rs:941`, `measure.rs:1065` |
| Blocker: report/CSV nonfinite | `DcReport`, `TransientReport`, `AcReport` получили `validate()` и `to_json() -> Result<String,String>`; nonfinite возвращает ошибку до serde. `to_csv()` при ошибке выдаёт `status,error`, а не `NaN/inf`. Malformed rows больше не индексируются с panic. | `results.rs:40-94`, `results.rs:127-187`, `results.rs:247-323`, `results.rs:330-393` | `results.rs:474`, `results.rs:497`, `results.rs:523` |
| Blocker: `serde_json` nonfinite → `null` | Явная проверка подтверждает поведение библиотеки (`NaN` сериализуется как `null`), но публичные report JSON methods теперь не сериализуют такой массив: возвращают `Err("non-finite ...")`. Ошибочный CSV получает явный status/error. | `results.rs:83-94`, `results.rs:170-187`, `results.rs:294-323` | `results.rs:474-493` |
| Major: `TD` сравнивался с правой sample точкой | `tc` сначала интерполируется; затем применяется `tc >= TD`. Пересечение в первом sample (`y0 == level`) распознаётся с направлением, пересечение в правом sample сохраняется, неверное направление отвергается. WHEN/TRIG/TARG используют общий `crossings`. | `measure.rs:355-385`, `measure.rs:537-567` | `measure.rs:978`, `measure.rs:988`, `measure.rs:962` |
| Major: AC SLOPE смешивал requested и nearest frequencies | dB интерполируется по log-frequency между фактическими sweep samples; делитель остаётся `log2(to/from)` для интерполированных endpoint values. За пределами sweep, при nonfinite/невозрастающих частотах или mismatched rows возвращается `ok=false`. | `measure.rs:391-437`, `measure.rs:441-497` | `measure.rs:1176`, `measure.rs:1203` |
| Major: parser принимал неподдерживаемое | `FROM/TO` у statistic отвергаются; positional extra tokens и 3-й signal node отвергаются; `Vdb/vM/vp` и qualifiers case-insensitive; неизвестный edge отвергается; `TRIG`/`TARG` должны использовать тот же signal; `.meas dc` отвергается как неподдерживаемый. | `measure.rs:125-160`, `measure.rs:164-333` | `measure.rs:1041` |
| Major: PSD принимал неравномерное время и выдавал фиктивный fit | `psd` проверяет finite, минимум 4 samples, равенство длин, строгое равномерное timestep; invalid возвращает пустую `Spectrum` с `error`. `spectral_slope` валидирует spectrum/band/данные, требует минимум 4 occupied bins и проверяет finite. `spectral_slope_checked` добавляет machine-readable `NarrowBand`, `PoorFit`, `ToneLike` warnings по числу bins/R²/экстремальному slope. | `measure.rs:617-686`, `measure.rs:769-879` | `measure.rs:1081`, `measure.rs:1153`, `measure.rs:1168` |
| PSD normalization/units | Сохранена one-sided Hann V²/Hz normalization; тест сравнивает `ΣPSD·df` с variance синуса. Known-signal test: white ≈ 0 dB/dec, pink (1/√f amplitude → power 1/f) ≈ −10 dB/dec, tone peak ищется около 500 Hz. | `measure.rs:628-686` | `measure.rs:1091-1149` |
| AC/PSD extreme magnitude | В scoped measurement/report paths magnitude использует `hypot`, поэтому большие finite `re/im` не превращаются в `inf` промежуточным квадратом. | `measure.rs:389-415`, `results.rs:208-245`, `results.rs:262-323` | `measure.rs:1176`, `results.rs:562` |
| CSV names | Net-derived headers/fields экранируются по RFC-4180-style quoting. Это устраняет неоднозначные CSV для names с comma/quote/newline. | `results.rs:143-168`, `results.rs:262-292`, `results.rs:395-405` | `results.rs:545` |

## 2 Сознательно не исправлено и почему

1. **CLI full-report JSON и `--meas-json` напрямую обходят новые checked API.** `crates/schemkit-cli/src/main.rs` строит JSON из публичных `Vec<f64>` сам и вручную выбирает только `name/value/ok` из `MeasResult`. Этот файл запрещён scope. Поэтому:
   - `1e309` из исходного deck уже отвергается параллельным исправлением `unit.rs/netlist.rs` с exit 1;
   - malformed report, дошедший до CLI, больше не пишет `NaN/inf` через `to_csv()` — CSV содержит `status,error`;
   - но для полного JSON contract CLI должен вызвать `DcReport::to_json`, `TransientReport::to_json`, `AcReport::to_json` и добавить `MeasResult.error` в `--meas-json`. До этого изменение нельзя считать полностью закрытым на CLI boundary.
2. **CLI не печатает `MeasResult.error`.** Из-за запрета на `schemkit-cli/**` failure пока остаётся `<not found>` в console, а `--meas-json` содержит `ok:false` и конечный `value:0`, но не reason. Нужен следующий фикс CLI: `"error": r.error` и ненулевой/явный parse-error exit policy, если это требуется проектным контрактом.
3. **CLI пока не использует `spectral_slope_checked`.** Core теперь выдаёт warning enum, но audit fixture всё ещё печатает старую character policy (`between white and pink`) при in-band tone из-за кода в CLI. Нужен вызов checked API в `schemkit-cli/**` и машинное поле warning/status. Существующий out-of-band/no-signal путь не сломан.
4. **`.meas dc` не реализован.** По ТЗ выбран явный reject; parser возвращает понятную ошибку, а CLI завершает запуск exit 1 на неподдерживаемой директиве. Реализация DC sweep требует CLI/analysis dispatch вне разрешённого scope.
5. **`FROM/TO` для transient statistics не реализованы.** Согласно ТЗ выбран явный reject. Строка с `FROM/TO` теперь даёт parse error вместо измерения не по запрошенному окну.
6. **PSD spectral leakage/colour classification UI/CLI не унифицирована.** В scope исправлены валидность, fit quality и warning API; окончательный agent-facing character policy требует общего CLI/UI report layer.
7. **`THP`/`TLP` не добавлялись как новый dialect.** В текущем проекте и audit corpus таких операций/моделей нет; добавление без определённой семантики расширило бы контракт. Общий TD/crossing path покрывает поддерживаемые `RISE/FALL/WHEN/TRIG/TARG`.

## 3 Проверка точности

| Случай | Аналитика | Результат |
|---|---|---|
| WHEN ramp 0→1, level 0.5 | `tc=0+0.5/(1-0)·(1-0)=0.5 s` | `0.5 s`, `ok=true` |
| WHEN ramp, `TD=0.9` | единственный `tc=0.5 < 0.9` | `ok=false`, error `crossing not found at or after TD` |
| Exact initial RISE | sample `t=0`, `y=level`, затем вверх | `tc=0`, `ok=true` |
| TRIG 0.1 → TARG 0.9 на ramp | `0.9-0.1=0.8 s` | `0.8 s` (тест допуск 0.02) |
| AC 1st-order `H∝f^-1/2` | `20log10(H2/H1)/log2(f2/f1)=-3.0102999566 dB/oct` | `-3.0102999566 dB/oct` |
| AC 2nd-order `H∝f^-1` | `-6.0205999133 dB/oct` | `-6.0205999133 dB/oct` |
| AC exact ideal `1/f²` на 4→32 kHz | три окта: `-18.0618 dB / 3` | `-6.0205999133 dB/oct` |
| Синус 1 V, 500 Hz, fs=10 kHz | one-sided variance `A²/2=0.5 V²`; peak FFT около 500 Hz | `ΣPSD·df=0.50000014`, variance `0.5`; peak bin 500 Hz ±2df |
| White pseudo-noise, 100 Hz…3 kHz | `0 dB/dec` | harness `+0.492 dB/dec`, R² `0.198`; inline criterion `|slope|<2` |
| Pink harmonic sum, 100 Hz…2 kHz | amplitudes `1/√f`, power `1/f`: `−10 dB/dec` | harness `−13.888 dB/dec`, R² `0.879`; inline oracle `−10±4.5`, R² `>0.85` |
| Pure 500 Hz tone, 100 Hz…1 kHz | line/leakage, broadband slope невалиден | `spectral_slope_checked.warning = ToneLike`; regression требует R² `<0.7` |
| `Cx(1e308,1e308)` | `hypot=1.4142135623730951e308` | конечное значение, не `inf` |
| Report с `NaN/inf` | JSON number неприменим; CSV numeric field неприменим | `to_json -> Err`; CSV `status,error`, без `null/NaN/inf` |

Примечание к pink: отдельный small-sample pink record даёт заметный binning/end-effect bias; критерий проверяет знак/классpink и разумную окрестность `−10 dB/dec`, а не фиктивную точность до tenth dB/dec. Для tighter slope нужны длиннее stationary record, FFT coherence/segment averaging и band-edge policy; это отдельная численная стратегия.

## 4 Команды

До фикса, baseline:

```text
cd /Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/audit-expr
cargo run --quiet -- measures
cargo run --quiet -- ac
cargo run --quiet -- measure-panics
cargo run --quiet -- reports
cargo run --quiet -- psd
cargo test --workspace        # 117 passed на старте
```

После фикса:

```text
cd /Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/audit-expr
cargo run --quiet -- measures
cargo run --quiet -- ac
cargo run --quiet -- measure-panics
cargo run --quiet -- reports
cargo run --quiet -- psd

cd /Volumes/Netac_SSD/ai-workstation/Projects/schemkit
rustfmt --edition 2024 crates/schemkit-core/src/measure.rs crates/schemkit-core/src/results.rs
cargo test -p schemkit-core measure::tests --lib
cargo test -p schemkit-core results::tests --lib
cargo test --workspace
cargo check --workspace
```

Финальный статус: workspace test — **169 passed, 0 failed** (147 core + 5 CLI + 5 Polivoks + 2 plot + 10 UI); `cargo check --workspace` — passed. Остался pre-existing warning `unused_mut` в `solver.rs:1338`, вне scope.

После фикса harness подтверждает: empty/NaN stats `ok=false`; TD `ok=false`; exact initial crossing `ok=true`; parser gaps rejected; sparse AC slope использует интерполяцию; malformed report paths возвращаются без panic; неравномерный PSD даёт `error`; extreme complex magnitude конечен.

## 5 Открытые вопросы

1. Должен ли `.meas dc` быть реализован как настоящий DC operating-point measurement, поддержан ли sweep `FROM/TO`, и какой CLI exit/status contract использовать?
2. Требуется ли поддержка `TD` отдельно для `TRIG` и `TARG` (сейчас поддержан только `WHEN TD=`)?
3. Какой canonical machine-readable schema нужен для agent-facing measurement failures: только `{ok:false,error,value:0}` или `value:null` внутри явно typed status object? Текущий совместимый вариант оставляет `value:0`, чтобы старый CLI не сериализовал его как nonfinite.
4. Нужно ли различать `PoorFit` и `ToneLike` по более физиченому критерию (occupancy, peak-to-median, spectral kurtosis), или текущего conservative `R² + extreme slope` достаточно для первого blocker?
5. Следует ли CLI завершаться nonzero при любой parse error `.meas`, а не только печатать error и продолжать? Текущий отказ `.meas dc` завершает запуск из-за параллельного CLI policy; ownership этого поведения остаётся вне файлов данной задачи.
