//! Wave B of `docs/PLAN-next-mission.md`, netlist-frontend zone.
//!
//! * WB-10 (02:O-04) — `.options` is accepted in silence; decision 02:Q-07 (a).
//! * WB-04 (02:O-05/O-06) — unknown instance parameter, `.param` scope; 02:Q-03 (b).
//! * WB-02 (02:O-10) — transient waveforms without `WAVE`; decision 02:Q-04 (a).
//! * WB-03 (02:O-08) — `--netlist-out` writes only components; 02:Q-06 (deck).

use schemkit_core::netlist::{load_text, to_deck};
use schemkit_core::schematic::{Component, SourceWaveform};
use schemkit_core::solve_transient;

fn loaded(deck: &str) -> schemkit_core::netlist::Loaded {
    load_text(deck, None, &[]).expect("deck must load")
}

fn diags(deck: &str) -> Vec<String> {
    loaded(deck).diagnostics
}

// ---------------------------------------------------------------------------
// WB-10 — `.options` must not be silent (02:O-04, decision 02:Q-07 variant a)
// ---------------------------------------------------------------------------

#[test]
fn options_is_reported_as_recognised_but_not_implemented() {
    let d = diags(".options reltol=1e-3 temp=50 method=gear\nV1 in 0 DC 1\nR1 in 0 1k\n");
    let line = d
        .iter()
        .find(|m| m.contains("'.options' is recognized but not implemented"))
        .unwrap_or_else(|| panic!("no '.options' notice in {d:?}"));
    // The keys that would change the solver's answer have to be named, not just
    // the directive: `reltol=1e-3` in a deck changes the result.
    for key in ["reltol=1e-3", "temp=50", "method=gear"] {
        assert!(line.contains(key), "'{line}' must name {key}");
    }
}

#[test]
fn the_singular_option_spelling_is_reported_as_well() {
    let d = diags(".option temp=50\nV1 in 0 DC 1\nR1 in 0 1k\n");
    assert!(
        d.iter()
            .any(|m| m.contains("'.option' is recognized but not implemented")),
        "{d:?}"
    );
}

// ---------------------------------------------------------------------------
// WB-04 — subcircuit parameters (02:O-05 unknown parameter, 02:O-06 `.param`
// scope; decision 02:Q-03 variant b: deck-wide plus a warning)
// ---------------------------------------------------------------------------

#[test]
fn an_undeclared_instance_parameter_is_refused() {
    let deck = ".subckt amp in out\nE1 out 0 in 0 3\nR1 out 0 1k\n.ends\n\
                V1 in 0 DC 4\nX1 in out amp g=2\n";
    let err = load_text(deck, None, &[]).expect_err("g is not declared in amp");
    assert!(
        err.contains('g'),
        "the error must name the parameter: {err}"
    );
    assert!(
        err.contains("X1"),
        "the error must name the instance: {err}"
    );
}

#[test]
fn every_undeclared_instance_parameter_is_named_at_once() {
    let deck = ".subckt amp in out\nR1 out 0 1k\n.ends\n\
                V1 in 0 DC 1\nX1 in out amp g=2 h=3\n";
    let err = load_text(deck, None, &[]).expect_err("g and h are not declared");
    assert!(err.contains('g') && err.contains('h'), "{err}");
}

#[test]
fn a_formal_parameter_of_the_subcircuit_is_still_accepted() {
    let deck = ".subckt amp in out rl=4k\nR1 out in rl\n.ends\n\
                V1 in 0 DC 4\nX1 in out amp rl=1k\nR2 out 0 1k\n";
    let l = loaded(deck);
    assert!(
        !l.diagnostics
            .iter()
            .any(|m| m.contains("unknown parameter")),
        "{:?}",
        l.diagnostics
    );
    assert!(l.text.contains("R1__X1 out in 1k"), "{}", l.text);
}

#[test]
fn a_param_inside_a_subckt_warns_and_still_applies_deck_wide() {
    let deck = ".subckt amp in out\n.param rb=1k\nR1 out in rb\n.ends\n\
                V1 a 0 DC 1\nR2 a b 1k\nR3 b 0 rb\nX1 a c amp\nR4 c 0 1k\n";
    let l = loaded(deck);
    let w = l
        .diagnostics
        .iter()
        .find(|m| m.contains("rb"))
        .unwrap_or_else(|| panic!("no warning names 'rb': {:?}", l.diagnostics));
    assert!(w.contains("subcircuit"), "{w}");
    // Decision 02:Q-03 (b): behaviour stays deck-wide, so the top-level
    // `R3 b 0 rb` still resolves. The warning is what makes it honest.
    assert!(l.text.contains("R3 b 0 1k"), "{}", l.text);
}

#[test]
fn a_subckt_param_covered_by_a_formal_does_not_warn() {
    let deck = ".subckt amp in out rl=4k\n.param rl=1k\nR1 out in rl\n.ends\n\
                V1 a 0 DC 4\nX1 a c amp\nR4 c 0 1k\n";
    let l = loaded(deck);
    assert_eq!(l.diagnostics, Vec::<String>::new(), "{:?}", l.diagnostics);
    // The formal keeps winning, exactly as before the fix.
    assert!(l.text.contains("R1__X1 c a 4k"), "{}", l.text);
}

// ---------------------------------------------------------------------------
// WB-02 — transient waveforms in the bare SPICE spelling (02:O-10,
// decision 02:Q-04 (a): both spellings accepted)
// ---------------------------------------------------------------------------

const TRANSIENT_RC: &str = "R1 in out 1k\nC1 out 0 1n\n.end\n";

fn transient_of(spec: &str, bare: bool) -> Vec<Vec<f64>> {
    let src = if bare {
        format!("V1 in 0 {spec}\n{TRANSIENT_RC}")
    } else {
        format!("V1 in 0 DC 0 WAVE {spec}\n{TRANSIENT_RC}")
    };
    let l = loaded(&src);
    assert!(
        !l.diagnostics.iter().any(|m| m.contains("error")),
        "{:?}",
        l.diagnostics
    );
    solve_transient(&l.schematic, 1e-6, 2e-5)
        .unwrap_or_else(|e| panic!("transient failed for '{src}': {e}"))
        .node_voltages
}

const FIVE_FORMS: &[&str] = &[
    "PULSE(0 1 1u 1n 1n 10u 20u)",
    "SINE(0 1 1k 0 0)",
    "PWL(0 0 1m 1)",
    "EXP(0 1 0.5u 2u 3u 1u)",
    "SFFM(0 1 1k 5 100)",
];

#[test]
fn every_transient_waveform_is_accepted_without_the_wave_keyword() {
    for spec in FIVE_FORMS {
        let src = format!("V1 in 0 {spec}\n{TRANSIENT_RC}");
        load_text(&src, None, &[]).unwrap_or_else(|e| panic!("'{src}' must load: {e}"));
    }
}

#[test]
fn the_bare_and_wave_spellings_give_the_same_transient() {
    for spec in FIVE_FORMS {
        let bare = transient_of(spec, true);
        let wave = transient_of(spec, false);
        assert_eq!(bare, wave, "bare and WAVE spellings differ for {spec}");
    }
}

#[test]
fn a_wave_spelling_keeps_working_with_and_without_brackets() {
    for spec in [
        "PULSE 0 1 1u 1n 1n 10u 20u",
        "PULSE(0 1 1u 1n 1n 10u 20u)",
        "SINE 0 1 1k 0 0",
        "SINE(0 1 1k 0 0)",
    ] {
        let src = format!("V1 in 0 DC 0 WAVE {spec}\n{TRANSIENT_RC}");
        load_text(&src, None, &[]).unwrap_or_else(|e| panic!("'{src}' must load: {e}"));
    }
}

#[test]
fn a_bare_waveform_survives_the_serializer() {
    let spec = "SFFM(0 1 1k 5 100)";
    let l = loaded(&format!("V1 in 0 {spec}\n{TRANSIENT_RC}"));
    let text = schemkit_core::netlist::to_netlist(&l.schematic);
    assert!(text.contains("SFFM"), "the waveform was lost: {text}");
    // Reloading the written netlist must give the very same waveform, not a DC
    // source: the values the solver samples have to be identical.
    assert_eq!(
        l.schematic.components,
        loaded(&text).schematic.components,
        "round-trip changed the source"
    );
    // …and the value at t is the waveform, not the (zero) DC field.
    let waves: Vec<SourceWaveform> = l
        .schematic
        .components
        .iter()
        .filter_map(|c| match c {
            Component::VoltageSource { wave, .. } => Some(wave.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(waves.len(), 1, "{:?}", l.schematic.components);
    let analytic = |t: f64| {
        let tau = std::f64::consts::TAU;
        1.0 * (tau * 1e3 * t + 5.0 * (tau * 100.0 * t).sin()).sin()
    };
    // The value the solver samples must be the waveform, not the (zero) DC field.
    let r = solve_transient(&l.schematic, 1e-6, 2e-5).expect("transient");
    let mid = r.node_voltages.len() / 2;
    let t = r.t[mid];
    let v = r.node_voltages[mid][1];
    assert!(
        (v - analytic(t)).abs() < 1e-9,
        "SFFM value at t={t}: solver {v}, closed form {}",
        analytic(t)
    );
}

#[test]
fn an_unsupported_wave_keyword_is_still_a_loud_error() {
    let err = load_text("V1 in 0 SAWTOOTH(0 1 1k)\nR1 in 0 1k\n", None, &[])
        .expect_err("an unknown waveform must not be ignored");
    assert!(err.contains("SAWTOOTH"), "{err}");
}

#[test]
fn the_bare_waveforms_hold_their_own_closed_forms() {
    // Bare-vs-`WAVE` equality cannot catch a mis-mapped *value*: both spellings
    // would be wrong together. So each parsed waveform is pinned to the closed
    // form it claims — which is exactly what the solver samples.
    /// A waveform specification and the closed form it must reproduce.
    type ClosedForm = (&'static str, fn(f64) -> f64);
    let cases: &[ClosedForm] = &[
        ("PULSE(0 1 1u 1n 1n 10u 20u)", |t| {
            if t < 1e-6 {
                return 0.0;
            }
            let tt = (t - 1e-6).rem_euclid(2e-5);
            if tt < 1e-9 {
                tt / 1e-9
            } else if tt < 1e-9 + 1e-5 {
                1.0
            } else if tt < 1e-9 + 1e-5 + 1e-9 {
                1.0 - (tt - 1e-9 - 1e-5) / 1e-9
            } else {
                0.0
            }
        }),
        ("SINE(0 1 1k 0 0)", |t| {
            (std::f64::consts::TAU * 1e3 * t).sin()
        }),
        ("PWL(0 0 5u 1 1e-3 1)", |t| {
            if t <= 5e-6 { t / 5e-6 } else { 1.0 }
        }),
        ("EXP(0 1 0.5u 2u 3u 1u)", |t| {
            let peak = if t < 0.5e-6 {
                0.0
            } else {
                1.0 - (-(t - 0.5e-6) / 2e-6).exp()
            };
            if t < 3e-6 {
                peak
            } else {
                peak - peak * (1.0 - (-(t - 3e-6) / 1e-6).exp())
            }
        }),
        ("SFFM(0 1 1k 5 100)", |t| {
            let tau = std::f64::consts::TAU;
            (tau * 1e3 * t + 5.0 * (tau * 100.0 * t).sin()).sin()
        }),
    ];
    for (spec, want) in cases {
        let l = loaded(&format!("V1 in 0 {spec}\n{TRANSIENT_RC}"));
        let wave = l
            .schematic
            .components
            .iter()
            .find_map(|c| match c {
                Component::VoltageSource { wave, .. } => Some(wave.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{spec}: no voltage source"));
        let mut t = 0.0;
        for _ in 0..2001 {
            let got = wave.at(t).unwrap_or(f64::NAN);
            assert!(
                (got - want(t)).abs() < 1e-9,
                "{spec} at t={t}: parsed {got}, closed form {}",
                want(t)
            );
            t += 1e-8;
        }
    }
}

#[test]
fn an_incomplete_waveform_is_named_in_the_error() {
    let err = load_text("V1 in 0 PULSE(0 1 1u)\nR1 in 0 1k\n", None, &[])
        .expect_err("three of seven PULSE values must not be accepted");
    assert!(err.contains("PULSE") && err.contains("7"), "{err}");
}

// ---------------------------------------------------------------------------
// WB-03 — `--netlist-out` must write a deck, not a bag of components
// (02:O-08, decision 02:Q-06)
// ---------------------------------------------------------------------------

/// 13 lines above the subcircuit block, 8 dot-directives (`.title`, `.global`,
/// `.param`, `.width`, `.plot`, `.tran`, `.meas`, `.op`) plus `.subckt`/`.ends`.
const DECK: &str = "* wave-b round trip\n\
.title wb\n\
.global vdd\n\
.param rl=2k\n\
.width out=132\n\
.plot tran v(out)\n\
V1 in 0 DC 1\n\
X1 in mid amp\n\
R2 mid out rl\n\
.tran 1u 10u\n\
.meas tran vmax MAX V(out)\n\
.op\n\
.end\n\
.subckt amp a b\n\
R1 a b 1k\n\
.ends\n";

fn dot_directives(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| l.starts_with('.'))
        .map(|l| {
            l.split_whitespace()
                .next()
                .unwrap_or("")
                .to_ascii_lowercase()
        })
        .collect()
}

#[test]
fn a_deck_with_eight_directives_round_trips_through_the_deck_writer() {
    let first = loaded(DECK);
    let written = to_deck(&first);

    // Nothing but the comments is allowed to change, so by decision (no losses)
    // the comments stay too. Compare the directive inventory, not the text.
    assert_eq!(dot_directives(DECK), dot_directives(&written));
    for d in [
        ".title", ".global", ".param", ".width", ".plot", ".tran", ".meas", ".op", ".subckt",
    ] {
        assert!(
            dot_directives(&written).contains(&d.to_string()),
            "{d} is missing from the written deck:\n{written}"
        );
    }
    assert!(
        written.contains("X1 in mid amp"),
        "hierarchy lost:\n{written}"
    );
    assert!(
        written.contains("* wave-b round trip"),
        "comment lost:\n{written}"
    );

    // Reloading the written deck must produce the very same flat netlist.
    let second = loaded(&written);
    assert_eq!(first.text, second.text, "round-trip changed the circuit");
    assert_eq!(
        first.schematic.components.len(),
        second.schematic.components.len()
    );
}

#[test]
fn the_deck_writer_keeps_the_subcircuit_body_that_the_component_writer_drops() {
    let l = loaded(DECK);
    assert!(to_deck(&l).contains(".subckt amp a b"), "{}", to_deck(&l));
    assert!(
        !schemkit_core::netlist::to_netlist(&l.schematic).contains(".subckt"),
        "the component writer is expected to be the flat form"
    );
}

#[test]
fn a_deck_without_an_end_still_gets_one() {
    let written = to_deck(&loaded("V1 in 0 DC 1\nR1 in 0 1k\n"));
    assert!(
        written
            .lines()
            .any(|l| l.trim().eq_ignore_ascii_case(".end")),
        "{written}"
    );
    loaded(&written);
}

/// `V1 in 0 WAVE PULSE(…)` — the same source with the keyword spelled out — was
/// refused while the bare `PULSE(…)` loaded, and the diagnostic itself promised
/// the waveform "with or without `WAVE`". A documented spelling that does not
/// parse is a trap, not a style question.
#[test]
fn the_wave_keyword_loads_with_or_without_a_dc_level() {
    let pulse = "PULSE(0 1 1u 1u 1u 1u 2u)";
    for (deck, label) in [
        (format!("V1 in 0 WAVE {pulse}\n"), "WAVE without DC"),
        (format!("V1 in 0 DC 0 WAVE {pulse}\n"), "DC 0 then WAVE"),
        (format!("V1 in 0 {pulse}\n"), "bare form"),
    ] {
        let full = format!("V1 in 0 DC 1 AC 1\nR1 in out 1k\nC1 out 0 1u\n.tran 1u 4u\n{deck}");
        let sch = loaded(&full).schematic;
        assert!(
            sch.components.iter().any(|c| matches!(c.name(), "V1")
                && !matches!(
                    c,
                    Component::VoltageSource {
                        wave: SourceWaveform::Dc,
                        ..
                    }
                )),
            "{label}: V1 must carry the waveform, not a DC level"
        );
    }
}
