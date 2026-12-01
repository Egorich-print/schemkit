//! Wave A / WA-02: one policy for a node with no AC response.
//!
//! A node clamped by an ideal `0 V AC` source has a zero phasor, so its phase
//! is undefined (`Cx::try_phase` refuses zero). That is *absence*, not a broken
//! sample: the rest of the measurement set must still evaluate, the silent node
//! must be reported as absent instead of as a measured zero, and the dB floor
//! must be the single `DB_FLOOR_DB` shared with `results.rs` and the UI.

use schemkit_core::complex::Cx;
use schemkit_core::measure::{DB_FLOOR_DB, MeasResult, eval_ac, parse_meas};
use schemkit_core::netlist::parse;
use schemkit_core::solver::{solve_ac, solve_dc};

/// The deck from the WA-02 repro: `in` is driven, `mid` is shorted to 0 V by an
/// ideal source, so `mid` has no AC response at all.
const DECK: &str = "\
V1 in 0 DC 1 AC 1
R1 in mid 1k
V2 mid 0 DC 0 AC 0
.ac 1 100 3
.meas ac pmax MAX vp(mid)
.meas ac zmin MIN vdb(mid)
.meas ac zmax MAX vdb(mid)
.meas ac vmax MAX vm(in)
.meas ac a1 AVG vm(in)
.meas ac sl SLOPE vdb(in) FROM 1 TO 100
.end
";

const FREQS: [f64; 3] = [1.0, 10.0, 100.0];

/// Solve the deck and evaluate its `.meas` set, exactly as the CLI does.
fn run() -> Vec<MeasResult> {
    let sch = parse(DECK).expect("deck parses");
    let dc = solve_dc(&sch).expect("DC solves");
    let rows: Vec<Vec<Cx>> = FREQS
        .iter()
        .map(|f| {
            solve_ac(&sch, *f, &dc)
                .unwrap_or_else(|e| panic!("AC failed at {f} Hz: {e}"))
                .node_voltages
        })
        .collect();
    let names: Vec<&str> = sch.nets.iter().map(|n| n.name.as_str()).collect();
    let specs = parse_meas(DECK, &names).expect(".meas parses");
    eval_ac(&specs, &FREQS, &rows)
}

fn pick(results: &[MeasResult], name: &str) -> MeasResult {
    results
        .iter()
        .find(|r| r.name == name)
        .unwrap_or_else(|| panic!("no measurement '{name}'"))
        .clone()
}

#[test]
fn a_silent_node_does_not_take_the_measurement_set_down() {
    let results = run();

    // The silent node is *absent*: no value, an honest reason that names the
    // frequency, and — critically — not the "non-finite AC sample" story, which
    // blamed a finite record for an undefined phase.
    //
    // (The same deck, on a different sweep, is walked in
    // `wave_b_measure::the_production_path_marks_a_missing_sample_absent_and_never_zero`;
    // what is unique here is that the *rest of the set* survives, and that the
    // reason counts the holes.)
    let pmax = pick(&results, "pmax");
    assert!(!pmax.ok, "{pmax:?}");
    assert!(
        pmax.value.is_nan(),
        "an absent measurement must carry no number, got {}",
        pmax.value
    );
    let reason = pmax.error.expect("a reason is mandatory");
    assert!(reason.contains("no response"), "{reason}");
    assert!(reason.contains("1 Hz"), "{reason}");
    assert!(reason.contains("|V| = 0"), "{reason}");
    assert!(
        reason.contains("3 of 3 samples"),
        "the reason must count the holes of this record: {reason}"
    );
    assert!(
        !reason.contains("non-finite"),
        "the sample is finite; the phase is undefined: {reason}"
    );

    // Everything measured on a node that does respond is still computed. The
    // five answers below are exact — a divider of 1 kΩ into an ideal source has
    // no frequency dependence at all — so the band is a float epsilon. It was
    // 1e-9 with a measured deviation of 0.0, i.e. slack in every direction.
    for (name, want) in [
        ("vmax", 1.0),
        ("a1", 1.0),
        ("zmin", DB_FLOOR_DB),
        ("zmax", DB_FLOOR_DB),
        ("sl", 0.0),
    ] {
        let got = pick(&results, name);
        assert!(got.ok, "{name} must survive the silent node: {got:?}");
        assert_eq!(got.value, want, "{name}");
    }
}

#[test]
fn a_node_with_no_response_reads_as_the_shared_db_floor() {
    let results = run();
    // `|V| = 0` used to become -6000 dB here (`1e-300`), -600 dB in `results.rs`
    // and -240 dB in the UI. One number now, and exactly the constant the other
    // two places import.
    assert_eq!(DB_FLOOR_DB, -600.0);
    for name in ["zmin", "zmax"] {
        let got = pick(&results, name);
        assert_eq!(got.value, DB_FLOOR_DB, "{name} = {}", got.value);
        assert_eq!(got.unit, "dB");
    }
}

#[test]
fn the_ui_panel_reads_the_same_floor_instead_of_its_own() {
    // `ResultsPanel.svelte` is a Svelte file with no test runner in this repo,
    // so the floor is locked at the source level: the panel must name the
    // shared constant and must no longer carry its private `1e-12`.
    let panel = include_str!("../../schemkit-ui/ui/src/lib/ResultsPanel.svelte");
    assert!(
        panel.contains("DB_FLOOR_DB"),
        "panel must use the shared floor"
    );
    assert!(
        !panel.contains("1e-12"),
        "the panel's private 1e-12 floor (-240 dB) is back"
    );

    // Naming the constant is not the same as agreeing with it. The panel is
    // JavaScript, so it cannot import the Rust one, and a test that only looked
    // for the *name* let `const DB_FLOOR_DB = -500` sit there green: the UI
    // would then floor dB a fifth of a decade above the core and draw a
    // different number than `.meas` printed. So the value is parsed out of the
    // panel and compared with the core's, exactly.
    let declared = panel
        .lines()
        .find_map(|line| {
            let rest = line.trim().strip_prefix("const DB_FLOOR_DB")?;
            rest.split_once('=')?
                .1
                .trim()
                .trim_end_matches(';')
                .trim()
                .parse::<f64>()
                .ok()
        })
        .expect("the panel declares `const DB_FLOOR_DB = <number>;`");
    assert_eq!(
        declared, DB_FLOOR_DB,
        "the UI floor must be the core floor ({DB_FLOOR_DB}), not {declared}"
    );
}
