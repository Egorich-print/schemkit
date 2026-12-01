//! Wave B / WB-07: `.meas` windows, `FIND-AT`, `INTEGRATE`, `PARAM`, `ASSERT`
//! and the reason a failed measurement gives.
//!
//! Sources: `docs/plan/backlog-04-cli-ui.md` 04-A2 / 04-A6 / 04-A9 / 04-B1 /
//! 04-B2, `docs/audit/04-cli-ui-measure.md` §«Формат/честность `.meas`».
//!
//! The deck under test is an RC step, so every windowed number can be
//! recomputed by hand from the very same samples the tool used — the acceptance
//! of 04-B1 verbatim ("the mean over [1 ms, 2 ms] matches a manual recount over
//! the exported CSV").
//!
//! The *crossing times* are recomputed from the closed form of the very step
//! the solver integrates instead of the textbook `τ·ln 2`: backward Euler gives
//! `v_k = V·(1 − (1 − h)^k)` with `h = dt/(RC + dt)`, so the discrete 50 % point
//! is `ln(1/2)/ln(1 − h)·dt`, which sits `h/2` **above** the continuous one.
//! Against `τ·ln 2` the measured deviation is 3.5e-7 (5e-5 relative — the solver
//! is right and the textbook value is the approximation); against the closed
//! form it is 7.4e-12, i.e. the linear interpolation of the crossing between two
//! samples. That is the slack the tolerances below are cut to.

use schemkit_core::complex::Cx;
use schemkit_core::measure::{
    DB_FLOOR_DB, MeasResult, SlopeWarning, band_peak, eval_ac, eval_tran, parse_meas, psd,
    spectral_slope_checked,
};
use schemkit_core::netlist::{load_text, parse};
use schemkit_core::results::{AcReport, MeasReport, NO_RESPONSE, TransientReport};
use schemkit_core::solver::{solve_ac, solve_dc, solve_transient};

/// `R1 = 1 kΩ`, `C1 = 10 µF` → τ = 10 ms, `V1` a 0…5 V step, `dt = 1 µs`.
const RC: &str = "\
V1 in 0 PULSE(0 5 0 1u 1u 20m 40m)
R1 in out 1k
C1 out 0 10u
.tran 1u 40m
.end
";

const RC_DT: f64 = 1e-6;
const RC_R: f64 = 1000.0;
const RC_C: f64 = 10e-6;
const RC_V: f64 = 5.0;

/// Closed-form backward-Euler crossing time of `level` for the RC step above:
/// `v_k = V(1 − (1 − h)^k)` reaches `level` at `k = ln(1 − level/V)/ln(1 − h)`.
fn be_crossing(level: f64) -> f64 {
    let h = RC_DT / (RC_R * RC_C + RC_DT);
    (1.0 - level / RC_V).ln() / (1.0 - h).ln() * RC_DT
}

fn step_report() -> TransientReport {
    let loaded = load_text(RC, None, &[]).expect("deck parses");
    let transient = solve_transient(&loaded.schematic, 1e-6, 40e-3).expect("transient solves");
    TransientReport::from(&loaded.schematic, &transient)
}

fn names(report: &TransientReport) -> Vec<&str> {
    report.net_names.iter().map(String::as_str).collect()
}

/// `V(out)` over the whole record of [`step_report`].
fn trace(report: &TransientReport) -> (Vec<f64>, Vec<f64>) {
    let out = report
        .net_names
        .iter()
        .position(|n| n == "out")
        .expect("the deck has a node 'out'");
    (
        report.t.clone(),
        report.node_voltages.iter().map(|row| row[out]).collect(),
    )
}

/// The samples inside `from..=to`, as the tool's window slice is defined.
fn inside(t: &[f64], y: &[f64], from: f64, to: f64) -> Vec<f64> {
    t.iter()
        .zip(y)
        .filter(|(time, _)| **time >= from && **time <= to)
        .map(|(_, value)| *value)
        .collect()
}

fn hand_stats(values: &[f64]) -> (f64, f64, f64, f64, f64) {
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    let mut sum = 0.0;
    let mut squares = 0.0;
    for &value in values {
        min = min.min(value);
        max = max.max(value);
        sum += value;
        squares += value * value;
    }
    (
        max,
        min,
        sum / values.len() as f64,
        (squares / values.len() as f64).sqrt(),
        max - min,
    )
}

fn pick(results: &[MeasResult], name: &str) -> MeasResult {
    results
        .iter()
        .find(|r| r.name == name)
        .unwrap_or_else(|| panic!("no measurement '{name}' in {results:?}"))
        .clone()
}

fn run_tran(report: &TransientReport, deck: &str) -> Vec<MeasResult> {
    let specs = parse_meas(deck, &names(report)).unwrap_or_else(|e| panic!("{deck}: {e}"));
    eval_tran(&specs, &report.t, &report.node_voltages)
}

// ---------------------------------------------------------------------------
// 04-A9 / 04-B1 — the FROM=/TO= window
// ---------------------------------------------------------------------------

/// `.meas tran <name> AVG V(out) FROM=1m TO=2m` is a valid SPICE line: the
/// window is a property of every form, not a second signal.
///
/// Before the fix it died with `AVG takes exactly one signal` (04-A9), which
/// blames a line whose signal count is exactly one.
#[test]
fn a_window_line_is_not_rejected_as_a_two_signal_line() {
    let report = step_report();
    // 1 ms … 2 ms of a 0 → 5 V step into R1C1, counted by hand below.
    let (t, y) = trace(&report);
    let window = inside(&t, &y, 1e-3, 2e-3);
    let hand_mean = window.iter().sum::<f64>() / window.len() as f64;

    let results = run_tran(
        &report,
        ".meas tran whole AVG V(out)\n.meas tran a AVG V(out) FROM=1m TO=2m\n",
    );
    let windowed = pick(&results, "a");
    assert!(windowed.ok, "{windowed:?}");
    assert_eq!(windowed.unit, "V");
    assert!(
        (windowed.value - hand_mean).abs() < 1e-12,
        "window AVG {} vs hand {hand_mean}",
        windowed.value
    );
    // The window is a real restriction, not a decoration: the same statistic
    // over the whole record is a different number.
    let whole = pick(&results, "whole");
    assert!(
        whole.ok && (whole.value - windowed.value).abs() > 1e-3,
        "{whole:?}"
    );
}

/// Every statistic reads the same window, and `INTEGRATE` reads it as an area.
#[test]
fn every_statistic_reads_the_window() {
    let report = step_report();
    let (t, y) = trace(&report);
    let window = inside(&t, &y, 1e-3, 2e-3);
    let (max, min, avg, rms, pp) = hand_stats(&window);
    let area: f64 = t
        .windows(2)
        .zip(y.windows(2))
        .filter(|(times, _)| times[0] >= 1e-3 && times[1] <= 2e-3)
        .map(|(times, trace)| 0.5 * (trace[0] + trace[1]) * (times[1] - times[0]))
        .sum();

    let results = run_tran(
        &report,
        ".meas tran mx MAX V(out) FROM=1m TO=2m\n\
         .meas tran mn MIN V(out) FROM=1m TO=2m\n\
         .meas tran av AVG V(out) FROM=1m TO=2m\n\
         .meas tran rr RMS V(out) FROM=1m TO=2m\n\
         .meas tran pp PP V(out) FROM=1m TO=2m\n\
         .meas tran ar INTEGRATE V(out) FROM=1m TO=2m\n\
         .meas tran t50 WHEN V(out)=2.5 RISE FROM=5m\n\
         .meas tran rise TRIG V(out)=0.5 RISE TARG V(out)=4 RISE FROM=1m TO=30m\n",
    );
    for (name, want) in [
        ("mx", max),
        ("mn", min),
        ("av", avg),
        ("rr", rms),
        ("pp", pp),
        ("ar", area),
    ] {
        let got = pick(&results, name);
        assert!(got.ok, "{name}: {got:?}");
        // measured deviation over all six: 0.0 except AVG at 4.4e-16, so the
        // band is a float epsilon (it was 1e-9 — a 10^9× margin).
        assert!(
            (got.value - want).abs() <= 1e-12 * (1.0 + want.abs()),
            "{name} = {}, want {want}",
            got.value
        );
    }
    assert_eq!(pick(&results, "ar").unit, "V*s");
    // τ = 10 ms → the 50 % step lands at τ·ln 2 = 6.931 ms; the window starts
    // at 5 ms, so the search has to be the restricted one.
    let t50 = pick(&results, "t50");
    assert!((t50.value - be_crossing(2.5)).abs() < 1e-10, "{t50:?}");
    assert_eq!(t50.unit, "s");
    // 10–80 % of a 5 V step: 0.5 V → 4 V, both crossings inside [1 ms, 30 ms],
    // and TRIG/TARG reads the window like any other form.
    let rise = pick(&results, "rise");
    let want_rise = be_crossing(4.0) - be_crossing(0.5);
    assert!(
        rise.ok && (rise.value - want_rise).abs() < 1e-10,
        "{rise:?} want {want_rise}"
    );
}

/// A window that misses the record fails and says so; it never falls back to the
/// samples that happen to be there.
#[test]
fn a_window_outside_the_record_is_a_named_failure() {
    let report = step_report();
    let past = run_tran(&report, ".meas tran a MAX V(out) FROM=50m TO=60m\n").swap_remove(0);
    assert!(!past.ok, "{past:?}");
    let reason = past.error.expect("a reason is mandatory");
    assert!(reason.contains("FROM=0.05"), "{reason}");
    assert!(reason.contains("time axis"), "{reason}");

    let before = run_tran(&report, ".meas tran a MAX V(out) TO=-1m\n").swap_remove(0);
    assert!(!before.ok && before.error.unwrap().contains("before the start"));

    // A window narrower than the sample step holds nothing: that is a failure,
    // not a statistic over "nothing".
    let empty =
        run_tran(&report, ".meas tran a MAX V(out) FROM=5.0005m TO=5.0006m\n").swap_remove(0);
    let reason = empty.error.expect("a reason is mandatory");
    assert!(!empty.ok && reason.contains("no sample"), "{reason}");

    // A reversed window is a deck error, not an empty measurement.
    let reversed = parse_meas(".meas tran a MAX V(out) FROM=2m TO=1m", &names(&report))
        .expect_err("TO before FROM");
    assert!(reversed.contains("ends before it starts"), "{reversed}");

    // One bad window must not silence the rest of the set.
    let results = run_tran(
        &report,
        ".meas tran bad AVG V(out) FROM=50m\n.meas tran good AVG V(out) FROM=1m TO=2m\n",
    );
    assert!(!pick(&results, "bad").ok);
    assert!(pick(&results, "good").ok);
}

/// A window written the way `SLOPE` writes its band (`FROM 1m`, no `=`) is a
/// different mistake, and the message must name it (04-A9's family).
#[test]
fn a_bare_from_is_told_to_use_the_equals_form() {
    let report = step_report();
    let error =
        parse_meas(".meas tran a AVG V(out) FROM 1m", &names(&report)).expect_err("a bare FROM");
    assert!(
        error.contains("FROM=<t> TO=<t>"),
        "the message must name the window spelling it wants, got: {error}"
    );
}

// ---------------------------------------------------------------------------
// 04-B2 — FIND-AT, INTEGRATE, WHEN … AT=
// ---------------------------------------------------------------------------

/// `FIND-AT` answers the moment the signal crossed a value; it is the same
/// crossing `WHEN` finds, and it is not a statistic over the record.
#[test]
fn find_at_finds_the_moment_the_signal_crossed() {
    let report = step_report();
    let results = run_tran(
        &report,
        ".meas tran when WHEN V(out)=2.5 RISE\n\
         .meas tran find FIND-AT V(out)=2.5 RISE\n\
         .meas tran find_fall FIND V(out)=4.0 FALL\n\
         .meas tran late FIND-AT V(out)=2.5 RISE FROM=8m\n\
         .meas tran miss FIND-AT V(out)=9 RISE\n",
    );
    let when = pick(&results, "when");
    let found = pick(&results, "find");
    assert!(when.ok && found.ok, "{when:?} {found:?}");
    assert!(
        (found.value - when.value).abs() < 1e-12,
        "FIND-AT and WHEN disagree on the same crossing: {} vs {}",
        found.value,
        when.value
    );
    assert_eq!(found.unit, "s");
    // τ·ln 2 = 6.931 ms for the continuous step; the discrete one is 7.4e-12
    // away from it (see the module header).
    assert!(
        (found.value - be_crossing(2.5)).abs() < 1e-10,
        "FIND-AT = {}",
        found.value
    );
    // The step falls back to 0 at 20 ms + pw, so 4 V is crossed on the way down.
    let fall = pick(&results, "find_fall");
    assert!(fall.ok && fall.value > 20e-3, "{fall:?}");

    // A window after the only crossing must fail, not report the earlier one.
    let late = pick(&results, "late");
    assert!(!late.ok, "{late:?}");
    let miss = pick(&results, "miss");
    assert!(!miss.ok, "{miss:?}");
    let reason = miss.error.expect("a reason is mandatory");
    assert!(reason.contains("level 9"), "{reason}");
    assert!(reason.contains("window"), "{reason}");
}

/// The SPICE meaning of `AT=`: the crossing *nearest* that time, not the first.
#[test]
fn when_at_finds_the_crossing_nearest_that_time() {
    // A sawtooth: crossings of 1 V at 1, 3 and 5 ms.
    let t: Vec<f64> = (0..=8).map(|i| i as f64 * 1e-3).collect();
    let rows: Vec<Vec<f64>> = t
        .iter()
        .map(|time| {
            let phase = ((time * 1e3) % 2.0) / 2.0;
            vec![0.0, phase]
        })
        .collect();
    let specs = parse_meas(
        ".meas tran first WHEN V(out)=0.5 RISE\n\
         .meas tran near2 WHEN V(out)=0.5 RISE AT=3.1m\n\
         .meas tran near5 WHEN V(out)=0.5 RISE AT=5m\n",
        &["0", "out"],
    )
    .expect("AT= parses");
    let results = eval_tran(&specs, &t, &rows);
    assert!(
        (pick(&results, "first").value - 1e-3).abs() < 1e-12,
        "{:?}",
        results
    );
    assert!(
        (pick(&results, "near2").value - 3e-3).abs() < 1e-12,
        "AT= must pick the nearest crossing, got {:?}",
        pick(&results, "near2")
    );
    assert!(
        (pick(&results, "near5").value - 5e-3).abs() < 1e-12,
        "an exact hit must win, got {:?}",
        pick(&results, "near5")
    );
}

/// `INTEGRATE` is the area under the trace, checked against a function whose
/// integral is known exactly.
#[test]
fn integral_is_the_area_and_not_the_average() {
    let t: Vec<f64> = (0..=100).map(|i| i as f64 / 100.0).collect();
    let rows: Vec<Vec<f64>> = t.iter().map(|time| vec![0.0, *time]).collect();
    let specs = parse_meas(
        ".meas tran area INTEGRATE V(out)\n\
         .meas tran mean AVG V(out)\n\
         .meas tran over INTEGRATE V(out) FROM=0.25 TO=1\n",
        &["0", "out"],
    )
    .expect("INTEGRATE parses");
    let results = eval_tran(&specs, &t, &rows);
    // ∫₀¹ t dt = ½ on 101 uniform samples (trapezoidal rule).
    assert!(
        (pick(&results, "area").value - 0.5).abs() < 1e-12,
        "{:?}",
        results
    );
    assert_eq!(pick(&results, "area").unit, "V*s");
    // AVG is the mean value, a third of the area on a unit-length window.
    assert!((pick(&results, "mean").value - 0.5).abs() < 1e-12);
    // ∫ from 0.25 to 1 of t dt = (1 − 0.0625)/2 = 0.46875.
    assert!(
        (pick(&results, "over").value - 0.46875).abs() < 1e-12,
        "{:?}",
        results
    );
    // One sample in the window is not an integral.
    let specs = parse_meas(
        ".meas tran a INTEGRATE V(out) FROM=0.005 TO=0.01",
        &["0", "out"],
    )
    .expect("a one-sample window parses");
    let single = eval_tran(&specs, &t, &rows).swap_remove(0);
    assert!(!single.ok && single.error.unwrap().contains("at least two samples"));
}

// ---------------------------------------------------------------------------
// 04-B2 — PARAM / ASSERT
// ---------------------------------------------------------------------------

/// `PARAM` computes from the measurements taken before it, and only from them.
#[test]
fn param_reads_the_measurements_before_it() {
    let report = step_report();
    let results = run_tran(
        &report,
        ".meas tran vmax MAX V(out)\n\
         .meas tran doubled PARAM='2*vmax'\n\
         .meas tran spaced PARAM='vmax / 2 + 1'\n\
         .meas tran clever PARAM='max(vmax, 3)*10'\n\
         .meas tran padded PARAM=' 2*vmax '\n\
         .meas tran SHOUT MAX V(out)\n\
         .meas tran shouty PARAM='2*shout'\n",
    );
    let vmax = pick(&results, "vmax");
    assert!(vmax.ok, "{vmax:?}");
    for (name, want) in [
        ("doubled", 2.0 * vmax.value),
        ("spaced", vmax.value / 2.0 + 1.0),
        ("clever", vmax.value.max(3.0) * 10.0),
        // A quoted expression keeps its padding out of the arithmetic: `unquote`
        // trims the inside of the quotes, so `' 2*vmax '` is the same expression
        // as `'2*vmax'` and not a parse error.
        ("padded", 2.0 * vmax.value),
        // Measurement names are matched case-insensitively, like every other
        // SPICE identifier here: a deck that writes the name in capitals and then
        // reads it in small letters means one measurement, not an unknown name.
        ("shouty", 2.0 * vmax.value),
    ] {
        let got = pick(&results, name);
        assert!(got.ok, "{name}: {got:?}");
        assert_eq!(got.value, want, "{name}");
    }
    assert_eq!(pick(&results, "doubled").unit, "1");
}

/// A `PARAM` that cannot be computed says why — never a silent zero.
#[test]
fn a_param_that_cannot_be_computed_names_the_reason() {
    let report = step_report();
    let results = run_tran(
        &report,
        ".meas tran p1 PARAM='2*nothing'\n\
         .meas tran vmax MAX V(out)\n\
         .meas tran p2 PARAM='V(out)*2'\n\
         .meas tran toohigh WHEN V(out)=99 RISE\n\
         .meas tran p3 PARAM='2*toohigh'\n",
    );
    let unknown = pick(&results, "p1");
    assert!(!unknown.ok, "{unknown:?}");
    let reason = unknown.error.expect("a reason is mandatory");
    assert!(reason.contains("unknown name 'nothing'"), "{reason}");
    // `V()` is refused with the way out, not computed over a sample index.
    let vref = pick(&results, "p2");
    assert!(!vref.ok, "{vref:?}");
    let reason = vref.error.unwrap();
    assert!(
        reason.contains("V()") && reason.contains("measure the signal first"),
        "{reason}"
    );
    // A measurement that failed has no value, so nothing may read one.
    let failed = pick(&results, "p3");
    assert!(!failed.ok, "{failed:?}");
    let reason = failed.error.expect("a reason is mandatory");
    assert!(reason.contains("unknown name 'toohigh'"), "{reason}");
}

/// `ASSERT` is a pass/fail gate with the deck's own message.
#[test]
fn assert_fails_with_the_message_the_deck_wrote() {
    let report = step_report();
    let results = run_tran(
        &report,
        ".meas tran vmax MAX V(out)\n\
         .meas tran pass ASSERT vmax<6\n\
         .meas tran fail ASSERT vmax<1 ERROR=\"the node never rose above 1 V\"\n\
         .meas tran padded ASSERT vmax<0 ERROR=\"  leading and trailing  \"\n\
         .meas tran fail_named ASSERT vmax>1000\n\
         .meas tran bad ASSERT nosuchname<2\n",
    );
    let pass = pick(&results, "pass");
    assert!(pass.ok && pass.value == 1.0, "{pass:?}");
    assert_eq!(pass.unit, "1");

    let fail = pick(&results, "fail");
    assert!(!fail.ok, "{fail:?}");
    assert_eq!(
        fail.error.as_deref(),
        Some("the node never rose above 1 V"),
        "the deck's message must arrive whole: {fail:?}"
    );
    // The author's padding is not part of the message: a deck that indents its
    // `ERROR="…"` text must not print the indentation.
    assert_eq!(
        pick(&results, "padded").error.as_deref(),
        Some("leading and trailing")
    );
    // Without `ERROR=` the message still says which condition failed.
    let unnamed = pick(&results, "fail_named");
    assert!(!unnamed.ok, "{unnamed:?}");
    let reason = unnamed.error.expect("a reason is mandatory");
    assert!(reason.contains("vmax>1000"), "{reason}");
    // An assertion on a name that does not exist is a failure of the assertion,
    // not a pass.
    let unknown = pick(&results, "bad");
    assert!(!unknown.ok && unknown.error.is_some());
}

// ---------------------------------------------------------------------------
// 04-A2 — the reason of a failed measurement reaches the JSON
// ---------------------------------------------------------------------------

/// `--meas-json` has to carry the reason of a failed measurement: `error` was
/// added to the schema and could not physically appear, because the CLI exited
/// before the export. The serializer is the half this file owns — it must never
/// lose the reason and must never dress a failure up as a measured number.
#[test]
fn meas_json_carries_the_reason_of_every_failure() {
    let report = step_report();
    let results = run_tran(
        &report,
        ".meas tran vmax MAX V(out)\n\
         .meas tran toohigh WHEN V(out)=99 RISE\n",
    );
    let psd_row = serde_json::json!({"node": "out", "slope_db_per_decade": -3.0});
    let document = MeasReport {
        results: &results,
        psd: Some(&psd_row),
        error: None,
    }
    .to_json()
    .expect("the document serialises");
    let json: serde_json::Value = serde_json::from_str(&document).expect("valid JSON");

    assert_eq!(json["failed"], 1, "{document}");
    assert!(json["error"].is_null(), "{document}");
    assert_eq!(json["psd"]["node"], "out");

    let failed = json["measurements"]
        .as_array()
        .expect("measurements is an array")
        .iter()
        .find(|row| row["name"] == "toohigh")
        .expect("the failed measurement is in the document");
    assert_eq!(failed["ok"], false);
    let reason = failed["error"].as_str().expect("error is a string");
    assert!(
        reason.contains("level 99") && reason.contains("not found"),
        "the reason must survive the export: {reason}"
    );
    // A failure is not a measured zero, and it is not a `null` either.
    assert_eq!(failed["value"], NO_RESPONSE, "{failed}");

    let ok = json["measurements"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "vmax")
        .expect("the successful measurement is in the document");
    assert_eq!(ok["ok"], true);
    assert!(ok["error"].is_null(), "a success has no reason: {ok}");
    assert!(ok["value"].as_f64().unwrap() > 4.0);
    // The unit travels with the number: a bare 5.0 in a document is a magnitude
    // or a crossing time and nothing in the JSON says which. The key was added to
    // the schema with the rest of the row and no assertion read it back, so
    // blanking it (`P47`) left every test in the file green.
    assert_eq!(ok["unit"], "V", "{ok}");
    assert_eq!(failed["unit"], "s", "{failed}");
}

/// A failure that stopped the whole set has no row to live in, so the document
/// carries it at the top level — otherwise "zero measurements" and "the deck did
/// not parse" look identical to a script.
#[test]
fn meas_json_carries_a_set_level_failure() {
    let report = step_report();
    let results = run_tran(&report, ".meas tran vmax MAX V(out)\n");
    let document = MeasReport {
        results: &results,
        psd: None,
        error: Some("measurement parse: unsupported measurement 'NOPE'"),
    }
    .to_json()
    .expect("the document serialises");
    let json: serde_json::Value = serde_json::from_str(&document).expect("valid JSON");
    assert_eq!(
        json["error"],
        "measurement parse: unsupported measurement 'NOPE'"
    );
    assert!(json["psd"].is_null(), "{document}");
    assert_eq!(json["measurements"].as_array().unwrap().len(), 1);
}

/// A measurement that is *absent* (no reading at all) is marked the same way a
/// failure is, and both keep the reason.
#[test]
fn meas_json_marks_an_absent_measurement_as_no_response() {
    let absent = MeasResult {
        name: "silent".into(),
        value: f64::NAN,
        ok: false,
        error: Some("no response: the phase is undefined at 1 Hz (|V| = 0)".into()),
        unit: "deg",
    };
    let document = MeasReport {
        results: std::slice::from_ref(&absent),
        psd: None,
        error: None,
    }
    .to_json()
    .expect("the document serialises");
    let json: serde_json::Value = serde_json::from_str(&document).expect("valid JSON");
    let row = &json["measurements"][0];
    assert_eq!(row["value"], NO_RESPONSE);
    assert_eq!(row["ok"], false);
    assert!(row["error"].as_str().unwrap().contains("undefined at 1 Hz"));
}

// ---------------------------------------------------------------------------
// 04-A4 — one dB floor for the whole tool
// ---------------------------------------------------------------------------

/// The dB floor is one number. `.meas … vdb` and the exported/plot series must
/// report the same level for a node with no response, and no private floor may
/// creep back into either file.
#[test]
fn one_db_floor_for_the_whole_tool() {
    let deck = "\
V1 in 0 DC 1 AC 1
R1 in mid 1k
V2 mid 0 DC 0 AC 0
.ac 1 100 3
.meas ac zmin MIN vdb(mid)
.meas ac zmax MAX vdb(mid)
.meas ac vmax MAX vm(in)
.end
";
    let schematic = parse(deck).expect("deck parses");
    let dc = solve_dc(&schematic).expect("DC solves");
    let freqs = [1.0, 10.0, 100.0];
    let ac: Vec<Vec<Cx>> = freqs
        .iter()
        .map(|f| {
            solve_ac(&schematic, *f, &dc)
                .expect("AC solves")
                .node_voltages
        })
        .collect();
    let net_names: Vec<&str> = schematic.nets.iter().map(|n| n.name.as_str()).collect();
    let results = eval_ac(
        &parse_meas(deck, &net_names).expect(".meas parses"),
        &freqs,
        &ac,
    );
    for name in ["zmin", "zmax"] {
        let got = pick(&results, name);
        assert!(
            got.ok && got.value == DB_FLOOR_DB,
            "{name} = {:?}",
            got.value
        );
    }

    let report = AcReport {
        freq: freqs.to_vec(),
        net_names: schematic.nets.iter().map(|n| n.name.clone()).collect(),
        node_voltages: ac,
    };
    let series = report.magnitude_series("mid", true).expect("series");
    assert!(
        series.y.iter().all(|value| *value == DB_FLOOR_DB),
        "the CSV/plot series must floor at the same number: {:?}",
        series.y
    );

    // No second floor in either file: `1e-300` used to mean −6000 dB here and
    // `1e-30` −600 dB in `results.rs`.
    for (label, source) in [
        ("measure.rs", include_str!("../src/measure.rs")),
        ("results.rs", include_str!("../src/results.rs")),
    ] {
        for private_floor in ["1e-300", "1e-30"] {
            assert!(
                !source.contains(private_floor),
                "{label} has a private floor {private_floor} again"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// 04-A6 / 04-D5/B — one verdict for a PSD slope, taken against the in-band peak
// ---------------------------------------------------------------------------

/// A tone inside the fit band must be recognised as a tone *by measurement*:
/// the in-band peak is tens of dB above the band mean. White noise, by
/// construction, is not. The CLI must not re-derive this verdict (04-A6).
#[test]
fn a_tone_in_band_is_named_by_the_in_band_peak() {
    let fs = 10_000.0;
    let n = 8192;
    let t: Vec<f64> = (0..n).map(|i| i as f64 / fs).collect();
    let mut seed = 12345u64;
    let mut random = move || {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((seed >> 33) as f64 / (1u64 << 31) as f64) - 0.5
    };

    let mut tone: Vec<f64> = (0..n).map(|_| random()).collect();
    for (index, time) in t.iter().enumerate() {
        tone[index] += 3.0 * (2.0 * std::f64::consts::PI * 500.0 * time).sin();
    }
    let white: Vec<f64> = (0..n).map(|_| random()).collect();

    let tone_spectrum = psd(&t, &tone);
    let tone_fit = spectral_slope_checked(&tone_spectrum, 100.0, 1000.0, 10);
    assert_eq!(tone_fit.warning, SlopeWarning::ToneLike, "{tone_fit:?}");
    let (_, above_mean) = tone_fit.in_band_peak.expect("in-band peak");
    assert!(
        above_mean > 12.0,
        "a tone must stand well above the band mean, got {above_mean} dB"
    );
    assert!(tone_fit.bins >= 4);

    let white_spectrum = psd(&t, &white);
    let white_fit = spectral_slope_checked(&white_spectrum, 100.0, 1000.0, 10);
    assert_ne!(
        white_fit.warning,
        SlopeWarning::ToneLike,
        "white noise is not a tone: {white_fit:?}"
    );
    let (_, white_above) = white_fit.in_band_peak.expect("in-band peak");
    assert!(
        white_above < 12.0,
        "white noise peaked {white_above} dB over its mean"
    );

    // The number behind the verdict is published, so a caller prints the
    // measurement instead of a word it derived itself.
    assert_eq!(
        band_peak(&white_spectrum, 100.0, 1000.0).map(|(_, db)| db),
        white_fit.in_band_peak.map(|(_, db)| db)
    );
    // A band with nothing in it has no peak to report.
    assert!(band_peak(&white_spectrum, 0.0, 0.5).is_none());
}

// ---------------------------------------------------------------------------
// 04-B2 — what is still refused keeps saying why
// ---------------------------------------------------------------------------

#[test]
fn the_forms_that_are_still_refused_keep_naming_their_reason() {
    let report = step_report();
    let n = names(&report);
    for (source, must_mention) in [
        (".meas tran a MAX V(out) FROM=1m TO=1n", "TO="),
        (
            ".meas tran x TRIG V(out)=1 RISE=2 TARG V(out)=2",
            "occurrence counts",
        ),
        (
            ".meas tran x TRIG V(out)=1 TD=1n TARG V(out)=2",
            "TD= is not supported",
        ),
        (".meas dc x MAX V(out)", "DC measurements are not supported"),
        (".meas tran x FIND V(out) AT=2.5", "V(out)=2.5"),
        (".meas tran x INTEGRATE vdb(out)", "area under dB"),
        (
            ".meas ac x MAX vm(out) FROM=2k TO=1k",
            "ends before it starts",
        ),
        (
            ".meas tran x INTEGRATE V(out) FROM=1m TO=2m extra",
            "one signal",
        ),
        (".meas tran x PARAM='1' FROM=1m", "window"),
    ] {
        let error: String = parse_meas(source, &n)
            .err()
            .unwrap_or_else(|| panic!("'{source}' was accepted"));
        assert!(
            error.contains(must_mention),
            "'{source}' must mention '{must_mention}', got: {error}"
        );
    }
}

/// An unsupported keyword names the supported set, including the window.
#[test]
fn an_unsupported_form_lists_what_is_supported() {
    let error = parse_meas(".meas tran x FLUX V(out)", &["0", "out"]).unwrap_err();
    for expected in [
        "MAX",
        "MIN",
        "AVG",
        "RMS",
        "PP",
        "INTEGRATE",
        "FIND-AT",
        "PARAM",
        "ASSERT",
        "FROM=",
    ] {
        assert!(
            error.contains(expected),
            "'{expected}' missing from: {error}"
        );
    }
}

/// A hand-built `MeasResult { value: NaN }` only proves the serialiser works.
/// The production path is `MeasResult::absent()`, reached from `eval_ac` when a
/// record has holes; reverting *it* to `value: 0.0` left every other test in this
/// file green, so nothing here held the line. This one runs the real deck.
#[test]
fn the_production_path_marks_a_missing_sample_absent_and_never_zero() {
    // `mid` is clamped by an ideal 0 V AC source: a zero phasor, so its phase
    // does not exist. `vp(mid)` over that record must come back absent.
    let deck = "\
V1 in 0 DC 1 AC 1
R1 in mid 1k
V2 mid 0 DC 0 AC 0
.ac 1 100 3
.meas ac pmax MAX vp(mid)
.meas ac vmax MAX vm(mid)
";
    let sch = parse(deck).expect("deck parses");
    let dc = solve_dc(&sch).expect("DC solves");
    let rows: Vec<Vec<Cx>> = [100.0, 1000.0, 10000.0]
        .iter()
        .map(|f| solve_ac(&sch, *f, &dc).expect("AC solves").node_voltages)
        .collect();
    let names: Vec<&str> = sch.nets.iter().map(|n| n.name.as_str()).collect();
    let specs = parse_meas(deck, &names).expect("measurements parse");
    let results = eval_ac(&specs, &[100.0, 1000.0, 10000.0], &rows);
    let phase = results
        .iter()
        .find(|r| r.name == "pmax")
        .expect("pmax is in the set");
    assert!(
        !phase.ok,
        "an undefined phase is not a measurement: {phase:?}"
    );
    assert!(
        phase.value.is_nan(),
        "an absent measurement must carry no number, never a 0.0: {phase:?}"
    );
    let reason = phase.error.as_deref().unwrap_or_default();
    assert!(
        reason.contains("no response") && reason.contains("Hz"),
        "the reason must name the hole in the record: {reason}"
    );
    // A magnitude over the same node is a real reading, and it still answers.
    let magnitude = results
        .iter()
        .find(|r| r.name == "vmax")
        .expect("vmax is in the set");
    assert!(
        magnitude.ok,
        "0 V is a magnitude, not a hole: {magnitude:?}"
    );
    assert!(
        (magnitude.value - 0.0).abs() < 1e-12,
        "the clamped node really is 0 V: {magnitude:?}"
    );
}
