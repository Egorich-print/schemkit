# Numeric Oracle Audit — schemkit

> **Historical snapshot (2026-09-24).** Findings below were valid for the code of that day and have since been fixed; see the `-fixes` reports, `CHANGELOG.md` 2026-09-25 and `fix-verification.md`. Test counts and BLOCKED verdicts in this file describe the pre-fix state.

> **Harness removed 2026-09-25.** During the repository cleanup the external
> harness `audit-oracle` was deleted along with the other scratch harnesses. The findings
> below stand — the numbers, reproductions and verdicts are in this report — but
> the exact throwaway harness is no longer available to re-run. See
> `cleanup-2026-09-25.md`.
Дата проверки: 2026-09-24. Объект: `schemkit-core`, path-dependent из `/Volumes/Netac_SSD/ai-workstation/Projects/schemkit`. Исходный код schemkit не изменялся.

Метод: внешний Rust harness `/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/audit-oracle/` собирает только `schemkit-core` как path-зависимость и сравнивает его с руными формулами, независимыми BE-рекуррентными расчётами, корнем Ebers–Moll и комплексной арифметикой. Сырой stdout: `/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/audit-oracle/results.txt`.

## 1 Verdict

**BLOCKED: движок нельзя считать trustworthy для общего SPICE-подобного анализа.** На ограниченном finite-domain подмножестве (линейные DC/AC без индуктивности, обычные RC/RL/RLC transient, умеренные diode/BJT operating points) результаты очень точны. Но критерий «честный результат или честная ошибка, без тихого неверного ответа» не выполнен:

- **Critical:** при диоде с малым последовательным сопротивлением возвращается конечный, физически неверный DC operating point без ошибки;
- **Major:** любой проверенный AC-контур с индуктивностью возвращает `AC matrix singular`, включая RLC и LC-делитель;
- **Major:** `.ic` распознаётся, но игнорируется; ненулевая начальная ёмкость не восстанавливается;
- **Major:** прямой `0 Ω` stamp возвращает `NaN`, а не диагностируемую ошибку;
- **Minor:** PNP saturation и часть extreme-forward diode cases дают честную ошибку, но не решаются.

Итог harness: **74 кейса, 63 PASS, 11 FAIL/ERROR**. Из 11: 6 AC-индуктивных ошибок, 1 `.ic`, 1 low-R diode, 1 diode stress, 1 zero-ohm и 1 PNP saturation. Ошибки AC/stress/PNP saturation являются явными `Err`; low-R diode — тихий неверный численный ответ.

## 2 Таблица проверок

В столбце «вход» приведено сокращённое точное содержимое deck; полная строка находится в `audit-oracle/src/main.rs` под указанным `case`, а фактический stdout — в `results.txt`. `I_branch` — поле `DcResult.source_currents`: для источника напряжения это ток от `n1` к `n2`; ток нагрузки, отдаваемый источником, имеет противоположный знак. Независимый `I` при этом действительно вводит ток в `n1`, как требует ADR-003.

| Тип | Вход | Аналитика | schemkit | Расхождение | Вердикт |
|---|---|---|---|---|---|
| DC divider | `V1 in 0 10; R1 in-mid 2k; R2 mid-0 3k` | `Vmid=10·3/(2+3)=6 V`; `Ibranch(V1)=-2 mA` | `Vmid=6.000000000000 V`; `Ibranch=-2.000000000000 mA` | `8.9e-16 V`, `4.3e-19 A` | PASS |
| DC bridge | `Vtop=12; Rtop-a=1k, a-0=3k, top-b=2k, b-0=4k, a-b=5k` | Решение KCL: `Va=8.894117647059`, `Vb=8.188235294118 V` | Те же значения | `0`, `1.8e-15 V` | PASS |
| DC supernode | `V1 a b 5; R1 a-0 1k; R2 b-0 2k` | `Va=5/3=1.666666666667`, `Vb=-10/3=-3.333333333333 V` | Те же значения | `2.2e-16`, `4.4e-16 V` | PASS |
| DC current source/sign | `I1 a 0 1m; R1 a-0 1k` | Positive `I` into `a`: `Va=1 V` | `Va=1.000000000000 V` | `0` | PASS; ADR-003 подтверждён |
| DC E/VCVS | `Vctrl=2 V; E1 out-0 c-0 3; Rload=1k` | `Vout=6 V`; physical load `+6 mA`, `Ibranch(E1)=-6 mA` | `6 V`, `-6.000000000000 mA` | `≤1.2e-15` | PASS |
| DC G/VCCS | `Vctrl=2 V; G1 a-0 c-0 3m; Rload=1k` | `Va=3m·2·1k=6 V` | `Va=6.000000000000 V` | `0` | PASS; positive `G` enters `a` |
| DC F/CCCS | `I1 a-0 1m; V1 a-0 0; F1 out-0 V1 10; R=1k` | `I(V1)=1 mA`, `Vout=10 V` | `Vout=10.000000000000 V` | `0` | PASS |
| DC H/CCVS | `I1 a-0 1m; V1 a-0 0; H1 out-0 V1 1000; R=1k` | `Vout=1000·1mA=1 V` | `1.000000000000 V` | `0` | PASS |
| DC L short | `V1 in-0 5; R1 in-mid 1k; L1 mid-0 1m` | DC `L` short: `Vmid=0`, physical current `5 mA` | `Vmid=0`; `Ibranch(V1)=-5 mA` | `0` | PASS |
| DC C open | `V1 in-0 5; C1 in-mid 1u; R1 mid-0 1k` | DC capacitor open: no source current, `Vmid=0` | `Vin=5`, `Vmid=0`, `Ibranch=0` | `0` | PASS |
| TRAN RC step | `V1 0→5 WAVE PULSE; R=1k; C=1u`, `t=4τ`, `dt/τ=.1,.05,.025,.0125` | Exact BE: `5(1-(τ/(τ+dt))^n)`; continuous `5(1-e^-4)=4.908421805556` | BE: `4.889525359239`, `4.899115120699`, `4.903805212044`, `4.906122870722 V` | vs BE `≤5.3e-15`; continuous error `18.896, 9.307, 4.617, 2.299 mV`, монотонно убывает | PASS; O(dt) BE |
| TRAN RL step | `V1 0→5; R=1k; L=1H`, `dt=10us`, `t=1ms` | BE recurrence; continuous `5e^-1=1.839397205857 V` | `1.848556061646 V` | vs BE `4.6e-14`; vs continuous `+9.159 mV` | PASS; O(dt) BE |
| TRAN series RLC | `V=5; R=100; L=10mH; C=1u`, `t=.5ms`, `dt=1,2,5us` | Underdamped continuous `5[1-e^-αt(cosωdt+α/ωd sinωdt)]`, `f0=1591.549 Hz`, `Q=10` | `5.374547258963`, `5.375995320814`, `5.379501255278 V` | vs BE `≤1.8e-15`; vs continuous `+1.594,+3.042,+6.548 mV` | PASS; O(dt) BE |
| TRAN parallel RLC | `I step=1mA; R=1k; L=10mH; C=1u`, `dt=1us`, `t=.2ms` | Continuous `0.082473727946 V`; exact BE recurrence | `0.081697512441 V` | vs BE `2.5e-16`; vs continuous `-0.000776216 V` (`-0.941%`) | PASS; O(dt) BE |
| TRAN WAVE PULSE | `V1 out 0 WAVE PULSE 0 5 1m .1m .1m 1m 0; R=1k` | Проверка всех фронтов/окон: `0,0,0,2.5,5,5,5,2.5,0,0 V` | Та же последовательность | `max_abs=1.1e-14 V` | PASS |
| TRAN WAVE SINE | `V1 out 0 WAVE SINE 0 2 100 0 0; R=1k`, `dt=10us` | `2sin(2π100t)` в `2.5,5,7.5 ms` | `2, 2.45e-16, -2 V` | `0` | PASS |
| TRAN WAVE PULSE/current | `I1 out 0 WAVE PULSE 0 1m 0 0 0 1m 0; R=1k`, `dt=10us` | Positive current into `out`: `1,1,0,0,0 V` at `0,.5,1,1.5,2ms` | Same | `0` | PASS; current-source sign and waveform |
| TRAN IC | `V1 out 0 0; R=1k; C=1u; .ic V(out)=2` | При `V_C(0)=2`: `V(0)=2`, `V(.5ms)=1.213061319425 V` | Loader сообщает `'.ic' ... ignored`; `V(0)=0`, `V(.5ms)=0` | `2 V`, `1.213061319425 V` (100%) | **FAIL** |
| AC RC low-pass | `V AC=1; R=1k; C=.1u`, `f=100,1000,1591.549,10000 Hz` | `H=1/(1+jωRC)`, phases `-3.595,-32.142,-45,-80.957°` | Complex values match to `≤2.8e-17`; phase error `0°` | PASS |
| AC series RLC | `R=100; L=10mH; C=1u`, `f=.5f0,f0,2f0` | `H_R=R/(R+j(ωL-1/ωC))`; at `f0`: `H=1`, `Q=10` | `Err("AC matrix singular")` at all 3 frequencies | Numeric value unavailable | **ERROR; AC L feature unavailable** |
| AC LC divider | `V→L=1mH→out→C=1u→0`, `f=2k,8k Hz` | `H_C=1/(1-ω²LC)` = `1.1875267`, `-0.6550424` | `Err("AC matrix singular")` | Numeric value unavailable | **ERROR** |
| AC RL | `V→R=1k→out→L=1mH→0`, `f=1kHz` | `H_L=jωL/(R+jωL)=3.9477e-5+j6.28294e-3`, `|H|=.00628306`, phase `89.640°` | `Err("AC matrix singular")` | Numeric value unavailable | **ERROR** |
| AC E/G/F/H/B | `E: gain3, ctrl2`; `G: gm3m, ctrl2`; `F/H: sense1mA, gain10/1000`; `B: gm2m, Vin AC1`, `R=1k` | `6,6,10,1,2 V`, phase `0°` | `6,6,10,1,2 V`, phase `0°` | `≤1.8e-15` | PASS |
| AC op-amp feedback | Project: `Rin=1k`, `Rf=10k`, `A=2e5`, `Rin_opamp=1M` | Closed-loop `Vout/Vin=-9.999449530303`, phase `180°` | Same | `1.8e-15` | PASS |
| AC ideal transformer | `T1 a b 1 1` | Не заявленная функция | Parser: `unknown component 'T'` | N/A | N/A/unsupported |
| NONLINEAR diode forward | `V1 a-0 .6; D1 a-0 IS=1e-12 VT=25.85m` | `Id=IS(e^(Vd/VT)-1)=12.03195328264 mA` | Same | `4.3e-16` relative | PASS |
| NONLINEAR diode reverse | `V1 a-0 -5; D1 a-0 IS=1e-12` | `Id=-1e-12 A` | `-1.000000000000e-12 A` | `0` | PASS |
| NONLINEAR diode load | `5V→R=1k→D(IS=1e-12,VT=25.85m)` | Root `Id=(5-Vd)/1k`: `Vd=.574147339190 V`, `Id=4.425852660810 mA` | Same; `Ibranch(V1)=-4.425852660810 mA` | `≤1.6e-15` | PASS |
| NONLINEAR low-R diode | `10V→R=1Ω→D(IS=1e-12,VT=25.85m)` | Independent root: `Vd=.771707679197 V`, `Id=9.228292320803 A` | **Finite** `Vd=4.447039569756 V`, `Ibranch=-5.552960430244 A` | `abs Vd=3.675331890560 V`, `rel=476.3%`; residual diode-load `≈5.161264662e62 A` | **CRITICAL FAIL** |
| NONLINEAR NPN active | `VCC=5`, ideal `VB=.65`, `Rc=1k`, `IS=1e-14,BF=100,BR=2` | Ebers–Moll root: `Vc=4.167538516837`, `Ic=.832461483163 mA`, `Ib=8.324614826475 µA` | Same; branch currents `-Ic,-Ib` | `≤2.0e-15` | PASS |
| NONLINEAR NPN saturation | `VCC=5`, ideal `VB=.8`, `Rc=1k` | Ebers–Moll saturation root: `Vc=.010953324413`, `Ic=4.989046675583 mA`, `Ib=92.99647278544 µA` | Same; branch currents `-Ic,-Ib` | `≤7.2e-13` | PASS |
| NONLINEAR PNP active | `VEE=-5`, ideal `VB=-.7`, `Rc=100Ω` | Mirrored Ebers–Moll: `Vc=-4.424040216410`, physical `Ic=-5.759597835904 mA`, `Ib=-57.59597835389 µA` | Same; branch currents `+Ic,+Ib` | `≤1.4e-15` | PASS |
| NONLINEAR PNP saturation | `VEE=-5`, ideal `VB=-.8`, `Rc=1k` | Independent root `Vc=-.01095332441328 V`, physical `Ic=-4.989046675586 mA`, `Ib=-92.99647278544 µA` | `Err("DC matrix singular")` | No numeric result | **ERROR; honest failure, robustness gap** |
| NONLINEAR B-source | Linear `I=1m*V(c)`, nonlinear voltage `V=V(c)^2`, unique square-law `I=-1m*V(a)^2` | `2 V`, `4 V`, `a=(sqrt5-1)/2=.618033988750 V` | Same | `≤1e-15` | PASS |
| NONLINEAR B multiple roots | `B1 a 0 I=1m*V(a)^2; R=1k` | `Va=0` and `Va=1 V` are both equilibria; nonzero branch requires branch policy | `Va=0` | `1 V` to nonzero branch, but zero is valid | WARN, not counted as wrong |
| NONLINEAR convergence | 251 direct diode points `Vd=-.5..2.0 V`; 5 repeated unique B solves | Shockley at every point; per-Newton count not in public API | 202 solved; 49 explicit `DC matrix singular` at `1.52..2.00 V`; successful max relative `1.13e-14` | Iteration count unavailable; extreme-forward coverage incomplete | PARTIAL/FAIL |
| MODEL potentiometer | Project `V=10`, `RV=10k`, A=top, B=0, `w=.25,.50,.75` | `Vw=10w`: `2.5,5,7.5 V` | Same | `0` | PASS; no jumps |
| MODEL switch | Project `V=5`, `R=1k`, switch open/closed | Open `0`; closed approximately `5 V` (1mΩ model) | `0`; `4.999995000005 V` | `5.0 µV` closed | PASS; documented near-short |
| MODEL LED | Project `5V→R=1k→LED(IS=1e-18,VT=51.7mV)` | Diode root `Va=1.845056518697 V`, `I=3.154943481303 mA` | Same | `3.6e-15 V` | PASS |
| MODEL op-amp | Project inverting feedback, `A=2e5,Rin=1M`; open-loop `V+=1V` | Closed `-9.999449530303 V`; open `200000 V` (ideal/no rails) | Same | `0` | PASS; open-loop limit documented |
| MODEL net-tie | Equal 5V sources plus `0Ω` and documented `1mΩ` surrogate | 0Ω must short or error; 1mΩ gives `a=b=5V` | 0Ω: `a=NaN,b=NaN`; 1mΩ: `5,5 V` | 0Ω: non-finite | **FAIL for direct 0Ω; imported-style 1mΩ PASS** |
| POST PSD | 1024 samples, `dt=10us`, coherent `2sin(2π976.5625t)`, Hann/zero-pad | For the exact Hann record, `Ppeak=2(Σw)^2/(fsΣw²)=.013640000000` | Peak `976.5625 Hz`, `.01363993320329 V²/Hz` | level `6.68e-8`, relative `4.9e-6` | PASS; window/finite-record effect |
| EDGE extremes | `R=1e15Ω`, `C=1e-15F`; `I=1e-12A`; tiny-C transient | `V=1`, `Ibranch=-1e-15A`; `1e-12·1k=1e-9V`; BE at `5τ` `=.991481448721V` | Same | `≤1e-15` relative | PASS |
| EDGE GMIN | Floating capacitor-only node; circuit without ground | Physical DC solution undefined; GMIN may pin finite | `Vb=0`; no-ground `Va=Vb=0` | No finite physical reference | PASS as documented GMIN; WARN semantically |
| EDGE singular sources | Two ideal voltage sources on same nodes, equal and conflicting; direct `R=0` | Honest singular/conflict error | `Err("DC matrix singular")` for all three | N/A | PASS; no silent finite answer |
| EDGE missing output | `R1 a b; C1 b 0` with no source/ground | No unique operating point | `0,0` via GMIN | Physical answer undefined | WARN; GMIN limitation |

## 3 Найденные расхождения

| Severity | Описание | Минимальный фикс | Effort |
|---|---|---|---|
| **Critical** | **C-01 — low-R diode silent wrong answer.** `10 V / 1 Ω / diode` returns `Vd=4.447039569756 V` instead of the independent root `0.771707679197 V`; the returned branch current is `-5.552960430244 A` instead of `-9.228292320803 A`. The exponential residual is about `5.16e62 A`, so this is not floating-point display noise: the nonlinear solve accepts a non-solution. | Add junction limiting/scaled exponential evaluation, check the nonlinear KCL residual, and return `Err` when the iteration limit is reached without residual convergence. Add this exact low-R vector as a regression. | M |
| **Major** | **M-01 — all tested AC circuits containing an inductor are structurally singular.** RL, series RLC at three frequencies, and LC divider all return `Err("AC matrix singular")`. This is an honest error, but the advertised AC RLC/inductor functionality is unavailable. | Use an AC branch map consistent with the AC stamps: either remove the unused inductor-current unknown or stamp a complete `V-jωLI=0` branch equation. Add one AC inductor regression. | S |
| **Major** | **M-02 — `.ic` is acknowledged but ignored.** The loader emits `'.ic' is recognized but not implemented; ignored`, then transient starts every capacitor at `0 V`. A requested `V(out)=2` gives `0 V` at `t=0` and `0 V` at `.5 ms` instead of `2 V` and `1.213061319425 V`. | Parse/store capacitor and inductor initial conditions, expose them in the transient API, and build the initial topology from those states; keep a loud error if only a subset is supported. | M/L |
| **Major** | **M-03 — zero-ohm passive stamp returns non-finite data instead of an error.** The direct 0Ω net-tie surrogate returns `a=NaN,b=NaN`. The documented 1mΩ net-tie surrogate passes, so this is specifically the raw 0Ω boundary rather than the normal imported net-tie path. | Preflight passive values for finite/nonnegative values and reject zero resistance, or explicitly merge nets for a true short. Never return `Ok` with `NaN`. | S/M |
| **Minor** | **M-04 — extreme-forward direct diode stress is not solvable.** In a 251-point sweep, 49 points from `Vd=1.52 V` through `2.00 V` return `DC matrix singular`; successful points have max relative error `1.13e-14`. The error is honest, but valid diode operating points are lost at the boundary. | Reuse the C-01 limiting/residual/convergence work; distinguish overflow/ill-conditioning from a true singular circuit. | M |
| **Minor** | **M-05 — PNP saturation is not robust.** The independently computed PNP saturation root is `Vc=-.010953324413 V`, but schemkit returns `DC matrix singular`; PNP active and NPN active/saturation pass. | Add polarity-aware junction limiting and a PNP saturation regression; return residual/iteration diagnostics. | M |
| **Minor** | **M-06 — nonlinear multiple-root branch selection is implicit.** `I=1m*V(a)^2` with a 1k resistor has valid equilibria `a=0` and `a=1 V`; the public solver always selects `0` and exposes no branch/initial-guess policy. This is not counted as a wrong answer without a branch-selection contract. | Document the selected root and expose an initial guess/continuation or branch policy for B-source solves. | M |
| **Info** | GMIN and ideal-model limits behave as documented: floating/no-ground circuits return finite zeros, a closed switch is `1 mΩ`, and an open-loop op-amp reaches `200000 V` without rail clipping. These are not scored as numerical defects, but a consumer must not interpret GMIN zero as a unique physical solution. | Add user-visible GMIN/model-limit warnings where a report is consumed by an agent. | S |

The most important distinction is: M-01, M-04 and M-05 fail loudly and therefore do not violate the “no silent wrong answer” rule by themselves. C-01 does violate it. M-03 returns `NaN`, which is neither a useful result nor a clean error.

## 4 Подтверждённая корректность

### DC и знаки

- Divider, full bridge, supernode, independent current source, E/G/F/H, DC inductor short and capacitor open all agree with hand equations to approximately `1e-15` relative/absolute where the scale permits.
- `I1 a 0 1m` across 1k gives `+1 V`, confirming the ADR-003 convention “positive independent-source current into `n1`”.
- For voltage-source branch currents, a source delivering a load reports negative `I_branch`; this is the observed MNA branch orientation, not a sign error in the independent current source. The distinction should remain visible in reports.

### Transient

- The engine matches the exact backward-Euler recurrence, not merely the continuous formula, for RC, RL, series RLC and parallel RLC.
- RC continuous error decreases monotonically as `dt` decreases: `18.896 → 9.307 → 4.617 → 2.299 mV` for `dt/τ=.1,.05,.025,.0125` at `t=4τ`.
- RLC continuous error also grows with the step as expected for first-order BE: `1.594 → 3.042 → 6.548 mV` for `dt=1,2,5 us` at `.5 ms`.
- `WAVE PULSE` and `WAVE SINE` transition samples are exact to about `1e-14 V` in the voltage-source tests; the current-source pulse also confirms positive current into `n+`.
- A fresh `solve_dc` repeated five times on a unique nonlinear B-source gives the same `0.618033988750 V` every time. The public result does not expose Newton iteration count and offers no initial-guess argument, so a claim about iteration counts or different initial seeds cannot be made through this API; the stress result is an empirical success/error count instead.

### AC and nonlinear finite-domain behavior

- RC magnitude and phase match manual complex arithmetic at all four tested frequencies, including `-45°` at `fc`.
- E, G, F, H, voltage-controlled B source and the ideal op-amp feedback stage match the expected complex gains.
- Ordinary forward/reverse diode, loaded diode at 1k, unique square-law B-source, NPN active/saturation, and PNP active all match the independent equations.
- Potentiometer positions, switch open/closed, LED, op-amp feedback and the documented 1mΩ net-tie surrogate show no discontinuity in the tested points.
- Extreme finite values (`1e15Ω`, `1e-15F`, `1e-12A`) and the small-cap transient remain finite and match the reference.

### Error sources explicitly separated

- **Backward Euler:** the nonzero continuous transient discrepancies above are the expected first-order `O(dt)` error. They are not treated as engine defects when the discrete BE reference matches.
- **Newton convergence/limiting:** ordinary diode/BJT tests converge to near machine precision. The low-R diode result and extreme-forward failures are convergence/conditioning failures, not ordinary accumulated transient error.
- **GMIN:** a floating node is physically undefined; the finite `0 V` is a documented fallback. It must not be interpreted as an exact physical solution.
- **PSD Hann window:** the PSD test uses a coherent tone exactly on the zero-padded FFT grid. The independent reference includes the finite Hann window sums, `P=2(Σw)^2/(fsΣw²)`. The remaining `6.68e-8` level difference is consistent with finite-record/rounding, not a wrong peak frequency.

## 5 Harness: как запустить

Каталог harness:

```text
/Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/audit-oracle/
├── Cargo.toml
├── src/main.rs
└── results.txt
```

`Cargo.toml` содержит единственную substantive dependency:

```toml
schemkit-core = { path = "/Volumes/Netac_SSD/ai-workstation/Projects/schemkit/crates/schemkit-core" }
```

Запуск:

```bash
cd /Volumes/Netac_SSD/ai-workstation/Experiments/schemkit-refs/audit-oracle
cargo fmt --check
cargo check
cargo test
cargo clippy --all-targets -- -D warnings
cargo run --quiet > results.txt
```

`main.rs` печатает для каждого кейса `input`, `expected`, `actual`, `error` и `verdict`; последняя строка текущего запуска: `cases=74 fail_or_error=11 pass=63`. Деки и аналитические формулы находятся непосредственно в harness, а не в schemkit.

## 6 Команды

| Команда | Результат |
|---|---|
| `rustc --version` | `rustc 1.98.0` |
| `cargo --version` | `cargo 1.98.0` |
| `cd audit-oracle && cargo fmt --check` | PASS |
| `cd audit-oracle && cargo check` | PASS |
| `cd audit-oracle && cargo test` | PASS, 0 unit tests (harness проверяется запуском) |
| `cd audit-oracle && cargo clippy --all-targets -- -D warnings` | PASS |
| `cd schemkit && cargo check --workspace --all-targets` | PASS; existing warning `unused_mut` at `solver.rs:1338` |
| `cd schemkit && cargo test --workspace` | PASS: 104 core + 5 Polivoks + 2 plot + 6 UI = 117 |
| `cd schemkit && cargo fmt --check` | FAIL на существующем форматировании workspace; исходники не форматировались |
| `cd schemkit && cargo clippy --workspace --all-targets -- -D warnings` | FAIL на существующих lint/style замечаниях; исходники не исправлялись |

**Итоговый вердикт:** для линейных DC, RC AC, ограниченных transient и умеренных nonlinear operating points schemkit trustworthiness высокая; для AC с индуктивностью, custom IC, raw 0Ω и difficult diode/BJT boundaries — нет. Критичное расхождение одно: C-01, конечный неверный low-R diode DC result. Путь отчёта: `/Volumes/Netac_SSD/ai-workstation/Projects/schemkit/docs/global-audit/numeric-oracle.md`.
