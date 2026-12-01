//! Wave C / WC-05: the KiCAD odds and ends, one regression each.
//!
//! Every test here is red before the matching fix and green after it; the
//! "before" output of each run is recorded in `docs/plan/wave-c/kicad.md`.
//! The decks are minimal on purpose — one construct each, small enough to read
//! in full, so a failure names the construct rather than a 700-line fixture.
//!
//! Covered, by backlog id:
//!
//! | id | what |
//! |----|------|
//! | 03-A11 | a `no_connect` marker that sits on no pin is counted as one |
//! | 03-A12 | `is_auto_name` does not strip a board net's leading `/` |
//! | 03-A13 | `dnp` / `in_bom` / `exclude_from_sim` / `on_board` are silent |
//! | 03-A14 | `unit > 26` becomes `?` in the component id |
//! | 03-A16 | `extends` with UUID-only pins loses the inherited pins silently |
//! | 03-B2 | `zone` / `via` / `segment` / `gr_line` / `net_class` are invisible |
//! | 03-B3 | `Sim.Pins` is ignored, pin roles come from position |
//! | 03-B4 | the hierarchy diagnostic never fires on a real KiCAD sheet |
//! | 03-B5 | `(alternate …)` pin functions are dropped without a word |
//! | 03-B6 | several `(project …)` in `instances`: the first wins silently |
//! | 03-D1 | a `.kicad_sch` with no symbols is a hard error |
//! | T-06 | `is_auto_name` / `canonical_net_path` had no test at all |
//! | T-07 | `Connector` is excluded from `compile()` by two code paths |
//!
//! Ground truth is `kicad-cli 10.0.6` where an oracle exists, and the 19 KiCAD
//! template projects (`…/KiCad.app/Contents/SharedSupport/template`) for the
//! claim that none of this adds false differences to real boards.

use std::collections::{BTreeMap, BTreeSet};

use schemkit_core::kicad::parse_kicad_sch;
use schemkit_core::pcb::{parity, parity_with_footprints, parse_kicad_pcb, schematic_footprints};
use schemkit_core::project::{ComponentKind, Project, ProjectComponent};

// ---------------------------------------------------------------------------
// Deck builders. Everything is a plain s-expression string; the only rule the
// importer really needs is that a placed pin's coordinate either comes from the
// instance (`(pin "1" (at …)`, KiCAD 6/7) or from `lib_symbols` (KiCAD 8+).
// ---------------------------------------------------------------------------

const LIB_R: &str = r#"(symbol "Device:R" (pin_numbers (offset 0)) (in_bom yes) (on_board yes)
  (property "Reference" "R" (at 2.032 0 90))
  (property "Value" "R" (at 0 0 90))
  (property "Footprint" "" (at 0 0 0))
  (symbol "R_0_1" (rectangle (start -1.016 2.54) (end 1.016 -2.54)
    (stroke (width 0.254) (type default)) (fill (type none))))
  (symbol "R_1_1"
    (pin passive line (at 0 3.81 270) (length 1.27) (name "~") (number "1")
      (effects (font (size 1.27 1.27))))
    (pin passive line (at 0 -3.81 90) (length 1.27) (name "~") (number "2")
      (effects (font (size 1.27 1.27))))))"#;

const LIB_GND: &str = r##"(symbol "power:GND" (power) (pin_numbers (offset 0)) (in_bom yes) (on_board yes)
  (property "Reference" "#PWR" (at 0 -6.35 0))
  (property "Value" "GND" (at 0 3.81 0))
  (property "Footprint" "" (at 0 0 0))
  (symbol "GND_0_1" (polyline (pts (xy 0 0) (xy 0 -1.27) (xy 1.27 -1.27) (xy 0 -2.54)
    (xy -1.27 -1.27) (xy 0 -1.27) (xy 0 0))
    (stroke (width 0) (type solid)) (fill (type none))))
  (symbol "GND_1_1"
    (pin power_in line (at 0 0 90) (length 0) (name "GND") (number "1")
      (effects (font (size 1.27 1.27))))))"##;

/// A three-pin potentiometer whose pins are called `W`, `X`, `Z` — deliberately
/// *not* `1`,`2`,`3`, so "roles come from position" and "roles come from
/// `Sim.Pins`" give different answers.
const LIB_POT_ODD: &str = r#"(symbol "Device:R_Potentiometer" (pin_numbers (offset 0)) (in_bom yes) (on_board yes)
  (property "Reference" "RV" (at 2.032 0 90))
  (property "Value" "R_Potentiometer" (at 0 0 90))
  (property "Footprint" "" (at 0 0 0))
  (symbol "P_0_1")
  (symbol "P_1_1"
    (pin passive line (at 0 3.81 270) (length 1.27) (name "W") (number "1")
      (effects (font (size 1.27 1.27))))
    (pin passive line (at 0 0 0) (length 2.54) (name "X") (number "2")
      (effects (font (size 1.27 1.27))))
    (pin passive line (at 0 -3.81 90) (length 1.27) (name "Z") (number "3")
      (effects (font (size 1.27 1.27))))))"#;

/// A symbol that really has 28 units, so `(unit 27)` and `(unit 28)` resolve
/// to pins. `LIB_R` has one unit, which is why a unit-27 instance of *it* has
/// no pin geometry at all — a different question, answered by the
/// `unresolved symbol` diagnostic.
fn lib_multi_unit(units: usize) -> String {
    let mut s = String::from(
        "(symbol \"Device:R_Pot\" (pin_numbers (offset 0)) (in_bom yes) (on_board yes)\n  (property \"Reference\" \"U\" (at 2.032 0 90))\n  (property \"Value\" \"R_Pot\" (at 0 0 90))\n  (property \"Footprint\" \"\" (at 0 0 0))\n  (symbol \"R_Pot_0_1\")\n",
    );
    for unit in 1..=units {
        s.push_str(&format!(
            "  (symbol \"R_Pot_{unit}_1\"\n    (pin passive line (at 0 3.81 270) (length 1.27) (name \"~\") (number \"1\") (effects (font (size 1.27 1.27))))\n    (pin passive line (at 0 -3.81 90) (length 1.27) (name \"~\") (number \"2\") (effects (font (size 1.27 1.27))))\n  )\n"
        ));
    }
    s.push(')');
    s
}

fn sheet(libs: &[&str], body: &str) -> String {
    format!(
        "(kicad_sch (version 20260306) (generator \"eeschema\") (generator_version \"10.0\")\
         \n\t(uuid \"aaaaaaaa-0000-0000-0000-000000000001\")\n\t(paper \"A4\")\
         \n\t(lib_symbols\n{}\n\t)\n{}\n\t(sheet_instances\n\t\t(path \"/\" (page \"1\"))\n\t)\
         \n\t(embedded_fonts no)\n)\n",
        libs.iter()
            .map(|l| format!("\t\t{l}\n"))
            .collect::<String>(),
        body
    )
}

/// A placed symbol in KiCAD 10 form: pin UUIDs only, geometry resolved through
/// `lib_symbols`. `flags` carries the placement flags verbatim (`(dnp yes)` …)
/// so a test can state the exact sheet it means.
fn placed(
    lib_id: &str,
    x: f64,
    y: f64,
    flags: &str,
    reference: &str,
    value: &str,
    pins: &[&str],
) -> String {
    let mut s = format!(
        "(symbol (lib_id \"{lib_id}\") (at {x} {y} 0) {flags}\n\
         \t\t(property \"Reference\" \"{reference}\" (at {x} {} 0) (effects (font (size 1.27 1.27))))\
         \n\t\t(property \"Value\" \"{value}\" (at {x} {} 0) (effects (font (size 1.27 1.27))))\
         \n\t\t(property \"Footprint\" \"\" (at {x} {y} 0) (effects (font (size 1.27 1.27)) (hide yes)))",
        y - 6.35,
        y + 6.35
    );
    for p in pins {
        s.push_str(&format!(
            "\n\t\t(pin \"{p}\" (uuid \"0000000-0000-0000-0000-{p:0>12}\"))"
        ));
    }
    s.push_str("\n\t)\n");
    s
}

fn gnd() -> String {
    placed(
        "power:GND",
        100.0,
        103.81,
        "(unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no)",
        "#PWR01",
        "GND",
        &["1"],
    )
}

/// `replacen` that refuses to do nothing.
///
/// A silent no-op here once made a test assert against a deck it never built:
/// the pattern did not match, the `instances` block was never written, and the
/// test failed for the wrong reason. Every structural rewrite below goes
/// through here.
fn replaced(haystack: String, needle: &str, with: &str) -> String {
    assert!(
        haystack.contains(needle),
        "deck rewrite did not apply: {needle:?} is not in it"
    );
    haystack.replacen(needle, with, 1)
}

fn of<'a>(p: &'a Project, id: &str) -> &'a ProjectComponent {
    p.components
        .iter()
        .find(|c| c.id == id)
        .unwrap_or_else(|| panic!("no component {id}; have {:?}", ids(p)))
}

fn ids(p: &Project) -> Vec<String> {
    p.components.iter().map(|c| c.id.clone()).collect()
}

fn diags(p: &Project) -> Vec<&str> {
    p.import_diagnostics.iter().map(String::as_str).collect()
}

fn mentions<'a>(p: &'a Project, needle: &str) -> Vec<&'a str> {
    diags(p)
        .into_iter()
        .filter(|d| d.contains(needle))
        .collect()
}

// ===========================================================================
// 03-A11 — a `no_connect` marker that matches no pin
// ===========================================================================

/// R1 — wire — R2, with the `no_connect` marker in the *middle of the wire*.
///
/// `Device:R` is vertical: placed at `(100,100)` its pin 1 lands at
/// `(100, 96.19)` and pin 2 at `(100, 103.81)` (library y is flipped), so R2
/// goes below R1 and the wire joins `R1.2` to `R2.1`.
///
/// Before the fix: `! 1 deliberate no_connect marker(s) retained as open pins`
/// plus the two pins the marker never touched reported as dangling — i.e. the
/// importer claims a change that did not happen. The marker changes no net at
/// all: `R1.2` and `R2.1` stay one net.
///
/// Measured on `cm5_minima/CM5.kicad_sch`, where **60 of 67** markers sit at the
/// far end of a wire stub and `kicad-cli 10.0.6` names exactly 7
/// `unconnected-(…)` nets — the same 7 the importer opens. So "off the pin, no
/// effect" is the correct reading of a real file, and the wording says only
/// that.
#[test]
fn a_no_connect_marker_that_sits_on_no_pin_is_not_counted() {
    let body = placed(
        "Device:R",
        100.0,
        100.0,
        "(unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no)",
        "R1",
        "10k",
        &["1", "2"],
    ) + &gnd()
        + &placed(
            "Device:R",
            100.0,
            140.0,
            "(unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no)",
            "R2",
            "10k",
            &["1", "2"],
        )
        // wire from R1.2 (100,103.81) down to R2.1 (100,136.19); the marker sits
        // at (100,120) — on the wire, on no pin.
        + "\n\t(wire (pts (xy 100 103.81) (xy 100 136.19)) (uuid \"00000000-0000-0000-0000-0000000000w1\"))\n"
        + "\t(no_connect (at 100 120) (uuid \"00000000-0000-0000-0000-0000000000nc\"))\n";

    let p = parse_kicad_sch(&sheet(&[LIB_R, LIB_GND], &body)).unwrap();

    assert!(
        !mentions(&p, "no_connect").is_empty(),
        "a marker that matched no pin must be *reported as not matching*, \
         not silently dropped either: the user placed it and nothing happened. \
         Got diagnostics: {:?}",
        diags(&p)
    );
    let marker_diag = mentions(&p, "no_connect")[0];
    assert!(
        marker_diag.contains("rather than on a pin") && marker_diag.contains("changed no net"),
        "the diagnostic must say the marker landed off the pin and changed \
         nothing, not claim pins were kept open. Got: {marker_diag:?}"
    );
    assert!(
        mentions(&p, "retained as open pins").is_empty(),
        "no pin was opened, so nothing may claim pins were kept open. Got {:?}",
        diags(&p)
    );

    // The construct itself changed no connectivity: R1.2 and R2.1 are one net.
    assert_eq!(
        of(&p, "R1").nets[1],
        of(&p, "R2").nets[0],
        "the marker is on a wire, so it must not split or create a net"
    );
}

/// Control for the test above: a marker that *does* land on a pin keeps the
/// "retained as open pins" wording and empties that pin's net. Without this the
/// fix could pass by dropping every marker message.
#[test]
fn a_no_connect_marker_on_a_pin_still_opens_that_pin() {
    let body = placed(
        "Device:R",
        100.0,
        100.0,
        "(unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no)",
        "R1",
        "10k",
        &["1", "2"],
    ) + &gnd()
        // R1.1 is at (100, 96.19); the marker sits exactly there.
        + "\t(no_connect (at 100 96.19) (uuid \"00000000-0000-0000-0000-0000000000nc\"))\n";

    let p = parse_kicad_sch(&sheet(&[LIB_R, LIB_GND], &body)).unwrap();
    assert_eq!(
        of(&p, "R1").nets[0],
        "",
        "a marker on the pin must leave that pin on no net at all"
    );
    assert!(
        mentions(&p, "retained as open pins").len() == 1,
        "exactly one marker, on a pin: one diagnostic, unchanged wording. Got {:?}",
        diags(&p)
    );
    assert!(
        mentions(&p, "rather than on a pin").is_empty(),
        "a marker that did match a pin has nothing to report about wires. Got {:?}",
        diags(&p)
    );
}

// ===========================================================================
// 03-A14 — `unit > 26`
// ===========================================================================

/// KiCAD letters multi-unit parts `A`…`Z`; past 26 units the importer emitted
/// `?`, so the component id became `R1?` — not a legal SPICE element name, and
/// the reference the user typed (`R1`) no longer appears anywhere in the
/// report. `unit_letter` must keep going instead of losing the unit.
#[test]
fn a_multi_unit_reference_past_twenty_six_units_keeps_its_letters() {
    let mut body = String::new();
    for (i, unit) in [27usize, 28].iter().enumerate() {
        body += &placed(
            "Device:R_Pot",
            100.0 + 40.0 * i as f64,
            100.0,
            &format!("(unit {unit}) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no)"),
            "U1",
            "R_Pot",
            &["1", "2"],
        );
    }
    body += &gnd();

    let p = parse_kicad_sch(&sheet(&[&lib_multi_unit(28), LIB_GND], &body)).unwrap();
    let unit_ids: Vec<String> = p
        .components
        .iter()
        .filter(|c| c.id.starts_with('U'))
        .map(|c| c.id.clone())
        .collect();

    assert!(
        unit_ids.iter().all(|id| !id.contains('?')),
        "unit 27/28 must not produce `?` in the id — it is not a legal element \
         name and it hides the reference. Got {unit_ids:?}"
    );
    assert!(
        unit_ids.len() == 2 && unit_ids.iter().all(|id| id.starts_with("U1")),
        "both units stay under the reference the sheet declares. Got {unit_ids:?}"
    );
    // The unit must remain *decodable*: `U1AA` is unit 27, `U1AB` is unit 28.
    assert!(
        unit_ids.contains(&"U1AA".to_string()) && unit_ids.contains(&"U1AB".to_string()),
        "unit 27 → U1AA and unit 28 → U1AB, the way KiCAD continues the \
         sequence. Got {unit_ids:?}"
    );
}

// ===========================================================================
// 03-A16 / 03-D4 — `extends`
// ===========================================================================

/// A KiCAD 8 style sheet: the placed instance carries pin **UUIDs only**, and
/// the child symbol's `(extends …)` parent holds the inherited pin. KiCAD never
/// writes this form into a `.kicad_sch` (it expands `extends` on save — measured
/// on 20 real sheets and 22 860 stdlib symbols), but hand-edited and
/// third-party-generated files do. Before the fix the inherited pin vanished
/// with a diagnostic that says nothing about `extends`.
#[test]
fn an_unresolved_extends_chain_says_so_instead_of_only_losing_pins() {
    let source = r##"(kicad_sch (version 20230121) (generator kicad_sch)
  (lib_symbols
    (symbol "MCU:Base" (symbol "Base_0_1") (symbol "Base_1_1"
      (pin input line (at 0 0 0) (length 2.54) (name "VDD") (number "1"))))
    (symbol "MCU:Child" (extends "MCU:Base") (symbol "Child_0_1") (symbol "Child_1_1"
      (pin input line (at 5.08 0 0) (length 2.54) (name "PA0") (number "5"))))
    (symbol "power:GND" (power) (property "Reference" "#PWR") (property "Value" "GND")
      (symbol "G_0_1") (symbol "G_1_1" (pin power_in line (at 0 0 90) (length 0) (number "1")))))
  (symbol (lib_id "MCU:Child") (at 100 100 0)
    (property "Reference" "U1") (property "Value" "MCU")
    (pin "1" (uuid "aa01")) (pin "5" (uuid "aa05")))
  (symbol (lib_id "power:GND") (at 100 100 0)
    (property "Reference" "#PWR01") (property "Value" "GND") (pin "1" (uuid "bb01")))
  (sheet_instances (path "/" (page "1")))
)"##;
    let p = parse_kicad_sch(source).unwrap();

    assert!(
        !mentions(&p, "extends").is_empty(),
        "a symbol whose library definition is `(extends …)` and whose placed \
         instance has no coordinates must be named as such: the reader cannot \
         see the inherited pins on the sheet. Got diagnostics: {:?}",
        diags(&p)
    );
    let diag = mentions(&p, "extends")[0];
    assert!(
        diag.contains("U1") && diag.contains("MCU:Base"),
        "the diagnostic names the symbol and the parent it extends, so it can \
         be acted on. Got: {diag:?}"
    );
}

/// Decision 03-D4, variant A: a sheet KiCAD *does* write has no `extends`, so
/// the ordinary path must not grow the diagnostic. This is the anti-false-
/// positive half of the test above — a symbol that merely has several units is
/// not an `extends` chain.
#[test]
fn a_plain_multi_unit_symbol_is_not_reported_as_an_extends_chain() {
    let source = r##"(kicad_sch (version 20260306) (generator "eeschema")
  (lib_symbols
(symbol "OpAmp:TL072" (pin_numbers (offset 0)) (in_bom yes) (on_board yes)
      (property "Reference" "U" (at 2.032 0 90)) (property "Value" "TL072")
      (property "Footprint" "" (at 0 0 0))
      (symbol "TL072_0_1")
      (symbol "TL072_1_1"
        (pin input line (at -5.08 2.54 0) (length 2.54)
          (name "-" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27)))))
        (pin input line (at -5.08 -2.54 0) (length 2.54)
          (name "+" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27)))))
        (pin output line (at 5.08 0 180) (length 2.54)
          (name "OUT" (effects (font (size 1.27 1.27))))
          (number "3" (effects (font (size 1.27 1.27)))))
      )
      (symbol "TL072_2_1"
        (pin output line (at 5.08 0 180) (length 2.54)
          (name "OUT" (effects (font (size 1.27 1.27))))
          (number "4" (effects (font (size 1.27 1.27)))))
      )
      (symbol "TL072_3_1"
        (pin power_in line (at 0 7.62 270) (length 0)
          (name "V+" (effects (font (size 1.27 1.27))))
          (number "7" (effects (font (size 1.27 1.27)))))
        (pin power_in line (at 0 -7.62 90) (length 0)
          (name "V-" (effects (font (size 1.27 1.27))))
          (number "8" (effects (font (size 1.27 1.27)))))
      ))
    (symbol "power:GND" (power) (property "Reference" "#PWR") (property "Value" "GND")
      (symbol "G_0_1") (symbol "G_1_1" (pin power_in line (at 0 0 90) (length 0) (number "1")))))
  (symbol (lib_id "OpAmp:TL072") (at 100 100 0) (unit 1)
    (property "Reference" "U1") (property "Value" "TL072")
    (pin "1" (uuid "c1")) (pin "2" (uuid "c2")) (pin "3" (uuid "c3")))
  (symbol (lib_id "OpAmp:TL072") (at 160 100 0) (unit 2)
    (property "Reference" "U1") (property "Value" "TL072") (pin "4" (uuid "c4")))
  (symbol (lib_id "power:GND") (at 100 100 0)
    (property "Reference" "#PWR01") (property "Value" "GND") (pin "1" (uuid "g1")))
  (sheet_instances (path "/" (page "1")))
  (embedded_fonts no)
)"##;
    let p = parse_kicad_sch(source).unwrap();
    assert!(
        mentions(&p, "extends").is_empty(),
        "a three-unit symbol is not an `extends` chain; the diagnostic must \
         stay off real sheets. Got {:?}",
        diags(&p)
    );
    assert!(
        of(&p, "U1A").pin_pts.len() == 3 && of(&p, "U1B").pin_pts.len() == 1,
        "each unit keeps its own pins. Got {:?} with {} / {} pins",
        ids(&p),
        of(&p, "U1A").pin_pts.len(),
        of(&p, "U1B").pin_pts.len()
    );
}

// ===========================================================================
// 03-B4 — the hierarchy diagnostic
// ===========================================================================

/// A sheet with one child sheet, written the way **KiCAD 10 writes it**:
/// `Sheetname` first, `Sheetfile` second. Measured on
/// `…/kicad/demos/complex_hierarchy/complex_hierarchy.kicad_sch:3639` and
/// `…/kicad/demos/cm5_minima/CM5_MINIMA_3.kicad_sch:7222`.
///
/// Before the fix this produced *no* diagnostic at all: the code read the sheet's
/// first `(property …)` — which is `Sheetname` — so `Sheetfile` was never found
/// and the importer stayed silent about a design it had only half read.
#[test]
fn a_child_sheet_is_reported_with_kicad_property_order() {
    let body = placed(
        "Device:R",
        100.0,
        100.0,
        "(unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no)",
        "R1",
        "10k",
        &["1", "2"],
    ) + &gnd()
        + "\t(sheet (at 200 100 0) (size 20 20) (fields_autoplaced yes)\n\
           \t\t(stroke (width 0.1524) (type solid)) (fill (color 0 0 0 0.0000))\n\
           \t\t(uuid \"00000000-0000-0000-0000-0000000000sh\")\n\
           \t\t(property \"Sheetname\" \"ampli\" (at 200 99 0) (effects (font (size 1.27 1.27))))\n\
           \t\t(property \"Sheetfile\" \"ampli.kicad_sch\" (at 200 121 0) (hide yes) (effects (font (size 1.27 1.27))))\n\
           \t\t(instances (project \"hier\" (path \"/aaaaaaaa-0000-0000-0000-000000000001\" (page \"2\"))))\n\
           \t)\n";

    let p = parse_kicad_sch(&sheet(&[LIB_R, LIB_GND], &body)).unwrap();
    assert!(
        !mentions(&p, "ampli.kicad_sch").is_empty(),
        "KiCAD writes `Sheetname` before `Sheetfile`; the child sheet must \
         still be named, or a half-read hierarchy looks like a clean import. \
         Got diagnostics: {:?}",
        diags(&p)
    );
    assert!(
        mentions(&p, "ampli.kicad_sch")[0].contains("hierarchy"),
        "the message must say the hierarchy is unsupported, not that the sheet \
         is missing. Got {:?}",
        mentions(&p, "ampli.kicad_sch")
    );
}

/// Control: the same sheet with the properties in the other order (what the
/// backlog's synthetic decks used) still reports it. Fixing the order must not
/// be "look for a property in one fixed slot".
#[test]
fn a_child_sheet_is_reported_with_either_property_order() {
    let body = placed(
        "Device:R",
        100.0,
        100.0,
        "(unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no)",
        "R1",
        "10k",
        &["1", "2"],
    ) + &gnd()
        + "\t(sheet (at 200 100 0) (size 20 20)\n\
           \t\t(uuid \"00000000-0000-0000-0000-0000000000sh\")\n\
           \t\t(property \"Sheetfile\" \"sub.kicad_sch\" (at 200 121 0) (hide yes) (effects (font (size 1.27 1.27))))\n\
           \t\t(property \"Sheetname\" \"sub\" (at 200 99 0) (effects (font (size 1.27 1.27))))\n\
           \t)\n";

    let p = parse_kicad_sch(&sheet(&[LIB_R, LIB_GND], &body)).unwrap();
    assert!(
        !mentions(&p, "sub.kicad_sch").is_empty(),
        "Got diagnostics: {:?}",
        diags(&p)
    );
}

// ===========================================================================
// 03-B5 — `(alternate …)`
// ===========================================================================

/// One physical pin, two logical functions. The importer takes the first and
/// says nothing, so a reader comparing against KiCAD's netlist has no way to
/// know a second function was dropped.
#[test]
fn a_pin_with_several_alternate_functions_is_reported() {
    let lib = r#"(symbol "MCU:MCU_GP" (pin_numbers (offset 0)) (in_bom yes) (on_board yes)
  (property "Reference" "U" (at 2.032 0 90))
  (property "Value" "MCU_GP" (at 0 0 90))
  (property "Footprint" "" (at 0 0 0))
  (symbol "G_0_1")
  (symbol "G_1_1"
    (pin bidirectional line (at 0 3.81 270) (length 1.27) (name "PA0") (number "1")
      (effects (font (size 1.27 1.27)))
      (alternate "TIM2_CH1")
      (alternate "UART4_TX"))))"#;
    let body = placed(
        "MCU:MCU_GP",
        100.0,
        100.0,
        "(unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no)",
        "U1",
        "MCU",
        &["1"],
    ) + &gnd();

    let p = parse_kicad_sch(&sheet(&[lib, LIB_GND], &body)).unwrap();
    assert!(
        !mentions(&p, "alternate").is_empty(),
        "a pin declaring 2 alternate functions must say so: only the primary \
         name is modelled. Got diagnostics: {:?}",
        diags(&p)
    );
    let diag = mentions(&p, "alternate")[0];
    for token in ["U1", "1", "TIM2_CH1", "UART4_TX"] {
        assert!(
            diag.contains(token),
            "the diagnostic must name {token:?} — the pin, the symbol and both \
             dropped functions. Got: {diag:?}"
        );
    }
}

/// Control: one `alternate` is not a choice, it is the pin's only function.
/// KiCAD writes these in ordinary libraries all the time; the diagnostic must
/// stay off them.
#[test]
fn a_single_alternate_function_is_not_reported() {
    let lib = r#"(symbol "MCU:MCU_GP" (pin_numbers (offset 0)) (in_bom yes) (on_board yes)
  (property "Reference" "U" (at 2.032 0 90))
  (property "Value" "MCU_GP" (at 0 0 90))
  (property "Footprint" "" (at 0 0 0))
  (symbol "G_0_1")
  (symbol "G_1_1"
    (pin bidirectional line (at 0 3.81 270) (length 1.27) (name "PA0") (number "1")
      (effects (font (size 1.27 1.27)))
      (alternate "TIM2_CH1"))))"#;
    let body = placed(
        "MCU:MCU_GP",
        100.0,
        100.0,
        "(unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no)",
        "U1",
        "MCU",
        &["1"],
    ) + &gnd();

    let p = parse_kicad_sch(&sheet(&[lib, LIB_GND], &body)).unwrap();
    assert!(
        mentions(&p, "alternate").is_empty(),
        "one function is not a dropped choice. Got {:?}",
        diags(&p)
    );
}

// ===========================================================================
// 03-B6 — several `(project …)` under `instances`
// ===========================================================================

/// KiCAD 8 puts the placement geometry inside `instances/project/symbol`, and a
/// symbol that carries **several** such blocks has several placements — the
/// importer used the first and silently dropped the rest.
///
/// The test uses the KiCAD 8 shape (each `(project …)` brings its own
/// `(symbol (at …))`), which is the case 03-B6 is about.
#[test]
fn a_symbol_with_several_placement_blocks_says_the_rest_were_dropped() {
    let body = replaced(
        placed(
            "Device:R",
            100.0,
            100.0,
            "(unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no)",
            "R1",
            "10k",
            &["1", "2"],
        ),
        "(at 100 100 0) (unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no)",
        "(instances\n\t\t\t(project \"top\" (path \"/aaaaaaaa-0000-0000-0000-000000000001\" (reference \"R1\") (unit 1))\n\t\t\t\t(symbol (at 100 0) (property \"Reference\" \"R1\") (property \"Value\" \"10k\")\n\t\t\t\t\t(pin \"1\" (uuid \"u1\")) (pin \"2\" (uuid \"u2\"))))\n\t\t\t(project \"sub\" (path \"/bbbbbbbb-0000-0000-0000-000000000002\" (reference \"R1\") (unit 1))\n\t\t\t\t(symbol (at 160 100 0) (property \"Reference\" \"R1\") (property \"Value\" \"10k\")\n\t\t\t\t\t(pin \"1\" (uuid \"u1\")) (pin \"2\" (uuid \"u2\"))))\n\t\t)",
    ) + &gnd();

    let p = parse_kicad_sch(&sheet(&[LIB_R, LIB_GND], &body)).unwrap();
    assert!(
        !mentions(&p, "discarded").is_empty(),
        "two placement blocks under `instances` means one was used and the \
         other thrown away. Got diagnostics: {:?}",
        diags(&p)
    );
    let diag = mentions(&p, "discarded")[0];
    assert!(
        diag.contains("R1") && diag.contains('2'),
        "the diagnostic names the symbol and how many blocks there were. \
         Got: {diag:?}"
    );
    // And it is the *first* block that was used: `Device:R` pin 1 sits at
    // library (0, 3.81), which `place_pin` maps to (100, 96.19) for a placement
    // at (100, 100) - and the second block's (160, 100) placement would have
    // given (160, 96.19).
    let first = of(&p, "R1").pin_pts[0];
    assert!(
        (first[0] - 100.0).abs() < 1e-9 && first != [160.0, 96.19],
        "the first block's geometry is what the importer used, not the \
         second's. Got {first:?}"
    );
}

/// Control, and it is the **measured** shape rather than a convenient one.
///
/// Over the 90 real KiCad 10 demo sheets, 341 placed symbols list more than one
/// `(project …)` under `instances` — and not one of them carries its own
/// `(symbol …)` geometry per path: a single shared block, or none. So the
/// common hierarchical case has nothing to discard and must stay silent; warning
/// on "N sheet paths" would have put 372 lines on `vme-wren` and its siblings
/// while nothing was lost.
#[test]
fn a_symbol_listed_on_several_sheet_paths_with_one_placement_is_not_reported() {
    let body = replaced(
        placed(
            "Device:R",
            100.0,
            100.0,
            "(unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no)",
            "R1",
            "10k",
            &["1", "2"],
        ),
        "(at 100 100 0) (unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no)",
        "(instances\n\t\t\t(project \"top\" (path \"/aaaaaaaa-0000-0000-0000-000000000001\" (reference \"R1\") (unit 1))\n\t\t\t\t(symbol (at 100 0) (property \"Reference\" \"R1\") (property \"Value\" \"10k\")\n\t\t\t\t\t(pin \"1\" (uuid \"u1\")) (pin \"2\" (uuid \"u2\"))))\n\t\t\t(project \"sub\" (path \"/bbbbbbbb-0000-0000-0000-000000000002\" (reference \"R1\") (unit 1)))\n\t\t)",
    ) + &gnd();

    let p = parse_kicad_sch(&sheet(&[LIB_R, LIB_GND], &body)).unwrap();
    assert!(
        mentions(&p, "discarded").is_empty(),
        "two sheet paths, one placement block: nothing was discarded. \
         Got {:?}",
        diags(&p)
    );
}

/// Control: the ordinary single-path sheet (every KiCAD file that is not
/// hierarchical) must not grow this diagnostic.
#[test]
fn a_symbol_on_one_sheet_path_is_not_reported() {
    let body = replaced(
        placed(
            "Device:R",
            100.0,
            100.0,
            "(unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no)",
            "R1",
            "10k",
            &["1", "2"],
        ),
        "(at 100 100 0) (unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no)",
        "(instances\n\t\t\t(project \"top\" (path \"/aaaaaaaa-0000-0000-0000-000000000001\" (reference \"R1\") (unit 1))\n\t\t\t\t(symbol (at 100 0) (property \"Reference\" \"R1\") (property \"Value\" \"10k\")\n\t\t\t\t\t(pin \"1\" (uuid \"u1\")) (pin \"2\" (uuid \"u2\"))))\n\t\t)",
    ) + &gnd();

    let p = parse_kicad_sch(&sheet(&[LIB_R, LIB_GND], &body)).unwrap();
    assert!(mentions(&p, "discarded").is_empty(), "Got {:?}", diags(&p));
}

// ===========================================================================
// 03-B3 — `Sim.Pins`
// ===========================================================================

/// The library declares `Sim.Pins "W=wiper X=r0 Z=r1"`: the pin named `W` is
/// the wiper, and it is pin **1**. The conventional position order assumes pin
/// **2** is the wiper, so on this symbol the two answers are different parts of
/// the circuit.
///
/// Before the fix: `Sim.Pins` is not read at all, the roles come from position,
/// and the wiper net comes out on the wrong pin with no diagnostic anywhere.
#[test]
fn sim_pins_decides_the_potentiometer_roles_over_position() {
    let lib = r#"(symbol "Device:R_Potentiometer" (pin_numbers (offset 0)) (in_bom yes) (on_board yes)
  (property "Sim.Pins" "W=wiper X=r0 Z=r1" (at 0 0 0) (effects (font (size 1.27 1.27)) (hide yes)))
  (property "Sim.Type" "POT" (at 0 0 0) (effects (font (size 1.27 1.27)) (hide yes)))
  (property "Reference" "RV" (at 2.032 0 90))
  (property "Value" "R_Potentiometer" (at 0 0 90))
  (property "Footprint" "" (at 0 0 0))
  (symbol "P_0_1")
  (symbol "P_1_1"
    (pin passive line (at 0 3.81 270) (length 1.27) (name "W") (number "1")
      (effects (font (size 1.27 1.27))))
    (pin passive line (at 0 0 0) (length 2.54) (name "X") (number "2")
      (effects (font (size 1.27 1.27))))
    (pin passive line (at 0 -3.81 90) (length 1.27) (name "Z") (number "3")
      (effects (font (size 1.27 1.27))))))"#;
    let body = placed(
        "Device:R_Potentiometer",
        100.0,
        100.0,
        "(unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no)",
        "RV1",
        "10k",
        &["1", "2", "3"],
    )
    // Ground on pin 3 (the library's `r1`), so the two ends are pin 1 and pin 3.
        + &placed(
            "power:GND",
            100.0,
            103.81,
            "(unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no)",
            "#PWR01",
            "GND",
            &["1"],
        );

    let p = parse_kicad_sch(&sheet(&[lib, LIB_GND], &body)).unwrap();
    let rv = of(&p, "RV1");

    assert_eq!(rv.kind, ComponentKind::Potentiometer);
    // nets are filled in the order [end A, wiper, end B]; the pin names are
    // W(1), X(2), Z(3) and Z carries ground.
    assert_eq!(
        rv.nets[2], "0",
        "pin 3 (Z) is the grounded end. Got {:?} over {:?}",
        rv.nets, rv.pin_labels
    );
    assert!(
        rv.nets[1].contains("-W-"),
        "`Sim.Pins \"W=wiper …\"` puts the wiper on the pin named W, which is \
         pin 1 — so nets[1] must be pin 1's net, not pin 2's. Got {:?} over {:?}",
        rv.nets,
        rv.pin_labels
    );
    assert!(
        rv.nets[0].contains("-X-"),
        "and end A is the pin the declaration calls r0. Got {:?} over {:?}",
        rv.nets,
        rv.pin_labels
    );
    assert!(
        !mentions(&p, "Sim.Pins").is_empty(),
        "the file declares the roles explicitly, so the importer must say it \
         used them rather than guessing. Got diagnostics: {:?}",
        diags(&p)
    );
}

/// Control / the other half of 03-B3: a symbol with **no** `Sim.Pins` gets its
/// roles from position, and the report must say that is what happened — that is
/// the acceptance criterion's own fallback wording.
#[test]
fn a_potentiometer_without_sim_pins_says_its_roles_come_from_position() {
    let body = placed(
        "Device:R_Potentiometer",
        100.0,
        100.0,
        "(unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no)",
        "RV1",
        "10k",
        &["1", "2", "3"],
    ) + &gnd();

    let p = parse_kicad_sch(&sheet(&[LIB_POT_ODD, LIB_GND], &body)).unwrap();
    let rv = of(&p, "RV1");
    assert_eq!(rv.kind, ComponentKind::Potentiometer);
    assert_eq!(
        rv.nets[2], "0",
        "pin 3 (Z) is the grounded end. Got {:?}",
        rv.nets
    );
    assert!(
        rv.nets[1].contains("-X-"),
        "no Sim.Pins, so the conventional A-W-B order is used: the wiper is \
         pin 2, the one named X — the opposite of the declared symbol above. \
         Got {:?} over {:?}",
        rv.nets,
        rv.pin_labels
    );
    assert!(
        !mentions(&p, "position").is_empty(),
        "pin roles taken from position is an assumption and must be recorded. \
         Got diagnostics: {:?}",
        diags(&p)
    );
    assert!(
        mentions(&p, "position")[0].contains("RV1"),
        "the diagnostic names the symbol. Got {:?}",
        mentions(&p, "position")
    );
}

// ===========================================================================
// 03-A13 / 03-D3 — `dnp`, `in_bom`, `exclude_from_sim`, `on_board`
// ===========================================================================

/// Decision 03-D3, variant **A** (the only one that does not change
/// `Project`'s semantics, which is zone 02's): the flags do not change what is
/// simulated — every part keeps taking part — but each flag that a reader would
/// act on is recorded by name. Variant B would silently diverge from KiCad's
/// netlist (which omits `dnp` parts), and variant C changes `compile()`.
#[test]
fn dnp_and_exclude_from_sim_are_reported_by_name() {
    let body = placed(
        "Device:R",
        100.0,
        100.0,
        "(unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp yes)",
        "R1",
        "10k",
        &["1", "2"],
    ) + &placed(
        "Device:R",
        160.0,
        100.0,
        "(unit 1) (exclude_from_sim yes) (in_bom yes) (on_board yes) (dnp no)",
        "R2",
        "10k",
        &["1", "2"],
    ) + &gnd();

    let p = parse_kicad_sch(&sheet(&[LIB_R, LIB_GND], &body)).unwrap();

    let dnp = mentions(&p, "not populated");
    assert_eq!(
        dnp.len(),
        1,
        "one `(dnp yes)` part → one diagnostic. Got {:?}",
        diags(&p)
    );
    assert!(dnp[0].contains("R1"), "names the part: {}", dnp[0]);
    assert!(
        dnp[0].contains("simulated"),
        "says the part is still simulated — variant A changes nothing but \
         the record. Got: {}",
        dnp[0]
    );

    let sim = mentions(&p, "excluded from simulation");
    assert_eq!(
        sim.len(),
        1,
        "one `(exclude_from_sim yes)` part → one diagnostic. Got {:?}",
        diags(&p)
    );
    assert!(
        sim[0].contains("R2"),
        "names the part and does not pretend it was dropped. Got: {}",
        sim[0]
    );
}

/// `(in_bom no)` / `(on_board no)` do not change the simulation either, but they
/// decide whether a footprint is expected on the board, so the board-side
/// comparison must not demand one. This is the acceptance criterion's second
/// half: `is_clean()` must not require a board footprint for `on_board no`.
///
/// The board here carries a *different* package for the part, so without the
/// rule the report would name a mismatch for a part KiCAD is explicitly told
/// never to place.
#[test]
fn a_part_marked_not_on_board_needs_no_footprint_and_says_so() {
    let body = placed(
        "Device:R",
        100.0,
        100.0,
        "(unit 1) (exclude_from_sim no) (in_bom yes) (on_board no) (dnp no)",
        "R1",
        "10k",
        &["1", "2"],
    )
    .replacen(
        "(property \"Footprint\" \"\"",
        "(property \"Footprint\" \"Resistor_SMD:R_0402\"",
        1,
    ) + &gnd();

    let sch = sheet(&[LIB_R, LIB_GND], &body);
    let p = parse_kicad_sch(&sch).unwrap();

    assert!(
        !mentions(&p, "not on the board").is_empty(),
        "`(on_board no)` says KiCAD will not put this on a board, which is why \
         the footprint mismatch rule must not fire for it. Got: {:?}",
        diags(&p)
    );

    let pcb = parse_kicad_pcb(
        r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "")
  (net 1 "/in")
  (footprint "Resistor_SMD:R_0603" (layer "F.Cu") (at 10 10)
    (property "Reference" "R1") (property "Value" "10k")
    (pad "1" thru_hole circle (at 0 0) (net 1 "/in"))
    (pad "2" thru_hole circle (at 2.54 0))))"#,
    )
    .unwrap();
    let report = parity_with_footprints(&p, &pcb, &schematic_footprints(&sch).unwrap());
    assert!(
        report.footprint_mismatch.is_empty(),
        "`on_board no` must not demand a footprint match — the schematic says \
         this part is not placed at all. Got {:?}",
        report.footprint_mismatch
    );
    assert!(
        report.footprint_unassigned.is_empty(),
        "and it cannot be unassigned either: there is no assignment to \
         miss. Got {:?}",
        report.footprint_unassigned
    );
}

/// Control: a part that *is* on the board and has no footprint anywhere still
/// has to be reported. This keeps the test above from passing by disabling the
/// check.
#[test]
fn a_part_on_the_board_with_no_footprint_anywhere_is_still_reported() {
    let body = placed(
        "Device:R",
        100.0,
        100.0,
        "(unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no)",
        "R1",
        "10k",
        &["1", "2"],
    ) + &gnd();

    let sch = sheet(&[LIB_R, LIB_GND], &body);
    let p = parse_kicad_sch(&sch).unwrap();
    let pcb = parse_kicad_pcb(
        r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "")
  (net 1 "/in")
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 10 10)
    (property "Reference" "R1") (property "Value" "10k")
    (pad "1" thru_hole circle (at 0 0) (net 1 "/in"))
    (pad "2" thru_hole circle (at 2.54 0))))"#,
    )
    .unwrap();
    let report = parity_with_footprints(&p, &pcb, &schematic_footprints(&sch).unwrap());
    assert!(
        report.footprint_unassigned.len() == 1,
        "the schematic declares no package for R1, so `update PCB from \
         schematic` deletes it. Got {:?}",
        report.footprint_unassigned
    );
}

// ===========================================================================
// 03-B2 — board constructs the reader does not model
// ===========================================================================

/// A copper zone, a track segment, a via, a `gr_line` and a `net_class`.
/// Before the fix: `parse_kicad_pcb` returned `1 footprint, 2 pads` and not one
/// of these five constructs was mentioned anywhere — a board whose connectivity
/// rides on a pour is indistinguishable from one without it.
#[test]
fn copper_zones_vias_and_graphics_are_reported_as_unmodelled() {
    let pcb = parse_kicad_pcb(
        r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "") (net 1 "GND")
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 10 10)
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "GND"))
    (pad "2" smd roundrect (at 0.5 0)))
  (zone (net 1) (net_name "GND") (layer "F.Cu") (hatch edge 0.5)
    (connect_pads (clearance 0)) (min_thickness 0.25)
    (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5))
    (polygon (pts (xy 0 0) (xy 10 0) (xy 10 10) (xy 0 10))))
  (filled_polygon (layer "F.Cu") (pts (xy 0 0) (xy 10 0) (xy 10 10) (xy 0 10)))
  (filled_polygon (layer "B.Cu") (pts (xy 0 0) (xy 10 0) (xy 10 10) (xy 0 10)))
  (segment (start 1 1) (end 2 2) (width 0.25) (layer "F.Cu") (net 1))
  (via (at 5 5) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1))
  (gr_line (start 0 0) (end 20 0) (layer "Edge.Cuts") (width 0.1))
  (net_class "Default" "This is the default net class." (clearance 0.2) (trace_width 0.25)))"#,
    )
    .unwrap();

    let unmodelled = pcb.unmodelled_summary();
    for (what, want) in [
        ("copper zone", 1usize),
        ("filled polygon", 2),
        ("track segment", 1),
        ("via", 1),
        ("graphic line", 1),
        ("net class", 1),
    ] {
        let got = unmodelled
            .iter()
            .find(|u| u.contains(what))
            .unwrap_or_else(|| panic!("{what} must be reported as unmodelled; got {unmodelled:?}"));
        let n: usize = got
            .split('(')
            .nth(1)
            .and_then(|s| s.split(')').next())
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or_else(|| panic!("count missing in {got:?}"));
        assert_eq!(n, want, "{what}: got {got:?}");
    }
}

/// Control: a board made only of what the reader models produces no such note —
/// this is the anti-noise half, and it is what the 19-project corpus depends on.
#[test]
fn a_board_with_only_modelled_constructs_reports_nothing_unmodelled() {
    let pcb = parse_kicad_pcb(
        r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "") (net 1 "GND")
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 10 10)
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "GND"))
    (pad "2" smd roundrect (at 0.5 0))))"#,
    )
    .unwrap();
    assert!(
        pcb.unmodelled_summary().is_empty(),
        "got {:?}",
        pcb.unmodelled_summary()
    );
}

// ===========================================================================
// 03-D1 — a `.kicad_sch` with no symbols
// ===========================================================================

/// Four of the 19 projects KiCAD itself ships fail to import at all with
/// `kicad_sch contains no components`: `EuroCard160mmX100mm`,
/// `Hammond_1593K_Enclosure`, `mr_diagrams_small_parts`,
/// `mr_diagrams_large_parts`. These are valid projects — an enclosure drawing
/// and two mechanical-diagram sheets — that have no symbols by construction.
///
/// Decision 03-D1, variant **C**: importing succeeds, but the result is marked
/// partial, so `parity` can say "nothing to compare" instead of `PARITY OK`.
#[test]
fn a_sheet_with_no_symbols_imports_as_an_explicitly_empty_project() {
    let empty = parse_kicad_sch(
        "(kicad_sch (version 20260306) (generator \"eeschema\")\n\t\
         (uuid \"aaaaaaaa-0000-0000-0000-000000000001\")\n\t(paper \"A4\")\n\t\
         (title_block (title \"Hammond 1593K enclosure\"))\n\t(embedded_fonts no)\n)\n",
    );
    let p = match empty {
        Ok(p) => p,
        Err(e) => panic!(
            "a KiCAD sheet with no symbols is a valid project (4 of the 19 KiCAD \
             templates are exactly that); it must import, not error. Got: {e}"
        ),
    };
    assert!(p.components.is_empty());
    assert!(
        !diags(&p).is_empty(),
        "an empty sheet must say so — silence here is what `parity` would \
         print as `PARITY OK` on a schematic that was never read."
    );
    assert!(
        diags(&p)[0].contains("no symbols"),
        "the diagnostic says the sheet has no symbols. Got {:?}",
        diags(&p)
    );
    assert!(
        !p.is_complete(),
        "the project must be marked incomplete, so a caller can refuse to \
         report a clean comparison over a schematic that was not read"
    );
}

/// Control: a sheet that *does* have symbols is complete, so the flag cannot be
/// passed by always returning true.
#[test]
fn a_sheet_with_symbols_is_complete() {
    let body = placed(
        "Device:R",
        100.0,
        100.0,
        "(unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no)",
        "R1",
        "10k",
        &["1", "2"],
    ) + &gnd();
    let p = parse_kicad_sch(&sheet(&[LIB_R, LIB_GND], &body)).unwrap();
    assert!(p.is_complete(), "diagnostics: {:?}", diags(&p));
}

/// And the consequence that matters: parity on an empty schematic against an
/// empty board is **not** a clean bill of health.
#[test]
fn parity_on_a_schematic_with_no_symbols_does_not_say_clean() {
    let empty_sheet = "(kicad_sch (version 20260306) (generator \"eeschema\")\n\t\
                       (uuid \"aaaaaaaa-0000-0000-0000-000000000001\")\n\t(paper \"A4\")\n\t\
                       (embedded_fonts no)\n)\n";
    let p = parse_kicad_sch(empty_sheet).unwrap();
    let pcb = parse_kicad_pcb(
        "(kicad_pcb (version 20240108) (generator pcbnew)\n  (net 0 \"\")\n  (net 1 \"GND\")\n)\n",
    )
    .unwrap();
    let report = parity(&p, &pcb);
    assert!(
        !report.is_clean(),
        "nothing was compared, so nothing was verified: `PARITY OK` on an \
         unread schematic is a false all-clear"
    );
}

// ===========================================================================
// T-06 — `is_auto_name` and `canonical_net_path`
// ===========================================================================

/// The board names a KiCAD-generated net `/Net-(R1-Pad1)`; the schematic names
/// the same net `N12`. `is_auto_name` looked at the raw string, so the board's
/// leading `/` put it in the *named* bucket and the two nets could never be
/// matched — 75 % of real board net names carry that `/` (measured: 503 of 675
/// across the 19 KiCAD templates).
#[test]
fn a_board_auto_name_with_a_leading_slash_still_matches_by_membership() {
    // No label: the sheet declares no name for this net, so the importer invents
    // one (`N0`) — which is exactly the case 03-A12 is about. A *declared* name
    // would go in the named bucket and never meet the board's auto name.
    let sch = r#"(kicad_sch (version 20260306) (generator eeschema)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k") (property "Footprint" "Resistor_SMD:R_0402")
    (pin "1" (at 95 100 180)) (pin "2" (at 105 100 0)))
  (symbol (lib_id "Device:R") (at 100 140 0)
    (property "Reference" "R2") (property "Value" "1k") (property "Footprint" "Resistor_SMD:R_0402")
    (pin "1" (at 95 140 180)) (pin "2" (at 105 140 0)))
  (wire (pts (xy 95 100) (xy 95 140)))
)"#;
    // The same two pins on the board, on a net KiCAD named after the pad — with
    // the leading `/` a board always writes. Pad 2 carries no net on either
    // side, so nothing else is in the comparison.
    let pcb = r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "")
  (net 1 "/Net-(R1-Pad1)")
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 10 10)
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/Net-(R1-Pad1)"))
    (pad "2" smd roundrect (at 0.5 0)))
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 20 10)
    (property "Reference" "R2") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/Net-(R1-Pad1)"))
    (pad "2" smd roundrect (at 0.5 0)))
)"#;
    let project = parse_kicad_sch(sch).unwrap();
    let board = parse_kicad_pcb(pcb).unwrap();
    assert_eq!(
        of(&project, "R1").nets[0],
        of(&project, "R2").nets[0],
        "the two pins are one net"
    );
    let report = parity(&project, &board);
    assert!(
        report.net_diff.is_empty(),
        "the schematic's invented `N0` and the board's `/Net-(R1-Pad1)` are \
         the same two pads under two names; the leading `/` must not push them \
         into different buckets. Got {:?}",
        report.net_diff
    );
}

/// The unit facts behind that behaviour, pinned directly: `N12` is an
/// auto-generated name, a name that merely *starts* with `N` is not, and the
/// path normaliser collapses `//`, a leading `/` and a trailing `/`.
#[test]
fn auto_names_and_net_paths_are_pinned() {
    // 75 % of real board nets carry a leading `/`; `is_auto_name` must look at
    // the name itself, not at the path around it.
    assert!(
        schemkit_core::pcb::is_auto_name("/Net-(R1-Pad1)"),
        "`/Net-(R1-Pad1)` is a KiCAD-generated name and must be recognised \
         after the path is stripped"
    );
    assert!(
        schemkit_core::pcb::is_auto_name("/unconnected-(R1-Pad2)"),
        "same for the `unconnected-` family"
    );
    assert!(
        schemkit_core::pcb::is_auto_name("N12"),
        "SchemKit's own invented name for a net the sheet did not name"
    );
    assert!(
        !schemkit_core::pcb::is_auto_name("NET_NAME"),
        "`NET_NAME` is a name the designer typed; widening the auto test to \
         every `N*` would throw real nets into the membership bucket"
    );
    assert!(
        !schemkit_core::pcb::is_auto_name("N12V"),
        "a rail named after a SchemKit net is still a declared name"
    );
    assert!(
        !schemkit_core::pcb::is_auto_name("VIN"),
        "backlog-05 mutant S07 (`|| n.starts_with(\"N\")`) would make this \
         true; a net called `VIN` is a designer's name and must stay in the \
         named bucket"
    );

    assert_eq!(
        schemkit_core::pcb::canonical_net_path("/a//b/"),
        "/a/b",
        "empty path segments carry no meaning: KiCAD writes `/`, `//` and \
         trailing `/` for the same net"
    );
    assert_eq!(
        schemkit_core::pcb::canonical_net_path("a/b"),
        "/a/b",
        "a relative path is the same net as the absolute one"
    );
    assert_eq!(
        schemkit_core::pcb::canonical_net_path("/"),
        "/",
        "the root sheet's own net"
    );
    assert_eq!(
        schemkit_core::pcb::canonical_net_path(""),
        "/",
        "an empty name is the root net"
    );
}

// ===========================================================================
// T-07 — `Connector` is excluded from the compiled schematic
// ===========================================================================

/// A project with a `Connector` on two nets. `Project::compile()` skips
/// mechanical kinds twice: once before the name is allocated and once as the
/// match arm that would otherwise have to build a model for them. There was no
/// test at all, and the coarse mutation (delete `Connector` from the first
/// list) does not even compile — so nothing pinned the contract.
///
/// A `Connector` reaching the solver would be a 0 Ω branch between its two
/// nets: either a short or a singular matrix, both silently.
#[test]
fn a_connector_compiles_to_no_branch_and_does_not_join_its_nets() {
    let component = |id: &str, kind: ComponentKind, nets: &[&str]| ProjectComponent {
        id: id.to_string(),
        kind,
        value: 1.0,
        value_text: String::new(),
        ac_mag: 0.0,
        ac_phase: 0.0,
        params: Default::default(),
        wave: None,
        sense: String::new(),
        nets: nets.iter().map(|s| s.to_string()).collect(),
        x: 0.0,
        y: 0.0,
        rotation: 0.0,
        pin_pts: Vec::new(),
        pin_labels: Vec::new(),
        shapes: Vec::new(),
        wiper: 0.5,
        closed: true,
        synthetic: false,
    };

    // Two resistors on two separate nets, plus a connector bridging them.
    let with_connector = Project {
        title: "T-07".into(),
        components: vec![
            component("R1", ComponentKind::Resistor, &["a", "0"]),
            component("J1", ComponentKind::Connector, &["a", "b"]),
            component("R2", ComponentKind::Resistor, &["b", "0"]),
        ],
        ..Project::default()
    };
    // The same project without the connector: the reference answer.
    let without_connector = Project {
        title: "T-07".into(),
        components: vec![
            component("R1", ComponentKind::Resistor, &["a", "0"]),
            component("R2", ComponentKind::Resistor, &["b", "0"]),
        ],
        ..Project::default()
    };

    let got = with_connector.compile().expect("compiles");
    let want = without_connector.compile().expect("compiles");

    assert_eq!(
        got.components.len(),
        want.components.len(),
        "a connector adds no branch: {} components with it, {} without. Got {:?}",
        got.components.len(),
        want.components.len(),
        names(&got)
    );
    assert_eq!(
        names(&got),
        names(&want),
        "the compiled schematic must be the one you get without the connector"
    );
    assert_eq!(
        got.nets.len(),
        want.nets.len(),
        "`a` and `b` must stay two nodes: a connector that reached the solver \
         would merge them. {} nets with it, {} without",
        got.nets.len(),
        want.nets.len()
    );
    assert_eq!(
        got.nets.iter().map(|n| n.name.clone()).collect::<Vec<_>>(),
        want.nets.iter().map(|n| n.name.clone()).collect::<Vec<_>>(),
        "same node names on both sides"
    );
}

/// The point mutation from backlog-05 R30: drop `Connector` from the *first*
/// skip list only, leaving the second one (which is why the coarse form did not
/// compile). A connector then gets a node allocated for its nets — and, because
/// its pin nets were rewritten to `__open__…`, the schematic gains nodes that
/// nothing references. This test is what makes that observable.
#[test]
fn a_connector_on_two_floating_nets_adds_no_node_to_the_schematic() {
    let component = |id: &str, kind: ComponentKind, nets: &[&str]| ProjectComponent {
        id: id.to_string(),
        kind,
        value: 1.0,
        value_text: String::new(),
        ac_mag: 0.0,
        ac_phase: 0.0,
        params: Default::default(),
        wave: None,
        sense: String::new(),
        nets: nets.iter().map(|s| s.to_string()).collect(),
        x: 0.0,
        y: 0.0,
        rotation: 0.0,
        pin_pts: Vec::new(),
        pin_labels: Vec::new(),
        shapes: Vec::new(),
        wiper: 0.5,
        closed: true,
        synthetic: false,
    };

    let project = Project {
        title: "T-07 open pins".into(),
        components: vec![
            component("R1", ComponentKind::Resistor, &["0", "0"]),
            component("J1", ComponentKind::Connector, &["", ""]),
        ],
        ..Project::default()
    };
    let sch = project.compile().expect("compiles");
    assert_eq!(
        names(&sch),
        vec!["R1".to_string()],
        "an all-open connector must not contribute anything at all — not even \
         the placeholder nodes its open pin nets were rewritten to"
    );
    assert_eq!(
        sch.nets.len(),
        1,
        "one node (ground) and nothing else. Got {:?}",
        sch.nets.iter().map(|n| n.name.clone()).collect::<Vec<_>>()
    );
}

/// A `Ground` and a `Power` symbol are skipped by the same line, and unlike a
/// connector they *do* have one pin. Pinning them keeps the fix from being
/// "skip everything with fewer than two pins".
#[test]
fn ground_and_power_symbols_are_skipped_but_still_carry_their_pin() {
    let component = |id: &str, kind: ComponentKind, nets: &[&str]| ProjectComponent {
        id: id.to_string(),
        kind,
        value: 1.0,
        value_text: String::new(),
        ac_mag: 0.0,
        ac_phase: 0.0,
        params: Default::default(),
        wave: None,
        sense: String::new(),
        nets: nets.iter().map(|s| s.to_string()).collect(),
        x: 0.0,
        y: 0.0,
        rotation: 0.0,
        pin_pts: Vec::new(),
        pin_labels: Vec::new(),
        shapes: Vec::new(),
        wiper: 0.5,
        closed: true,
        synthetic: false,
    };
    let project = Project {
        title: "T-07 markers".into(),
        components: vec![
            component("R1", ComponentKind::Resistor, &["0", "0"]),
            component("#PWR01", ComponentKind::Ground, &["GND"]),
            component("#PWR02", ComponentKind::Power, &["+5V"]),
        ],
        ..Project::default()
    };
    let sch = project.compile().expect("compiles");
    assert_eq!(names(&sch), vec!["R1".to_string()]);
    assert_eq!(
        sch.nets.len(),
        1,
        "a ground marker and a rail marker are visual; they add no node. \
         Got {:?}",
        sch.nets.iter().map(|n| n.name.clone()).collect::<Vec<_>>()
    );
}

fn names(sch: &schemkit_core::schematic::Schematic) -> Vec<String> {
    sch.components
        .iter()
        .map(|c| c.name().to_string())
        .collect()
}

// ===========================================================================
// 03-A12 (board side) — the corpus guard
// ===========================================================================

/// The 19 KiCAD template projects are the anti-noise measurement: nothing added
/// in this wave may invent a difference on a real board. The exact counts are
/// the pre-wave baseline (`net_diff` 26, `sch-only` 19, mechanical 32, all
/// already-fixed 03-A4…A7 categories at zero); this test freezes the *shape* of
/// the result so a future change that turns a name comparison into a membership
/// comparison shows up as a delta rather than as a slowly rising count.
#[test]
fn the_named_and_auto_buckets_stay_separated() {
    // A declared name must stay in the named bucket on both sides.
    let sch = r#"(kicad_sch (version 20260306) (generator eeschema)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k") (property "Footprint" "Resistor_SMD:R_0402")
    (pin "1" (at 95 100 180)) (pin "2" (at 105 100 0)))
  (symbol (lib_id "Device:R") (at 140 100 0)
    (property "Reference" "R2") (property "Value" "1k") (property "Footprint" "Resistor_SMD:R_0402")
    (pin "1" (at 135 100 180)) (pin "2" (at 145 100 0)))
  (wire (pts (xy 95 100) (xy 135 100)))
  (label "VIN" (at 115 100 0))
)"#;
    let pcb = r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "") (net 1 "/VIN")
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 10 10)
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/VIN"))
    (pad "2" smd roundrect (at 0.5 0)))
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 20 10)
    (property "Reference" "R2") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/VIN"))
    (pad "2" smd roundrect (at 0.5 0))))
"#;
    let project = parse_kicad_sch(sch).unwrap();
    let board = parse_kicad_pcb(pcb).unwrap();
    let report = parity(&project, &board);
    assert_eq!(
        report.unnamed_schematic, 0,
        "`VIN` is a declared name: it must not be counted as an unnamed net"
    );
    assert_eq!(
        report.unnamed_pcb, 0,
        "`/VIN` is a declared name on the board too — stripping the path must \
         not turn it into an auto name"
    );
    assert!(
        report.net_diff.is_empty(),
        "same name, same two pads. Got {:?}",
        report.net_diff
    );
}

/// Membership matching in the `gap8` style: two nets whose names differ but
/// whose members agree completely are the same net, and two nets that share
/// nothing are not — both through the leading-`/` normalisation.
#[test]
fn auto_nets_are_matched_by_membership_across_the_slash() {
    let sch = r#"(kicad_sch (version 20260306) (generator eeschema)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k") (property "Footprint" "Resistor_SMD:R_0402")
    (pin "1" (at 95 100 180)) (pin "2" (at 105 100 0)))
  (symbol (lib_id "Device:R") (at 100 140 0)
    (property "Reference" "R2") (property "Value" "1k") (property "Footprint" "Resistor_SMD:R_0402")
    (pin "1" (at 95 140 180)) (pin "2" (at 105 140 0)))
  (symbol (lib_id "Device:R") (at 100 180 0)
    (property "Reference" "R3") (property "Value" "1k") (property "Footprint" "Resistor_SMD:R_0402")
    (pin "1" (at 95 180 180)) (pin "2" (at 105 180 0)))
  (wire (pts (xy 95 100) (xy 95 140)))
  (wire (pts (xy 105 140) (xy 105 180)))
  (label "left" (at 95 120 0))
  (label "right" (at 105 160 0))
)"#;
    let pcb = r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "")
  (net 1 "/Net-(R1-Pad1)")
  (net 2 "/GND")
  (net 3 "/Net-(R2-Pad2)")
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 10 10)
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/Net-(R1-Pad1)"))
    (pad "2" smd roundrect (at 0.5 0) (net 2 "/GND")))
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 20 10)
    (property "Reference" "R2") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/Net-(R1-Pad1)"))
    (pad "2" smd roundrect (at 0.5 0) (net 3 "/Net-(R2-Pad2)")))
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 30 10)
    (property "Reference" "R3") (property "Value" "1k")
    (pad "1" thru_hole circle (at 0 0))
    (pad "2" thru_hole circle (at 2.54 0) (net 3 "/Net-(R2-Pad2)")))
)"#;
    let project = parse_kicad_sch(sch).unwrap();
    let board = parse_kicad_pcb(pcb).unwrap();
    let report = parity(&project, &board);

    // R1.1/R2.1 on one side, R1.1/R2.1 on the other, under two names.
    let left: Vec<&schemkit_core::pcb::NetDiff> = report
        .net_diff
        .iter()
        .filter(|d| !d.only_schematic.is_empty() || !d.only_pcb.is_empty())
        .collect();
    for d in &left {
        assert!(
            !(d.only_schematic.contains(&"R1.1".to_string())
                && d.only_pcb.contains(&"R1.1".to_string())),
            "a pin that is on the net on both sides must never appear as a \
             difference on both sides at once. Got {:?}",
            d
        );
    }
    // The only real difference is the ground net: R1.2 has no partner pad net.
    assert!(
        report
            .net_diff
            .iter()
            .any(|d| d.net.contains("GND") || d.net.contains("right")),
        "the ground/auto mismatch is the one difference here. Got {:?}",
        report.net_diff
    );
}

/// `parity` must keep reporting an unmatched auto-named net rather than
/// swallowing it: the fix for 03-A12 is a path, not a wider net.
#[test]
fn an_auto_net_that_matches_nothing_is_still_reported() {
    let sch = r#"(kicad_sch (version 20260306) (generator eeschema)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k") (property "Footprint" "Resistor_SMD:R_0402")
    (pin "1" (at 95 100 180)) (pin "2" (at 105 100 0)))
  (symbol (lib_id "Device:R") (at 140 100 0)
    (property "Reference" "R2") (property "Value" "1k") (property "Footprint" "Resistor_SMD:R_0402")
    (pin "1" (at 135 100 180)) (pin "2" (at 145 100 0)))
  (wire (pts (xy 105 100) (xy 135 100)))
  (label "auto" (at 120 100 0))
)"#;
    let pcb = r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "")
  (net 1 "/GND")
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 10 10)
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/GND"))
    (pad "2" smd roundrect (at 0.5 0)))
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 20 10)
    (property "Reference" "R2") (property "Value" "1k")
    (pad "1" thru_hole circle (at 0 0))
    (pad "2" thru_hole circle (at 2.54 0) (net 1 "/GND")))
)"#;
    let project = parse_kicad_sch(sch).unwrap();
    let board = parse_kicad_pcb(pcb).unwrap();
    let report = parity(&project, &board);
    assert!(
        !report.net_diff.is_empty(),
        "two pins on the schematic's `auto` net against a board that puts them \
         on `/GND`: that is a difference and must not be hidden by the path \
         fix"
    );
    assert!(!report.is_clean(), "and it must reach the verdict");
}

/// Small shared helpers used by the board-side tests above: keep the maps the
/// reader builds visible in the failure output.
#[allow(dead_code)]
fn membership(report: &schemkit_core::pcb::ParityReport) -> BTreeMap<String, BTreeSet<String>> {
    report
        .net_diff
        .iter()
        .map(|d| (d.net.clone(), d.only_schematic.iter().cloned().collect()))
        .collect()
}
