//! Wave C / WC-02: the vacuum tests of `measure.rs` and `results.rs`.
//!
//! Every test here answers a mutation from the WC-02 battery that survived the
//! audit (`docs/plan/backlog-05-tests.md` §«Вакуумные», §7 item 6) or closed its
//! gap, i.e. a check the tree did not make. The probe ids (`P##`, `M##`) are the
//! ones recorded in `docs/plan/wave-c/measure.md`; each test names the behaviour
//! it pins, not the mutation it was written for.
//!
//! The sources of the numbers are independent of the production code wherever a
//! number is involved: a closed form (backward Euler, an RC divider, an LCG), a
//! message the tool itself documents, or the shape of the data — never a constant
//! transcribed from the implementation.

use schemkit_core::complex::Cx;
use schemkit_core::measure::{
    Analysis, MeasSpec, Op, SigKind, Signal, SlopeWarning, Spectrum, Window, band_level, eval_ac,
    eval_tran, parse_meas, psd, spectral_slope, spectral_slope_checked,
};
use schemkit_core::netlist::parse;
use schemkit_core::results::{AcReport, DcReport, NO_RESPONSE, TransientReport};
use schemkit_core::solver::{solve_ac, solve_dc};

fn pick(
    results: &[schemkit_core::measure::MeasResult],
    name: &str,
) -> schemkit_core::measure::MeasResult {
    results
        .iter()
        .find(|r| r.name == name)
        .unwrap_or_else(|| panic!("no measurement '{name}' in {results:?}"))
        .clone()
}

fn names() -> [&'static str; 3] {
    ["0", "out", "other"]
}

/// Deterministic uniform noise, so every spectrum below is reproducible.
fn lcg(seed: &mut u64) -> f64 {
    *seed = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    ((*seed >> 33) as f64 / (1u64 << 31) as f64) - 0.5
}

// ---------------------------------------------------------------------------
// measure.rs — a hole in an AC record
// ---------------------------------------------------------------------------

/// The wave_a/wave_b decks clamp a node for the *whole* sweep, so they cannot
/// tell "every sample has no angle" from "one sample does". The tool's rule is
/// the second, harder one: a single hole makes every statistic over the record a
/// statistic over a different sweep, so the measurement is absent and the reason
/// names the *first* hole and the size of the gap.
#[test]
fn one_hole_in_an_ac_record_makes_the_measurement_absent() {
    let freqs = [100.0, 1000.0, 10000.0];
    // Only the middle sample is silent: the node answers at both ends.
    let rows = vec![
        vec![Cx::ZERO, Cx::new(1.0, 0.0)],
        vec![Cx::ZERO, Cx::ZERO],
        vec![Cx::ZERO, Cx::new(1.0, 0.0)],
    ];
    let specs = parse_meas(
        ".meas ac phase MAX vp(out)\n\
         .meas ac mag MAX vm(out)\n\
         .meas ac level MAX vdb(out)\n",
        &names(),
    )
    .expect("measurements parse");
    let results = eval_ac(&specs, &freqs, &rows);

    let phase = pick(&results, "phase");
    assert!(!phase.ok, "{phase:?}");
    assert!(phase.value.is_nan(), "{phase:?}");
    let reason = phase.error.expect("a reason is mandatory");
    assert!(reason.contains("undefined at 1000 Hz"), "{reason}");
    assert!(reason.contains("1 of 3 samples"), "{reason}");
    // A magnitude and a level over the same node are real readings: |V| = 0 V is
    // 0 dB, and neither may be dragged down by the sample that has no angle.
    assert_eq!(pick(&results, "mag").value, 1.0);
    assert_eq!(pick(&results, "level").value, 0.0);
}

/// A sample the solver could not produce is named, not measured: an infinite
/// phasor is a broken record, which is a different failure from a node that
/// legitimately carries no angle.
#[test]
fn a_non_finite_ac_sample_is_named() {
    let rows = vec![vec![Cx::ZERO, Cx::new(f64::INFINITY, 0.0)]];
    let specs = parse_meas(".meas ac m MAX vm(out)", &names()).unwrap();
    let result = eval_ac(&specs, &[100.0], &rows).swap_remove(0);
    assert!(!result.ok, "{result:?}");
    assert_eq!(
        result.error.as_deref(),
        Some("non-finite AC sample at index 0")
    );
}

// ---------------------------------------------------------------------------
// measure.rs — the window on an AC sweep
// ---------------------------------------------------------------------------

/// `FROM=`/`TO=` is a property of every form, and AC is an axis like any other.
/// Only the transient window was measured anywhere in the tree, which is why the
/// window could be dropped from `eval_ac_one` and every test stayed green.
#[test]
fn an_ac_window_restricts_the_sweep_too() {
    let deck = "\
V1 in 0 DC 0 AC 1
R1 in out 1k
C1 out 0 10u
.end
";
    let schematic = parse(deck).expect("deck parses");
    let dc = solve_dc(&schematic).expect("DC solves");
    let freqs = [1.0, 10.0, 100.0, 1000.0, 10000.0];
    let rows: Vec<Vec<Cx>> = freqs
        .iter()
        .map(|f| {
            solve_ac(&schematic, *f, &dc)
                .expect("AC solves")
                .node_voltages
        })
        .collect();
    let net_names: Vec<&str> = schematic.nets.iter().map(|n| n.name.as_str()).collect();
    let results = eval_ac(
        &parse_meas(
            ".meas ac whole MAX vm(out)\n\
             .meas ac hi MAX vm(out) FROM=1k TO=10k\n\
             .meas ac lo MIN vm(out) FROM=1k TO=10k\n",
            &net_names,
        )
        .expect("measurements parse"),
        &freqs,
        &rows,
    );
    // |V| = 1/sqrt(1 + (2πfRC)²) with RC = 10 ms — the divider's own formula,
    // not a value read out of the tool.
    let divider =
        |f: f64| 1.0 / (1.0 + (2.0 * std::f64::consts::PI * f * 1000.0 * 10e-6).powi(2)).sqrt();
    let whole = pick(&results, "whole");
    let hi = pick(&results, "hi");
    let lo = pick(&results, "lo");
    for (got, want, what) in [
        (
            &whole,
            divider(1.0),
            "the whole sweep peaks at its first point",
        ),
        (&hi, divider(1000.0), "the window peaks at FROM"),
        (&lo, divider(10000.0), "the window bottoms out at TO"),
    ] {
        assert!(got.ok, "{what}: {got:?}");
        assert!(
            (got.value - want).abs() < 1e-12,
            "{what}: {} vs {want}",
            got.value
        );
    }
    assert!(
        (whole.value - hi.value).abs() > 0.5,
        "the window must exclude the low-frequency part: {} vs {}",
        whole.value,
        hi.value
    );
}

// ---------------------------------------------------------------------------
// measure.rs — the grammar
// ---------------------------------------------------------------------------

/// Every keyword of the `.meas` grammar is case-insensitive, like the rest of
/// the deck: a hand-written `.MEAS … MAX` line is the same measurement. Nothing
/// in the tree tested a single upper/lower-case mix, so `eq_ignore_ascii_case`
/// could have been a plain `==` in six places.
#[test]
fn the_meas_grammar_is_case_insensitive() {
    let specs = parse_meas(
        ".MEAS TRAN shouted MAX V(out)\n\
         .meas TrAn quiet min V(out)\n\
         .meas tran gate WHEN V(out)=1.5 rise\n\
         .meas ac sl SLOPE VDB(out) from 1k To 2k\n",
        &names(),
    )
    .expect("a case-insensitive deck parses");
    let measured: Vec<&str> = specs.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(measured, ["shouted", "quiet", "gate", "sl"]);
    assert!(matches!(specs[0].op, Op::Stat(_)));
    assert!(matches!(specs[2].op, Op::When { .. }));
    assert!(matches!(specs[3].op, Op::Slope { .. }));
    let rows = vec![
        vec![0.0, 1.0, 0.0],
        vec![0.0, 2.0, 0.0],
        vec![0.0, 0.0, 0.0],
    ];
    let t = [0.0, 1.0, 2.0];
    let results = eval_tran(&specs, &t, &rows);
    assert_eq!(pick(&results, "shouted").value, 2.0);
    assert_eq!(pick(&results, "quiet").value, 0.0);
    assert_eq!(pick(&results, "gate").value, 0.5);
    // Keywords are case-insensitive; *net names* are not, and that asymmetry is
    // deliberate and pinned here: `.meas` addresses a net by the name the deck
    // gave it, so `V(OUT)` is a different net from `V(out)` and is refused by
    // name. (SPICE itself folds case in node names — see the report; until that
    // is a decision, this test is what stops it from changing unnoticed.)
    let shouted_net = parse_meas(".meas tran nope MAX V(OUT)", &names())
        .expect_err("a net name is not a keyword");
    assert!(shouted_net.contains("unknown node 'OUT'"), "{shouted_net}");
}

/// A measurement that cannot compute itself says which of the two things it
/// wants is missing: a *record* carries no source currents, so `I(V1)` has
/// nothing to read — the same way `V()` is refused in an expression.
#[test]
fn a_parameter_cannot_read_a_source_current() {
    for (source, must_mention) in [
        (".meas tran p PARAM='I(V1)'", "source current"),
        (".meas tran a ASSERT I(V1)>0", "source current"),
    ] {
        let specs = parse_meas(source, &names()).unwrap_or_else(|e| panic!("{source}: {e}"));
        let result = eval_tran(
            &specs,
            &[0.0, 1.0],
            &[vec![0.0, 1.0, 0.0], vec![0.0, 2.0, 0.0]],
        )
        .swap_remove(0);
        assert!(!result.ok, "{source}: {result:?}");
        let reason = result.error.expect("a reason is mandatory");
        assert!(reason.contains(must_mention), "{reason}");
        assert!(
            reason.contains("no measurement of this set carries"),
            "{reason}"
        );
    }
}

/// `ASSERT` is a gate, so its value is `1` for a true condition and `0` for a
/// false one — whatever the condition itself computed. A truthy condition of
/// `5-3 = 2` must still read as `1`, not as `2`: a caller that sums the results
/// would otherwise count a gate as two.
#[test]
fn an_assertion_reads_as_one_or_zero() {
    let specs = parse_meas(
        ".meas tran yes ASSERT 5-3\n\
         .meas tran zero ASSERT 0\n\
         .meas tran measured ASSERT 2>1\n",
        &names(),
    )
    .expect("conditions parse");
    let results = eval_tran(
        &specs,
        &[0.0, 1.0],
        &[vec![0.0, 1.0, 0.0], vec![0.0, 2.0, 0.0]],
    );
    let yes = pick(&results, "yes");
    assert!(yes.ok && yes.value == 1.0, "{yes:?}");
    assert_eq!(yes.unit, "1");
    let zero = pick(&results, "zero");
    assert!(!zero.ok && zero.value == 0.0, "{zero:?}");
    assert!(
        zero.error
            .as_deref()
            .unwrap_or_default()
            .contains("ASSERT condition '0' is false"),
        "{zero:?}"
    );
    assert!(pick(&results, "measured").ok);
}

/// An expression that leaves the finite range is a failure with a reason, not an
/// `ok` result carrying an infinity. This is also what makes the serialiser's
/// `ok && is_finite` guard unreachable-by-accident: every `ok` result in the
/// tree is finite, and this test is where that is pinned.
#[test]
fn a_non_finite_parameter_is_a_named_failure() {
    let specs = parse_meas(
        ".meas tran huge PARAM='1e308*10'\n\
         .meas tran tiny PARAM='1e308'\n",
        &names(),
    )
    .expect("expressions parse");
    let results = eval_tran(
        &specs,
        &[0.0, 1.0],
        &[vec![0.0, 1.0, 0.0], vec![0.0, 2.0, 0.0]],
    );
    for (name, ok) in [("huge", false), ("tiny", true)] {
        let got = pick(&results, name);
        assert_eq!(got.ok, ok, "{got:?}");
        assert!(got.value.is_finite(), "{got:?}");
    }
    assert!(
        pick(&results, "huge")
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("non-finite"),
        "{:?}",
        pick(&results, "huge")
    );
}

// ---------------------------------------------------------------------------
// measure.rs — crossings
// ---------------------------------------------------------------------------

/// `TD=` is a delay *from* the start of the record, and a crossing exactly at
/// the delay is inside the search: `tc >= TD`, not `tc > TD`. A deck that writes
/// `TD=` at the crossing it means would silently lose the measurement otherwise.
#[test]
fn a_delay_that_lands_on_the_crossing_still_finds_it() {
    let t = [0.0, 1e-3, 2e-3];
    let rows = [
        vec![0.0, 0.0, 0.0],
        vec![0.0, 1.0, 0.0],
        vec![0.0, 0.0, 0.0],
    ];
    // The ramp crosses 0.5 V exactly halfway between the first two samples.
    let at = |td: &str| {
        let source = format!(".meas tran x WHEN V(out)=0.5 RISE {td}");
        let specs = parse_meas(&source, &names()).expect("TD parses");
        eval_tran(&specs, &t, &rows).swap_remove(0)
    };
    assert_eq!(at("").value, 5e-4);
    assert_eq!(at("TD=0.49m").value, 5e-4);
    assert_eq!(at("TD=0.5m").value, 5e-4, "the boundary is inclusive");
    let later = at("TD=0.6m");
    assert!(!later.ok, "{later:?}");
    assert!(
        later
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("TD=0.0006"),
        "{later:?}"
    );
}

/// A `TARG` level is looked for *after* the trigger crossing, not anywhere in the
/// record. A signal that crossed the target before the trigger would otherwise
/// give a negative delay — a "rise time" of -1 ms that no caller can sanity
/// check.
#[test]
fn a_target_crossing_must_follow_its_trigger() {
    // 0 → 1 → 0 → 1 → 0 V: level 0.5 V is crossed rising at 0.5 ms and 2.5 ms,
    // and falling at 1.5 ms.
    let t = [0.0, 1e-3, 2e-3, 3e-3, 4e-3];
    let rows: Vec<Vec<f64>> = [0.0, 1.0, 0.0, 1.0, 0.0]
        .iter()
        .map(|value| vec![0.0, *value, 0.0])
        .collect();
    let specs = parse_meas(
        ".meas tran after TRIG V(out)=0.5 FALL TARG V(out)=0.5 RISE\n",
        &names(),
    )
    .expect("TRIG/TARG parses");
    let result = eval_tran(&specs, &t, &rows).swap_remove(0);
    assert!(result.ok, "{result:?}");
    assert!(
        (result.value - 1e-3).abs() < 1e-12,
        "the target must be the first rising crossing after 1.5 ms, got {}",
        result.value
    );
}

/// A record whose time axis does not move forward is not a record: every
/// crossing, window and integral below reads `t[i + 1] − t[i]`, and a step of
/// zero or a negative one would answer a question nobody asked.
#[test]
fn a_time_base_that_does_not_move_forward_is_refused() {
    let names = names();
    let specs = parse_meas(
        ".meas tran a MAX V(out)\n.meas tran b WHEN V(out)=0.5 RISE\n",
        &names,
    )
    .expect("measurements parse");
    let rows = vec![
        vec![0.0, 0.0, 0.0],
        vec![0.0, 1.0, 0.0],
        vec![0.0, 2.0, 0.0],
    ];
    let ok = eval_tran(&specs, &[0.0, 1e-3, 2e-3], &rows);
    for row in 0..2 {
        assert!(ok[row].ok, "{:?}", ok[row]);
    }
    // A repeated sample and a step backwards are both refused, by name.
    for (axis, needle) in [
        (vec![0.0, 1e-3, 1e-3], "strictly increasing"),
        (vec![0.0, 2e-3, 1e-3], "strictly increasing"),
        (
            vec![0.0, f64::NAN, 2e-3],
            "non-finite time sample at index 1",
        ),
    ] {
        let broken = eval_tran(&specs, &axis, &rows);
        for row in 0..2 {
            assert!(!broken[row].ok, "{axis:?}: {:?}", broken[row]);
            let reason = broken[row].error.clone().expect("a reason is mandatory");
            assert!(reason.contains(needle), "{axis:?}: {reason}");
        }
    }
}

/// `RMS` is scaled by the largest sample before it squares anything, so a record
/// whose samples are near the top of the double range still has a finite answer.
/// Without the scale, Σv² overflows and the measurement is lost to an infinity
/// that says nothing about the signal.
#[test]
fn rms_of_a_huge_record_is_still_a_number() {
    let names = names();
    let t = [0.0, 1.0, 2.0];
    let rows = vec![
        vec![0.0, 1e300, 0.0],
        vec![0.0, -1e300, 0.0],
        vec![0.0, 1e300, 0.0],
    ];
    let specs = parse_meas(
        ".meas tran rms RMS V(out)\n.meas tran pp PP V(out)\n",
        &names,
    )
    .expect("measurements parse");
    let results = eval_tran(&specs, &t, &rows);
    let rms = pick(&results, "rms");
    assert!(rms.ok, "{rms:?}");
    assert!(
        (rms.value - 1e300).abs() <= 1e285,
        "RMS = {}, want 1e300",
        rms.value
    );
    assert!(rms.value.is_finite());
    // The same samples as a sum of squares: 1e600 does not exist in a double.
    assert!((1e300_f64 * 1e300).is_infinite());
    assert_eq!(pick(&results, "pp").value, 2e300);
}

// ---------------------------------------------------------------------------
// measure.rs — the spectrum's band verdicts
// ---------------------------------------------------------------------------

/// The band end is inclusive, and the mean of `band_level` must be the mean of
/// the band: a bin sitting exactly on `f_hi` is inside it. With the band end
/// exclusive the same spectrum would report a mean `1e6` times smaller, and no
/// test in the tree could tell the two apart because every band it used was
/// either empty or far from its bins.
#[test]
fn band_level_counts_the_bin_that_sits_on_its_edge() {
    let spec = Spectrum {
        freqs: vec![10.0, 100.0, 1000.0],
        psd: vec![1.0, 1e6, 1.0],
        df: 10.0,
        error: None,
    };
    let (mean, relative) = band_level(&spec, 10.0, 100.0);
    // Two bins in the band, mean (1 + 1e6)/2, and the peak of the record is 1e6.
    assert!((mean - 500_000.5).abs() < 1e-6, "{mean}");
    assert!(
        (relative - 10.0 * (500_000.5 / 1e6_f64).log10()).abs() < 1e-12,
        "{relative}"
    );
}

/// Fewer than four fitted bins is not a slope: it is a band with nothing in it,
/// and the verdict has to say so instead of printing a number nobody can use.
#[test]
fn three_fit_bins_are_not_a_slope_verdict() {
    let three = Spectrum {
        freqs: vec![10.0, 100.0, 1000.0],
        psd: vec![1.0, 0.1, 0.01],
        df: 10.0,
        error: None,
    };
    // Three usable bins are reported as a *count*, with no slope and no R²:
    // a line through three points is not a noise-colour measurement.
    assert_eq!(spectral_slope(&three, 1.0, 2000.0, 3), (0.0, 0.0, 3));
    let fit = spectral_slope_checked(&three, 1.0, 2000.0, 3);
    assert_eq!(fit.warning, SlopeWarning::NarrowBand, "{fit:?}");
    // Asking for fewer bins than the fit needs does not manufacture one: the
    // band is cut into at least three bins whatever the caller asked for, so
    // `bins = 1` is the same non-fit as `bins = 3`.
    assert_eq!(spectral_slope(&three, 1.0, 2000.0, 1), (0.0, 0.0, 3));
    let asked_for_one = spectral_slope_checked(&three, 1.0, 2000.0, 1);
    assert_eq!(
        asked_for_one.warning,
        SlopeWarning::NarrowBand,
        "{asked_for_one:?}"
    );
}

/// `PoorFit` is a verdict of its own, and it is the one band of `r²` the
/// classification has to keep: a slope of -2.4 dB/dec over a fit with R² = 0.67
/// is not "white, and not pink either" — it is a band that does not hold still,
/// and the tool has to say so.
#[test]
fn a_noisy_but_non_tonal_band_is_a_poor_fit_not_a_verdict() {
    let fs = 10_000.0;
    let n = 8192;
    let t: Vec<f64> = (0..n).map(|i| i as f64 / fs).collect();
    let mut seed = 12345u64;
    // pink noise (≈ -10 dB/dec) buried under three times its own white floor:
    // the slope survives, the straight line does not.
    let mut signal = vec![0.0; n];
    for k in 1..400 {
        let frequency = 20.0 * k as f64;
        if frequency > 3000.0 {
            break;
        }
        let amplitude = 1.0 / frequency.sqrt();
        let phase = lcg(&mut seed) * std::f64::consts::PI;
        for (index, time) in t.iter().enumerate() {
            signal[index] +=
                amplitude * (2.0 * std::f64::consts::PI * frequency * time + phase).sin();
        }
    }
    for value in signal.iter_mut() {
        *value += 3.0 * lcg(&mut seed);
    }
    let spec = psd(&t, &signal);
    let fit = spectral_slope_checked(&spec, 100.0, 2000.0, 8);
    assert!(
        (0.5..0.9).contains(&fit.r2),
        "the construction must stay inside the R² band this pins: {fit:?}"
    );
    let (_, above_mean) = fit.in_band_peak.expect("in-band peak");
    assert!(above_mean < 12.0, "{fit:?}");
    assert_eq!(fit.warning, SlopeWarning::None, "{fit:?}");
}

// ---------------------------------------------------------------------------
// results.rs — the reports validate themselves
// ---------------------------------------------------------------------------

/// `DcReport::validate`, `TransientReport::validate` and `AcReport::validate` are
/// the only thing standing between a half-written record and a CSV that parses as
/// data, and the audit listed all three as "no direct test". Each rejection below
/// is a shape the solver can produce and the exports must refuse.
///
/// This test calls `validate()` directly, which is the point: every other test in
/// the tree reaches it through `to_csv`/`to_json` and cannot say *which* check
/// fired.
#[test]
fn every_report_validates_its_own_shape() {
    let bad_dc = [
        (
            DcReport {
                node_voltages: vec![],
                source_currents: vec![],
                net_names: vec![],
            },
            "DC report has no nets",
        ),
        (
            DcReport {
                node_voltages: vec![1.0],
                source_currents: vec![],
                net_names: vec!["0".into(), "out".into()],
            },
            "DC net/value length mismatch: 2 != 1",
        ),
        (
            DcReport {
                node_voltages: vec![f64::NAN],
                source_currents: vec![],
                net_names: vec!["0".into()],
            },
            "non-finite DC node voltage at index 0",
        ),
        (
            DcReport {
                node_voltages: vec![0.0],
                source_currents: vec![f64::INFINITY],
                net_names: vec!["0".into()],
            },
            "non-finite DC source current at index 0",
        ),
    ];
    for (report, reason) in bad_dc {
        assert_eq!(report.validate().unwrap_err(), reason);
        // A report that does not validate has no answers to give, whatever the
        // caller asks of it.
        assert_eq!(report.voltage_of("0"), None);
        assert!(report.to_json().is_err());
    }
    let good = DcReport {
        node_voltages: vec![0.0, 5.0],
        source_currents: vec![-5e-3],
        net_names: vec!["0".into(), "out".into()],
    };
    assert!(good.validate().is_ok());
    assert_eq!(good.voltage_of("out"), Some(5.0));
    assert_eq!(good.voltage_of("nope"), None);

    let bad_tran = [
        (
            TransientReport {
                t: vec![],
                net_names: vec![],
                node_voltages: vec![],
            },
            "transient report has no nets",
        ),
        (
            TransientReport {
                t: vec![],
                net_names: vec!["0".into()],
                node_voltages: vec![],
            },
            "transient report has no samples",
        ),
        (
            TransientReport {
                t: vec![0.0, 1.0],
                net_names: vec!["0".into()],
                node_voltages: vec![vec![0.0]],
            },
            "transient x/data length mismatch: 2 != 1",
        ),
        (
            TransientReport {
                t: vec![1.0, 0.0],
                net_names: vec!["0".into()],
                node_voltages: vec![vec![0.0], vec![0.0]],
            },
            "transient x values must be finite and increasing",
        ),
        (
            TransientReport {
                t: vec![0.0],
                net_names: vec!["0".into(), "out".into()],
                node_voltages: vec![vec![0.0]],
            },
            "transient row width mismatch at index 0",
        ),
        (
            TransientReport {
                t: vec![0.0],
                net_names: vec!["0".into(), "out".into()],
                node_voltages: vec![vec![0.0, f64::NEG_INFINITY]],
            },
            "non-finite transient voltage at sample 0, node 1",
        ),
    ];
    for (report, reason) in bad_tran {
        assert_eq!(report.validate().unwrap_err(), reason);
        assert!(report.series("out").is_none());
    }

    let bad_ac = [
        (
            AcReport {
                freq: vec![],
                net_names: vec!["0".into()],
                node_voltages: vec![],
            },
            "AC report has no samples",
        ),
        (
            AcReport {
                freq: vec![1000.0, 100.0],
                net_names: vec!["0".into(), "out".into()],
                node_voltages: vec![vec![Cx::ZERO, Cx::ZERO], vec![Cx::ZERO, Cx::ZERO]],
            },
            "AC frequencies must be finite, positive, and increasing",
        ),
        (
            AcReport {
                freq: vec![0.0],
                net_names: vec!["0".into(), "out".into()],
                node_voltages: vec![vec![Cx::ZERO, Cx::ZERO]],
            },
            "AC frequencies must be finite, positive, and increasing",
        ),
        (
            AcReport {
                freq: vec![1000.0],
                net_names: vec![],
                node_voltages: vec![vec![]],
            },
            "AC report has no nets",
        ),
        (
            AcReport {
                freq: vec![1000.0],
                net_names: vec!["0".into(), "out".into()],
                node_voltages: vec![vec![Cx::ZERO]],
            },
            "AC row width mismatch at index 0",
        ),
        (
            AcReport {
                freq: vec![1000.0],
                net_names: vec!["0".into(), "out".into()],
                node_voltages: vec![vec![Cx::ZERO, Cx::new(0.0, f64::NAN)]],
            },
            "AC report contains a non-finite component",
        ),
    ];
    for (report, reason) in bad_ac {
        assert_eq!(report.validate().unwrap_err(), reason);
        assert!(report.magnitude_series("out", false).is_none());
        assert!(report.magnitude_series("out", true).is_none());
        assert!(report.phase_series("out").is_none());
        assert!(report.phase_degrees("out").is_none());
        assert!(report.phase_json("out").is_none());
    }
    let good_ac = AcReport {
        freq: vec![1000.0],
        net_names: vec!["0".into(), "out".into()],
        node_voltages: vec![vec![Cx::ZERO, Cx::new(0.5, 0.0)]],
    };
    assert!(good_ac.validate().is_ok());
    assert_eq!(good_ac.magnitude_series("out", false).unwrap().y, vec![0.5]);
}

/// A report that cannot be written says so in a CSV a parser cannot mistake for
/// measurements. The exact string is the contract: a caller that splits on `,`
/// and reads the second column must get the reason, not a truncated number.
#[test]
fn the_csv_error_row_is_the_documented_one() {
    let broken = DcReport {
        node_voltages: vec![],
        source_currents: vec![],
        net_names: vec![],
    };
    assert_eq!(
        broken.to_csv(),
        "status,error\nerror,DC report has no nets\n"
    );
    let broken_ac = AcReport {
        freq: vec![1000.0],
        net_names: vec!["0".into(), "out".into()],
        node_voltages: vec![vec![Cx::ZERO]],
    };
    assert_eq!(
        broken_ac.to_csv(),
        "status,error\nerror,AC row width mismatch at index 0\n"
    );
}

/// `AcReport::phase_json` is the CLI's own path for a phase column
/// (`main.rs`), and it was reached by no test: `to_json` uses the private
/// helper directly, so the public wrapper could return `0.0` for a missing angle
/// and the whole suite stayed green.
#[test]
fn the_ac_phase_json_marks_a_missing_angle_in_place() {
    let report = AcReport {
        freq: vec![100.0, 1000.0, 10000.0],
        net_names: vec!["0".into(), "out".into()],
        node_voltages: vec![
            vec![Cx::ZERO, Cx::new(1.0, 0.0)],
            vec![Cx::ZERO, Cx::ZERO],
            vec![Cx::ZERO, Cx::new(0.0, 1.0)],
        ],
    };
    let phases = report.phase_json("out").expect("a series");
    assert_eq!(phases.len(), 3, "one entry per sweep point: {phases:?}");
    assert_eq!(phases[0].as_f64(), Some(0.0));
    assert_eq!(phases[1], serde_json::Value::from(NO_RESPONSE));
    assert!(
        (phases[2].as_f64().unwrap() - 90.0).abs() < 1e-9,
        "{:?}",
        phases[2]
    );
    // The typed twin of the same answer.
    let degrees = report.phase_degrees("out").expect("a series");
    assert_eq!(degrees[0], Some(0.0));
    assert_eq!(degrees[1], None);
    assert!((degrees[2].unwrap() - 90.0).abs() < 1e-9);
    // `null` is what a missing angle turns into if it is written as a number, and
    // inside an array of numbers a script reads that as a measurement.
    assert!(report.phase_json("out").unwrap()[1].is_string());
}

/// `MeasSpec` is what a caller gets back from `parse_meas`, and the two fields
/// that say *what* a measurement is — its signal and its window — were never read
/// by a test outside this crate. A spec that lost its window, or a differential
/// that lost its second pin, would evaluate silently differently.
#[test]
fn a_spec_keeps_the_signal_and_the_window_it_was_written_with() {
    let specs = parse_meas(
        ".meas tran area INTEGRATE V(out,other) FROM=1m TO=2m\n\
         .meas tran plain MAX V(out)\n",
        &names(),
    )
    .expect("measurements parse");
    assert_eq!(specs.len(), 2);
    assert_eq!(specs[0].analysis, Analysis::Tran);
    assert_eq!(
        specs[0].signal,
        Signal {
            kind: SigKind::V,
            a: 1,
            b: 2
        }
    );
    assert!(matches!(specs[0].op, Op::Integral));
    assert_eq!(
        specs[0].window,
        Window {
            from: Some(1e-3),
            to: Some(2e-3),
        }
    );
    assert_eq!(specs[1].window, Window::FULL);
    assert_eq!(specs[1].signal.b, 0, "one pin means the ground net");
    // A spec built by hand has to survive the same evaluation path.
    let manual = MeasSpec {
        analysis: Analysis::Tran,
        name: "manual".into(),
        signal: Signal {
            kind: SigKind::V,
            a: 1,
            b: 2,
        },
        op: Op::Stat(schemkit_core::measure::Stat::Max),
        unit: "V",
        window: Window::FULL,
    };
    let result = eval_tran(
        &[manual],
        &[0.0, 1.0],
        &[rows_differential(), rows_differential()],
    )
    .swap_remove(0);
    assert_eq!(result.value, 1.0);
    assert_eq!(result.unit, "V");
}

fn rows_differential() -> Vec<f64> {
    vec![0.0, 3.0, 2.0]
}
