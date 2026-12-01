//! Wave A / WA-02: an AC node **without a response** must never reach an export
//! as a number that reads like a measurement.
//!
//! The deck is the one from the backlog (`docs/plan/backlog-04-cli-ui.md`,
//! 04-A1 / 04-A4): `mid` is held at 0 V by an ideal source, so `|V(mid)|` is
//! exactly `0` at every sweep point. Two readings come out of that: the phase,
//! which is undefined for a zero vector, and the level in dB, which has no
//! finite value — yet the CSV printed `NaN`, the JSON printed `null` and the run
//! still exited 0.
//!
//! One policy, all exports (WA-02 / decision 04-D5):
//!
//! * **phase has no value** where `|V| = 0` — CSV leaves the cell empty, JSON
//!   writes [`NO_RESPONSE`] so every sample keeps its slot next to `freq`, and a
//!   plot series omits the sample (a net with no response has no phase series);
//! * **dB is floored at [`DB_FLOOR_DB`]**, the same constant `measure.rs` uses
//!   for `.meas … vdb`, and the floor travels in the JSON so a script or the UI
//!   does not have to invent a number of its own.
//!
//! The magnitude itself is a real reading: `|V(mid)| = 0` V is what the solver
//! computed, so it stays.

use schemkit_core::complex::Cx;
use schemkit_core::measure::DB_FLOOR_DB;
use schemkit_core::netlist::load_text;
use schemkit_core::results::{AcReport, NO_RESPONSE};
use schemkit_core::solver::{solve_ac, solve_dc};

/// The marker string itself, pinned here so a silent rename cannot slip past.
const MARKER: &str = "no response";

#[test]
fn the_exported_marker_is_the_documented_one() {
    assert_eq!(NO_RESPONSE, MARKER);
}

const DECK: &str = "\
V1 in 0 DC 1 AC 1
R1 in mid 1k
V2 mid 0 DC 0 AC 0
.ac 1 100 3
.end
";

/// `AcReport` of the deck above, swept over the frequencies the deck asks for.
fn deck_sweep() -> AcReport {
    let loaded = load_text(DECK, None, &[]).expect("deck parses");
    let freqs = [1.0, 10.0, 100.0];
    let dc = solve_dc(&loaded.schematic).expect("DC solves");
    let results: Vec<_> = freqs
        .iter()
        .map(|f| solve_ac(&loaded.schematic, *f, &dc).expect("AC solves"))
        .collect();
    AcReport::from(&loaded.schematic, &freqs, &results)
}

/// The data cells of one CSV column, one per row.
fn cells(csv: &str, name: &str) -> Vec<String> {
    let mut lines = csv.lines();
    let header = lines.next().expect("CSV has a header");
    let index = header
        .split(',')
        .position(|cell| cell == name)
        .unwrap_or_else(|| panic!("no column '{name}' in header '{header}'"));
    lines
        .map(|line| {
            line.split(',')
                .nth(index)
                .unwrap_or("<short row>")
                .to_string()
        })
        .collect()
}

/// A net with exactly one silent sample in the middle of the sweep, e.g. the
/// notch of a filter: the two neighbours have a real phase, the middle has none.
fn notch_sweep() -> AcReport {
    AcReport {
        freq: vec![100.0, 200.0, 400.0],
        net_names: vec!["0".into(), "notch".into()],
        node_voltages: vec![
            vec![Cx::ZERO, Cx::new(0.5, 0.0)],
            vec![Cx::ZERO, Cx::ZERO],
            vec![Cx::ZERO, Cx::new(0.25, 0.25)],
        ],
    }
}

#[test]
fn ac_csv_of_a_silent_net_is_empty_not_nan() {
    let csv = deck_sweep().to_csv();
    assert!(
        !csv.contains("NaN"),
        "CSV still holds a NaN reading:\n{csv}"
    );
    // The column is still there, so a reader sees the net; its cells are empty:
    // a phase that does not exist is not a number.
    assert_eq!(cells(&csv, "phase(mid)_deg"), vec!["", "", ""]);
    // 0 V is a real reading of the magnitude, unlike the phase.
    assert_eq!(cells(&csv, "|V(mid)|"), vec!["0", "0", "0"]);
    assert_eq!(cells(&csv, "|V(in)|"), vec!["1", "1", "1"]);
    assert_eq!(cells(&csv, "phase(in)_deg"), vec!["0", "0", "0"]);
}

#[test]
fn ac_json_of_a_silent_net_is_marked_not_null() {
    let json = deck_sweep().to_json().expect("report is valid");
    assert!(!json.contains("null"), "JSON still holds null:\n{json}");
    assert!(!json.contains("NaN"), "JSON still holds NaN:\n{json}");
    let ac: serde_json::Value = serde_json::from_str(&json).expect("valid JSON");
    let phase = ac["ac"]["phase(mid)_deg"]
        .as_array()
        .expect("phase stays an array");
    assert_eq!(phase.len(), 3, "every sample keeps its slot: {phase:?}");
    for sample in phase {
        assert_eq!(
            sample, NO_RESPONSE,
            "a silent sample must be marked, not filled in"
        );
    }
    // The responding net keeps real numbers in the same shape.
    let responding = ac["ac"]["phase(in)_deg"].as_array().expect("array");
    assert_eq!(responding.len(), 3);
    assert!(
        responding
            .iter()
            .all(|v| v.as_f64().is_some_and(f64::is_finite))
    );
    // The dB floor travels with the data, so nothing downstream has to invent it.
    assert_eq!(ac["ac"]["db_floor_db"], DB_FLOOR_DB);
}

#[test]
fn one_silent_sample_is_marked_where_it_is() {
    let report = notch_sweep();
    let csv = report.to_csv();
    assert!(!csv.contains("NaN"), "{csv}");
    assert_eq!(cells(&csv, "phase(notch)_deg"), vec!["0", "", "45"]);

    let json = report.to_json().expect("report is valid");
    assert!(!json.contains("null"), "{json}");
    let ac: serde_json::Value = serde_json::from_str(&json).expect("valid JSON");
    let phase = ac["ac"]["phase(notch)_deg"].as_array().expect("array");
    assert_eq!(phase.len(), 3, "the marked sample keeps its index");
    assert!(phase[0].as_f64().is_some_and(|v| v.abs() < 1e-9));
    assert_eq!(phase[1], NO_RESPONSE);
    assert_eq!(phase[2].as_f64().unwrap(), 45.0);

    // Plot data drops the undefined sample instead of drawing an angle for it.
    let series = report.phase_series("notch").expect("two defined samples");
    assert_eq!(series.x, vec![100.0, 400.0]);
    assert_eq!(series.y.len(), 2);
}

#[test]
fn a_silent_net_reads_the_shared_floor_in_db_and_has_no_phase() {
    let report = deck_sweep();
    // The same floor `measure.rs` reports for `.meas … vdb` — one number for the
    // whole tool, published in the JSON as well.
    let db = report.magnitude_series("mid", true).expect("dB is floored");
    assert_eq!(db.y, vec![DB_FLOOR_DB; 3]);
    assert!(
        report.phase_series("mid").is_none(),
        "a net with no response has no phase: a series here would plot an invented angle"
    );
    // On a linear scale 0 V is exactly what the solver computed, so the series
    // stays: dropping it would hide a real measurement.
    let linear = report
        .magnitude_series("mid", false)
        .expect("0 V is a value");
    assert_eq!(linear.y, vec![0.0; 3]);
}

#[test]
fn db_below_the_shared_floor_reads_as_the_floor() {
    // 1e-40 V is a response, just an unmeasurable one: the reading is the floor
    // the whole tool shares, not a number invented in this file.
    let tiny = AcReport {
        freq: vec![1000.0],
        net_names: vec!["0".into(), "tiny".into()],
        node_voltages: vec![vec![Cx::ZERO, Cx::new(1e-40, 0.0)]],
    };
    assert_eq!(
        tiny.magnitude_series("tiny", true).expect("kept").y,
        vec![DB_FLOOR_DB]
    );
    // 1 V stays 0 dB, so the clamp only touches what is under the floor.
    let unit = AcReport {
        freq: vec![1000.0],
        net_names: vec!["0".into(), "one".into()],
        node_voltages: vec![vec![Cx::ZERO, Cx::new(1.0, 0.0)]],
    };
    assert_eq!(unit.magnitude_series("one", true).unwrap().y, vec![0.0]);
}
